use super::{
    Buffer, Handle, Result, capture, chdir, copy, cwd, diagnose, digits, extend,
    language::{self, Expansion, Operator},
    pipeline::{self, Stage},
    push, report, report_reason, reserve, write,
};
use core::{
    cell::{Cell, RefCell},
    ops::Range,
};
use gultall_syscall::{self as p, Environment};

pub(super) const BUILTINS: &[&[u8]] = &[
    b"alias", b"bg", b"cd", b"dirs", b"exit", b"export", b"fg", b"help", b"jobs", b"popd",
    b"pushd", b"shift", b"unalias", b"unset", b"wait",
];

struct Alias {
    name: Buffer<u8>,
    value: Buffer<u8>,
}

struct AliasEdit {
    index: usize,
    replaced: Range<usize>,
    inserted: usize,
}

struct AliasExpansion {
    source: Buffer<u8>,
    edits: Buffer<AliasEdit>,
}

impl AliasExpansion {
    fn original_error(&self, mut error: EvalError) -> EvalError {
        if let EvalError::Syntax(syntax) = &mut error {
            // Undo each splice. Bytes introduced by an alias point to its invocation.
            for edit in self.edits.iter().rev() {
                if syntax.at >= edit.replaced.start + edit.inserted {
                    syntax.at = syntax.at - edit.inserted + edit.replaced.len();
                } else if syntax.at >= edit.replaced.start {
                    syntax.at = edit.replaced.start;
                }
            }
        }
        error
    }
}

pub(super) struct Session<'a> {
    pub status: u32,
    pub variables: Environment,
    environment: Environment,
    aliases: Buffer<Alias>,
    directories: Buffer<Buffer<u8>>,
    jobs: RefCell<Buffer<Job>>,
    last_job: Cell<u64>,
    capture_effect: Cell<Effect>,
    capture_stopped: Cell<bool>,
    substitution: bool,
    argv: &'a [&'a [u8]],
    shifted: usize,
    pub script_line: Option<u64>,
    job_control: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    Local,
    Preserve,
    Isolate,
    Exit(u32),
}

impl Effect {
    fn combine(self, next: Self) -> Self {
        match (self, next) {
            (_, Self::Exit(_)) => next,
            (Self::Isolate, _) | (_, Self::Isolate) => Self::Isolate,
            (Self::Preserve, _) | (_, Self::Preserve) => Self::Preserve,
            _ => next,
        }
    }
}

impl<'a> Session<'a> {
    pub unsafe fn new(
        startup: &p::Startup,
        argv: &'a [&'a [u8]],
        script: bool,
    ) -> Result<(Self, Option<Handle>)> {
        let input = match (startup.size, startup.version) {
            (96, 4) => {
                // SAFETY: validated the layout; the caller pins the full startup mapping.
                unsafe { &*(startup as *const p::Startup).cast::<p::StartupConsole>() }
                    .console_input
            }
            (80, 3) if script => 0,
            _ => return Err(-22),
        };
        if !script && input == 0 {
            return Err(-22);
        }
        let mut environment = Environment::new();
        // SAFETY: the caller pins all startup metadata and arrays.
        unsafe { environment.from_startup(startup)? };
        let variables = environment.try_clone()?;
        Ok((
            Self {
                status: 0,
                variables,
                environment,
                aliases: Buffer::new(),
                directories: Buffer::new(),
                jobs: RefCell::new(Buffer::new()),
                last_job: Cell::new(0),
                capture_effect: Cell::new(Effect::Local),
                capture_stopped: Cell::new(false),
                substitution: false,
                argv,
                shifted: 0,
                script_line: script.then_some(0),
                job_control: !script && console(p::CONSOLE_CAN_LEND, input) == 1,
            },
            (!script).then(|| Handle(input)),
        ))
    }

    pub fn expansion(&self) -> Expansion<'_> {
        Expansion {
            env: &self.variables,
            status: self.status,
            argv: self.argv,
            shifted: self.shifted,
            capture: None,
        }
    }

    fn interactive(&self) -> bool {
        self.job_control && !self.substitution
    }

    /// Restore the lexical state of the caller in an isolated evaluator.
    pub fn set_capture_context(
        &mut self,
        status: u32,
        variables: &[&[u8]],
        aliases: &[[&[u8]; 2]],
    ) -> Result<()> {
        self.status = status;
        self.substitution = true;
        self.script_line = None;
        self.variables.import(variables)?;
        reserve(&mut self.aliases, aliases.len())?;
        for [name, value] in aliases {
            self.aliases.push(Alias {
                name: copy(name)?,
                value: copy(value)?,
            });
        }
        Ok(())
    }

    #[inline(never)]
    fn capture(
        &self,
        source: &[u8],
        variables: &Environment,
        environment: &Environment,
    ) -> core::result::Result<Buffer<u8>, EvalError> {
        if source.trim_ascii().is_empty() {
            return Ok(Buffer::new());
        }
        let abort = |code| EvalError::Command(report(b"shell", b"command substitution", code));
        let output = capture::output().map_err(abort)?;
        let mut argv = Buffer::new();
        let mut number = [0; 20];
        let mut variable_count = [0; 20];
        let mut alias_count = [0; 20];
        for bytes in [
            capture::RUN,
            source,
            digits(self.status as u64, &mut number),
            digits(variables.len() as u64, &mut variable_count),
            digits(self.aliases.len() as u64, &mut alias_count),
        ] {
            push(&mut argv, pipeline::arg(bytes)).map_err(abort)?;
        }
        for entry in variables.entries() {
            push(&mut argv, pipeline::arg(entry)).map_err(abort)?;
        }
        for alias in self.aliases.iter() {
            push(&mut argv, pipeline::arg(&alias.name)).map_err(abort)?;
            push(&mut argv, pipeline::arg(&alias.value)).map_err(abort)?;
        }
        for word in self.argv.first().into_iter().chain(self.arguments()) {
            push(&mut argv, pipeline::arg(word)).map_err(abort)?;
        }

        let code = if self.interactive() {
            reserve(&mut self.jobs.borrow_mut(), 1).map_err(abort)?;
            let id = self
                .last_job
                .get()
                .checked_add(1)
                .ok_or_else(|| abort(-75))?;
            let display = copy(source.trim_ascii()).map_err(abort)?;
            let live = live_job(
                pipeline::spawn_capture(&argv, environment, &output, true).map_err(abort)?,
            )?;
            let (stopped, code, effect) = wait_foreground(&live, false)?;
            self.capture_effect
                .set(self.capture_effect.get().combine(effect));
            if stopped {
                self.track_job(id, display, live, true);
                self.capture_stopped.set(true);
                job_number(id)?;
                write(b" Stopped\n")?;
                return Err(EvalError::Command(code));
            }
            code
        } else {
            let child =
                pipeline::spawn_capture(&argv, environment, &output, false).map_err(abort)?;
            foreground_status(
                &wait_completion(&child, false)
                    .map_err(abort)?
                    .ok_or_else(|| abort(-5))?,
            )
        };
        if code != 0 {
            let _ = diagnose(b"shell: command substitution exited with status ")
                .and_then(|()| diagnose(digits(code as u64, &mut [0; 20])))
                .and_then(|()| diagnose(b"\n"));
            return Err(EvalError::Command(code));
        }
        capture::read(&output).map_err(abort)
    }

    fn arguments(&self) -> &[&[u8]] {
        self.argv.get(1 + self.shifted..).unwrap_or_default()
    }

    fn shift(&mut self, operands: &[Buffer<u8>]) -> u32 {
        let count = match operands {
            [] => Some(1),
            [count] if !count.is_empty() && count.iter().all(u8::is_ascii_digit) => {
                core::str::from_utf8(count)
                    .ok()
                    .and_then(|text| text.parse::<usize>().ok())
            }
            _ => None,
        };
        let Some(count) = count else {
            return usage(b"shift [nonnegative count]");
        };
        if count > self.arguments().len() {
            let _ = diagnose(b"shift: count exceeds the number of positional arguments\n");
            return 2;
        }
        self.shifted += count;
        0
    }

    pub fn script_error(&mut self, number: u64, syntax: language::Syntax) -> u32 {
        self.script_line = Some(number);
        self.status = if syntax.reason == b"allocation failed" {
            1
        } else {
            2
        };
        let _ = self.report_syntax(&syntax);
        self.status
    }

    pub fn home(&self) -> Option<&[u8]> {
        self.variables.get(b"HOME").ok().flatten()
    }

    pub fn alias_names(&self) -> impl Iterator<Item = &[u8]> {
        self.aliases.iter().map(|alias| &alias.name[..])
    }

    fn lex<'s>(
        &self,
        source: &'s [u8],
    ) -> core::result::Result<language::Line<'s>, language::Syntax> {
        if self.script_line.is_some() {
            language::lex_script(source)
        } else {
            language::lex(source, false)
        }
    }

    pub fn evaluate(&mut self, input: &[u8]) -> Result<Effect> {
        self.evaluate_at(input, 0)
    }

    pub fn evaluate_at(&mut self, input: &[u8], offset: usize) -> Result<Effect> {
        self.capture_stopped.set(false);
        self.capture_effect.set(Effect::Local);
        let effect = self.evaluate_line(input, offset)?;
        Ok(self.capture_effect.get().combine(effect))
    }

    fn evaluate_line(&mut self, input: &[u8], offset: usize) -> Result<Effect> {
        let line = match self.lex(input) {
            Ok(line) => line,
            Err(syntax) => return self.effect(Err(syntax.into()), offset),
        };
        if !line.operators.iter().any(|op| op.operator.conditional()) {
            let outcome = self.evaluate_pipeline(input, line);
            return self.effect(outcome, offset);
        }
        self.evaluate_list(input, &line, offset)
    }

    #[inline(never)]
    fn evaluate_list(
        &mut self,
        input: &[u8],
        line: &language::Line<'_>,
        offset: usize,
    ) -> Result<Effect> {
        if let Err(syntax) = line.check_list(input.len()) {
            return self.effect(Err(syntax.into()), offset);
        }

        let mut begin = 0;
        let mut selected = true;
        let mut combined = Effect::Local;
        let boundaries = line
            .operators
            .iter()
            .filter(|op| op.operator.conditional())
            .map(|op| (op.at, Some(op.operator)))
            .chain(core::iter::once((input.len(), None)));
        for (end, operator) in boundaries {
            if selected {
                let source = &input[begin..end];
                let outcome = self
                    .lex(source)
                    .map_err(EvalError::from)
                    .and_then(|line| self.evaluate_pipeline(source, line));
                match self.effect(outcome, offset + begin)? {
                    effect @ Effect::Exit(_) => return Ok(effect),
                    effect => combined = combined.combine(effect),
                }
                if self.capture_stopped.get() {
                    return Ok(combined);
                }
            }
            if let Some(operator) = operator {
                selected = (operator == Operator::And) == (self.status == 0);
                begin = end + operator.width();
            }
        }
        Ok(combined)
    }

    fn effect(
        &mut self,
        outcome: core::result::Result<Effect, EvalError>,
        offset: usize,
    ) -> Result<Effect> {
        match outcome {
            Ok(effect) => Ok(effect),
            Err(EvalError::Syntax(syntax)) => {
                self.status = if syntax.reason == b"allocation failed" {
                    1
                } else {
                    2
                };
                let diagnostic = self.report_syntax(&syntax.offset(offset));
                Ok(if self.script_line.is_some() {
                    // Script status also reaches callers without a diagnostic stream.
                    Effect::Exit(self.status)
                } else {
                    diagnostic?;
                    Effect::Local
                })
            }
            Err(EvalError::Local(code)) => {
                self.status = report(b"shell", b"evaluation", code);
                Ok(Effect::Local)
            }
            Err(EvalError::AliasCycle) => {
                self.status = report_reason(b"alias", None, b"recursive alias expansion");
                Ok(Effect::Local)
            }
            Err(EvalError::Command(code)) => {
                self.status = code;
                Ok(Effect::Local)
            }
            Err(EvalError::Console(code)) => Err(code),
        }
    }

    fn report_syntax(&self, syntax: &language::Syntax) -> Result<()> {
        diagnose(b"shell: ")?;
        if let Some(line) = self.script_line {
            diagnose(self.argv.first().copied().unwrap_or(b"shell"))?;
            diagnose(b":")?;
            diagnose(digits(line, &mut [0; 20]))?;
            diagnose(b": ")?;
        }
        diagnose(syntax.reason)?;
        if self.status == 2 {
            diagnose(b" at byte ")?;
            diagnose(digits(syntax.at as u64, &mut [0; 20]))?;
        }
        diagnose(b"\n")
    }

    fn alias_line(&self, input: &[u8]) -> core::result::Result<Option<AliasExpansion>, EvalError> {
        if self.aliases.is_empty() {
            return Ok(None);
        }
        let mut expansion = AliasExpansion {
            source: Buffer::new(),
            edits: Buffer::new(),
        };
        loop {
            let source: &[u8] = if expansion.edits.is_empty() {
                input
            } else {
                &expansion.source
            };
            let mut line = self
                .lex(source)
                .map_err(|err| expansion.original_error(err.into()))?;
            line.take_redirects()
                .map_err(|err| expansion.original_error(err.into()))?;
            let Some(word) = line.words.get(line.command_index()) else {
                break;
            };
            let Some(name) = word.literal else { break };
            let Some(index) = self
                .aliases
                .iter()
                .position(|alias| &alias.name[..] == name)
            else {
                break;
            };
            // Direct self-reference is the usual way to give a command
            // default arguments, for example alias ls='ls -l'.
            if expansion
                .edits
                .last()
                .is_some_and(|edit| edit.index == index)
            {
                break;
            }
            if expansion.edits.iter().any(|edit| edit.index == index) {
                return Err(EvalError::AliasCycle);
            }
            let value = &self.aliases[index].value;
            let mut next = copy(&source[..word.span.start])?;
            extend(&mut next, value)?;
            extend(&mut next, &source[word.span.end..])?;
            push(
                &mut expansion.edits,
                AliasEdit {
                    index,
                    replaced: word.span.clone(),
                    inserted: value.len(),
                },
            )?;
            drop(line);
            expansion.source = next;
        }
        Ok((!expansion.edits.is_empty()).then_some(expansion))
    }

    fn evaluate_pipeline(
        &mut self,
        input: &[u8],
        syntax: language::Line<'_>,
    ) -> core::result::Result<Effect, EvalError> {
        if !self.interactive()
            && let Some(at) = syntax.background
        {
            return Err(language::Syntax {
                at,
                reason: b"background execution requires an interactive shell",
            }
            .into());
        }
        if !syntax.operators.is_empty() {
            return self.launch_pipeline(input, &syntax);
        }
        self.evaluate_command(input, syntax)
    }

    #[inline(never)]
    fn evaluate_command(
        &mut self,
        input: &[u8],
        syntax: language::Line<'_>,
    ) -> core::result::Result<Effect, EvalError> {
        let replacement = self.alias_line(input)?;
        let (source, line) = match &replacement {
            Some(expanded) => (
                &expanded.source[..],
                self.lex(&expanded.source)
                    .map_err(|err| expanded.original_error(err.into()))?,
            ),
            None => (input, syntax),
        };
        let leading = line.command_index();
        let mut scope = self.command_scope(&line, source, true)?;
        let capture = |source: &[u8]| self.capture(source, &self.variables, &self.environment);
        let expansion = Expansion {
            capture: Some(&capture),
            ..self.expansion()
        };

        let exported_declaration =
            line.words.get(leading).and_then(|word| word.literal) == Some(b"export");
        let mut args = Buffer::new();
        for (index, word) in line.words.iter().enumerate().skip(leading) {
            let declaration = exported_declaration
                && index > leading
                && word.assignment.is_some_and(|n| {
                    language::valid_name(&source[word.span.start..word.span.start + n])
                });
            line.expand_word(word, expansion, !declaration, true, &mut args)?;
        }

        if let Some(at) = line.background
            && (args.is_empty() || BUILTINS.contains(&&args[0][..]))
        {
            return Err(language::Syntax {
                at,
                reason: b"background execution requires an external command",
            }
            .into());
        }
        if args.is_empty() {
            if leading != 0 {
                scope.commit(self);
            }
            if !line.words.is_empty() {
                self.status = 0;
            }
            return Ok(Effect::Local);
        }

        if leading != 0 {
            // All completed command-prefix assignments are exported to the child.
            for word in &line.words[..leading] {
                let n = word.assignment.unwrap();
                let name = &source[word.span.start..word.span.start + n];
                scope.export(name)?;
            }
        }
        self.execute(
            &args,
            scope,
            leading != 0,
            &source[..line.background.unwrap_or(source.len())],
            line.background.is_some(),
        )
    }

    #[inline(never)]
    fn launch_pipeline(
        &mut self,
        input: &[u8],
        syntax: &language::Line<'_>,
    ) -> core::result::Result<Effect, EvalError> {
        let end = syntax.background.unwrap_or(input.len());
        let mut stages = Buffer::new();
        let mut begin = 0;
        let boundaries = syntax
            .operators
            .iter()
            .filter(|op| op.operator == Operator::Pipe)
            .map(|op| op.at)
            .chain(core::iter::once(end));
        for boundary in boundaries {
            let stage =
                self.prepare_stage(&input[begin..boundary])
                    .map_err(|error| match error {
                        EvalError::Syntax(syntax) => syntax.offset(begin).into(),
                        other => other,
                    })?;
            push(&mut stages, stage)?;
            begin = boundary + 1;
        }
        self.start_pipeline(&stages, &input[..end], syntax.background.is_some())
    }

    #[inline(never)]
    fn start_pipeline(
        &mut self,
        stages: &[Stage],
        command: &[u8],
        background: bool,
    ) -> core::result::Result<Effect, EvalError> {
        let plan = pipeline::Plan::new(stages)?;
        if !self.interactive() {
            let child = plan.start_peer(&self.environment)?;
            self.status = foreground_status(&wait_completion(&child, false)?.ok_or(-5)?);
            return Ok(Effect::Local);
        }
        self.launch_job(command, background, |session, background| {
            let child = plan.start(&session.environment, background)?;
            live_job(child)
        })
    }

    fn prepare_stage(&self, input: &[u8]) -> core::result::Result<Stage, EvalError> {
        match self.alias_line(input)? {
            Some(expanded) => self
                .expand_stage(&expanded.source)
                .map_err(|err| expanded.original_error(err)),
            None => self.expand_stage(input),
        }
    }

    fn expand_stage(&self, source: &[u8]) -> core::result::Result<Stage, EvalError> {
        let mut line = self.lex(source)?;
        let redirects = line.take_redirects()?;
        let leading = line.command_index();
        if leading == line.words.len() {
            return Err(language::Syntax {
                at: line.words.first().map_or(0, |word| word.span.start),
                reason: language::EXPECT_EXTERNAL,
            }
            .into());
        }
        let mut scope = self.command_scope(&line, source, true)?;
        let capture = |source: &[u8]| self.capture(source, &self.variables, &self.environment);
        let expansion = Expansion {
            capture: Some(&capture),
            ..self.expansion()
        };
        let mut stage = Stage::new();
        for word in &line.words[leading..] {
            line.expand_word(word, expansion, true, true, &mut stage.args)?;
        }
        if stage
            .args
            .first()
            .is_none_or(|name| name.is_empty() || BUILTINS.contains(&&name[..]))
            || line.background.is_some()
        {
            return Err(language::Syntax {
                at: 0,
                reason: language::EXPECT_EXTERNAL,
            }
            .into());
        }
        for (op, word) in redirects.iter() {
            let mut fields = Buffer::new();
            line.expand_word(word, expansion, true, true, &mut fields)?;
            if fields.len() != 1 || fields[0].is_empty() {
                return Err(language::Syntax {
                    at: word.span.start,
                    reason: b"redirection requires one nonempty path",
                }
                .into());
            }
            stage.redirect(*op, fields.pop().unwrap())?;
        }
        for word in &line.words[..leading] {
            let n = word.assignment.unwrap();
            let name = &source[word.span.start..word.span.start + n];
            scope.export(name)?;
            let value = scope.environment(self).get(name)?.unwrap();
            stage.assign(name, value)?;
        }
        stage.path = scope.variables(self).get(b"PATH")?.map(copy).transpose()?;
        Ok(stage)
    }

    fn command_scope(
        &self,
        line: &language::Line<'_>,
        source: &[u8],
        execute: bool,
    ) -> core::result::Result<Scope, EvalError> {
        let leading = line.command_index();
        let mut scope = Scope::new(self, leading != 0)?;
        let mut fields = Buffer::new();
        for word in &line.words[..leading] {
            let name = word.assignment_name(source)?.unwrap();
            let capture = |source: &[u8]| {
                self.capture(source, scope.variables(self), scope.environment(self))
            };
            line.expand_word(
                word,
                Expansion {
                    capture: execute.then_some(&capture),
                    env: scope.variables(self),
                    ..self.expansion()
                },
                false,
                false,
                &mut fields,
            )?;
            let entry = fields.pop().ok_or(-22)?;
            scope.assign(name, &entry[name.len() + 1..], false)?;
        }

        Ok(scope)
    }

    pub fn completion_scope(
        &self,
        line: &language::Line<'_>,
        source: &[u8],
    ) -> Result<Option<Environment>> {
        match self.command_scope(line, source, false) {
            Ok(scope) => Ok(scope.values.map(|(variables, _)| variables)),
            Err(EvalError::Local(code)) => Err(code),
            Err(EvalError::Syntax(syntax)) if syntax.reason == b"allocation failed" => Err(-12),
            Err(_) => Err(-22),
        }
    }

    fn execute(
        &mut self,
        args: &[Buffer<u8>],
        mut scope: Scope,
        temporary: bool,
        command: &[u8],
        background: bool,
    ) -> core::result::Result<Effect, EvalError> {
        let name = &args[0][..];
        let operands = &args[1..];
        let values = if operands.first().is_some_and(|word| &word[..] == b"--") {
            Some(&operands[1..])
        } else if operands
            .first()
            .is_some_and(|word| word.len() > 1 && word[0] == b'-')
        {
            None
        } else {
            Some(operands)
        };
        self.status = match name {
            b"jobs" => {
                if values.is_some_and(<[_]>::is_empty) {
                    self.list_jobs()?;
                    0
                } else {
                    usage(b"jobs [--]")
                }
            }
            b"fg" => return self.foreground_job(values),
            b"bg" => self.background_job(values)?,
            b"wait" => self.wait_jobs(values)?,
            b"alias" => self.alias(values)?,
            b"unalias" => self.unalias(operands, values),
            b"cd" => {
                if let Some(values) = values.filter(|values| values.len() <= 1) {
                    let path = values
                        .first()
                        .map(|word| &word[..])
                        .or(scope.variables(self).get(b"HOME")?)
                        .unwrap_or(b"/");
                    chdir(path).map_or_else(|code| report(name, path, code), |()| 0)
                } else {
                    usage(b"cd [--] [directory]")
                }
            }
            b"dirs" => {
                if values.is_some_and(<[_]>::is_empty) {
                    self.show_directories()?
                } else {
                    usage(b"dirs [--]")
                }
            }
            b"shift" => self.shift(operands),
            b"pushd" => self.push_directory(values)?,
            b"popd" => self.pop_directory(values)?,
            b"help" => {
                if values.is_some_and(<[_]>::is_empty) {
                    write(HELP)?;
                    0
                } else {
                    usage(b"help [--]")
                }
            }
            b"exit" => {
                if let Some(values) = values.filter(|values| values.len() <= 1) {
                    let code = values
                        .first()
                        .map_or(Some(self.status), |word| exit_code(word));
                    if let Some(code) = code {
                        return Ok(Effect::Exit(code));
                    }
                }
                usage(b"exit [--] [0..255]")
            }
            b"export" | b"unset" => {
                if scope.values.is_none() {
                    scope = Scope::new(self, true)?;
                }
                let outcome = scope.change(name, values)?;
                if outcome == 0 && !temporary {
                    scope.commit(self);
                }
                outcome
            }
            _ => {
                return self.launch(args, &scope, command, background);
            }
        };
        Ok(Effect::Local)
    }

    /// Run one foreground job before the first prompt. The launcher already
    /// separated the arguments, so never feed paths through the shell lexer.
    pub fn run_initial(&mut self, directory: &[u8], words: &[&[u8]]) -> Result<()> {
        if let Err(code) = chdir(directory) {
            self.status = report(b"cd", directory, code);
            return Ok(());
        }
        let mut args = Buffer::new();
        reserve(&mut args, words.len())?;
        for word in words {
            args.push(copy(word)?);
        }
        let scope = Scope::new(self, false)?;
        let outcome = self.launch(&args, &scope, words[0], false);
        self.effect(outcome, 0)?;
        write(b"Status ")?;
        write(digits(self.status as u64, &mut [0; 20]))?;
        write(b"\n")
    }

    fn launch(
        &mut self,
        args: &[Buffer<u8>],
        scope: &Scope,
        command: &[u8],
        background: bool,
    ) -> core::result::Result<Effect, EvalError> {
        if !self.interactive() {
            let child = external(args, scope.variables(self), |path, argv| {
                pipeline::spawn_peer(path, argv, scope.environment(self))
            })?;
            self.status = foreground_status(&wait_completion(&child, false)?.ok_or(-5)?);
            return Ok(Effect::Local);
        }
        self.launch_job(command, background, |session, background| {
            let child = external(args, scope.variables(session), |path, argv| {
                // SAFETY: local immutable arguments and descriptors stay pinned through spawn.
                unsafe {
                    scope
                        .environment(session)
                        .spawn_job(path, argv, &[], background)
                }
                .map(Handle)
            })?;
            live_job(child)
        })
    }

    fn launch_job(
        &mut self,
        command: &[u8],
        background: bool,
        start: impl FnOnce(&Self, bool) -> core::result::Result<LiveJob, EvalError>,
    ) -> core::result::Result<Effect, EvalError> {
        // Fund both the slot and the display text before the child can run.
        reserve(self.jobs.get_mut(), 1)?;
        let id = self.last_job.get().checked_add(1).ok_or(-75)?;
        let command = copy(command.trim_ascii_end())?;
        let live = start(self, background)?;
        if background {
            self.track_job(id, command, live, false);
            self.status = 0;
            job_number(id)?;
            write(b" started\n")?;
            Ok(Effect::Local)
        } else {
            let (stopped, status, effect) = wait_foreground(&live, true)?;
            self.status = status;
            if stopped {
                self.track_job(id, command, live, true);
                job_number(id)?;
                write(b" Stopped\n")?;
            }
            Ok(effect)
        }
    }

    fn track_job(&self, id: u64, command: Buffer<u8>, live: LiveJob, stopped: bool) {
        self.jobs.borrow_mut().push(Job {
            id,
            command,
            state: JobState::Live(live, stopped),
        });
        self.last_job.set(id);
    }

    fn list_jobs(&mut self) -> Result<()> {
        for job in self.jobs.get_mut().iter_mut() {
            job.refresh()?;
            job_number(job.id)?;
            match &job.state {
                JobState::Live(_, false) => write(b" Running ")?,
                JobState::Live(_, true) => write(b" Stopped ")?,
                JobState::Done(code) => {
                    write(b" Done (")?;
                    write(digits(u64::from(*code), &mut [0; 20]))?;
                    write(b") ")?;
                }
            }
            write(&job.command)?;
            write(b"\n")?;
        }
        Ok(())
    }

    fn wait_jobs(&mut self, values: Option<&[Buffer<u8>]>) -> Result<u32> {
        let Some(values) = values.filter(|values| values.len() <= 1) else {
            return Ok(usage(b"wait [--] [%job]"));
        };
        if let Some(id) = values.first() {
            let Some(index) = self.find_job(id) else {
                return Ok(report_reason(b"wait", Some(id), b"unknown job"));
            };
            return self.collect_job(index);
        }
        let mut status = 0;
        for job in self.jobs.get_mut().iter_mut() {
            job.refresh()?;
            status = job.status()?;
            if !job.stopped() {
                job.state = JobState::Done(status);
            }
        }
        for index in (0..self.jobs.get_mut().len()).rev() {
            if !self.jobs.get_mut()[index].stopped() {
                self.remove_job(index);
            }
        }
        Ok(status)
    }

    fn find_job(&self, id: &[u8]) -> Option<usize> {
        let id = job_id(id)?;
        self.jobs.borrow().iter().position(|job| job.id == id)
    }

    fn remove_job(&mut self, index: usize) {
        self.jobs.get_mut()[index..].rotate_left(1);
        drop(self.jobs.get_mut().pop());
    }

    fn collect_job(&mut self, index: usize) -> Result<u32> {
        self.jobs.get_mut()[index].refresh()?;
        let code = self.jobs.get_mut()[index].status()?;
        if !self.jobs.get_mut()[index].stopped() {
            self.remove_job(index);
        }
        Ok(code)
    }

    fn foreground_job(
        &mut self,
        values: Option<&[Buffer<u8>]>,
    ) -> core::result::Result<Effect, EvalError> {
        let Some(values) = values.filter(|values| values.len() <= 1) else {
            self.status = usage(b"fg [--] [%job]");
            return Ok(Effect::Local);
        };
        let index = match values.first() {
            Some(id) => self.find_job(id),
            None => self.jobs.get_mut().len().checked_sub(1),
        };
        let Some(index) = index else {
            self.status = report_reason(b"fg", values.first().map(|id| &id[..]), b"unknown job");
            return Ok(Effect::Local);
        };
        let selected = match &self.jobs.get_mut()[index].state {
            JobState::Live(live, _) => match p::console_job_foreground(live.controller.0) {
                0 => true,
                1 => false,
                code => {
                    let output = console(14, 0);
                    if output < 0 || console(18, output as u64) != 1 {
                        return Err(EvalError::Console(code));
                    }
                    self.status = report(b"fg", b"cannot select job", code);
                    return Ok(Effect::Local);
                }
            },
            JobState::Done(_) => false,
        };
        let effect = if selected {
            let JobState::Live(live, _) = &self.jobs.get_mut()[index].state else {
                unreachable!()
            };
            let (stopped, status, effect) = wait_foreground(live, true)?;
            self.status = status;
            if stopped {
                let job = &mut self.jobs.get_mut()[index];
                let JobState::Live(_, state) = &mut job.state else {
                    unreachable!()
                };
                *state = true;
                job_number(job.id)?;
                write(b" Stopped\n")?;
                return Ok(effect);
            }
            effect
        } else {
            self.jobs.get_mut()[index].refresh()?;
            self.status = self.jobs.get_mut()[index].status()?;
            Effect::Local
        };
        self.remove_job(index);
        Ok(effect)
    }

    fn background_job(&mut self, values: Option<&[Buffer<u8>]>) -> Result<u32> {
        let Some(values) = values.filter(|values| values.len() <= 1) else {
            return Ok(usage(b"bg [--] [%job]"));
        };
        let index = match values.first() {
            Some(id) => self.find_job(id),
            None => self.jobs.get_mut().iter().rposition(Job::stopped),
        };
        let operand = values.first().map(|id| &id[..]);
        let Some(index) = index else {
            return Ok(report_reason(b"bg", operand, b"unknown job"));
        };
        let job = &mut self.jobs.get_mut()[index];
        let JobState::Live(live, stopped @ true) = &mut job.state else {
            return Ok(report_reason(b"bg", operand, b"job is not stopped"));
        };
        match p::console_job_background(live.controller.0) {
            0 => {
                *stopped = false;
                job_number(job.id)?;
                write(b" Running\n")?;
                Ok(0)
            }
            1 => {
                job.state = JobState::Done(exit_status(&live.completed()?));
                Ok(report_reason(b"bg", operand, b"job already exited"))
            }
            error => Ok(report(b"bg", b"cannot resume job", error)),
        }
    }

    fn alias(&mut self, values: Option<&[Buffer<u8>]>) -> Result<u32> {
        let Some(values) = values else {
            return Ok(usage(b"alias [--] [NAME[=COMMAND]...]"));
        };
        if values.is_empty() {
            for alias in self.aliases.iter() {
                show_alias(alias)?;
            }
            return Ok(0);
        }
        let mut result = 0;
        for word in values {
            if let Some((name, value)) = split_entry(word) {
                // The outer quotes held this body as data. Join it now that
                // it is command source, before validation and storage.
                let interactive = if self.script_line.is_none() {
                    Some(language::InteractiveInput::new(value)?)
                } else {
                    None
                };
                let source = interactive.as_ref().map_or(value, |input| input.source());
                let valid_command = match self.lex(source) {
                    Ok(line) => {
                        !line.words.is_empty()
                            && line.command_index() == 0
                            && line.background.is_none()
                            && line.operators.is_empty()
                    }
                    Err(syntax) if syntax.reason == b"allocation failed" => return Err(-12),
                    Err(_) => false,
                };
                if !alias_name(name) || !valid_command {
                    result = usage(b"alias [--] [NAME[=COMMAND]...]");
                    continue;
                }
                let value = match interactive {
                    Some(input) => input.into_source()?,
                    None => copy(value)?,
                };
                if let Some(alias) = self
                    .aliases
                    .iter_mut()
                    .find(|alias| &alias.name[..] == name)
                {
                    alias.value = value;
                } else {
                    push(
                        &mut self.aliases,
                        Alias {
                            name: copy(name)?,
                            value,
                        },
                    )?;
                }
            } else if let Some(alias) = self.aliases.iter().find(|alias| alias.name[..] == word[..])
            {
                show_alias(alias)?;
            } else {
                result = report_reason(b"alias", Some(word), b"unknown alias");
            }
        }
        Ok(result)
    }

    fn unalias(&mut self, raw: &[Buffer<u8>], values: Option<&[Buffer<u8>]>) -> u32 {
        if raw.len() == 1 && &raw[0][..] == b"-a" {
            self.aliases.clear();
            return 0;
        }
        let Some(values) = values.filter(|values| !values.is_empty()) else {
            return usage(b"unalias [-a | [--] NAME...]");
        };
        let mut result = 0;
        for name in values {
            if let Some(index) = self
                .aliases
                .iter()
                .position(|alias| alias.name[..] == name[..])
            {
                self.aliases[index..].rotate_left(1);
                self.aliases.pop();
            } else {
                result = report_reason(b"unalias", Some(name), b"unknown alias");
            }
        }
        result
    }

    fn show_directories(&self) -> Result<u32> {
        match cwd() {
            Ok(path) => write(&path)?,
            Err(_) => write(b"<cwd unavailable>")?,
        }
        for path in self.directories.iter().rev() {
            write(b" ")?;
            write(path)?;
        }
        write(b"\n")?;
        Ok(0)
    }

    fn push_directory(&mut self, values: Option<&[Buffer<u8>]>) -> Result<u32> {
        let Some(values) = values.filter(|values| values.len() <= 1) else {
            return Ok(usage(b"pushd [--] [directory]"));
        };
        let now = match cwd() {
            Ok(now) => now,
            Err(code) => return Ok(report(b"pushd", b"current directory", code)),
        };
        if let Some(path) = values.first() {
            reserve(&mut self.directories, 1)?;
            if let Err(code) = chdir(path) {
                return Ok(report(b"pushd", path, code));
            }
            self.directories.push(now);
        } else {
            let Some(top) = self.directories.last_mut() else {
                return Ok(report_reason(b"pushd", None, b"empty directory stack"));
            };
            if let Err(code) = chdir(top) {
                return Ok(report(b"pushd", top, code));
            }
            *top = now;
        }
        self.show_directories()
    }

    fn pop_directory(&mut self, values: Option<&[Buffer<u8>]>) -> Result<u32> {
        if !values.is_some_and(<[_]>::is_empty) {
            return Ok(usage(b"popd [--]"));
        }
        let Some(path) = self.directories.last() else {
            return Ok(report_reason(b"popd", None, b"empty directory stack"));
        };
        if let Err(code) = chdir(path) {
            return Ok(report(b"popd", path, code));
        }
        self.directories.pop();
        self.show_directories()
    }
}

fn alias_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name[0] != b'-'
        && name
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.+".contains(b))
}

fn show_alias(alias: &Alias) -> Result<()> {
    let mut quoted = copy(b"alias ")?;
    extend(&mut quoted, &alias.name)?;
    push(&mut quoted, b'=')?;
    language::quote(&alias.value, &mut quoted, false)?;
    push(&mut quoted, b'\n')?;
    write(&quoted)
}

fn split_entry(entry: &[u8]) -> Option<(&[u8], &[u8])> {
    let index = entry.iter().position(|&b| b == b'=')?;
    Some((&entry[..index], &entry[index + 1..]))
}

struct Scope {
    values: Option<(Environment, Environment)>,
}

impl Scope {
    fn new(session: &Session, copy: bool) -> Result<Self> {
        let values = if copy {
            Some((
                session.variables.try_clone()?,
                session.environment.try_clone()?,
            ))
        } else {
            None
        };
        Ok(Self { values })
    }

    fn variables<'a>(&'a self, session: &'a Session) -> &'a Environment {
        self.values
            .as_ref()
            .map_or(&session.variables, |pair| &pair.0)
    }

    fn environment<'a>(&'a self, session: &'a Session) -> &'a Environment {
        self.values
            .as_ref()
            .map_or(&session.environment, |pair| &pair.1)
    }

    fn commit(mut self, session: &mut Session) {
        if let Some((variables, exported)) = self.values.take() {
            session.variables = variables;
            session.environment = exported;
        }
    }

    fn assign(&mut self, name: &[u8], value: &[u8], export: bool) -> Result<()> {
        let (variables, exported) = self.values.as_mut().ok_or(-22)?;
        variables.set(name, value)?;
        if export || exported.get(name)?.is_some() {
            exported.set(name, value)?;
        }
        Ok(())
    }

    fn export(&mut self, name: &[u8]) -> Result<()> {
        let (variables, exported) = self.values.as_mut().ok_or(-22)?;
        if let Some(value) = variables.get(name)? {
            exported.set(name, value)
        } else {
            exported.set(name, b"")?;
            variables.set(name, b"")
        }
    }

    fn change(&mut self, name: &[u8], values: Option<&[Buffer<u8>]>) -> Result<u32> {
        let exporting = name == b"export";
        let syntax: &[u8] = if exporting {
            b"export [--] [NAME[=value]...]"
        } else {
            b"unset [--] [NAME...]"
        };
        let Some(values) = values else {
            return Ok(usage(syntax));
        };
        if exporting && values.is_empty() {
            for entry in self.values.as_ref().ok_or(-22)?.1.entries() {
                write(entry)?;
                write(b"\n")?;
            }
        }
        for operand in values {
            let assignment = exporting.then(|| split_entry(operand)).flatten();
            let key = assignment.map_or(&operand[..], |(key, _)| key);
            if !language::valid_name(key) {
                return Ok(usage(syntax));
            }
            if let Some((key, value)) = assignment {
                self.assign(key, value, true)?;
            } else if exporting {
                self.export(key)?;
            } else {
                let (variables, exported) = self.values.as_mut().ok_or(-22)?;
                variables.remove(key)?;
                exported.remove(key)?;
            }
        }
        Ok(0)
    }
}

fn exit_code(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    let mut code = 0u32;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        code = code * 10 + u32::from(byte - b'0');
        if code > 255 {
            return None;
        }
    }
    Some(code)
}

fn usage(syntax: &[u8]) -> u32 {
    let _ = diagnose(b"usage: ")
        .and_then(|()| diagnose(syntax))
        .and_then(|()| diagnose(b"\n"));
    2
}

#[derive(Debug)]
pub(super) enum EvalError {
    AliasCycle,
    Command(u32),
    Local(i64),
    Syntax(language::Syntax),
    Console(i64),
}

impl From<i64> for EvalError {
    fn from(code: i64) -> Self {
        Self::Local(code)
    }
}
impl From<language::Syntax> for EvalError {
    fn from(syntax: language::Syntax) -> Self {
        Self::Syntax(syntax)
    }
}

pub(super) fn join_path(directory: &[u8], name: &[u8]) -> Result<Buffer<u8>> {
    let mut path = copy(directory)?;
    if !path.is_empty() && !path.ends_with(b"/") {
        push(&mut path, b'/')?;
    }
    extend(&mut path, name)?;
    Ok(path)
}

pub(super) fn console(operation: u64, handle: u64) -> i64 {
    let query = p::ConsoleDesc {
        size: 64,
        version: 1,
        operation,
        handle,
        argument: 0,
        rights: 0,
        reserved: [0; 2],
    };
    // SAFETY: local, pointer-free queries; the kernel checks the supplied handle.
    unsafe { p::console_session(&query) }
}

struct Job {
    id: u64,
    command: Buffer<u8>,
    state: JobState,
}

enum JobState {
    Live(LiveJob, bool),
    Done(u32),
}

struct LiveJob {
    child: Handle,
    controller: Handle,
}

impl Job {
    fn stopped(&self) -> bool {
        matches!(self.state, JobState::Live(_, true))
    }

    fn refresh(&mut self) -> Result<()> {
        if let JobState::Live(live, _) = &self.state
            && let Some(result) = live.wait(true)?
        {
            self.state = JobState::Done(exit_status(&result));
        }
        Ok(())
    }

    fn status(&self) -> Result<u32> {
        match &self.state {
            JobState::Live(_, true) => Ok(STOPPED_STATUS),
            JobState::Live(live, false) => Ok(exit_status(&live.completed()?)),
            JobState::Done(result) => Ok(*result),
        }
    }
}

const STOPPED_STATUS: u32 = 148;

fn wait_foreground(
    live: &LiveJob,
    newline: bool,
) -> core::result::Result<(bool, u32, Effect), EvalError> {
    let (stopped, status) = match p::console_job_wait_stop(live.controller.0) {
        0 => (true, STOPPED_STATUS),
        1 => (
            false,
            foreground_status(&live.completed().map_err(EvalError::Console)?),
        ),
        code => return Err(EvalError::Console(code)),
    };
    Ok((
        stopped,
        status,
        finish_foreground(live, stopped || newline)?,
    ))
}

impl LiveJob {
    fn completed(&self) -> Result<p::WaitResult> {
        self.wait(false)?.ok_or(-5)
    }

    fn wait(&self, poll: bool) -> Result<Option<p::WaitResult>> {
        wait_completion(&self.child, poll)
    }
}

pub(super) fn wait_completion(child: &Handle, poll: bool) -> Result<Option<p::WaitResult>> {
    let mut result = p::WaitResult::default();
    let wait = p::WaitDesc {
        size: 64,
        version: 1,
        flags: if poll { p::WAIT_FINITE_DEADLINE } else { 0 },
        handles: &child.0 as *const _ as u64,
        count: 1,
        deadline_ns: 0,
        result: &mut result as *mut _ as u64,
        reserved: 0,
    };
    // SAFETY: the completion is owned and descriptor and result stay resident.
    match unsafe { p::process_wait(&wait as *const _ as u64) } {
        0 => Ok(Some(result)),
        -110 if poll => Ok(None),
        code => Err(code),
    }
}

fn job_id(bytes: &[u8]) -> Option<u64> {
    let bytes = bytes.strip_prefix(b"%").unwrap_or(bytes);
    if bytes.is_empty() {
        return None;
    }
    bytes.iter().try_fold(0u64, |id, &byte| {
        byte.is_ascii_digit().then_some(())?;
        id.checked_mul(10)?.checked_add(u64::from(byte - b'0'))
    })
}

fn job_number(id: u64) -> Result<()> {
    write(b"[")?;
    write(digits(id, &mut [0; 20]))?;
    write(b"]")
}

pub(super) fn exit_status(result: &p::WaitResult) -> u32 {
    match result.kind {
        p::PROCESS_EXITED => result.status as u32,
        p::PROCESS_FAULTED => 139,
        p::PROCESS_OUT_OF_MEMORY => 137,
        p::PROCESS_TERMINATED if result.detail == p::PROCESS_JOB_INTERRUPT => result.status as u32,
        _ => 143,
    }
}

fn foreground_status(result: &p::WaitResult) -> u32 {
    let diagnostic: &[u8] = match result.kind {
        p::PROCESS_EXITED => b"",
        p::PROCESS_TERMINATED if result.detail == p::PROCESS_JOB_INTERRUPT => b"",
        p::PROCESS_FAULTED => b"shell: child process faulted\n",
        p::PROCESS_OUT_OF_MEMORY => b"shell: child process ran out of memory\n",
        _ => b"shell: child process terminated abnormally\n",
    };
    let _ = diagnose(diagnostic);
    exit_status(result)
}

fn finish_foreground(live: &LiveJob, newline: bool) -> core::result::Result<Effect, EvalError> {
    let isolated = p::console_loan_isolated(live.controller.0);
    let output = console(14, 0);
    if !matches!(isolated, 0 | 1) || output < 0 || console(18, output as u64) != 1 {
        return Err(EvalError::Console(-5));
    }
    if newline {
        write(b"\n").map_err(EvalError::Console)?;
    }
    Ok(if isolated == 1 {
        Effect::Isolate
    } else {
        Effect::Preserve
    })
}

fn external(
    args: &[Buffer<u8>],
    variables: &Environment,
    mut spawn: impl FnMut(&[u8], &[p::Arg]) -> Result<Handle>,
) -> core::result::Result<Handle, EvalError> {
    let name = &args[0][..];
    if name.is_empty() {
        report_reason(b"shell", None, b"empty command");
        return Err(EvalError::Command(127));
    }
    let mut argv = Buffer::new();
    reserve(&mut argv, args.len())?;
    for word in args {
        argv.push(p::Arg {
            address: word.as_ptr() as u64,
            bytes: word.len() as u64,
        });
    }
    spawn_external(name, variables.get(b"PATH")?, |path| spawn(path, &argv))
}

fn live_job(child: Handle) -> core::result::Result<LiveJob, EvalError> {
    let controller = Handle::new(console(6, child.0)).map_err(EvalError::Console)?;
    Ok(LiveJob { child, controller })
}

pub(super) fn spawn_external(
    name: &[u8],
    search: Option<&[u8]>,
    mut spawn: impl FnMut(&[u8]) -> Result<Handle>,
) -> core::result::Result<Handle, EvalError> {
    let mut missing = -2;
    let mut unexecutable = None;
    let mut attempt = |path: &[u8]| -> Result<Option<Handle>> {
        match spawn(path) {
            Ok(handle) => Ok(Some(handle)),
            Err(-12) => Err(-12),
            Err(code) => {
                if matches!(code, -2 | -20) {
                    if name.contains(&b'/') {
                        missing = code;
                    }
                } else {
                    unexecutable.get_or_insert(code);
                }
                Ok(None)
            }
        }
    };
    if name.contains(&b'/') {
        if let Some(child) = attempt(name)? {
            return Ok(child);
        }
    } else if let Some(path) = search {
        for directory in path.split(|&b| b == b':') {
            if let Some(child) = attempt(&join_path(directory, name)?)? {
                return Ok(child);
            }
        }
    }
    if unexecutable.is_none() && !name.contains(&b'/') {
        report_reason(b"shell", Some(name), b"command not found");
    } else {
        report(b"shell", name, unexecutable.unwrap_or(missing));
    }
    Err(EvalError::Command(if unexecutable.is_some() {
        126
    } else {
        127
    }))
}

const HELP: &[u8] = b"Gultall shell: interactive commands and pipelines. Quotes and backslash preserve words.\n\
Run shell SCRIPT [ARG ...] to execute a text file. Use \"$@\" to forward its arguments.\n\
Use shift [N] to discard positional arguments. Scripts support multiline if/then/else/fi.\n\
Use test EXPR for string, integer and file predicates (see man test).\n\
Use && after success and || after failure. Pipelines bind before either operator.\n\
NAME=value sets a local variable; export NAME[=value] and unset NAME manage variables.\n\
$NAME, ${NAME}, $? and leading ~ expand. Unquoted values split on space, tab or newline.\n\
Leading NAME=value assignments apply only to the command.\n\
Builtins: alias, bg, cd, dirs, exit, export, fg, help, jobs, popd, pushd, shift, unalias, unset, wait.\n\
Append & to run an external command in the background. Ctrl+C interrupts the foreground job.\n\
Ctrl+Z stops the foreground job. jobs lists jobs. bg [%job] resumes a stopped job in the background.\n\
fg [%job] selects the latest or named job. wait [%job] collects jobs and reports 148 for a stop.\n\
Use | to connect commands and < FILE for input.\n\
Use > FILE to replace stdout and >> FILE to append it.\n\
Use 2> FILE to replace stderr and 2>> FILE to append it.\n\
Unquoted *, ? and bracket patterns expand pathnames. Use $(COMMAND) to capture stdout.\n\
Bare commands search PATH. Empty components select cwd. A slash selects a path.\n\
Tab completes names and paths. Up/Down recall history. Ctrl+R searches it backward.\n\
Ctrl+Left/Right move by word. Home/End move to the ends of the edit.\n\
Enter continues an incomplete command. Escape or Ctrl+C clears the edit.\n\
Ctrl+D exits on an empty line. Use man for external command documentation.\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_substitution_keeps_source_arguments_and_rejects_cycles() {
        let mut session = Session {
            status: 0,
            variables: Environment::new(),
            environment: Environment::new(),
            aliases: Buffer::new(),
            directories: Buffer::new(),
            jobs: RefCell::new(Buffer::new()),
            last_job: Cell::new(0),
            capture_effect: Cell::new(Effect::Local),
            capture_stopped: Cell::new(false),
            substitution: false,
            argv: &[],
            shifted: 0,
            script_line: None,
            job_control: true,
        };
        for (name, value) in [
            (b"x" as &[u8], b"y 'arg one'" as &[u8]),
            (b"y", b"echo"),
            (b"z", b"w"),
            (b"w", b"z"),
            (b"ls", b"ls -l"),
            (b"c", b"cat"),
            (b"longcommand", b"c"),
        ] {
            push(
                &mut session.aliases,
                Alias {
                    name: copy(name).unwrap(),
                    value: copy(value).unwrap(),
                },
            )
            .unwrap();
        }
        let line = session.alias_line(b"X=2 x '$VAL'").ok().flatten().unwrap();
        assert_eq!(&line.source[..], b"X=2 echo 'arg one' '$VAL'");
        assert!(session.alias_line(b"'x'").ok().unwrap().is_none());
        assert!(matches!(
            session.alias_line(b"z"),
            Err(EvalError::AliasCycle)
        ));
        let line = session.alias_line(b"ls path").ok().flatten().unwrap();
        assert_eq!(&line.source[..], b"ls -l path");
        assert!(session.alias_line(b"x").is_ok());
        assert!(super::super::growth_budget(0, || session.alias_line(b"x")).is_err());
        assert_eq!(session.alias_names().count(), 7);

        for (input, at) in [
            (&b" c < ''"[..], 5),
            (b" longcommand < ''", 15),
            (b" < '' longcommand", 3),
        ] {
            let Err(EvalError::Syntax(error)) = session.prepare_stage(input) else {
                panic!("expected a redirect diagnostic for {input:?}");
            };
            assert_eq!(error.at, at, "{input:?}");
            assert_eq!(error.reason, b"redirection requires one nonempty path");
        }

        for (definition, invocation, expected) in [
            (
                b"forecast=echo \"$RAIN\\\nBOW\"".as_slice(),
                b"forecast".as_slice(),
                b"echo \"$RAINBOW\"".as_slice(),
            ),
            (b"chain=fore\\\ncast", b"chain", b"echo \"$RAINBOW\""),
            (b"literal=echo 'a\\\nb'", b"literal", b"echo 'a\\\nb'"),
        ] {
            assert_eq!(session.alias(Some(&[copy(definition).unwrap()])), Ok(0));
            let line = session.alias_line(invocation).ok().flatten().unwrap();
            assert_eq!(&line.source[..], expected);
        }
        let redefine = [copy(b"forecast=echo \"$NEW\\\nVALUE\"").unwrap()];
        assert_eq!(
            super::super::growth_budget(0, || session.alias(Some(&redefine))),
            Err(-12)
        );
        let line = session.alias_line(b"forecast").ok().flatten().unwrap();
        assert_eq!(&line.source[..], b"echo \"$RAINBOW\"");
    }
}
