use super::{Budget, DesktopRole, Grant, Policy, parse};
use std::{fs, path::Path};

const BASE: &str =
    r#"{"version":1,"path":"/bin/worker","args":["worker"],"wait":"once","grants":[]}"#;

fn extra(fields: &str) -> String {
    format!("{},{fields}}}", &BASE[..BASE.len() - 1])
}

fn valid(text: &str) -> bool {
    parse(&mut text.as_bytes().to_vec(), &mut Budget::default()).is_ok()
}

#[test]
fn shipped_services() {
    for entry in fs::read_dir(Path::new(".").join("config/init")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "jsonc") {
            assert!(
                parse(&mut fs::read(&path).unwrap(), &mut Budget::default()).is_ok(),
                "{path:?}"
            );
        }
    }
}

#[test]
fn comments_trailing_commas_unicode_and_empty_args() {
    let mut bytes = r#"/* header */ {"version":1,"path":"/bin/worker",
        "args":["", "with spaces", "\ud83d\udc27", "\t", "café",],
        "wait":"once","grants":[],} // end"#
        .as_bytes()
        .to_vec();
    let config = parse(&mut bytes, &mut Budget::default()).unwrap();
    assert_eq!(&bytes[config.path], b"/bin/worker");
    let args: Vec<_> = config
        .args
        .iter()
        .map(|arg| {
            let start = arg.address as usize;
            &bytes[start..start + arg.bytes as usize]
        })
        .collect();
    assert_eq!(
        args,
        ["", "with spaces", "🐧", "\t", "café"].map(str::as_bytes)
    );
}

#[test]
fn malformed_or_unauthorized_services() {
    let cases = [
        BASE.replace("\"version\":1", "\"version\":3"),
        extra(r#""argument":0"#),
        BASE.replace(r#"["worker"]"#, "3"),
        BASE.replace("\"once\"", "\"unknown\""),
        extra(r#""restart_delay_ms":100"#),
        extra(r#""version":1"#),
        BASE.replace("\"version\":1", "\"version\":01"),
        BASE.replace("\"version\":1", "\"version\":18446744073709551616"),
        BASE.replace("worker\"", "worker\\u0000\""),
        BASE.replace("worker\"", "worker\\ud800\""),
        BASE.replace("worker\"", "worker\\udc00\""),
        BASE.replace("worker\"", "worker\x01\""),
        format!("{BASE}/* unfinished"),
        BASE.replace(
            r#"["worker"]"#,
            &format!("{}0{}", "[".repeat(100000), "]".repeat(100000)),
        ),
        BASE.replace(
            r#""grants":[]"#,
            r#""grants":[{"name":"system","rights":4}]"#,
        ),
        BASE.replace(
            r#""grants":[]"#,
            r#""grants":[{"name":"invented","rights":1}]"#,
        ),
        extra(r#""input_authority":2"#),
        extra(r#""input_authority":true"#),
        extra(r#""desktop":"compositor""#),
    ];
    for text in cases {
        assert!(!valid(&text), "{:.80}", text);
    }
    let mut malformed = BASE.as_bytes().to_vec();
    let start = malformed
        .windows(6)
        .position(|bytes| bytes == b"worker")
        .unwrap();
    malformed.splice(start..start + 2, [0xc0, 0xaf]);
    assert!(parse(&mut malformed, &mut Budget::default()).is_err());
}

#[test]
fn startup_modes_and_restart_delay() {
    let respawn = BASE.replace("\"once\"", "\"respawn\"");
    let config = parse(&mut respawn.clone().into_bytes(), &mut Budget::default()).unwrap();
    assert_eq!(config.policy, Policy::Respawn);
    assert_eq!(config.delay_ms, 1000);
    for (delay, okay) in [(0, false), (99, false), (100, true), (u64::MAX, false)] {
        let text =
            extra(&format!(r#""restart_delay_ms":{delay}"#)).replace("\"once\"", "\"respawn\"");
        assert_eq!(valid(&text), okay);
    }
    for (policy, okay) in [
        ("once", true),
        ("fatal_nonzero", true),
        ("ignore", false),
        ("respawn", false),
        ("fatal", false),
    ] {
        let text = extra(r#""startup":"completed""#).replace("\"once\"", &format!("\"{policy}\""));
        assert_eq!(valid(&text), okay);
    }
    for (fields, okay) in [
        (r#""start":"immediate""#, true),
        (r#""start":"after-startup""#, true),
        (r#""start":"unknown""#, false),
        (r#""start":1"#, false),
        (r#""startup":"ready""#, false),
        (r#""start":"after-startup","startup":"completed""#, false),
        (r#""start":"immediate","start":"after-startup""#, false),
    ] {
        assert_eq!(valid(&extra(fields)), okay);
    }
}

fn grant(record: &str) -> String {
    BASE.replace(r#""grants":[]"#, &format!(r#""grants":[{record}]"#))
}

#[test]
fn desktop_roles_do_not_prescribe_completion_policy() {
    for role in ["compositor", "client"] {
        let source = extra(&format!(r#""desktop":"{role}","start":"after-startup""#));
        for policy in ["once", "respawn", "fatal_nonzero", "ignore"] {
            assert!(valid(&source.replace("once", policy)), "{role} {policy}");
        }
    }
    let compositor = extra(
        r#""desktop":"compositor","start":"after-startup","scope":"login","restart_limit":1"#,
    )
    .replace(r#""version":1"#, r#""version":2"#);
    assert!(valid(&compositor));
    assert!(valid(&compositor.replace("once", "respawn")));
    assert!(!valid(
        &extra(r#""restart_limit":1"#).replace("once", "respawn")
    ));
}

#[test]
fn grant_authority_and_order() {
    for (operations, rights) in [(r#""consume""#, 4), (r#""output","consume""#, 20)] {
        let text = grant(&format!(
            r#"{{"name":"default-seat","operations":[{operations}]}}"#
        ));
        assert!(!valid(&text));
        let mut bytes = format!("{},\"input_authority\":1}}", &text[..text.len() - 1]).into_bytes();
        let config = parse(&mut bytes, &mut Budget::default()).unwrap();
        assert!(
            matches!(&*config.grants, [Grant::DiagnosticSeat { rights: actual, subscription: None }] if *actual == rights)
        );
    }
    assert!(valid(&grant(r#"{"name":"default-console"}"#)));
    for invalid in [
        r#"{"name":"system"}"#,
        r#"{"rights":1}"#,
        r#"{"name":"system","rights":1}"#,
        r#"{"name":"system","operations":["lookup","lookup"]}"#,
        r#"{"name":"system","operations":["consume"]}"#,
        r#"{"name":"system","operations":["invented"]}"#,
        r#"{"name":"default-console","operations":[]}"#,
        r#"{"name":"system","name":"session","operations":["lookup"]}"#,
    ] {
        assert!(!valid(&grant(invalid)), "{invalid}");
    }
    let ordered = grant(
        r#"{"operations":["lookup"],"name":"session",},{"name":"system","operations":["lookup","publish"]},"#,
    );
    let config = parse(&mut ordered.into_bytes(), &mut Budget::default()).unwrap();
    assert!(matches!(
        &*config.grants,
        [Grant::Session(1), Grant::System(3)]
    ));
    let base =
        grant(r#"{"name":"session","operations":["lookup"]}"#).replace("\"once\"", "\"respawn\"");
    let client = format!(
        "{},\"start\":\"after-startup\",\"desktop\":\"client\"}}",
        &base[..base.len() - 1]
    );
    let config = parse(&mut client.into_bytes(), &mut Budget::default()).unwrap();
    assert_eq!(config.desktop_role, DesktopRole::Client);
}

#[test]
fn retained_machine_rights_are_preserved_exactly() {
    use super::parse_service;
    for rights in 0..=4 {
        let text = grant(&format!(r#"{{"name":"session","rights":{rights}}}"#));
        assert!(!valid(&text));
        let result = parse_service(&mut text.into_bytes(), &mut Budget::default(), true);
        if rights <= 3 {
            assert!(
                matches!(&*result.unwrap().grants, [Grant::Session(actual)] if *actual == rights)
            );
        } else {
            assert!(result.is_err());
        }
    }
}

#[test]
fn partial_parser_storage_failure() {
    let args = format!("[{}]", ["\"arg\""; 300].join(","));
    let text =
        grant(r#"{"name":"system","operations":["lookup"]}"#).replace(r#"["worker"]"#, &args);
    for remaining in 0..3 {
        let mut budget = Budget {
            remaining: Some(remaining),
        };
        assert_eq!(
            parse(&mut text.clone().into_bytes(), &mut budget).err(),
            Some(-12)
        );
    }
    let mut budget = Budget { remaining: Some(3) };
    let config = parse(&mut text.into_bytes(), &mut budget).unwrap();
    assert_eq!(config.args.len(), 300);
    assert!(matches!(&*config.grants, [Grant::System(1)]));
}

#[test]
fn enabled_is_boolean_and_disabled_services_need_no_launch_fields() {
    assert!(
        parse(&mut BASE.as_bytes().to_vec(), &mut Budget::default())
            .unwrap()
            .enabled
    );
    assert!(
        !parse(
            &mut br#"{"enabled":false}"#.to_vec(),
            &mut Budget::default()
        )
        .unwrap()
        .enabled
    );
    assert!(valid(&extra(r#""enabled":false"#)));
    assert!(!valid(&extra(r#""enabled":0"#)));
    assert!(!valid(&extra(r#""enabled":true,"enabled":false"#)));
    assert!(!valid(r#"{"enabled":false,"unknown":true}"#));
}
