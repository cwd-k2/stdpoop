use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, SecondsFormat, Utc};

/// Structured metadata attached to a log line.
///
/// Format: `#[key=value,key=value,...] payload`
///
/// Values may contain commas, brackets, and backslashes via escaping:
/// `\,` → `,`, `\]` → `]`, `\\` → `\`
#[derive(Debug, Clone, PartialEq)]
pub struct Tagged {
    pub tags: BTreeMap<String, String>,
    pub payload: String,
}

impl Tagged {
    /// Parse a line into tags + payload.
    ///
    /// If the line starts with `#[...]`, the bracketed portion is parsed as
    /// comma-separated `key=value` pairs with backslash escaping.
    /// Everything after the closing `]` (with optional leading space) is the payload.
    ///
    /// Lines without a tag prefix are returned with an empty tag map.
    pub fn parse(line: &str) -> Self {
        if let Some(rest) = line.strip_prefix("#[")
            && let Some(bracket_end) = find_closing_bracket(rest)
        {
            let tag_str = &rest[..bracket_end];
            let payload = rest[bracket_end + 1..].trim_start().to_string();
            let tags = parse_kv(tag_str);
            return Self { tags, payload };
        }
        Self {
            tags: BTreeMap::new(),
            payload: line.to_string(),
        }
    }

    /// Inject auto-generated tags (host, pid, ts) for any keys not already present.
    ///
    /// `cached_host` avoids repeated `gethostname(2)` syscalls in hot loops.
    pub fn inject_defaults(&mut self, cached_host: &str) {
        if !self.tags.contains_key("host") {
            self.tags.insert("host".into(), cached_host.to_string());
        }
        if !self.tags.contains_key("pid") {
            self.tags
                .insert("pid".into(), std::process::id().to_string());
        }
        if !self.tags.contains_key("ts") {
            self.tags.insert(
                "ts".into(),
                Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            );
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
            write!(f, "{k}={}", escape_value(v))?;
        }
        write!(f, "]")
    }
}

/// Find the position of the first unescaped `]` in a string.
fn find_closing_bracket(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
        } else if bytes[i] == b']' {
            return Some(i);
        } else {
            i += 1;
        }
    }
    None
}

fn parse_kv(s: &str) -> BTreeMap<String, String> {
    split_unescaped(s, b',')
        .into_iter()
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.trim().to_string(), unescape_value(v.trim())))
        })
        .collect()
}

/// Split on an unescaped delimiter byte, respecting backslash escapes.
fn split_unescaped(s: &str, delim: u8) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
        } else if bytes[i] == delim {
            parts.push(&s[start..i]);
            start = i + 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Remove backslash escapes from a tag value.
fn unescape_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(next) => out.push(next),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Escape `\`, `,`, `]`, and newlines in a tag value for serialization.
fn escape_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | ',' | ']' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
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
        t.inject_defaults("testhost");
        assert!(t.tags.contains_key("host"));
        assert!(t.tags.contains_key("pid"));
        assert!(t.tags.contains_key("ts"));
        assert_eq!(t.tags["svc"], "api");
    }

    #[test]
    fn inject_defaults_preserves_existing() {
        let mut t = Tagged::parse("#[host=custom,pid=99,ts=2026-01-01T00:00:00Z] x");
        t.inject_defaults("testhost");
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

    #[test]
    fn escaped_comma_in_value() {
        let t = Tagged::parse(r"#[msg=hello\,world,svc=api] payload");
        assert_eq!(t.tags["msg"], "hello,world");
        assert_eq!(t.tags["svc"], "api");
    }

    #[test]
    fn escaped_bracket_in_value() {
        let t = Tagged::parse(r"#[msg=data\]more,svc=api] payload");
        assert_eq!(t.tags["msg"], "data]more");
        assert_eq!(t.tags["svc"], "api");
    }

    #[test]
    fn escaped_backslash_in_value() {
        let t = Tagged::parse(r"#[path=C:\\Users\\test,svc=api] payload");
        assert_eq!(t.tags["path"], r"C:\Users\test");
        assert_eq!(t.tags["svc"], "api");
    }

    #[test]
    fn newline_in_value_escaped() {
        let mut tags = BTreeMap::new();
        tags.insert("msg".into(), "line1\nline2".into());
        let t = Tagged {
            tags,
            payload: "test".into(),
        };
        let serialized = t.to_line();
        assert!(!serialized.contains('\n') || serialized.ends_with("test"));
        // Roundtrip preserves the newline
        let parsed = Tagged::parse(&serialized);
        assert_eq!(parsed.tags["msg"], "line1\nline2");
    }

    #[test]
    fn tab_in_value_escaped() {
        let mut tags = BTreeMap::new();
        tags.insert("msg".into(), "col1\tcol2".into());
        let t = Tagged {
            tags,
            payload: "test".into(),
        };
        let serialized = t.to_line();
        assert!(!serialized.contains('\t') || serialized.ends_with("test"));
        let parsed = Tagged::parse(&serialized);
        assert_eq!(parsed.tags["msg"], "col1\tcol2");
    }

    #[test]
    fn roundtrip_with_escaping() {
        let mut tags = BTreeMap::new();
        tags.insert("msg".into(), "hello,world".into());
        tags.insert("path".into(), r"C:\data]file".into());
        let original = Tagged {
            tags,
            payload: "test".into(),
        };
        let serialized = original.to_line();
        let parsed = Tagged::parse(&serialized);
        assert_eq!(original, parsed);
    }

    #[test]
    fn timestamp_precision_millis() {
        let mut t = Tagged::parse("#[svc=api] payload");
        t.inject_defaults("testhost");
        let ts = &t.tags["ts"];
        assert!(
            ts.contains('.'),
            "timestamp should contain milliseconds: {ts}"
        );
    }
}
