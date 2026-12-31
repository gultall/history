//! Init services one request at a time for the active installed or maintenance
//! generation. The kernel checks scope on every use of the named endpoint.
use super::{Handle, Result, abi, desktop, login, p, status};
use core::fmt::{self, Write};

const SERVICE: &[u8] = b"sign-in-settings";
const STATE: &[u8] = b"/data/state";
const AUTOMATIC: &[u8] = b"automatic-login.json";
pub(super) const AUTOMATIC_PATH: &[u8] = b"/data/state/automatic-login.json";
pub(super) const GREETER_PATH: &[u8] = b"/data/etc/greeter.jsonc";

struct Work {
    endpoint: u64,
    session: u64,
}

pub(super) struct Service {
    endpoint: Handle,
    worker: Handle,
    _data: desktop::Mapping,
}

impl Service {
    pub(super) fn start(session: u64, directory: u64, maintenance: bool) -> Result<Self> {
        let endpoint = Handle::new(login::control(p::LOGIN_SETTINGS_ENDPOINT, session))?;
        let data = desktop::Mapping::new(size_of::<Work>())?;
        let d = p::PublishDesc {
            size: 64,
            version: 1,
            flags: 0,
            directory,
            name: SERVICE.as_ptr() as u64,
            name_bytes: SERVICE.len() as u64,
            object: endpoint.0,
            rights: p::SEND,
        };
        // SAFETY: the descriptor and its immutable name are resident.
        let binding = Handle::new(unsafe { p::object_publish(&d as *const _ as u64) })?;
        let entry = if maintenance {
            repair_entry
        } else {
            owner_entry
        };
        let state = data.ptr.as_ptr().cast::<Work>();
        // SAFETY: the exclusive, aligned mapping holds the immutable Work.
        unsafe {
            state.write(Work {
                endpoint: endpoint.0,
                session,
            })
        };
        match desktop::thread_with_stack(entry, state as u64, 32 * 1024) {
            Ok(worker) => Ok(Self {
                endpoint,
                worker,
                _data: data,
            }),
            Err(error) => {
                // SAFETY: the private binding handle identifies this publication.
                unsafe { p::object_unlink(binding.0) };
                Err(error)
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        desktop::shutdown(self.endpoint.0);
        // SAFETY: this guard owns the worker and endpoint through join.
        let joined = unsafe { p::thread_join(self.worker.0) };
        if joined != 0 {
            super::fatal("sign-in settings worker join failed");
        }
    }
}

desktop::entry!(owner_entry, owner_worker);
desktop::entry!(repair_entry, repair_worker);

extern "C" fn owner_worker(state: u64) -> ! {
    // SAFETY: Service owns the immutable Work mapping through the join.
    let work = unsafe { &*(state as *const Work) };
    serve(work, |sender, command| {
        update(work.session, sender, command)
    });
    desktop::thread_exit()
}

extern "C" fn repair_worker(state: u64) -> ! {
    // SAFETY: Service owns the immutable Work mapping through the join.
    let work = unsafe { &*(state as *const Work) };
    serve(work, |sender, command| {
        if sender.process != 0
            && sender.session != 0
            && sender.account == 2
            && sender.effective == [0; 16]
            && sender.origin == [0; 16]
            && sender.transition == 0
            && command == [3]
        {
            remove(GREETER_PATH).map(|()| 0)
        } else {
            Err(-13)
        }
    });
    desktop::thread_exit()
}

fn serve(work: &Work, apply: impl Fn(&p::MessageSender, &[u8]) -> Result<i64>) {
    let mut command = [0; 1 + super::account::NAME_BYTES];
    loop {
        let (len, [reply, _], sender) =
            match abi::receive_authenticated(work.endpoint, &mut command) {
                Ok(request) => request,
                Err(-12) => {
                    if desktop::sleep(20_000_000).is_err() {
                        return;
                    }
                    continue;
                }
                Err(_) => return,
            };
        let Some(reply) = reply else { continue };
        let result = login::check_sender(work.session, &sender)
            .and_then(|()| apply(&sender, &command[..len]))
            .unwrap_or_else(|error| error)
            .to_le_bytes();
        let d = p::MessageDesc {
            size: 48,
            version: 1,
            flags: 0,
            endpoint: reply.0,
            buffer: result.as_ptr() as u64,
            bytes: result.len() as u64,
        };
        // SAFETY: the descriptor and result remain resident through send.
        if unsafe { p::message_send(&d as *const _ as u64) } < 0 {
            desktop::shutdown(reply.0);
        }
    }
}

fn remove(path: &[u8]) -> Result<()> {
    match abi::change_path(path, 0, false) {
        -2 | 0 => Ok(()),
        code => status(code).map(|_| ()),
    }
}

fn update(session: u64, sender: &p::MessageSender, command: &[u8]) -> Result<i64> {
    let store = login::Store::load()?;
    store.administrative_credential(sender)?;
    login::check_sender(session, sender)?;
    let id = match command {
        [1] => return remove(AUTOMATIC_PATH).map(|()| 0),
        [2, name @ ..] if super::account::ordinary_name(name) => store.ordinary_id(name)?,
        [4] => {
            return Ok(store
                .configured_automatic_id()?
                .map_or(0, |id| i64::from(id) + 1));
        }
        [5, id @ ..] if id.len() == 4 => u32::from_le_bytes(id.try_into().unwrap()),
        _ => return Err(-22),
    };
    let account = store
        .find(|entry| entry.id == id && login::automatic_eligible(entry))
        .ok_or(-2)?;
    store.validate_home(&account)?;
    let current = login::automatic_settings()?;
    let input = current
        .as_ref()
        .map_or(&b"{\"version\":1,\"account_id\":0}\n"[..], |raw| {
            &raw.bytes[..raw.size]
        });
    let mut json = Setting {
        bytes: [0; 64],
        len: 0,
    };
    write!(json, "{id}").map_err(|_| -75)?;
    let updated = gultall_settings::edit_document(input, "account_id", &json.bytes[..json.len])?;
    let mut checked = [0; 128];
    let bytes = checked.get_mut(..updated.as_bytes().len()).ok_or(-7)?;
    bytes.copy_from_slice(updated.as_bytes());
    super::config::automatic_account(bytes)?;
    login::check_sender(session, sender)?;
    gultall_settings::replace_machine_file(STATE, AUTOMATIC, updated.as_bytes())?;

    Ok(0)
}

struct Setting {
    bytes: [u8; 64],
    len: usize,
}

impl Write for Setting {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
