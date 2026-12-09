use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{OnceLock, RwLock},
};

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static ACTIVE: RwLock<BTreeMap<String, Slot>> = RwLock::new(BTreeMap::new());
const MAX_PACKAGE: u64 = 96 * 1024;
const MAX_STATE: u64 = 4 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    manifest: String,
    signature: String,
}
#[derive(Clone, Serialize, Deserialize, Default)]
struct Record {
    current: Option<Envelope>,
    previous: Option<Envelope>,
    extensions: Vec<String>,
}
type State = BTreeMap<String, Record>;
struct Slot {
    extensions: Vec<String>,
    current: Option<Manifest>,
    rollback: bool,
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = crate::external::open_regular(path)?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("Format package exceeds size limit"));
    }
    Ok(bytes)
}
fn verify(e: &Envelope) -> io::Result<Manifest> {
    let m: Manifest = serde_json::from_str(&e.manifest).map_err(invalid)?;
    if !SUPPORTED
        || e.signature.len() > 96 * 1024
        || e.signature.len() % 2 != 0
        || !e.signature.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return Err(invalid("Invalid format package signature"));
    }
    let sig = (0..e.signature.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&e.signature[i..i + 2], 16).map_err(invalid))
        .collect::<io::Result<Vec<_>>>()?;
    let dir = tempfile::tempdir()?;
    let manifest = dir.path().join("manifest");
    let signature = dir.path().join("signature");
    fs::write(&manifest, e.manifest.as_bytes())?;
    fs::write(&signature, sig)?;
    // The detached code signature binds the exact bytes parsed above. Only
    // Titora's Developer ID Application signer can authorize format packages.
    let requirement = "=anchor apple generic and certificate leaf[subject.OU] = \"3X5DVPNRS7\" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists";
    let status = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--detached"])
        .arg(signature)
        .args(["-R", requirement])
        .arg(manifest)
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            crate::ui_format!("插件签名验证失败", "Plugin signature verification failed"),
        ));
    }
    validate(&m)?;
    Ok(m)
}

fn load(root: &Path) -> io::Result<State> {
    match read(&root.join("registry-v1.json"), MAX_STATE) {
        Ok(data) => serde_json::from_slice(&data).map_err(invalid),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(State::new()),
        Err(e) => Err(e),
    }
}

fn activate(state: &State) -> (BTreeMap<String, Slot>, Vec<String>) {
    let mut result = BTreeMap::new();
    let mut errors = Vec::new();
    let mut claimed = BTreeSet::new();
    for (id, r) in state {
        let slot = (|| -> io::Result<Slot> {
            let current = r.current.as_ref().map(verify).transpose()?;
            if current
                .as_ref()
                .is_some_and(|m| &m.id != id || m.extensions != r.extensions)
            {
                return Err(invalid("Inconsistent format registry"));
            }
            let mut local = BTreeSet::new();
            for ext in &r.extensions {
                if !local.insert(ext)
                    || claimed.contains(ext)
                    || crate::formats::FORMATS
                        .iter()
                        .any(|f| f.extensions.contains(&ext.as_str()))
                {
                    return Err(invalid(crate::ui_format!(
                        "文件扩展名已被注册：{ext}",
                        "File extension is already registered: {ext}"
                    )));
                }
            }
            Ok(Slot {
                extensions: r.extensions.clone(),
                current,
                rollback: r.previous.is_some(),
            })
        })();
        match slot {
            Ok(slot) => {
                claimed.extend(slot.extensions.iter().cloned());
                result.insert(id.clone(), slot);
            }
            Err(err) => errors.push(format!("{id}: {err}")),
        }
    }
    (result, errors)
}
fn resolve(state: &State) -> io::Result<BTreeMap<String, Slot>> {
    let (active, errors) = activate(state);
    if errors.is_empty() {
        Ok(active)
    } else {
        Err(invalid(errors.join("\n")))
    }
}

// Serialize in-process refreshes with state publication. The OS lock separately
// protects writers in different Titora processes.
static SEEN: std::sync::Mutex<Option<(std::time::SystemTime, u64, u64)>> =
    std::sync::Mutex::new(None);
fn stamp(root: &Path) -> io::Result<Option<(std::time::SystemTime, u64, u64)>> {
    match fs::metadata(root.join("registry-v1.json")) {
        Ok(m) => {
            #[cfg(unix)]
            let inode = std::os::unix::fs::MetadataExt::ino(&m);
            #[cfg(not(unix))]
            let inode = 0;
            Ok(Some((m.modified()?, m.len(), inode)))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn refresh() -> io::Result<bool> {
    let Some(root) = ROOT.get() else {
        return Ok(false);
    };
    let mut seen = SEEN.lock().unwrap();
    let next = stamp(root)?;
    if next == *seen {
        return Ok(false);
    }
    let loaded = load(root);
    *seen = next;
    let (active, errors) = match loaded {
        Ok(state) => activate(&state),
        Err(err) => (BTreeMap::new(), vec![err.to_string()]),
    };
    *ACTIVE.write().unwrap() = active;
    if errors.is_empty() {
        Ok(true)
    } else {
        Err(invalid(errors.join("\n")))
    }
}
pub fn configure(data: &Path) -> io::Result<()> {
    if !SUPPORTED {
        return Ok(());
    }
    ROOT.get_or_init(|| data.join("format-plugins"));
    refresh().map(|_| ())
}
pub fn installed() -> Vec<(Manifest, bool)> {
    ACTIVE
        .read()
        .unwrap()
        .values()
        .filter_map(|s| Some((s.current.clone()?, s.rollback)))
        .collect()
}
pub(super) fn lookup(path: &Path) -> Option<(String, Option<Manifest>)> {
    let ext = path.extension()?.to_str()?;
    ACTIVE
        .read()
        .unwrap()
        .iter()
        .find(|(_, s)| s.extensions.iter().any(|e| ext.eq_ignore_ascii_case(e)))
        .map(|(id, s)| (id.clone(), s.current.clone()))
}

pub enum Change {
    Install(PathBuf),
    Rollback(String),
    Remove(String),
}
pub fn change(action: Change) -> io::Result<()> {
    let root = ROOT
        .get()
        .ok_or_else(|| io::Error::other("Format plugin host is unavailable"))?;
    fs::create_dir_all(root)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("registry.lock"))?;
    lock.lock()?;
    let mut seen = SEEN.lock().unwrap();
    let mut state = load(root)?;
    match action {
        Change::Install(path) => {
            let envelope: Envelope =
                serde_json::from_slice(&read(&path, MAX_PACKAGE)?).map_err(invalid)?;
            let manifest = verify(&envelope)?;
            let slot = state.entry(manifest.id.clone()).or_default();
            if let Some(current) = &slot.current {
                let previous = verify(current)?;
                if previous.version == manifest.version && current.manifest == envelope.manifest {
                    *ACTIVE.write().unwrap() = resolve(&state)?;
                    return Ok(());
                }
                if previous.version >= manifest.version {
                    return Err(invalid(crate::ui_format!(
                        "请选择更新的版本，或使用回滚",
                        "Select a newer version or use Rollback"
                    )));
                }
            }
            if !slot.extensions.is_empty() && slot.extensions != manifest.extensions {
                return Err(invalid(
                    "Changing registered extensions requires a new plugin ID",
                ));
            }
            slot.extensions = manifest.extensions;
            slot.previous = slot.current.replace(envelope);
        }
        Change::Remove(id) | Change::Rollback(id)
            if !state.get(&id).is_some_and(|s| s.current.is_some()) =>
        {
            return Err(invalid("Plugin is not installed"));
        }
        Change::Remove(id) => {
            let slot = state.get_mut(&id).unwrap();
            slot.current = None;
            slot.previous = None;
        }
        Change::Rollback(id) => {
            let slot = state.get_mut(&id).unwrap();
            slot.current = Some(
                slot.previous
                    .take()
                    .ok_or_else(|| invalid("No previous version"))?,
            );
        }
    }
    let active = resolve(&state)?;
    let bytes = serde_json::to_vec(&state)?;
    if bytes.len() as u64 > MAX_STATE {
        return Err(invalid("Format registry is full"));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(root.join("registry-v1.json"))?;
    *ACTIVE.write().unwrap() = active;
    *seen = stamp(root)?;
    File::open(root)?.sync_all()
}
