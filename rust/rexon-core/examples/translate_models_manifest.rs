//! Regenerates `data/translate-models.json` — the embedded manifest of the
//! translation models Rexon downloads on request (`translator_models`).
//!
//!   translate_models_manifest <out.json> [<lang>…]
//!
//!   translate_models_manifest --verify <pair>
//!
//! Without languages the set already in `<out.json>` is kept. Run it through
//! `scripts/translate-models-update`, review the diff, commit. `--verify`
//! downloads one embedded pair (`pten`) the way Rexon does, into
//! `$XDG_DATA_HOME/rexon/translate` — point XDG_DATA_HOME at a scratch
//! directory.
//!
//! Sources: the Mozilla model registry (`db/models.json`) gives the GCS paths
//! and the model hash; the vocabulary hash is computed here from the archive
//! itself (the registry has none); the uncompressed fallback comes from the
//! Firefox Remote Settings collection `translations-models`, taken only when
//! its file has exactly the same sha256.

use std::io::Read;

use rexon_core::net::{NetIo, UreqNet};
use rexon_core::translator_models::{self as tm, Manifest, ModelFile, ModelPair};
use serde_json::Value;
use sha2::{Digest, Sha256};

const REMOTE_SETTINGS_V1: &str =
    "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/translations-models/records";
const CDN_ROOT: &str = "https://firefox-settings-attachments.cdn.mozilla.net";
const TIMEOUT: u64 = 60;

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next();
    if first.as_deref() == Some("--verify") {
        verify(&args.next().unwrap_or_default());
        return;
    }
    let Some(out) = first else {
        eprintln!("usage: translate_models_manifest <out.json> [<lang>…]");
        std::process::exit(2);
    };
    let mut langs: Vec<String> = args.collect();
    if langs.is_empty() {
        let old = std::fs::read_to_string(&out).unwrap_or_default();
        langs = tm::parse_manifest(&old)
            .map(|m| m.pairs.into_iter().map(|p| p.src).collect())
            .unwrap_or_default();
    }
    if langs.is_empty() {
        eprintln!("no languages given and none in {out}");
        std::process::exit(2);
    }
    match build(&langs) {
        Ok(manifest) => {
            let text = serde_json::to_string_pretty(&manifest).expect("serialize") + "\n";
            std::fs::write(&out, text).unwrap_or_else(|e| panic!("write {out}: {e}"));
            println!("{out}: {} pairs", manifest.pairs.len());
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

fn verify(pair: &str) {
    let cancel = rexon_core::net::CancelToken::new();
    let mut last = 0;
    let result = tm::download_live(pair, &cancel, &mut |done, total| {
        let pct = done * 100 / total.max(1);
        if pct >= last + 10 {
            last = pct;
            eprintln!("{pct}% ({done}/{total})");
        }
    });
    match result {
        Ok(dir) => println!("ok: {}", dir.display()),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

fn get(net: &mut UreqNet, url: &str) -> Result<Vec<u8>, String> {
    net.get(url, tm::USER_AGENT, TIMEOUT)
        .map_err(|e| format!("{url}: {e}"))
}

fn build(langs: &[String]) -> Result<Manifest, String> {
    let mut net = UreqNet::new();
    let registry: Value = serde_json::from_slice(&get(&mut net, tm::REGISTRY_URL)?)
        .map_err(|e| format!("models.json: {e}"))?;
    let rs: Value = serde_json::from_slice(&get(&mut net, REMOTE_SETTINGS_V1)?)
        .map_err(|e| format!("remote settings: {e}"))?;
    let base = registry["baseUrl"]
        .as_str()
        .ok_or("models.json: no baseUrl")?;
    let mut pairs = Vec::new();
    for src in langs {
        pairs.push(pair(&mut net, &registry, &rs, base, src)?);
    }
    Ok(Manifest {
        generated: registry["generated"].as_str().unwrap_or("").to_string(),
        registry: tm::REGISTRY_URL.to_string(),
        license: "MPL-2.0".to_string(),
        pairs,
    })
}

/// The desktop release of `<src>-en`: "Release Desktop" wins over "Release";
/// Android builds, nightlies and unreleased runs are never taken.
fn pick<'a>(registry: &'a Value, key: &str) -> Result<&'a Value, String> {
    let entries = registry["models"][key]
        .as_array()
        .ok_or(format!("{key}: not in the registry"))?;
    for status in ["Release Desktop", "Release"] {
        let found: Vec<&Value> = entries
            .iter()
            .filter(|e| e["releaseStatus"].as_str() == Some(status))
            .collect();
        match found.len() {
            0 => continue,
            1 => return Ok(found[0]),
            n => return Err(format!("{key}: {n} entries with status {status}")),
        }
    }
    Err(format!("{key}: no desktop release"))
}

fn pair(
    net: &mut UreqNet,
    registry: &Value,
    rs: &Value,
    base: &str,
    src: &str,
) -> Result<ModelPair, String> {
    let key = format!("{src}-en");
    let entry = pick(registry, &key)?;
    let files = &entry["files"];
    let kinds: &[&str] = if files.get("vocab").is_some() {
        &["model", "vocab"]
    } else {
        &["model", "srcVocab", "trgVocab"]
    };
    let mut out = Vec::new();
    for kind in kinds {
        let f = &files[*kind];
        let path = f["path"].as_str().ok_or(format!("{key}: no {kind} path"))?;
        let url = format!("{base}/{path}");
        let name = path
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim_end_matches(".gz")
            .to_string();
        // The archive is read whole only for the vocabulary (under 1 MB): the
        // registry carries no hash for it. For the model the registry hash is
        // trusted and only the archive length is asked for.
        let (sha256, size, gz_size) = if *kind == "model" {
            let total = net
                .open(&url, tm::USER_AGENT, TIMEOUT)
                .map_err(|e| format!("{url}: {e}"))?;
            net.close();
            let sha = f["uncompressedHash"]
                .as_str()
                .ok_or(format!("{key}: no model hash"))?;
            let size = f["uncompressedSize"]
                .as_u64()
                .ok_or(format!("{key}: no model size"))?;
            (sha.to_string(), size, u64::try_from(total).unwrap_or(0))
        } else {
            let gz = get(net, &url)?;
            let mut raw = Vec::new();
            flate2::read::GzDecoder::new(gz.as_slice())
                .read_to_end(&mut raw)
                .map_err(|e| format!("{url}: {e}"))?;
            (
                hex(&Sha256::digest(&raw)),
                raw.len() as u64,
                gz.len() as u64,
            )
        };
        if gz_size == 0 {
            return Err(format!("{url}: no Content-Length"));
        }
        out.push(ModelFile {
            fallback: fallback(rs, &name, &sha256),
            name,
            url,
            sha256,
            size,
            gz_size,
        });
    }
    Ok(ModelPair {
        src: src.to_string(),
        tgt: "en".to_string(),
        architecture: entry["architecture"].as_str().unwrap_or("").to_string(),
        files: out,
    })
}

/// An uncompressed copy of the same file in Remote Settings, if there is one.
fn fallback(rs: &Value, name: &str, sha256: &str) -> Option<String> {
    rs["data"].as_array()?.iter().find_map(|r| {
        let same = r["name"].as_str() == Some(name)
            && r["attachment"]["hash"].as_str() == Some(sha256)
            && !r["filter_expression"]
                .as_str()
                .unwrap_or("")
                .contains("Android");
        let location = r["attachment"]["location"].as_str()?;
        same.then(|| format!("{CDN_ROOT}/{location}"))
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
