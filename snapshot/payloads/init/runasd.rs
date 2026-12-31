//! Startup and retirement of the installed login's separate broker.

use super::{Handle, Job, Result, abi, desktop, login, p, runas_prompt};
use core::mem::size_of;

const NAME: &[u8] = b"runas";

pub(super) struct Service {
    instance: Option<Instance>,
    prompts: Handle,
    comparisons: Handle,
    retry: Option<u64>,
    launched: bool,
    policy: super::config::Policy,
}

struct Instance {
    endpoint: Handle,
    process: Handle,
    binding: Option<Handle>,
}

impl Service {
    pub(super) fn new(job: &Job) -> Result<Self> {
        Ok(Self {
            instance: None,
            prompts: desktop::endpoint(1, runas_prompt::REQUEST_BYTES, 1)?,
            comparisons: desktop::endpoint(1, runas_prompt::REPLY_BYTES, 0)?,
            retry: Some(0),
            launched: false,
            policy: job.config.policy,
        })
    }

    pub(super) fn prompt_channels(&self) -> [u64; 2] {
        [self.prompts.0, self.comparisons.0]
    }

    pub(super) fn completion(&self) -> Option<u64> {
        self.instance.as_ref().map(|instance| instance.process.0)
    }

    pub(super) fn supervise(
        &mut self,
        job: Option<&Job>,
        can_start: bool,
        session: u64,
        directory: u64,
        now: u64,
    ) -> Option<u64> {
        let Some(job) = job else {
            if self.instance.take().is_some() {
                self.retry = (self.policy == super::config::Policy::Respawn).then_some(now);
            }
            return None;
        };
        if let Some(process) = self.completion() {
            let Ok(Some(exit)) = abi::wait(&[process], Some(now)) else {
                return None;
            };
            self.instance = None;
            // Advance the revocation epoch before a replacement can accept
            // any work. A concurrent credential writer has already done so.
            match login::control(p::LOGIN_RUNAS_CREDENTIALS_BEGIN, session) {
                -16 => {}
                0 if login::control(p::LOGIN_RUNAS_CREDENTIALS_END, session) == 0 => {}
                _ => {
                    self.retry = None;
                    return None;
                }
            }
            self.retry = super::supervisor::completion_policy(job, &exit, now);
        }
        let deadline = self.retry.filter(|_| can_start)?;
        if now < deadline {
            return Some(deadline);
        }
        match Instance::start(job, session, directory, self.prompts.0, self.comparisons.0) {
            Ok(instance) => {
                self.instance = Some(instance);
                if core::mem::replace(&mut self.launched, true) {
                    super::diag(format_args!("init: restarted runasd"));
                } else {
                    super::diag(format_args!("init: started runasd"));
                }
                None
            }
            Err(error) => {
                super::diag(format_args!("init: runasd restart errno={error}"));
                self.retry = super::supervisor::restart_delay(job, now);
                self.retry
            }
        }
    }
}

impl Instance {
    fn start(
        job: &Job,
        session: u64,
        directory: u64,
        prompts: u64,
        comparisons: u64,
    ) -> Result<Self> {
        let role = abi::service_role(job).ok_or(-13)?;
        if role != p::SERVICE_RUNAS_BROKER {
            return Err(-13);
        }
        let receive = Handle::new(login::control(p::LOGIN_RUNAS_ENDPOINT, session))?;
        let endpoint = Handle::new(login::control(p::LOGIN_RUNAS_CONTROL, receive.0))?;
        // Qualification routes only the broker's diagnostic output to the
        // console. The implicit output grant does not appear in Startup.
        #[cfg(m38c_lifecycle_test)]
        let output = super::status(abi::console(14, 0, 0, 0))?;
        let grant = [
            p::Attachment {
                handle: receive.0,
                rights: p::RECEIVE,
            },
            p::Attachment {
                handle: prompts,
                rights: p::SEND,
            },
            p::Attachment {
                handle: comparisons,
                rights: p::RECEIVE,
            },
            #[cfg(m38c_lifecycle_test)]
            p::Attachment {
                handle: output,
                rights: p::CONSOLE_WRITE | p::CONSOLE_QUERY | p::CONSOLE_PRESENT,
            },
        ];
        let path = job.path();
        let descriptor = p::SpawnStreamsDesc {
            base: p::SpawnConsoleDesc {
                base: p::SpawnEnvironmentDesc {
                    size: size_of::<p::SpawnStreamsDesc>() as u64,
                    version: 4,
                    flags: 0,
                    path: path.as_ptr() as u64,
                    path_bytes: path.len() as u64,
                    arguments: job.config.args.as_ptr() as u64,
                    argument_count: job.config.args.len() as u64,
                    grants: grant.as_ptr() as u64,
                    grant_count: grant.len() as u64,
                    environment: 0,
                    environment_count: 0,
                },
                foreground: 0,
                console_rights: 0,
                output_grant: if cfg!(m38c_lifecycle_test) {
                    grant.len() as u64
                } else {
                    0
                },
                input_authority: 0,
                input_profile: 0,
            },
            stdin_handle: 0,
            stdout_handle: 0,
            stderr_handle: 0,
        };
        // SAFETY: descriptor, counted grants and fixed system path are resident.
        let process = unsafe { abi::spawn_service(descriptor, 0, role) }?;
        drop(receive);
        let mut service = Self {
            endpoint,
            process,
            binding: None,
        };
        let publication = p::PublishDesc {
            size: size_of::<p::PublishDesc>() as u64,
            version: 1,
            flags: 0,
            directory,
            name: NAME.as_ptr() as u64,
            name_bytes: NAME.len() as u64,
            object: service.endpoint.0,
            rights: p::SEND,
        };
        // SAFETY: publication borrows only the resident descriptor and name.
        service.binding = Some(Handle::new(unsafe {
            p::object_publish((&publication as *const _) as u64)
        })?);
        Ok(service)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        desktop::shutdown(self.endpoint.0);
        if let Some(binding) = self.binding.take() {
            // SAFETY: this retained handle identifies exactly our publication.
            unsafe { p::object_unlink(binding.0) };
        }
        if let Err(error) = super::status(p::service_terminate(self.process.0))
            && error != -116
        {
            super::diag(format_args!(
                "init: runasd retirement request errno={error}"
            ));
            return;
        }
        if let Err(error) = abi::wait(&[self.process.0], None) {
            super::diag(format_args!("init: runasd retirement wait errno={error}"));
        }
    }
}
