use super::{Control, Event, emit};
use ring::digest::{Context, SHA256};
use std::io::{Read, Write};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub const VERSION: &str = "gigaam-v4-rnnt-1.0.2";
pub const MODEL_ID: &str = "gigaam_v4_rnnt";
const EXE_HASH: &str = "f74e02e39a3cd6f5a09957416b4eeab360d00f31586e8e8f6bf7751d18b65ea0";
const EXE_SIZE: u64 = 115913728;
const PACKAGE_REV: &str = "2d12c4dc8b26ffd34e8654397f697d41cd1985ed";
#[derive(Clone, Copy)]
struct Asset {
    name: &'static str,
    url: &'static str,
    size: u64,
    digest: &'static str,
}
const PACKAGE: Asset = Asset {
    name: "gigaam-v3_v1.0.2_win_x86_64.zip",
    url: "https://github.com/Atm4x/Vendor-for-burn/releases/download/native-workers-v1.0.0/gigaam-v3_v1.0.2_win_x86_64.zip",
    size: 37987205,
    digest: "99dad63ac335fc4eaa783765c4c141dccb74c491532430d079a9d39b01187e73",
};
const MODELS: [Asset; 3] = [
    Asset {
        name: "v4_rnnt.ckpt",
        url: "https://cdn.chatwm.opensmodel.sberdevices.ru/GigaAM/v4_rnnt.ckpt",
        size: 486368170,
        digest: "3b44d3f09af3619e5a36efa86debc2807158e077457d41f683b9155ca7bd5f19",
    },
    Asset {
        name: "v4_rnnt_raw_tokenizer.model",
        url: "https://cdn.chatwm.opensmodel.sberdevices.ru/GigaAM/v4_rnnt_raw_tokenizer.model",
        size: 15374,
        digest: "dcbe2598d1b374065091832970593a06065d498a43fbb1787de73e180d0556bc",
    },
    Asset {
        name: "v4_rnnt_e2e_tokenizer.model",
        url: "https://cdn.chatwm.opensmodel.sberdevices.ru/GigaAM/v4_rnnt_e2e_tokenizer.model",
        size: 14686,
        digest: "f547bcb38e071694ef1ddb25d9d40c86b4ab88cd0b16ab9fd52f27dd52c48e39",
    },
];
pub const DOWNLOAD_BYTES: u64 = PACKAGE.size + MODELS[0].size + MODELS[1].size + MODELS[2].size;

pub fn root() -> Option<PathBuf> {
    crate::desktop_preferences::default_file()?
        .parent()
        .map(|p| p.join("speech-models"))
}
pub fn installed_hint(root: &Path) -> bool {
    let dir = root.join(VERSION);
    regular_size(&dir.join("gigaam-rs.exe"), EXE_SIZE)
        && MODELS
            .iter()
            .all(|a| regular_size(&dir.join(a.name), a.size))
}
fn regular_size(p: &Path, n: u64) -> bool {
    std::fs::symlink_metadata(p)
        .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink() && m.len() == n)
}
pub(super) fn digest_hex(data: &[u8]) -> String {
    ring::digest::digest(&SHA256, data)
        .as_ref()
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect()
}
fn finish_hash(ctx: Context) -> String {
    ctx.finish()
        .as_ref()
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect()
}
fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn verify(path: &Path, size: u64, hash: &str, ctl: &Control) -> Result<(), String> {
    if !regular_size(path, size) {
        return Err(format!(
            "Missing or invalid file: {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    let mut f = std::fs::File::open(path).map_err(fail)?;
    let mut ctx = Context::new(&SHA256);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        ctl.check(false)?;
        let n = f.read(&mut buf).map_err(fail)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    if finish_hash(ctx) != hash {
        return Err(format!(
            "SHA-256 mismatch: {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    Ok(())
}
pub struct Installed {
    pub dir: PathBuf,
}
impl Installed {
    pub fn checked(root: &Path, ctl: &Control) -> Result<Self, String> {
        let base = std::fs::canonicalize(root).map_err(fail)?;
        let dir = std::fs::canonicalize(base.join(VERSION)).map_err(fail)?;
        if dir.parent() != Some(base.as_path()) {
            return Err("Speech installation escapes its directory".into());
        }
        let checked = Self { dir };
        verify(&checked.dir.join("gigaam-rs.exe"), EXE_SIZE, EXE_HASH, ctl)?;
        for a in MODELS {
            verify(&checked.dir.join(a.name), a.size, a.digest, ctl)?;
        }
        Ok(checked)
    }
}
/// Every install uses a fresh directory, publishes only after all pinned files
/// have passed size/digest checks, and removes only its own temporary directory.
struct Stage {
    base: PathBuf,
    path: PathBuf,
}
impl Stage {
    fn new(base: &Path, prefix: &str) -> Result<Self, String> {
        let base = std::fs::canonicalize(base).map_err(fail)?;
        let path = base.join(format!("{prefix}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&path).map_err(fail)?;
        Ok(Self { base, path })
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if self.path.parent() == Some(self.base.as_path())
            && std::fs::canonicalize(&self.path).is_ok_and(|p| p == self.path)
        {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}
#[derive(Clone)]
pub enum Source {
    Remote,
    #[cfg(test)]
    Fixture(PathBuf),
}
pub async fn install(
    root: &Path,
    source: Source,
    ctl: &Control,
    events: &std::sync::mpsc::Sender<Event>,
) -> Result<Installed, String> {
    ctl.check(false)?;
    std::fs::create_dir_all(root).map_err(fail)?;
    if installed_hint(root)
        && let Ok(valid) = Installed::checked(root, ctl)
    {
        return Ok(valid);
    }
    ctl.check(false)?;
    let stage = Stage::new(root, "install")?;
    let client = download_client()?;
    let mut done = 0;
    for asset in std::iter::once(PACKAGE).chain(MODELS) {
        transfer(&client, &source, asset, &stage.path, done, ctl, events).await?;
        done += asset.size;
    }
    ctl.check(false)?;
    emit(events, Event::Verifying);
    extract_package(&stage.path, ctl)?;
    // The pinned archive is only needed during preparation. Model files and
    // the executable are checked again before the first worker launch.
    std::fs::remove_file(stage.path.join(PACKAGE.name)).map_err(fail)?;
    ctl.check(false)?;
    let destination = stage.base.join(VERSION);
    let mut old = None;
    if destination.exists() {
        if std::fs::canonicalize(&destination).ok().as_ref() != Some(&destination) {
            return Err("Speech installation is redirected".into());
        }
        let backup = stage
            .base
            .join(format!("old-{}", uuid::Uuid::new_v4().simple()));
        std::fs::rename(&destination, &backup).map_err(fail)?;
        old = Some(backup);
    }
    if let Err(e) = std::fs::rename(&stage.path, &destination) {
        if let Some(old) = old {
            let _ = std::fs::rename(old, &destination);
        }
        return Err(fail(e));
    }
    if let Some(path) = old {
        drop(Stage {
            base: stage.base.clone(),
            path,
        });
    }
    Ok(Installed { dir: destination })
}
async fn transfer(
    client: &reqwest::Client,
    source: &Source,
    a: Asset,
    dir: &Path,
    done: u64,
    ctl: &Control,
    events: &std::sync::mpsc::Sender<Event>,
) -> Result<(), String> {
    ctl.check(false)?;
    let mut out = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(dir.join(a.name))
        .map_err(fail)?;
    let mut ctx = Context::new(&SHA256);
    let mut count = 0u64;
    let mut last = std::time::Instant::now();
    emit(
        events,
        Event::Download {
            file: a.name,
            done,
            total: DOWNLOAD_BYTES,
        },
    );
    let mut write = |bytes: &[u8]| -> Result<(), String> {
        ctl.check(false)?;
        count = count
            .checked_add(bytes.len() as u64)
            .ok_or("Download size overflow")?;
        if count > a.size {
            return Err(format!("Download exceeds expected size: {}", a.name));
        }
        out.write_all(bytes).map_err(fail)?;
        ctx.update(bytes);
        if last.elapsed() >= Duration::from_millis(100) || count == a.size {
            emit(
                events,
                Event::Download {
                    file: a.name,
                    done: done + count,
                    total: DOWNLOAD_BYTES,
                },
            );
            last = std::time::Instant::now();
        }
        Ok(())
    };
    match source {
        Source::Remote => {
            let mut r = ctl
                .wait(client.get(a.url).send(), false, Duration::from_secs(60))
                .await?
                .map_err(fail)?
                .error_for_status()
                .map_err(fail)?;
            if r.url().scheme() != "https" || r.content_length().is_some_and(|n| n != a.size) {
                return Err(format!("Unexpected download response: {}", a.name));
            }
            while let Some(bytes) = ctl
                .wait(r.chunk(), false, Duration::from_secs(40))
                .await?
                .map_err(fail)?
            {
                write(&bytes)?;
            }
        }
        #[cfg(test)]
        Source::Fixture(from) => {
            let mut f = std::fs::File::open(from.join(a.name)).map_err(fail)?;
            let mut b = vec![0u8; 256 * 1024];
            loop {
                let n = f.read(&mut b).map_err(fail)?;
                if n == 0 {
                    break;
                }
                write(&b[..n])?;
            }
        }
    }
    if count != a.size || finish_hash(ctx) != a.digest {
        return Err(format!("SHA-256 or size mismatch: {}", a.name));
    }
    out.sync_all().map_err(fail)?;
    Ok(())
}
fn extract_package(dir: &Path, ctl: &Control) -> Result<(), String> {
    let file = std::fs::File::open(dir.join(PACKAGE.name)).map_err(fail)?;
    let mut zip = zip::ZipArchive::new(file).map_err(fail)?;
    // Only named leaves from the exact digest-pinned release are materialized;
    // no archive paths or attributes can introduce links or overwrite files.
    for (name, limit) in [
        ("gigaam-rs.exe", EXE_SIZE),
        ("worker-package.json", 64 * 1024),
        ("install-plan.json", 64 * 1024),
        ("LICENSE", 64 * 1024),
        ("THIRD_PARTY_NOTICES.md", 64 * 1024),
    ] {
        let mut entry = zip.by_name(name).map_err(fail)?;
        if !entry.is_file() || entry.size() > limit {
            return Err(format!("Invalid archive member: {name}"));
        }
        let expected = entry.size();
        let mut count = 0u64;
        let mut out = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(dir.join(name))
            .map_err(fail)?;
        let mut buf = vec![0; 256 * 1024];
        loop {
            ctl.check(false)?;
            let n = entry.read(&mut buf).map_err(fail)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            if count > limit {
                return Err("Archive member exceeds expected size".into());
            }
            out.write_all(&buf[..n]).map_err(fail)?;
        }
        if count != expected {
            return Err("Truncated worker archive".into());
        }
        out.sync_all().map_err(fail)?;
    }
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("worker-package.json")).map_err(fail)?)
            .map_err(fail)?;
    if manifest["package_id"] != "gigaam-v3"
        || manifest["package_version"] != "1.0.2"
        || manifest["source_revision"] != PACKAGE_REV
        || manifest["worker_protocol"] != 1
        || manifest["executable"]["sha256"] != EXE_HASH
        || manifest["executable"]["size_bytes"] != EXE_SIZE
    {
        return Err("Unexpected worker manifest".into());
    }
    verify(&dir.join("gigaam-rs.exe"), EXE_SIZE, EXE_HASH, ctl)?;
    Ok(())
}
fn download_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 8 || attempt.url().scheme() != "https" {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(fail)
}
#[cfg(test)]
#[test]
#[ignore = "network check of the pinned published worker and tokenizer"]
fn real_published_download_checks_pins() {
    let root = std::env::current_dir().unwrap().join("target");
    let stage = Stage::new(&root, "speech-network-test").unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (tx, _) = std::sync::mpsc::channel();
    let ctl = Control::new();
    let client = download_client().unwrap();
    rt.block_on(async {
        for asset in [PACKAGE, MODELS[1]] {
            let start = std::time::Instant::now();
            transfer(&client, &Source::Remote, asset, &stage.path, 0, &ctl, &tx)
                .await
                .unwrap();
            eprintln!(
                "verified {} {} bytes in {:.2}s",
                asset.name,
                asset.size,
                start.elapsed().as_secs_f64()
            );
        }
    });
}
