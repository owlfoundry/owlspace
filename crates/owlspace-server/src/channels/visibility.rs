use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use crate::authority::{
    Authorizer, WorkspaceAction, WorkspaceAdmission, WorkspaceScope, workspace_authority_sql,
};

#[derive(Clone, Copy)]
pub(crate) struct Reader {
    pub id: Uuid,
    pub kind: &'static str,
    pub managed: bool,
    pub discussion: Option<(Uuid, i64)>,
    pub interactive_account: Option<Uuid>,
    pub managed_authorizer: Option<(Option<Uuid>, Option<Uuid>)>,
}

impl Reader {
    /// Construct only after admitting this caller for Workspace Read in the same snapshot.
    pub(crate) fn human(id: Uuid, admission: WorkspaceAdmission) -> Self {
        let kind = if admission.administrator() {
            "admin"
        } else if admission.viewer() {
            "viewer"
        } else {
            "human"
        };
        Self {
            id,
            kind,
            managed: false,
            discussion: None,
            interactive_account: None,
            managed_authorizer: None,
        }
    }

    pub(crate) const fn agent(id: Uuid) -> Self {
        Self {
            id,
            kind: "agent",
            managed: false,
            discussion: None,
            interactive_account: None,
            managed_authorizer: None,
        }
    }

    pub(crate) fn managed(access: crate::dispatch::ToolAccess) -> Self {
        Self {
            managed: true,
            discussion: access.discussion,
            interactive_account: access.interactive_account,
            managed_authorizer: Some(access.authorizer),
            ..Self::agent(access.agent)
        }
    }

    pub(crate) fn scoped_sql(channel: &str, id: &str, kind: &str, first: u32) -> String {
        let base = read_sql(channel, id, kind);
        let anchor = first + 1;
        let epoch = first + 2;
        format!(
            "({base} AND (NOT ${first}::bool OR {channel}.kind='public' OR
              ({channel}.id=${anchor}::uuid AND {channel}.thread_epoch=${epoch}::bigint)))"
        )
    }

    pub(super) fn is_viewer(self) -> bool {
        self.kind == "viewer"
    }

    pub(super) fn is_admin(self) -> bool {
        self.kind == "admin"
    }

    pub(super) fn account(self) -> Option<Uuid> {
        (self.kind != "agent").then_some(self.id)
    }

    pub(super) fn participant(self) -> super::Participant {
        self.account().map_or(
            super::Participant::Agent(self.id),
            super::Participant::Human,
        )
    }

    pub(super) fn agent_id(self) -> Option<Uuid> {
        (self.kind == "agent").then_some(self.id)
    }
}

/// Channel ACL for already-admitted Workspace readers. SQL fragments are internal constants
/// or bind references, never caller input. Use the same predicate for direct and derived reads.
pub(crate) fn read_sql(channel: &str, id: &str, kind: &str) -> String {
    format!(
        "({channel}.kind = 'public'
        OR ({channel}.kind = 'private' AND ({kind}::text = 'admin' OR EXISTS (
            SELECT 1 FROM channel_members cm
            WHERE (cm.organization_id, cm.workspace_id, cm.channel_id) =
                  ({channel}.organization_id, {channel}.workspace_id, {channel}.id)
            AND (({kind}::text = 'agent' AND cm.agent_id = {id}::uuid)
                OR ({kind}::text <> 'agent' AND cm.account_id = {id}::uuid)))))
        OR ({channel}.kind = 'dm' AND (
            ({kind}::text IN ('admin', 'human') AND {channel}.dm_user_account_id = {id}::uuid)
            OR ({kind}::text = 'agent' AND {channel}.dm_agent_id = {id}::uuid)))
        OR ({channel}.kind = 'human_dm' AND {kind}::text IN ('admin', 'human', 'viewer')
            AND {id}::uuid IN ({channel}.human_low_account_id, {channel}.human_high_account_id)))"
    )
}

pub(super) async fn mcp_digest(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: Reader,
) -> Result<Vec<u8>, sqlx::Error> {
    let predicate = Reader::scoped_sql("c", "$3", "$4", 5);
    sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT sha256(convert_to(COALESCE(string_agg(c.id::text, '' ORDER BY c.id), ''), 'UTF8'))
         FROM channels c WHERE (c.organization_id, c.workspace_id) = ($1, $2)
           AND {predicate}"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(reader.id)
    .bind(reader.kind)
    .bind(reader.managed)
    .bind(reader.discussion.map(|(channel, _)| channel))
    .bind(reader.discussion.map(|(_, epoch)| epoch))
    .fetch_one(db)
    .await
}

/// Apply central Workspace admission to candidate accounts, then the shared Channel ACL.
/// Call on a read snapshot or within a mutation holding the Workspace authority lock.
pub(crate) async fn visible_humans(
    db: &mut PgConnection,
    authorizer: Authorizer,
    scope: WorkspaceScope,
    channel: Uuid,
    accounts: &[Uuid],
) -> Result<Vec<Uuid>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Admission {
        id: Uuid,
        #[sqlx(flatten)]
        workspace: WorkspaceAdmission,
    }
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<Admission> = sqlx::query_as(concat!(
        "SELECT ids.id, facts.* FROM unnest($3::uuid[]) AS ids(id) CROSS JOIN LATERAL (",
        workspace_authority_sql!("ids.id", "$4"),
        ") facts"
    ))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(accounts)
    .bind(authorizer.single_organization())
    .fetch_all(&mut *db)
    .await?;
    let (ids, kinds): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .filter(|r| r.workspace.authorize(r.id, WorkspaceAction::Read).is_ok())
        .map(|r| (r.id, Reader::human(r.id, r.workspace).kind))
        .unzip();
    let visible = read_sql("c", "reader.id", "reader.kind");
    sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT reader.id FROM channels c CROSS JOIN unnest($4::uuid[], $5::text[]) AS reader(id, kind)
         WHERE (c.organization_id, c.workspace_id, c.id) = ($1, $2, $3) AND {visible}"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(ids)
    .bind(kinds)
    .fetch_all(db)
    .await
}

pub(super) const DM_AGENT_COLUMNS: &str = "a.name AS dm_agent_name,
    CASE WHEN a.id IS NOT NULL THEN a.removed_at IS NOT NULL END AS dm_agent_removed";
pub(super) const DM_AGENT_JOIN: &str =
    "LEFT JOIN agents a ON (a.organization_id, a.workspace_id, a.id) =
    (c.organization_id, c.workspace_id, c.dm_agent_id)";

pub(super) async fn load(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    reader: Reader,
) -> super::Result<super::Channel> {
    let predicate = Reader::scoped_sql("c", "$4", "$5", 6);
    sqlx::query_as(AssertSqlSafe(format!(
        "SELECT c.*, {DM_AGENT_COLUMNS} FROM channels c {DM_AGENT_JOIN}
         WHERE (c.organization_id, c.workspace_id, c.id) = ($1, $2, $3) AND {predicate}"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(reader.id)
    .bind(reader.kind)
    .bind(reader.managed)
    .bind(reader.discussion.map(|(channel, _)| channel))
    .bind(reader.discussion.map(|(_, epoch)| epoch))
    .fetch_optional(db)
    .await?
    .ok_or(super::ChannelError::NotFound)
}

/// A write-only Agent can address a known public Channel without gaining read authority.
pub(super) async fn public_write(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
) -> super::Result<super::Channel> {
    sqlx::query_as("SELECT * FROM channels WHERE (organization_id, workspace_id, id) = ($1, $2, $3) AND kind = 'public'")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).fetch_optional(db).await?
        .ok_or(super::ChannelError::NotFound)
}
