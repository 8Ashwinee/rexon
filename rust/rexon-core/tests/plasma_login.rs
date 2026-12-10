//! The Plasma Login Manager login screen: background and look transfer via its
//! own KAuth helper (`plasma_login`). Three layers of checking:
//!
//! * `QDataStream` bytes — against ones captured once with real Qt 6.12 and
//!   KAuth 6.31 (the `qt` section of the golden `golden/plasma_login_cases.json`,
//!   by hand, not recaptured);
//! * what goes to the helper — a fake bus records the action,
//!   the parsed arguments and descriptor keys (the `cases` section;
//!   to recapture: `REXON_GOLDEN_WRITE=1 cargo test-core --test plasma_login`,
//!   then read the diff by eye);
//! * real D-Bus — a private `dbus-daemon` bus and a fake service with
//!   the same `org.kde.kf6auth` interface, which only records what
//!   arrived (the `s ay a{sv} ay a{sh}` signature and descriptor passing).

use std::os::fd::OwnedFd;

use rexon_core::plasma_login::{
    self as plm, KauthBus, KauthCall, KauthReply, PlmFacts, PlmLook, QVariant,
};
use rexon_core::system_plan::{DesktopLook, SddmLook, SddmNumlock};
use serde_json::{json, Value};

// Refusal reasons are compared in English, and the process language by default is the
// machine's (the owner's is Russian, and the catalog is installed in /usr/share/locale).
// Pinned under a lock: the checks of one file run in parallel.
mod i18n_pin;

const GOLDEN: &str = "tests/golden/plasma_login_cases.json";

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/plasma_login_cases.json")).unwrap()
}

fn qt(name: &str) -> Vec<u8> {
    let hex = golden()["qt"][name]
        .as_str()
        .unwrap_or_else(|| panic!("нет qt.{name}"))
        .to_string();
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn s(v: &str) -> QVariant {
    QVariant::String(Some(v.to_string()))
}

fn var_json(v: &QVariant) -> Value {
    match v {
        QVariant::String(s) => json!(s),
        QVariant::StringList(l) => json!(l),
        QVariant::Bool(b) => json!(b),
        QVariant::Int(i) => json!(i),
        other => json!(format!("{other:?}")),
    }
}

/// A fake bus: records calls, answers with the given bytes.
struct Fake {
    calls: Vec<Value>,
    reply: Result<Vec<u8>, String>,
}

impl Fake {
    fn ok() -> Self {
        Fake {
            calls: Vec::new(),
            reply: Ok(qt("reply_success")),
        }
    }
}

impl KauthBus for Fake {
    fn perform(&mut self, call: KauthCall) -> Result<Vec<u8>, String> {
        let args = plm::decode_qvariant_map(&call.arguments)
            .expect("аргументы разбираются как QVariantMap");
        let args: serde_json::Map<String, Value> =
            args.iter().map(|(k, v)| (k.clone(), var_json(v))).collect();
        let fds: Vec<&String> = call.fds.iter().map(|(k, _)| k).collect();
        self.calls
            .push(json!({"action": call.action, "arguments": args, "fds": fds}));
        self.reply.clone()
    }
}

/// A bus that must not be called (refusal before the password).
struct Never;
impl KauthBus for Never {
    fn perform(&mut self, call: KauthCall) -> Result<Vec<u8>, String> {
        panic!("помощник позван, хотя не должен: {}", call.action);
    }
}

fn some_fd() -> Option<OwnedFd> {
    std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .ok()
        .map(OwnedFd::from)
}

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F'];

/// The machine as the bench VM: autologin and clock are set, the background is the default one.
fn vm_facts() -> PlmFacts {
    PlmFacts {
        config: Some("[Autologin]\nRelogin=false\nSession=plasma\nUser=tester\n\n[Greeter]\nShowClock=false\n".into()),
        layers: vec!["[Greeter]\nWallpaperPluginId=org.kde.image\n".into()],
        home: Some("/var/lib/plasmalogin".into()),
        helper: true,
        webp: false,
        kept: None,
        image_readable: false,
    }
}

fn bg(facts: &PlmFacts, image: Option<&str>, bus: &mut dyn KauthBus) -> Result<String, String> {
    plm::background_with(facts, image, &|_| Some(JPEG.to_vec()), &|_| some_fd(), bus)
}

fn apply_save(facts: &PlmFacts, call: &Value) -> PlmFacts {
    let mut out = facts.clone();
    out.config = call["arguments"]["config"].as_str().map(str::to_string);
    out
}

fn plasma_desktop() -> DesktopLook {
    DesktopLook {
        look: SddmLook {
            cursor_theme: Some("Bibata-Modern-Ice".into()),
            cursor_size: Some(24),
            font: Some("Inter,11,-1,5,400,0,0,0,0,0,0,0,0,0,0,1".into()),
            numlock: Some(SddmNumlock::On),
            dpi: None,
        },
        ..DesktopLook::default()
    }
}

fn user_files() -> std::collections::BTreeMap<String, String> {
    [
        (
            "/home/u/.config/kdeglobals",
            "[General]\nColorScheme=BreezeDark\nfont=Inter,11,-1,5,400,0,0,0,0,0,0,0,0,0,0,1\n",
        ),
        (
            "/home/u/.config/kcminputrc",
            "[Keyboard]\nNumLock=0\n\n[Mouse]\ncursorTheme=Bibata-Modern-Ice\ncursorSize=24\n",
        ),
        ("/home/u/.config/plasmarc", "[Theme]\nname=breeze-dark\n"),
        (
            "/home/u/.config/kxkbrc",
            "[Layout]\nLayoutList=us,ru\nUse=true\n",
        ),
        ("/home/u/.config/fontconfig/fonts.conf", "<fontconfig/>\n"),
    ]
    .iter()
    .map(|(p, t)| (p.to_string(), t.to_string()))
    .collect()
}

fn sync_call(look: &PlmLook) -> Value {
    let files = user_files();
    let mut bus = Fake::ok();
    plm::look_with(
        &vm_facts(),
        Some(look),
        &|p| files.get(p).cloned(),
        &|p| files.get(p).map(|t| t.len() as u64),
        &mut bus,
    )
    .unwrap();
    bus.calls.remove(0)
}

fn cases() -> Value {
    let mut out = serde_json::Map::new();
    // Background: a custom picture on a machine with the default background.
    let facts = vm_facts();
    let mut bus = Fake::ok();
    bg(&facts, Some("/home/u/Картинки/Закат.jpg"), &mut bus).unwrap();
    let set = bus.calls.remove(0);
    out.insert("background_set".into(), set.clone());
    // Restore the default: the background keys go away, others stay.
    let mut bus = Fake::ok();
    bg(&apply_save(&facts, &set), None, &mut bus).unwrap();
    out.insert("background_reset".into(), bus.calls.remove(0));
    // Currently another wallpaper module (color) and a temporary PreviewImage.
    let color = PlmFacts {
        config: Some(
            "[Greeter]\nWallpaperPluginId=org.kde.color\n\n[Greeter][Wallpaper][org.kde.color][General]\nColor=0,0,0\n\n\
             [Greeter][Wallpaper][org.kde.image][General]\nPreviewImage=file:///tmp/x.png\n"
                .into(),
        ),
        ..vm_facts()
    };
    let mut bus = Fake::ok();
    bg(&color, Some("/x/a.jpg"), &mut bus).unwrap();
    out.insert("background_from_color".into(), bus.calls.remove(0));
    // Look transfer: Plasma — files as in the kcm.
    let files = user_files();
    let exists = |p: &str| files.contains_key(p);
    let plasma = plm::plm_look(true, "/home/u/.config", &plasma_desktop(), &exists);
    out.insert(
        "look_plasma_items".into(),
        json!({"items": plasma.items, "missing": plasma.missing}),
    );
    out.insert("look_plasma_sync".into(), sync_call(&plasma));
    // Outside Plasma: Qt colors and fontconfig as files, font and cursor as values.
    let other = DesktopLook {
        look: SddmLook {
            cursor_theme: Some("Adwaita".into()),
            cursor_size: Some(32),
            font: Some("Cantarell,11,-1,5,400,0,0,0,0,0,0,0,0,0,0,1".into()),
            ..SddmLook::default()
        },
        ..DesktopLook::default()
    };
    let gnome = plm::plm_look(false, "/home/u/.config", &other, &exists);
    out.insert(
        "look_other_items".into(),
        json!({"items": gnome.items, "missing": gnome.missing}),
    );
    out.insert("look_other_sync".into(), sync_call(&gnome));
    // «Reset».
    let mut bus = Fake::ok();
    plm::look_with(&vm_facts(), None, &|_| None, &|_| None, &mut bus).unwrap();
    out.insert("look_reset".into(), bus.calls.remove(0));
    Value::Object(out)
}

#[test]
fn helper_calls_golden() {
    let _lang = i18n_pin::en();
    let got = cases();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN);
    if std::env::var_os("REXON_GOLDEN_WRITE").is_some() {
        let mut all = golden();
        all["cases"] = got.clone();
        std::fs::write(&path, serde_json::to_string_pretty(&all).unwrap() + "\n").unwrap();
    }
    assert_eq!(got, golden()["cases"], "эталон {GOLDEN} разошёлся");
}

#[test]
fn qdatastream_bytes_like_qt() {
    assert_eq!(plm::encode_qvariant_map(&[]), qt("empty_map"));
    let config = "[Greeter]\nWallpaperPluginId=org.kde.image\n\n[Greeter][Wallpaper][org.kde.image][General]\n\
                  Image=file:///var/lib/plasmalogin/wallpapers/rexon-background.jpg\n";
    // The insertion order is reversed — QMap writes by keys anyway.
    let save = vec![
        (
            "wallpapers".to_string(),
            QVariant::StringList(vec!["rexon-background.jpg".into()]),
        ),
        ("config".to_string(), s(config)),
    ];
    assert_eq!(plm::encode_qvariant_map(&save), qt("save_args"));
    let sync = vec![
        (
            "kdeglobals".to_string(),
            s("[General]\nfont=Noto Sans,10\nИмя=Фон 🎨\n"),
        ),
        ("fontconfig/fonts.conf".to_string(), QVariant::String(None)),
        ("plasmarc".to_string(), s("")),
    ];
    assert_eq!(plm::encode_qvariant_map(&sync), qt("sync_args"));
    let reset = vec![
        ("wallpapers".to_string(), QVariant::StringList(Vec::new())),
        ("config".to_string(), QVariant::String(None)),
    ];
    assert_eq!(plm::encode_qvariant_map(&reset), qt("reset_bg_args"));
    // Parsing the Qt bytes and writing them back match.
    for name in ["save_args", "sync_args", "reset_bg_args"] {
        let m = plm::decode_qvariant_map(&qt(name)).unwrap();
        assert_eq!(plm::encode_qvariant_map(&m), qt(name), "{name}");
    }
}

#[test]
fn helper_replies_like_kauth() {
    let _lang = i18n_pin::en();
    let r = |n: &str| plm::decode_reply(&qt(n)).unwrap();
    assert_eq!(
        (r("reply_success").kind, r("reply_success").code),
        (plm::REPLY_SUCCESS, 0)
    );
    assert_eq!(
        (r("reply_helper_error").kind, r("reply_helper_error").code),
        (plm::REPLY_HELPER_ERROR, -1)
    );
    assert_eq!(r("reply_denied").code, plm::ERR_AUTHORIZATION_DENIED);
    assert_eq!(r("reply_cancelled").code, plm::ERR_USER_CANCELLED);
    assert_eq!(r("reply_busy").code, plm::ERR_HELPER_BUSY);
    let d = r("reply_helper_error_desc");
    assert_eq!(d.description, "Нет");
    assert_eq!(
        d.data,
        vec![
            ("b".to_string(), QVariant::Bool(true)),
            ("n".to_string(), QVariant::Int(5))
        ]
    );
    for n in [
        "reply_success",
        "reply_helper_error",
        "reply_denied",
        "reply_helper_error_desc",
    ] {
        assert_eq!(plm::encode_reply(&r(n)), qt(n), "{n}");
    }
    assert!(plm::reply_outcome(&r("reply_success")).is_ok());
    assert!(plm::reply_outcome(&r("reply_denied"))
        .unwrap_err()
        .contains("password"));
    assert!(plm::reply_outcome(&r("reply_helper_error_desc"))
        .unwrap_err()
        .ends_with("\nНет"));
    // Garbage and truncation are a parse error, not a panic.
    assert!(plm::decode_reply(&[0, 0, 0]).is_err());
    assert!(plm::decode_reply(&[0xff, 0xff, 0xff, 0xff]).is_err());
    assert!(plm::decode_qvariant_map(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0x7f, 0xff, 0]).is_err());
}

#[test]
fn refusals_before_password_and_bus_errors() {
    let _lang = i18n_pin::en();
    // Not a picture — the helper is not called.
    let e = plm::background_with(
        &vm_facts(),
        Some("/x/a.txt"),
        &|_| Some(b"hello".to_vec()),
        &|_| some_fd(),
        &mut Never,
    )
    .unwrap_err();
    assert!(e.contains("PNG and JPEG"));
    // No helper / no user account — an honest reason, without a call.
    let no_helper = PlmFacts {
        helper: false,
        ..vm_facts()
    };
    assert!(bg(&no_helper, None, &mut Never)
        .unwrap_err()
        .contains("helper isn't installed"));
    let no_user = PlmFacts {
        home: None,
        ..vm_facts()
    };
    assert!(
        plm::look_with(&no_user, None, &|_| None, &|_| None, &mut Never)
            .unwrap_err()
            .contains("plasmalogin")
    );
    // The password was not entered.
    let mut bus = Fake {
        calls: Vec::new(),
        reply: Ok(qt("reply_cancelled")),
    };
    assert!(bg(&vm_facts(), None, &mut bus)
        .unwrap_err()
        .contains("password"));
    // The bus is unavailable, and an incomprehensible answer.
    let mut bus = Fake {
        calls: Vec::new(),
        reply: Err("org.freedesktop.DBus.Error.ServiceUnknown".into()),
    };
    assert!(bg(&vm_facts(), None, &mut bus)
        .unwrap_err()
        .contains("ServiceUnknown"));
    let mut bus = Fake {
        calls: Vec::new(),
        reply: Ok(vec![1, 2, 3]),
    };
    assert!(bg(&vm_facts(), None, &mut bus)
        .unwrap_err()
        .contains("doesn't understand"));
}

#[test]
fn section_look() {
    let _lang = i18n_pin::en();
    let look = PlmLook {
        plasma: true,
        items: vec!["A".into()],
        ..PlmLook::default()
    };
    let std_view = plm::greeter_view(&vm_facts(), &look, "/usr/share/wallpapers/Next/x.png", "");
    assert!(std_view.visible && std_view.can_change);
    assert_eq!(
        std_view.background.image,
        "/usr/share/wallpapers/Next/x.png"
    );
    assert!(!std_view.background.can_reset);
    let mut own = vm_facts();
    own.config = Some(plm::background_config(&own, Some("rexon-background.png")));
    // A custom picture: the `plasmalogin` home is closed — the preview comes from Rexon's copy; no
    // copy — an honest label without a preview.
    let own_view = plm::greeter_view(&own, &look, "/std.png", "");
    assert_eq!(own_view.background.image, "");
    assert!(
        own_view.background.state.contains("no preview"),
        "{}",
        own_view.background.state
    );
    assert!(own_view.background.can_reset);
    let kept = PlmFacts {
        kept: Some("/home/u/.local/share/rexon/login-background/plm.png".into()),
        ..own.clone()
    };
    let kept_view = plm::greeter_view(&kept, &look, "/std.png", "");
    assert_eq!(
        kept_view.background.image,
        "/home/u/.local/share/rexon/login-background/plm.png"
    );
    assert_eq!(kept_view.background.state, "Background: your picture");
    // The background was not set by Rexon: readable — shown, not readable — no preview.
    let mut other = vm_facts();
    other.config = Some("[Greeter][Wallpaper][org.kde.image][General]\nImage=file:///var/lib/plasmalogin/wallpapers/mine.jpg\n".into());
    let other_view = plm::greeter_view(&other, &look, "/std.png", "");
    assert_eq!(other_view.background.image, "");
    assert!(
        other_view.background.state.contains("set outside Rexon"),
        "{}",
        other_view.background.state
    );
    let readable = PlmFacts {
        image_readable: true,
        ..other
    };
    assert_eq!(
        plm::greeter_view(&readable, &look, "", "").background.image,
        "/var/lib/plasmalogin/wallpapers/mine.jpg"
    );
    assert!(plm::is_own_background("rexon-background.webp") && !plm::is_own_background("mine.jpg"));
    let blocked = plm::greeter_view(
        &PlmFacts {
            helper: false,
            ..vm_facts()
        },
        &look,
        "",
        "",
    );
    assert!(!blocked.can_change && !blocked.blocked.is_empty());
    let r = KauthReply {
        data: Vec::new(),
        code: 0,
        kind: plm::REPLY_SUCCESS,
        description: String::new(),
    };
    assert_eq!(plm::decode_reply(&plm::encode_reply(&r)).unwrap(), r);
}

/// «Show clock» — as in kcm_plasmalogin: `[Greeter] ShowClock`, yes by
/// default; matching the default removes the key (KConfigSkeleton).
/// Through the same `save` as the background, and the helper's `save` wipes `~/wallpapers` —
/// the custom picture is sent again; if it did not open — a refusal before the password.
#[test]
fn clock_like_kcm() {
    let _lang = i18n_pin::en();
    let facts = vm_facts();
    assert!(!plm::show_clock(&facts), "в ВМ часы выключены");
    let on = plm::clock_config(&facts, true);
    assert!(
        !on.contains("ShowClock") && on.contains("User=tester"),
        "{on}"
    );
    let bare = PlmFacts {
        config: Some("[Autologin]\nUser=tester\n".into()),
        layers: Vec::new(),
        ..vm_facts()
    };
    assert!(plm::show_clock(&bare));
    assert!(plm::clock_config(&bare, false).contains("[Greeter]\nShowClock=false"));
    let layered = PlmFacts {
        config: None,
        layers: vec!["[Greeter]\nShowClock=false\n".into()],
        ..vm_facts()
    };
    assert!(
        plm::clock_config(&layered, true).contains("ShowClock=true"),
        "умолчание слоя — нет, «да» пишется"
    );
    // Without a custom picture — only the settings text.
    let mut bus = Fake::ok();
    assert!(plm::clock_with(&facts, true, &|_| None, &mut bus)
        .unwrap()
        .contains("show the clock"));
    let call = bus.calls.remove(0);
    assert_eq!(call["action"], plm::ACTION_SAVE);
    assert!(call["arguments"].get("wallpapers").is_none(), "{call}");
    // The custom picture is sent under the same name.
    let mut bus = Fake::ok();
    bg(&facts, Some("/home/u/Картинки/Закат.jpg"), &mut bus).unwrap();
    let own = apply_save(&facts, &bus.calls.remove(0));
    let mut bus = Fake::ok();
    plm::clock_with(
        &own,
        false,
        &|p| {
            (p == "/var/lib/plasmalogin/wallpapers/rexon-background.jpg")
                .then(some_fd)
                .flatten()
        },
        &mut bus,
    )
    .unwrap();
    let call = bus.calls.remove(0);
    assert_eq!(
        call["arguments"]["wallpapers"],
        json!(["rexon-background.jpg"])
    );
    assert_eq!(call["fds"], json!(["_fd_rexon-background.jpg"]));
    let config = call["arguments"]["config"].as_str().unwrap();
    assert!(
        config.contains("ShowClock=false")
            && config.contains("Image=file:///var/lib/plasmalogin/wallpapers/rexon-background.jpg"),
        "{config}"
    );
    // Did not open — a refusal, the helper is not called (the background will not silently vanish).
    assert!(plm::clock_with(&own, false, &|_| None, &mut Never)
        .unwrap_err()
        .contains("background"));
    // View: the checkbox is always there, the state comes from the settings.
    let look = PlmLook {
        plasma: true,
        ..PlmLook::default()
    };
    let v = plm::greeter_view(&facts, &look, "", "");
    assert!(v.clock.supported && !v.clock.checked);
    assert!(v.preview.tooltip.contains("mypassword"));
}

/// WebP — only with Qt 6's WebP module (the PLM greeter runs on Qt 6).
#[test]
fn webp_in_plm() {
    let _lang = i18n_pin::en();
    let webp: &[u8] = b"RIFF\x10\0\0\0WEBPVP8 ";
    let e = plm::background_with(
        &vm_facts(),
        Some("/x.webp"),
        &|_| Some(webp.to_vec()),
        &|_| some_fd(),
        &mut Never,
    )
    .unwrap_err();
    assert!(e.contains("qt6-imageformats"), "{e}");
    let with = PlmFacts {
        webp: true,
        ..vm_facts()
    };
    let mut bus = Fake::ok();
    plm::background_with(
        &with,
        Some("/x.webp"),
        &|_| Some(webp.to_vec()),
        &|_| some_fd(),
        &mut bus,
    )
    .unwrap();
    assert_eq!(
        bus.calls[0]["arguments"]["wallpapers"],
        json!(["rexon-background.webp"])
    );
    let look = PlmLook::default();
    assert!(plm::greeter_view(&with, &look, "", "")
        .background
        .filter
        .contains("*.webp"));
}

/// The preview is `plasma-login-greeter --test` from the libexec directory (6.8.2).
#[test]
fn plm_preview() {
    let _lang = i18n_pin::en();
    assert_eq!(
        plm::preview_argv(&|p| p == "/usr/libexec/plasma-login-greeter").unwrap(),
        ["/usr/libexec/plasma-login-greeter", "--test"]
    );
    assert_eq!(
        plm::preview_argv(&|p| p.starts_with("/usr/")).unwrap()[0],
        "/usr/lib/plasma-login-greeter"
    );
    assert!(plm::preview_argv(&|_| false)
        .unwrap_err()
        .contains("isn't installed"));
}

/// Real D-Bus: a private bus and a fake helper service.
mod bus {
    use super::*;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Read};
    use std::sync::{Arc, Mutex};
    use zbus::zvariant;

    type Seen = Arc<Mutex<Vec<(String, Vec<u8>, usize, Vec<u8>, Vec<(String, Vec<u8>)>)>>>;

    struct FakeHelper {
        seen: Seen,
        reply: Vec<u8>,
    }

    #[zbus::interface(name = "org.kde.kf6auth")]
    impl FakeHelper {
        #[zbus(name = "performAction")]
        fn perform_action(
            &self,
            action: String,
            caller_id: Vec<u8>,
            details: HashMap<String, zvariant::OwnedValue>,
            arguments: Vec<u8>,
            fd_arguments: HashMap<String, zvariant::OwnedFd>,
        ) -> Vec<u8> {
            let fds = fd_arguments
                .into_iter()
                .map(|(k, fd)| {
                    let mut f = std::fs::File::from(OwnedFd::from(fd));
                    let mut b = Vec::new();
                    f.read_to_end(&mut b).unwrap();
                    (k, b)
                })
                .collect();
            self.seen
                .lock()
                .unwrap()
                .push((action, caller_id, details.len(), arguments, fds));
            self.reply.clone()
        }
    }

    #[test]
    #[cfg_attr(
        feature = "isolated-checks",
        ignore = "needs the machine's dbus-daemon"
    )]
    fn call_over_real_bus() {
        let mut daemon = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("dbus-daemon");
        let mut addr = String::new();
        BufReader::new(daemon.stdout.as_mut().unwrap())
            .read_line(&mut addr)
            .unwrap();
        let addr = addr.trim().to_string();
        let seen: Seen = Arc::default();
        let _server = zbus::blocking::connection::Builder::address(addr.as_str())
            .unwrap()
            .name(plm::HELPER_ID)
            .unwrap()
            .serve_at(
                "/",
                FakeHelper {
                    seen: seen.clone(),
                    reply: qt("reply_success"),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let picture =
            std::env::temp_dir().join(format!("rexon-plm-bus-{}.jpg", std::process::id()));
        std::fs::write(&picture, JPEG).unwrap();
        let path = picture.to_string_lossy().into_owned();
        let mut client = plm::SystemKauth {
            address: Some(addr.clone()),
        };
        let done = plm::background_with(
            &vm_facts(),
            Some(&path),
            &|p| std::fs::read(p).ok(),
            &|p| std::fs::File::open(p).ok().map(OwnedFd::from),
            &mut client,
        );
        let mut client = plm::SystemKauth {
            address: Some(addr),
        };
        let reset = plm::look_with(&vm_facts(), None, &|_| None, &|_| None, &mut client);
        let _ = std::fs::remove_file(&picture);
        let _ = daemon.kill();
        let _ = daemon.wait();
        done.unwrap();
        reset.unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        let (action, caller, details, args, fds) = &seen[0];
        assert_eq!(action, plm::ACTION_SAVE);
        assert!(caller.starts_with(b":"), "callerID — имя соединения");
        assert_eq!(*details, 0);
        let args = plm::decode_qvariant_map(args).unwrap();
        assert!(args.iter().any(|(k, v)| k == "wallpapers"
            && *v == QVariant::StringList(vec!["rexon-background.jpg".into()])));
        assert_eq!(
            fds,
            &vec![("_fd_rexon-background.jpg".to_string(), JPEG.to_vec())]
        );
        assert_eq!(seen[1].0, plm::ACTION_RESET);
        assert_eq!(seen[1].3, qt("empty_map"));
    }
}

/// A live call of the REAL PLM helper — only on the bench (VM), never on
/// the working machine: `REXON_PLM_LIVE=bg:/path.jpg | bg-reset | sync:kde |
/// reset cargo test --test plasma_login -- --ignored живой_вызов`.
#[test]
#[ignore = "writes to the system through the PLM helper — only in the stand VM"]
fn live_helper_call_in_vm() {
    let step = std::env::var("REXON_PLM_LIVE").expect("REXON_PLM_LIVE");
    let res = if let Some(p) = step.strip_prefix("bg:") {
        plm::background_live(Some(p))
    } else if step == "bg-reset" {
        plm::background_live(None)
    } else if let Some(de) = step.strip_prefix("sync:") {
        plm::look_live(Some(de))
    } else {
        plm::look_live(None)
    };
    println!("ИТОГ {step}: {res:?}");
    res.unwrap();
}

// ── Look parts installed only for this user (KDE bug 515174) ─────────────

fn plasma_look(files: &[&str]) -> PlmLook {
    PlmLook {
        plasma: true,
        files: files
            .iter()
            .map(|f| (f.to_string(), format!("/home/u/.config/{f}")))
            .collect(),
        ..PlmLook::default()
    }
}

fn look_user_files() -> std::collections::HashMap<String, String> {
    [
        ("/home/u/.config/plasmarc", "[Theme]\nname=Sweet\n"),
        (
            "/home/u/.config/kdeglobals",
            "[General]\nColorScheme=BreezeDark\nfont=Noto Sans,10\n[Icons]\nTheme=Candy\n",
        ),
        (
            "/home/u/.config/kcminputrc",
            "[Mouse]\ncursorTheme=Candy\ncursorSize=24\n",
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// Sweet (Plasma style) and Candy (icons + cursors in one theme) are only in
/// the home; Breeze Dark is a system one — not asked about.
#[test]
fn user_only_parts_found_in_home_only() {
    let _lang = i18n_pin::en();
    let files = look_user_files();
    let read = |p: &str| files.get(p).cloned();
    let present = [
        "/home/u/.local/share/plasma/desktoptheme/Sweet",
        "/home/u/.local/share/icons/Candy/index.theme",
        "/home/u/.local/share/icons/Candy/cursors",
        "/usr/share/color-schemes/BreezeDark.colors",
    ];
    let exists = |p: &str| present.contains(&p);
    let look = plasma_look(&["kdeglobals", "plasmarc", "kcminputrc"]);
    let parts = plm::user_only_parts(&look, &read, "/home/u/.local/share", "/home/u", &exists);
    let got: Vec<(&str, &str, &str)> = parts
        .iter()
        .map(|p| (p.kind.category(), p.name.as_str(), p.source.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "plasma-theme",
                "Sweet",
                "/home/u/.local/share/plasma/desktoptheme/Sweet"
            ),
            ("icon-theme", "Candy", "/home/u/.local/share/icons/Candy"),
        ]
    );
    assert_eq!(parts[0].label, "Plasma style “Sweet”");
    assert_eq!(parts[1].label, "Icons “Candy”");

    // Installed for all users already (here, a system copy) — nothing to ask.
    let sys_present = |p: &str| p.starts_with("/usr/local/share/") || present.contains(&p);
    assert!(plm::user_only_parts(
        &look,
        &read,
        "/home/u/.local/share",
        "/home/u",
        &sys_present
    )
    .is_empty());

    // Cursors from ~/.icons, outside Plasma the cursor is the desktop's value.
    let mate = PlmLook {
        plasma: false,
        cursor_theme: Some("Bibata".into()),
        ..PlmLook::default()
    };
    let icons = |p: &str| p == "/home/u/.icons/Bibata/cursors";
    let parts = plm::user_only_parts(&mate, &read, "/home/u/.local/share", "/home/u", &icons);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].kind, plm::LookPartKind::Cursors);
    assert_eq!(parts[0].source, "/home/u/.icons/Bibata");
}

/// The question names each part; locked with the reasons where the helper
/// would refuse anyway (BEFORE the password).
#[test]
fn look_parts_view_and_problems() {
    let _lang = i18n_pin::en();
    let part = |name: &str| plm::LookPart {
        kind: plm::LookPartKind::PlasmaTheme,
        name: name.into(),
        source: format!("/h/{name}"),
        label: format!("Plasma style “{name}”"),
    };
    let ok = plm::TreeScan {
        links: false,
        entries: 10,
        bytes: 100,
    };
    assert_eq!(plm::part_problem(&part("Sweet"), Some(ok)), None);
    assert!(plm::part_problem(&part("Sweet Dark"), Some(ok))
        .unwrap()
        .contains("characters"));
    assert!(
        plm::part_problem(&part("Papirus"), Some(plm::TreeScan { links: true, ..ok }))
            .unwrap()
            .contains("links")
    );
    assert!(plm::part_problem(&part("Sweet"), None).is_some());

    assert!(plm::look_parts_view(&[], false).is_none());
    let v = plm::look_parts_view(&[(part("Sweet"), None)], false).unwrap();
    assert!(v.can_install && v.reason.is_empty());
    assert_eq!(v.items, vec!["Plasma style “Sweet”"]);
    assert!(v.text.contains("• Plasma style “Sweet”"), "{}", v.text);
    assert!(v.text.contains("/usr/local/share"), "{}", v.text);
    assert_eq!(v.install, "Install for All Users");
    assert_eq!(v.skip, "Continue Without Them");

    let v = plm::look_parts_view(
        &[(part("Papirus"), Some("it contains links".into()))],
        false,
    )
    .unwrap();
    assert!(!v.can_install);
    assert_eq!(v.reason, "Plasma style “Papirus”: it contains links");
    let v = plm::look_parts_view(&[(part("Sweet"), None)], true).unwrap();
    assert!(!v.can_install && v.reason.contains("read-only"));
}

#[test]
fn look_parts_view_in_russian() {
    let _lang = i18n_pin::ru();
    let part = plm::LookPart {
        kind: plm::LookPartKind::Icons,
        name: "Candy".into(),
        source: "/h/Candy".into(),
        label: String::new(),
    };
    let v = plm::look_parts_view(&[(part, None)], false).unwrap();
    assert_eq!(v.install, "Установить для всех пользователей");
    assert_eq!(v.skip, "Продолжить без них");
    assert_eq!(v.title, "Часть оформления установлена только для вас");
}

/// "Continue Without Them": the keys of the parts are not carried over, the
/// rest of the files stays as it was.
#[test]
fn skipped_parts_are_not_synced() {
    let files = look_user_files();
    let read = |p: &str| files.get(p).cloned();
    let size = |_: &str| Some(10);
    let mut look = plasma_look(&["kdeglobals", "plasmarc", "kcminputrc"]);
    let parts = vec![
        plm::LookPart {
            kind: plm::LookPartKind::PlasmaTheme,
            name: "Sweet".into(),
            source: String::new(),
            label: String::new(),
        },
        plm::LookPart {
            kind: plm::LookPartKind::Icons,
            name: "Candy".into(),
            source: String::new(),
            label: String::new(),
        },
        plm::LookPart {
            kind: plm::LookPartKind::Cursors,
            name: "Candy".into(),
            source: String::new(),
            label: String::new(),
        },
    ];
    plm::skip_parts(&mut look, &parts);
    let args = plm::sync_args(&look, &read, &size);
    let get = |n: &str| args.iter().find(|(k, _)| k == n).unwrap().1.clone();
    assert_eq!(get("plasmarc"), "[Theme]\n");
    assert_eq!(
        get("kdeglobals"),
        "[General]\nColorScheme=BreezeDark\nfont=Noto Sans,10\n[Icons]\n"
    );
    assert_eq!(get("kcminputrc"), "[Mouse]\ncursorSize=24\n");
    assert_eq!(
        plm::ini_drop("[A]\nk=1\n[B]\nk=2\n", "B", "k"),
        "[A]\nk=1\n[B]\n"
    );
}

/// "Install for All Users": one staging operation per part, a color scheme as
/// a directory; the first failure stops everything with the reason.
#[test]
fn install_parts_one_stage_per_part_and_stop_on_failure() {
    use rexon_core::privilege::op::PrivOp;
    use rexon_core::system_exec::RunOut;
    use rexon_core::utils::RunOutcome;
    let _lang = i18n_pin::en();
    let parts = vec![
        plm::LookPart {
            kind: plm::LookPartKind::ColorScheme,
            name: "Sweet".into(),
            source: "/h/Sweet.colors".into(),
            label: "Color scheme “Sweet”".into(),
        },
        plm::LookPart {
            kind: plm::LookPartKind::Cursors,
            name: "Candy".into(),
            source: "/h/icons/Candy".into(),
            label: "Cursors “Candy”".into(),
        },
    ];
    let send = |p: &plm::LookPart| {
        Some(if p.kind == plm::LookPartKind::ColorScheme {
            "/tmp/staged-Sweet".to_string()
        } else {
            p.source.clone()
        })
    };
    let reply = |rc: i32, err: &str| RunOut {
        outcome: if rc == 0 {
            RunOutcome::Ok
        } else {
            RunOutcome::Failed
        },
        returncode: Some(rc),
        stdout: String::new(),
        stderr: err.to_string(),
    };
    let mut seen: Vec<(String, String, Vec<String>)> = Vec::new();
    let got = plm::install_parts_with(&parts, &send, &mut |op, files| {
        if let PrivOp::Stage { category, name, .. } = op {
            seen.push((category.clone(), name.clone(), files.to_vec()));
        }
        Some(reply(0, ""))
    });
    assert_eq!(got, Ok(()));
    assert_eq!(
        seen,
        vec![
            (
                "color-scheme".into(),
                "Sweet".into(),
                vec!["/tmp/staged-Sweet".into()]
            ),
            (
                "icon-theme".into(),
                "Candy".into(),
                vec!["/h/icons/Candy".into()]
            ),
        ]
    );

    let mut calls = 0;
    let got = plm::install_parts_with(&parts, &send, &mut |_, _| {
        calls += 1;
        Some(reply(2, "already installed for all users: Sweet\n"))
    });
    assert_eq!(calls, 1);
    assert_eq!(
        got,
        Err("Couldn't install Color scheme “Sweet” for all users: already installed for all users: Sweet".into())
    );
    let got = plm::install_parts_with(&parts, &send, &mut |_, _| Some(reply(126, "")));
    assert!(got
        .unwrap_err()
        .ends_with("the administrator password wasn't confirmed"));
    let got = plm::install_parts_with(&parts, &send, &mut |_, _| None);
    assert!(got.is_err());
}
