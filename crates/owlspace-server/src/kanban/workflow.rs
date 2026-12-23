use std::collections::BTreeSet;

use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::authority::{
    AuthorityError, DispatchAction, HumanCaller, WorkspaceAction, WorkspaceScope,
};

use super::{
    Assignment, Card, Category, KanbanError, Operation, Result, Selection, boards::Column,
};

/// Poison old work fences without moving Cards or issuing a replacement fence to an executor.
/// The caller holds the Workspace authority lock.
pub(crate) async fn fence_direct_account_claims(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE work_claims wc SET run_fence=gen_random_uuid()
        FROM agents a
        WHERE (wc.organization_id,wc.workspace_id) = ($1,$2) AND wc.closed_at IS NULL
        AND (a.organization_id,a.workspace_id,a.id)=(wc.organization_id,wc.workspace_id,wc.agent_id)
        AND ($3 IN (a.owner_account_id,wc.authorizer_account_id)
            OR EXISTS (SELECT 1 FROM agents actor
                WHERE (actor.organization_id,actor.workspace_id,actor.id)=(wc.organization_id,wc.workspace_id,wc.authorizer_principal_id)
                AND actor.owner_account_id=$3)
            OR EXISTS (SELECT 1 FROM principals p JOIN members m
                ON (p.organization_id,p.workspace_id,p.member_id)=(m.organization_id,m.workspace_id,m.id)
                WHERE (p.organization_id,p.workspace_id,p.id)=(wc.organization_id,wc.workspace_id,wc.authorizer_principal_id)
                AND m.account_id=$3))
        AND NOT EXISTS (SELECT 1 FROM deliveries d WHERE (d.organization_id,d.workspace_id,d.card_id,d.work_claim_id)=
             (wc.organization_id,wc.workspace_id,wc.card_id,wc.id))")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(account).execute(db).await?;
    Ok(())
}

impl Operation<'_, '_> {
    pub(super) async fn move_workflow(
        &mut self,
        card: &mut Card,
        target: Column,
        position: i64,
    ) -> Result<()> {
        let from = card.category;
        let to = target.category;
        if !ordinary_transition(from, to) {
            return Err(KanbanError::Invalid("invalid Card category transition"));
        }
        if (card.board_id, card.column_id, card.position) == (target.board_id, target.id, position)
        {
            return Ok(());
        }
        let entered_ready =
            to == Category::Ready && (from != to || card.board_id != target.board_id);
        if from == Category::Blocked
            && entered_ready
            && !self.prerequisites_met(card.id, None).await?
        {
            return Err(KanbanError::Invalid("prerequisites are not satisfied"));
        }
        let movement = self.move_to(card, target, position, entered_ready).await?;
        let mut summary = json!({"location": movement});
        let operation = if from == to {
            "moved"
        } else if from.terminal() {
            "reopened"
        } else {
            "moved"
        };
        if from == Category::Active && to != from {
            summary["closed_claim_id"] = json!(self.close_claim(card.id, "left_active").await?);
        }
        if from == Category::Blocked && to != from {
            summary["gate_id"] = json!(self.close_gate(card.id, None, None).await?);
        }
        let event = self.activity(card, operation, summary).await?;
        if from != to && matches!(to, Category::Review | Category::Done) {
            self.followers(
                card.id,
                if to == Category::Review {
                    "card_review"
                } else {
                    "card_done"
                },
                event,
                None,
            )
            .await?;
        } else if from.terminal() && from != to {
            self.followers(card.id, "card_reopened", event, None)
                .await?;
        }
        if entered_ready && self.prerequisites_met(card.id, None).await? {
            self.became_eligible(card).await?;
        }
        if from.terminal() != to.terminal() {
            self.prerequisite_transition(card, from).await?;
        }
        Ok(())
    }

    pub(super) async fn check_fence(&mut self, card: Uuid, fence: Uuid) -> Result<()> {
        let agent = self.actor.agent().ok_or(KanbanError::RunFence)?;
        let current: Option<Uuid> = sqlx::query_scalar("SELECT wc.run_fence FROM work_claims wc JOIN cards c
            ON (c.organization_id,c.workspace_id,c.id)=(wc.organization_id,wc.workspace_id,wc.card_id)
            WHERE (wc.organization_id,wc.workspace_id,wc.card_id,wc.agent_id)=($1,$2,$3,$4) AND wc.closed_at IS NULL
            AND c.execution_agent_id=wc.agent_id
            AND NOT EXISTS (SELECT 1 FROM deliveries d WHERE (d.organization_id,d.workspace_id,d.card_id,d.work_claim_id)=
                (wc.organization_id,wc.workspace_id,wc.card_id,wc.id) AND d.work_claim_id IS NOT NULL
                AND (d.state<>'claimed' OR d.lease_until<=clock_timestamp() OR d.claim_generation IS NULL
                    OR d.eligibility_generation IS DISTINCT FROM c.eligibility_generation OR d.target_agent_id<>wc.agent_id))")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).bind(agent)
            .fetch_optional(&mut **self.tx).await?;
        if current != Some(fence) {
            return Err(KanbanError::RunFence);
        }
        Ok(())
    }

    pub(super) async fn claim_card(
        &mut self,
        card: &mut Card,
        requested: Option<Uuid>,
    ) -> Result<Uuid> {
        self.claim_card_as(card, requested, None)
            .await
            .map(|(_, fence)| fence)
    }

    pub(super) async fn claim_card_as(
        &mut self,
        card: &mut Card,
        requested: Option<Uuid>,
        selection: Option<(Option<Uuid>, Option<Uuid>)>,
    ) -> Result<(Uuid, Uuid)> {
        let agent = match self.actor.agent() {
            Some(agent) if requested.is_none() || requested == Some(agent) => agent,
            Some(_) => return Err(AuthorityError::Denied.into()),
            None => requested.ok_or(KanbanError::Invalid(
                "human claim requires a claimant Agent",
            ))?,
        };
        if !matches!(card.category, Category::Ready | Category::Review) {
            return Err(KanbanError::Invalid("work claims require ready or review"));
        }
        if !self.prerequisites_met(card.id, None).await? {
            return Err(KanbanError::Invalid("prerequisites are not satisfied"));
        }
        let reserved_by_other: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM deliveries
            WHERE (organization_id,workspace_id,card_id,eligibility_generation)=($1,$2,$3,$4) AND purpose='work'
            AND state IN ('pending','offered','receipted','claimed') AND target_agent_id<>$5)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card.id).bind(card.eligibility_generation)
            .bind(agent).fetch_one(&mut **self.tx).await?;
        if reserved_by_other {
            return Err(KanbanError::Invalid("Card is reserved for another Agent"));
        }
        let (owner, machine_id): (Uuid, Uuid) = sqlx::query_as("SELECT a.owner_account_id, a.machine_id FROM agents a JOIN workspace_machines w
            ON (w.organization_id,w.workspace_id,w.machine_id)=(a.organization_id,a.workspace_id,a.machine_id)
            WHERE (a.organization_id,a.workspace_id,a.id)=($1,$2,$3) AND a.removed_at IS NULL AND w.detached_at IS NULL
            AND a.ownership_mode='owner_bound' AND 'work'=ANY(a.delivery_purposes) AND 'write'=ANY(a.permissions)
            AND EXISTS (SELECT 1 FROM agent_credentials c WHERE
                (c.organization_id,c.workspace_id,c.agent_id,c.credential_version)=(a.organization_id,a.workspace_id,a.id,a.credential_version)
                AND c.revoked_at IS NULL)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(agent).fetch_optional(&mut **self.tx).await?
            .ok_or(KanbanError::Invalid("claimant must be an available Agent with work support"))?;
        if let Some(account_id) = self.actor.human {
            // The caller (including a scoped PAT) already passed Workspace Write.
            self.authz
                .dispatch_locked(
                    self.tx,
                    HumanCaller { account_id },
                    self.scope,
                    DispatchAction {
                        machine_id,
                        agent_id: Some(agent),
                    },
                )
                .await?;
        } else {
            self.authz
                .agent_owner(self.tx, self.scope, owner, WorkspaceAction::Write)
                .await?;
        }
        let added = self.add_assignee(card.id, agent).await?;
        let previous_agent = card.execution_agent_id;
        let (account, principal) = if let Some(selection) = selection {
            selection
        } else {
            self.set_execution(card, Some(agent));
            (self.actor.account, self.actor.principal)
        };
        let target = self.default_column(card.board_id, Category::Active).await?;
        let position = self.next_position(target).await?;
        let movement = self
            .move_to(card, target, position, previous_agent != Some(agent))
            .await?;
        let claim = Uuid::new_v4();
        let fence = Uuid::new_v4();
        sqlx::query("INSERT INTO work_claims (organization_id,workspace_id,card_id,id,agent_id,
            authorizer_account_id,authorizer_principal_id,run_fence) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card.id).bind(claim).bind(agent)
            .bind(account).bind(principal).bind(fence).execute(&mut **self.tx).await?;
        let event = self.activity(card, "claimed", json!({"location": movement, "claim_id": claim, "assignee_added": added.then_some(agent),
            "execution_agent_id": {"from": previous_agent, "to": agent}})).await?;
        if added || previous_agent != Some(agent) {
            self.followers(card.id, "card_assignment", event, None)
                .await?;
        }
        Ok((claim, fence))
    }

    pub(super) async fn close_claim(&mut self, card: Uuid, reason: &str) -> Result<Uuid> {
        sqlx::query_scalar("UPDATE work_claims SET closed_at=clock_timestamp(),close_reason=$4
            WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) AND closed_at IS NULL RETURNING id")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).bind(reason)
            .fetch_optional(&mut **self.tx).await?.ok_or(KanbanError::RunFence)
    }

    pub(super) async fn assignee_ids(&mut self, card: Uuid) -> Result<BTreeSet<Uuid>> {
        let ids = sqlx::query_scalar(
            "SELECT principal_id FROM card_assignees
            WHERE (organization_id,workspace_id,card_id)=($1,$2,$3)",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(card)
        .fetch_all(&mut **self.tx)
        .await?;
        Ok(ids.into_iter().collect())
    }

    pub(super) async fn assign_card(
        &mut self,
        card: &mut Card,
        assignment: Assignment,
    ) -> Result<()> {
        let add: BTreeSet<_> = assignment.add.into_iter().collect();
        let remove: BTreeSet<_> = assignment.remove.into_iter().collect();
        if !add.is_disjoint(&remove) {
            return Err(KanbanError::Invalid(
                "cannot add and remove the same assignee",
            ));
        }
        let mut added = Vec::new();
        let mut added_agents = Vec::new();
        for principal in add {
            let (agent, account): (Option<Uuid>, Option<Uuid>) = sqlx::query_as("SELECT a.id,m.account_id FROM principals p
                LEFT JOIN agents a ON (a.organization_id,a.workspace_id,a.id)=(p.organization_id,p.workspace_id,p.agent_id) AND a.removed_at IS NULL
                LEFT JOIN members m ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id) AND m.active
                WHERE (p.organization_id,p.workspace_id,p.id)=($1,$2,$3) AND (a.id IS NOT NULL OR m.id IS NOT NULL)")
                .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(principal).fetch_optional(&mut **self.tx).await?.ok_or(KanbanError::NotFound)?;
            if self.add_assignee(card.id, principal).await? {
                added.push(principal);
                added_agents.extend(agent);
                if let Some(account) = account {
                    self.subscribe(card.id, account).await?;
                }
            }
        }
        let before = card.execution_agent_id;
        let after = match assignment.execution {
            Selection::Select(agent) => {
                if remove.contains(&agent) || !self.assigned_agent(card.id, agent).await? {
                    return Err(KanbanError::Invalid(
                        "execution Agent must be a current Agent assignee",
                    ));
                }
                Some(agent)
            }
            Selection::Clear => None,
            Selection::Keep => match before {
                Some(agent) => (!remove.contains(&agent)).then_some(agent),
                None => self.sole_new_agent(card.id, &remove, &added_agents).await?,
            },
        };
        let changed = before != after;
        if let (Some(access), Some(target)) = (self.actor.managed_access, after)
            && (changed || matches!(assignment.execution, Selection::Select(_)))
        {
            crate::dispatch::require_managed_work_target(
                self.tx, self.authz, self.scope, access, target,
            )
            .await?;
        }
        let entered_ready = changed && card.category == Category::Active;
        let mut summary = json!({});
        if changed {
            self.set_execution(card, after);
            summary["execution_agent_id"] = json!({"from": before, "to": after});
            // Save the new selection before removing any assignee it used to reference.
            if entered_ready {
                let target = self.default_column(card.board_id, Category::Ready).await?;
                let position = self.next_position(target).await?;
                summary["location"] = self.move_to(card, target, position, true).await?;
                summary["closed_claim_id"] =
                    json!(self.close_claim(card.id, "execution_agent_changed").await?);
            } else {
                self.save_card(card, true).await?;
            }
        }
        let removed: Vec<Uuid> = sqlx::query_scalar("DELETE FROM card_assignees
            WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) AND principal_id=ANY($4) RETURNING principal_id")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card.id)
            .bind(remove.into_iter().collect::<Vec<_>>()).fetch_all(&mut **self.tx).await?;
        if !changed && added.is_empty() && removed.is_empty() {
            return Ok(());
        }
        if !changed {
            self.save_card(card, false).await?;
        }
        summary["added"] = json!(added);
        summary["removed"] = json!(removed);
        let event = self.activity(card, "assignment_changed", summary).await?;
        self.followers(card.id, "card_assignment", event, None)
            .await?;
        if changed
            && (after.is_some() || entered_ready)
            && card.category == Category::Ready
            && self.prerequisites_met(card.id, None).await?
        {
            self.became_eligible(card).await?;
        }
        Ok(())
    }

    async fn sole_new_agent(
        &mut self,
        card: Uuid,
        removed: &BTreeSet<Uuid>,
        added: &[Uuid],
    ) -> Result<Option<Uuid>> {
        let [new] = added else {
            return Ok(None);
        };
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM card_assignees ca JOIN principals p
            ON (p.organization_id,p.workspace_id,p.id)=(ca.organization_id,ca.workspace_id,ca.principal_id)
            WHERE (ca.organization_id,ca.workspace_id,ca.card_id)=($1,$2,$3) AND p.kind='agent' AND NOT (p.id=ANY($4))")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card)
            .bind(removed.iter().copied().collect::<Vec<_>>()).fetch_one(&mut **self.tx).await?;
        Ok((count == 1).then_some(*new))
    }

    pub(super) async fn add_assignee(&mut self, card: Uuid, principal: Uuid) -> Result<bool> {
        let result = sqlx::query(
            "INSERT INTO card_assignees (organization_id,workspace_id,card_id,principal_id)
            VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(card)
        .bind(principal)
        .execute(&mut **self.tx)
        .await?;
        Ok(result.rows_affected() != 0)
    }

    async fn assigned_agent(&mut self, card: Uuid, agent: Uuid) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM card_assignees ca JOIN agents a
            ON (a.organization_id,a.workspace_id,a.id)=(ca.organization_id,ca.workspace_id,ca.principal_id)
            WHERE (ca.organization_id,ca.workspace_id,ca.card_id,ca.principal_id)=($1,$2,$3,$4) AND a.removed_at IS NULL)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).bind(agent).fetch_one(&mut **self.tx).await?)
    }

    pub(super) fn set_execution(&self, card: &mut Card, agent: Option<Uuid>) {
        card.execution_agent_id = agent;
        let identity = self.actor.initiator().authority();
        card.execution_authorizer_account_id = agent.and(identity.account);
        card.execution_authorizer_principal_id = agent.and(identity.principal);
    }

    pub(super) async fn open_gate(&mut self, card: &mut Card, reason: &str) -> Result<Uuid> {
        let reason = reason.trim();
        if !matches!(
            card.category,
            Category::Ready | Category::Active | Category::Review
        ) || reason.is_empty()
        {
            return Err(KanbanError::Invalid(
                "opening a gate requires ready, active, or review and a reason",
            ));
        }
        let from = card.category;
        let target = self
            .default_column(card.board_id, Category::Blocked)
            .await?;
        let position = self.next_position(target).await?;
        let movement = self.move_to(card, target, position, false).await?;
        let claim = if from == Category::Active {
            Some(self.close_claim(card.id, "blocking_gate_opened").await?)
        } else {
            None
        };
        let gate = Uuid::new_v4();
        sqlx::query("INSERT INTO blocking_gates (organization_id,workspace_id,card_id,id,opener_account_id,opener_principal_id,reason,system_opened)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card.id).bind(gate)
            .bind(self.actor.account).bind(self.actor.principal).bind(reason).bind(matches!(self.actor.kind, super::ActorKind::System)).execute(&mut **self.tx).await?;
        self.activity(
            card,
            "gate_opened",
            json!({"location": movement, "gate_id": gate, "closed_claim_id": claim}),
        )
        .await?;
        self.gate_notices(card.id, gate).await?;
        Ok(gate)
    }

    pub(super) async fn resolve_gate(
        &mut self,
        card: &mut Card,
        expected: Option<Uuid>,
        to: Category,
        note: Option<&str>,
    ) -> Result<()> {
        if card.category != Category::Blocked
            || !matches!(
                to,
                Category::Ready | Category::Backlog | Category::Cancelled
            )
        {
            return Err(KanbanError::Invalid(
                "invalid blocking gate resolution destination",
            ));
        }
        let ready = to == Category::Ready;
        if ready && !self.prerequisites_met(card.id, None).await? {
            return Err(KanbanError::Invalid("prerequisites are not satisfied"));
        }
        let target = self.default_column(card.board_id, to).await?;
        let position = self.next_position(target).await?;
        let movement = self.move_to(card, target, position, ready).await?;
        let gate = self.close_gate(card.id, expected, note).await?;
        self.activity(
            card,
            "gate_resolved",
            json!({"location": movement, "gate_id": gate, "resolution_note": note}),
        )
        .await?;
        if ready {
            self.became_eligible(card).await?;
        }
        if to.terminal() {
            self.prerequisite_transition(card, Category::Blocked)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn close_gate(
        &mut self,
        card: Uuid,
        expected: Option<Uuid>,
        note: Option<&str>,
    ) -> Result<Uuid> {
        let gate = sqlx::query_scalar("UPDATE blocking_gates SET resolved_at=clock_timestamp(),
            resolver_account_id=$4,resolver_principal_id=$5,resolution_note=$6
            WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) AND resolved_at IS NULL AND ($7::uuid IS NULL OR id=$7) RETURNING id")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card)
            .bind(self.actor.account).bind(self.actor.principal).bind(note).bind(expected)
            .fetch_optional(&mut **self.tx).await?.ok_or(KanbanError::GateFence)?;
        self.resolved.push(gate);
        Ok(gate)
    }

    pub(super) async fn dependency_target(
        &mut self,
        card: Uuid,
        reference: super::links::CardReference,
    ) -> Result<Uuid> {
        let (id, number) = reference.lookup();
        let edge = sqlx::query_scalar("SELECT p.id FROM card_dependencies d JOIN cards p
            ON (p.organization_id,p.workspace_id,p.id)=(d.organization_id,d.workspace_id,d.prerequisite_id)
            WHERE (d.organization_id,d.workspace_id,d.card_id)=($1,$2,$3)
              AND (p.id=$4 OR p.card_number=$5)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card)
            .bind(id).bind(number).fetch_optional(&mut **self.tx).await?;
        match edge {
            Some(id) => Ok(id),
            // Keep deletion idempotent for live prerequisites. Archived Cards resolve only via the edge.
            None => Ok(super::find_card(self.tx, self.scope, reference).await?.id),
        }
    }

    pub(super) async fn change_dependency(
        &mut self,
        card: &mut Card,
        prerequisite: Uuid,
        add: bool,
    ) -> Result<()> {
        if add {
            if card.id == prerequisite {
                return Err(KanbanError::Invalid("prerequisite cycle"));
            }
            self.card(prerequisite).await?;
            let cycle: bool = sqlx::query_scalar("WITH RECURSIVE reachable(id) AS (
                SELECT $3::uuid UNION SELECT d.prerequisite_id FROM reachable r JOIN card_dependencies d ON d.card_id=r.id
                WHERE (d.organization_id,d.workspace_id)=($1,$2)) SELECT EXISTS (SELECT 1 FROM reachable WHERE id=$4)")
                .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(prerequisite).bind(card.id)
                .fetch_one(&mut **self.tx).await?;
            if cycle {
                return Err(KanbanError::Invalid("prerequisite cycle"));
            }
        }
        let ready = card.category == Category::Ready;
        let before = ready && self.prerequisites_met(card.id, None).await?;
        let query = if add {
            "INSERT INTO card_dependencies (organization_id,workspace_id,card_id,prerequisite_id)
            VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM card_dependencies
            WHERE (organization_id,workspace_id,card_id,prerequisite_id)=($1,$2,$3,$4)"
        };
        let result = sqlx::query(query)
            .bind(self.scope.organization_id)
            .bind(self.scope.workspace_id)
            .bind(card.id)
            .bind(prerequisite)
            .execute(&mut **self.tx)
            .await?;
        if result.rows_affected() == 0 {
            return Ok(());
        }
        let after = ready && self.prerequisites_met(card.id, None).await?;
        self.save_card(card, before != after).await?;
        self.activity(
            card,
            if add {
                "prerequisite_added"
            } else {
                "prerequisite_removed"
            },
            json!({"prerequisite_id": prerequisite}),
        )
        .await?;
        if !before && after {
            self.became_eligible(card).await?;
        }
        Ok(())
    }

    async fn prerequisite_transition(&mut self, prerequisite: &Card, from: Category) -> Result<()> {
        let downstream: Vec<Uuid> = sqlx::query_scalar("SELECT c.id FROM card_dependencies d JOIN cards c
            ON (c.organization_id,c.workspace_id,c.id)=(d.organization_id,d.workspace_id,d.card_id)
            JOIN columns k ON (k.organization_id,k.workspace_id,k.board_id,k.id)=(c.organization_id,c.workspace_id,c.board_id,c.column_id)
            JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=(c.organization_id,c.workspace_id,c.board_id)
            WHERE (d.organization_id,d.workspace_id,d.prerequisite_id)=($1,$2,$3) AND c.archived_at IS NULL
            AND k.archived_at IS NULL AND b.archived_at IS NULL AND k.category IN ('ready','active','review') ORDER BY c.id")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(prerequisite.id).fetch_all(&mut **self.tx).await?;
        for id in downstream {
            let mut card = self.card(id).await?;
            let reopened = from.terminal();
            let summary = json!({"prerequisite_id": prerequisite.id, "from": from.name(), "to": prerequisite.category.name()});
            if card.category == Category::Ready
                && self.prerequisites_met(id, Some(prerequisite.id)).await?
            {
                self.save_card(&mut card, true).await?;
                self.activity(
                    &card,
                    if reopened {
                        "prerequisites_unsatisfied"
                    } else {
                        "prerequisites_satisfied"
                    },
                    summary,
                )
                .await?;
                if !reopened {
                    self.became_eligible(&card).await?;
                }
            } else if reopened && matches!(card.category, Category::Active | Category::Review) {
                let event = self
                    .activity(&card, "prerequisite_reopened", summary)
                    .await?;
                // Each affected Card has its own visible event; the root action still
                // correlates all projections, including the prerequisite's own notice.
                self.followers(id, "prerequisite_reopened", event, None)
                    .await?;
            }
        }
        Ok(())
    }

    pub(super) async fn prerequisites_met(
        &mut self,
        card: Uuid,
        except: Option<Uuid>,
    ) -> Result<bool> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT NOT EXISTS ({UNSATISFIED_PREREQUISITES}
            AND (d.organization_id,d.workspace_id,d.card_id)=($1,$2,$3) AND d.prerequisite_id IS DISTINCT FROM $4)")))
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).bind(except).fetch_one(&mut **self.tx).await?)
    }

    pub(super) async fn has_live_dependents(&mut self, card: Uuid) -> Result<bool> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM cards c WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3) AND {LIVE_DEPENDENTS})"
        )))
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).fetch_one(&mut **self.tx).await?)
    }

    pub(super) async fn move_dependents(
        &mut self,
        card: Uuid,
        to: super::Location,
    ) -> Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar(concat!("SELECT d.card_id FROM cards c JOIN card_dependencies d
            ON (d.organization_id,d.workspace_id,d.prerequisite_id)=(c.organization_id,c.workspace_id,c.id)
            WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3) AND ", super::terminal_crossing!("$4", "$5")))
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card)
            .bind(to.board.id).bind(to.column.id).fetch_all(&mut **self.tx).await?)
    }

    pub(super) async fn adjacent_cards(&mut self, card: Uuid) -> Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar("SELECT prerequisite_id FROM card_dependencies
            WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) UNION SELECT card_id FROM card_dependencies
            WHERE (organization_id,workspace_id,prerequisite_id)=($1,$2,$3)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).fetch_all(&mut **self.tx).await?)
    }
}

pub(crate) const UNSATISFIED_PREREQUISITES: &str = "SELECT 1 FROM card_dependencies d
    JOIN cards prerequisite ON (prerequisite.organization_id,prerequisite.workspace_id,prerequisite.id)=(d.organization_id,d.workspace_id,d.prerequisite_id)
    JOIN columns pk ON (pk.organization_id,pk.workspace_id,pk.board_id,pk.id)=(prerequisite.organization_id,prerequisite.workspace_id,prerequisite.board_id,prerequisite.column_id)
    WHERE (prerequisite.archived_at IS NOT NULL OR pk.category NOT IN ('done','cancelled'))";

pub(super) const LIVE_DEPENDENTS: &str = "EXISTS (
    SELECT 1 FROM card_dependencies d
    JOIN cards child ON (child.organization_id,child.workspace_id,child.id)=(d.organization_id,d.workspace_id,d.card_id)
    JOIN columns col ON (col.organization_id,col.workspace_id,col.board_id,col.id)
        =(child.organization_id,child.workspace_id,child.board_id,child.column_id)
    WHERE (d.organization_id,d.workspace_id,d.prerequisite_id)=(c.organization_id,c.workspace_id,c.id)
      AND child.archived_at IS NULL AND col.category NOT IN ('done','cancelled')
)";

const fn ordinary_transition(from: Category, to: Category) -> bool {
    use Category::{Active, Backlog, Blocked, Cancelled, Done, Ready, Review};
    if from as u8 == to as u8 {
        return true;
    }
    matches!(
        (from, to),
        (Backlog | Active | Review | Blocked, Ready | Cancelled)
            | (Ready, Backlog | Cancelled)
            | (Active, Review | Done)
            | (Review, Done)
            | (Blocked | Done | Cancelled, Backlog)
    )
}
