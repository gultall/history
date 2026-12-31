//! Incremental syntax cache owned by the editor event thread. Rendering uses
//! only completed rows, and edits discard the affected suffix before repaint.

use super::grammar::{Grammar, State, Style};
use crate::{desktop::Result, editor_buffer::Buffer as Document, emoji_fs, storage::Buffer};
use gultall_syscall as p;

const GRAMMAR_BYTES: u64 = 128 * 1024;
const LINE_BYTES: usize = 4096;
const SLICE_LINES: usize = 64;
const SLICE_NS: u64 = 2_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Language {
    #[default]
    Plain,
    C,
    Json,
    Lua,
    Python,
    JavaScript,
}

impl Language {
    fn from_path(path: &[u8]) -> Self {
        let name = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
        let Some(dot) = name.iter().rposition(|&b| b == b'.') else {
            return Self::Plain;
        };
        let suffix = &name[dot + 1..];
        if suffix.eq_ignore_ascii_case(b"c") || suffix.eq_ignore_ascii_case(b"h") {
            Self::C
        } else if suffix.eq_ignore_ascii_case(b"json") || suffix.eq_ignore_ascii_case(b"jsonc") {
            Self::Json
        } else if suffix.eq_ignore_ascii_case(b"lua") {
            Self::Lua
        } else if suffix.eq_ignore_ascii_case(b"py") {
            Self::Python
        } else if suffix.eq_ignore_ascii_case(b"js") || suffix.eq_ignore_ascii_case(b"mjs") {
            Self::JavaScript
        } else {
            Self::Plain
        }
    }

    fn asset(self) -> Option<&'static [u8]> {
        match self {
            Self::C => Some(b"/usr/share/editor/grammars/C.tmLanguage.json"),
            Self::Json => Some(b"/usr/share/editor/grammars/JSON.tmLanguage.json"),
            Self::Lua => Some(b"/usr/share/editor/grammars/Lua.tmLanguage.json"),
            Self::JavaScript => Some(b"/usr/share/editor/grammars/JavaScript.tmLanguage.json"),
            Self::Python => Some(b"/usr/share/editor/grammars/Python.tmLanguage.json"),
            Self::Plain => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::Json => "JSON",
            Self::Lua => "Lua",
            Self::JavaScript => "JavaScript",
            Self::Python => "Python",
            Self::Plain => "Plain Text",
        }
    }
}

#[derive(Clone, Copy)]
struct Run {
    start: u16,
    style: Style,
}

struct Line {
    next: usize,
    runs_end: usize,
    state: State,
}

#[derive(Default)]
pub(super) struct Syntax {
    pub(super) override_language: Option<Language>,
    language: Language,
    grammar: Option<Grammar>,
    failed: bool,
    lines: Option<Buffer<Line>>,
    runs: Option<Buffer<Run>>,
}

impl Syntax {
    pub(super) fn select(&mut self, path: &[u8], requested: Option<Language>) {
        let language = requested.unwrap_or_else(|| Language::from_path(path));
        self.override_language = requested;
        self.language = language;
        self.grammar = None;
        self.failed = false;
        self.lines = None;
        self.runs = None;
    }

    pub(super) fn renamed(&mut self, path: &[u8]) {
        if self.override_language.is_none() && self.language != Language::from_path(path) {
            self.select(path, None);
        }
    }

    pub(super) fn label(&self) -> &'static str {
        if self.failed {
            "Plain Text (syntax unavailable)"
        } else {
            self.language.label()
        }
    }

    pub(super) fn color(&self, row: usize, offset: usize) -> Option<u32> {
        let lines = self.lines.as_ref()?;
        let end = lines.get(row)?.runs_end;
        let start = row
            .checked_sub(1)
            .map_or(0, |previous| lines[previous].runs_end);
        let runs = &self.runs.as_ref()?[start..end];
        let index = runs.partition_point(|run| usize::from(run.start) <= offset);
        runs.get(index.checked_sub(1)?)?.style.color()
    }

    pub(super) fn changed(&mut self, at: usize) {
        if let (Some(lines), Some(runs)) = (&mut self.lines, &mut self.runs) {
            let valid = lines.partition_point(|line| line.next <= at);
            let end = valid.checked_sub(1).map_or(0, |last| lines[last].runs_end);
            lines.truncate(valid);
            runs.truncate(end);
        }
    }

    fn load(&mut self) -> Result<()> {
        let path = self.language.asset().ok_or(-22)?;
        let file = emoji_fs::open(
            path,
            p::FS_REGULAR | p::FS_NOFOLLOW,
            p::FS_READ | p::FS_METADATA,
            None,
        )?;
        let bytes = emoji_fs::read_regular_bytes_limited(&file, GRAMMAR_BYTES)?;
        self.grammar = Some(Grammar::load(&bytes)?);
        Ok(())
    }

    /// Stop at the viewport bottom. The second result requests another
    /// interleaved slice after giving queued window input a chance to run.
    pub(super) fn update(&mut self, doc: &Document, top: usize, rows: usize) -> (bool, bool) {
        if self.language == Language::Plain || self.failed || rows == 0 {
            return (false, false);
        }
        match self.advance(doc, top, (top + rows).min(doc.lines)) {
            Ok(result) => result,
            Err(_) => {
                self.failed = true;
                self.grammar = None;
                self.lines = None;
                self.runs = None;
                (true, false)
            }
        }
    }

    fn advance(&mut self, doc: &Document, top: usize, target: usize) -> Result<(bool, bool)> {
        if self.grammar.is_none() {
            self.load()?;
        }
        let grammar = self.grammar.as_mut().unwrap();
        let lines = self.lines.get_or_insert_with(Buffer::new);
        let runs = self.runs.get_or_insert_with(Buffer::new);
        let old = lines.len();
        #[cfg(not(test))]
        let deadline = p::monotonic_time().saturating_add(SLICE_NS);
        for _ in 0..SLICE_LINES {
            if lines.len() >= target {
                break;
            }
            let start = lines.last().map_or(0, |line| line.next);
            let mut state = lines.last().map_or_else(State::default, |line| line.state);

            // Never scan a document-sized line or ask the regex engine to
            // infer continuation from a truncated line. On overrun we fall
            // back to Plain Text and leave document data and history intact.
            let limit = doc.len().min(start + LINE_BYTES + 1);
            let mut text = [0; LINE_BYTES + 1];
            let mut length = 0;
            let mut terminated = false;
            for part in doc.range(start, limit) {
                let end = part.iter().position(|&b| b == b'\n');
                let bytes = &part[..end.unwrap_or(part.len())];
                text[length..length + bytes.len()].copy_from_slice(bytes);
                length += bytes.len();
                if end.is_some() {
                    terminated = true;
                    break;
                }
            }
            if length > LINE_BYTES {
                return Err(-27);
            }
            let next = start + length + 1;
            if terminated && length > 0 && text[length - 1] == b'\r' {
                length -= 1;
            }
            text[length] = b'\n';
            let line = core::str::from_utf8(&text[..=length]).map_err(|_| -84)?;
            let mut colors = [Style::Text; LINE_BYTES + 1];
            grammar.line(line, &mut state, &mut colors[..=length])?;

            let mut previous = Style::Text;
            for (column, &style) in colors[..length].iter().enumerate() {
                if style != previous {
                    runs.reserve_additional(1)?;
                    runs.push(Run {
                        start: column as u16,
                        style,
                    });
                    previous = style;
                }
            }
            lines.reserve_additional(1)?;
            lines.push(Line {
                next,
                runs_end: runs.len(),
                state,
            });
            #[cfg(not(test))]
            if p::monotonic_time() >= deadline {
                break;
            }
        }
        Ok((lines.len() > old.max(top), lines.len() < target))
    }
}

#[cfg(test)]
#[test]
fn bundled_grammars_retokenize_and_fall_back() {
    const C: &[u8] = include_bytes!("../../vendor/textmate-grammars/C.tmLanguage.json");
    const JSON: &[u8] = include_bytes!("../../vendor/textmate-grammars/JSON.tmLanguage.json");
    let mut doc = Document::new().unwrap();
    doc.replace(
        0,
        0,
        "int n = 42;\r\n/* opened\nreturn \"é\";\n*/\nreturn 0;\n",
    )
    .unwrap();
    let mut syntax = Syntax {
        language: Language::C,
        grammar: Some(Grammar::load(C).unwrap()),
        ..Syntax::default()
    };
    assert_eq!(Language::from_path(b"/home/a.b/Source.H"), Language::C);
    assert_eq!(Language::from_path(b"/home/a.json/plain"), Language::Plain);
    assert_eq!(syntax.update(&doc, 0, 8), (true, false));
    assert_eq!(syntax.color(0, 0), Style::Keyword.color());
    assert_eq!(syntax.color(0, 8), Style::Number.color());
    assert_eq!(syntax.color(2, 0), Style::Comment.color());
    assert_eq!(syntax.color(4, 0), Style::Keyword.color());
    let delimiter = "int n = 42;\r\n".len();
    doc.replace(delimiter, delimiter + 2, "  ").unwrap();
    syntax.changed(delimiter);
    assert_eq!(syntax.lines.as_ref().unwrap().len(), 1);
    assert_eq!(syntax.color(2, 0), None);
    assert_eq!(syntax.update(&doc, 0, 8), (true, false));
    assert_eq!(syntax.color(2, 0), Style::Keyword.color());
    assert_eq!(syntax.color(2, 8), Style::String.color());

    let mut doc = Document::new().unwrap();
    doc.replace(
        0,
        0,
        "{\n  \"name\": \"a\\t\", /*\n  true\n  */ \"active\": true\n}\n",
    )
    .unwrap();
    syntax.select(b"/project/options.JSONC", None);
    syntax.grammar = Some(Grammar::load(JSON).unwrap());
    assert_eq!(syntax.update(&doc, 0, 8), (true, false));
    assert_eq!(syntax.color(1, 3), Style::Name.color());
    assert_eq!(syntax.color(1, 13), Style::Escape.color());
    assert_eq!(syntax.color(2, 2), Style::Comment.color());
    assert_eq!(syntax.color(3, 15), Style::Number.color());
    syntax.select(b"a.jsonc", Some(Language::Plain));
    syntax.renamed(b"a.c");
    assert_eq!(syntax.update(&doc, 0, 8), (false, false));
    assert_eq!(syntax.label(), "Plain Text");

    const LUA: &[u8] = include_bytes!("../../vendor/textmate-grammars/Lua.tmLanguage.json");
    let mut doc = Document::new().unwrap();
    let lua = "--[=[\nlocal hidden = 42\n]] still a comment\n]=]\nlocal text = [==[\n]=] still a string\n]==]\nprint(42)\n";
    doc.replace(0, 0, lua).unwrap();
    syntax.select(b"/project/script.LUA", None);
    syntax.grammar = Some(Grammar::load(LUA).unwrap());
    assert_eq!(syntax.label(), "Lua");
    assert_eq!(syntax.update(&doc, 0, 16), (true, false));
    assert_eq!(syntax.color(1, 0), Style::Comment.color());
    assert_eq!(syntax.color(2, 3), Style::Comment.color());
    assert_eq!(syntax.color(4, 0), Style::Keyword.color());
    assert_eq!(syntax.color(5, 4), Style::String.color());
    assert_eq!(syntax.color(7, 6), Style::Number.color());
    doc.replace(3, 4, "").unwrap();
    syntax.changed(3);
    assert_eq!(syntax.update(&doc, 0, 16), (true, false));
    assert_eq!(syntax.color(1, 0), Style::Comment.color());
    assert_ne!(syntax.color(2, 3), Style::Comment.color());

    assert!(Grammar::load(br#"{"scopeName":"source.broken","patterns":[{"match":"("}]}"#).is_err());
    syntax.select(b"a.c", None);
    // Isolate the line-length limit from a bundled grammar's regex budget.
    syntax.grammar = Some(
        Grammar::load(
            br#"{"scopeName":"source.test","patterns":[
        {"match":"^//","name":"comment.line"},
        {"match":"^int","name":"keyword"}
    ]}"#,
        )
        .unwrap(),
    );
    let boundary = "//".to_owned() + &"x".repeat(LINE_BYTES - 2) + "\nint x;";
    doc.replace(0, doc.len(), &boundary).unwrap();
    assert_eq!(syntax.update(&doc, 0, 8), (true, false));
    assert_eq!(syntax.color(1, 0), Style::Keyword.color());

    let long = "x".repeat(LINE_BYTES + 1);
    doc.replace(0, doc.len(), &long).unwrap();
    syntax.changed(0);
    assert_eq!(syntax.update(&doc, 0, 8), (true, false));
    assert_eq!(syntax.label(), "Plain Text (syntax unavailable)");
    doc.replace(0, 1, "y").unwrap();
    assert_eq!(doc.byte(0), Some(b'y'));
}

#[cfg(test)]
#[test]
fn script_grammars_track_multiline_state() {
    const PY: &[u8] = include_bytes!("../../config/editor/grammars/Python.tmLanguage.json");
    const JS: &[u8] = include_bytes!("../../config/editor/grammars/JavaScript.tmLanguage.json");
    for (path, rules, source, label) in [
        (
            "a.PY",
            PY,
            "def run():\n  '''hi\n42'''\n  return 42 # test\n",
            "Python",
        ),
        (
            "a.js",
            JS,
            "function run(){\n  `hi\n42`\n  return 42 // test\n}",
            "JavaScript",
        ),
        (
            "a.MJS",
            JS,
            "export function run(){\n  `hi\n42`\n  return 42 // test\n}",
            "JavaScript",
        ),
    ] {
        let mut doc = Document::new().unwrap();
        doc.replace(0, 0, source).unwrap();
        let mut syntax = Syntax::default();
        syntax.select(path.as_bytes(), None);
        syntax.grammar = Some(Grammar::load(rules).unwrap());
        assert_eq!(syntax.label(), label);
        assert_eq!(syntax.update(&doc, 0, 10), (true, false));
        assert_eq!(syntax.color(0, 0), Style::Keyword.color());
        assert_eq!(syntax.color(2, 0), Style::String.color());
        assert_eq!(syntax.color(3, 2), Style::Keyword.color());
        assert_eq!(syntax.color(3, 9), Style::Number.color());
        assert_eq!(syntax.color(3, 13), Style::Comment.color());
    }
}
