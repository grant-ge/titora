//! Snapshot bytes and their baseline digest come from the same read of the source.
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use tempfile::NamedTempFile;

pub(crate) fn capture_with_check(
    input: impl Read,
    check: impl Fn() -> io::Result<()>,
    directory: Option<&std::path::Path>,
) -> io::Result<(NamedTempFile, [u8; 32])> {
    let mut snapshot = match directory {
        Some(dir) => NamedTempFile::new_in(dir)?,
        None => NamedTempFile::new()?,
    };
    let digest = copy_and_hash(input, &mut snapshot, check)?;
    snapshot.as_file_mut().rewind()?;
    Ok((snapshot, digest))
}

pub(crate) fn hex_digest(bytes: &[u8; 32]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for byte in bytes {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

pub(crate) fn digest(file: &mut File) -> io::Result<[u8; 32]> {
    file.rewind()?;
    let sum = copy_and_hash(&mut *file, io::sink(), || Ok(()))?;
    file.rewind()?;
    Ok(sum)
}

pub(crate) fn copy_and_hash(
    mut input: impl Read,
    mut output: impl Write,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<[u8; 32]> {
    let mut digest = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        check()?;
        let len = match input.read(&mut buf) {
            Ok(0) => break,
            Ok(len) => len,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        output.write_all(&buf[..len])?;
        digest.update(&buf[..len]);
    }
    Ok(digest.finalize().into())
}
