//! Each profile has one workspace writer. Other launches publish local file-open
//! requests atomically and let the owner acknowledge them after updating its window.
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    ffi::OsString,
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub struct Instance {
    _watcher: RecommendedWatcher,
    lock: File,
    pub interrupted: bool,
    pub keep_recovery_prompt: bool,
    pub directory: PathBuf,
    pub changes: async_channel::Receiver<()>,
}

#[cfg(unix)]
fn encode(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}
#[cfg(windows)]
fn encode(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().collect()
}
#[cfg(unix)]
fn decode(raw: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(raw).into()
}
#[cfg(windows)]
fn decode(raw: Vec<u16>) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    OsString::from_wide(&raw).into()
}

fn publish(dir: &Path, paths: &[PathBuf]) -> io::Result<PathBuf> {
    let absolute = paths
        .iter()
        .map(std::path::absolute)
        .collect::<io::Result<Vec<_>>>()?;
    let encoded: Vec<_> = absolute.iter().map(|p| encode(p)).collect();
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(tmp.as_file_mut(), &encoded)?;
    tmp.as_file().sync_all()?;
    // Keep the random basename (NamedTempFile uses a leading dot).
    let mut name = tmp.path().as_os_str().to_os_string();
    name.push(".request");
    let dest = PathBuf::from(name);
    tmp.persist_noclobber(&dest)?;
    Ok(dest)
}

pub fn pending(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.path().extension().is_some_and(|s| s == "request") && entry.file_type()?.is_file()
        {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

pub fn read(path: &Path) -> io::Result<Vec<PathBuf>> {
    let raw: Vec<_> = serde_json::from_reader(File::open(path)?)?;
    let paths: Vec<_> = raw.into_iter().map(decode).collect();
    if paths.iter().any(|p| !p.is_absolute()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "打开请求缺少绝对路径",
        ));
    }
    Ok(paths)
}

fn acknowledged(request: &Path) -> io::Result<bool> {
    if request.try_exists()? {
        return Ok(false);
    }
    if request.with_extension("invalid").try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "工作区无法读取打开请求",
        ));
    }
    Ok(true)
}

impl Instance {
    /// None means a running workspace received the request. If it exits between
    /// publication and acknowledgement, the waiting process can become the owner.
    pub fn acquire(data: &Path, initial: &mut Vec<PathBuf>) -> io::Result<Option<Self>> {
        let directory = data.join("open-requests");
        fs::create_dir_all(&directory)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(data.join("workspace.lock"))?;
        let mut queued: Option<PathBuf> = None;
        let start = Instant::now();
        loop {
            if let Some(path) = &queued
                && acknowledged(path)?
            {
                return Ok(None);
            }
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(err)) => return Err(err),
                Err(TryLockError::WouldBlock) => {
                    if queued.is_none() {
                        queued = Some(publish(&directory, initial)?);
                        initial.clear();
                    }
                    if start.elapsed() > Duration::from_secs(10) {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "打开请求已排队；当前窗口尚未响应，关闭后重开 titora 可继续处理",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
        }
        // A previous owner can acknowledge just before releasing the lock.
        if let Some(path) = &queued
            && acknowledged(path)?
        {
            return Ok(None);
        }
        let (wake, changes) = async_channel::bounded(1);
        let signal = wake.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.map_or(true, |e| {
                    e.need_rescan()
                        || e.paths
                            .iter()
                            .any(|p| p.extension().is_some_and(|v| v == "request"))
                }) {
                    let _ = signal.try_send(());
                }
            })
            .map_err(io::Error::other)?;
        watcher
            .watch(&directory, RecursiveMode::NonRecursive)
            .map_err(io::Error::other)?;
        // Subscribe before scanning so startup, owner replacement and queued writes cannot race.
        let _ = wake.try_send(());
        // Only the lock owner can mark a run or clear it during a normal exit.
        let interrupted = lock.metadata()?.len() != 0;
        lock.set_len(1)?;
        lock.sync_all()?;
        Ok(Some(Self {
            _watcher: watcher,
            lock,
            interrupted,
            keep_recovery_prompt: false,
            directory,
            changes,
        }))
    }
}

impl Instance {
    pub fn finish(&self) -> io::Result<()> {
        if self.keep_recovery_prompt {
            return Ok(());
        }
        self.lock.set_len(0)?;
        self.lock.sync_all()
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn wait_for_requests(owner: &Instance, count: usize) -> Vec<PathBuf> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let files = pending(&owner.directory).unwrap();
            if files.len() == count {
                return files;
            }
            assert!(Instant::now() < deadline, "请求未到达");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn launch(
        data: &Path,
        paths: Vec<PathBuf>,
    ) -> thread::JoinHandle<io::Result<Option<Instance>>> {
        let data = data.to_owned();
        thread::spawn(move || {
            let mut paths = paths;
            let result = Instance::acquire(&data, &mut paths);
            assert!(paths.is_empty());
            result
        })
    }

    #[test]
    fn concurrent_launches_and_foreground_request_are_acknowledged_independently() {
        let profile = tempfile::tempdir().unwrap();
        let data = profile.path();
        let owner = Instance::acquire(data, &mut vec![]).unwrap().unwrap();
        let file = PathBuf::from("初稿 #100%📄.md");
        let handles = [launch(data, vec![file.clone()]), launch(data, vec![])];
        let requests = wait_for_requests(&owner, handles.len());
        let mut batches: Vec<_> = requests.iter().map(|r| read(r).unwrap()).collect();
        batches.sort();
        assert_eq!(
            batches,
            vec![vec![], vec![std::path::absolute(file).unwrap()]]
        );
        for request in requests {
            fs::remove_file(request).unwrap();
        }
        for handle in handles {
            assert!(handle.join().unwrap().unwrap().is_none());
        }
    }

    #[test]
    fn successor_recovers_a_request_after_owner_exits() {
        let profile = tempfile::tempdir().unwrap();
        let data = profile.path();
        let owner = Instance::acquire(data, &mut vec![]).unwrap().unwrap();
        let file = data.join("报价.xlsx");
        let handle = launch(data, vec![file.clone()]);
        let before = wait_for_requests(&owner, 1);
        drop(owner);
        let next = handle.join().unwrap().unwrap().unwrap();
        next.changes.try_recv().unwrap();
        assert_eq!(pending(&next.directory).unwrap(), before);
        assert_eq!(read(&before[0]).unwrap(), [file]);
    }

    #[test]
    fn quarantined_request_returns_failure_to_the_sender() {
        let profile = tempfile::tempdir().unwrap();
        let owner = Instance::acquire(profile.path(), &mut vec![])
            .unwrap()
            .unwrap();
        let handle = launch(profile.path(), vec![]);
        let request = wait_for_requests(&owner, 1).pop().unwrap();
        let invalid = vec![encode(Path::new("relative.md"))];
        fs::write(&request, serde_json::to_vec(&invalid).unwrap()).unwrap();
        assert_eq!(
            read(&request).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        fs::rename(&request, request.with_extension("invalid")).unwrap();
        assert_eq!(
            handle.join().unwrap().err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
