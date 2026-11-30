// TranslateModelActions — downloaded translation models: the offer line under
// an untranslated description or comment, and the «Translation» section of
// «Settings».
//
// There is no logic here: which language a text is in, whether a model would
// help, whether to ask or download by itself, the memory of failures, the
// download, the labels — all belong to the core (`translator_engine`,
// `translator_models`). The object only keeps the one state the whole window
// shares — the current offer and the running download — and tells every page
// about it.
//
// A separate object rather than methods of `AppearanceActions`: the offer is
// hooked up in QML with one component, and the tab object gets one call per
// translation pass (`untranslated`).
//
// ONE state per process ([`HUB`]): the Appearance page and the Settings page
// each create their own object, and both see the same download. A finished
// download runs the translation passes that were waiting for it, so the text
// on screen turns into the translation without reopening the card.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        type TranslateModelActions = super::TranslateModelActionsRust;
    }

    extern "RustQt" {
        /// The offer for the open card `itemId` (JSON `{pair, place, text, phase,
        /// percent, error}`; `{}` — nothing to offer for this card). `phase`:
        /// `ask` — a «Download» button; `busy` — progress and «Cancel»;
        /// `failed` — the reason and «Try again».
        #[qinvokable]
        fn offer(self: &TranslateModelActions, item_id: &QString) -> QString;

        /// The person pressed «Download» / «Try again» / «Update».
        #[qinvokable]
        fn download(self: &TranslateModelActions, pair: &QString);

        /// The person pressed «Cancel» on a running download.
        #[qinvokable]
        fn cancel(self: &TranslateModelActions);

        /// The «Download models for other languages without asking» setting.
        #[qinvokable]
        #[cxx_name = "autoEnabled"]
        fn auto_enabled(self: &TranslateModelActions) -> bool;

        /// Change the setting. Empty — saved; otherwise the reason.
        #[qinvokable]
        #[cxx_name = "setAuto"]
        fn set_auto(self: &TranslateModelActions, on: bool) -> QString;

        /// The settings rows (JSON `{rows: [ModelRow], busy: pair}`).
        #[qinvokable]
        fn models(self: &TranslateModelActions) -> QString;

        /// Labels in the interface language (JSON, `%1` left in place).
        #[qinvokable]
        fn texts(self: &TranslateModelActions) -> QString;

        /// The person confirmed «Delete» for `pair`. The answer comes with
        /// `modelsChanged`.
        #[qinvokable]
        fn remove(self: &TranslateModelActions, pair: &QString);

        /// The offer or its progress changed — ask `offer` again.
        #[qsignal]
        #[cxx_name = "offerChanged"]
        fn offer_changed(self: Pin<&mut TranslateModelActions>);

        /// The set of models changed (downloaded, deleted) or a removal was
        /// refused; `message` is the line for the person (may be empty).
        #[qsignal]
        #[cxx_name = "modelsChanged"]
        fn models_changed(self: Pin<&mut TranslateModelActions>, message: QString);
    }

    impl cxx_qt::Initialize for TranslateModelActions {}
    impl cxx_qt::Threading for TranslateModelActions {}
}

use core::pin::Pin;
use std::sync::{Mutex, OnceLock};

use cxx_qt::{CxxQtThread, Threading};
use cxx_qt_lib::QString;
use rexon_core::net::CancelToken;
use rexon_core::translator_engine as te;
use rexon_core::translator_models as tm;
use serde_json::json;

#[derive(Default)]
pub struct TranslateModelActionsRust;

type Listener = CxxQtThread<qobject::TranslateModelActions>;
type Retry = Box<dyn FnOnce() + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ask,
    Busy,
    Failed,
}

#[derive(Debug, Clone)]
struct Offer {
    item_id: String,
    /// Under which text the line stands: `description` or `comments`.
    place: String,
    pair: String,
    phase: Phase,
    percent: u64,
    error: String,
}

/// Translation passes waiting for a model are kept at most this many: older
/// ones belong to cards long closed (they would exit quietly anyway).
const MAX_WAITING: usize = 16;

#[derive(Default)]
struct Hub {
    listeners: Vec<Listener>,
    offer: Option<Offer>,
    /// The running download: its pair and cancel token.
    job: Option<(String, CancelToken)>,
    /// Translation passes to run again once their pair is installed.
    waiting: Vec<Waiting>,
}

/// A translation pass waiting for a model: its pair, the card and place the
/// offer stands under, and the pass itself.
struct Waiting {
    pair: String,
    item_id: String,
    place: String,
    retry: Retry,
}

static HUB: OnceLock<Mutex<Hub>> = OnceLock::new();

fn hub() -> &'static Mutex<Hub> {
    HUB.get_or_init(|| Mutex::new(Hub::default()))
}

/// Tell every live object; destroyed ones are dropped from the list.
fn broadcast(hub: &mut Hub, models: Option<String>) {
    hub.listeners.retain(|l| {
        let models = models.clone();
        let sent = l.queue(move |mut object| match models {
            Some(message) => object.as_mut().models_changed(QString::from(&message)),
            None => object.as_mut().offer_changed(),
        });
        !matches!(sent, Err(cxx_qt::ThreadingQueueError::ObjectDestroyed))
    });
}

fn label(key: &str, arg: &str) -> String {
    let text = tm::ui_texts()
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    text.replace("%1", arg)
}

/// A translation pass came back with texts untouched (`texts` — those that
/// stayed the original). If one of them needs only a missing model, offer it
/// (or download it, with the setting on) and keep `retry` to run once the
/// model is in place. Called from the tab's worker threads.
pub fn untranslated(
    item_id: &str,
    place: &str,
    texts: &[&str],
    retry: impl FnOnce() + Send + 'static,
) {
    let locale = rexon_core::translator::interface_locale();
    let Some(pair) = texts
        .iter()
        .filter_map(|t| te::missing_model_language(t, &locale))
        .find_map(|lang| tm::needs_download_live(&lang))
    else {
        return;
    };
    let name = pair.name();
    let consent = tm::consent_live(&name);
    if consent == tm::Consent::Quiet {
        return;
    }
    let Ok(mut h) = hub().lock() else { return };
    if h.waiting.len() >= MAX_WAITING {
        drop(h.waiting.remove(0));
    }
    h.waiting.push(Waiting {
        pair: name.clone(),
        item_id: item_id.to_string(),
        place: place.to_string(),
        retry: Box::new(retry),
    });
    if let Some((running, _)) = &h.job {
        // One download at a time. The same pair: the card just opened follows
        // its progress; another pair comes up when this download ends (`finish`).
        if *running == name {
            if let Some(offer) = h.offer.as_mut() {
                offer.item_id = item_id.to_string();
                offer.place = place.to_string();
            }
            broadcast(&mut h, None);
        }
        return;
    }
    // A shown refusal for this very card stays until the person presses again.
    if h.offer
        .as_ref()
        .is_some_and(|o| o.item_id == item_id && o.pair == name && o.phase == Phase::Failed)
    {
        return;
    }
    h.offer = Some(Offer {
        item_id: item_id.to_string(),
        place: place.to_string(),
        pair: name.clone(),
        phase: Phase::Ask,
        percent: 0,
        error: String::new(),
    });
    if consent == tm::Consent::Auto {
        rexon_core::log_info!(
            "translate",
            "model {name} downloads by itself (setting {} is on)",
            tm::AUTO_DOWNLOAD_KEY
        );
        start(&mut h, &name);
    }
    broadcast(&mut h, None);
}

/// Start downloading `pair` in a worker thread (the lock is held by the caller).
fn start(h: &mut Hub, pair: &str) {
    if h.job.is_some() {
        return;
    }
    let cancel = CancelToken::new();
    h.job = Some((pair.to_string(), cancel.clone()));
    match h.offer.as_mut() {
        Some(o) if o.pair == pair => {
            o.phase = Phase::Busy;
            o.percent = 0;
            o.error.clear();
        }
        // «Update» from Settings: no card to follow it, progress goes to the list.
        _ => {}
    }
    let pair = pair.to_string();
    std::thread::spawn(move || {
        let mut last = u64::MAX;
        let result = tm::download_live(&pair, &cancel, &mut |done, total| {
            let percent = if total > 0 { done * 100 / total } else { 0 };
            if percent == last {
                return;
            }
            last = percent;
            if let Ok(mut h) = hub().lock() {
                if let Some(o) = h.offer.as_mut().filter(|o| o.pair == pair) {
                    o.percent = percent;
                }
                broadcast(&mut h, None);
            }
        });
        finish(&pair, result);
    });
}

fn finish(pair: &str, result: Result<std::path::PathBuf, tm::DownloadError>) {
    let Ok(mut h) = hub().lock() else { return };
    h.job = None;
    let src = tm::find_pair(pair)
        .map(|p| p.src.clone())
        .unwrap_or_default();
    let name = tm::language_name(&src);
    let message = match &result {
        Ok(_) => {
            if h.offer.as_ref().is_some_and(|o| o.pair == pair) {
                h.offer = None;
            }
            // The passes waiting for this model run again — each in its own
            // thread, each checks itself whether its card is still open.
            let (ready, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut h.waiting)
                .into_iter()
                .partition(|w| w.pair == pair);
            h.waiting = rest;
            for w in ready {
                std::thread::spawn(w.retry);
            }
            label("installed", &name)
        }
        Err(tm::DownloadError::Cancelled) => {
            if let Some(o) = h.offer.as_mut().filter(|o| o.pair == pair) {
                o.phase = Phase::Ask;
                o.percent = 0;
            }
            String::new()
        }
        Err(e) => {
            let text = e.human();
            if let Some(o) = h.offer.as_mut().filter(|o| o.pair == pair) {
                o.phase = Phase::Failed;
                o.error = text.clone();
            }
            text
        }
    };
    // One download at a time: the pairs other cards asked for meanwhile come
    // up now — offered, or downloaded at once with the setting on.
    if !matches!(result, Err(tm::DownloadError::Cancelled)) {
        let pairs: Vec<String> = h.waiting.iter().map(|w| w.pair.clone()).collect();
        if let Some((next, auto)) =
            tm::next_waiting(&pairs, pair, &tm::installed_live, &tm::consent_live)
        {
            let at = h.waiting.iter().rposition(|w| w.pair == next);
            if let Some(w) = at.map(|i| &h.waiting[i]) {
                h.offer = Some(Offer {
                    item_id: w.item_id.clone(),
                    place: w.place.clone(),
                    pair: next.clone(),
                    phase: Phase::Ask,
                    percent: 0,
                    error: String::new(),
                });
            }
            rexon_core::log_info!(
                "translate",
                "model {next} was waiting for {pair}; {}",
                if auto { "downloads now" } else { "offered now" }
            );
            if auto {
                start(&mut h, &next);
            }
        }
    }
    broadcast(&mut h, None);
    broadcast(&mut h, Some(message));
}

type NetworkOnline = extern "C" fn();

unsafe extern "C" {
    // cpp/rexon_network_watch.cpp: 1 — Qt reports reachability, 0 — no backend.
    fn rexon_network_watch(on_online: NetworkOnline) -> i32;
}

/// The system reported the network reachable (GUI thread). The core decides
/// whether a download the person asked for waits for it; nothing else starts.
extern "C" fn on_network_online() {
    let Some(pair) = tm::network_back_live() else {
        return;
    };
    let Ok(mut h) = hub().lock() else { return };
    start(&mut h, &pair);
    broadcast(&mut h, None);
    broadcast(&mut h, Some(String::new()));
}

/// Listen for the system's «network is back» once per process (the first
/// object is created in the GUI thread, where Qt delivers the reports).
fn watch_network() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: a plain C function of our shim, called in the GUI thread;
        // the callback is a `'static` function.
        let listening = unsafe { rexon_network_watch(on_network_online) } == 1;
        if !listening {
            rexon_core::log_info!(
                "translate",
                "no network reachability reports from Qt here; an offline download waits for «Try again»"
            );
        }
    });
}

impl cxx_qt::Initialize for qobject::TranslateModelActions {
    fn initialize(self: Pin<&mut Self>) {
        let me = self.qt_thread();
        if let Ok(mut h) = hub().lock() {
            h.listeners.push(me);
        }
        watch_network();
    }
}

impl qobject::TranslateModelActions {
    fn offer(&self, item_id: &QString) -> QString {
        let id = item_id.to_string();
        let Ok(h) = hub().lock() else {
            return QString::from("{}");
        };
        let Some(o) = h
            .offer
            .as_ref()
            .filter(|o| !id.is_empty() && o.item_id == id)
        else {
            return QString::from("{}");
        };
        let text = tm::find_pair(&o.pair)
            .map(tm::offer_text)
            .unwrap_or_default();
        let phase = match o.phase {
            Phase::Ask => "ask",
            Phase::Busy => "busy",
            Phase::Failed => "failed",
        };
        QString::from(
            &json!({
                "pair": o.pair,
                "place": o.place,
                "text": text,
                "phase": phase,
                "percent": o.percent,
                "error": o.error,
            })
            .to_string(),
        )
    }

    fn download(&self, pair: &QString) {
        let pair = pair.to_string();
        if tm::find_pair(&pair).is_none() {
            return;
        }
        rexon_core::log_info!("translate", "the person asked to download model {pair}");
        // An explicit press starts afresh: the «no network» mark is for
        // passes that run by themselves, not for the person.
        if let Ok(mut m) = tm::live_memory().lock() {
            m.forget();
        }
        let Ok(mut h) = hub().lock() else { return };
        start(&mut h, &pair);
        broadcast(&mut h, None);
        broadcast(&mut h, Some(String::new()));
    }

    fn cancel(&self) {
        if let Ok(h) = hub().lock() {
            if let Some((pair, token)) = &h.job {
                rexon_core::log_info!(
                    "translate",
                    "the person cancelled the download of model {pair}"
                );
                token.cancel();
            }
        }
    }

    fn auto_enabled(&self) -> bool {
        tm::auto_download_live()
    }

    fn set_auto(&self, on: bool) -> QString {
        match tm::set_auto_download_live(on) {
            Ok(()) => QString::default(),
            Err(e) => QString::from(&e),
        }
    }

    fn models(&self) -> QString {
        let target = rexon_core::translator::user_lang_from_locale(
            &rexon_core::translator::interface_locale(),
        );
        let busy = hub()
            .lock()
            .ok()
            .and_then(|h| h.job.as_ref().map(|(p, _)| p.clone()))
            .unwrap_or_default();
        QString::from(&json!({ "rows": tm::model_rows_live(&target), "busy": busy }).to_string())
    }

    fn texts(&self) -> QString {
        QString::from(&serde_json::Value::Object(tm::ui_texts()).to_string())
    }

    fn remove(&self, pair: &QString) {
        let pair = pair.to_string();
        rexon_core::log_info!("translate", "the person asked to delete model {pair}");
        let Ok(mut h) = hub().lock() else { return };
        // A model being downloaded is not deleted from under the download.
        if h.job.as_ref().is_some_and(|(p, _)| *p == pair) {
            rexon_core::log_info!("translate", "model {pair} is downloading; deletion refused");
            let text = label("busy", "");
            broadcast(&mut h, Some(text));
            return;
        }
        drop(h);
        std::thread::spawn(move || {
            let src = tm::find_pair(&pair)
                .map(|p| p.src.clone())
                .unwrap_or_else(|| pair.chars().take(2).collect());
            let name = tm::language_name(&src);
            // Unloads the model first (a running translation is waited for).
            let message = match tm::remove_live(&pair) {
                Ok(()) => label("removed", &name),
                Err(e) => {
                    rexon_core::log_warn!("translate", "model {pair} could not be deleted: {e}");
                    label("removeFailed", &e.to_string())
                }
            };
            if let Ok(mut h) = hub().lock() {
                broadcast(&mut h, Some(message));
            }
        });
    }
}
