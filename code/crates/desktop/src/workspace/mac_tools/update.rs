// Only public stable releases signed by Titora's Developer ID can replace the app.
use super::rename_exclusive;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

pub(super) const APP: &str = "/Applications/Titora.app";
const TEAM: &str = r#"anchor apple generic and certificate leaf[subject.OU] = "3X5DVPNRS7" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"#;
const MAX_SIZE: u64 = 350 << 20;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

pub(super) struct Update {
    pub version: String,
    pub size: u64,
    digest: String,
    name: String,
}

fn version(value: &str) -> io::Result<[u32; 3]> {
    let mut parts = value.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        let part = parts.next().unwrap_or_default();
        *n = part.parse().map_err(io::Error::other)?;
        if part != n.to_string() {
            return Err(io::Error::other("Invalid version"));
        }
    }
    if parts.next().is_some() {
        return Err(io::Error::other("Invalid version"));
    }
    Ok(numbers)
}

fn select(json: &[u8], current: &str) -> io::Result<Option<Update>> {
    let release: Release = serde_json::from_slice(json)?;
    if release.draft || release.prerelease {
        return Err(io::Error::other("Expected a stable release"));
    }
    let next = release
        .tag_name
        .strip_prefix('v')
        .ok_or_else(|| io::Error::other("Invalid tag"))?;
    if version(next)? <= version(current)? {
        return Ok(None);
    }
    let name = format!("Titora-{next}-macOS-arm64-signed.dmg");
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == name && (1..=MAX_SIZE).contains(&a.size))
        .ok_or_else(|| io::Error::other("Missing Apple Silicon DMG"))?;
    let digest = asset
        .digest
        .as_deref()
        .and_then(|v| v.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| io::Error::other("Missing SHA-256"))?;
    Ok(Some(Update {
        version: next.into(),
        size: asset.size,
        digest: digest.to_ascii_lowercase(),
        name,
    }))
}

fn run(cmd: &mut Command) -> io::Result<Vec<u8>> {
    let result = cmd.output()?;
    if !result.status.success() {
        return Err(io::Error::other(format!(
            "{} ({})",
            cmd.get_program().to_string_lossy(),
            result.status
        )));
    }
    Ok(result.stdout)
}

fn fetch(url: &str, target: &Path, bytes: u64, timeout: &str) -> io::Result<()> {
    run(Command::new("/usr/bin/curl")
        .args([
            "-q",
            "-fsSL",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "12",
            "--max-time",
            timeout,
            "--max-filesize",
            &bytes.to_string(),
            "--output",
        ])
        .arg(target)
        .arg(url))?;
    if target.metadata()?.len() > bytes {
        return Err(io::Error::other("Download too large"));
    }
    Ok(())
}

pub(super) fn latest() -> io::Result<Option<Update>> {
    let temp = TempDir::new()?;
    let json = temp.path().join("latest.json");
    fetch(
        "https://api.github.com/repos/grant-ge/titora/releases/latest",
        &json,
        2 << 20,
        "30",
    )?;
    select(&fs::read(json)?, env!("CARGO_PKG_VERSION"))
}

fn verify_app(app: &Path) -> io::Result<[u32; 3]> {
    if !app.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("Invalid application directory"));
    }
    run(Command::new("/usr/bin/codesign")
        .args([
            "--verify",
            "--strict",
            "--deep",
            &format!(r#"-R={TEAM} and identifier "local.docone.desktop""#),
        ])
        .arg(app))?;
    let data = run(Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :CFBundleShortVersionString"])
        .arg(app.join("Contents/Info.plist")))?;
    version(String::from_utf8_lossy(&data).trim())
}

fn identity(app: &Path) -> io::Result<(u64, u64)> {
    let meta = app.symlink_metadata()?;
    Ok((meta.dev(), meta.ino()))
}

pub(super) struct Staged {
    directory: TempDir,
    target: PathBuf,
    original: (u64, u64),
}

impl Staged {
    fn app(&self) -> PathBuf {
        self.directory.path().join("Titora.app")
    }

    pub fn replace(&self) -> io::Result<()> {
        if identity(&self.target)? != self.original {
            return Err(io::Error::other("Installation changed during download"));
        }
        self.swap()
    }

    // The old app stays in our private directory until relaunch has been queued.
    pub fn swap(&self) -> io::Result<()> {
        rename_exclusive(&self.app(), &self.target, libc::RENAME_SWAP)
    }
}

impl Update {
    pub fn download(self) -> io::Result<Staged> {
        let temp = TempDir::new()?;
        let dmg = temp.path().join(&self.name);
        let url = format!(
            "https://github.com/grant-ge/titora/releases/download/v{}/{}",
            self.version, self.name
        );
        fetch(&url, &dmg, self.size, "600")?;
        self.stage(&dmg, Path::new(APP))
    }

    fn stage(&self, dmg: &Path, target: &Path) -> io::Result<Staged> {
        use std::io::Read;
        let mut file = fs::File::open(dmg)?;
        let mut buffer = [0u8; 65536];
        let mut hasher = Sha256::new();
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
        }
        let digest: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if file.metadata()?.len() != self.size || digest != self.digest {
            return Err(io::Error::other("DMG checksum mismatch"));
        }
        run(Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", &format!("-R={TEAM}")])
            .arg(dmg))?;
        run(Command::new("/usr/sbin/spctl")
            .args([
                "--assess",
                "--type",
                "open",
                "--context",
                "context:primary-signature",
            ])
            .arg(dmg))?;
        let original = identity(target)?;
        let next = version(&self.version)?;
        if verify_app(target)? >= next {
            return Err(io::Error::other("Existing version is the same or newer"));
        }
        let staged = Staged {
            directory: tempfile::Builder::new()
                .prefix(".titora-")
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(target.parent().unwrap())?,
            target: target.to_owned(),
            original,
        };
        let mount = TempDir::new()?;
        run(Command::new("/usr/bin/hdiutil")
            .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
            .arg(mount.path())
            .arg(dmg))?;
        let copy = run(Command::new("/usr/bin/ditto")
            .arg(mount.path().join("Titora.app"))
            .arg(staged.app()));
        if let Err(err) = run(Command::new("/usr/bin/hdiutil")
            .arg("detach")
            .arg(mount.path()))
        {
            // Never recurse into a volume that failed to unmount.
            let _ = mount.keep();
            return Err(err);
        }
        copy?;
        if verify_app(&staged.app())? != next {
            return Err(io::Error::other("Unexpected application version"));
        }
        run(Command::new("/usr/sbin/spctl")
            .args(["--assess", "--type", "execute"])
            .arg(staged.app()))?;
        Ok(staged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_updates_only() {
        let mut release = serde_json::json!({"tag_name":"v0.1.151","draft":false,"prerelease":false,
            "assets":[{"name":"Titora-0.1.151-macOS-arm64-signed.dmg","digest":format!("sha256:{}", "a".repeat(64)), "size":100}]});
        let check =
            |json: &serde_json::Value, current| select(json.to_string().as_bytes(), current);
        assert!(check(&release, "0.1.99").unwrap().is_some());
        for current in ["0.1.151", "0.1.152", "0.2.0"] {
            assert!(check(&release, current).unwrap().is_none());
        }
        for invalid in [
            "0.1.151",
            "v0.1.0151",
            "v0.2.0-beta",
            "v1.2.3/other",
            "v1.2",
        ] {
            release["tag_name"] = invalid.into();
            assert!(check(&release, "0.1.99").is_err());
        }
        release["tag_name"] = "v0.1.151".into();
        release["prerelease"] = true.into();
        assert!(check(&release, "0.1.99").is_err());
        release["prerelease"] = false.into();
        release["assets"][0]["digest"] = serde_json::Value::Null;
        assert!(check(&release, "0.1.99").is_err());
    }

    #[test]
    #[ignore = "requires signed prior app and notarized dmg"]
    fn signed_upgrade() {
        let input = |key| PathBuf::from(std::env::var_os(key).unwrap());
        let prior = input("TITORA_TEST_PRIOR");
        let dmg = input("TITORA_TEST_DMG");
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("Titora.app");
        run(Command::new("/usr/bin/ditto").arg(&prior).arg(&target)).unwrap();
        let mut update = Update {
            version: env!("CARGO_PKG_VERSION").into(),
            size: dmg.metadata().unwrap().len(),
            digest: String::new(),
            name: String::new(),
        };
        assert!(update.stage(&dmg, &target).is_err());
        update.digest = std::env::var("TITORA_TEST_SHA256").unwrap();
        let stage = update.stage(&dmg, &target).unwrap();
        stage.replace().unwrap();
        assert!(stage.replace().is_err());
        assert_eq!(
            verify_app(&target).unwrap(),
            version(&update.version).unwrap()
        );
        assert_eq!(
            verify_app(&prior).unwrap(),
            verify_app(&stage.app()).unwrap()
        );
        drop(stage);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
