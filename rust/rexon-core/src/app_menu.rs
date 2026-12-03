//! "Application menu" of the "Appearance" tab: choosing ONLY the menu on the
//! panel — on every desktop that has one — without touching the rest of the
//! panel (Wehrwolfmann's decision of 27.11.2026). Before this the menu changed
//! only together with the whole MATE layout (`mate_panel`) or with a full
//! Plasma panel reset.
//!
//! All the logic is here: the list of menus per desktop, what is installed,
//! which menu is on the panel now, the replacement plan, the copy of the panel
//! before the change and "Restore previous menu". The section ("Appearance",
//! `AppMenuSection.qml`) only shows [`read_state`] and calls [`apply`] /
//! [`revert`]. Everything goes through [`LookIo`], so the plans are checked on
//! fake desktops.
//!
//! How each desktop keeps its menu (checked against the programs on the
//! system, 27.11.2026):
//! * **KDE Plasma 6.8** — a widget on the panel: `org.kde.plasma.kickoff`
//!   ("Application Launcher"), `org.kde.plasma.kicker` ("Application Menu"),
//!   `org.kde.plasma.kickerdash` ("Application Dashboard", kdeplasma-addons).
//!   All three declare `X-Plasma-Provides: org.kde.plasma.launchermenu` — the
//!   set the panel's own "Show Alternatives…" offers. That dialog creates the
//!   new widget at the old one's place, moves the global shortcut and copies
//!   the widget's settings, then removes the old one. In a running Plasma
//!   session we do the same through the shell's scripting interface
//!   (`org.kde.PlasmaShell.evaluateScript`: `panels()`, `widgets()`,
//!   `addWidget`, the widget's `index` — its place in the panel's
//!   `AppletOrder` — and `globalShortcut`), see [`plasma_script`]. Without a
//!   running shell (another desktop is chosen in "Current desktop") the
//!   widget's `plugin=` line in `plasma-org.kde.plasma.desktop-appletsrc` is
//!   changed — the same id, so the place and settings stay; Plasma reads it at
//!   the next login ([`plasma_offline_edit`]).
//! * **MATE** — a panel object in `/org/mate/panel/`: `object-type` `menu`
//!   (the main menu button) or `menu-bar` (Applications · Places · System),
//!   or an applet — MATE Menu, Mint Menu (Brisk from earlier releases). It is
//!   replaced the way the Brisk menu already is: a new object at the same
//!   place, then the swap in `object-id-list` (`mate_panel::menu_swap`); the
//!   running panel follows the list by itself.
//! * **Xfce** — a panel plugin `/plugins/plugin-N` = `applicationsmenu` or
//!   `whiskermenu` in the `xfce4-panel` xfconf channel; the same `N` stays in
//!   the panel's `plugin-ids`, so the place is kept; the panel is restarted
//!   (`xfce4-panel -r`) to load the new plugin.
//! * **Cinnamon** — an applet in `org.cinnamon enabled-applets`
//!   (`panel:zone:order:uuid:instance`): the uuid is replaced at the same
//!   panel, zone and order, with a fresh instance number; Cinnamon rebuilds the
//!   panel by itself. Menus other than `menu@cinnamon.org` come from Cinnamon
//!   Spices.
//! * **Budgie** — an applet `/com/solus-project/budgie-panel/applets/{uuid}/`
//!   whose `name` is the plugin name ("Budgie Menu", "AppMenu" of
//!   budgie-extras); budgie-panel reads it on start (`--replace`).
//! * **LXQt** — a plugin group of `~/.config/lxqt/panel.conf` with
//!   `type=mainmenu` or `type=fancymenu`; the panel module is restarted
//!   through the LXQt session.
//! * **GNOME** — there is no menu on the panel: the stock way is the
//!   Activities overview. A menu comes from an extension: "Applications Menu"
//!   (gnome-shell-extensions, the GNOME Classic menu) or ArcMenu
//!   (extensions.gnome.org); the shell follows `enabled-extensions` itself.
//!
//! A missing menu is installed before applying, by the rule "dependencies are
//! installed right away" (24.10.2026): a repository package (the password
//! window is the protection), an AUR build (said in the confirmation), a
//! Cinnamon Spices applet, a GNOME extension. The panel is copied before every
//! change (`backup::panel_save_live`, reason [`BACKUP_REASON`]), and the menu
//! that was there before the first change is remembered: "Restore previous
//! menu" puts it back (and, if it cannot, returns the copy of the panel).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::animations::{argv, gsettings_get, run_steps, LookCtx, LookIo, LookStep};
use crate::i18n::{n_, tr, trf};
use crate::mate_panel::{gvariant_string_array, gvariant_strings, MenuObject};

/// Why the panel copy was made (`backup::PanelSnapshot::reason`).
pub const BACKUP_REASON: &str = "before_menu";

/// The appletsrc of the Plasma shell (relative to the config home).
pub const PLASMA_APPLETSRC: &str = "plasma-org.kde.plasma.desktop-appletsrc";

/// The MATE panel dconf branch.
const MATE_DIR: &str = "/org/mate/panel/";
/// The Budgie panel dconf branch.
const BUDGIE_DIR: &str = "/com/solus-project/budgie-panel/";

/// A desktop with a menu Rexon can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desk {
    Plasma,
    Mate,
    Xfce,
    Cinnamon,
    Budgie,
    Lxqt,
    Gnome,
}

/// The desktop by the core's identifier (`system::detect_current_de`).
pub fn desk_of(de: &str) -> Option<Desk> {
    Some(match de {
        "kde" | "plasma" => Desk::Plasma,
        "mate" => Desk::Mate,
        "xfce" => Desk::Xfce,
        "cinnamon" | "cinnamon-mint" => Desk::Cinnamon,
        "budgie" => Desk::Budgie,
        "lxqt" => Desk::Lxqt,
        "gnome" => Desk::Gnome,
        _ => return None,
    })
}

impl Desk {
    /// The program that draws the panel: no program — no section.
    fn panel_program(self) -> &'static str {
        match self {
            Desk::Plasma => "plasmashell",
            Desk::Mate => "mate-panel",
            Desk::Xfce => "xfce4-panel",
            Desk::Cinnamon => "cinnamon",
            Desk::Budgie => "budgie-panel",
            Desk::Lxqt => "lxqt-panel",
            Desk::Gnome => "gnome-shell",
        }
    }
}

/// Where a menu comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Part of the desktop itself.
    Builtin,
    /// A package of the distribution's repositories.
    Repo(&'static str),
    /// Only in AUR (it gets built).
    Aur(&'static str),
    /// A Cinnamon Spices applet (the uuid is [`MenuDef::native`]).
    Spices,
    /// An extensions.gnome.org extension (the uuid is [`MenuDef::native`]).
    Ego,
    /// Nowhere to get it from in this distribution family.
    Missing,
}

/// The source per distribution family (`system::PkgFamily::as_str`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sources {
    pub arch: Source,
    pub debian: Source,
    pub fedora: Source,
    pub suse: Source,
}

impl Sources {
    const fn all(s: Source) -> Self {
        Sources {
            arch: s,
            debian: s,
            fedora: s,
            suse: s,
        }
    }

    pub fn of(&self, family: &str) -> Source {
        match family {
            "arch" => self.arch,
            "debian" => self.debian,
            "fedora" => self.fedora,
            "suse" => self.suse,
            // Rexon does not install packages here (SteamOS, an immutable
            // system, an unknown package manager): only what needs no package.
            _ => match self.arch {
                s @ (Source::Builtin | Source::Spices | Source::Ego) => s,
                _ => Source::Missing,
            },
        }
    }
}

/// The schematic preview drawn by the section (no screenshots of other
/// projects: the shapes only).
pub mod preview {
    /// A start menu: search, a list of programs or categories, a column of places.
    pub const START: &str = "start";
    /// Two columns: places and the session on the left, programs on the right.
    pub const COLUMNS: &str = "columns";
    /// A classic cascading menu: categories open submenus.
    pub const CASCADE: &str = "cascade";
    /// A grid of program icons in a popup.
    pub const GRID: &str = "grid";
    /// The whole screen: a grid of icons over a dimmed desktop.
    pub const FULLSCREEN: &str = "fullscreen";
    /// Text menus on the panel: Applications · Places · System.
    pub const MENU_BAR: &str = "menubar";
}

/// A menu that can be put on the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuDef {
    /// Our identifier (stable: it is kept in the state file).
    pub id: &'static str,
    pub desk: Desk,
    /// What the panel stores: the Plasma widget id; for MATE `menu`,
    /// `menu-bar` or the applet iid; the Xfce plugin name; the Cinnamon uuid;
    /// the Budgie plugin name; the LXQt plugin type; the GNOME extension uuid
    /// (empty — no extension, the Activities overview).
    pub native: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub preview: &'static str,
    pub sources: Sources,
}

const BUILTIN: Sources = Sources::all(Source::Builtin);

/// Every menu Rexon offers, in display order per desktop. The desktop's own
/// menu comes first. Package names checked on 27.11.2026: Arch/CachyOS with
/// `pacman -Si`, the Cinnamon Spices uuids in the site's applet index; for the
/// other families only names known for sure, the rest is [`Source::Missing`].
pub const MENUS: &[MenuDef] = &[
    // ── KDE Plasma ──
    MenuDef {
        id: "plasma-kickoff",
        desk: Desk::Plasma,
        native: "org.kde.plasma.kickoff",
        title: n_("Application Launcher"),
        description: n_("Plasma's standard menu: search, favourites and programs by category in one popup."),
        preview: preview::START,
        sources: BUILTIN,
    },
    MenuDef {
        id: "plasma-kicker",
        desk: Desk::Plasma,
        native: "org.kde.plasma.kicker",
        title: n_("Application Menu"),
        description: n_("A classic cascading menu: categories open submenus, like the Start menu of older Windows."),
        preview: preview::CASCADE,
        sources: BUILTIN,
    },
    MenuDef {
        id: "plasma-kickerdash",
        desk: Desk::Plasma,
        native: "org.kde.plasma.kickerdash",
        title: n_("Application Dashboard"),
        description: n_("Programs as a full-screen grid of icons with search, like on a phone or tablet."),
        preview: preview::FULLSCREEN,
        sources: Sources {
            arch: Source::Repo("kdeplasma-addons"),
            debian: Source::Repo("plasma-widgets-addons"),
            fedora: Source::Repo("kdeplasma-addons"),
            suse: Source::Repo("kdeplasma6-addons"),
        },
    },
    // ── MATE ──
    MenuDef {
        id: "mate-main-menu",
        desk: Desk::Mate,
        native: "menu",
        title: n_("Main menu button"),
        description: n_("MATE's own menu button: a cascading menu of programs, places and settings."),
        preview: preview::CASCADE,
        sources: BUILTIN,
    },
    MenuDef {
        id: "mate-menu-bar",
        desk: Desk::Mate,
        native: "menu-bar",
        title: n_("Classic menu bar"),
        description: n_("Three menus right on the panel — Applications, Places and System — as in classic GNOME 2."),
        preview: preview::MENU_BAR,
        sources: BUILTIN,
    },
    MenuDef {
        id: "mate-menu",
        desk: Desk::Mate,
        native: crate::mate_panel::MATE_MENU_IID,
        title: n_("MATE Menu"),
        description: n_("The Ubuntu MATE start menu: search, favourites and programs by category."),
        preview: preview::START,
        sources: Sources {
            arch: Source::Aur("mate-menu"),
            debian: Source::Repo("mate-menu"),
            fedora: Source::Repo("mate-menu"),
            suse: Source::Repo("mate-menu"),
        },
    },
    MenuDef {
        id: "mate-mintmenu",
        desk: Desk::Mate,
        native: "MintMenuAppletFactory::MintMenuApplet",
        title: n_("Mint Menu"),
        description: n_("The Linux Mint menu: places and the session on the left, programs by category on the right."),
        preview: preview::COLUMNS,
        sources: Sources { arch: Source::Aur("mintmenu"), debian: Source::Missing, fedora: Source::Missing, suse: Source::Missing },
    },
    // ── Xfce ──
    MenuDef {
        id: "xfce-applications",
        desk: Desk::Xfce,
        native: "applicationsmenu",
        title: n_("Applications Menu"),
        description: n_("Xfce's own cascading menu: categories open submenus."),
        preview: preview::CASCADE,
        sources: BUILTIN,
    },
    MenuDef {
        id: "xfce-whisker",
        desk: Desk::Xfce,
        native: "whiskermenu",
        title: n_("Whisker Menu"),
        description: n_("A start menu with search, favourites, recently used programs and categories."),
        preview: preview::START,
        sources: Sources {
            arch: Source::Repo("xfce4-whiskermenu-plugin"),
            debian: Source::Repo("xfce4-whiskermenu-plugin"),
            fedora: Source::Repo("xfce4-whiskermenu-plugin"),
            suse: Source::Repo("xfce4-panel-plugin-whiskermenu"),
        },
    },
    // ── Cinnamon ──
    MenuDef {
        id: "cinnamon-menu",
        desk: Desk::Cinnamon,
        native: "menu@cinnamon.org",
        title: n_("Cinnamon Menu"),
        description: n_("Cinnamon's standard menu: favourites, places and programs by category."),
        preview: preview::START,
        sources: BUILTIN,
    },
    MenuDef {
        id: "cinnamon-cinnamenu",
        desk: Desk::Cinnamon,
        native: "Cinnamenu@json",
        title: n_("Cinnamenu"),
        description: n_("A flexible menu: programs as a list or a grid, with search and a file browser."),
        preview: preview::GRID,
        sources: Sources::all(Source::Spices),
    },
    MenuDef {
        id: "cinnamon-cinnvii",
        desk: Desk::Cinnamon,
        native: "CinnVIIStarkMenu@NikoKrause",
        title: n_("CinnVIIStarkMenu"),
        description: n_("A menu shaped like the Windows 7 Start menu: programs on the left, places on the right."),
        preview: preview::START,
        sources: Sources::all(Source::Spices),
    },
    MenuDef {
        id: "cinnamon-menueleven",
        desk: Desk::Cinnamon,
        native: "menueleven@djb",
        title: n_("MenuEleven"),
        description: n_("A start menu laid out like the Windows 11 one: pinned programs and search."),
        preview: preview::GRID,
        sources: Sources::all(Source::Spices),
    },
    // ── Budgie ──
    MenuDef {
        id: "budgie-menu",
        desk: Desk::Budgie,
        native: "Budgie Menu",
        title: n_("Budgie Menu"),
        description: n_("Budgie's standard menu: search and programs by category."),
        preview: preview::START,
        sources: BUILTIN,
    },
    MenuDef {
        id: "budgie-appmenu",
        desk: Desk::Budgie,
        native: "AppMenu",
        title: n_("Application grid"),
        description: n_("Programs as a grid of large icons with search (from Budgie Extras)."),
        preview: preview::GRID,
        sources: Sources { arch: Source::Repo("budgie-extras"), debian: Source::Missing, fedora: Source::Missing, suse: Source::Missing },
    },
    // ── LXQt ──
    MenuDef {
        id: "lxqt-mainmenu",
        desk: Desk::Lxqt,
        native: "mainmenu",
        title: n_("Main menu"),
        description: n_("LXQt's classic cascading menu with search."),
        preview: preview::CASCADE,
        sources: BUILTIN,
    },
    MenuDef {
        id: "lxqt-fancymenu",
        desk: Desk::Lxqt,
        native: "fancymenu",
        title: n_("Fancy menu"),
        description: n_("A start menu: categories on one side, their programs and search on the other."),
        preview: preview::START,
        sources: BUILTIN,
    },
    // ── GNOME ──
    MenuDef {
        id: "gnome-overview",
        desk: Desk::Gnome,
        native: "",
        title: n_("Activities overview"),
        description: n_("GNOME's own way: no menu on the panel — “Activities” or the Super key show all windows and programs on the whole screen."),
        preview: preview::FULLSCREEN,
        sources: BUILTIN,
    },
    MenuDef {
        id: "gnome-apps-menu",
        desk: Desk::Gnome,
        native: "apps-menu@gnome-shell-extensions.gcampax.github.com",
        title: n_("Applications menu"),
        description: n_("An “Applications” menu with categories on the top bar, as in GNOME Classic."),
        preview: preview::CASCADE,
        sources: Sources {
            arch: Source::Repo("gnome-shell-extensions"),
            debian: Source::Repo("gnome-shell-extensions"),
            fedora: Source::Repo("gnome-shell-extension-apps-menu"),
            suse: Source::Missing,
        },
    },
    MenuDef {
        id: "gnome-arcmenu",
        desk: Desk::Gnome,
        native: "arcmenu@arcmenu.com",
        title: n_("ArcMenu"),
        description: n_("A start menu button on the panel with search, favourites and categories; its layout can be changed in its settings."),
        preview: preview::START,
        sources: Sources::all(Source::Ego),
    },
];

/// The menus of desktop `desk`, in display order.
pub fn menus_of(desk: Desk) -> Vec<&'static MenuDef> {
    MENUS.iter().filter(|m| m.desk == desk).collect()
}

/// The menu with our identifier `id`.
pub fn find(id: &str) -> Option<&'static MenuDef> {
    MENUS.iter().find(|m| m.id == id)
}

fn find_native(desk: Desk, native: &str) -> Option<&'static MenuDef> {
    MENUS.iter().find(|m| m.desk == desk && m.native == native)
}

/// Every repository package of the menus in family `family` — the package
/// helper's install allow-list (`privilege::validate::InstallSource::AppMenu`).
/// AUR packages are included: on CachyOS some of them are in a repository.
pub fn all_packages(family: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for m in MENUS {
        if let Source::Repo(p) | Source::Aur(p) = m.sources.of(family) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

// ═══════════════════════════════════════════════════════════════════════════
// What is installed
// ═══════════════════════════════════════════════════════════════════════════

fn data_roots(ctx: &LookCtx) -> Vec<String> {
    let mut out = vec![ctx.data_home.trim_end_matches('/').to_string()];
    for d in &ctx.data_dirs {
        let d = d.trim_end_matches('/').to_string();
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// Budgie plugin directories (the system ones and the person's own).
fn budgie_plugin_roots(ctx: &LookCtx) -> Vec<String> {
    vec![
        "/usr/lib/budgie-desktop/plugins".to_string(),
        "/usr/lib64/budgie-desktop/plugins".to_string(),
        "/usr/lib/x86_64-linux-gnu/budgie-desktop/plugins".to_string(),
        format!(
            "{}/budgie-desktop/plugins",
            ctx.data_home.trim_end_matches('/')
        ),
    ]
}

/// The `Name=` of a Budgie (libpeas) `.plugin` file.
fn plugin_name(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("Name="))
        .map(str::trim)
}

/// Whether menu `m` is on the system.
pub fn is_installed(io: &dyn LookIo, ctx: &LookCtx, m: &MenuDef) -> bool {
    // The desktop's own menus come with it (the section is shown only when
    // its panel program is there).
    if m.sources.arch == Source::Builtin {
        return true;
    }
    let exists = |p: &str| io.read(p).is_some();
    match m.desk {
        Desk::Plasma => {
            ctx.plugin_dirs
                .iter()
                .any(|d| exists(&format!("{d}/plasma/applets/{}.so", m.native)))
                || data_roots(ctx)
                    .iter()
                    .any(|d| exists(&format!("{d}/plasma/plasmoids/{}/metadata.json", m.native)))
        }
        Desk::Mate => {
            let mut dirs = vec![crate::mate_panel::SYSTEM_APPLETS_DIR.to_string()];
            dirs.extend(
                ctx.data_dirs
                    .iter()
                    .map(|d| format!("{}/mate-panel/applets", d.trim_end_matches('/'))),
            );
            dirs.dedup();
            crate::mate_panel::installed_applets(io, &dirs).contains(m.native)
        }
        Desk::Xfce => data_roots(ctx)
            .iter()
            .any(|d| exists(&format!("{d}/xfce4/panel/plugins/{}.desktop", m.native))),
        Desk::Cinnamon => data_roots(ctx)
            .iter()
            .any(|d| exists(&format!("{d}/cinnamon/applets/{}/metadata.json", m.native))),
        Desk::Budgie => budgie_plugin_roots(ctx).iter().any(|root| {
            io.list_dir(root).iter().any(|dir| {
                io.list_dir(&format!("{root}/{dir}"))
                    .iter()
                    .filter(|f| f.ends_with(".plugin"))
                    .any(|f| {
                        io.read(&format!("{root}/{dir}/{f}"))
                            .as_deref()
                            .and_then(plugin_name)
                            == Some(m.native)
                    })
            })
        }),
        Desk::Lxqt => data_roots(ctx)
            .iter()
            .any(|d| exists(&format!("{d}/lxqt/lxqt-panel/{}.desktop", m.native))),
        Desk::Gnome => data_roots(ctx).iter().any(|d| {
            exists(&format!(
                "{d}/gnome-shell/extensions/{}/metadata.json",
                m.native
            ))
        }),
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// Plasma: appletsrc and the shell script
// ═══════════════════════════════════════════════════════════════════════════

/// A KConfig group header `[A][B][C]` → its parts.
fn kconfig_group(line: &str) -> Option<Vec<String>> {
    let line = line.trim();
    if !line.starts_with('[') || !line.ends_with(']') {
        return None;
    }
    Some(
        line[1..line.len() - 1]
            .split("][")
            .map(str::to_string)
            .collect(),
    )
}

/// Menu widgets on Plasma panels, from the appletsrc text: (containment id,
/// applet id, widget id), in file order. Only widgets of panels
/// (`plugin=org.kde.panel`), not of the desktop.
pub fn plasma_menus(text: &str) -> Vec<(String, String, String)> {
    let mut panels: Vec<String> = Vec::new();
    let mut applets: Vec<(String, String, String)> = Vec::new();
    let mut group: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some(g) = kconfig_group(line) {
            group = g;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "plugin" {
            continue;
        }
        let value = value.trim();
        match group.as_slice() {
            [c, id] if c == "Containments" && value == "org.kde.panel" => panels.push(id.clone()),
            [c, cid, a, aid] if c == "Containments" && a == "Applets" => {
                if find_native(Desk::Plasma, value).is_some() {
                    applets.push((cid.clone(), aid.clone(), value.to_string()));
                }
            }
            _ => {}
        }
    }
    applets.retain(|(cid, _, _)| panels.contains(cid));
    applets
}

/// The appletsrc text with every panel menu widget switched to `target` (the
/// same group: place, settings and shortcut stay). `None` — no menu widget.
pub fn plasma_offline_edit(text: &str, target: &str) -> Option<String> {
    plasma_offline_edit_for(text, target, &BTreeMap::new())
}

/// [`plasma_offline_edit`] with a widget per panel: a panel (containment id)
/// listed in `per_panel` gets its own widget, the others `target` (empty —
/// left as they are).
fn plasma_offline_edit_for(
    text: &str,
    target: &str,
    per_panel: &BTreeMap<String, String>,
) -> Option<String> {
    let menus = plasma_menus(text);
    if menus.is_empty() {
        return None;
    }
    let mut group: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some(g) = kconfig_group(line) {
            group = g;
            out.push(line.to_string());
            continue;
        }
        let want = match group.as_slice() {
            [c, cid, a, aid]
                if c == "Containments"
                    && a == "Applets"
                    && menus.iter().any(|(mc, ma, _)| mc == cid && ma == aid) =>
            {
                Some(per_panel.get(cid).map(String::as_str).unwrap_or(target))
                    .filter(|w| !w.is_empty())
            }
            _ => None,
        };
        match (line.split_once('='), want) {
            (Some((key, _)), Some(w)) if key.trim() == "plugin" => out.push(format!("plugin={w}")),
            _ => out.push(line.to_string()),
        }
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    Some(joined)
}

/// The shell script that does what "Show Alternatives…" does for every menu
/// widget on the panels: the new widget at the old one's place
/// (`index` — the place in the panel's `AppletOrder`), the global shortcut
/// moved, the `General` settings copied, the old widget removed. If a widget
/// cannot be created, the old one stays with its shortcut. With `add` and no
/// menu on any panel, the menu is put at the start of the first panel. Prints
/// the number of changed widgets.
pub fn plasma_script(target: &str, add: bool) -> String {
    plasma_script_for(target, &BTreeMap::new(), add)
}

/// [`plasma_script`] with a widget per panel: a panel whose id is in
/// `per_panel` gets its own widget, the others `target` (empty — left as they are).
fn plasma_script_for(target: &str, per_panel: &BTreeMap<String, String>, add: bool) -> String {
    let from: Vec<String> = menus_of(Desk::Plasma)
        .iter()
        .map(|m| format!("\"{}\"", m.native))
        .collect();
    let map: Vec<String> = per_panel
        .iter()
        .map(|(id, w)| format!("\"{id}\": \"{w}\""))
        .collect();
    format!(
        "var from = [{from}];\n\
         var to = \"{target}\";\n\
         var map = {{{map}}};\n\
         var done = 0;\n\
         var ps = panels();\n\
         for (var i = 0; i < ps.length; i++) {{\n\
         \x20 var p = ps[i];\n\
         \x20 var want = map.hasOwnProperty(String(p.id)) ? map[String(p.id)] : to;\n\
         \x20 if (!want) continue;\n\
         \x20 var ws = p.widgets();\n\
         \x20 for (var j = 0; j < ws.length; j++) {{\n\
         \x20   var w = ws[j];\n\
         \x20   if (from.indexOf(w.type) < 0) continue;\n\
         \x20   if (w.type == want) {{ done++; continue; }}\n\
         \x20   var index = w.index;\n\
         \x20   var shortcut = w.globalShortcut;\n\
         \x20   w.currentConfigGroup = [\"General\"];\n\
         \x20   var keys = w.configKeys;\n\
         \x20   var values = [];\n\
         \x20   for (var k = 0; k < keys.length; k++) values.push(w.readConfig(keys[k]));\n\
         \x20   w.globalShortcut = \"\";\n\
         \x20   var n = p.addWidget(want);\n\
         \x20   if (!n || n.type != want) {{ w.globalShortcut = shortcut; continue; }}\n\
         \x20   n.currentConfigGroup = [\"General\"];\n\
         \x20   for (var k = 0; k < keys.length; k++) n.writeConfig(keys[k], values[k]);\n\
         \x20   n.reloadConfig();\n\
         \x20   if (shortcut) n.globalShortcut = shortcut;\n\
         \x20   w.remove();\n\
         \x20   if (index >= 0) n.index = index;\n\
         \x20   done++;\n\
         \x20 }}\n\
         }}\n\
         if (done == 0 && {add} && to && ps.length > 0) {{\n\
         \x20 var n = ps[0].addWidget(to);\n\
         \x20 if (n && n.type == to) {{ n.index = 0; done++; }}\n\
         }}\n\
         print(done);\n",
        from = from.join(", "),
        map = map.join(", "),
    )
}

/// The menu widget of every Plasma panel now: containment id → widget id
/// (the first menu of a panel).
fn plasma_panel_menus(io: &dyn LookIo, ctx: &LookCtx) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (cid, _, w) in io
        .read(&ctx.cfg(PLASMA_APPLETSRC))
        .map(|t| plasma_menus(&t))
        .unwrap_or_default()
    {
        out.entry(cid).or_insert(w);
    }
    out
}

/// The plan that gives every panel of `per_panel` its own menu widget back.
fn plasma_panels_plan(
    io: &dyn LookIo,
    ctx: &LookCtx,
    per_panel: &BTreeMap<String, String>,
) -> Result<Vec<LookStep>, String> {
    if is_live(io, ctx) {
        let mut marker = vec![PLASMA_SCRIPT_MARKER.to_string(), String::new()];
        marker.extend(per_panel.iter().map(|(id, w)| format!("{id}={w}")));
        return Ok(vec![LookStep::Notify(vec![marker])]);
    }
    let path = ctx.cfg(PLASMA_APPLETSRC);
    let text = io.read(&path).ok_or_else(|| unreadable_text(ctx))?;
    let content = plasma_offline_edit_for(&text, "", per_panel).ok_or_else(|| no_menu_text(ctx))?;
    Ok(vec![LookStep::WriteFile { path, content }])
}

/// The ways to hand a script to the running shell, in order of preference.
fn plasma_script_argvs(js: &str) -> Vec<Vec<String>> {
    let (dest, path, method) = crate::utils::PLASMA_EVALUATE_SCRIPT;
    vec![
        argv(&["qdbus6", dest, path, method, js]),
        argv(&["qdbus", dest, path, method, js]),
        crate::waywallen_kde_plugin::evaluate_script_argv(js),
    ]
}

// ═══════════════════════════════════════════════════════════════════════════
// Xfce, Cinnamon, Budgie, LXQt, GNOME — reading the panel
// ═══════════════════════════════════════════════════════════════════════════

/// Xfce plugins from `xfconf-query -c xfce4-panel -p /plugins -l -v`:
/// (plugin number, plugin name).
pub fn xfce_plugins(listing: &str) -> Vec<(u32, String)> {
    listing
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let prop = parts.next()?;
            let value = parts.next()?;
            let n = prop.strip_prefix("/plugins/plugin-")?.parse::<u32>().ok()?;
            Some((n, value.to_string()))
        })
        .collect()
}

/// The integers of an xfconf array as `xfconf-query -p <array>` prints it
/// ("Value is an array with N items:" and one value per line).
pub fn xfconf_int_array(out: &str) -> Vec<u32> {
    out.lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .collect()
}

/// A Cinnamon `enabled-applets` entry: (panel, zone, order, uuid, instance).
fn cinnamon_entry(entry: &str) -> Option<(String, String, String, String, Option<i64>)> {
    let parts: Vec<&str> = entry.split(':').collect();
    if parts.len() < 4 {
        return None;
    }
    Some((
        parts[0].to_string(),
        parts[1].to_string(),
        parts[2].to_string(),
        parts[3].to_string(),
        parts.get(4).and_then(|p| p.parse().ok()),
    ))
}

/// Cinnamon: `enabled-applets` with every menu applet switched to `target`
/// (same panel, zone and order, a fresh instance number), or — with `add` and
/// no menu at all — `target` added at the start of the left zone of the first
/// panel. Returns the new list and the new `next-applet-id`; `None` — nothing to do.
pub fn cinnamon_swap(
    entries: &[String],
    next_id: i64,
    target: &str,
    add: bool,
) -> Option<(Vec<String>, i64)> {
    let is_menu = |uuid: &str| find_native(Desk::Cinnamon, uuid).is_some();
    let mut next = entries
        .iter()
        .filter_map(|e| cinnamon_entry(e)?.4)
        .max()
        .map_or(0, |m| m + 1)
        .max(next_id)
        .max(0);
    let menus = entries
        .iter()
        .filter(|e| cinnamon_entry(e).is_some_and(|c| is_menu(&c.3)))
        .count();
    if menus == 0 {
        if !add {
            return None;
        }
        let mut out: Vec<String> = entries
            .iter()
            .map(|e| match cinnamon_entry(e) {
                Some((p, z, o, u, id)) if p == "panel1" && z == "left" => {
                    let o = o
                        .parse::<i64>()
                        .map(|n| {
                            if n >= 0 {
                                (n + 1).to_string()
                            } else {
                                o.clone()
                            }
                        })
                        .unwrap_or(o);
                    match id {
                        Some(id) => format!("{p}:{z}:{o}:{u}:{id}"),
                        None => format!("{p}:{z}:{o}:{u}"),
                    }
                }
                _ => e.clone(),
            })
            .collect();
        out.insert(0, format!("panel1:left:0:{target}:{next}"));
        return Some((out, next + 1));
    }
    let out = entries
        .iter()
        .map(|e| match cinnamon_entry(e) {
            Some((p, z, o, u, _)) if is_menu(&u) && u != target => {
                let line = format!("{p}:{z}:{o}:{target}:{next}");
                next += 1;
                line
            }
            _ => e.clone(),
        })
        .collect::<Vec<_>>();
    if out == entries {
        return None;
    }
    Some((out, next))
}

/// Budgie applets on the panels from `dconf dump /com/solus-project/budgie-panel/`:
/// (applet uuid, plugin name) — only applets a panel lists.
pub fn budgie_applets(dump: &str) -> Vec<(String, String)> {
    let groups = crate::mate_panel::parse_keyfile(dump);
    let mut on_panels: Vec<String> = Vec::new();
    for g in &groups {
        if g.name.starts_with("panels/") && !g.name["panels/".len()..].contains('/') {
            if let Some(list) = g.get("applets") {
                on_panels.extend(gvariant_strings(list));
            }
        }
    }
    on_panels
        .into_iter()
        .filter_map(|id| {
            let g = groups.iter().find(|g| g.name == format!("applets/{id}"))?;
            let name = g.get("name")?.trim().trim_matches('\'').to_string();
            Some((id, name))
        })
        .collect()
}

/// LXQt: the plugin groups of `panel.conf` that the panels list
/// (`plugins=` of `[panelN]`), with their `type`.
pub fn lxqt_plugins(text: &str) -> Vec<(String, String)> {
    let groups = crate::mate_panel::parse_keyfile(text);
    let mut listed: Vec<String> = Vec::new();
    for g in &groups {
        if g.name.starts_with("panel") {
            if let Some(list) = g.get("plugins") {
                listed.extend(
                    list.split(',')
                        .map(|p| p.trim().trim_matches('"').to_string())
                        .filter(|p| !p.is_empty()),
                );
            }
        }
    }
    listed
        .into_iter()
        .filter_map(|name| {
            let g = groups.iter().find(|g| g.name == name)?;
            Some((name, g.get("type").unwrap_or("").to_string()))
        })
        .collect()
}

/// The `panel.conf` text with `type=` of groups `names` set to `target`.
pub fn lxqt_edit(text: &str, names: &[String], target: &str) -> String {
    let mut group = String::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(name) = t.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name.trim().to_string();
            out.push(line.to_string());
            continue;
        }
        match t.split_once('=') {
            Some((k, _)) if k.trim() == "type" && names.contains(&group) => {
                out.push(format!("type={target}"))
            }
            _ => out.push(line.to_string()),
        }
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn lxqt_conf(ctx: &LookCtx) -> String {
    ctx.cfg("lxqt/panel.conf")
}

/// GNOME's global "Extensions" switch is off (`disable-user-extensions`): the
/// shell runs no extension except those of the session mode — whether it was
/// installed by the person or by the system.
fn gnome_extensions_off(io: &dyn LookIo) -> bool {
    gsettings_get(io, "org.gnome.shell", "disable-user-extensions").as_deref() == Some("true")
}

fn gnome_list(io: &dyn LookIo, key: &str) -> Vec<String> {
    gsettings_get(io, "org.gnome.shell", key)
        .map(|v| gvariant_strings(&v))
        .unwrap_or_default()
}

/// Menu natives on the panel now, in panel order (several: two panels with a
/// menu each). Empty — no menu, or the panel cannot be read.
pub fn current_natives(io: &dyn LookIo, ctx: &LookCtx) -> Vec<String> {
    let Some(desk) = desk_of(&ctx.de) else {
        return Vec::new();
    };
    let mut out: Vec<String> = match desk {
        Desk::Plasma => io
            .read(&ctx.cfg(PLASMA_APPLETSRC))
            .map(|t| plasma_menus(&t).into_iter().map(|(_, _, w)| w).collect())
            .unwrap_or_default(),
        Desk::Mate => {
            let (ok, dump) = io.run(&argv(&["dconf", "dump", MATE_DIR]));
            if ok {
                crate::mate_panel::menu_objects(&dump)
                    .into_iter()
                    .map(|(_, k)| k)
                    .collect()
            } else {
                Vec::new()
            }
        }
        Desk::Xfce => {
            if !io.have("xfconf-query") {
                return Vec::new();
            }
            let (ok, out) = io.run(&argv(&[
                "xfconf-query",
                "-c",
                "xfce4-panel",
                "-p",
                "/plugins",
                "-l",
                "-v",
            ]));
            if !ok {
                return Vec::new();
            }
            xfce_plugins(&out)
                .into_iter()
                .map(|(_, n)| n)
                .filter(|n| find_native(desk, n).is_some())
                .collect()
        }
        Desk::Cinnamon => gsettings_get(io, "org.cinnamon", "enabled-applets")
            .map(|v| gvariant_strings(&v))
            .unwrap_or_default()
            .iter()
            .filter_map(|e| cinnamon_entry(e).map(|c| c.3))
            .filter(|u| find_native(desk, u).is_some())
            .collect(),
        Desk::Budgie => {
            let (ok, dump) = io.run(&argv(&["dconf", "dump", BUDGIE_DIR]));
            if !ok {
                return Vec::new();
            }
            budgie_applets(&dump)
                .into_iter()
                .map(|(_, n)| n)
                .filter(|n| find_native(desk, n).is_some())
                .collect()
        }
        Desk::Lxqt => io
            .read(&lxqt_conf(ctx))
            .map(|t| {
                lxqt_plugins(&t)
                    .into_iter()
                    .map(|(_, ty)| ty)
                    .filter(|ty| find_native(desk, ty).is_some())
                    .collect()
            })
            .unwrap_or_default(),
        Desk::Gnome => {
            // "Extensions" switched off as a whole: no extension menu runs,
            // whatever `enabled-extensions` lists.
            if gnome_extensions_off(io) {
                return vec![String::new()];
            }
            let enabled = gnome_list(io, "enabled-extensions");
            let disabled = gnome_list(io, "disabled-extensions");
            let on: Vec<String> = menus_of(desk)
                .iter()
                .filter(|m| {
                    !m.native.is_empty()
                        && enabled.iter().any(|e| e == m.native)
                        && !disabled.iter().any(|d| d == m.native)
                })
                .map(|m| m.native.to_string())
                .collect();
            if on.is_empty() {
                vec![String::new()]
            } else {
                on
            }
        }
    };
    out.dedup();
    out
}

/// The menu on the panel now (the first one), as our identifier.
pub fn current_id(io: &dyn LookIo, ctx: &LookCtx) -> Option<&'static str> {
    let desk = desk_of(&ctx.de)?;
    current_natives(io, ctx)
        .iter()
        .find_map(|n| find_native(desk, n))
        .map(|m| m.id)
}

// ═══════════════════════════════════════════════════════════════════════════
// The plan
// ═══════════════════════════════════════════════════════════════════════════

/// Whether the desktop being changed is the one on the screen (then the
/// running panel is told; otherwise the desktop reads it at the next login).
fn is_live(io: &dyn LookIo, ctx: &LookCtx) -> bool {
    io.session_desktop().as_deref().and_then(desk_of) == desk_of(&ctx.de)
        && desk_of(&ctx.de).is_some()
}

/// Why there is nothing to replace: the panel has no menu, and on this
/// desktop Rexon does not add one.
fn no_menu_text(ctx: &LookCtx) -> String {
    trf(
        "There is no application menu on the %1 panel, and Rexon only replaces an existing menu here. Add any menu to the panel once, then choose the one you like.",
        &[&crate::animations::de_label(&ctx.de)],
    )
}

fn unreadable_text(ctx: &LookCtx) -> String {
    trf(
        "Couldn't read the %1 panel settings, so nothing was changed.",
        &[&crate::animations::de_label(&ctx.de)],
    )
}

/// The replacement plan for menu `m`: the steps (empty — the menu is already
/// on the panel) or the reason it can't be done, as a sentence.
pub fn plan(io: &dyn LookIo, ctx: &LookCtx, m: &MenuDef) -> Result<Vec<LookStep>, String> {
    let live = is_live(io, ctx);
    let current = current_natives(io, ctx);
    if !current.is_empty() && current.iter().all(|n| n == m.native) {
        return Ok(Vec::new());
    }
    match m.desk {
        Desk::Plasma => {
            if live {
                return Ok(vec![plasma_live_marker(m.native)]);
            }
            let path = ctx.cfg(PLASMA_APPLETSRC);
            let text = io.read(&path).ok_or_else(|| unreadable_text(ctx))?;
            let content = plasma_offline_edit(&text, m.native).ok_or_else(|| no_menu_text(ctx))?;
            Ok(vec![LookStep::WriteFile { path, content }])
        }
        Desk::Mate => {
            let (ok, dump) = io.run(&argv(&["dconf", "dump", MATE_DIR]));
            if !ok {
                return Err(unreadable_text(ctx));
            }
            let target = match m.native {
                kind @ ("menu" | "menu-bar") => MenuObject::Builtin(kind),
                iid => MenuObject::Applet(iid),
            };
            let target_kind = m.native.to_string();
            let matches = |g: &crate::mate_panel::Group| {
                let unq = |k: &str| g.get(k).map(|v| v.trim().trim_matches('\'').to_string());
                let kind = match unq("object-type").as_deref() {
                    Some(k @ ("menu" | "menu-bar")) => Some(k.to_string()),
                    Some("applet") => unq("applet-iid")
                        .filter(|i| crate::mate_panel::MENU_APPLET_IIDS.contains(&i.as_str())),
                    _ => None,
                };
                kind.is_some_and(|k| k != target_kind)
            };
            let swap = crate::mate_panel::menu_swap(&dump, &matches, target, current.is_empty())
                .ok_or_else(|| no_menu_text(ctx))?;
            Ok(swap.commands.into_iter().map(LookStep::Cmd).collect())
        }
        Desk::Xfce => {
            if !io.have("xfconf-query") {
                return Err(trf("The program %1 is not installed.", &[&"xfconf-query"]));
            }
            let (ok, out) = io.run(&argv(&[
                "xfconf-query",
                "-c",
                "xfce4-panel",
                "-p",
                "/plugins",
                "-l",
                "-v",
            ]));
            if !ok {
                return Err(unreadable_text(ctx));
            }
            let plugins = xfce_plugins(&out);
            let mut steps = Vec::new();
            let menus: Vec<u32> = plugins
                .iter()
                .filter(|(_, n)| find_native(Desk::Xfce, n).is_some() && n != m.native)
                .map(|(i, _)| *i)
                .collect();
            if menus.is_empty() {
                // No menu: one at the start of the first panel.
                let (ok, panels) = io.run(&argv(&[
                    "xfconf-query",
                    "-c",
                    "xfce4-panel",
                    "-p",
                    "/panels",
                ]));
                let first = ok
                    .then(|| xfconf_int_array(&panels).into_iter().next())
                    .flatten()
                    .ok_or_else(|| no_menu_text(ctx))?;
                let ids_prop = format!("/panels/panel-{first}/plugin-ids");
                let (ok, ids) = io.run(&argv(&[
                    "xfconf-query",
                    "-c",
                    "xfce4-panel",
                    "-p",
                    &ids_prop,
                ]));
                if !ok {
                    return Err(unreadable_text(ctx));
                }
                let ids = xfconf_int_array(&ids);
                let new = plugins
                    .iter()
                    .map(|(i, _)| *i)
                    .chain(ids.iter().copied())
                    .max()
                    .unwrap_or(0)
                    + 1;
                steps.push(LookStep::Cmd(argv(&[
                    "xfconf-query",
                    "-c",
                    "xfce4-panel",
                    "-p",
                    &format!("/plugins/plugin-{new}"),
                    "-n",
                    "-t",
                    "string",
                    "-s",
                    m.native,
                ])));
                let mut set = argv(&[
                    "xfconf-query",
                    "-c",
                    "xfce4-panel",
                    "-p",
                    &ids_prop,
                    "-n",
                    "-a",
                ]);
                for id in std::iter::once(new).chain(ids) {
                    set.extend(argv(&["-t", "int", "-s", &id.to_string()]));
                }
                steps.push(LookStep::Cmd(set));
            }
            for n in menus {
                let prop = format!("/plugins/plugin-{n}");
                // The old plugin's own settings go with it; the number (the
                // place in the panel's `plugin-ids`) stays.
                steps.push(LookStep::Cmd(argv(&[
                    "xfconf-query",
                    "-c",
                    "xfce4-panel",
                    "-p",
                    &prop,
                    "-r",
                    "-R",
                ])));
                steps.push(LookStep::Cmd(argv(&[
                    "xfconf-query",
                    "-c",
                    "xfce4-panel",
                    "-p",
                    &prop,
                    "-n",
                    "-t",
                    "string",
                    "-s",
                    m.native,
                ])));
            }
            if live {
                steps.push(LookStep::Notify(vec![argv(&["xfce4-panel", "-r"])]));
            }
            Ok(steps)
        }
        Desk::Cinnamon => {
            let raw = gsettings_get(io, "org.cinnamon", "enabled-applets")
                .ok_or_else(|| unreadable_text(ctx))?;
            let entries = gvariant_strings(&raw);
            let next = gsettings_get(io, "org.cinnamon", "next-applet-id")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            let (list, next) = cinnamon_swap(&entries, next, m.native, current.is_empty())
                .ok_or_else(|| no_menu_text(ctx))?;
            Ok(vec![
                crate::animations::gsettings_set(
                    "org.cinnamon",
                    "next-applet-id",
                    &next.to_string(),
                ),
                crate::animations::gsettings_set(
                    "org.cinnamon",
                    "enabled-applets",
                    &gvariant_string_array(&list),
                ),
            ])
        }
        Desk::Budgie => {
            let (ok, dump) = io.run(&argv(&["dconf", "dump", BUDGIE_DIR]));
            if !ok {
                return Err(unreadable_text(ctx));
            }
            let menus: Vec<String> = budgie_applets(&dump)
                .into_iter()
                .filter(|(_, n)| find_native(Desk::Budgie, n).is_some() && n != m.native)
                .map(|(id, _)| id)
                .collect();
            if menus.is_empty() {
                return Err(no_menu_text(ctx));
            }
            let mut steps: Vec<LookStep> = menus
                .iter()
                .map(|id| {
                    LookStep::Cmd(argv(&[
                        "dconf",
                        "write",
                        &format!("{BUDGIE_DIR}applets/{id}/name"),
                        &format!("'{}'", m.native),
                    ]))
                })
                .collect();
            if live {
                // budgie-panel builds applets only on start; `--replace` is how
                // Budgie itself restarts the panel. It keeps running, so it is
                // started detached and not waited for.
                steps.push(LookStep::Notify(vec![argv(&[
                    "sh",
                    "-c",
                    "setsid -f budgie-panel --replace >/dev/null 2>&1 </dev/null",
                ])]));
            }
            Ok(steps)
        }
        Desk::Lxqt => {
            let path = lxqt_conf(ctx);
            let text = io.read(&path).ok_or_else(|| unreadable_text(ctx))?;
            let names: Vec<String> = lxqt_plugins(&text)
                .into_iter()
                .filter(|(_, ty)| find_native(Desk::Lxqt, ty).is_some() && ty != m.native)
                .map(|(n, _)| n)
                .collect();
            if names.is_empty() {
                return Err(no_menu_text(ctx));
            }
            let content = lxqt_edit(&text, &names, m.native);
            let module = |method: &str| {
                vec![argv(&[
                    "dbus-send",
                    "--session",
                    "--type=method_call",
                    "--dest=org.lxqt.session",
                    "/LXQtSession",
                    &format!("org.lxqt.session.{method}"),
                    "string:lxqt-panel.desktop",
                ])]
            };
            let mut steps = Vec::new();
            // The panel is stopped first, so that it does not write its
            // settings back over ours on the way out.
            if live {
                steps.push(LookStep::Notify(module("stopModule")));
            }
            steps.push(LookStep::WriteFile { path, content });
            if live {
                steps.push(LookStep::Notify(module("startModule")));
            }
            Ok(steps)
        }
        Desk::Gnome => {
            let enabled = gnome_list(io, "enabled-extensions");
            let disabled = gnome_list(io, "disabled-extensions");
            let others: Vec<&str> = menus_of(Desk::Gnome)
                .iter()
                .map(|d| d.native)
                .filter(|n| !n.is_empty() && *n != m.native)
                .collect();
            let mut new_enabled: Vec<String> = enabled
                .iter()
                .filter(|e| !others.contains(&e.as_str()))
                .cloned()
                .collect();
            let mut steps = Vec::new();
            if !m.native.is_empty() {
                if !new_enabled.iter().any(|e| e == m.native) {
                    new_enabled.push(m.native.to_string());
                }
                if disabled.iter().any(|d| d == m.native) {
                    let rest: Vec<String> = disabled
                        .iter()
                        .filter(|d| *d != m.native)
                        .cloned()
                        .collect();
                    steps.push(crate::animations::gsettings_set(
                        "org.gnome.shell",
                        "disabled-extensions",
                        &gvariant_string_array(&rest),
                    ));
                }
                // An extension menu works only while extensions are on.
                if gnome_extensions_off(io) {
                    steps.push(crate::animations::gsettings_set(
                        "org.gnome.shell",
                        "disable-user-extensions",
                        "false",
                    ));
                }
            }
            if new_enabled != enabled {
                steps.push(crate::animations::gsettings_set(
                    "org.gnome.shell",
                    "enabled-extensions",
                    &gvariant_string_array(&new_enabled),
                ));
            }
            Ok(steps)
        }
    }
}

/// The Plasma live step is the shell script; it is kept as a marker in the plan
/// (the commands depend on which D-Bus tool is present, chosen when run).
fn plasma_live_marker(target: &str) -> LookStep {
    LookStep::Notify(vec![argv(&[PLASMA_SCRIPT_MARKER, target])])
}

/// The first word of the Plasma live marker: the target widget follows, then
/// `panel-id=widget` pairs for panels that get their own.
const PLASMA_SCRIPT_MARKER: &str = "rexon-plasma-menu-script";

/// Run plan `steps`; the Plasma live marker becomes the shell script.
fn run_plan(io: &dyn LookIo, ctx: &LookCtx, steps: &[LookStep], add: bool) -> Result<(), String> {
    let mut rest = Vec::new();
    for step in steps {
        match step {
            LookStep::Notify(v)
                if v.first().and_then(|a| a.first()).map(String::as_str)
                    == Some(PLASMA_SCRIPT_MARKER) =>
            {
                let target = v[0].get(1).cloned().unwrap_or_default();
                let per_panel: BTreeMap<String, String> = v[0]
                    .iter()
                    .skip(2)
                    .filter_map(|p| p.split_once('='))
                    .map(|(id, w)| (id.to_string(), w.to_string()))
                    .collect();
                let js = plasma_script_for(&target, &per_panel, add);
                let mut done = false;
                let mut why = String::new();
                for a in plasma_script_argvs(&js) {
                    if !io.have(&a[0]) {
                        continue;
                    }
                    let (ok, out) = io.run(&a);
                    if ok {
                        done = true;
                        break;
                    }
                    why = out;
                }
                if !done {
                    return Err(if why.is_empty() {
                        tr("Couldn't reach the Plasma shell: neither qdbus nor dbus-send is installed.")
                    } else {
                        trf("The Plasma shell refused the change: %1", &[&why.trim()])
                    });
                }
            }
            other => rest.push(other.clone()),
        }
    }
    run_steps(io, ctx, &rest)
}

// ═══════════════════════════════════════════════════════════════════════════
// State: the original menu and the panel copy
// ═══════════════════════════════════════════════════════════════════════════

/// What Rexon remembers about the first change of a desktop's menu.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// The menu that was on the panel before Rexon first changed it (our
    /// identifier; empty — there was no menu).
    #[serde(default)]
    pub original: String,
    /// The panel copy taken before that change (empty — none).
    #[serde(default)]
    pub snapshot: String,
    /// Every menu that was on the panels then (our identifiers, without
    /// repeats): more than one — the panels had different menus, and restoring
    /// one of them everywhere would not be "as before".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub originals: Vec<String>,
    /// Plasma: the menu widget each panel had (containment id → widget id),
    /// so that every panel gets its own back.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panels: BTreeMap<String, String>,
    /// GNOME: the global "Extensions" switch was off (`disable-user-extensions`);
    /// turning an extension menu on switches it on, restoring switches it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gnome_extensions_off: Option<bool>,
}

/// The state file (one for all desktops).
pub fn state_path(ctx: &LookCtx) -> String {
    format!(
        "{}/rexon/app-menu.json",
        ctx.data_home.trim_end_matches('/')
    )
}

fn de_key(de: &str) -> String {
    crate::backup::panel_de_key(de).to_string()
}

fn load_all(io: &dyn LookIo, ctx: &LookCtx) -> BTreeMap<String, Saved> {
    io.read(&state_path(ctx))
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn store_all(io: &dyn LookIo, ctx: &LookCtx, all: &BTreeMap<String, Saved>) -> bool {
    let text = serde_json::to_string_pretty(all).unwrap_or_default();
    io.write(&state_path(ctx), &text)
}

/// What is remembered for the chosen desktop.
pub fn saved(io: &dyn LookIo, ctx: &LookCtx) -> Option<Saved> {
    load_all(io, ctx).remove(&de_key(&ctx.de))
}

// ═══════════════════════════════════════════════════════════════════════════
// Section snapshot
// ═══════════════════════════════════════════════════════════════════════════

/// One menu card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MenuOption {
    pub id: String,
    pub title: String,
    pub description: String,
    /// [`preview`] kind.
    pub preview: String,
    /// On the panel now.
    pub current: bool,
    pub installed: bool,
    /// Can be applied (installed, or there is somewhere to install it from).
    pub can_apply: bool,
    /// What applying will install, or why it can't be applied (empty — nothing to say).
    pub note: String,
}

/// Snapshot of the "Application menu" section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MenuState {
    /// The desktop has a menu Rexon can change and its panel program is present.
    pub available: bool,
    /// Why the section has nothing to offer (when not `available`).
    pub reason: String,
    /// The desktop name for the person.
    pub desktop: String,
    /// The explanation under the title.
    pub intro: String,
    pub options: Vec<MenuOption>,
    /// The title of the menu on the panel now (empty — none or unknown).
    pub current_title: String,
    /// "Restore previous menu" is possible.
    pub can_revert: bool,
    /// The change waits for the next login (another desktop is chosen).
    pub next_login: bool,
}

/// What applying menu `m` will install in family `family`, or why it can't be
/// done; empty — nothing to say.
fn source_note(m: &MenuDef, family: &str) -> (bool, String) {
    match m.sources.of(family) {
        Source::Builtin => (true, String::new()),
        Source::Repo(p) => (
            true,
            trf(
                "Will be installed from your distribution's repositories: %1.",
                &[&p],
            ),
        ),
        Source::Aur(p) => (
            true,
            trf(
                "Will be built from AUR: %1 — this takes a few minutes.",
                &[&p],
            ),
        ),
        Source::Spices => (true, tr("Will be downloaded from Cinnamon Spices.")),
        Source::Ego => (
            true,
            tr("Will be installed from extensions.gnome.org (GNOME asks you to confirm)."),
        ),
        Source::Missing => (
            false,
            tr("Not available for your distribution: Rexon doesn't know where to install it from."),
        ),
    }
}

/// The section snapshot for the chosen desktop; `family` — the distribution
/// family (`system::PkgFamily::as_str`, empty — Rexon installs no packages here).
pub fn read_state(io: &dyn LookIo, ctx: &LookCtx, family: &str) -> MenuState {
    let desktop = crate::animations::de_label(&ctx.de);
    let mut st = MenuState {
        available: false,
        reason: String::new(),
        desktop: desktop.clone(),
        intro: String::new(),
        options: Vec::new(),
        current_title: String::new(),
        can_revert: false,
        next_login: false,
    };
    let Some(desk) = desk_of(&ctx.de) else {
        st.reason = if ctx.de.is_empty() {
            tr("Rexon couldn't tell which desktop this is, so it doesn't know where its application menu lives.")
        } else {
            trf(
                "%1 has no application menu of its own on a panel: programs are started from its launcher or bar, chosen in the Shells block of its card in Desktops.",
                &[&desktop],
            )
        };
        return st;
    };
    if !io.have(desk.panel_program()) {
        st.reason = trf("%1 is not installed on this computer.", &[&desktop]);
        return st;
    }
    st.available = true;
    st.next_login = !is_live(io, ctx);
    st.intro = if desk == Desk::Gnome {
        tr("GNOME has no menu on its panel: by default programs are opened from the Activities overview. A menu button comes from a GNOME extension — pick one below, and Rexon installs and turns it on.")
    } else {
        tr("Pick the menu you like and press “Apply”: only the menu button changes, the rest of the panel stays as it is.")
    };
    let current = current_id(io, ctx);
    for m in menus_of(desk) {
        let installed = is_installed(io, ctx, m);
        let (can, note) = if installed {
            (true, String::new())
        } else {
            source_note(m, family)
        };
        let is_current = current == Some(m.id);
        if is_current {
            st.current_title = tr(m.title);
        }
        st.options.push(MenuOption {
            id: m.id.to_string(),
            title: tr(m.title),
            description: tr(m.description),
            preview: m.preview.to_string(),
            current: is_current,
            installed,
            can_apply: can,
            note,
        });
    }
    st.can_revert = saved(io, ctx).is_some();
    st
}

/// The confirmation before applying menu `id`: (title, question).
pub fn confirm_texts(io: &dyn LookIo, ctx: &LookCtx, id: &str, family: &str) -> (String, String) {
    let Some(m) = find(id) else {
        return (tr("Change the application menu?"), String::new());
    };
    let mut parts = vec![if m.desk == Desk::Gnome && m.native.is_empty() {
        tr("The menu extensions will be turned off, and programs will open from the Activities overview again.")
    } else {
        trf(
            "The application menu on your panel will be replaced with “%1”. The rest of the panel stays as it is. Rexon saves a copy of the panel first, so “Restore previous menu” brings the old one back.",
            &[&tr(m.title)],
        )
    }];
    if !is_installed(io, ctx, m) {
        let (_, note) = source_note(m, family);
        if !note.is_empty() {
            parts.push(note);
        }
    }
    if !is_live(io, ctx) {
        parts.push(trf(
            "%1 isn't running now: the new menu appears the next time you log in to it.",
            &[&crate::animations::de_label(&ctx.de)],
        ));
    }
    (tr("Change the application menu?"), parts.join("\n\n"))
}

/// The confirmation before "Restore previous menu": (title, question).
pub fn revert_confirm_texts(io: &dyn LookIo, ctx: &LookCtx) -> (String, String) {
    let original = saved(io, ctx).and_then(|s| find(&s.original).map(|m| tr(m.title)));
    let question = match original {
        Some(title) => trf("The panel will get back the menu it had before Rexon first changed it: “%1”.", &[&title]),
        None => tr("The panel will go back to the copy Rexon saved before it first changed the menu. Changes made to the panel since then will be lost."),
    };
    (tr("Restore the previous menu?"), question)
}

// ═══════════════════════════════════════════════════════════════════════════
// Applying and restoring
// ═══════════════════════════════════════════════════════════════════════════

/// What has to be installed before a menu can be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    Repo(String),
    Aur(String),
    /// A Cinnamon Spices applet uuid.
    Spices(String),
    /// A GNOME extension uuid.
    Ego(String),
}

/// What [`apply`] needs installed for menu `m` (`None` — nothing, or nowhere
/// to get it from: then the refusal says so).
pub fn install_need(
    io: &dyn LookIo,
    ctx: &LookCtx,
    m: &MenuDef,
    family: &str,
) -> Result<Option<Install>, String> {
    if is_installed(io, ctx, m) {
        return Ok(None);
    }
    Ok(match m.sources.of(family) {
        Source::Builtin => None,
        Source::Repo(p) => Some(Install::Repo(p.to_string())),
        Source::Aur(p) => Some(Install::Aur(p.to_string())),
        Source::Spices => Some(Install::Spices(m.native.to_string())),
        Source::Ego => Some(Install::Ego(m.native.to_string())),
        Source::Missing => {
            return Err(trf("“%1” is not available for your distribution: Rexon doesn't know where to install it from.", &[&tr(m.title)]))
        }
    })
}

/// The result of applying or restoring, for the section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Applied {
    pub ok: bool,
    pub text: String,
}

fn fail(text: String) -> Applied {
    Applied {
        ok: false,
        text: format!("⚠️ {text}"),
    }
}

/// Apply menu `id`: install it if needed (`install`), copy the panel
/// (`snapshot` → the copy's path), remember the menu that was there, replace.
/// Nothing is changed if the install or the copy failed.
pub fn apply(
    io: &dyn LookIo,
    ctx: &LookCtx,
    id: &str,
    family: &str,
    install: &mut dyn FnMut(&Install) -> Result<(), String>,
    snapshot: &mut dyn FnMut() -> Result<String, String>,
) -> Applied {
    let Some(m) = find(id).filter(|m| desk_of(&ctx.de) == Some(m.desk)) else {
        return fail(tr("This menu doesn't belong to the chosen desktop."));
    };
    let title = tr(m.title);
    // What is on the panel BEFORE anything is installed: installing a GNOME
    // extension may turn it on by itself, and "before" would then be the new menu.
    let before = current_id(io, ctx);
    let before_all: Vec<String> = current_natives(io, ctx)
        .iter()
        .filter_map(|n| find_native(m.desk, n))
        .map(|d| d.id.to_string())
        .fold(Vec::new(), |mut v, id| {
            if !v.contains(&id) {
                v.push(id);
            }
            v
        });
    let before_panels = if m.desk == Desk::Plasma {
        plasma_panel_menus(io, ctx)
    } else {
        BTreeMap::new()
    };
    let before_extensions_off = (m.desk == Desk::Gnome).then(|| gnome_extensions_off(io));
    let mut installed = false;
    match install_need(io, ctx, m, family) {
        Err(why) => return fail(why),
        Ok(Some(need)) => {
            if let Err(why) = install(&need) {
                return fail(trf(
                    "“%1” wasn't applied: couldn't install it: %2",
                    &[&title, &why.trim_end_matches('.')],
                ));
            }
            installed = true;
        }
        Ok(None) => {}
    }
    let add = current_natives(io, ctx).is_empty();
    let steps = match plan(io, ctx, m) {
        Ok(s) => s,
        Err(why) => return fail(why),
    };
    // The install itself put the menu on (a GNOME extension turns on when
    // installed): nothing left to do, but the menu before it is still remembered.
    let changed_by_install = installed && before != Some(m.id);
    if steps.is_empty() && !changed_by_install {
        return Applied {
            ok: true,
            text: trf("✅ “%1” is already on the panel.", &[&title]),
        };
    }
    let copy = match snapshot() {
        Ok(path) => path,
        Err(why) => {
            return fail(trf(
                "Couldn't save a copy of the panel, so nothing was changed: %1",
                &[&why],
            ))
        }
    };
    let mut all = load_all(io, ctx);
    let key = de_key(&ctx.de);
    let first = !all.contains_key(&key);
    if first {
        all.insert(
            key.clone(),
            Saved {
                original: before.unwrap_or("").to_string(),
                snapshot: copy,
                originals: before_all,
                panels: before_panels,
                gnome_extensions_off: before_extensions_off,
            },
        );
        // Without the remembered menu "Restore previous menu" could not bring it
        // back: the panel is not touched then.
        if !store_all(io, ctx, &all) {
            crate::log_warn!("app_menu", "state file {} not written", state_path(ctx));
            return fail(trf(
                "Couldn't remember the current menu (the file %1 wasn't written), so nothing was changed: “Restore previous menu” would have nothing to go back to.",
                &[&state_path(ctx)],
            ));
        }
    }
    if let Err(why) = run_plan(io, ctx, &steps, add) {
        if first {
            all.remove(&key);
            store_all(io, ctx, &all);
        }
        return fail(trf("Couldn't change the application menu: %1", &[&why]));
    }
    crate::log_info!(
        "app_menu",
        "{}: menu {} applied (was {:?})",
        ctx.de,
        m.id,
        before
    );
    let mut text = trf("✅ Application menu: “%1” is now on the panel.", &[&title]);
    if !is_live(io, ctx) {
        text.push(' ');
        text.push_str(&trf(
            "It appears the next time you log in to %1.",
            &[&crate::animations::de_label(&ctx.de)],
        ));
    }
    Applied { ok: true, text }
}

/// "Restore previous menu": the remembered menu back on the panel (the rest of
/// the panel stays); if it can't be — no menu was there, it is not installed
/// any more — the panel copy is returned (`restore` with its path).
pub fn revert(
    io: &dyn LookIo,
    ctx: &LookCtx,
    restore: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Applied {
    let mut all = load_all(io, ctx);
    let key = de_key(&ctx.de);
    let Some(s) = all.get(&key).cloned() else {
        return fail(tr(
            "There is nothing to restore: Rexon hasn't changed the menu of this desktop.",
        ));
    };
    let desk = desk_of(&ctx.de);
    // Plasma: every panel gets its own widget back.
    let per_panel = desk == Some(Desk::Plasma)
        && !s.panels.is_empty()
        && s.panels
            .values()
            .all(|w| find_native(Desk::Plasma, w).is_some_and(|m| is_installed(io, ctx, m)));
    // Panels with different menus elsewhere: one menu everywhere would not be
    // "as before" — the copy is.
    let mixed = s.originals.len() > 1 && !per_panel && desk != Some(Desk::Gnome);
    let back = find(&s.original)
        .filter(|m| desk == Some(m.desk) && is_installed(io, ctx, m))
        .filter(|_| !mixed || s.snapshot.is_empty());
    let result = match back {
        _ if per_panel => plasma_panels_plan(io, ctx, &s.panels)
            .and_then(|steps| run_plan(io, ctx, &steps, false))
            .map(|_| tr("✅ Every panel has its previous menu back.")),
        Some(m) => match plan(io, ctx, m) {
            Ok(steps) => {
                let add = current_natives(io, ctx).is_empty();
                run_plan(io, ctx, &steps, add)
                    .map(|_| trf("✅ The previous menu is back: “%1”.", &[&tr(m.title)]))
            }
            Err(why) => Err(why),
        },
        None if !s.snapshot.is_empty() => restore(&s.snapshot)
            .map(|_| tr("✅ The panel is back as it was before the menu was changed.")),
        None => Err(tr(
            "the previous menu is no longer installed, and there is no saved panel copy",
        )),
    };
    // GNOME: the global "Extensions" switch goes back to what it was.
    let result = result.and_then(|text| match s.gnome_extensions_off {
        Some(off) if gnome_extensions_off(io) != off => run_steps(
            io,
            ctx,
            &[crate::animations::gsettings_set(
                "org.gnome.shell",
                "disable-user-extensions",
                if off { "true" } else { "false" },
            )],
        )
        .map(|_| text),
        _ => Ok(text),
    });
    match result {
        Ok(text) => {
            all.remove(&key);
            store_all(io, ctx, &all);
            Applied { ok: true, text }
        }
        Err(why) => fail(trf("Couldn't restore the previous menu: %1", &[&why])),
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// The live machine
// ═══════════════════════════════════════════════════════════════════════════

/// The distribution family for installing menus; empty — Rexon installs no
/// packages here (SteamOS, an immutable system).
pub fn live_family() -> String {
    let d = crate::system::DistroDetector::detect_live();
    if d.is_steamos() || d.is_immutable() {
        String::new()
    } else {
        d.family_live().as_str().to_string()
    }
}

/// Install `need` on the live machine — everything except AUR builds, which go
/// through the window's shared build queue.
pub fn live_install(need: &Install) -> Result<(), String> {
    match need {
        Install::Repo(p) => crate::appearance_installer::live_install_repo_packages(
            std::slice::from_ref(p),
            crate::privilege::op::PkgSource::AppMenu,
        ),
        Install::Spices(uuid) => crate::cinnamon_spices::live_install_applet(uuid),
        Install::Ego(uuid) => {
            use crate::gnome_ext_section::DepOutcome;
            use crate::gnome_shell_ext::InstallOutcome;
            match crate::gnome_ext_section::live_install_dependency(uuid) {
                Ok(DepOutcome::Done(InstallOutcome::Cancelled)) => {
                    Err(tr("you cancelled it in the GNOME Shell window"))
                }
                Ok(_) => Ok(()),
                Err(e) => Err(e.message()),
            }
        }
        Install::Aur(p) => Err(trf("%1 has to be built from AUR", &[p])),
    }
}

/// The panel copy before a change, on the live machine → its path.
pub fn live_snapshot(de: &str) -> Result<String, String> {
    crate::backup::panel_save_live(de, BACKUP_REASON).map(|s| s.path)
}

/// Return the panel copy at `path` on the live machine.
pub fn live_restore(path: &str) -> Result<(), String> {
    crate::backup::panel_restore_live(path).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// A fake desktop: files, command answers and a log of what was run.
    #[derive(Default)]
    struct Fake {
        files: RefCell<HashMap<String, String>>,
        answers: RefCell<HashMap<String, (bool, String)>>,
        /// A path whose write fails.
        deny_write: Option<String>,
        tools: Vec<&'static str>,
        session: Option<String>,
        ran: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(tools: &[&'static str]) -> Self {
            Fake {
                tools: tools.to_vec(),
                ..Default::default()
            }
        }
        fn file(self, path: &str, text: &str) -> Self {
            self.files
                .borrow_mut()
                .insert(path.to_string(), text.to_string());
            self
        }
        fn answer(self, cmd: &str, ok: bool, out: &str) -> Self {
            self.set_answer(cmd, ok, out);
            self
        }
        /// The desktop changes its answer (an install turned something on).
        fn set_answer(&self, cmd: &str, ok: bool, out: &str) {
            self.answers
                .borrow_mut()
                .insert(cmd.to_string(), (ok, out.to_string()));
        }
        fn live(mut self, de: &str) -> Self {
            self.session = Some(de.to_string());
            self
        }
        fn ran(&self) -> Vec<String> {
            self.ran.borrow().clone()
        }
    }

    impl LookIo for Fake {
        fn run(&self, a: &[String]) -> (bool, String) {
            let line = a.join(" ");
            self.ran.borrow_mut().push(line.clone());
            self.answers
                .borrow()
                .get(&line)
                .cloned()
                .unwrap_or((true, String::new()))
        }
        fn have(&self, tool: &str) -> bool {
            self.tools.contains(&tool)
        }
        fn read(&self, path: &str) -> Option<String> {
            self.files.borrow().get(path).cloned()
        }
        fn write(&self, path: &str, text: &str) -> bool {
            if self.deny_write.as_deref() == Some(path) {
                return false;
            }
            self.files
                .borrow_mut()
                .insert(path.to_string(), text.to_string());
            true
        }
        fn list_dir(&self, path: &str) -> Vec<String> {
            let prefix = format!("{}/", path.trim_end_matches('/'));
            let mut out: Vec<String> = self
                .files
                .borrow()
                .keys()
                .filter_map(|k| {
                    k.strip_prefix(&prefix)
                        .map(|r| r.split('/').next().unwrap_or(r).to_string())
                })
                .collect();
            out.sort();
            out.dedup();
            out
        }
        fn session_desktop(&self) -> Option<String> {
            self.session.clone()
        }
    }

    fn ctx(de: &str) -> LookCtx {
        let mut c = LookCtx::new(de, "/home/u", None);
        c.data_dirs = vec!["/usr/share".into()];
        c.plugin_dirs = vec!["/usr/lib/qt6/plugins".into()];
        c
    }

    fn no_install(_: &Install) -> Result<(), String> {
        panic!("nothing should be installed")
    }

    // ── Plasma ──

    const APPLETSRC: &str = "[ActionPlugins][0]\nRightButton;NoModifier=org.kde.contextmenu\n\n\
[Containments][1]\nplugin=org.kde.plasma.folder\n\n\
[Containments][1][Applets][9]\nplugin=org.kde.plasma.kickoff\n\n\
[Containments][2]\nformfactor=2\nplugin=org.kde.panel\n\n\
[Containments][2][Applets][3]\nimmutability=1\nplugin=org.kde.plasma.kickoff\n\n\
[Containments][2][Applets][3][Configuration][General]\nfavoritesPortedToKAstats=true\n\n\
[Containments][2][Applets][3][Shortcuts]\nglobal=Alt+F1\n\n\
[Containments][2][Applets][4]\nplugin=org.kde.plasma.icontasks\n\n\
[Containments][2][General]\nAppletOrder=3;4\n";

    #[test]
    fn plasma_finds_panel_menus_only() {
        assert_eq!(
            plasma_menus(APPLETSRC),
            vec![(
                "2".to_string(),
                "3".to_string(),
                "org.kde.plasma.kickoff".to_string()
            )]
        );
    }

    #[test]
    fn plasma_offline_edit_keeps_group_place_and_shortcut() {
        let out = plasma_offline_edit(APPLETSRC, "org.kde.plasma.kickerdash").unwrap();
        assert!(out.contains(
            "[Containments][2][Applets][3]\nimmutability=1\nplugin=org.kde.plasma.kickerdash\n"
        ));
        // The desktop widget is not a panel menu; the shortcut and order stay.
        assert!(out.contains("[Containments][1][Applets][9]\nplugin=org.kde.plasma.kickoff"));
        assert!(out.contains("global=Alt+F1") && out.contains("AppletOrder=3;4"));
        assert!(out.ends_with('\n'));
        assert_eq!(
            plasma_offline_edit("[Containments][2]\nplugin=org.kde.panel\n", "x"),
            None
        );
    }

    #[test]
    fn plasma_offline_plan_writes_appletsrc() {
        let c = ctx("kde");
        let io = Fake::new(&["plasmashell"]).file(&c.cfg(PLASMA_APPLETSRC), APPLETSRC);
        assert_eq!(current_id(&io, &c), Some("plasma-kickoff"));
        let steps = plan(&io, &c, find("plasma-kicker").unwrap()).unwrap();
        match &steps[..] {
            [LookStep::WriteFile { path, content }] => {
                assert!(path.ends_with(PLASMA_APPLETSRC));
                assert!(content.contains("plugin=org.kde.plasma.kicker\n"));
            }
            other => panic!("{other:?}"),
        }
        // Already there — nothing to do.
        assert!(plan(&io, &c, find("plasma-kickoff").unwrap())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn plasma_live_runs_the_alternatives_script() {
        let c = ctx("kde");
        let io = Fake::new(&["plasmashell", "qdbus6"])
            .file(&c.cfg(PLASMA_APPLETSRC), APPLETSRC)
            .live("kde");
        let r = apply(
            &io,
            &c,
            "plasma-kicker",
            "arch",
            &mut no_install,
            &mut || Ok("/copy".into()),
        );
        assert!(r.ok, "{}", r.text);
        let ran = io.ran();
        let script = ran
            .iter()
            .find(|l| l.starts_with("qdbus6 org.kde.plasmashell"))
            .expect("the script went to the shell");
        assert!(script.contains("var to = \"org.kde.plasma.kicker\""));
        assert!(
            script.contains("n.index = index") && script.contains("n.globalShortcut = shortcut")
        );
        // The appletsrc itself is not touched while the shell runs.
        assert!(io
            .read(&c.cfg(PLASMA_APPLETSRC))
            .unwrap()
            .contains("plugin=org.kde.plasma.kickoff"));
    }

    #[test]
    fn plasma_script_moves_shortcut_and_place_and_can_add() {
        let js = plasma_script("org.kde.plasma.kickerdash", true);
        assert!(js.contains(
            "\"org.kde.plasma.kickoff\", \"org.kde.plasma.kicker\", \"org.kde.plasma.kickerdash\""
        ));
        // The old widget keeps its shortcut if the new one could not be created.
        assert!(js.contains("if (!n || n.type != want) { w.globalShortcut = shortcut; continue; }"));
        assert!(js.contains("if (done == 0 && true && to && ps.length > 0)"));
        assert!(plasma_script("x", false).contains("done == 0 && false"));
    }

    #[test]
    fn plasma_dashboard_is_installed_from_the_repository() {
        let c = ctx("kde");
        let io = Fake::new(&["plasmashell"]).file(&c.cfg(PLASMA_APPLETSRC), APPLETSRC);
        let m = find("plasma-kickerdash").unwrap();
        assert!(!is_installed(&io, &c, m));
        assert_eq!(
            install_need(&io, &c, m, "arch").unwrap(),
            Some(Install::Repo("kdeplasma-addons".into()))
        );
        let mut asked = Vec::new();
        let r = apply(
            &io,
            &c,
            m.id,
            "arch",
            &mut |n| {
                asked.push(n.clone());
                Ok(())
            },
            &mut || Ok("/copy".into()),
        );
        assert!(r.ok, "{}", r.text);
        assert_eq!(asked, vec![Install::Repo("kdeplasma-addons".into())]);
        let io = io.file(
            "/usr/share/plasma/plasmoids/org.kde.plasma.kickerdash/metadata.json",
            "{}",
        );
        assert!(is_installed(&io, &c, m));
        // A failed install changes nothing.
        let io = Fake::new(&["plasmashell"]).file(&c.cfg(PLASMA_APPLETSRC), APPLETSRC);
        let r = apply(
            &io,
            &c,
            m.id,
            "arch",
            &mut |_| Err("no network".into()),
            &mut || panic!("no copy before install"),
        );
        assert!(!r.ok && r.text.contains("no network"));
        assert!(io
            .read(&c.cfg(PLASMA_APPLETSRC))
            .unwrap()
            .contains("kickoff"));
    }

    // ── MATE ──

    const MATE_DUMP: &str = "[general]\nobject-id-list=['menu-bar', 'clock']\ntoplevel-id-list=['top']\n\n\
[objects/menu-bar]\nobject-type='menu-bar'\ntoplevel-id='top'\nposition=0\nlocked=true\n\n\
[objects/clock]\nobject-type='applet'\napplet-iid='ClockAppletFactory::ClockApplet'\ntoplevel-id='top'\nposition=200\n";

    #[test]
    fn mate_swaps_the_menu_object_in_place() {
        let c = ctx("mate");
        let io = Fake::new(&["mate-panel"]).answer("dconf dump /org/mate/panel/", true, MATE_DUMP);
        assert_eq!(current_id(&io, &c), Some("mate-menu-bar"));
        let steps = plan(&io, &c, find("mate-main-menu").unwrap()).unwrap();
        let cmds: Vec<String> = steps
            .iter()
            .map(|s| match s {
                LookStep::Cmd(a) => a.join(" "),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            cmds,
            vec![
                "dconf write /org/mate/panel/objects/menu-bar-menu/object-type 'menu'",
                "dconf write /org/mate/panel/objects/menu-bar-menu/toplevel-id 'top'",
                "dconf write /org/mate/panel/objects/menu-bar-menu/position 0",
                "dconf write /org/mate/panel/objects/menu-bar-menu/locked true",
                "dconf write /org/mate/panel/general/object-id-list ['menu-bar-menu', 'clock']",
                "dconf reset -f /org/mate/panel/objects/menu-bar/",
            ]
        );
    }

    #[test]
    fn mate_applet_menu_needs_its_applet_and_adds_when_missing() {
        let c = ctx("mate");
        let no_menu = "[general]\nobject-id-list=['clock']\ntoplevel-id-list=['bottom', 'top']\n\n[objects/clock]\nobject-type='applet'\napplet-iid='ClockAppletFactory::ClockApplet'\n";
        let io = Fake::new(&["mate-panel"])
            .answer("dconf dump /org/mate/panel/", true, no_menu)
            .file(
                "/usr/share/mate-panel/applets/org.mate.panel.MintMenuApplet.mate-panel-applet",
                "[Applet Factory]\nId=MintMenuAppletFactory\n\n[MintMenuApplet]\nName=Mint\n",
            );
        let mint = find("mate-mintmenu").unwrap();
        assert!(is_installed(&io, &c, mint));
        assert!(!is_installed(&io, &c, find("mate-menu").unwrap()));
        assert_eq!(current_id(&io, &c), None);
        let steps = plan(&io, &c, mint).unwrap();
        let text: Vec<String> = steps
            .iter()
            .filter_map(|s| {
                if let LookStep::Cmd(a) = s {
                    Some(a.join(" "))
                } else {
                    None
                }
            })
            .collect();
        assert!(text.contains(&"dconf write /org/mate/panel/objects/rexon-app-menu/applet-iid 'MintMenuAppletFactory::MintMenuApplet'".to_string()));
        assert!(text.contains(
            &"dconf write /org/mate/panel/objects/rexon-app-menu/toplevel-id 'bottom'".to_string()
        ));
        assert!(text.contains(
            &"dconf write /org/mate/panel/general/object-id-list ['rexon-app-menu', 'clock']"
                .to_string()
        ));
        // MATE Menu is built from AUR on Arch.
        assert_eq!(
            install_need(&io, &c, find("mate-menu").unwrap(), "arch").unwrap(),
            Some(Install::Aur("mate-menu".into()))
        );
    }

    #[test]
    fn brisk_migration_is_unchanged_by_the_shared_swap() {
        let dump = "[general]\nobject-id-list=['briskmenu']\n\n[objects/briskmenu]\nobject-type='applet'\napplet-iid='BriskMenuFactory::BriskMenu'\ntoplevel-id='top'\nposition=0\n";
        let m = crate::mate_panel::brisk_migration(dump, false).unwrap();
        assert_eq!(m.replaced, vec!["briskmenu".to_string()]);
        assert_eq!(
            m.commands[0].join(" "),
            "dconf write /org/mate/panel/objects/briskmenu-menu/object-type 'menu'"
        );
    }

    // ── Xfce ──

    const XFCE_PLUGINS: &str = "/plugins/plugin-1                   applicationsmenu\n/plugins/plugin-1/show-button-title  false\n/plugins/plugin-2                   tasklist\n";

    #[test]
    fn xfce_replaces_the_plugin_under_the_same_number() {
        let c = ctx("xfce");
        let io = Fake::new(&["xfce4-panel", "xfconf-query"])
            .answer(
                "xfconf-query -c xfce4-panel -p /plugins -l -v",
                true,
                XFCE_PLUGINS,
            )
            .live("xfce");
        assert_eq!(current_id(&io, &c), Some("xfce-applications"));
        let steps = plan(&io, &c, find("xfce-whisker").unwrap()).unwrap();
        assert_eq!(
            steps,
            vec![
                LookStep::Cmd(argv(&[
                    "xfconf-query",
                    "-c",
                    "xfce4-panel",
                    "-p",
                    "/plugins/plugin-1",
                    "-r",
                    "-R"
                ])),
                LookStep::Cmd(argv(&[
                    "xfconf-query",
                    "-c",
                    "xfce4-panel",
                    "-p",
                    "/plugins/plugin-1",
                    "-n",
                    "-t",
                    "string",
                    "-s",
                    "whiskermenu"
                ])),
                LookStep::Notify(vec![argv(&["xfce4-panel", "-r"])]),
            ]
        );
        // Not the running desktop: no panel restart.
        let io = Fake::new(&["xfce4-panel", "xfconf-query"]).answer(
            "xfconf-query -c xfce4-panel -p /plugins -l -v",
            true,
            XFCE_PLUGINS,
        );
        assert!(!plan(&io, &c, find("xfce-whisker").unwrap())
            .unwrap()
            .iter()
            .any(|s| matches!(s, LookStep::Notify(_))));
    }

    #[test]
    fn xfce_adds_a_menu_to_the_first_panel() {
        let c = ctx("xfce");
        let io = Fake::new(&["xfce4-panel", "xfconf-query"])
            .answer(
                "xfconf-query -c xfce4-panel -p /plugins -l -v",
                true,
                "/plugins/plugin-2  tasklist\n/plugins/plugin-5  clock\n",
            )
            .answer(
                "xfconf-query -c xfce4-panel -p /panels",
                true,
                "Value is an array with 1 items:\n\n1\n",
            )
            .answer(
                "xfconf-query -c xfce4-panel -p /panels/panel-1/plugin-ids",
                true,
                "Value is an array with 2 items:\n\n2\n5\n",
            );
        let steps = plan(&io, &c, find("xfce-applications").unwrap()).unwrap();
        assert_eq!(
            steps[0],
            LookStep::Cmd(argv(&[
                "xfconf-query",
                "-c",
                "xfce4-panel",
                "-p",
                "/plugins/plugin-6",
                "-n",
                "-t",
                "string",
                "-s",
                "applicationsmenu"
            ]))
        );
        assert_eq!(
            steps[1],
            LookStep::Cmd(argv(&[
                "xfconf-query",
                "-c",
                "xfce4-panel",
                "-p",
                "/panels/panel-1/plugin-ids",
                "-n",
                "-a",
                "-t",
                "int",
                "-s",
                "6",
                "-t",
                "int",
                "-s",
                "2",
                "-t",
                "int",
                "-s",
                "5",
            ]))
        );
    }

    // ── Cinnamon ──

    #[test]
    fn cinnamon_swaps_uuid_with_a_fresh_instance() {
        let entries: Vec<String> = [
            "panel1:left:0:menu@cinnamon.org:0",
            "panel1:left:1:grouped-window-list@cinnamon.org:2",
            "panel1:right:0:calendar@cinnamon.org:5",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (out, next) = cinnamon_swap(&entries, 3, "Cinnamenu@json", false).unwrap();
        assert_eq!(out[0], "panel1:left:0:Cinnamenu@json:6");
        assert_eq!(&out[1..], &entries[1..]);
        assert_eq!(next, 7);
        assert!(cinnamon_swap(&out, next, "Cinnamenu@json", false).is_none());
        // No menu: added at the start of the left zone.
        let (out, _) = cinnamon_swap(&entries[1..], 0, "menu@cinnamon.org", true).unwrap();
        assert_eq!(out[0], "panel1:left:0:menu@cinnamon.org:6");
        assert_eq!(out[1], "panel1:left:2:grouped-window-list@cinnamon.org:2");
    }

    #[test]
    fn cinnamon_plan_writes_both_keys_and_spices_menu_is_downloaded() {
        let c = ctx("cinnamon-mint");
        let io = Fake::new(&["cinnamon", "gsettings"])
            .answer(
                "gsettings get org.cinnamon enabled-applets",
                true,
                "['panel1:left:0:menu@cinnamon.org:0']",
            )
            .answer("gsettings get org.cinnamon next-applet-id", true, "1");
        let m = find("cinnamon-cinnvii").unwrap();
        assert_eq!(
            install_need(&io, &c, m, "arch").unwrap(),
            Some(Install::Spices("CinnVIIStarkMenu@NikoKrause".into()))
        );
        let steps = plan(&io, &c, m).unwrap();
        assert_eq!(
            steps,
            vec![
                LookStep::Cmd(argv(&[
                    "gsettings",
                    "set",
                    "org.cinnamon",
                    "next-applet-id",
                    "2"
                ])),
                LookStep::Cmd(argv(&[
                    "gsettings",
                    "set",
                    "org.cinnamon",
                    "enabled-applets",
                    "['panel1:left:0:CinnVIIStarkMenu@NikoKrause:1']"
                ])),
            ]
        );
    }

    // ── Budgie, LXQt ──

    #[test]
    fn budgie_renames_the_applet_and_restarts_only_live() {
        let dump = "[panels/{p1}]\napplets=['{a1}', '{a2}']\n\n[applets/{a1}]\nname='Budgie Menu'\nposition=0\n\n[applets/{a2}]\nname='Clock'\n\n[applets/{orphan}]\nname='Budgie Menu'\n";
        assert_eq!(
            budgie_applets(dump),
            vec![
                ("{a1}".to_string(), "Budgie Menu".to_string()),
                ("{a2}".to_string(), "Clock".to_string())
            ]
        );
        let c = ctx("budgie");
        let io = Fake::new(&["budgie-panel"]).answer(
            "dconf dump /com/solus-project/budgie-panel/",
            true,
            dump,
        );
        let steps = plan(&io, &c, find("budgie-appmenu").unwrap()).unwrap();
        assert_eq!(
            steps,
            vec![LookStep::Cmd(argv(&[
                "dconf",
                "write",
                "/com/solus-project/budgie-panel/applets/{a1}/name",
                "'AppMenu'"
            ]))]
        );
        let io = io.live("budgie");
        assert!(matches!(
            plan(&io, &c, find("budgie-appmenu").unwrap())
                .unwrap()
                .last(),
            Some(LookStep::Notify(_))
        ));
    }

    #[test]
    fn lxqt_changes_the_plugin_type_and_stops_the_panel_first() {
        let conf = "[General]\n__userfile__=true\n\n[mainmenu]\nalignment=Left\ntype=mainmenu\n\n[panel1]\nplugins=mainmenu, taskbar\n\n[taskbar]\ntype=taskbar\n";
        let c = ctx("lxqt");
        let io = Fake::new(&["lxqt-panel"])
            .file(&c.cfg("lxqt/panel.conf"), conf)
            .live("lxqt");
        assert_eq!(current_id(&io, &c), Some("lxqt-mainmenu"));
        let steps = plan(&io, &c, find("lxqt-fancymenu").unwrap()).unwrap();
        assert!(
            matches!(&steps[0], LookStep::Notify(v) if v[0].last().unwrap() == "string:lxqt-panel.desktop" && v[0][5].ends_with("stopModule"))
        );
        match &steps[1] {
            LookStep::WriteFile { content, .. } => {
                assert!(content.contains("[mainmenu]\nalignment=Left\ntype=fancymenu\n"));
                assert!(content.contains("[taskbar]\ntype=taskbar"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(&steps[2], LookStep::Notify(v) if v[0][5].ends_with("startModule")));
    }

    // ── GNOME ──

    #[test]
    fn gnome_menu_is_an_extension_and_overview_turns_them_off() {
        let c = ctx("gnome");
        let io = Fake::new(&["gnome-shell", "gsettings"])
            .answer(
                "gsettings get org.gnome.shell enabled-extensions",
                true,
                "['apps-menu@gnome-shell-extensions.gcampax.github.com', 'x@y']",
            )
            .answer(
                "gsettings get org.gnome.shell disabled-extensions",
                true,
                "@as []",
            )
            .answer(
                "gsettings get org.gnome.shell disable-user-extensions",
                true,
                "true",
            );
        // Extensions are switched off as a whole: the listed menu does not run.
        assert_eq!(current_id(&io, &c), Some("gnome-overview"));
        assert!(plan(&io, &c, find("gnome-overview").unwrap())
            .unwrap()
            .is_empty());
        // Applying the listed menu still switches extensions on.
        assert_eq!(
            plan(&io, &c, find("gnome-apps-menu").unwrap()).unwrap(),
            vec![LookStep::Cmd(argv(&[
                "gsettings",
                "set",
                "org.gnome.shell",
                "disable-user-extensions",
                "false"
            ]))]
        );
        let st = read_state(&io, &c, "arch");
        assert!(
            st.options
                .iter()
                .any(|o| o.id == "gnome-apps-menu" && !o.current && o.can_apply),
            "{:?}",
            st.options
        );
        let steps = plan(&io, &c, find("gnome-arcmenu").unwrap()).unwrap();
        assert_eq!(
            steps,
            vec![
                LookStep::Cmd(argv(&[
                    "gsettings",
                    "set",
                    "org.gnome.shell",
                    "disable-user-extensions",
                    "false"
                ])),
                LookStep::Cmd(argv(&[
                    "gsettings",
                    "set",
                    "org.gnome.shell",
                    "enabled-extensions",
                    "['x@y', 'arcmenu@arcmenu.com']"
                ])),
            ]
        );
        io.set_answer(
            "gsettings get org.gnome.shell disable-user-extensions",
            true,
            "false",
        );
        assert_eq!(current_id(&io, &c), Some("gnome-apps-menu"));
        let steps = plan(&io, &c, find("gnome-overview").unwrap()).unwrap();
        assert_eq!(
            steps,
            vec![LookStep::Cmd(argv(&[
                "gsettings",
                "set",
                "org.gnome.shell",
                "enabled-extensions",
                "['x@y']"
            ]))]
        );
        // The stock overview is always "installed"; ArcMenu comes from the site.
        assert!(is_installed(&io, &c, find("gnome-overview").unwrap()));
        assert_eq!(
            install_need(&io, &c, find("gnome-arcmenu").unwrap(), "").unwrap(),
            Some(Install::Ego("arcmenu@arcmenu.com".into()))
        );
    }

    // ── Copy, original menu, restore ──

    #[test]
    fn apply_copies_the_panel_once_remembers_the_original_and_reverts() {
        let c = ctx("cinnamon-mint");
        let io = Fake::new(&["cinnamon", "gsettings"])
            .answer(
                "gsettings get org.cinnamon enabled-applets",
                true,
                "['panel1:left:0:menu@cinnamon.org:0']",
            )
            .answer("gsettings get org.cinnamon next-applet-id", true, "1")
            .file(
                "/usr/share/cinnamon/applets/Cinnamenu@json/metadata.json",
                "{}",
            );
        let mut copies = 0;
        let r = apply(
            &io,
            &c,
            "cinnamon-cinnamenu",
            "arch",
            &mut no_install,
            &mut || {
                copies += 1;
                Ok("/copies/1".into())
            },
        );
        assert!(r.ok, "{}", r.text);
        assert_eq!(copies, 1);
        assert_eq!(
            saved(&io, &c),
            Some(Saved {
                original: "cinnamon-menu".into(),
                snapshot: "/copies/1".into(),
                originals: vec!["cinnamon-menu".into()],
                ..Default::default()
            })
        );
        let st = read_state(&io, &c, "arch");
        assert!(st.available && st.can_revert);
        assert_eq!(st.options.len(), 4);
        // The fake does not change its answers: the panel still "has" the stock menu,
        // so reverting puts back the remembered one with the swap (no copy restore).
        let io = Fake {
            session: None,
            ..io
        }
        .answer(
            "gsettings get org.cinnamon enabled-applets",
            true,
            "['panel1:left:0:Cinnamenu@json:1']",
        );
        let r = revert(&io, &c, &mut |_| {
            panic!("the menu is put back, not the copy")
        });
        assert!(r.ok, "{}", r.text);
        assert!(io
            .ran()
            .iter()
            .any(|l| l.contains("enabled-applets ['panel1:left:0:menu@cinnamon.org:2']")));
        assert_eq!(saved(&io, &c), None);
        assert!(!revert(&io, &c, &mut |_| Ok(())).ok);
    }

    /// The menu to go back to is read before installing: GNOME may turn the
    /// newly installed extension on by itself. The global "Extensions" switch
    /// is remembered and put back.
    #[test]
    fn gnome_remembers_the_menu_and_the_switch_before_installing() {
        let c = ctx("gnome");
        let io = Fake::new(&["gnome-shell", "gsettings"])
            .answer(
                "gsettings get org.gnome.shell enabled-extensions",
                true,
                "@as []",
            )
            .answer(
                "gsettings get org.gnome.shell disabled-extensions",
                true,
                "@as []",
            )
            .answer(
                "gsettings get org.gnome.shell disable-user-extensions",
                true,
                "true",
            )
            .live("gnome");
        let r = apply(
            &io,
            &c,
            "gnome-arcmenu",
            "arch",
            &mut |need| {
                assert_eq!(need, &Install::Ego("arcmenu@arcmenu.com".into()));
                // The site's install turns the extension (and extensions) on.
                io.set_answer(
                    "gsettings get org.gnome.shell enabled-extensions",
                    true,
                    "['arcmenu@arcmenu.com']",
                );
                io.set_answer(
                    "gsettings get org.gnome.shell disable-user-extensions",
                    true,
                    "false",
                );
                io.write(
                    "/home/u/.local/share/gnome-shell/extensions/arcmenu@arcmenu.com/metadata.json",
                    "{}",
                );
                Ok(())
            },
            &mut || Ok("/copy".into()),
        );
        assert!(r.ok, "{}", r.text);
        let s = saved(&io, &c).expect("remembered");
        assert_eq!(s.original, "gnome-overview");
        assert_eq!(s.gnome_extensions_off, Some(true));
        let r = revert(&io, &c, &mut |_| panic!("no copy needed"));
        assert!(r.ok, "{}", r.text);
        let ran = io.ran();
        assert!(
            ran.iter()
                .any(|l| l == "gsettings set org.gnome.shell enabled-extensions @as []"),
            "{ran:?}"
        );
        assert!(
            ran.iter()
                .any(|l| l == "gsettings set org.gnome.shell disable-user-extensions true"),
            "{ran:?}"
        );
    }

    /// The state file can't be written: the panel is not touched.
    #[test]
    fn unwritable_state_stops_before_the_panel_changes() {
        let c = ctx("lxqt");
        let conf = "[mainmenu]\ntype=mainmenu\n\n[panel1]\nplugins=mainmenu\n";
        let io = Fake {
            deny_write: Some(state_path(&c)),
            ..Fake::new(&["lxqt-panel"])
        }
        .file(&c.cfg("lxqt/panel.conf"), conf);
        let r = apply(
            &io,
            &c,
            "lxqt-fancymenu",
            "arch",
            &mut no_install,
            &mut || Ok("/copies/1".into()),
        );
        assert!(!r.ok, "{}", r.text);
        assert!(r.text.contains("app-menu.json"), "{}", r.text);
        assert_eq!(io.read(&c.cfg("lxqt/panel.conf")).unwrap(), conf);
        assert!(io.ran().is_empty(), "{:?}", io.ran());
    }

    /// Two Plasma panels with different menus: each gets its own back.
    #[test]
    fn plasma_restores_the_menu_of_each_panel() {
        const TWO: &str = "[Containments][2]\nplugin=org.kde.panel\n\n\
[Containments][2][Applets][3]\nplugin=org.kde.plasma.kickoff\n\n\
[Containments][5]\nplugin=org.kde.panel\n\n\
[Containments][5][Applets][6]\nplugin=org.kde.plasma.kicker\n";
        let c = ctx("kde");
        let io = Fake::new(&["plasmashell"]).file(&c.cfg(PLASMA_APPLETSRC), TWO);
        let r = apply(
            &io,
            &c,
            "plasma-kicker",
            "arch",
            &mut no_install,
            &mut || Ok("/copy".into()),
        );
        assert!(r.ok, "{}", r.text);
        let s = saved(&io, &c).unwrap();
        assert_eq!(
            s.panels,
            BTreeMap::from([
                ("2".to_string(), "org.kde.plasma.kickoff".to_string()),
                ("5".to_string(), "org.kde.plasma.kicker".to_string()),
            ])
        );
        let now = io.read(&c.cfg(PLASMA_APPLETSRC)).unwrap();
        assert_eq!(now.matches("plugin=org.kde.plasma.kicker\n").count(), 2);
        let r = revert(&io, &c, &mut |_| panic!("no copy needed"));
        assert!(r.ok, "{}", r.text);
        assert_eq!(io.read(&c.cfg(PLASMA_APPLETSRC)).unwrap(), TWO);
        // The running shell gets the same per-panel map.
        let js = plasma_script_for("", &s.panels, false);
        assert!(js.contains(
            "var map = {\"2\": \"org.kde.plasma.kickoff\", \"5\": \"org.kde.plasma.kicker\"};"
        ));
        assert!(js.contains("if (!want) continue;"));
    }

    #[test]
    fn a_failed_copy_changes_nothing_and_unknown_original_restores_the_copy() {
        let c = ctx("lxqt");
        let conf = "[mainmenu]\ntype=mainmenu\n\n[panel1]\nplugins=mainmenu\n";
        let io = Fake::new(&["lxqt-panel"]).file(&c.cfg("lxqt/panel.conf"), conf);
        let r = apply(
            &io,
            &c,
            "lxqt-fancymenu",
            "arch",
            &mut no_install,
            &mut || Err("disk full".into()),
        );
        assert!(!r.ok && r.text.contains("disk full"));
        assert_eq!(io.read(&c.cfg("lxqt/panel.conf")).unwrap(), conf);
        assert_eq!(saved(&io, &c), None);
        // A remembered "no menu" goes back through the copy.
        io.write(
            &state_path(&c),
            "{\"lxqt\": {\"original\": \"\", \"snapshot\": \"/copies/7\"}}",
        );
        let mut restored = Vec::new();
        let r = revert(&io, &c, &mut |p| {
            restored.push(p.to_string());
            Ok(())
        });
        assert!(r.ok, "{}", r.text);
        assert_eq!(restored, vec!["/copies/7".to_string()]);
    }

    #[test]
    fn section_state_is_honest_about_unknown_desktops_and_missing_sources() {
        let st = read_state(&Fake::new(&[]), &ctx("hyprland"), "arch");
        assert!(!st.available && !st.reason.is_empty());
        let st = read_state(&Fake::new(&[]), &ctx("mate"), "arch");
        assert!(!st.available, "no mate-panel — no section");
        let c = ctx("mate");
        let io = Fake::new(&["mate-panel"]).answer("dconf dump /org/mate/panel/", true, MATE_DUMP);
        let st = read_state(&io, &c, "fedora");
        let mint = st.options.iter().find(|o| o.id == "mate-mintmenu").unwrap();
        assert!(!mint.can_apply && !mint.note.is_empty());
        assert!(
            st.options
                .iter()
                .find(|o| o.id == "mate-menu-bar")
                .unwrap()
                .current
        );
        assert!(st.next_login);
    }

    #[test]
    fn the_section_is_visible_where_a_panel_menu_exists() {
        use crate::categories::{category_available, APP_MENU_KEY};
        for de in [
            "kde",
            "mate",
            "xfce",
            "cinnamon-mint",
            "budgie",
            "lxqt",
            "gnome",
            "nonesuch",
        ] {
            assert!(category_available(APP_MENU_KEY, de), "{de}");
        }
        for de in ["hyprland", "niri", "sway", "deepin", "cosmic"] {
            assert!(!category_available(APP_MENU_KEY, de), "{de}");
        }
    }

    #[test]
    fn every_desktop_has_its_own_menu_first_and_packages_are_allowlisted() {
        for desk in [
            Desk::Plasma,
            Desk::Mate,
            Desk::Xfce,
            Desk::Cinnamon,
            Desk::Budgie,
            Desk::Lxqt,
            Desk::Gnome,
        ] {
            let list = menus_of(desk);
            assert!(list.len() >= 2, "{desk:?}");
            assert_eq!(list[0].sources.arch, Source::Builtin, "{desk:?}");
        }
        let ids: std::collections::BTreeSet<_> = MENUS.iter().map(|m| m.id).collect();
        assert_eq!(ids.len(), MENUS.len());
        let arch = all_packages("arch");
        for p in [
            "kdeplasma-addons",
            "xfce4-whiskermenu-plugin",
            "mate-menu",
            "mintmenu",
            "budgie-extras",
            "gnome-shell-extensions",
        ] {
            assert!(arch.contains(&p), "{p}");
        }
        assert!(
            find("plasma-kickerdash").is_some(),
            "Application Dashboard is a required option"
        );
    }
}
