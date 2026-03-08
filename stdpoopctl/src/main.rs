use std::collections::HashMap;
use std::io::BufRead;
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{Duration, Utc};
use clap::{Parser, Subcommand};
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

fn summarize(spool_dir: &std::path::Path, minutes: u64, top: usize) -> Result<Summary> {
    let files = spool::list_spool_files(spool_dir)?;
    let cutoff = Utc::now() - Duration::minutes(minutes as i64);

    let mut freq: HashMap<String, usize> = HashMap::new();
    let mut total_lines = 0;
    let mut files_scanned = 0;

    for f in &files {
        // Simple time filter by file modification time
        let meta = std::fs::metadata(f)?;
        if let Ok(modified) = meta.modified() {
            let modified: chrono::DateTime<Utc> = modified.into();
            if modified < cutoff {
                continue;
            }
        }

        files_scanned += 1;
        let file = std::fs::File::open(f)?;
        let decoder = zstd::Decoder::new(file)?;
        let reader = std::io::BufReader::new(decoder);

        for line in reader.lines() {
            let line = line?;
            total_lines += 1;

            // Normalize the line: collapse numbers and hex to reduce cardinality
            let normalized = normalize_message(&line);
            *freq.entry(normalized).or_default() += 1;
        }
    }

    let mut sorted: Vec<_> = freq.into_iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1));
    sorted.truncate(top);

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
        let file = std::fs::File::open(f)?;
        let decoder = zstd::Decoder::new(file)?;
        let reader = std::io::BufReader::new(decoder);

        for line in reader.lines() {
            let line = line?;
            total_lines += 1;
            let lower = line.to_lowercase();
            if error_words.iter().any(|w| lower.contains(w)) {
                error_lines += 1;
            }
            unique.insert(normalize_message(&line));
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

    if dry_run {
        println!("(dry run, nothing removed)");
    } else {
        println!("removed {} files, freed {} bytes", removed, bytes_freed);
    }

    Ok(())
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
    let dict = zstd::dict::from_samples(&samples, max_size)
        .context("dictionary training failed")?;
    Ok(dict)
}

// ── Alert ──

fn send_alert(url: &str, report: &StinkReport) -> Result<()> {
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
        Cmd::Summarize {
            spool,
            minutes,
            top,
        } => {
            let spool_dir = spool.unwrap_or(config.spool.dir);
            let summary = summarize(&spool_dir, minutes, top)?;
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
            let spool_dir = spool.unwrap_or(config.spool.dir);
            let age = max_age.unwrap_or(config.spool.max_age);
            compact(&spool_dir, &age, dry_run)?;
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
        assert_eq!(
            normalize_message("error in handler"),
            "error in handler"
        );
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
