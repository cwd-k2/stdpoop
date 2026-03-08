use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::redact::RedactRule;
use crate::route::Rule;

/// Top-level configuration, loaded from TOML.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub spool: SpoolConfig,
    pub compress: CompressConfig,
    pub route: RouteConfig,
    pub alert: AlertConfig,
    pub redact: RedactConfig,
    pub runtime: RuntimeConfig,
    pub ship: ShipConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SpoolConfig {
    pub dir: PathBuf,
    pub max_age: String,
    pub rotate_mb: u64,
    pub rotate_sec: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CompressConfig {
    pub level: i32,
    pub dict: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RouteConfig {
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AlertConfig {
    pub stink_threshold: u32,
    pub webhook: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RedactConfig {
    pub rules: Vec<RedactRule>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RuntimeConfig {
    /// Path for the /dev/stdpoop FIFO or socket.
    pub device: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ShipConfig {
    /// Backend: "s3", "syslog", "command"
    pub backend: String,
    /// What to do after shipping: "delete" or "keep"
    pub after: String,
    pub s3: S3ShipConfig,
    pub syslog: SyslogShipConfig,
    pub command: CommandShipConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct S3ShipConfig {
    pub bucket: String,
    pub prefix: String,
    /// Custom endpoint URL (for MinIO, R2, etc.)
    pub endpoint: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SyslogShipConfig {
    /// Remote syslog server (host or host:port)
    pub server: Option<String>,
    pub facility: String,
    pub tag: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CommandShipConfig {
    /// Command template. {file} = full path, {basename} = filename only.
    pub run: String,
}

impl Default for ShipConfig {
    fn default() -> Self {
        Self {
            backend: "s3".into(),
            after: "keep".into(),
            s3: S3ShipConfig::default(),
            syslog: SyslogShipConfig::default(),
            command: CommandShipConfig::default(),
        }
    }
}

impl Default for S3ShipConfig {
    fn default() -> Self {
        Self {
            bucket: String::new(),
            prefix: "stdpoop/".into(),
            endpoint: None,
        }
    }
}

impl Default for SyslogShipConfig {
    fn default() -> Self {
        Self {
            server: None,
            facility: "local0".into(),
            tag: "stdpoop".into(),
        }
    }
}

// ── Defaults (only for types with non-trivial defaults) ──

impl Default for SpoolConfig {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("/var/spool/stdpoop"),
            max_age: "3d".into(),
            rotate_mb: 100,
            rotate_sec: 300,
        }
    }
}

impl Default for CompressConfig {
    fn default() -> Self {
        Self {
            level: 6,
            dict: None,
        }
    }
}

impl Default for AlertConfig {
    fn default() -> Self {
        Self {
            stink_threshold: 80,
            webhook: None,
        }
    }
}

impl Config {
    /// Load configuration from a TOML file. Returns defaults if the file doesn't exist.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let config: Config =
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        if !(1..=22).contains(&self.compress.level) {
            anyhow::bail!("compress.level must be 1–22, got {}", self.compress.level);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_minimal_config() {
        let toml = r#"
[spool]
dir = "/tmp/poop"
max_age = "7d"
rotate_mb = 50
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.spool.dir, PathBuf::from("/tmp/poop"));
        assert_eq!(config.spool.rotate_mb, 50);
        assert_eq!(config.spool.rotate_sec, 300); // default
    }

    #[test]
    fn parse_with_rules() {
        let toml = r#"
[[route.rules]]
match_tags = { env = "prod", lv = "trace" }
action = "drop"

[[route.rules]]
match_tags = { svc = "api" }
action = "keep"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.route.rules.len(), 2);
    }

    #[test]
    fn defaults_are_sane() {
        let config = Config::default();
        assert_eq!(config.spool.dir, PathBuf::from("/var/spool/stdpoop"));
        assert_eq!(config.compress.level, 6);
        assert_eq!(config.alert.stink_threshold, 80);
        assert_eq!(config.ship.backend, "s3");
        assert_eq!(config.ship.after, "keep");
    }

    #[test]
    fn parse_ship_config() {
        let toml = r#"
[ship]
backend = "command"
after = "delete"

[ship.s3]
bucket = "my-logs"
prefix = "poop/"

[ship.command]
run = "cp {file} /backup/{basename}"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.ship.backend, "command");
        assert_eq!(config.ship.after, "delete");
        assert_eq!(config.ship.s3.bucket, "my-logs");
        assert_eq!(config.ship.s3.prefix, "poop/");
        assert_eq!(config.ship.command.run, "cp {file} /backup/{basename}");
    }
}
