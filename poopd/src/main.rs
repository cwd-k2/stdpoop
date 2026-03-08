use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use chrono::Utc;
use clap::Parser;

macro_rules! log {
    ($($arg:tt)*) => {
        eprintln!("poopd: [{}] {}", Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ"), format_args!($($arg)*))
    };
}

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

    /// Path to zstd dictionary for compression
    #[arg(long)]
    dict: Option<PathBuf>,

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
    fn open(
        spool_base: &std::path::Path,
        level: i32,
        dict: Option<&[u8]>,
        seq: u64,
        host: &str,
    ) -> Result<Self> {
        let pid = process::id();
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

/// Maximum line length (1 MB). Lines exceeding this are truncated.
const MAX_LINE_LEN: usize = 1024 * 1024;

/// Read a line from `reader`, checking the `shutdown` flag on EINTR.
///
/// Unlike `BufReader::read_until`, this does not blindly retry on
/// `ErrorKind::Interrupted`.  When SIGTERM delivers EINTR to the blocking
/// `read(2)`, this function notices the flag and returns `Ok(false)`,
/// allowing the caller to break out of the main loop.
///
/// Lines exceeding `MAX_LINE_LEN` are truncated and the remainder is
/// discarded up to (and including) the next newline.
fn read_line_interruptible(
    reader: &mut io::BufReader<Box<dyn io::Read>>,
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
fn drain_remaining(
    reader: &mut io::BufReader<Box<dyn io::Read>>,
    buf: &mut Vec<u8>,
) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', buf) {
            Ok(0) => break,
            Ok(_) => {
                // Strip trailing newline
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
    let cached_host = hostname::get()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();

    // Store CLI overrides for SIGHUP reload
    let cli_spool = opt.spool;
    let cli_level = opt.level;
    let cli_rotate_mb = opt.rotate_mb;
    let cli_rotate_sec = opt.rotate_sec;
    let cli_tags = opt.tags;
    let cli_dict = opt.dict;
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
    let dict_path = cli_dict.as_ref().or(config.compress.dict.as_ref());
    let mut dict_data = dict_path
        .map(|p| fs::read(p).with_context(|| format!("loading dictionary {}", p.display())))
        .transpose()?;
    let mut router = Router::new(config.route.rules.clone());
    let mut redactor = Redactor::new(&config.redact.rules);
    let mut use_tags = cli_tags || !config.route.rules.is_empty() || !redactor.is_empty();

    // Signal handlers
    let reload = Arc::new(AtomicBool::new(false));
    let shutdown = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    {
        // Ignore SIGPIPE — broken pipe on tee-to-stdout must not crash daemon
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
        signal_hook::flag::register(signal_hook::consts::SIGHUP, Arc::clone(&reload))?;
        signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&shutdown))?;
        // signal_hook registers handlers with SA_RESTART, which causes read(2)
        // to auto-restart after SIGTERM instead of returning EINTR.  Remove
        // SA_RESTART so our read loop can notice the shutdown flag.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            libc::sigaction(libc::SIGTERM, std::ptr::null(), &mut sa);
            sa.sa_flags &= !libc::SA_RESTART;
            libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
        }
    }

    // Input source: socket activation > --device > stdin
    // Store raw fd for non-blocking drain after SIGTERM.
    #[cfg(unix)]
    let input_raw_fd: Option<i32>;
    #[cfg(not(unix))]
    let input_raw_fd: Option<i32> = None;
    let input: Box<dyn io::Read> = if let Some(fd) = listen_fd() {
        log!("using socket-activated fd");
        #[cfg(unix)]
        {
            input_raw_fd = Some(3); // SD_LISTEN_FDS_START
        }
        fd
    } else if let Some(ref device_path) = device_path {
        let (file, raw_fd) = setup_fifo(device_path)?;
        #[cfg(unix)]
        {
            input_raw_fd = Some(raw_fd);
        }
        Box::new(file)
    } else {
        #[cfg(unix)]
        {
            input_raw_fd = None;
        }
        Box::new(io::stdin())
    };

    let mut reader = io::BufReader::new(input);
    let mut spool_seq: u64 = 0;
    let mut current: Option<SpoolFile> = Some(SpoolFile::open(
        &spool_dir,
        compress_level,
        dict_data.as_deref(),
        spool_seq,
        &cached_host,
    )?);
    spool_seq += 1;
    let mut line_buf = Vec::new();
    let mut enospc_backoff = Duration::from_secs(1);
    let mut enospc_next_retry = Instant::now();

    loop {
        // SIGTERM: graceful shutdown — drain remaining pipe buffer first
        if shutdown.load(Ordering::Relaxed) {
            log!("shutting down (SIGTERM), draining buffer");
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
                    redactor = Redactor::new(&new_config.redact.rules);
                    use_tags =
                        cli_tags || !new_config.route.rules.is_empty() || !redactor.is_empty();
                    rotate_bytes = new_config.spool.rotate_mb * 1024 * 1024;
                    rotate_sec = new_config.spool.rotate_sec;
                    compress_level = new_config.compress.level;
                    spool_dir = new_config.spool.dir.clone();
                    // CLI --dict takes precedence over config file
                    let reload_dict_path = cli_dict.as_ref().or(new_config.compress.dict.as_ref());
                    dict_data = reload_dict_path.and_then(|p| match fs::read(p) {
                        Ok(d) => Some(d),
                        Err(e) => {
                            log!("dictionary reload failed: {e}");
                            None
                        }
                    });
                    log!("config reloaded");
                }
                Err(e) => log!("config reload failed: {e}"),
            }
        }

        match read_line_interruptible(&mut reader, &mut line_buf, &shutdown) {
            Ok(true) => {}
            Ok(false) => {
                if shutdown.load(Ordering::Relaxed) {
                    log!("shutting down (SIGTERM), draining buffer");
                }
                break;
            }
            Err(e) => {
                log!("read error: {e}");
                break;
            }
        }

        let line = std::mem::take(&mut line_buf);

        // Process line through tag/route/redact pipeline
        let output = if use_tags {
            let mut tagged = Tagged::parse(&String::from_utf8_lossy(&line));
            tagged.inject_defaults(&cached_host);

            match router.evaluate(&tagged) {
                Action::Drop => continue,
                Action::Keep => {}
                Action::Tee(target) => match target.as_str() {
                    "stdout" => println!("{}", tagged.to_line()),
                    "stderr" => eprintln!("{}", tagged.to_line()),
                    other => log!("unsupported tee target: {other}"),
                },
            }

            if !redactor.is_empty() {
                let mut redacted = tagged.clone();
                redacted.payload = redactor.redact(&tagged.payload);
                for value in redacted.tags.values_mut() {
                    *value = redactor.redact(value);
                }
                redacted.to_line().into_bytes()
            } else {
                tagged.to_line().into_bytes()
            }
        } else {
            line
        };

        // Write with ENOSPC resilience: if no spool file, try to recover with backoff
        if current.is_none() {
            if Instant::now() < enospc_next_retry {
                continue; // still in backoff window, drop line
            }
            match SpoolFile::open(
                &spool_dir,
                compress_level,
                dict_data.as_deref(),
                spool_seq,
                &cached_host,
            ) {
                Ok(sf) => {
                    spool_seq += 1;
                    enospc_backoff = Duration::from_secs(1); // reset on success
                    log!("spool recovered, resuming writes");
                    current = Some(sf);
                }
                Err(_) => {
                    enospc_next_retry = Instant::now() + enospc_backoff;
                    enospc_backoff = (enospc_backoff * 2).min(Duration::from_secs(30));
                    continue;
                }
            }
        }
        if let Some(ref mut sf) = current
            && sf.write_line(&output).is_err()
        {
            log!("write error (disk full?), dropping lines");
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
                log!("spool finish error: {e}");
            }
            match SpoolFile::open(
                &spool_dir,
                compress_level,
                dict_data.as_deref(),
                spool_seq,
                &cached_host,
            ) {
                Ok(sf) => {
                    spool_seq += 1;
                    current = Some(sf);
                }
                Err(e) => log!("cannot rotate spool: {e}"),
            }
        }
    }

    // Drain remaining data from pipe buffer after SIGTERM.
    // Switch to non-blocking I/O so we don't hang waiting for new writers.
    #[cfg(unix)]
    if let Some(fd) = input_raw_fd {
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        let remaining = drain_remaining(&mut reader, &mut line_buf);
        if !remaining.is_empty() {
            log!("drained {} lines from pipe buffer", remaining.len());
            for line in remaining {
                if let Some(ref mut sf) = current {
                    let _ = sf.write_line(&line);
                }
            }
        }
    }

    // Graceful shutdown: finish the zstd frame
    if let Some(sf) = current {
        sf.finish()?;
    }
    Ok(())
}

/// Detect systemd socket activation (LISTEN_FDS protocol).
///
/// If systemd passed a FIFO fd, returns it. The first passed fd is always 3.
#[cfg(unix)]
fn listen_fd() -> Option<Box<dyn io::Read>> {
    use std::os::unix::io::FromRawFd;

    let pid: u32 = std::env::var("LISTEN_PID").ok()?.parse().ok()?;
    if pid != process::id() {
        return None;
    }
    let nfds: usize = std::env::var("LISTEN_FDS").ok()?.parse().ok()?;
    if nfds == 0 {
        return None;
    }
    // SD_LISTEN_FDS_START = 3
    let file = unsafe { fs::File::from_raw_fd(3) };
    Some(Box::new(file))
}

#[cfg(not(unix))]
fn listen_fd() -> Option<Box<dyn io::Read>> {
    None
}

/// Create a named FIFO at the given path and open it for reading.
///
/// Returns the opened File and its raw fd (for later non-blocking drain).
#[cfg(unix)]
fn setup_fifo(path: &std::path::Path) -> Result<(fs::File, i32)> {
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::io::AsRawFd;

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
    log!("listening on FIFO {}", path.display());

    // Open O_RDWR: prevents EOF when all writers disconnect.
    // The reader-side write reference keeps the pipe alive; read() blocks
    // instead of returning EOF, which is correct for a long-running daemon.
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .with_context(|| format!("opening FIFO {}", path.display()))?;
    let raw_fd = file.as_raw_fd();
    Ok((file, raw_fd))
}

#[cfg(unix)]
fn nix_mkfifo(path: &std::path::Path) -> Result<()> {
    use std::ffi::CString;
    let c_path = CString::new(path.to_str().context("non-UTF8 path")?)?;
    // 0o622: owner rw, group/other write-only (like stderr)
    let ret = unsafe { libc::mkfifo(c_path.as_ptr(), 0o622) };
    if ret != 0 {
        Err(std::io::Error::last_os_error()).with_context(|| format!("mkfifo {}", path.display()))
    } else {
        Ok(())
    }
}

#[cfg(not(unix))]
fn setup_fifo(_path: &std::path::Path) -> Result<(fs::File, i32)> {
    anyhow::bail!("/dev/stdpoop FIFO is only supported on Unix systems")
}

fn main() {
    let opt = Opt::parse();
    if let Err(e) = run(opt) {
        eprintln!("poopd: {e:#}");
        process::exit(1);
    }
}
