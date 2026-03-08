use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context, Result};
use chrono::Utc;

use stdpoop_core::config::Config;
use stdpoop_core::spool;

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => {
        eprintln!("poopd: [{}] {}", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ"), format_args!($($arg)*))
    };
}

/// Maximum line length (1 MB). Lines exceeding this are truncated.
pub const MAX_LINE_LEN: usize = 1024 * 1024;

pub struct SpoolFile {
    encoder: zstd::Encoder<'static, fs::File>,
    opened_at: Instant,
    bytes_written: u64,
}

impl SpoolFile {
    pub fn open(
        spool_base: &std::path::Path,
        level: i32,
        dict: Option<&[u8]>,
        seq: u64,
        host: &str,
    ) -> Result<Self> {
        let pid = std::process::id();
        let now = Utc::now();
        let path = spool::spool_path(spool_base, host, pid, &now, seq);

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let file = fs::File::create(&path)
            .with_context(|| format!("failed to create spool file: {}", path.display()))?;
        let encoder = if let Some(dict_data) = dict {
            zstd::Encoder::with_dictionary(file, level, dict_data)?
        } else {
            zstd::Encoder::new(file, level)?
        };

        Ok(Self {
            encoder,
            opened_at: Instant::now(),
            bytes_written: 0,
        })
    }

    pub fn write_line(&mut self, line: &[u8]) -> Result<()> {
        self.encoder.write_all(line)?;
        self.encoder.write_all(b"\n")?;
        self.bytes_written += line.len() as u64 + 1;
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        self.encoder.finish()?;
        Ok(())
    }
}

pub fn should_rotate(spool: &SpoolFile, rotate_bytes: u64, rotate_sec: u64) -> bool {
    spool.bytes_written >= rotate_bytes || spool.opened_at.elapsed().as_secs() >= rotate_sec
}

/// Read a line from `reader`, checking the `shutdown` flag on EINTR.
///
/// Unlike `BufReader::read_until`, this does not blindly retry on
/// `ErrorKind::Interrupted`.  When SIGTERM delivers EINTR to the blocking
/// `read(2)`, this function notices the flag and returns `Ok(false)`,
/// allowing the caller to break out of the main loop.
///
/// Lines exceeding `MAX_LINE_LEN` are truncated and the remainder is
/// discarded up to (and including) the next newline.
pub fn read_line_interruptible(
    reader: &mut impl BufRead,
    buf: &mut Vec<u8>,
    shutdown: &AtomicBool,
) -> io::Result<bool> {
    buf.clear();
    let mut truncated = false;
    loop {
        let (found, consumed) = {
            let available = match reader.fill_buf() {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                    if shutdown.load(Ordering::Relaxed) {
                        return Ok(false);
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            if available.is_empty() {
                return Ok(!buf.is_empty());
            }
            match available.iter().position(|&b| b == b'\n') {
                Some(pos) => {
                    if !truncated {
                        let take = pos.min(MAX_LINE_LEN - buf.len().min(MAX_LINE_LEN));
                        buf.extend_from_slice(&available[..take]);
                    }
                    (true, pos + 1)
                }
                None => {
                    if !truncated {
                        let remaining = MAX_LINE_LEN.saturating_sub(buf.len());
                        if remaining > 0 {
                            let take = available.len().min(remaining);
                            buf.extend_from_slice(&available[..take]);
                        }
                        if buf.len() >= MAX_LINE_LEN {
                            truncated = true;
                            log!("line exceeds {} bytes, truncating", MAX_LINE_LEN);
                        }
                    }
                    (false, available.len())
                }
            }
        };
        reader.consume(consumed);
        if found {
            return Ok(true);
        }
    }
}

/// Read remaining lines from a non-blocking reader.
///
/// After SIGTERM, we switch the input fd to O_NONBLOCK and drain whatever
/// is left in the kernel pipe buffer. Returns when no more data is available.
pub fn drain_remaining(reader: &mut impl BufRead, buf: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', buf) {
            Ok(0) => break,
            Ok(_) => {
                if buf.last() == Some(&b'\n') {
                    buf.pop();
                }
                lines.push(buf.clone());
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    lines
}

/// Load config and apply CLI overrides.
pub fn load_config(
    path: &std::path::Path,
    cli_spool: &Option<PathBuf>,
    cli_level: Option<i32>,
    cli_rotate_mb: Option<u64>,
    cli_rotate_sec: Option<u64>,
) -> Result<Config> {
    let mut config = Config::load(path)?;
    if let Some(spool) = cli_spool {
        config.spool.dir = spool.clone();
    }
    if let Some(level) = cli_level {
        config.compress.level = level;
    }
    if let Some(mb) = cli_rotate_mb {
        config.spool.rotate_mb = mb;
    }
    if let Some(sec) = cli_rotate_sec {
        config.spool.rotate_sec = sec;
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_line_basic() {
        let data = b"hello\nworld\n";
        let mut reader = io::BufReader::new(&data[..]);
        let shutdown = AtomicBool::new(false);
        let mut buf = Vec::new();

        assert!(read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap());
        assert_eq!(buf, b"hello");

        assert!(read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap());
        assert_eq!(buf, b"world");

        assert!(!read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap());
    }

    #[test]
    fn read_line_eof_without_newline() {
        let data = b"partial";
        let mut reader = io::BufReader::new(&data[..]);
        let shutdown = AtomicBool::new(false);
        let mut buf = Vec::new();

        assert!(read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap());
        assert_eq!(buf, b"partial");

        assert!(!read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap());
    }

    #[test]
    fn read_line_empty_input() {
        let data = b"";
        let mut reader = io::BufReader::new(&data[..]);
        let shutdown = AtomicBool::new(false);
        let mut buf = Vec::new();

        assert!(!read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap());
    }

    #[test]
    fn read_line_truncation() {
        // Create a line that exceeds MAX_LINE_LEN
        let mut data = vec![b'A'; MAX_LINE_LEN + 100];
        data.push(b'\n');
        data.extend_from_slice(b"next\n");

        let mut reader = io::BufReader::new(&data[..]);
        let shutdown = AtomicBool::new(false);
        let mut buf = Vec::new();

        // First line should be truncated to MAX_LINE_LEN
        assert!(read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap());
        assert_eq!(buf.len(), MAX_LINE_LEN);
        assert!(buf.iter().all(|&b| b == b'A'));

        // Second line should be read normally
        assert!(read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap());
        assert_eq!(buf, b"next");
    }

    #[test]
    fn read_line_shutdown_on_eintr() {
        // A reader that returns Interrupted on the first read, then EOF
        struct InterruptOnceReader(bool);
        impl io::Read for InterruptOnceReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                if !self.0 {
                    self.0 = true;
                    Err(io::Error::new(io::ErrorKind::Interrupted, "EINTR"))
                } else {
                    Ok(0) // EOF
                }
            }
        }

        let mut reader = io::BufReader::new(InterruptOnceReader(false));
        let shutdown = AtomicBool::new(true); // shutdown flag set
        let mut buf = Vec::new();

        // Should detect shutdown on EINTR and return Ok(false)
        let result = read_line_interruptible(&mut reader, &mut buf, &shutdown).unwrap();
        assert!(!result);
    }

    #[test]
    fn drain_basic() {
        let data = b"line1\nline2\nline3\n";
        let mut reader = io::BufReader::new(&data[..]);
        let mut buf = Vec::new();

        let lines = drain_remaining(&mut reader, &mut buf);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], b"line1");
        assert_eq!(lines[1], b"line2");
        assert_eq!(lines[2], b"line3");
    }

    #[test]
    fn drain_empty() {
        let data = b"";
        let mut reader = io::BufReader::new(&data[..]);
        let mut buf = Vec::new();

        let lines = drain_remaining(&mut reader, &mut buf);
        assert!(lines.is_empty());
    }

    #[test]
    fn drain_would_block() {
        struct WouldBlockAfterReader {
            data: Vec<u8>,
            pos: usize,
            reads: usize,
        }
        impl io::Read for WouldBlockAfterReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.reads += 1;
                if self.reads > 2 {
                    return Err(io::Error::new(io::ErrorKind::WouldBlock, "would block"));
                }
                let remaining = &self.data[self.pos..];
                let n = remaining.len().min(buf.len());
                buf[..n].copy_from_slice(&remaining[..n]);
                self.pos += n;
                Ok(n)
            }
        }

        let mut reader = io::BufReader::new(WouldBlockAfterReader {
            data: b"a\nb\n".to_vec(),
            pos: 0,
            reads: 0,
        });
        let mut buf = Vec::new();

        let lines = drain_remaining(&mut reader, &mut buf);
        // Should get lines that were available before WouldBlock
        assert!(!lines.is_empty());
    }

    #[test]
    fn should_rotate_by_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut sf = SpoolFile::open(dir.path(), 1, None, 0, "test").unwrap();
        sf.write_line(b"hello").unwrap();

        // 6 bytes written ("hello\n"), rotate_bytes=5 → should rotate
        assert!(should_rotate(&sf, 5, 9999));
        // rotate_bytes=100 → should not
        assert!(!should_rotate(&sf, 100, 9999));
    }

    #[test]
    fn spool_file_roundtrip() {
        let dir = tempfile::tempdir().unwrap();

        {
            let mut sf = SpoolFile::open(dir.path(), 1, None, 0, "testhost").unwrap();
            sf.write_line(b"alpha").unwrap();
            sf.write_line(b"beta").unwrap();
            sf.finish().unwrap();
        }

        // Find and decompress the spool file
        let files = stdpoop_core::spool::list_spool_files(dir.path()).unwrap();
        assert_eq!(files.len(), 1);

        let file = fs::File::open(&files[0]).unwrap();
        let mut decoder = zstd::Decoder::new(file).unwrap();
        let mut content = String::new();
        io::Read::read_to_string(&mut decoder, &mut content).unwrap();

        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines, vec!["alpha", "beta"]);
    }

    #[test]
    fn load_config_cli_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("test.toml");
        fs::write(&config_path, "").unwrap();

        let config = load_config(
            &config_path,
            &Some(PathBuf::from("/custom/spool")),
            Some(3),
            Some(200),
            Some(600),
        )
        .unwrap();

        assert_eq!(config.spool.dir, PathBuf::from("/custom/spool"));
        assert_eq!(config.compress.level, 3);
        assert_eq!(config.spool.rotate_mb, 200);
        assert_eq!(config.spool.rotate_sec, 600);
    }
}
