use super::*;
use regex::{Regex, RegexBuilder};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

const WIRE: u64 = 16 * 1024 * 1024;
const MAX_OUTPUT: usize = 3 * 1024 * 1024;
static RUNNING: AtomicUsize = AtomicUsize::new(0);
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    api: u32,
    pattern: String,
    source: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    api: u32,
    text: String,
}

pub(super) fn pattern(source: &str) -> io::Result<Regex> {
    let pattern = RegexBuilder::new(source)
        .size_limit(512 * 1024)
        .dfa_size_limit(256 * 1024)
        .build()
        .map_err(invalid)?;
    if !["time", "body"]
        .iter()
        .all(|key| pattern.capture_names().flatten().any(|s| s == *key))
    {
        return Err(invalid("Missing time or body capture"));
    }
    Ok(pattern)
}
fn render(req: Request) -> io::Result<Response> {
    if req.api != 1 || req.source.len() > MAX_SOURCE || req.pattern.len() > 4096 {
        return Err(invalid("Unsupported request"));
    }
    let re = pattern(&req.pattern)?;
    let mut output = String::new();
    let mut start = 0;
    // Split on blank lines (including whitespace-only lines) while retaining
    // unmatched blocks verbatim so malformed cues stay visible and searchable.
    let mut offset = 0;
    for line in req.source.split_inclusive('\n').chain(std::iter::once("")) {
        if line.trim().is_empty() {
            let block = req.source[start..offset].trim_end_matches('\n');
            if !block.is_empty() {
                if !output.is_empty() {
                    output.push_str("\n\n");
                }
                if let Some((time, body)) = re
                    .captures(block)
                    .and_then(|c| Some((c.name("time")?, c.name("body")?)))
                {
                    output.push_str(time.as_str());
                    output.push('\n');
                    output.push_str(body.as_str());
                } else {
                    output.push_str(block);
                }
                if output.len() > MAX_OUTPUT {
                    return Err(invalid("Plugin output limit exceeded"));
                }
            }
            start = offset + line.len();
        }
        offset += line.len();
    }
    Ok(Response {
        api: 1,
        text: output,
    })
}

#[cfg(target_os = "macos")]
fn isolate() -> io::Result<()> {
    use std::ffi::{c_char, c_int};
    #[link(name = "sandbox")]
    unsafe extern "C" {
        static kSBXProfilePureComputation: c_char;
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(error: *mut c_char);
    }
    let mut error = std::ptr::null_mut();
    let status = unsafe { sandbox_init(&raw const kSBXProfilePureComputation, 1, &mut error) };
    if !error.is_null() {
        unsafe { sandbox_free_error(error) };
    }
    if status != 0 {
        return Err(io::Error::other("Cannot isolate the format worker"));
    }
    // Fail closed if the named system profile ever stops denying these operations.
    if std::fs::File::open("/etc/hosts").is_ok()
        || std::net::TcpListener::bind(("127.0.0.1", 0)).is_ok()
    {
        return Err(io::Error::other("Format worker sandbox check failed"));
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn isolate() -> io::Result<()> {
    Err(io::Error::other(
        "No verified format worker sandbox for this platform",
    ))
}

pub fn worker_main() -> io::Result<()> {
    isolate()?;
    let mut bytes = Vec::new();
    io::stdin().take(WIRE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > WIRE {
        return Err(invalid("Plugin request limit exceeded"));
    }
    let result = render(serde_json::from_slice(&bytes).map_err(invalid)?)?;
    serde_json::to_writer(io::stdout().lock(), &result).map_err(invalid)
}
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::Release);
    }
}

pub(super) fn project(
    m: &Manifest,
    source: String,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let checkpoint = || {
        check()?;
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                crate::ui_format!("插件预览超时", "Plugin preview timed out"),
            ));
        }
        Ok(())
    };
    loop {
        checkpoint()?;
        if RUNNING
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < 3).then_some(n + 1)
            })
            .is_ok()
        {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _permit = Permit;
    let req = Request {
        api: 1,
        pattern: m.block_pattern.clone(),
        source,
    };
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--format-worker")
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    thread::scope(|scope| {
        let writer = scope.spawn(move || -> io::Result<()> {
            serde_json::to_writer(&mut input, &req)?;
            input.flush()
        });
        let reader = scope.spawn(move || -> io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            output.take(WIRE + 1).read_to_end(&mut bytes)?;
            Ok(bytes)
        });
        let result = loop {
            if let Err(e) = checkpoint() {
                break Err(e);
            }
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break Ok(()),
                Ok(Some(_)) => {
                    break Err(io::Error::other(crate::ui_format!(
                        "预览进程已退出，可以重新打开文件",
                        "Preview worker stopped. Reopen the file to retry."
                    )));
                }
                Ok(None) => thread::sleep(Duration::from_millis(15)),
                Err(e) => break Err(e),
            }
        };
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result?;
        writer
            .join()
            .map_err(|_| invalid("Worker input failed"))??;
        let bytes = reader
            .join()
            .map_err(|_| invalid("Worker output failed"))??;
        if bytes.len() as u64 > WIRE {
            return Err(invalid("Plugin response limit exceeded"));
        }
        let response: Response = serde_json::from_slice(&bytes).map_err(invalid)?;
        if response.api != 1 || response.text.len() > MAX_OUTPUT {
            return Err(invalid("Invalid plugin response"));
        }
        Ok(response.text)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest() -> Manifest {
        serde_json::from_str(include_str!("../../../../plugins/srt/manifest.json")).unwrap()
    }
    #[test]
    fn contract_keeps_multiline_unknown_and_trailing_cues() {
        let m = manifest();
        validate(&m).unwrap();
        let timed = "00:00:02.000 --> 00:00:03.000\n第二行\nLine two";
        let source = format!("1\n{timed}\n \nmalformed\n\n2\n{timed}");
        let result = render(Request {
            api: 1,
            pattern: m.block_pattern,
            source,
        })
        .unwrap();
        assert_eq!(result.text, format!("{timed}\n\nmalformed\n\n{timed}"));
    }
    #[test]
    fn refuses_unknown_protocol_and_incomplete_provider() {
        let mut m = manifest();
        m.api = 2;
        assert!(validate(&m).is_err());
        assert!(pattern("(?P<body>.*)").is_err());
        assert!(
            render(Request {
                api: 0,
                pattern: m.block_pattern,
                source: String::new()
            })
            .is_err()
        );
    }
}
