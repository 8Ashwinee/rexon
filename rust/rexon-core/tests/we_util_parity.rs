//! Check of the `we_util.rs` port against the original waywallen `ui/src/util.cpp`.
//!
//! The reference is the upstream source itself (MIT):
//! their C++ is not built here, so the expectations were written out of the
//! algorithm line by line, and disputed spots (auto-links) were additionally
//! verified by simulating their regexes on a PCRE-compatible engine.
//!
//! Separate tests pin the FIXES: (a) our former Python bridge was a stub
//! (BBCode as is, colour as a Qt name) — now upstream semantics; (b) a bug of
//! upstream itself: auto-links wrapped an already built `[url]` anchor into
//! nested garbage.

use rexon_core::we_util as u;

mod i18n_pin;

// ── desktop ─────────────────────────────────────────────────────

#[test]
fn desktop_detection() {
    assert_eq!(u::detect_desktop("KDE"), u::DESKTOP_KDE);
    assert_eq!(u::detect_desktop("KDE:wayland"), u::DESKTOP_KDE);
    assert_eq!(u::detect_desktop("wayland:Hyprland"), u::DESKTOP_HYPRLAND);
    assert_eq!(u::detect_desktop("sway"), u::DESKTOP_SWAY);
    assert_eq!(u::detect_desktop("niri"), u::DESKTOP_NIRI);
    assert_eq!(u::detect_desktop("ubuntu:GNOME"), u::DESKTOP_GNOME);
    assert_eq!(u::detect_desktop(""), u::DESKTOP_UNKNOWN);
    assert_eq!(u::detect_desktop("XFCE"), u::DESKTOP_UNKNOWN);
    // empty tokens are skipped, case does not matter, extra spaces neither
    assert_eq!(u::detect_desktop("::  KdE  :x"), u::DESKTOP_KDE);
}

#[test]
fn display_rename_support() {
    for de in [u::DESKTOP_HYPRLAND, u::DESKTOP_SWAY, u::DESKTOP_NIRI] {
        assert!(u::supports_display_rename(de), "{de}");
    }
    for de in [u::DESKTOP_UNKNOWN, u::DESKTOP_KDE, u::DESKTOP_GNOME] {
        assert!(!u::supports_display_rename(de), "{de}");
    }
}

// ── BBCode ───────────────────────────────────────────────────────────

#[test]
fn bbcode_empty_and_plain() {
    assert_eq!(u::bbcode_to_html(""), "");
    assert_eq!(u::bbcode_to_html("просто текст"), "просто текст");
}

#[test]
fn bbcode_escapes_raw_html() {
    assert_eq!(
        u::bbcode_to_html("<b>чужой</b> & <script>"),
        "&lt;b&gt;чужой&lt;/b&gt; &amp; &lt;script&gt;"
    );
}

#[test]
fn bbcode_inline_marks() {
    assert_eq!(u::bbcode_to_html("[b]жир[/b]"), "<b>жир</b>");
    assert_eq!(u::bbcode_to_html("[I]кур[/i]"), "<i>кур</i>"); // case
    assert_eq!(u::bbcode_to_html("[u]под[/u]"), "<u>под</u>");
    assert_eq!(u::bbcode_to_html("[s]зач[/s]"), "<s>зач</s>");
    assert_eq!(u::bbcode_to_html("[strike]зач[/strike]"), "<s>зач</s>");
    assert_eq!(u::bbcode_to_html("[code]код[/code]"), "<tt>код</tt>");
    assert_eq!(
        u::bbcode_to_html("[spoiler]тс[/spoiler]"),
        "<font color=\"#888888\">тс</font>"
    );
    // non-greedy: the nearest closing tag
    assert_eq!(u::bbcode_to_html("[b]a[/b]x[b]b[/b]"), "<b>a</b>x<b>b</b>");
    // an unclosed tag stays text
    assert_eq!(u::bbcode_to_html("[b]висит"), "[b]висит");
}

#[test]
fn bbcode_quote_headings_lists() {
    assert_eq!(u::bbcode_to_html("[quote]цит[/quote]"), "<i>“цит”</i>");
    assert_eq!(u::bbcode_to_html("[quote=Вася]цит[/quote]"), "<i>“цит”</i>");
    assert_eq!(u::bbcode_to_html("[h1]З[/h1]"), "<h2>З</h2>");
    assert_eq!(u::bbcode_to_html("[h2]З[/h2]"), "<h3>З</h3>");
    assert_eq!(u::bbcode_to_html("[h3]З[/h3]"), "<h4>З</h4>");
    assert_eq!(u::bbcode_to_html("[hr]"), "<hr>");
    assert_eq!(
        u::bbcode_to_html("[list][*] раз[*] два[/list]"),
        "<ul><li>раз<li>два</ul>"
    );
}

#[test]
fn bbcode_links_and_images() {
    assert_eq!(
        u::bbcode_to_html("[url=http://x]Ссылка[/url]"),
        "<a href=\"http://x\">Ссылка</a>"
    );
    assert_eq!(
        u::bbcode_to_html("[url=\"http://x\"]Ссылка[/url]"),
        "<a href=\"http://x\">Ссылка</a>"
    );
    assert_eq!(
        u::bbcode_to_html("[url]http://x[/url]"),
        "<a href=\"http://x\">http://x</a>"
    );
    assert_eq!(
        u::bbcode_to_html("[img]http://x/p.png[/img]"),
        "<img src=\"http://x/p.png\">"
    );
}

#[test]
fn bbcode_autolink_bare_url() {
    assert_eq!(
        u::bbcode_to_html("смотри http://x/1 дальше"),
        "смотри <a href=\"http://x/1\">http://x/1</a> дальше"
    );
    assert_eq!(
        u::bbcode_to_html("https://a.b/c?d=1&e=2"),
        // & is escaped before the auto-link — as in the original
        "<a href=\"https://a.b/c?d=1&amp;e=2\">https://a.b/c?d=1&amp;e=2</a>"
    );
}

/// ⚠️ Fix of an UPSTREAM bug: their last pass went over the whole text and
/// wrapped the address inside an already built `<a href="…">…</a>` again —
/// the output was `<a href="<a href="http://x">http://x">…</a></a>`
/// (verified by simulating their regex). Here the anchor stays intact.
#[test]
fn fix_autolink_does_not_touch_existing_anchor() {
    assert_eq!(
        u::bbcode_to_html("[url]http://x[/url]"),
        "<a href=\"http://x\">http://x</a>"
    );
    assert_eq!(
        u::bbcode_to_html("[url=http://x]http://x[/url]"),
        "<a href=\"http://x\">http://x</a>"
    );
    // an image with the address inside an attribute — not wrapped either
    assert_eq!(
        u::bbcode_to_html("[img]https://y/p.png[/img]"),
        "<img src=\"https://y/p.png\">"
    );
    // a neighbouring bare address must still become a link
    assert_eq!(
        u::bbcode_to_html("[url]http://x[/url] и http://y"),
        "<a href=\"http://x\">http://x</a> и <a href=\"http://y\">http://y</a>"
    );
}

#[test]
fn bbcode_noparse_and_newlines() {
    // the [noparse] body is not parsed, but is escaped
    assert_eq!(
        u::bbcode_to_html("[noparse][b]x[/b] & <i>[/noparse]"),
        "[b]x[/b] &amp; &lt;i&gt;"
    );
    // line breaks last, a tag body with its own \n survives
    assert_eq!(u::bbcode_to_html("a\r\nb\nc"), "a<br>b<br>c");
    assert_eq!(u::bbcode_to_html("[b]a\nb[/b]"), "<b>a<br>b</b>");
}

// ── wire colour ───────────────────────────────────────────────────

#[test]
fn wire_color_parse() {
    assert_eq!(u::parse_wire_color("1 0 0"), vec![1.0, 0.0, 0.0]);
    assert_eq!(
        u::parse_wire_color("  0.5   0.25 0.125 0.75 "),
        vec![0.5, 0.25, 0.125, 0.75]
    );
    assert!(u::parse_wire_color("#ff0000").is_empty());
    assert!(u::parse_wire_color("1 0 x").is_empty());
    assert!(u::parse_wire_color("").is_empty());
}

#[test]
fn wire_color_from() {
    assert_eq!(u::color_from_wire("1 0 0"), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(u::color_from_wire("0 0 0 0.5"), [0.0, 0.0, 0.0, 0.5]);
    // values outside 0..1 are clamped, garbage and missing numbers → black
    assert_eq!(u::color_from_wire("2 -1 0.5"), [1.0, 0.0, 0.5, 1.0]);
    assert_eq!(u::color_from_wire("1 0"), [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(u::color_from_wire("#ff0000"), [0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn wire_color_to() {
    assert_eq!(
        u::color_to_wire(1.0, 0.0, 0.5, 1.0, false),
        "1.0000 0.0000 0.5000"
    );
    assert_eq!(
        u::color_to_wire(1.0, 0.0, 0.5, 0.25, true),
        "1.0000 0.0000 0.5000 0.2500"
    );
    assert!(u::color_has_alpha("0 0 0 1"));
    assert!(!u::color_has_alpha("0 0 0"));
    assert!(!u::color_has_alpha("#ff000000")); // not hex, but numbers
}

/// Round trip of a daemon value: string → colour → string.
#[test]
fn wire_color_roundtrip() {
    let c = u::color_from_wire("0.2500 0.5000 0.7500 0.1250");
    assert_eq!(
        u::color_to_wire(c[0], c[1], c[2], c[3], true),
        "0.2500 0.5000 0.7500 0.1250"
    );
}

// ── display label ──────────────────────────────────────────────────

/// Port of `Display::displayLabel` (waywallen 0.4.4, `display.cppm`): the
/// display number is ALWAYS appended, not only for namesakes. Caught on the
/// «Monitors» page: the author has «HEADLESS-2 (#1)», we had «HEADLESS-2».
#[test]
fn display_label_always_carries_the_id() {
    assert_eq!(u::display_label("", "HEADLESS-2", 1), "HEADLESS-2 (#1)");
    // the alias beats the output name
    assert_eq!(u::display_label("Левый", "DP-1", 7), "Левый (#7)");
    // a single display — the number is still there
    assert_eq!(u::display_label("", "eDP-1", 0), "eDP-1 (#0)");
    // neither name nor alias: the author's string without translation
    assert_eq!(u::display_label("", "", 3), "Display #3");
}

/// Guard: the tab's `Display` object takes the label from the core and
/// notifies about its change when the name or alias changes; for `Canvas` the
/// label is the name itself (the author has
/// `Q_PROPERTY(QString displayLabel READ name NOTIFY changed)`).
#[test]
fn display_object_takes_its_label_from_core() {
    const OBJMODEL_RS: &str = include_str!("../../rexon-gui/src/we_objmodel.rs");
    // Compare without whitespace and trailing commas, so rustfmt's line breaks
    // do not matter — only the code does.
    let squash = |s: &str| s.split_whitespace().collect::<String>().replace(",)", ")");
    let objmodel = squash(OBJMODEL_RS);

    let getter = objmodel
        .split(&squash("fn display_label(&self) -> QString {"))
        .nth(1)
        .and_then(|rest| rest.split(&squash("fn width(&self)")).next())
        .expect("Display::display_label");
    assert!(
        getter.contains(&squash(
            "rexon_core::we_util::display_label(&info.alias, &info.name, info.id)"
        )),
        "Display.displayLabel обязан собираться в ядре (с номером дисплея)"
    );
    assert!(
        objmodel.contains(&squash(
            "if old.name != new.name || old.alias != new.alias { self.as_mut().display_label_changed(); }"
        )),
        "смена имени или псевдонима обязана слать displayLabelChanged"
    );
    assert!(
        objmodel.contains(&squash(
            "#[qproperty(QString, display_label, cxx_name = \"displayLabel\", READ = canvas_name, NOTIFY = changed)]"
        )),
        "Canvas.displayLabel — имя холста, без номера"
    );
}

// ── waywallen built into Rexon (the rail, the «About waywallen» frame) ─────

/// The labels keep the waywallen name and its author and say that the tab
/// lives inside Rexon; Russian comes from the real `po/ru.po`.
#[test]
fn host_labels_name_waywallen_and_its_author() {
    {
        let _lang = i18n_pin::en();
        assert_eq!(u::host_badge(), "built into Rexon");
        let note = u::host_about_note();
        for word in ["Rexon", "waywallen", "hypengw"] {
            assert!(note.contains(word), "about note lost {word}: {note}");
        }
        assert_eq!(u::rexon_issues_label(), "Report a Rexon bug");
        assert_eq!(
            u::host_project_note(),
            "You can suggest improvements or support the author of waywallen on the \
             project page: <a href=\"https://github.com/waywallen\">GitHub</a>"
        );
    }
    let _lang = i18n_pin::ru();
    assert_eq!(u::host_badge(), "встроено в Rexon");
    assert_eq!(
        u::host_about_note(),
        "Эта вкладка Rexon построена на waywallen — менеджере живых обоев от hypengw."
    );
    assert_eq!(u::rexon_issues_label(), "Сообщить об ошибке Rexon");
    assert_eq!(
        u::host_project_note(),
        "Предложить улучшения или поддержать автора waywallen можно на странице \
         проекта: <a href=\"https://github.com/waywallen\">GitHub</a>"
    );
}

/// Wehrwolfmann, 29.11.2026: bugs of the built-in engine come to Rexon, so the
/// page no longer sends people to the waywallen author for them; the one
/// project link is a web page that goes through the shared ↗ question.
#[test]
fn host_note_does_not_send_bugs_to_the_vendor() {
    let _lang = i18n_pin::en();
    let note = u::host_about_note();
    for word in ["bug", "Updates", "support"] {
        assert!(
            !note.contains(word),
            "the note sends {word} elsewhere again: {note}"
        );
    }
    let line = u::host_project_note();
    assert_eq!(line.matches("<a ").count(), 1, "one link only: {line}");
    assert!(u::external_link_allowed(u::WAYWALLEN_PROJECT_URL));
    assert!(rexon_core::link_policy::is_external(
        u::WAYWALLEN_PROJECT_URL
    ));
}

/// The tab has its own language switch: the labels follow the language it
/// chose, not the one the process started with — both ways.
#[test]
fn host_labels_follow_the_tab_language() {
    {
        let _lang = i18n_pin::ru(); // builds the Russian catalog for the lookup below
    }
    {
        let _lang = i18n_pin::en();
        let [badge, note, label, line] = u::host_labels_in("ru");
        assert_eq!(badge, "встроено в Rexon");
        assert!(note.starts_with("Эта вкладка Rexon"), "{note}");
        assert_eq!(label, "Сообщить об ошибке Rexon");
        assert!(line.starts_with("Предложить улучшения"), "{line}");
        // The process language itself did not move.
        assert_eq!(u::host_badge(), "built into Rexon");
    }
    let _lang = i18n_pin::ru();
    let [badge, _, label, line] = u::host_labels_in("en");
    assert_eq!(badge, "built into Rexon");
    assert_eq!(label, "Report a Rexon bug");
    assert!(line.starts_with("You can suggest improvements"), "{line}");
    assert_eq!(u::host_labels_in("ru")[0], "встроено в Rexon");
    assert_eq!(u::host_badge(), "встроено в Rexon");
}

/// The Rexon bug button leads to the product tracker, the same one as the
/// crash window's: no tracker — no button (an empty address).
#[test]
fn rexon_issues_button_follows_the_product_tracker() {
    use rexon_core::qt_app;
    let expected = qt_app::issue_tracker_url(qt_app::ISSUE_TRACKER_URL).unwrap_or_default();
    assert_eq!(u::rexon_issues_url(), expected);
    if !expected.is_empty() {
        assert!(u::external_link_allowed(&u::rexon_issues_url()));
    }
}

/// The tab reads the labels from the core through `W.App`, and the vendor
/// «About» page is shown inside our frame, not edited: the vendored tree
/// stays «upstream + our series» (`sync-waywallen-qml.py --check`).
#[test]
fn host_labels_reach_the_tab_without_editing_the_vendor() {
    const APP_RS: &str = include_str!("../../rexon-gui/src/we_app.rs");
    const PAGE_HOST: &str = include_str!("../../../data/qt_wallpaper_engine/qml_ui/PageHost.qml");
    const FRAME: &str =
        include_str!("../../../data/qt_wallpaper_engine/qml_ui/AboutWaywallenPage.qml");
    const ABOUT: &str = include_str!(
        "../../../data/qt_wallpaper_engine/qml_ui/waywallen/ui/qml/page/AboutPage.qml"
    );
    // The four labels follow the tab's own language (`host_labels_in` with
    // its `ui_language`, refreshed on `uiLanguageChanged`); the address does not
    // depend on the language.
    assert!(
        APP_RS
            .matches("rexon_core::we_util::host_labels_in(&self.rust().ui_language)")
            .count()
            == 4,
        "W.App must read the four labels in the tab's language"
    );
    for p in [
        "READ = host_badge,\n                    NOTIFY = ui_language_changed",
        "READ = host_about_note, NOTIFY = ui_language_changed",
        "READ = rexon_issues_label, NOTIFY = ui_language_changed",
        "READ = host_project_note, NOTIFY = ui_language_changed",
    ] {
        assert!(
            APP_RS.contains(p),
            "a label must be refreshed on the language signal: {p}"
        );
    }
    assert!(
        APP_RS.contains("rexon_core::we_util::rexon_issues_url()"),
        "W.App does not expose rexon_issues_url"
    );
    assert!(
        PAGE_HOST.contains("W.App.hostBadge"),
        "the rail lost the «built into Rexon» line"
    );
    assert!(
        PAGE_HOST.contains("Qt.resolvedUrl(\"AboutWaywallenPage.qml\")"),
        "«About» must open inside our frame"
    );
    for prop in [
        "W.AboutPage",
        "W.App.hostAboutNote",
        "W.App.rexonIssuesUrl",
        "W.App.rexonIssuesLabel",
        "W.App.hostProjectNote",
        "RexonLinkText",
        "import org.rexon.gui",
    ] {
        assert!(FRAME.contains(prop), "AboutWaywallenPage.qml lost {prop}");
    }
    assert!(
        !ABOUT.contains("W.App.host"),
        "the vendor page is not ours to edit"
    );
}

/// The frame hides the vendor link row (GitHub, Issues, Donate, Changelog)
/// without editing the vendor page: it finds the only `Flow` of
/// `AboutPage.qml` in the built tree and hides its wrapper and the divider
/// before it. This test holds the shape the frame relies on; when a new
/// vendor release moves the row, it turns red here instead of the buttons
/// silently coming back (or the wrong item disappearing).
#[test]
fn vendor_link_row_is_hidden_by_the_frame() {
    const FRAME: &str =
        include_str!("../../../data/qt_wallpaper_engine/qml_ui/AboutWaywallenPage.qml");
    const ABOUT: &str = include_str!(
        "../../../data/qt_wallpaper_engine/qml_ui/waywallen/ui/qml/page/AboutPage.qml"
    );
    // The frame side: the search by type, the hiding, the call on completion.
    for p in [
        "function hideVendorLinkRow(item)",
        "kid instanceof Flow",
        "wrapper.visible = false",
        "instanceof MD.Divider",
        "root.hideVendorLinkRow(m_about)",
    ] {
        assert!(FRAME.contains(p), "AboutWaywallenPage.qml lost {p}");
    }
    // The vendor side: exactly one `Flow`, holding the four link buttons, in
    // a wrapper `Item` right after an `MD.Divider`, and nothing binds
    // `visible` of either (an imperative assignment would break a binding).
    assert_eq!(
        ABOUT.matches("Flow {").count(),
        1,
        "the vendor page has one Flow"
    );
    let divider = ABOUT.rfind("MD.Divider {").expect("divider before the row");
    let flow = ABOUT.find("Flow {").unwrap();
    let between = &ABOUT[divider..flow];
    assert_eq!(
        between.matches("Item {").count(),
        1,
        "the Flow sits in one wrapper Item right after the divider"
    );
    assert!(
        !between.contains("visible:"),
        "the divider or the wrapper binds visible: {between}"
    );
    let row = &ABOUT[flow..];
    for id in [
        "githubButton",
        "issuesButton",
        "donateButton",
        "changelogButton",
    ] {
        assert!(row.contains(&format!("id: {id}")), "the row lost {id}");
    }
    // Our one project link is the address of the hidden vendor «GitHub» button.
    assert!(
        row.contains(&format!(
            "openUrlExternally(\"{}\")",
            u::WAYWALLEN_PROJECT_URL
        )),
        "the vendor GitHub button points elsewhere now — update WAYWALLEN_PROJECT_URL"
    );
}

/// Every external link of the «About waywallen» frame goes through the shared
/// path (Wehrwolfmann, 29.11.2026): marked ↗, and a question before the
/// browser with «don't ask again» (`LinkGuard` + `RexonLinkDialog`). That
/// covers the Rexon bug button and the author name; the vendor author button
/// opens the browser at once, so the frame hides it and puts its own in place.
#[test]
fn vendor_author_button_is_replaced_by_the_frame() {
    const APP_RS: &str = include_str!("../../rexon-gui/src/we_app.rs");
    const FRAME: &str =
        include_str!("../../../data/qt_wallpaper_engine/qml_ui/AboutWaywallenPage.qml");
    const ABOUT: &str = include_str!(
        "../../../data/qt_wallpaper_engine/qml_ui/waywallen/ui/qml/page/AboutPage.qml"
    );
    assert_eq!(u::with_external_mark("hypengw"), "hypengw\u{a0}↗");
    assert!(
        APP_RS.contains("rexon_core::we_util::with_external_mark(&label)"),
        "the Rexon bug button lost its ↗"
    );
    assert!(u::external_link_allowed(u::WAYWALLEN_AUTHOR_URL));
    // The frame: no direct way to the browser left, both buttons ask first.
    for direct in ["openExternalLink", "openUrlExternally"] {
        assert!(
            !FRAME.contains(direct),
            "the frame opens the browser without asking: {direct}"
        );
    }
    for p in [
        "LinkGuard.decide(url)",
        "RexonLinkDialog {}",
        "root.openGuarded(W.App.rexonIssuesUrl)",
        "root.openGuarded(W.App.waywallenAuthorUrl)",
        "kid.text === W.App.waywallenAuthor",
        "root.replaceAuthorButton(m_about)",
    ] {
        assert!(FRAME.contains(p), "AboutWaywallenPage.qml lost {p}");
    }
    // The vendor: one button named after the author, leading to our address,
    // not binding `visible` (the frame hides it by assignment).
    let name = format!("text: \"{}\"", u::WAYWALLEN_AUTHOR);
    assert_eq!(
        ABOUT.matches(&name).count(),
        1,
        "the vendor author button moved"
    );
    let at = ABOUT.find(&name).unwrap();
    let start = ABOUT[..at].rfind("MD.Button {").expect("the author button");
    let end = at + ABOUT[at..].find('}').expect("end of the author button");
    let button = &ABOUT[start..end];
    assert!(
        !button.contains("visible:"),
        "the author button binds visible"
    );
    assert!(
        button.contains(&format!(
            "openUrlExternally(\"{}\")",
            u::WAYWALLEN_AUTHOR_URL
        )),
        "the vendor author button points elsewhere now — update WAYWALLEN_AUTHOR_URL"
    );
}
