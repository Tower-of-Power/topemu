// SPDX-License-Identifier: MPL-2.0
//! Mega `EverDrive` PRO options are keyed by the disc set or cartridge that
//! starts the game. Only a disc-first launch uses a shared battery.

use std::{
    io,
    path::{Path, PathBuf},
};
use top_runtime::config::Config;
use top_session::{PcbSlot, ProBattery, ProMount};

pub(crate) const SLOT: &str = "pro_battery_slot";
pub(crate) const PROTECT: &str = "pro_write_protect";
pub(crate) const SD: &str = "pro_sd_folder";

fn option<'a>(config: &'a Config, game: &str, name: &str) -> Option<&'a str> {
    config.game_options.get(game)?.get(name).map(String::as_str)
}

/// Only an absent preference defaults to slot 1. A bad value must never
/// redirect writes to another game's shared battery.
pub(crate) fn battery(config: &Config, game: &str) -> (Option<PcbSlot>, bool) {
    let slot = match option(config, game, SLOT) {
        None => Some(PcbSlot::FIRST),
        Some(value) => value.parse().ok().and_then(PcbSlot::new),
    };
    (slot, option(config, game, PROTECT) == Some("on"))
}

pub(crate) fn battery_path(saves: &Path, slot: PcbSlot) -> PathBuf {
    saves.join(format!("EverDrive PRO 16 MB-{}.ram", slot.number()))
}

/// Keep the failing attachment path visible on all three launch paths.
/// Typed board failures already have a specific recovery hint.
pub(super) fn media_problem(error: &io::Error, source: &Path) -> crate::load_error::Problem {
    let problem = crate::load_error::from_start(error, source);
    if matches!(problem.kind, crate::load_error::ProblemKind::CouldNotStart) {
        crate::load_error::Problem::new(error.to_string(), "Mega EverDrive PRO")
    } else {
        problem
    }
}

pub(super) fn disc_mount(
    config: &Config,
    game: &str,
    source: &Path,
    saves: &Path,
) -> io::Result<(ProMount, PathBuf)> {
    let (slot, write_protected) = battery(config, game);
    let slot = slot.ok_or_else(|| io::Error::other(top_i18n::t!("md-pro-slot-invalid")))?;
    let mount = ProMount {
        battery: ProBattery::Shared(slot),
        write_protected,
        ..super::prepare_pro(config, game, source)?
    };
    Ok((mount, battery_path(saves, slot)))
}

pub(crate) fn folder(config: &Config, game: &str) -> Option<PathBuf> {
    option(config, game, SD)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn sd(config: &Config, game: &str) -> Option<PathBuf> {
    resolve_sd(config, game, || {
        std::env::var_os("TOP_PRO_SD").map(PathBuf::from)
    })
}

fn resolve_sd(
    config: &Config,
    game: &str,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    folder(config, game).or_else(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::{Launch, no_disc_tests::x32cd_bios, prepare_cartridge_pro, stage_game};
    use std::fs;
    use top_content::Source;
    use top_host_api::{CoreSession, StateContext, StateError, StateSink, StateSource};

    #[test]
    fn pro_folder_overrides_the_environment_only_for_its_game() {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card");
        fs::create_dir(&card).unwrap();
        fs::write(card.join("data"), b"chosen").unwrap();
        let mut config = Config::default();
        let key = "cartridge";
        config
            .game_boards
            .insert(key.into(), top_runtime::pro::KEY.into());
        let options = config.game_options.entry(key.into()).or_default();
        options.insert(SD.into(), card.to_str().unwrap().into());
        options.insert(SLOT.into(), "8".into());
        options.insert(PROTECT.into(), "on".into());
        let fallback = || Some(PathBuf::from("developer"));
        assert_eq!(resolve_sd(&config, key, fallback), Some(card));
        assert_eq!(resolve_sd(&config, "other", fallback), fallback());
        assert_eq!(resolve_sd(&config, "other", || None), None);
        let source = dir.path().join("rom.32x");
        let standalone = prepare_cartridge_pro(&config, key, &source, &[], false, None)
            .unwrap()
            .unwrap();
        let paired = super::super::prepare_pro(&config, key, &source).unwrap();
        for mount in [standalone, paired] {
            assert_eq!(mount.battery, ProBattery::PerGame);
            assert!(!mount.write_protected);
            assert_eq!(&*mount.sd.unwrap().files[0].data, b"chosen");
        }
    }

    #[test]
    fn pro_disc_mount_selects_the_shared_file_and_write_protection_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        let game = "32x-cd-test";
        let options = config.game_options.entry(game.into()).or_default();
        options.insert(SD.into(), dir.path().to_str().unwrap().into());
        let mount =
            |config: &Config| disc_mount(config, game, Path::new("disc.cue"), dir.path()).unwrap();
        let (first, file) = mount(&config);
        assert!(file.ends_with("EverDrive PRO 16 MB-1.ram"));
        assert_eq!(first.battery, ProBattery::Shared(PcbSlot::FIRST));
        assert!(!first.write_protected);
        let options = config.game_options.get_mut(game).unwrap();
        options.insert(SLOT.into(), "9".into());
        options.insert(PROTECT.into(), "on".into());
        let (last, file) = mount(&config);
        assert!(file.ends_with("EverDrive PRO 16 MB-9.ram"));
        assert_eq!(last.battery, ProBattery::Shared(PcbSlot::new(9).unwrap()));
        assert!(last.write_protected);
        assert_eq!(battery(&config, "other"), (Some(PcbSlot::FIRST), false));
        for invalid in ["0", "10", "bad"] {
            config
                .game_options
                .get_mut(game)
                .unwrap()
                .insert(SLOT.into(), invalid.into());
            let error = disc_mount(&config, game, Path::new("disc.cue"), dir.path())
                .err()
                .unwrap();
            assert_eq!(error.to_string(), top_i18n::t!("md-pro-slot-invalid"));
        }
    }

    struct Saved(Vec<u8>);

    impl StateSink for Saved {
        fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }

    #[test]
    fn pro_disc_state_requires_the_same_card_contents_across_folder_moves() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let folders = crate::folders::Folders::legacy(root.into());
        let mut config = Config::default();
        x32cd_bios(&mut config, root);
        let source = Source::file(crate::disc_target::tests::cue(root, "Enhanced", true).0);
        let key = stage_game(&config, &folders, &source, None).unwrap().key;
        config
            .game_boards
            .insert(key.clone(), top_runtime::pro::KEY.into());
        let mut start = |path: &Path| {
            let options = config.game_options.entry(key.clone()).or_default();
            options.insert(SLOT.into(), "4".into());
            options.insert(SD.into(), path.to_str().unwrap().into());
            let staged = stage_game(&config, &folders, &source, None).unwrap();
            assert!(
                staged
                    .pcb_path()
                    .unwrap()
                    .ends_with("EverDrive PRO 16 MB-4.ram")
            );
            let Launch::X32Cd(launch) = staged.launch else {
                panic!("expected 32X CD");
            };
            launch.media.session(None).unwrap()
        };
        let card = root.join("first");
        let moved = root.join("second");
        fs::create_dir(&card).unwrap();
        fs::write(card.join("data"), [1]).unwrap();
        let mut saved = Saved(Vec::new());
        start(&card)
            .save_state(StateContext::File, &mut saved)
            .unwrap();
        fs::rename(&card, &moved).unwrap();
        let load = |mut session: top_session::NativeSession<top_core::S32xCd>| {
            session.load_state(StateContext::File, StateSource::Bytes(&saved.0))
        };
        load(start(&moved)).unwrap();
        fs::write(moved.join("data"), [2]).unwrap();
        assert_eq!(
            load(start(&moved)),
            Err(StateError::IncompatibleOption(
                top_session::PRO_SD_IDENTITY_FIELD
            ))
        );
    }
}
