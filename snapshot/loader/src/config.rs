use crate::{
    efi::{self, Boot, Key, Result, Table},
    menu_screen::{Screen, StatusLine},
    print, serial_text,
};
use core::ops::Range;
use gultall_core::jsonc::{Lexer, Token};

#[derive(Clone, Default)]
pub struct Entry {
    pub title: Range<usize>,
    pub kernel: Range<usize>,
    pub options: Range<usize>,
    pub width: u32,
    pub height: u32,
}

pub struct Menu<'a> {
    pub entries: &'a [Entry],
    pub bytes: &'a [u8],
    default: usize,
    timeout: u64,
}

impl<'a> Menu<'a> {
    pub fn parse(bytes: &'a mut [u8], entries: &'a mut [Entry]) -> Result<Self> {
        let mut lexer = Lexer::new(bytes);
        punct(&mut lexer, b'{')?;
        let mut version = None;
        let mut default = None;
        let mut timeout = None;
        let mut count = None;
        loop {
            let key = string(&mut lexer)?;
            punct(&mut lexer, b':')?;
            match &lexer.bytes[key] {
                b"version" if version.is_none() => version = Some(number(&mut lexer)?),
                b"default" if default.is_none() => default = Some(number(&mut lexer)? as usize),
                b"timeout" if timeout.is_none() => timeout = Some(number(&mut lexer)?),
                b"entries" if count.is_none() => {
                    punct(&mut lexer, b'[')?;
                    let mut used = 0;
                    loop {
                        let entry = entries.get_mut(used).ok_or(efi::INVALID)?;
                        *entry = parse_entry(&mut lexer)?;
                        used += 1;
                        if end_or_comma(&mut lexer, b']')? {
                            break;
                        }
                    }
                    count = Some(used);
                }
                _ => return Err(efi::INVALID),
            }
            if end_or_comma(&mut lexer, b'}')? {
                break;
            }
        }
        let count = count.ok_or(efi::INVALID)?;
        let default = default.unwrap_or(0);
        if version != Some(1) || default >= count || next(&mut lexer)? != Token::End {
            return Err(efi::INVALID);
        }
        Ok(Self {
            entries: &entries[..count],
            bytes: lexer.bytes,
            default,
            timeout: timeout.unwrap_or(0),
        })
    }

    fn title(&self, index: usize) -> &[u8] {
        &self.bytes[self.entries[index].title.clone()]
    }

    pub fn label(&self, index: usize) -> &[u8] {
        match self.title(index) {
            b"Gultall" => b"Start Gultall",
            b"Gultall boot details" => b"Boot details",
            b"Gultall without ACPI SCI" => b"Start without ACPI SCI",
            b"Gultall without panel control" => b"Start without panel control",
            title => title,
        }
    }

    fn draw(&self, screen: Option<&Screen>, table: &Table, selected: usize, status: &[u8]) {
        if let Some(screen) = screen {
            screen.draw(self, selected, status);
        } else if !table.output.is_null() {
            // SAFETY: UEFI supplies this text output protocol during boot services.
            unsafe { ((*table.output).clear)(table.output) };
            print(table, b"G U L T A L L\r\n\r\n");
            for index in 0..self.entries.len() {
                print(table, if index == selected { b"=> " } else { b"   " });
                print(table, self.label(index));
                print(table, b"\r\n");
            }
            print(table, b"\r\n");
            print(table, status);
            print(table, b"\r\nUp / Down  Select    Enter  Boot\r\n");
        }
    }

    pub fn select(&self, firmware: &Boot, table: &Table) -> Result<&Entry> {
        if self.timeout == 0 || table.input.is_null() {
            return Ok(&self.entries[self.default]);
        }
        // SAFETY: UEFI supplied a live input protocol pointer.
        let input = unsafe { &*table.input };
        let screen = Screen::open(firmware);
        if screen.is_none() && table.output.is_null() {
            return Ok(&self.entries[self.default]);
        }
        let mut selected = self.default;
        let mut remaining = self.timeout;
        let mut paused = false;
        self.draw(
            screen.as_ref(),
            table,
            selected,
            StatusLine::countdown(remaining).bytes(),
        );
        let timer = firmware.second_timer()?;
        serial_text(b"Use Up and Down to select an entry. Enter boots it.\r\n");
        let events = [input.ready, timer];
        let result = loop {
            match firmware.wait(&events[..if paused { 1 } else { 2 }]) {
                Ok(0) => {
                    let mut key = Key::default();
                    if (input.read)(table.input, &mut key) != 0 {
                        continue;
                    }
                    let next = match (key.scan, key.unicode) {
                        (_, 13) => break Ok(()),
                        (1, _) => selected.checked_sub(1).unwrap_or(self.entries.len() - 1),
                        (2, _) => (selected + 1) % self.entries.len(),
                        _ => selected,
                    };
                    self.draw(screen.as_ref(), table, next, b"Automatic boot paused");
                    if !paused {
                        paused = true;
                        serial_text(b"Automatic boot paused\r\n");
                    }
                    if next != selected {
                        selected = next;
                        serial_text(b"Selected: ");
                        serial_text(self.title(selected));
                        serial_text(b"\r\n");
                    }
                }
                Ok(1) => {
                    remaining -= 1;
                    if remaining == 0 {
                        break Ok(());
                    }
                    self.draw(
                        screen.as_ref(),
                        table,
                        selected,
                        StatusLine::countdown(remaining).bytes(),
                    );
                }
                Ok(_) => break Err(efi::INVALID),
                Err(error) => break Err(error),
            }
        };
        firmware.close_event(timer)?;
        result?;
        self.draw(screen.as_ref(), table, selected, b"Booting...");
        Ok(&self.entries[selected])
    }
}

fn parse_entry(lexer: &mut Lexer<'_>) -> Result<Entry> {
    punct(lexer, b'{')?;
    let mut title = None;
    let mut kernel = None;
    let mut options = None;
    let mut width = None;
    let mut height = None;
    loop {
        let key = string(lexer)?;
        punct(lexer, b':')?;
        match &lexer.bytes[key] {
            b"title" if title.is_none() => title = Some(string(lexer)?),
            b"kernel" if kernel.is_none() => kernel = Some(string(lexer)?),
            b"options" if options.is_none() => options = Some(string(lexer)?),
            b"width" if width.is_none() => {
                width = Some(u32::try_from(number(lexer)?).map_err(|_| efi::INVALID)?)
            }
            b"height" if height.is_none() => {
                height = Some(u32::try_from(number(lexer)?).map_err(|_| efi::INVALID)?)
            }
            _ => return Err(efi::INVALID),
        }
        if end_or_comma(lexer, b'}')? {
            break;
        }
    }
    let title = title
        .filter(|range| !range.is_empty())
        .ok_or(efi::INVALID)?;
    let kernel = kernel
        .filter(|range| !range.is_empty())
        .ok_or(efi::INVALID)?;
    Ok(Entry {
        title,
        kernel,
        options: options.unwrap_or(0..0),
        width: width.unwrap_or(1920),
        height: height.unwrap_or(1080),
    })
}

fn next(lexer: &mut Lexer<'_>) -> Result<Token> {
    lexer.advance().map_err(|_| efi::INVALID)?;
    Ok(core::mem::replace(&mut lexer.token, Token::End))
}

fn punct(lexer: &mut Lexer<'_>, byte: u8) -> Result<()> {
    if next(lexer)? == Token::Punctuation(byte) {
        Ok(())
    } else {
        Err(efi::INVALID)
    }
}

fn end_or_comma(lexer: &mut Lexer<'_>, end: u8) -> Result<bool> {
    match next(lexer)? {
        Token::Punctuation(byte) if byte == end => Ok(true),
        Token::Punctuation(b',') => Ok(false),
        _ => Err(efi::INVALID),
    }
}

fn string(lexer: &mut Lexer<'_>) -> Result<Range<usize>> {
    if let Token::String(range) = next(lexer)?
        && lexer.bytes[range.clone()]
            .iter()
            .all(|&byte| (32..127).contains(&byte))
    {
        return Ok(range);
    }
    Err(efi::INVALID)
}

fn number(lexer: &mut Lexer<'_>) -> Result<u64> {
    let Token::Number(range) = next(lexer)? else {
        return Err(efi::INVALID);
    };
    core::str::from_utf8(&lexer.bytes[range])
        .ok()
        .and_then(|text| text.parse().ok())
        .ok_or(efi::INVALID)
}
