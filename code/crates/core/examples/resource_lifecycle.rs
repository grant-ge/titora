//! Repeatable resource regression test. On macOS run scripts/resource-lifecycle.sh.
#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    mac::run()
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This diagnostic uses macOS process counters.");
}
#[cfg(target_os = "macos")]
mod mac {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::{
        fs,
        io::{self, BufReader},
        time::Instant,
    };
    use titora_core::{
        Document, Draft, DraftStore, FileIndex, SavedTab, Session, Tree, WorkspaceFile,
    };
    struct Counted;
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    #[global_allocator]
    static ALLOC: Counted = Counted;
    // SAFETY: forward the original allocator contract unchanged. No allocation in counters.
    unsafe impl GlobalAlloc for Counted {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                LIVE.fetch_add(layout.size(), Relaxed);
            }
            p
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let p = unsafe { System.alloc_zeroed(layout) };
            if !p.is_null() {
                LIVE.fetch_add(layout.size(), Relaxed);
            }
            p
        }
        unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
            LIVE.fetch_sub(layout.size(), Relaxed);
            unsafe { System.dealloc(p, layout) }
        }
        unsafe fn realloc(&self, p: *mut u8, layout: Layout, n: usize) -> *mut u8 {
            let q = unsafe { System.realloc(p, layout, n) };
            if !q.is_null() {
                LIVE.fetch_add(n, Relaxed);
                LIVE.fetch_sub(layout.size(), Relaxed);
            }
            q
        }
    }
    fn count() -> usize {
        fs::read_dir("/dev/fd").unwrap().count()
    }
    fn sample(label: &str) {
        let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
        let size = std::mem::size_of::<libc::proc_taskinfo>() as i32;
        // SAFETY: query the current process, using the matching Darwin struct and size.
        let n = unsafe {
            libc::proc_pidinfo(
                libc::getpid(),
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        assert_eq!(n, size);
        // SAFETY: the full structure was returned by the kernel.
        let info = unsafe { info.assume_init() };
        let snapshots = fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .count();
        println!(
            "{label}: threads={} rssMiB={:.1} rust_bytes={} fds={} temp_files={snapshots}",
            info.pti_threadnum,
            info.pti_resident_size as f64 / 1048576.,
            LIVE.load(Relaxed),
            count()
        );
    }
    pub fn run() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let files_before = fs::read_dir(std::env::temp_dir())?.count();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/keep-contract.docx");
        sample("DOCX baseline");
        for round in 0..3 {
            let docs = (0..20)
                .map(|_| WorkspaceFile::open(&fixture))
                .collect::<io::Result<Vec<_>>>()?;
            sample(&format!("DOCX {round} live"));
            drop(docs);
            sample("DOCX dropped");
            assert_eq!(
                fs::read_dir(std::env::temp_dir())?.count(),
                files_before,
                "run with an isolated TMPDIR"
            );
        }
        let source = root.join("body.md");
        fs::write(&source, vec![b'x'; 4 << 20])?;
        sample("Markdown baseline");
        for round in 0..30 {
            let before = LIVE.load(Relaxed);
            let docs = (0..8)
                .map(|_| WorkspaceFile::open(&source))
                .collect::<io::Result<Vec<_>>>()?;
            if round % 5 == 0 || round == 29 {
                sample(&format!("8x4MiB {round} live"));
            }
            drop(docs);
            assert!(LIVE.load(Relaxed) <= before + 65536);
            if round % 5 == 0 || round == 29 {
                sample("8x4MiB dropped");
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1500));
        sample("Markdown +1500ms");
        let store = DraftStore::new(root.join("drafts"))?;
        let doc = Document::create(&root.join("doc.md"))?;
        let mut session = Session {
            active: Some(0),
            review_unopened_drafts: true,
            ..Default::default()
        };
        let dir = root.join("files");
        fs::create_dir(&dir)?;
        for i in 0..200 {
            let path = dir.join(format!("{i}.md"));
            fs::write(&path, b"one")?;
            session.tabs.push(SavedTab {
                path: path.canonicalize()?,
                draft: None,
                text_position: None,
                grid: None,
            });
        }
        let tabs = session.restore_visible(None);
        let before = count();
        let watchers: Vec<_> = tabs.tabs.iter().map(|t| t.document.watch_disk()).collect();
        println!(
            "restored={} empty={} fds={before}->{}",
            tabs.tabs.len(),
            tabs.tabs.iter().filter(|t| t.text.is_empty()).count(),
            count()
        );
        assert_eq!(count(), before + 1, "inactive tabs opened files");
        drop(watchers);
        println!("after drop={}", count());
        for _ in 0..50 {
            let watches: Vec<_> = tabs.tabs.iter().map(|t| t.document.watch_disk()).collect();
            drop(watches);
        }
        println!("after 50 cycles={}", count());
        assert_eq!(count(), before);
        drop(tabs);
        let branch = root.canonicalize()?.join("branch");
        fs::create_dir(&branch)?;
        for i in 0..100 {
            fs::create_dir(branch.join(i.to_string()))?;
        }
        let base = count();
        let mut tree = Tree::open(root)?;
        tree.expand(&branch)?;
        for i in 0..100 {
            tree.expand(&branch.join(i.to_string()))?;
        }
        println!("tree base={base} expanded={}", count());
        tree.toggle(&branch)?;
        println!(
            "collapsed={} hidden paths={}",
            count(),
            tree.expanded_paths().len()
        );
        assert_eq!(count(), base + 1);
        drop(tree);
        assert_eq!(count(), base);
        println!("tree dropped={}", count());
        let paged = root.join("paged.txt");
        fs::write(&paged, vec![b'a'; (8 << 20) + 1])?;
        let baseline = count();
        let (model, _) = WorkspaceFile::open(&paged)?;
        let watcher = std::sync::Arc::new(model.watch_disk());
        let poll = watcher.clone();
        println!("paged base={baseline} live={}", count());
        drop(model);
        drop(watcher);
        println!("poll owns={}", count());
        drop(poll);
        assert_eq!(count(), baseline);
        println!("poll dropped={}", count());
        for eol in ["\n", "\r\n"] {
            let p = root.join("lines.md");
            fs::write(&p, format!("start{eol}"))?;
            let (mut d, _) = Document::open(&p)?;
            let text = "abcdefg\n".repeat(131072);
            for _ in 0..3 {
                let now = Instant::now();
                d.save(&text)?;
                println!("line ending={eol:?} write={:?}", now.elapsed());
            }
            assert_eq!(Document::open(&p)?.1, text);
        }
        let metadata = root.join("sample.worddraft");
        fs::write(&metadata, b"synthetic metadata")?;
        fs::create_dir(metadata.with_extension("wordbase"))?;
        let result = DraftStore::remove(&metadata);
        println!(
            "cleanup err={:?} metadata exists={}",
            result.err().map(|e| e.kind()),
            metadata.exists()
        );
        let mut saved = Document::create(&root.join("saved.md"))?;
        let old = store.checkpoint(None, &saved, "old")?;
        saved
            .prepare_save("new")?
            .commit_recoverable(&mut saved, Some(&old))?;
        let stale = Session {
            tabs: vec![SavedTab {
                path: saved.path().into(),
                draft: Some(old),
                grid: None,
                text_position: None,
            }],
            review_unopened_drafts: true,
            ..Default::default()
        };
        println!(
            "interrupted save restored={} disk={}",
            stale.restore_visible(Some(&store)).tabs[0].text,
            fs::read_to_string(saved.path())?
        );
        assert_eq!(stale.restore_visible(Some(&store)).tabs[0].text, "new");
        for size in [1, 4] {
            let text = "abcdefghijklmnop".repeat(size * 65536);
            let start = Instant::now();
            let path = store.checkpoint(None, &doc, &text)?;
            println!("{size} MiB checkpoint {:?}", start.elapsed());
            for run in 0..3 {
                let start = Instant::now();
                let draft = DraftStore::read(&path)?;
                let elapsed = start.elapsed();
                let start = Instant::now();
                let buffered: Draft =
                    serde_json::from_reader(BufReader::new(fs::File::open(&path)?))?;
                println!("run={run} file={elapsed:?} buf={:?}", start.elapsed());
                assert_eq!(draft.text, buffered.text);
                assert_eq!(text, buffered.text);
            }
            session.tabs.truncate(1);
            session.tabs.push(SavedTab {
                path: root.join("doc.md").canonicalize()?,
                draft: Some(path),
                text_position: None,
                grid: None,
            });
            let start = Instant::now();
            let restored = session.restore_visible(Some(&store));
            assert!(restored.tabs[1].text.is_empty() && restored.tabs[1].draft.is_some());
            println!(
                "restore={:?} active={:?} background_bytes={}",
                start.elapsed(),
                restored.active,
                restored.tabs[1].text.len()
            );
        }
        let path = root.join("big.md");
        let mut doc = Document::create(&path)?;
        let large = "a".repeat((32 << 20) + 1);
        assert!(doc.save(&large).is_err());
        assert_eq!(fs::metadata(&path)?.len(), 0);
        let path = root.join("large-copy.md");
        let doc = doc.save_as(&path, &large)?;
        drop(large);
        let (opened, first) = Document::open(&path)?;
        println!(
            "disk={} saved_readonly={} reopened_readonly={} page={}",
            fs::metadata(path)?.len(),
            doc.is_read_only(),
            opened.is_read_only(),
            first.len()
        );
        for n in [2000, 20000] {
            for i in if n == 2000 { 200..n } else { 2000..n } {
                fs::File::create(dir.join(format!("{i}.md")))?;
            }
            for _ in 0..3 {
                let start = Instant::now();
                let tree = Tree::open(&dir)?;
                println!("tree {n} {:?}", start.elapsed());
                drop(tree);
            }
        }
        for round in 0..3 {
            sample("index baseline");
            let before = count();
            let index = FileIndex::start(&dir)?;
            let now = Instant::now();
            while !index.search("missing", 1).finished {
                assert!(now.elapsed().as_secs() < 30);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let live = count();
            sample("index live");
            drop(index);
            let immediate = count();
            std::thread::sleep(std::time::Duration::from_millis(500));
            sample("index +500ms");
            println!(
                "index {round} base={before} live={live} immediate={immediate} after500ms={}",
                count()
            );
        }
        let roots = (0..8)
            .map(|i| root.join(format!("scan{i}")))
            .collect::<Vec<_>>();
        for path in &roots {
            fs::create_dir(path)?;
        }
        for i in 0..20000 {
            fs::rename(
                dir.join(format!("{i}.md")),
                roots[i % 8].join(format!("{i}.md")),
            )?;
        }
        for round in 0..3 {
            let indexes = roots
                .iter()
                .map(|path| FileIndex::start(path))
                .collect::<io::Result<Vec<_>>>()?;
            std::thread::sleep(std::time::Duration::from_millis(15));
            sample(&format!("8 concurrent scans {round}"));
            drop(indexes);
            sample("8 cancelled");
            std::thread::sleep(std::time::Duration::from_millis(500));
            sample("8 cancelled +500ms");
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
        sample("idle +3s");
        Ok(())
    }
}
