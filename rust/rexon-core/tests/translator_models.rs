//! Downloaded translation models: the embedded manifest, the verified atomic
//! download (on a fake transport — no network here), listing and removal.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use rexon_core::net::{CancelToken, LogLevel, NetError, NetIo};
use rexon_core::translator_engine::model_files_in;
use rexon_core::translator_models::{self as tm, DownloadError, ModelFile, ModelPair};
use sha2::{Digest, Sha256};

const FIRST_WAVE: [&str; 6] = ["pt", "es", "fr", "de", "it", "pl"];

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
    for lang in FIRST_WAVE {
        assert!(
            m.pairs.iter().any(|p| p.src == lang && p.tgt == "en"),
            "{lang}→en missing"
        );
    }
    let mut names: Vec<String> = m.pairs.iter().map(|p| p.name()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), m.pairs.len(), "duplicate pairs");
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
