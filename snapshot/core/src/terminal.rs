//! Allocation-free incremental ANSI subset, independent of devices and processes.
//! One parser belongs to one terminal stream. Serialize feed/action application
//! with rendering; write boundaries do not terminate sequences. See M15a contracts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub foreground: u8,
    pub background: u8,
    pub bold: bool,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            foreground: 7,
            background: 0,
            bold: false,
        }
    }
}
/// Conventional ANSI palette; bold never implicitly selects a bright entry.
pub const PALETTE: [[u8; 3]; 16] = [
    [0, 0, 0],
    [170, 0, 0],
    [0, 170, 0],
    [170, 85, 0],
    [0, 0, 170],
    [170, 0, 170],
    [0, 170, 170],
    [170, 170, 170],
    [85, 85, 85],
    [255, 85, 85],
    [85, 255, 85],
    [255, 255, 85],
    [85, 85, 255],
    [255, 85, 255],
    [85, 255, 255],
    [255, 255, 255],
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Print(u8),
    Position(usize, usize), // zero-based row, column
    Move(i32, i32),         // row, column delta
    Column(usize),
    EraseDisplay(u16),
    EraseLine(u16),
    Visibility(bool),
    Reset,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    Csi,
    String,
    StringEscape,
}
/// CSI parameters: at most 16 values, each <= 65535, at most 128 bytes.
/// Overflow/malformed CSI is discarded through its final byte or budget; strings
/// are discarded through BEL/ST or 4096 bytes. ESC restarts CSI; CAN/SUB cancel.
pub struct Parser {
    state: State,
    parameters: [u16; 16],
    index: usize,
    private: bool,
    invalid: bool,
    length: usize,
    style: Style,
}
impl Default for Parser {
    fn default() -> Self {
        Self {
            state: State::Ground,
            parameters: [0; 16],
            index: 0,
            private: false,
            invalid: false,
            length: 0,
            style: Style::default(),
        }
    }
}
impl Parser {
    /// Current validated palette indices (0..16) and weight. Returned by value
    /// so consumers cannot invalidate parser-owned color state.
    pub fn style(&self) -> Style {
        self.style
    }
    pub fn feed(&mut self, byte: u8) -> Option<Action> {
        if matches!(byte, 0x18 | 0x1a) {
            self.state = State::Ground;
            return None;
        }
        if matches!(self.state, State::String | State::StringEscape) {
            self.length += 1;
            if byte == 7
                || (self.state == State::StringEscape && byte == b'\\')
                || self.length >= 4096
            {
                self.state = State::Ground;
            } else {
                self.state = if byte == 27 {
                    State::StringEscape
                } else {
                    State::String
                };
            }
            return None;
        }
        if byte == 27 {
            self.state = State::Escape;
            return None;
        }
        match self.state {
            State::Ground => match byte {
                8 | 9 | 10 | 13 | 32..=255 => Some(Action::Print(byte)),
                _ => None,
            },
            State::Escape => {
                self.state = State::Ground;
                match byte {
                    b'[' => {
                        self.state = State::Csi;
                        self.parameters = [0; 16];
                        self.index = 0;
                        self.private = false;
                        self.invalid = false;
                        self.length = 0;
                        None
                    }
                    b']' | b'P' | b'^' | b'_' | b'X' => {
                        self.state = State::String;
                        self.length = 0;
                        None
                    }
                    b'c' => {
                        self.style = Style::default();
                        Some(Action::Reset)
                    }
                    _ => None,
                }
            }
            State::Csi => {
                self.length += 1;
                if (0x40..=0x7e).contains(&byte) {
                    self.state = State::Ground;
                    if self.invalid {
                        return None;
                    }
                    return self.command(byte);
                }
                if self.length >= 128 {
                    self.state = State::Ground;
                    return None;
                }
                match byte {
                    b'?' if self.length == 1 => self.private = true,
                    b'0'..=b'9' => {
                        if let Some(value) = self.parameters[self.index]
                            .checked_mul(10)
                            .and_then(|v| v.checked_add(u16::from(byte - b'0')))
                        {
                            self.parameters[self.index] = value;
                        } else {
                            self.invalid = true;
                        }
                    }
                    b';' if self.index + 1 < self.parameters.len() => self.index += 1,
                    0..=31 => {}
                    _ => self.invalid = true,
                }
                None
            }
            State::String | State::StringEscape => unreachable!(),
        }
    }
    fn command(&mut self, final_byte: u8) -> Option<Action> {
        let p = &self.parameters[..=self.index];
        if self.private {
            return if p == [25] && matches!(final_byte, b'h' | b'l') {
                Some(Action::Visibility(final_byte == b'h'))
            } else {
                None
            };
        }
        let count = i32::from(p[0].max(1));
        match final_byte {
            b'm' => {
                // Reject an unsupported SGR as a unit, particularly 38/48
                // extended-color operands that might otherwise become styles.
                if !p.iter().all(
                    |n| matches!(n, 0 | 1 | 22 | 30..=37 | 39 | 40..=47 | 49 | 90..=97 | 100..=107),
                ) {
                    return None;
                }
                for &n in p {
                    match n {
                        0 => self.style = Style::default(),
                        1 => self.style.bold = true,
                        22 => self.style.bold = false,
                        30..=37 => self.style.foreground = (n - 30) as u8,
                        39 => self.style.foreground = 7,
                        40..=47 => self.style.background = (n - 40) as u8,
                        49 => self.style.background = 0,
                        90..=97 => self.style.foreground = (n - 90 + 8) as u8,
                        100..=107 => self.style.background = (n - 100 + 8) as u8,
                        _ => unreachable!(),
                    }
                }
                None
            }
            b'H' | b'f' if p.len() <= 2 => Some(Action::Position(
                usize::from(p[0].max(1) - 1),
                usize::from(p.get(1).copied().unwrap_or(0).max(1) - 1),
            )),
            b'A' if p.len() == 1 => Some(Action::Move(-count, 0)),
            b'B' if p.len() == 1 => Some(Action::Move(count, 0)),
            b'C' if p.len() == 1 => Some(Action::Move(0, count)),
            b'D' if p.len() == 1 => Some(Action::Move(0, -count)),
            b'G' if p.len() == 1 => Some(Action::Column(count as usize - 1)),
            b'J' if p.len() == 1 && p[0] <= 2 => Some(Action::EraseDisplay(p[0])),
            b'K' if p.len() == 1 && p[0] <= 2 => Some(Action::EraseLine(p[0])),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    fn feed(parser: &mut Parser, bytes: &[u8]) -> std::vec::Vec<Action> {
        bytes.iter().filter_map(|b| parser.feed(*b)).collect()
    }
    #[test]
    fn fragmented_styles_and_defaults() {
        let stream = b"\x1b[1;91;104mA\x1b[22;39;49mB\x1b[mC";
        for split in 0..=stream.len() {
            let mut p = Parser::default();
            let mut a = feed(&mut p, &stream[..split]);
            a.extend(feed(&mut p, &stream[split..]));
            assert_eq!(
                a,
                [
                    Action::Print(b'A'),
                    Action::Print(b'B'),
                    Action::Print(b'C')
                ]
            );
            assert_eq!(p.style(), Style::default());
        }
        let mut p = Parser::default();
        feed(&mut p, b"\x1b[1;91;104m");
        assert_eq!(
            p.style(),
            Style {
                foreground: 9,
                background: 12,
                bold: true
            }
        );
        feed(&mut p, b"\x1b[22m");
        assert!(!p.style().bold);
        assert_eq!(p.style().foreground, 9);
    }
    #[test]
    fn coordinates_modes_and_recovery() {
        let mut p = Parser::default();
        assert_eq!(
            feed(
                &mut p,
                b"\x1b[;H\x1b[0A\x1b[65535C\x1b[2J\x1b[1K\x1b[?25l\x1b[?25h"
            ),
            [
                Action::Position(0, 0),
                Action::Move(-1, 0),
                Action::Move(0, 65535),
                Action::EraseDisplay(2),
                Action::EraseLine(1),
                Action::Visibility(false),
                Action::Visibility(true)
            ]
        );
        assert_eq!(
            feed(
                &mut p,
                b"\x1b[999999A!\x1b[1:2m!\x1b[1;2;3H!\x1b[38;5;31m!\x1b[1\x18!\x1b[3\x1b[32m!"
            ),
            std::vec![Action::Print(b'!');6]
        );
        assert_eq!(p.style().foreground, 2);
        assert_eq!(
            feed(&mut p, b"\x1b]bad\x1b[31m\x07X\x1bPbad\x1b\\Y"),
            [Action::Print(b'X'), Action::Print(b'Y')]
        );
        feed(&mut p, b"\x1b[");
        feed(&mut p, &[b'1'; 128]);
        assert_eq!(p.feed(b'Z'), Some(Action::Print(b'Z')));
        feed(&mut p, b"\x1b]");
        feed(&mut p, &[b'x'; 4096]);
        assert_eq!(p.feed(b'Z'), Some(Action::Print(b'Z')));
    }
}
