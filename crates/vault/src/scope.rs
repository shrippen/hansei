//! Which notes may be read: allowed folders and single rulebook notes, minus blocked folders.

use std::collections::HashSet;

use hansei_config::{Config, within};

#[derive(Debug, Default)]
pub struct Scope {
    allow: Vec<String>,
    block: Vec<String>,
    local_only: Vec<String>,
    /// Rulebook notes: allowed as single files, e.g. agent.md in the root.
    rules: HashSet<String>,
}

impl Scope {
    pub fn new(config: &Config) -> Self {
        Self {
            allow: config.allow.clone(),
            block: config.block.clone(),
            local_only: config.local_only.clone(),
            rules: config.rule_files().into_iter().map(str::to_owned).collect(),
        }
    }

    /// A blocked folder beats everything else.
    pub fn allows(&self, rel: &str) -> bool {
        !self.blocks(rel) && (self.rules.contains(rel) || in_any(rel, &self.allow))
    }

    pub fn blocks(&self, rel: &str) -> bool {
        in_any(rel, &self.block)
    }

    pub fn is_local_only(&self, rel: &str) -> bool {
        in_any(rel, &self.local_only)
    }
}

pub fn in_any(rel: &str, folders: &[String]) -> bool {
    folders.iter().any(|folder| within(rel, folder))
}
