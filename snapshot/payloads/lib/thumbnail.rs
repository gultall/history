//! Still-image thumbnail service. All operations run on the requesting worker.
//! Cache records are disposable. Source access and identity are checked even on hits.
use crate::{
    buffer::Buffer,
    desktop::{Handle, Mapping, Result, status},
    fs,
    image::Image,
    launcher_descriptor::bytes,
};
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_syscall as p;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    Always,
    #[default]
    Local,
    Never,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Policy {
    pub mode: Mode,
    pub max_mib: usize,
    pub cache_mib: usize,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            mode: Mode::Local,
            max_mib: 16,
            cache_mib: 16,
        }
    }
}

const MIB: usize = 1024 * 1024;
const PIXELS: usize = SIDE * SIDE + 32 * 32;
const STAMP: usize = 48;
const RECORD: usize = STAMP + 4 * PIXELS;
const MAGIC: &[u8; 8] = b"GTHUMB01";

impl Policy {
    // Round a full record up to 4 KiB blocks.
    pub fn slots(self) -> usize {
        self.cache_mib * MIB / RECORD.next_multiple_of(4096)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity {
    revision: p::FsContentRevision,
    bytes: u64,
    jpeg: bool,
}

// The open source keeps the revision meaningful even after leaving a folder.
pub(crate) struct Saved {
    pub icon: Option<Thumb>,
    pin: Option<(Identity, Handle)>,
}
impl Saved {
    pub fn identity(&self) -> Option<Identity> {
        self.pin.as_ref().map(|p| p.0)
    }
    pub fn candidate(&self, inode: u64, jpeg: bool) -> bool {
        self.identity()
            .is_some_and(|id| id.revision.inode == inode && id.jpeg == jpeg)
    }
    pub fn unpin(&mut self) {
        self.pin = None;
    }
}

pub(crate) enum Preview {
    Reused,
    Fresh(Saved),
}

pub(crate) struct Request {
    pub prior: Option<Identity>,
    pub path: Buffer<u8>,
    pub home: Buffer<u8>,
    pub inode: u64,
    pub jpeg: bool,
    pub policy: Policy,
}

fn local(file: &Handle) -> Result<bool> {
    let mut info = core::mem::MaybeUninit::<p::StorageInfo>::uninit();
    let mut path = [0u8; 4096];
    let d = p::StorageDesc {
        size: size_of::<p::StorageDesc>() as u64,
        version: 1,
        flags: p::STORAGE_MOUNT,
        handle: file.0,
        result: info.as_mut_ptr() as u64,
        mount_path: path.as_mut_ptr() as u64,
        capacity: path.len() as u64,
    };
    // SAFETY: the open handle and both independent output buffers live through storage.
    status(unsafe { p::storage(&d as *const _ as u64) })?;
    // SAFETY: successful mount query initializes the entire record.
    Ok(matches!(
        unsafe { info.assume_init() }.backend,
        p::STORAGE_EXT4 | p::STORAGE_RAMFS
    ))
}

impl Request {
    pub fn run(&self, stop: &AtomicBool) -> Result<Preview> {
        checkpoint(stop)?;
        let open = || {
            fs::open(
                &self.path,
                p::FS_REGULAR | p::FS_NOFOLLOW,
                p::FS_READ | p::FS_METADATA,
                None,
            )
        };
        let file = open()?;
        let stat = fs::timed_stat(&file)?;
        let meta = &stat.base.base;
        if meta.inode != self.inode || stat.base.flags & p::FS_EXECUTABLE_HINT != 0 {
            return Err(-116);
        }
        if self.policy.mode == Mode::Never || (self.policy.mode == Mode::Local && !local(&file)?) {
            return Err(-95);
        }
        if meta.bytes > (self.policy.max_mib * MIB) as u64 || meta.bytes < 3 {
            return Err(-27);
        }
        let revision = fs::revision(&file)?;
        let identity = revision.map(|revision| Identity {
            revision,
            bytes: meta.bytes,
            jpeg: self.jpeg,
        });
        // A hit still requires a fresh read-authorized open and all policy checks.
        if identity.is_some() && identity == self.prior {
            checkpoint(stop)?;
            return Ok(Preview::Reused);
        }
        let source = Mapping::new(meta.bytes as usize)?;
        // SAFETY: the fresh zeroed mapping covers the bounded input length and
        // this worker has exclusive access until the mapping drops after decode.
        let data =
            unsafe { core::slice::from_raw_parts_mut(source.ptr.as_ptr(), meta.bytes as usize) };
        let mut offset = 0;
        while offset < data.len() {
            checkpoint(stop)?;
            let end = data.len().min(offset + 64 * 1024);
            let count = fs::read(&file, offset, &mut data[offset..end])?;
            if count == 0 {
                return Err(-5);
            }
            offset += count;
        }
        let valid = data.starts_with(if self.jpeg {
            b"\xff\xd8\xff"
        } else {
            b"\x89PNG\r\n\x1a\n"
        });
        // A revision is meaningful while pinned, but can recur after reboot or
        // inode reuse. Also fingerprint the bytes before trusting a disk record.
        let cache = revision
            .filter(|_| self.policy.slots() > 0)
            .map(|r| Cache::new(self, meta, r.revision, data, stop))
            .transpose()?;
        checkpoint(stop)?;
        let hit = cache.as_ref().and_then(|c| c.lookup().ok());
        let missed = hit.is_none();
        let result = match hit {
            Some(value) => value,
            None if valid => decode(data, stop),
            None => Err(-74),
        };
        checkpoint(stop)?;
        let current = open()?;
        let after = fs::stat(&current)?;
        if (after.instance, after.inode) != (meta.instance, meta.inode)
            || after.bytes != meta.bytes
            || revision != fs::revision(&current)?
        {
            return Err(-116);
        }
        let icon = match result {
            Ok(image) => Some(image),
            Err(-74 | -27 | -95) => None,
            Err(code) => return Err(code),
        };
        if let Some(c) = cache
            && missed
        {
            let _ = c.store(icon.as_ref(), stop);
        }
        // Avoid holding other mounts open after navigating away.
        let pin = identity
            .filter(|_| {
                fs::open(
                    &self.home,
                    p::FS_DIRECTORY | p::FS_NOFOLLOW,
                    p::FS_METADATA,
                    None,
                )
                .and_then(|dir| fs::stat(&dir))
                .is_ok_and(|home| home.instance == meta.instance)
            })
            .map(|id| (id, file));
        Ok(Preview::Fresh(Saved { icon, pin }))
    }
}

unsafe extern "C" {
    fn thumbnail_decode(
        data: *const u8,
        size: usize,
        scratch: *mut u8,
        out: *mut u32,
        width: *mut u32,
        height: *mut u32,
        cancel: extern "C" fn(*const AtomicBool) -> i32,
        ctx: *const AtomicBool,
    ) -> i32;
}
extern "C" fn cancelled(ptr: *const AtomicBool) -> i32 {
    // SAFETY: thumbnail_decode uses this callback synchronously with the borrowed stop flag.
    i32::from(unsafe { &*ptr }.load(Ordering::Relaxed))
}
fn decode(data: &[u8], stop: &AtomicBool) -> Result<Thumb> {
    let scratch = Mapping::new(512 * 1024)?;
    let out = Mapping::new(96 * 96 * 4)?;
    let (mut w, mut h) = (0, 0);
    // SAFETY: exclusive zeroed mappings satisfy thumbnail.c's fixed sizes and alignment.
    // The decoder borrows all inputs and the cancellation token only during this call.
    let rc = unsafe {
        thumbnail_decode(
            data.as_ptr(),
            data.len(),
            scratch.ptr.as_ptr(),
            out.ptr.as_ptr().cast(),
            &mut w,
            &mut h,
            cancelled,
            stop,
        )
    };
    checkpoint(stop)?;
    if rc == -95 && data.len() <= 4 * MIB {
        return thumbnail(data, false);
    }
    if rc != 0 || !(1..=96).contains(&w) || !(1..=96).contains(&h) {
        return Err(if rc != 0 { rc as i64 } else { -74 });
    }
    // SAFETY: dimensions were bounded above and the mapping remains live during both scales.
    let pixels =
        unsafe { core::slice::from_raw_parts(out.ptr.as_ptr().cast::<u32>(), (w * h) as usize) };
    Ok(Thumb {
        large: scale(pixels, w as usize, h as usize, SIDE)?,
        small: scale(pixels, w as usize, h as usize, 32)?,
    })
}

fn directory(home: &[u8], create: bool) -> Result<Buffer<u8>> {
    if home == b"/" {
        return Err(-13);
    }
    let mut dir = child(home, b"var")?;
    for name in [None, Some(b"cache".as_slice()), Some(b"thumbnails")] {
        if let Some(name) = name {
            dir = child(&dir, name)?;
        }
        if create {
            match private_create(&dir, p::FS_DIRECTORY, 0) {
                Ok(_) | Err(-17) => {}
                Err(e) => return Err(e),
            }
        }
        fs::open(&dir, p::FS_DIRECTORY | p::FS_NOFOLLOW, p::FS_METADATA, None)?;
    }
    Ok(dir)
}

fn slot_name(slot: usize) -> [u8; 11] {
    let mut name = *b"gt-0000.gth";
    for (i, d) in name[3..7].iter_mut().enumerate() {
        *d = b"0123456789abcdef"[(slot >> (12 - i * 4)) & 15];
    }
    name
}

struct Cache<'a> {
    home: &'a [u8],
    slot: usize,
    key: [u8; STAMP],
}
impl<'a> Cache<'a> {
    fn new(
        req: &'a Request,
        meta: &p::FsMetadata,
        revision: u64,
        data: &[u8],
        stop: &AtomicBool,
    ) -> Result<Self> {
        let mut hash = 0xcbf29ce484222325u64;
        for chunk in data.chunks(65536) {
            checkpoint(stop)?;
            for b in chunk {
                hash = (hash ^ u64::from(*b)).wrapping_mul(1099511628211);
            }
        }
        hash ^= u64::from(req.jpeg) << 63;
        let mut key = [0; STAMP];
        key[..8].copy_from_slice(MAGIC);
        for (dest, n) in key[8..].as_chunks_mut::<8>().0.iter_mut().zip([
            meta.instance,
            meta.inode,
            revision,
            meta.bytes,
            hash,
        ]) {
            dest.copy_from_slice(&n.to_le_bytes());
        }
        Ok(Self {
            home: &req.home,
            slot: (hash ^ meta.inode) as usize % req.policy.slots(),
            key,
        })
    }

    fn lookup(&self) -> Result<Result<Thumb>> {
        let path = child(&directory(self.home, false)?, &slot_name(self.slot))?;
        let file = fs::open(
            &path,
            p::FS_REGULAR | p::FS_NOFOLLOW,
            p::FS_READ | p::FS_METADATA,
            None,
        )?;
        let raw = fs::read_regular_bytes_limited(&file, RECORD as u64)?;
        if !raw.starts_with(&self.key) {
            return Err(-2);
        }
        if raw.len() == STAMP {
            return Ok(Err(-74));
        }
        if raw.len() != RECORD {
            return Err(-74);
        }
        let mut words = raw[STAMP..].as_chunks::<4>().0.iter();
        let mut read = |size: usize| -> Result<Buffer<u32>> {
            let mut pixels = Buffer::new();
            pixels.reserve(size)?;
            for word in words.by_ref().take(size) {
                if word[..3].iter().any(|v| *v > word[3]) {
                    return Err(-74);
                }
                pixels.push(u32::from_le_bytes(*word));
            }
            Ok(pixels)
        };
        let icon = Thumb {
            large: read(SIDE * SIDE)?,
            small: read(32 * 32)?,
        };

        Ok(Ok(icon))
    }

    fn store(&self, thumb: Option<&Thumb>, stop: &AtomicBool) -> Result<()> {
        let path = child(&directory(self.home, true)?, &slot_name(self.slot))?;
        let mut data = Buffer::new();
        data.reserve(RECORD)?;
        data.append(&self.key)?;
        if let Some(t) = thumb {
            for px in t.large.iter().chain(t.small.iter()) {
                data.append(&px.to_le_bytes())?;
            }
        }
        checkpoint(stop)?;
        match remove_record(&path) {
            Ok(()) | Err(-2) => {}
            Err(e) => return Err(e),
        }
        let file = private_create(&path, 0, p::FS_WRITE | p::FS_METADATA)?;
        fs::write(&file, 0, &data)
    }
}

fn remove_record(path: &[u8]) -> Result<()> {
    let file = fs::open(
        path,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_READ | p::FS_METADATA,
        None,
    )?;
    let meta = fs::stat(&file)?;
    let mut marker = [0; 8];
    if fs::read(&file, 0, &mut marker)? != 8 || &marker != MAGIC {
        return Err(-22);
    }
    fs::remove_expected(path, false, (meta.instance, meta.inode))
}

pub(crate) fn trim(home: &[u8], slots: usize, stop: &AtomicBool) -> Result<()> {
    let dir = match directory(home, false) {
        Err(-2) => return Ok(()),
        other => other?,
    };
    let folder = fs::open(
        &dir,
        p::FS_DIRECTORY | p::FS_NOFOLLOW,
        p::FS_ENUMERATE,
        None,
    )?;
    let mut cookie = 0;
    let mut raw = [0; 255];
    let mut records = Buffer::new();
    while let Some(entry) = fs::enumerate(&folder, cookie, &mut raw)? {
        checkpoint(stop)?;
        cookie = entry.next_cookie;
        let name = &raw[..entry.name_bytes as usize];
        if name.len() == 11
            && let Ok(hex) = core::str::from_utf8(&name[3..7])
            && let Ok(index) = usize::from_str_radix(hex, 16)
            && index >= slots
            && name == slot_name(index)
        {
            records.reserve_additional(1)?;
            records.push(index);
        }
    }
    for slot in records.iter() {
        checkpoint(stop)?;
        match remove_record(&child(&dir, &slot_name(*slot))?) {
            Ok(()) | Err(-2 | -22) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
pub(super) const SIDE: usize = 48;

pub(super) struct Thumb {
    pub large: Buffer<u32>,
    pub small: Buffer<u32>,
}

pub(super) fn thumbnail(data: &[u8], png: bool) -> Result<Thumb> {
    if png && !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(-74);
    }
    let image = Image::first_frame_bounded(data, 2048)?;
    let (width, height) = image.size();
    Ok(Thumb {
        large: scale(image.pixels(), width, height, SIDE)?,
        small: scale(image.pixels(), width, height, 32)?,
    })
}

// Filter premultiplied ARGB at pixel centers on the worker. Generate both
// sizes from the original so a 32px source stays exact in the list.
fn scale(source: &[u32], width: usize, height: usize, side: usize) -> Result<Buffer<u32>> {
    let longest = width.max(height);
    let w = (width * side / longest).max(1);
    let h = (height * side / longest).max(1);
    let mut pixels = Buffer::new();
    pixels.reserve(side * side)?;
    for _ in 0..side * side {
        pixels.push(0);
    }
    let axis = |pos: usize, src: usize, dst: usize| {
        let coord = ((2usize * pos + 1) * src * 128 / dst).saturating_sub(128);
        let lo = coord / 256;
        (lo, (lo + 1).min(src - 1), (coord % 256) as u32)
    };
    for y in 0..h {
        let (y0, y1, fy) = axis(y, height, h);
        for x in 0..w {
            let (x0, x1, fx) = axis(x, width, w);
            let mut result = 0;
            for shift in [0, 8, 16, 24] {
                let row = |y: usize| {
                    let channel = |x: usize| (source[y * width + x] >> shift) & 255u32;
                    channel(x0) * (256 - fx) + channel(x1) * fx
                };
                result |= ((row(y0) * (256 - fy) + row(y1) * fy + 32768) >> 16) << shift;
            }
            pixels[((side - h) / 2 + y) * side + (side - w) / 2 + x] = result;
        }
    }
    Ok(pixels)
}

#[cfg(test)]
#[test]
fn icon_sampling_preserves_native_pixels_and_blends_transparency() {
    let source = [0, 0xffff0000, 0, 0xffff0000];
    assert_eq!(&*scale(&source, 2, 2, 2).unwrap(), &source);
    assert_eq!(
        &scale(&source, 2, 2, 3).unwrap()[..3],
        &[0, 0x80800000, 0xffff0000]
    );
}

fn private_create(path: &[u8], flags: u64, rights: u64) -> Result<Handle> {
    let policy = [
        if flags & p::FS_DIRECTORY != 0 {
            15u8
        } else {
            11u8
        },
        0,
        0,
        0,
    ];
    let desc = p::FsOpenAclDesc {
        base: p::FsOpenDesc {
            size: size_of::<p::FsOpenAclDesc>() as u64,
            version: 3,
            flags: flags | p::FS_CREATE,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
            rights,
        },
        authority: 0,
        policy: policy.as_ptr() as u64,
        policy_bytes: policy.len() as u64,
    };
    // SAFETY: the descriptor and immutable counted inputs remain readable.
    Handle::new(unsafe { p::fs_open_acl(&desc) })
}

fn child(folder: &[u8], name: &[u8]) -> Result<Buffer<u8>> {
    bytes(&[folder, b"/", name])
}
fn checkpoint(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(-125)
    } else {
        Ok(())
    }
}
