use std::collections::HashMap;
use std::io::BufRead;
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{Duration, Utc};
use clap::{CommandFactory, Parser, Subcommand};
use serde::Serialize;

use stdpoop_core::config::Config;
use stdpoop_core::spool;

#[derive(Parser)]
#[command(about = "stdpoop management CLI")]
struct Opt {
    #[command(subcommand)]
    cmd: Cmd,

    /// Config file path
    #[arg(long, default_value = "/etc/stdpoop/poopd.toml", global = true)]
    config: PathBuf,
}

#[derive(Subcommand)]
enum Cmd {
    /// Summarize recent spool contents (top-K frequent messages)
    Summarize {
        /// Spool directory
        #[arg(long)]
        spool: Option<PathBuf>,
        /// Look back this many minutes
        #[arg(long, default_value_t = 60)]
        minutes: u64,
        /// Number of top messages to show
        #[arg(long, default_value_t = 10)]
        top: usize,
        /// Use Count-Min Sketch for frequency (bounded memory for high cardinality)
        #[arg(long)]
        sketch: bool,
        /// Cluster similar messages via MinHash/LSH before counting
        #[arg(long)]
        cluster: bool,
    },
    /// Compute stink score for recent spool data
    Stink {
        /// Spool directory
        #[arg(long)]
        spool: Option<PathBuf>,
        /// Look back this many minutes
        #[arg(long, default_value_t = 60)]
        minutes: u64,
        /// Send webhook alert if score exceeds threshold
        #[arg(long)]
        alert: bool,
        /// Override webhook URL from config
        #[arg(long)]
        webhook: Option<String>,
    },
    /// Train a zstd dictionary from recent spool data
    TrainDict {
        /// Spool directory
        #[arg(long)]
        spool: Option<PathBuf>,
        /// Output dictionary path
        #[arg(long, default_value = "/etc/stdpoop/dict.zstd")]
        output: PathBuf,
        /// Maximum dictionary size in bytes
        #[arg(long, default_value_t = 65536)]
        max_size: usize,
        /// Look back this many minutes for training samples
        #[arg(long, default_value_t = 60)]
        minutes: u64,
        /// Maximum number of samples to collect
        #[arg(long, default_value_t = 1000)]
        max_samples: usize,
    },
    /// Compact old spool files (remove files older than max_age)
    Compact {
        /// Spool directory
        #[arg(long)]
        spool: Option<PathBuf>,
        /// Max age (e.g., "3d", "24h")
        #[arg(long)]
        max_age: Option<String>,
        /// Dry run: show what would be deleted
        #[arg(long)]
        dry_run: bool,
    },
    /// Generate shell completions
    Completions {
        /// Shell type
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
    /// Ship spool files to an external system (S3, syslog, or custom command)
    Ship {
        /// Spool directory
        #[arg(long)]
        spool: Option<PathBuf>,
        /// Look back this many minutes
        #[arg(long, default_value_t = 60)]
        minutes: u64,
        /// Backend: s3, syslog, command (overrides config)
        #[arg(long)]
        backend: Option<String>,
        /// Delete shipped files (overrides config)
        #[arg(long)]
        delete: bool,
        /// Dry run: show what would be shipped
        #[arg(long)]
        dry_run: bool,
        /// Path to zstd dictionary for decompression (syslog backend)
        #[arg(long)]
        dict: Option<PathBuf>,
    },
}

// ── Summarize ──

#[derive(Debug, Serialize)]
struct Summary {
    files_scanned: usize,
    total_lines: usize,
    unique_patterns: usize,
    top_messages: Vec<MessageCount>,
}

#[derive(Debug, Serialize)]
struct MessageCount {
    pattern: String,
    count: usize,
}

fn summarize(
    spool_dir: &std::path::Path,
    minutes: u64,
    top: usize,
    use_sketch: bool,
    use_cluster: bool,
) -> Result<Summary> {
    let files = spool::list_spool_files(spool_dir)?;
    let cutoff = Utc::now() - Duration::minutes(minutes as i64);

    let mut total_lines = 0;
    let mut files_scanned = 0;

    // Collect frequencies: either HashMap or CMS-backed TopK
    let mut freq: Option<HashMap<String, usize>> = if use_sketch {
        None
    } else {
        Some(HashMap::new())
    };
    let mut topk: Option<stdpoop_core::sketch::TopK> = if use_sketch {
        Some(stdpoop_core::sketch::TopK::new(top, 2048, 4))
    } else {
        None
    };

    for f in &files {
        let meta = std::fs::metadata(f)?;
        if let Ok(modified) = meta.modified() {
            let modified: chrono::DateTime<Utc> = modified.into();
            if modified < cutoff {
                continue;
            }
        }

        files_scanned += 1;
        let file = match std::fs::File::open(f) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("stdpoopctl: skipping {}: {e}", f.display());
                continue;
            }
        };
        let decoder = match zstd::Decoder::new(file) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("stdpoopctl: skipping corrupt {}: {e}", f.display());
                continue;
            }
        };
        let reader = std::io::BufReader::new(decoder);

        for line in reader.lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break, // truncated zstd frame
            };
            total_lines += 1;
            let normalized = normalize_message(&line);

            if let Some(ref mut f) = freq {
                *f.entry(normalized).or_default() += 1;
            } else if let Some(ref mut tk) = topk {
                tk.insert(&normalized);
            }
        }
    }

    let sorted: Vec<(String, usize)> = if let Some(freq) = freq {
        let working = if use_cluster {
            stdpoop_core::sketch::cluster_patterns(freq, 0.4)
        } else {
            freq.into_iter().collect()
        };
        let mut v = working;
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v.truncate(top);
        v
    } else {
        // TopK path (sketch mode)
        topk.unwrap()
            .into_sorted()
            .into_iter()
            .map(|(k, v)| (k, v as usize))
            .collect()
    };

    Ok(Summary {
        files_scanned,
        total_lines,
        unique_patterns: sorted.len(),
        top_messages: sorted
            .into_iter()
            .map(|(pattern, count)| MessageCount { pattern, count })
            .collect(),
    })
}

/// Normalize a message by collapsing numbers, hex strings, and UUIDs.
fn normalize_message(msg: &str) -> String {
    let mut result = String::with_capacity(msg.len());
    let mut chars = msg.chars().peekable();

    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            // Consume all consecutive digits/hex-like chars
            while chars
                .peek()
                .is_some_and(|c| c.is_ascii_hexdigit() || *c == '-')
            {
                chars.next();
            }
            result.push_str("<N>");
        } else {
            result.push(c);
        }
    }

    result
}

// ── Stink Score ──

#[derive(Debug, Serialize)]
struct StinkReport {
    spool: String,
    files: usize,
    total_lines: usize,
    error_lines: usize,
    unique_patterns: usize,
    score: u32,
    level: String,
}

/// Maximum unique patterns tracked by stink to bound memory usage.
const STINK_MAX_UNIQUE: usize = 100_000;

fn stink(spool_dir: &std::path::Path, minutes: u64) -> Result<StinkReport> {
    let files = spool::list_spool_files(spool_dir)?;
    let cutoff = Utc::now() - Duration::minutes(minutes as i64);

    let mut total_lines: usize = 0;
    let mut error_lines: usize = 0;
    let mut unique: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut files_counted = 0;

    let error_words = ["error", "fatal", "panic", "exception", "fail", "critical"];

    for f in &files {
        let meta = std::fs::metadata(f)?;
        if let Ok(modified) = meta.modified() {
            let modified: chrono::DateTime<Utc> = modified.into();
            if modified < cutoff {
                continue;
            }
        }

        files_counted += 1;
        let file = match std::fs::File::open(f) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("stdpoopctl: skipping {}: {e}", f.display());
                continue;
            }
        };
        let decoder = match zstd::Decoder::new(file) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("stdpoopctl: skipping corrupt {}: {e}", f.display());
                continue;
            }
        };
        let reader = std::io::BufReader::new(decoder);

        for line in reader.lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            total_lines += 1;
            let lower = line.to_lowercase();
            if error_words.iter().any(|w| lower.contains(w)) {
                error_lines += 1;
            }
            if unique.len() < STINK_MAX_UNIQUE {
                unique.insert(normalize_message(&line));
            }
        }
    }

    let score = if total_lines == 0 {
        0
    } else {
        let error_density = error_lines as f64 / total_lines as f64;
        let volume_factor = (total_lines as f64).log10().min(5.0) * 20.0;
        let novelty_ratio = unique.len() as f64 / total_lines as f64;
        let raw = volume_factor * (1.0 + error_density * 10.0) + novelty_ratio * 20.0;
        (raw as u32).min(100)
    };

    let level = match score {
        0..=20 => "FRESH",
        21..=50 => "RIPE",
        51..=80 => "FUNKY",
        _ => "BIOHAZARD",
    }
    .to_string();

    Ok(StinkReport {
        spool: spool_dir.to_string_lossy().into_owned(),
        files: files_counted,
        total_lines,
        error_lines,
        unique_patterns: unique.len(),
        score,
        level,
    })
}

// ── Compact ──

fn compact(spool_dir: &std::path::Path, max_age_str: &str, dry_run: bool) -> Result<()> {
    let hours = parse_duration_hours(max_age_str)?;
    let cutoff = Utc::now() - Duration::hours(hours);
    let files = spool::list_spool_files(spool_dir)?;
    let mut removed = 0;
    let mut bytes_freed: u64 = 0;

    for f in &files {
        let meta = std::fs::metadata(f)?;
        if let Ok(modified) = meta.modified() {
            let modified: chrono::DateTime<Utc> = modified.into();
            if modified < cutoff {
                let size = meta.len();
                if dry_run {
                    println!("would remove: {} ({} bytes)", f.display(), size);
                } else {
                    std::fs::remove_file(f)?;
                    removed += 1;
                    bytes_freed += size;
                }
            }
        }
    }

    // Clean up empty directories bottom-up
    if !dry_run {
        remove_empty_dirs(spool_dir);
    }

    if dry_run {
        println!("(dry run, nothing removed)");
    } else {
        println!("removed {} files, freed {} bytes", removed, bytes_freed);
    }

    Ok(())
}

/// Remove empty directories bottom-up under `dir`, leaving `dir` itself.
fn remove_empty_dirs(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_empty_dirs(&path);
            // Try removing — fails silently if not empty
            let _ = std::fs::remove_dir(&path);
        }
    }
}

fn parse_duration_hours(s: &str) -> Result<i64> {
    if let Some(days) = s.strip_suffix('d') {
        Ok(days.parse::<i64>().context("invalid duration")? * 24)
    } else if let Some(hours) = s.strip_suffix('h') {
        Ok(hours.parse::<i64>().context("invalid duration")?)
    } else {
        anyhow::bail!("duration must end with 'd' or 'h' (e.g., '3d', '24h')")
    }
}

// ── Train Dict ──

fn train_dict(
    spool_dir: &std::path::Path,
    minutes: u64,
    max_samples: usize,
    max_size: usize,
) -> Result<Vec<u8>> {
    let files = spool::list_spool_files(spool_dir)?;
    let cutoff = Utc::now() - Duration::minutes(minutes as i64);
    let mut samples: Vec<Vec<u8>> = Vec::new();

    for f in &files {
        if samples.len() >= max_samples {
            break;
        }
        let meta = std::fs::metadata(f)?;
        if let Ok(modified) = meta.modified() {
            let modified: chrono::DateTime<Utc> = modified.into();
            if modified < cutoff {
                continue;
            }
        }

        let file = std::fs::File::open(f)?;
        let decoder = zstd::Decoder::new(file)?;
        let reader = std::io::BufReader::new(decoder);

        for line in reader.lines() {
            if samples.len() >= max_samples {
                break;
            }
            samples.push(line?.into_bytes());
        }
    }

    if samples.is_empty() {
        anyhow::bail!("no samples found — check spool directory and time range");
    }

    eprintln!(
        "stdpoopctl: training dictionary from {} samples",
        samples.len()
    );
    let dict =
        zstd::dict::from_samples(&samples, max_size).context("dictionary training failed")?;
    Ok(dict)
}

// ── Alert ──

// ── Ship ──

#[derive(Debug, Serialize)]
struct ShipReport {
    backend: String,
    files_shipped: usize,
    files_deleted: usize,
    bytes_shipped: u64,
}

fn ship(
    spool_dir: &std::path::Path,
    minutes: u64,
    config: &stdpoop_core::config::ShipConfig,
    delete: bool,
    dry_run: bool,
    dict_data: Option<&[u8]>,
) -> Result<ShipReport> {
    let files = spool::list_spool_files(spool_dir)?;
    let cutoff = Utc::now() - Duration::minutes(minutes as i64);

    let mut shipped = 0;
    let mut deleted = 0;
    let mut bytes: u64 = 0;

    for f in &files {
        let meta = std::fs::metadata(f)?;
        if let Ok(modified) = meta.modified() {
            let modified: chrono::DateTime<Utc> = modified.into();
            if modified < cutoff {
                continue;
            }
        }

        let size = meta.len();

        if dry_run {
            println!(
                "would ship: {} ({} bytes) via {}",
                f.display(),
                size,
                config.backend
            );
            shipped += 1;
            bytes += size;
            continue;
        }

        match config.backend.as_str() {
            "s3" => ship_s3(f, spool_dir, &config.s3)?,
            "syslog" => ship_syslog(f, &config.syslog, dict_data)?,
            "command" => ship_command(f, &config.command)?,
            other => anyhow::bail!("unknown ship backend: {other}"),
        }

        eprintln!("stdpoopctl: shipped {}", f.display());
        shipped += 1;
        bytes += size;

        if delete {
            std::fs::remove_file(f)?;
            deleted += 1;
        }
    }

    Ok(ShipReport {
        backend: config.backend.clone(),
        files_shipped: shipped,
        files_deleted: deleted,
        bytes_shipped: bytes,
    })
}

/// Ship a compressed spool file to S3 via `aws s3 cp`.
fn ship_s3(
    file: &std::path::Path,
    spool_dir: &std::path::Path,
    cfg: &stdpoop_core::config::S3ShipConfig,
) -> Result<()> {
    if cfg.bucket.is_empty() {
        anyhow::bail!("ship.s3.bucket is not configured");
    }
    let relative = file
        .strip_prefix(spool_dir)
        .unwrap_or(file.file_name().map(std::path::Path::new).unwrap_or(file));
    let s3_key = format!("s3://{}/{}{}", cfg.bucket, cfg.prefix, relative.display());

    let mut args = vec!["s3", "cp", file.to_str().unwrap_or(""), &s3_key];
    let endpoint_arg;
    if let Some(ref endpoint) = cfg.endpoint {
        endpoint_arg = format!("--endpoint-url={endpoint}");
        args.push(&endpoint_arg);
    }

    let output = std::process::Command::new("aws")
        .args(&args)
        .output()
        .context("ship.s3 requires the AWS CLI — install it or use backend = \"command\"")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("aws s3 cp failed: {}", stderr.trim());
    }
    Ok(())
}

/// Parse `host:port` with IPv6 bracket notation support.
///
/// Accepts:
///   - `host:port`       → Some(("host", "port"))
///   - `[::1]:514`       → Some(("::1", "514"))
///   - `host` / `[::1]`  → None
fn parse_host_port(s: &str) -> Option<(&str, &str)> {
    if let Some(rest) = s.strip_prefix('[') {
        // [host]:port
        let (host, after) = rest.split_once(']')?;
        let port = after.strip_prefix(':')?;
        if port.is_empty() {
            return None;
        }
        Some((host, port))
    } else {
        // Plain host:port — but only if exactly one colon (avoids bare IPv6)
        let (host, port) = s.rsplit_once(':')?;
        if host.contains(':') || port.is_empty() {
            return None;
        }
        Some((host, port))
    }
}

/// Ship spool contents to syslog via the `logger` command.
/// Decompresses the file and pipes lines to logger's stdin.
fn ship_syslog(
    file: &std::path::Path,
    cfg: &stdpoop_core::config::SyslogShipConfig,
    dict: Option<&[u8]>,
) -> Result<()> {
    use std::io::Write;

    let f = std::fs::File::open(file).with_context(|| format!("opening {}", file.display()))?;
    let decoder = if let Some(d) = dict {
        zstd::Decoder::with_dictionary(std::io::BufReader::new(f), d)?
    } else {
        zstd::Decoder::new(f)?
    };
    let reader = std::io::BufReader::new(decoder);

    let mut args: Vec<String> = vec![
        "-p".to_string(),
        format!("{}.info", cfg.facility),
        "-t".to_string(),
        cfg.tag.clone(),
    ];
    if let Some(ref server) = cfg.server {
        if let Some((host, port)) = parse_host_port(server) {
            args.extend([
                "-n".to_string(),
                host.to_string(),
                "-P".to_string(),
                port.to_string(),
            ]);
        } else {
            // Bare hostname or IPv6 without port — strip brackets if present
            let host = server
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or(server);
            args.extend(["-n".to_string(), host.to_string()]);
        }
    }

    let mut child = std::process::Command::new("logger")
        .args(&args)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .context("ship.syslog requires the `logger` command")?;

    {
        let stdin = child.stdin.as_mut().context("logger stdin")?;
        for line in reader.lines() {
            writeln!(stdin, "{}", line?)?;
        }
    }

    let status = child.wait()?;
    if !status.success() {
        anyhow::bail!("logger exited with {status}");
    }
    Ok(())
}

/// Ship via an arbitrary command, passing file paths as positional arguments.
///
/// The command is executed as `sh -c "$run" -- "$file" "$basename"`.
/// Use `$1` for the full path and `$2` for the filename in `ship.command.run`.
fn ship_command(
    file: &std::path::Path,
    cfg: &stdpoop_core::config::CommandShipConfig,
) -> Result<()> {
    if cfg.run.is_empty() {
        anyhow::bail!("ship.command.run is not configured");
    }
    if cfg.run.contains("{file}") || cfg.run.contains("{basename}") {
        anyhow::bail!(
            "ship.command.run uses deprecated {{file}}/{{basename}} templates. \
             Use $1 (full path) and $2 (basename) instead. \
             Example: run = 'cp -- \"$1\" /backup/\"$2\"'"
        );
    }

    let file_str = file.display().to_string();
    let basename = file.file_name().unwrap_or_default().to_str().unwrap_or("");

    let output = std::process::Command::new("sh")
        .args(["-c", &cfg.run, "--", &file_str, basename])
        .output()
        .with_context(|| format!("running ship command: {}", cfg.run))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("ship command failed: {}", stderr.trim());
    }
    Ok(())
}

// ── Alert ──

fn send_alert(url: &str, report: &StinkReport) -> Result<()> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        anyhow::bail!(
            "webhook URL must use http:// or https:// scheme, got: {}",
            url.split(':').next().unwrap_or("(empty)")
        );
    }

    let payload = serde_json::json!({
        "text": format!(
            "stdpoop {}: score {}/100 ({} files, {} lines, {} errors)",
            report.level, report.score, report.files, report.total_lines, report.error_lines
        ),
        "stink_report": report,
    });

    let output = std::process::Command::new("curl")
        .args([
            "-sfS",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            "-H",
            "Content-Type: application/json",
            "-d",
            &payload.to_string(),
            url,
        ])
        .output()
        .context("webhook requires curl — install it or pipe stink output manually")?;

    let http_code = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        eprintln!("stdpoopctl: alert sent (HTTP {})", http_code.trim());
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("webhook POST failed: {}", stderr.trim());
    }
    Ok(())
}

// ── Main ──

fn run(opt: Opt) -> Result<()> {
    let config = Config::load(&opt.config)?;

    match opt.cmd {
        Cmd::Completions { shell } => {
            let mut cmd = Opt::command();
            clap_complete::generate(shell, &mut cmd, "stdpoopctl", &mut std::io::stdout());
            return Ok(());
        }
        Cmd::Summarize {
            spool,
            minutes,
            top,
            sketch,
            cluster,
        } => {
            let spool_dir = spool.unwrap_or(config.spool.dir);
            let summary = summarize(&spool_dir, minutes, top, sketch, cluster)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        Cmd::Stink {
            spool,
            minutes,
            alert,
            webhook,
        } => {
            let spool_dir = spool.unwrap_or(config.spool.dir);
            let report = stink(&spool_dir, minutes)?;
            println!("{}", serde_json::to_string_pretty(&report)?);

            if alert && report.score >= config.alert.stink_threshold {
                let url = webhook
                    .as_deref()
                    .or(config.alert.webhook.as_deref())
                    .context("--alert requires a webhook URL (set in config or via --webhook)")?;
                send_alert(url, &report)?;
            } else if alert {
                eprintln!(
                    "stdpoopctl: score {} below threshold {}, no alert sent",
                    report.score, config.alert.stink_threshold
                );
            }
        }
        Cmd::TrainDict {
            spool,
            output,
            max_size,
            minutes,
            max_samples,
        } => {
            let spool_dir = spool.unwrap_or(config.spool.dir);
            let dict = train_dict(&spool_dir, minutes, max_samples, max_size)?;
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            std::fs::write(&output, &dict)
                .with_context(|| format!("writing dictionary to {}", output.display()))?;
            eprintln!(
                "stdpoopctl: dictionary written to {} ({} bytes)",
                output.display(),
                dict.len()
            );
        }
        Cmd::Compact {
            spool,
            max_age,
            dry_run,
        } => {
            let spool_dir = spool.unwrap_or(config.spool.dir.clone());
            let age = max_age.unwrap_or(config.spool.max_age);
            compact(&spool_dir, &age, dry_run)?;
        }
        Cmd::Ship {
            spool,
            minutes,
            backend,
            delete,
            dry_run,
            dict,
        } => {
            let spool_dir = spool.unwrap_or(config.spool.dir.clone());
            let mut ship_config = config.ship;
            if let Some(b) = backend {
                ship_config.backend = b;
            }
            let do_delete = delete || ship_config.after == "delete";
            let dict_path = dict.or(config.compress.dict);
            let dict_data = dict_path
                .map(|p| {
                    std::fs::read(&p).with_context(|| format!("loading dictionary {}", p.display()))
                })
                .transpose()?;
            let report = ship(
                &spool_dir,
                minutes,
                &ship_config,
                do_delete,
                dry_run,
                dict_data.as_deref(),
            )?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
    }

    Ok(())
}

fn main() {
    let opt = Opt::parse();
    if let Err(e) = run(opt) {
        eprintln!("stdpoopctl: {e:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_collapses_digits() {
        assert_eq!(normalize_message("port 8080"), "port <N>");
    }

    #[test]
    fn normalize_collapses_hex_and_uuid() {
        assert_eq!(
            normalize_message("req=550e8400-e29b-41d4-a716-446655440000"),
            "req=<N>"
        );
    }

    #[test]
    fn normalize_preserves_words() {
        assert_eq!(normalize_message("error in handler"), "error in handler");
    }

    #[test]
    fn parse_duration_days() {
        assert_eq!(parse_duration_hours("3d").unwrap(), 72);
    }

    #[test]
    fn parse_duration_hours_ok() {
        assert_eq!(parse_duration_hours("12h").unwrap(), 12);
    }

    #[test]
    fn parse_duration_invalid() {
        assert!(parse_duration_hours("3m").is_err());
    }

    #[test]
    fn ship_command_backend_copies_file() {
        use stdpoop_core::config::{CommandShipConfig, S3ShipConfig, ShipConfig, SyslogShipConfig};

        // Create a fake spool file
        let spool = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let spool_sub = spool.path().join("2026/03/08/14");
        std::fs::create_dir_all(&spool_sub).unwrap();
        let fake_file = spool_sub.join("test.1234.0.poop.zst");

        // Write a valid zstd-compressed file
        let mut encoder =
            zstd::Encoder::new(std::fs::File::create(&fake_file).unwrap(), 1).unwrap();
        std::io::Write::write_all(&mut encoder, b"shipped line\n").unwrap();
        encoder.finish().unwrap();

        let dest_path = dest.path().join("copied.poop.zst");
        let ship_config = ShipConfig {
            backend: "command".into(),
            after: "keep".into(),
            s3: S3ShipConfig::default(),
            syslog: SyslogShipConfig::default(),
            command: CommandShipConfig {
                run: format!("cp -- \"$1\" {}", dest_path.display()),
            },
        };

        let report = ship(spool.path(), 9999, &ship_config, false, false, None).unwrap();
        assert_eq!(report.files_shipped, 1);
        assert_eq!(report.files_deleted, 0);
        assert!(dest_path.exists(), "file should be copied to destination");
    }

    #[test]
    fn ship_dry_run_does_not_copy() {
        use stdpoop_core::config::{CommandShipConfig, S3ShipConfig, ShipConfig, SyslogShipConfig};

        let spool = tempfile::tempdir().unwrap();
        let spool_sub = spool.path().join("2026/03/08/14");
        std::fs::create_dir_all(&spool_sub).unwrap();
        let fake_file = spool_sub.join("dry.0.0.poop.zst");
        std::fs::write(&fake_file, b"not-valid-zst-but-dry-run").unwrap();

        let ship_config = ShipConfig {
            backend: "command".into(),
            after: "keep".into(),
            s3: S3ShipConfig::default(),
            syslog: SyslogShipConfig::default(),
            command: CommandShipConfig {
                run: "false".into(), // would fail if actually run
            },
        };

        let report = ship(spool.path(), 9999, &ship_config, false, true, None).unwrap();
        assert_eq!(report.files_shipped, 1);
        assert!(fake_file.exists(), "file should not be deleted in dry run");
    }

    #[test]
    fn ship_delete_removes_file() {
        use stdpoop_core::config::{CommandShipConfig, S3ShipConfig, ShipConfig, SyslogShipConfig};

        let spool = tempfile::tempdir().unwrap();
        let spool_sub = spool.path().join("2026/03/08/14");
        std::fs::create_dir_all(&spool_sub).unwrap();
        let fake_file = spool_sub.join("del.0.0.poop.zst");

        let mut encoder =
            zstd::Encoder::new(std::fs::File::create(&fake_file).unwrap(), 1).unwrap();
        std::io::Write::write_all(&mut encoder, b"goodbye\n").unwrap();
        encoder.finish().unwrap();

        let ship_config = ShipConfig {
            backend: "command".into(),
            after: "keep".into(),
            s3: S3ShipConfig::default(),
            syslog: SyslogShipConfig::default(),
            command: CommandShipConfig {
                run: "true".into(), // always succeeds
            },
        };

        let report = ship(spool.path(), 9999, &ship_config, true, false, None).unwrap();
        assert_eq!(report.files_shipped, 1);
        assert_eq!(report.files_deleted, 1);
        assert!(!fake_file.exists(), "file should be deleted after shipping");
    }

    #[test]
    fn ship_command_rejects_legacy_template() {
        use stdpoop_core::config::CommandShipConfig;

        let cfg = CommandShipConfig {
            run: "cp {file} /backup/".into(),
        };
        let result = ship_command(std::path::Path::new("/tmp/test.poop.zst"), &cfg);
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("deprecated"),
            "should mention deprecated: {err}"
        );
    }

    #[test]
    fn parse_host_port_ipv4() {
        assert_eq!(
            parse_host_port("syslog.local:514"),
            Some(("syslog.local", "514"))
        );
        assert_eq!(
            parse_host_port("192.168.1.1:5514"),
            Some(("192.168.1.1", "5514"))
        );
    }

    #[test]
    fn parse_host_port_ipv6() {
        assert_eq!(parse_host_port("[::1]:514"), Some(("::1", "514")));
        assert_eq!(
            parse_host_port("[2001:db8::1]:5514"),
            Some(("2001:db8::1", "5514"))
        );
    }

    #[test]
    fn parse_host_port_no_port() {
        assert_eq!(parse_host_port("syslog.local"), None);
        assert_eq!(parse_host_port("[::1]"), None);
        assert_eq!(parse_host_port("::1"), None); // bare IPv6 without brackets
    }

    #[test]
    fn parse_host_port_edge_cases() {
        assert_eq!(parse_host_port("host:"), None); // empty port
        assert_eq!(parse_host_port("[::1]:"), None); // empty port with brackets
    }

    #[test]
    fn stink_level_boundaries() {
        // Level names at boundaries
        let level = |s: u32| match s {
            0..=20 => "FRESH",
            21..=50 => "RIPE",
            51..=80 => "FUNKY",
            _ => "BIOHAZARD",
        };
        assert_eq!(level(0), "FRESH");
        assert_eq!(level(20), "FRESH");
        assert_eq!(level(21), "RIPE");
        assert_eq!(level(50), "RIPE");
        assert_eq!(level(51), "FUNKY");
        assert_eq!(level(80), "FUNKY");
        assert_eq!(level(81), "BIOHAZARD");
        assert_eq!(level(100), "BIOHAZARD");
    }
}
