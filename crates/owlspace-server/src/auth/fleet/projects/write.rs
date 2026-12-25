use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use owlspace_types::fleet::{
    CreateWorkspaceProject, MachineKind, ProjectRoot, ProjectRootMappings, UpdateProjectRoot,
    UpdateWorkspaceProject, WorkspaceProject,
};
use sqlx::{PgConnection, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{check_project_path, project_definitions};
use crate::auth::fleet::{
    Machine, MachineKindExt, bump_bindings, check_text, denied, lock_machine,
};
use crate::{
    auth::{AuthError, AuthService, Caller, Result, VerifiedSession},
    authority::{
        InviteScope, WorkspaceAction, WorkspaceScope, bump_workspace_bindings,
        records::{AuditActor, AuditOutcome, audit},
    },
    dispatch::{RouteChange, supersede_routes},
    events::{self, ReplayEffects, WorkspaceEventInput},
    jobs::record_committed_wake,
};

const MAX_ROOTS: usize = 2048;

type Mapping = (Uuid, Uuid, String); // Machine, root, path

struct Definition {
    primary: Uuid,
    roots: Vec<ProjectRoot>,
    mappings: Vec<Mapping>,
}

impl AuthService {
    pub(in crate::auth::fleet) async fn create_project(
        &self,
        caller: Caller<'_>,
        scope: WorkspaceScope,
        input: CreateWorkspaceProject,
    ) -> Result<WorkspaceProject> {
        let name = input.name.trim();
        check_text(name, 128, false)?;
        let mut tx = self.begin().await?;
        let ttl = self
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let actor = match caller {
            Caller::Session(session) => {
                AuditActor::Human(self.project_mutation(&mut tx, session, scope).await?)
            }
            Caller::Delegated(bearer, surface) => AuditActor::Human(
                self.authorize_bearer(&mut tx, bearer, surface, scope, WorkspaceAction::Write)
                    .await?,
            ),
            Caller::Agent(bearer) => AuditActor::Agent(
                self.authorize_agent(&mut tx, bearer, scope, WorkspaceAction::Write)
                    .await?
                    .principal_id,
            ),
            Caller::Human(_) | Caller::Managed(_) => return Err(AuthError::Unauthorized),
        };
        let (definition, wake) = match (input.machine_id, input.roots) {
            (None, None) => {
                let root_id = Uuid::new_v4();
                (
                    Definition {
                        primary: root_id,
                        roots: vec![ProjectRoot {
                            root_id,
                            logical_name: name.into(),
                            match_name: name.into(),
                        }],
                        mappings: Vec::new(),
                    },
                    bump_workspace_bindings(&mut tx, scope).await?,
                )
            }
            (Some(machine), Some(roots)) => {
                let Caller::Session(session) = caller else {
                    return Err(AuthError::Unauthorized);
                };
                self.check_project_machine(&mut tx, session, scope, machine)
                    .await?;
                let roots: Vec<_> = roots
                    .into_iter()
                    .map(|root| UpdateProjectRoot {
                        root_id: None,
                        machine_id: Some(machine),
                        path: Some(root.path),
                        logical_name: root.logical_name,
                        primary: root.primary,
                    })
                    .collect();
                validate_roots(&roots)?;
                let wake = bump_workspace_bindings(&mut tx, scope).await?;
                let directories =
                    load_source_directories(&mut tx, scope, [machine], root_sources(&roots))
                        .await?;
                (definition_for(roots, &[], &directories)?, wake)
            }
            _ => return Err(AuthError::Invalid),
        };
        let project_id = Uuid::new_v4();
        let inserted = sqlx::query(
            "INSERT INTO workspace_projects (organization_id, workspace_id, id, name, primary_root_id)
            VALUES ($1, $2, $3, $4, $5) ON CONFLICT (organization_id, workspace_id, name) DO NOTHING",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(project_id).bind(name).bind(definition.primary)
            .execute(&mut *tx).await?.rows_affected();
        if inserted == 0 {
            return Err(AuthError::Conflict);
        }
        store_roots(&mut tx, scope, project_id, &definition.roots).await?;
        store_mappings(&mut tx, scope, project_id, &definition.mappings).await?;
        let project = WorkspaceProject {
            project_id,
            name: name.into(),
            revision: 1,
            primary_root_id: definition.primary,
            roots: definition.roots,
        };
        let effects = self
            .project_event(&mut tx, scope, actor, &project, ProjectEvent::Created, ttl)
            .await?;
        tx.commit().await?;
        if let Some(deadline) = wake {
            record_committed_wake(deadline);
        }
        effects.committed(scope);
        Ok(project)
    }

    pub(in crate::auth::fleet) async fn update_project(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
        input: UpdateWorkspaceProject,
    ) -> Result<(WorkspaceProject, Option<OffsetDateTime>)> {
        let name = input.name.trim();
        check_text(name, 128, false)?;
        let sources = validate_roots(&input.roots)?;
        let mut tx = self.begin().await?;
        let ttl = self
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let actor = self.project_mutation(&mut tx, session, scope).await?;
        let current = get_project(&mut tx, scope, id).await?;
        if current.revision != input.expected_revision {
            return Err(AuthError::Conflict);
        }
        let known_roots: HashSet<_> = current.roots.iter().map(|root| root.root_id).collect();
        if input
            .roots
            .iter()
            .filter_map(|root| root.root_id)
            .any(|id| !known_roots.contains(&id))
        {
            return Err(AuthError::Invalid);
        }
        let structural = !sources.is_empty()
            || input.roots.len() != current.roots.len()
            || input
                .roots
                .iter()
                .any(|root| root.primary && root.root_id != Some(current.primary_root_id));
        for &machine in &sources {
            self.check_project_machine(&mut tx, session, scope, machine)
                .await?;
        }
        // A new source always changes the structure. Lock every affected local Machine in
        // UUID order before reading source inventories or touching deliveries.
        let mut wake = if structural {
            bump_workspace_bindings(&mut tx, scope).await?
        } else {
            None
        };
        let directories =
            load_source_directories(&mut tx, scope, sources, root_sources(&input.roots)).await?;
        let definition = definition_for(input.roots, &current.roots, &directories)?;
        if current.name == name && current.roots == definition.roots && !structural {
            tx.commit().await?;
            return Ok((current, None));
        }
        if !structural && current.roots != definition.roots {
            wake = bump_workspace_bindings(&mut tx, scope).await?;
        }
        let revision = sqlx::query_scalar(
            "UPDATE workspace_projects p SET name = $4, primary_root_id = $5, revision = revision + 1
             WHERE (p.organization_id, p.workspace_id, p.id) = ($1, $2, $3)
               AND NOT EXISTS (SELECT 1 FROM workspace_projects other
                 WHERE (other.organization_id, other.workspace_id, other.name) = ($1, $2, $4) AND other.id <> $3)
             RETURNING revision",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(name).bind(definition.primary)
            .fetch_optional(&mut *tx).await?.ok_or(AuthError::Conflict)?;
        let keep: Vec<_> = definition.roots.iter().map(|root| root.root_id).collect();
        sqlx::query("DELETE FROM workspace_project_roots WHERE (organization_id, workspace_id, project_id) = ($1, $2, $3) AND NOT (id = ANY($4))")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(keep).execute(&mut *tx).await?;
        store_roots(&mut tx, scope, id, &definition.roots).await?;
        store_mappings(&mut tx, scope, id, &definition.mappings).await?;
        if structural
            && supersede_routes(
                &mut tx,
                scope,
                RouteChange::Project {
                    project: id,
                    machine: None,
                },
            )
            .await?
        {
            wake = Some(OffsetDateTime::now_utc());
        }
        let project = WorkspaceProject {
            project_id: id,
            name: name.into(),
            revision,
            primary_root_id: definition.primary,
            roots: definition.roots,
        };
        let effects = self
            .project_event(
                &mut tx,
                scope,
                actor.into(),
                &project,
                ProjectEvent::Updated,
                ttl,
            )
            .await?;
        tx.commit().await?;
        effects.committed(scope);
        Ok((project, wake))
    }

    pub(in crate::auth::fleet) async fn set_mapping(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        project: Uuid,
        input: ProjectRootMappings,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let ttl = self
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let actor = self.project_mutation(&mut tx, session, scope).await?;
        self.check_project_machine(&mut tx, session, scope, machine.id)
            .await?;
        let project = get_project(&mut tx, scope, project).await?;
        let patches = input.roots;
        let known: HashSet<_> = project.roots.iter().map(|root| root.root_id).collect();
        if patches.is_empty() || patches.len() > known.len() {
            return Err(AuthError::Invalid);
        }
        let paths = patches
            .iter()
            .filter_map(|patch| patch.path.as_deref().map(|path| (machine.id, path)));
        let reported = load_source_directories(&mut tx, scope, [machine.id], paths).await?;
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT root_id, path FROM workspace_project_machines
            WHERE (organization_id, workspace_id, machine_id, project_id) = ($1, $2, $3, $4)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(machine.id)
        .bind(project.project_id)
        .fetch_all(&mut *tx)
        .await?;
        let mut current: HashMap<_, _> = rows.into_iter().collect();
        let mut seen = HashSet::new();
        let mut changed = Vec::new();
        let mut additions = Vec::new();
        for patch in patches {
            let id = patch.root_id;
            if !known.contains(&id) || !seen.insert(id) {
                return Err(AuthError::Invalid);
            }
            if let Some(path) = patch.path {
                check_project_path(&path)?;
                if !reported
                    .get(&machine.id)
                    .is_some_and(|paths| paths.contains_key(&path))
                {
                    return Err(AuthError::Invalid);
                }
                if current.get(&id) != Some(&path) {
                    current.insert(id, path.clone());
                    changed.push(id);
                    additions.push((machine.id, id, path));
                }
            } else if current.remove(&id).is_some() {
                changed.push(id);
            }
        }
        if changed.is_empty() {
            return Ok(None);
        }
        if current.values().collect::<HashSet<_>>().len() != current.len() {
            return Err(AuthError::Invalid);
        }
        sqlx::query("DELETE FROM workspace_project_machines WHERE (organization_id, workspace_id, machine_id, project_id) = ($1, $2, $3, $4) AND root_id = ANY($5)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(project.project_id).bind(changed)
            .execute(&mut *tx).await?;
        store_mappings(&mut tx, scope, project.project_id, &additions).await?;
        let mut wake = bump_bindings(&mut tx, machine).await?;
        if supersede_routes(
            &mut tx,
            scope,
            RouteChange::Project {
                project: project.project_id,
                machine: Some(machine.id),
            },
        )
        .await?
        {
            wake = wake.min(OffsetDateTime::now_utc());
        }
        let effects = self
            .project_event(
                &mut tx,
                scope,
                actor.into(),
                &project,
                ProjectEvent::MappingChanged,
                ttl,
            )
            .await?;
        tx.commit().await?;
        effects.committed(scope);
        Ok(Some(wake))
    }

    async fn check_project_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Uuid,
    ) -> Result<()> {
        let actor = self.fleet_read(tx, session, scope, machine).await?;
        self.authority()
            .authorizer()
            .check_dispatch_group(tx, scope, actor.principal_id, machine)
            .await?;
        Ok(())
    }

    async fn project_event(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: AuditActor,
        project: &WorkspaceProject,
        event: ProjectEvent,
        ttl: Duration,
    ) -> Result<ReplayEffects> {
        let (event_type, operation) = match event {
            ProjectEvent::Created => ("project.created", "workspace.project.create"),
            ProjectEvent::Updated => ("project.updated", "workspace.project.update"),
            ProjectEvent::MappingChanged => {
                ("project.mapping_changed", "workspace.project_mapping.set")
            }
        };
        let audit_event_id = audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            project.project_id,
            AuditOutcome::Fleet(operation),
        )
        .await?;
        let occurred_at = OffsetDateTime::now_utc();
        let (actor_kind, actor_id) = match actor {
            AuditActor::Human(human) => ("human", Some(human.account_id)),
            AuditActor::Agent(id) => ("agent", Some(id)),
            AuditActor::System => ("system", None),
        };
        let entry = events::append_with_wake(
            tx,
            scope,
            WorkspaceEventInput {
                event_id: Uuid::new_v4(),
                event_type: event_type.into(),
                resource_kind: "project".into(),
                resource_id: project.project_id,
                resource_revision: (!matches!(event, ProjectEvent::MappingChanged))
                    .then_some(project.revision),
                actor_kind: actor_kind.into(),
                actor_id,
                audit_event_id: Some(audit_event_id),
                correlation_id: None,
                causation_id: None,
                payload: serde_json::to_value(project).map_err(|_| AuthError::Internal)?,
                occurred_at,
            },
            occurred_at + ttl,
        )
        .await?;
        Ok(ReplayEffects::one(None, entry))
    }
}

enum ProjectEvent {
    Created,
    Updated,
    MappingChanged,
}

async fn get_project(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<WorkspaceProject> {
    project_definitions(db, scope, Some(id))
        .await?
        .pop()
        .ok_or(AuthError::NotFound)
}

fn machine_key(scope: WorkspaceScope, id: Uuid) -> Machine {
    Machine {
        organization_id: scope.organization_id,
        id,
    }
}

fn validate_roots(roots: &[UpdateProjectRoot]) -> Result<BTreeSet<Uuid>> {
    if roots.is_empty()
        || roots.len() > MAX_ROOTS
        || roots.iter().filter(|root| root.primary).count() != 1
    {
        return Err(AuthError::Invalid);
    }
    let mut root_ids = HashSet::new();
    let mut sources = BTreeSet::new();
    let mut paths = HashSet::new();
    for root in roots {
        match (root.root_id, root.machine_id, root.path.as_deref()) {
            (Some(id), None, None) if root_ids.insert(id) => (),
            (None, Some(machine), Some(path)) if paths.insert((machine, path)) => {
                check_project_path(path)?;
                sources.insert(machine);
            }
            _ => return Err(AuthError::Invalid),
        }
    }
    Ok(sources)
}

type Inventory = BTreeMap<Uuid, HashMap<String, String>>;

fn root_sources(roots: &[UpdateProjectRoot]) -> impl Iterator<Item = (Uuid, &str)> {
    roots
        .iter()
        .filter_map(|root| root.machine_id.zip(root.path.as_deref()))
}

// Machine credentials fence inventory replacement on the same Machine row.
async fn load_source_directories<'a>(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machines: impl IntoIterator<Item = Uuid>,
    sources: impl Iterator<Item = (Uuid, &'a str)>,
) -> Result<Inventory> {
    for machine in machines {
        if lock_machine(db, machine_key(scope, machine)).await?.kind
            != MachineKind::LocalDaemon.as_str()
        {
            return Err(denied());
        }
    }
    let (machines, paths): (Vec<_>, Vec<_>) = sources.unzip();
    let mut inventory = Inventory::new();
    if machines.is_empty() {
        return Ok(inventory);
    }
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT d.machine_id,d.path,d.name FROM unnest($2::uuid[],$3::text[]) AS source(machine_id,path)
         JOIN machine_project_directories d ON (d.organization_id,d.machine_id,d.path)=($1,source.machine_id,source.path)",
    )
    .bind(scope.organization_id)
    .bind(machines)
    .bind(paths)
    .fetch_all(db)
    .await?;
    for (machine, path, name) in rows {
        inventory.entry(machine).or_default().insert(path, name);
    }
    Ok(inventory)
}

fn definition_for(
    inputs: Vec<UpdateProjectRoot>,
    previous: &[ProjectRoot],
    directories: &Inventory,
) -> Result<Definition> {
    let mut primary = Uuid::nil();
    let mut roots = Vec::with_capacity(inputs.len());
    let mut mappings = Vec::new();
    let mut names = HashSet::new();
    let previous: HashMap<_, _> = previous.iter().map(|root| (root.root_id, root)).collect();
    let mut default_names = Vec::new();
    for input in inputs {
        let (id, match_name, previous_name) = if let Some(id) = input.root_id {
            let root = previous.get(&id).ok_or(AuthError::Invalid)?;
            (
                id,
                root.match_name.clone(),
                Some(root.logical_name.as_str()),
            )
        } else {
            let machine = input.machine_id.ok_or(AuthError::Invalid)?;
            let path = input.path.ok_or(AuthError::Invalid)?;
            let name = directories
                .get(&machine)
                .and_then(|paths| paths.get(&path))
                .ok_or(AuthError::Invalid)?
                .clone();
            let id = Uuid::new_v4();
            mappings.push((machine, id, path));
            (id, name, None)
        };
        if input.primary {
            primary = id;
        }
        let logical_name = if let Some(name) = input
            .logical_name
            .as_deref()
            .map(str::trim)
            .or(previous_name)
        {
            check_text(name, 128, false)?;
            if !names.insert(name.to_owned()) {
                return Err(AuthError::Invalid);
            }
            name.to_owned()
        } else {
            default_names.push(roots.len());
            String::new()
        };
        roots.push(ProjectRoot {
            root_id: id,
            logical_name,
            match_name,
        });
    }
    for index in default_names {
        let root = &mut roots[index];
        let base = root.match_name.trim();
        let mut candidate = base.to_owned();
        let mut number = 2;
        while !names.insert(candidate.clone()) {
            let suffix = format!(" ({number})");
            let stem: String = base.chars().take(128 - suffix.len()).collect();
            candidate = format!("{stem}{suffix}");
            number += 1;
        }
        root.logical_name = candidate;
    }
    Ok(Definition {
        primary,
        roots,
        mappings,
    })
}

async fn store_roots(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
    roots: &[ProjectRoot],
) -> Result<()> {
    let ids: Vec<_> = roots.iter().map(|root| root.root_id).collect();
    let names: Vec<_> = roots
        .iter()
        .map(|root| root.logical_name.as_str())
        .collect();
    let matches: Vec<_> = roots.iter().map(|root| root.match_name.as_str()).collect();
    sqlx::query("INSERT INTO workspace_project_roots (organization_id, workspace_id, project_id, id, logical_name, match_name, position)
        SELECT $1, $2, $3, id, logical_name, match_name, (position - 1)::smallint
        FROM unnest($4::uuid[], $5::text[], $6::text[]) WITH ORDINALITY AS r(id, logical_name, match_name, position)
        ON CONFLICT (organization_id, workspace_id, project_id, id) DO UPDATE SET
           logical_name = EXCLUDED.logical_name, position = EXCLUDED.position")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(ids).bind(names).bind(matches)
        .execute(db).await?;
    Ok(())
}

async fn store_mappings(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    project: Uuid,
    mappings: &[Mapping],
) -> Result<()> {
    if mappings.is_empty() {
        return Ok(());
    }
    let machines: Vec<_> = mappings.iter().map(|(machine, _, _)| *machine).collect();
    let roots: Vec<_> = mappings.iter().map(|(_, root, _)| *root).collect();
    let paths: Vec<_> = mappings.iter().map(|(_, _, path)| path.as_str()).collect();
    let result = sqlx::query("INSERT INTO workspace_project_machines (organization_id, workspace_id, project_id, machine_id, root_id, path)
        SELECT $1, $2, $3, machine_id, root_id, path FROM unnest($4::uuid[], $5::uuid[], $6::text[]) AS m(machine_id, root_id, path)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(project).bind(machines).bind(roots).bind(paths)
        .execute(db).await;
    match result {
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => Err(AuthError::Invalid),
        result => Ok(result.map(|_| ())?),
    }
}
