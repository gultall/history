use super::history::History;
use super::{
    Buffer, Handle, Result, completion, copy, digits, extend, language,
    prompt::{Prompt, edit_cells, write_edit},
    push, reserve,
    session::{Effect, Session},
    status, write,
};
use gultall_syscall as p;

type Bitmap = [u8; p::INPUT_KEY_BYTES];
const MODIFIERS: [usize; 8] = [42, 54, 29, 97, 56, 100, 125, 126];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Locks {
    caps: bool,
    num: bool,
}

struct Seat {
    handle: Handle,
    id: u64,
    keys: Buffer<p::SeatEntry>,
    suppressed: Buffer<Bitmap>,
    count: usize,
    sequence: u64,
    time: u64,
    loss: u64,
    locks: Locks,
    led_failed: bool,
}

impl Seat {
    fn synchronize(&mut self) -> Result<()> {
        loop {
            let mut state = p::SeatState {
                size: 80,
                version: 2,
                entries: self.keys.as_mut_ptr() as u64,
                entry_capacity: self.keys.len() as u64,
                entry_count: 0,
                inventory_generation: 0,
                stream_sequence: 0,
                aggregate_modifiers: 0,
                flags: 0,
                reserved: 0,
            };
            // SAFETY: descriptor and initialized inventory are private writable
            // ranges held through the synchronous SYNC.
            match unsafe { p::seat_sync_with_loss(self.handle.0, &mut state) } {
                Ok(loss) => {
                    if state.flags != 2
                        || state.entry_count > state.entry_capacity
                        || state.aggregate_modifiers & !255 != 0
                    {
                        return Err(-5);
                    }
                    self.count = state.entry_count as usize;
                    self.sequence = state.stream_sequence;
                    self.loss = loss;
                    self.time = 0;
                    self.locks = Locks::default();
                    for (entry, mask) in self.keys[..self.count]
                        .iter()
                        .zip(self.suppressed.iter_mut())
                    {
                        *mask = entry.keys;
                    }
                    return Ok(());
                }
                Err(-34) => {
                    let needed = state.entry_count as usize;
                    let extra = needed
                        .checked_sub(self.keys.len())
                        .filter(|&n| n != 0)
                        .ok_or(-5)?;
                    reserve(&mut self.keys, extra)?;
                    reserve(&mut self.suppressed, extra)?;
                    for _ in 0..extra {
                        self.keys.push(p::SeatEntry {
                            source: 0,
                            sequence: 0,
                            flags: 0,
                            modifiers: 0,
                            reserved: 0,
                            keys: [0; 96],
                        });
                        self.suppressed.push([0; 96]);
                    }
                }
                Err(-11) => core::hint::spin_loop(),
                Err(code) => return Err(code),
            }
        }
    }

    fn update_leds(&mut self) {
        let mask =
            (u64::from(self.locks.caps) * p::LED_CAPS) | (u64::from(self.locks.num) * p::LED_NUM);
        if p::input_set_leds(self.handle.0, mask) < 0 && !self.led_failed {
            self.led_failed = true;
            let _ = self.diagnostic(b"keyboard indicators unavailable; input remains active");
        }
    }

    fn diagnostic(&self, message: &[u8]) -> Result<()> {
        write(b"keyboard seat=")?;
        write(digits(self.id, &mut [0; 20]))?;
        write(b": ")?;
        write(message)?;
        write(b"\n")
    }

    fn valid_source(&self, events: &[p::InputEvent]) -> Option<usize> {
        let first = events.first()?;
        if self.sequence.checked_add(1)? != first.sequence || first.time_ns < self.time {
            return None;
        }
        let sources = &self.keys[..self.count];
        let index = sources
            .iter()
            .position(|entry| entry.source == first.source)?;
        let source = &sources[index];
        let pointer = source.flags & p::SEAT_SOURCE_POINTER != 0;
        if first.flags != 0 && (pointer || !(p::INPUT_LOCK_STATE..=7).contains(&first.flags)) {
            return None;
        }
        let mut keys = source.keys;
        for (i, event) in events.iter().enumerate() {
            if event.source != source.source
                || event.flags != first.flags
                || event.sequence != first.sequence
                || event.time_ns != first.time_ns
            {
                return None;
            }
            if i + 1 == events.len() {
                if (event.kind, event.code, event.value) != (0, 0, 0) {
                    return None;
                }
            } else {
                match event.kind {
                    p::EV_REL
                        if pointer && matches!(event.code, p::REL_X | p::REL_Y | p::REL_WHEEL) => {}
                    1 if event.code < 768
                        && event.value >= 0
                        && (if pointer {
                            (0x110..0x120).contains(&event.code) && event.value <= 1
                        } else {
                            source.flags & p::SEAT_SOURCE_KEYBOARD != 0 && event.value <= 2
                        }) =>
                    {
                        set(&mut keys, event.code as usize, event.value != 0)
                    }
                    _ => return None,
                }
            }
            let mut modifiers = 0;
            for (j, entry) in sources.iter().enumerate() {
                let held = if j == index { &keys } else { &entry.keys };
                for (bit, &code) in MODIFIERS.iter().enumerate() {
                    if down(held, code) {
                        modifiers |= 1 << bit;
                    }
                }
            }
            if event.modifiers != modifiers {
                return None;
            }
        }
        Some(index)
    }

    fn read(&self) -> Result<p::InputEvent> {
        let mut event = p::InputEvent {
            time_ns: 0,
            source: 0,
            sequence: 0,
            kind: 0,
            code: 0,
            value: 0,
            flags: 0,
            modifiers: 0,
        };
        let call = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: self.handle.0,
            buffer: &mut event as *mut _ as u64,
            bytes: 40,
            offset: 0,
        };
        // SAFETY: the private output event is resident and exclusively writable.
        let result = status(unsafe { p::fs_read(&call as *const _ as u64) })?;
        if result != 40 {
            return Err(-5);
        }
        Ok(event)
    }
}

fn set(keys: &mut Bitmap, code: usize, held: bool) {
    let mask = 1 << (code % 8);
    if held {
        keys[code / 8] |= mask;
    } else {
        keys[code / 8] &= !mask;
    }
}

fn down(keys: &Bitmap, code: usize) -> bool {
    keys[code / 8] & (1 << (code % 8)) != 0
}

enum Key {
    None,
    Eof,
    Escape,
    Up,
    Down,
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
    Interrupt,
    Search,
    Tab,
    Enter,
    Backspace,
    Byte(u8),
}

fn key(
    event: &p::InputEvent,
    keys: &mut Bitmap,
    suppressed: &mut Bitmap,
    pointer: bool,
    locks: &mut Locks,
) -> Key {
    let host_locks = event.flags & p::INPUT_LOCK_STATE != 0;
    if host_locks {
        locks.caps = event.flags & p::LED_CAPS as u32 != 0;
        locks.num = event.flags & p::LED_NUM as u32 != 0;
    }
    if event.kind != 1 {
        return Key::None;
    }
    let code = event.code as usize;
    let held = down(keys, code);
    set(keys, code, event.value != 0);
    if down(suppressed, code) {
        if event.value == 0 {
            set(suppressed, code, false);
        }
        return Key::None;
    }
    if pointer || event.value == 0 || (event.value == 1 && held) || (event.value == 2 && !held) {
        return Key::None;
    }
    if matches!(code, 58 | 69) {
        if event.value == 1 && !host_locks {
            if code == 58 {
                locks.caps = !locks.caps;
            } else {
                locks.num = !locks.num;
            }
        }
        return Key::None;
    }
    if event.modifiers & 12 != 0 && event.modifiers & 240 == 0 {
        return match (code, event.value) {
            (32, 1) => Key::Eof,
            (46, 1) => Key::Interrupt,
            (19, 1) => Key::Search,
            (105, _) => Key::WordLeft,
            (106, _) => Key::WordRight,
            _ => Key::None,
        };
    }
    if event.modifiers & 252 != 0 {
        return Key::None;
    }
    let shift = event.modifiers & 3 != 0;
    let letter = match code {
        16..=25 => b"qwertyuiop"[code - 16],
        30..=38 => b"asdfghjkl"[code - 30],
        44..=50 => b"zxcvbnm"[code - 44],
        _ => 0,
    };
    if letter != 0 {
        return Key::Byte(if shift != locks.caps {
            letter.to_ascii_uppercase()
        } else {
            letter
        });
    }
    let byte = match code {
        1 => return Key::Escape,
        14 => return Key::Backspace,
        15 => return Key::Tab,
        28 | 96 => return Key::Enter,
        103 => return Key::Up,
        108 => return Key::Down,
        105 => return Key::Left,
        106 => return Key::Right,
        102 => return Key::Home,
        107 => return Key::End,
        2..=13 => {
            (if shift {
                b"!@#$%^&*()_+"
            } else {
                b"1234567890-="
            })[code - 2]
        }
        26 => {
            if shift {
                b'{'
            } else {
                b'['
            }
        }
        27 => {
            if shift {
                b'}'
            } else {
                b']'
            }
        }
        39 => {
            if shift {
                b':'
            } else {
                b';'
            }
        }
        40 => {
            if shift {
                b'"'
            } else {
                b'\''
            }
        }
        41 => {
            if shift {
                b'~'
            } else {
                b'`'
            }
        }
        43 => {
            if shift {
                b'|'
            } else {
                b'\\'
            }
        }
        51 => {
            if shift {
                b'<'
            } else {
                b','
            }
        }
        52 => {
            if shift {
                b'>'
            } else {
                b'.'
            }
        }
        53 => {
            if shift {
                b'?'
            } else {
                b'/'
            }
        }
        55 => b'*',
        57 => b' ',
        74 => b'-',
        78 => b'+',
        98 => b'/',
        71..=83 if locks.num => b"789-456+1230."[code - 71],
        _ => return Key::None,
    };
    Key::Byte(byte)
}

struct Search {
    query: Buffer<u8>,
    matched: Option<usize>,
    displayed: usize,
}

struct Editor {
    line: Buffer<u8>,
    cursor: usize,
    editing: bool,
    discard: bool,
    history: History,
    search: Option<Search>,
    search_display: Buffer<u8>,
    continuation: bool,
    visible_start: usize,
}

impl Editor {
    fn new(history: History) -> Self {
        Self {
            line: Buffer::new(),
            cursor: 0,
            editing: false,
            discard: false,
            history,
            search: None,
            search_display: Buffer::new(),
            continuation: false,
            visible_start: 0,
        }
    }

    fn clear(&mut self) {
        self.line.clear();
        self.cursor = 0;
        self.editing = false;
        self.discard = false;
        self.history.draft = None;
        self.search = None;
        self.continuation = false;
        self.visible_start = 0;
    }

    fn repaint(&mut self, prompt: &mut Prompt, old: usize, fresh: bool) -> Result<()> {
        if fresh {
            prompt.show()?;
        }
        let line = &self.line[self.visible_start..];
        if self.editing
            && prompt.edit(
                if fresh { 0 } else { old },
                line,
                self.cursor - self.visible_start,
            )?
        {
            return Ok(());
        }
        if fresh {
            write_edit(line)
        } else {
            prompt.redraw(old, line)
        }
    }

    fn insert_paste(&mut self, text: &[u8], seat: &Seat, prompt: &mut Prompt) -> Result<()> {
        if text.is_empty() || self.discard {
            return Ok(());
        }
        let displayed = self.search.as_ref().map_or_else(
            || edit_cells(&self.line[self.visible_start..]),
            |search| search.displayed,
        );
        if extend(&mut self.line, text).is_err() {
            write(b"\n")?;
            seat.diagnostic(b"paste allocation failed; input preserved")?;
            if self.search.is_some() {
                prompt.show()?;
                return self.show_search(prompt);
            }
            return self.repaint(prompt, displayed, true);
        }
        self.line[self.cursor..].rotate_right(text.len());
        self.cursor += text.len();
        self.editing = true;
        self.search = None;
        self.history.draft = None;
        self.repaint(prompt, displayed, false)
    }

    fn search_key(&mut self, key: &Key, prompt: &mut Prompt) -> Result<bool> {
        let newest = self.history.len();
        if self.search.is_none() && matches!(key, Key::Search) {
            self.search = Some(Search {
                query: Buffer::new(),
                matched: newest.checked_sub(1),
                displayed: edit_cells(&self.line[self.visible_start..]),
            });
            self.editing = true;
            self.show_search(prompt)?;
            return Ok(true);
        }
        let Some(search) = &mut self.search else {
            return Ok(false);
        };
        let before = match key {
            Key::Search => search.matched.unwrap_or(newest),
            Key::Byte(byte) => {
                push(&mut search.query, *byte)?;
                newest
            }
            Key::Backspace => {
                search.query.pop();
                newest
            }
            Key::None => return Ok(true),
            _ => {
                let cancel = matches!(key, Key::Escape | Key::Interrupt | Key::Eof);
                if !cancel && let Some(index) = search.matched {
                    let line = copy(self.history.entry(index))?;
                    self.cursor = line.len();
                    self.line = line;
                    self.visible_start = 0;
                    self.history.draft = None;
                }
                let displayed = search.displayed;
                self.search = None;
                self.repaint(prompt, displayed, false)?;
                return Ok(matches!(key, Key::Enter | Key::Escape | Key::Eof));
            }
        };
        let found = self.history.search(&search.query, before);
        if found.is_some() || !matches!(key, Key::Search) {
            search.matched = found;
        }
        self.show_search(prompt)?;
        Ok(true)
    }

    fn show_search(&mut self, prompt: &mut Prompt) -> Result<()> {
        let search = self.search.as_mut().ok_or(-5)?;
        let display = &mut self.search_display;
        display.clear();
        extend(display, b"(reverse-i-search) ")?;
        extend(display, &search.query)?;
        extend(display, b": ")?;
        let cursor = display.len();
        if let Some(index) = search.matched {
            extend(display, self.history.entry(index))?;
        } else {
            extend(display, b"(no match)")?;
        }
        // Keep the query visible while it is being edited.
        if !prompt.edit(search.displayed, display, cursor)? {
            prompt.redraw(search.displayed, display)?;
        }
        search.displayed = edit_cells(display);
        Ok(())
    }

    fn key(
        &mut self,
        key: Key,
        seat: &Seat,
        session: &mut Session,
        prompt: &mut Prompt,
    ) -> Result<Effect> {
        if self.search.is_some() || (!self.discard && matches!(key, Key::Search)) {
            match self.search_key(&key, prompt) {
                Ok(true) => return Ok(Effect::Local),
                Ok(false) => (),
                Err(-12) => {
                    self.search = None;
                    write(b"\n")?;
                    seat.diagnostic(b"history search allocation failed; input preserved")?;
                    self.repaint(prompt, 0, true)?;
                    return Ok(Effect::Local);
                }
                Err(code) => return Err(code),
            }
        }
        let old = self.line.len();
        let displayed = if self.editing {
            edit_cells(&self.line[self.visible_start..])
        } else {
            old - self.visible_start
        };
        if matches!(key, Key::Enter) {
            write(b"\n")?;
            if self.discard {
                self.clear();
                prompt.set_continuation(false);
                return Ok(Effect::Local);
            }
            let input = match language::InteractiveInput::new(&self.line) {
                Ok(input) => input,
                Err(_) => {
                    seat.diagnostic(b"line allocation failed; command discarded")?;
                    self.clear();
                    prompt.set_continuation(false);
                    return Ok(Effect::Local);
                }
            };
            if input.incomplete() {
                match push(&mut self.line, b'\n') {
                    Ok(()) => {
                        self.continuation = true;
                        self.visible_start = self.line.len();
                        self.cursor = self.visible_start;
                        self.editing = false;
                        prompt.set_continuation(true);
                        return Ok(Effect::Local);
                    }
                    Err(_) => seat.diagnostic(b"line allocation failed; command discarded")?,
                }
                self.clear();
                prompt.set_continuation(false);
                return Ok(Effect::Local);
            }
            if self.history.remember(&self.line).is_err() {
                seat.diagnostic(b"history allocation failed; command omitted from session recall")?;
            }
            let effect = session.evaluate(input.source());
            self.history.persist(&self.line);
            self.clear();
            prompt.set_continuation(false);
            return effect;
        }
        if matches!(key, Key::Escape | Key::Interrupt) {
            let interrupted = matches!(key, Key::Interrupt);
            if interrupted && old == 0 && !self.continuation && !self.discard {
                return Ok(Effect::Local);
            }
            let abandoned = self.discard || self.continuation || interrupted;
            let editing = self.editing;
            self.clear();
            prompt.set_continuation(false);
            if abandoned {
                if interrupted {
                    write(b"^C")?;
                }
                write(b"\n")?;
                prompt.show()?;
            } else if !editing || !prompt.edit(displayed, &[], 0)? {
                prompt.redraw(displayed, &[])?;
            }
            return Ok(Effect::Local);
        }
        if self.discard {
            return Ok(Effect::Local);
        }
        match key {
            Key::Eof if old == 0 => {
                write(b"\n")?;
                return Ok(Effect::Exit(session.status));
            }
            Key::Left | Key::Right | Key::WordLeft | Key::WordRight | Key::Home | Key::End => {
                let next = movement(&key, &self.line, self.cursor);
                let start = if next < self.visible_start {
                    0
                } else {
                    self.visible_start
                };
                if next != self.cursor
                    && prompt.edit(displayed, &self.line[start..], next - start)?
                {
                    self.cursor = next;
                    self.visible_start = start;
                    self.editing = true;
                }
            }
            Key::Up | Key::Down => {
                match self
                    .history
                    .recall(matches!(key, Key::Up), &self.line, self.cursor)
                {
                    Ok(Some((line, cursor))) => {
                        self.cursor = cursor;
                        self.line = line;
                        self.visible_start = 0;
                        self.editing |= !self.line.is_ascii() || self.line.contains(&b'\n');
                        self.repaint(prompt, displayed, false)?;
                    }
                    Ok(None) => (),
                    Err(_) => {
                        write(b"\n")?;
                        seat.diagnostic(b"history recall allocation failed; input preserved")?;
                        self.repaint(prompt, displayed, true)?;
                    }
                }
            }
            Key::Tab => {
                let change = match completion::complete(session, &self.line, self.cursor) {
                    Ok(change) => change,
                    Err(code) => {
                        completion::failure(code)?;
                        self.repaint(prompt, displayed, true)?;
                        return Ok(Effect::Local);
                    }
                };
                let changed = change.edit.is_some();
                if let Some((line, position)) = change.edit {
                    self.line = line;
                    self.cursor = position;
                    self.visible_start = 0;
                }
                if changed || change.listed {
                    self.editing = true;
                    self.repaint(prompt, displayed, change.listed)?;
                }
            }
            Key::Backspace if self.cursor != 0 => {
                let end = self.cursor;
                self.cursor = previous_scalar(&self.line, end);
                self.line.copy_within(end.., self.cursor);
                self.line.truncate_bytes(old - (end - self.cursor));
                if self.cursor < self.visible_start {
                    self.visible_start = 0;
                    self.editing = true;
                }
                if self.editing {
                    self.repaint(prompt, displayed, false)?;
                } else {
                    write(b"\x08")?;
                }
            }
            Key::Byte(byte) => {
                if push(&mut self.line, byte).is_err() {
                    self.clear();
                    self.discard = true;
                    write(b"\n")?;
                    seat.diagnostic(b"line allocation failed; discarding through Enter")?;
                } else {
                    self.line[self.cursor..].rotate_right(1);
                    self.cursor += 1;
                    if self.editing {
                        self.repaint(prompt, displayed, false)?;
                    } else {
                        write(&[byte])?;
                    }
                }
            }
            _ => (),
        }
        Ok(Effect::Local)
    }
}

fn previous_scalar(line: &[u8], cursor: usize) -> usize {
    let last = cursor.saturating_sub(1);
    let mut at = last;
    while at > cursor.saturating_sub(4) && line[at] & 0xc0 == 0x80 {
        at -= 1;
    }
    if core::str::from_utf8(&line[at..cursor]).is_ok() {
        at
    } else {
        last
    }
}

fn next_scalar(line: &[u8], cursor: usize) -> usize {
    let tail = &line[cursor..];
    let Some(&lead) = tail.first() else {
        return cursor;
    };
    let width = match lead {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 1,
    };
    if tail
        .get(..width)
        .is_some_and(|bytes| core::str::from_utf8(bytes).is_ok())
    {
        cursor + width
    } else {
        cursor + 1
    }
}

fn movement(key: &Key, line: &[u8], cursor: usize) -> usize {
    match key {
        Key::Home => 0,
        Key::End => line.len(),
        Key::Left => previous_scalar(line, cursor),
        Key::Right => next_scalar(line, cursor),
        Key::WordLeft => {
            let preceding = line[..cursor].iter().rev();
            let distance = preceding
                .clone()
                .take_while(|b| b.is_ascii_whitespace())
                .count();
            cursor
                - distance
                - preceding
                    .skip(distance)
                    .take_while(|b| !b.is_ascii_whitespace())
                    .count()
        }
        Key::WordRight => {
            let following = line[cursor..].iter();
            let distance = following
                .clone()
                .take_while(|b| !b.is_ascii_whitespace())
                .count();
            cursor
                + distance
                + following
                    .skip(distance)
                    .take_while(|b| b.is_ascii_whitespace())
                    .count()
        }
        _ => cursor,
    }
}

struct Paste {
    source: u64,
    time: u64,
    modifiers: u32,
    text: Buffer<u8>,
    failed: bool,
    after_cr: bool,
}

impl Paste {
    fn handle(
        state: &mut Option<Self>,
        event: p::InputEvent,
        seat: &mut Seat,
        editor: &mut Editor,
        prompt: &mut Prompt,
    ) -> Result<bool> {
        if seat.sequence.checked_add(1) != Some(event.sequence)
            || event.time_ns < seat.time
            || event.flags != 0
            || event.modifiers > 255
        {
            return Ok(false);
        }
        if let Some(paste) = state.as_ref() {
            if (event.source, event.time_ns, event.modifiers)
                != (paste.source, paste.time, paste.modifiers)
            {
                return Ok(false);
            }
        } else if !seat.keys[..seat.count].iter().any(|source| {
            source.source == event.source && source.flags & p::SEAT_SOURCE_KEYBOARD != 0
        }) {
            return Ok(false);
        }
        match event.code {
            p::PASTE_BEGIN if state.is_none() && event.value == 0 => {
                *state = Some(Self {
                    source: event.source,
                    time: event.time_ns,
                    modifiers: event.modifiers,
                    text: Buffer::new(),
                    failed: false,
                    after_cr: false,
                });
            }
            p::PASTE_SCALAR => {
                let Some(paste) = state.as_mut() else {
                    return Ok(false);
                };
                let Some(scalar) = char::from_u32(event.value as u32) else {
                    return Ok(false);
                };
                let normalized = match scalar {
                    '\n' if paste.after_cr => {
                        paste.after_cr = false;
                        return Ok(true);
                    }
                    '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}' => '\n',
                    value if !value.is_control() => value,
                    _ => return Ok(false),
                };
                paste.after_cr = scalar == '\r';
                if !paste.failed
                    && extend(
                        &mut paste.text,
                        normalized.encode_utf8(&mut [0; 4]).as_bytes(),
                    )
                    .is_err()
                {
                    paste.failed = true;
                    paste.text = Buffer::new();
                }
            }
            p::PASTE_CANCEL if event.value == 0 => {
                *state = None;
                seat.sequence = event.sequence;
                seat.time = event.time_ns;
            }
            p::PASTE_END if event.value == 0 => {
                let Some(paste) = state.take() else {
                    return Ok(false);
                };
                seat.sequence = event.sequence;
                seat.time = event.time_ns;
                if paste.failed {
                    write(b"\n")?;
                    seat.diagnostic(b"paste allocation failed; input preserved")?;
                    editor.repaint(prompt, 0, true)?;
                } else {
                    editor.insert_paste(&paste.text, seat, prompt)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

pub(super) fn run(
    input: Handle,
    session: &mut Session,
    prompt: &mut Prompt,
    announce: bool,
) -> Result<u32> {
    let mut info = p::SeatInfo {
        size: 64,
        version: 1,
        seat: 0,
        record_bytes: 0,
        capacity: 0,
        inventory_generation: 0,
        stream_sequence: 0,
        flags: 0,
    };
    // SAFETY: private writable info descriptor and live console input handle.
    status(unsafe { p::seat_get_info(input.0, &mut info) })?;
    if info.record_bytes != 40 || info.capacity == 0 {
        return Err(-5);
    }
    let mut seat = Seat {
        handle: input,
        id: info.seat,
        keys: Buffer::new(),
        suppressed: Buffer::new(),
        count: 0,
        sequence: 0,
        time: 0,
        loss: 0,
        locks: Locks::default(),
        led_failed: false,
    };
    let mut report = Buffer::new();
    report.reserve(info.capacity as usize)?;
    let mut editor = Editor::new(History::load(session.home()));
    seat.synchronize()?;
    seat.update_leds();
    let message = b"Keyboard input ready";
    // SAFETY: static message bytes live through the synchronous startup report.
    let _ = unsafe { p::startup_report(0, message.as_ptr() as u64, message.len() as u64) };
    if announce {
        seat.diagnostic(b"ready (US ASCII; observed state only)")?;
    }
    prompt.show()?;

    let mut paste = None;
    loop {
        let recovered = match seat.read() {
            Ok(event) if event.kind == p::EV_PASTE && report.is_empty() => {
                if Paste::handle(&mut paste, event, &mut seat, &mut editor, prompt)? {
                    continue;
                }
                false
            }
            Ok(event) if paste.is_none() && report.len() < info.capacity as usize => {
                let boundary = event.kind == 0 && event.code == 0;
                report.push(event);
                if !boundary {
                    continue;
                }
                if let Some(index) = seat.valid_source(&report) {
                    match process_report(&mut seat, &report, index, &mut editor, session, prompt)? {
                        Report::Done => {
                            report.clear();
                            continue;
                        }
                        Report::Exit(code) => return Ok(code),
                        Report::Lost => true,
                    }
                } else {
                    false
                }
            }
            Ok(_) | Err(-75) => false,
            Err(-11) => continue,
            Err(-19) => {
                seat.diagnostic(b"device disappeared; partial line discarded")?;
                return Ok(0);
            }
            Err(code) => return Err(code),
        };
        write(b"\n")?;
        let interrupted_paste = paste.take().is_some();
        if interrupted_paste {
            seat.diagnostic(b"input loss; incomplete paste discarded")?;
        } else {
            seat.diagnostic(b"input loss; partial report and line discarded")?;
            editor.clear();
            prompt.set_continuation(false);
        }
        report.clear();
        if !recovered {
            seat.synchronize()?;
        }
        seat.update_leds();
        seat.diagnostic(b"resynchronized seat; Caps Lock and Num Lock reset off")?;
        if interrupted_paste {
            editor.repaint(prompt, 0, true)?;
        } else {
            prompt.show()?;
        }
    }
}

enum Report {
    Done,
    Lost,
    Exit(u32),
}

fn process_report(
    seat: &mut Seat,
    events: &[p::InputEvent],
    index: usize,
    editor: &mut Editor,
    session: &mut Session,
    prompt: &mut Prompt,
) -> Result<Report> {
    let source = &seat.keys[index];
    let pointer = source.flags & p::SEAT_SOURCE_POINTER != 0;
    let mut held = source.keys;
    let mut suppressed = seat.suppressed[index];
    let mut resynchronized = false;
    let Some((boundary, transitions)) = events.split_last() else {
        return Err(-5);
    };
    for event in transitions {
        let previous_locks = seat.locks;
        let key = key(event, &mut held, &mut suppressed, pointer, &mut seat.locks);
        if seat.locks != previous_locks && event.flags & p::INPUT_LOCK_STATE == 0 {
            seat.update_leds();
        }
        let enter = matches!(key, Key::Enter) && editor.search.is_none();
        match editor.key(key, seat, session, prompt)? {
            Effect::Exit(code) => return Ok(Report::Exit(code)),
            Effect::Isolate => {
                seat.synchronize()?;
                seat.update_leds();
                prompt.show()?;
                return Ok(Report::Done);
            }
            Effect::Preserve => {
                // Save the already-read suffix state in the local bitmaps. The
                // new inventory is authoritative once that suffix is consumed.
                let loss = seat.loss;
                let locks = seat.locks;
                seat.synchronize()?;
                if seat.loss != loss {
                    return Ok(Report::Lost);
                }
                seat.locks = locks;
                seat.update_leds();
                resynchronized = true;
            }
            Effect::Local => (),
        }
        if enter {
            prompt.show()?;
        }
    }
    if !resynchronized {
        seat.keys[index].keys = held;
        seat.suppressed[index] = suppressed;
        seat.sequence = boundary.sequence;
        seat.time = boundary.time_ns;
    }
    Ok(Report::Done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_growth_failure_leaves_previous_entries_and_draft_available() {
        let mut history = History::new();
        let line = [b'a'; 4096];
        assert_eq!(
            super::super::growth_budget(1, || history.remember(&line)),
            Err(-12)
        );
        assert!(history.recall(true, b"draft", 2).unwrap().is_none());
        history.remember(&line).unwrap();
        assert_eq!(
            super::super::growth_budget(1, || history.recall(true, b"draft", 2)).err(),
            Some(-12)
        );
        assert!(history.recall(false, b"draft", 2).unwrap().is_none());
        let (recalled, cursor) = history.recall(true, b"draft", 2).unwrap().unwrap();
        assert_eq!(&recalled[..], &line);
        assert_eq!(cursor, line.len());
        let (draft, cursor) = history.recall(false, b"unused", 0).unwrap().unwrap();
        assert_eq!(&draft[..], b"draft");
        assert_eq!(cursor, 2);
    }

    #[test]
    fn history_search_and_word_movement() {
        let mut history = History::new();
        for line in [b"echo alpha".as_slice(), b"date", b"echo beta"] {
            history.remember(line).unwrap();
        }
        assert_eq!(history.search(b"echo", 3), Some(2));
        assert_eq!(history.search(b"echo", 2), Some(0));
        assert_eq!(history.search(b"alpha", 3), Some(0));
        assert_eq!(history.search(b"Alpha", 3), None);
        let line = b"echo  two\nwords";
        assert_eq!(movement(&Key::WordLeft, line, 10), 6);
        assert_eq!(movement(&Key::WordRight, line, 0), 6);
        assert_eq!(movement(&Key::WordRight, line, 6), 10);
        assert_eq!(movement(&Key::Home, line, 6), 0);
        assert_eq!(movement(&Key::End, line, 6), line.len());
    }
}
