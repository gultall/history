//! x64 UEFI ABI subset required by the loader.
use core::ffi::c_void;
use core::ptr::null_mut;
use gultall_core::PAGE;

pub type Status = usize;
pub type Handle = *mut c_void;
pub type Result<T> = core::result::Result<T, Status>;
pub const ERROR: usize = 1 << (usize::BITS - 1);
pub const INVALID: Status = ERROR | 2;
pub const UNSUPPORTED: Status = ERROR | 3;
pub const SMALL: Status = ERROR | 5;
pub const RESOURCES: Status = ERROR | 9;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

pub const LOADED_IMAGE: Guid = Guid(
    0x5b1b31a1,
    0x9562,
    0x11d2,
    [0x8e, 0x3f, 0, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
);
pub const FILE_SYSTEM: Guid = Guid(
    0x964e5b22,
    0x6459,
    0x11d2,
    [0x8e, 0x39, 0, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
);
pub const GRAPHICS: Guid = Guid(
    0x9042a9de,
    0x23dc,
    0x4a38,
    [0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a],
);
pub const DEVICE_PATH: Guid = Guid(
    0x09576e91,
    0x6d3f,
    0x11d2,
    [0x8e, 0x39, 0, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
);
pub const PCI_IO: Guid = Guid(
    0x4cf5b200,
    0x68b8,
    0x4ca5,
    [0x9e, 0xec, 0xb2, 0x3e, 0x3f, 0x50, 0x02, 0x9a],
);

#[repr(C)]
pub struct PciIo {
    before_pci: [usize; 6],
    pub read_config: extern "efiapi" fn(*mut Self, u32, u32, usize, *mut u32) -> Status,
    before_location: [usize; 7],
    pub location:
        extern "efiapi" fn(*mut Self, *mut usize, *mut usize, *mut usize, *mut usize) -> Status,
    attributes: usize,
    pub bar_attributes: extern "efiapi" fn(*mut Self, u8, *mut u64, *mut *mut u8) -> Status,
}
pub const ACPI: Guid = Guid(
    0x8868e871,
    0xe4f1,
    0x11d3,
    [0xbc, 0x22, 0, 0x80, 0xc7, 0x3c, 0x88, 0x81],
);
pub const SMBIOS: Guid = Guid(
    0xeb9d2d31,
    0x2d88,
    0x11d3,
    [0x9a, 0x16, 0, 0x90, 0x27, 0x3f, 0xc1, 0x4d],
);
pub const SMBIOS3: Guid = Guid(
    0xf2fd1544,
    0x9794,
    0x4a2c,
    [0x99, 0x2e, 0xe5, 0xbb, 0xcf, 0x20, 0xe3, 0x94],
);

#[repr(C)]
pub struct Table {
    header: [u64; 3],
    vendor: usize,
    revision: u32,
    stdin_handle: Handle,
    pub input: *mut Input,
    stdout_handle: Handle,
    pub output: *mut Output,
    stderr_handle: Handle,
    stderr: *mut Output,
    runtime: usize,
    pub boot: *mut Boot,
    pub count: usize,
    pub config: *const ConfigTable,
}

#[repr(C)]
pub struct ConfigTable {
    pub guid: Guid,
    pub address: u64,
}

#[repr(C)]
pub struct LoadedImage {
    revision: u32,
    parent: Handle,
    table: *mut Table,
    pub device: Handle,
}

#[repr(C)]
pub struct Input {
    reset: usize,
    pub read: extern "efiapi" fn(*mut Input, *mut Key) -> Status,
    pub ready: Handle,
}

#[repr(C)]
#[derive(Default)]
pub struct Key {
    pub scan: u16,
    pub unicode: u16,
}

#[repr(C)]
pub struct Output {
    reset: usize,
    pub write: extern "efiapi" fn(*mut Output, *const u16) -> Status,
    test_string: usize,
    query_mode: usize,
    set_mode: usize,
    set_attribute: usize,
    pub clear: extern "efiapi" fn(*mut Output) -> Status,
}

#[repr(C)]
pub struct Boot {
    header: [u64; 3],
    entries: [usize; 44],
}

/// Firmware only exposes methods of these signatures in these table slots.
/// All returned allocations are loader-owned EFI LoaderData.
impl Boot {
    fn method<T: Copy>(&self, slot: usize) -> T {
        // SAFETY: each caller names the UEFI ABI signature of its slot.
        unsafe { core::mem::transmute_copy(&self.entries[slot]) }
    }

    pub fn allocate(&self, bytes: usize, highest: Option<u64>) -> Result<Pages> {
        let pages = bytes.div_ceil(PAGE as usize).max(1);
        let mut address = highest.unwrap_or(0);
        let call: extern "efiapi" fn(u32, u32, usize, *mut u64) -> Status = self.method(2);
        ok(call(u32::from(highest.is_some()), 2, pages, &mut address))?;
        // SAFETY: firmware granted ownership of these identity-mapped pages.
        unsafe { core::ptr::write_bytes(address as *mut u8, 0, pages * PAGE as usize) };
        Ok(Pages { address, pages })
    }

    pub fn free(&self, pages: Pages) -> Result<()> {
        let call: extern "efiapi" fn(u64, usize) -> Status = self.method(3);
        ok(call(pages.address, pages.pages))
    }

    pub fn handle<T>(&self, handle: Handle, guid: Guid) -> Result<*mut T> {
        let call: extern "efiapi" fn(Handle, *const Guid, *mut *mut T) -> Status = self.method(16);
        let mut result = null_mut();
        ok(call(handle, &guid, &mut result))?;
        if result.is_null() {
            Err(INVALID)
        } else {
            Ok(result)
        }
    }

    pub fn locate<T>(&self, guid: Guid) -> Result<*mut T> {
        let call: extern "efiapi" fn(*const Guid, Handle, *mut *mut T) -> Status = self.method(37);
        let mut result = null_mut();
        ok(call(&guid, null_mut(), &mut result))?;
        if result.is_null() {
            Err(INVALID)
        } else {
            Ok(result)
        }
    }

    pub fn handles(&self, guid: Guid) -> Result<(*mut Handle, usize)> {
        let call: extern "efiapi" fn(
            u32,
            *const Guid,
            *const c_void,
            *mut usize,
            *mut *mut Handle,
        ) -> Status = self.method(36);
        let mut count = 0;
        let mut buffer = null_mut();
        ok(call(2, &guid, null_mut(), &mut count, &mut buffer))?;
        if buffer.is_null() || count > isize::MAX as usize / size_of::<Handle>() {
            return Err(INVALID);
        }
        Ok((buffer, count))
    }

    pub fn release_pool(&self, pointer: *mut c_void) -> Result<()> {
        let call: extern "efiapi" fn(*mut c_void) -> Status = self.method(6);
        ok(call(pointer))
    }

    pub fn second_timer(&self) -> Result<Handle> {
        let create: extern "efiapi" fn(u32, usize, usize, Handle, *mut Handle) -> Status =
            self.method(7);
        let timer: extern "efiapi" fn(Handle, u32, u64) -> Status = self.method(8);
        let mut event = null_mut();
        ok(create(0x8000_0000, 0, 0, null_mut(), &mut event))?;
        if let Err(error) = ok(timer(event, 1, 10_000_000)) {
            self.close_event(event)?;
            return Err(error);
        }
        Ok(event)
    }

    pub fn close_event(&self, event: Handle) -> Result<()> {
        let call: extern "efiapi" fn(Handle) -> Status = self.method(11);
        ok(call(event))
    }

    pub fn wait(&self, events: &[Handle]) -> Result<usize> {
        let call: extern "efiapi" fn(usize, *const Handle, *mut usize) -> Status = self.method(9);
        let mut index = 0;
        ok(call(events.len(), events.as_ptr(), &mut index))?;
        if index < events.len() {
            Ok(index)
        } else {
            Err(INVALID)
        }
    }

    pub fn get_map(&self, buffer: *mut u8, capacity: usize) -> (Status, MemoryMap) {
        let call: extern "efiapi" fn(
            *mut usize,
            *mut u8,
            *mut usize,
            *mut usize,
            *mut u32,
        ) -> Status = self.method(4);
        let mut bytes = capacity;
        let mut stride = 0;
        let mut key = 0;
        let mut version = 0;
        let status = call(&mut bytes, buffer, &mut key, &mut stride, &mut version);
        (
            status,
            MemoryMap {
                bytes,
                stride,
                key,
                version,
            },
        )
    }

    pub fn exit(&self, image: Handle, key: usize) -> Result<()> {
        let call: extern "efiapi" fn(Handle, usize) -> Status = self.method(26);
        ok(call(image, key))
    }
}

pub struct Pages {
    pub address: u64,
    pub pages: usize,
}

impl Pages {
    pub fn bytes(&self) -> usize {
        self.pages * PAGE as usize
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct MemoryDescriptor {
    pub kind: u32,
    pad: u32,
    pub base: u64,
    virtual_base: u64,
    pub pages: u64,
    pub attribute: u64,
}

pub struct MemoryMap {
    pub bytes: usize,
    pub stride: usize,
    pub key: usize,
    pub version: u32,
}

#[repr(C)]
pub struct FileSystem {
    revision: u64,
    pub open_volume: extern "efiapi" fn(*mut Self, *mut *mut File) -> Status,
}

#[repr(C)]
pub struct File {
    revision: u64,
    pub open: extern "efiapi" fn(*mut Self, *mut *mut Self, *const u16, u64, u64) -> Status,
    pub close: extern "efiapi" fn(*mut Self) -> Status,
    delete: usize,
    pub read: extern "efiapi" fn(*mut Self, *mut usize, *mut u8) -> Status,
    write: usize,
    pub position: extern "efiapi" fn(*mut Self, *mut u64) -> Status,
    pub seek: extern "efiapi" fn(*mut Self, u64) -> Status,
}

#[repr(C)]
pub struct Graphics {
    pub query: extern "efiapi" fn(*mut Self, u32, *mut usize, *mut *mut ModeInfo) -> Status,
    pub set: extern "efiapi" fn(*mut Self, u32) -> Status,
    blit: usize,
    pub mode: *mut Mode,
}

#[repr(C)]
pub struct Mode {
    pub count: u32,
    pub current: u32,
    pub info: *const ModeInfo,
    bytes: usize,
    pub framebuffer: u64,
    pub framebuffer_bytes: u64,
}

#[repr(C)]
pub struct ModeInfo {
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub masks: [u32; 4],
    pub stride: u32,
}

pub fn ok(status: Status) -> Result<()> {
    if status & ERROR != 0 {
        Err(status)
    } else {
        Ok(())
    }
}
