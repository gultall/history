//! Line-oriented TextMate rules with an owned Oniguruma expression per pattern.

use super::regex::{CAPTURES, Match, Regex, Region};
use crate::{desktop::Result, storage::Buffer};
use core::ops::Range;
use gultall_settings::{Settings, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Style {
    #[default]
    Text,
    Comment,
    String,
    Escape,
    Keyword,
    Number,
    Name,
    Invalid,
}

impl Style {
    fn scope(name: &[u8]) -> Option<Self> {
        name.rsplit(|byte| byte.is_ascii_whitespace())
            .find_map(Self::single_scope)
    }

    fn single_scope(name: &[u8]) -> Option<Self> {
        for (prefix, style) in [
            (&b"comment"[..], Self::Comment),
            (b"constant.character.escape", Self::Escape),
            (b"string", Self::String),
            (b"keyword", Self::Keyword),
            (b"storage", Self::Keyword),
            (b"constant", Self::Number),
            (b"entity.name", Self::Name),
            (b"support", Self::Name),
            (b"invalid", Self::Invalid),
        ] {
            if name
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest[0] == b'.')
            {
                return Some(style);
            }
        }
        None
    }

    pub(super) fn color(self) -> Option<u32> {
        Some(match self {
            Self::Text => return None,
            Self::Comment => 0x00a6b694,
            Self::String => 0x00f3bc91,
            Self::Escape => 0x00f0d585,
            Self::Keyword => 0x00c7b2ff,
            Self::Number => 0x009adfc9,
            Self::Name => 0x009ccfff,
            Self::Invalid => 0x00ff9da5,
        })
    }
}

type Id = u16;
type Captures = [Option<Style>; CAPTURES];
const ROOT: Id = 0;
const RULE_LIMIT: usize = 512;
const EXPANSION_LIMIT: usize = 8192;
const INCLUDE_DEPTH: usize = 48;
const STACK_DEPTH: usize = 32;
const MAX_TRANSITIONS: usize = 2048;
const MAX_SEARCHES: usize = 8192;
#[cfg(not(test))]
const MAX_LINE_NS: u64 = 12_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct State {
    ids: [Id; STACK_DEPTH],
    ends: [u16; STACK_DEPTH],
    len: usize,
}

impl State {
    fn context(&self) -> Id {
        self.ids[..self.len].last().copied().unwrap_or(ROOT)
    }

    fn push(&mut self, id: Id, end: u16) -> Result<()> {
        *self.ids.get_mut(self.len).ok_or(-75)? = id;
        self.ends[self.len] = end;
        self.len += 1;
        Ok(())
    }

    fn resolved_end(&self) -> u16 {
        self.ends[..self.len].last().copied().unwrap_or(0)
    }

    fn pop(&mut self) {
        self.len -= 1;
        self.ids[self.len] = ROOT;
        self.ends[self.len] = 0;
    }
}

struct CapturedEnd {
    template: Buffer<u8>,
    reference: Range<usize>,
    group: usize,
}

impl CapturedEnd {
    fn compile(&self, captured: &str) -> Result<Regex> {
        let mut pattern = Buffer::new();
        pattern.append(&self.template[..self.reference.start])?;
        pattern.append(b"(?:")?;
        // Quote ASCII bytes even in extended mode and preserve UTF-8 scalars.
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for byte in captured.bytes() {
            if byte.is_ascii() {
                pattern.append(&[
                    b'\\',
                    b'x',
                    HEX[(byte >> 4) as usize],
                    HEX[(byte & 15) as usize],
                ])?;
            } else {
                pattern.append(&[byte])?;
            }
        }
        pattern.append(b")")?;
        pattern.append(&self.template[self.reference.end..])?;
        Regex::compile(&pattern)
    }
}

enum End {
    Fixed(Regex),
    Captured(CapturedEnd),
}

impl End {
    fn compile(pattern: &[u8]) -> Result<Self> {
        let mut escapes = pattern.iter().copied().enumerate();
        let mut reference = None;
        while let Some((index, byte)) = escapes.next() {
            if byte != b'\\' {
                continue;
            }
            if let Some((_, digit @ b'1'..=b'9')) = escapes.next() {
                if reference.is_some() || pattern.get(index + 2).is_some_and(u8::is_ascii_digit) {
                    return Err(-22);
                }
                reference = Some((index..index + 2, usize::from(digit - b'0')));
            }
        }
        match reference {
            None => Regex::compile(pattern).map(Self::Fixed),
            Some((reference, group)) => {
                let mut template = Buffer::new();
                template.append(pattern)?;
                Ok(Self::Captured(CapturedEnd {
                    template,
                    reference,
                    group,
                }))
            }
        }
    }
}

struct ResolvedEnd {
    rule: Id,
    key: Range<usize>,
    regex: Regex,
}

struct EndCache {
    bytes: Buffer<u8>,
    entries: Buffer<ResolvedEnd>,
}

impl EndCache {
    fn resolve(&mut self, rule: Id, end: &CapturedEnd, matched: Match, line: &str) -> Result<u16> {
        let captured = match matched.group(end.group) {
            Some(span) => line.get(span).ok_or(-22)?,
            None => "",
        };
        // A compiled closing pattern is shared by every matching opener.
        // Cached line states keep stable indexes for the life of this grammar.
        if let Some(index) = self.entries.iter().rposition(|entry| {
            entry.rule == rule && self.bytes[entry.key.clone()] == *captured.as_bytes()
        }) {
            return Ok(index as u16 + 1);
        }
        let key_index = u16::try_from(self.entries.len() + 1).map_err(|_| -75)?;
        let regex = end.compile(captured)?;
        self.entries.reserve_additional(1)?;
        let start = self.bytes.len();
        self.bytes.append(captured.as_bytes())?;
        self.entries.push(ResolvedEnd {
            rule,
            key: start..self.bytes.len(),
            regex,
        });
        Ok(key_index)
    }
}

struct Rule {
    expression: Option<Regex>,
    end: Option<End>,
    style: Option<Style>,
    content: Option<Style>,
    captures: Captures,
    ends: Captures,
    end_last: bool,
    children: Buffer<Id>,
    candidates: Buffer<Id>,
}

struct LineBudget {
    remaining: usize,
    #[cfg(not(test))]
    deadline: u64,
}

impl LineBudget {
    fn new() -> Self {
        Self {
            remaining: MAX_SEARCHES,
            #[cfg(not(test))]
            deadline: gultall_syscall::monotonic_time().saturating_add(MAX_LINE_NS),
        }
    }

    fn search(
        &mut self,
        pattern: &Regex,
        region: &mut Region,
        text: &str,
        pos: usize,
    ) -> Result<Option<Match>> {
        self.remaining = self.remaining.checked_sub(1).ok_or(-75)?;
        #[cfg(not(test))]
        if self.remaining.is_multiple_of(32) && gultall_syscall::monotonic_time() >= self.deadline {
            return Err(-110);
        }
        pattern.search(region, text, pos)
    }
}

struct Loader<'a> {
    rules: Buffer<Rule>,
    names: Buffer<(&'a [u8], Id)>,
    visits: usize,
}

fn string<'a>(rule: Value<'a>, key: &str) -> Result<Option<&'a [u8]>> {
    rule.member(key)?
        .map(|value| value.string().ok_or(-22))
        .transpose()
}

fn captures(value: Option<Value<'_>>, regex: Option<&Regex>) -> Result<Captures> {
    let mut result = [None; CAPTURES];
    if let (Some(value), Some(regex)) = (value, regex) {
        for (key, value) in value.members()? {
            let style = string(value, "name")?.and_then(Style::scope);
            let key_text = core::str::from_utf8(key).map_err(|_| -22)?;
            if let Ok(index) = key_text.parse::<usize>() {
                if let Some(slot) = result.get_mut(index) {
                    *slot = style;
                }
            } else {
                for &index in regex.named_groups(key) {
                    if let Some(slot) = result.get_mut(index as usize) {
                        *slot = style;
                    }
                }
            }
        }
    }
    Ok(result)
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            expression: None,
            end: None,
            style: None,
            content: None,
            captures: [None; CAPTURES],
            ends: [None; CAPTURES],
            end_last: false,
            children: Buffer::new(),
            candidates: Buffer::new(),
        }
    }
}

impl<'a> Loader<'a> {
    fn slot(&mut self) -> Result<Id> {
        let id = self.rules.len();
        if id >= RULE_LIMIT {
            return Err(-27);
        }
        self.rules.reserve_additional(1)?;
        self.rules.push(Rule::default());
        Ok(id as Id)
    }

    fn patterns(&mut self, patterns: Option<Value<'a>>, depth: usize) -> Result<Buffer<Id>> {
        let mut children = Buffer::new();
        if let Some(patterns) = patterns {
            for value in patterns.array()? {
                let id = match string(value, "include")? {
                    Some(b"$self" | b"$base") => ROOT,
                    Some(reference) if reference.starts_with(b"#") => {
                        self.names
                            .iter()
                            .find(|(name, _)| *name == &reference[1..])
                            .ok_or(-22)?
                            .1
                    }
                    // Scope-qualified includes belong to other grammar bundles.
                    Some(_) => continue,
                    None => {
                        let id = self.slot()?;
                        self.read(id, value, depth)?;
                        id
                    }
                };
                children.reserve_additional(1)?;
                children.push(id);
            }
        }
        Ok(children)
    }

    fn read(&mut self, id: Id, value: Value<'a>, depth: usize) -> Result<()> {
        if depth == INCLUDE_DEPTH || value.member("while")?.is_some() {
            return Err(-22);
        }
        let matched = string(value, "match")?;
        let begin = string(value, "begin")?;
        let end = string(value, "end")?;
        if begin.is_some() != end.is_some() || matched.is_some() && begin.is_some() {
            return Err(-22);
        }
        let children = self.patterns(value.member("patterns")?, depth + 1)?;
        let begin_captures = value.member("beginCaptures")?.or(value.member("captures")?);
        let expression = matched.or(begin).map(Regex::compile).transpose()?;
        let end = end.map(End::compile).transpose()?;
        let probe;
        let end_regex = match end.as_ref() {
            Some(End::Fixed(regex)) => Some(regex),
            Some(End::Captured(template)) => {
                probe = template.compile("")?;
                Some(&probe)
            }
            None => None,
        };
        self.rules[id as usize] = Rule {
            captures: captures(begin_captures, expression.as_ref())?,
            ends: captures(
                value.member("endCaptures")?.or(value.member("captures")?),
                end_regex,
            )?,
            expression,
            end,
            style: string(value, "name")?.and_then(Style::scope),
            content: string(value, "contentName")?.and_then(Style::scope),
            end_last: value
                .member("applyEndPatternLast")?
                .map(|value| value.boolean())
                .transpose()?
                .unwrap_or(false),
            children,
            candidates: Buffer::new(),
        };
        Ok(())
    }

    fn expand(
        &mut self,
        id: Id,
        active: &mut [Id; INCLUDE_DEPTH],
        depth: usize,
        out: &mut Buffer<Id>,
    ) -> Result<()> {
        // Count visits to empty groups as well as flattened expressions.
        self.visits += 1;
        if self.visits > EXPANSION_LIMIT || depth == active.len() {
            return Err(-27);
        }
        let rule = &self.rules[id as usize];
        if rule.expression.is_some() {
            out.reserve_additional(1)?;
            out.push(id);
        } else if !active[..depth].contains(&id) {
            active[depth] = id;
            for index in 0..rule.children.len() {
                let child = self.rules[id as usize].children[index];
                self.expand(child, active, depth + 1, out)?;
            }
        }
        Ok(())
    }
}

pub(super) struct Grammar {
    rules: Buffer<Rule>,
    region: Region,
    ends: EndCache,
}

impl Grammar {
    pub(super) fn load(text: &[u8]) -> Result<Self> {
        let region = Region::new()?;
        let parsed = Settings::from_jsonc(text)?;
        if parsed.string("scopeName")?.is_none() {
            return Err(-22);
        }
        let mut loader = Loader {
            rules: Buffer::new(),
            names: Buffer::new(),
            visits: 0,
        };
        loader.slot()?;
        let repository = parsed.value("repository");
        if let Some(repository) = repository {
            for (name, _) in repository.members()? {
                let id = loader.slot()?;
                loader.names.reserve_additional(1)?;
                loader.names.push((name, id));
            }
        }
        let root = loader.patterns(parsed.value("patterns"), 0)?;
        loader.rules[ROOT as usize].children = root;
        if let Some(repository) = repository {
            for (index, (_, value)) in repository.members()?.enumerate() {
                loader.read(loader.names[index].1, value, 0)?;
            }
        }
        for index in 0..loader.rules.len() {
            if index != ROOT as usize && loader.rules[index].end.is_none() {
                continue;
            }
            let mut candidates = Buffer::new();
            for child in 0..loader.rules[index].children.len() {
                let id = loader.rules[index].children[child];
                loader.expand(id, &mut [ROOT; INCLUDE_DEPTH], 0, &mut candidates)?;
            }
            loader.rules[index].candidates = candidates;
        }
        if loader.rules[ROOT as usize].candidates.is_empty() {
            return Err(-22);
        }
        Ok(Self {
            rules: loader.rules,
            region,
            ends: EndCache {
                bytes: Buffer::new(),
                entries: Buffer::new(),
            },
        })
    }

    /// Tokenize one UTF-8 line, including its synthetic trailing newline.
    /// The caller discards both output and state on failure.
    pub(super) fn line(
        &mut self,
        text: &str,
        state: &mut State,
        styles: &mut [Style],
    ) -> Result<()> {
        let mut pos = 0;
        let mut transitions = 0;
        let mut budget = LineBudget::new();
        while pos <= text.len() {
            transitions += 1;
            if transitions > MAX_TRANSITIONS {
                return Err(-75);
            }
            let context = &self.rules[state.context() as usize];
            let inherited = state.ids[..state.len]
                .iter()
                .rev()
                .find_map(|&id| {
                    let rule = &self.rules[id as usize];
                    rule.content.or(rule.style)
                })
                .unwrap_or_default();
            let ending = match &context.end {
                Some(End::Fixed(end)) => budget.search(end, &mut self.region, text, pos)?,
                Some(End::Captured(_)) => {
                    let end = &self.ends.entries[usize::from(state.resolved_end() - 1)].regex;
                    budget.search(end, &mut self.region, text, pos)?
                }
                None => None,
            };
            let mut best = ending.map(|matched| (None, matched));
            for &id in context.candidates.iter() {
                let before = best
                    .as_ref()
                    .map_or(text.len() + 1, |(_, m)| m.group(0).unwrap().start);
                if before == pos && !(context.end_last && best.is_some_and(|(id, _)| id.is_none()))
                {
                    break;
                }
                let rule = &self.rules[id as usize];
                if let Some(matched) = budget.search(
                    rule.expression.as_ref().unwrap(),
                    &mut self.region,
                    text,
                    pos,
                )? {
                    let start = matched.group(0).unwrap().start;
                    let end_tie = context.end_last && best.is_some_and(|(id, _)| id.is_none());
                    if start < before || start == before && end_tie {
                        best = Some((Some(id), matched));
                    }
                }
            }
            let Some((id, matched)) = best else {
                styles[pos..].fill(inherited);
                break;
            };
            let span = matched.group(0).unwrap();
            styles[pos..span.start].fill(inherited);
            let next = span.end;
            match id {
                Some(id) => {
                    let rule = &self.rules[id as usize];
                    paint(
                        styles,
                        matched,
                        rule.style.unwrap_or(inherited),
                        &rule.captures,
                    );
                    if let Some(end) = &rule.end {
                        let resolved = match end {
                            End::Fixed(_) => 0,
                            End::Captured(end) => self.ends.resolve(id, end, matched, text)?,
                        };
                        state.push(id, resolved)?;
                    } else if span.is_empty() {
                        // Empty match rules cannot consume input or change the stack.
                        if next == text.len() {
                            break;
                        }
                        let advance = text[next..].chars().next().unwrap().len_utf8();
                        styles[next..next + advance].fill(inherited);
                        pos = next + advance;
                        continue;
                    }
                }
                None => {
                    paint(
                        styles,
                        matched,
                        context.style.unwrap_or(inherited),
                        &context.ends,
                    );
                    state.pop();
                }
            }
            pos = next;
        }
        Ok(())
    }
}

fn paint(styles: &mut [Style], matched: Match, style: Style, captures: &Captures) {
    let span = matched.group(0).unwrap();
    styles[span.clone()].fill(style);
    for (index, &style) in captures.iter().enumerate() {
        if let (Some(style), Some(group)) = (style, matched.group(index)) {
            let start = group.start.max(span.start);
            let end = group.end.min(span.end);
            if start < end {
                styles[start..end].fill(style);
            }
        }
    }
}
