//! Partial installation: an item that is installed (applied, started) but
//! lacks a part it is made for, and why.
//!
//! WHY. Decision of Wehrwolfmann 29.11.2026. A theme whose cursor exists
//! nowhere (neither in the repositories nor in the AUR) is still installed and
//! applied (decision of 24.10.2026), and a Conky widget without one of its
//! programs still starts (decision of 28.11.2026). Such an item must not look
//! like a complete one: the tile shows «⚠️ Installed partially» instead of the
//! green «Active» / «Applied» badge, the details say which part is missing,
//! that its absence depends on the author of the theme or of the package (not
//! on Rexon), and — once the part appears in a source — offer «Complete
//! installation».
//!
//! ONE mechanism for every kind (rule #12): the kind only says what its parts
//! are ([`theme_parts`], [`program_parts`]); the badge, the text, the button
//! and the stored state are shared. The state is kept next to the store's
//! installed journal ([`store_path`]) and recomputed whenever a section is
//! opened ([`live_tile_parts`]): the disk and the package sources are the
//! truth, not the record.

use serde_json::{json, Map, Value};

use crate::i18n::{tr, trf};
use crate::themes::{DepItem, DepRole, DepState};

/// What kind of part is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Icons,
    Cursor,
    /// A program a Conky widget runs.
    Program,
}

impl PartKind {
    fn key(self) -> &'static str {
        match self {
            PartKind::Icons => "icons",
            PartKind::Cursor => "cursor",
            PartKind::Program => "program",
        }
    }

    fn from_key(key: &str) -> Option<PartKind> {
        match key {
            "icons" => Some(PartKind::Icons),
            "cursor" => Some(PartKind::Cursor),
            "program" => Some(PartKind::Program),
            _ => None,
        }
    }
}

/// Where the missing part can be taken from now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Nowhere Rexon knows: not in the repositories, not in the AUR.
    Nowhere,
    /// Into the home folder (a ready archive), no password.
    Home,
    /// A package of the official repositories.
    Repo(String),
    /// A package of the AUR.
    Aur(String),
}

/// One missing part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingPart {
    pub kind: PartKind,
    pub name: String,
    pub now: Source,
}

impl MissingPart {
    /// "the cursor “Yaru”", "the program “cava”".
    pub fn label(&self) -> String {
        match self.kind {
            PartKind::Icons => crate::themes::dep_label(DepRole::Icons, &self.name),
            PartKind::Cursor => crate::themes::dep_label(DepRole::Cursor, &self.name),
            // TRANSLATORS: part of a sentence, %1 is a program name.
            PartKind::Program => trf("the program “%1”", &[&self.name]),
        }
    }

    /// The part can be installed now.
    pub fn available(&self) -> bool {
        self.now != Source::Nowhere
    }
}

/// What the item is — for the sentence about what still works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    Theme,
    Widget,
}

/// The tile badge in place of «Active» / «Applied».
pub fn badge() -> String {
    tr("⚠️ Installed partially")
}

/// The button that installs what has become available.
pub fn fix_label() -> String {
    tr("Complete installation")
}

/// What the tile and the details show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialView {
    pub badge: String,
    /// The explanation: what is missing, why, what still works.
    pub text: String,
    /// «Complete installation» when a part can be installed now; empty — no button.
    pub fix: String,
}

/// The view of `parts`; `None` — nothing is missing.
pub fn view(parts: &[MissingPart], subject: Subject) -> Option<PartialView> {
    if parts.is_empty() {
        return None;
    }
    let mut lines: Vec<String> = parts
        .iter()
        .map(|p| match &p.now {
            Source::Nowhere => trf(
                // TRANSLATORS: %1 is e.g. “the cursor “Yaru””.
                "%1 is missing: it isn't in your system's repositories or in the AUR. Whether it appears there depends on the author of the theme or of the package, not on Rexon.",
                &[&p.label()],
            ),
            Source::Home => trf(
                // TRANSLATORS: %1 is e.g. “the cursor “Yaru””.
                "%1 is missing, and it can be downloaded now.",
                &[&p.label()],
            ),
            Source::Repo(pkg) => trf(
                // TRANSLATORS: %1 is e.g. “the cursor “Yaru””, %2 a package.
                "%1 is missing, and it is available now: package %2 from your system's repositories.",
                &[&p.label(), pkg],
            ),
            Source::Aur(pkg) => trf(
                // TRANSLATORS: %1 is e.g. “the cursor “Yaru””, %2 a package.
                "%1 is missing, and it is available now: package %2 from the AUR.",
                &[&p.label(), pkg],
            ),
        })
        .collect();
    lines.push(match subject {
        Subject::Theme => {
            tr("The theme works without it: your current icons and cursor are used instead.")
        }
        Subject::Widget => {
            tr("The widget runs without it, but part of what it shows may stay empty.")
        }
    });
    let fixable = parts.iter().any(MissingPart::available);
    if fixable {
        lines.push(trf("Press “%1” to install it.", &[&fix_label()]));
    }
    Some(PartialView {
        badge: badge(),
        text: lines.join("\n"),
        fix: if fixable { fix_label() } else { String::new() },
    })
}

/// The missing parts of a theme by its plan ([`crate::themes::plan_theme_deps`]).
/// The theme icons the person declined («Keep mine», `icons_choice ==
/// Some(false)`) are a choice, not a missing part.
pub fn theme_parts(
    items: &[DepItem],
    icons_choice: Option<bool>,
    in_official: &dyn Fn(&str) -> bool,
) -> Vec<MissingPart> {
    items
        .iter()
        .filter(|i| !(i.role == DepRole::Icons && icons_choice == Some(false)))
        .filter_map(|i| {
            let now = match &i.state {
                DepState::Installed(_) => return None,
                _ if crate::themes::dep_home_source(i.role, &i.wanted).is_some() => Source::Home,
                DepState::Installable(p) if in_official(p) => Source::Repo(p.clone()),
                DepState::Installable(p) => Source::Aur(p.clone()),
                DepState::Missing => Source::Nowhere,
            };
            Some(MissingPart {
                kind: match i.role {
                    DepRole::Icons => PartKind::Icons,
                    DepRole::Cursor => PartKind::Cursor,
                },
                name: i.wanted.clone(),
                now,
            })
        })
        .collect()
}

/// The missing programs of a Conky widget ([`crate::conky_safety::Health`]).
pub fn program_parts(missing: &[crate::conky_safety::MissingProgram]) -> Vec<MissingPart> {
    missing
        .iter()
        .map(|m| MissingPart {
            kind: PartKind::Program,
            name: m.program.clone(),
            now: match (&m.package, &m.aur) {
                (Some(p), _) => Source::Repo(p.clone()),
                (None, Some(a)) => Source::Aur(a.clone()),
                (None, None) => Source::Nowhere,
            },
        })
        .collect()
}

/// The item a tile id stands for, and which kind of parts it has: a GTK
/// theme, a whole desktop theme (MATE metatheme), a Conky widget. `None` —
/// the kind has no parts to miss.
fn tile_subject(id: &str) -> Option<(Subject, &str)> {
    if let Some(name) = id
        .strip_prefix("local:gtk:")
        .or_else(|| id.strip_prefix("local:nativeglobal:"))
    {
        return Some((Subject::Theme, name));
    }
    id.strip_prefix("local:conky:")
        .map(|name| (Subject::Widget, name))
}

// ── the stored state ─────────────────────────────────────────────────────────

/// The file of the stored state: next to the store's installed journal.
pub fn store_path(xdg_config_home: Option<&str>, home: &str) -> String {
    format!(
        "{}/rexon/partial_installs.json",
        crate::utils::config_home(xdg_config_home, home)
    )
}

fn source_value(s: &Source) -> Value {
    match s {
        Source::Nowhere => json!({ "from": "nowhere" }),
        Source::Home => json!({ "from": "home" }),
        Source::Repo(p) => json!({ "from": "repo", "package": p }),
        Source::Aur(p) => json!({ "from": "aur", "package": p }),
    }
}

fn source_of(v: &Value) -> Source {
    let pkg = || {
        v.get("package")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    match v.get("from").and_then(Value::as_str) {
        Some("home") => Source::Home,
        Some("repo") => Source::Repo(pkg()),
        Some("aur") => Source::Aur(pkg()),
        _ => Source::Nowhere,
    }
}

/// The parts as stored.
pub fn parts_value(parts: &[MissingPart]) -> Value {
    Value::Array(
        parts
            .iter()
            .map(|p| {
                let mut v = source_value(&p.now);
                if let Some(m) = v.as_object_mut() {
                    m.insert("kind".into(), Value::from(p.kind.key()));
                    m.insert("name".into(), Value::from(p.name.clone()));
                }
                v
            })
            .collect(),
    )
}

/// The stored parts (garbage is skipped).
pub fn parts_of(v: &Value) -> Vec<MissingPart> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    Some(MissingPart {
                        kind: PartKind::from_key(p.get("kind")?.as_str()?)?,
                        name: p.get("name")?.as_str()?.to_string(),
                        now: source_of(p),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The stored state with the fresh parts of `updates` (an empty list — the
/// item is complete now and its record goes away). Other records stay.
pub fn with_updates(store: &Value, updates: &[(String, Vec<MissingPart>)]) -> Value {
    let mut map: Map<String, Value> = store.as_object().cloned().unwrap_or_default();
    for (id, parts) in updates {
        if parts.is_empty() {
            map.remove(id);
        } else {
            map.insert(id.clone(), parts_value(parts));
        }
    }
    Value::Object(map)
}

// ── live ────────────────────────────────────────────────────────────────────

/// The missing parts of tile `id` on this machine now; `None` — the kind has
/// no parts to miss.
pub fn live_tile_parts(id: &str) -> Option<Vec<MissingPart>> {
    let (subject, name) = tile_subject(id)?;
    Some(match subject {
        Subject::Theme => {
            let installer =
                crate::appearance_installer::LiveInstaller::new("", Box::new(|_: &str| {}));
            let in_official = |p: &str| crate::appearance_installer::live_in_official(p);
            theme_parts(
                &installer.theme_deps_plan(name),
                crate::theme_watch::live_icons_choice(name),
                &in_official,
            )
        }
        Subject::Widget => {
            let (family, _) = crate::conky_safety::live_family();
            let h = crate::conky_safety::health(
                &crate::animations::SystemIo,
                &crate::de_apply::Ctx::live(),
                name,
                &family,
            );
            program_parts(&h.missing_programs)
        }
    })
}

/// The view of tile `id` now ([`live_tile_parts`] + [`view`]); the fresh
/// parts are also returned for [`live_save`].
pub fn live_tile_view(id: &str) -> Option<(Vec<MissingPart>, Option<PartialView>)> {
    let (subject, _) = tile_subject(id)?;
    let parts = live_tile_parts(id)?;
    let v = view(&parts, subject);
    Some((parts, v))
}

/// Write the fresh parts of the opened section into the stored state.
pub fn live_save(updates: &[(String, Vec<MissingPart>)]) {
    if updates.is_empty() {
        return;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let xdg = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|v| !v.is_empty());
    let path = store_path(xdg.as_deref(), &home);
    let before: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let after = with_updates(&before, updates);
    if after == before || (before.is_null() && after == json!({})) {
        return;
    }
    if let Some(dir) = std::path::Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = crate::utils::atomic_write(&path, &after.to_string()) {
        crate::log_warn!("appearance", "partial installs not saved: {e}");
    }
}

/// The result of «Complete installation» of a widget: everything it lacked is
/// in place now.
pub fn widget_completed_text(name: &str) -> String {
    trf(
        // TRANSLATORS: %1 a Conky widget name.
        "✅ What the widget “%1” was missing is installed.",
        &[&name],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(role: DepRole, wanted: &str, state: DepState) -> DepItem {
        DepItem {
            role,
            wanted: wanted.into(),
            state,
        }
    }

    /// A cursor that exists nowhere: the badge, the reason that names the
    /// author (not Rexon), no «Complete installation».
    #[test]
    fn part_nowhere_is_partial_without_a_button() {
        let parts = theme_parts(
            &[
                item(DepRole::Cursor, "Foo", DepState::Missing),
                item(DepRole::Icons, "Bar", DepState::Installed("Bar".into())),
            ],
            None,
            &|_| true,
        );
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].now, Source::Nowhere);
        let v = view(&parts, Subject::Theme).unwrap();
        assert_eq!(v.badge, badge());
        assert!(
            v.text.contains("Foo") && v.text.contains("AUR"),
            "{}",
            v.text
        );
        assert!(v.fix.is_empty());
    }

    /// The part appeared in a source: «Complete installation», and the text
    /// names the package and the source.
    #[test]
    fn available_part_offers_completion() {
        let parts = theme_parts(
            &[item(
                DepRole::Cursor,
                "Yaru",
                DepState::Installable("yaru-cursor-theme".into()),
            )],
            None,
            &|_| false,
        );
        assert_eq!(parts[0].now, Source::Aur("yaru-cursor-theme".into()));
        let v = view(&parts, Subject::Theme).unwrap();
        assert_eq!(v.fix, fix_label());
        assert!(v.text.contains("yaru-cursor-theme"), "{}", v.text);
    }

    /// «Keep mine» for the theme icons is a choice: not partial.
    #[test]
    fn declined_icons_are_not_missing() {
        let items = [item(
            DepRole::Icons,
            "Papirus",
            DepState::Installable("papirus-icon-theme".into()),
        )];
        assert!(theme_parts(&items, Some(false), &|_| true).is_empty());
        assert_eq!(
            theme_parts(&items, None, &|_| true)[0].now,
            Source::Repo("papirus-icon-theme".into())
        );
        assert_eq!(view(&[], Subject::Theme), None);
    }

    /// A widget program: from the repositories, from the AUR, or nowhere.
    #[test]
    fn widget_programs() {
        use crate::conky_safety::MissingProgram;
        let parts = program_parts(&[
            MissingProgram {
                program: "cava".into(),
                package: Some("cava".into()),
                aur: None,
            },
            MissingProgram {
                program: "nvidia-smi".into(),
                package: None,
                aur: None,
            },
        ]);
        assert_eq!(parts[0].now, Source::Repo("cava".into()));
        assert_eq!(parts[1].now, Source::Nowhere);
        let v = view(&parts, Subject::Widget).unwrap();
        assert!(
            v.text.contains("cava") && v.text.contains("nvidia-smi"),
            "{}",
            v.text
        );
        assert_eq!(v.fix, fix_label());
    }

    /// The stored state: written, read back, removed when complete; other
    /// records stay.
    #[test]
    fn stored_state_round_trip() {
        let parts = vec![
            MissingPart {
                kind: PartKind::Cursor,
                name: "Yaru".into(),
                now: Source::Aur("yaru-cursor-theme".into()),
            },
            MissingPart {
                kind: PartKind::Program,
                name: "cava".into(),
                now: Source::Nowhere,
            },
        ];
        let store = with_updates(
            &json!({ "local:conky:Other": [] }),
            &[("local:gtk:Yaru-MATE-dark".into(), parts.clone())],
        );
        assert_eq!(parts_of(&store["local:gtk:Yaru-MATE-dark"]), parts);
        assert!(store.get("local:conky:Other").is_some());
        let store = with_updates(&store, &[("local:gtk:Yaru-MATE-dark".into(), Vec::new())]);
        assert!(store.get("local:gtk:Yaru-MATE-dark").is_none());
        assert!(parts_of(&json!([{ "kind": "?", "name": "x" }])).is_empty());
    }

    /// Which tiles have parts: GTK themes, whole desktop themes, Conky widgets.
    #[test]
    fn tile_kinds() {
        assert_eq!(tile_subject("local:gtk:Arc"), Some((Subject::Theme, "Arc")));
        assert_eq!(
            tile_subject("local:nativeglobal:Yaru-MATE-dark"),
            Some((Subject::Theme, "Yaru-MATE-dark"))
        );
        assert_eq!(
            tile_subject("local:conky:Jhalak"),
            Some((Subject::Widget, "Jhalak"))
        );
        assert_eq!(tile_subject("local:icons:Papirus"), None);
    }
}
