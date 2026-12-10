//! Nemo actions → caja-actions: the whole Cinnamon Spices catalog (65 actions,
//! archives of 29.11.2026, compacted into `data/caja_actions/catalog.txt`).
//!
//! The translated files are compared with `golden/caja_actions.txt`
//! (recapture: `REXON_UPDATE_GOLDEN=1 cargo test -p rexon-core --test caja_actions`,
//! then read the diff line by line — the golden is the review of the token table).

mod i18n_pin;

use rexon_core::caja_actions::{self as ca, Env, Refusal, Zenity};

const CATALOG: &str = include_str!("data/caja_actions/catalog.txt");
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/caja_actions.txt");

struct Action {
    key: String,
    nemo: String,
    scripts: Vec<(String, String)>,
}

fn catalog() -> Vec<Action> {
    let mut out: Vec<Action> = Vec::new();
    let mut script: Option<(String, String)> = None;
    for line in CATALOG.lines() {
        if let Some(key) = line.strip_prefix("### ") {
            if let (Some(a), Some(s)) = (out.last_mut(), script.take()) {
                a.scripts.push(s);
            }
            out.push(Action {
                key: key.to_string(),
                nemo: String::new(),
                scripts: Vec::new(),
            });
            continue;
        }
        let Some(a) = out.last_mut() else { continue };
        if let Some(path) = line.strip_prefix("@@ ") {
            if let Some(s) = script.take() {
                a.scripts.push(s);
            }
            script = Some((path.to_string(), String::new()));
        } else if let Some((_, text)) = script.as_mut() {
            text.push_str(line);
            text.push('\n');
        } else {
            a.nemo.push_str(line);
            a.nemo.push('\n');
        }
    }
    if let (Some(a), Some(s)) = (out.last_mut(), script.take()) {
        a.scripts.push(s);
    }
    out
}

fn env(zenity: Option<Zenity>) -> Env {
    Env {
        actions_dir: "/home/u/.local/share/nemo/actions".into(),
        home: "/home/u".into(),
        terminal: vec!["mate-terminal".into(), "-x".into()],
        zenity,
    }
}

#[test]
fn whole_catalog_matches_the_golden() {
    let _lang = i18n_pin::en();
    let actions = catalog();
    assert_eq!(actions.len(), 65, "the fixture holds the whole catalog");
    let mut report = String::new();
    let mut refused = Vec::new();
    let mut guarded = Vec::new();
    for a in &actions {
        report.push_str(&format!("### {}\n", a.key));
        match ca::translate(&a.key, &a.nemo, &a.scripts, &env(None), false) {
            Ok(t) => {
                if t.file_checks {
                    guarded.push(a.key.clone());
                    report.push_str("# file checks: in ShowIfTrue with the selection\n");
                }
                for (name, text) in &t.files {
                    report.push_str(&format!("--- {name}\n{text}"));
                }
            }
            Err(r) => {
                refused.push(a.key.clone());
                report.push_str(&format!("# refused: {}\n", r.detail()));
            }
        }
        report.push('\n');
    }
    if std::env::var("REXON_UPDATE_GOLDEN").is_ok() {
        std::fs::write(GOLDEN, &report).unwrap();
    }
    let golden =
        std::fs::read_to_string(GOLDEN).expect("no golden — capture it: REXON_UPDATE_GOLDEN=1");
    assert!(
        golden == report,
        "the translation differs from {GOLDEN}; recapture with REXON_UPDATE_GOLDEN=1 and read the diff"
    );

    // What is refused is exactly what the section hides from the storefront.
    let mut hidden: Vec<String> = ca::HIDDEN_KEYS.iter().map(|k| k.to_string()).collect();
    hidden.sort();
    refused.sort();
    assert_eq!(refused, hidden);
    assert_eq!(actions.len() - refused.len(), 59);
    // Actions whose Nemo show condition looks at the selection: their check is
    // in the profile's ShowIfTrue, and they are offered like the others.
    assert_eq!(guarded.len(), 12, "{guarded:?}");
    assert!(guarded.iter().all(|k| !ca::hidden(k)));
    let offered = actions.iter().filter(|a| !ca::hidden(&a.key)).count();
    assert_eq!(offered, 59);
}

#[test]
fn every_written_file_is_a_well_formed_caja_action() {
    for a in catalog() {
        let Ok(t) = ca::translate(&a.key, &a.nemo, &a.scripts, &env(None), false) else {
            continue;
        };
        for (name, text) in &t.files {
            assert_eq!(ca::key_of_file(name), Some(a.key.as_str()));
            assert!(ca::is_action(text), "{name}");
            assert!(
                !ca::is_enabled(text),
                "a fresh action is written disabled: {name}"
            );
            assert_eq!(ca::origin(text).as_deref(), Some(a.key.as_str()));
            assert!(
                !text.contains("Mimetypes="),
                "caja ignores Mimetypes: {name}"
            );
            assert!(
                !text.contains("ShowIfRegistered"),
                "never passes in caja: {name}"
            );
            assert!(
                !text.contains("ExecutionMode"),
                "no terminal pattern by default: {name}"
            );
            let exec = ca::commands(text).remove(0);
            // A caja token must not be quoted: caja quotes the names itself.
            for q in ["\"%", "'%"] {
                assert!(!exec.contains(q), "a quoted token in {name}: {exec}");
            }
            // The Nemo-only <…> form and the actions folder of the wrong file manager.
            assert!(!exec.starts_with('<'), "{name}: {exec}");
            assert!(
                !exec.contains("%P") && !exec.contains("%N"),
                "{name}: {exec}"
            );
            if let Some(show) = text.lines().find_map(|l| l.strip_prefix("ShowIfTrue=")) {
                assert!(
                    [
                        "&& printf true'",
                        "&& printf true' sh %F",
                        "&& printf true' sh %f"
                    ]
                    .iter()
                    .any(|end| show.ends_with(end)),
                    "{name}: {show}"
                );
            }
        }
    }
}

#[test]
fn xenity_is_swapped_for_zenity_everywhere() {
    let mut users = 0;
    for a in catalog() {
        if !ca::uses_xenity(&ca::group_entries(&a.nemo, ca::NEMO_GROUP), &a.scripts) {
            continue;
        }
        users += 1;
        if let Ok(t) = ca::translate(&a.key, &a.nemo, &a.scripts, &env(Some(Zenity::V4)), false) {
            for (_, text) in &t.files {
                assert!(!text.contains("xenity"), "{}", a.key);
            }
            assert!(!t.programs.iter().any(|p| p == "xenity"), "{}", a.key);
        }
        for (path, text) in &a.scripts {
            if let Some(new) = ca::with_zenity(text, Zenity::V4) {
                assert!(!new.contains("xenity"), "{}/{path}", a.key);
                assert!(!new.contains("--icon-name"), "{}/{path}", a.key);
            }
        }
    }
    // Actions that call xenity in their code or list it as a dependency.
    assert_eq!(users, 21);
}

#[test]
fn refusal_messages_name_the_action() {
    let _lang = i18n_pin::en();
    for r in [
        Refusal::NoCommand,
        Refusal::Cinnamon { what: "x".into() },
        Refusal::Nemo { what: "x".into() },
        Refusal::Token { token: 'D' },
        Refusal::Condition { what: "x".into() },
        Refusal::Command { what: "x".into() },
    ] {
        assert!(r.message("Zed").contains("Zed"), "{r:?}");
    }
}
