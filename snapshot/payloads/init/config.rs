//! Nonrecursive service schema parser. Strings decode in place and return
//! byte ranges, so moving a parsed job never invalidates its configuration.
use super::desktop::Handle;
use super::{Budget, Result, Storage};
use core::ops::Range;
use gultall_settings::jsonc::{Lexer, Token, unsigned};
use gultall_syscall::{self as p, Arg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Policy {
    Ignore,
    Once,
    Fatal,
    FatalNonzero,
    Respawn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum DesktopRole {
    #[default]
    Generic,
    Compositor,
    Client,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Scope {
    #[default]
    Boot,
    Login,
    Request,
    Maintenance,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Activation {
    #[default]
    Boot,
    Login,
    GreeterRequest,
    DesktopAttachment,
    DesktopReady,
    Maintenance,
}

pub(super) enum Grant {
    System(u64),
    Session(u64),
    DiagnosticSeat {
        rights: u64,
        subscription: Option<Handle>,
    },
    ForegroundConsole,
    CrashConsumer,
    RunasBroker,
    Greeter,
    DesktopShell,
    StorageFixture,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Signal {
    Target,
    Attachment,
    Desktop,
}

pub(super) struct Condition {
    pub name: Range<usize>,
    pub signal: Signal,
}

pub(super) struct Target {
    pub scope: Scope,
    pub members: Storage<Range<usize>>,
    pub ready_after: Storage<Condition>,
}

pub(super) struct Config {
    pub path: Range<usize>,
    pub enabled: bool,
    // Argument descriptors initially hold byte offsets. The runtime seals
    // them into addresses only after the backing file stops changing.
    pub args: Storage<Arg>,
    pub grants: Storage<Grant>,
    pub policy: Policy,
    pub delay_ms: u64,
    pub restart_limit: Option<u64>,
    pub startup_completed: bool,
    pub after_startup: bool,
    pub input_profile: Option<u64>,
    pub desktop_role: DesktopRole,
    pub scope: Scope,
    pub activation: Activation,
    pub after: Storage<Condition>,
    pub binds_to: Storage<Condition>,
}

struct Parser<'a>(Lexer<'a>);

const INVALID: i64 = -22;

impl Parser<'_> {
    fn take(&mut self, punctuation: u8) -> Result<()> {
        if self.0.token != Token::Punctuation(punctuation) {
            return Err(INVALID);
        }
        self.0.advance()
    }

    fn items(&mut self, end: u8, mut item: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        while self.0.token != Token::Punctuation(end) {
            item(self)?;
            if self.0.token != Token::Punctuation(end) {
                self.take(b',')?;
            }
        }
        self.0.advance()
    }

    fn text(&mut self) -> Result<Range<usize>> {
        let Token::String(range) = &self.0.token else {
            return Err(INVALID);
        };
        let range = range.clone();
        if self.0.bytes[range.clone()].contains(&0) {
            return Err(INVALID);
        }
        self.0.advance()?;
        Ok(range)
    }

    fn value(&mut self) -> Result<&[u8]> {
        let range = self.text()?;
        Ok(&self.0.bytes[range])
    }

    fn number(&mut self) -> Result<u64> {
        let Token::Number(range) = &self.0.token else {
            return Err(INVALID);
        };
        let value = unsigned(&self.0.bytes[range.clone()]).ok_or(INVALID)?;
        self.0.advance()?;
        Ok(value)
    }

    fn field(&mut self, names: &[&[u8]], seen: &mut u16) -> Result<usize> {
        let key = self.text()?;
        self.take(b':')?;
        let field = names
            .iter()
            .position(|&name| self.0.bytes[key.clone()] == *name)
            .ok_or(INVALID)?;
        if *seen & (1 << field) != 0 {
            return Err(INVALID);
        }
        *seen |= 1 << field;
        Ok(field)
    }

    fn scope(&mut self) -> Result<Scope> {
        match self.value()? {
            b"boot" => Ok(Scope::Boot),
            b"login" => Ok(Scope::Login),
            b"request" => Ok(Scope::Request),
            b"maintenance" => Ok(Scope::Maintenance),
            _ => Err(INVALID),
        }
    }

    fn names(&mut self, budget: &mut Budget) -> Result<Storage<Range<usize>>> {
        let mut names = Storage::new();
        self.take(b'[')?;
        self.items(b']', |p| {
            let name = p.text()?;
            if name.is_empty() || p.0.bytes[name.clone()].contains(&b'/') {
                return Err(INVALID);
            }
            names.push(name, budget)
        })?;
        Ok(names)
    }

    fn conditions(&mut self, budget: &mut Budget) -> Result<Storage<Condition>> {
        let mut conditions = Storage::new();
        self.take(b'[')?;
        self.items(b']', |p| {
            p.take(b'{')?;
            let mut seen = 0;
            let mut name = 0..0;
            let mut signal = Signal::Target;
            p.items(b'}', |p| {
                match p.field(&[b"service", b"target", b"ready"], &mut seen)? {
                    0 | 1 => name = p.text()?,
                    2 => {
                        signal = match p.value()? {
                            b"private-attachment" => Signal::Attachment,
                            b"public-desktop" => Signal::Desktop,
                            _ => return Err(INVALID),
                        }
                    }
                    _ => unreachable!(),
                }
                Ok(())
            })?;
            if name.is_empty() || p.0.bytes[name.clone()].contains(&b'/') || !matches!(seen, 2 | 5)
            {
                return Err(INVALID);
            }
            conditions.push(Condition { name, signal }, budget)
        })?;
        Ok(conditions)
    }

    fn grants(&mut self, budget: &mut Budget, legacy: bool) -> Result<Storage<Grant>> {
        let mut grants = Storage::new();
        self.take(b'[')?;
        self.items(b']', |p| {
            p.take(b'{')?;
            let mut seen = 0;
            let mut name = 0..0;
            let mut operations = 0;
            let mut old_rights = None;
            p.items(b'}', |p| {
                match p.field(&[b"name", b"operations", b"rights"], &mut seen)? {
                    0 => name = p.text()?,
                    1 => {
                        p.take(b'[')?;
                        p.items(b']', |p| {
                            let op = p.text()?;
                            let right = match &p.0.bytes[op] {
                                b"lookup" => p::LOOKUP,
                                b"publish" => p::PUBLISH,
                                b"consume" => p::SEAT_CONSUME,
                                b"output" => p::SEAT_OUTPUT,
                                _ => return Err(INVALID),
                            };
                            if operations & right != 0 {
                                return Err(INVALID);
                            }
                            operations |= right;
                            Ok(())
                        })?;
                    }
                    2 if legacy => old_rights = Some(p.number()?),
                    _ => return Err(INVALID),
                }
                Ok(())
            })?;
            let name = &p.0.bytes[name];
            let grant = match (name, seen) {
                (b"system" | b"session", 3 | 5) => {
                    let rights = old_rights.unwrap_or(operations);
                    if rights & !(p::LOOKUP | p::PUBLISH) != 0 {
                        return Err(INVALID);
                    }
                    if name == b"system" {
                        Grant::System(rights)
                    } else {
                        Grant::Session(rights)
                    }
                }
                (b"default-seat", 3 | 5) if matches!(old_rights.unwrap_or(operations), 4 | 20) => {
                    Grant::DiagnosticSeat {
                        rights: old_rights.unwrap_or(operations),
                        subscription: None,
                    }
                }
                (b"default-console", 1) | (b"default-console", 5)
                    if old_rights.unwrap_or(63) == 63 =>
                {
                    Grant::ForegroundConsole
                }
                (b"crash-history-consumer", 1) | (b"crash-history-consumer", 5)
                    if old_rights.unwrap_or(1) == 1 =>
                {
                    Grant::CrashConsumer
                }
                (b"runas-broker", 1) | (b"runas-broker", 5) if old_rights.unwrap_or(2) == 2 => {
                    Grant::RunasBroker
                }
                (b"greeter-request", 1) | (b"greeter-request", 5)
                    if old_rights.unwrap_or(1) == 1 =>
                {
                    Grant::Greeter
                }
                (b"desktop-shell-channel", 1) | (b"desktop-shell-channel", 5)
                    if old_rights.unwrap_or(1) == 1 =>
                {
                    Grant::DesktopShell
                }
                (b"qualification-storage-fixture", 1) | (b"qualification-storage-fixture", 5)
                    if old_rights.unwrap_or(1) == 1 =>
                {
                    Grant::StorageFixture
                }
                _ => return Err(INVALID),
            };
            grants.push(grant, budget)
        })?;
        Ok(grants)
    }
}

#[cfg(not(test))]
pub(super) fn automatic_account(bytes: &mut [u8]) -> Result<u32> {
    let mut p = Parser(Lexer::new(bytes));
    p.0.advance()?;
    p.take(b'{')?;
    let mut seen = 0;
    let mut id = 0;
    p.items(b'}', |parser| {
        let field = parser.field(&[b"version", b"account_id"], &mut seen)?;
        let value = parser.number()?;
        match field {
            0 if value != 1 => return Err(-95),
            1 => id = u32::try_from(value).map_err(|_| INVALID)?,
            _ => {}
        }
        Ok(())
    })?;
    if seen == 3 && p.0.token == Token::End {
        Ok(id)
    } else {
        Err(INVALID)
    }
}

#[cfg(not(test))]
pub(super) fn greeter_device(bytes: &mut [u8]) -> Result<&[u8]> {
    let mut p = Parser(Lexer::new(bytes));
    p.0.advance()?;
    p.take(b'{')?;
    let mut seen = 0;
    let mut device = 0..0;
    p.items(b'}', |parser| {
        match parser.field(&[b"version", b"device"], &mut seen)? {
            0 if parser.number()? != 1 => return Err(-95),
            1 => device = parser.text()?,
            _ => (),
        }
        Ok(())
    })?;
    let end = p.0.token == Token::End;
    let name = &bytes[device];
    if seen == 3
        && end
        && name
            .strip_prefix(b"/dev/graphics-")
            .is_some_and(|id| id.len() == 6 && id.iter().all(u8::is_ascii_hexdigit))
    {
        Ok(name)
    } else {
        Err(INVALID)
    }
}

pub(super) fn parse_target(bytes: &mut [u8], budget: &mut Budget) -> Result<Target> {
    let mut p = Parser(Lexer::new(bytes));
    p.0.advance()?;
    p.take(b'{')?;
    let mut version = 0;
    let mut seen = 0;
    let mut target = Target {
        scope: Scope::Boot,
        members: Storage::new(),
        ready_after: Storage::new(),
    };
    p.items(b'}', |p| {
        match p.field(
            &[b"version", b"scope", b"members", b"ready_after"],
            &mut seen,
        )? {
            0 => version = p.number()?,
            1 => target.scope = p.scope()?,
            2 => target.members = p.names(budget)?,
            3 => target.ready_after = p.conditions(budget)?,
            _ => unreachable!(),
        }
        Ok(())
    })?;
    if version == 2 && (seen & 7) == 7 && p.0.token == Token::End {
        Ok(target)
    } else {
        Err(INVALID)
    }
}

/// The bootstrap directories have already been validated to grant LOOKUP and
/// PUBLISH. Resolve named service grants to typed sources, retaining order.
#[cfg(test)]
pub(super) fn parse(bytes: &mut [u8], budget: &mut Budget) -> Result<Config> {
    parse_service(bytes, budget, false)
}

/// Retained flat machine records may still use their original rights masks.
/// The legacy masks are accepted only for the exact historical capabilities.
pub(super) fn parse_service(bytes: &mut [u8], budget: &mut Budget, legacy: bool) -> Result<Config> {
    let mut p = Parser(Lexer::new(bytes));
    p.0.advance()?;
    p.take(b'{')?;
    let mut config = Config {
        path: 0..0,
        enabled: true,
        args: Storage::new(),
        grants: Storage::new(),
        policy: Policy::Ignore,
        delay_ms: 1000,
        restart_limit: None,
        startup_completed: false,
        after_startup: false,
        input_profile: None,
        desktop_role: DesktopRole::Generic,
        scope: Scope::Boot,
        activation: Activation::Boot,
        after: Storage::new(),
        binds_to: Storage::new(),
    };
    let mut seen = 0;
    let mut version = 0;
    p.items(b'}', |p| {
        match p.field(
            &[
                b"version",
                b"path",
                b"args",
                b"wait",
                b"grants",
                b"restart_delay_ms",
                b"startup",
                b"start",
                b"input_authority",
                b"desktop",
                b"enabled",
                b"scope",
                b"after",
                b"binds_to",
                b"restart_limit",
            ],
            &mut seen,
        )? {
            0 => version = p.number()?,
            1 => {
                config.path = p.text()?;
                if config.path.is_empty() {
                    return Err(INVALID);
                }
            }
            2 => {
                p.take(b'[')?;
                p.items(b']', |p| {
                    let range = p.text()?;
                    config.args.push(
                        Arg {
                            address: range.start as u64,
                            bytes: range.len() as u64,
                        },
                        budget,
                    )
                })?;
            }
            3 => {
                config.policy = match p.value()? {
                    b"ignore" => Policy::Ignore,
                    b"once" => Policy::Once,
                    b"fatal" => Policy::Fatal,
                    b"fatal_nonzero" => Policy::FatalNonzero,
                    b"respawn" => Policy::Respawn,
                    _ => return Err(INVALID),
                }
            }
            4 => config.grants = p.grants(budget, legacy)?,
            5 => config.delay_ms = p.number()?,
            6 if p.value()? == b"completed" => config.startup_completed = true,
            7 => match p.value()? {
                b"immediate" => (),
                b"after-startup" => config.after_startup = true,
                b"login" => config.activation = Activation::Login,
                b"greeter-request" => config.activation = Activation::GreeterRequest,
                b"desktop-attachment" => config.activation = Activation::DesktopAttachment,
                b"desktop-ready" => config.activation = Activation::DesktopReady,
                b"maintenance" => config.activation = Activation::Maintenance,
                _ => return Err(INVALID),
            },
            8 => {
                let profile = p.number()?;
                if profile & !25 != 0 {
                    return Err(INVALID);
                }
                config.input_profile = Some(profile);
            }
            9 => {
                config.desktop_role = match p.value()? {
                    b"compositor" => DesktopRole::Compositor,
                    b"client" => DesktopRole::Client,
                    _ => return Err(INVALID),
                }
            }
            10 => {
                let Token::Boolean(enabled) = p.0.token else {
                    return Err(INVALID);
                };
                config.enabled = enabled;
                p.0.advance()?;
            }
            11 => config.scope = p.scope()?,
            12 => config.after = p.conditions(budget)?,
            13 => config.binds_to = p.conditions(budget)?,
            14 => config.restart_limit = Some(p.number()?),
            _ => return Err(INVALID),
        }
        Ok(())
    })?;
    if p.0.token == Token::End && seen == (1 << 10) && !config.enabled {
        return Ok(config);
    }
    if p.0.token != Token::End
        || !matches!(version, 1 | 2)
        || seen & 31 != 31
        || (seen & 32 != 0 && config.policy != Policy::Respawn)
        || (config.policy == Policy::Respawn
            && !(100..=u64::MAX / 1_000_000).contains(&config.delay_ms))
        || (config.startup_completed
            && (config.after_startup
                || !matches!(config.policy, Policy::Once | Policy::FatalNonzero)))
        || (config.input_profile.is_none()
            && config
                .grants
                .iter()
                .any(|g| matches!(g, Grant::DiagnosticSeat { .. })))
    {
        return Err(INVALID);
    }
    if config.restart_limit.is_some()
        && (version != 2 || config.desktop_role != DesktopRole::Compositor)
    {
        return Err(INVALID);
    }
    if config.desktop_role != DesktopRole::Generic
        && (!config.after_startup || config.startup_completed || config.input_profile.is_some())
    {
        return Err(INVALID);
    }
    if config
        .grants
        .iter()
        .any(|grant| matches!(grant, Grant::CrashConsumer))
        && (version != 2
            || config.desktop_role != DesktopRole::Generic
            || config.startup_completed
            || config.input_profile.is_some()
            || config.activation != Activation::Boot
            || !matches!(&*config.grants, [Grant::CrashConsumer]))
    {
        return Err(INVALID);
    }
    if config
        .grants
        .iter()
        .any(|grant| matches!(grant, Grant::StorageFixture))
        && (version != 2
            || config.activation != Activation::Boot
            || config.desktop_role != DesktopRole::Generic
            || config.startup_completed
            || config.input_profile.is_some()
            || !matches!(&*config.grants, [Grant::StorageFixture]))
    {
        return Err(INVALID);
    }
    let required_scope = match config.activation {
        Activation::Boot if config.desktop_role == DesktopRole::Compositor && version == 2 => {
            Scope::Login
        }
        Activation::Boot => Scope::Boot,
        Activation::Login | Activation::DesktopAttachment | Activation::DesktopReady => {
            Scope::Login
        }
        Activation::GreeterRequest => Scope::Request,
        Activation::Maintenance => Scope::Maintenance,
    };
    if config.scope != required_scope || (seen & (7 << 11) != 0 && version != 2) {
        return Err(INVALID);
    }
    if config.activation != Activation::Boot
        && (version != 2
            || config.desktop_role != DesktopRole::Generic
            || config.startup_completed
            || config.input_profile.is_some())
    {
        return Err(INVALID);
    }
    // These are grant source constraints. A login can contain arbitrary
    // jobs and policies, but its broker endpoint belongs to that login.
    for grant in config.grants.iter() {
        let available = match grant {
            Grant::RunasBroker => config.activation == Activation::Login,
            Grant::Greeter => config.scope == Scope::Request,
            Grant::DesktopShell => {
                config.scope == Scope::Login && config.activation != Activation::Boot
            }
            Grant::ForegroundConsole => {
                config.desktop_role != DesktopRole::Client
                    && matches!(config.scope, Scope::Boot | Scope::Maintenance)
            }
            Grant::System(_) | Grant::Session(_) => matches!(
                config.scope,
                Scope::Boot | Scope::Login | Scope::Maintenance
            ),
            Grant::DiagnosticSeat { .. } | Grant::CrashConsumer | Grant::StorageFixture => {
                config.scope == Scope::Boot
            }
        };
        if !available {
            return Err(INVALID);
        }
    }
    if config.grants.iter().any(|grant| {
        matches!(
            grant,
            Grant::Greeter | Grant::RunasBroker | Grant::DesktopShell
        )
    }) && config.grants.len() != 1
    {
        // These native protocols have a fixed startup grant layout.
        return Err(INVALID);
    }
    // The compositor role supplies its fixed protocol grants. The client
    // role only selects a readiness gate and has no implicit authority.
    if config.desktop_role == DesktopRole::Compositor && !config.grants.is_empty() {
        return Err(INVALID);
    }
    Ok(config)
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
