// Build of the filter model cxx-qt bridge + the generic C++ shim for gadget
// meta-reflection. The registration shim (cpp/rexon_register.cpp) is added after
// the name of the generated cxx-qt header is known.
use cxx_qt_build::CxxQtBuilder;

include!("../build-support/qt_env.rs");

fn main() {
    // Build against the Qt6 of `QMAKE` (the AppImage environment), otherwise
    // the system qmake6 — the system also has qmake from Qt5, and cxx-qt may
    // pick it by default.
    qt_env::ensure_qmake_env();
    // In the bundle the library lies in usr/lib/rexon/qml_modules/waywallen/control.
    qt_env::bundle_rpath_cdylib(4);

    CxxQtBuilder::new()
        .qt_module("Qml")
        .qt_module("Quick")
        .file("src/filter_rule_model.rs")
        .include_dir("cpp")
        .cpp_files(["cpp/rexon_gadget_shim.cpp", "cpp/rexon_register.cpp"])
        .build();
}
