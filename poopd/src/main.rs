use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process;
use std::time::Instant;

use anyhow::{Context, Result};
use chrono::Utc;
use clap::Parser;

#[derive(Parser)]
#[command(about = "stdpoop daemon — the third sink")]
struct Opt {
    /// Spool directory root
    #[arg(long, default_value = "/var/spool/stdpoop")]
    spool: PathBuf,

    /// Zstd compression level (1-22)
    #[arg(long, default_value_t = 6)]
    level: i32,

    /// Rotate after this many megabytes (uncompressed)
    #[arg(long, default_value_t = 100)]
    rotate_mb: u64,

    /// Rotate after this many seconds
    #[arg(long, default_value_t = 300)]
    rotate_sec: u64,
}

/// Active spool file being written to.
struct SpoolFile {
    encoder: zstd::Encoder<'static, fs::File>,
    opened_at: Instant,
    bytes_written: u64,
}

impl SpoolFile {
    fn open(dir: &std::path::Path, level: i32) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let host = hostname::get()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let pid = process::id();
        let ts = Utc::now().timestamp_millis();
        let path = dir.join(format!("{host}.{pid}.{ts}.poop.zst"));

        let file = fs::File::create(&path)
            .with_context(|| format!("failed to create spool file: {}", path.display()))?;
        let encoder = zstd::Encoder::new(file, level)?;

        Ok(Self {
            encoder,
            opened_at: Instant::now(),
            bytes_written: 0,
        })
    }

    fn write_line(&mut self, line: &[u8]) -> Result<()> {
        self.encoder.write_all(line)?;
        self.encoder.write_all(b"\n")?;
        self.bytes_written += line.len() as u64 + 1;
        Ok(())
    }

    fn finish(self) -> Result<()> {
        self.encoder.finish()?;
        Ok(())
    }
}

/// Derive the spool subdirectory from the current timestamp.
///
/// Layout: {base}/YYYY/MM/DD/HH/
fn spool_dir(base: &std::path::Path) -> PathBuf {
    let now = Utc::now();
    base.join(now.format("%Y/%m/%d/%H").to_string())
}

/// Determine whether the current spool file should be rotated.
fn should_rotate(spool: &SpoolFile, rotate_bytes: u64, rotate_sec: u64) -> bool {
    spool.bytes_written >= rotate_bytes || spool.opened_at.elapsed().as_secs() >= rotate_sec
}

fn run(opt: Opt) -> Result<()> {
    let rotate_bytes = opt.rotate_mb * 1024 * 1024;
    let stdin = io::stdin().lock();
    let mut current = SpoolFile::open(&spool_dir(&opt.spool), opt.level)?;

    for line in stdin.split(b'\n') {
        let line = line.context("reading stdin")?;
        current.write_line(&line)?;

        if should_rotate(&current, rotate_bytes, opt.rotate_sec) {
            current.finish()?;
            current = SpoolFile::open(&spool_dir(&opt.spool), opt.level)?;
        }
    }

    current.finish()?;
    Ok(())
}

fn main() {
    let opt = Opt::parse();
    if let Err(e) = run(opt) {
        eprintln!("poopd: {e:#}");
        process::exit(1);
    }
}
