use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::{DateTime, Utc};

/// Construct the spool subdirectory path for a given timestamp.
///
/// Layout: `{base}/YYYY/MM/DD/HH/`
pub fn spool_dir(base: &Path, ts: &DateTime<Utc>) -> PathBuf {
    base.join(ts.format("%Y/%m/%d/%H").to_string())
}

/// Construct the full spool file path with a sequence number for uniqueness.
///
/// Format: `{dir}/{host}.{pid}.{timestamp_ms}.{seq}.poop.zst`
pub fn spool_path(base: &Path, host: &str, pid: u32, ts: &DateTime<Utc>, seq: u64) -> PathBuf {
    let dir = spool_dir(base, ts);
    dir.join(format!(
        "{host}.{pid}.{}.{seq}.poop.zst",
        ts.timestamp_millis()
    ))
}

/// Walk a spool directory tree and collect all `.poop.zst` files, sorted by path.
pub fn list_spool_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_poop_files(dir, &mut files);
    files.sort();
    Ok(files)
}

fn collect_poop_files(dir: &Path, files: &mut Vec<PathBuf>) {
    if !dir.is_dir() {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("warning: cannot read {}: {e}", dir.display());
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                eprintln!("warning: skipping entry in {}: {e}", dir.display());
                continue;
            }
        };
        let path = entry.path();
        if path.is_dir() {
            collect_poop_files(&path, files);
        } else if path.extension().is_some_and(|e| e == "zst") {
            files.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn spool_dir_format() {
        let ts = Utc.with_ymd_and_hms(2026, 3, 8, 14, 30, 0).unwrap();
        let dir = spool_dir(Path::new("/var/spool/stdpoop"), &ts);
        assert_eq!(dir, PathBuf::from("/var/spool/stdpoop/2026/03/08/14"));
    }

    #[test]
    fn spool_path_format() {
        let ts = Utc.with_ymd_and_hms(2026, 3, 8, 14, 30, 0).unwrap();
        let p = spool_path(Path::new("/var/spool/stdpoop"), "myhost", 1234, &ts, 0);
        assert!(p.to_str().unwrap().ends_with(".poop.zst"));
        assert!(p.to_str().unwrap().contains("myhost.1234."));
    }

    #[test]
    fn spool_path_seq_uniqueness() {
        let ts = Utc.with_ymd_and_hms(2026, 3, 8, 14, 30, 0).unwrap();
        let p0 = spool_path(Path::new("/tmp"), "h", 1, &ts, 0);
        let p1 = spool_path(Path::new("/tmp"), "h", 1, &ts, 1);
        assert_ne!(p0, p1);
    }
}
