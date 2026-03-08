use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use clap::Parser;

use stdpoop_core::spool;
use stdpoop_core::tag::Tagged;

#[derive(Parser)]
#[command(about = "View stdpoop spool files")]
struct Opt {
    /// Path to a .poop.zst file, or a spool directory to list/cat
    path: PathBuf,

    /// Filter by tag (key=value), can be repeated
    #[arg(long = "tag", short = 't')]
    tags: Vec<String>,

    /// Filter: only show lines after this time (RFC 3339)
    #[arg(long)]
    since: Option<String>,

    /// Filter: only show lines before this time (RFC 3339)
    #[arg(long)]
    until: Option<String>,

    /// Filter by PID
    #[arg(long)]
    pid: Option<u32>,

    /// List files only, don't print contents
    #[arg(long, short = 'l')]
    list: bool,
}

struct Filters {
    tags: BTreeMap<String, String>,
    since: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    pid: Option<u32>,
}

impl Filters {
    fn from_opt(opt: &Opt) -> Result<Self> {
        let tags = opt
            .tags
            .iter()
            .filter_map(|s| {
                let (k, v) = s.split_once('=')?;
                Some((k.to_string(), v.to_string()))
            })
            .collect();

        let since = opt
            .since
            .as_ref()
            .map(|s| {
                DateTime::parse_from_rfc3339(s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .context("invalid --since timestamp")
            })
            .transpose()?;

        let until = opt
            .until
            .as_ref()
            .map(|s| {
                DateTime::parse_from_rfc3339(s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .context("invalid --until timestamp")
            })
            .transpose()?;

        Ok(Self {
            tags,
            since,
            until,
            pid: opt.pid,
        })
    }

    fn is_active(&self) -> bool {
        !self.tags.is_empty() || self.since.is_some() || self.until.is_some() || self.pid.is_some()
    }

    fn matches(&self, tagged: &Tagged) -> bool {
        if !tagged.matches(&self.tags) {
            return false;
        }
        if let Some(since) = &self.since {
            if let Some(ts) = tagged.timestamp() {
                if ts < *since {
                    return false;
                }
            }
        }
        if let Some(until) = &self.until {
            if let Some(ts) = tagged.timestamp() {
                if ts > *until {
                    return false;
                }
            }
        }
        if let Some(pid) = self.pid {
            if let Some(entry_pid) = tagged.pid() {
                if entry_pid != pid {
                    return false;
                }
            }
        }
        true
    }
}

fn cat_poop(path: &std::path::Path, filters: &Filters) -> Result<()> {
    let file = fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let decoder = zstd::Decoder::new(file)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();

    if filters.is_active() {
        // Line-by-line filtering
        let reader = io::BufReader::new(decoder);
        for line in reader.lines() {
            let line = line?;
            let tagged = Tagged::parse(&line);
            if filters.matches(&tagged) {
                writeln!(out, "{line}")?;
            }
        }
    } else {
        // Fast path: stream without parsing
        let mut decoder = zstd::Decoder::new(fs::File::open(path)?)?;
        let mut buf = [0u8; 8192];
        loop {
            let n = decoder.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
        }
    }

    Ok(())
}

fn list_files(dir: &std::path::Path) -> Result<()> {
    let files = spool::list_spool_files(dir)?;
    for f in files {
        println!("{}", f.display());
    }
    Ok(())
}

fn cat_directory(dir: &std::path::Path, filters: &Filters) -> Result<()> {
    let files = spool::list_spool_files(dir)?;
    for f in files {
        cat_poop(&f, filters)?;
    }
    Ok(())
}

fn run(opt: Opt) -> Result<()> {
    let filters = Filters::from_opt(&opt)?;

    if opt.list {
        if opt.path.is_dir() {
            list_files(&opt.path)
        } else {
            println!("{}", opt.path.display());
            Ok(())
        }
    } else if opt.path.is_dir() {
        cat_directory(&opt.path, &filters)
    } else {
        cat_poop(&opt.path, &filters)
    }
}

fn main() {
    let opt = Opt::parse();
    if let Err(e) = run(opt) {
        eprintln!("poopcat: {e:#}");
        std::process::exit(1);
    }
}
