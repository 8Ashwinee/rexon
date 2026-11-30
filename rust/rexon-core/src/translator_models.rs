//! Translation models downloaded on request (X→en, for the X→en→ru chain).
//!
//! The package ships only en→ru. Other source languages get their Firefox
//! Translations model (Mozilla, MPL-2.0) from Mozilla's servers when a person
//! agrees to it. What may be downloaded is fixed by an EMBEDDED manifest
//! (`data/translate-models.json`: pair → files with address, sha256 and sizes),
//! regenerated with every release by `scripts/translate-models-update`. The
//! Mozilla catalog is never polled at run time: its addresses carry training
//! run ids and change with every retrain, while a pinned file at a pinned
//! address stays put for a long time.
//!
//! Layout: `$XDG_DATA_HOME/rexon/translate/<pair>/` (default
//! `~/.local/share/rexon/translate/<pair>`), flat, Firefox file names — the
//! same layout `translator_engine::model_files_in` reads — plus a small
//! `SOURCE` file with the origin and license.
//!
//! A download goes into a hidden staging directory next to the target, every
//! file is unpacked, size- and sha256-checked and synced, and only then the
//! directory is renamed into place. A broken connection, a cancel or a bad
//! checksum leaves no half model behind. There is no retry loop: an offline
//! machine gets one clear error; the uncompressed fallback address is tried
//! only when the primary one answered with an HTTP error or bad data.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::i18n::{tr, trf};
use crate::net::{CancelToken, NetError, NetIo};
use crate::translator_engine::{model_files_in, model_pair};

/// The embedded manifest.
pub const MANIFEST_JSON: &str = include_str!("../../../data/translate-models.json");

/// Mozilla's model registry the manifest is generated from.
pub const REGISTRY_URL: &str =
    "https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data/db/models.json";

/// `User-Agent` of model downloads.
pub const USER_AGENT: &str = concat!("Rexon/", env!("CARGO_PKG_VERSION"));

/// Directory under the user data root (`<data>/rexon/translate`).
pub const MODELS_REL: &str = "rexon/translate";

/// Origin note written into every downloaded model directory.
pub const SOURCE_FILE: &str = "SOURCE";

/// Socket timeout (connect and every read), seconds.
const TIMEOUT_SECS: u64 = 30;
const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// `generated` stamp of the registry the manifest was built from.
    pub generated: String,
    pub registry: String,
    pub license: String,
    pub pairs: Vec<ModelPair>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPair {
    pub src: String,
    pub tgt: String,
    /// Mozilla architecture name (`base-memory`, `base`, `tiny`).
    pub architecture: String,
    pub files: Vec<ModelFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFile {
    /// File name on disk (`model.pten.intgemm.alphas.bin`).
    pub name: String,
    /// Primary address: gzip archive in Mozilla's GCS bucket.
    pub url: String,
    /// Fallback: the same file uncompressed on the Remote Settings CDN.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    /// sha256 of the UNPACKED file.
    pub sha256: String,
    /// Unpacked size, bytes.
    pub size: u64,
    /// Archive size, bytes.
    pub gz_size: u64,
}

impl ModelPair {
    /// Directory / file-name pair id (`pten`).
    pub fn name(&self) -> String {
        model_pair(&self.src, &self.tgt)
    }

    /// Bytes to transfer (archives).
    pub fn download_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.gz_size).sum()
    }

    /// Bytes on disk after unpacking.
    pub fn disk_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// The embedded manifest; an unreadable one (a broken regeneration — tests
/// catch it) is logged and treated as empty.
pub fn manifest() -> &'static Manifest {
    static CELL: OnceLock<Manifest> = OnceLock::new();
    CELL.get_or_init(|| {
        parse_manifest(MANIFEST_JSON).unwrap_or_else(|e| {
            crate::log_error!("translate", "embedded model manifest is unreadable: {e}");
            Manifest {
                generated: String::new(),
                registry: String::new(),
                license: String::new(),
                pairs: Vec::new(),
            }
        })
    })
}

/// A manifest pair by id (`pten`).
pub fn find_pair(name: &str) -> Option<&'static ModelPair> {
    manifest().pairs.iter().find(|p| p.name() == name)
}

// ============================================================================
// Where downloaded models live
// ============================================================================

/// `<data>/rexon/translate`.
pub fn models_root(xdg_data_home: Option<&str>, home: &str) -> PathBuf {
    PathBuf::from(crate::utils::data_home(xdg_data_home, home)).join(MODELS_REL)
}

/// [`models_root`] of the live session.
pub fn models_root_live() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    models_root(std::env::var("XDG_DATA_HOME").ok().as_deref(), &home)
}

/// Only plain lowercase ids are directory names we create or delete.
fn valid_pair_id(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 16
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_file(path: &str) -> bool {
    Path::new(path).is_file()
}

/// A model directory found under the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledModel {
    pub pair: String,
    pub src: String,
    pub tgt: String,
    pub dir: PathBuf,
    /// Bytes on disk.
    pub bytes: u64,
    /// The files match the current manifest (false: an older release, or a
    /// pair the manifest no longer lists).
    pub current: bool,
}

/// Source/target of a directory name: from the manifest, else a 2+2 split
/// around English (`xxen`/`enxx`).
fn split_pair(name: &str) -> Option<(String, String)> {
    if let Some(p) = find_pair(name) {
        return Some((p.src.clone(), p.tgt.clone()));
    }
    if name.len() == 4 && name.is_ascii() {
        let (a, b) = name.split_at(2);
        if a == "en" || b == "en" {
            return Some((a.to_string(), b.to_string()));
        }
    }
    None
}

/// Does the directory hold exactly the manifest files (by `SOURCE`)?
fn matches_manifest(dir: &Path, pair: &ModelPair) -> bool {
    let Ok(source) = std::fs::read_to_string(dir.join(SOURCE_FILE)) else {
        return false;
    };
    pair.files
        .iter()
        .all(|f| source.contains(&format!("{}  sha256 {}", f.name, f.sha256)))
}

/// Models present under `root`, sorted by pair id. Staging leftovers (hidden
/// directories) and incomplete directories are skipped.
pub fn installed(root: &Path) -> Vec<InstalledModel> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !valid_pair_id(&name) || !entry.path().is_dir() {
            continue;
        }
        let Some((src, tgt)) = split_pair(&name) else {
            continue;
        };
        let dir = entry.path();
        if model_files_in(&dir.to_string_lossy(), &src, &tgt, &is_file).is_none() {
            continue;
        }
        let bytes = std::fs::read_dir(&dir)
            .map(|it| {
                it.flatten()
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum()
            })
            .unwrap_or(0);
        let current = find_pair(&name).is_some_and(|p| matches_manifest(&dir, p));
        out.push(InstalledModel {
            pair: name,
            src,
            tgt,
            dir,
            bytes,
            current,
        });
    }
    out.sort_by(|a, b| a.pair.cmp(&b.pair));
    out
}

/// A manifest pair offered for download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub pair: &'static ModelPair,
    pub download_bytes: u64,
    pub disk_bytes: u64,
    /// Already present and current under the root.
    pub installed: bool,
}

/// Every manifest pair with its sizes and whether it is already here.
pub fn available(root: &Path) -> Vec<Offer> {
    let here = installed(root);
    manifest()
        .pairs
        .iter()
        .map(|p| Offer {
            pair: p,
            download_bytes: p.download_bytes(),
            disk_bytes: p.disk_bytes(),
            installed: here.iter().any(|m| m.pair == p.name() && m.current),
        })
        .collect()
}

/// The model to download so that text in `lang` can be translated (its X→en
/// leg), or `None`: English, a language without a model, or the model is
/// already in `root` or found by `already_present` (package, development dir).
pub fn needs_download(
    root: &Path,
    lang: &str,
    already_present: &dyn Fn(&str, &str) -> bool,
) -> Option<&'static ModelPair> {
    let lang = lang.trim().to_lowercase();
    if lang.is_empty() || lang == "en" {
        return None;
    }
    let pair = manifest()
        .pairs
        .iter()
        .find(|p| p.src == lang && p.tgt == "en")?;
    let dir = root.join(pair.name());
    if model_files_in(&dir.to_string_lossy(), &pair.src, &pair.tgt, &is_file).is_some() {
        return None;
    }
    if already_present(&pair.src, &pair.tgt) {
        return None;
    }
    Some(pair)
}

/// [`needs_download`] on the live machine.
pub fn needs_download_live(lang: &str) -> Option<&'static ModelPair> {
    needs_download(&models_root_live(), lang, &|s, t| {
        crate::translator_engine::pick_model_live(s, t).is_some()
    })
}

/// Delete a downloaded pair. The directory is first renamed away (it vanishes
/// at once for every reader), then removed. A missing pair is not an error.
pub fn remove(root: &Path, pair: &str) -> std::io::Result<()> {
    if !valid_pair_id(pair) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "bad model pair id",
        ));
    }
    let dir = root.join(pair);
    if !dir.is_dir() {
        return Ok(());
    }
    let doomed = root.join(format!(".{pair}.removing-{}", unique()));
    std::fs::rename(&dir, &doomed)?;
    crate::log_info!("translate", "removed downloaded model {pair}");
    std::fs::remove_dir_all(&doomed)
}

// ============================================================================
// Download
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    /// The manifest has no such pair.
    UnknownPair(String),
    /// The server could not be reached or answered with an error.
    Network(NetError),
    Cancelled,
    /// Wrong size or sha256 after unpacking, or a broken archive.
    Corrupt {
        file: String,
    },
    /// Writing to disk failed.
    Io(String),
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DownloadError::UnknownPair(p) => write!(f, "no model {p} in the manifest"),
            DownloadError::Network(e) => write!(f, "network: {e}"),
            DownloadError::Cancelled => write!(f, "cancelled"),
            DownloadError::Corrupt { file } => write!(f, "{file}: size or sha256 mismatch"),
            DownloadError::Io(e) => write!(f, "disk: {e}"),
        }
    }
}

impl std::error::Error for DownloadError {}

impl DownloadError {
    /// Wording for the person, in the interface language.
    pub fn human(&self) -> String {
        match self {
            DownloadError::UnknownPair(_) => tr("There is no translation model for this language"),
            DownloadError::Network(NetError::Status { code, .. }) => trf(
                // TRANSLATORS: %1 is an HTTP status code (404, 503…).
                "The Mozilla server returned error %1 — the translation model is not available right now",
                &[code],
            ),
            DownloadError::Network(NetError::Transport { .. }) => {
                tr("Couldn't reach the Mozilla server — check your internet connection")
            }
            DownloadError::Cancelled => tr("The download was cancelled"),
            DownloadError::Corrupt { .. } => {
                tr("The downloaded translation model is damaged — try again later")
            }
            // TRANSLATORS: %1 is the system's error text.
            DownloadError::Io(e) => trf("Couldn't save the translation model: %1", &[e]),
        }
    }
}

fn io_err(e: std::io::Error) -> DownloadError {
    DownloadError::Io(e.to_string())
}

/// pid + time: unique among processes and among calls of one process.
fn unique() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

/// Network body as `Read`; remembers WHY a read failed (network or cancel),
/// which `io::Error` would otherwise flatten.
struct NetBody<'a> {
    net: &'a mut dyn NetIo,
    cancel: &'a CancelToken,
    failure: &'a RefCell<Option<DownloadError>>,
    pending: Vec<u8>,
    pos: usize,
    received: &'a mut u64,
    progress: &'a mut dyn FnMut(u64),
}

impl Read for NetBody<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            *self.failure.borrow_mut() = Some(DownloadError::Cancelled);
            return Err(std::io::Error::other("cancelled"));
        }
        if self.pos >= self.pending.len() {
            match self.net.read(CHUNK) {
                Ok(chunk) if chunk.is_empty() => return Ok(0),
                Ok(chunk) => {
                    *self.received += chunk.len() as u64;
                    (self.progress)(*self.received);
                    self.pending = chunk;
                    self.pos = 0;
                }
                Err(e) => {
                    let why = if self.cancel.is_cancelled() {
                        DownloadError::Cancelled
                    } else {
                        DownloadError::Network(e)
                    };
                    *self.failure.borrow_mut() = Some(why);
                    return Err(std::io::Error::other("network"));
                }
            }
        }
        let n = out.len().min(self.pending.len() - self.pos);
        out[..n].copy_from_slice(&self.pending[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// One file from one address into `dest`: stream, unpack (if `gz`), count,
/// hash, sync. `received` counts transferred bytes across the whole download.
#[allow(clippy::too_many_arguments)]
fn fetch_one(
    net: &mut dyn NetIo,
    url: &str,
    gz: bool,
    file: &ModelFile,
    dest: &Path,
    cancel: &CancelToken,
    received: &mut u64,
    progress: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    if cancel.is_cancelled() {
        return Err(DownloadError::Cancelled);
    }
    net.open(url, USER_AGENT, TIMEOUT_SECS).map_err(|e| {
        if cancel.is_cancelled() {
            DownloadError::Cancelled
        } else {
            DownloadError::Network(e)
        }
    })?;
    let failure = RefCell::new(None);
    let outcome = (|| {
        let mut out = std::fs::File::create(dest).map_err(io_err)?;
        let body = NetBody {
            net: &mut *net,
            cancel,
            failure: &failure,
            pending: Vec::new(),
            pos: 0,
            received,
            progress,
        };
        let reader: Box<dyn Read + '_> = if gz {
            Box::new(flate2::read::GzDecoder::new(body))
        } else {
            Box::new(body)
        };
        // One byte over the expected size is enough to call it corrupt, and
        // it caps what a bad archive can unpack to.
        let mut reader = reader.take(file.size + 1);
        let mut hasher = Sha256::new();
        let mut total = 0u64;
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => {
                    return Err(failure
                        .borrow_mut()
                        .take()
                        .unwrap_or(DownloadError::Corrupt {
                            file: file.name.clone(),
                        }))
                }
            };
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(io_err)?;
            total += n as u64;
        }
        if total != file.size || hex(&hasher.finalize()) != file.sha256 {
            return Err(DownloadError::Corrupt {
                file: file.name.clone(),
            });
        }
        out.sync_all().map_err(io_err)
    })();
    net.close();
    outcome
}

/// Clean staging/removal leftovers of `pair` whose process is gone.
fn sweep_leftovers(root: &Path, pair: &str) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(rest) = name.strip_prefix(&format!(".{pair}.")) else {
            continue;
        };
        let Some((_, tail)) = rest.split_once('-') else {
            continue;
        };
        let pid = tail.split('-').next().unwrap_or("");
        if !pid.is_empty() && !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn source_note(pair: &ModelPair, used: &[String]) -> String {
    let mut s = format!(
        "Firefox Translations model by Mozilla (https://github.com/mozilla/translations)\n\
         License: MPL-2.0 (unmodified model files)\n\
         Pair: {}-{} ({})\n\
         Downloaded by {USER_AGENT}\n\n",
        pair.src, pair.tgt, pair.architecture
    );
    for (f, url) in pair.files.iter().zip(used) {
        s.push_str(&format!("{}  sha256 {}  {url}\n", f.name, f.sha256));
    }
    s
}

/// Download `pair` into `root/<pair>`, replacing an older copy atomically.
///
/// `progress(done, total)` — transferred bytes; `total` grows if a file has
/// to come from the uncompressed fallback. Pass the same `cancel` token to the
/// transport (`UreqNet::with_cancel`) so a blocked read is cut too.
pub fn download(
    root: &Path,
    pair: &ModelPair,
    net: &mut dyn NetIo,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, DownloadError> {
    let name = pair.name();
    if !valid_pair_id(&name) || pair.files.is_empty() {
        return Err(DownloadError::UnknownPair(name));
    }
    std::fs::create_dir_all(root).map_err(io_err)?;
    sweep_leftovers(root, &name);
    let staging = root.join(format!(".{name}.partial-{}", unique()));
    std::fs::create_dir(&staging).map_err(io_err)?;
    crate::log_info!(
        "translate",
        "downloading model {name} ({} bytes)",
        pair.download_bytes()
    );
    let result = fill_staging(&staging, pair, net, cancel, progress)
        .and_then(|()| install_staged(root, &name, &staging));
    match &result {
        Ok(dir) => crate::log_info!("translate", "model {name} installed in {}", dir.display()),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            crate::log_warn!("translate", "model {name} download failed: {e}");
        }
    }
    result
}

fn fill_staging(
    staging: &Path,
    pair: &ModelPair,
    net: &mut dyn NetIo,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), DownloadError> {
    let mut total = pair.download_bytes();
    let mut received = 0u64;
    let mut used = Vec::new();
    for file in &pair.files {
        if file.name.contains('/') || file.name.starts_with('.') {
            return Err(DownloadError::Corrupt {
                file: file.name.clone(),
            });
        }
        let dest = staging.join(&file.name);
        let before = received;
        let t = total;
        let first = fetch_one(
            net,
            &file.url,
            true,
            file,
            &dest,
            cancel,
            &mut received,
            &mut |d| progress(d, t),
        );
        match first {
            Ok(()) => used.push(file.url.clone()),
            // Moved or damaged at the primary address: one try at the fallback.
            // An unreachable network or a cancel is not retried.
            Err(
                e @ (DownloadError::Network(NetError::Status { .. })
                | DownloadError::Corrupt { .. }),
            ) => {
                let Some(fallback) = file.fallback.as_deref() else {
                    return Err(e);
                };
                crate::log_warn!(
                    "translate",
                    "{}: {e}; trying the fallback address",
                    file.name
                );
                received = before;
                total = total - file.gz_size + file.size;
                let t = total;
                fetch_one(
                    net,
                    fallback,
                    false,
                    file,
                    &dest,
                    cancel,
                    &mut received,
                    &mut |d| progress(d, t),
                )?;
                used.push(fallback.to_string());
            }
            Err(e) => return Err(e),
        }
    }
    std::fs::write(staging.join(SOURCE_FILE), source_note(pair, &used)).map_err(io_err)?;
    progress(received, received.max(total));
    Ok(())
}

/// Rename the verified staging directory into place; an older copy is moved
/// aside first and put back if the swap fails.
fn install_staged(root: &Path, name: &str, staging: &Path) -> Result<PathBuf, DownloadError> {
    let target = root.join(name);
    if target.exists() {
        let old = root.join(format!(".{name}.old-{}", unique()));
        std::fs::rename(&target, &old).map_err(io_err)?;
        if let Err(e) = std::fs::rename(staging, &target) {
            let _ = std::fs::rename(&old, &target);
            return Err(io_err(e));
        }
        let _ = std::fs::remove_dir_all(&old);
    } else {
        std::fs::rename(staging, &target).map_err(io_err)?;
    }
    if let Ok(dir) = std::fs::File::open(root) {
        let _ = dir.sync_all();
    }
    Ok(target)
}

/// [`download`] of a manifest pair on the live machine (network, user root).
pub fn download_live(
    pair: &str,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, DownloadError> {
    let entry = find_pair(pair).ok_or_else(|| DownloadError::UnknownPair(pair.to_string()))?;
    let mut net = crate::net::UreqNet::new().with_cancel(cancel.clone());
    download(&models_root_live(), entry, &mut net, cancel, progress)
}
