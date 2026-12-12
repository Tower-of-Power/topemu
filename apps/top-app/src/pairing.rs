// SPDX-License-Identifier: MPL-2.0
//! Host-only choices. A relative path travels with the loose cartridge.
use std::{
    io,
    path::{Path, PathBuf},
};
use top_runtime::config::Config;
use top_ui::game_list::DiscBadge;

pub(crate) const OPTION: &str = "companion_cue";

pub(crate) const PREFIX: &str = "companion_rom_prefix";

/// Prefix hashes only narrow the search. Two variants with the same header
/// must still match the full cartridge key before a choice can apply.
#[derive(Default)]
pub(crate) struct Overrides {
    choices: std::collections::HashMap<String, String>,
    prefixes: std::collections::HashSet<String>,
    unindexed: bool,
}

impl Overrides {
    pub fn from_config(config: &Config) -> Self {
        Self::indexed(config, OPTION, PREFIX)
    }

    pub fn indexed(config: &Config, option: &str, prefix_key: &str) -> Self {
        let mut overrides = Self::default();
        for (key, options) in &config.game_options {
            if let Some(value) = options.get(option) {
                overrides.choices.insert(key.clone(), value.clone());
                if let Some(prefix) = options.get(prefix_key) {
                    overrides.prefixes.insert(prefix.clone());
                } else {
                    overrides.unindexed = true;
                }
            }
        }
        overrides
    }

    pub fn revision(&self, systems: &Self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        for overrides in [self, systems] {
            let choices = overrides
                .choices
                .iter()
                .collect::<std::collections::BTreeMap<_, _>>();
            let prefixes = overrides
                .prefixes
                .iter()
                .collect::<std::collections::BTreeSet<_>>();
            digest.update(
                serde_json::to_vec(&(choices, prefixes, overrides.unindexed))
                    .expect("text overrides"),
            );
        }
        digest.finalize().into()
    }

    pub fn find(&self, source: &top_content::Source, head: &[u8], size: u64) -> Option<&str> {
        if self.choices.is_empty() {
            return None;
        }
        self.find_prefix(source, &crate::game_key(head), head.len() as u64 == size)
    }

    pub fn find_prefix(
        &self,
        source: &top_content::Source,
        prefix: &str,
        full: bool,
    ) -> Option<&str> {
        if full {
            return self.choices.get(prefix).map(String::as_str);
        }
        if !self.unindexed && !self.prefixes.contains(prefix) {
            return None;
        }
        let key = crate::folders::hash_source(source).ok()?;
        self.choices.get(&key).map(String::as_str)
    }
}

pub(crate) fn saved<'a>(config: &'a Config, key: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)?
        .get(OPTION)
        .map(String::as_str)
}

/// Keep the selected file relative to the cartridge wherever both share a root.
/// On different Windows volumes the native absolute path is required.
pub(crate) fn portable_cue(rom: &Path, cue: &Path) -> io::Result<PathBuf> {
    let rom = std::path::absolute(rom)?;
    let parent = rom
        .parent()
        .ok_or_else(|| io::Error::other("Cartridge has no directory."))?;
    let cue = std::path::absolute(cue)?;
    for (up, ancestor) in parent.ancestors().enumerate() {
        if let Ok(rest) = cue.strip_prefix(ancestor) {
            let mut relative = PathBuf::new();
            for _ in 0..up {
                relative.push("..");
            }
            return Ok(relative.join(rest));
        }
    }
    Ok(cue)
}

#[derive(Clone, Debug)]
pub(crate) enum Pair {
    None,
    Off,
    Candidate { cue: PathBuf, explicit: bool },
    Error(String),
}

impl Pair {
    pub fn resolve(
        rom: &Path,
        choice: Option<&str>,
        discover: impl FnOnce() -> io::Result<Option<PathBuf>>,
    ) -> Self {
        match choice {
            Some("off") => Self::Off,
            Some(path) => Self::Candidate {
                cue: rom.parent().unwrap_or(Path::new(".")).join(path),
                explicit: true,
            },
            None => match discover() {
                Ok(Some(cue)) => Self::Candidate {
                    cue,
                    explicit: false,
                },
                Ok(None) => Self::None,
                Err(error) => Self::Error(error.to_string()),
            },
        }
    }

    pub fn badge(&self) -> Option<DiscBadge> {
        let (label, detail) = match self {
            Self::None => return None,
            Self::Off => ("CD off", "Companion disc disabled".into()),
            Self::Candidate { cue, .. } => ("CD?", format!("Candidate: {}", cue.display())),
            Self::Error(error) => ("CD !", error.clone()),
        };
        Some(DiscBadge { label, detail })
    }
}
