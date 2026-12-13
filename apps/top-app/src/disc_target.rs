// SPDX-License-Identifier: MPL-2.0
//! Host selection for Sega discs. The family resolver owns media evidence.
use std::path::Path;

use top_content::SegaDiscTargetHint;
use top_runtime::config::Config;
use top_ui::game_list::DiscTargetChoice;

const OPTION: &str = "sega_disc_target";

/// Cache the automatic hint and its settings key independently. The canonical
/// member path lets the library read a choice without hashing a full disc,
/// and gives BIN/CUE aliases and playlists the same settings.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) struct Member {
    key: String,
    enhanced: bool,
}

impl Member {
    pub fn new(canonical_path: &Path, hint: Option<SegaDiscTargetHint>) -> Self {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        digest.update(b"tower-of-power/sega-disc-path/v1\0");
        digest.update(canonical_path.as_os_str().as_encoded_bytes());
        Self {
            key: format!("{:x}", digest.finalize()),
            enhanced: hint == Some(SegaDiscTargetHint::X32Cd),
        }
    }

    pub fn is_32x_cd(&self, config: &Config) -> bool {
        match config
            .game_options
            .get(&self.key)
            .and_then(|options| options.get(OPTION))
        {
            Some(choice) if choice == "mega_cd" => false,
            Some(choice) if choice == "32x_cd" => true,
            _ => self.enhanced,
        }
    }

    pub fn pcb(&self, config: &Config) -> Option<top_session::PcbConfig> {
        let options = config.game_options.get(&self.key)?;
        let slot = top_session::PcbSlot::new(options.get("x32cd_pcb_slot")?.parse().ok()?)?;
        Some(top_session::PcbConfig {
            capacity: top_session::PcbCapacity::Mib16,
            slot,
            write_protected: options
                .get("x32cd_pcb_protect")
                .is_some_and(|value| value == "on"),
        })
    }

    pub fn set_pcb(&self, config: &mut Config, slot: Option<top_session::PcbSlot>, protect: bool) {
        let options = config.game_options.entry(self.key.clone()).or_default();
        if let Some(slot) = slot {
            options.insert("x32cd_pcb_slot".into(), slot.number().to_string());
        } else {
            options.remove("x32cd_pcb_slot");
        }
        if slot.is_some() && protect {
            options.insert("x32cd_pcb_protect".into(), "on".into());
        } else {
            options.remove("x32cd_pcb_protect");
        }
        if options.is_empty() {
            config.game_options.remove(&self.key);
        }
    }

    pub fn set_choice(&self, config: &mut Config, choice: DiscTargetChoice) {
        let options = config.game_options.entry(self.key.clone()).or_default();
        match choice {
            DiscTargetChoice::Auto => {
                options.remove(OPTION);
            }
            DiscTargetChoice::MegaCd | DiscTargetChoice::X32Cd => {
                let value = if choice == DiscTargetChoice::MegaCd {
                    "mega_cd"
                } else {
                    "32x_cd"
                };
                options.insert(OPTION.into(), value.into());
            }
        }
        if options.is_empty() {
            config.game_options.remove(&self.key);
        }
    }
}

pub(crate) fn is_playlist(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u"))
}

pub(crate) fn uses_32x_cd(members: &[Member], config: &Config) -> bool {
    members.iter().any(|disc| disc.is_32x_cd(config))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{fs, path::PathBuf};

    use super::*;

    pub(crate) fn cue(folder: &Path, title: &str, enhanced: bool) -> (PathBuf, PathBuf) {
        let cue = folder.join(format!("{title}.cue"));
        let bin = folder.join(format!("{title}.bin"));
        let mut sector = [0; 2352];
        sector[1..11].fill(0xff);
        sector[12..16].copy_from_slice(&[0, 2, 0, 1]);
        sector[0x10..0x1e].copy_from_slice(b"SEGADISCSYSTEM");
        let hardware = if enhanced {
            b"SEGA 32X        "
        } else {
            b"SEGA GENESIS    "
        };
        sector[0x110..0x120].copy_from_slice(hardware);
        fs::write(&bin, sector).unwrap();
        fs::write(
            &cue,
            format!("FILE \"{title}.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n"),
        )
        .unwrap();
        (cue, bin)
    }
}
