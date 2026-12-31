//! Bounded expression parsing and typed arithmetic for the desktop Calculator.
//! Each parser borrows an ASCII entry buffer, so the number of recursive
//! calls is bounded by the number of entered tokens. Evaluation has no heap
//! allocation and never changes application state on failure.

use core::fmt;

pub const ENTRY_BYTES: usize = 192;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Syntax,
    DivisionByZero,
    Domain,
    Overflow,
    InvalidShift,
}

impl Error {
    pub const fn message(self) -> &'static str {
        match self {
            Self::Syntax => "Invalid expression",
            Self::DivisionByZero => "Cannot divide by zero",
            Self::Domain => "Outside function domain",
            Self::Overflow => "Number out of range",
            Self::InvalidShift => "Shift must be 0 through 63",
        }
    }
}

type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Basic,
    Scientific,
    Programmer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Radix {
    Binary,
    Octal,
    Decimal,
    Hexadecimal,
}

impl Radix {
    pub const fn base(self) -> u32 {
        match self {
            Self::Binary => 2,
            Self::Octal => 8,
            Self::Decimal => 10,
            Self::Hexadecimal => 16,
        }
    }

    pub fn write_number(self, to: &mut impl fmt::Write, value: u64) -> fmt::Result {
        match self {
            Self::Binary => write!(to, "{value:b}"),
            Self::Octal => write!(to, "{value:o}"),
            Self::Decimal => write!(to, "{value}"),
            Self::Hexadecimal => write!(to, "{value:X}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Real(f64),
    Word(u64),
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub mode: Mode,
    pub degrees: bool,
    pub radix: Radix,
}

pub fn evaluate(input: &str, settings: Settings, previous: Option<Value>) -> Result<Value> {
    if input.len() > ENTRY_BYTES || !input.is_ascii() {
        return Err(Error::Syntax);
    }
    let mut parser = Parser {
        remaining: input.as_bytes(),
        settings,
        previous,
    };
    let answer = parser.expression(0)?;
    if parser.rest().is_empty() {
        Ok(answer)
    } else {
        Err(Error::Syntax)
    }
}

#[derive(Clone, Copy)]
enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Power,
    And,
    Or,
    Xor,
    Left,
    Right,
}

fn finite(value: f64) -> Result<Value> {
    if value.is_nan() {
        Err(Error::Domain)
    } else if value.is_infinite() {
        Err(Error::Overflow)
    } else {
        Ok(Value::Real(value))
    }
}

impl Operator {
    fn apply(self, left: Value, right: Value) -> Result<Value> {
        use Operator::*;
        match (left, right) {
            (Value::Real(left), Value::Real(right)) => finite(match self {
                Add => left + right,
                Subtract => left - right,
                Multiply => left * right,
                Divide if right == 0.0 => return Err(Error::DivisionByZero),
                Divide => left / right,
                Power => {
                    if left == 0.0 && right < 0.0 {
                        return Err(Error::DivisionByZero);
                    }
                    // SAFETY: compiler-builtins provides pow for this target ABI.
                    unsafe { pow(left, right) }
                }
                _ => return Err(Error::Syntax),
            }),
            (Value::Word(left), Value::Word(right)) => Ok(Value::Word(match self {
                Add => left.wrapping_add(right),
                Subtract => left.wrapping_sub(right),
                Multiply => left.wrapping_mul(right),
                Divide => left.checked_div(right).ok_or(Error::DivisionByZero)?,
                And => left & right,
                Or => left | right,
                Xor => left ^ right,
                Left | Right if right >= u64::BITS.into() => return Err(Error::InvalidShift),
                Left => left << right,
                Right => left >> right,
                Power => return Err(Error::Syntax),
            })),
            _ => Err(Error::Syntax),
        }
    }
}

// The pinned freestanding Rust target supplies these symbols through
// compiler-builtins. No hosted libc, FPU mode change or third-party dependency
// is needed. Host tests resolve the same ABI names through their system libm.
unsafe extern "C" {
    fn pow(base: f64, exponent: f64) -> f64;
    fn sqrt(argument: f64) -> f64;
    fn log(argument: f64) -> f64;
    fn log10(argument: f64) -> f64;
    fn sin(argument: f64) -> f64;
    fn cos(argument: f64) -> f64;
    fn tan(argument: f64) -> f64;
}

#[derive(Clone, Copy)]
enum Function {
    Sqrt,
    Log,
    Ln,
    Sin,
    Cos,
    Tan,
}

const FUNCTIONS: &[(&[u8], Function)] = &[
    (b"sqrt", Function::Sqrt),
    (b"log", Function::Log),
    (b"ln", Function::Ln),
    (b"sin", Function::Sin),
    (b"cos", Function::Cos),
    (b"tan", Function::Tan),
];

impl Function {
    fn apply(self, value: f64, degrees: bool) -> Result<Value> {
        let trig_argument = if degrees {
            (value % 360.0) * (core::f64::consts::PI / 180.0)
        } else {
            value
        };
        // SAFETY: these functions take and return values with no pointer or
        // state preconditions. The guards below classify mathematical errors.
        let result = unsafe {
            match self {
                Self::Sqrt if value >= 0.0 => sqrt(value),
                Self::Log if value > 0.0 => log10(value),
                Self::Ln if value > 0.0 => log(value),
                Self::Sin => sin(trig_argument),
                Self::Cos => cos(trig_argument),
                Self::Tan if degrees && (value % 180.0).abs() == 90.0 => {
                    return Err(Error::Domain);
                }
                Self::Tan => tan(trig_argument),
                _ => return Err(Error::Domain),
            }
        };
        finite(result)
    }
}

struct Parser<'a> {
    remaining: &'a [u8],
    settings: Settings,
    previous: Option<Value>,
}

impl Parser<'_> {
    fn rest(&mut self) -> &[u8] {
        self.remaining = self.remaining.trim_ascii_start();
        self.remaining
    }

    fn take(&mut self, token: &[u8]) -> bool {
        self.rest();
        if self
            .remaining
            .get(..token.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(token))
        {
            self.remaining = &self.remaining[token.len()..];
            true
        } else {
            false
        }
    }

    fn expression(&mut self, minimum: u8) -> Result<Value> {
        let mut left = self.operand()?;
        while let Some((operator, width, precedence)) = self.next_operator() {
            if precedence < minimum {
                break;
            }
            self.remaining = &self.remaining[width..];
            // Powers associate to the right. Other operators associate left.
            let right =
                self.expression(precedence + u8::from(!matches!(operator, Operator::Power)))?;
            left = operator.apply(left, right)?;
        }
        Ok(left)
    }

    fn next_operator(&mut self) -> Option<(Operator, usize, u8)> {
        use Operator::*;
        let mode = self.settings.mode;
        let word = mode == Mode::Programmer;
        Some(match self.rest() {
            [b'|', ..] if word => (Or, 1, 1),
            [b'^', ..] if word => (Xor, 1, 2),
            [b'&', ..] if word => (And, 1, 3),
            [b'<', b'<', ..] if word => (Left, 2, 4),
            [b'>', b'>', ..] if word => (Right, 2, 4),
            [b'+', ..] => (Add, 1, 5),
            [b'-', ..] => (Subtract, 1, 5),
            [b'*', ..] => (Multiply, 1, 6),
            [b'/', ..] => (Divide, 1, 6),
            [b'^', ..] if mode == Mode::Scientific => (Power, 1, 7),
            _ => return None,
        })
    }

    fn operand(&mut self) -> Result<Value> {
        // Unary signs bind more tightly than multiplication and less
        // tightly than scientific power, so -2^2 evaluates as -(2^2).
        if self.take(b"+") {
            return self.expression(7);
        }
        if self.take(b"-") {
            return Ok(match self.expression(7)? {
                Value::Real(value) => Value::Real(-value),
                Value::Word(value) => Value::Word(value.wrapping_neg()),
            });
        }
        let mode = self.settings.mode;
        if mode == Mode::Programmer && self.take(b"~") {
            let Value::Word(value) = self.expression(7)? else {
                return Err(Error::Syntax);
            };
            return Ok(Value::Word(!value));
        }
        if mode != Mode::Basic && self.take(b"(") {
            return self.parenthesized();
        }
        if self.take(b"ans") {
            return self.previous.ok_or(Error::Syntax);
        }
        if mode == Mode::Scientific {
            if self.take(b"pi") {
                return Ok(Value::Real(core::f64::consts::PI));
            }
            for &(name, function) in FUNCTIONS {
                if self.take(name) {
                    if !self.take(b"(") {
                        return Err(Error::Syntax);
                    }
                    let Value::Real(value) = self.parenthesized()? else {
                        return Err(Error::Syntax);
                    };
                    return function.apply(value, self.settings.degrees);
                }
            }
        }
        self.number()
    }

    fn parenthesized(&mut self) -> Result<Value> {
        let value = self.expression(0)?;
        if self.take(b")") {
            Ok(value)
        } else {
            Err(Error::Syntax)
        }
    }

    fn number(&mut self) -> Result<Value> {
        let rem = self.remaining;
        if self.settings.mode == Mode::Programmer {
            let digits = rem
                .iter()
                .take_while(|byte| byte.is_ascii_hexdigit())
                .count();
            let (number, rest) = rem.split_at(digits);
            self.remaining = rest;
            let text = core::str::from_utf8(number).map_err(|_| Error::Syntax)?;
            let value = u64::from_str_radix(text, self.settings.radix.base()).map_err(|error| {
                if *error.kind() == core::num::IntErrorKind::PosOverflow {
                    Error::Overflow
                } else {
                    Error::Syntax
                }
            })?;
            return Ok(Value::Word(value));
        }
        let mantissa = rem
            .iter()
            .take_while(|byte| byte.is_ascii_digit() || **byte == b'.')
            .count();
        let mut length = mantissa;
        if mantissa != 0
            && self.settings.mode == Mode::Scientific
            && matches!(rem.get(mantissa), Some(b'e' | b'E'))
        {
            length += 1;
            length += usize::from(matches!(rem.get(length), Some(b'+' | b'-')));
            length += rem[length..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
        }
        let (number, rest) = rem.split_at(length);
        self.remaining = rest;
        let text = core::str::from_utf8(number).map_err(|_| Error::Syntax)?;
        finite(text.parse().map_err(|_| Error::Syntax)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASIC: Settings = Settings {
        mode: Mode::Basic,
        degrees: true,
        radix: Radix::Decimal,
    };
    const SCIENTIFIC: Settings = Settings {
        mode: Mode::Scientific,
        ..BASIC
    };
    const HEX: Settings = Settings {
        mode: Mode::Programmer,
        radix: Radix::Hexadecimal,
        ..BASIC
    };

    #[test]
    fn arithmetic_precedence_and_signs() {
        assert_eq!(
            evaluate(" 1.5 + 2 * -3", BASIC, None),
            Ok(Value::Real(-4.5))
        );
        assert_eq!(evaluate("15 / 3 / 5", BASIC, None), Ok(Value::Real(1.0)));
        assert_eq!(
            evaluate("Ans+1", BASIC, Some(Value::Real(9.0))),
            Ok(Value::Real(10.0))
        );
        assert_eq!(
            evaluate("1 / -0.0", BASIC, None),
            Err(Error::DivisionByZero)
        );
    }

    #[test]
    fn scientific_precedence_and_domain() {
        assert_eq!(evaluate("2^3^2", SCIENTIFIC, None), Ok(Value::Real(512.0)));
        assert_eq!(
            evaluate("-2^2 + 2^-3", SCIENTIFIC, None),
            Ok(Value::Real(-3.875))
        );
        assert_eq!(
            evaluate("sqrt(3^2+4^2)+log(1e2)", SCIENTIFIC, None),
            Ok(Value::Real(7.0))
        );
        assert_eq!(evaluate("sqrt(-1)", SCIENTIFIC, None), Err(Error::Domain));
        assert_eq!(evaluate("log(0)", SCIENTIFIC, None), Err(Error::Domain));
        assert_eq!(
            evaluate("0^-2", SCIENTIFIC, None),
            Err(Error::DivisionByZero)
        );
        assert_eq!(evaluate("2^4096", SCIENTIFIC, None), Err(Error::Overflow));
        assert_eq!(evaluate("tan(-270)", SCIENTIFIC, None), Err(Error::Domain));
        assert_eq!(evaluate("cos(1e)", SCIENTIFIC, None), Err(Error::Syntax));
    }

    #[test]
    fn angle_unit_changes_result() {
        for (entry, settings) in [
            ("sin(30)", SCIENTIFIC),
            (
                "sin(pi/6)",
                Settings {
                    degrees: false,
                    ..SCIENTIFIC
                },
            ),
        ] {
            let Value::Real(value) = evaluate(entry, settings, None).unwrap() else {
                panic!()
            };
            assert!((value - 0.5).abs() < 1e-12);
        }
    }

    #[test]
    fn programmer_is_unsigned_64_bit_and_checks_literals_and_shifts() {
        assert_eq!(evaluate("2A", HEX, None), Ok(Value::Word(42)));
        assert_eq!(
            evaluate("Ans << 1", HEX, Some(Value::Word(42))),
            Ok(Value::Word(84))
        );
        assert_eq!(evaluate("~0 >> 3F", HEX, None), Ok(Value::Word(1)));
        assert_eq!(evaluate("2 | 1 ^ 3 & 6", HEX, None), Ok(Value::Word(3)));
        assert_eq!(
            evaluate("FFFFFFFFFFFFFFFF + 2", HEX, None),
            Ok(Value::Word(1))
        );
        assert_eq!(
            evaluate("10000000000000000", HEX, None),
            Err(Error::Overflow)
        );
        assert_eq!(evaluate("1 << 40", HEX, None), Err(Error::InvalidShift));
        assert_eq!(evaluate("7 / 2", HEX, None), Ok(Value::Word(3)));
        assert_eq!(evaluate("7 / 0", HEX, None), Err(Error::DivisionByZero));
        assert_eq!(
            evaluate(
                "2A",
                Settings {
                    radix: Radix::Binary,
                    ..HEX
                },
                None
            ),
            Err(Error::Syntax)
        );
        let mut output = String::new();
        Radix::Octal.write_number(&mut output, 42).unwrap();
        assert_eq!(output, "52");
    }

    #[test]
    fn parser_rejects_partial_input_and_bounds_nesting() {
        for input in [
            "sqrtX(9)",
            "sqrtln(2)",
            "sqrt (",
            "()",
            "1.2.3",
            "1 2",
            "2^",
            "π",
            "pipi",
        ] {
            assert_eq!(
                evaluate(input, SCIENTIFIC, None),
                Err(Error::Syntax),
                "{input}"
            );
        }
        let nested = format!("{}1{}", "(".repeat(95), ")".repeat(95));
        assert_eq!(evaluate(&nested, SCIENTIFIC, None), Ok(Value::Real(1.0)));
        let deep = format!("{}1", "+".repeat(ENTRY_BYTES));
        assert_eq!(evaluate(&deep, SCIENTIFIC, None), Err(Error::Syntax));
        assert_eq!(Error::DivisionByZero.message(), "Cannot divide by zero");
    }
}
