//! Native surface capabilities. Only immutable grants travel in IPC messages;
//! scope checks use the existing login-scoped attachment admission.
use crate::{
    memory::surface::{Backing, Reader, errno},
    shared::Shared,
    task::Task,
    threads::{self, HandleStorage, Object, ScopedKind},
};

const WRITE_KIND: u8 = ScopedKind::SurfaceWrite as u8;
pub(crate) const READ_KIND: u8 = ScopedKind::SurfaceRead as u8;
const WRITE: u64 = 1;
pub(crate) const READ: u64 = 1;

pub(crate) enum Grant {
    Write(Shared<Backing>),
    Read(Shared<Reader>),
}

pub(crate) fn control(task: &Task, operation: u64, arg: u64, address: u64) -> Result<u64, i64> {
    let process = &task.space;
    match (operation, address) {
        (0, 0) => {
            let scope = process.login.as_ref().ok_or(-13)?;
            if !crate::login::permits(process, Some(scope)) {
                return Err(-13);
            }
            let handle = HandleStorage::new(process)?;
            let mut object = Object::new(WRITE_KIND, 0).map_err(errno)?;
            object.login = Some(scope.clone());
            object.surface = Some(Grant::Write(Backing::new(arg).map_err(errno)?));
            handle.install(process, object, WRITE)
        }
        (1, 0) => {
            let object = threads::lookup(process, arg, WRITE_KIND, WRITE)?;
            let Some(Grant::Write(backing)) = &object.surface else {
                return Err(-9);
            };
            process.map_surface_write(backing)
        }
        (2, _) => {
            let producer = threads::lookup(process, arg, WRITE_KIND, WRITE)?;
            let Some(Grant::Write(backing)) = &producer.surface else {
                return Err(-9);
            };
            // Fund all fallible objects before removing the writer. Installing
            // this non-endpoint handle never acquires RECEIVE authority.
            let handle = HandleStorage::new(process)?;
            let mut object = Object::new(READ_KIND, 0).map_err(errno)?;
            let mut reader = Shared::new(Reader::empty()).map_err(errno)?;
            process.seal_surface(backing, address, &mut reader)?;
            object.login = producer.login.clone();
            object.surface = Some(Grant::Read(reader));
            handle.install(process, object, READ)
        }
        (3, _) => {
            let object = threads::lookup(process, arg, READ_KIND, READ)?;
            let Some(Grant::Read(reader)) = &object.surface else {
                return Err(-9);
            };
            if reader.length() != address {
                return Err(-22);
            }
            process.map_surface_read(reader.clone())
        }
        _ => Err(-22),
    }
}

#[cfg(feature = "qualification")]
pub(crate) fn test_pin(task: &Task, grant: u64) -> Shared<Reader> {
    let object = threads::lookup(&task.space, grant, READ_KIND, READ).unwrap();
    let Some(Grant::Read(reader)) = &object.surface else {
        unreachable!()
    };
    reader.clone()
}
