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

    /// Path to zstd dictionary for decompression
    #[arg(long)]
    dict: Option<PathBuf>,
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
        if self
            .since
            .as_ref()
            .is_some_and(|since| tagged.timestamp().is_some_and(|ts| ts < *since))
        {
            return false;
        }
        if self
            .until
            .as_ref()
            .is_some_and(|until| tagged.timestamp().is_some_and(|ts| ts > *until))
        {
            return false;
        }
        if self
            .pid
            .is_some_and(|pid| tagged.pid().is_some_and(|p| p != pid))
        {
            return false;
        }
        true
    }
}

fn open_decoder(
    path: &std::path::Path,
    dict: Option<&[u8]>,
) -> Result<zstd::Decoder<'static, io::BufReader<fs::File>>> {
    let file = fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let decoder = if let Some(dict_data) = dict {
        zstd::Decoder::with_dictionary(io::BufReader::new(file), dict_data)?
    } else {
        zstd::Decoder::new(file)?
    };
    Ok(decoder)
}

fn cat_poop(path: &std::path::Path, filters: &Filters, dict: Option<&[u8]>) -> Result<()> {
    let stdout = io::stdout();
    let mut out = stdout.lock();

    if filters.is_active() {
        let decoder = open_decoder(path, dict)?;
        let reader = io::BufReader::new(decoder);
        for line in reader.lines() {
            let line = line?;
            let tagged = Tagged::parse(&line);
            if filters.matches(&tagged) {
                writeln!(out, "{line}")?;
            }
        }
    } else {
        let mut decoder = open_decoder(path, dict)?;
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

fn cat_directory(dir: &std::path::Path, filters: &Filters, dict: Option<&[u8]>) -> Result<()> {
    let files = spool::list_spool_files(dir)?;
    for f in files {
        if let Err(e) = cat_poop(&f, filters, dict) {
            eprintln!("poopcat: skipping {}: {e}", f.display());
        }
    }
    Ok(())
}

fn run(opt: Opt) -> Result<()> {
    let filters = Filters::from_opt(&opt)?;
    let dict_data = opt
        .dict
        .as_ref()
        .map(|p| fs::read(p).with_context(|| format!("loading dictionary {}", p.display())))
        .transpose()?;
    let dict = dict_data.as_deref();

    if opt.list {
        if opt.path.is_dir() {
            list_files(&opt.path)
        } else {
            println!("{}", opt.path.display());
            Ok(())
        }
    } else if opt.path.is_dir() {
        cat_directory(&opt.path, &filters, dict)
    } else {
        cat_poop(&opt.path, &filters, dict)
    }
}

fn main() {
    let opt = Opt::parse();
    if let Err(e) = run(opt) {
        eprintln!("poopcat: {e:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_filters(
        tags: &[(&str, &str)],
        since: Option<&str>,
        until: Option<&str>,
        pid: Option<u32>,
    ) -> Filters {
        Filters {
            tags: tags
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            since: since.map(|s| {
                chrono::DateTime::parse_from_rfc3339(s)
                    .unwrap()
                    .with_timezone(&chrono::Utc)
            }),
            until: until.map(|s| {
                chrono::DateTime::parse_from_rfc3339(s)
                    .unwrap()
                    .with_timezone(&chrono::Utc)
            }),
            pid,
        }
    }

    #[test]
    fn filter_by_tag() {
        let f = make_filters(&[("svc", "api")], None, None, None);
        let yes = Tagged::parse("#[svc=api,lv=trace] hello");
        let no = Tagged::parse("#[svc=web] hello");
        assert!(f.matches(&yes));
        assert!(!f.matches(&no));
    }

    #[test]
    fn filter_by_pid() {
        let f = make_filters(&[], None, None, Some(42));
        let yes = Tagged::parse("#[pid=42] hello");
        let no = Tagged::parse("#[pid=99] hello");
        let untagged = Tagged::parse("no tags");
        assert!(f.matches(&yes));
        assert!(!f.matches(&no));
        assert!(f.matches(&untagged)); // no pid tag → not excluded
    }

    #[test]
    fn filter_by_time_range() {
        let f = make_filters(
            &[],
            Some("2026-03-08T12:00:00Z"),
            Some("2026-03-08T14:00:00Z"),
            None,
        );
        let before = Tagged::parse("#[ts=2026-03-08T11:00:00.000Z] too early");
        let inside = Tagged::parse("#[ts=2026-03-08T13:00:00.000Z] just right");
        let after = Tagged::parse("#[ts=2026-03-08T15:00:00.000Z] too late");
        let no_ts = Tagged::parse("no timestamp");
        assert!(!f.matches(&before));
        assert!(f.matches(&inside));
        assert!(!f.matches(&after));
        assert!(f.matches(&no_ts)); // no ts tag → not excluded
    }

    #[test]
    fn empty_filter_matches_all() {
        let f = make_filters(&[], None, None, None);
        assert!(!f.is_active());
        assert!(f.matches(&Tagged::parse("anything")));
        assert!(f.matches(&Tagged::parse("#[svc=api] tagged")));
    }

    #[test]
    fn combined_filters() {
        let f = make_filters(
            &[("svc", "api")],
            Some("2026-03-08T12:00:00Z"),
            None,
            Some(42),
        );
        let ok = Tagged::parse("#[svc=api,pid=42,ts=2026-03-08T13:00:00.000Z] match");
        let wrong_svc = Tagged::parse("#[svc=web,pid=42,ts=2026-03-08T13:00:00.000Z] no");
        let wrong_pid = Tagged::parse("#[svc=api,pid=99,ts=2026-03-08T13:00:00.000Z] no");
        assert!(f.matches(&ok));
        assert!(!f.matches(&wrong_svc));
        assert!(!f.matches(&wrong_pid));
    }
}
