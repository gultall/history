//! A private shell invocation holds the existing job lease while its peer
//! stages run concurrently. Stage processes inherit that job at publication.
use super::{
    Buffer, Handle, Result, copy, digits, extend,
    language::Operator,
    open, push, report, reserve,
    session::{EvalError, console, exit_status, spawn_external, wait_completion},
};
use gultall_syscall as p;

pub(super) const SHELL: &[u8] = b"/bin/shell";
const RUN: &[u8] = b"--run-pipeline";

pub(super) struct Stage {
    pub args: Buffer<Buffer<u8>>,
    pub path: Option<Buffer<u8>>,
    assignments: Buffer<Buffer<u8>>,
    redirects: Buffer<(Operator, Buffer<u8>)>,
}

impl Stage {
    pub fn new() -> Self {
        Self {
            args: Buffer::new(),
            path: None,
            assignments: Buffer::new(),
            redirects: Buffer::new(),
        }
    }

    pub fn assign(&mut self, name: &[u8], value: &[u8]) -> Result<()> {
        let mut entry = copy(name)?;
        push(&mut entry, b'=')?;
        extend(&mut entry, value)?;
        push(&mut self.assignments, entry)
    }

    pub fn redirect(&mut self, op: Operator, path: Buffer<u8>) -> Result<()> {
        push(&mut self.redirects, (op, path))
    }
}

pub(super) struct Plan<'a> {
    stages: &'a [Stage],
    headers: Buffer<Buffer<u8>>,
}

pub(super) fn arg(bytes: &[u8]) -> p::Arg {
    p::Arg {
        address: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    }
}

impl<'a> Plan<'a> {
    pub fn new(stages: &'a [Stage]) -> Result<Self> {
        let mut headers = Buffer::new();
        reserve(&mut headers, stages.len())?;
        for stage in stages {
            let mut header = Buffer::new();
            for n in [
                stage.args.len(),
                stage.assignments.len(),
                usize::from(stage.path.is_some()),
                stage.redirects.len(),
            ] {
                extend(&mut header, digits(n as u64, &mut [0; 20]))?;
                push(&mut header, b' ')?;
            }
            headers.push(header);
        }
        Ok(Self { stages, headers })
    }

    fn arguments(&self) -> Result<Buffer<p::Arg>> {
        let mut argv = Buffer::new();
        push(&mut argv, arg(RUN))?;
        for (stage, header) in self.stages.iter().zip(self.headers.iter()) {
            push(&mut argv, arg(header))?;
            for value in stage
                .args
                .iter()
                .chain(stage.assignments.iter())
                .chain(stage.path.iter())
            {
                push(&mut argv, arg(value))?;
            }
            for (op, path) in stage.redirects.iter() {
                let label: &[u8] = match op {
                    Operator::Input => b"<",
                    Operator::Output => b">",
                    Operator::OutputAppend => b">>",
                    Operator::Error => b"2>",
                    Operator::ErrorAppend => b"2>>",
                    _ => return Err(-22),
                };
                push(&mut argv, arg(label))?;
                push(&mut argv, arg(path))?;
            }
        }
        Ok(argv)
    }

    pub fn start_peer(&self, env: &p::Environment) -> Result<Handle> {
        spawn_peer(SHELL, &self.arguments()?, env)
    }

    pub fn start(&self, env: &p::Environment, background: bool) -> Result<Handle> {
        let argv = self.arguments()?;
        // The interactive session retains the borrowed default handle.
        let source = super::status(console(14, 0))?;
        let flags = p::SPAWN_JOB | if background { p::SPAWN_BACKGROUND } else { 0 };
        spawn(
            SHELL,
            &argv,
            env,
            [0, p::STREAM_INHERIT, p::STREAM_INHERIT],
            Some((source, flags)),
        )
    }
}

struct PipelineStage<'a> {
    args: &'a [&'a [u8]],
    assignments: &'a [&'a [u8]],
    path: Option<&'a [u8]>,
    redirects: &'a [&'a [u8]],
}

fn take<'a>(args: &mut &'a [&'a [u8]], count: usize) -> Result<&'a [&'a [u8]]> {
    let (head, tail) = args.split_at_checked(count).ok_or(-22)?;
    *args = tail;
    Ok(head)
}

fn count(bytes: &[u8]) -> Result<usize> {
    if bytes.is_empty() {
        return Err(-22);
    }
    bytes.iter().try_fold(0usize, |n, &byte| {
        if !byte.is_ascii_digit() {
            return Err(-22);
        }
        n.checked_mul(10)
            .and_then(|n| n.checked_add((byte - b'0') as usize))
            .ok_or(-22)
    })
}

fn decode<'a>(mut args: &'a [&'a [u8]]) -> Result<Buffer<PipelineStage<'a>>> {
    let mut stages = Buffer::new();
    while !args.is_empty() {
        let header = take(&mut args, 1)?[0];
        let mut fields = header.strip_suffix(b" ").ok_or(-22)?.split(|&b| b == b' ');
        let mut next = || count(fields.next().ok_or(-22)?);
        let argv = take(&mut args, next()?)?;
        let assignments = take(&mut args, next()?)?;
        let path = match next()? {
            0 => None,
            1 => Some(take(&mut args, 1)?[0]),
            _ => return Err(-22),
        };
        let redirects = take(&mut args, next()?.checked_mul(2).ok_or(-22)?)?;
        if fields.next().is_some()
            || argv.first().is_none_or(|name| name.is_empty())
            || redirects.as_chunks::<2>().0.iter().any(|pair| {
                !matches!(pair[0], b"<" | b">" | b">>" | b"2>" | b"2>>") || pair[1].is_empty()
            })
        {
            return Err(-22);
        }
        push(
            &mut stages,
            PipelineStage {
                args: argv,
                assignments,
                path,
                redirects,
            },
        )?;
    }
    if stages.is_empty() {
        return Err(-22);
    }
    Ok(stages)
}

fn pipe() -> Result<(Handle, Handle)> {
    let mut ends = p::PipeEnds::default();
    // SAFETY: both output words remain resident and exclusively writable.
    let result = unsafe { p::pipe_create(&mut ends) };
    if result < 0 {
        return Err(result);
    }
    Ok((Handle(ends.read), Handle(ends.write)))
}

fn open_with_optional_metadata(path: &[u8], flags: u64, rights: u64) -> Result<Handle> {
    match open(path, flags, rights | p::FS_METADATA) {
        Err(-13) => open(path, flags, rights),
        other => other,
    }
}

fn output(path: &[u8], append: bool) -> Result<Handle> {
    let (flags, rights) = if append {
        (p::FS_APPEND, p::FS_WRITE)
    } else {
        (0, p::FS_WRITE | p::FS_TRUNCATE)
    };
    let file = match open_with_optional_metadata(path, flags, rights) {
        Err(-2) => match open_with_optional_metadata(path, flags | p::FS_CREATE, rights) {
            Err(-17) => open_with_optional_metadata(path, flags, rights)?,
            other => other?,
        },
        other => other?,
    };
    if append {
        return Ok(file);
    }
    let truncate = p::FsTruncateDesc {
        size: 40,
        version: 1,
        flags: 0,
        handle: file.0,
        bytes: 0,
    };
    // SAFETY: the descriptor is immutable and file pins the authorized handle.
    let result = unsafe { p::fs_truncate(&truncate as *const _ as u64) };
    if result < 0 {
        return Err(result);
    }
    Ok(file)
}

impl PipelineStage<'_> {
    fn start(
        &self,
        env: &p::Environment,
        input: Option<Handle>,
        output_pipe: Option<Handle>,
    ) -> core::result::Result<Handle, EvalError> {
        let mut redirects = [input, output_pipe, None];
        for pair in self.redirects.as_chunks::<2>().0 {
            let name = pair[1];
            let (stream, result) = match pair[0] {
                b"<" => (0, open_with_optional_metadata(name, 0, p::FS_READ)),
                b">" => (1, output(name, false)),
                b">>" => (1, output(name, true)),
                b"2>" => (2, output(name, false)),
                b"2>>" => (2, output(name, true)),
                _ => unreachable!("validated pipeline descriptor"),
            };
            redirects[stream] =
                Some(result.map_err(|code| {
                    EvalError::Command(report(b"shell: redirection", name, code))
                })?);
        }
        let mut overrides = None;
        if !self.assignments.is_empty() {
            let mut values = env.try_clone()?;
            for entry in self.assignments {
                let eq = entry.iter().position(|&b| b == b'=').ok_or(-22)?;
                values.set(&entry[..eq], &entry[eq + 1..])?;
            }
            overrides = Some(values);
        }
        let mut args = Buffer::new();
        reserve(&mut args, self.args.len())?;
        for word in self.args {
            args.push(arg(word));
        }
        spawn_external(self.args[0], self.path, |path| {
            spawn(
                path,
                &args,
                overrides.as_ref().unwrap_or(env),
                redirects.each_ref().map(|handle| {
                    handle
                        .as_ref()
                        .map_or(p::STREAM_INHERIT_IF_AVAILABLE, |h| h.0)
                }),
                None,
            )
        })
    }
}

/// Spawn inside the current job and retain its stream bindings. A script
/// running without console input can still use file and pipe bindings.
pub(super) fn spawn_peer(path: &[u8], args: &[p::Arg], env: &p::Environment) -> Result<Handle> {
    spawn(path, args, env, [p::STREAM_INHERIT_IF_AVAILABLE; 3], None)
}

/// Capture redirects only stdout and gives the evaluator EOF on stdin. For
/// interactive captures the normal job loan still routes console job controls.
pub(super) fn spawn_capture(
    args: &[p::Arg],
    env: &p::Environment,
    output: &Handle,
    interactive: bool,
) -> Result<Handle> {
    let (input, writer) = pipe()?;
    drop(writer);
    let job = if interactive {
        Some((super::status(console(14, 0))?, p::SPAWN_JOB))
    } else {
        None
    };
    spawn(
        SHELL,
        args,
        env,
        [input.0, output.0, p::STREAM_INHERIT_IF_AVAILABLE],
        job,
    )
}

fn spawn(
    path: &[u8],
    args: &[p::Arg],
    env: &p::Environment,
    streams: [u64; 3],
    job: Option<(u64, u64)>,
) -> Result<Handle> {
    env.with_spawn_args(|environment| {
        let (foreground, flags) = job.unwrap_or_default();
        let call = p::SpawnStreamsDesc {
            base: p::SpawnConsoleDesc {
                base: p::SpawnEnvironmentDesc {
                    size: size_of::<p::SpawnStreamsDesc>() as u64,
                    version: 4,
                    flags,
                    path: path.as_ptr() as u64,
                    path_bytes: path.len() as u64,
                    arguments: args.as_ptr() as u64,
                    argument_count: args.len() as u64,
                    grants: 0,
                    grant_count: 0,
                    environment: environment.as_ptr() as u64,
                    environment_count: environment.len() as u64,
                },
                foreground,
                console_rights: if job.is_some() { 63 } else { 0 },
                output_grant: if job.is_some() { u64::MAX } else { 0 },
                input_authority: 0,
                input_profile: 0,
            },
            stdin_handle: streams[0],
            stdout_handle: streams[1],
            stderr_handle: streams[2],
        };
        // SAFETY: private descriptors, referenced bytes and owned stream
        // handles remain live for the synchronous native spawn.
        Handle::new(unsafe { p::process_spawn(&call as *const _ as u64) })
    })
}

fn run(stages: &[PipelineStage<'_>], env: &p::Environment) -> Result<u32> {
    let mut completions = Buffer::new();
    reserve(&mut completions, stages.len())?;
    // Fund every connection before publishing a stage. A supervisor inside
    // a script shares its caller's job and cannot retire the job on failure.
    let mut pipes = Buffer::new();
    reserve(&mut pipes, stages.len() - 1)?;
    for _ in 1..stages.len() {
        pipes.push(Some(pipe()?));
    }
    let mut previous = None;
    for (index, stage) in stages.iter().enumerate() {
        let (next, writer) = pipes
            .get_mut(index)
            .and_then(Option::take)
            .map_or((None, None), |(read, write)| (Some(read), Some(write)));
        let result = match stage.start(env, previous, writer) {
            Ok(child) => Ok(child),
            Err(EvalError::Command(code)) => Err(code),
            Err(EvalError::Local(code) | EvalError::Console(code)) => {
                Err(report(b"shell: pipeline", stage.args[0], code))
            }
            Err(EvalError::Syntax(_) | EvalError::AliasCycle) => {
                Err(report(b"shell: pipeline", stage.args[0], -22))
            }
        };
        completions.push(result);
        previous = next;
    }
    let mut status = 0;
    for result in completions.iter() {
        status = match result {
            Ok(child) => exit_status(&wait_completion(child, false)?.ok_or(-5)?),
            Err(code) => *code,
        };
    }
    Ok(status)
}

/// # Safety
/// The startup mapping and environment live throughout the call.
#[inline(never)]
pub(super) unsafe fn invocation(startup: &p::Startup, argv: &[&[u8]]) -> Option<Result<u32>> {
    if argv.first().copied() != Some(RUN) {
        return None;
    }
    Some((|| {
        let stages = decode(&argv[1..])?;
        let mut env = p::Environment::new();
        // SAFETY: the startup mapping and its environment remain pinned.
        unsafe { env.from_startup(startup)? };
        run(&stages, &env)
    })())
}
