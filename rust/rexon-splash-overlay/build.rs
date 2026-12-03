// The splash links libmpv directly (`#[link(name = "mpv")]` in src/mpv.rs).
// The only build-time job: the run path of a self-contained bundle, so that
// the AppImage's copy finds the bundled libmpv without `LD_LIBRARY_PATH`
// (`REXON_BUNDLE_RPATH=1`; off for the distribution package). A libmpv outside
// the default linker path is given with `REXON_MPV_LIB_DIR`.

include!("../build-support/qt_env.rs");

fn main() {
    qt_env::bundle_rpath();
    println!("cargo:rerun-if-env-changed=REXON_MPV_LIB_DIR");
    if let Some(dir) = std::env::var_os("REXON_MPV_LIB_DIR").filter(|d| !d.is_empty()) {
        println!(
            "cargo:rustc-link-search=native={}",
            std::path::Path::new(&dir).display()
        );
    }
}
