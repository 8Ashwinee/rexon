//! A whole theme of the desktop as a small desktop screenshot.
//!
//! A metatheme or a desktop style has no picture of its own, and a single
//! window with widgets next to the authors' screenshots of Plasma global
//! themes looked poor (the owner's check of 29.11.2026). The picture is now
//! assembled the way a screenshot of a real desktop looks: a 16:9 screen with
//! wallpaper, the panel(s) of the desktop in the theme colors (where the
//! desktop puts them), icons on the desktop, two overlapping windows in the
//! theme's own window borders — an active file manager and an inactive
//! dialog — and the theme's pointer on top. The window contents are snapshots
//! of real GTK widgets of the theme (`rexon-theme-shot`, see
//! [`crate::widget_shot`]); without them the windows are drawn in the theme
//! colors.
//!
//! The frame is [`DESK_WIDTH`]×[`DESK_HEIGHT`] logical points — the size of a
//! small real screen, so the title bars, panels and fonts stand at their own
//! size; the full-screen picture is the same frame drawn [`DESK_BIG_SCALE`]
//! times larger.

use super::{
    contrast, css_rule_color, css_rules, gtk_css_text, metacity, mix, read_text, shell_palette,
    whole_icon, xcursor_first_frame, xfwm4_frame, CardPicture, DrawOp, PreviewSource, Rect, Rgb,
    Rgba, ShellPalette, WholeTheme, BASE_BACKGROUND,
};
use crate::i18n::{tr, trc};
use std::path::Path;

/// The screen of the picture in logical points.
pub const DESK_WIDTH: i64 = 1280;
/// See [`DESK_WIDTH`].
pub const DESK_HEIGHT: i64 = 720;
/// How many times larger the full-screen picture is drawn (1920×1080).
pub const DESK_BIG_SCALE: f64 = 1.5;
/// The contents of the file manager window in logical points.
pub const FILES_CLIENT: (f64, f64) = (680.0, 400.0);
/// The contents of the dialog window: the widget form of a shot.
pub const DIALOG_CLIENT: (f64, f64) = (
    crate::widget_shot::FORM_WIDTH as f64,
    crate::widget_shot::FORM_HEIGHT as f64,
);
/// Real widgets are shot this many times larger than the window contents and
/// only shrunk afterwards.
pub const SHOT_ZOOM: f64 = 2.0;
/// The mark of the desktop picture rules in the cache key: when it changes, all
/// desktop pictures are drawn again.
pub const DESK_STYLE: &str = "desk1";

/// Size of the snapshot of the file manager contents in pixels.
pub const fn files_shot_size() -> (i32, i32) {
    (
        (FILES_CLIENT.0 * SHOT_ZOOM) as i32,
        (FILES_CLIENT.1 * SHOT_ZOOM) as i32,
    )
}

/// Size of the snapshot of the dialog contents in pixels.
pub const fn dialog_shot_size() -> (i32, i32) {
    (
        (DIALOG_CLIENT.0 * SHOT_ZOOM) as i32,
        (DIALOG_CLIENT.1 * SHOT_ZOOM) as i32,
    )
}

/// Which desktop the picture shows: where the panels are and what is on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeskLayout {
    /// MATE: a menu bar panel at the top, a window list panel at the bottom.
    #[default]
    Mate,
    /// Cinnamon: one panel at the bottom.
    Cinnamon,
    /// XFCE: a panel at the top and a launcher dock at the bottom.
    Xfce,
    /// GNOME: the top bar.
    Gnome,
}

impl DeskLayout {
    /// The layout of desktop `de_id`; a desktop with none of its own gets MATE's
    /// classic two panels.
    pub fn for_desktop(de_id: &str) -> DeskLayout {
        use crate::de_customization::{de_from_id, De};
        match de_from_id(de_id) {
            Some(De::Cinnamon) => DeskLayout::Cinnamon,
            Some(De::Xfce) => DeskLayout::Xfce,
            Some(De::Gnome) => DeskLayout::Gnome,
            _ => DeskLayout::Mate,
        }
    }

    /// The layout a theme kind belongs to: a Cinnamon theme on the Cinnamon
    /// desktop, a GNOME Shell theme on GNOME, an xfwm4 frame on XFCE.
    pub fn for_kind(kind: &str) -> Option<DeskLayout> {
        match kind {
            "cinnamontheme" => Some(DeskLayout::Cinnamon),
            "gnomeshell" => Some(DeskLayout::Gnome),
            "xfwm4" => Some(DeskLayout::Xfce),
            "marco" => Some(DeskLayout::Mate),
            _ => None,
        }
    }

    /// Where the desktop's own wallpapers lie, in order of preference.
    fn wallpaper_dirs(self) -> &'static [&'static str] {
        match self {
            DeskLayout::Mate => &[
                "/usr/share/backgrounds/mate/desktop",
                "/usr/share/backgrounds/mate/abstract",
                "/usr/share/backgrounds/mate/nature",
            ],
            DeskLayout::Cinnamon => &[
                "/usr/share/backgrounds/linuxmint",
                "/usr/share/backgrounds/linuxmint-zara",
                "/usr/share/backgrounds/linuxmint-wilma",
                "/usr/share/backgrounds/linuxmint-virginia",
                "/usr/share/backgrounds/cinnamon",
            ],
            DeskLayout::Xfce => &["/usr/share/backgrounds/xfce"],
            DeskLayout::Gnome => &["/usr/share/backgrounds/gnome"],
        }
    }
}

// ── wallpaper ────────────────────────────────────────────────────────────

/// Picture files a wallpaper can be taken from: what the renderer reads, no
/// larger than 12 MB (huge photos only slow the picture down).
fn is_wallpaper_file(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "svg")
        && std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 12 << 20)
}

/// One wallpaper of `candidates` for the theme named `key`: always the same one
/// for the same theme, different themes get different ones (the grid does not
/// stand with the same picture ten times).
pub fn pick_wallpaper(candidates: &[String], key: &str) -> Option<String> {
    if candidates.is_empty() {
        return None;
    }
    // FNV-1a: stable between runs and builds (`DefaultHasher` is not).
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    candidates
        .get((hash % candidates.len() as u64) as usize)
        .cloned()
}

/// The wallpapers of the desktop on this machine: the files of the first of its
/// wallpaper directories that has any, otherwise of any directory in
/// `/usr/share/backgrounds` (read only).
pub fn wallpaper_candidates_live(layout: DeskLayout) -> Vec<String> {
    let list = |dir: &Path| -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| is_wallpaper_file(p))
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out
    };
    for dir in layout.wallpaper_dirs() {
        let found = list(Path::new(dir));
        if !found.is_empty() {
            return found;
        }
    }
    let mut dirs: Vec<std::path::PathBuf> = std::fs::read_dir("/usr/share/backgrounds")
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    dirs.sort();
    dirs.iter()
        .map(|d| list(d))
        .find(|f| !f.is_empty())
        .unwrap_or_default()
}

/// The wallpaper of a whole theme: the one its metatheme names (when the file is
/// there), otherwise one of the desktop's own ([`pick_wallpaper`]).
pub fn wallpaper_live(own: Option<&str>, layout: DeskLayout, key: &str) -> Option<String> {
    own.filter(|p| p.starts_with('/') && is_wallpaper_file(Path::new(p)))
        .map(str::to_string)
        .or_else(|| pick_wallpaper(&wallpaper_candidates_live(layout), key))
}

// ── panel colors ─────────────────────────────────────────────────────────

/// The panel colors: background and text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelColors {
    pub background: Rgba,
    pub text: Rgb,
    /// A pressed panel button (the active window in the window list).
    pub pressed: Rgba,
    /// The accent: the current workspace, the active window mark.
    pub accent: Rgb,
}

/// Text that reads on `on`: `text` when it does, otherwise white or black.
fn readable(text: Option<Rgb>, on: Rgb) -> Rgb {
    let luma = 0.299 * on.0 as f64 + 0.587 * on.1 as f64 + 0.114 * on.2 as f64;
    let fallback = if luma < 128.0 {
        (255, 255, 255)
    } else {
        (0, 0, 0)
    };
    text.filter(|t| contrast(*t, on)).unwrap_or(fallback)
}

/// Panel colors of a GTK panel (MATE, XFCE) from the controls theme stylesheet:
/// the rule of the panel's own selectors, and where the theme does not style
/// the panel — the window colors, as GTK draws an unstyled panel.
pub fn gtk_panel_colors(
    css: Option<&str>,
    palette: &super::Palette,
    selectors: &[&str],
) -> PanelColors {
    let rules = css.map(css_rules).unwrap_or_default();
    let background = css_rule_color(&rules, selectors, &["background-color", "background"])
        .unwrap_or((palette.window.0, palette.window.1, palette.window.2, 255));
    let solid = (background.0, background.1, background.2);
    let text = readable(
        css_rule_color(&rules, selectors, &["color"])
            .map(|c| (c.0, c.1, c.2))
            .or(Some(palette.text)),
        solid,
    );
    let pressed = mix(solid, text, 0.18);
    PanelColors {
        background: (background.0, background.1, background.2, 255),
        text,
        pressed: (pressed.0, pressed.1, pressed.2, 255),
        accent: palette.selection,
    }
}

/// Panel colors of a shell panel (Cinnamon, GNOME) from its stylesheet; without
/// one — a dark translucent panel, as both desktops have by default.
pub fn shell_panel_colors(shell: Option<&ShellPalette>, accent: Rgb) -> PanelColors {
    let (background, text) = match shell {
        Some(p) => (p.panel, p.panel_text),
        None => ((32, 32, 32, 240), (255, 255, 255)),
    };
    let solid = (background.0, background.1, background.2);
    let pressed = mix(solid, text, 0.2);
    PanelColors {
        background,
        text,
        pressed: (pressed.0, pressed.1, pressed.2, 255),
        accent,
    }
}

/// The selectors of a MATE panel in GTK stylesheets.
pub const MATE_PANEL_SELECTORS: &[&str] = &[
    "#PanelPlug",
    ".mate-panel-menu-bar",
    "PanelToplevel.background",
    "PanelToplevel",
    "PanelWidget",
];
/// The selectors of an XFCE panel in GTK stylesheets.
pub const XFCE_PANEL_SELECTORS: &[&str] = &[
    ".xfce4-panel.background",
    ".xfce4-panel",
    "#XfcePanelWindow",
    "XfcePanelWindow",
];

// ── drawing helpers ──────────────────────────────────────────────────────

fn solid(c: Rgb) -> Rgba {
    (c.0, c.1, c.2, 255)
}

/// Rough width of a line of text: the renderer centers a label in its
/// rectangle, so a rectangle of the text's own width stands where the text
/// starts.
fn text_width(text: &str, px: i64, bold: bool) -> f64 {
    let k = if bold { 0.62 } else { 0.56 };
    (text.chars().count() as f64 * px as f64 * k).ceil() + 2.0
}

struct Ink<'a> {
    ops: &'a mut Vec<DrawOp>,
    icons: &'a [String],
}

impl Ink<'_> {
    fn fill(&mut self, rect: Rect, color: Rgba) {
        self.ops.push(DrawOp::Fill { rect, color });
    }

    fn rounded(&mut self, rect: Rect, radius: f64, color: Rgba) {
        self.ops.push(DrawOp::Clip {
            rect,
            radii: [radius; 4],
        });
        self.fill(rect, color);
        self.ops.push(DrawOp::Unclip);
    }

    /// Text starting at `x`, centered on the line `y`..`y + h`; returns where it
    /// ends.
    fn text(&mut self, x: f64, y: f64, h: f64, text: &str, px: i64, bold: bool, color: Rgb) -> f64 {
        let w = text_width(text, px, bold);
        self.ops.push(DrawOp::Label {
            rect: (x, y, w, h),
            text: text.to_string(),
            pixel_size: px,
            bold,
            color: solid(color),
        });
        x + w
    }

    /// The first icon found of `names` in the theme's icon set, square of `size`
    /// at `(x, y)`; whether it was drawn.
    fn icon(&mut self, names: &[&str], x: f64, y: f64, size: f64) -> bool {
        let Some(path) = whole_icon(self.icons, names, size.round() as i64) else {
            return false;
        };
        self.ops.push(DrawOp::Image {
            rect: (x.round(), y.round(), size, size),
            path,
            cover: false,
        });
        true
    }
}

const MENU_ICON: &[&str] = &[
    "start-here",
    "distributor-logo",
    "mate-menu",
    "linuxmint-logo",
    "org.xfce.panel.applicationsmenu",
    "applications-other",
];
const BROWSER_ICON: &[&str] = &["internet-web-browser", "web-browser", "firefox"];
const TERMINAL_ICON: &[&str] = &["utilities-terminal", "terminal", "org.gnome.Terminal"];
const FILES_ICON: &[&str] = &[
    "system-file-manager",
    "file-manager",
    "org.gnome.Nautilus",
    "folder",
];
const SETTINGS_ICON: &[&str] = &[
    "preferences-desktop",
    "preferences-system",
    "systemsettings",
    "gnome-control-center",
];
// Full-color icons first: a symbolic one is drawn dark and is lost on a dark
// panel.
const NETWORK_ICON: &[&str] = &[
    "network-wireless-signal-excellent",
    "nm-signal-100",
    "network-wireless",
    "network-wired",
    "network-wireless-signal-excellent-symbolic",
];
const VOLUME_ICON: &[&str] = &[
    "audio-volume-high",
    "audio-volume-medium",
    "audio-volume-high-symbolic",
];
const BATTERY_ICON: &[&str] = &[
    "battery-full-charged",
    "battery-full",
    "battery-100",
    "battery-full-charged-symbolic",
    "battery-full-symbolic",
];
const DESKTOP_ICON: &[&str] = &["user-desktop", "desktop", "preferences-desktop-wallpaper"];

/// The clock on the panels: a fixed time, the picture must not change by itself.
const CLOCK: &str = "10:24";

/// The two windows on the picture, for the window list: icon names and titles.
struct Windows {
    files_title: String,
    dialog_title: String,
}

/// A window list button: an icon and a title; `active` is pressed.
#[allow(clippy::too_many_arguments)]
fn task_button(
    ink: &mut Ink,
    colors: &PanelColors,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    icon: &[&str],
    title: &str,
    active: bool,
) {
    if active {
        ink.rounded((x, y + 2.0, w, h - 4.0), 3.0, colors.pressed);
    } else {
        let c = mix(
            (
                colors.background.0,
                colors.background.1,
                colors.background.2,
            ),
            colors.text,
            0.08,
        );
        ink.rounded((x, y + 2.0, w, h - 4.0), 3.0, solid(c));
    }
    let icon_size = (h - 8.0).clamp(12.0, 16.0);
    ink.icon(icon, x + 6.0, y + (h - icon_size) / 2.0, icon_size);
    let text_x = x + 10.0 + icon_size;
    let room = w - (text_x - x) - 4.0;
    let mut text = title.to_string();
    while text_width(&text, 12, false) > room && text.chars().count() > 2 {
        text.pop();
    }
    ink.text(text_x, y, h, &text, 12, false, colors.text);
}

/// Tray icons and the clock from the right edge `right` on a panel line;
/// returns where they begin.
fn tray(ink: &mut Ink, colors: &PanelColors, right: f64, y: f64, h: f64, bold_clock: bool) -> f64 {
    let px = if h >= 34.0 { 14 } else { 13 };
    let clock_w = text_width(CLOCK, px, bold_clock);
    let mut x = right - 10.0 - clock_w;
    ink.text(x, y, h, CLOCK, px, bold_clock, colors.text);
    let size = if h >= 34.0 { 18.0 } else { 16.0 };
    for names in [BATTERY_ICON, VOLUME_ICON, NETWORK_ICON] {
        if whole_icon(ink.icons, names, size as i64).is_some() {
            x -= size + 8.0;
            ink.icon(names, x, y + (h - size) / 2.0, size);
        }
    }
    x
}

/// Workspace switcher: four cells, the first is the current one.
fn workspaces(ink: &mut Ink, colors: &PanelColors, right: f64, y: f64, h: f64) -> f64 {
    let (cell_w, cell_h) = (30.0, h - 8.0);
    let x0 = right - 6.0 - cell_w * 4.0 - 3.0 * 2.0;
    for i in 0..4 {
        let x = x0 + i as f64 * (cell_w + 2.0);
        let color = if i == 0 {
            solid(colors.accent)
        } else {
            let c = mix(
                (
                    colors.background.0,
                    colors.background.1,
                    colors.background.2,
                ),
                colors.text,
                0.15,
            );
            solid(c)
        };
        ink.fill((x, y + 4.0, cell_w, cell_h), color);
    }
    x0
}

/// Panels of the layout; the work area between them (top, bottom).
fn panels(
    ink: &mut Ink,
    layout: DeskLayout,
    colors: &PanelColors,
    windows: &Windows,
) -> (f64, f64) {
    let (w, h) = (DESK_WIDTH as f64, DESK_HEIGHT as f64);
    match layout {
        DeskLayout::Mate => {
            let ph = 26.0;
            // The top panel: the menu bar, launchers, the tray and the clock.
            ink.fill((0.0, 0.0, w, ph), colors.background);
            ink.icon(MENU_ICON, 6.0, 4.0, 18.0);
            let mut x = 30.0;
            for label in [
                trc("MATE panel menu", "Applications"),
                trc("MATE panel menu", "Places"),
                trc("MATE panel menu", "System"),
            ] {
                x = ink.text(x, 0.0, ph, &label, 13, false, colors.text) + 12.0;
            }
            x += 6.0;
            for names in [BROWSER_ICON, TERMINAL_ICON] {
                if ink.icon(names, x, 3.0, 20.0) {
                    x += 28.0;
                }
            }
            tray(ink, colors, w, 0.0, ph, false);
            // The bottom panel: show desktop, the window list, the workspaces.
            let y = h - ph;
            ink.fill((0.0, y, w, ph), colors.background);
            ink.icon(DESKTOP_ICON, 6.0, y + 5.0, 16.0);
            task_button(
                ink,
                colors,
                30.0,
                y,
                220.0,
                ph,
                FILES_ICON,
                &windows.files_title,
                true,
            );
            task_button(
                ink,
                colors,
                254.0,
                y,
                220.0,
                ph,
                SETTINGS_ICON,
                &windows.dialog_title,
                false,
            );
            workspaces(ink, colors, w, y, ph);
            (ph, h - ph)
        }
        DeskLayout::Cinnamon => {
            let ph = 40.0;
            let y = h - ph;
            ink.fill((0.0, y, w, ph), colors.background);
            ink.icon(MENU_ICON, 10.0, y + 8.0, 24.0);
            let mut x = 50.0;
            for names in [BROWSER_ICON, FILES_ICON, TERMINAL_ICON] {
                if ink.icon(names, x, y + 9.0, 22.0) {
                    x += 34.0;
                }
            }
            x += 10.0;
            // The grouped window list: the open programs with a mark under them,
            // the active one highlighted.
            for (names, active) in [(FILES_ICON, true), (SETTINGS_ICON, false)] {
                if active {
                    ink.rounded((x - 6.0, y + 3.0, 36.0, ph - 6.0), 4.0, colors.pressed);
                }
                ink.icon(names, x, y + 8.0, 24.0);
                ink.fill((x + 2.0, y + ph - 4.0, 20.0, 2.0), solid(colors.accent));
                x += 44.0;
            }
            tray(ink, colors, w, y, ph, false);
            (0.0, y)
        }
        DeskLayout::Xfce => {
            let ph = 28.0;
            ink.fill((0.0, 0.0, w, ph), colors.background);
            ink.icon(MENU_ICON, 6.0, 5.0, 18.0);
            let x = ink.text(
                30.0,
                0.0,
                ph,
                &trc("XFCE panel menu", "Applications"),
                13,
                false,
                colors.text,
            ) + 14.0;
            task_button(
                ink,
                colors,
                x,
                0.0,
                200.0,
                ph,
                FILES_ICON,
                &windows.files_title,
                true,
            );
            task_button(
                ink,
                colors,
                x + 204.0,
                0.0,
                200.0,
                ph,
                SETTINGS_ICON,
                &windows.dialog_title,
                false,
            );
            let tray_x = tray(ink, colors, w, 0.0, ph, false);
            workspaces(ink, colors, tray_x - 6.0, 0.0, ph);
            // The dock at the bottom: launchers in a rounded box.
            let launchers: Vec<&[&str]> = vec![
                &["user-desktop", "desktop"],
                TERMINAL_ICON,
                FILES_ICON,
                BROWSER_ICON,
                &["system-search", "edit-find"],
                &["folder", "inode-directory"],
            ];
            let size = 32.0;
            let dock_w = launchers.len() as f64 * (size + 10.0) + 10.0;
            let dock_h = size + 12.0;
            let dock_x = ((w - dock_w) / 2.0).round();
            let dock_y = h - dock_h - 4.0;
            ink.rounded((dock_x, dock_y, dock_w, dock_h), 6.0, colors.background);
            let mut x = dock_x + 10.0;
            for names in launchers {
                ink.icon(names, x, dock_y + 6.0, size);
                x += size + 10.0;
            }
            (ph, dock_y)
        }
        DeskLayout::Gnome => {
            let ph = 28.0;
            ink.fill((0.0, 0.0, w, ph), colors.background);
            ink.text(
                12.0,
                0.0,
                ph,
                &trc("GNOME top bar", "Activities"),
                13,
                true,
                colors.text,
            );
            let clock_w = text_width(CLOCK, 13, true);
            ink.text(
                ((w - clock_w) / 2.0).round(),
                0.0,
                ph,
                CLOCK,
                13,
                true,
                colors.text,
            );
            let mut x = w - 12.0;
            for names in [BATTERY_ICON, VOLUME_ICON, NETWORK_ICON] {
                if whole_icon(ink.icons, names, 16).is_some() {
                    x -= 16.0 + 8.0;
                    ink.icon(names, x, 6.0, 16.0);
                }
            }
            (ph, h)
        }
    }
}

/// Icons on the desktop: the computer, the home folder, the trash, in a column
/// on the left with their names under them.
fn desktop_icons(ink: &mut Ink, top: f64) {
    let items: [(&[&str], String); 3] = [
        (&["computer", "user-desktop"], tr("Computer")),
        (&["user-home", "folder-home"], trc("home folder", "Home")),
        (
            &["user-trash", "user-trash-full"],
            trc("home folder", "Trash"),
        ),
    ];
    let mut y = top + 18.0;
    for (names, label) in items {
        if !ink.icon(names, 36.0, y, 48.0) {
            continue;
        }
        let w = 100.0;
        // A shadow under the white name, as desktops draw it over a picture.
        ink.ops.push(DrawOp::Label {
            rect: (11.0, y + 51.0, w, 18.0),
            text: label.clone(),
            pixel_size: 12,
            bold: false,
            color: (0, 0, 0, 200),
        });
        ink.ops.push(DrawOp::Label {
            rect: (10.0, y + 50.0, w, 18.0),
            text: label,
            pixel_size: 12,
            bold: false,
            color: (255, 255, 255, 255),
        });
        y += 92.0;
    }
}

// ── windows ──────────────────────────────────────────────────────────────

/// Which window borders the windows get.
enum Borders<'a> {
    Metacity(&'a Path),
    Xfwm4(&'a Path),
    Plain,
}

/// Title bar height of the plain frame.
const PLAIN_TITLE: f64 = 28.0;

/// The outer size of a window in `borders` around contents of `client`, and the
/// contents offset inside it.
fn frame_metrics(
    borders: &Borders,
    gtk: &metacity::GtkColors,
    client: (f64, f64),
) -> (f64, f64, f64, f64) {
    match borders {
        Borders::Metacity(dir) => {
            if let Some((_, place)) = metacity::window_frame(dir, gtk, "", (0.0, 0.0), client, true)
            {
                // The contents place gives the left and top borders; the frame is
                // symmetrical left to right, the bottom is taken as the left.
                let (left, top) = (place.0, place.1);
                return (client.0 + left * 2.0, client.1 + top + left, left, top);
            }
            (client.0, client.1 + PLAIN_TITLE, 0.0, PLAIN_TITLE)
        }
        Borders::Xfwm4(dir) => match super::xfwm4_borders(&dir.join("xfwm4"), true) {
            Some((title, left, right, bottom)) => (
                client.0 + left + right,
                client.1 + title + bottom,
                left,
                title,
            ),
            None => (client.0, client.1 + PLAIN_TITLE, 0.0, PLAIN_TITLE),
        },
        Borders::Plain => (client.0, client.1 + PLAIN_TITLE, 0.0, PLAIN_TITLE),
    }
}

/// A window at `origin` around contents of `client`: its shadow and frame; the
/// place of the contents.
fn window(
    ops: &mut Vec<DrawOp>,
    borders: &Borders,
    gtk: &metacity::GtkColors,
    title: &str,
    origin: (f64, f64),
    client: (f64, f64),
    focus: bool,
) -> Rect {
    // A soft shadow under the window, as a compositor draws it.
    let (ow, oh, _, _) = frame_metrics(borders, gtk, client);
    for (grow, alpha) in [(10.0, 14u8), (6.0, 22), (3.0, 34)] {
        ops.push(DrawOp::Clip {
            rect: (
                origin.0 - grow,
                origin.1 - grow + 4.0,
                ow + grow * 2.0,
                oh + grow * 2.0,
            ),
            radii: [grow + 4.0; 4],
        });
        ops.push(DrawOp::Fill {
            rect: (
                origin.0 - grow,
                origin.1 - grow + 4.0,
                ow + grow * 2.0,
                oh + grow * 2.0,
            ),
            color: (0, 0, 0, alpha),
        });
        ops.push(DrawOp::Unclip);
    }
    match borders {
        Borders::Metacity(dir) => {
            if let Some((frame, place)) =
                metacity::window_frame(dir, gtk, title, origin, client, focus)
            {
                ops.extend(frame);
                return place;
            }
        }
        Borders::Xfwm4(dir) => {
            let rect = (origin.0, origin.1, ow, oh);
            if let Some((frame, place)) =
                xfwm4_frame(&dir.join("xfwm4"), rect, focus, Some((title, 13)))
            {
                // The frame parts do not cover the contents: the window background
                // goes first, the contents are drawn over it by the caller.
                ops.push(DrawOp::Fill {
                    rect: place,
                    color: solid(gtk.palette.window),
                });
                ops.extend(frame);
                return place;
            }
        }
        Borders::Plain => {}
    }
    // The plain frame in the controls colors.
    let p = gtk.palette;
    let outer = (origin.0, origin.1, client.0, client.1 + PLAIN_TITLE);
    ops.push(DrawOp::Clip {
        rect: outer,
        radii: [6.0, 6.0, 0.0, 0.0],
    });
    let bar = if focus {
        p.titlebar
    } else {
        mix(p.titlebar, p.window, 0.5)
    };
    ops.push(DrawOp::Fill {
        rect: (outer.0, outer.1, outer.2, PLAIN_TITLE),
        color: solid(bar),
    });
    let ink = if focus {
        p.text
    } else {
        mix(p.text, bar, 0.45)
    };
    ops.push(DrawOp::Label {
        rect: (outer.0 + 12.0, outer.1, outer.2 - 24.0, PLAIN_TITLE),
        text: title.to_string(),
        pixel_size: 13,
        bold: true,
        color: solid(ink),
    });
    ops.push(DrawOp::Unclip);
    (outer.0, outer.1 + PLAIN_TITLE, client.0, client.1)
}

/// The file manager contents drawn in the theme colors (when there is no
/// snapshot of real widgets): a tool bar, the places on the left, folder icons.
fn files_drawn(ops: &mut Vec<DrawOp>, p: &super::Palette, icons: &[String], client: Rect) {
    let (x, y, w, h) = client;
    let mut ink = Ink { ops, icons };
    ink.fill(client, solid(p.window));
    // Tool bar.
    let bar = 40.0;
    for i in 0..2 {
        ink.rounded(
            (x + 8.0 + i as f64 * 34.0, y + 6.0, 30.0, 28.0),
            4.0,
            solid(p.button),
        );
    }
    ink.rounded((x + 84.0, y + 6.0, w - 130.0, 28.0), 4.0, solid(p.view));
    ink.text(
        x + 94.0,
        y + 6.0,
        28.0,
        &trc("home folder", "Home"),
        13,
        false,
        p.text,
    );
    // Places.
    let side = 170.0;
    ink.fill(
        (x, y + bar, side, h - bar),
        solid(mix(p.window, p.view, 0.35)),
    );
    let places: [(&[&str], String); 6] = [
        (&["user-home", "folder-home"], trc("home folder", "Home")),
        (&["user-desktop", "desktop"], trc("home folder", "Desktop")),
        (
            &["folder-documents", "folder"],
            trc("home folder", "Documents"),
        ),
        (
            &["folder-download", "folder"],
            trc("home folder", "Downloads"),
        ),
        (
            &["folder-pictures", "folder"],
            trc("home folder", "Pictures"),
        ),
        (
            &["user-trash", "user-trash-full"],
            trc("home folder", "Trash"),
        ),
    ];
    for (i, (names, label)) in places.iter().enumerate() {
        let row_y = y + bar + 8.0 + i as f64 * 28.0;
        let selected = i == 0;
        if selected {
            ink.fill((x, row_y, side, 28.0), solid(p.selection));
        }
        ink.icon(names, x + 12.0, row_y + 6.0, 16.0);
        let color = if selected { p.selection_text } else { p.text };
        ink.text(x + 36.0, row_y, 28.0, label, 13, false, color);
    }
    // Folder view.
    let view = (x + side, y + bar, w - side, h - bar);
    ink.fill(view, solid(p.view));
    files_grid(&mut ink, p, view);
}

/// The folder icons of the view: the user folders with their names.
fn files_grid(ink: &mut Ink, p: &super::Palette, view: Rect) {
    let folders: [(&[&str], String); 8] = [
        (&["user-desktop", "folder"], trc("home folder", "Desktop")),
        (
            &["folder-documents", "folder"],
            trc("home folder", "Documents"),
        ),
        (
            &["folder-download", "folder"],
            trc("home folder", "Downloads"),
        ),
        (&["folder-music", "folder"], trc("home folder", "Music")),
        (
            &["folder-pictures", "folder"],
            trc("home folder", "Pictures"),
        ),
        (&["folder-videos", "folder"], trc("home folder", "Videos")),
        (
            &["folder-templates", "folder"],
            trc("home folder", "Templates"),
        ),
        (
            &["folder-publicshare", "folder"],
            trc("home folder", "Public"),
        ),
    ];
    let (cell_w, cell_h) = (104.0, 100.0);
    let columns = ((view.2 - 16.0) / cell_w).floor().max(1.0) as usize;
    for (i, (names, label)) in folders.iter().enumerate() {
        let (col, row) = (i % columns, i / columns);
        let cx = view.0 + 12.0 + col as f64 * cell_w;
        let cy = view.1 + 12.0 + row as f64 * cell_h;
        if cy + cell_h > view.1 + view.3 {
            break;
        }
        let selected = i == 4;
        if selected {
            ink.rounded(
                (cx + 4.0, cy, cell_w - 8.0, cell_h - 8.0),
                4.0,
                solid(mix(p.view, p.selection, 0.35)),
            );
        }
        ink.icon(names, cx + (cell_w - 56.0) / 2.0, cy + 6.0, 56.0);
        let mut text = label.clone();
        while text_width(&text, 12, false) > cell_w - 6.0 && text.chars().count() > 2 {
            text.pop();
        }
        ink.ops.push(DrawOp::Label {
            rect: (cx, cy + 66.0, cell_w, 18.0),
            text,
            pixel_size: 12,
            bold: false,
            color: solid(p.text),
        });
    }
}

/// The dialog contents drawn in the theme colors (when there is no snapshot).
fn dialog_drawn(ops: &mut Vec<DrawOp>, p: &super::Palette, client: Rect) {
    let (x, y, cw, _) = client;
    let ink = mix(p.window, p.text, 0.55);
    ops.push(DrawOp::Fill {
        rect: client,
        color: solid(p.window),
    });
    ops.push(DrawOp::Fill {
        rect: (x + 20.0, y + 20.0, 110.0, 30.0),
        color: solid(p.button),
    });
    ops.push(DrawOp::Fill {
        rect: (x + 40.0, y + 33.0, 70.0, 5.0),
        color: solid(p.text),
    });
    ops.push(DrawOp::Fill {
        rect: (x + 20.0, y + 66.0, cw - 40.0, 150.0),
        color: solid(p.view),
    });
    ops.push(DrawOp::Fill {
        rect: (x + 20.0, y + 96.0, cw - 40.0, 26.0),
        color: solid(p.selection),
    });
    for (i, line_w) in [160.0, 120.0, 190.0, 140.0, 100.0].iter().enumerate() {
        let line_y = y + 76.0 + i as f64 * 28.0;
        let color = if i == 1 {
            solid(p.selection_text)
        } else {
            solid(ink)
        };
        ops.push(DrawOp::Fill {
            rect: (x + 34.0, line_y + 6.0, *line_w, 6.0),
            color,
        });
    }
}

/// The panel colors of `theme` on its layout.
fn panel_colors(theme: &WholeTheme, gtk: &metacity::GtkColors) -> PanelColors {
    let p = &gtk.palette;
    match theme.layout {
        DeskLayout::Mate | DeskLayout::Xfce => {
            let css = theme.gtk_dir.as_deref().and_then(|d| {
                ["gtk-3.0", "gtk-3.20", "gtk-4.0"]
                    .iter()
                    .find_map(|sub| gtk_css_text(&Path::new(d).join(sub)))
            });
            let selectors = if theme.layout == DeskLayout::Mate {
                MATE_PANEL_SELECTORS
            } else {
                XFCE_PANEL_SELECTORS
            };
            gtk_panel_colors(css.as_deref(), p, selectors)
        }
        DeskLayout::Cinnamon | DeskLayout::Gnome => {
            let shell = theme
                .shell_css
                .as_deref()
                .and_then(|c| read_text(Path::new(c)))
                .and_then(|css| shell_palette(&css));
            shell_panel_colors(shell.as_ref(), p.selection)
        }
    }
}

/// The icon files of the file manager snapshot from the theme's icon set
/// ([`crate::widget_shot::DESK_ICON_ROLES`]).
pub fn desk_icons_of(theme: &WholeTheme) -> Vec<(String, String)> {
    crate::widget_shot::desk_icons(|names, size| whole_icon(&theme.icon_dirs, names, size as i64))
}

/// The desktop picture of a whole theme ([`DESK_WIDTH`]×[`DESK_HEIGHT`]).
pub fn desktop_picture(theme: &WholeTheme) -> CardPicture {
    let (w, h) = (DESK_WIDTH as f64, DESK_HEIGHT as f64);
    let gtk = theme
        .gtk_dir
        .as_deref()
        .map(|d| metacity::GtkColors::of_theme(Path::new(d)))
        .unwrap_or_else(metacity::GtkColors::fallback);
    let p = gtk.palette;
    let mut ops = Vec::new();
    // The wallpaper, and under it a gradient in the theme colors (a picture that
    // fails to load leaves a calm background, not a hole).
    let deep = mix(p.selection, (20, 24, 32), 0.55);
    ops.push(DrawOp::Shade {
        rect: (0.0, 0.0, w, h),
        direction: super::ShadeDirection::Diagonal,
        colors: vec![solid(mix(p.selection, (255, 255, 255), 0.15)), solid(deep)],
    });
    if let Some(path) = &theme.wallpaper {
        ops.push(DrawOp::Image {
            rect: (0.0, 0.0, w, h),
            path: path.clone(),
            cover: true,
        });
    }
    let windows = Windows {
        files_title: trc("home folder", "Home"),
        dialog_title: tr("Preferences"),
    };
    let colors = panel_colors(theme, &gtk);
    let mut panel_ops = Vec::new();
    let (top, bottom) = panels(
        &mut Ink {
            ops: &mut panel_ops,
            icons: &theme.icon_dirs,
        },
        theme.layout,
        &colors,
        &windows,
    );
    desktop_icons(
        &mut Ink {
            ops: &mut ops,
            icons: &theme.icon_dirs,
        },
        top,
    );
    let borders = match (theme.layout, &theme.borders_dir, &theme.xfwm4_dir) {
        (DeskLayout::Xfce, _, Some(x)) => Borders::Xfwm4(Path::new(x)),
        (_, Some(m), _) => Borders::Metacity(Path::new(m)),
        (_, None, Some(x)) => Borders::Xfwm4(Path::new(x)),
        _ => Borders::Plain,
    };
    // The inactive dialog behind, on the right.
    let (dw, _, _, _) = frame_metrics(&borders, &gtk, DIALOG_CLIENT);
    let dialog_at = ((w - dw - 70.0).round(), top + 40.0);
    let dialog = window(
        &mut ops,
        &borders,
        &gtk,
        &windows.dialog_title,
        dialog_at,
        DIALOG_CLIENT,
        false,
    );
    match &theme.widgets_shot {
        Some(shot) => {
            ops.push(DrawOp::Fill {
                rect: dialog,
                color: solid(p.window),
            });
            ops.push(DrawOp::Image {
                rect: dialog,
                path: shot.clone(),
                cover: false,
            });
        }
        None => dialog_drawn(&mut ops, &p, dialog),
    }
    // The active file manager in front, overlapping it.
    let (_, fh, _, _) = frame_metrics(&borders, &gtk, FILES_CLIENT);
    let files_y = (top + 110.0).min(bottom - fh - 16.0).max(top + 8.0);
    let files = window(
        &mut ops,
        &borders,
        &gtk,
        &windows.files_title,
        (180.0, files_y.round()),
        FILES_CLIENT,
        true,
    );
    match &theme.files_shot {
        Some(shot) => {
            ops.push(DrawOp::Fill {
                rect: files,
                color: solid(p.window),
            });
            ops.push(DrawOp::Image {
                rect: files,
                path: shot.clone(),
                cover: false,
            });
        }
        None => files_drawn(&mut ops, &p, &theme.icon_dirs, files),
    }
    ops.extend(panel_ops);
    // The theme's pointer over the file manager.
    let pointer = theme.cursor_dir.as_deref().and_then(|d| {
        let cursors = Path::new(d).join("cursors");
        ["left_ptr", "default", "arrow"].iter().find_map(|n| {
            let data = std::fs::read(cursors.join(n)).ok()?;
            xcursor_first_frame(&data, 24)
        })
    });
    if let Some((pw, ph, rgba)) = pointer {
        ops.push(DrawOp::Pixels {
            x: (files.0 + files.2 * 0.66).round(),
            y: (files.1 + files.3 * 0.42).round(),
            width: pw,
            height: ph,
            rgba,
        });
    }
    CardPicture {
        source: PreviewSource::Sample,
        what: if theme.files_shot.is_some() || theme.widgets_shot.is_some() {
            "desktop with real widgets"
        } else {
            "desktop in the theme colors"
        },
        width: DESK_WIDTH,
        height: DESK_HEIGHT,
        base: BASE_BACKGROUND,
        ops,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_pick_is_stable_and_spread() {
        let c: Vec<String> = (0..6).map(|i| format!("/w/{i}.png")).collect();
        assert_eq!(pick_wallpaper(&c, "Menta"), pick_wallpaper(&c, "Menta"));
        assert_eq!(pick_wallpaper(&[], "Menta"), None);
        let names = [
            "Menta",
            "BlueMenta",
            "YaruOk",
            "Yaru-MATE-light",
            "TraditionalOk",
            "HighContrast",
        ];
        let picked: std::collections::HashSet<_> =
            names.iter().filter_map(|n| pick_wallpaper(&c, n)).collect();
        assert!(picked.len() >= 3, "{picked:?}");
    }

    #[test]
    fn layouts_follow_the_desktop_and_the_kind() {
        assert_eq!(DeskLayout::for_desktop("mate"), DeskLayout::Mate);
        assert_eq!(DeskLayout::for_desktop("cinnamon"), DeskLayout::Cinnamon);
        assert_eq!(DeskLayout::for_desktop("xfce"), DeskLayout::Xfce);
        assert_eq!(
            DeskLayout::for_kind("cinnamontheme"),
            Some(DeskLayout::Cinnamon)
        );
        assert_eq!(DeskLayout::for_kind("gnomeshell"), Some(DeskLayout::Gnome));
        assert_eq!(DeskLayout::for_kind("gtk"), None);
    }

    #[test]
    fn mate_panel_takes_the_theme_rule_or_the_window_colors() {
        let p = metacity::GtkColors::fallback().palette;
        let css =
            ".mate-panel-menu-bar { background-color: #212121; color: rgba(255, 255, 255, 0.6); }";
        let c = gtk_panel_colors(Some(css), &p, MATE_PANEL_SELECTORS);
        assert_eq!(c.background, (0x21, 0x21, 0x21, 255));
        assert_eq!(c.text, (255, 255, 255));
        let plain = gtk_panel_colors(None, &p, MATE_PANEL_SELECTORS);
        assert_eq!(plain.background, solid(p.window));
        assert!(contrast(plain.text, p.window));
    }

    #[test]
    fn scene_has_wallpaper_panels_two_windows_and_shots() {
        let theme = WholeTheme {
            name: "Sample".into(),
            layout: DeskLayout::Mate,
            wallpaper: Some("/w/a.png".into()),
            widgets_shot: Some("/s/dialog.png".into()),
            files_shot: Some("/s/files.png".into()),
            ..WholeTheme::default()
        };
        let pic = desktop_picture(&theme);
        assert_eq!((pic.width, pic.height), (DESK_WIDTH, DESK_HEIGHT));
        assert_eq!(pic.what, "desktop with real widgets");
        let images: Vec<&str> = pic
            .ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Image { path, .. } => Some(path.as_str()),
                _ => None,
            })
            .collect();
        // The wallpaper first, the dialog behind the file manager.
        assert_eq!(images, ["/w/a.png", "/s/dialog.png", "/s/files.png"]);
        // Both MATE panels span the screen width.
        let panels = pic
            .ops
            .iter()
            .filter(|op| matches!(op, DrawOp::Fill { rect, .. } if rect.2 == DESK_WIDTH as f64 && rect.3 == 26.0))
            .count();
        assert_eq!(panels, 2);
        let drawn = desktop_picture(&WholeTheme::default());
        assert_eq!(drawn.what, "desktop in the theme colors");
    }
}
