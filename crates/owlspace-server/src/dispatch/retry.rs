use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{
        AuthorityError, DispatchAction, HumanCaller, WorkspaceAction, WorkspaceScope,
        lock_accounts, lock_workspace,
    },
    channels::{Caller, Channel, Channels, Kind},
    kanban::Idempotency,
};

use super::{
    Agent, Anchor, Dispatch, DispatchObserver, Initiator, Input, PRODUCTION, Reservation,
    RetryReservation, guard, input, insert_reservation,
    lifecycle::{DeliveryError, Result},
    reservation_route, retryable_reason,
    store::{self, Delivery, Key},
};

fn retry_account(
    parent: &Delivery,
    range: Option<(i64, i64)>,
) -> Option<owlspace_types::dispatch::DeliveryAccountPin> {
    parent
        .local()
        .then(|| {
            super::lifecycle::delivery_account(parent).or_else(|| {
                // Pre-pin local claims can replay only under the untouched native default.
                (parent.claim_generation.is_some() || range.is_some()).then_some(
                    owlspace_types::dispatch::DeliveryAccountPin {
                        slot_id: None,
                        generation: 0,
                    },
                )
            })
        })
        .flatten()
}

impl Dispatch {
    pub(crate) async fn retry_channel_delivery(
        &self,
        scope: WorkspaceScope,
        credential: Caller<'_>,
        channel: Uuid,
        parent: Uuid,
        idempotency_key: &str,
    ) -> Result<Uuid> {
        let key = Key { scope, id: parent };
        let channels = Channels::new(&self.auth);
        let authority = self.auth.authority();
        let authz = authority.authorizer();
        loop {
            let mut tx = self.auth.begin().await?;
            let caller = channels
                .human_caller(&mut tx, scope, credential, WorkspaceAction::Read)
                .await?;
            let mut accounts = store::account_ids(&mut tx, key).await?;
            accounts.push(caller.account_id);
            accounts.sort_unstable();
            accounts.dedup();
            lock_accounts(&mut tx, &accounts).await?;
            let admission = authority
                .ensure_org_active(&mut tx, scope.organization_id)
                .await;
            lock_workspace(&mut tx, scope).await?;
            if store::account_ids(&mut tx, key)
                .await?
                .iter()
                .any(|id| accounts.binary_search(id).is_err())
            {
                tx.rollback().await?;
                continue;
            }
            let channel = channels
                .readable_channel(&mut tx, scope, credential, channel)
                .await?;
            if channel.kind == Kind::HumanDm {
                return Err(DeliveryError::NotFound);
            }
            let parent: Delivery = sqlx::query_as(
                "SELECT * FROM deliveries
                WHERE (organization_id,workspace_id,channel_id,id)=($1,$2,$3,$4)",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(channel.id)
            .bind(parent)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(DeliveryError::NotFound)?;
            let caller = channels
                .human_caller(&mut tx, scope, credential, WorkspaceAction::Write)
                .await?;
            authz
                .dispatch_locked(
                    &mut tx,
                    caller,
                    scope,
                    DispatchAction {
                        machine_id: parent.machine_id,
                        agent_id: Some(parent.target_agent_id),
                    },
                )
                .await?;
            admission?;

            let idempotency = Idempotency::new_for_ids(
                scope,
                (Some(caller.account_id), None),
                "channel_delivery_retry",
                idempotency_key,
                &(channel.id, key.id),
            )?;
            if let Some(id) = idempotency.replay(&mut tx).await? {
                let now = store::now(&mut tx).await?;
                tx.commit().await?;
                self.committed(Some(now));
                return Ok(id);
            }
            let (id, now) = PRODUCTION
                .retry(&mut tx, key, &channel, &parent, caller)
                .await?;
            idempotency.record(&mut tx, id).await?;
            tx.commit().await?;
            self.committed(Some(now));
            return Ok(id);
        }
    }
}

impl DispatchObserver {
    async fn retry(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: Key,
        channel: &Channel,
        parent: &Delivery,
        caller: HumanCaller,
    ) -> Result<(Uuid, OffsetDateTime)> {
        let scope = key.scope;
        check_parent(tx, key, channel, parent).await?;
        let target = Agent::load(tx, scope, parent.target_agent_id)
            .await?
            .ok_or(AuthorityError::Denied)?;
        if !target.has("read")
            || !target
                .delivery_purposes
                .iter()
                .any(|purpose| purpose == "attention")
            || !store::agent_can_read_channel(tx, scope, channel.id, parent.target_agent_id).await?
        {
            return Err(AuthorityError::Denied.into());
        }
        let range = parent
            .claimed_from_seq
            .zip(parent.claimed_to_seq)
            .or_else(|| parent.replay_range());
        let input_kind = match parent.input_kind.as_str() {
            "explicit_mention" if store::source_live(tx, key, parent).await? => Input::Mention,
            "dm" => {
                let effective = match range {
                    Some(range) => range,
                    None => input::channel_range(tx, key, parent).await?,
                };
                if !input::live_dm_input(tx, key, parent, effective).await? {
                    return Err(DeliveryError::RetryConflict);
                }
                Input::Dm
            }
            _ => return Err(DeliveryError::RetryConflict),
        };
        let now = store::now(tx).await?;
        if guard::rate_denial(tx, scope, parent.target_agent_id, now, self.rates)
            .await?
            .is_some()
        {
            return Err(DeliveryError::RateLimited);
        }
        let project = super::route::channel_project(tx, scope, channel.project_id).await?;
        let route = reservation_route(tx, scope, &target, project).await?;
        let actor = Initiator::Human {
            account: caller.account_id,
            principal: None,
        };
        let reservation = Reservation {
            anchor: Anchor::Channel {
                id: channel.id,
                epoch: channel.thread_epoch,
            },
            input: input_kind,
            target: parent.target_agent_id,
            source_kind: parent.source_kind.as_deref(),
            source_id: parent.source_id,
            source_revision: parent.source_revision,
            latest_id: parent.latest_input_id,
            latest_seq: parent.latest_input_seq,
            actor,
            authorizer: actor.authority(),
            correlation: parent.correlation_id,
            causation: Some(key.id),
            project,
        };
        let id = insert_reservation(
            tx,
            scope,
            &reservation,
            &target,
            route,
            now,
            Some(RetryReservation {
                parent: key.id,
                range,
                account: retry_account(parent, range),
            }),
        )
        .await
        .map_err(|error| {
            if error
                .as_database_error()
                .and_then(|error| error.constraint())
                == Some("deliveries_retry_parent_idx")
            {
                DeliveryError::RetryConflict
            } else {
                error.into()
            }
        })?;
        if matches!(channel.kind, Kind::Public | Kind::Private) {
            guard::reset(tx, scope, None, Some(channel.id)).await?;
        }
        Ok((id, now))
    }
}

async fn check_parent(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    channel: &Channel,
    parent: &Delivery,
) -> Result<()> {
    let scope = key.scope;
    if parent.state != "failed"
        || parent.thread_epoch != Some(channel.thread_epoch)
        || channel.archived_at.is_some()
        || !retryable_reason(parent.reason.as_deref())
    {
        return Err(DeliveryError::RetryConflict);
    }
    let latest: bool = sqlx::query_scalar("SELECT (SELECT id FROM deliveries
        WHERE (organization_id,workspace_id,channel_id,thread_epoch,target_agent_id)=($1,$2,$3,$4,$5)
        ORDER BY reserved_at DESC,id DESC LIMIT 1)=$6 AND NOT EXISTS (
            SELECT 1 FROM channel_messages
            WHERE (organization_id,workspace_id,channel_id,thread_epoch)=($1,$2,$3,$4)
            AND entry_kind='message' AND seq>$7)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel.id).bind(channel.thread_epoch)
        .bind(parent.target_agent_id).bind(key.id).bind(parent.failure_channel_seq).fetch_one(&mut **tx).await?;
    if !latest {
        return Err(DeliveryError::RetryConflict);
    }
    Ok(())
}
