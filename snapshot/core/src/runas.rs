//! Strict schema and matching semantics for the installed runas policy.
//! Callers must validate the complete input before committing any effects.

use super::jsonc::{Lexer, Text, Token, unsigned};
use core::{num::NonZeroU16, ops::Range};

type Result<T> = core::result::Result<T, i64>;
pub type AccountId = [u8; 16];
const INVALID: i64 = -22;

/// Ordered from most to least restrictive. Timeout durations sort from
/// shortest to longest so the minimum of the matches is the effective mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Authentication {
    Always,
    Timeout(NonZeroU16),
    Never,
}

struct Rule {
    caller: Option<AccountId>,
    target: AccountId,
    direct: bool,
    action: Range<usize>,
    authentication: Authentication,
}

/// Inputs from authenticated caller state and the resolved program. Supply
/// a protected path only if the exact image and its path were bound during
/// executable admission and the caller cannot substitute either.
pub struct Request<'a> {
    pub caller: AccountId,
    pub target: AccountId,
    pub direct: bool,
    pub protected_path: Option<&'a [u8]>,
}

/// Validate a complete JSONC file in a private writable copy. No allocation
/// is needed. String escape decoding mutates the copy even on error.
pub fn validate(input: &mut [u8]) -> Result<()> {
    validate_backing(input)
}

/// Validate and evaluate the complete policy. The caller first establishes
/// the human login and account eligibility. None means no rule grants access.
pub fn authorization(input: &mut [u8], request: &Request<'_>) -> Result<Option<Authentication>> {
    authorization_decision(input, request).map(|decision| decision.map(|decision| decision.mode))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Decision {
    pub mode: Authentication,
    /// At least one exact executable selector matched. Otherwise all
    /// applicable rules used the wildcard action.
    pub exact: bool,
}

pub struct Policy {
    pub decision: Option<Decision>,
    pub require_persistent_audit: bool,
    rules: usize,
}

pub fn authorization_decision(input: &mut [u8], request: &Request<'_>) -> Result<Option<Decision>> {
    evaluate(input, request).map(|policy| policy.decision)
}

pub fn evaluate(input: &mut [u8], request: &Request<'_>) -> Result<Policy> {
    parse(input, Some(request))
}

pub fn requires_persistent_audit(input: &mut [u8]) -> Result<bool> {
    parse(input, None).map(|policy| policy.require_persistent_audit)
}

/// Validate a policy stored in private mutable, possibly segmented backing.
pub fn validate_backing(input: &mut (impl Text + ?Sized)) -> Result<()> {
    parse(input, None).map(|_| ())
}

/// Count rules while validating a private mutable policy copy.
pub fn rule_count(input: &mut [u8]) -> Result<usize> {
    parse(input, None).map(|policy| policy.rules)
}

fn parse(input: &mut (impl Text + ?Sized), request: Option<&Request<'_>>) -> Result<Policy> {
    let mut parser = Parser(Lexer::with_backing(input, true));
    parser.0.advance()?;
    let mut version_seen = false;
    let mut rules_seen = false;
    let mut require_persistent_audit = None;
    let mut count = 0usize;
    let mut decision: Option<Decision> = None;
    parser.items(b'{', b'}', |p| {
        let key = p.text()?;
        p.take(b':')?;
        if !version_seen && p.0.equals(key.clone(), b"version") {
            version_seen = true;
            if p.integer()? == 1 {
                Ok(())
            } else {
                Err(INVALID)
            }
        } else if require_persistent_audit.is_none()
            && p.0.equals(key.clone(), b"require_persistent_audit")
        {
            let Token::Boolean(value) = p.0.token else {
                return Err(INVALID);
            };
            require_persistent_audit = Some(value);
            p.0.advance()
        } else if !rules_seen && p.0.equals(key, b"rules") {
            rules_seen = true;
            p.items(b'[', b']', |p| {
                let rule = p.rule()?;
                count = count.checked_add(1).ok_or(INVALID)?;
                if let Some(request) = request
                    && rule.caller.is_none_or(|caller| caller == request.caller)
                    && rule.target == request.target
                    && (!rule.direct || request.direct)
                    && (p.0.equals(rule.action.clone(), b"*")
                        || request
                            .protected_path
                            .is_some_and(|path| p.0.equals(rule.action.clone(), path)))
                {
                    let mode = rule.authentication;
                    let exact = !p.0.equals(rule.action, b"*");
                    decision =
                        Some(
                            decision.map_or(Decision { mode, exact }, |previous| Decision {
                                mode: mode.min(previous.mode),
                                exact: exact || previous.exact,
                            }),
                        );
                }
                Ok(())
            })
        } else {
            Err(INVALID)
        }
    })?;
    if !version_seen || !rules_seen || parser.0.token != Token::End {
        return Err(INVALID);
    }
    Ok(Policy {
        decision,
        require_persistent_audit: require_persistent_audit.unwrap_or(false),
        rules: count,
    })
}

struct Parser<'a, B: Text + ?Sized>(Lexer<'a, B>);

impl<B: Text + ?Sized> Parser<'_, B> {
    fn take(&mut self, byte: u8) -> Result<()> {
        if self.0.token != Token::Punctuation(byte) {
            return Err(INVALID);
        }
        self.0.advance()
    }

    fn items(
        &mut self,
        start: u8,
        end: u8,
        mut item: impl FnMut(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.take(start)?;
        while self.0.token != Token::Punctuation(end) {
            item(self)?;
            if self.0.token != Token::Punctuation(end) {
                self.take(b',')?;
            }
        }
        self.take(end)
    }

    fn text(&mut self) -> Result<Range<usize>> {
        let Token::String(range) = &self.0.token else {
            return Err(INVALID);
        };
        let range = range.clone();
        self.0.advance()?;
        Ok(range)
    }

    fn integer(&mut self) -> Result<u64> {
        let Token::Number(range) = &self.0.token else {
            return Err(INVALID);
        };
        let mut digits = [0; 20];
        let bytes = digits.get_mut(..range.len()).ok_or(INVALID)?;
        self.0.bytes.read(range.start, bytes);
        let value = unsigned(bytes).ok_or(INVALID)?;
        self.0.advance()?;
        Ok(value)
    }

    fn uuid(&mut self, value: Range<usize>) -> Result<AccountId> {
        let mut bytes = [0; 36];
        if value.len() != bytes.len() {
            return Err(INVALID);
        }
        self.0.bytes.read(value.start, &mut bytes);
        uuid(&bytes)
    }

    fn rule(&mut self) -> Result<Rule> {
        let mut caller = None;
        let mut target = None;
        let mut action = None;
        let mut direct = None;
        let mut authentication = None;
        let mut timeout = None;
        self.items(b'{', b'}', |p| {
            let key = p.text()?;
            p.take(b':')?;
            let field = [
                b"identity".as_slice(),
                b"target",
                b"action",
                b"require_direct_login",
                b"authentication",
                b"timeout_seconds",
            ]
            .iter()
            .position(|candidate| p.0.equals(key.clone(), candidate))
            .ok_or(INVALID)?;
            match field {
                0 if caller.is_none() => {
                    let value = p.text()?;
                    caller = Some(if p.0.equals(value.clone(), b"*") {
                        None
                    } else {
                        Some(p.uuid(value)?)
                    });
                }
                1 if target.is_none() => {
                    let value = p.text()?;
                    target = Some(p.uuid(value)?);
                }
                2 if action.is_none() => {
                    let value = p.text()?;
                    if !(p.0.equals(value.clone(), b"*")
                        || value.len() > 1
                            && p.0.get(value.start) == Some(b'/')
                            && !value.clone().any(|at| p.0.get(at) == Some(0)))
                    {
                        return Err(INVALID);
                    }
                    action = Some(value);
                }
                3 if direct.is_none() => {
                    let Token::Boolean(value) = p.0.token else {
                        return Err(INVALID);
                    };
                    direct = Some(value);
                    p.0.advance()?;
                }
                4 if authentication.is_none() => {
                    authentication = Some(p.text()?);
                }
                5 if timeout.is_none() => {
                    let value = p.integer()?;
                    if !(1..=3600).contains(&value) {
                        return Err(INVALID);
                    }
                    timeout = NonZeroU16::new(value as u16);
                }
                _ => return Err(INVALID),
            }
            Ok(())
        })?;
        let mode = authentication.ok_or(INVALID)?;
        let authentication = match timeout {
            None if self.0.equals(mode.clone(), b"always") => Authentication::Always,
            None if self.0.equals(mode.clone(), b"never") => Authentication::Never,
            Some(seconds) if self.0.equals(mode, b"timeout") => Authentication::Timeout(seconds),
            _ => return Err(INVALID),
        };
        Ok(Rule {
            caller: caller.ok_or(INVALID)?,
            target: target.ok_or(INVALID)?,
            action: action.ok_or(INVALID)?,
            direct: direct.unwrap_or(false),
            authentication,
        })
    }
}

fn uuid(bytes: &[u8]) -> Result<AccountId> {
    if bytes.len() != 36 || [8, 13, 18, 23].iter().any(|&at| bytes[at] != b'-') {
        return Err(INVALID);
    }
    let mut output = [0; 16];
    let mut digits = bytes
        .iter()
        .enumerate()
        .filter_map(|(at, &byte)| (!matches!(at, 8 | 13 | 18 | 23)).then_some(byte));
    for byte in &mut output {
        let digit = |next: Option<u8>| char::from(next?).to_digit(16);
        let high = digit(digits.next()).ok_or(INVALID)?;
        let low = digit(digits.next()).ok_or(INVALID)?;
        *byte = (high * 16 + low) as u8;
    }
    if output == [0; 16] {
        return Err(INVALID);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::{format, string::String};

    const TARGET: &str = "03030303-0303-0303-0303-030303030303";
    const CALLER: &str = "02020202-0202-0202-0202-020202020202";

    fn rule(caller: &str, action: &str, auth: &str, extra: &str) -> String {
        format!(
            r#"{{"identity":"{caller}","target":"{TARGET}","action":"{action}","authentication":"{auth}"{extra}}}"#,
        )
    }

    fn decision(
        rules: &[String],
        direct: bool,
        path: Option<&[u8]>,
    ) -> Result<Option<Authentication>> {
        let policy = format!(
            r#"{{"version":1, /* installed */ "rules":[{}]}}"#,
            rules.join(",")
        );
        authorization(
            &mut policy.into_bytes(),
            &Request {
                caller: [2; 16],
                target: [3; 16],
                direct,
                protected_path: path,
            },
        )
    }

    #[test]
    fn uses_strictest_match_independent_of_rule_order() {
        let mut rules = [
            rule("*", "*", "never", ""),
            rule(CALLER, "*", "timeout", r#","timeout_seconds":3600"#),
            rule(CALLER, "*", "timeout", r#","timeout_seconds":1"#),
        ];
        for _ in 0..3 {
            assert_eq!(
                decision(&rules, false, None),
                Ok(Some(Authentication::Timeout(NonZeroU16::MIN))),
            );
            rules.rotate_left(1);
        }
        let always = rule("*", "*", "always", "");
        assert_eq!(
            decision(&[always, rules[0].clone()], true, None),
            Ok(Some(Authentication::Always))
        );
    }

    #[test]
    fn direct_and_protected_image_conditions_are_independent() {
        let rules = [rule(
            CALLER,
            "/bin/editor",
            "always",
            r#","require_direct_login":true"#,
        )];
        assert_eq!(
            decision(&rules, true, Some(b"/bin/editor")),
            Ok(Some(Authentication::Always))
        );
        assert_eq!(decision(&rules, false, Some(b"/bin/editor")), Ok(None));
        assert_eq!(decision(&rules, true, None), Ok(None));
        assert_eq!(decision(&rules, true, Some(b"/bin/shell")), Ok(None));
        assert_eq!(decision(&[], true, None), Ok(None));
    }

    #[test]
    fn rejects_invalid_rules_without_returning_partial_grants() {
        for extra in [
            "",
            r#","timeout_seconds":0"#,
            r#","timeout_seconds":3601"#,
            r#","timeout_seconds":1.0"#,
            r#","timeout_seconds":1,"timeout_seconds":2"#,
            r#","timeout_seconds":1,"unknown":true"#,
            r#","timeout_seconds":1,"identit\u0079":"*""#,
        ] {
            assert_eq!(
                decision(
                    &[
                        rule("*", "*", "never", ""),
                        rule("*", "*", "timeout", extra)
                    ],
                    true,
                    None
                ),
                Err(INVALID)
            );
        }
        for input in [
            br#"{"version":1, "version":1, "rules":[]}"#.as_slice(),
            br#"{"version":1, "rules":[], "rules":[]}"#,
            br#"{"version":2, "rules":[]}"#,
            br#"{"rules":[]}"#,
            br#"{"version":1, "rules":[]} null"#,
            br#"{"version":1, "rules":[], "require_persistent_audit":"true"}"#,
            br#"{"version":1, "rules":[], "require_persistent_audit":false, "require_persistent_audit":true}"#,
        ] {
            assert_eq!(validate(&mut input.to_vec()), Err(INVALID));
        }
    }

    #[test]
    fn audit_persistence_is_opt_in_and_independent_of_rule_order() {
        let mut strict = *br#"{"require_persistent_audit":true,"version":1,"rules":[]}"#;
        assert_eq!(requires_persistent_audit(&mut strict), Ok(true));
        for (option, expected) in [
            ("", false),
            (r#","require_persistent_audit":false"#, false),
            (r#","require_persistent_audit":true"#, true),
        ] {
            let mut bytes = format!(
                r#"{{"version":1,"rules":[{}]{option}}}"#,
                rule(CALLER, "*", "always", ""),
            )
            .into_bytes();
            let policy = evaluate(
                &mut bytes,
                &Request {
                    caller: [2; 16],
                    target: [3; 16],
                    direct: true,
                    protected_path: None,
                },
            )
            .unwrap();
            assert_eq!(policy.require_persistent_audit, expected);
            assert_eq!(policy.decision.unwrap().mode, Authentication::Always);
        }
    }
}
