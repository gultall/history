//! Explicitly owned process environments. No global state; sharing requires a
//! userspace lock. All mutations copy before committing, including self aliases
//! supplied by raw callers. Borrowed entries expire with exclusive mutation.
use crate::{Arg, Attachment, ConsoleDesc, SpawnConsoleDesc, SpawnEnvironmentDesc, Startup};
use core::{ptr::NonNull, slice};

struct Buffer {
    address: Option<NonNull<u8>>,
    length: usize,
    capacity: usize,
}
impl Buffer {
    const fn new() -> Self {
        Self {
            address: None,
            length: 0,
            capacity: 0,
        }
    }
    fn bytes(&self) -> &[u8] {
        // SAFETY: this owner pins an initialized prefix; dangling is valid empty.
        unsafe {
            slice::from_raw_parts(
                self.address.unwrap_or(NonNull::dangling()).as_ptr(),
                self.length,
            )
        }
    }
    fn append(&mut self, bytes: &[u8]) -> Result<(), i64> {
        let end = self
            .length
            .checked_add(bytes.len())
            .filter(|&n| n <= isize::MAX as usize)
            .ok_or(-22)?;
        if end > self.capacity {
            let capacity = end.checked_next_power_of_two().ok_or(-22)?.max(4096);
            // SAFETY: new private eager RW mapping; no existing references alias it.
            let address = unsafe { crate::allocate(0, capacity as u64, 3) };
            if address < 0 {
                return Err(address);
            }
            let new = NonNull::new(address as *mut u8).ok_or(-12)?;
            // SAFETY: both owned mappings are resident, independent, sufficiently sized.
            unsafe {
                core::ptr::copy_nonoverlapping(self.bytes().as_ptr(), new.as_ptr(), self.length);
            }
            if let Some(old) = self.address {
                // SAFETY: unique allocation, no external references survive mutation.
                unsafe {
                    crate::release(old.as_ptr() as u64, self.capacity as u64);
                }
            }
            self.address = Some(new);
            self.capacity = capacity;
        }
        if !bytes.is_empty() {
            // SAFETY: exclusively owned capacity covers destination; input cannot
            // alias this private construction buffer through the public safe API.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    self.address.unwrap().as_ptr().add(self.length),
                    bytes.len(),
                );
            }
        }
        self.length = end;
        Ok(())
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        if let Some(address) = self.address {
            // SAFETY: sole owner releases the complete eager mapping exactly once.
            unsafe {
                crate::release(address.as_ptr() as u64, self.capacity as u64);
            }
        }
    }
}
// SAFETY: Buffer uniquely owns a process-local mapping; no thread-local state.
unsafe impl Send for Buffer {}
// SAFETY: shared borrows expose immutable bytes; mutations require &mut.
unsafe impl Sync for Buffer {}

fn valid_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name
            .iter()
            .enumerate()
            .all(|(i, &b)| b.is_ascii_alphabetic() || b == b'_' || (i != 0 && b.is_ascii_digit()))
}
fn parts(entry: &[u8]) -> Result<(&[u8], &[u8]), i64> {
    let n = entry.iter().position(|&b| b == b'=').ok_or(-22)?;
    if !valid_name(&entry[..n]) || entry.contains(&0) {
        return Err(-22);
    }
    Ok((&entry[..n], &entry[n + 1..]))
}
#[derive(Clone, Copy)]
#[repr(C)]
struct NameEntry {
    offset: usize,
    name: usize,
    length: usize,
}

/// Owns ordered NUL-terminated entries in eager VM storage. Empty needs no RAM.
/// Physical exhaustion is ENOMEM; arithmetic overflow/invalid input is EINVAL.
/// A sorted offset index gives allocation-free binary search. Construction
/// copies bytes with geometric growth and sorts the index without allocation.
/// Failed operations preserve the original instance, including enumeration order.
pub struct Environment {
    storage: Buffer,
    index: Buffer,
    count: usize,
}
impl Default for Environment {
    fn default() -> Self {
        Self::new()
    }
}
impl Environment {
    pub const fn new() -> Self {
        Self {
            storage: Buffer::new(),
            index: Buffer::new(),
            count: 0,
        }
    }
    /// Copy an owned snapshot without changing entry order or the original.
    pub fn try_clone(&self) -> Result<Self, i64> {
        let mut copy = Self::new();
        copy.storage.append(self.storage.bytes())?;
        copy.index.append(self.index.bytes())?;
        copy.count = self.count;
        Ok(copy)
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    /// Ordered borrowed NAME=value bytes, without NUL terminators.
    pub fn entries(&self) -> impl Iterator<Item = &[u8]> {
        self.storage.bytes().split(|&b| b == 0).take(self.count)
    }
    pub fn get(&self, name: &[u8]) -> Result<Option<&[u8]>, i64> {
        self.find(name, || {})
    }

    fn find(&self, name: &[u8], mut compare: impl FnMut()) -> Result<Option<&[u8]>, i64> {
        if !valid_name(name) {
            return Err(-22);
        }
        if self.count == 0 {
            return Ok(None);
        }
        let storage = self.storage.bytes();
        // SAFETY: the mapping is aligned and holds count initialized records.
        let index = unsafe {
            slice::from_raw_parts(self.index.bytes().as_ptr().cast::<NameEntry>(), self.count)
        };
        Ok(index
            .binary_search_by(|entry| {
                compare();
                storage[entry.offset..entry.offset + entry.name].cmp(name)
            })
            .ok()
            .map(|i| {
                let entry = index[i];
                &storage[entry.offset + entry.name + 1..entry.offset + entry.length]
            }))
    }
    fn append(&mut self, name: &[u8], value: &[u8]) -> Result<(), i64> {
        let entry = NameEntry {
            offset: self.storage.length,
            name: name.len(),
            length: name
                .len()
                .checked_add(value.len())
                .and_then(|len| len.checked_add(1))
                .ok_or(-22)?,
        };
        self.storage.append(name)?;
        self.storage.append(b"=")?;
        self.storage.append(value)?;
        self.storage.append(&[0])?;
        // SAFETY: three consecutive initialized usize fields, with no padding.
        self.index.append(unsafe {
            slice::from_raw_parts((&entry as *const NameEntry).cast(), size_of::<NameEntry>())
        })?;
        self.count += 1;
        Ok(())
    }
    fn finish_index(&mut self, mut compare: impl FnMut()) -> Result<(), i64> {
        if self.count == 0 {
            return Ok(());
        }
        let storage = self.storage.bytes();
        let name = |entry: &NameEntry| &storage[entry.offset..entry.offset + entry.name];
        // SAFETY: the private aligned mapping holds exactly count initialized records.
        let index = unsafe {
            slice::from_raw_parts_mut(
                self.index.address.unwrap().as_ptr().cast::<NameEntry>(),
                self.count,
            )
        };
        index.sort_unstable_by(|a, b| {
            compare();
            name(a).cmp(name(b))
        });
        if index.windows(2).any(|pair| {
            compare();
            name(&pair[0]) == name(&pair[1])
        }) {
            return Err(-22);
        }
        Ok(())
    }
    fn update(&mut self, name: &[u8], value: Option<&[u8]>) -> Result<(), i64> {
        if !valid_name(name) || value.is_some_and(|v| v.contains(&0)) {
            return Err(-22);
        }
        if value.is_none() && self.get(name)?.is_none() {
            return Ok(());
        }
        let mut fresh = Self::new();
        let mut found = false;
        for entry in self.entries() {
            let (n, v) = parts(entry).unwrap();
            if n == name {
                found = true;
                if let Some(value) = value {
                    fresh.append(n, value)?;
                }
            } else {
                fresh.append(n, v)?;
            }
        }
        if !found && let Some(value) = value {
            fresh.append(name, value)?;
        }
        fresh.finish_index(|| {})?;
        *self = fresh;
        Ok(())
    }
    pub fn set(&mut self, name: &[u8], value: &[u8]) -> Result<(), i64> {
        self.update(name, Some(value))
    }
    /// Missing removal succeeds without allocation.
    pub fn remove(&mut self, name: &[u8]) -> Result<(), i64> {
        self.update(name, None)
    }
    pub fn clear(&mut self) {
        *self = Self::new();
    }
    /// Copy explicit entries, rejecting duplicates. Empty is a replacement.
    pub fn import(&mut self, entries: &[&[u8]]) -> Result<(), i64> {
        self.import_counted(entries, || {})
    }

    fn import_counted(&mut self, entries: &[&[u8]], compare: impl FnMut()) -> Result<(), i64> {
        let mut fresh = Self::new();
        for entry in entries {
            let (n, v) = parts(entry)?;
            fresh.append(n, v)?;
        }
        fresh.finish_index(compare)?;
        *self = fresh;
        Ok(())
    }
    /// Qualification-only comparison counts from the production algorithms.
    #[cfg(gultall_environment_metrics)]
    pub fn measured_get(&self, name: &[u8], comparisons: &mut usize) -> Result<Option<&[u8]>, i64> {
        self.find(name, || *comparisons += 1)
    }

    #[cfg(gultall_environment_metrics)]
    pub fn measured_import(
        &mut self,
        entries: &[&[u8]],
        comparisons: &mut usize,
    ) -> Result<(), i64> {
        self.import_counted(entries, || *comparisons += 1)
    }

    /// Import either startup version; never frees the kernel startup mapping.
    /// # Safety
    /// Record, arrays and NUL-terminated strings must be live kernel-provided
    /// mappings, unmodified during import. Version 2 imports empty.
    pub unsafe fn from_startup(&mut self, startup: &Startup) -> Result<(), i64> {
        // SAFETY: forwarded caller guarantee pins startup and arrays.
        let entries = unsafe { startup.environment()? };
        let mut fresh = Self::new();
        for &address in entries {
            let mut n = 0usize;
            // SAFETY: caller pins each complete NUL-terminated string.
            let entry = unsafe {
                while *(address as *const u8).add(n) != 0 {
                    n = n.checked_add(1).ok_or(-22)?;
                }
                slice::from_raw_parts(address as *const u8, n)
            };
            let (name, value) = parts(entry)?;
            fresh.append(name, value)?;
        }
        fresh.finish_index(|| {})?;
        *self = fresh;
        Ok(())
    }
    /// Borrow the counted entries of this snapshot for a synchronous spawn.
    /// Allocation failure leaves the environment intact. The descriptor slice
    /// and the addresses in it must not be used after the callback returns.
    pub fn with_spawn_args<T>(
        &self,
        use_args: impl FnOnce(&[Arg]) -> Result<T, i64>,
    ) -> Result<T, i64> {
        let mut descriptors = Buffer::new();
        for entry in self.entries() {
            let d = Arg {
                address: entry.as_ptr() as u64,
                bytes: entry.len() as u64,
            };
            // SAFETY: repr(C) pair of initialized u64, no padding.
            descriptors.append(unsafe { slice::from_raw_parts((&d as *const Arg).cast(), 16) })?;
        }
        let args = if self.is_empty() {
            &[]
        } else {
            // SAFETY: Buffer owns page-aligned storage filled with complete,
            // initialized Arg pairs. The callback borrows it only here.
            unsafe { slice::from_raw_parts(descriptors.bytes().as_ptr().cast(), self.count) }
        };
        use_args(args)
    }

    /// Spawn from this snapshot, or invoke on a separate replacement instance.
    /// No implicit environment selection occurs; grants retain explicit order.
    /// This userspace helper explicitly lends an active default console, or
    /// delegates its output when no active lease exists. Low-level descriptors
    /// allow other launch plans; both handles from a foreground launch are owned
    /// by the caller (completion plus queried loan controller).
    /// # Safety
    /// Counted argument buffers and handles must satisfy call 38 through return.
    /// Caller must coordinate mapping changes and access to granted objects.
    pub unsafe fn spawn(
        &self,
        path: &[u8],
        arguments: &[Arg],
        grants: &[Attachment],
    ) -> Result<u64, i64> {
        self.with_spawn_args(|environment| {
            // SAFETY: all original caller obligations are forwarded unchanged.
            unsafe { Self::spawn_console(path, arguments, grants, environment, 0) }
        })
    }

    /// Start a new job from the current default console's active loan.
    /// When background is true, only the output side is usable until foregrounded.
    /// The returned completion and its separately queried controller are owned.
    /// # Safety
    /// The argument, mapping and grant obligations of Self::spawn apply.
    pub unsafe fn spawn_job(
        &self,
        path: &[u8],
        arguments: &[Arg],
        grants: &[Attachment],
        background: bool,
    ) -> Result<u64, i64> {
        let flags = crate::SPAWN_JOB
            | if background {
                crate::SPAWN_BACKGROUND
            } else {
                0
            };
        self.with_spawn_args(|environment| {
            // SAFETY: forwards the caller's mapping and grant obligations.
            unsafe { Self::spawn_console(path, arguments, grants, environment, flags) }
        })
    }

    unsafe fn spawn_console(
        path: &[u8],
        arguments: &[Arg],
        grants: &[Attachment],
        environment: &[Arg],
        flags: u64,
    ) -> Result<u64, i64> {
        let query = ConsoleDesc {
            size: 64,
            version: 1,
            operation: 14,
            handle: 0,
            argument: 0,
            rights: 0,
            reserved: [0; 2],
        };
        // SAFETY: pointer-free discovery of an already installed explicit binding.
        let console = unsafe { crate::console_session(&query) };
        if console < 0 {
            return Err(console);
        }
        let state = ConsoleDesc {
            operation: 5,
            handle: console as u64,
            ..query
        };
        // SAFETY: authorized metadata query, local readable descriptor.
        let foreground = unsafe { crate::console_session(&state) } == 1;
        if flags != 0 && !foreground {
            return Err(-13);
        }
        let mut delegated = Buffer::new();
        if !foreground {
            // SAFETY: borrowed repr(C) attachment slice contains initialized u64s.
            delegated.append(unsafe {
                slice::from_raw_parts(grants.as_ptr().cast(), core::mem::size_of_val(grants))
            })?;
            let output = Attachment {
                handle: console as u64,
                rights: 13,
            };
            // SAFETY: initialized repr(C) u64 pair, copied into owned storage.
            delegated.append(unsafe {
                slice::from_raw_parts((&output as *const Attachment).cast(), 16)
            })?;
        }
        let d = SpawnConsoleDesc {
            base: SpawnEnvironmentDesc {
                size: 128,
                version: 3,
                flags,
                path: path.as_ptr() as u64,
                path_bytes: path.len() as u64,
                arguments: arguments.as_ptr() as u64,
                argument_count: arguments.len() as u64,
                grants: if foreground {
                    grants.as_ptr() as u64
                } else {
                    delegated.bytes().as_ptr() as u64
                },
                grant_count: grants.len() as u64 + u64::from(!foreground),
                environment: environment.as_ptr() as u64,
                environment_count: environment.len() as u64,
            },
            foreground: if foreground { console as u64 } else { 0 },
            console_rights: if foreground { 63 } else { 0 },
            output_grant: if foreground {
                u64::MAX
            } else {
                grants.len() as u64 + 1
            },
            input_authority: 0,
            input_profile: 0,
        };
        // SAFETY: private descriptors and self's immutable bytes live until return;
        // remaining pointer/grant obligations are the caller's contract.
        let result = unsafe { crate::process_spawn(&d as *const _ as u64) };
        if result < 0 {
            Err(result)
        } else {
            Ok(result as u64)
        }
    }
}
