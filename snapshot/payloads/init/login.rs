//! Init alone opens the account store. The snapshot is immutable while the
//! greeter or boot decision uses it. The kernel rechecks the selected home
//! against the mounted volume when creating a login.
use super::password;
use super::{Budget, Handle, Job, Result, Storage, abi, account, p, status};

pub(super) struct Active {
    pub(super) runasd: Option<super::runasd::Service>,
    pub(super) accounts: Option<super::account_admin::Service>,
    _settings: Option<super::sign_in_settings::Service>,
    pub(super) session: Handle,
    pub(super) directory: Handle,
    pub(super) environment: p::Environment,
    pub(super) owner: [u8; 16],
}

pub(super) struct Policy {
    pub(super) managed: bool,
    pub(super) automatic: Option<Active>,
    pub(super) installed: bool,
}

impl Policy {
    pub(super) fn legacy() -> Self {
        Self {
            managed: false,
            automatic: None,
            installed: false,
        }
    }

    pub(super) fn boot(mode: &[u8], desktop_available: bool, broker: Option<&Job>) -> Self {
        let installed = mode == b"--installed";
        let live = mode == b"--live";
        // Qualification deliberately combines enrolled data and a live-image root.
        if !installed && !live && !cfg!(m32a_login_test) {
            return Self::legacy();
        }
        let store = super::account_admin::recover()
            .and_then(|()| {
                if installed && let Err(error) = super::runas_provision::recover() {
                    super::diag(format_args!(
                        "init: runas provisioning unavailable errno={error}"
                    ));
                }
                if installed && let Err(error) = super::runas_state_audit::fund() {
                    super::diag(format_args!(
                        "init: owner audit reserve unavailable errno={error}"
                    ));
                }
                Store::load()
            })
            .map_err(|error| {
                if error == -95 {
                    super::diag(format_args!("init: unsupported account format"));
                } else {
                    super::diag(format_args!(
                        "init: account store unavailable errno={error}"
                    ));
                }
            })
            .ok();
        let automatic = store
            .as_ref()
            .filter(|_| desktop_available)
            .and_then(|store| {
                match automatic(store, live && !cfg!(m32a_login_test), installed, broker) {
                    Ok(login) => login,
                    Err(error) => {
                        super::diag(format_args!(
                            "init: automatic login unavailable errno={error}"
                        ));
                        None
                    }
                }
            });
        Self {
            managed: installed || live,
            automatic,
            installed,
        }
    }
}

fn automatic(
    store: &Store,
    live: bool,
    installed: bool,
    broker: Option<&Job>,
) -> Result<Option<Active>> {
    #[cfg(m32a_login_test)]
    qualification(store)?;
    let selected = if live {
        store.find(|entry| {
            entry.enabled
                && !entry.must_change_password
                && entry.id == account::FIRST_ORDINARY_ID
                && entry.name == b"user"
        })
    } else {
        store.automatic()?
    };
    let Some(entry) = selected else {
        return Ok(None);
    };
    let active = admit(store, &entry, installed, broker)?;
    super::diag(format_args!(
        "init: automatic login admitted account={}",
        entry.id
    ));
    Ok(Some(active))
}

fn admit(
    store: &Store,
    entry: &account::Account<'_>,
    installed: bool,
    broker: Option<&Job>,
) -> Result<Active> {
    let environment = environment(entry)?;
    let session = store.create(entry)?;
    let activate = || {
        let tags = super::tags::Store::load(store)?;
        tags.prepare(session.0, entry.uuid)?;
        status(control(p::LOGIN_PUBLISH_TAGS, session.0))?;
        #[cfg(m37a_account_test)]
        if installed && entry.id == store.header.owner {
            qualify_reservation(store, session.0, &tags)?;
        }
        Handle::new(control(p::LOGIN_DIRECTORY, session.0))
    };
    let directory = match activate() {
        Ok(directory) => directory,
        Err(error) => {
            control(p::LOGIN_CLOSE, session.0);
            return Err(error);
        }
    };
    let settings = if installed {
        match super::sign_in_settings::Service::start(session.0, directory.0, false) {
            Ok(service) => Some(service),
            Err(error) => {
                super::diag(format_args!(
                    "init: automatic-login update unavailable errno={error}"
                ));
                None
            }
        }
    } else {
        None
    };
    let paired_live_data = !installed && control(p::LOGIN_CHECK_RUNAS_POLICY, 0) == 0;
    let accounts = match super::account_admin::Service::start(
        session.0,
        directory.0,
        installed,
        paired_live_data,
        &environment,
    ) {
        Ok(service) => Some(service),
        Err(error) => {
            super::diag(format_args!(
                "init: account updates unavailable errno={error}"
            ));
            None
        }
    };
    let runasd = if let Some(broker) = broker
        && (installed || paired_live_data)
    {
        super::runasd::Service::new(broker)
            .map_err(|error| super::diag(format_args!("init: runasd unavailable errno={error}")))
            .ok()
    } else {
        None
    };
    Ok(Active {
        runasd,
        accounts,
        _settings: settings,
        directory,
        session,
        environment,
        owner: entry.uuid,
    })
}

pub(super) struct AutomaticSettings {
    pub bytes: [u8; 128],
    pub size: usize,
}

pub(super) fn automatic_settings() -> Result<Option<AutomaticSettings>> {
    let (handle, stat) = match private_file(super::sign_in_settings::AUTOMATIC_PATH) {
        Ok(file) => file,
        Err(-2) => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut raw = AutomaticSettings {
        bytes: [0; 128],
        size: usize::try_from(stat.bytes).map_err(|_| -22)?,
    };
    read_exact(&handle, 0, raw.bytes.get_mut(..raw.size).ok_or(-22)?)?;
    Ok(Some(raw))
}

pub(super) fn automatic_eligible(entry: &account::Account<'_>) -> bool {
    entry.enabled
        && !entry.must_change_password
        && entry.id >= account::FIRST_ORDINARY_ID
        && entry.home.is_some()
}

pub(super) struct Store {
    pub(super) header: account::Header,
    pub(super) records: Storage<[u8; account::RECORD_BYTES]>,
}

pub(super) fn invalid(error: account::Error) -> i64 {
    match error {
        account::Error::Corrupt => -74,
        account::Error::Unsupported => -95,
    }
}

pub(super) fn read_exact(handle: &Handle, mut offset: usize, mut output: &mut [u8]) -> Result<()> {
    while !output.is_empty() {
        let n = abi::read(handle, offset, output)?;
        if n == 0 {
            return Err(-74);
        }
        offset = offset.checked_add(n).ok_or(-75)?;
        output = &mut output[n..];
    }
    Ok(())
}

pub(super) fn private_file(path: &[u8]) -> Result<(Handle, p::FsMetadata)> {
    let checked = abi::open(path, p::FS_NOFOLLOW, p::FS_METADATA, None)?;
    let checked = abi::stat(&checked)?;
    if checked.kind != 1 {
        return Err(-74);
    }
    let file = abi::open(path, 0, p::FS_READ | p::FS_METADATA, None)?;
    let state = abi::stat(&file)?;
    if (checked.instance, checked.inode) != (state.instance, state.inode) {
        return Err(-116);
    }
    Ok((file, state))
}

impl Store {
    pub(super) fn sender<'a>(&'a self, sender: &p::MessageSender) -> Result<account::Account<'a>> {
        if sender.process == 0 || sender.session == 0 || sender.effective == [0; 16] {
            return Err(-13);
        }
        self.find(|entry| u64::from(entry.id) == sender.account && entry.uuid == sender.effective)
            .ok_or(-13)
    }

    /// Return the credential UUID for an authenticated administrative caller.
    /// A delegated Administrator holds the kernel's effective identity even
    /// while its separate direct sign-in is disabled.
    pub(super) fn administrative_credential(&self, sender: &p::MessageSender) -> Result<[u8; 16]> {
        let caller = self.sender(sender)?;
        if sender.transition == 0
            && sender.origin == caller.uuid
            && caller.enabled
            && (caller.id == account::ADMIN_ID || caller.id == self.header.owner)
        {
            return Ok(caller.uuid);
        }
        if caller.id == account::ADMIN_ID
            && sender.transition != 0
            && self
                .find(|entry| entry.enabled && entry.uuid == sender.origin)
                .is_some()
        {
            return Ok(sender.origin);
        }
        Err(-13)
    }

    pub(super) fn ordinary_id(&self, name: &[u8]) -> Result<u32> {
        self.find(|entry| {
            entry.enabled && entry.id >= account::FIRST_ORDINARY_ID && entry.name == name
        })
        .map(|entry| entry.id)
        .ok_or(-2)
    }
    pub(super) fn load() -> Result<Self> {
        match private_file(super::account_admin::PENDING) {
            Err(-2) => Self::load_records(),
            Ok(_) => Err(-16),
            Err(error) => Err(error),
        }
    }

    pub(super) fn load_records() -> Result<Self> {
        let (handle, stat) = private_file(b"/data/state/accounts")?;
        let mut header = [0; account::HEADER_BYTES];
        read_exact(&handle, 0, &mut header)?;
        let header = account::Header::decode(&header, stat.bytes).map_err(invalid)?;
        let count = usize::try_from(header.count).map_err(|_| -75)?;
        let mut budget = Budget::default();
        let mut records = Storage::new();
        let mut ids = Storage::new();
        let mut uuids = Storage::new();
        records.reserve(count, &mut budget)?;
        ids.reserve(count, &mut budget)?;
        uuids.reserve(count, &mut budget)?;
        let mut previous = [0; account::NAME_BYTES];
        let mut previous_len = 0;
        let mut admin = false;
        let mut owner = false;
        for index in 0..count {
            let mut record = [0; account::RECORD_BYTES];
            read_exact(
                &handle,
                header.byte_len() + index * account::RECORD_BYTES,
                &mut record,
            )?;
            let entry = account::Account::decode(&record).map_err(invalid)?;
            if entry.name <= &previous[..previous_len] {
                return Err(-74);
            }
            previous_len = entry.name.len();
            previous[..previous_len].copy_from_slice(entry.name);
            if entry.id == account::ADMIN_ID {
                admin = true;
                if header.provisioning == account::Provisioning::ReadyV1 && entry.home.is_none() {
                    return Err(-74);
                }
            }
            owner |= entry.id == header.owner && entry.enabled;
            ids.push(entry.id, &mut budget)?;
            uuids.push(entry.uuid, &mut budget)?;
            records.push(record, &mut budget)?;
        }
        ids.sort_unstable();
        uuids.sort_unstable();
        if !admin
            || !owner
            || ids.windows(2).any(|pair| pair[0] == pair[1])
            || uuids.windows(2).any(|pair| pair[0] == pair[1])
        {
            return Err(-74);
        }
        Ok(Self { header, records })
    }

    pub(super) fn find(
        &self,
        predicate: impl Fn(&account::Account<'_>) -> bool,
    ) -> Option<account::Account<'_>> {
        self.records
            .iter()
            .map(|r| account::Account::decode(r).ok().unwrap())
            .find(predicate)
    }

    pub(super) fn configured_automatic_id(&self) -> Result<Option<u32>> {
        let Some(mut raw) = automatic_settings()? else {
            return Ok(None);
        };
        super::config::automatic_account(&mut raw.bytes[..raw.size]).map(Some)
    }

    pub(super) fn automatic(&self) -> Result<Option<account::Account<'_>>> {
        let Some(id) = self.configured_automatic_id()? else {
            return Ok(None);
        };
        Ok(self.find(|entry| entry.id == id && automatic_eligible(entry)))
    }

    /// Run on the authentication worker with an exclusively held attempt.
    /// Unknown and disabled logins still perform exactly one Argon2id call.
    pub(super) fn authenticate(
        &self,
        name: &[u8],
        input: &mut [u8],
    ) -> Result<Option<account::Account<'_>>> {
        self.authenticate_matching(|entry| entry.name == name, input)
    }

    pub(super) fn authenticate_uuid(
        &self,
        owner: [u8; 16],
        input: &mut [u8],
    ) -> Result<Option<account::Account<'_>>> {
        self.authenticate_matching(
            |entry| entry.uuid == owner && !entry.must_change_password,
            input,
        )
    }

    fn authenticate_matching(
        &self,
        matches: impl Fn(&account::Account<'_>) -> bool,
        input: &mut [u8],
    ) -> Result<Option<account::Account<'_>>> {
        let entry = self.find(|entry| entry.enabled && matches(entry));
        let Some(verifier) = entry.as_ref().and_then(|entry| entry.verifier.as_ref()) else {
            password::verify(input, b"gultall-dummy-v1", &[0; 32])?;
            return Ok(None);
        };
        if password::verify(input, verifier.salt, verifier.hash)? {
            Ok(entry)
        } else {
            Ok(None)
        }
    }

    pub(super) fn admit(&self, id: u32, installed: bool, broker: Option<&Job>) -> Result<Active> {
        let entry = self
            .find(|entry| entry.enabled && !entry.must_change_password && entry.id == id)
            .ok_or(-13)?;
        admit(self, &entry, installed, broker)
    }

    pub(super) fn create(&self, entry: &account::Account<'_>) -> Result<Handle> {
        if !entry.enabled {
            return Err(-13);
        }
        self.home_operation(entry, p::LOGIN_CREATE, 0)
            .and_then(|value| Handle::new(value as i64))
    }

    pub(super) fn validate_home(&self, entry: &account::Account<'_>) -> Result<()> {
        self.home_operation(entry, p::LOGIN_VALIDATE_HOME, 0)
            .map(|_| ())
    }

    fn home_operation(
        &self,
        entry: &account::Account<'_>,
        operation: u64,
        handle: u64,
    ) -> Result<u64> {
        let home = entry.home.as_ref().ok_or(-13)?;
        let desc = p::LoginCreateDesc {
            base: p::LoginDesc {
                size: size_of::<p::LoginCreateDesc>() as u64,
                version: 2,
                operation,
                handle,
                account: u64::from(entry.id),
                name: entry.name.as_ptr() as u64,
                name_bytes: entry.name.len() as u64,
                partition: self.header.partition,
                home_inode: u64::from(home.inode),
                home_generation: u64::from(home.generation),
                ..p::LoginDesc::default()
            },
            uuid: entry.uuid,
        };
        // SAFETY: the descriptor and retained account snapshot remain resident.
        status(unsafe { p::login_create(&desc) })
    }
}

#[cfg(m37a_account_test)]
fn qualify_reservation(store: &Store, session: u64, tags: &super::tags::Store) -> Result<()> {
    let target = store
        .find(|account| {
            account.enabled
                && account.id >= account::FIRST_ORDINARY_ID
                && account.id != store.header.owner
        })
        .ok_or(-2)?;
    let reserve = || {
        store
            .home_operation(&target, p::LOGIN_RESERVE_PRINCIPAL, session)
            .and_then(|handle| Handle::new(handle as i64))
    };
    let fence = || uuid_operation(session, target.uuid, p::LOGIN_BEGIN_ACCOUNT_RETIREMENT);
    let first = reserve()?;
    let second = reserve()?;
    tags.prepare(session, target.uuid)?;
    if tags.prepare(session, target.uuid) != Err(-16) || fence() != Err(-16) {
        return Err(-5);
    }
    uuid_operation(session, target.uuid, p::LOGIN_PUBLISH_TAGS)?;
    drop(first);
    if fence() != Err(-16) {
        return Err(-5);
    }
    drop(second);
    fence()?;
    if !matches!(reserve(), Err(-2)) {
        return Err(-5);
    }
    uuid_operation(session, target.uuid, p::LOGIN_ABORT_ACCOUNT_RETIREMENT)?;
    drop(reserve()?);
    super::diag(format_args!(
        "M37a pending account reservations and retirement fence PASS"
    ));
    Ok(())
}

#[cfg(m37a_account_test)]
pub(super) fn qualify_launch_context(handle: u64, sender: &p::MessageSender) -> Result<()> {
    let mut partition = [0; 16];
    partition[..8].copy_from_slice(&sender.terminal.to_le_bytes());
    let mut result = p::LoginLaunchContext::default();
    let mut desc = p::LoginDesc {
        size: size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation: p::LOGIN_LAUNCH_CONTEXT,
        handle,
        account: sender.process,
        home_generation: sender.session,
        partition,
        name: &mut result as *mut _ as u64,
        name_bytes: size_of::<p::LoginLaunchContext>() as u64,
        ..p::LoginDesc::default()
    };
    // SAFETY: both the fixed descriptor and exclusive result stay resident.
    status(unsafe { p::login_control(&desc) })?;
    let before = result;
    if sender.terminal == 0 || before.job_generation == 0 || before.terminal_verification == 0 {
        return Err(-74);
    }

    desc.partition[0] ^= 1;
    // SAFETY: the fixed descriptor and output stay resident.
    if unsafe { p::login_control(&desc) } != -116 {
        return Err(-5);
    }
    desc.partition = partition;
    desc.operation = p::LOGIN_FORGET_VERIFICATION;
    desc.name = 0;
    desc.name_bytes = 0;
    // SAFETY: a forget request has no output and the descriptor stays readable.
    status(unsafe { p::login_control(&desc) })?;

    desc.operation = p::LOGIN_LAUNCH_CONTEXT;
    let mut after = p::LoginLaunchContext::default();
    desc.name = &mut after as *mut _ as u64;
    desc.name_bytes = size_of::<p::LoginLaunchContext>() as u64;
    // SAFETY: the fixed descriptor and exclusive result stay resident.
    status(unsafe { p::login_control(&desc) })?;
    if after.verification != before.verification
        || after.job_generation != before.job_generation
        || after.terminal_verification != before.terminal_verification.checked_add(1).ok_or(-75)?
    {
        return Err(-5);
    }
    super::diag(format_args!(
        "M37a launch context PASS session_epoch={} terminal={} terminal_epoch={} job_epoch={}",
        after.verification, sender.terminal, after.terminal_verification, after.job_generation
    ));
    Ok(())
}

#[cfg(m37a_executable_test)]
pub(super) fn qualify_executable(
    store: &Store,
    handle: u64,
    sender: &p::MessageSender,
) -> Result<()> {
    use p::{LOGIN_CAPTURE_EXECUTABLE, LOGIN_RESERVE_PRINCIPAL, LOGIN_REVALIDATE_EXECUTABLE};

    let account = store
        .find(|entry| entry.id == account::ADMIN_ID)
        .ok_or(-74)?;
    let target =
        Handle::new(store.home_operation(&account, LOGIN_RESERVE_PRINCIPAL, handle)? as i64)?;
    let capture = |path: &[u8], protected: bool| {
        let mut partition = [0; 16];
        partition[..8].copy_from_slice(&target.0.to_le_bytes());
        partition[8] = u8::from(protected);
        let desc = p::LoginDesc {
            size: size_of::<p::LoginDesc>() as u64,
            version: 1,
            operation: LOGIN_CAPTURE_EXECUTABLE,
            handle,
            account: sender.process,
            name: path.as_ptr() as u64,
            name_bytes: path.len() as u64,
            partition,
            home_generation: sender.session,
            ..p::LoginDesc::default()
        };
        // SAFETY: the descriptor and counted pathname stay readable through return.
        Handle::new(unsafe { p::login_control(&desc) })
    };
    let check =
        |witness: &Handle| status(control(LOGIN_REVALIDATE_EXECUTABLE, witness.0)).map(|_| ());
    let check_location = |witness: &Handle, expected: &[u8]| {
        let mut buffer = [0xa5; 64];
        let length = expected.len();
        if p::runas_executable_location(witness.0, &mut []) != length as i64
            || p::runas_executable_location(witness.0, &mut buffer[..length - 1]) != -34
            || buffer != [0xa5; 64]
            || p::runas_executable_location(witness.0, &mut buffer) != length as i64
            || &buffer[..length] != expected
            || buffer[length] != 0xa5
        {
            return Err(-5);
        }
        Ok(())
    };

    check(&capture(b"/bin/true", true)?)?;
    const ALIAS: &[u8] = b"m37-witness-link";
    const ABSOLUTE_ALIAS: &[u8] = b"/home/root/m37-witness-link";
    let alias = capture(ALIAS, false)?;
    check(&alias)?;
    check_location(&alias, b"/bin/true")?;
    if !matches!(capture(ABSOLUTE_ALIAS, true), Err(-13)) {
        return Err(-5);
    }
    qualify_replace(b"/home/root/m37-witness-link-next", ABSOLUTE_ALIAS)?;
    if check(&alias) != Err(-116) {
        return Err(-5);
    }

    const PROGRAM: &[u8] = b"/data/etc/m37-witness-program";
    const REPLACEMENT: &[u8] = b"/data/etc/m37-witness-replacement";
    const SCRIPT: &[u8] = b"/data/etc/m37-witness-script";
    let executable = capture(PROGRAM, true)?;
    let script = capture(SCRIPT, true)?;
    check(&executable)?;
    check(&script)?;
    check_location(&script, SCRIPT)?;

    let file = abi::open(PROGRAM, 0, p::FS_WRITE, None)?;
    for byte in [0u8, 0x7f] {
        let desc = p::FsIoDesc {
            size: size_of::<p::FsIoDesc>() as u64,
            version: 1,
            flags: 0,
            handle: file.0,
            buffer: (&byte as *const u8) as u64,
            bytes: 1,
            offset: 0,
        };
        // SAFETY: the descriptor and single byte are resident and immutable.
        if unsafe { p::fs_write((&desc as *const _) as u64) } != 1 {
            return Err(-5);
        }
        if byte == 0 && (check(&executable) != Err(-116) || check(&script) != Err(-116)) {
            return Err(-5);
        }
    }
    check(&executable)?;
    check(&script)?;
    qualify_replace(REPLACEMENT, PROGRAM)?;
    if check(&executable) != Err(-116) || check(&script) != Err(-116) {
        return Err(-5);
    }
    super::diag(format_args!(
        "M37a executable witness and protected pathway PASS"
    ));
    Ok(())
}

#[cfg(any(m37a_executable_test, m37a_broker_test))]
fn qualify_replace(source: &[u8], destination: &[u8]) -> Result<()> {
    let desc = p::FsRenameDesc {
        size: size_of::<p::FsRenameDesc>() as u64,
        version: 1,
        flags: 0,
        old_path: source.as_ptr() as u64,
        old_path_bytes: source.len() as u64,
        new_path: destination.as_ptr() as u64,
        new_path_bytes: destination.len() as u64,
    };
    // SAFETY: both counted paths and the descriptor stay resident through return.
    status(unsafe { p::fs_rename((&desc as *const _) as u64) }).map(|_| ())
}

#[cfg(m37a_broker_test)]
pub(super) fn qualify_broker(
    store: &Store,
    session: u64,
    sender: &p::MessageSender,
    editor: bool,
) -> Result<[u8; 16]> {
    use super::runas_format::{Authentication, Request, authorization};

    if store.header.provisioning != account::Provisioning::ReadyV1 {
        return Err(-13);
    }
    let target = store
        .find(|entry| entry.id == account::ADMIN_ID)
        .ok_or(-74)?;
    let reserved =
        Handle::new(store.home_operation(&target, p::LOGIN_RESERVE_PRINCIPAL, session)? as i64)?;
    let mut context = p::LoginLaunchContext::default();
    let mut partition = [0; 16];
    partition[..8].copy_from_slice(&sender.terminal.to_le_bytes());
    let selector = p::LoginDesc {
        size: size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation: p::LOGIN_LAUNCH_CONTEXT,
        handle: session,
        account: sender.process,
        name: (&mut context as *mut p::LoginLaunchContext) as u64,
        name_bytes: size_of::<p::LoginLaunchContext>() as u64,
        partition,
        home_generation: sender.session,
        ..p::LoginDesc::default()
    };
    // SAFETY: descriptor and writable context stay resident for this call.
    status(unsafe { p::login_control(&selector) })?;
    let path = if editor {
        b"/bin/editor".as_slice()
    } else {
        b"/data/etc/m37-broker-write".as_slice()
    };
    let mut partition = [0; 16];
    partition[..8].copy_from_slice(&reserved.0.to_le_bytes());
    partition[8] = 1;
    let capture = p::LoginDesc {
        operation: p::LOGIN_CAPTURE_EXECUTABLE,
        name: path.as_ptr() as u64,
        name_bytes: path.len() as u64,
        partition,
        ..selector
    };
    let argument = |bytes: &[u8]| p::Arg {
        address: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    };
    let env = environment(&target)?;
    let native_cases: &[(u32, &[u8], i64)] = &[
        (0, b"m37-broker-expired", -110),
        (1, b"m37-broker-stale", -125),
        (2, b"m37-broker-replaced", -116),
        (3, b"m37-broker-script", -116),
        (5, b"m37-broker-policy-pending", -116),
        (6, b"m37-broker-policy-stale", -116),
        (7, b"m37-broker-policy-uncertain", -116),
        (8, b"m37-broker-tags-pending", -116),
        (9, b"m37-broker-file-rewritten", -116),
        (4, b"m37-broker-proof", 0),
    ];
    let cases = if editor {
        &[(4, b"".as_slice(), 0)][..]
    } else {
        native_cases
    };
    let (completion, child) = env.with_spawn_args(|entries| {
        for &(case, name, expected) in cases {
            let executable = if case == 3 {
                b"/data/etc/m37-broker-script".as_slice()
            } else {
                path
            };
            let capture = p::LoginDesc {
                name: executable.as_ptr() as u64,
                name_bytes: executable.len() as u64,
                ..capture
            };
            // SAFETY: capture uses only the immutable selector and pathname.
            let witness = Handle::new(unsafe { p::login_control(&capture) })?;
            if p::login_broker_test_published(witness.0) != -2 {
                return Err(-5);
            }
            let request = Request {
                caller: sender.effective,
                target: target.uuid,
                direct: sender.effective == sender.origin && sender.transition == 0,
                protected_path: Some(executable),
            };
            let policy_generation = status(p::runas_policy_update(p::RUNAS_POLICY_GENERATION, 0))?;
            if authorization(&mut super::runas_provision::policy_bytes()?, &request)?
                != Some(Authentication::Never)
            {
                return Err(-13);
            }
            if case == 2 {
                qualify_replace(b"/data/etc/m37-broker-replacement", path)?;
            } else if case == 3 {
                qualify_replace(b"/data/etc/m37-broker-script-replacement", executable)?;
            }
            let write_args = [argument(b"write"), argument(name), argument(b"brokered")];
            let editor_args = [argument(b"editor")];
            let arguments = if editor {
                editor_args.as_slice()
            } else {
                write_args.as_slice()
            };
            let select = p::LoginBrokerTestDesc {
                size: size_of::<p::LoginBrokerTestDesc>() as u64,
                version: 3,
                flags: if case == 9 {
                    p::LOGIN_BROKER_TEST_REWRITE
                } else {
                    0
                },
                operation: p::LOGIN_BROKER_TEST_SPAWN,
                witness: witness.0,
                terminal: sender.terminal,
                session_epoch: context.verification + u64::from(case == 1),
                terminal_epoch: context.terminal_verification,
                job_epoch: context.job_generation,
                deadline: p::monotonic_time() + if case == 0 { 0 } else { 5_000_000_000 },
                arguments: arguments.as_ptr() as u64,
                argument_count: arguments.len() as u64,
                environment: entries.as_ptr() as u64,
                environment_count: entries.len() as u64,
                policy_generation,
            };
            let pending = match case {
                5 => Some(status(p::runas_policy_update(p::RUNAS_POLICY_BEGIN, 0))?),
                6 => {
                    super::runas_provision::replace_policy(
                        &super::runas_provision::policy_bytes()?
                    )?;
                    None
                }
                7 => {
                    let generation = status(p::runas_policy_update(p::RUNAS_POLICY_BEGIN, 0))?;
                    status(p::runas_policy_update(
                        p::RUNAS_POLICY_UNCERTAIN,
                        generation,
                    ))?;
                    None
                }
                _ => None,
            };
            let tags = if case == 8 {
                Some(status(p::runas_tag_update(session, p::RUNAS_TAG_BEGIN, 0))?)
            } else {
                None
            };
            // SAFETY: the descriptor and private argv/env arrays remain live.
            let result = unsafe { p::login_broker_test_spawn(&select) };
            if let Some(generation) = tags {
                status(p::runas_tag_update(
                    session,
                    p::RUNAS_TAG_FINISH,
                    generation,
                ))?;
            }
            if let Some(generation) = pending {
                status(p::runas_policy_update(
                    p::RUNAS_POLICY_COMMITTED,
                    generation,
                ))?;
            }
            if case == 7 {
                super::runas_provision::replace_policy(&super::runas_provision::policy_bytes()?)?;
            }
            // SAFETY: the retry uses the same resident descriptor and buffers.
            if unsafe { p::login_broker_test_spawn(&select) } != -16 {
                return Err(-5);
            }
            let published = p::login_broker_test_published(witness.0);
            if expected == 0 {
                return Ok((status(result)?, status(published)?));
            }
            if result != expected || published != -2 {
                return Err(-5);
            }
        }
        Err(-5)
    })?;
    let mut response = [0; 16];
    response[..8].copy_from_slice(&completion.to_le_bytes());
    response[8..].copy_from_slice(&child.to_le_bytes());
    super::diag(format_args!(
        "{}",
        if editor {
            "M37a bootstrap Editor publication PASS"
        } else {
            "M37a bootstrap native publication and one-use admission PASS"
        }
    ));
    Ok(response)
}

/// Revalidate the kernel sender identity from an earlier receive.
pub(super) fn check_sender(handle: u64, sender: &p::MessageSender) -> Result<()> {
    let desc = p::LoginDesc {
        size: size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation: p::LOGIN_CHECK_SENDER,
        handle,
        account: sender.process,
        home_generation: sender.session,
        ..p::LoginDesc::default()
    };
    // SAFETY: the descriptor contains only immediate values and stays readable.
    status(unsafe { p::login_control(&desc) }).map(|_| ())
}

/// Pass an account UUID in the fixed v1 partition field for a UUID-selected
/// account operation. The syscall consumes no user buffers.
pub(super) fn uuid_operation(handle: u64, uuid: [u8; 16], operation: u64) -> Result<()> {
    let desc = p::LoginDesc {
        size: size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation,
        handle,
        partition: uuid,
        ..p::LoginDesc::default()
    };
    // SAFETY: the immediate-only descriptor remains readable through return.
    status(unsafe { p::login_control(&desc) }).map(|_| ())
}

pub(super) fn control(operation: u64, handle: u64) -> i64 {
    let desc = p::LoginDesc {
        size: size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation,
        handle,
        ..p::LoginDesc::default()
    };
    // SAFETY: these operations have no user pointer besides the descriptor.
    unsafe { p::login_control(&desc) }
}

pub(super) fn environment(entry: &account::Account<'_>) -> Result<p::Environment> {
    let mut env = p::Environment::new();
    let mut home = [0; 6 + account::NAME_BYTES];
    home[..6].copy_from_slice(b"/home/");
    home[6..6 + entry.name.len()].copy_from_slice(entry.name);
    env.set(b"HOME", &home[..6 + entry.name.len()])?;
    env.set(b"USER", entry.name)?;
    env.set(b"LOGNAME", entry.name)?;
    env.set(b"PATH", b"/bin:/usr/local/bin")?;
    Ok(env)
}

#[cfg(m32a_login_test)]
super::desktop::entry!(test_worker_start, test_worker);

#[cfg(m32a_login_test)]
extern "C" fn test_worker(pointer: u64) -> ! {
    // SAFETY: the caller retains the immutable store until join.
    let store = unsafe { &*(pointer as *const Store) };
    let mut good = *b"Fixture 1!";
    let mut bad = good;
    bad[0] ^= 1;
    let status = if matches!(store.authenticate(b"root", &mut good), Ok(Some(_)))
        && matches!(store.authenticate(b"root", &mut bad), Ok(None))
        && matches!(store.authenticate(b"Administrator", &mut good), Ok(None))
        && matches!(store.authenticate(b"missing", &mut bad), Ok(None))
        && good.iter().chain(bad.iter()).all(|&byte| byte == 0)
    {
        0
    } else {
        1
    };
    // SAFETY: no live resources owned by this worker at exit.
    unsafe { p::thread_exit(status) }
}

#[cfg(m32a_login_test)]
fn qualification(store: &Store) -> Result<()> {
    use super::{desktop, status};
    let worker =
        desktop::thread_with_stack(test_worker_start, store as *const _ as u64, 64 * 1024)?;
    // SAFETY: the worker handle is owned and the store is retained through join.
    if status(unsafe { p::thread_join(worker.0) })? != 0 {
        return Err(-13);
    }
    run_login_probe(store, b"root", &[])?;
    super::diag(format_args!(
        "M32a native login authentication and descendant retirement PASS"
    ));
    qualify_file_binding(store)?;
    super::diag(format_args!(
        "M32a native file acquisition and cross-account access PASS"
    ));
    Ok(())
}

#[cfg(m32a_login_test)]
fn qualify_file_binding(store: &Store) -> Result<()> {
    use super::status;

    fn chdir(path: &[u8]) -> Result<()> {
        let desc = p::FsPathDesc {
            size: size_of::<p::FsPathDesc>() as u64,
            version: 1,
            flags: 0,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
        };
        // SAFETY: the descriptor and path are readable for the call.
        status(unsafe { p::fs_chdir(&desc as *const _ as u64) }).map(drop)
    }

    fn rename(from: &[u8], to: &[u8]) -> Result<()> {
        let desc = p::FsRenameDesc {
            size: size_of::<p::FsRenameDesc>() as u64,
            version: 1,
            flags: p::FS_RENAME_SOURCE_DIRECTORY,
            old_path: from.as_ptr() as u64,
            old_path_bytes: from.len() as u64,
            new_path: to.as_ptr() as u64,
            new_path_bytes: to.len() as u64,
        };
        // SAFETY: the descriptor and both paths are readable for the call.
        status(unsafe { p::fs_rename(&desc as *const _ as u64) }).map(drop)
    }

    fn create_fixture_file(path: &[u8]) -> Result<Handle> {
        // Alice must have the inode rights for every transferred file. The
        // acquired home binding alone must distinguish the denied handles.
        const FILE_RIGHTS: u8 = 0b1011; // Native ACL read, write and metadata.
        let policy = [FILE_RIGHTS, FILE_RIGHTS, 0, 0];
        let desc = p::FsOpenAclDesc {
            base: p::FsOpenDesc {
                size: size_of::<p::FsOpenAclDesc>() as u64,
                version: 3,
                flags: p::FS_CREATE,
                path: path.as_ptr() as u64,
                path_bytes: path.len() as u64,
                rights: RIGHTS,
            },
            authority: 0,
            policy: policy.as_ptr() as u64,
            policy_bytes: policy.len() as u64,
        };
        // SAFETY: the descriptor, path and policy are readable through return.
        Handle::new(unsafe { p::fs_open_acl(&desc) })
    }

    const OUTSIDE: &[u8] = b"/data/shared/m32a-open";
    const OUTSIDE_CHILD: &[u8] = b"/data/shared/m32a-open/child";
    const INSIDE: &[u8] = b"/home/root/m32a-open";
    const INSIDE_CHILD: &[u8] = b"/home/root/m32a-open/child";
    const RIGHTS: u64 = p::FS_READ | p::FS_WRITE | p::FS_METADATA | p::FS_TRUNCATE;

    status(abi::change_path(OUTSIDE, 0, true))?;
    status(abi::change_path(OUTSIDE_CHILD, 0, true))?;
    chdir(OUTSIDE_CHILD)?;
    let before_move = create_fixture_file(b"item")?;

    rename(OUTSIDE, INSIDE)?;
    let relative_open = abi::open(b"item", 0, RIGHTS, None)?;
    let absolute_open = abi::open(b"/home/root/m32a-open/child/item", 0, RIGHTS, None)?;
    let relative_create = create_fixture_file(b"relative")?;
    let absolute_create = create_fixture_file(b"/home/root/m32a-open/child/absolute")?;
    let expected = abi::stat(&before_move)?;
    for file in [&relative_open, &absolute_open] {
        let actual = abi::stat(file)?;
        if (actual.instance, actual.inode) != (expected.instance, expected.inode) {
            return Err(-5);
        }
    }

    chdir(INSIDE_CHILD)?;
    rename(INSIDE, OUTSIDE)?;
    let after_move_out = abi::open(b"item", 0, RIGHTS, None)?;
    for name in [b"item".as_slice(), b"relative", b"absolute"] {
        status(abi::change_path(name, 0, false))?;
    }
    chdir(b"/")?;
    for directory in [OUTSIDE_CHILD, OUTSIDE] {
        status(abi::change_path(directory, p::FS_REMOVE_DIRECTORY, false))?;
    }
    let files = [
        before_move,
        relative_open,
        absolute_open,
        relative_create,
        absolute_create,
        after_move_out,
    ];
    let grants = files.each_ref().map(|file| p::Attachment {
        handle: file.0,
        rights: RIGHTS,
    });
    run_login_probe(store, b"alice", &grants)
}

#[cfg(m32a_login_test)]
fn run_login_probe(store: &Store, name: &[u8], grants: &[p::Attachment]) -> Result<()> {
    use super::{desktop, status};
    let entry = store.find(|entry| entry.name == name).ok_or(-2)?;
    let login = store.create(&entry)?;
    let result = (|| {
        let path = b"/tests/login_probe";
        let claimed_name = b"shutdown";
        let arguments = [p::Arg {
            address: claimed_name.as_ptr() as u64,
            bytes: claimed_name.len() as u64,
        }];
        let d = p::SpawnLoginDesc {
            base: p::SpawnStreamsDesc {
                base: p::SpawnConsoleDesc {
                    base: p::SpawnEnvironmentDesc {
                        size: size_of::<p::SpawnLoginDesc>() as u64,
                        version: 5,
                        flags: 0,
                        path: path.as_ptr() as u64,
                        path_bytes: path.len() as u64,
                        arguments: arguments.as_ptr() as u64,
                        argument_count: 1,
                        grants: grants.as_ptr() as u64,
                        grant_count: grants.len() as u64,
                        environment: 0,
                        environment_count: 0,
                    },
                    foreground: 0,
                    console_rights: 0,
                    output_grant: 0,
                    input_authority: 0,
                    input_profile: 0,
                },
                stdin_handle: 0,
                stdout_handle: 0,
                stderr_handle: 0,
            },
            session: login.0,
        };
        // SAFETY: path, arguments and grant are retained until each call returns.
        let probe = Handle::new(unsafe { p::process_spawn(&d as *const _ as u64) })?;
        let result =
            abi::wait(&[probe.0], Some(p::monotonic_time() + 5_000_000_000))?.ok_or(-110)?;
        if result.kind != p::PROCESS_EXITED {
            return Err(-5);
        }
        if result.status != 0 {
            return Err(-(result.status as i64));
        }
        status(control(p::LOGIN_CLOSE, login.0))?;
        // SAFETY: same live descriptor, deliberately using a closed session.
        if unsafe { p::process_spawn(&d as *const _ as u64) } != -125 {
            return Err(-5);
        }
        let until = p::monotonic_time() + 5_000_000_000;
        while status(control(p::LOGIN_STATUS, login.0))? != 2 {
            if p::monotonic_time() >= until {
                return Err(-110);
            }
            desktop::sleep(10_000_000)?;
        }
        Ok(())
    })();
    control(p::LOGIN_CLOSE, login.0);
    if let Err(error) = result {
        super::diag(format_args!(
            "M32a native probe account={} errno={error}",
            entry.id
        ));
    }
    result
}
