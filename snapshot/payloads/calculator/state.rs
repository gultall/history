use super::engine::{self, ENTRY_BYTES, Mode, Radix, Settings, Value};
use core::fmt::{self, Write};

pub(super) struct Line<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Line<N> {
    pub const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    pub fn text(&self) -> &str {
        // write_str admits ASCII only, and deletion is by one ASCII byte.
        core::str::from_utf8(&self.bytes[..self.len]).expect("ASCII calculator line")
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn backspace(&mut self) {
        self.len = self.len.saturating_sub(1);
    }
}

impl<const N: usize> Write for Line<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if !text.is_ascii() || text.len() > N - self.len {
            return Err(fmt::Error);
        }
        self.bytes[self.len..self.len + text.len()].copy_from_slice(text.as_bytes());
        self.len += text.len();
        Ok(())
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Action {
    Mode(Mode),
    Degrees(bool),
    Base(Radix),
    Insert(&'static str),
    Clear,
    Backspace,
    Equals,
    Exit,
}

pub(super) struct Calculator {
    pub settings: Settings,
    entry: Line<ENTRY_BYTES>,
    previous: Option<Value>,
    entry_answer: Option<Value>,
    result: Option<Value>,
    error: Option<&'static str>,
}

impl Calculator {
    pub const fn new() -> Self {
        Self {
            settings: Settings {
                mode: Mode::Basic,
                degrees: true,
                radix: Radix::Decimal,
            },
            entry: Line::new(),
            previous: None,
            entry_answer: None,
            result: None,
            error: None,
        }
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Mode(mode) if mode != self.settings.mode => {
                self.settings.mode = mode;
                self.clear();
            }
            Action::Degrees(degrees) => self.settings.degrees = degrees,
            Action::Base(base)
                if base != self.settings.radix && self.settings.mode == Mode::Programmer =>
            {
                // Read the complete expression in the old base first.
                if self.entry.text().is_empty() || self.evaluate() {
                    self.settings.radix = base;
                    // Avoid presenting an old-base expression as new-base input.
                    self.entry.clear();
                }
            }
            Action::Insert(text) => self.insert(text),
            Action::Equals => {
                self.evaluate();
            }
            Action::Backspace => {
                self.entry.backspace();
                self.error = None;
                self.result = None;
            }
            Action::Clear => self.clear(),
            _ => {}
        }
    }

    pub fn available(&self, action: Action) -> bool {
        if self.settings.mode == Mode::Programmer
            && let Action::Insert(entry) = action
            && entry.len() == 1
            && let Some(digit) = char::from(entry.as_bytes()[0]).to_digit(16)
        {
            return digit < self.settings.radix.base();
        }
        true
    }

    pub fn insert(&mut self, text: &str) {
        self.error = None;
        let chaining = self.result.take().is_some();
        if chaining || self.entry.text().is_empty() {
            // Bind Ans for this expression through edits after evaluation.
            self.entry_answer = self.previous;
        }
        if chaining {
            self.entry.clear();
            if text
                .as_bytes()
                .first()
                .is_some_and(|c| b"+-*/&|^<>".contains(c))
            {
                let _ = self.entry.write_str("Ans");
            }
        }
        if self.entry.write_str(text).is_err() {
            self.error = Some("Expression is too long");
        }
    }

    fn clear(&mut self) {
        self.entry.clear();
        self.previous = None;
        self.entry_answer = None;
        self.result = None;
        self.error = None;
    }

    fn evaluate(&mut self) -> bool {
        if self.result.is_some() || self.entry.text().is_empty() {
            return true;
        }
        match engine::evaluate(self.entry.text(), self.settings, self.entry_answer) {
            Ok(value) => {
                self.result = Some(value);
                self.previous = Some(value);
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(error.message());
                false
            }
        }
    }

    pub fn expression(&self) -> &str {
        self.entry.text()
    }

    pub fn error(&self) -> Option<&'static str> {
        self.error
    }

    pub fn output(&self) -> Line<80> {
        let mut output = Line::new();
        let formatted = match self.result {
            Some(Value::Word(word)) => self.settings.radix.write_number(&mut output, word),
            Some(Value::Real(real)) => write_real(&mut output, real),
            None if self.expression().is_empty() => output.write_str("0"),
            None => Ok(()),
        };
        // A full 64-bit binary result occupies only 64 ASCII characters.
        formatted.expect("bounded calculator result");
        output
    }
}

/// Display 12 significant digits, with decimal notation for ordinary
/// magnitudes. Calculations continue from the unrounded underlying value.
fn write_real(output: &mut impl Write, value: f64) -> fmt::Result {
    if value == 0.0 {
        return output.write_char('0');
    }
    let mut scientific = Line::<32>::new();
    write!(scientific, "{value:.11e}")?;
    let (mantissa, exponent) = scientific.text().split_once('e').ok_or(fmt::Error)?;
    let power: i32 = exponent.parse().map_err(|_| fmt::Error)?;
    let digits = mantissa.trim_end_matches('0').trim_end_matches('.');
    if !(-6..12).contains(&power) {
        return write!(output, "{digits}e{power}");
    }
    let mut unsigned = digits;
    if let Some(rest) = digits.strip_prefix('-') {
        output.write_char('-')?;
        unsigned = rest;
    }
    let mut significand = unsigned.bytes().filter(|&byte| byte != b'.');
    if power < 0 {
        output.write_str("0.")?;
        for _ in 0..(-power - 1) {
            output.write_char('0')?;
        }
    } else {
        for _ in 0..=power {
            output.write_char(char::from(significand.next().unwrap_or(b'0')))?;
        }
        if significand.clone().next().is_some() {
            output.write_char('.')?;
        }
    }
    for digit in significand {
        output.write_char(char::from(digit))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_radix_converts_entry_then_chains_the_unrounded_word() {
        let mut state = Calculator::new();
        state.apply(Action::Mode(Mode::Programmer));
        state.apply(Action::Base(Radix::Hexadecimal));
        state.apply(Action::Insert("2A"));
        state.apply(Action::Base(Radix::Decimal));
        assert_eq!(state.output().text(), "42");
        state.apply(Action::Insert("<<"));
        state.apply(Action::Insert("1"));
        state.apply(Action::Equals);
        assert_eq!(state.output().text(), "84");
        state.apply(Action::Base(Radix::Binary));
        assert_eq!(state.output().text(), "1010100");
        state.apply(Action::Base(Radix::Octal));
        assert_eq!(state.output().text(), "124");
        assert!(!state.available(Action::Insert("A")));
    }

    #[test]
    fn error_and_entry_are_editable_and_clear_releases_answer() {
        let mut state = Calculator::new();
        state.insert("8/0");
        state.apply(Action::Equals);
        assert_eq!(state.error(), Some("Cannot divide by zero"));
        state.apply(Action::Backspace);
        state.insert("2");
        state.apply(Action::Equals);
        assert_eq!(state.output().text(), "4");
        state.apply(Action::Clear);
        assert_eq!(state.output().text(), "0");
        assert!(state.error().is_none());
        assert_eq!(state.expression(), "");
    }

    #[test]
    fn scientific_display_is_readable_across_exponents() {
        for (value, expected) in [
            (0.49999999999999994, "0.5"),
            (-0.0, "0"),
            (0.000001, "0.000001"),
            (0.0000001, "1e-7"),
            (540_000_000_000.0, "540000000000"),
            (-1e80, "-1e80"),
            (1.25, "1.25"),
        ] {
            let mut line = Line::<80>::new();
            write_real(&mut line, value).unwrap();
            assert_eq!(line.text(), expected);
        }
    }

    #[test]
    fn editing_an_evaluated_chain_keeps_its_original_answer_operand() {
        let mut state = Calculator::new();
        state.insert("3");
        state.apply(Action::Equals);
        state.insert("+4");
        state.apply(Action::Equals);
        assert_eq!(state.output().text(), "7");
        state.apply(Action::Backspace);
        state.insert("5");
        state.apply(Action::Equals);
        assert_eq!(state.output().text(), "8");
        state.insert("+1");
        state.apply(Action::Equals);
        assert_eq!(state.output().text(), "9");
    }

    #[test]
    fn invalid_or_oversized_input_preserves_entry_and_settings() {
        let mut state = Calculator::new();
        state.apply(Action::Mode(Mode::Programmer));
        state.insert("1+");
        state.apply(Action::Base(Radix::Binary));
        assert_eq!(state.settings.radix, Radix::Decimal);
        assert_eq!(state.expression(), "1+");
        assert_eq!(state.error(), Some("Invalid expression"));
        state.insert(&"1".repeat(ENTRY_BYTES));
        assert_eq!(state.expression(), "1+");
        assert_eq!(state.error(), Some("Expression is too long"));
    }
}
