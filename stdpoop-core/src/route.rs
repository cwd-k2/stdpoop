use std::collections::BTreeMap;

use serde::Deserialize;

use crate::tag::Tagged;

/// What to do with a matched line.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Drop,
    Keep,
    Tee(String),
}

/// A single routing rule: if tags match, apply the action.
#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub match_tags: BTreeMap<String, String>,
    pub action: Action,
}

/// Route engine: evaluates rules in order, first match wins.
/// If no rule matches, the default action is `Keep`.
pub struct Router {
    rules: Vec<Rule>,
}

impl Router {
    pub fn new(rules: Vec<Rule>) -> Self {
        Self { rules }
    }

    /// Evaluate a tagged line against the rules. Returns the action to take.
    pub fn evaluate(&self, entry: &Tagged) -> Action {
        for rule in &self.rules {
            if entry.matches(&rule.match_tags) {
                return rule.action.clone();
            }
        }
        Action::Keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_match_wins() {
        let rules = vec![
            Rule {
                match_tags: BTreeMap::from([("lv".into(), "trace".into())]),
                action: Action::Drop,
            },
            Rule {
                match_tags: BTreeMap::from([("svc".into(), "api".into())]),
                action: Action::Keep,
            },
        ];
        let router = Router::new(rules);

        let entry = Tagged::parse("#[svc=api,lv=trace] noisy");
        assert_eq!(router.evaluate(&entry), Action::Drop);
    }

    #[test]
    fn no_match_keeps() {
        let router = Router::new(vec![Rule {
            match_tags: BTreeMap::from([("lv".into(), "trace".into())]),
            action: Action::Drop,
        }]);

        let entry = Tagged::parse("#[lv=error] important");
        assert_eq!(router.evaluate(&entry), Action::Keep);
    }

    #[test]
    fn untagged_line_keeps() {
        let router = Router::new(vec![Rule {
            match_tags: BTreeMap::from([("lv".into(), "trace".into())]),
            action: Action::Drop,
        }]);

        let entry = Tagged::parse("plain line");
        assert_eq!(router.evaluate(&entry), Action::Keep);
    }
}
