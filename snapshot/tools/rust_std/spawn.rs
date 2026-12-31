// Gultall has no fork or in-place exec. mlibc copies all action data before
// returning and transfers only the descriptors in the final spawn plan.
impl Command {
    pub fn exec(&mut self, _: Stdio) -> io::Error {
        io::Error::UNSUPPORTED_PLATFORM
    }

    pub fn spawn(
        &mut self,
        default: Stdio,
        needs_stdin: bool,
    ) -> io::Result<(Process, StdioPipes)> {
        use crate::ffi::{CStr, CString, OsStr};
        use crate::os::unix::ffi::OsStrExt;
        use crate::ptr;
        use crate::sys::cvt_nz;

        let env = self.capture_env();
        if self.saw_nul() {
            return Err(ErrorKind::InvalidInput.into());
        }
        if self.get_uid().is_some()
            || self.get_gid().is_some()
            || self.get_groups().is_some()
            || self.get_pgroup().is_some()
            || self.get_chroot().is_some()
            || self.get_setsid()
            || !self.get_closures().is_empty()
        {
            return sys::unsupported();
        }
        let (ours, theirs) = self.setup_io(default, needs_stdin)?;
        let mut actions = mem::MaybeUninit::uninit();
        // SAFETY: init writes the action list on success. The guard owns it
        // until spawn returns, including on each early error.
        unsafe {
            cvt_nz(libc::posix_spawn_file_actions_init(actions.as_mut_ptr()))?;
        }
        // SAFETY: init succeeded above.
        let mut actions = mem::DropGuard::new(unsafe { actions.assume_init() }, |mut a| {
            // SAFETY: sole initialized owner.
            unsafe { libc::posix_spawn_file_actions_destroy(&mut a) };
        });
        for (dst, src) in [&theirs.stdin, &theirs.stdout, &theirs.stderr]
            .iter()
            .enumerate()
        {
            if let Some(fd) = src.fd() {
                // SAFETY: setup_io retains the source and duplicates aliases of 0..2.
                cvt_nz(unsafe {
                    libc::posix_spawn_file_actions_adddup2(&mut *actions, fd, dst as c_int)
                })?;
            }
        }
        if let Some(cwd) = self.get_cwd() {
            // SAFETY: cwd remains live for the call.
            cvt_nz(unsafe {
                libc::posix_spawn_file_actions_addchdir(&mut *actions, cwd.as_ptr())
            })?;
        }
        let _lock = sys::env::env_read_lock();
        let launch = |program: &CStr, search: bool| {
            let mut pid = 0;
            let spawn = if search {
                libc::posix_spawnp
            } else {
                libc::posix_spawn
            };
            // SAFETY: both vectors are NUL terminated and live through spawn.
            // The lock protects environ and spawnp's PATH lookup.
            unsafe {
                let envp = env
                    .as_ref()
                    .map_or_else(|| *sys::env::environ(), CStringArray::as_ptr);
                cvt_nz(spawn(
                    &mut pid,
                    program.as_ptr(),
                    &*actions,
                    ptr::null(),
                    self.get_argv().as_ptr().cast(),
                    envp.cast(),
                ))?;
                Ok::<_, Error>(Process::new(pid, -1))
            }
        };
        let program = self.get_program_cstr();
        if !self.program_is_path() && self.env_saw_path() {
            // spawnp searches the parent's PATH. Honor an explicit child PATH
            // without ever mutating the parent's environment.
            let path = env
                .as_ref()
                .and_then(|e| e.iter().find_map(|s| s.to_bytes().strip_prefix(b"PATH=")))
                .unwrap_or(b"/bin");
            let mut missing = Error::from_raw_os_error(libc::ENOENT);
            for dir in crate::env::split_paths(OsStr::from_bytes(path)) {
                let file = CString::new(dir.join(self.get_program()).as_os_str().as_bytes())?;
                match launch(&file, false) {
                    Ok(child) => return Ok((child, ours)),
                    Err(e) if matches!(e.raw_os_error(), Some(libc::ENOENT | libc::ENOTDIR)) => {}
                    Err(e) if e.kind() == ErrorKind::PermissionDenied => missing = e,
                    Err(e) => return Err(e),
                }
            }
            return Err(missing);
        }
        Ok((launch(program, !self.program_is_path())?, ours))
    }
}
