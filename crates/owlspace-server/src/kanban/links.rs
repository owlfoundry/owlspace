//! Card references in discussion Markdown, shared by comments and future Channels.

use std::collections::BTreeSet;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use url::Url;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CardReference {
    Id(Uuid),
    Number(i64),
}

impl CardReference {
    pub(super) const fn lookup(self) -> (Option<Uuid>, Option<i64>) {
        match self {
            Self::Id(id) => (Some(id), None),
            Self::Number(number) => (None, Some(number)),
        }
    }
}

/// Trusted origin and canonical path components for the discussion's Workspace.
#[derive(Clone, Copy)]
pub struct CardLinkScope<'a> {
    pub origin: &'a Url,
    /// Normalized PWA prefix, without a trailing slash (empty for the root).
    pub base_path: &'a str,
    pub organization: Option<&'a str>,
    pub workspace: &'a str,
}

/// Extract references from Markdown prose and link destinations without interpreting code.
#[must_use]
pub fn scan_card_references(markdown: &str, scope: CardLinkScope<'_>) -> BTreeSet<CardReference> {
    let mut refs = BTreeSet::new();
    let mut in_code = false;
    let mut prose = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(ref text) if !in_code => prose.push_str(text),
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Start(Tag::Link { ref dest_url, .. }) => refs.extend(scope.url_ref(dest_url)),
            _ => (),
        }
        if !matches!(
            event,
            Event::Text(_)
                | Event::Start(Tag::Emphasis | Tag::Strong)
                | Event::End(TagEnd::Emphasis | TagEnd::Strong)
        ) {
            scan_prose(&prose, scope, &mut refs);
            prose.clear();
        }
    }
    scan_prose(&prose, scope, &mut refs);
    refs
}

fn scan_prose(text: &str, scope: CardLinkScope<'_>, refs: &mut BTreeSet<CardReference>) {
    for word in text.split(|ch: char| {
        ch.is_whitespace() || matches!(ch, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'')
    }) {
        if word.starts_with("https://") || word.starts_with("http://") || word.starts_with('/') {
            refs.extend(scope.url_ref(word.trim_end_matches(['.', ',', ';', '!', '?'])));
            continue;
        }
        for (index, _) in word.match_indices('#') {
            if word[..index].ends_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '#')) {
                continue;
            }
            let rest = &word[index + 1..];
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if !rest[digits..].starts_with(|ch: char| ch.is_alphanumeric() || ch == '_') {
                refs.extend(number(&rest[..digits]));
            }
        }
    }
}

impl CardLinkScope<'_> {
    fn url_ref(self, destination: &str) -> Option<CardReference> {
        if !destination.starts_with('/')
            && !destination.starts_with("https://")
            && !destination.starts_with("http://")
        {
            return None;
        }
        let url = self.origin.join(destination).ok()?;
        if url.origin() != self.origin.origin()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        let mut path = url
            .path()
            .strip_prefix(self.base_path)?
            .strip_prefix('/')?
            .split('/');
        if let Some(org) = self.organization
            && path.next()? != org
        {
            return None;
        }
        if path.next()? != self.workspace || path.next()? != "cards" {
            return None;
        }
        let card = match path.next()? {
            "by-number" => number(path.next()?)?,
            id => CardReference::Id(Uuid::parse_str(id).ok()?),
        };
        path.next().is_none().then_some(card)
    }
}

fn number(value: &str) -> Option<CardReference> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value
        .parse::<i64>()
        .ok()
        .filter(|number| *number > 0)
        .map(CardReference::Number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_markdown_and_both_canonical_path_forms() {
        let origin = Url::parse("https://space.example").unwrap();
        let hosted = CardLinkScope {
            origin: &origin,
            base_path: "/app",
            organization: Some("team"),
            workspace: "work",
        };
        let local = CardLinkScope {
            base_path: "",
            organization: None,
            ..hosted
        };
        let uuid = Uuid::new_v4();
        let text = format!(
            "#1 `#2` [a](/app/team/work/cards/{uuid}) https://space.example/app/team/work/cards/by-number/3.\n\n> ~~~\n> #4\n> ~~~\n\nhttps://other.example/app/team/work/cards/by-number/5 <https://space.example/work/cards/by-number/6> [cross](/app/team/other/cards/by-number/7)\n\n`#8\ncode` #9a"
        );
        assert_eq!(
            scan_card_references(&text, hosted),
            BTreeSet::from([
                CardReference::Id(uuid),
                CardReference::Number(1),
                CardReference::Number(3)
            ])
        );
        assert_eq!(
            scan_card_references(&text, local),
            BTreeSet::from([CardReference::Number(1), CardReference::Number(6)])
        );
    }

    #[test]
    fn canonical_urls_require_the_configured_pwa_prefix() {
        let origin = Url::parse("https://space.example").unwrap();
        let scope = CardLinkScope {
            origin: &origin,
            base_path: "/team",
            organization: None,
            workspace: "work",
        };
        let text = "[valid](/team/work/cards/by-number/1) \
                    https://space.example/team/work/cards/by-number/2 \
                    [missing](/work/cards/by-number/3) \
                    [different](/teams/work/cards/by-number/4)";
        assert_eq!(
            scan_card_references(text, scope),
            BTreeSet::from([CardReference::Number(1), CardReference::Number(2),])
        );
    }
}
