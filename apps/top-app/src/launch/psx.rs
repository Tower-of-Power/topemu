// SPDX-License-Identifier: MPL-2.0
//! Starting a `PlayStation` disc (ADR-0053). The console needs the firmware of
//! its region; a launch without it is refused and names what is missing.
//!
//! The discs are the opened image, or the numbered set or playlist it belongs
//! to, and the drive swaps between them. The console follows the region of the
//! disc unless the player chose one.
//!
//! The console starts with the memory cards that the player chose for the game
//! (`desktop::memory_cards`).

use std::{io, path::Path};

use top_content::{
    ContentId, DiscFamily, Family, MediumId, MediumScheme, Profile, ResidentDisc, firmware,
    playstation_lead_in,
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_runtime::{
    Clock, RuntimeOptions,
    config::Config,
    content_key,
    launch::psx::{
        ConsoleFirmware, ConsoleRegion, PsxStart, REGION_KEY, REGIONS, card_name, check_cards,
        chosen_cards, chosen_region, disc_region, region_label, resolve_firmware,
    },
    mdcd::CdToc,
    save_units::Choice,
};
use top_ui::{game_list::System, settings::DataFolder};

use super::{
    BoardSource, BoardStatus, GameRuntime, Launch, Refusal, Source, Staged, ngcd, pcfx::DiscSet,
};
use crate::{
    diagnostic_log::{self, Firmware},
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
    load_trace::Trace,
};

const GENERAL: &str = "general";

pub(crate) fn game_key(key: &str) -> bool {
    content_key::is_psx(key)
}

pub(crate) fn disc_key(disc: &ResidentDisc) -> String {
    content_key::psx_disc(disc.fingerprint())
}

/// The rows of the settings page.
pub(crate) fn options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let general = OptionCategory {
        key: GENERAL.into(),
        label: "General".into(),
        description: String::new(),
    };
    let region = OptionDef {
        key: REGION_KEY.into(),
        label: "Console region".into(),
        description: "The region of the console. A console plays only the discs of its own region. Each region needs its own BIOS. It changes the next time the game starts.".into(),
        category: Some(GENERAL.into()),
        values: REGIONS
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: REGIONS[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    };
    (vec![general], vec![region])
}

struct ConsoleChoice<'a> {
    region: ConsoleRegion,
    bios: Option<&'a Path>,
    source: BoardSource,
}

/// The disc's licence text supplies the region unless the player chose one.
/// Choosing a BIOS for that region also selects the console model.
fn console<'a>(config: &'a Config, key: &str, disc: &CdToc) -> ConsoleChoice<'a> {
    let chosen = chosen_region(ngcd::option(config, key, REGION_KEY));
    let header = disc_region(disc);
    let region = chosen.or(header).unwrap_or(ConsoleRegion::NorthAmerica);
    let bios = crate::bios::path(config, firmware::psx::slot(region).key());
    let source = if chosen.is_some() || bios.is_some() {
        BoardSource::Explicit
    } else if header.is_some() {
        BoardSource::Header
    } else {
        BoardSource::Detected
    };
    ConsoleChoice {
        region,
        bios,
        source,
    }
}

/// An admitted console with its discs, ready to start any number of times.
pub(super) struct Media {
    region: ConsoleRegion,
    firmware: ConsoleFirmware,
    discs: Vec<CdToc>,
    /// The disc in the drive when the power comes on.
    initial: usize,
    cards: [Choice; 2],
    pub titles: Vec<String>,
}

impl Media {
    /// # Errors
    /// Returns an unreadable memory card or a startup error.
    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        save: &Path,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        PsxStart {
            firmware: self.firmware.clone(),
            discs: self.discs.clone(),
            initial: self.initial,
            saves: save.parent().map(Path::to_owned),
            cards: self.cards,
        }
        .spawn(clock, options)
        .map(GameRuntime::new)
    }

    pub(super) fn diagnostic_media(&self) -> diagnostic_log::Media {
        diagnostic_log::Media {
            system: Family::Psx.label(),
            region: Some(region_label(self.region).into()),
            discs: self
                .discs
                .iter()
                .map(diagnostic_log::Disc::from_toc)
                .collect(),
            is_disc_boot: true,
            firmware: vec![Firmware::File(
                "PlayStation BIOS",
                self.firmware.path.clone(),
            )],
            ..diagnostic_log::Media::default()
        }
    }
}

/// The stem of the state files: the key of a game on one disc, and the digest
/// of the list for a set, so that every disc of the set finds the same states
/// (ADR-0066 K3).
fn state_stem(key: &str, discs: &[CdToc], fingerprints: &[[u8; 32]]) -> String {
    let profile = Profile::from_key(System::Psx.info().key);
    let Some(profile) = profile.filter(|_| fingerprints.len() > 1) else {
        return key.to_owned();
    };
    let media = fingerprints
        .iter()
        .zip(discs)
        .enumerate()
        .map(|(place, (&digest, disc))| MediumId {
            role: match place {
                0 => "disc".into(),
                _ => format!("disc.{}", place + 1),
            },
            scheme: MediumScheme::Fingerprint,
            digest,
            size: u64::from(disc.lead_out()),
        })
        .collect();
    ContentId { profile, media }.set_key(Family::Psx.key())
}

/// Resolve the BIOS before inspecting either memory card.
fn prepare_console(
    config: &Config,
    folders: &Folders,
    source: &Source,
    key: &str,
    choice: &ConsoleChoice<'_>,
) -> Result<(ConsoleFirmware, [Choice; 2]), Refusal> {
    let refuse = |problem| Refusal::new(source, Some(key.to_owned()), problem);
    let firmware = resolve_firmware(
        choice.region,
        choice.bios,
        &folders.path(DataFolder::Bios, config),
    )
    .map_err(|error| refuse(Problem::psx_firmware(error)))?;
    // An unreadable card must not close the game that runs now.
    let cards = chosen_cards(|name| ngcd::option(config, key, name))
        .and_then(|cards| {
            check_cards(&folders.path(DataFolder::Saves, config), &cards)?;
            Ok(cards)
        })
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    Ok((firmware, cards))
}

/// Stage the console for an opened disc.
///
/// # Errors
/// Reports a disc that cannot be used, or the firmware that is missing.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    mounted: Option<ngcd::Choice>,
    trace: &Trace,
) -> Result<Staged, Refusal> {
    let Some(choice) = mounted else {
        return Err(Refusal::new(source, None, Problem::psx_no_disc()));
    };
    let key = disc_key(&choice.probe.disc);
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let set = DiscSet::prepare(choice, DiscFamily::PlayStation, "error-psx-disc-foreign")
        .map_err(|problem| refuse(*problem))?;
    let fingerprints: Vec<_> = set.discs.iter().map(ResidentDisc::fingerprint).collect();
    let discs = set
        .discs
        .iter()
        .map(|disc| {
            let lead_in = playstation_lead_in(disc.toc())?;
            Ok(disc.toc().clone().with_lead_in(lead_in))
        })
        .collect::<Result<Vec<_>, top_content::DiscError>>()
        .map_err(|error| refuse(Problem::new(error.to_string(), "Disc import")))?;
    let choice = console(config, &key, &discs[set.initial]);
    let (firmware, cards) = prepare_console(config, folders, source, &key, &choice)?;
    let files = save_files(folders, config, &state_stem(&key, &discs, &fingerprints));
    let media = Media {
        region: choice.region,
        firmware,
        discs,
        initial: set.initial,
        cards,
        titles: set.titles,
    };
    Ok(staged(source, key, files, media, choice.source, trace))
}

/// The state files of a game and the file of the card in the first slot.
pub(crate) fn save_files(folders: &Folders, config: &Config, stem: &str) -> GameFiles {
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: folders
            .path(DataFolder::Saves, config)
            .join(card_name(0).unwrap_or_default()),
        slots: std::array::from_fn(|i| states.join(format!("{stem}.slot{}.state", i + 1))),
        notice: None,
    }
}

fn staged(
    source: &Source,
    key: String,
    files: GameFiles,
    media: Media,
    board_source: BoardSource,
    trace: &Trace,
) -> Staged {
    let name = Family::Psx.label();
    let short = format!(
        "{} · {}",
        region_label(media.region),
        media.firmware.version
    );
    let mut full = format!("{name} · {short}");
    if let Some(title) = media.titles.get(media.initial) {
        full.push('\n');
        full.push_str(title);
    }
    Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.clone().into(),
        key,
        files,
        board: BoardStatus {
            short,
            full,
            source: board_source,
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        movie: None,
        family: Family::Psx,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Psx(Box::new(media)),
        save_enabled: false,
        bytes: Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use top_core::psx::{ConsoleProfile, MainBoard};

    use super::*;

    /// A console with a firmware of our own that stays in one place, and no
    /// disc.
    pub(crate) fn synthetic(folders: &Folders, config: &Config) -> Staged {
        let mut bytes = vec![0; 0x8_0000];
        // BEQ R0, R0, -1.
        bytes[..4].copy_from_slice(&0x1000_ffff_u32.to_le_bytes());
        let key = content_key::psx_disc([0x33; 32]);
        let choice = console(config, &key, &CdToc::default());
        let media = Media {
            region: choice.region,
            cards: chosen_cards(|name| ngcd::option(config, &key, name)).unwrap(),
            firmware: ConsoleFirmware {
                bytes: Arc::from(bytes),
                profile: ConsoleProfile::new(MainBoard::Pu18, choice.region),
                version: "Version 0.0",
                path: "firmware.bin".into(),
            },
            discs: Vec::new(),
            initial: 0,
            titles: vec!["Disc 1".into()],
        };
        let files = save_files(folders, config, &key);
        staged(
            &Source::file("disc.cue"),
            key,
            files,
            media,
            choice.source,
            &Trace::default(),
        )
    }

    #[test]
    fn a_set_has_one_stem_and_a_single_disc_keeps_its_key() {
        let disc = CdToc::default();
        let one = state_stem("psx-disc-x", std::slice::from_ref(&disc), &[[1; 32]]);
        assert_eq!(one, "psx-disc-x");
        let discs = [disc.clone(), disc];
        let set = state_stem("psx-disc-x", &discs, &[[1; 32], [2; 32]]);
        assert!(set.starts_with("psx-set-") && set.len() == 8 + 64, "{set}");
        // Opened from the second disc.
        assert_eq!(set, state_stem("psx-disc-y", &discs, &[[1; 32], [2; 32]]));
        assert_ne!(set, state_stem("psx-disc-x", &discs, &[[2; 32], [1; 32]]));
    }

    #[test]
    fn regional_bios_is_required_before_cards() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let mut config = Config::default();
        config.options.insert(REGION_KEY.into(), "europe".into());
        let choice = console(&config, "game", &CdToc::default());
        let source = Source::file(dir.path().join("private.cue"));
        let refusal = prepare_console(&config, &folders, &source, "game", &choice)
            .err()
            .unwrap();
        let saves = folders.path(DataFolder::Saves, &config);
        crate::load_error::assert_catalogue(
            &refusal.problem,
            Family::Psx,
            &[
                "machine-psx",
                "model-psx-retail",
                "region-psx-europe",
                "role-psx-psx-bios-europe",
                "revision-psx-version-3-0",
            ],
        );
        assert!(!saves.exists());
    }

    #[test]
    fn board_source_follows_region_precedence() {
        let mut lead_in = CdToc::default().lead_in();
        lead_in.wobble = Some(*b"SCEE");
        let disc = CdToc::default().with_lead_in(lead_in);
        let mut config = Config::default();
        let resolved = |config: &Config, key| {
            let choice = console(config, key, &disc);
            (choice.region, choice.source)
        };
        let europe = (ConsoleRegion::Europe, BoardSource::Header);
        assert_eq!(resolved(&config, "game"), europe);
        config.options.insert(REGION_KEY.into(), "japan".into());
        let japan = (ConsoleRegion::Japan, BoardSource::Explicit);
        assert_eq!(resolved(&config, "game"), japan);
        let own = config.game_options.entry("game".into()).or_default();
        own.insert(REGION_KEY.into(), "usa".into());
        assert_eq!(
            resolved(&config, "game"),
            (ConsoleRegion::NorthAmerica, BoardSource::Explicit)
        );
        assert_eq!(resolved(&config, "other"), japan);
        for value in ["auto", "invalid"] {
            let own = config.game_options.entry("game".into()).or_default();
            own.insert(REGION_KEY.into(), value.into());
            assert_eq!(resolved(&config, "game"), europe);
        }
    }

    #[test]
    fn board_source_counts_only_the_bios_for_the_resolved_region() {
        let mut config = Config::default();
        let disc = CdToc::default();
        crate::bios::set_path(&mut config, firmware::Slot::PsxJapan.key(), Some("jp.bin"));
        let slot = firmware::Slot::PsxAmerica.key();
        crate::bios::set_path(&mut config, slot, Some(""));
        let choice = console(&config, "game", &disc);
        assert_eq!(choice.region, ConsoleRegion::NorthAmerica);
        assert_eq!(choice.bios, None);
        assert_eq!(choice.source, BoardSource::Detected);

        crate::bios::set_path(&mut config, slot, Some("us.bin"));
        let choice = console(&config, "game", &disc);
        assert_eq!(choice.bios, Some(Path::new("us.bin")));
        assert_eq!(choice.source, BoardSource::Explicit);
    }

    #[test]
    fn the_console_has_the_titles_of_its_discs() {
        let folders = Folders::legacy("root".into());
        let staged = synthetic(&folders, &Config::default());
        assert_eq!(staged.board.source, BoardSource::Detected);
        assert_eq!(staged.psx_titles().unwrap(), ["Disc 1"]);
        assert!(!staged.save_enabled);
    }
}
