//! Script input owns a VFS handle distinct from the command's standard input.
use super::{
    Buffer, Handle, Result, extend,
    language::{Syntax, lex_condition, lex_script},
    open, push, reserve,
    session::{Effect, Session},
    status,
};
use core::ops::Range;
use gultall_syscall as p;

pub(super) fn run(path: &[u8], session: &mut Session<'_>) -> Result<u32> {
    let file = open(path, p::FS_REGULAR, p::FS_READ)?;
    let mut script = Script::new(session);
    let exit = read_lines(
        |offset, bytes| read(&file, offset, bytes),
        |number, line| script.line(number, line),
    )?;
    Ok(exit.unwrap_or_else(|| script.finish()))
}

pub(super) fn commands(source: &[u8], session: &mut Session<'_>) -> Result<u32> {
    let mut script = Script::new(session);
    for (index, line) in source.split(|byte| *byte == b'\n').enumerate() {
        if let Some(code) =
            script.line(index as u64 + 1, line.strip_suffix(b"\r").unwrap_or(line))?
        {
            return Ok(code);
        }
    }
    Ok(script.finish())
}

struct Script<'s, 'a> {
    session: &'s mut Session<'a>,
    block: Block,
}

impl<'s, 'a> Script<'s, 'a> {
    fn new(session: &'s mut Session<'a>) -> Self {
        Self {
            session,
            block: Block::new(),
        }
    }

    fn line(&mut self, number: u64, source: &[u8]) -> Result<Option<u32>> {
        let (keyword, at) = keyword(source);
        if self.block.frames.is_empty() && keyword.is_none() {
            self.session.script_line = Some(number);
            return match self.session.evaluate(source)? {
                Effect::Exit(code) => Ok(Some(code)),
                _ => Ok(None),
            };
        }
        if let Err(syntax) = self.block.parse(number, source, keyword, at) {
            return Ok(Some(self.session.script_error(number, syntax)));
        }
        if self.block.frames.is_empty() {
            let exit = self.block.execute(self.session)?;
            self.block.code.clear();
            self.block.source.clear();
            return Ok(exit);
        }
        Ok(None)
    }

    fn finish(self) -> u32 {
        match self.block.frames.last() {
            None => self.session.status,
            Some(frame) => {
                let reason: &[u8] = if matches!(frame.phase, Phase::Condition) {
                    b"incomplete conditional: expected then"
                } else {
                    b"incomplete conditional: expected fi"
                };
                self.session.script_error(
                    frame.number,
                    Syntax {
                        at: frame.at,
                        reason,
                    },
                )
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Keyword {
    If,
    Then,
    Else,
    Fi,
}

fn keyword(source: &[u8]) -> (Option<Keyword>, usize) {
    let at = source
        .iter()
        .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
        .count();
    let trimmed = &source[at..];
    let end = trimmed
        .iter()
        .position(|&byte| {
            matches!(
                byte,
                b' ' | b'\t' | b'|' | b'&' | b'<' | b'>' | b';' | b'(' | b')'
            )
        })
        .unwrap_or(trimmed.len());
    let keyword = match &trimmed[..end] {
        b"if" => Keyword::If,
        b"then" => Keyword::Then,
        b"else" => Keyword::Else,
        b"fi" => Keyword::Fi,
        _ => return (None, at),
    };
    (Some(keyword), at)
}

struct Block {
    source: Buffer<u8>,
    code: Buffer<Instruction>,
    frames: Buffer<Frame>,
}

enum Instruction {
    Command {
        number: u64,
        source: Range<usize>,
    },
    Branch {
        number: u64,
        source: Range<usize>,
        offset: usize,
        otherwise: usize,
        has_else: bool,
    },
    Jump(usize),
}

struct Frame {
    number: u64,
    at: usize,
    branch: usize,
    phase: Phase,
}

enum Phase {
    Condition,
    Then,
    Else { jump: usize },
}

impl Block {
    fn new() -> Self {
        Self {
            source: Buffer::new(),
            code: Buffer::new(),
            frames: Buffer::new(),
        }
    }

    fn store(&mut self, source: &[u8]) -> Result<Range<usize>> {
        let start = self.source.len();
        extend(&mut self.source, source)?;
        Ok(start..self.source.len())
    }

    // Validate the complete compound command before evaluating any part of it.
    // The explicit stack and forward jumps use fallible storage, without recursion.
    fn parse(
        &mut self,
        number: u64,
        source: &[u8],
        keyword: Option<Keyword>,
        at: usize,
    ) -> core::result::Result<(), Syntax> {
        let bad = |reason| Syntax { at, reason };
        let oom = |_| bad(b"allocation failed");
        let next = self.code.len();
        if matches!(keyword, Some(Keyword::If)) {
            if self
                .frames
                .last()
                .is_some_and(|frame| matches!(frame.phase, Phase::Condition))
            {
                return Err(bad(b"expected then before nested if"));
            }
            let begin = at + 2;
            let header = &source[begin..];
            let parsed = lex_condition(header).map_err(|syntax| syntax.offset(begin))?;
            let end = parsed.terminator.unwrap_or(header.len());
            let condition = &header[..end];
            if let Some(word) = parsed
                .check_block_line(end)
                .map_err(|syntax| syntax.offset(begin))?
                && matches!(word.literal, Some(b"if" | b"then" | b"else" | b"fi"))
            {
                return Err(Syntax {
                    at: begin + word.span.start,
                    reason: b"expected a command after if",
                });
            }
            if parsed.words.is_empty() {
                return Err(bad(b"expected a command after if"));
            }
            let phase = if let Some(at) = parsed.terminator {
                let tail = &header[at + 1..];
                let (keyword, lead) = self::keyword(tail);
                if !matches!(keyword, Some(Keyword::Then)) || !end_of_line(&tail[lead + 4..]) {
                    return Err(Syntax {
                        at: begin + at + 1 + lead,
                        reason: b"expected then after semicolon",
                    });
                }
                Phase::Then
            } else {
                Phase::Condition
            };
            push(
                &mut self.frames,
                Frame {
                    number,
                    at,
                    branch: next,
                    phase,
                },
            )
            .map_err(oom)?;
            let source = self.store(condition).map_err(oom)?;
            return push(
                &mut self.code,
                Instruction::Branch {
                    number,
                    source,
                    offset: begin,
                    otherwise: 0,
                    has_else: false,
                },
            )
            .map_err(oom);
        }
        let Some(frame) = self.frames.last_mut() else {
            return Err(bad(b"conditional keyword without if"));
        };
        let Some(keyword) = keyword else {
            let parsed = lex_script(source)?;
            parsed.check_block_line(source.len())?;
            if parsed.words.is_empty() {
                return Ok(());
            }
            if matches!(frame.phase, Phase::Condition) {
                return Err(bad(b"expected then"));
            }
            let source = self.store(source).map_err(oom)?;
            return push(&mut self.code, Instruction::Command { number, source }).map_err(oom);
        };
        let width = match keyword {
            Keyword::Then | Keyword::Else => 4,
            _ => 2,
        };
        if !end_of_line(&source[at + width..]) {
            return Err(bad(b"unexpected text after conditional keyword"));
        }
        let Instruction::Branch {
            otherwise,
            has_else,
            ..
        } = &mut self.code[frame.branch]
        else {
            unreachable!();
        };
        match (keyword, &frame.phase) {
            (Keyword::Then, Phase::Condition) => frame.phase = Phase::Then,
            (Keyword::Else, Phase::Then) if next > frame.branch + 1 => {
                *otherwise = next + 1;
                *has_else = true;
                push(&mut self.code, Instruction::Jump(0)).map_err(oom)?;
                frame.phase = Phase::Else { jump: next };
            }
            (Keyword::Fi, Phase::Then) if next > frame.branch + 1 => {
                *otherwise = next;
                self.frames.pop();
            }
            (Keyword::Fi, Phase::Else { jump }) if next > jump + 1 => {
                self.code[*jump] = Instruction::Jump(next);
                self.frames.pop();
            }
            (_, Phase::Condition) => return Err(bad(b"expected then")),
            (Keyword::Then, _) => return Err(bad(b"unexpected then")),
            (Keyword::Else, Phase::Else { .. }) => return Err(bad(b"duplicate else")),
            _ => return Err(bad(b"expected a command in conditional branch")),
        }
        Ok(())
    }

    fn execute(&self, session: &mut Session<'_>) -> Result<Option<u32>> {
        let mut index = 0;
        while let Some(instruction) = self.code.get(index) {
            let (number, source, offset) = match instruction {
                Instruction::Command { number, source } => (*number, source, 0),
                Instruction::Branch {
                    number,
                    source,
                    offset,
                    ..
                } => (*number, source, *offset),
                Instruction::Jump(target) => {
                    index = *target;
                    continue;
                }
            };
            session.script_line = Some(number);
            if let Effect::Exit(code) = session.evaluate_at(&self.source[source.clone()], offset)? {
                return Ok(Some(code));
            }
            if let Instruction::Branch {
                otherwise,
                has_else,
                ..
            } = instruction
                && session.status != 0
            {
                index = *otherwise;
                if !has_else {
                    session.status = 0;
                }
                continue;
            }
            index += 1;
        }
        Ok(None)
    }
}

fn end_of_line(source: &[u8]) -> bool {
    let tail = source.trim_ascii_start();
    tail.is_empty() || tail.starts_with(b"#")
}

fn read(file: &Handle, offset: u64, bytes: &mut [u8]) -> Result<usize> {
    let descriptor = p::FsIoDesc {
        size: 56,
        version: 1,
        flags: 0,
        handle: file.0,
        buffer: bytes.as_mut_ptr() as u64,
        bytes: bytes.len() as u64,
        offset,
    };
    // SAFETY: the descriptor and exclusive destination remain resident through read.
    status(unsafe { p::fs_read(&descriptor as *const _ as u64) }).map(|count| count as usize)
}

/// Read regular-file bytes by offset and keep only the unfinished physical line.
/// A read failure prevents evaluation of any buffered incomplete line.
fn read_lines(
    mut read: impl FnMut(u64, &mut [u8]) -> Result<usize>,
    mut evaluate: impl FnMut(u64, &[u8]) -> Result<Option<u32>>,
) -> Result<Option<u32>> {
    let mut line = Buffer::new();
    let mut offset = 0u64;
    let mut number = 1u64;
    // Keep the VFS transfer buffer separately from parser and executor frames.
    let mut chunk = Buffer::new();
    reserve(&mut chunk, 4096)?;
    for _ in 0..4096 {
        chunk.push(0);
    }
    loop {
        let count = read(offset, &mut chunk)?;
        if count == 0 {
            return if line.is_empty() {
                Ok(None)
            } else {
                evaluate(number, line.strip_suffix(b"\r").unwrap_or(&line))
            };
        }
        let mut bytes = chunk.get(..count).ok_or(-5)?;
        offset = offset.checked_add(count as u64).ok_or(-75)?;
        while let Some(end) = bytes.iter().position(|&byte| byte == b'\n') {
            extend(&mut line, &bytes[..end])?;
            let source = line.strip_suffix(b"\r").unwrap_or(&line);
            if let Some(code) = evaluate(number, source)? {
                return Ok(Some(code));
            }
            line.clear();
            number = number.checked_add(1).ok_or(-75)?;
            bytes = &bytes[end + 1..];
        }
        extend(&mut line, bytes)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditional_compilation_resolves_nested_boundaries() {
        let mut block = Block::new();
        let lines = [
            b"if test 'a;b' = 'a;b'; then # header".as_slice(),
            b"    if false",
            b"    then",
            b"        echo skipped",
            b"    fi",
            b"else",
            b"    echo alternative",
            b"fi",
        ];
        for (index, line) in lines.iter().enumerate() {
            let (keyword, at) = keyword(line);
            block.parse(index as u64 + 1, line, keyword, at).unwrap();
        }
        assert!(block.frames.is_empty());
        assert!(matches!(
            &block.code[0],
            Instruction::Branch { source, offset: 2, otherwise: 4, has_else: true, .. }
                if &block.source[source.clone()] == b" test 'a;b' = 'a;b'"
        ));
        assert!(matches!(
            block.code[1],
            Instruction::Branch {
                otherwise: 3,
                has_else: false,
                ..
            }
        ));
        assert!(matches!(block.code[3], Instruction::Jump(5)));
    }

    #[test]
    fn malformed_conditional_reports_the_original_line_byte() {
        let mut block = Block::new();
        let line = b"  if test 'oops; then";
        let (keyword, at) = keyword(line);
        let error = block.parse(1, line, keyword, at).unwrap_err();
        assert_eq!((error.at, error.reason), (10, b"unclosed quote".as_slice()));
        let failure = super::super::growth_budget(0, || {
            block
                .parse(1, b"if true", Some(Keyword::If), 0)
                .unwrap_err()
        });
        assert_eq!(failure.reason, b"allocation failed");
        assert!(block.code.is_empty());
    }

    #[test]
    fn block_validation_checks_assignments_in_each_command_prefix() {
        for (source, invalid) in [
            (&b"  if 1bad=x true; then"[..], Some(5)),
            (b"if true && 1bad=x true", Some(11)),
            (b"if true | < input 1bad=x cat", Some(18)),
            (b"if VAR=x < input 1bad=x cat", Some(17)),
            (b"if true | cat < 1bad=x", None),
            (b"if > log VAR=x cat 1bad=x", None),
        ] {
            let mut block = Block::new();
            let (keyword, at) = keyword(source);
            let result = block.parse(1, source, keyword, at);
            if let Some(at) = invalid {
                let error = result.unwrap_err();
                assert_eq!(error.at, at, "{source:?}");
                assert_eq!(error.reason, b"unsupported syntax");
            } else {
                result.unwrap();
            }
        }
    }

    #[test]
    fn block_validation_requires_command_words_in_pipeline_and_redirect_stages() {
        for (source, invalid) in [
            (&b"if VAR=x | cat"[..], Some(3)),
            (b"if true && cat | VAR=x || false", Some(17)),
            (b"if > out VAR=x", Some(9)),
            (b"if VAR=x > out=path", Some(3)),
            (b"if VAR=x && true", None),
            (b"if true && VAR=x | cat", Some(11)),
            (b"if VAR=x > out cat", None),
        ] {
            let mut block = Block::new();
            let (keyword, at) = keyword(source);
            let result = block.parse(1, source, keyword, at);
            if let Some(at) = invalid {
                let error = result.unwrap_err();
                assert_eq!(error.at, at, "{source:?}");
                assert_eq!(
                    error.reason,
                    b"pipeline or redirection requires an external command"
                );
            } else {
                result.unwrap();
            }
        }
    }

    #[test]
    fn block_validation_checks_nested_substitution_syntax_at_source_offsets() {
        for (source, token, reason) in [
            (
                &br#"    echo "$(echo "$(cat |)")""#[..],
                &b"|)"[..],
                &b"expected a command"[..],
            ),
            (br#"    echo "$(true &&)""#, b"&)", b"expected a command"),
            (
                br#"    echo "$(cat | A=1)""#,
                b" A=",
                b"pipeline or redirection requires an external command",
            ),
            (
                br#"    echo "$(cat <)""#,
                b" <)",
                b"expected a redirection operand",
            ),
        ] {
            let at = source
                .windows(token.len())
                .position(|w| w == token)
                .unwrap()
                + 1;
            let mut block = Block::new();
            block
                .parse(1, b"if true; then", Some(Keyword::If), 0)
                .unwrap();
            let error = block.parse(2, source, None, 4).unwrap_err();
            assert_eq!((error.at, error.reason), (at, reason));
        }
        let source = br#"  if echo "$(cat |)"; then"#;
        let error = Block::new()
            .parse(1, source, Some(Keyword::If), 2)
            .unwrap_err();
        assert_eq!(error.at, source.iter().position(|&b| b == b')').unwrap());
    }

    #[test]
    fn conditional_keywords_are_checked_at_the_command_position() {
        for source in [
            &b"if < then cat; then"[..],
            b"if < 'then' cat; then",
            b"if A=1 < if cat; then",
            b"if > else cat; then",
        ] {
            Block::new().parse(1, source, Some(Keyword::If), 0).unwrap();
        }
        let error = Block::new()
            .parse(1, b"if < input A=x then; then", Some(Keyword::If), 0)
            .unwrap_err();
        assert_eq!(
            (error.at, error.reason),
            (15, b"expected a command after if".as_slice())
        );
    }

    #[test]
    fn short_reads_preserve_lines_and_stop_at_explicit_exit() {
        let data = b"first\r\n\nexit 4\nnever";
        let mut seen = std::vec::Vec::new();
        let result = read_lines(
            |offset, chunk| {
                let bytes = &data[offset as usize..];
                let count = bytes.len().min(2);
                chunk[..count].copy_from_slice(&bytes[..count]);
                Ok(count)
            },
            |number, line| {
                seen.push((number, line.to_vec()));
                Ok((line == b"exit 4").then_some(4))
            },
        );
        assert_eq!(result, Ok(Some(4)));
        assert_eq!(
            seen,
            [
                (1, b"first".to_vec()),
                (2, b"".to_vec()),
                (3, b"exit 4".to_vec())
            ]
        );
    }

    #[test]
    fn incomplete_line_is_never_evaluated_after_io_or_allocation_failure() {
        let read = |offset, chunk: &mut [u8]| {
            if offset == 0 {
                chunk[..3].copy_from_slice(b"bad");
                Ok(3)
            } else {
                Err(-5)
            }
        };
        assert_eq!(read_lines(read, |_, _| panic!()), Err(-5));
        assert_eq!(
            super::super::growth_budget(0, || read_lines(read, |_, _| panic!())),
            Err(-12)
        );
    }
}
