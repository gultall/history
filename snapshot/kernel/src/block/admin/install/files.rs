//! Installer file I/O uses a private native namespace. Locations never leave
//! the synchronous operation, and no root link is published to other tasks.
use crate::{
    block::Span,
    ext4::{NewEntry, Volume},
    filesystem,
    heap::Allocation,
    node::Instance,
    task::Task,
    vfs::{AccessContext, Kind, Namespace},
};

// One kernel allocation and one native storage page per staged I/O chunk.
pub(super) const CHUNK: usize = gultall_core::PAGE as usize;

pub(super) struct Files {
    namespace: Namespace,
    write: bool,
}

pub(super) fn copy_in(task: &Task, address: u64, bytes: &mut [u8]) -> Result<(), i64> {
    // SAFETY: the syscall pins the task, and bytes is a private kernel slice.
    unsafe { task.space.copy_user(address, bytes) }.map_err(|error| {
        if error == gultall_core::Error::Exhausted {
            -12
        } else {
            -14
        }
    })
}

pub(super) fn buffer(bytes: u64) -> Result<Allocation, i64> {
    let bytes = usize::try_from(bytes).map_err(|_| -22)?;
    if bytes == 0 || bytes > CHUNK {
        return Err(-22);
    }
    Allocation::new(bytes, 1).map_err(|_| -12)
}

pub(super) fn copy_out(task: &Task, address: u64, bytes: &[u8]) -> Result<u64, i64> {
    let len = bytes.len() as u64;
    super::super::output(task, address, len, bytes)?;
    Ok(len)
}

impl Files {
    pub(super) fn validate_accounts(&self, partition: [u8; 16]) -> Result<(), i64> {
        super::accounts::validate(&self.namespace, partition)
    }

    pub(super) fn mount(span: Span, write: bool) -> Result<Self, i64> {
        let volume = if write {
            Volume::probe_partition(span, true)
        } else {
            Volume::inspect_partition(span)
        }
        .map_err(filesystem::errno)?;
        let instance = Instance::ext4(volume).map_err(filesystem::errno)?;
        let namespace = Namespace::new(&instance).map_err(filesystem::errno)?;
        Ok(Self { namespace, write })
    }

    pub(super) fn seal(&self) -> Result<(), i64> {
        if self.write {
            let root = self.namespace.root().map_err(filesystem::errno)?;
            let volume = root.storage_instance().volume().unwrap();
            let _flushed = volume.power_flush(false).map_err(filesystem::errno)?;
        }
        Ok(())
    }

    pub(super) fn operate(
        &self,
        task: &Task,
        descriptor: u64,
        fresh_data: bool,
    ) -> Result<u64, i64> {
        let [
            _,
            _,
            _,
            action,
            path,
            path_len,
            mode,
            offset,
            address,
            length,
        ] = filesystem::descriptor::<10>(task, descriptor, 0)?;
        let mut name = [0; 256]; // Maximum path in the release USTAR profile.
        let name = name
            .get_mut(..usize::try_from(path_len).map_err(|_| -22)?)
            .ok_or(-36)?;
        copy_in(task, path, name)?;
        let namespace = &self.namespace;
        if matches!(action, 1..=4 | 8) && !self.write {
            return Err(-30);
        }
        if action == 8 {
            if !fresh_data {
                return Err(-13);
            }
            let owner = u32::try_from(offset).map_err(|_| -22)?;
            if owner == 0 || mode != 0 || length != 16 {
                return Err(-22);
            }
            let mut uuid = [0; 16];
            copy_in(task, address, &mut uuid)?;
            return namespace
                .install_create(name, NewEntry::PrivateHome(owner, uuid))
                .map(|()| 0)
                .map_err(filesystem::errno);
        }
        if matches!(action, 1..=3) {
            if mode > 0o777 || offset != 0 || (action < 3 && (address != 0 || length != 0)) {
                return Err(-22);
            }
            let mut content;
            let entry = match action {
                1 => NewEntry::Directory(mode as u16, 0),
                2 => NewEntry::File(mode as u16),
                3 if mode == 0o777 => {
                    content = buffer(length)?;
                    copy_in(task, address, content.as_mut_slice())?;
                    NewEntry::Symlink(content.as_slice())
                }
                _ => return Err(-22),
            };
            namespace
                .install_create(name, entry)
                .map_err(filesystem::errno)?;
            return Ok(0);
        }
        if mode != 0 {
            return Err(-22);
        }
        let entry = namespace.install_entry(name).map_err(filesystem::errno)?;
        let access = &AccessContext::Kernel;
        let meta = namespace
            .metadata(access, &entry)
            .map_err(filesystem::errno)?;
        match action {
            4 | 5 if meta.kind == Kind::File => {
                let mut content = buffer(length)?;
                if action == 4 {
                    copy_in(task, address, content.as_mut_slice())?;
                    let written = namespace
                        .write(access, &entry, offset, content.as_slice())
                        .map_err(|error| {
                            crate::log!("Bitblast file write: offset={offset} bytes={length} error={error:?}\n");
                            filesystem::errno(error)
                        })?;
                    Ok(written as u64)
                } else {
                    let read = namespace
                        .read(access, &entry, offset, content.as_mut_slice())
                        .map_err(filesystem::errno)?;
                    copy_out(task, address, &content.as_slice()[..read])
                }
            }
            6 if offset == 0 && matches!(length, 24 | 48) => {
                let kind: u64 = match meta.kind {
                    Kind::Directory => 1,
                    Kind::File => 2,
                    Kind::Symlink => 3,
                    _ => return Err(-95),
                };
                let binding = entry.install_binding().map_err(filesystem::errno)?;
                let mut record = [0; 48];
                for (chunk, value) in record.as_chunks_mut::<8>().0.iter_mut().zip([
                    kind,
                    u64::from(binding.permissions),
                    meta.size,
                    u64::from(binding.owner),
                    u64::from(binding.number),
                    u64::from(binding.generation),
                ]) {
                    *chunk = value.to_le_bytes();
                }
                copy_out(task, address, &record[..length as usize])
            }
            7 if offset == 0 && meta.kind == Kind::Symlink => {
                let target = entry.install_link_target().map_err(filesystem::errno)?;
                if length < target.as_slice().len() as u64 {
                    return Err(-34);
                }
                copy_out(task, address, target.as_slice())
            }
            _ => Err(-22),
        }
    }
}
