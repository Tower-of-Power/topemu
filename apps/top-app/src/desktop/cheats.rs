// SPDX-License-Identifier: MPL-2.0
//! The running game's cheats: the games-index entries for its ROM
//! SHA-1, the user's own codes, and the patch set sent to the core
//! thread. User codes live in the configuration folder at
//! `cheats/<sha1>.toml`, never beside the ROM.

use std::{fs, io, path::PathBuf};

use serde::{Deserialize, Serialize};
use top_cheats::{Kind, Patches, System, UserCheat, decode};
use top_content::Family;
use top_runtime::Command;
use top_ui::{
    game_list::GameCheat,
    settings::DataFolder,
    shell::cheats::{Action, Entry, Panel},
};

use super::Desktop;
use top_runtime::input::InputProvider;

/// The cheat system for a console family, when it has one. The 32X
/// and Mega CD run their codes on the Mega Drive side; a linked
/// Game Gear pair and Neo Geo CD have no cheat engine yet.
fn cheat_system(family: Family) -> Option<System> {
    match family {
        Family::MegaDrive | Family::S32x => Some(System::MegaDrive),
        Family::MasterSystem | Family::GameGear | Family::Sg1000 | Family::Sc3000 => {
            Some(System::MasterSystem)
        }
        Family::NeoGeoCd => None,
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::GameGenie => "Game Genie",
        Kind::Par => "Pro Action Replay",
        Kind::Ram => "RAM code",
    }
}

#[derive(Deserialize, Serialize)]
struct UserFile {
    #[serde(default, rename = "cheat")]
    cheats: Vec<StoredCheat>,
}

#[derive(Deserialize, Serialize)]
struct StoredCheat {
    name: String,
    kind: String,
    code: String,
    #[serde(default)]
    enabled: bool,
}

fn sha1_key(value: &str) -> Option<[u8; 20]> {
    if value.len() != 40 {
        return None;
    }
    let mut sha1 = [0u8; 20];
    for (i, byte) in sha1.iter_mut().enumerate() {
        *byte = u8::from_str_radix(value.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(sha1)
}

pub(super) fn file_for(config_dir: &std::path::Path, sha1: &str) -> PathBuf {
    config_dir.join("cheats").join(format!("{sha1}.toml"))
}

pub(super) fn load_user(path: &std::path::Path) -> Vec<UserCheat> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(file) = toml::from_str::<UserFile>(&text) else {
        return Vec::new();
    };
    file.cheats
        .into_iter()
        .filter_map(|stored| {
            Some(UserCheat {
                name: stored.name,
                kind: Kind::from_key(&stored.kind)?,
                code: stored.code,
                enabled: stored.enabled,
            })
        })
        .collect()
}

fn save_user(path: &std::path::Path, user: &[UserCheat]) -> io::Result<()> {
    let file = UserFile {
        cheats: user
            .iter()
            .map(|cheat| StoredCheat {
                name: cheat.name.clone(),
                kind: cheat.kind.key().into(),
                code: cheat.code.clone(),
                enabled: cheat.enabled,
            })
            .collect(),
    };
    let text = toml::to_string(&file).map_err(io::Error::other)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    top_runtime::atomic_replace(path, text.as_bytes())
}

/// Everything the panel needs for the running game, rebuilt whenever
/// the game or either list changes.
#[derive(Default)]
pub(super) struct State {
    /// The launch this state was synced for; a change reloads.
    launch: Option<top_ui::game_list::GameId>,
    /// The ROM SHA-1 this state belongs to.
    sha1: Option<String>,
    system: Option<System>,
    index: Vec<GameCheat>,
    index_enabled: Vec<bool>,
    user: Vec<UserCheat>,
    path: Option<PathBuf>,
    pub(super) panel: Panel,
}

impl State {
    fn entries(&self) -> Vec<Entry> {
        let index = self
            .index
            .iter()
            .zip(&self.index_enabled)
            .map(|(cheat, on)| {
                let kind = Kind::from_key(&cheat.kind);
                Entry {
                    name: cheat.name.clone(),
                    detail: kind.map_or_else(
                        || cheat.kind.clone(),
                        |kind| format!("{} · {}", kind_label(kind), cheat.codes.join(", ")),
                    ),
                    enabled: *on,
                    user: false,
                }
            });
        let user = self.user.iter().map(|cheat| Entry {
            name: cheat.name.clone(),
            detail: format!("{} · {}", kind_label(cheat.kind), cheat.code),
            enabled: cheat.enabled,
            user: true,
        });
        index.chain(user).collect()
    }

    fn refresh_panel(&mut self) {
        self.panel.entries = self.entries();
        self.panel.supported = self.system.is_some();
        if let Some(system) = self.system {
            self.panel.system = system;
        }
    }

    /// The patches the enabled entries decode to. A code that no
    /// longer decodes (a system it was not written for) is skipped.
    fn patches(&self) -> Patches {
        let Some(system) = self.system else {
            return Patches::new();
        };
        let index = self
            .index
            .iter()
            .zip(&self.index_enabled)
            .filter(|(_, on)| **on)
            .filter_map(|(cheat, _)| Some((Kind::from_key(&cheat.kind)?, cheat)));
        let decoded = index
            .flat_map(|(kind, cheat)| {
                cheat
                    .codes
                    .iter()
                    .filter_map(move |code| decode(system, kind, code).ok())
                    .collect::<Vec<_>>()
            })
            .chain(
                self.user
                    .iter()
                    .filter(|cheat| cheat.enabled)
                    .filter_map(|cheat| decode(system, cheat.kind, &cheat.code).ok()),
            );
        Patches::from_patches(decoded)
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// Point the cheat state at the running game. Called every frame;
    /// only a game change reloads the lists and pushes the enabled
    /// user codes into the new session.
    pub(super) fn sync_cheats(&mut self) {
        let Some(game) = &self.game else {
            if self.cheats.launch.is_some() {
                self.cheats = State::default();
            }
            return;
        };
        if self.cheats.launch == Some(game.id) {
            return;
        }
        let sha1 = game.rom_sha1.clone();
        let launch = game.id;
        let family = game.family;
        // A linked Game Gear pair and a Power Base Converter game run
        // in sessions without a cheat path yet.
        let unsupported = game.linked || game.is_pbc();
        self.cheats = State::default();
        self.cheats.launch = Some(launch);
        self.cheats.sha1.clone_from(&sha1);
        self.cheats.system = if unsupported {
            None
        } else {
            cheat_system(family)
        };
        if let Some(key) = sha1.as_deref().and_then(sha1_key)
            && let Some(record) = self.shell.library.database_by_sha1(key)
        {
            self.cheats.index = record.cheats.clone();
        }
        self.cheats.index_enabled = vec![false; self.cheats.index.len()];
        if let Some(sha1) = &sha1 {
            let config_dir = self.folders.path(DataFolder::Config, &self.config.settings);
            let path = file_for(&config_dir, sha1);
            self.cheats.user = load_user(&path);
            self.cheats.path = Some(path);
        }
        self.cheats.refresh_panel();
        self.send_cheats();
    }

    fn send_cheats(&mut self) {
        if self.cheats.system.is_none() {
            return;
        }
        let patches = self.cheats.patches();
        if let Some(game) = &mut self.game
            && let Err(error) = game.core.send(Command::SetCheats(patches))
        {
            self.report(error);
        }
    }

    /// Act on what the panel reported this frame.
    pub(super) fn cheat_actions(&mut self, actions: Vec<Action>) {
        if actions.is_empty() {
            return;
        }
        let index_len = self.cheats.index.len();
        let mut user_changed = false;
        for action in actions {
            match action {
                Action::Toggle(index, enabled) => {
                    if let Some(on) = self.cheats.index_enabled.get_mut(index) {
                        *on = enabled;
                    } else if let Some(cheat) = index
                        .checked_sub(index_len)
                        .and_then(|at| self.cheats.user.get_mut(at))
                    {
                        cheat.enabled = enabled;
                        user_changed = true;
                    }
                }
                Action::Add { name, kind, code } => {
                    self.cheats.user.push(UserCheat {
                        name,
                        kind,
                        code,
                        enabled: true,
                    });
                    user_changed = true;
                }
                Action::Remove(index) => {
                    if let Some(at) = index.checked_sub(index_len)
                        && at < self.cheats.user.len()
                    {
                        self.cheats.user.remove(at);
                        user_changed = true;
                    }
                }
            }
        }
        if user_changed
            && let Some(path) = self.cheats.path.clone()
            && let Err(error) = save_user(&path, &self.cheats.user)
        {
            self.report(error);
        }
        self.cheats.refresh_panel();
        self.send_cheats();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_codes_round_trip_through_the_config_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_for(dir.path(), "0123456789abcdef0123456789abcdef01234567");
        assert!(path.ends_with("cheats/0123456789abcdef0123456789abcdef01234567.toml"));
        let user = vec![
            UserCheat {
                name: "Synthetic lives".into(),
                kind: Kind::GameGenie,
                code: "SCRA-BJX0".into(),
                enabled: true,
            },
            UserCheat {
                name: "Synthetic RAM".into(),
                kind: Kind::Ram,
                code: "FF0010:ABCD".into(),
                enabled: false,
            },
        ];
        save_user(&path, &user).unwrap();
        assert_eq!(load_user(&path), user);
        assert_eq!(load_user(&dir.path().join("missing.toml")), Vec::new());
    }

    #[test]
    fn enabled_entries_decode_to_patches() {
        let mut state = State {
            system: Some(System::MegaDrive),
            index: vec![GameCheat {
                name: "Indexed".into(),
                kind: "game-genie".into(),
                codes: vec!["SCRA-BJX0".into()],
            }],
            index_enabled: vec![true],
            user: vec![UserCheat {
                name: "Mine".into(),
                kind: Kind::Ram,
                code: "FF0010:ABCD".into(),
                enabled: true,
            }],
            ..State::default()
        };
        let patches = state.patches();
        assert_eq!(patches.rom_word(0x0000_9C76), Some(0x5478));
        assert_eq!(patches.ram_writes().len(), 1);
        state.index_enabled[0] = false;
        state.user[0].enabled = false;
        assert!(state.patches().is_empty());
    }
}
