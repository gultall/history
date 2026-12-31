//! Shared machine timezone selection, TZif conversion, discovery and persistence.
//! A Zone owns an immutable file snapshot. Its methods do no I/O.
mod civil;
mod posix;
mod tzif;

use crate::{Buffer, Settings, native_fs as fs};
use core::fmt;
use gultall_syscall as p;
use tzif::{Type, Tzif};

pub const DEFAULT_DATABASE: &str = "/usr/share/zoneinfo";
pub const DEFAULT_ZONE: &str = "America/Denver";
pub const ID_BYTES: usize = 128;
const CONFIG: &[u8] = b"/data/etc/timezone.jsonc";
const FALLBACK: &[u8] = b"/usr/share/zoneinfo/America/Denver";
const FILE_BYTES: u64 = 1024 * 1024;
const UTC_START: i64 = 1_167_634_800;
const UTC_END: i64 = 4_102_444_800;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Id {
    text: [u8; 128],
    len: u8,
}

impl Id {
    pub fn parse(value: &[u8]) -> Result<Self, i64> {
        if value.len() > ID_BYTES || !components(value) {
            return Err(-22);
        }
        let mut id = Self {
            text: [0; ID_BYTES],
            len: value.len() as u8,
        };
        id.text[..value.len()].copy_from_slice(value);
        Ok(id)
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.text[..usize::from(self.len)]).unwrap()
    }
}

fn components(path: &[u8]) -> bool {
    path.split(|&b| b == b'/').all(|part| {
        !matches!(part, b"" | b"." | b"..")
            && part
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'.'))
    })
}

fn read_limit(path: &[u8]) -> Result<Buffer<u8>, i64> {
    let h = fs::open(path, p::FS_REGULAR, p::FS_READ | p::FS_METADATA, None)?;
    fs::read_regular_bytes_limited(&h, FILE_BYTES)
}

fn combined(base: &[u8], name: &[u8]) -> Result<Buffer<u8>, i64> {
    let mut path = Buffer::new();
    path.reserve(base.len() + 1 + name.len())?;
    for byte in base
        .iter()
        .copied()
        .chain(*b"/")
        .chain(name.iter().copied())
    {
        path.push(byte);
    }
    Ok(path)
}

pub struct Config {
    db: Buffer<u8>,
    pub id: Id,
}

impl Config {
    fn parse(bytes: &[u8]) -> Result<Self, i64> {
        let doc = Settings::from_jsonc(bytes)?;
        let db = doc
            .string("database")?
            .unwrap_or(DEFAULT_DATABASE.as_bytes());
        let path = db.strip_prefix(b"/").ok_or(-22)?;
        if db.len() > 1024 || !components(path) {
            return Err(-22);
        }
        let mut database = Buffer::new();
        database.reserve(db.len())?;
        for &byte in db {
            database.push(byte);
        }
        Ok(Self {
            db: database,
            id: Id::parse(doc.string("zone")?.unwrap_or(DEFAULT_ZONE.as_bytes()))?,
        })
    }

    pub fn load() -> Result<Self, i64> {
        match read_limit(CONFIG) {
            Ok(bytes) => Self::parse(&bytes),
            Err(-2) => Self::parse(b"{}"),
            Err(error) => Err(error),
        }
    }

    pub fn zone(&self, id: Id) -> Result<Zone, i64> {
        let path = self.zone_path(id)?;
        Zone::read(&path, id)
    }

    fn zone_path(&self, id: Id) -> Result<Buffer<u8>, i64> {
        combined(&self.db, id.as_str().as_bytes())
    }

    /// Discover conventional TZif files, including aliases. Directory links
    /// are skipped to avoid cycles. The directory is administrator-managed.
    pub fn catalog(&self) -> Result<Catalog, i64> {
        let mut catalog = Buffer::new();
        self.scan(&[], &mut catalog)?;
        catalog.sort_unstable();
        Ok(Catalog(catalog))
    }

    fn scan(&self, prefix: &[u8], list: &mut Buffer<Id>) -> Result<(), i64> {
        let directory;
        let path = if prefix.is_empty() {
            &self.db[..]
        } else {
            directory = combined(&self.db, prefix)?;
            &directory
        };
        let handle = fs::open(
            path,
            p::FS_DIRECTORY | p::FS_NOFOLLOW,
            p::FS_ENUMERATE,
            None,
        )?;
        let mut name = [0; 256];
        let mut cookie = 0;
        while let Some(entry) = fs::enumerate(&handle, cookie, &mut name)? {
            cookie = entry.next_cookie;
            let name = &name[..entry.name_bytes as usize];
            if matches!(name, b"posix" | b"right") || !components(name) {
                continue;
            }
            let qualified;
            let name = if prefix.is_empty() {
                name
            } else {
                qualified = combined(prefix, name)?;
                &qualified
            };
            let Ok(id) = Id::parse(name) else { continue };
            if entry.kind == p::FS_DIRECTORY_KIND {
                self.scan(name, list)?;
            } else if matches!(entry.kind, p::FS_FILE_KIND | p::FS_SYMLINK_KIND) {
                let path = combined(&self.db, name)?;
                if let Ok(file) = fs::open(&path, p::FS_REGULAR, p::FS_READ, None) {
                    let mut magic = [0; 4];
                    if fs::read(&file, 0, &mut magic) == Ok(4) && &magic == b"TZif" {
                        list.reserve_additional(1)?;
                        list.push(id);
                    }
                }
            }
        }
        Ok(())
    }
}

pub struct Catalog(Buffer<Id>);

impl Catalog {
    pub fn ids(&self) -> &[Id] {
        &self.0
    }
}

/// Publish a validated zone ID. Call only with machine-settings write
/// authority. A concurrent atomic replacement of an existing config is
/// detected, and comments, the database field and its ACL are retained.
pub fn save(id: Id) -> Result<(), i64> {
    let file = match fs::open(
        CONFIG,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_READ | p::FS_METADATA,
        None,
    ) {
        Ok(file) => Some(file),
        Err(-2) => None,
        Err(error) => return Err(error),
    };
    let bytes;
    let input: &[u8] = if let Some(file) = &file {
        bytes = fs::read_regular_bytes_limited(file, FILE_BYTES)?;
        &bytes
    } else {
        b"{}"
    };
    Config::parse(input)?.zone(id)?;
    let name = id.as_str().as_bytes();
    let mut quoted = [0; ID_BYTES + 2];
    quoted[0] = b'"';
    quoted[1..1 + name.len()].copy_from_slice(name);
    quoted[name.len() + 1] = b'"';
    let output = crate::edit_document(input, "zone", &quoted[..name.len() + 2])?;
    let dir = b"/data/etc";
    let filename = b"timezone.jsonc";
    if let Some(file) = &file {
        let stat = fs::stat(file)?;
        crate::replace_document_preserving_acl(dir, filename, &output, (stat.instance, stat.inode))
    } else {
        crate::create_document_exclusive(dir, filename, &output)
    }
}

pub struct Zone {
    bytes: Buffer<u8>,
    pub id: Id,
    pub fallback: bool,
}

impl Zone {
    fn read(path: &[u8], id: Id) -> Result<Self, i64> {
        let bytes = read_limit(path)?;
        Tzif::parse(&bytes).ok_or(-74)?;
        Ok(Self {
            bytes,
            id,
            fallback: false,
        })
    }

    pub fn load() -> Result<Self, i64> {
        Config::load()
            .and_then(|config| config.zone(config.id))
            .or_else(|_| Self::fallback())
    }

    fn fallback() -> Result<Self, i64> {
        let id = Id::parse(DEFAULT_ZONE.as_bytes())?;
        let mut zone = Self::read(FALLBACK, id)?;
        zone.fallback = true;
        Ok(zone)
    }

    /// A caller supplies the instant so multiple previews can share a sample.
    pub fn at(&self, utc: i64) -> Option<Local> {
        local(&Tzif::parse(&self.bytes)?, utc)
    }

    /// UTC candidates in time order. Empty means a gap or outside the
    /// supported range. More than two occurrences is unsupported by the editor.
    pub fn choices(&self, fields: [u32; 6]) -> Result<[Option<i64>; 2], i64> {
        choices(&Tzif::parse(&self.bytes).ok_or(-74)?, fields)
    }
}

/// Errors caused by a file's own content, type, or absence rather than a
/// transient I/O or resource failure. When the underlying file revision has
/// not changed, retrying a stable failure would repeat the same result.
fn is_stable_file_error(error: i64) -> bool {
    matches!(error, -2 | -20 | -21 | -22 | -27 | -74)
}

trait LiveSource {
    fn config_changed(&mut self) -> Result<bool, i64>;
    fn retry_config(&mut self);
    fn load_config(&mut self) -> Result<(Id, Buffer<u8>), i64>;
    fn rules_changed(&mut self, path: &[u8], fallback: &[u8]) -> Result<bool, i64>;
    fn retry_rules(&mut self);
    fn read_zone(&mut self, path: &[u8], id: Id) -> Result<Zone, i64>;
    fn read_fallback(&mut self) -> Result<Zone, i64>;
}

struct SystemSource<'a> {
    config: &'a mut crate::FileChanges<1>,
    rules: &'a mut crate::FileChanges<2>,
}

impl LiveSource for SystemSource<'_> {
    fn config_changed(&mut self) -> Result<bool, i64> {
        self.config.changed([CONFIG])
    }

    fn retry_config(&mut self) {
        self.config.retry();
    }

    fn load_config(&mut self) -> Result<(Id, Buffer<u8>), i64> {
        let config = Config::load()?;
        Ok((config.id, config.zone_path(config.id)?))
    }

    fn rules_changed(&mut self, path: &[u8], fallback: &[u8]) -> Result<bool, i64> {
        self.rules.changed([path, fallback])
    }

    fn retry_rules(&mut self) {
        self.rules.retry();
    }

    fn read_zone(&mut self, path: &[u8], id: Id) -> Result<Zone, i64> {
        Zone::read(path, id)
    }

    fn read_fallback(&mut self) -> Result<Zone, i64> {
        Zone::fallback()
    }
}

fn refresh_state(
    selected: &mut Option<(Id, Buffer<u8>)>,
    zone: &mut Option<Zone>,
    source: &mut impl LiveSource,
) {
    match source.config_changed() {
        Ok(true) => match source.load_config() {
            Ok(selection) => {
                *selected = Some(selection);
                source.retry_rules();
            }
            Err(error) if is_stable_file_error(error) => {
                *selected = None;
                source.retry_rules();
            }
            Err(_) => {
                source.retry_config();
                return;
            }
        },
        Ok(false) => {}
        Err(_) => return,
    }
    let path = selected.as_ref().map_or(&[][..], |(_, path)| &path[..]);
    // If both paths refer to the shipped file, one sample suffices.
    let fallback = if path == FALLBACK { &[][..] } else { FALLBACK };
    if let Ok(true) = source.rules_changed(path, fallback) {
        let loaded = if let Some((id, path)) = selected.as_ref() {
            match source.read_zone(path, *id) {
                Ok(loaded) => Ok(loaded),
                Err(error) if is_stable_file_error(error) => source.read_fallback(),
                Err(error) => Err(error),
            }
        } else {
            source.read_fallback()
        };
        match loaded {
            Ok(loaded) => *zone = Some(loaded),
            Err(error) if is_stable_file_error(error) => *zone = None,
            Err(_) => source.retry_rules(),
        }
    }
}

/// Retain the current timezone data across clock ticks. Check both the
/// selected rules and the fallback because either path can be customized.
#[derive(Default)]
pub struct LiveZone {
    config: crate::FileChanges<1>,
    rules: crate::FileChanges<2>,
    selected: Option<(Id, Buffer<u8>)>,
    zone: Option<Zone>,
}

impl LiveZone {
    pub fn at(&mut self, utc: i64) -> Option<Local> {
        self.refresh();
        self.zone.as_ref()?.at(utc)
    }

    fn refresh(&mut self) {
        let mut source = SystemSource {
            config: &mut self.config,
            rules: &mut self.rules,
        };
        refresh_state(&mut self.selected, &mut self.zone, &mut source);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub fields: [u32; 6],
    pub weekday: u32,
    pub offset: i32,
    pub daylight: bool,
    abbreviation: [u8; 32],
    abbreviation_bytes: u8,
}

impl Local {
    pub fn abbreviation(&self) -> &str {
        core::str::from_utf8(&self.abbreviation[..usize::from(self.abbreviation_bytes)]).unwrap()
    }

    pub fn offset_label(&self) -> Offset {
        Offset(self.offset)
    }
}

/// Format a local timestamp line into initialized storage and copy the counted
/// bytes into caller-supplied writable storage.
///
/// # Safety
/// When non-null, `output` must be valid for writes of `capacity` bytes,
/// `fallback` must be valid for writes of `bool`, and the two regions must not
/// overlap. Neither destination needs to be initialized.
#[cfg(any(settings_c, test))]
pub(crate) unsafe fn format_to_raw(
    local: &Local,
    id: &str,
    is_fallback: bool,
    output: *mut u8,
    capacity: usize,
    fallback: *mut bool,
) -> i64 {
    use core::fmt::Write;

    struct Scratch<'a> {
        bytes: &'a mut [u8],
        len: usize,
    }

    impl Write for Scratch<'_> {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            let end = self.len.checked_add(text.len()).ok_or(core::fmt::Error)?;
            self.bytes
                .get_mut(self.len..end)
                .ok_or(core::fmt::Error)?
                .copy_from_slice(text.as_bytes());
            self.len = end;
            Ok(())
        }
    }

    if output.is_null() || fallback.is_null() {
        return -22;
    }
    let [y, m, d, h, min, s] = local.fields;
    let mut formatted = [0u8; 224];
    let mut out = Scratch {
        bytes: &mut formatted,
        len: 0,
    };
    if writeln!(
        out,
        "{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02} {} ({id} {})",
        local.abbreviation(),
        local.offset_label()
    )
    .is_err()
    {
        return -75;
    }
    let len = out.len;
    if len > capacity {
        return -75;
    }
    // SAFETY: the caller supplies non-null writable storage of at least
    // `capacity >= len` bytes, disjoint from the local `formatted` buffer.
    unsafe { core::ptr::copy_nonoverlapping(formatted.as_ptr(), output, len) };
    // SAFETY: the caller supplies a separate non-null writable `bool`.
    unsafe { fallback.write(is_fallback) };
    len as i64
}

pub struct Offset(i32);

impl fmt::Display for Offset {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { '-' } else { '+' };
        let seconds = self.0.unsigned_abs();
        write!(
            out,
            "UTC{sign}{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60
        )?;
        if !seconds.is_multiple_of(60) {
            write!(out, ":{:02}", seconds % 60)?;
        }
        Ok(())
    }
}

fn local(tzif: &Tzif<'_>, utc: i64) -> Option<Local> {
    if !(UTC_START..UTC_END).contains(&utc) {
        return None;
    }
    let Type {
        offset,
        daylight,
        abbr,
    } = tzif.at(utc)?;
    let epoch = utc + i64::from(offset);
    let mut value = Local {
        fields: civil::fields(epoch)?,
        weekday: civil::weekday(epoch),
        offset,
        daylight,
        ..Local::default()
    };
    value
        .abbreviation
        .get_mut(..abbr.len())?
        .copy_from_slice(abbr.as_bytes());
    value.abbreviation_bytes = abbr.len() as u8;
    Some(value)
}

fn choices(zone: &Tzif<'_>, fields: [u32; 6]) -> Result<[Option<i64>; 2], i64> {
    let epoch = civil::epoch(fields).ok_or(-22)?;
    let mut result = [None, None];
    for value in zone.types().flatten().chain(
        zone.footer
            .into_iter()
            .flat_map(|footer| [Some(footer.standard), footer.daylight])
            .flatten(),
    ) {
        let utc = epoch - i64::from(value.offset);
        if result.contains(&Some(utc))
            || !local(zone, utc).is_some_and(|parts| parts.fields == fields)
        {
            continue;
        }
        let slot = result.iter_mut().find(|slot| slot.is_none()).ok_or(-75)?;
        *slot = Some(utc);
    }
    if result[1].is_some() && result[1] < result[0] {
        result.swap(0, 1);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_zones_and_future_rules() {
        let Ok(root) = std::env::var("GULTALL_TEST_ZONEINFO") else {
            return;
        };
        let bytes = |id| std::fs::read(std::path::Path::new(&root).join(id)).unwrap();
        let denver = bytes("America/Denver");
        let phoenix = bytes("America/Phoenix");
        let lord_howe = bytes("Australia/Lord_Howe");
        let denver = Tzif::parse(&denver).unwrap();
        let phoenix = Tzif::parse(&phoenix).unwrap();
        let lord_howe = Tzif::parse(&lord_howe).unwrap();
        for year in [2026, 2099] {
            let winter = civil::epoch([year, 1, 15, 12, 0, 0]).unwrap();
            let summer = civil::epoch([year, 7, 15, 12, 0, 0]).unwrap();
            assert_eq!(local(&denver, winter).unwrap().offset, -25200);
            assert_eq!(local(&denver, summer).unwrap().offset, -21600);
            assert_eq!(local(&phoenix, winter).unwrap().offset, -25200);
            assert_eq!(local(&phoenix, summer).unwrap().offset, -25200);
            assert_eq!(local(&lord_howe, winter).unwrap().offset, 39600);
            assert_eq!(local(&lord_howe, summer).unwrap().offset, 37800);
        }
        for (utc, hour, daylight) in [
            (1_772_960_399, 1, false),
            (1_772_960_400, 3, true),
            (1_793_519_999, 1, true),
            (1_793_520_000, 1, false),
        ] {
            let local = local(&denver, utc).unwrap();
            assert_eq!(local.fields[3], hour);
            assert_eq!(local.daylight, daylight);
        }
        assert!(local(&denver, UTC_START - 1).is_none());
        assert!(local(&denver, UTC_END).is_none());
        assert_eq!(choices(&denver, [2026, 3, 8, 2, 30, 0]), Ok([None, None]));
        assert_eq!(
            choices(&denver, [2026, 11, 1, 1, 30, 0]),
            Ok([Some(1793518200), Some(1793521800)])
        );
        assert_eq!(choices(&phoenix, [2026, 3, 8, 2, 30, 0]).unwrap()[1], None);
        for entry in std::fs::read_dir(&root).unwrap().filter_map(Result::ok) {
            check_tree(&entry.path());
        }
    }

    fn check_tree(path: &std::path::Path) {
        if path.is_dir() {
            for entry in std::fs::read_dir(path).unwrap() {
                check_tree(&entry.unwrap().path());
            }
        } else if let Ok(bytes) = std::fs::read(path)
            && bytes.starts_with(b"TZif")
        {
            let file = Tzif::parse(&bytes).unwrap_or_else(|| panic!("{}", path.display()));
            assert!(local(&file, 4_100_000_000).is_some(), "{}", path.display());
            assert!((0..bytes.len()).all(|n| Tzif::parse(&bytes[..n]).is_none()));
        }
    }

    #[test]
    fn validates_configuration_and_ids() {
        assert!(Id::parse(b"America/Denver").is_ok());
        for id in [
            b"".as_slice(),
            b"/UTC",
            b"a/../b",
            b"a//b",
            b"a/./b",
            b"bad\0",
        ] {
            assert!(Id::parse(id).is_err());
        }
        for document in [
            br#"{"database":"/data/etc/../share"}"#.as_slice(),
            br#"{"database":"relative"}"#,
            br#"{"zone":true}"#,
            br#"{"zone":"../UTC"}"#,
        ] {
            assert!(Config::parse(document).is_err());
        }
        assert_eq!(Config::parse(b"{}").unwrap().id.as_str(), DEFAULT_ZONE);
    }

    #[test]
    fn formats_counted_output_into_uninitialized_storage() {
        use core::mem::MaybeUninit;

        let mut local = Local {
            fields: [2026, 7, 15, 6, 0, 5],
            weekday: 3,
            offset: -21_600,
            daylight: true,
            ..Local::default()
        };
        local.abbreviation[..3].copy_from_slice(b"MDT");
        local.abbreviation_bytes = 3;

        let expected = b"2026-07-15 06:00:05 MDT (America/Denver UTC-06:00)\n";

        // Uninitialized output and fallback buffers with exact capacity.
        let mut exact = MaybeUninit::<[u8; 51]>::uninit();
        let mut fallback = MaybeUninit::<bool>::uninit();
        // SAFETY: both destinations are disjoint and valid for writes.
        let written = unsafe {
            format_to_raw(
                &local,
                "America/Denver",
                true,
                exact.as_mut_ptr().cast::<u8>(),
                expected.len(),
                fallback.as_mut_ptr(),
            )
        };
        assert_eq!(written, expected.len() as i64);
        // SAFETY: `format_to_raw` initialized all `expected.len()` bytes and `fallback`.
        unsafe {
            assert_eq!(&exact.assume_init()[..], expected);
            assert!(fallback.assume_init());
        }

        // Larger buffer keeps trailing sentinel bytes untouched (counted, no NUL).
        let mut larger = [0xA5u8; 64];
        let mut fallback_flag = true;
        // SAFETY: both destinations are disjoint and valid for writes.
        let written = unsafe {
            format_to_raw(
                &local,
                "America/Denver",
                false,
                larger.as_mut_ptr(),
                larger.len(),
                &mut fallback_flag,
            )
        };
        assert_eq!(written, expected.len() as i64);
        assert_eq!(&larger[..expected.len()], expected);
        assert!(larger[expected.len()..].iter().all(|&b| b == 0xA5));
        assert!(!fallback_flag);

        // Insufficient capacity (one byte short and zero) returns -75 without mutating outputs.
        for cap in [expected.len() - 1, 0] {
            let mut buf = [0x5Au8; 64];
            let mut flag = false;
            // SAFETY: both destinations are disjoint and valid for writes.
            let err = unsafe {
                format_to_raw(
                    &local,
                    "America/Denver",
                    true,
                    buf.as_mut_ptr(),
                    cap,
                    &mut flag,
                )
            };
            assert_eq!(err, -75);
            assert!(buf.iter().all(|&b| b == 0x5A));
            assert!(!flag);
        }

        // Null pointers return -22.
        let mut buf = [0u8; 64];
        let mut flag = false;
        // SAFETY: null pointers are rejected before dereferencing.
        unsafe {
            assert_eq!(
                format_to_raw(
                    &local,
                    "America/Denver",
                    false,
                    core::ptr::null_mut(),
                    buf.len(),
                    &mut flag,
                ),
                -22
            );
            assert_eq!(
                format_to_raw(
                    &local,
                    "America/Denver",
                    false,
                    buf.as_mut_ptr(),
                    buf.len(),
                    core::ptr::null_mut(),
                ),
                -22
            );
        }

        // Worst-case valid ID (128 B), abbreviation (32 B), and sub-minute offset fit in 224 B.
        let max_id = "A".repeat(ID_BYTES);
        let mut max_local = Local {
            fields: [2099, 12, 31, 23, 59, 59],
            weekday: 4,
            offset: 14 * 3600 + 45 * 60 + 30,
            daylight: false,
            abbreviation: [b'Z'; 32],
            abbreviation_bytes: 32,
        };
        max_local.abbreviation[0] = b'X';
        let mut max_out = MaybeUninit::<[u8; 224]>::uninit();
        let mut max_fallback = MaybeUninit::<bool>::uninit();
        // SAFETY: both destinations are disjoint and valid for writes.
        let max_len = unsafe {
            format_to_raw(
                &max_local,
                &max_id,
                false,
                max_out.as_mut_ptr().cast::<u8>(),
                224,
                max_fallback.as_mut_ptr(),
            )
        };
        assert!(max_len > 0 && max_len <= 224);
        // SAFETY: `max_len` bytes were initialized by `format_to_raw`.
        let slice =
            unsafe { core::slice::from_raw_parts(max_out.as_ptr().cast::<u8>(), max_len as usize) };
        assert!(slice.ends_with(b" UTC+14:45:30)\n"));
    }

    struct MockSource {
        config_rev: u64,
        seen_config_rev: Option<u64>,
        rules_rev: (u64, u64),
        seen_rules_rev: Option<(u64, u64)>,
        config_result: Result<(&'static str, &'static [u8]), i64>,
        zone_result: Result<&'static str, i64>,
        fallback_result: Result<&'static str, i64>,
        config_loads: usize,
        zone_reads: usize,
        fallback_reads: usize,
    }

    impl MockSource {
        fn new(zone_id: &'static str, zone_path: &'static [u8]) -> Self {
            Self {
                config_rev: 1,
                seen_config_rev: None,
                rules_rev: (1, 1),
                seen_rules_rev: None,
                config_result: Ok((zone_id, zone_path)),
                zone_result: Ok(zone_id),
                fallback_result: Ok(DEFAULT_ZONE),
                config_loads: 0,
                zone_reads: 0,
                fallback_reads: 0,
            }
        }

        fn dummy_zone(id: &str, fallback: bool) -> Zone {
            Zone {
                bytes: Buffer::new(),
                id: Id::parse(id.as_bytes()).unwrap(),
                fallback,
            }
        }

        fn path_buf(bytes: &[u8]) -> Buffer<u8> {
            let mut buf = Buffer::new();
            buf.reserve(bytes.len()).unwrap();
            for &b in bytes {
                buf.push(b);
            }
            buf
        }
    }

    impl LiveSource for MockSource {
        fn config_changed(&mut self) -> Result<bool, i64> {
            if self.seen_config_rev == Some(self.config_rev) {
                Ok(false)
            } else {
                // Mirrors FileChanges committing the metadata sample before the data load.
                self.seen_config_rev = Some(self.config_rev);
                Ok(true)
            }
        }

        fn retry_config(&mut self) {
            self.seen_config_rev = None;
        }

        fn load_config(&mut self) -> Result<(Id, Buffer<u8>), i64> {
            self.config_loads += 1;
            self.config_result
                .map(|(id, path)| (Id::parse(id.as_bytes()).unwrap(), Self::path_buf(path)))
        }

        fn rules_changed(&mut self, _path: &[u8], _fallback: &[u8]) -> Result<bool, i64> {
            if self.seen_rules_rev == Some(self.rules_rev) {
                Ok(false)
            } else {
                // Mirrors FileChanges committing the metadata sample before the data load.
                self.seen_rules_rev = Some(self.rules_rev);
                Ok(true)
            }
        }

        fn retry_rules(&mut self) {
            self.seen_rules_rev = None;
        }

        fn read_zone(&mut self, _path: &[u8], _id: Id) -> Result<Zone, i64> {
            self.zone_reads += 1;
            self.zone_result.map(|id| Self::dummy_zone(id, false))
        }

        fn read_fallback(&mut self) -> Result<Zone, i64> {
            self.fallback_reads += 1;
            self.fallback_result.map(|id| Self::dummy_zone(id, true))
        }
    }

    #[test]
    fn live_zone_retains_valid_state_and_retries_transient_failures_without_edit() {
        let mut selected = None;
        let mut zone = None;
        let mut src = MockSource::new("Asia/Tokyo", b"/usr/share/zoneinfo/Asia/Tokyo");

        // Initial transient config failure (ENOMEM) retries on the next tick without an edit.
        src.config_result = Err(-12);
        refresh_state(&mut selected, &mut zone, &mut src);
        assert!(selected.is_none());
        assert!(zone.is_none());
        assert_eq!(src.config_loads, 1);

        src.config_result = Ok(("Asia/Tokyo", b"/usr/share/zoneinfo/Asia/Tokyo"));
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!(zone.as_ref().unwrap().id.as_str(), "Asia/Tokyo");
        assert!(!zone.as_ref().unwrap().fallback);
        assert_eq!(src.config_loads, 2);
        assert_eq!(src.zone_reads, 1);

        // Unchanged revisions do not reload.
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!(src.config_loads, 2);
        assert_eq!(src.zone_reads, 1);

        // Config edit followed by a transient config load failure (EIO) retains Tokyo
        // and recovers to Europe/London on the next tick without another file edit.
        src.config_rev += 1;
        src.config_result = Err(-5);
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!(zone.as_ref().unwrap().id.as_str(), "Asia/Tokyo");
        assert_eq!(selected.as_ref().unwrap().0.as_str(), "Asia/Tokyo");

        src.config_result = Ok(("Europe/London", b"/usr/share/zoneinfo/Europe/London"));
        src.zone_result = Err(-12); // Transient selected-rules read failure.
        refresh_state(&mut selected, &mut zone, &mut src);
        // Must retain previous valid zone (not fall back to Denver or None).
        assert_eq!(zone.as_ref().unwrap().id.as_str(), "Asia/Tokyo");
        assert_eq!(src.fallback_reads, 0);

        // Next tick with unchanged revisions retries rules and loads Europe/London.
        src.zone_result = Ok("Europe/London");
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!(zone.as_ref().unwrap().id.as_str(), "Europe/London");
        assert!(!zone.as_ref().unwrap().fallback);
    }

    #[test]
    fn live_zone_keeps_stable_malformed_fallback_distinct_from_transient_io() {
        let mut selected = None;
        let mut zone = None;
        let mut src = MockSource::new("Asia/Tokyo", b"/usr/share/zoneinfo/Asia/Tokyo");
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!(zone.as_ref().unwrap().id.as_str(), "Asia/Tokyo");

        // Malformed selected TZif (-74) with a transient fallback failure (-5) retains Tokyo
        // and retries without a file edit until fallback succeeds.
        src.rules_rev.0 += 1;
        src.zone_result = Err(-74);
        src.fallback_result = Err(-5);
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!(zone.as_ref().unwrap().id.as_str(), "Asia/Tokyo");
        assert_eq!(src.fallback_reads, 1);

        src.fallback_result = Ok(DEFAULT_ZONE);
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!(zone.as_ref().unwrap().id.as_str(), DEFAULT_ZONE);
        assert!(zone.as_ref().unwrap().fallback);
        assert_eq!(src.fallback_reads, 2);

        // Stable malformed fallback is cached without re-reading on unchanged revisions.
        let reads_before = (src.zone_reads, src.fallback_reads);
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!((src.zone_reads, src.fallback_reads), reads_before);

        // Malformed config (-22) caches fallback without repeated config reloads.
        src.config_rev += 1;
        src.config_result = Err(-22);
        refresh_state(&mut selected, &mut zone, &mut src);
        assert!(selected.is_none());
        assert_eq!(zone.as_ref().unwrap().id.as_str(), DEFAULT_ZONE);
        assert!(zone.as_ref().unwrap().fallback);
        let config_loads = src.config_loads;
        refresh_state(&mut selected, &mut zone, &mut src);
        assert_eq!(src.config_loads, config_loads);
    }
}
