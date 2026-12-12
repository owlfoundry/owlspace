use std::collections::{HashMap, HashSet};

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{Caller, Channel, Channels, Kind, Reader, Result};
use crate::authority::{
    Authorizer, WorkspaceAction, WorkspaceAdmission, WorkspaceScope, group_machine_grants,
};

pub(crate) struct PostingReader {
    pub reader: Reader,
    human_admission: Option<WorkspaceAdmission>,
    can_write: bool,
    browser_viewer: bool,
}

impl PostingReader {
    fn human(id: Uuid, admission: WorkspaceAdmission, can_write: bool, browser: bool) -> Self {
        let reader = Reader::human(id, admission);
        Self {
            reader,
            human_admission: Some(admission),
            can_write,
            browser_viewer: browser && admission.viewer() && admission.active,
        }
    }

    fn may_post(&self, channel: &Channel) -> bool {
        channel.archived_at.is_none()
            && match channel.kind {
                Kind::HumanDm => self.can_write || self.browser_viewer,
                Kind::Dm => self.can_write,
                Kind::Public | Kind::Private => false,
            }
    }
}

#[derive(Default)]
pub(crate) struct DmPosting {
    roster: HashSet<Uuid>,
    exchanges: HashSet<(Uuid, Uuid)>,
}

impl DmPosting {
    pub(crate) fn can_send(&self, caller: &PostingReader, channel: &Channel) -> Option<bool> {
        match channel.kind {
            Kind::HumanDm => Some(
                caller.may_post(channel)
                    && channel
                        .human_low_account_id
                        .zip(channel.human_high_account_id)
                        .is_some_and(|(a, b)| self.roster.contains(&a) && self.roster.contains(&b)),
            ),
            Kind::Dm => Some(
                caller.may_post(channel)
                    && channel
                        .dm_user_account_id
                        .zip(channel.dm_agent_id)
                        .is_some_and(|pair| self.exchanges.contains(&pair)),
            ),
            Kind::Public | Kind::Private => None,
        }
    }
}

impl Channels<'_> {
    pub(crate) async fn posting_reader(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        browser_admission: Option<WorkspaceAdmission>,
    ) -> Result<PostingReader> {
        match caller {
            Caller::Agent(bearer) => {
                let (id, can_write) = self.auth.agent_channel_reader(tx, bearer, scope).await?;
                Ok(PostingReader {
                    reader: Reader::agent(id),
                    human_admission: None,
                    can_write,
                    browser_viewer: false,
                })
            }
            Caller::Delegated(bearer, surface) => {
                let (id, admission, can_write) = self
                    .auth
                    .delegated_channel_reader(tx, bearer, surface, scope)
                    .await?;
                Ok(PostingReader::human(id, admission, can_write, false))
            }
            _ => {
                let (id, admission) = if let (Caller::Session(session), Some(admission)) =
                    (caller, browser_admission)
                {
                    (session.account_id(), admission)
                } else {
                    let caller = self
                        .human_caller(tx, scope, caller, WorkspaceAction::Read)
                        .await?;
                    let admission = self
                        .auth
                        .authority()
                        .authorizer()
                        .workspace_admission(tx, caller, scope)
                        .await?;
                    admission.authorize(caller.account_id, WorkspaceAction::Read)?;
                    (caller.account_id, admission)
                };
                let can_write = admission.authorize(id, WorkspaceAction::Write).is_ok();
                Ok(PostingReader::human(
                    id,
                    admission,
                    can_write,
                    matches!(caller, Caller::Session(_)),
                ))
            }
        }
    }

    /// Load the text-posting facts once for all visible DMs in this read snapshot.
    pub(crate) async fn dm_posting<'a>(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: &PostingReader,
        channels: impl IntoIterator<Item = &'a Channel>,
    ) -> Result<DmPosting> {
        let mut accounts = HashSet::new();
        let mut exchanges = HashSet::new();
        let mut has_live_dm = false;
        for channel in channels {
            if channel.archived_at.is_none() && matches!(channel.kind, Kind::Dm | Kind::HumanDm) {
                has_live_dm = true;
            }
            if !caller.may_post(channel) {
                continue;
            }
            match channel.kind {
                Kind::HumanDm => {
                    if let Some((a, b)) = channel
                        .human_low_account_id
                        .zip(channel.human_high_account_id)
                    {
                        accounts.extend([a, b]);
                    }
                }
                Kind::Dm => exchanges.extend(channel.dm_user_account_id.zip(channel.dm_agent_id)),
                Kind::Public | Kind::Private => (),
            }
        }
        let authority = self.auth.authority();
        if !has_live_dm
            || authority
                .organization_suspended(tx, scope.organization_id)
                .await?
            || (accounts.is_empty() && exchanges.is_empty())
        {
            return Ok(DmPosting::default());
        }

        let agent_ids: HashSet<_> = exchanges.iter().map(|(_, agent)| *agent).collect();
        let agent_ids: Vec<_> = agent_ids.into_iter().collect();
        let targets: HashMap<_, _> = Authorizer::live_dispatch_targets(tx, scope, &agent_ids)
            .await?
            .into_iter()
            .filter(|target| target.permissions.iter().any(|grant| grant == "read"))
            .map(|target| (target.id, target))
            .collect();
        accounts.extend(targets.values().map(|target| target.owner_account_id));
        accounts.extend(exchanges.iter().map(|(account, _)| *account));

        let caller_admission = caller.reader.account().zip(caller.human_admission);
        if let Some((id, _)) = caller_admission {
            accounts.remove(&id);
        }
        let accounts: Vec<_> = accounts.into_iter().collect();
        let mut admissions = authority
            .authorizer()
            .workspace_admissions(tx, scope, &accounts)
            .await?;
        admissions.extend(caller_admission);
        let roster = admissions
            .iter()
            .filter_map(|(&id, admission)| admission.rostered().then_some(id))
            .collect();

        // Replies use the bound human's dispatch grant, not the Agent caller's grant.
        // Keep the pair: the same Agent can be visible in DMs with different humans.
        let candidates: Vec<_> = exchanges
            .into_iter()
            .filter_map(|(account, agent)| {
                let target = targets.get(&agent)?;
                let owner = admissions.get(&target.owner_account_id)?;
                owner
                    .authorize_agent_owner(target.owner_account_id, WorkspaceAction::Write)
                    .ok()?;
                let human = admissions
                    .get(&account)?
                    .authorize(account, WorkspaceAction::Write)
                    .ok()?;
                Some(((account, agent), (target.machine_id, human.principal_id)))
            })
            .collect();
        let grants =
            group_machine_grants(tx, scope, candidates.iter().map(|&(_, key)| key).collect())
                .await?;
        let exchanges = candidates
            .into_iter()
            .filter_map(|(pair, key)| grants.contains(&key).then_some(pair))
            .collect();
        Ok(DmPosting { roster, exchanges })
    }
}
