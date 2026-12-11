use time::OffsetDateTime;
use uuid::Uuid;

use crate::{authority::WorkspaceScope, dispatch::Initiator, events::WorkspaceEventInput};

use super::{Tx, triggers::EVENT_TYPES};

/// Snapshot matched runs with their source events; selection has its own transaction.
pub(crate) async fn record(
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    actor: Initiator,
    events: &[WorkspaceEventInput],
) -> Result<Option<OffsetDateTime>, sqlx::Error> {
    let (actor_kind, account, principal) = actor.fields();
    let mut wake = None;
    for event in events {
        if event.resource_kind != "card" || !EVENT_TYPES.contains(&event.event_type.as_str()) {
            continue;
        }
        let board: Uuid = serde_json::from_value(event.payload["board_id"].clone())
            .expect("Kanban Card events carry their owning Board");
        let entered = (event.event_type == "card.moved"
            && event.payload["from_column_id"] != event.payload["to_column_id"])
            .then(|| event.payload["to_column_id"].as_str())
            .flatten()
            .and_then(|id| Uuid::parse_str(id).ok());
        let deadline: Option<OffsetDateTime> = sqlx::query_scalar(
            "WITH inserted AS (
                INSERT INTO trigger_runs (organization_id, workspace_id, id, trigger_id, trigger_revision,
                    source_event_id, live_event_id, source_event_type, source_event_payload,
                    source_actor_kind, source_actor_account_id, source_actor_principal_id,
                    state, instructions, board_id, card_id, authorizer_account_id, authorizer_principal_id,
                    correlation_id, causation_id, retry_at)
                SELECT t.organization_id, t.workspace_id, gen_random_uuid(), t.id, t.revision,
                    $3, $3, t.event_type, $4, $5, $6, $7, 'pending_selection', t.instructions, $8, $9,
                    t.authorizer_account_id, t.authorizer_principal_id, COALESCE($10::uuid, $3::uuid), $11,
                    statement_timestamp()
                FROM event_triggers t
                WHERE (t.organization_id, t.workspace_id) = ($1, $2)
                    AND t.state = 'active' AND t.event_type = $12
                    AND (t.board_id IS NULL OR t.board_id = $8)
                    AND (t.to_column_id IS NULL OR t.to_column_id = $13)
                    AND NOT ($5 = 'agent' AND EXISTS (
                        SELECT 1 FROM trigger_targets target
                        WHERE (target.organization_id, target.workspace_id, target.trigger_id, target.agent_id)
                            = (t.organization_id, t.workspace_id, t.id, $7)))
                ON CONFLICT (organization_id, workspace_id, trigger_id, trigger_revision, source_event_id)
                    DO NOTHING RETURNING retry_at
            ) SELECT min(retry_at) FROM inserted",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(event.event_id)
        .bind(&event.payload)
        .bind(actor_kind)
        .bind(account)
        .bind(principal)
        .bind(board)
        .bind(event.resource_id)
        .bind(event.correlation_id)
        .bind(event.causation_id)
        .bind(&event.event_type)
        .bind(entered)
        .fetch_one(&mut **tx)
        .await?;
        wake = wake.into_iter().chain(deadline).min();
    }
    Ok(wake)
}
