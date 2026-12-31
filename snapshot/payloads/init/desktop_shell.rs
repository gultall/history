//! Init owns the private shell attachment endpoint and supervises each shell
//! incarnation. The public compositor binding never carries these grants.
use super::{Boot, Handle, Job, Result, abi, desktop, diag, login, p};
use crate::shell_protocol as wire;

pub(super) struct Service {
    admission: Handle,
    instance: Option<Instance>,
    retry_at: Option<u64>,
    retiring: bool,
}

struct Instance {
    commands: Handle,
    response: Handle,
    completion: Handle,
}

impl Drop for Instance {
    fn drop(&mut self) {
        desktop::shutdown(self.commands.0);
        desktop::shutdown(self.response.0);
    }
}

impl Service {
    pub fn new() -> Result<Self> {
        Ok(Self {
            admission: desktop::endpoint(1, desktop::HEADER, 1)?,
            instance: None,
            retry_at: Some(0),
            retiring: false,
        })
    }

    pub fn grant(&self) -> p::Attachment {
        p::Attachment {
            handle: self.admission.0,
            rights: p::RECEIVE,
        }
    }

    pub fn tick(
        &mut self,
        job: Option<&Job>,
        can_start: bool,
        boot: &Boot,
        login: Option<&login::Active>,
        now: u64,
    ) -> Result<()> {
        if let Some(instance) = &self.instance {
            if job.is_none() && !self.retiring {
                match p::service_terminate(instance.completion.0) {
                    0 | -116 => self.retiring = true,
                    error => return Err(error),
                }
            }
            let Some(exit) = abi::wait(&[instance.completion.0], Some(0))? else {
                return Ok(());
            };
            self.instance = None;
            if core::mem::take(&mut self.retiring) {
                self.retry_at = job.and_then(|job| super::supervisor::restart_delay(job, now));
            } else if let Some(job) = job {
                self.retry_at = super::supervisor::completion_policy(job, &exit, now);
            }
            diag(format_args!(
                "init: desktop shell retired pid={} kind={} status={}",
                exit.process_id, exit.kind, exit.status
            ));
        }
        let Some(job) = job else {
            return Ok(());
        };
        if !can_start || !self.retry_at.is_some_and(|deadline| now >= deadline) {
            return Ok(());
        }
        match self.start(job, boot, login) {
            Ok(instance) => {
                self.instance = Some(instance);
                Ok(())
            }
            Err(error) => {
                self.retry_at = super::supervisor::restart_delay(job, now);
                Err(error)
            }
        }
    }

    fn start(&self, job: &Job, boot: &Boot, login: Option<&login::Active>) -> Result<Instance> {
        let commands = desktop::endpoint(wire::CHANNEL_SLOTS, wire::PACKET_BYTES, 1)?;
        let response = desktop::endpoint(wire::CHANNEL_SLOTS, wire::PACKET_BYTES, 0)?;
        let response_sender = p::Attachment {
            handle: response.0,
            rights: p::SEND | p::SHUTDOWN,
        };
        desktop::send(
            commands.0,
            &desktop::header(wire::ATTACH, 0, 0),
            Some(&response_sender),
        )?;
        let attachment = p::Attachment {
            handle: commands.0,
            rights: p::RECEIVE,
        };
        let grants = [
            p::Attachment {
                handle: commands.0,
                rights: p::SEND,
            },
            p::Attachment {
                handle: response.0,
                rights: p::RECEIVE,
            },
            p::Attachment {
                handle: login.map_or(boot.session.0, |login| login.directory.0),
                rights: p::LOOKUP,
            },
        ];
        // Queue the server receive grant before launch. On failure shutting
        // down the endpoint lets the compositor retire the empty incarnation.
        desktop::send(
            self.admission.0,
            &desktop::header(wire::ATTACH, 0, 0),
            Some(&attachment),
        )?;
        let result = abi::spawn(
            login.map_or(&boot.environment, |login| &login.environment),
            job,
            job.config.args.len(),
            &grants,
            false,
            None,
            login.map(|login| login.session.0),
        );
        match result {
            Ok(completion) => Ok(Instance {
                commands,
                response,
                completion,
            }),
            Err(error) => {
                desktop::shutdown(commands.0);
                desktop::shutdown(response.0);
                Err(error)
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.instance = None;
        desktop::shutdown(self.admission.0);
    }
}
