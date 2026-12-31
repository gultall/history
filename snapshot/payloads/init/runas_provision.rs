//! First provisioning runs on detached installed boot while init is the sole
//! account-state writer. Failed or uncertain I/O ends this attempt. The next
//! boot recovers the volume before reading the durable witness again.

use super::{
    Budget, Handle, Result, Storage, abi,
    account::{self, Provisioning},
    account_admin,
    login::{self, Store},
    p, status,
};
use core::fmt::{self, Write};

const STATE: &[u8] = b"/data/state";
const POLICY: &[u8] = b"runas.jsonc";
const POLICY_STAGING: &[u8] = b".m37a-policy-staging";
const POLICY_PATH: &[u8] = b"/data/state/runas.jsonc";
const HOME: &[u8] = b"/data/home/Administrator";
const DATABASE: &[u8] = b"/data/state/accounts";

// The checksummed header and reserved record both fit in the first ext4
// block and in one kernel copy unit, even with the minimum block size.
const _: () = assert!(account::HEADER_BYTES + account::RECORD_BYTES <= 512);

fn write_witness(file: &Handle, offset: usize, bytes: &[u8]) -> Result<()> {
    let descriptor = p::FsIoDesc {
        size: size_of::<p::FsIoDesc>() as u64,
        version: 1,
        flags: 0,
        handle: file.0,
        offset: offset as u64,
        buffer: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    };
    // SAFETY: the initialized descriptor and immutable input remain live.
    let written = status(unsafe { p::fs_write(&descriptor as *const _ as u64) })?;
    if written != bytes.len() as u64 {
        return Err(-5);
    }
    Ok(())
}

#[cfg(m37a_provision_cuts)]
fn cut_selector() -> Option<u8> {
    let (file, metadata) = login::private_file(b"/etc/m37a-provision-cut").ok()?;
    if metadata.bytes != 1 {
        return None;
    }
    let mut selected = [0];
    login::read_exact(&file, 0, &mut selected).ok()?;
    Some(selected[0])
}

#[cfg(m37a_provision_cuts)]
fn cut(selected: Option<u8>, stage: u8) -> Result<()> {
    if selected == Some(0x80 | stage) {
        super::diag(format_args!("M37a provisioning arm flush fault {stage}"));
        // The host arms the block device before the upcoming native operation.
        abi::wait(&[], Some(p::monotonic_time().saturating_add(5_000_000_000)))?;
    }
    if selected == Some(stage) {
        super::diag(format_args!("M37a provisioning checkpoint {stage}"));
        // The host will power off the test guest while init is parked.
        loop {
            abi::wait(
                &[],
                Some(p::monotonic_time().saturating_add(60_000_000_000)),
            )?;
        }
    }
    Ok(())
}

#[cfg(m37a_provision_cuts)]
fn qualify_reserved_record(store: &Store, administrator: &account::Account<'_>) -> Result<()> {
    let ordinary = store
        .find(|entry| entry.id == store.header.owner)
        .ok_or(-74)?;
    let partition = Some(store.header.partition);
    if account_admin::provision(&ordinary, partition) != Err(-22) {
        return Err(-5);
    }
    let substituted = account::Account {
        id: administrator.id,
        name: administrator.name,
        uuid: ordinary.uuid,
        enabled: false,
        must_change_password: false,
        home: None,
        verifier: None,
    };
    if account_admin::provision(&substituted, partition) != Err(-116) {
        return Err(-5);
    }
    super::diag(format_args!(
        "M37a reserved provisioning record substitution denied"
    ));
    Ok(())
}

/// Advance only after each native ext4 operation has committed and flushed.
/// Account workers and the greeter have not been started at this point.
pub(super) fn recover() -> Result<()> {
    #[cfg(m37a_provision_cuts)]
    let selected = cut_selector();
    let mut store = Store::load()?;
    if store.header.provisioning == Provisioning::ReadyV1 {
        // A missing or damaged ready policy is repairable. Never reseed it.
        return read_policy();
    }
    let witness = if store.header.provisioning == Provisioning::Legacy {
        policy_absent()?;
        for record in store.records.iter() {
            let entry = account::Account::decode(record).map_err(login::invalid)?;
            if entry.home.is_some() {
                store.validate_home(&entry)?;
            }
        }
        if store
            .find(|entry| entry.id == account::ADMIN_ID)
            .ok_or(-74)?
            .home
            .is_none()
        {
            absent(HOME)?;
        }
        store.header.provisioning = Provisioning::PendingV1;
        #[cfg(m37a_provision_cuts)]
        cut(selected, 1)?;
        account_admin::publish_provisioning(&store)?;
        #[cfg(m37a_provision_cuts)]
        cut(selected, 2)?;
        // Init owns the freshly published, protected inode. Keep it pinned
        // so the remaining checkpoints only journal the changed bytes.
        Some(abi::open(
            DATABASE,
            p::FS_NOFOLLOW | p::FS_REGULAR | p::FS_SYNC,
            p::FS_WRITE,
            None,
        )?)
    } else {
        // A witness from a previous boot uses the established replacement
        // path, including its protected ACL and reserved-name cleanup.
        None
    };

    let administrator = store
        .find(|entry| entry.id == account::ADMIN_ID)
        .ok_or(-74)?;
    let administrator_uuid = administrator.uuid;
    if administrator.home.is_none() {
        policy_absent()?;
        let mut administrator = administrator;
        #[cfg(m37a_provision_cuts)]
        if selected == Some(3) {
            qualify_reserved_record(&store, &administrator)?;
        }
        #[cfg(m37a_provision_cuts)]
        cut(selected, 3)?;
        administrator.home = Some(account_admin::provision(
            &administrator,
            Some(store.header.partition),
        )?);
        #[cfg(m37a_provision_cuts)]
        cut(selected, 4)?;
        store.validate_home(&administrator)?;
        // The checked store sorts the canonical reserved name ahead of every
        // ordinary name. Preserve all fields except the new home binding.
        store.records[0] = administrator.encode().map_err(login::invalid)?;
        #[cfg(m37a_provision_cuts)]
        cut(selected, 5)?;
        if let Some(file) = &witness {
            write_witness(file, account::HEADER_BYTES, &store.records[0])?;
        } else {
            account_admin::publish_provisioning(&store)?;
        }
        #[cfg(m37a_provision_cuts)]
        cut(selected, 6)?;
    } else {
        store.validate_home(&administrator)?;
    }

    let owner = store
        .find(|entry| entry.id == store.header.owner)
        .ok_or(-74)?;
    let policy = InitialPolicy::new(owner.uuid, administrator_uuid)?;
    let expected = &policy.bytes[..policy.len];
    match login::private_file(POLICY_PATH) {
        Err(-2) => {
            // Absence and publication are ordered by init's exclusive state
            // ownership. All other processes lack access to the state parent.
            #[cfg(m37a_provision_cuts)]
            cut(selected, 7)?;
            replace_policy(expected)?;
            #[cfg(m37a_provision_cuts)]
            cut(selected, 8)?;
        }
        Ok((file, metadata)) => {
            if metadata.bytes != expected.len() as u64 {
                return Err(-74);
            }
            let mut actual = [0; TEMPLATE_BYTES];
            login::read_exact(&file, 0, &mut actual[..expected.len()])?;
            if actual[..expected.len()] != *expected {
                return Err(-74);
            }
        }
        Err(error) => return Err(error),
    }
    status(login::control(p::LOGIN_CHECK_RUNAS_POLICY, 0))?;
    store.header.provisioning = Provisioning::ReadyV1;
    #[cfg(m37a_provision_cuts)]
    cut(selected, 9)?;
    if let Some(file) = &witness {
        let mut header = [0; account::HEADER_BYTES];
        write_witness(
            file,
            0,
            store.header.encode(&mut header).map_err(login::invalid)?,
        )?;
    } else {
        account_admin::publish_provisioning(&store)?;
    }
    #[cfg(m37a_provision_cuts)]
    cut(selected, 10)?;
    super::diag(format_args!("init: Administrator provisioning ready"));
    Ok(())
}

/// Read and validate the current ready policy. An error never reseeds it.
pub(super) fn read_policy() -> Result<()> {
    super::runas_format::validate(&mut policy_bytes()?)
}

/// Load private writable backing for the parser. The account worker owns
/// policy replacement and runs it separately from this read.
pub(super) fn policy_bytes() -> Result<Storage<u8>> {
    status(login::control(p::LOGIN_CHECK_RUNAS_POLICY, 0))?;
    let (file, metadata) = login::private_file(POLICY_PATH)?;
    let mut bytes = Storage::new();
    bytes.resize(
        usize::try_from(metadata.bytes).map_err(|_| -75)?,
        &mut Budget::default(),
    )?;
    login::read_exact(&file, 0, &mut bytes)?;
    Ok(bytes)
}

/// The caller holds the account service's sole policy mutation authority and
/// has validated the unchanged original bytes in a separate private copy.
pub(super) fn replace_policy(bytes: &[u8]) -> Result<()> {
    gultall_settings::replace_reserved_machine_file_with(
        STATE,
        POLICY,
        POLICY_STAGING,
        bytes,
        |descriptor| {
            let generation = status(p::runas_policy_update(p::RUNAS_POLICY_BEGIN, 0))?;
            // SAFETY: settings retains the descriptor and both counted paths.
            let result = status(unsafe { p::fs_rename((descriptor as *const _) as u64) });
            let outcome = if result.is_ok() {
                p::RUNAS_POLICY_COMMITTED
            } else {
                p::RUNAS_POLICY_UNCERTAIN
            };
            status(p::runas_policy_update(outcome, generation))?;
            result.map(|_| ())
        },
    )
}

fn policy_absent() -> Result<()> {
    match login::control(p::LOGIN_CHECK_RUNAS_POLICY, 0) {
        -2 => Ok(()),
        0 => Err(-17),
        error => Err(error),
    }
}

fn absent(path: &[u8]) -> Result<()> {
    match abi::open(path, p::FS_NOFOLLOW, p::FS_METADATA, None) {
        Err(-2) => Ok(()),
        Ok(_) => Err(-17),
        Err(error) => Err(error),
    }
}

struct Uuid([u8; 16]);

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

const TEMPLATE_BYTES: usize = 256;

struct InitialPolicy {
    // Fixed template with two UUID fields of 36 bytes each.
    bytes: [u8; TEMPLATE_BYTES],
    len: usize,
}

impl InitialPolicy {
    fn new(owner: [u8; 16], administrator: [u8; 16]) -> Result<Self> {
        let mut policy = Self {
            bytes: [0; TEMPLATE_BYTES],
            len: 0,
        };
        let (owner, target) = (Uuid(owner), Uuid(administrator));
        writeln!(
            policy,
            r#"{{"version":1,"rules":[{{"identity":"{owner}","target":"{target}","action":"*","require_direct_login":true,"authentication":"timeout","timeout_seconds":300}}]}}"#,
        )
        .map_err(|_| -75)?;
        Ok(policy)
    }
}

impl Write for InitialPolicy {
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
