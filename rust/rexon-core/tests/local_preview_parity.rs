//! Check of parsing the characteristic colors of a KDE scheme and the kind sign
//! (`rexon_core::local_preview`) against the recorded golden.
//!
//! `golden/local_preview_cases.json` — captured values: `parse_colors` —
//! edge cases on fake texts, `parse_colors_real` — all real
//! schemes in `/usr/share/color-schemes` of the machine where the golden was captured (51 files,
//! the texts lie in the golden), `type_emoji` — the kind sign from the tile label.
//!
//! The `out_of_range` case: components outside 0..=255 are dropped entirely (in
//! the golden a black color is recorded in their place — that is how the former rendering drew it).

use rexon_core::local_preview as lp;
use serde_json::Value;

fn fx() -> Value {
    serde_json::from_str(include_str!("golden/local_preview_cases.json")).unwrap()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn rgb(v: &Value) -> (u8, u8, u8) {
    let a = v.as_array().unwrap();
    (
        a[0].as_u64().unwrap() as u8,
        a[1].as_u64().unwrap() as u8,
        a[2].as_u64().unwrap() as u8,
    )
}

#[test]
fn scheme_colors_parse() {
    let g = fx();
    for case in g["parse_colors"].as_array().unwrap() {
        let label = s(&case["label"]);
        // A nonexistent file reaches the core as an empty text.
        let text = case["text"].as_str().unwrap_or("");
        let expected: Vec<(u8, u8, u8)> = if label == "out_of_range" {
            // In the golden, in place of the entry `-1,300,12` there is a second black
            // color; the entry is dropped entirely — one real one remains
            // (0,0,0) from `DecorationFocus=0,0,0`.
            vec![(0, 0, 0)]
        } else {
            case["colors"].as_array().unwrap().iter().map(rgb).collect()
        };
        assert_eq!(
            lp::parse_scheme_colors(text),
            expected,
            "parse_colors {label}"
        );
    }
}

#[test]
fn emoji_from_author() {
    let g = fx();
    for case in g["type_emoji"].as_array().unwrap() {
        let author = s(&case["author"]);
        assert_eq!(
            lp::type_emoji(author),
            s(&case["emoji"]),
            "type_emoji {author:?}"
        );
    }
}

/// Color parsing on real schemes (Breeze*, CachyOSNord*, Kv*, Emerald* …):
/// the fake cases above check the edges, and this one checks that the same colors are taken from KDE schemes
/// in the same order (the order sets the sample stripes).
#[test]
fn scheme_colors_parse_real_installed() {
    let g = fx();
    let cases = g["parse_colors_real"].as_array().unwrap();
    assert!(
        cases.len() >= 30,
        "мало реальных схем в эталоне: {}",
        cases.len()
    );
    let mut six = 0;
    for case in cases {
        let file = s(&case["file"]);
        let want: Vec<(u8, u8, u8)> = case["colors"].as_array().unwrap().iter().map(rgb).collect();
        let got = lp::parse_scheme_colors(s(&case["text"]));
        assert_eq!(got, want, "цвета схемы {file}");
        assert!(
            got.len() <= lp::MAX_SCHEME_COLORS,
            "{file}: больше {} цветов",
            lp::MAX_SCHEME_COLORS
        );
        if got.len() == lp::MAX_SCHEME_COLORS {
            six += 1;
        }
        // A real scheme must give at least one color — otherwise the tile
        // would silently stay with the kind placeholder.
        assert!(!got.is_empty(), "{file}: ни одного цвета");
    }
    assert!(six >= 20, "мало схем с полным набором из 6 цветов: {six}");
}

/// A PNG with only the IHDR header — `image_size` reads nothing else; `tail`
/// makes files of equal size differ in contents.
fn fake_png(root: &std::path::Path, rel: &str, w: u32, h: u32, tail: u8) -> String {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([8, 6, 0, 0, tail]);
    std::fs::write(&p, b).unwrap();
    p.to_string_lossy().into_owned()
}

/// mate-themes: a 64×36 `cinnamon/thumbnail.png` (Menta, Submarine) is small;
/// Materia: one 847×388 picture for every variant is shared; two themes with
/// their own pictures of the same size are not shared; one theme in two
/// sections (the same path twice) is not shared either.
#[test]
fn small_and_shared_own_pictures_are_flawed() {
    use rexon_core::local_preview::{self as lp, PreviewFlaw};
    use rexon_core::models::ThemeItem;
    let root = std::env::temp_dir().join(format!("rexon-flaws-{}", std::process::id()));
    let menta = fake_png(&root, "Menta/cinnamon/thumbnail.png", 64, 36, 0);
    let materia = fake_png(&root, "Materia/cinnamon/thumbnail.png", 847, 388, 1);
    let materia_dark = fake_png(&root, "Materia-dark/cinnamon/thumbnail.png", 847, 388, 1);
    let own_a = fake_png(&root, "A/cinnamon/thumbnail.png", 847, 388, 2);
    let own_b = fake_png(&root, "B/cinnamon/thumbnail.png", 847, 388, 3);
    let item = |id: &str, pic: &str| ThemeItem {
        id: id.into(),
        preview_local: pic.into(),
        ..Default::default()
    };
    let mut items = vec![
        item("local:cinnamontheme:Menta", &menta),
        item("local:cinnamontheme:Materia", &materia),
        item("local:cinnamontheme:Materia-dark", &materia_dark),
        item("local:cinnamontheme:A", &own_a),
        item("local:gtk:A", &own_a),
        item("local:cinnamontheme:B", &own_b),
        // A store tile is not looked at.
        item("12345", &menta),
    ];
    lp::mark_flawed_previews(&mut items);
    let flaws: Vec<PreviewFlaw> = items.iter().map(|it| it.preview_flaw).collect();
    assert_eq!(
        flaws,
        vec![
            PreviewFlaw::Small,
            PreviewFlaw::Shared,
            PreviewFlaw::Shared,
            PreviewFlaw::None,
            PreviewFlaw::None,
            PreviewFlaw::None,
            PreviewFlaw::None,
        ]
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// The threshold is the tile itself (300×170): a picture smaller in either
/// direction is stretched even there. Small wins over shared.
#[test]
fn small_picture_threshold_is_the_tile() {
    use rexon_core::local_preview::{self as lp, PreviewFlaw};
    assert!(lp::is_small_picture(64.0, 36.0));
    assert!(lp::is_small_picture(299.0, 400.0));
    assert!(lp::is_small_picture(600.0, 169.0));
    assert!(!lp::is_small_picture(300.0, 170.0));
    assert!(!lp::is_small_picture(847.0, 388.0));
    assert_eq!(
        lp::preview_flaw(Some((64.0, 36.0)), true),
        PreviewFlaw::Small
    );
    assert_eq!(
        lp::preview_flaw(Some((847.0, 388.0)), true),
        PreviewFlaw::Shared
    );
    assert_eq!(
        lp::preview_flaw(Some((847.0, 388.0)), false),
        PreviewFlaw::None
    );
    assert_eq!(lp::preview_flaw(None, false), PreviewFlaw::None);
    for f in [PreviewFlaw::None, PreviewFlaw::Small, PreviewFlaw::Shared] {
        assert_eq!(PreviewFlaw::from_key(f.key()), f);
    }
}

/// What replaces a flawed own picture: a snapshot where the helper can take
/// one (and only a taken one), a sample from the theme's files elsewhere (never
/// the kind's placeholder), and nothing for kinds without either.
#[test]
fn flawed_picture_replacement_by_kind() {
    use rexon_core::local_preview::{self as lp, PreviewFlaw, PreviewSource, Replacement};
    for k in [
        "gtk",
        "kvantum",
        "widgetstyle",
        "aurorae",
        "cinnamontheme",
        "gnomeshell",
    ] {
        assert_eq!(lp::replacement_for(k), Replacement::Shot, "{k}");
        assert!(lp::drawn_replaces_own(k, true, PreviewSource::Sample));
        assert!(
            !lp::drawn_replaces_own(k, false, PreviewSource::Sample),
            "{k}: a picture in the theme's colours is no better than its own"
        );
    }
    for k in [
        "marco", "xfwm4", "icons", "cursor", "plasma", "openbox", "colors",
    ] {
        assert_eq!(lp::replacement_for(k), Replacement::Sample, "{k}");
        assert!(lp::drawn_replaces_own(k, false, PreviewSource::Sample));
        assert!(!lp::drawn_replaces_own(
            k,
            false,
            PreviewSource::Placeholder
        ));
    }
    for k in ["sddm", "plymouth"] {
        assert_eq!(lp::replacement_for(k), Replacement::Sample, "{k}");
    }
    // A package icon is no better than a small screenshot of an applet.
    for k in [
        "splash",
        "cinnamonapplets",
        "gnomeext",
        "nemoactions",
        "kwinscripts",
    ] {
        assert_eq!(lp::replacement_for(k), Replacement::Keep, "{k}");
    }
    // Every sample kind has its sample.
    for k in lp::SAMPLE_REPLACES_KINDS {
        assert!(lp::PREVIEW_RULES.iter().any(|r| r.kind == *k), "{k}");
    }
    assert!(!lp::wants_replacement(PreviewFlaw::Small, "splash"));
    assert!(!lp::wants_replacement(PreviewFlaw::None, "gtk"));
    assert!(lp::wants_replacement(PreviewFlaw::Shared, "cinnamontheme"));
}

/// Until the replacement is ready a small own picture stands at its own size
/// in the tile (300×170), the details (600×340) and the full-screen view; a
/// picture that is not small, or does not fit, is fitted as before.
#[test]
fn small_pictures_keep_their_native_size() {
    use rexon_core::local_preview as lp;
    assert!(lp::keeps_native_size((64.0, 36.0), (300.0, 170.0)));
    assert!(lp::keeps_native_size((64.0, 36.0), (600.0, 340.0)));
    assert!(lp::keeps_native_size((64.0, 36.0), (1920.0, 1080.0)));
    assert!(!lp::keeps_native_size((847.0, 388.0), (600.0, 340.0)));
    assert!(!lp::keeps_native_size((300.0, 170.0), (600.0, 340.0)));
    // Small in height but wider than the box — fitting is the only option.
    assert!(!lp::keeps_native_size((400.0, 100.0), (300.0, 170.0)));
    assert!(!lp::keeps_native_size((0.0, 0.0), (300.0, 170.0)));
}

/// A whole-theme window of one directory needs its GTK 3 part; the borders
/// come from its `metacity-1` part when there is one.
#[test]
fn whole_theme_of_one_directory() {
    use rexon_core::local_preview as lp;
    let root = std::env::temp_dir().join(format!("rexon-whole-dir-{}", std::process::id()));
    let dir = root.join("Menta");
    std::fs::create_dir_all(dir.join("cinnamon")).unwrap();
    let path = dir.to_string_lossy().into_owned();
    assert!(lp::whole_theme_of_dir("cinnamontheme", "Menta", &path, "mate").is_none());
    std::fs::create_dir_all(dir.join("gtk-3.0")).unwrap();
    std::fs::write(dir.join("gtk-3.0/gtk.css"), "").unwrap();
    let w = lp::whole_theme_of_dir("cinnamontheme", "Menta", &path, "mate").unwrap();
    assert_eq!(w.gtk_dir.as_deref(), Some(path.as_str()));
    assert_eq!(w.borders_dir, None);
    std::fs::create_dir_all(dir.join("metacity-1")).unwrap();
    let w = lp::whole_theme_of_dir("cinnamontheme", "Menta", &path, "mate").unwrap();
    assert_eq!(w.borders_dir.as_deref(), Some(path.as_str()));
    assert_eq!(w.name, "Menta");
    // A Cinnamon theme stands on the Cinnamon desktop with its own panel colors.
    assert_eq!(w.layout, lp::DeskLayout::Cinnamon);
    assert_eq!(w.shell_css, None);
    std::fs::write(
        dir.join("cinnamon/cinnamon.css"),
        "#panel { background-color: #101010; }",
    )
    .unwrap();
    let w = lp::whole_theme_of_dir("cinnamontheme", "Menta", &path, "mate").unwrap();
    assert!(w
        .shell_css
        .as_deref()
        .is_some_and(|c| c.ends_with("cinnamon/cinnamon.css")));
    // Window borders need their border part, not controls; a GTK theme stands
    // on the person's desktop.
    let borders = root.join("Frames");
    std::fs::create_dir_all(borders.join("xfwm4")).unwrap();
    let bpath = borders.to_string_lossy().into_owned();
    assert!(lp::whole_theme_of_dir("marco", "Frames", &bpath, "xfce").is_none());
    let x = lp::whole_theme_of_dir("xfwm4", "Frames", &bpath, "mate").unwrap();
    assert_eq!((x.gtk_dir, x.layout), (None, lp::DeskLayout::Xfce));
    assert_eq!(x.xfwm4_dir.as_deref(), Some(bpath.as_str()));
    let g = lp::whole_theme_of_dir("gtk", "Menta", &path, "xfce").unwrap();
    assert_eq!(g.layout, lp::DeskLayout::Xfce);
    assert!(lp::desktop_kind("gtk", false) && lp::desktop_kind("marco", false));
    assert!(!lp::desktop_kind("cinnamontheme", false) && lp::desktop_kind("cinnamontheme", true));
    assert!(!lp::desktop_kind("icons", true));
    let _ = std::fs::remove_dir_all(&root);
}
