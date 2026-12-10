// AppMenuActions — the object of the "Application menu" section of
// "Appearance": only the menu button of the panel, on every desktop that has
// one.
//
// There is no logic here: the snapshot, the texts, the plan, the panel copy
// and the restore come from the core (`rexon_core::app_menu`). The only thing
// the window adds is the AUR build: it goes through the window's shared build
// queue (`appearance_actions::aur_install_wait_short`).

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        type AppMenuActions = super::AppMenuActionsRust;
    }

    impl cxx_qt::Threading for AppMenuActions {}

    extern "RustQt" {
        /// Section snapshot (JSON `app_menu::MenuState`) for the desktop chosen
        /// in "Current desktop".
        #[qinvokable]
        fn state(self: &AppMenuActions) -> QString;

        /// The confirmation before applying menu `id`, and with an empty `id` —
        /// before restoring the previous menu (JSON `{title, question}`).
        #[qinvokable]
        fn confirm(self: &AppMenuActions, id: &QString) -> QString;

        /// Apply menu `id` in the background: install it if needed (the
        /// password window, an AUR build, Cinnamon Spices, the GNOME dialog),
        /// copy the panel, replace the menu. The result comes with `applied`.
        #[qinvokable]
        #[cxx_name = "applyAsync"]
        fn apply_async(self: Pin<&mut AppMenuActions>, id: &QString);

        /// Restore the previous menu in the background; the result comes with `applied`.
        #[qinvokable]
        #[cxx_name = "revertAsync"]
        fn revert_async(self: Pin<&mut AppMenuActions>);

        /// Applying or restoring has finished: JSON `app_menu::Applied`.
        #[qsignal]
        fn applied(self: Pin<&mut AppMenuActions>, result: QString);
    }
}

use std::pin::Pin;

use cxx_qt::Threading;
use rexon_core::animations::{LookCtx, SystemIo};
use rexon_core::app_menu;

#[derive(Default)]
pub struct AppMenuActionsRust;

fn json<T: serde::Serialize>(v: &T) -> cxx_qt_lib::QString {
    cxx_qt_lib::QString::from(&serde_json::to_string(v).unwrap_or_default())
}

impl qobject::AppMenuActions {
    fn state(&self) -> cxx_qt_lib::QString {
        json(&app_menu::read_state(
            &SystemIo,
            &LookCtx::for_look(),
            &app_menu::live_family(),
        ))
    }

    fn confirm(&self, id: &cxx_qt_lib::QString) -> cxx_qt_lib::QString {
        let id = id.to_string();
        let ctx = LookCtx::for_look();
        let (title, question) = if id.is_empty() {
            app_menu::revert_confirm_texts(&SystemIo, &ctx)
        } else {
            app_menu::confirm_texts(&SystemIo, &ctx, &id, &app_menu::live_family())
        };
        json(&serde_json::json!({ "title": title, "question": question }))
    }

    fn apply_async(mut self: Pin<&mut Self>, id: &cxx_qt_lib::QString) {
        let id = id.to_string();
        let handle = self.as_mut().qt_thread();
        std::thread::spawn(move || {
            let ctx = LookCtx::for_look();
            let de = ctx.de.clone();
            let result = app_menu::apply(
                &SystemIo,
                &ctx,
                &id,
                &app_menu::live_family(),
                &mut |need| match need {
                    app_menu::Install::Aur(package) => {
                        crate::appearance_actions::aur_install_wait_short(package)
                    }
                    other => app_menu::live_install(other),
                },
                &mut || app_menu::live_snapshot(&de),
            );
            let text = serde_json::to_string(&result).unwrap_or_default();
            let _ = handle.queue(move |mut object| {
                object.as_mut().applied(cxx_qt_lib::QString::from(&text));
            });
        });
    }

    fn revert_async(mut self: Pin<&mut Self>) {
        let handle = self.as_mut().qt_thread();
        std::thread::spawn(move || {
            let result = app_menu::revert(&SystemIo, &LookCtx::for_look(), &mut |path| {
                app_menu::live_restore(path)
            });
            let text = serde_json::to_string(&result).unwrap_or_default();
            let _ = handle.queue(move |mut object| {
                object.as_mut().applied(cxx_qt_lib::QString::from(&text));
            });
        });
    }
}
