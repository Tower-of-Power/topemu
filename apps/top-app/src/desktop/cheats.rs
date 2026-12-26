// SPDX-License-Identifier: MPL-2.0
//! The running game's cheats: the games-index entries for its content
//! SHA-1, the user's own codes, and the patch set sent to the core
//! thread. User codes live in the configuration folder at
//! `cheats/<sha1>.toml`, using the mounted 3DO disc's Redump data-track SHA-1,
//! the SHA-1 of a Neo Geo cartridge's 68000 program, or the primary
//! cartridge's SHA-1.

use std::{fs, io, path::PathBuf};

use serde::{Deserialize, Serialize};
use top_cheats::{
    Kind, Patches, Support, System, UserCheat, decode,
    gba::{self, DeviceFormat, ListError, Program},
    validate,
};
use top_content::Family;
use top_i18n::t;
use top_runtime::Command;
use top_ui::{
    game_list::GameCheat,
    settings::DataFolder,
    shell::cheats::{Action, Entry, Panel},
};

use super::Desktop;
use top_runtime::input::InputProvider;

/// The cheat system for a console family, when it has one. The 32X
/// and Mega CD run their codes on the Mega Drive side. A linked Game Gear
/// pair has no cheat engine yet.
pub(super) fn cheat_system(family: Family) -> Option<System> {
    match family {
        Family::MegaDrive | Family::S32x => Some(System::MegaDrive),
        Family::MasterSystem | Family::GameGear | Family::Sg1000 | Family::Sc3000 => {
            Some(System::MasterSystem)
        }
        Family::GameBoy | Family::GameBoyColor => Some(System::GameBoy),
        Family::Lynx => Some(System::Lynx),
        Family::Atari5200 => Some(System::Atari5200),
        Family::Snes => Some(System::Snes),
        Family::PcEngine | Family::SuperGrafx => Some(System::PcEngine),
        Family::GameBoyAdvance => Some(System::GameBoyAdvance),
        Family::NeoGeo => Some(System::NeoGeo),
        Family::NeoGeoPocket | Family::NeoGeoPocketColor => Some(System::NeoGeoPocket),
        Family::Atari8Bit => Some(System::AtariXegs),
        Family::Odyssey2 => Some(System::Odyssey2),
        Family::Nes | Family::Fds => Some(System::Nes),
        Family::Atari2600 => Some(System::Atari2600),
        Family::Atari7800 => Some(System::Atari7800),
        Family::VirtualBoy => Some(System::VirtualBoy),
        Family::Channelf => Some(System::ChannelF),
        // No code format of the family is known here.
        _ => None,
    }
}

fn kind_label(system: Option<System>, kind: Kind) -> &'static str {
    match kind {
        Kind::GameGenie => "Game Genie",
        Kind::Par if system == Some(System::GameBoyAdvance) => "GameShark / CodeBreaker (auto)",
        Kind::Par => "Pro Action Replay",
        Kind::Ram => "RAM code",
        Kind::Rom => "ROM patch",
        Kind::Device(DeviceFormat::CodeBreaker) => "CodeBreaker",
        Kind::Device(DeviceFormat::ActionReplayV1) => "Action Replay v1/v2",
        Kind::Device(DeviceFormat::ActionReplayV3) => "Action Replay v3",
        Kind::Device(DeviceFormat::RawV1) => "Action Replay v1/v2 (raw)",
        Kind::Device(DeviceFormat::RawV3) => "Action Replay v3 (raw)",
    }
}

/// One GBA list, admitted against the running cartridge's game code.
fn gba_list(kind: Kind, text: &str, game_id: Option<u32>) -> Result<Program, ListError> {
    let program = gba::decode_list(kind, text)?;
    program.check_game_id(game_id)?;
    Ok(program)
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
    /// Fields this build does not know, kept so a save does not
    /// strip them.
    #[serde(flatten, default)]
    extra: std::collections::BTreeMap<String, toml::Value>,
}

pub(super) fn sha1_key(value: &str) -> Option<[u8; 20]> {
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

pub(super) fn has_enabled_user_cheats(config_dir: &std::path::Path, sha1: &str) -> bool {
    if sha1.is_empty() {
        return false;
    }
    read_user_file(&file_for(config_dir, sha1))
        .ok()
        .flatten()
        .is_some_and(|file| file.cheats.iter().any(|cheat| cheat.enabled))
}

fn read_user_file(path: &std::path::Path) -> io::Result<Option<UserFile>> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn load_user(path: &std::path::Path) -> io::Result<Vec<UserCheat>> {
    Ok(read_user_file(path)?
        .into_iter()
        .flat_map(|file| file.cheats)
        .filter_map(|stored| {
            Some(UserCheat {
                name: stored.name,
                kind: Kind::from_key(&stored.kind)?,
                code: stored.code,
                enabled: stored.enabled,
            })
        })
        .collect())
}

fn save_user(path: &std::path::Path, user: &[UserCheat]) -> io::Result<()> {
    // Refuse to replace an unreadable file and preserve any unknown
    // kinds from the current file, including edits made during play.
    let preserved = read_user_file(path)?
        .into_iter()
        .flat_map(|file| file.cheats)
        .filter(|stored| Kind::from_key(&stored.kind).is_none());
    let file = UserFile {
        cheats: user
            .iter()
            .map(|cheat| StoredCheat {
                name: cheat.name.clone(),
                kind: cheat.kind.key().into(),
                code: cheat.code.clone(),
                enabled: cheat.enabled,
                extra: std::collections::BTreeMap::new(),
            })
            .chain(preserved)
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
    /// The content SHA-1 this state belongs to.
    sha1: Option<String>,
    system: Option<System>,
    /// The running GBA cartridge's game code, which device lists name.
    game_id: Option<u32>,
    channelf_ram: Option<std::ops::Range<u32>>,
    index: Vec<GameCheat>,
    index_enabled: Vec<bool>,
    user: Vec<UserCheat>,
    /// What the session reports it can apply, once it has answered.
    support: Option<Support>,
    path: Option<PathBuf>,
    pub(super) panel: Panel,
}

impl State {
    fn replace_index(&mut self, index: &[GameCheat]) -> bool {
        if self.index.as_slice() == index {
            return false;
        }
        self.index_enabled = index
            .iter()
            .map(|code| {
                self.index
                    .iter()
                    .zip(&self.index_enabled)
                    .any(|(previous, &enabled)| enabled && code == previous)
            })
            .collect();
        self.index = index.to_vec();
        true
    }

    /// Whether each games-database cheat is on, in the database's order.
    pub(super) fn index_enabled(&self) -> &[bool] {
        &self.index_enabled
    }

    /// Why an entry cannot be enabled, if it cannot: what
    /// [`Self::code_error`] says, or a kind the session reported it cannot
    /// apply.
    fn entry_error(&self, kind_key: &str, codes: &[&str]) -> Option<String> {
        if let Some(error) = self.code_error(kind_key, codes) {
            return Some(error);
        }
        let support = self.support?;
        match Kind::from_index_key(self.system?, kind_key)? {
            Kind::GameGenie | Kind::Rom if !support.rom => {
                Some("ROM codes are not available for this session.".into())
            }
            Kind::Par | Kind::Ram if !support.ram => {
                Some("RAM codes are not available for this session.".into())
            }
            _ => None,
        }
    }

    /// What is wrong with an entry in itself: an unknown kind, or a code
    /// that does not decode or is out of range for this system.
    fn code_error(&self, kind_key: &str, codes: &[&str]) -> Option<String> {
        let system = self.system?;
        let Some(kind) = Kind::from_index_key(system, kind_key) else {
            return Some(format!("Unknown code type '{kind_key}'."));
        };
        if codes.is_empty() {
            return Some("This entry has no codes.".into());
        }
        // A GBA entry's codes are the lines of one list.
        if system == System::GameBoyAdvance {
            return gba_list(kind, &codes.join("\n"), self.game_id)
                .err()
                .map(|error| error.to_string());
        }
        for code in codes {
            let patch = match decode(system, kind, code) {
                Ok(patch) => patch,
                Err(error) => return Some(error.to_string()),
            };
            if let Err(error) = validate(system, patch) {
                return Some(error.to_string());
            }
            if system == System::ChannelF
                && let top_cheats::Patch::RamByte { address, .. } = patch
                && address >= 0x40
                && self
                    .channelf_ram
                    .as_ref()
                    .is_none_or(|ram| !ram.contains(&address))
            {
                return Some(t!("cheats-channelf-unmounted"));
            }
        }
        None
    }

    /// What the panel shows under an entry's name: its format and codes,
    /// or, for a GBA list, its length and the lines that do nothing.
    fn detail(&self, kind: Kind, codes: &[&str]) -> String {
        let label = kind_label(self.system, kind);
        if self.system != Some(System::GameBoyAdvance) {
            return format!("{label} · {}", codes.join(", "));
        }
        let text = codes.join("\n");
        let lines = text.lines().filter(|line| !line.trim().is_empty()).count();
        let mut detail = format!("{label} · {}", t!("cheats-gba-lines", count = lines));
        if let Ok(program) = gba::decode_list(kind, &text) {
            for note in program.notes() {
                detail.push('\n');
                detail.push_str(&t!(
                    "cheats-gba-note",
                    line = note.line,
                    note = note.message
                ));
            }
        }
        detail
    }

    fn entries(&self) -> Vec<Entry> {
        let index = self
            .index
            .iter()
            .zip(&self.index_enabled)
            .map(|(cheat, on)| {
                let kind = self
                    .system
                    .and_then(|system| Kind::from_index_key(system, &cheat.kind));
                let codes: Vec<&str> = cheat.codes.iter().map(String::as_str).collect();
                Entry {
                    name: cheat.name.clone(),
                    detail: kind
                        .map_or_else(|| cheat.kind.clone(), |kind| self.detail(kind, &codes)),
                    enabled: *on,
                    user: false,
                    error: self.entry_error(&cheat.kind, &codes),
                }
            });
        let user = self.user.iter().map(|cheat| Entry {
            name: cheat.name.clone(),
            detail: self.detail(cheat.kind, &[&cheat.code]),
            enabled: cheat.enabled,
            user: true,
            error: self.entry_error(cheat.kind.key(), &[&cheat.code]),
        });
        index.chain(user).collect()
    }

    fn refresh_panel(&mut self) {
        self.panel.entries = self.entries();
        for entry in &mut self.panel.entries {
            entry.enabled &= entry.error.is_none();
        }
        self.panel.support = match (self.system, self.support) {
            (None, _) => Support::NONE,
            // Until the session answers, assume it can apply both;
            // the reply corrects the panel a frame later.
            (Some(_), None) => Support::FULL,
            (Some(_), Some(support)) => support,
        };
        if let Some(system) = self.system {
            self.panel.system = system;
        }
    }

    /// The one list the enabled GBA entries make, in panel order. An
    /// entry the panel shows as invalid never contributes.
    fn gba_program(&self) -> Program {
        let index = self
            .index
            .iter()
            .zip(&self.index_enabled)
            .filter(|(_, on)| **on)
            .filter_map(|(cheat, _)| {
                let kind = Kind::from_index_key(System::GameBoyAdvance, &cheat.kind)?;
                Some((kind, cheat.codes.join("\n")))
            });
        let user = self
            .user
            .iter()
            .filter(|cheat| cheat.enabled)
            .map(|cheat| (cheat.kind, cheat.code.clone()));
        let mut program = Program::default();
        for (kind, text) in index.chain(user) {
            if let Ok(list) = gba_list(kind, &text, self.game_id) {
                program.append(list);
            }
        }
        program
    }

    /// The patches the enabled entries decode to. An invalid entry never
    /// contributes, even if its saved enable flag is on. The session drops
    /// what it cannot apply itself: a set it refused earlier must not keep
    /// good codes out of the next one.
    fn patches(&self) -> Patches {
        let Some(system) = self.system else {
            return Patches::new();
        };
        let valid = |kind: Kind, code: &str| {
            decode(system, kind, code)
                .ok()
                .filter(|patch| validate(system, *patch).is_ok())
        };
        let index = self
            .index
            .iter()
            .zip(&self.index_enabled)
            .filter(|(_, on)| **on)
            .filter(|(cheat, _)| {
                let codes: Vec<&str> = cheat.codes.iter().map(String::as_str).collect();
                self.code_error(&cheat.kind, &codes).is_none()
            })
            .filter_map(|(cheat, _)| Some((Kind::from_key(&cheat.kind)?, cheat)));
        let decoded = index
            .flat_map(|(kind, cheat)| {
                cheat
                    .codes
                    .iter()
                    .filter_map(move |code| valid(kind, code))
                    .collect::<Vec<_>>()
            })
            .chain(
                self.user
                    .iter()
                    .filter(|cheat| cheat.enabled)
                    .filter(|cheat| self.code_error(cheat.kind.key(), &[&cheat.code]).is_none())
                    .filter_map(|cheat| valid(cheat.kind, &cheat.code)),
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
        let tdo = game.is_tdo();
        let sha1 = game
            .cheat_sha1
            .clone()
            .filter(|hash| !tdo || sha1_key(hash).is_some_and(|key| key != [0; 20]));
        let launch = game.id;
        let family = game.family;
        // A linked Game Gear pair runs in a session without a cheat
        // path yet. A Power Base Converter game goes through the
        // normal send; the session reports no support for it.
        let unsupported = game.linked;
        self.cheats = State::default();
        self.cheats.launch = Some(launch);
        self.cheats.game_id = game.gba_game_id;
        self.cheats.channelf_ram.clone_from(&game.channelf_ram);
        self.cheats.sha1.clone_from(&sha1);
        self.cheats.system = if unsupported {
            None
        } else if tdo {
            sha1.as_ref().map(|_| System::Tdo)
        } else {
            // Without a game to name, a Neo Geo start has no cheats.
            cheat_system(family).filter(|&system| system != System::NeoGeo || sha1.is_some())
        };
        if let Some(key) = sha1.as_deref().and_then(sha1_key)
            && let Some(record) = if tdo {
                self.shell
                    .library
                    .database_by_system_sha1(crate::games_index::TDO, key)
            } else {
                self.shell.library.database_by_sha1(key)
            }
        {
            self.cheats.index = record.cheats.clone();
        }
        self.cheats.index_enabled = vec![false; self.cheats.index.len()];
        if let Some(sha1) = &sha1 {
            let config_dir = self.folders.path(DataFolder::Config, &self.config.settings);
            let path = file_for(&config_dir, sha1);
            match load_user(&path) {
                Ok(user) => self.cheats.user = user,
                Err(error) => {
                    self.cheats.panel.persistence_error =
                        Some(format!("Could not read your saved cheats. {error}"));
                }
            }
            self.cheats.path = Some(path);
        }
        self.cheats.refresh_panel();
        self.send_cheats();
    }

    pub(super) fn refresh_tdo_index_cheats(&mut self) {
        if self.cheats.system != Some(System::Tdo)
            || self.game.as_ref().map(|game| game.id) != self.cheats.launch
        {
            return;
        }
        let index = self
            .cheats
            .sha1
            .as_deref()
            .and_then(sha1_key)
            .and_then(|key| {
                self.shell
                    .library
                    .database_by_system_sha1(crate::games_index::TDO, key)
            })
            .map_or(&[][..], |record| record.cheats.as_slice());
        let had_enabled = self.cheats.index_enabled.iter().any(|&enabled| enabled);
        if self.cheats.replace_index(index) {
            self.cheats.refresh_panel();
            if had_enabled {
                self.send_cheats();
            }
        }
    }

    fn send_cheats(&mut self) {
        let Some(system) = self.cheats.system else {
            return;
        };
        let (command, pending) = if system == System::GameBoyAdvance {
            (
                Command::SetGbaCheats(Box::new(self.cheats.gba_program())),
                super::Pending::GbaCheats,
            )
        } else {
            (
                Command::SetCheats(self.cheats.patches()),
                super::Pending::Cheats,
            )
        };
        if let Some(game) = &mut self.game {
            match game.core.send(command) {
                Ok(tag) => {
                    game.pending.insert(tag, pending);
                }
                Err(error) => self.report(error),
            }
        }
    }

    /// The session answered which patch kinds it can apply.
    pub(super) fn cheat_support(&mut self, support: Support) {
        if self.cheats.support != Some(support) {
            self.cheats.support = Some(support);
            self.cheats.refresh_panel();
        }
    }

    /// Act on what the panel reported this frame.
    pub(super) fn cheat_actions(&mut self, actions: Vec<Action>) {
        if actions.is_empty() {
            return;
        }
        let index_len = self.cheats.index.len();
        let mut user_changed = false;
        // A remove shifts the entries after it, so toggles and adds
        // (which name entries by the index the panel showed) run
        // first, and removes run last, highest index first.
        let (actions, mut removes): (Vec<_>, Vec<_>) = actions
            .into_iter()
            .partition(|action| !matches!(action, Action::Remove(_)));
        removes.sort_by_key(|action| {
            std::cmp::Reverse(match action {
                Action::Remove(index) => *index,
                _ => 0,
            })
        });
        for action in actions.into_iter().chain(removes) {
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
        if user_changed && let Some(path) = self.cheats.path.clone() {
            self.cheats.panel.persistence_error = save_user(&path, &self.cheats.user)
                .err()
                .map(|error| format!("Could not save your cheats. {error}"));
        }
        self.cheats.refresh_panel();
        self.send_cheats();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channelf_unmounted_ram_disables_only_the_invalid_entry() {
        let mut state = State {
            system: Some(System::ChannelF),
            user: ["3f:12", "3040:34", "10840:01"]
                .map(|code| UserCheat {
                    name: code.into(),
                    kind: Kind::Ram,
                    code: code.into(),
                    enabled: true,
                })
                .into(),
            ..State::default()
        };
        for (ram, expected) in [
            (None, [true, false, false]),
            (Some(0x3040..0x3840), [true, true, false]),
            (Some(0x10840..0x10c40), [true, false, true]),
        ] {
            state.channelf_ram = ram;
            state.refresh_panel();
            let active: Vec<_> = state
                .panel
                .entries
                .iter()
                .map(|entry| entry.enabled)
                .collect();
            assert_eq!(active, expected);
            assert_eq!(
                state.patches().ram_writes().len(),
                expected.into_iter().filter(|on| *on).count()
            );
            assert!(state.panel.support.ram);
        }
    }

    #[test]
    fn gba_lists_combine_and_name_the_failing_line() {
        let user = |kind, code: &str, enabled| UserCheat {
            name: "Synthetic".into(),
            kind,
            code: code.into(),
            enabled,
        };
        let state = State {
            system: Some(System::GameBoyAdvance),
            user: vec![
                user(Kind::Ram, "02000000:01\n02000001:02", true),
                user(Kind::Ram, "02000002:03\nnot a code", true),
                user(Kind::Ram, "02000004:04", false),
                user(Kind::Rom, "08000000:0000", true),
            ],
            ..State::default()
        };
        let entries = state.entries();
        assert_eq!(entries[0].error, None);
        assert!(entries[1].error.as_ref().unwrap().starts_with("Line 2:"));
        // The second entry is refused whole, so only three patches remain.
        assert_eq!(state.gba_program().operations().len(), 3);
    }

    #[test]
    fn a_gba_auto_index_entry_installs() {
        let state = State {
            system: Some(System::GameBoyAdvance),
            index: vec![GameCheat {
                name: "Synthetic".into(),
                kind: "auto".into(),
                // A plain 12-digit byte write, detected as CodeBreaker.
                codes: vec!["32000000 0001".into()],
            }],
            index_enabled: vec![true],
            ..State::default()
        };
        assert_eq!(state.entries()[0].error, None);
        assert_eq!(state.gba_program().operations().len(), 1);
    }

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
        assert_eq!(load_user(&path).unwrap(), user);
        assert!(
            load_user(&dir.path().join("missing.toml"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_malformed_file_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_for(dir.path(), "0123456789abcdef0123456789abcdef01234567");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = "this is not [valid toml";
        std::fs::write(&path, original).unwrap();
        assert!(load_user(&path).is_err());
        assert_eq!(
            save_user(&path, &[]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn unknown_kinds_survive_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_for(dir.path(), "0123456789abcdef0123456789abcdef01234567");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "[[cheat]]\nname = \"Future\"\nkind = \"future-kind\"\ncode = \"01020304\"\nenabled = true\nnote = \"keep me\"\n",
        )
        .unwrap();
        assert!(load_user(&path).unwrap().is_empty());
        save_user(&path, &[]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("future-kind") && text.contains("keep me"),
            "{text}"
        );
    }

    #[test]
    fn invalid_entries_are_flagged_and_never_patch() {
        let state = State {
            system: Some(System::MegaDrive),
            index: vec![
                GameCheat {
                    name: "Broken".into(),
                    kind: "game-genie".into(),
                    // I is not in the Game Genie alphabet.
                    codes: vec!["SCRA-BJXI".into()],
                },
                GameCheat {
                    name: "Future kind".into(),
                    kind: "future-kind".into(),
                    codes: vec!["01020304".into()],
                },
            ],
            index_enabled: vec![true, true],
            ..State::default()
        };
        let entries = state.entries();
        assert!(entries[0].error.as_deref().unwrap().contains('I'));
        assert!(entries[1].error.as_deref().unwrap().contains("future-kind"));
        assert!(state.patches().is_empty());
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

    #[test]
    fn families_map_to_their_cheat_system() {
        for (family, system) in [
            (Family::Snes, Some(System::Snes)),
            (Family::NeoGeo, Some(System::NeoGeo)),
            (Family::NeoGeoPocket, Some(System::NeoGeoPocket)),
            (Family::NeoGeoPocketColor, Some(System::NeoGeoPocket)),
            (Family::Atari8Bit, Some(System::AtariXegs)),
            (Family::Nes, Some(System::Nes)),
            (Family::Fds, Some(System::Nes)),
            (Family::Atari2600, Some(System::Atari2600)),
            (Family::Atari7800, Some(System::Atari7800)),
            (Family::Odyssey2, Some(System::Odyssey2)),
            (Family::VirtualBoy, Some(System::VirtualBoy)),
            (Family::Channelf, Some(System::ChannelF)),
            (Family::NeoGeoCd, None),
            (Family::Pcfx, None),
            (Family::Tdo, None),
            (Family::Jaguar, None),
            (Family::Coleco, None),
            (Family::Odyssey, None),
        ] {
            assert_eq!(cheat_system(family), system, "{family:?}");
        }
    }

    #[test]
    fn removing_a_refused_code_sends_the_others_again() {
        let user = |code: &str| UserCheat {
            name: "Synthetic".into(),
            kind: Kind::Rom,
            code: code.into(),
            enabled: true,
        };
        let mut state = State {
            system: Some(System::AtariXegs),
            // The session refused the set: the second offset is past the
            // end of this cartridge.
            support: Some(Support::NONE),
            user: vec![user("0010:05"), user("1FFFFF:05")],
            ..State::default()
        };
        assert!(state.entries().iter().all(|entry| entry.error.is_some()));
        state.user.pop();
        assert_eq!(state.patches().rom_bytes(), &[(0x10, 5, None)]);
    }
}
