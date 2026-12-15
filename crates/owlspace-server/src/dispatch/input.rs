use crate::context_observations::Observation;
pub use owlspace_types::dispatch::AutomationInput;
use owlspace_types::dispatch::{
    AutomationAnchorSummary, AutomationSourceEvent, DeliveryContext, ScheduleDeliveryInput,
    TriggerDeliveryInput,
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, Postgres, Transaction};
use uuid::Uuid;

use crate::{
    auth::AuthService,
    authority::WorkspaceAction,
    channels::{Message, links},
    files::chat::AttachmentInfo,
    kanban::{self, Category, Priority, links::CardReference},
};

use super::{
    context, human,
    lifecycle::Result,
    store::{Delivery, Key},
};

pub(super) const FIRST_PAGE: i64 = 24;
const FIRST_PAGE_BYTES: usize = 192 * 1024;

#[derive(Debug)]
pub enum DeliveryInput {
    Card(Box<CardInput>),
    Channel(Box<ChannelInput>),
    Automation(Box<AutomationInput>),
}

#[derive(Debug)]
pub struct SourceInput {
    pub kind: Option<String>,
    pub id: Option<Uuid>,
    pub revision: Option<i64>,
    pub latest_input_id: Option<Uuid>,
    pub latest_input_seq: Option<i64>,
}

#[derive(Debug)]
pub struct CardInput {
    pub card_id: Uuid,
    pub board_id: Uuid,
    pub category: Category,
    pub revision: i64,
    pub title: String,
    pub description_preview: String,
    pub source: SourceInput,
    pub triggering_comment: Option<Value>,
    pub priority: Priority,
    pub parent_card: Option<Value>,
    pub milestone: Option<Value>,
    pub labels: Vec<Value>,
    pub open_gate: Option<Value>,
    pub prerequisites: Vec<Value>,
    pub context: Option<DeliveryContext>,
}

#[derive(Clone, Debug)]
pub struct ChannelMessage {
    pub message: Message,
    pub attachments: Vec<AttachmentInfo>,
}

#[derive(Debug)]
pub struct ChannelInput {
    pub channel_id: Uuid,
    pub thread_epoch: i64,
    pub from_seq: i64,
    pub to_seq: i64,
    pub triggering_message: Option<ChannelMessage>,
    pub messages: Vec<ChannelMessage>,
    /// If present, resume the fixed-range read after this sequence.
    pub omitted_after_seq: Option<i64>,
    pub context: Option<DeliveryContext>,
}

pub(super) async fn claim_projection(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    range: Option<(i64, i64)>,
    observed: &mut Vec<Observation>,
) -> Result<DeliveryInput> {
    if d.automation() {
        return automation(auth, tx, key, d, observed).await;
    }
    if let Some((from, to)) = range {
        let input = channel(
            auth,
            tx,
            key,
            d,
            Page {
                from,
                to,
                after: from,
                limit: FIRST_PAGE,
                first: true,
            },
            observed,
        )
        .await?;
        Ok(DeliveryInput::Channel(Box::new(input)))
    } else {
        card(
            auth,
            tx,
            key,
            d,
            d.card_id.expect("Card delivery"),
            observed,
        )
        .await
    }
}

pub(super) async fn card(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    id: Uuid,
    observed: &mut Vec<Observation>,
) -> Result<DeliveryInput> {
    let s = key.scope;
    let c = kanban::find_card(tx, s, CardReference::Id(id)).await?;
    let card_summary = "jsonb_build_object('id',c.id,'title',c.title,'card_number',c.card_number,'category',k.category,'board_id',c.board_id)";
    let parent_card = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT {card_summary} FROM cards c {}
        WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3) AND {}",
        kanban::CARD_JOINS,
        kanban::LIVE_CARD
    )))
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(c.parent_card_id)
    .fetch_optional(&mut **tx)
    .await?;
    let milestone = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'name',name,'status',status,'target_date',target_date)
        FROM milestones WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(c.milestone_id)
    .fetch_optional(&mut **tx)
    .await?;
    let labels = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'name',name,'color',color) FROM labels
        WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3) ORDER BY name,id LIMIT 50",
    )
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(&c.label_ids)
    .fetch_all(&mut **tx)
    .await?;
    let open_gate = sqlx::query_scalar("SELECT jsonb_build_object('id',id,'reason',left(reason,1024),'system_opened',system_opened)
        FROM blocking_gates WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) AND resolved_at IS NULL")
        .bind(s.organization_id).bind(s.workspace_id).bind(c.id).fetch_optional(&mut **tx).await?;
    let triggering_comment = if d.source_kind.as_deref() == Some("card_comment") {
        sqlx::query_scalar("SELECT jsonb_build_object('id',id,'revision',revision,'body_preview',left(body,4096))
            FROM card_comments WHERE (organization_id,workspace_id,card_id,id)=($1,$2,$3,$4) AND deleted_at IS NULL")
            .bind(s.organization_id).bind(s.workspace_id).bind(c.id).bind(d.source_id)
            .fetch_optional(&mut **tx).await?
    } else {
        None
    };
    let prerequisites = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {card_summary} || jsonb_build_object('latest_cancellation_comment',
        CASE WHEN k.category='cancelled' THEN (SELECT jsonb_build_object('id',cc.id,'revision',cc.revision,'body_preview',left(cc.body,1024))
           FROM card_comments cc WHERE (cc.organization_id,cc.workspace_id,cc.card_id)=(c.organization_id,c.workspace_id,c.id)
           AND cc.deleted_at IS NULL ORDER BY cc.created_at DESC,cc.id DESC LIMIT 1) END)
        FROM card_dependencies d JOIN cards c
        ON (c.organization_id,c.workspace_id,c.id)=(d.organization_id,d.workspace_id,d.prerequisite_id) {}
        WHERE (d.organization_id,d.workspace_id,d.card_id)=($1,$2,$3) AND {} ORDER BY c.card_number,c.id LIMIT 50", kanban::CARD_JOINS, kanban::LIVE_CARD)))
        .bind(s.organization_id).bind(s.workspace_id).bind(c.id).fetch_all(&mut **tx).await?;
    Ok(DeliveryInput::Card(Box::new(CardInput {
        card_id: c.id,
        board_id: c.board_id,
        category: c.category,
        revision: c.revision,
        title: c.title,
        description_preview: c.description.chars().take(4096).collect(),
        priority: c.priority,
        parent_card,
        milestone,
        labels,
        open_gate,
        prerequisites,
        context: context::project(auth, tx, s, d, Some((c.board_id, c.column_id)), observed)
            .await?,
        triggering_comment,
        source: SourceInput {
            kind: d.source_kind.clone(),
            id: d.source_id,
            revision: d.source_revision,
            latest_input_id: d.latest_input_id,
            latest_input_seq: d.latest_input_seq,
        },
    })))
}

pub(super) async fn channel_range(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
) -> Result<(i64, i64)> {
    let s = key.scope;
    let from = sqlx::query_scalar(
        "SELECT position_seq FROM channel_read_cursors
        WHERE (organization_id,workspace_id,channel_id,agent_id,thread_epoch)=($1,$2,$3,$4,$5)",
    )
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(d.channel_id)
    .bind(d.target_agent_id)
    .bind(d.thread_epoch)
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or(0);
    let to: Option<i64> = sqlx::query_scalar("SELECT max(seq) FROM channel_messages
        WHERE (organization_id,workspace_id,channel_id,thread_epoch)=($1,$2,$3,$4)
        AND entry_kind='message' AND deleted_at IS NULL AND (NOT $5 OR author_account_id IS NOT NULL)")
        .bind(s.organization_id).bind(s.workspace_id).bind(d.channel_id).bind(d.thread_epoch).bind(d.input_kind=="dm")
        .fetch_one(&mut **tx).await?;
    Ok((from, to.unwrap_or(from).max(from)))
}

pub(super) async fn live_dm_input(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    (from, to): (i64, i64),
) -> Result<bool> {
    if from == to {
        return Ok(false);
    }
    let scope = key.scope;
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM channel_messages
        WHERE (organization_id,workspace_id,channel_id,thread_epoch)=($1,$2,$3,$4)
        AND entry_kind='message' AND deleted_at IS NULL AND author_account_id IS NOT NULL
        AND seq>$5 AND seq<=$6)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(d.channel_id)
    .bind(d.thread_epoch)
    .bind(from)
    .bind(to)
    .fetch_one(&mut **tx)
    .await?)
}

pub(super) async fn advance_channel_cursor(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    to: i64,
) -> Result<()> {
    let s = key.scope;
    sqlx::query("INSERT INTO channel_read_cursors (organization_id,workspace_id,channel_id,agent_id,thread_epoch,position_seq)
        VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT (organization_id,workspace_id,channel_id,agent_id,thread_epoch) WHERE agent_id IS NOT NULL
        DO UPDATE SET position_seq=GREATEST(channel_read_cursors.position_seq,EXCLUDED.position_seq),updated_at=clock_timestamp()")
        .bind(s.organization_id).bind(s.workspace_id).bind(d.channel_id).bind(d.target_agent_id).bind(d.thread_epoch).bind(to)
        .execute(&mut **tx).await?;
    Ok(())
}

pub(super) struct Page {
    pub from: i64,
    pub to: i64,
    pub after: i64,
    pub limit: i64,
    pub first: bool,
}

pub(super) async fn channel(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    page: Page,
    observed: &mut Vec<Observation>,
) -> Result<ChannelInput> {
    let s = key.scope;
    let (channel_id, thread_epoch) = (
        d.channel_id.expect("channel input"),
        d.thread_epoch.expect("channel input epoch"),
    );
    let epoch_current:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channels WHERE (organization_id,workspace_id,id,thread_epoch)=($1,$2,$3,$4) AND archived_at IS NULL)")
        .bind(s.organization_id).bind(s.workspace_id).bind(channel_id).bind(thread_epoch).fetch_one(&mut **tx).await?;
    if !epoch_current {
        return Err(super::DeliveryError::Stale);
    }
    let mut rows:Vec<Message> = sqlx::query_as("SELECT * FROM channel_messages
        WHERE (organization_id,workspace_id,channel_id,thread_epoch)=($1,$2,$3,$4) AND seq>$5 AND seq<=$6
        AND entry_kind='message' AND deleted_at IS NULL AND (NOT $7 OR author_account_id IS NOT NULL) ORDER BY seq LIMIT $8")
        .bind(s.organization_id).bind(s.workspace_id).bind(channel_id).bind(thread_epoch).bind(page.after).bind(page.to)
        .bind(d.input_kind=="dm").bind(page.limit+1).fetch_all(&mut **tx).await?;
    let count_truncated = rows.len() > usize::try_from(page.limit).expect("bounded page limit");
    if count_truncated {
        rows.pop();
    }
    let mut triggering_index = None;
    let mut appended_trigger = false;
    if page.first
        && d.input_kind != "dm"
        && let Some(source) = d.source_id
    {
        triggering_index = rows.iter().position(|message| message.id == source);
        if triggering_index.is_none() {
            let trigger: Option<Message> = sqlx::query_as(
                "SELECT * FROM channel_messages
            WHERE (organization_id,workspace_id,channel_id,thread_epoch,id)=($1,$2,$3,$4,$5)
            AND entry_kind='message' AND deleted_at IS NULL",
            )
            .bind(s.organization_id)
            .bind(s.workspace_id)
            .bind(channel_id)
            .bind(thread_epoch)
            .bind(source)
            .fetch_optional(&mut **tx)
            .await?;
            if let Some(message) = trigger {
                rows.push(message);
                appended_trigger = true;
            }
        }
    }
    links::hydrate(tx, s, channel_id, &mut rows).await?;
    let mut rows = attachments(auth, tx, key, d, rows).await?;
    let mut triggering_message = if appended_trigger { rows.pop() } else { None };
    let page_len = if page.first {
        fit_first_page(&rows, triggering_index, &mut triggering_message)?
    } else {
        rows.len()
    };
    let deferred = count_truncated || page_len < rows.len();
    rows.truncate(page_len);
    let omitted_after_seq = rows.last().filter(|_| deferred).map(|row| row.message.seq);
    Ok(ChannelInput {
        channel_id,
        thread_epoch,
        from_seq: page.from,
        to_seq: page.to,
        triggering_message,
        messages: rows,
        omitted_after_seq,
        context: if page.first {
            context::project(auth, tx, s, d, None, observed).await?
        } else {
            None
        },
    })
}

fn fit_first_page(
    rows: &[ChannelMessage],
    triggering_index: Option<usize>,
    triggering_message: &mut Option<ChannelMessage>,
) -> Result<usize> {
    let wire_size = |row: &ChannelMessage| -> Result<usize> {
        let dto = crate::auth::dispatch::channel_message_dto(row.clone())?;
        Ok(serde_json::to_vec(&dto)
            .expect("delivery message serializes")
            .len()
            + 1)
    };
    let sizes = rows.iter().map(wire_size).collect::<Result<Vec<_>>>()?;
    let prefix = |mut used| {
        let count = sizes
            .iter()
            .enumerate()
            .take_while(|&(index, &size)| {
                used += size;
                index == 0 || used <= FIRST_PAGE_BYTES
            })
            .count();
        (count, sizes[..count].iter().sum::<usize>())
    };
    let reserved = triggering_message
        .as_ref()
        .map(wire_size)
        .transpose()?
        .unwrap_or(0);
    let (mut page_len, used) = prefix(reserved);
    if let Some(index) = triggering_index {
        if index >= page_len {
            // A deferred trigger is still visible separately on the first page.
            (page_len, _) = prefix(sizes[index]);
            *triggering_message = Some(rows[index].clone());
        } else if used + sizes[index] <= FIRST_PAGE_BYTES {
            // Preserve the historical separate field while it fits the budget.
            *triggering_message = Some(rows[index].clone());
        }
    }
    Ok(page_len)
}

async fn attachments(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    messages: Vec<Message>,
) -> Result<Vec<ChannelMessage>> {
    use crate::authority::AuthorityError;
    let s = key.scope;
    let owner: Uuid = sqlx::query_scalar(
        "SELECT owner_account_id FROM agents WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(d.target_agent_id)
    .fetch_one(&mut **tx)
    .await?;
    let authority = auth.authority().authorizer();
    let files = match authority
        .workspace(tx, human(owner), s, WorkspaceAction::FileRead)
        .await
    {
        Ok(_) => true,
        Err(AuthorityError::Denied) => false,
        Err(e) => return Err(e.into()),
    };
    let mut attachments = std::collections::BTreeMap::<Uuid, Vec<AttachmentInfo>>::new();
    if files && !messages.is_empty() {
        #[derive(sqlx::FromRow)]
        struct Row {
            message_id: Uuid,
            #[sqlx(flatten)]
            info: AttachmentInfo,
        }
        let retention = auth
            .authority()
            .file_limits(tx, s.organization_id)
            .await?
            .chat_retention;
        let now = super::store::now(tx).await?;
        let cutoff = retention.map(|ttl| now - ttl);
        let ids: Vec<_> = messages.iter().map(|message| message.id).collect();
        let rows=sqlx::query_as::<_,Row>("SELECT message_id,id,filename,size_bytes,content_type,created_at,true AS available FROM attachments
            WHERE (organization_id,workspace_id)=($1,$2) AND message_id=ANY($3) AND deleted_at IS NULL
            AND ($4::timestamptz IS NULL OR created_at>$4) ORDER BY message_id,created_at,id")
            .bind(s.organization_id).bind(s.workspace_id).bind(&ids).bind(cutoff).fetch_all(&mut **tx).await?;
        for Row { message_id, info } in rows {
            attachments.entry(message_id).or_default().push(info);
        }
    }
    Ok(messages
        .into_iter()
        .map(|message| ChannelMessage {
            attachments: attachments.remove(&message.id).unwrap_or_default(),
            message,
        })
        .collect())
}

pub(super) async fn automation(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    observed: &mut Vec<Observation>,
) -> Result<DeliveryInput> {
    let s = key.scope;
    let anchor = sqlx::query_as::<_, (Uuid, String, Option<Uuid>, Option<String>, Option<i64>, Option<String>, Option<Uuid>)>(
        "SELECT b.id,b.name,c.id,c.title,c.revision,k.category,c.column_id FROM boards b
         LEFT JOIN cards c ON (c.organization_id,c.workspace_id,c.board_id,c.id)=(b.organization_id,b.workspace_id,b.id,$3)
         LEFT JOIN columns k ON (k.organization_id,k.workspace_id,k.board_id,k.id)=(c.organization_id,c.workspace_id,c.board_id,c.column_id)
         WHERE (b.organization_id,b.workspace_id)=($1,$2) AND b.archived_at IS NULL
         AND (CASE WHEN $3::uuid IS NULL THEN b.id=$4 ELSE c.id IS NOT NULL AND c.archived_at IS NULL END)",
    ).bind(s.organization_id).bind(s.workspace_id).bind(d.card_id).bind(d.board_id)
        .fetch_optional(&mut **tx).await?
        .map(|(board_id,board_name,card_id,card_title,card_revision,card_category,column_id)| (AutomationAnchorSummary {
            board_id, board_name, card_id, card_title, card_revision, card_category,
        }, column_id));
    let card = anchor
        .as_ref()
        .and_then(|(anchor, column_id)| Some((anchor.board_id, (*column_id)?)));
    let anchor = anchor.map(|(summary, _)| summary);
    let context = context::project(auth, tx, s, d, card, observed).await?;
    let output = if let Some(id) = d.schedule_run_id {
        let (schedule_id, scheduled_for, config_revision, prompt) = sqlx::query_as(
            "SELECT schedule_id,scheduled_for,schedule_revision,prompt FROM schedule_runs
             WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
        )
        .bind(s.organization_id)
        .bind(s.workspace_id)
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
        AutomationInput::Schedule(ScheduleDeliveryInput {
            schedule_id,
            schedule_run_id: id,
            scheduled_for,
            config_revision,
            prompt,
            anchor,
            context,
        })
    } else {
        let id = d.trigger_run_id.expect("automation run");
        let (trigger_id, config_revision, instructions, event_id, event_type, mut payload): (_,_,_,_,_,Value) = sqlx::query_as(
            "SELECT trigger_id,trigger_revision,instructions,source_event_id,source_event_type,source_event_payload
             FROM trigger_runs WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
        ).bind(s.organization_id).bind(s.workspace_id).bind(id).fetch_one(&mut **tx).await?;
        let prerequisite = (event_type == "card.prerequisite_reopened")
            .then(|| {
                payload
                    .get("prerequisite_id")
                    .and_then(Value::as_str)?
                    .parse::<Uuid>()
                    .ok()
            })
            .flatten();
        crate::automation::redact_source_event(&mut payload);
        if let Some(card) = prerequisite
            && (crate::automation::Anchor {
                card: Some(card),
                ..Default::default()
            })
            .visible(tx, s)
            .await?
            && let Some(fields) = payload.as_object_mut()
        {
            fields.insert("prerequisite_id".into(), serde_json::json!(card));
        }
        if let Some(fields) = payload.as_object_mut()
            && let Some(comment) = anchor
                .as_ref()
                .and_then(|a| a.card_id)
                .and_then(|_| fields.get("comment_id"))
                .and_then(Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok())
        {
            let body: Option<String> = sqlx::query_scalar("SELECT body FROM card_comments
                    WHERE (organization_id,workspace_id,card_id,id)=($1,$2,$3,$4) AND deleted_at IS NULL")
                    .bind(s.organization_id).bind(s.workspace_id).bind(d.card_id).bind(comment)
                    .fetch_optional(&mut **tx).await?;
            if let Some(body) = body {
                fields.insert("comment_body".into(), Value::String(body));
            }
        }
        AutomationInput::Trigger(TriggerDeliveryInput {
            trigger_id,
            trigger_run_id: id,
            config_revision,
            instructions,
            source_event: AutomationSourceEvent {
                event_type,
                event_id,
                payload,
                anchor,
            },
            context,
        })
    };
    Ok(DeliveryInput::Automation(Box::new(output)))
}
