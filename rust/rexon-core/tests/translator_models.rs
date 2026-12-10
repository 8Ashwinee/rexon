//! Downloaded translation models: the embedded manifest, the verified atomic
//! download (on a fake transport — no network here), listing and removal.

mod i18n_pin;

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use rexon_core::net::{CancelToken, LogLevel, NetError, NetIo};
use rexon_core::translator_engine::model_files_in;
use rexon_core::translator_models::{self as tm, DownloadError, ModelFile, ModelPair};
use sha2::{Digest, Sha256};

const FIRST_WAVE: [&str; 6] = ["pt", "es", "fr", "de", "it", "pl"];
/// Added after the first wave: Ukrainian reviews are translated for Russian
/// readers (Wehrwolfmann, 29.11.2026); the Mozilla model is `tiny`.
const LATER: [&str; 1] = ["uk"];

fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

#[test]
fn manifest_parses_and_covers_the_first_wave() {
    let m = tm::parse_manifest(tm::MANIFEST_JSON).expect("manifest parses");
    assert_eq!(m.license, "MPL-2.0");
    assert_eq!(m.registry, tm::REGISTRY_URL);
    assert!(!m.generated.is_empty());
    for lang in FIRST_WAVE.iter().chain(LATER.iter()) {
        assert!(
            m.pairs.iter().any(|p| p.src == *lang && p.tgt == "en"),
            "{lang}→en missing"
        );
    }
    let mut names: Vec<String> = m.pairs.iter().map(|p| p.name()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), m.pairs.len(), "duplicate pairs");
    assert_eq!(
        m.pairs.len(),
        FIRST_WAVE.len() + LATER.len(),
        "unlisted pair"
    );
}

#[test]
fn manifest_entries_are_consistent() {
    for p in &tm::manifest().pairs {
        let pair = p.name();
        assert!(!p.architecture.is_empty(), "{pair}: no architecture");
        for f in &p.files {
            assert!(
                is_hex64(&f.sha256),
                "{pair}/{}: sha256 {}",
                f.name,
                f.sha256
            );
            assert!(
                f.size > 0 && f.gz_size > 0 && f.gz_size < f.size,
                "{pair}/{}: sizes",
                f.name
            );
            assert!(
                f.url.starts_with("https://storage.googleapis.com/") && f.url.ends_with(".gz"),
                "{pair}/{}: {}",
                f.name,
                f.url
            );
            assert!(
                f.url.contains(&format!("/{}.gz", f.name)),
                "{pair}: url/name mismatch"
            );
            if let Some(fb) = &f.fallback {
                assert!(fb.starts_with("https://firefox-settings-attachments.cdn.mozilla.net/"));
            }
        }
        // The file names are exactly the ones the engine looks for.
        let names: Vec<String> = p.files.iter().map(|f| format!("/m/{}", f.name)).collect();
        let found = model_files_in("/m", &p.src, &p.tgt, &|path| {
            names.iter().any(|n| n == path)
        });
        assert!(found.is_some(), "{pair}: file names do not form a model");
        // No shortlist: Rexon does not load it.
        assert!(
            p.files.iter().all(|f| !f.name.starts_with("lex.")),
            "{pair}: shortlist"
        );
    }
}

#[test]
fn user_agent_and_root() {
    assert!(tm::USER_AGENT.starts_with("Rexon/"));
    assert_eq!(
        tm::models_root(Some("/x/data"), "/home/u"),
        PathBuf::from("/x/data/rexon/translate")
    );
    assert_eq!(
        tm::models_root(None, "/home/u"),
        PathBuf::from("/home/u/.local/share/rexon/translate")
    );
}

// ── fake transport ──────────────────────────────────────────────────────

#[derive(Clone)]
enum Reply {
    Body(Vec<u8>),
    /// Body cut after N bytes with a transport error.
    Cut(Vec<u8>, usize),
    Status(u16),
    Offline,
}

#[derive(Default)]
struct FakeNet {
    replies: HashMap<String, Reply>,
    opens: Vec<String>,
    body: Vec<u8>,
    pos: usize,
    cut: Option<usize>,
}

impl NetIo for FakeNet {
    fn get(&mut self, _: &str, _: &str, _: u64) -> Result<Vec<u8>, NetError> {
        unreachable!("downloads stream")
    }
    fn open(&mut self, url: &str, ua: &str, _: u64) -> Result<i64, NetError> {
        assert_eq!(ua, tm::USER_AGENT);
        self.opens.push(url.to_string());
        let reply = self.replies.get(url).cloned().unwrap_or(Reply::Status(404));
        let (body, cut) = match reply {
            Reply::Body(b) => (b, None),
            Reply::Cut(b, n) => (b, Some(n)),
            Reply::Status(code) => {
                return Err(NetError::Status {
                    code,
                    reason: String::new(),
                })
            }
            Reply::Offline => {
                return Err(NetError::Transport {
                    detail: "<urlopen error offline>".into(),
                })
            }
        };
        let len = body.len() as i64;
        self.body = body;
        self.pos = 0;
        self.cut = cut;
        Ok(len)
    }
    fn read(&mut self, n: usize) -> Result<Vec<u8>, NetError> {
        let end = (self.pos + n.min(1000)).min(self.body.len());
        if let Some(cut) = self.cut {
            if self.pos >= cut {
                return Err(NetError::Transport {
                    detail: "connection reset".into(),
                });
            }
        }
        let end = self.cut.map_or(end, |c| end.min(c));
        let chunk = self.body[self.pos..end].to_vec();
        self.pos = end;
        Ok(chunk)
    }
    fn close(&mut self) {
        self.body.clear();
    }
    fn makedirs(&mut self, _: &str) {}
    fn create(&mut self, _: &str) -> Result<(), NetError> {
        Ok(())
    }
    fn write(&mut self, _: &[u8]) -> Result<(), NetError> {
        Ok(())
    }
    fn close_file(&mut self) {}
    fn exists(&mut self, _: &str) -> bool {
        false
    }
    fn remove(&mut self, _: &str) {}
    fn progress(&mut self, _: i64, _: i64) {}
    fn log(&mut self, _: LogLevel, _: &str) {}
    fn sleep(&mut self, _: u64) {}
    fn content_type(&mut self) -> String {
        String::new()
    }
}

fn gz(data: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Content of a fake file: pseudo-random, so the archive stays about as
/// large as the file (a cut "in the middle" really is in the middle).
fn content(seed: u8, len: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64 ^ u64::from(seed);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

const BASE: &str = "https://gcs.test/xx-en";
const CDN: &str = "https://cdn.test";

/// A two-file pair `xxen` and a transport that serves it correctly.
fn fixture(seed: u8) -> (ModelPair, FakeNet, Vec<Vec<u8>>) {
    let names = ["model.xxen.intgemm.alphas.bin", "vocab.xxen.spm"];
    let mut net = FakeNet::default();
    let mut files = Vec::new();
    let mut raw = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let data = content(seed + i as u8, 20_000 + i * 5_000);
        let packed = gz(&data);
        let url = format!("{BASE}/{name}.gz");
        let fallback = format!("{CDN}/{name}");
        net.replies.insert(url.clone(), Reply::Body(packed.clone()));
        net.replies
            .insert(fallback.clone(), Reply::Body(data.clone()));
        files.push(ModelFile {
            name: name.to_string(),
            url,
            fallback: Some(fallback),
            sha256: sha(&data),
            size: data.len() as u64,
            gz_size: packed.len() as u64,
        });
        raw.push(data);
    }
    let pair = ModelPair {
        src: "xx".into(),
        tgt: "en".into(),
        architecture: "base-memory".into(),
        files,
    };
    (pair, net, raw)
}

fn tmp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rexon-tm-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn entries(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

fn run(root: &Path, pair: &ModelPair, net: &mut FakeNet) -> Result<PathBuf, DownloadError> {
    tm::download(root, pair, net, &CancelToken::new(), &mut |_, _| {})
}

#[test]
fn download_unpacks_verifies_and_installs() {
    let root = tmp_root("ok");
    let (pair, mut net, raw) = fixture(1);
    let mut seen = Vec::new();
    let dir = tm::download(&root, &pair, &mut net, &CancelToken::new(), &mut |d, t| {
        seen.push((d, t))
    })
    .expect("download");
    assert_eq!(dir, root.join("xxen"));
    assert_eq!(entries(&root), vec!["xxen"], "no staging left behind");
    for (f, data) in pair.files.iter().zip(&raw) {
        assert_eq!(&std::fs::read(dir.join(&f.name)).unwrap(), data);
    }
    let source = std::fs::read_to_string(dir.join(tm::SOURCE_FILE)).unwrap();
    assert!(source.contains("MPL-2.0") && source.contains("Mozilla"));
    assert!(source.contains(&pair.files[0].sha256) && source.contains(&pair.files[0].url));
    assert!(
        model_files_in(&dir.to_string_lossy(), "xx", "en", &|p| Path::new(p)
            .is_file())
        .is_some()
    );
    // Progress: monotonic, ends at the full transfer.
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0));
    assert_eq!(seen.last().unwrap().0, pair.download_bytes());
    // Only the primary addresses were used.
    assert_eq!(
        net.opens,
        pair.files.iter().map(|f| f.url.clone()).collect::<Vec<_>>()
    );
    let here = tm::installed(&root);
    assert_eq!(here.len(), 1);
    assert_eq!((here[0].src.as_str(), here[0].tgt.as_str()), ("xx", "en"));
    assert!(here[0].bytes >= pair.disk_bytes());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn checksum_mismatch_leaves_nothing() {
    let root = tmp_root("sha");
    let (mut pair, mut net, _) = fixture(2);
    pair.files[1].sha256 = "0".repeat(64);
    pair.files[1].fallback = None;
    assert_eq!(
        run(&root, &pair, &mut net),
        Err(DownloadError::Corrupt {
            file: "vocab.xxen.spm".into()
        })
    );
    assert!(entries(&root).is_empty(), "left: {:?}", entries(&root));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn oversized_body_is_corrupt() {
    let root = tmp_root("big");
    let (mut pair, mut net, _) = fixture(3);
    pair.files[0].size -= 10;
    pair.files[0].fallback = None;
    assert!(matches!(
        run(&root, &pair, &mut net),
        Err(DownloadError::Corrupt { .. })
    ));
    assert!(entries(&root).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn broken_connection_keeps_the_old_copy_and_does_not_retry() {
    let root = tmp_root("cut");
    let (pair, mut net, _) = fixture(4);
    // An older, working copy is already installed.
    run(&root, &pair, &mut net).unwrap();
    std::fs::write(root.join("xxen/marker"), b"old").unwrap();
    let (newer, mut net2, _) = fixture(5);
    let url = newer.files[0].url.clone();
    let Reply::Body(b) = net2.replies[&url].clone() else {
        unreachable!()
    };
    net2.replies.insert(url.clone(), Reply::Cut(b, 3_000));
    let err = run(&root, &newer, &mut net2).unwrap_err();
    assert!(
        matches!(err, DownloadError::Network(NetError::Transport { .. })),
        "{err:?}"
    );
    assert_eq!(net2.opens, vec![url], "a broken network is not retried");
    assert_eq!(entries(&root), vec!["xxen"]);
    assert_eq!(std::fs::read(root.join("xxen/marker")).unwrap(), b"old");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn offline_is_one_attempt_with_a_clear_error() {
    let root = tmp_root("off");
    let (pair, mut net, _) = fixture(6);
    for r in net.replies.values_mut() {
        *r = Reply::Offline;
    }
    let err = run(&root, &pair, &mut net).unwrap_err();
    assert!(matches!(
        err,
        DownloadError::Network(NetError::Transport { .. })
    ));
    assert_eq!(net.opens.len(), 1);
    assert!(!err.human().is_empty());
    assert!(entries(&root).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn http_error_falls_back_to_the_uncompressed_copy() {
    let root = tmp_root("fb");
    let (pair, mut net, raw) = fixture(7);
    net.replies
        .insert(pair.files[0].url.clone(), Reply::Status(404));
    let mut last = (0, 0);
    let dir = tm::download(&root, &pair, &mut net, &CancelToken::new(), &mut |d, t| {
        last = (d, t)
    })
    .expect("fallback works");
    assert_eq!(
        std::fs::read(dir.join(&pair.files[0].name)).unwrap(),
        raw[0]
    );
    let source = std::fs::read_to_string(dir.join(tm::SOURCE_FILE)).unwrap();
    assert!(source.contains(pair.files[0].fallback.as_deref().unwrap()));
    assert_eq!(last.0, pair.files[0].size + pair.files[1].gz_size);
    assert_eq!(last.0, last.1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cancel_stops_and_cleans_up() {
    let root = tmp_root("cancel");
    let (pair, mut net, _) = fixture(8);
    let token = CancelToken::new();
    let t = token.clone();
    let err = tm::download(&root, &pair, &mut net, &token, &mut |d, _| {
        if d > 2_000 {
            t.cancel();
        }
    })
    .unwrap_err();
    assert_eq!(err, DownloadError::Cancelled);
    assert!(entries(&root).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn redownload_replaces_atomically() {
    let root = tmp_root("again");
    let (pair, mut net, _) = fixture(9);
    run(&root, &pair, &mut net).unwrap();
    let (newer, mut net2, raw2) = fixture(10);
    run(&root, &newer, &mut net2).unwrap();
    assert_eq!(entries(&root), vec!["xxen"]);
    assert_eq!(
        std::fs::read(root.join("xxen").join(&newer.files[0].name)).unwrap(),
        raw2[0]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn stale_staging_of_a_dead_process_is_swept() {
    let root = tmp_root("sweep");
    // pid 0 never has a /proc entry of its own.
    std::fs::create_dir_all(root.join(".xxen.partial-0-1")).unwrap();
    let (pair, mut net, _) = fixture(11);
    run(&root, &pair, &mut net).unwrap();
    assert_eq!(entries(&root), vec!["xxen"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn remove_deletes_only_a_valid_pair() {
    let root = tmp_root("rm");
    let (pair, mut net, _) = fixture(12);
    run(&root, &pair, &mut net).unwrap();
    assert!(tm::remove(&root, "../xxen").is_err());
    assert!(tm::remove(&root, "").is_err());
    tm::remove(&root, "zzen").expect("missing pair is fine");
    tm::remove(&root, "xxen").unwrap();
    assert!(entries(&root).is_empty());
    assert!(tm::installed(&root).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn needs_download_and_available() {
    let root = tmp_root("need");
    let never = |_: &str, _: &str| false;
    assert!(tm::needs_download(&root, "en", &never).is_none());
    assert!(
        tm::needs_download(&root, "xx", &never).is_none(),
        "no model for it"
    );
    let pt = tm::needs_download(&root, "PT", &never).expect("pt needs a download");
    assert_eq!(pt.name(), "pten");
    assert!(tm::needs_download(&root, "pt", &|s, t| s == "pt" && t == "en").is_none());
    let offers = tm::available(&root);
    assert_eq!(offers.len(), tm::manifest().pairs.len());
    assert!(offers
        .iter()
        .all(|o| !o.installed && o.download_bytes > 0 && o.disk_bytes > o.download_bytes));
    // Files in place (by hand, no SOURCE) — present, but not "current".
    let dir = root.join("pten");
    std::fs::create_dir_all(&dir).unwrap();
    for f in &pt.files {
        std::fs::write(dir.join(&f.name), b"x").unwrap();
    }
    assert!(tm::needs_download(&root, "pt", &never).is_none());
    let here = tm::installed(&root);
    assert_eq!(here.len(), 1);
    assert!(!here[0].current);
    let _ = std::fs::remove_dir_all(&root);
}

// ============================================================================
// Consent: ask, download by itself, stay quiet
// ============================================================================

fn transport() -> DownloadError {
    DownloadError::Network(NetError::Transport {
        detail: "no route".to_string(),
    })
}

#[test]
fn consent_follows_the_setting_and_the_memory() {
    let fresh = tm::FailureMemory::default();
    assert_eq!(tm::consent(false, &fresh, "pten"), tm::Consent::Ask);
    assert_eq!(tm::consent(true, &fresh, "pten"), tm::Consent::Auto);

    // A failed or cancelled pair is offered, never started by itself again.
    let mut m = tm::FailureMemory::default();
    m.note("pten", &Err(DownloadError::Cancelled));
    assert!(!m.offline);
    assert_eq!(tm::consent(true, &m, "pten"), tm::Consent::Ask);
    assert_eq!(tm::consent(true, &m, "fren"), tm::Consent::Auto);

    // No network: silence for every pair, with or without the setting.
    m.note("fren", &Err(transport()));
    assert!(m.offline);
    for auto in [false, true] {
        for pair in ["pten", "fren", "deen"] {
            assert_eq!(tm::consent(auto, &m, pair), tm::Consent::Quiet);
        }
    }

    // A press of the button forgets everything.
    m.forget();
    assert_eq!(m, tm::FailureMemory::default());
    assert_eq!(tm::consent(true, &m, "fren"), tm::Consent::Auto);
}

#[test]
fn a_success_clears_the_offline_mark_and_the_pair() {
    let mut m = tm::FailureMemory::default();
    m.note("pten", &Err(transport()));
    m.note("pten", &Err(transport()));
    assert_eq!(m.failed, vec!["pten"], "remembered once");
    m.note("pten", &Ok(PathBuf::from("/x/pten")));
    assert_eq!(m, tm::FailureMemory::default());
    // An HTTP error is not «offline»: other languages are still offered.
    m.note(
        "deen",
        &Err(DownloadError::Network(NetError::Status {
            code: 404,
            reason: String::new(),
        })),
    );
    assert!(!m.offline);
    assert_eq!(tm::consent(false, &m, "pten"), tm::Consent::Ask);
}

#[test]
fn network_back_resumes_only_an_asked_download_once() {
    // Nothing failed offline: the network report starts nothing.
    let mut m = tm::FailureMemory::default();
    assert_eq!(m.network_back(), None);
    m.note("pten", &Err(DownloadError::Cancelled));
    assert_eq!(m.network_back(), None, "a cancel is not resumed");

    // The person's download failed for want of a network: resumed once.
    let mut m = tm::FailureMemory::default();
    m.note("fren", &Err(transport()));
    assert_eq!(m.pending.as_deref(), Some("fren"));
    assert_eq!(tm::consent(true, &m, "fren"), tm::Consent::Quiet);
    assert_eq!(m.network_back().as_deref(), Some("fren"));
    assert!(!m.offline && m.failed.is_empty(), "{m:?}");
    assert_eq!(m.network_back(), None, "a second report starts nothing");
    // Offline again later, but nothing asked since: nothing to resume.
    m.offline = true;
    assert_eq!(m.network_back(), None);
    assert!(!m.offline, "the mark is cleared all the same");

    // A later outcome of the same pair that is not «offline» drops the
    // request: the server answered, so it is the person's to retry.
    let mut m = tm::FailureMemory::default();
    m.note("deen", &Err(transport()));
    m.note(
        "deen",
        &Err(DownloadError::Corrupt {
            file: "model.deen.intgemm.alphas.bin".into(),
        }),
    );
    assert_eq!(m.pending, None);
    // A success drops it too; the last offline pair is the one kept.
    m.note("pten", &Err(transport()));
    m.note("itan", &Err(transport()));
    assert_eq!(m.pending.as_deref(), Some("itan"));
    m.note("itan", &Ok(PathBuf::from("/x/itan")));
    assert_eq!(m.pending, None);
    // A press forgets the request with the rest.
    m.note("pten", &Err(transport()));
    m.forget();
    assert_eq!(m.network_back(), None);
}

#[test]
fn mirror_replaces_only_scheme_and_host() {
    let url = "https://storage.googleapis.com/bucket/models/pt-en/x/model.pten.bin.gz";
    assert_eq!(tm::mirrored_url(url, None), url);
    assert_eq!(tm::mirrored_url(url, Some("  ")), url);
    assert_eq!(
        tm::mirrored_url(url, Some("http://127.0.0.1:8123/")),
        "http://127.0.0.1:8123/bucket/models/pt-en/x/model.pten.bin.gz"
    );
    let pair = tm::find_pair("pten").unwrap();
    let m = tm::mirrored_pair(pair, Some("http://127.0.0.1:1"));
    for (a, b) in m.files.iter().zip(&pair.files) {
        assert!(a.url.starts_with("http://127.0.0.1:1/"), "{}", a.url);
        assert_eq!(a.sha256, b.sha256, "a mirror never changes the checksums");
        assert_eq!(a.size, b.size);
    }
}

#[test]
fn every_manifest_language_has_its_own_words() {
    // Rule #12: a language added to the manifest must get a name and a
    // whole question, not the generic fallback.
    let generic = tm::offer_question("xx");
    for p in &tm::manifest().pairs {
        assert_ne!(tm::language_name(&p.src), p.src, "no name for {}", p.src);
        assert_ne!(
            tm::offer_question(&p.src),
            generic,
            "no question for {}",
            p.src
        );
        let text = tm::offer_text(p);
        let mb = tm::megabytes(p.download_bytes()).to_string();
        assert!(text.contains(&mb) && text.contains("MPL-2.0"), "{text}");
    }
    assert_eq!(tm::megabytes(1), 1);
    assert_eq!(tm::megabytes(23_400_000), 23);
    let keys: Vec<&str> = tm::UI_TEXTS.iter().map(|(k, _)| *k).collect();
    for k in [
        "download",
        "cancel",
        "retry",
        "progress",
        "auto",
        "remove",
        "removeConfirm",
        "update",
        "builtinTitle",
        "listTitle",
        "listEmpty",
    ] {
        assert!(keys.contains(&k), "{k}");
    }
}

/// The built-in model has its own group above «Downloaded translation
/// models»: listed under that title right after «No models downloaded yet» it
/// contradicted it (robot run r2994).
#[test]
fn builtin_model_is_grouped_above_the_downloaded_ones() {
    let qml = include_str!("../../rexon-gui/qml/TranslateModelsSection.qml");
    let builtin = qml.find("t.builtinTitle").expect("built-in group title");
    let downloaded = qml.find("t.listTitle").expect("downloaded group title");
    let empty = qml.find("t.listEmpty").expect("empty line");
    assert!(builtin < downloaded && downloaded < empty);
    // Each group lists only its own rows.
    assert!(qml.contains("rows.filter(r => r.builtin)"));
    assert!(qml.contains("rows.filter(r => !r.builtin)"));
}

#[test]
fn model_rows_keep_the_builtin_one_undeletable() {
    let _lang = i18n_pin::en();
    let installed = vec![
        tm::InstalledModel {
            pair: "pten".into(),
            src: "pt".into(),
            tgt: "en".into(),
            dir: PathBuf::from("/x/pten"),
            bytes: 32_400_000,
            current: false,
        },
        tm::InstalledModel {
            pair: "xxen".into(),
            src: "xx".into(),
            tgt: "en".into(),
            dir: PathBuf::from("/x/xxen"),
            bytes: 10,
            current: false,
        },
    ];
    let rows = tm::model_rows(&installed, Some(("en", "ru", 44_000_000)));
    assert_eq!(rows.len(), 3);
    assert!(rows[0].builtin && rows[0].pair == "enru" && !rows[0].updatable);
    assert_eq!(rows[1].size_mb, 32);
    assert!(
        !rows[1].builtin && rows[1].updatable,
        "an outdated manifest pair"
    );
    assert!(!rows[2].updatable, "a pair the manifest no longer lists");
    // Headlines name the direction the person gets: the built-in en→ru one,
    // and a downloaded pt→en one leading on to Russian through it.
    assert_eq!(rows[0].label, "English → Russian");
    assert_eq!(rows[1].label, "Portuguese → Russian");
    assert_eq!(
        rows[1].name, "Portuguese",
        "the bare name stays for «Delete …?»"
    );
    // Without an en→Y model a pt→en one only reaches English, and says so.
    let alone = tm::model_rows(&installed[..1], None);
    assert_eq!(alone[0].label, "Portuguese → English");
    // A downloaded copy of the built-in pair is not listed twice.
    let dup = vec![tm::InstalledModel {
        pair: "enru".into(),
        src: "en".into(),
        tgt: "ru".into(),
        dir: PathBuf::from("/x/enru"),
        bytes: 1,
        current: true,
    }];
    assert_eq!(tm::model_rows(&dup, Some(("en", "ru", 1))).len(), 1);
}

#[test]
#[cfg_attr(
    feature = "isolated-checks",
    ignore = "needs a live machine: builds po/ru.po with the real msgfmt"
)]
fn model_row_headlines_read_naturally_in_russian() {
    let _lang = i18n_pin::ru();
    assert_eq!(tm::pair_label("en", "ru"), "Английский → русский");
    assert_eq!(tm::pair_label("pt", "ru"), "Португальский → русский");
    assert_eq!(tm::pair_label("pt", "en"), "Португальский → английский");
}

#[test]
fn missing_model_language_names_only_what_a_download_fixes() {
    use rexon_core::translator_engine as te;
    assert_eq!(te::missing_model_language("", "ru_RU.UTF-8"), None);
    assert_eq!(
        te::missing_model_language(
            "This theme looks great on my desktop, thank you!",
            "ru_RU.UTF-8"
        ),
        None,
        "English needs no download"
    );
    assert_eq!(
        te::missing_model_language("Отличная тема, спасибо автору!", "ru_RU.UTF-8"),
        None,
        "already in the customer's language"
    );
    let pt = "Muito obrigado, o tema ficou muito bonito no meu computador e eu gostei bastante.";
    let want = (te::route_possible_live("en", "ru") && !te::route_possible_live("pt", "ru"))
        .then(|| "pt".to_string());
    assert_eq!(te::missing_model_language(pt, "ru_RU.UTF-8"), want);
    // For an English reader the X→en model is the whole route.
    let want_en = (!te::route_possible_live("pt", "en")).then(|| "pt".to_string());
    assert_eq!(te::missing_model_language(pt, "en_US.UTF-8"), want_en);
}

#[test]
fn ukrainian_is_detected_and_offered_in_its_own_words() {
    use rexon_core::translator_engine as te;
    let uk = "Дуже гарна тема, дякую! Її легко встановити, і вона чудово виглядає.";
    let pair = tm::find_pair("uken").expect("uk→en in the manifest");
    assert_eq!(pair.architecture, "tiny");
    assert_ne!(tm::offer_question("uk"), tm::offer_question("xx"));
    // Detected by і/ї/є/ґ; offered when en→ru is here and uk→en is not.
    let want = (te::route_possible_live("en", "ru") && !te::route_possible_live("uk", "ru"))
        .then(|| "uk".to_string());
    assert_eq!(te::missing_model_language(uk, "ru_RU.UTF-8"), want);
    // With both legs the route goes through English.
    let route = te::plan_route("uk", "ru", &mut |s, t| {
        (s, t) == ("uk", "en") || (s, t) == ("en", "ru")
    });
    assert_eq!(route, Some(te::Route::Pivot));
}

/// A download of one pair does not leave the others waiting forever: after it
/// ends (success or failure) the next pair that is still missing comes up —
/// downloaded at once with the setting on, offered otherwise.
#[test]
fn the_next_waiting_pair_comes_up_after_a_download() {
    let waiting: Vec<String> = ["de-en", "pt-en", "de-en", "fr-en", "es-en"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let installed = |p: &str| p == "pt-en";
    let ask = |_: &str| tm::Consent::Ask;
    assert_eq!(
        tm::next_waiting(&waiting, "de-en", &installed, &ask),
        Some(("fr-en".to_string(), false))
    );
    let auto = |p: &str| {
        if p == "fr-en" {
            tm::Consent::Quiet
        } else {
            tm::Consent::Auto
        }
    };
    assert_eq!(
        tm::next_waiting(&waiting, "de-en", &installed, &auto),
        Some(("es-en".to_string(), true))
    );
    assert_eq!(
        tm::next_waiting(&["de-en".to_string()], "de-en", &installed, &ask),
        None
    );
}
