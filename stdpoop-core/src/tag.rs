use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, Utc};

/// Structured metadata attached to a log line.
///
/// Format: `#[key=value,key=value,...] payload`
#[derive(Debug, Clone, PartialEq)]
pub struct Tagged {
    pub tags: BTreeMap<String, String>,
    pub payload: String,
}

impl Tagged {
    /// Parse a line into tags + payload.
    ///
    /// If the line starts with `#[...]`, the bracketed portion is parsed as
    /// comma-separated `key=value` pairs. Everything after the closing `]`
    /// (with optional leading space) is the payload.
    ///
    /// Lines without a tag prefix are returned with an empty tag map.
    pub fn parse(line: &str) -> Self {
        if let Some(rest) = line.strip_prefix("#[") {
            if let Some(bracket_end) = rest.find(']') {
                let tag_str = &rest[..bracket_end];
                let payload = rest[bracket_end + 1..].trim_start().to_string();
                let tags = parse_kv(tag_str);
                return Self { tags, payload };
            }
        }
        Self {
            tags: BTreeMap::new(),
            payload: line.to_string(),
        }
    }

    /// Inject auto-generated tags (host, pid, ts) for any keys not already present.
    pub fn inject_defaults(&mut self) {
        if !self.tags.contains_key("host") {
            let host = hostname::get()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            self.tags.insert("host".into(), host);
        }
        if !self.tags.contains_key("pid") {
            self.tags
                .insert("pid".into(), std::process::id().to_string());
        }
        if !self.tags.contains_key("ts") {
            self.tags.insert("ts".into(), Utc::now().to_rfc3339());
        }
    }

    /// Serialize back to the `#[k=v,...] payload` format.
    pub fn to_line(&self) -> String {
        if self.tags.is_empty() {
            self.payload.clone()
        } else {
            format!("{} {}", self, self.payload)
        }
    }

    /// Check if all specified key=value pairs match this entry's tags.
    pub fn matches(&self, filter: &BTreeMap<String, String>) -> bool {
        filter
            .iter()
            .all(|(k, v)| self.tags.get(k).is_some_and(|tv| tv == v))
    }

    /// Parse a timestamp from the `ts` tag if present.
    pub fn timestamp(&self) -> Option<DateTime<Utc>> {
        self.tags
            .get("ts")
            .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
            .map(|dt| dt.with_timezone(&Utc))
    }

    /// Return the `pid` tag as u32 if present.
    pub fn pid(&self) -> Option<u32> {
        self.tags.get("pid").and_then(|p| p.parse().ok())
    }
}

impl fmt::Display for Tagged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.tags.is_empty() {
            return Ok(());
        }
        write!(f, "#[")?;
        for (i, (k, v)) in self.tags.iter().enumerate() {
            if i > 0 {
                write!(f, ",")?;
            }
            write!(f, "{k}={v}")?;
        }
        write!(f, "]")
    }
}

fn parse_kv(s: &str) -> BTreeMap<String, String> {
    s.split(',')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tagged_line() {
        let t = Tagged::parse("#[svc=api,lv=trace] connection pool acquired");
        assert_eq!(t.tags["svc"], "api");
        assert_eq!(t.tags["lv"], "trace");
        assert_eq!(t.payload, "connection pool acquired");
    }

    #[test]
    fn parse_untagged_line() {
        let t = Tagged::parse("just a plain line");
        assert!(t.tags.is_empty());
        assert_eq!(t.payload, "just a plain line");
    }

    #[test]
    fn roundtrip() {
        let line = "#[host=myhost,pid=1234,svc=api] hello world";
        let t = Tagged::parse(line);
        assert_eq!(t.to_line(), line);
    }

    #[test]
    fn inject_defaults_fills_missing() {
        let mut t = Tagged::parse("#[svc=api] payload");
        t.inject_defaults();
        assert!(t.tags.contains_key("host"));
        assert!(t.tags.contains_key("pid"));
        assert!(t.tags.contains_key("ts"));
        assert_eq!(t.tags["svc"], "api");
    }

    #[test]
    fn inject_defaults_preserves_existing() {
        let mut t = Tagged::parse("#[host=custom,pid=99,ts=2026-01-01T00:00:00Z] x");
        t.inject_defaults();
        assert_eq!(t.tags["host"], "custom");
        assert_eq!(t.tags["pid"], "99");
        assert_eq!(t.tags["ts"], "2026-01-01T00:00:00Z");
    }

    #[test]
    fn matches_filter() {
        let t = Tagged::parse("#[svc=api,lv=trace,env=prod] x");
        let mut filter = BTreeMap::new();
        filter.insert("svc".into(), "api".into());
        assert!(t.matches(&filter));
        filter.insert("lv".into(), "debug".into());
        assert!(!t.matches(&filter));
    }
}
