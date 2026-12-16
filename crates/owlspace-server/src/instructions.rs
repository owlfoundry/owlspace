//! Authoritative itemized Instructions and their XML projection.

use std::fmt::Write as _;

use owlspace_types::{
    instructions::{
        CreateInstructionItem, InstructionItem, InstructionItemList, UpdateInstructionItem,
    },
    memory::MemoryScope,
};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::memory::{Owner, Writer};

pub(crate) const MAX_ITEMS: usize = 100;
pub(crate) const MAX_BODY_CHARS: usize = 16_000;
const MAX_TOTAL_CHARS: usize = 64_000;
pub(crate) const LAYER_BYTES: usize = 16 * 1024;
const COLUMNS: &str = "id, title, body, enabled, position, revision, updated_at";

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("Instruction title must contain between 1 and 200 Unicode characters and not be blank")]
    Title,
    #[error(
        "Instruction body must contain between 1 and 16000 Unicode characters and not be blank"
    )]
    Body,
    #[error("Supply at least one Instruction field to update")]
    EmptyPatch,
    #[error("old_string cannot be empty")]
    EmptyEdit,
    #[error("old_string was not found; reread the Instruction before editing")]
    NoMatch,
    #[error("old_string appears more than once; select a unique substring")]
    AmbiguousMatch,
    #[error("Instruction namespace is limited to 100 items and 64000 body characters")]
    Full,
    #[error("Instruction not found")]
    NotFound,
    #[error("Instruction revision does not match")]
    Revision,
    #[error("Instruction database operation failed")]
    Database(#[from] sqlx::Error),
}

#[derive(Clone, Copy)]
pub(crate) struct Namespace {
    pub organization_id: Uuid,
    pub owner: Owner,
}

pub(crate) const fn scope_name(scope: MemoryScope) -> &'static str {
    match scope {
        MemoryScope::Organization => "organization",
        MemoryScope::Workspace => "workspace",
        MemoryScope::Personal => "personal",
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    title: String,
    body: String,
    enabled: bool,
    position: i32,
    revision: i64,
    updated_at: OffsetDateTime,
}

impl Row {
    fn wire(self, scope: MemoryScope) -> InstructionItem {
        InstructionItem {
            id: self.id,
            scope,
            title: self.title,
            body: self.body,
            enabled: self.enabled,
            position: self.position,
            revision: self.revision,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Default)]
pub(crate) struct Patch {
    pub title: Option<String>,
    pub body: Option<String>,
    pub enabled: Option<bool>,
    pub position: Option<i32>,
}

impl From<UpdateInstructionItem> for Patch {
    fn from(value: UpdateInstructionItem) -> Self {
        Self {
            title: value.title,
            body: value.body,
            enabled: value.enabled,
            position: value.position,
        }
    }
}

impl Namespace {
    pub(crate) const fn scope(self) -> MemoryScope {
        match self.owner {
            Owner::Organization => MemoryScope::Organization,
            Owner::Workspace(_) => MemoryScope::Workspace,
            Owner::Personal(_) => MemoryScope::Personal,
        }
    }

    fn predicate(self, query: &mut QueryBuilder<Postgres>) {
        query
            .push(" WHERE organization_id = ")
            .push_bind(self.organization_id);
        match self.owner {
            Owner::Organization => {
                query.push(" AND scope = 'organization'");
            }
            Owner::Workspace(id) => {
                query
                    .push(" AND scope = 'workspace' AND workspace_id = ")
                    .push_bind(id);
            }
            Owner::Personal(id) => {
                query
                    .push(" AND scope = 'personal' AND owner_account_id = ")
                    .push_bind(id);
            }
        }
    }

    pub(crate) async fn list(
        self,
        db: &mut PgConnection,
        enabled_only: bool,
    ) -> sqlx::Result<Vec<InstructionItem>> {
        let mut query = QueryBuilder::new(format!("SELECT {COLUMNS} FROM instruction_items"));
        self.predicate(&mut query);
        if enabled_only {
            query.push(" AND enabled");
        }
        Ok(query
            .push(" ORDER BY position, created_at, id")
            .build_query_as::<Row>()
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|row| row.wire(self.scope()))
            .collect())
    }

    pub(crate) async fn read(
        self,
        db: &mut PgConnection,
        id: Uuid,
    ) -> sqlx::Result<Option<InstructionItem>> {
        let mut query = QueryBuilder::new(format!("SELECT {COLUMNS} FROM instruction_items"));
        self.predicate(&mut query);
        query.push(" AND id = ").push_bind(id);
        Ok(query
            .build_query_as::<Row>()
            .fetch_optional(db)
            .await?
            .map(|row| row.wire(self.scope())))
    }

    async fn admit(
        self,
        db: &mut PgConnection,
        id: Option<Uuid>,
        body_len: usize,
    ) -> Result<(), Error> {
        let mut query = QueryBuilder::new(
            "SELECT count(*), COALESCE(sum(char_length(body)), 0) FROM instruction_items",
        );
        self.predicate(&mut query);
        if let Some(id) = id {
            query.push(" AND id <> ").push_bind(id);
        }
        let (count, chars): (i64, i64) = query.build_query_as().fetch_one(db).await?;
        if count >= i64::try_from(MAX_ITEMS).unwrap()
            || chars + i64::try_from(body_len).unwrap() > i64::try_from(MAX_TOTAL_CHARS).unwrap()
        {
            return Err(Error::Full);
        }
        Ok(())
    }

    /// Mutations require the caller to hold the namespace write fence.
    pub(crate) async fn create(
        self,
        db: &mut PgConnection,
        writer: Writer,
        input: CreateInstructionItem,
    ) -> Result<InstructionItem, Error> {
        self.admit(db, None, validate(&input.title, &input.body)?)
            .await?;
        let (workspace, owner) = match self.owner {
            Owner::Organization => (None, None),
            Owner::Workspace(id) => (Some(id), None),
            Owner::Personal(id) => (None, Some(id)),
        };
        let (account, agent) = writer.ids();
        let sql = format!("INSERT INTO instruction_items (organization_id, id, scope, workspace_id, owner_account_id, title, body, enabled, position, updated_by_account_id, updated_by_agent_id)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) RETURNING {COLUMNS}");
        let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(self.organization_id)
            .bind(Uuid::new_v4())
            .bind(scope_name(self.scope()))
            .bind(workspace)
            .bind(owner)
            .bind(input.title)
            .bind(input.body)
            .bind(input.enabled.unwrap_or(true))
            .bind(input.position.unwrap_or_default())
            .bind(account)
            .bind(agent)
            .fetch_one(db)
            .await?;
        Ok(row.wire(self.scope()))
    }

    pub(crate) async fn update(
        self,
        db: &mut PgConnection,
        writer: Writer,
        mut current: InstructionItem,
        patch: Patch,
    ) -> Result<InstructionItem, Error> {
        if patch.title.is_none()
            && patch.body.is_none()
            && patch.enabled.is_none()
            && patch.position.is_none()
        {
            return Err(Error::EmptyPatch);
        }
        if let Some(title) = patch.title {
            current.title = title;
        }
        if let Some(body) = patch.body {
            current.body = body;
        }
        self.admit(
            db,
            Some(current.id),
            validate(&current.title, &current.body)?,
        )
        .await?;
        let (account, agent) = writer.ids();
        let mut query = QueryBuilder::new("UPDATE instruction_items SET title = ");
        query
            .push_bind(current.title)
            .push(", body = ")
            .push_bind(current.body)
            .push(", enabled = ")
            .push_bind(patch.enabled.unwrap_or(current.enabled))
            .push(", position = ")
            .push_bind(patch.position.unwrap_or(current.position))
            .push(", updated_by_account_id = ")
            .push_bind(account)
            .push(", updated_by_agent_id = ")
            .push_bind(agent)
            .push(", revision = revision + 1, updated_at = clock_timestamp()");
        self.predicate(&mut query);
        query
            .push(" AND id = ")
            .push_bind(current.id)
            .push(" RETURNING ")
            .push(COLUMNS);
        Ok(query
            .build_query_as::<Row>()
            .fetch_one(db)
            .await?
            .wire(self.scope()))
    }

    pub(crate) async fn delete(self, db: &mut PgConnection, id: Uuid) -> sqlx::Result<()> {
        let mut query = QueryBuilder::new("DELETE FROM instruction_items");
        self.predicate(&mut query);
        query
            .push(" AND id = ")
            .push_bind(id)
            .build()
            .execute(db)
            .await?;
        Ok(())
    }
}

fn validate(title: &str, body: &str) -> Result<usize, Error> {
    if title.trim().is_empty() || title.contains('\0') || title.chars().count() > 200 {
        return Err(Error::Title);
    }
    let chars = body.chars().count();
    if body.trim().is_empty() || body.contains('\0') || chars > MAX_BODY_CHARS {
        return Err(Error::Body);
    }
    Ok(chars)
}

pub(crate) fn replace_body(body: &str, old: &str, new: &str) -> Result<String, Error> {
    if old.is_empty() {
        return Err(Error::EmptyEdit);
    }
    let index = body.find(old).ok_or(Error::NoMatch)?;
    let next = index + old.chars().next().expect("nonempty").len_utf8();
    if body[next..].contains(old) {
        return Err(Error::AmbiguousMatch);
    }
    let mut edited = body.to_owned();
    edited.replace_range(index..index + old.len(), new);
    Ok(edited)
}

pub(crate) async fn shared_layers(
    db: &mut PgConnection,
    organization_id: Uuid,
    workspace_id: Uuid,
    personal: Option<Uuid>,
) -> sqlx::Result<Vec<Vec<InstructionItem>>> {
    let mut layers = Vec::new();
    for owner in [
        Some(Owner::Organization),
        Some(Owner::Workspace(workspace_id)),
        personal.map(Owner::Personal),
    ]
    .into_iter()
    .flatten()
    {
        layers.push(
            Namespace {
                organization_id,
                owner,
            }
            .list(db, true)
            .await?,
        );
    }
    Ok(layers)
}

pub(crate) fn item_list(items: Vec<InstructionItem>) -> InstructionItemList {
    let total_chars = items.iter().map(|item| item.body.chars().count()).sum();
    let (rendered, _) = render_instructions_xml(&[items.as_slice()], [], None);
    InstructionItemList {
        items,
        total_chars,
        max_items: MAX_ITEMS,
        max_item_chars: MAX_BODY_CHARS,
        max_total_chars: MAX_TOTAL_CHARS,
        rendered: rendered.unwrap_or_default(),
    }
}

fn escaped(ch: char, attr: bool) -> Option<&'static str> {
    match ch {
        '&' => Some("&amp;"),
        '<' => Some("&lt;"),
        '>' => Some("&gt;"),
        '"' if attr => Some("&quot;"),
        '\n' if attr => Some("&#10;"),
        '\r' => Some("&#13;"),
        '\t' if attr => Some("&#9;"),
        '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => {
            Some("\u{FFFD}")
        }
        _ => None,
    }
}

// Take a character prefix that fits after escaping, never a prefix of markup.
fn push_text(out: &mut String, text: &str, attr: bool, mut budget: usize) {
    for ch in text.chars() {
        let encoded = escaped(ch, attr);
        let len = encoded.map_or_else(|| ch.len_utf8(), str::len);
        if len > budget {
            break;
        }
        budget -= len;
        if let Some(encoded) = encoded {
            out.push_str(encoded);
        } else {
            out.push(ch);
        }
    }
}

/// Return XML and only the item revisions actually included in it.
pub(crate) fn render_instructions_xml<'a>(
    layers: &[&'a [InstructionItem]],
    entities: impl IntoIterator<Item = (&'static str, &'a str)>,
    layer_budget: Option<usize>,
) -> (Option<String>, Vec<&'a InstructionItem>) {
    const END: &str = "\n</instruction>\n";
    let budget = layer_budget.unwrap_or(usize::MAX);
    let mut xml = String::new();
    let mut included = Vec::new();
    for layer in layers {
        let start = xml.len();
        for item in layer.iter().filter(|item| item.enabled) {
            let mut block = format!(
                "<instruction scope=\"{}\" id=\"{}\" title=\"",
                scope_name(item.scope),
                item.id
            );
            push_text(&mut block, &item.title, true, usize::MAX);
            block.push_str("\">\n");
            push_text(&mut block, &item.body, false, usize::MAX);
            block.push_str(END);
            if xml.len() - start + block.len() <= budget {
                xml.push_str(&block);
                included.push(item);
            }
        }
    }
    for (scope, body) in entities {
        if body.trim().is_empty() {
            continue;
        }
        let start = xml.len();
        writeln!(xml, "<instruction scope=\"{scope}\">").unwrap();
        let body_budget = budget.saturating_sub(xml.len() - start + END.len());
        push_text(&mut xml, body, false, body_budget);
        xml.push_str(END);
    }
    (
        (!xml.is_empty()).then(|| format!("<instructions>\n{xml}</instructions>")),
        included,
    )
}

pub(crate) async fn render_layer(
    db: &mut PgConnection,
    organization_id: Uuid,
    owner: Owner,
) -> sqlx::Result<String> {
    let items = Namespace {
        organization_id,
        owner,
    }
    .list(db, true)
    .await?;
    Ok(render_instructions_xml(&[&items], [], None)
        .0
        .unwrap_or_default())
}
