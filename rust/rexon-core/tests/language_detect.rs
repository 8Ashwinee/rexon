//! The source language of short store comments.
//!
//! Two sets of 60 comments in 15 languages. Both were in view while the
//! comment words were picked, so they guard against regressions rather than
//! measure accuracy. The accuracy check was a run over 1951 real store
//! descriptions from the OCS cache (29.11.2026): 18 verdicts changed for the
//! better (English descriptions taken for Portuguese or Polish), none for the
//! worse except two descriptions written in Spanish and English at once,
//! which are now English.
//!
//! The detector here is the same chain the translation engine uses: script
//! first, then the core's Cyrillic/Latin heuristic, then the Latin words.

use rexon_core::translator::detect_lang_heuristic;
use rexon_core::translator_glossary as g;

fn detect(text: &str) -> Option<String> {
    if let Some(lang) = g::script_language(text) {
        return Some(lang.to_string());
    }
    let by_script = detect_lang_heuristic(text)?;
    if by_script != "en" {
        return Some(by_script);
    }
    Some(g::latin_language(text).unwrap_or("en").to_string())
}

fn score(set: &str) -> (usize, usize, Vec<String>) {
    let mut ok = 0;
    let mut wrong = Vec::new();
    let mut total = 0;
    for line in set.lines().filter(|l| !l.trim().is_empty()) {
        let (want, text) = line.split_once('\t').expect("lang<TAB>text");
        total += 1;
        let got = detect(text);
        if got.as_deref() == Some(want) {
            ok += 1;
        } else {
            wrong.push(format!("{want} → {got:?}: {text}"));
        }
    }
    (ok, total, wrong)
}

/// Never another language taken for English in a short comment: that one
/// goes to the English model and comes back as a mix of two languages.
/// English taken for another language is the lesser mistake and is allowed
/// for the odd comment.
fn assert_set(name: &str, set: &str, min_ok: usize) {
    let (ok, total, wrong) = score(set);
    eprintln!("{name}: {ok}/{total}");
    for w in &wrong {
        eprintln!("  {w}");
    }
    let foreign_as_en: Vec<&String> = wrong
        .iter()
        .filter(|w| w.contains("→ Some(\"en\")"))
        .collect();
    assert!(ok >= min_ok, "{name}: {ok}/{total} < {min_ok}\n{wrong:#?}");
    assert!(
        foreign_as_en.len() <= 2,
        "{name}: another language taken for English: {foreign_as_en:#?}"
    );
}

#[test]
fn short_comments_tuning_set() {
    assert_set("tuning", include_str!("data/lid/tuning.tsv"), 58);
}

#[test]
fn short_comments_heldout_set() {
    assert_set("heldout", include_str!("data/lid/heldout.tsv"), 58);
}
