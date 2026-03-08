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
    #[arg(long, value_parser = clap::value_parser!(i32).range(1..=22))]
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
    fn open(spool_base: &std::path::Path, level: i32) -> Result<Self> {
        let host = hostname::get()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let pid = process::id();
        let now = Utc::now();
        let path = spool::spool_path(spool_base, &host, pid, &now);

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

/// Load config and apply CLI overrides.
fn load_config(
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

fn run(opt: Opt) -> Result<()> {
    // Store CLI overrides for SIGHUP reload
    let cli_spool = opt.spool;
    let cli_level = opt.level;
    let cli_rotate_mb = opt.rotate_mb;
    let cli_rotate_sec = opt.rotate_sec;
    let cli_tags = opt.tags;
    let config_path = opt.config;
    let device_path = opt.device;

    let config = load_config(
        &config_path,
        &cli_spool,
        cli_level,
        cli_rotate_mb,
        cli_rotate_sec,
    )?;

    let mut rotate_bytes = config.spool.rotate_mb * 1024 * 1024;
    let mut rotate_sec = config.spool.rotate_sec;
    let mut compress_level = config.compress.level;
    let mut spool_dir = config.spool.dir.clone();
    let mut router = Router::new(config.route.rules.clone());
    let mut redactor = Redactor::new(&config.redact.rules)?;
    let mut use_tags = cli_tags || !config.route.rules.is_empty() || !redactor.is_empty();

    // Signal handlers
    let reload = Arc::new(AtomicBool::new(false));
    let shutdown = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    {
        signal_hook::flag::register(signal_hook::consts::SIGHUP, Arc::clone(&reload))?;
        // SIGTERM: set flag → graceful shutdown after the current line.
        // This replaces the default handler, so SIGTERM alone won't kill the
        // process.  If poopd is blocked on a read with no data flowing, a
        // second SIGTERM or SIGKILL is needed (standard systemd behaviour
        // via TimeoutStopSec).
        signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&shutdown))?;
    }

    // Input source
    let input: Box<dyn io::Read> = if let Some(ref device_path) = device_path {
        setup_fifo(device_path)?
    } else {
        Box::new(io::stdin())
    };

    let reader = io::BufReader::new(input);
    let mut current: Option<SpoolFile> = Some(SpoolFile::open(&spool_dir, compress_level)?);

    for line in reader.split(b'\n') {
        // SIGTERM: graceful shutdown
        if shutdown.load(Ordering::Relaxed) {
            eprintln!("poopd: shutting down (SIGTERM)");
            break;
        }

        // SIGHUP: reload config and rebuild router/redactor
        if reload.swap(false, Ordering::Relaxed) {
            match load_config(
                &config_path,
                &cli_spool,
                cli_level,
                cli_rotate_mb,
                cli_rotate_sec,
            ) {
                Ok(new_config) => {
                    router = Router::new(new_config.route.rules.clone());
                    match Redactor::new(&new_config.redact.rules) {
                        Ok(r) => redactor = r,
                        Err(e) => eprintln!("poopd: bad redaction config, keeping old: {e}"),
                    }
                    use_tags =
                        cli_tags || !new_config.route.rules.is_empty() || !redactor.is_empty();
                    rotate_bytes = new_config.spool.rotate_mb * 1024 * 1024;
                    rotate_sec = new_config.spool.rotate_sec;
                    compress_level = new_config.compress.level;
                    spool_dir = new_config.spool.dir.clone();
                    eprintln!("poopd: config reloaded");
                }
                Err(e) => eprintln!("poopd: config reload failed: {e}"),
            }
        }

        let line = match line {
            Ok(l) => l,
            Err(e) => {
                eprintln!("poopd: read error: {e}");
                break;
            }
        };

        // Process line through tag/route/redact pipeline
        let output = if use_tags {
            let mut tagged = Tagged::parse(&String::from_utf8_lossy(&line));
            tagged.inject_defaults();

            match router.evaluate(&tagged) {
                Action::Drop => continue,
                Action::Keep => {}
                Action::Tee(target) => match target.as_str() {
                    "stdout" => println!("{}", tagged.to_line()),
                    "stderr" => eprintln!("{}", tagged.to_line()),
                    _ => {}
                },
            }

            if !redactor.is_empty() {
                let mut redacted = tagged.clone();
                redacted.payload = redactor.redact(&tagged.payload);
                redacted.to_line().into_bytes()
            } else {
                tagged.to_line().into_bytes()
            }
        } else {
            line
        };

        // Write with ENOSPC resilience: if no spool file, try to recover
        if current.is_none() {
            match SpoolFile::open(&spool_dir, compress_level) {
                Ok(sf) => {
                    eprintln!("poopd: spool recovered, resuming writes");
                    current = Some(sf);
                }
                Err(_) => continue,
            }
        }
        if let Some(ref mut sf) = current
            && sf.write_line(&output).is_err()
        {
            eprintln!("poopd: write error (disk full?), dropping lines");
            if let Some(sf) = current.take() {
                let _ = sf.finish();
            }
            continue;
        }

        // Rotation
        if current
            .as_ref()
            .is_some_and(|sf| should_rotate(sf, rotate_bytes, rotate_sec))
        {
            if let Some(sf) = current.take()
                && let Err(e) = sf.finish()
            {
                eprintln!("poopd: spool finish error: {e}");
            }
            match SpoolFile::open(&spool_dir, compress_level) {
                Ok(sf) => current = Some(sf),
                Err(e) => eprintln!("poopd: cannot rotate spool: {e}"),
            }
        }
    }

    // Graceful shutdown: finish the zstd frame
    if let Some(sf) = current {
        sf.finish()?;
    }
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
