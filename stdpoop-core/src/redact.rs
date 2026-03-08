use regex::Regex;
use serde::Deserialize;

/// A PII redaction rule: regex pattern → replacement text.
#[derive(Debug, Clone, Deserialize)]
pub struct RedactRule {
    pub pattern: String,
    #[serde(default = "default_replacement")]
    pub replacement: String,
}

fn default_replacement() -> String {
    "[REDACTED]".into()
}

/// Compiled redaction engine.
pub struct Redactor {
    rules: Vec<(Regex, String)>,
}

impl Redactor {
    /// Compile redaction rules, skipping invalid patterns with warnings.
    ///
    /// Invalid regex patterns are reported to stderr and excluded rather than
    /// failing the entire redactor — partial redaction is safer than none.
    pub fn new(rules: &[RedactRule]) -> Self {
        let compiled = rules
            .iter()
            .filter_map(|r| match Regex::new(&r.pattern) {
                Ok(re) => Some((re, r.replacement.clone())),
                Err(e) => {
                    eprintln!(
                        "poopd: skipping invalid redaction pattern \"{}\": {e}",
                        r.pattern
                    );
                    None
                }
            })
            .collect();
        Self { rules: compiled }
    }

    /// Apply all redaction rules to the input string.
    pub fn redact(&self, input: &str) -> String {
        let mut result = input.to_string();
        for (re, replacement) in &self.rules {
            result = re.replace_all(&result, replacement.as_str()).into_owned();
        }
        result
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_email() {
        let rules = vec![RedactRule {
            pattern: r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}".into(),
            replacement: "[EMAIL]".into(),
        }];
        let r = Redactor::new(&rules);
        assert_eq!(
            r.redact("user test@example.com logged in"),
            "user [EMAIL] logged in"
        );
    }

    #[test]
    fn redact_multiple_patterns() {
        let rules = vec![
            RedactRule {
                pattern: r"\b\d{3}-\d{2}-\d{4}\b".into(),
                replacement: "[SSN]".into(),
            },
            RedactRule {
                pattern: r"\b\d{16}\b".into(),
                replacement: "[CARD]".into(),
            },
        ];
        let r = Redactor::new(&rules);
        assert_eq!(
            r.redact("ssn=123-45-6789 card=1234567890123456"),
            "ssn=[SSN] card=[CARD]"
        );
    }

    #[test]
    fn default_replacement_is_redacted() {
        let rules = vec![RedactRule {
            pattern: r"secret_\w+".into(),
            replacement: default_replacement(),
        }];
        let r = Redactor::new(&rules);
        assert_eq!(r.redact("key=secret_abc123"), "key=[REDACTED]");
    }

    #[test]
    fn invalid_pattern_skipped_gracefully() {
        let rules = vec![
            RedactRule {
                pattern: r"[invalid".into(), // unclosed bracket
                replacement: "[BAD]".into(),
            },
            RedactRule {
                pattern: r"secret_\w+".into(),
                replacement: "[REDACTED]".into(),
            },
        ];
        let r = Redactor::new(&rules);
        // Bad rule skipped, valid rule still applied
        assert_eq!(r.redact("key=secret_abc123"), "key=[REDACTED]");
        assert!(!r.is_empty());
    }
}
