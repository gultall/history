//! Flat arena. Every live child has exactly one parent. Detached nodes remain
//! owned by the arena until drop, including nodes replaced by a higher layer.
//! Parsing, merging, encoding, and drop use no recursion.
use super::{Buffer, Personal, Result, extend, push};
use crate::jsonc::{Lexer, Token, unsigned};
use core::ops::Range;

const INVALID: i64 = -22;

#[derive(PartialEq, Eq)]
enum Kind {
    Object,
    Array,
    Text(Range<usize>),
    Number(Range<usize>),
    Boolean(bool),
    Null,
}

impl Kind {
    fn close(&self) -> Option<u8> {
        match self {
            Self::Object => Some(b'}'),
            Self::Array => Some(b']'),
            _ => None,
        }
    }
}

struct Node {
    kind: Kind,
    key: Range<usize>,
    parent: usize,
    first: usize,
    last: usize,
    next: usize,
    personal: bool,
}

pub(super) struct Tree {
    bytes: Buffer<u8>,
    nodes: Buffer<Node>,
}

impl Tree {
    pub(super) fn new() -> Result<Self> {
        let mut tree = Self {
            bytes: Buffer::new(),
            nodes: Buffer::new(),
        };
        tree.node(0, 0..0, Kind::Object)?;
        Ok(tree)
    }

    fn node(&mut self, parent: usize, key: Range<usize>, kind: Kind) -> Result<usize> {
        let index = self.nodes.len();
        push(
            &mut self.nodes,
            Node {
                kind,
                key,
                parent,
                first: 0,
                last: 0,
                next: 0,
                personal: false,
            },
        )?;
        Ok(index)
    }

    fn append(nodes: &mut [Node], parent: usize, child: usize) {
        let last = nodes[parent].last;
        if last == 0 {
            nodes[parent].first = child;
        } else {
            nodes[last].next = child;
        }
        nodes[parent].last = child;
        nodes[child].next = 0;
        nodes[child].parent = parent;
    }

    // Return a matching child and its predecessor, or zero for a miss.
    fn find(nodes: &[Node], bytes: &[u8], parent: usize, key: &[u8]) -> (usize, usize) {
        let mut previous = 0;
        let mut child = nodes[parent].first;
        while child != 0 && &bytes[nodes[child].key.clone()] != key {
            previous = child;
            child = nodes[child].next;
        }
        (child, previous)
    }

    fn remove(&mut self, parent: usize, child: usize, previous: usize) {
        let next = self.nodes[child].next;
        if previous == 0 {
            self.nodes[parent].first = next;
        } else {
            self.nodes[previous].next = next;
        }
        if next == 0 {
            self.nodes[parent].last = previous;
        }
    }

    fn value(lexer: &mut Lexer<'_>, offset: usize) -> Result<Kind> {
        let absolute = |r: &Range<usize>| r.start + offset..r.end + offset;
        let kind = match &lexer.token {
            Token::Punctuation(b'{') => Kind::Object,
            Token::Punctuation(b'[') => Kind::Array,
            Token::String(r) => Kind::Text(absolute(r)),
            Token::Number(r) => Kind::Number(absolute(r)),
            Token::Boolean(value) => Kind::Boolean(*value),
            Token::Null => Kind::Null,
            _ => return Err(INVALID),
        };
        lexer.advance()?;
        Ok(kind)
    }

    pub(super) fn parse(&mut self, input: &[u8]) -> Result<usize> {
        let root = self.nodes.len();
        let offset = self.bytes.len();
        extend(&mut self.bytes, input)?;
        let mut lexer = Lexer::new(&mut self.bytes[offset..]);
        lexer.advance()?;
        let kind = Self::value(&mut lexer, offset)?;
        let mut parent = root;
        let mut descend = kind.close().is_some();
        let mut pending = Node {
            kind,
            key: 0..0,
            parent: 0,
            first: 0,
            last: 0,
            next: 0,
            personal: false,
        };
        'parse: loop {
            let index = self.nodes.len();
            push(&mut self.nodes, pending)?;
            if index != root {
                Self::append(&mut self.nodes, parent, index);
            }
            if descend {
                parent = index;
            } else {
                if index == root {
                    break;
                }
                Self::separator(&mut lexer, self.nodes[parent].kind.close().unwrap())?;
            }
            loop {
                let close = self.nodes[parent].kind.close().unwrap();
                if lexer.token != Token::Punctuation(close) {
                    break;
                }
                lexer.advance()?;
                if parent == root {
                    break 'parse;
                }
                parent = self.nodes[parent].parent;
                Self::separator(&mut lexer, self.nodes[parent].kind.close().unwrap())?;
            }
            let key = if self.nodes[parent].kind == Kind::Object {
                let Token::String(key) = &lexer.token else {
                    return Err(INVALID);
                };
                let key = key.clone();
                let mut prior = self.nodes[parent].first;
                while prior != 0 {
                    let span = &self.nodes[prior].key;
                    if lexer.bytes[span.start - offset..span.end - offset]
                        == lexer.bytes[key.clone()]
                    {
                        return Err(INVALID);
                    }
                    prior = self.nodes[prior].next;
                }
                lexer.advance()?;
                if lexer.token != Token::Punctuation(b':') {
                    return Err(INVALID);
                }
                lexer.advance()?;
                key.start + offset..key.end + offset
            } else {
                0..0
            };
            let kind = Self::value(&mut lexer, offset)?;
            descend = kind.close().is_some();
            pending = Node {
                kind,
                key,
                parent,
                first: 0,
                last: 0,
                next: 0,
                personal: false,
            };
        }
        if lexer.token == Token::End {
            Ok(root)
        } else {
            Err(INVALID)
        }
    }

    fn separator(lexer: &mut Lexer<'_>, close: u8) -> Result<()> {
        match lexer.token {
            Token::Punctuation(b',') => lexer.advance(),
            Token::Punctuation(byte) if byte == close => Ok(()),
            _ => Err(INVALID),
        }
    }

    pub(super) fn overlay(&mut self, layer: usize, policy: Option<Personal<'_>>) -> Result<()> {
        if self.nodes[layer].kind != Kind::Object {
            return Err(INVALID);
        }
        // The caller overlays immediately after parsing this layer. Mark its
        // decoded subtree so adopted objects retain member-level provenance.
        if policy.is_some() {
            for node in &mut self.nodes[layer..] {
                node.personal = true;
            }
        }
        let mut stack = Buffer::new();
        push(&mut stack, (0, self.nodes[layer].first))?;
        while let Some((parent, child)) = stack.pop() {
            if child == 0 {
                continue;
            }
            let next = self.nodes[child].next;
            if next != 0 {
                push(&mut stack, (parent, next))?;
            }
            let key = &self.bytes[self.nodes[child].key.clone()];
            if parent == 0 && policy.is_some_and(|policy| !policy.admits(key)) {
                continue;
            }
            let (existing, previous) = Self::find(&self.nodes, &self.bytes, parent, key);
            let personal = self.nodes[child].personal;
            if existing != 0
                && self.nodes[existing].kind == Kind::Object
                && self.nodes[child].kind == Kind::Object
            {
                self.nodes[existing].personal |= personal;
                push(&mut stack, (existing, self.nodes[child].first))?;
            } else {
                if existing != 0 {
                    self.remove(parent, existing, previous);
                }
                self.nodes[child].personal = personal;
                Self::append(&mut self.nodes, parent, child);
            }
        }
        Ok(())
    }

    pub(super) fn set(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<()> {
        let (existing, previous) = Self::find(&self.nodes, &self.bytes, 0, key);
        if existing != 0 {
            self.remove(0, existing, previous);
        }
        if let Some(value) = value {
            let child = self.parse(value)?;
            let start = self.bytes.len();
            extend(&mut self.bytes, key)?;
            self.nodes[child].key = start..self.bytes.len();
            Self::append(&mut self.nodes, 0, child);
        }
        Ok(())
    }

    pub(super) fn is_overridden(&self, parent: usize, key: &[u8]) -> bool {
        let (child, _) = Self::find(&self.nodes, &self.bytes, parent, key);
        child != 0 && self.nodes[child].personal
    }

    pub(super) fn unsigned(&self, key: &[u8]) -> Result<Option<u64>> {
        let (child, _) = Self::find(&self.nodes, &self.bytes, 0, key);
        if child == 0 {
            return Ok(None);
        }
        match &self.nodes[child].kind {
            Kind::Number(range) => unsigned(&self.bytes[range.clone()])
                .map(Some)
                .ok_or(INVALID),
            _ => Err(INVALID),
        }
    }

    pub(super) fn boolean(&self, key: &[u8]) -> Result<Option<bool>> {
        self.boolean_node(Self::find(&self.nodes, &self.bytes, 0, key).0)
    }

    pub(super) fn member(&self, object: usize, key: &[u8]) -> Option<usize> {
        let child = Self::find(&self.nodes, &self.bytes, object, key).0;
        (child != 0).then_some(child)
    }

    pub(super) fn members(&self, container: usize) -> impl Iterator<Item = usize> + '_ {
        core::iter::successors(
            (self.nodes[container].first != 0).then_some(self.nodes[container].first),
            |&item| (self.nodes[item].next != 0).then_some(self.nodes[item].next),
        )
    }

    pub(super) fn member_key(&self, node: usize) -> &[u8] {
        &self.bytes[self.nodes[node].key.clone()]
    }

    pub(super) fn is_null(&self, node: usize) -> bool {
        self.nodes[node].kind == Kind::Null
    }

    pub(super) fn is_array(&self, node: usize) -> bool {
        self.nodes[node].kind == Kind::Array
    }

    pub(super) fn is_object(&self, node: usize) -> bool {
        self.nodes[node].kind == Kind::Object
    }

    pub(super) fn value_string(&self, node: usize) -> Option<&[u8]> {
        match &self.nodes[node].kind {
            Kind::Text(range) => Some(&self.bytes[range.clone()]),
            _ => None,
        }
    }

    pub(super) fn take_boolean(&mut self, parent: usize, key: &[u8]) -> Result<Option<bool>> {
        if self.nodes[parent].kind != Kind::Object {
            return Err(INVALID);
        }
        let (child, previous) = Self::find(&self.nodes, &self.bytes, parent, key);
        let value = self.boolean_node(child)?;
        if value.is_some() {
            self.remove(parent, child, previous);
        }
        Ok(value)
    }

    pub(super) fn boolean_node(&self, child: usize) -> Result<Option<bool>> {
        if child == 0 {
            return Ok(None);
        }
        match self.nodes[child].kind {
            Kind::Boolean(value) => Ok(Some(value)),
            _ => Err(INVALID),
        }
    }

    pub(super) fn string(&self, key: &[u8]) -> Result<Option<&[u8]>> {
        self.string_in(0, key)
    }

    pub(super) fn object(&self, key: &[u8]) -> Result<Option<usize>> {
        let (child, _) = Self::find(&self.nodes, &self.bytes, 0, key);
        match child {
            0 => Ok(None),
            child if self.nodes[child].kind == Kind::Object => Ok(Some(child)),
            _ => Err(INVALID),
        }
    }

    pub(super) fn string_in(&self, parent: usize, key: &[u8]) -> Result<Option<&[u8]>> {
        let (child, _) = Self::find(&self.nodes, &self.bytes, parent, key);
        if child == 0 {
            return Ok(None);
        }
        match &self.nodes[child].kind {
            Kind::Text(range) => Ok(Some(&self.bytes[range.clone()])),
            _ => Err(INVALID),
        }
    }

    pub(super) fn strings(&self, key: &[u8]) -> Result<Option<impl Iterator<Item = &[u8]>>> {
        let (child, _) = Self::find(&self.nodes, &self.bytes, 0, key);
        if child == 0 {
            return Ok(None);
        }
        if !matches!(self.nodes[child].kind, Kind::Array) {
            return Err(INVALID);
        }
        let members = || {
            core::iter::successors(
                (self.nodes[child].first != 0).then_some(self.nodes[child].first),
                |&item| (self.nodes[item].next != 0).then_some(self.nodes[item].next),
            )
        };
        if !members().all(|item| matches!(self.nodes[item].kind, Kind::Text(_))) {
            return Err(INVALID);
        }
        Ok(Some(members().filter_map(
            |item| match &self.nodes[item].kind {
                Kind::Text(range) => Some(&self.bytes[range.clone()]),
                _ => None,
            },
        )))
    }

    pub(super) fn encode(&self, root: usize) -> Result<Buffer<u8>> {
        let mut out = Buffer::new();
        let mut index = root;
        loop {
            let node = &self.nodes[index];
            if index != root && self.nodes[node.parent].kind == Kind::Object {
                quote(&mut out, &self.bytes[node.key.clone()])?;
                push(&mut out, b':')?;
            }
            match &node.kind {
                Kind::Object => push(&mut out, b'{')?,
                Kind::Array => push(&mut out, b'[')?,
                Kind::Text(range) => quote(&mut out, &self.bytes[range.clone()])?,
                Kind::Number(range) => extend(&mut out, &self.bytes[range.clone()])?,
                Kind::Boolean(true) => extend(&mut out, b"true")?,
                Kind::Boolean(false) => extend(&mut out, b"false")?,
                Kind::Null => extend(&mut out, b"null")?,
            }
            if node.first != 0 {
                index = node.first;
                continue;
            }
            loop {
                let node = &self.nodes[index];
                if let Some(close) = node.kind.close() {
                    push(&mut out, close)?;
                }
                if index == root {
                    return Ok(out);
                }
                if node.next != 0 {
                    push(&mut out, b',')?;
                    index = node.next;
                    break;
                }
                index = node.parent;
            }
        }
    }
}

fn quote(out: &mut Buffer<u8>, text: &[u8]) -> Result<()> {
    push(out, b'"')?;
    for &byte in text {
        match byte {
            b'"' | b'\\' => extend(out, &[b'\\', byte])?,
            0..=31 => {
                let hex = b"0123456789abcdef";
                extend(
                    out,
                    &[
                        b'\\',
                        b'u',
                        b'0',
                        b'0',
                        hex[(byte >> 4) as usize],
                        hex[(byte & 15) as usize],
                    ],
                )?;
            }
            _ => push(out, byte)?,
        }
    }
    push(out, b'"')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(tree: &mut Tree, input: &[u8], policy: Option<Personal<'_>>) {
        let layer = tree.parse(input).unwrap();
        tree.overlay(layer, policy).unwrap();
    }

    #[test]
    fn recursive_merge_replacement_and_policy() {
        let mut tree = Tree::new().unwrap();
        apply(
            &mut tree,
            br#"{"nest":{"a":1,"b":[1,2]},"scalar":1,"protected":true}"#,
            None,
        );
        apply(
            &mut tree,
            r#"{/*machine*/"nest":{"b":[3],"c":"🐧"},"scalar":{"x":2},}"#.as_bytes(),
            None,
        );
        apply(
            &mut tree,
            br#"{"ne\u0073t":{"c":null},"scalar":[true,-1.5e+2],"protected":false}"#,
            Some(Personal {
                home: b"/home/root",
                keys: &["nest", "scalar"],
            }),
        );
        assert!(tree.is_overridden(0, b"nest"));
        assert!(tree.is_overridden(0, b"scalar"));
        assert!(!tree.is_overridden(0, b"protected"));
        assert!(!tree.is_overridden(0, b"missing"));
        assert_eq!(
            &*tree.encode(0).unwrap(),
            br#"{"nest":{"a":1,"b":[3],"c":null},"protected":true,"scalar":[true,-1.5e+2]}"#
        );
    }

    #[test]
    fn typed_string_uses_the_decoded_effective_value() {
        let mut tree = Tree::new().unwrap();
        apply(
            &mut tree,
            br#"{"font":"/usr/fonts/default.ttf","tab_width":4}"#,
            None,
        );
        apply(
            &mut tree,
            br#"{"font":"\u002fusr/fonts/alternate.ttf"}"#,
            Some(Personal {
                home: b"/home/user",
                keys: &["font"],
            }),
        );
        assert_eq!(
            tree.string(b"font"),
            Ok(Some(b"/usr/fonts/alternate.ttf".as_slice()))
        );
        assert_eq!(tree.string(b"tab_width"), Err(INVALID));
        assert_eq!(tree.string(b"absent"), Ok(None));
    }

    #[test]
    fn syntax_unicode_and_deep_nesting() {
        for invalid in [
            r#"{"a":1,"\u0061":2}"#,
            "{",
            "[1",
            "[1 2]",
            "[,]",
            "00",
            "-.5",
            "1e",
            "[]x",
            "{} {}",
            r#""\ud800""#,
            "/*unfinished",
        ] {
            assert!(
                Tree::new().unwrap().parse(invalid.as_bytes()).is_err(),
                "{invalid}"
            );
        }
        let mut tree = Tree::new().unwrap();
        let text = format!("{}null{}", "[".repeat(10000), "]".repeat(10000));
        let root = tree.parse(text.as_bytes()).unwrap();
        assert_eq!(&*tree.encode(root).unwrap(), text.as_bytes());
        let root = tree.parse(br#"["\u0000","\ud83d\udc27",]"#).unwrap();
        assert_eq!(
            &*tree.encode(root).unwrap(),
            r#"["\u0000","🐧"]"#.as_bytes()
        );
    }

    #[test]
    fn pin_and_inherit_preserve_other_personal_values() {
        let mut tree = Tree::new().unwrap();
        apply(
            &mut tree,
            br#"{"other":true,"ignored":0}"#,
            Some(Personal {
                home: b"/home/root",
                keys: &["other", "width"],
            }),
        );
        tree.set(b"width", Some(b"4")).unwrap();
        assert_eq!(&*tree.encode(0).unwrap(), br#"{"other":true,"width":4}"#);
        tree.set(b"width", None).unwrap();
        assert_eq!(&*tree.encode(0).unwrap(), br#"{"other":true}"#);
    }
}
