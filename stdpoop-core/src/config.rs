use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::redact::RedactRule;
use crate::route::Rule;

/// Top-level configuration, loaded from TOML.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub spool: SpoolConfig,
    pub compress: CompressConfig,
    pub route: RouteConfig,
    pub alert: AlertConfig,
    pub redact: RedactConfig,
    pub runtime: RuntimeConfig,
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

#[derive(Debug, Clone, Deserialize)]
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

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RedactConfig {
    pub rules: Vec<RedactRule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RuntimeConfig {
    /// Path for the /dev/stdpoop FIFO or socket.
    pub device: Option<PathBuf>,
}

// ── Defaults ──

impl Default for Config {
    fn default() -> Self {
        Self {
            spool: SpoolConfig::default(),
            compress: CompressConfig::default(),
            route: RouteConfig::default(),
            alert: AlertConfig::default(),
            redact: RedactConfig::default(),
            runtime: RuntimeConfig::default(),
        }
    }
}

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

impl Default for RouteConfig {
    fn default() -> Self {
        Self { rules: vec![] }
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

impl Default for RedactConfig {
    fn default() -> Self {
        Self { rules: vec![] }
    }
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self { device: None }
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
        Ok(config)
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
    }
}
