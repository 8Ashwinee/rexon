// Shared by the build scripts of rexon-gui, rexon-qt-filter and
// rexon-splash-overlay (`include!`): where the Qt toolchain and LayerShellQt
// lie, and the run path of a self-contained bundle (AppImage).
//
// WHY one file. The scripts used to hard-code `/usr/bin/qmake6`,
// `/usr/include/qt6` and `/usr/include/LayerShellQt` each on its own. That is
// right for the distribution package and wrong for the AppImage build, where
// Qt, LayerShellQt and libmpv come from a separate prefix (a conda-forge
// environment on a glibc 2.28 base): a build there would quietly mix the
// headers of the host Qt with the libraries of the bundled one. Now:
//
//   * `QMAKE` — the qmake of the Qt to build against (cxx-qt reads it too);
//     without it, the usual system locations;
//   * headers — `qmake -query QT_INSTALL_HEADERS` of that very qmake;
//   * `LAYER_SHELL_QT_PREFIX` — where LayerShellQt is installed (`include/`,
//     `lib/`); without it, the Qt prefix, then `/usr`;
//   * `REXON_BUNDLE_RPATH=1` — the binaries find the bundled libraries next to
//     themselves without `LD_LIBRARY_PATH` (see `bundle_rpath`). Off by default:
//     a distribution package must not carry a run path.
//
// Nothing here changes the package build: with none of the variables set the
// answers are the same paths as before.

#[allow(dead_code)]
mod qt_env {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// System qmake candidates for Qt 6 (the system may also have Qt 5's qmake,
    /// which cxx-qt would otherwise pick).
    const SYSTEM_QMAKE: [&str; 2] = ["/usr/bin/qmake6", "/usr/lib/qt6/bin/qmake"];

    /// The qmake to build against: `QMAKE`, else the first system candidate.
    pub fn qmake() -> Option<PathBuf> {
        println!("cargo:rerun-if-env-changed=QMAKE");
        if let Some(q) = std::env::var_os("QMAKE").filter(|q| !q.is_empty()) {
            return Some(PathBuf::from(q));
        }
        SYSTEM_QMAKE.iter().map(PathBuf::from).find(|p| p.exists())
    }

    /// Point cxx-qt at the same qmake ([`qmake`]) when `QMAKE` is not set.
    pub fn ensure_qmake_env() {
        if std::env::var_os("QMAKE").is_none() {
            if let Some(q) = qmake() {
                std::env::set_var("QMAKE", q);
            }
        }
    }

    /// `qmake -query <var>` of [`qmake`]; `None` — no qmake or an empty answer.
    pub fn query(var: &str) -> Option<String> {
        let out = Command::new(qmake()?).args(["-query", var]).output().ok()?;
        let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !v.is_empty()).then_some(v)
    }

    /// Qt's header root (`/usr/include/qt6` for the system Qt).
    pub fn headers() -> PathBuf {
        query("QT_INSTALL_HEADERS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/usr/include/qt6"))
    }

    /// Directory with Qt's host tools (`qsb`, `moc`…).
    pub fn host_bins() -> Option<PathBuf> {
        query("QT_HOST_BINS").map(PathBuf::from)
    }

    /// Prefixes to look for LayerShellQt in: `LAYER_SHELL_QT_PREFIX`, the Qt
    /// prefix, `/usr`.
    pub fn layer_shell_prefixes() -> Vec<PathBuf> {
        println!("cargo:rerun-if-env-changed=LAYER_SHELL_QT_PREFIX");
        let mut out: Vec<PathBuf> = Vec::new();
        if let Some(p) = std::env::var_os("LAYER_SHELL_QT_PREFIX").filter(|p| !p.is_empty()) {
            out.push(PathBuf::from(p));
        }
        if let Some(p) = query("QT_INSTALL_PREFIX") {
            out.push(PathBuf::from(p));
        }
        out.push(PathBuf::from("/usr"));
        out.dedup();
        out
    }

    /// The prefix where `include/LayerShellQt/window.h` lies.
    pub fn layer_shell_prefix() -> Option<PathBuf> {
        layer_shell_prefixes().into_iter().find(|p| p.join("include/LayerShellQt/window.h").is_file())
    }

    /// For a non-system prefix: its `include/` for the compiler and `lib/` for
    /// the linker. `/usr` is already on both default paths.
    pub fn prefix_paths(prefix: &Path) -> Option<(PathBuf, PathBuf)> {
        (prefix != Path::new("/usr")).then(|| (prefix.join("include"), prefix.join("lib")))
    }

    /// The run path of a self-contained bundle, only with `REXON_BUNDLE_RPATH=1`.
    ///
    /// The AppDir has the package layout (`usr/lib/rexon/<window>`,
    /// `usr/bin/<host>`) with the bundled libraries in `usr/lib`, so one
    /// `RUNPATH` serves both places: `$ORIGIN/..` for a binary in
    /// `usr/lib/rexon`, `$ORIGIN/../lib` for one in `usr/bin`. With it the
    /// AppImage's `AppRun` needs no `LD_LIBRARY_PATH`, and the programs Rexon
    /// starts do not inherit our libraries (`rexon_core::self_locate`).
    pub fn bundle_rpath() {
        println!("cargo:rerun-if-env-changed=REXON_BUNDLE_RPATH");
        if std::env::var("REXON_BUNDLE_RPATH").as_deref() == Ok("1") {
            println!("cargo:rustc-link-arg-bins=-Wl,--enable-new-dtags,-rpath,$ORIGIN/..:$ORIGIN/../lib");
        }
    }

    /// [`bundle_rpath`] for a shared library that lies `depth` directories
    /// below `usr/lib` (our `librexon_qt_filter.so` in
    /// `usr/lib/rexon/qml_modules/waywallen/control` — depth 4).
    pub fn bundle_rpath_cdylib(depth: usize) {
        println!("cargo:rerun-if-env-changed=REXON_BUNDLE_RPATH");
        if std::env::var("REXON_BUNDLE_RPATH").as_deref() == Ok("1") {
            let up = vec![".."; depth].join("/");
            println!("cargo:rustc-cdylib-link-arg=-Wl,--enable-new-dtags,-rpath,$ORIGIN/{up}");
        }
    }
}
