//! M05 command units: literal UTF-8 words, quoting/escaping, one pipe and file
//! redirections. Unsupported operators reject the entire unit before effects.
//! Expansion, compound commands and background jobs belong to the later shell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Word {
    start: usize,
    end: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Syntax,
    Unsupported,
    Capacity,
    Utf8,
}
pub struct Unit {
    bytes: [u8; 4096],
    words: [Word; 16],
    count: usize,
    pub split: usize,
    pub input: Option<usize>,
    pub output: Option<usize>,
}
impl Unit {
    pub fn parse(source: &[u8]) -> Result<Self, Error> {
        core::str::from_utf8(source).map_err(|_| Error::Utf8)?;
        let mut unit = Self {
            bytes: [0; 4096],
            words: [Word::default(); 16],
            count: 0,
            split: 0,
            input: None,
            output: None,
        };
        let mut used = 0;
        let mut at = 0;
        let mut redirection = None;
        let mut redirected = false;
        while at < source.len() {
            let ch = source[at];
            if ch.is_ascii_whitespace() {
                at += 1;
                continue;
            }
            if ch == b'|' {
                if redirection.is_some() || redirected || unit.split != 0 || unit.count == 0 {
                    return Err(Error::Syntax);
                }
                unit.split = unit.count;
                at += 1;
                continue;
            }
            if matches!(ch, b'<' | b'>') {
                if redirection.is_some() || unit.count == 0 {
                    return Err(Error::Syntax);
                }
                redirection = Some(ch);
                redirected = true;
                at += 1;
                continue;
            }
            if redirected && redirection.is_none() {
                return Err(Error::Syntax);
            }
            if unit.count == 16 {
                return Err(Error::Capacity);
            }
            let start = used;
            let mut quote = 0;
            let mut present = false;
            while at < source.len() {
                let mut ch = source[at];
                if quote == 0 && (ch.is_ascii_whitespace() || matches!(ch, b'|' | b'<' | b'>')) {
                    break;
                }
                if ch == 0
                    || (quote != b'\'' && matches!(ch, b'$' | b'`'))
                    || (quote == 0
                        && matches!(ch, b';' | b'&' | b'(' | b')' | b'*' | b'?' | b'[' | b']'))
                {
                    return Err(Error::Unsupported);
                }
                present = true;
                at += 1;
                if matches!(ch, b'\'' | b'"') && (quote == 0 || quote == ch) {
                    quote = if quote == 0 { ch } else { 0 };
                    continue;
                }
                if ch == b'\\' && quote != b'\'' {
                    ch = *source.get(at).ok_or(Error::Syntax)?;
                    if ch == 0 || ch == b'\n' || ch == b'\r' {
                        return Err(Error::Syntax);
                    }
                    at += 1;
                }
                if used == 4096 {
                    return Err(Error::Capacity);
                }
                unit.bytes[used] = ch;
                used += 1;
            }
            if quote != 0 || !present {
                return Err(Error::Syntax);
            }
            unit.words[unit.count] = Word { start, end: used };
            if let Some(operator) = redirection.take() {
                let destination = if operator == b'<' {
                    &mut unit.input
                } else {
                    &mut unit.output
                };
                if destination.replace(unit.count).is_some() || start == used {
                    return Err(Error::Syntax);
                }
            }
            unit.count += 1;
        }
        if redirection.is_some()
            || unit.count == 0
            || unit.split != 0 && unit.split >= unit.command_count()
        {
            return Err(Error::Syntax);
        }
        Ok(unit)
    }
    /// Borrow validated words without copying the4KiB parser buffer into
    /// every nested capture frame. The view cannot outlive its owning unit.
    pub fn view(&self) -> View<'_> {
        View {
            bytes: &self.bytes,
            words: &self.words[..self.count],
            split: self.split,
            input: self.input,
            output: self.output,
        }
    }
    /// Remove literal leading command words while preserving the complete pipe
    /// and redirections. A prefix may not cross the first command boundary.
    pub fn without_prefix(&self, count: usize) -> Result<Self, Error> {
        if count >= self.command_count() || (self.split != 0 && count >= self.split) {
            return Err(Error::Syntax);
        }
        let mut words = [Word::default(); 16];
        words[..self.count - count].copy_from_slice(&self.words[count..self.count]);
        Ok(Self {
            bytes: self.bytes,
            words,
            count: self.count - count,
            split: if self.split == 0 {
                0
            } else {
                self.split - count
            },
            input: self.input.map(|i| i - count),
            output: self.output.map(|i| i - count),
        })
    }
    pub fn command_count(&self) -> usize {
        self.count - usize::from(self.input.is_some()) - usize::from(self.output.is_some())
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn word(&self, index: usize) -> &str {
        let word = self.words[index];
        // Quoting/escaping removes ASCII only; a validated multibyte sequence
        // is copied intact and no byte ranges are split inside a UTF-8 codepoint.
        core::str::from_utf8(&self.bytes[word.start..word.end]).expect("literal UTF-8 word")
    }
    pub fn metadata(&self) -> u64 {
        self.split as u64
            | (self.input.map_or(0, |i| i + 1) as u64) << 8
            | (self.output.map_or(0, |i| i + 1) as u64) << 16
    }
}

/// Read-only invocation view; prefix removal preserves literal word offsets,
/// pipeline boundaries and redirections without another parser buffer.
#[derive(Clone, Copy)]
pub struct View<'a> {
    bytes: &'a [u8; 4096],
    words: &'a [Word],
    pub split: usize,
    pub input: Option<usize>,
    pub output: Option<usize>,
}
impl<'a> View<'a> {
    pub fn without_prefix(self, count: usize) -> Result<Self, Error> {
        if count >= self.command_count() || (self.split != 0 && count >= self.split) {
            return Err(Error::Syntax);
        }
        Ok(Self {
            words: &self.words[count..],
            split: if self.split == 0 {
                0
            } else {
                self.split - count
            },
            input: self.input.map(|i| i - count),
            output: self.output.map(|i| i - count),
            ..self
        })
    }
    pub fn command_count(self) -> usize {
        self.words.len() - usize::from(self.input.is_some()) - usize::from(self.output.is_some())
    }
    pub fn len(self) -> usize {
        self.words.len()
    }
    pub fn is_empty(self) -> bool {
        self.words.is_empty()
    }
    pub fn word(self, index: usize) -> &'a str {
        self.words.get(index).map_or("", |w| {
            core::str::from_utf8(&self.bytes[w.start..w.end]).expect("validated literal UTF-8")
        })
    }
}

#[cfg(test)]
mod prefix_tests {
    use super::*;
    #[test]
    fn target_prefix_preserves_entire_literal_pipeline_and_redirections() {
        let original = Unit::parse(b"runas bob echo '2+2' | bc > result < input").unwrap();
        let command = original.without_prefix(2).unwrap();
        let view = original.view().without_prefix(2).unwrap();
        assert_eq!(view.len(), command.len());
        assert_eq!(view.split, command.split);
        assert_eq!(view.input, command.input);
        assert_eq!(view.output, command.output);
        for i in 0..command.len() {
            assert_eq!(view.word(i), command.word(i));
        }
        assert!(
            original
                .view()
                .without_prefix(original.command_count())
                .is_err()
        );
        assert_eq!(command.word(0), "echo");
        assert_eq!(command.word(1), "2+2");
        assert_eq!(command.split, 2);
        assert_eq!(command.word(command.output.unwrap()), "result");
        assert_eq!(command.word(command.input.unwrap()), "input");
        assert!(
            Unit::parse(b"runas bob | bc")
                .unwrap()
                .without_prefix(2)
                .is_err()
        );
        assert!(
            Unit::parse(b"runas bob")
                .unwrap()
                .without_prefix(2)
                .is_err()
        );
        assert_eq!(original.word(0), "runas");
    }
}
