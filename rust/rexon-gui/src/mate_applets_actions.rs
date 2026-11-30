// MateAppletsActions — the object of the "Panel applets" section of
// "Appearance" (MATE): the applet cards, "Add to panel", "Install and add",
// "Remove from panel".
//
// There is no logic here: the snapshot, the questions and the changes come
// from the core (`rexon_core::mate_applets`).

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        type MateAppletsActions = super::MateAppletsActionsRust;
    }

    impl cxx_qt::Threading for MateAppletsActions {}

    extern "RustQt" {
        /// Section snapshot (JSON `mate_applets::AppletsState`).
        #[qinvokable]
        fn state(self: &MateAppletsActions) -> QString;

        /// The question before `action` on applet `id` (JSON `{title,
        /// question}`; `{}` — no question is needed, act right away).
        #[qinvokable]
        fn question(self: &MateAppletsActions, id: &QString, action: &QString) -> QString;

        /// Do `action` (`add`, `install`, `remove`) on applet `id` in the
        /// background; the result comes with the `done` signal.
        #[qinvokable]
        #[cxx_name = "actAsync"]
        fn act_async(self: Pin<&mut MateAppletsActions>, id: &QString, action: &QString);

        /// An action has finished: JSON `mate_applets::Applied`.
        #[qsignal]
        fn done(self: Pin<&mut MateAppletsActions>, result: QString);
    }
}

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};

use cxx_qt::Threading;
use rexon_core::animations::SystemIo;
use rexon_core::{app_menu, mate_applets};

#[derive(Default)]
pub struct MateAppletsActionsRust;

/// One panel copy per run of Rexon: every click of the section would
/// otherwise push older copies (those before a layout change) out of the
/// rotation.
static COPY_TAKEN: AtomicBool = AtomicBool::new(false);

fn json<T: serde::Serialize>(v: &T) -> cxx_qt_lib::QString {
    cxx_qt_lib::QString::from(&serde_json::to_string(v).unwrap_or_default())
}

impl qobject::MateAppletsActions {
    fn state(&self) -> cxx_qt_lib::QString {
        json(&mate_applets::read_state(
            &SystemIo,
            &mate_applets::AppletsCtx::for_look(),
            &app_menu::live_family(),
        ))
    }

    fn question(
        &self,
        id: &cxx_qt_lib::QString,
        action: &cxx_qt_lib::QString,
    ) -> cxx_qt_lib::QString {
        let asked = mate_applets::question(
            &SystemIo,
            &mate_applets::AppletsCtx::for_look(),
            &id.to_string(),
            &action.to_string(),
            &app_menu::live_family(),
        );
        match asked {
            Some((title, question)) => {
                json(&serde_json::json!({ "title": title, "question": question }))
            }
            None => json(&serde_json::json!({})),
        }
    }

    fn act_async(mut self: Pin<&mut Self>, id: &cxx_qt_lib::QString, action: &cxx_qt_lib::QString) {
        let id = id.to_string();
        let action = action.to_string();
        let handle = self.as_mut().qt_thread();
        std::thread::spawn(move || {
            let result = mate_applets::act(
                &SystemIo,
                &mate_applets::AppletsCtx::for_look(),
                &id,
                &action,
                &app_menu::live_family(),
                &mut |need| match need {
                    mate_applets::Install::Aur(package) => {
                        crate::appearance_actions::aur_install_wait_short(package)
                    }
                    other => mate_applets::live_install(other),
                },
                &mut || {
                    if COPY_TAKEN.load(Ordering::SeqCst) {
                        return Ok(());
                    }
                    mate_applets::live_snapshot()?;
                    COPY_TAKEN.store(true, Ordering::SeqCst);
                    Ok(())
                },
            );
            let text = serde_json::to_string(&result).unwrap_or_default();
            let _ = handle.queue(move |mut object| {
                object.as_mut().done(cxx_qt_lib::QString::from(&text));
            });
        });
    }
}
