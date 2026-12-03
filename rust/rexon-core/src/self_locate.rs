//! Where this Rexon lies and what it was started from — process-wide facts
//! every lookup of Rexon's own files and every child process depend on.
//!
//! WHY a module of its own. Rexon used to find its data, QML modules, engine,
//! wallpaper host and icon through fixed lists (`/usr/lib/rexon`,
//! `/usr/local/lib/rexon`, `~/.local/lib/rexon`), one list per subsystem. A
//! copy that lies anywhere else — an AppImage (`$APPDIR/usr/lib/rexon`), an
//! unpacked AppDir in `/opt/rexon`, a Steam depot — found none of its own files
//! and quietly took the system package's ones (another build, another Qt).
//! Now there is ONE rule, "from the directory of one's own binary"
//! ([`InstallLayout::candidates_of_exe`]), and every list starts with its answer
//! ([`own_layout`]); the fixed paths stay behind it as a fallback.
//!
//! The second half is the AppImage runtime. An AppImage process gets
//! `APPIMAGE`/`APPDIR`/`ARGV0`/`OWD` and, depending on its `AppRun`, library and
//! plugin paths into the mount (`LD_LIBRARY_PATH`, `QT_PLUGIN_PATH`, …). Rexon
//! starts dozens of system programs (package managers, `kwriteconfig6`,
//! `gsettings`, `plasmashell`, `pkexec`, `xdg-open`, terminals); with our Qt in
//! their library path they crash with `symbol lookup error` or load foreign
//! plugins. [`init_process`] removes everything that points into the mount from
//! the process environment ONCE, at the start of `main`, so that every spawn —
//! `std::process::Command`, `QProcess`, `QDesktopServices`, GLib — inherits a
//! clean environment without each call site having to remember it.
//!
//! ⚠️ The price, a contract for the AppImage build: our own binaries must find
//! their Qt WITHOUT these variables — RPATH `$ORIGIN/../lib` and `qt.conf` next
//! to the binaries. The dynamic loader reads `LD_LIBRARY_PATH` once at process
//! start, so dropping it later does not affect our own `dlopen`; Qt reads
//! `QT_PLUGIN_PATH`/`QML2_IMPORT_PATH` lazily and would NOT see them.

use std::path::Path;
use std::sync::OnceLock;

use crate::installer_exec::InstallLayout;

/// Path of the AppImage file (set by the AppImage runtime).
pub const APPIMAGE_ENV: &str = "APPIMAGE";
/// Mount point of the AppImage (set by the AppImage runtime).
pub const APPDIR_ENV: &str = "APPDIR";
/// Variables the AppImage runtime sets for the process itself; children must
/// not inherit them (a child would take itself for part of our image).
pub const APPIMAGE_RUNTIME_VARS: [&str; 4] = [APPIMAGE_ENV, APPDIR_ENV, "ARGV0", "OWD"];

/// A running AppImage: the image file and where it is mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppImage {
    /// The `.AppImage` file — the stable path for menu entries and autostart.
    pub image: String,
    /// The mount (`/tmp/.mount_…`) — gone when the process exits.
    pub appdir: String,
}

/// An absolute, normalised directory/file path from an environment value, or
/// `None`: relative, the root itself, or with control characters (such a path
/// cannot be written into a `.desktop` file).
fn clean_abs(value: &str) -> Option<String> {
    let v = value.trim_end_matches('/');
    (v.starts_with('/') && !v.chars().any(char::is_control)).then(|| v.to_string())
}

/// Whether `path` is `dir` itself or lies under it.
pub fn is_inside(path: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches('/');
    !dir.is_empty()
        && (path == dir
            || path
                .strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/')))
}

/// Whether the binary `exe` runs from the AppImage described by the runtime
/// variables. Only OUR image counts: the variables are inherited, and a
/// packaged Rexon started from some other AppImage (an AppImage terminal or
/// editor) must not write that foreign image into its menu entry.
pub fn appimage_of(appimage: Option<&str>, appdir: Option<&str>, exe: &str) -> Option<AppImage> {
    let appdir = clean_abs(appdir?)?;
    let image = clean_abs(appimage?)?;
    if !is_inside(exe, &appdir) || is_inside(&image, &appdir) {
        return None;
    }
    Some(AppImage { image, appdir })
}

/// Environment changes for an AppImage mount `appdir`: `(name, None)` —
/// remove, `(name, Some(value))` — set to the cleaned value.
///
/// The rule is by VALUE, not by a list of names: an entry of a colon-separated
/// value that lies inside the mount is dropped (whatever the variable —
/// `LD_LIBRARY_PATH`, `QT_PLUGIN_PATH`, `QML2_IMPORT_PATH`,
/// `QT_QPA_PLATFORM_PLUGIN_PATH`, `XDG_DATA_DIRS`, `PATH`, `GSETTINGS_SCHEMA_DIR`,
/// `GDK_PIXBUF_MODULE_FILE`…), the person's own entries stay; a variable left
/// empty is removed. A name list would miss whatever the next `AppRun` hook
/// invents. Plus the runtime's own [`APPIMAGE_RUNTIME_VARS`].
pub fn env_scrub(vars: &[(String, String)], appdir: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for (name, value) in vars {
        if APPIMAGE_RUNTIME_VARS.contains(&name.as_str()) {
            out.push((name.clone(), None));
            continue;
        }
        if !value.split(':').any(|e| is_inside(e, appdir)) {
            continue;
        }
        let kept: Vec<&str> = value
            .split(':')
            .filter(|e| !e.is_empty() && !is_inside(e, appdir))
            .collect();
        out.push((name.clone(), (!kept.is_empty()).then(|| kept.join(":"))));
    }
    out
}

/// The program path persistent entries (menu, autostart, systemd units, hooks)
/// must name for the binary `exe`: the AppImage file when running from one —
/// the mount path dies with the process — otherwise `exe` itself.
pub fn entry_program(exe: &str, appimage: Option<&AppImage>) -> String {
    match appimage {
        Some(a) if is_inside(exe, &a.appdir) => a.image.clone(),
        _ => exe.to_string(),
    }
}

/// Whether `path` lies in the running AppImage mount — usable while Rexon runs,
/// gone after it exits; nothing persistent may point there.
pub fn is_ephemeral(path: &str, appimage: Option<&AppImage>) -> bool {
    appimage.is_some_and(|a| is_inside(path, &a.appdir))
}

// ============================================================================
// Process state
// ============================================================================

struct Start {
    appimage: Option<AppImage>,
    /// Names of the variables removed or cleaned by [`init_process`].
    scrubbed: Vec<String>,
}

static START: OnceLock<Start> = OnceLock::new();
static OWN: OnceLock<Option<InstallLayout>> = OnceLock::new();

fn current_exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn observe(scrub: bool) -> Start {
    let appimage = appimage_of(
        std::env::var(APPIMAGE_ENV).ok().as_deref(),
        std::env::var(APPDIR_ENV).ok().as_deref(),
        &current_exe(),
    );
    let mut scrubbed = Vec::new();
    // The mount of ANY AppImage is cleaned, ours or inherited: a foreign
    // image's libraries in our children's path break them just the same.
    let appdir = std::env::var(APPDIR_ENV).ok().and_then(|d| clean_abs(&d));
    if let (true, Some(appdir)) = (scrub, appdir) {
        let vars: Vec<(String, String)> = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        for (name, value) in env_scrub(&vars, &appdir) {
            match value {
                Some(v) => std::env::set_var(&name, v),
                None => std::env::remove_var(&name),
            }
            scrubbed.push(name);
        }
    }
    Start { appimage, scrubbed }
}

/// Call as the FIRST line of `main` of every Rexon binary, before Qt and
/// before any thread: remembers the AppImage facts and cleans the process
/// environment ([`env_scrub`]). Idempotent. Without the call [`appimage`] still
/// answers (from the untouched environment), only the children are not
/// protected.
pub fn init_process() {
    START.get_or_init(|| observe(true));
}

/// The running AppImage, if this binary runs from one.
pub fn appimage() -> Option<&'static AppImage> {
    START.get_or_init(|| observe(false)).appimage.as_ref()
}

/// What [`init_process`] removed or cleaned — for the start log line.
pub fn scrubbed_vars() -> &'static [String] {
    START.get().map(|s| s.scrubbed.as_slice()).unwrap_or(&[])
}

/// The layout this very binary belongs to ([`InstallLayout::of_exe`]) or
/// `None`: a launch from the developer tree (the tree has its own candidates —
/// `cli::repo_root`) or a binary outside any Rexon layout.
pub fn own_layout() -> Option<&'static InstallLayout> {
    OWN.get_or_init(|| {
        let exe = current_exe();
        if exe.is_empty() || !crate::cli::repo_root_of(Path::new(&exe)).is_empty() {
            return None;
        }
        InstallLayout::of_exe(&exe, &|p| Path::new(p).exists())
    })
    .as_ref()
}

/// `binary` in the `bin/` directory of the running copy's own layout (the
/// wallpaper host, the splash): after the developer tree, before `PATH` — so an
/// AppImage or `/opt/rexon` runs its own host, not an installed package's one.
pub fn own_bin(binary: &str) -> Option<String> {
    own_layout().map(|l| format!("{}/{binary}", l.bin_dir))
}

/// [`entry_program`] for this very binary; `None` — the path is unknown.
pub fn own_entry_program() -> Option<String> {
    let exe = current_exe();
    (!exe.is_empty()).then(|| entry_program(&exe, appimage()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    const MNT: &str = "/tmp/.mount_RexonAb12";

    #[test]
    fn appimage_is_ours_only_when_the_binary_runs_from_its_mount() {
        let exe = format!("{MNT}/usr/lib/rexon/rexon-main-window");
        let img = "/home/u/Apps/Rexon-x86_64.AppImage";
        assert_eq!(
            appimage_of(Some(img), Some(&format!("{MNT}/")), &exe),
            Some(AppImage {
                image: img.into(),
                appdir: MNT.into()
            })
        );
        // Inherited from a foreign AppImage: the packaged Rexon is not inside it.
        assert_eq!(
            appimage_of(Some(img), Some(MNT), "/usr/lib/rexon/rexon-main-window"),
            None
        );
        // A neighbour mount with a common prefix is not ours.
        assert_eq!(
            appimage_of(Some(img), Some(MNT), &format!("{MNT}x/usr/bin/rexon")),
            None
        );
        // Broken values: relative, the root, a control character, image inside the mount.
        assert_eq!(appimage_of(Some("Rexon.AppImage"), Some(MNT), &exe), None);
        assert_eq!(appimage_of(Some(img), Some("/"), &exe), None);
        assert_eq!(
            appimage_of(Some("/home/u/a\nb.AppImage"), Some(MNT), &exe),
            None
        );
        assert_eq!(
            appimage_of(Some(&format!("{MNT}/x.AppImage")), Some(MNT), &exe),
            None
        );
        assert_eq!(appimage_of(None, Some(MNT), &exe), None);
    }

    #[test]
    fn scrub_drops_mount_entries_and_keeps_the_persons_own() {
        let env = vars(&[
            ("APPIMAGE", "/home/u/R.AppImage"),
            ("APPDIR", MNT),
            ("ARGV0", "./R.AppImage"),
            ("OWD", "/home/u"),
            ("LD_LIBRARY_PATH", &format!("{MNT}/usr/lib")),
            (
                "QT_PLUGIN_PATH",
                &format!("{MNT}/usr/plugins:/opt/my/plugins"),
            ),
            ("QML2_IMPORT_PATH", &format!("{MNT}/usr/qml")),
            (
                "QT_QPA_PLATFORM_PLUGIN_PATH",
                &format!("{MNT}/usr/plugins/platforms"),
            ),
            (
                "XDG_DATA_DIRS",
                &format!("{MNT}/usr/share:/usr/local/share:/usr/share"),
            ),
            ("PATH", &format!("{MNT}/usr/bin:/usr/bin:/bin")),
            (
                "GDK_PIXBUF_MODULE_FILE",
                &format!("{MNT}/usr/lib/loaders.cache"),
            ),
            // Untouched: not paths into the mount.
            ("QT_QPA_PLATFORM", "wayland"),
            ("QT_QPA_PLATFORMTHEME", "qt6ct"),
            ("DISPLAY", ":0"),
            ("HOME", "/home/u"),
            ("OTHER", &format!("{MNT}x/usr/lib")),
        ]);
        let mut got = env_scrub(&env, MNT);
        got.sort();
        let mut want: Vec<(String, Option<String>)> = vec![
            ("APPIMAGE".into(), None),
            ("APPDIR".into(), None),
            ("ARGV0".into(), None),
            ("OWD".into(), None),
            ("LD_LIBRARY_PATH".into(), None),
            ("QT_PLUGIN_PATH".into(), Some("/opt/my/plugins".into())),
            ("QML2_IMPORT_PATH".into(), None),
            ("QT_QPA_PLATFORM_PLUGIN_PATH".into(), None),
            (
                "XDG_DATA_DIRS".into(),
                Some("/usr/local/share:/usr/share".into()),
            ),
            ("PATH".into(), Some("/usr/bin:/bin".into())),
            ("GDK_PIXBUF_MODULE_FILE".into(), None),
        ];
        want.sort();
        assert_eq!(got, want);
    }

    #[test]
    fn scrub_of_a_clean_environment_changes_nothing() {
        let env = vars(&[
            ("PATH", "/usr/bin"),
            ("LD_LIBRARY_PATH", "/opt/cuda/lib64"),
            ("HOME", "/h"),
        ]);
        assert!(env_scrub(&env, MNT).is_empty());
    }

    #[test]
    fn entries_name_the_image_not_the_mount() {
        let a = AppImage {
            image: "/home/u/R.AppImage".into(),
            appdir: MNT.into(),
        };
        let exe = format!("{MNT}/usr/lib/rexon/rexon-main-window");
        assert_eq!(entry_program(&exe, Some(&a)), "/home/u/R.AppImage");
        assert!(is_ephemeral(&exe, Some(&a)));
        // Installed copy, or not an AppImage at all: the binary itself.
        assert_eq!(
            entry_program("/opt/rexon/usr/lib/rexon/rexon-main-window", Some(&a)),
            "/opt/rexon/usr/lib/rexon/rexon-main-window"
        );
        assert_eq!(
            entry_program("/usr/lib/rexon/rexon-main-window", None),
            "/usr/lib/rexon/rexon-main-window"
        );
        assert!(!is_ephemeral("/usr/lib/rexon/rexon-main-window", Some(&a)));
        assert!(!is_ephemeral(&exe, None));
    }

    /// The test binary lives in the developer tree: no own layout, the fixed
    /// lists keep working exactly as before.
    #[test]
    fn dev_tree_has_no_own_layout() {
        assert_eq!(own_layout(), None);
    }
}
