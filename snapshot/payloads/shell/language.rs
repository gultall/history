//! Byte grammar for shell commands, conditional lists, pipelines and redirection. Source spans survive lexing
//! so alias substitution and completion can edit the original word boundaries.
use super::{Buffer, Result, copy, digits, extend, glob, push, reserve, session::EvalError};
use core::ops::Range;
use gultall_syscall::Environment;

pub(super) const EXPECT_EXTERNAL: &[u8] = b"pipeline or redirection requires an external command";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    None,
    Single,
    Double,
}

fn double_escape(byte: u8) -> bool {
    matches!(byte, b'$' | b'`' | b'"' | b'\\')
}

enum Part<'a> {
    Literal(u8, bool),
    Empty,
    Parameter(&'a [u8], bool),
    Status(bool),
    Positional(Option<usize>, bool),
    Count,
    All(bool),
    Substitution(Range<usize>, bool),
}

#[derive(Clone)]
pub(super) struct Word<'a> {
    pub span: Range<usize>,
    parts: Range<usize>,
    pub assignment: Option<usize>,
    pub literal: Option<&'a [u8]>,
}

impl Word<'_> {
    pub fn assignment_name<'s>(
        &self,
        source: &'s [u8],
    ) -> core::result::Result<Option<&'s [u8]>, Syntax> {
        let Some(equals) = self.assignment else {
            return Ok(None);
        };
        let name = &source[self.span.start..self.span.start + equals];
        if !valid_name(name) {
            return Err(bad(self.span.start, b"unsupported syntax"));
        }
        Ok(Some(name))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Operator {
    Pipe,
    And,
    Or,
    Input,
    Output,
    OutputAppend,
    Error,
    ErrorAppend,
}

impl Operator {
    pub fn width(self) -> usize {
        match self {
            Self::ErrorAppend => 3,
            Self::And | Self::Or | Self::OutputAppend | Self::Error => 2,
            _ => 1,
        }
    }

    pub fn conditional(self) -> bool {
        matches!(self, Self::And | Self::Or)
    }

    pub fn redirect(self) -> bool {
        matches!(
            self,
            Self::Input | Self::Output | Self::OutputAppend | Self::Error | Self::ErrorAppend
        )
    }
}

pub(super) struct OperatorSpan {
    pub operator: Operator,
    pub at: usize,
    pub word: usize,
}

pub(super) struct Line<'a> {
    source: &'a [u8],
    pub words: Buffer<Word<'a>>,
    pub background: Option<usize>,
    pub terminator: Option<usize>,
    pub operators: Buffer<OperatorSpan>,
    parts: Buffer<Part<'a>>,
}

#[derive(Debug)]
pub(super) struct Syntax {
    pub at: usize,
    pub reason: &'static [u8],
}

impl Syntax {
    pub fn offset(mut self, bytes: usize) -> Self {
        self.at += bytes;
        self
    }
}

fn bad(at: usize, reason: &'static [u8]) -> Syntax {
    Syntax { at, reason }
}

fn name_byte(byte: u8, first: bool) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || (!first && byte.is_ascii_digit())
}

pub(super) fn valid_name(name: &[u8]) -> bool {
    !name.is_empty() && name.iter().enumerate().all(|(i, &b)| name_byte(b, i == 0))
}

fn space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

const OPEN_QUOTE: &[u8] = b"unclosed quote";
const TRAILING_ESCAPE: &[u8] = b"unfinished escape";
const EXPECT_COMMAND: &[u8] = b"expected a command";
const BAD_PARAMETER: &[u8] = b"unsupported parameter expansion";
const OPEN_SUBSTITUTION: &[u8] = b"unclosed command substitution";

fn operator(byte: u8) -> bool {
    matches!(byte, b'|' | b'&' | b';' | b'<' | b'>' | b'(' | b')')
}

fn comment_or_end(source: &[u8], comments: bool) -> bool {
    source
        .iter()
        .copied()
        .find(|&b| !(space(b) || (!comments && b == b'\n')))
        .is_none_or(|b| comments && b == b'#')
}

/// Relax only unfinished quotes, escapes and parameters when inspecting an
/// edit. Execution always validates the complete line before applying effects.
pub(super) fn lex(source: &[u8], editing: bool) -> core::result::Result<Line<'_>, Syntax> {
    lex_line(source, editing, false, false)
}

/// The lexer and evaluator share logical byte offsets for a submitted edit.
/// Keep the physical input available to the editor and history.
pub(super) struct InteractiveInput<'a> {
    physical: &'a [u8],
    joined: Option<Buffer<u8>>,
    trailing_escape: bool,
}

impl<'a> InteractiveInput<'a> {
    pub fn new(physical: &'a [u8]) -> Result<Self> {
        let mut input = Self {
            physical,
            joined: None,
            trailing_escape: false,
        };
        if !physical.ends_with(b"\\") && !physical.windows(2).any(|pair| pair == b"\\\n") {
            return Ok(input);
        }

        let mut quote = Quote::None;
        let mut parents = Buffer::new();
        let mut dollar = false;
        let mut start = 0;
        let mut at = 0;
        while let Some(&byte) = physical.get(at) {
            if byte == b'\\' && quote != Quote::Single {
                match physical.get(at + 1).copied() {
                    Some(b'\n') => {
                        let joined = input.joined.get_or_insert_with(Buffer::new);
                        extend(joined, &physical[start..at])?;
                        at += 2;
                        start = at;
                        continue;
                    }
                    Some(next) if quote == Quote::None || double_escape(next) => {
                        at += 2;
                        dollar = false;
                        continue;
                    }
                    None => input.trailing_escape = true,
                    _ => (),
                }
            }
            match (quote, byte) {
                (Quote::Single, b'\'') | (Quote::Double, b'"') => quote = Quote::None,
                (Quote::None, b'\'') => quote = Quote::Single,
                (Quote::None, b'"') => quote = Quote::Double,
                (Quote::None | Quote::Double, b'(') if dollar => {
                    // The substitution has its own quotes, even inside a double quote.
                    push(&mut parents, quote)?;
                    quote = Quote::None;
                }
                (Quote::None, b')') => {
                    if let Some(parent) = parents.pop() {
                        quote = parent;
                    }
                }
                _ => (),
            }
            dollar = byte == b'$' && quote != Quote::Single;
            at += 1;
        }
        if let Some(joined) = &mut input.joined {
            extend(joined, &physical[start..])?;
        }
        Ok(input)
    }

    pub fn source(&self) -> &[u8] {
        self.joined.as_deref().unwrap_or(self.physical)
    }

    pub fn into_source(self) -> Result<Buffer<u8>> {
        match self.joined {
            Some(joined) => Ok(joined),
            None => copy(self.physical),
        }
    }

    pub fn incomplete(&self) -> bool {
        incomplete(self.source(), self.trailing_escape)
    }
}

/// Check interactive syntax without expanding words or executing the edit.
fn incomplete(source: &[u8], trailing_escape: bool) -> bool {
    match lex(source, false) {
        Ok(line) => {
            line.background.is_none()
                && line
                    .operators
                    .last()
                    .is_some_and(|op| !op.operator.redirect() && op.word == line.words.len())
                && line
                    .check_list(source.len())
                    .is_err_and(|error| error.at == source.len() && error.reason == EXPECT_COMMAND)
        }
        Err(error) => {
            matches!(error.reason, OPEN_QUOTE | TRAILING_ESCAPE)
                || (trailing_escape && matches!(error.reason, BAD_PARAMETER | OPEN_SUBSTITUTION))
        }
    }
}

pub(super) fn lex_script(source: &[u8]) -> core::result::Result<Line<'_>, Syntax> {
    lex_line(source, false, true, false)
}

/// Only an if header may end its condition with an unquoted semicolon.
pub(super) fn lex_condition(source: &[u8]) -> core::result::Result<Line<'_>, Syntax> {
    lex_line(source, false, true, true)
}

fn lex_line(
    source: &[u8],
    editing: bool,
    comments: bool,
    stop_at_semicolon: bool,
) -> core::result::Result<Line<'_>, Syntax> {
    let whitespace = |byte| space(byte) || (!comments && byte == b'\n');
    let mut line = Line {
        source,
        words: Buffer::new(),
        background: None,
        terminator: None,
        operators: Buffer::new(),
        parts: Buffer::new(),
    };
    let mut at = 0;
    while at < source.len() {
        if stop_at_semicolon && source[at] == b';' {
            line.terminator = Some(at);
            break;
        }
        if whitespace(source[at]) {
            at += 1;
            continue;
        }
        if comments && source[at] == b'#' {
            break;
        }
        if source[at] == b'&'
            && !line.words.is_empty()
            && comment_or_end(&source[at + 1..], comments)
        {
            line.background = Some(at);
            break;
        }
        if let Some(operator) = match source[at] {
            b'&' if source.get(at + 1) == Some(&b'&') => Some(Operator::And),
            b'|' if source.get(at + 1) == Some(&b'|') => Some(Operator::Or),
            b'|' => Some(Operator::Pipe),
            b'<' => Some(Operator::Input),
            b'>' if source.get(at + 1) == Some(&b'>') => Some(Operator::OutputAppend),
            b'>' => Some(Operator::Output),
            b'2' if source.get(at + 1) == Some(&b'>') => {
                Some(if source.get(at + 2) == Some(&b'>') {
                    Operator::ErrorAppend
                } else {
                    Operator::Error
                })
            }
            _ => None,
        } {
            if !editing
                && operator.redirect()
                && line.words.last().is_some_and(|word| {
                    word.span.end == at
                        && word
                            .literal
                            .is_some_and(|bytes| bytes.iter().all(u8::is_ascii_digit))
                })
            {
                return Err(bad(at, b"explicit descriptor redirection is unsupported"));
            }
            push(
                &mut line.operators,
                OperatorSpan {
                    operator,
                    at,
                    word: line.words.len(),
                },
            )
            .map_err(|_| bad(at, b"allocation failed"))?;
            at += operator.width();
            continue;
        }
        let start = at;
        let first = line.parts.len();
        let mut quote = Quote::None;
        let mut quote_at = 0;
        let mut quote_parts = 0;
        let mut verbatim = true;
        let mut assignment = None;
        while let Some(&ch) = source.get(at) {
            if quote == Quote::None
                && (whitespace(ch)
                    || (matches!(ch, b'&' | b'|' | b'<' | b'>') && at != start)
                    || (stop_at_semicolon && ch == b';'))
            {
                break;
            }
            let pos = at;
            at += 1;
            if matches!(ch, 0 | b'\r') || (comments && ch == b'\n') {
                return Err(bad(pos, b"invalid line byte"));
            }
            if quote == Quote::None && operator(ch) {
                return Err(bad(pos, b"unsupported syntax"));
            }
            let part = match ch {
                b'\\' if quote != Quote::Single => {
                    verbatim = false;
                    let Some(&next) = source.get(at) else {
                        if editing {
                            break;
                        }
                        return Err(bad(pos, TRAILING_ESCAPE));
                    };
                    // Completion uses physical input for cursor-relative spans.
                    if next == b'\n' && !comments {
                        at += 1;
                        continue;
                    }
                    if matches!(next, 0 | b'\r' | b'\n') {
                        return Err(bad(at, b"invalid line byte"));
                    }
                    if quote == Quote::Double && !double_escape(next) {
                        Part::Literal(ch, false)
                    } else {
                        at += 1;
                        Part::Literal(next, false)
                    }
                }
                b'\'' | b'"'
                    if quote == Quote::None
                        || (ch == b'\'' && quote == Quote::Single)
                        || (ch == b'"' && quote == Quote::Double) =>
                {
                    verbatim = false;
                    if quote == Quote::None {
                        quote = if ch == b'\'' {
                            Quote::Single
                        } else {
                            Quote::Double
                        };
                        quote_at = pos;
                        quote_parts = line.parts.len();
                        continue;
                    }
                    quote = Quote::None;
                    if line.parts.len() != quote_parts {
                        continue;
                    }
                    Part::Empty
                }
                b'$' if quote != Quote::Single => {
                    verbatim = false;
                    let split = quote == Quote::None;
                    if source.get(at) == Some(&b'(') {
                        at += 1;
                        let start = at;
                        let end = substitution_end(source, start, editing)?;
                        at = (end + 1).min(source.len());
                        Part::Substitution(start..end, split)
                    } else {
                        match parameter(source, &mut at, split) {
                            Some(part) => part,
                            None if editing && at == source.len() => break,
                            None => return Err(bad(pos, BAD_PARAMETER)),
                        }
                    }
                }
                b'`' if quote != Quote::Single => {
                    return Err(bad(pos, b"backtick substitution is unsupported"));
                }
                _ => {
                    if ch == b'=' && verbatim && assignment.is_none() {
                        assignment = Some(pos - start);
                    }
                    Part::Literal(ch, quote == Quote::None)
                }
            };
            push(&mut line.parts, part).map_err(|_| bad(pos, b"allocation failed"))?;
        }
        if quote != Quote::None && !editing {
            return Err(bad(quote_at, OPEN_QUOTE));
        }
        if line.parts.len() == first && source[start..at].chunks(2).all(|pair| pair == b"\\\n") {
            continue;
        }
        let word = Word {
            span: start..at,
            parts: first..line.parts.len(),
            assignment,
            literal: verbatim.then_some(&source[start..at]),
        };
        push(&mut line.words, word).map_err(|_| bad(start, b"allocation failed"))?;
    }
    Ok(line)
}

// Each nested substitution starts with its own quote state. Keep the
// stack in fallible mapped storage so syntax nesting cannot grow the CRT stack.
fn substitution_end(
    source: &[u8],
    start: usize,
    editing: bool,
) -> core::result::Result<usize, Syntax> {
    let mut saved = Buffer::new();
    let mut quote = Quote::None;
    let mut at = start;
    while let Some(&byte) = source.get(at) {
        if matches!(byte, 0 | b'\r' | b'\n') {
            return Err(bad(at, b"invalid line byte"));
        }
        match (quote, byte) {
            (Quote::Single, b'\'') => quote = Quote::None,
            (Quote::Single, _) => (),
            (_, b'\\')
                if quote == Quote::None
                    || source.get(at + 1).is_some_and(|&b| double_escape(b)) =>
            {
                if source
                    .get(at + 1)
                    .is_some_and(|b| matches!(b, 0 | b'\r' | b'\n'))
                {
                    return Err(bad(at + 1, b"invalid line byte"));
                }
                at += 1;
            }
            (Quote::None, b'\'') => quote = Quote::Single,
            (Quote::None, b'"') => quote = Quote::Double,
            (Quote::Double, b'"') => quote = Quote::None,
            (_, b'$') if source.get(at + 1) == Some(&b'(') => {
                push(&mut saved, quote).map_err(|_| bad(at, b"allocation failed"))?;
                quote = Quote::None;
                at += 1;
            }
            (Quote::None, b')') => match saved.pop() {
                Some(parent) => quote = parent,
                None => return Ok(at),
            },
            _ => (),
        }
        at += 1;
    }
    if editing {
        Ok(source.len())
    } else {
        Err(bad(start - 2, OPEN_SUBSTITUTION))
    }
}

fn parameter<'a>(source: &'a [u8], at: &mut usize, split: bool) -> Option<Part<'a>> {
    let braced = source.get(*at) == Some(&b'{');
    *at += usize::from(braced);
    let first = *source.get(*at)?;
    let begin = *at;
    *at += 1;
    let part = match first {
        b'?' if !braced => Part::Status(split),
        b'#' => Part::Count,
        b'@' => Part::All(split),
        b'0'..=b'9' => {
            if braced {
                while source.get(*at).is_some_and(u8::is_ascii_digit) {
                    *at += 1;
                }
            }
            let index = source[begin..*at].iter().try_fold(0usize, |n, &b| {
                n.checked_mul(10)?.checked_add(usize::from(b - b'0'))
            });
            Part::Positional(index, split)
        }
        b if name_byte(b, true) => {
            while source.get(*at).is_some_and(|&b| name_byte(b, false)) {
                *at += 1;
            }
            Part::Parameter(&source[begin..*at], split)
        }
        _ => return None,
    };
    if braced {
        if source.get(*at) != Some(&b'}') {
            return None;
        }
        *at += 1;
    }
    Some(part)
}

type Capture<'a> = dyn Fn(&[u8]) -> core::result::Result<Buffer<u8>, EvalError> + 'a;

#[derive(Clone, Copy)]
pub(super) struct Expansion<'a> {
    pub env: &'a Environment,
    pub status: u32,
    pub capture: Option<&'a Capture<'a>>,
    /// Index zero is the invocation name. Only the remaining entries are arguments.
    pub argv: &'a [&'a [u8]],
    pub shifted: usize,
}

struct Fields {
    field: Buffer<u8>,
    active: bool,
    pattern: Buffer<bool>,
    glob: bool,
}

impl Fields {
    fn flush(&mut self, out: &mut Buffer<Buffer<u8>>) -> Result<()> {
        if self.active {
            let field = core::mem::replace(&mut self.field, Buffer::new());
            if self.pattern.is_empty() || !glob::expand(&field, &self.pattern, out)? {
                push(out, field)?;
            }
            self.pattern.clear();
            self.active = false;
        }
        Ok(())
    }

    fn bytes(&mut self, bytes: &[u8], unquoted: bool) -> Result<()> {
        if self.glob
            && self.pattern.is_empty()
            && unquoted
            && bytes.iter().any(|b| matches!(b, b'*' | b'?' | b'['))
        {
            reserve(&mut self.pattern, self.field.len() + bytes.len())?;
            for _ in &*self.field {
                self.pattern.push(false);
            }
            for _ in bytes {
                self.pattern.push(true);
            }
        } else if !self.pattern.is_empty() {
            reserve(&mut self.pattern, bytes.len())?;
            for _ in bytes {
                self.pattern.push(unquoted);
            }
        }
        extend(&mut self.field, bytes)
    }

    fn append(
        &mut self,
        bytes: &[u8],
        split: bool,
        unquoted: bool,
        out: &mut Buffer<Buffer<u8>>,
    ) -> Result<()> {
        if split {
            let mut start = 0;
            for (i, &byte) in bytes.iter().enumerate() {
                if matches!(byte, b' ' | b'\t' | b'\n') {
                    self.bytes(&bytes[start..i], unquoted)?;
                    self.active |= start != i;
                    self.flush(out)?;
                    start = i + 1;
                }
            }
            self.active |= start != bytes.len();
            self.bytes(&bytes[start..], unquoted)
        } else {
            self.active = true;
            self.bytes(bytes, unquoted)
        }
    }
}

impl<'a> Line<'a> {
    /// Check a compound-command line before any part of the block executes.
    /// Captures use the single-command lexer, including its literal '#' handling.
    pub fn check_block_line(&self, end: usize) -> core::result::Result<Option<&Word<'a>>, Syntax> {
        let command = self.check_structure(end)?;
        let mut pending = Buffer::new();
        self.queue_substitutions(0, &mut pending)?;
        while let Some((source, start)) = pending.pop() {
            let line = lex(source, false).map_err(|syntax| syntax.offset(start))?;
            line.check_structure(source.len())
                .map_err(|syntax| syntax.offset(start))?;
            line.queue_substitutions(start, &mut pending)?;
        }
        Ok(command)
    }

    // Visit source spans with fallible storage so nesting cannot grow the stack.
    fn queue_substitutions(
        &self,
        offset: usize,
        pending: &mut Buffer<(&'a [u8], usize)>,
    ) -> core::result::Result<(), Syntax> {
        for part in self.parts.iter().rev() {
            if let Part::Substitution(span, _) = part {
                let start = offset + span.start;
                push(pending, (&self.source[span.clone()], start))
                    .map_err(|_| bad(start - 2, b"allocation failed"))?;
            }
        }
        Ok(())
    }

    fn check_structure(&self, end: usize) -> core::result::Result<Option<&Word<'a>>, Syntax> {
        if let Some(at) = self.background {
            return Err(bad(
                at,
                b"background execution requires an interactive shell",
            ));
        }
        if !self.operators.is_empty() {
            self.check_list(end)?;
        }
        self.check_command_words()
    }

    /// Validate the whole conditional list before any selected branch has effects.
    /// Alias expansion and operand expansion belong to the selected pipeline only.
    pub fn check_list(&self, end: usize) -> core::result::Result<(), Syntax> {
        if let Some(at) = self.background {
            return Err(bad(at, b"background conditional lists are unsupported"));
        }
        let mut begin = 0;
        let mut redirects = 0;
        for (i, op) in self.operators.iter().enumerate() {
            if op.operator.redirect() {
                let next = self
                    .operators
                    .get(i + 1)
                    .map_or(self.words.len(), |next| next.word);
                if op.word >= next {
                    return Err(bad(op.at, b"expected a redirection operand"));
                }
                redirects += 1;
            } else {
                if op.word - begin == redirects {
                    return Err(bad(op.at, EXPECT_COMMAND));
                }
                begin = op.word;
                redirects = 0;
            }
        }
        if self.words.len() - begin == redirects {
            return Err(bad(end, EXPECT_COMMAND));
        }
        Ok(())
    }

    /// Separate redirect operands without reparsing expansions as shell syntax.
    pub fn take_redirects(&mut self) -> core::result::Result<Buffer<(Operator, Word<'a>)>, Syntax> {
        let mut words = Buffer::new();
        let mut redirects = Buffer::new();
        let mut consumed = 0;
        for op in self.operators.iter() {
            if op.word < consumed || !op.operator.redirect() || op.word == self.words.len() {
                return Err(bad(op.at, b"expected a redirection operand"));
            }
            for word in &self.words[consumed..op.word] {
                push(&mut words, word.clone()).map_err(|_| bad(op.at, b"allocation failed"))?;
            }
            push(&mut redirects, (op.operator, self.words[op.word].clone()))
                .map_err(|_| bad(op.at, b"allocation failed"))?;
            consumed = op.word + 1;
        }
        if !redirects.is_empty() {
            for word in &self.words[consumed..] {
                push(&mut words, word.clone())
                    .map_err(|_| bad(word.span.start, b"allocation failed"))?;
            }
            self.words = words;
        }
        Ok(redirects)
    }

    /// After structural validation, check each stage's command and assignment
    /// prefix without expanding its words. Return the first stage's command
    /// word, excluding leading assignments and redirect operands.
    fn check_command_words(&self) -> core::result::Result<Option<&Word<'a>>, Syntax> {
        let mut begin = 0;
        let mut command = None;
        let mut first_stage = true;
        let mut first_command = None;
        let mut first_assignment = None;
        let mut requires_command = false;
        let boundaries = self
            .operators
            .iter()
            .map(|op| (op.word, Some(op.operator)))
            .chain(core::iter::once((self.words.len(), None)));
        for (end, operator) in boundaries {
            if command.is_none() {
                for word in &self.words[begin..end] {
                    if word.assignment_name(self.source)?.is_none() {
                        command = Some(word);
                        break;
                    }
                    first_assignment.get_or_insert(word.span.start);
                }
            }
            if operator.is_some_and(Operator::redirect) {
                requires_command = true;
                begin = end + 1;
                continue;
            }
            let pipe = operator == Some(Operator::Pipe);
            if (requires_command || pipe)
                && command.is_none()
                && let Some(at) = first_assignment
            {
                return Err(bad(at, EXPECT_EXTERNAL));
            }
            if first_stage {
                first_command = command;
                first_stage = false;
            }
            begin = end;
            command = None;
            first_assignment = None;
            requires_command = pipe;
        }
        Ok(first_command)
    }

    pub fn command_index(&self) -> usize {
        self.words
            .iter()
            .take_while(|word| word.assignment.is_some())
            .count()
    }

    pub fn expand_word(
        &self,
        word: &Word<'_>,
        expansion: Expansion<'_>,
        split_fields: bool,
        tilde: bool,
        out: &mut Buffer<Buffer<u8>>,
    ) -> core::result::Result<(), EvalError> {
        let mut fields = Fields {
            field: Buffer::new(),
            active: false,
            pattern: Buffer::new(),
            glob: split_fields,
        };
        let mut number = [0; 20];
        let args = expansion
            .argv
            .get(1 + expansion.shifted..)
            .unwrap_or_default();
        for (index, part) in self.parts[word.parts.clone()].iter().enumerate() {
            let (bytes, split, unquoted) = match part {
                Part::Literal(b'~', true)
                    if tilde
                        && index == 0
                        && (word.parts.len() == 1
                            || matches!(
                                self.parts[word.parts.start + 1],
                                Part::Literal(b'/', true)
                            )) =>
                {
                    (expansion.env.get(b"HOME")?.unwrap_or(b"~"), false, false)
                }
                Part::Literal(byte, unquoted) => (core::slice::from_ref(byte), false, *unquoted),
                Part::Empty => (&[][..], false, false),
                Part::Parameter(name, split) => {
                    (expansion.env.get(name)?.unwrap_or_default(), *split, *split)
                }
                Part::Status(split) => {
                    (digits(expansion.status as u64, &mut number), *split, *split)
                }
                Part::Positional(index, split) => (
                    index
                        .and_then(|i| match i {
                            0 => expansion.argv.first(),
                            _ => args.get(i - 1),
                        })
                        .copied()
                        .unwrap_or_default(),
                    *split,
                    *split,
                ),
                Part::Count => (digits(args.len() as u64, &mut number), false, true),
                Part::Substitution(span, split) => {
                    let captured = expansion.capture.ok_or(-95)?(&self.source[span.clone()])?;
                    fields.append(&captured, *split && split_fields, *split, out)?;
                    continue;
                }
                Part::All(split) => {
                    for (index, arg) in args.iter().enumerate() {
                        if index != 0 {
                            if split_fields {
                                fields.flush(out)?;
                            } else {
                                fields.append(b" ", false, false, out)?;
                            }
                        }
                        fields.append(arg, split_fields && *split, *split, out)?;
                    }
                    continue;
                }
            };
            fields.append(bytes, split && split_fields, unquoted, out)?;
        }
        Ok(fields.flush(out)?)
    }
}

/// Emit one literal shell word. Force an escape when the completed command
/// must remain ineligible for alias expansion.
pub(super) fn quote(word: &[u8], out: &mut Buffer<u8>, suppress_alias: bool) -> Result<()> {
    if word.is_empty() {
        return extend(out, b"''");
    }
    for (index, &byte) in word.iter().enumerate() {
        if space(byte)
            || operator(byte)
            || matches!(
                byte,
                b'\\' | b'\'' | b'"' | b'$' | b'`' | b'=' | b'*' | b'?' | b'['
            )
            || (index == 0 && (byte == b'~' || suppress_alias))
        {
            push(out, b'\\')?;
        }
        push(out, byte)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_continuation_uses_the_execution_grammar() {
        for source in [
            b"echo 'a".as_slice(),
            b"echo a\\",
            b"echo a |",
            b"echo a |\n ",
            b"echo a &&",
        ] {
            assert!(
                InteractiveInput::new(source).unwrap().incomplete(),
                "{source:?}"
            );
        }
        for source in [
            b"echo a |\n cat".as_slice(),
            b"echo 'a\nb'",
            b"echo a | |",
            b"|",
            b"echo a | &",
            b"echo $(echo a",
            b"echo ; \\",
        ] {
            assert!(
                !InteractiveInput::new(source).unwrap().incomplete(),
                "{source:?}"
            );
        }
        assert!(lex_script(b"echo 'a\nb'").is_err());
        assert!(lex(b"echo $(echo a\nb)", false).is_err());

        let input = InteractiveInput::new(b"\\\necho 'a\nb' c\\\nd \\\n").unwrap();
        let line = lex(input.source(), false).unwrap();
        let env = Environment::new();
        let mut fields = Buffer::new();
        for word in &line.words[..] {
            line.expand_word(
                word,
                Expansion {
                    env: &env,
                    status: 0,
                    argv: &[],
                    shifted: 0,
                    capture: None,
                },
                true,
                true,
                &mut fields,
            )
            .unwrap();
        }
        assert_eq!(fields.len(), 3);
        assert_eq!(&fields[0][..], b"echo");
        assert_eq!(&fields[1][..], b"a\nb");
        assert_eq!(&fields[2][..], b"cd");
        assert!(lex(b"echo c\\\nd", false).is_ok());
    }

    #[test]
    fn interactive_splices_precede_token_recognition() {
        let source = b"BRO\\\nOK=flowing fore\\\ncast \"$RAIN\\\nBOW\" 2\\\n>>err";
        let input = InteractiveInput::new(source).unwrap();
        let line = lex(input.source(), false).unwrap();
        assert_eq!(line.words[0].assignment, Some(5));
        assert_eq!(line.words[1].literal, Some(b"forecast".as_slice()));
        assert!(matches!(line.operators[0].operator, Operator::ErrorAppend));
        assert!(matches!(
            line.parts[line.words[2].parts.start],
            Part::Parameter(b"RAINBOW", false)
        ));
        assert!(lex_script(source).is_err());
        assert!(
            InteractiveInput::new(b"echo ${RAIN\\")
                .unwrap()
                .incomplete()
        );
        assert!(InteractiveInput::new(b"echo $\\").unwrap().incomplete());
        assert!(!InteractiveInput::new(b"echo \\\\").unwrap().incomplete());
    }

    #[test]
    fn interactive_splices_respect_quotes_and_escape_parity() {
        for (physical, logical) in [
            (b"echo 'a\\\nb'".as_slice(), b"echo 'a\\\nb'".as_slice()),
            (b"echo a\\\\\nb", b"echo a\\\\\nb"),
            (b"echo a\\\\\\\nb", b"echo a\\\\b"),
            (
                b"echo \"$\\\n(echo \"a\\\nb\") c\\\nd\"",
                b"echo \"$(echo \"ab\") cd\"",
            ),
            (
                b"echo \"$(echo 'a\\\nb') c\\\nd\"",
                b"echo \"$(echo 'a\\\nb') cd\"",
            ),
            (b"echo \\$(echo 'a\\\nb')", b"echo \\$(echo 'a\\\nb')"),
        ] {
            let input = InteractiveInput::new(physical).unwrap();
            assert_eq!(input.source(), logical);
        }
        let result = super::super::growth_budget(0, || InteractiveInput::new(b"a\\\nb"));
        assert_eq!(result.err(), Some(-12));
    }

    #[test]
    fn preserves_quotes_status_assignments_and_escapes() {
        let source = br#"TEMP="$?" echo "" 'a b' c\ d \$\? "$EMPTY" ${EMPTY} $?"#;
        let line = lex(source, false).ok().unwrap();
        assert_eq!(line.command_index(), 1);
        let mut fields = Buffer::new();
        let env = Environment::new();
        let expansion = Expansion {
            env: &env,
            status: 23,
            argv: &[],
            shifted: 0,
            capture: None,
        };
        for (i, word) in line.words.iter().enumerate() {
            line.expand_word(word, expansion, i != 0, i != 0, &mut fields)
                .unwrap();
        }
        let fields = fields
            .iter()
            .map(|field| &field[..])
            .collect::<std::vec::Vec<_>>();
        assert_eq!(
            fields,
            [
                b"TEMP=23" as &[u8],
                b"echo",
                b"",
                b"a b",
                b"c d",
                b"$?",
                b"",
                b"23"
            ]
        );
    }

    #[test]
    fn recognizes_only_a_trailing_unquoted_background_operator() {
        assert_eq!(
            lex(b"sleep 1&  ", false)
                .unwrap_or_else(|_| panic!())
                .background,
            Some(7)
        );
        assert!(
            lex(b"echo '&' \\&", false)
                .unwrap_or_else(|_| panic!())
                .background
                .is_none()
        );
        for line in [b"&" as &[u8], b"true & false"] {
            assert!(lex(line, false).is_err());
        }
    }

    #[test]
    fn validates_conditional_operators_and_pipeline_boundaries_before_execution() {
        let source = br#"false | true && echo 'a&&b' || cat <in # ignored ||"#;
        let line = lex_script(source).ok().unwrap();
        assert!(line.check_list(source.len()).is_ok());
        assert_eq!(line.operators.len(), 4);
        assert!(line.operators[1].operator == Operator::And);
        assert!(line.operators[2].operator == Operator::Or);
        for source in [
            b"echo never &&" as &[u8],
            b"&& echo never",
            b"echo never || || true",
            b"echo never || | true",
            b"echo never && cat > || true",
            b"echo never && cat &",
        ] {
            assert!(
                lex(source, false)
                    .ok()
                    .unwrap()
                    .check_list(source.len())
                    .is_err()
            );
        }
    }

    #[test]
    fn quoted_positional_arguments_preserve_empty_fields_and_adjacent_text() {
        let source = br#""$0" "$1" "$2" "$#" "$@" pre"$@"post "${10}" '$@' "#;
        let line = lex(source, false).ok().unwrap();
        let env = Environment::new();
        let argv: &[&[u8]] = &[b"script", b"two words", b""];
        let expansion = Expansion {
            env: &env,
            status: 0,
            argv,
            shifted: 0,
            capture: None,
        };
        let mut fields = Buffer::new();
        for word in &*line.words {
            line.expand_word(word, expansion, true, true, &mut fields)
                .unwrap();
        }
        let fields: std::vec::Vec<_> = fields.iter().map(|field| &field[..]).collect();
        assert_eq!(
            fields,
            [
                b"script" as &[u8],
                b"two words",
                b"",
                b"2",
                b"two words",
                b"",
                b"pretwo words",
                b"post",
                b"",
                b"$@",
            ]
        );

        let line = lex(br#""$@" x"$@" y"#, false).ok().unwrap();
        let mut fields = Buffer::new();
        for word in &*line.words {
            line.expand_word(
                word,
                Expansion {
                    argv: &argv[..1],
                    ..expansion
                },
                true,
                true,
                &mut fields,
            )
            .unwrap();
        }
        assert_eq!(
            fields
                .iter()
                .map(|field| &field[..])
                .collect::<std::vec::Vec<_>>(),
            [b"x", b"y"]
        );
    }

    #[test]
    fn recognizes_adjacent_redirects_and_pipe_without_reinterpreting_quotes() {
        let mut line =
            lex(br#"cat<"file with space" \|>'out'"#, false).unwrap_or_else(|_| panic!());
        let redirects = line.take_redirects().unwrap_or_else(|_| panic!());
        assert_eq!(redirects.len(), 2);
        assert!(redirects[0].0 == Operator::Input);
        assert!(redirects[1].0 == Operator::Output);
        assert_eq!(line.words.len(), 2);
        let mut numbered = lex(br#"cat 2>>err "2">out"#, false).unwrap();
        let redirects = numbered.take_redirects().unwrap();
        assert!(redirects[0].0 == Operator::ErrorAppend);
        assert!(redirects[1].0 == Operator::Output);
        assert_eq!(numbered.words.len(), 2);
        assert!(
            lex(b"echo|cat", false)
                .unwrap_or_else(|_| panic!())
                .operators[0]
                .operator
                == Operator::Pipe
        );
        assert!(
            lex(b"cat >", false)
                .unwrap_or_else(|_| panic!())
                .take_redirects()
                .is_err()
        );
    }

    #[test]
    fn stdout_append_is_a_single_unquoted_operator() {
        for source in [b"cat>>file".as_slice(), b"cat >> file"] {
            let mut line = lex(source, false).unwrap();
            assert_eq!(line.operators.len(), 1);
            let redirects = line.take_redirects().unwrap();
            assert!(redirects[0].0 == Operator::OutputAppend);
            assert_eq!(redirects[0].1.literal, Some(b"file".as_slice()));
        }
        let literal = lex_script(br#"echo '>>' \>\>"#).unwrap();
        assert!(literal.operators.is_empty());
        assert_eq!(literal.words.len(), 3);
        assert!(lex_script(b"cat >>").unwrap().take_redirects().is_err());
        assert!(
            lex_script(b"cat >>>file")
                .unwrap()
                .take_redirects()
                .is_err()
        );
    }

    #[test]
    fn substitution_spans_and_split_modes_preserve_lexical_boundaries() {
        let line = lex(
            br#""pre$(echo "$(nested)")post" $(other) '$(literal)'"#,
            false,
        )
        .unwrap();
        let env = Environment::new();
        let capture = |source: &[u8]| {
            assert!(matches!(source, br#"echo "$(nested)""# | b"other"));
            super::super::copy(b"one two").map_err(EvalError::from)
        };
        let expansion = Expansion {
            env: &env,
            status: 0,
            argv: &[],
            shifted: 0,
            capture: Some(&capture),
        };
        let mut fields = Buffer::new();
        for word in &*line.words {
            line.expand_word(word, expansion, true, true, &mut fields)
                .unwrap();
        }
        let fields: std::vec::Vec<_> = fields.iter().map(|word| &word[..]).collect();
        assert_eq!(
            fields,
            [b"preone twopost".as_slice(), b"one", b"two", b"$(literal)"]
        );
        assert!(lex(br#"echo "$(echo ')'""#, false).is_err());
    }

    #[test]
    fn block_substitution_walk_handles_deep_nesting_and_allocation_failure() {
        let mut source = std::vec::Vec::new();
        for _ in 0..256 {
            source.extend_from_slice(b"echo $(");
        }
        source.extend_from_slice(b"cat |");
        let end = source.len();
        source.resize(end + 256, b')');
        let line = lex_script(&source).unwrap();
        let Err(error) = line.check_block_line(source.len()) else {
            panic!("accepted malformed nested pipeline");
        };
        assert_eq!((error.at, error.reason), (end, EXPECT_COMMAND));
        let Err(error) = super::super::growth_budget(0, || line.check_block_line(source.len()))
        else {
            panic!("accepted a substitution without allocating the work list");
        };
        assert_eq!(
            (error.at, error.reason),
            (5, b"allocation failed".as_slice())
        );
    }

    #[test]
    fn glob_allocation_failure_aborts_before_emitting_a_field() {
        let line = lex(b"'prefix'*", false).unwrap();
        let env = Environment::new();
        let mut fields = Buffer::new();
        let result = super::super::growth_budget(1, || {
            line.expand_word(
                &line.words[0],
                Expansion {
                    env: &env,
                    status: 0,
                    argv: &[],
                    shifted: 0,
                    capture: None,
                },
                true,
                true,
                &mut fields,
            )
        });
        assert!(matches!(result, Err(EvalError::Local(-12))));
        assert!(fields.is_empty());
    }

    #[test]
    fn lexing_rejects_unsupported_syntax_and_reports_fallible_growth() {
        assert!(lex(b"cat 3>file", false).is_err());
        assert!(lex(b"echo 2 >file", false).is_ok());
        assert!(lex(b"echo a ; echo b", false).is_err());
        assert!(lex(b"echo \"unfinished", false).is_err());
        assert!(lex(b"echo \"unfinished", true).is_ok());
        let error = super::super::growth_budget(1, || lex(b"echo value", false).err().unwrap());
        assert_eq!(error.reason, b"allocation failed");
    }
}
