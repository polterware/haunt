//! The `haunt://` links Dispatch opens: `haunt://project/<project-id>/<kind>/<id-or-slug>`.
//!
//! The parser is pure so the URL shapes Dispatch builds are checked without a
//! window. The app resolves an open link against the store and opens the
//! project and the record's page; a link that names nothing shows the "Link not
//! found" toast and changes no route.

/// What a `haunt://` link points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RecordKind {
    Card,
    Milestone,
    Canvas,
    Doc,
    Rule,
    /// A Structure node (the `change_ops` entity is `node`).
    Node,
}

impl RecordKind {
    /// Reads the kind segment; the plural forms Dispatch may build are accepted.
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "card" | "cards" => Some(Self::Card),
            "milestone" | "milestones" => Some(Self::Milestone),
            "canvas" | "canvases" => Some(Self::Canvas),
            "doc" | "docs" => Some(Self::Doc),
            "rule" | "rules" => Some(Self::Rule),
            "node" | "nodes" | "structure" => Some(Self::Node),
            _ => None,
        }
    }

    /// The kind the core's record conversations take.
    pub fn param(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Milestone => "milestone",
            Self::Canvas => "canvas",
            Self::Doc => "doc",
            Self::Rule => "rule",
            Self::Node => "node",
        }
    }
}

/// One parsed `haunt://` link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeepLink {
    pub project_id: String,
    pub kind: RecordKind,
    /// A record's id or slug, percent-decoded.
    pub id: String,
}

/// Parses `haunt://project/<project-id>/<kind>/<id-or-slug>`; anything else is none.
pub fn parse(url: &str) -> Option<DeepLink> {
    let rest = url.strip_prefix("haunt://")?;
    // A query or fragment belongs to the link's caller, never to the record.
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let rest = rest.trim_end_matches('/');
    let mut parts = rest.split('/');
    if parts.next()? != "project" {
        return None;
    }
    let project_id = percent_decode(parts.next()?);
    let kind = RecordKind::parse(parts.next()?)?;
    let id = percent_decode(parts.next()?);
    if parts.next().is_some() || project_id.is_empty() || id.is_empty() {
        return None;
    }
    Some(DeepLink {
        project_id,
        kind,
        id,
    })
}

/// Decodes `%XX` escapes; a malformed escape stays as written.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = |byte: u8| match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            };
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_each_record_kind() {
        let link = parse("haunt://project/p-1/card/link-card").expect("card");
        assert_eq!(link.project_id, "p-1");
        assert_eq!(link.kind, RecordKind::Card);
        assert_eq!(link.id, "link-card");
        assert_eq!(
            parse("haunt://project/p-1/milestone/ms-1").map(|link| link.kind),
            Some(RecordKind::Milestone)
        );
        assert_eq!(
            parse("haunt://project/p-1/canvas/cv-1").map(|link| link.kind),
            Some(RecordKind::Canvas)
        );
        assert_eq!(
            parse("haunt://project/p-1/doc/doc-1").map(|link| link.kind),
            Some(RecordKind::Doc)
        );
        assert_eq!(
            parse("haunt://project/p-1/rule/rule-1").map(|link| link.kind),
            Some(RecordKind::Rule)
        );
        assert_eq!(
            parse("haunt://project/p-1/node/node-1").map(|link| link.kind),
            Some(RecordKind::Node)
        );
        assert_eq!(
            parse("haunt://project/p-1/structure/node-1").map(|link| link.kind),
            Some(RecordKind::Node)
        );
        assert_eq!(
            parse("haunt://project/p-1/cards/link-card").map(|link| link.kind),
            Some(RecordKind::Card)
        );
    }

    #[test]
    fn decodes_percent_escapes_and_drops_a_trailing_slash() {
        let link = parse("haunt://project/p%201/card/a%20b/?x=1#top").expect("link");
        assert_eq!(link.project_id, "p 1");
        assert_eq!(link.id, "a b");
        assert_eq!(
            parse("haunt://project/p-1/card/100%25").map(|link| link.id),
            Some("100%".to_string())
        );
        assert_eq!(
            parse("haunt://project/p-1/card/bad%zz").map(|link| link.id),
            Some("bad%zz".to_string())
        );
    }

    #[test]
    fn rejects_everything_else() {
        assert!(parse("https://project/p-1/card/c-1").is_none());
        assert!(parse("Dispatch://project/p-1/card/c-1").is_none());
        assert!(parse("haunt://project/p-1/card").is_none());
        assert!(parse("haunt://project/p-1/card/c-1/extra").is_none());
        assert!(parse("haunt://project//card/c-1").is_none());
        assert!(parse("haunt://project/p-1/bogus/c-1").is_none());
        assert!(parse("haunt://other/p-1/card/c-1").is_none());
        assert!(parse("haunt://").is_none());
    }
}
