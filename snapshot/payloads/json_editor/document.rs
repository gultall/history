//! Lossless document snapshots. The arena uses preorder indices and parent
//! links, so parsing, browsing and reclamation require constant stack space.
use crate::{Buffer, Result};
use core::ops::Range;
use gultall_settings::jsonc::{Lexer, Token};

const INVALID: i64 = -22;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Object,
    Array,
    String,
    Number,
    Boolean,
    Null,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::String,
        Self::Number,
        Self::Boolean,
        Self::Null,
        Self::Object,
        Self::Array,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Object => "Object",
            Self::Array => "Array",
            Self::String => "String",
            Self::Number => "Number",
            Self::Boolean => "Boolean",
            Self::Null => "Null",
        }
    }

    pub fn close(self) -> Option<u8> {
        match self {
            Self::Object => Some(b'}'),
            Self::Array => Some(b']'),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Array => "array",
            Self::String => "string",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Null => "null",
        }
    }
}

#[derive(Clone)]
pub(super) struct Node {
    pub kind: Kind,
    pub value: Range<usize>,
    pub key: Option<Range<usize>>,
    pub parent: Option<usize>,
    pub end: usize,
    pub expanded: bool,
    pub ordinal: usize,
    colon: Option<Range<usize>>,
    comma: Option<Range<usize>>,
}

pub(super) struct Document {
    source: Buffer<u8>,
    pub nodes: Buffer<Node>,
    comments: bool,
}

impl Document {
    pub fn parse(source: Buffer<u8>, comments: bool) -> Result<Self> {
        core::str::from_utf8(&source).map_err(|_| INVALID)?;
        let mut working = Buffer::new();
        working.append(&source)?;
        let mut lexer = Lexer::with_comments(&mut working, comments);
        let mut nodes = Buffer::<Node>::new();
        let mut parent: Option<usize> = None;
        let mut previous: Option<usize> = None;
        lexer.advance()?;
        loop {
            let mut key = None;
            let mut colon = None;
            let ordinal = if let Some(container) = parent {
                let node: &Node = &nodes[container];
                let close = node.kind.close().ok_or(INVALID)?;
                if let Some(child) = previous {
                    let child: &mut Node = &mut nodes[child];
                    if lexer.token == Token::Punctuation(b',') {
                        child.comma = Some(lexer.span());
                        lexer.advance()?;
                        if !comments && lexer.token == Token::Punctuation(close) {
                            return Err(INVALID);
                        }
                    } else if lexer.token != Token::Punctuation(close) {
                        return Err(INVALID);
                    }
                }
                if lexer.token == Token::Punctuation(close) {
                    let end = nodes.len();
                    let node = &mut nodes[container];
                    node.end = end;
                    node.value.end = lexer.span().end;
                    parent = node.parent;
                    previous = Some(container);
                    lexer.advance()?;
                    if parent.is_none() {
                        break;
                    }
                    continue;
                }
                if nodes[container].kind == Kind::Object {
                    if !matches!(lexer.token, Token::String(_)) {
                        return Err(INVALID);
                    }
                    key = Some(lexer.span());
                    lexer.advance()?;
                    if lexer.token != Token::Punctuation(b':') {
                        return Err(INVALID);
                    }
                    colon = Some(lexer.span());
                    lexer.advance()?;
                }
                previous.map_or(0, |child| nodes[child].ordinal + 1)
            } else {
                0
            };
            let kind = match lexer.token {
                Token::Punctuation(b'{') => Kind::Object,
                Token::Punctuation(b'[') => Kind::Array,
                Token::String(_) => Kind::String,
                Token::Number(_) => Kind::Number,
                Token::Boolean(_) => Kind::Boolean,
                Token::Null => Kind::Null,
                _ => return Err(INVALID),
            };
            let index = nodes.len();
            nodes.reserve_additional(1)?;
            nodes.push(Node {
                kind,
                value: lexer.span(),
                key,
                parent,
                end: index + 1,
                expanded: index == 0,
                ordinal,
                colon,
                comma: None,
            });
            lexer.advance()?;
            if kind.close().is_some() {
                parent = Some(index);
                previous = None;
            } else if parent.is_none() {
                break;
            } else {
                previous = Some(index);
            }
        }
        if lexer.token != Token::End {
            return Err(INVALID);
        }
        Ok(Self {
            source,
            nodes,
            comments,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.source
    }

    pub fn text(&self, range: Range<usize>) -> &str {
        // Parse validated the full document and lexer spans are UTF-8 boundaries.
        core::str::from_utf8(&self.source[range]).unwrap()
    }

    pub fn decoded<'a>(&self, range: Range<usize>, scratch: &'a mut Buffer<u8>) -> Result<&'a str> {
        core::str::from_utf8(key_value(&self.source[range], scratch)?).map_err(|_| INVALID)
    }

    pub fn snapshot(&self, comments: bool) -> Result<Self> {
        let mut copy = Buffer::new();
        copy.append(&self.source)?;
        let mut next = Self::parse(copy, comments)?;
        for (new, old) in next.nodes.iter_mut().zip(self.nodes.iter()) {
            new.expanded = old.expanded;
        }
        Ok(next)
    }

    pub fn undo_snapshot(&self) -> Result<Self> {
        let mut source = Buffer::new();
        source.append(&self.source)?;
        let mut nodes = Buffer::new();
        nodes.reserve(self.nodes.len())?;
        for node in &*self.nodes {
            nodes.push(node.clone());
        }
        Ok(Self {
            source,
            nodes,
            comments: self.comments,
        })
    }

    pub fn rows(&self) -> impl Iterator<Item = (usize, usize)> {
        let mut next = 0;
        let mut depth = 0;
        core::iter::from_fn(move || {
            let index = next;
            let node = self.nodes.get(index)?;
            let row = (index, depth);
            if node.expanded && index + 1 < node.end {
                next += 1;
                depth += 1;
            } else {
                next = node.end;
                let mut ancestor = node.parent;
                while let Some(parent) = ancestor {
                    if self.nodes[parent].end > next {
                        break;
                    }
                    ancestor = self.nodes[parent].parent;
                    depth -= 1;
                }
            }
            Some(row)
        })
    }

    fn splice(&self, edits: &[(Range<usize>, &[u8])]) -> Result<Self> {
        let mut bytes = Buffer::new();
        let mut at = 0;
        for (removed, added) in edits {
            bytes.append(&self.source[at..removed.start])?;
            bytes.append(added)?;
            at = removed.end;
        }
        bytes.append(&self.source[at..])?;
        Self::parse(bytes, self.comments)
    }

    pub fn edit(&mut self, index: usize, value: &[u8]) -> Result<()> {
        if self.nodes[index].kind.close().is_some() {
            return Err(INVALID);
        }
        let count = value_count(value)?;
        let span = self.nodes[index].value.clone();
        let mut next = self.splice(&[(span, value)])?;
        for (index_old, old) in self.nodes.iter().enumerate() {
            let index_new = index_old + if index_old > index { count - 1 } else { 0 };
            next.nodes[index_new].expanded = old.expanded;
        }
        *self = next;
        Ok(())
    }

    pub fn rename(&mut self, index: usize, key: &[u8]) -> Result<()> {
        let span = self.nodes[index].key.clone().ok_or(INVALID)?;
        let mut scratch = Buffer::new();
        let decoded = key_value(key, &mut scratch)?;
        let parent = self.nodes[index].parent.ok_or(INVALID)?;
        self.unique_key(parent, Some(index), decoded)?;
        let mut next = self.splice(&[(span, key)])?;
        for (new, old) in next.nodes.iter_mut().zip(self.nodes.iter()) {
            new.expanded = old.expanded;
        }
        *self = next;
        Ok(())
    }

    fn unique_key(&self, parent: usize, except: Option<usize>, key: &[u8]) -> Result<()> {
        let mut scratch = Buffer::new();
        for child in self.children(parent).filter(|&child| Some(child) != except) {
            let span = self.nodes[child].key.clone().ok_or(INVALID)?;
            if key_value(&self.source[span], &mut scratch)? == key {
                return Err(-17);
            }
        }
        Ok(())
    }

    pub fn children(&self, parent: usize) -> impl Iterator<Item = usize> {
        let mut index = parent + 1;
        core::iter::from_fn(move || {
            if index >= self.nodes[parent].end {
                return None;
            }
            let item = index;
            index = self.nodes[index].end;
            Some(item)
        })
    }

    /// Append to a selected container, or insert before a selected array
    /// element when its parent is explicitly selected by the caller.
    pub fn insert(
        &mut self,
        parent: usize,
        before: Option<usize>,
        key: Option<&[u8]>,
        value: &[u8],
    ) -> Result<usize> {
        let container = &self.nodes[parent];
        match (container.kind, key) {
            (Kind::Object, Some(key)) => {
                let mut scratch = Buffer::new();
                self.unique_key(parent, None, key_value(key, &mut scratch)?)?;
            }
            (Kind::Array, None) => {}
            _ => return Err(INVALID),
        }
        let count = value_count(value)?;
        let mut member = Buffer::new();
        let index;
        let at;
        if let Some(child) = before {
            if self.nodes[child].parent != Some(parent) {
                return Err(INVALID);
            }
            let child_node = &self.nodes[child];
            at = child_node.key.as_ref().unwrap_or(&child_node.value).start;
            index = child;
        } else {
            index = container.end;
            if let Some(child) = self.children(parent).last() {
                let node = &self.nodes[child];
                at = node.comma.as_ref().unwrap_or(&node.value).end;
                member.append(if node.comma.is_some() { b" " } else { b", " })?;
            } else {
                at = container.value.end - 1;
            }
        }
        if let Some(key) = key {
            member.append(key)?;
            member.append(b": ")?;
        }
        member.append(value)?;
        if before.is_some() {
            member.append(b", ")?;
        }
        let mut next = self.splice(&[(at..at, &member)])?;
        for old in 0..self.nodes.len() {
            let new = if old >= index { old + count } else { old };
            next.nodes[new].expanded = self.nodes[old].expanded;
        }
        next.nodes[parent].expanded = true;
        *self = next;
        Ok(index)
    }

    pub fn neighbor(&self, index: usize, down: bool) -> Option<usize> {
        let node = &self.nodes[index];
        let parent = node.parent?;
        if self.nodes[parent].kind != Kind::Array {
            return None;
        }
        if down {
            (node.end < self.nodes[parent].end).then_some(node.end)
        } else {
            self.children(parent)
                .take_while(|&child| child < index)
                .last()
        }
    }

    /// Exchange adjacent value spans. Trivia and separators between items stay
    /// in their source positions. Comments inside a subtree move with it.
    pub fn move_item(&mut self, index: usize, down: bool) -> Result<usize> {
        let other = self.neighbor(index, down).ok_or(INVALID)?;
        let first = index.min(other);
        let second = index.max(other);
        let end = self.nodes[second].end;
        let a = self.nodes[first].value.clone();
        let b = self.nodes[second].value.clone();
        let mut next =
            self.splice(&[(a.clone(), &self.source[b.clone()]), (b, &self.source[a])])?;
        let old_order = (0..first)
            .chain(second..end)
            .chain(first..second)
            .chain(end..self.nodes.len());
        for (new, old) in next.nodes.iter_mut().zip(old_order) {
            new.expanded = self.nodes[old].expanded;
        }
        *self = next;
        Ok(if down { first + end - second } else { first })
    }

    pub fn remove(&mut self, index: usize) -> Result<usize> {
        let node = &self.nodes[index];
        let parent = node.parent.ok_or(INVALID)?;
        let mut edits = Buffer::new();
        edits.reserve(4)?;
        if node.comma.is_none()
            && let Some(previous) = self.children(parent).take_while(|&i| i < index).last()
            && let Some(comma) = &self.nodes[previous].comma
        {
            edits.push((comma.clone(), &[][..]));
        }
        // Keep trivia between the key, colon, value and separator. A removed
        // subtree owns all content inside its opening and closing delimiters.
        if let Some(key) = &node.key {
            edits.push((key.clone(), &[][..]));
        }
        if let Some(colon) = &node.colon {
            edits.push((colon.clone(), &[][..]));
        }
        edits.push((node.value.clone(), &[][..]));
        if let Some(comma) = &node.comma {
            edits.push((comma.clone(), &[][..]));
        }
        let mut next = self.splice(&edits)?;
        for old in (0..index).chain(node.end..self.nodes.len()) {
            let new = if old >= node.end {
                old - (node.end - index)
            } else {
                old
            };
            next.nodes[new].expanded = self.nodes[old].expanded;
        }
        *self = next;
        Ok(parent)
    }
}

fn key_value<'a>(input: &[u8], bytes: &'a mut Buffer<u8>) -> Result<&'a [u8]> {
    bytes.clear();
    bytes.append(input)?;
    let mut lexer = Lexer::with_comments(bytes, false);
    lexer.advance()?;
    let Token::String(span) = &lexer.token else {
        return Err(INVALID);
    };
    let span = span.clone();
    lexer.advance()?;
    if lexer.token != Token::End {
        return Err(INVALID);
    }
    Ok(&bytes[span])
}

fn value_count(input: &[u8]) -> Result<usize> {
    let mut bytes = Buffer::new();
    bytes.append(input)?;
    Ok(Document::parse(bytes, false)?.nodes.len())
}

/// Encode the text from a form as a JSON string token.
pub fn quote(text: &[u8]) -> Result<Buffer<u8>> {
    let mut result = Buffer::new();
    result.append(b"\"")?;
    for &byte in text {
        match byte {
            b'"' => result.append(b"\\\"")?,
            b'\\' => result.append(b"\\\\")?,
            0..=31 => {
                let hex = b"0123456789abcdef";
                result.append(&[
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    hex[(byte >> 4) as usize],
                    hex[(byte & 15) as usize],
                ])?;
            }
            _ => result.append(&[byte])?,
        }
    }
    result.append(b"\"")?;
    Ok(result)
}

pub fn number(input: &[u8]) -> Result<&[u8]> {
    let input = input.trim_ascii();
    let mut bytes = Buffer::new();
    bytes.append(input)?;
    let mut lexer = Lexer::with_comments(&mut bytes, false);
    lexer.advance()?;
    if !matches!(lexer.token, Token::Number(_)) {
        return Err(INVALID);
    }
    lexer.advance()?;
    if lexer.token != Token::End {
        return Err(INVALID);
    }
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(bytes: &[u8], comments: bool) -> Result<Document> {
        let mut source = Buffer::new();
        source.append(bytes)?;
        Document::parse(source, comments)
    }

    #[test]
    fn preference_replaces_only_the_selected_token() {
        let bytes = br#"{
    // personal preference
    "tab-width": 4, /* columns */
    "unrelated": {"literal":"\uD83D\uDE03", "number": -1.00E-2,},
}
"#;
        let mut doc = parse(bytes, true).unwrap();
        assert_eq!(doc.bytes(), bytes);
        assert_eq!(doc.rows().collect::<Vec<_>>(), [(0, 0), (1, 1), (2, 1)]);
        assert!(doc.edit(1, b"4e").is_err());
        assert_eq!(doc.bytes(), bytes);
        doc.edit(1, b"8").unwrap();
        let expected = core::str::from_utf8(bytes).unwrap().replace(": 4,", ": 8,");
        assert_eq!(doc.bytes(), expected.as_bytes());
        doc.nodes[2].expanded = true;
        assert_eq!(
            doc.rows().collect::<Vec<_>>(),
            [(0, 0), (1, 1), (2, 1), (3, 2), (4, 2)]
        );
        doc.rename(1, br#""tab\u002dwidth""#).unwrap();
        assert_eq!(doc.nodes[3].kind, Kind::String);
        assert!(doc.nodes[2].expanded);
        assert_eq!(doc.rename(1, br#""unrelat\u0065d""#), Err(-17));
    }

    #[test]
    fn nested_strict_json_splices_keep_typed_values_and_order() {
        let bytes = br#"{"items":[{"flag":true},null],"drop":123,"nested":[]}"#;
        let mut doc = parse(bytes, false).unwrap();
        let inserted = doc.insert(1, Some(4), None, b"-2.1e+6").unwrap();
        assert_eq!(inserted, 4);
        assert_eq!(doc.nodes[inserted].kind, Kind::Number);
        assert_eq!(doc.nodes[inserted + 1].kind, Kind::Null);
        doc.edit(3, b"false").unwrap();
        doc.remove(6).unwrap();
        doc.rename(7 - 1, br#""other""#).unwrap();
        let extra = doc.insert(6, None, None, br#"{"new":[null]}"#).unwrap();
        assert_eq!(doc.nodes[extra].kind, Kind::Object);
        assert_eq!(
            doc.bytes(),
            br#"{"items":[{"flag":false},-2.1e+6, null],"other":[{"new":[null]}]}"#
        );
        assert_eq!(parse(doc.bytes(), false).unwrap().nodes.len(), 10);
    }

    #[test]
    fn removal_preserves_surrounding_comments_and_valid_punctuation() {
        let mut doc = parse(
            br#"{"a" /* key */ : /* val */ 1 /* after */, /* next */ "b":2,}"#,
            true,
        )
        .unwrap();
        doc.remove(1).unwrap();
        assert_eq!(
            doc.bytes(),
            br#"{ /* key */  /* val */  /* after */ /* next */ "b":2,}"#
        );
        doc.remove(1).unwrap();
        assert_eq!(
            doc.bytes(),
            br#"{ /* key */  /* val */  /* after */ /* next */ }"#
        );
        doc.insert(0, None, Some(br#""c""#), b"null").unwrap();
        assert_eq!(doc.nodes[1].kind, Kind::Null);
        let mut array = parse(b"[true, false]", false).unwrap();
        array.remove(2).unwrap();
        assert_eq!(array.bytes(), b"[true ]");
        array.remove(1).unwrap();
        assert_eq!(array.bytes(), b"[ ]");
    }

    #[test]
    fn malformed_documents_and_invalid_scalar_edits_are_rejected() {
        for malformed in [
            b"1e".as_slice(),
            b"1 2",
            b"[0 1]",
            b"[0,]",
            b"/*comment*/ 4",
            br#"{"n":01}"#,
            br#""\uDC00""#,
            b"\xff",
        ] {
            assert!(parse(malformed, false).is_err(), "{malformed:?}");
        }
        assert!(parse(b"[/* unfinished", true).is_err());
        let mut doc = parse(b"true", false).unwrap();
        for value in [b"null false".as_slice(), b"/*x*/3"] {
            assert_eq!(doc.edit(0, value), Err(-22));
        }
        assert_eq!(doc.bytes(), b"true");
    }

    #[test]
    fn moving_adjacent_subtrees_keeps_their_internal_comments_and_slot_trivia() {
        let mut doc = parse(
            br#"[{"v":[/* inside */4]}, /* separator */ 9, // tail
null,]"#,
            true,
        )
        .unwrap();
        doc.nodes[1].expanded = true;
        doc.nodes[2].expanded = true;
        let moved = doc.move_item(1, true).unwrap();
        assert_eq!(moved, 2);
        assert_eq!(
            doc.bytes(),
            br#"[9, /* separator */ {"v":[/* inside */4]}, // tail
null,]"#
        );
        assert!(doc.nodes[2].expanded);
        assert!(doc.nodes[3].expanded);
        assert!(doc.neighbor(1, false).is_none());
        assert_eq!(doc.move_item(moved, false).unwrap(), 1);
        assert_eq!(
            doc.bytes(),
            br#"[{"v":[/* inside */4]}, /* separator */ 9, // tail
null,]"#
        );
    }

    #[test]
    fn typed_strings_and_numbers_encode_without_unrelated_edits() {
        let mut doc = parse(br#"{"old":"first","keep":"\u0062"}"#, false).unwrap();
        let quoted = quote(b"one \"two\" \\ three\n").unwrap();
        doc.edit(1, &quoted).unwrap();
        let mut scratch = Buffer::new();
        assert_eq!(
            doc.decoded(doc.nodes[1].value.clone(), &mut scratch)
                .unwrap(),
            "one \"two\" \\ three\n"
        );
        assert!(doc.bytes().ends_with(br#","keep":"\u0062"}"#));
        assert_eq!(number(b" 1.25e-2 ").unwrap(), b"1.25e-2");
        for invalid in [b"true".as_slice(), b"0 0", b"1e", b"01"] {
            assert_eq!(number(invalid), Err(-22));
        }
        let mut root = parse(b"null", false).unwrap();
        root.edit(0, b"[]").unwrap();
        root.insert(0, None, None, b"1").unwrap();
        assert_eq!(root.bytes(), b"[1]");
    }

    #[test]
    fn deeply_nested_documents_use_iterative_tree_operations() {
        let mut input = vec![b'['; 8192];
        input.push(b'0');
        input.extend(core::iter::repeat_n(b']', 8192));
        let mut doc = parse(&input, false).unwrap();
        assert_eq!(doc.nodes.len(), 8193);
        for node in doc.nodes.iter_mut() {
            node.expanded = true;
        }
        assert_eq!(doc.rows().last(), Some((8192, 8192)));
        doc.edit(8192, b"null").unwrap();
        assert_eq!(doc.nodes[8192].kind, Kind::Null);
        assert!(doc.nodes[8191].expanded);
    }
}
