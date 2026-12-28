use std::collections::{HashMap, HashSet};

use sqlx::{AssertSqlSafe, Postgres, Transaction};
use uuid::Uuid;

use super::{
    Caller, Channel, ChannelError, Channels, Kind, PostingPolicy, Reader, Result, read_sql,
};
use crate::authority::{
    Authorizer, WorkspaceAction, WorkspaceAdmission, WorkspaceScope, group_machine_grants,
};
use crate::{auth::AuthError, authority::AuthorityError};

pub(crate) struct PostingReader {
    pub reader: Reader,
    human_admission: Option<WorkspaceAdmission>,
    pub can_write: bool,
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
            Caller::Managed(managed) => {
                let access = managed
                    .authorize_in(tx, scope, WorkspaceAction::Read)
                    .await?;
                let can_write = match managed
                    .authorize_in(tx, scope, WorkspaceAction::Write)
                    .await
                {
                    Ok(_) => true,
                    Err(AuthError::Authority(AuthorityError::Denied)) => false,
                    Err(error) => return Err(error.into()),
                };
                Ok(PostingReader {
                    reader: Reader::managed(access),
                    human_admission: None,
                    can_write,
                    browser_viewer: false,
                })
            }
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
        if self
            .auth
            .authority()
            .organization_suspended(tx, scope.organization_id)
            .await?
        {
            return Ok(DmPosting::default());
        }
        self.dm_posting_facts(tx, scope, caller, channels).await
    }

    async fn dm_posting_facts<'a>(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: &PostingReader,
        channels: impl IntoIterator<Item = &'a Channel>,
    ) -> Result<DmPosting> {
        let mut accounts = HashSet::new();
        let mut exchanges = HashSet::new();
        for channel in channels {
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
        if accounts.is_empty() && exchanges.is_empty() {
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
        accounts.extend(
            targets
                .values()
                .filter_map(|target| target.owner_account_id),
        );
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
                if let Some(owner) = target.owner_account_id {
                    admissions
                        .get(&owner)?
                        .authorize_agent_owner(owner, WorkspaceAction::Write)
                        .ok()?;
                }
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

    pub(crate) async fn deletable_messages(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        ids: &[Uuid],
    ) -> Result<HashSet<Uuid>> {
        #[derive(sqlx::FromRow)]
        struct Row {
            #[sqlx(flatten)]
            channel: Channel,
            message_id: Uuid,
            author: bool,
            member_manager: bool,
        }
        if ids.is_empty() {
            return Ok(HashSet::new());
        }
        let posting = match self.posting_reader(tx, scope, caller, None).await {
            Ok(posting) if posting.can_write => posting,
            Ok(_)
            | Err(
                ChannelError::Authority(AuthorityError::Denied)
                | ChannelError::Credential(AuthError::Authority(AuthorityError::Denied)),
            ) => return Ok(HashSet::new()),
            Err(error) => return Err(error),
        };
        let reader = posting.reader;
        let predicate = read_sql("ch", "$4", "$5");
        let rows: Vec<Row> = sqlx::query_as(AssertSqlSafe(format!("SELECT ch.*, m.id AS message_id,
            (m.author_account_id IS NOT DISTINCT FROM $6 AND m.author_principal_id IS NOT DISTINCT FROM $7) AS author,
            EXISTS(SELECT 1 FROM channel_members cm
                WHERE (cm.organization_id, cm.workspace_id, cm.channel_id) = ($1,$2,ch.id)
                AND (cm.account_id = $6 OR cm.agent_id = $7) AND cm.role = 'manager') AS member_manager
            FROM channel_messages m JOIN channels ch ON (ch.organization_id,ch.workspace_id,ch.id) =
                (m.organization_id,m.workspace_id,m.channel_id)
            WHERE (m.organization_id,m.workspace_id) = ($1,$2) AND m.id = ANY($3)
                AND m.entry_kind = 'message' AND m.deleted_at IS NULL AND {predicate}")))
            .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).bind(reader.id).bind(reader.kind)
            .bind(reader.account()).bind(reader.agent_id()).fetch_all(&mut **tx).await?;
        let dm = self
            .dm_posting_facts(tx, scope, &posting, rows.iter().map(|row| &row.channel))
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let manager = matches!(row.channel.kind, Kind::Public | Kind::Private)
                    && (reader.is_admin() || row.member_manager);
                let can_post = dm.can_send(&posting, &row.channel).unwrap_or_else(|| {
                    row.channel.archived_at.is_none()
                        && matches!(
                            row.channel.posting_policy,
                            Some(PostingPolicy::AllMembers | PostingPolicy::WritersOnly)
                        )
                });
                (manager || row.author && can_post).then_some(row.message_id)
            })
            .collect())
    }
}
