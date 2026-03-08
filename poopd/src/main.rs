use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context, Result};
use chrono::Utc;
use clap::Parser;

use stdpoop_core::config::Config;
use stdpoop_core::redact::Redactor;
use stdpoop_core::route::{Action, Router};
use stdpoop_core::spool;
use stdpoop_core::tag::Tagged;

#[derive(Parser)]
#[command(about = "stdpoop daemon — the third sink")]
struct Opt {
    /// Spool directory root
    #[arg(long)]
    spool: Option<PathBuf>,

    /// Zstd compression level (1-22)
    #[arg(long)]
    level: Option<i32>,

    /// Rotate after this many megabytes (uncompressed)
    #[arg(long)]
    rotate_mb: Option<u64>,

    /// Rotate after this many seconds
    #[arg(long)]
    rotate_sec: Option<u64>,

    /// Config file path
    #[arg(long, default_value = "/etc/stdpoop/poopd.toml")]
    config: PathBuf,

    /// Enable tag parsing and auto-injection
    #[arg(long)]
    tags: bool,

    /// Create /dev/stdpoop as a named FIFO and read from it
    #[arg(long)]
    device: Option<PathBuf>,
}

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
        let now = Utc::now();
        let path = spool::spool_path(dir.parent().unwrap_or(dir), &host, pid, &now);

        // spool_path returns full path including dir, but we need the dir part
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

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

fn should_rotate(spool: &SpoolFile, rotate_bytes: u64, rotate_sec: u64) -> bool {
    spool.bytes_written >= rotate_bytes || spool.opened_at.elapsed().as_secs() >= rotate_sec
}

fn run(opt: Opt) -> Result<()> {
    // Load config (file defaults + CLI overrides)
    let mut config = Config::load(&opt.config)?;

    if let Some(spool) = opt.spool {
        config.spool.dir = spool;
    }
    if let Some(level) = opt.level {
        config.compress.level = level;
    }
    if let Some(mb) = opt.rotate_mb {
        config.spool.rotate_mb = mb;
    }
    if let Some(sec) = opt.rotate_sec {
        config.spool.rotate_sec = sec;
    }

    let rotate_bytes = config.spool.rotate_mb * 1024 * 1024;
    let router = Router::new(config.route.rules.clone());
    let redactor = Redactor::new(&config.redact.rules)?;
    let use_tags = opt.tags || !config.route.rules.is_empty() || !redactor.is_empty();

    // SIGHUP reload flag
    let reload = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    {
        let r = Arc::clone(&reload);
        signal_hook::flag::register(signal_hook::consts::SIGHUP, r)?;
    }

    // Set up input source
    let input: Box<dyn io::Read> = if let Some(ref device_path) = opt.device {
        setup_fifo(device_path)?
    } else {
        Box::new(io::stdin())
    };

    let reader = io::BufReader::new(input);
    let spool_base = &config.spool.dir;
    let mut current = SpoolFile::open(
        &spool::spool_dir(spool_base, &Utc::now()),
        config.compress.level,
    )?;

    for line in reader.split(b'\n') {
        // Check for SIGHUP reload
        if reload.swap(false, Ordering::Relaxed) {
            if let Ok(new_config) = Config::load(&opt.config) {
                eprintln!("poopd: config reloaded");
                // Note: router/redactor rebuild would happen here in a full impl.
                // For now, log the reload event.
                let _ = new_config; // TODO: apply new config
            }
        }

        let line = line.context("reading input")?;

        if use_tags {
            let mut tagged = Tagged::parse(&String::from_utf8_lossy(&line));
            tagged.inject_defaults();

            // Route
            match router.evaluate(&tagged) {
                Action::Drop => continue,
                Action::Keep => {}
                Action::Tee(target) => {
                    // Write to the tee target
                    match target.as_str() {
                        "stdout" => {
                            println!("{}", tagged.to_line());
                        }
                        "stderr" => {
                            eprintln!("{}", tagged.to_line());
                        }
                        _ => {} // syslog/kafka/s3 in future phases
                    }
                }
            }

            // Redact
            let output = if !redactor.is_empty() {
                let redacted_payload = redactor.redact(&tagged.payload);
                let mut redacted = tagged.clone();
                redacted.payload = redacted_payload;
                redacted.to_line()
            } else {
                tagged.to_line()
            };

            current.write_line(output.as_bytes())?;
        } else {
            current.write_line(&line)?;
        }

        if should_rotate(&current, rotate_bytes, config.spool.rotate_sec) {
            current.finish()?;
            current = SpoolFile::open(
                &spool::spool_dir(spool_base, &Utc::now()),
                config.compress.level,
            )?;
        }
    }

    current.finish()?;
    Ok(())
}

/// Create a named FIFO at the given path and open it for reading.
#[cfg(unix)]
fn setup_fifo(path: &std::path::Path) -> Result<Box<dyn io::Read>> {
    use std::os::unix::fs::FileTypeExt;

    // Remove existing file if it's a FIFO
    if path.exists() {
        let meta = fs::metadata(path)?;
        if meta.file_type().is_fifo() {
            fs::remove_file(path)?;
        } else {
            anyhow::bail!(
                "{} exists and is not a FIFO, refusing to overwrite",
                path.display()
            );
        }
    }

    // Create the FIFO
    nix_mkfifo(path)?;
    eprintln!("poopd: listening on FIFO {}", path.display());

    // Open for reading (this blocks until a writer connects)
    let file = fs::File::open(path).with_context(|| format!("opening FIFO {}", path.display()))?;
    Ok(Box::new(file))
}

#[cfg(unix)]
fn nix_mkfifo(path: &std::path::Path) -> Result<()> {
    use std::ffi::CString;
    let c_path = CString::new(path.to_str().context("non-UTF8 path")?)?;
    let ret = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    if ret != 0 {
        Err(std::io::Error::last_os_error()).with_context(|| format!("mkfifo {}", path.display()))
    } else {
        Ok(())
    }
}

#[cfg(not(unix))]
fn setup_fifo(_path: &std::path::Path) -> Result<Box<dyn io::Read>> {
    anyhow::bail!("/dev/stdpoop FIFO is only supported on Unix systems")
}

fn main() {
    let opt = Opt::parse();
    if let Err(e) = run(opt) {
        eprintln!("poopd: {e:#}");
        process::exit(1);
    }
}
