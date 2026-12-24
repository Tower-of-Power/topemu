// SPDX-License-Identifier: MPL-2.0
//! Starting a `PlayStation` disc (ADR-0053). The console needs the firmware of
//! its region; a launch without it is refused and names what is missing.
//!
//! The discs are the opened image, or the numbered set or playlist it belongs
//! to, and the drive swaps between them. The console follows the region of the
//! disc unless the player chose one.
//!
//! The memory cards are read when the console starts and are not written back
//! (`top_runtime::launch::psx`, rule 4). The status of the game says so.

use std::{io, path::Path};

use top_content::{
    ContentId, DiscFamily, Family, MediumId, MediumScheme, Profile, ResidentDisc, firmware,
    playstation_lead_in,
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_i18n::t;
use top_runtime::{
    Clock, RuntimeOptions,
    config::Config,
    content_key,
    launch::psx::{
        ConsoleFirmware, ConsoleRegion, PsxStart, REGION_KEY, REGIONS, card_name, chosen_region,
        disc_region, read_cards, region_label, resolve_firmware,
    },
    mdcd::CdToc,
};
use top_ui::{game_list::System, settings::DataFolder};

use super::{BoardStatus, GameRuntime, Launch, Refusal, Source, Staged, ngcd, pcfx::DiscSet};
use crate::{
    diagnostic_log::{self, Firmware},
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
    load_trace::Trace,
};

const GENERAL: &str = "general";
const CARDS_NOT_KEPT: &str = "Memory cards are not written to files yet: what a game saves on them is lost when it closes. Use the state slots.";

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

/// The region of the console for a game: the choice of the player, or else
/// the region of the first disc.
fn region(config: &Config, key: &str, first: &CdToc) -> ConsoleRegion {
    chosen_region(ngcd::option(config, key, REGION_KEY))
        .or_else(|| disc_region(first))
        .unwrap_or(ConsoleRegion::NorthAmerica)
}

/// An admitted console with its discs, ready to start any number of times.
pub(super) struct Media {
    region: ConsoleRegion,
    firmware: ConsoleFirmware,
    discs: Vec<CdToc>,
    /// The disc in the drive when the power comes on.
    initial: usize,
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
            cards: read_cards(save.parent().unwrap_or(Path::new("")))?,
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
    let choice = match mounted {
        Some(choice) => choice,
        None => return Err(Refusal::new(source, None, Problem::psx_no_disc())),
    };
    let key = disc_key(&choice.probe.disc);
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let set = DiscSet::prepare(config, folders, choice, DiscFamily::PlayStation, || {
        t!("error-psx-disc-foreign")
    })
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
    let region = region(config, &key, &discs[set.initial]);
    let slot = firmware::psx::slot(region);
    let firmware = resolve_firmware(
        region,
        crate::bios::path(config, slot.key()),
        &folders.path(DataFolder::Bios, config),
    )
    .map_err(|error| refuse(Problem::psx_firmware(error)))?;
    let files = save_files(folders, config, &state_stem(&key, &discs, &fingerprints));
    // An unreadable card must not close the game that runs now.
    read_cards(files.save.parent().unwrap_or(Path::new("")))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    let media = Media {
        region,
        firmware,
        discs,
        initial: set.initial,
        titles: set.titles,
    };
    Ok(staged(source, key, files, media, trace))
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

fn staged(source: &Source, key: String, files: GameFiles, media: Media, trace: &Trace) -> Staged {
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
    full.push('\n');
    full.push_str(CARDS_NOT_KEPT);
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
            source: super::BoardSource::Explicit,
            sms_profile: None,
        },
        svp_cartridge_boot: false,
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
        let region = ConsoleRegion::NorthAmerica;
        let media = Media {
            region,
            firmware: ConsoleFirmware {
                bytes: Arc::from(bytes),
                profile: ConsoleProfile::new(MainBoard::Pu18, region),
                version: "Version 0.0",
                path: "firmware.bin".into(),
            },
            discs: Vec::new(),
            initial: 0,
            titles: vec!["Disc 1".into()],
        };
        let key = content_key::psx_disc([0x33; 32]);
        let files = save_files(folders, config, &key);
        staged(
            &Source::file("disc.cue"),
            key,
            files,
            media,
            &Trace::default(),
        )
    }

    #[test]
    fn a_set_has_one_stem_and_a_single_disc_keeps_its_key() {
        let disc = CdToc::default();
        let one = state_stem("psx-disc-x", &[disc.clone()], &[[1; 32]]);
        assert_eq!(one, "psx-disc-x");
        let discs = [disc.clone(), disc];
        let set = state_stem("psx-disc-x", &discs, &[[1; 32], [2; 32]]);
        assert!(set.starts_with("psx-set-") && set.len() == 8 + 64, "{set}");
        // Opened from the second disc.
        assert_eq!(set, state_stem("psx-disc-y", &discs, &[[1; 32], [2; 32]]));
        assert_ne!(set, state_stem("psx-disc-x", &discs, &[[2; 32], [1; 32]]));
    }

    #[test]
    fn the_games_own_region_wins_over_the_general_one_and_the_disc() {
        let mut lead_in = CdToc::default().lead_in();
        lead_in.wobble = Some(*b"SCEE");
        let disc = CdToc::default().with_lead_in(lead_in);
        let mut config = Config::default();
        assert_eq!(region(&config, "game", &disc), ConsoleRegion::Europe);
        let unknown = CdToc::default();
        assert_eq!(
            region(&config, "game", &unknown),
            ConsoleRegion::NorthAmerica
        );
        config.options.insert(REGION_KEY.into(), "japan".into());
        assert_eq!(region(&config, "game", &disc), ConsoleRegion::Japan);
        let own = config.game_options.entry("game".into()).or_default();
        own.insert(REGION_KEY.into(), "usa".into());
        assert_eq!(region(&config, "game", &disc), ConsoleRegion::NorthAmerica);
        assert_eq!(region(&config, "other", &disc), ConsoleRegion::Japan);
    }

    #[test]
    fn the_status_says_that_the_cards_are_not_kept() {
        let folders = Folders::legacy("root".into());
        let staged = synthetic(&folders, &Config::default());
        assert!(staged.board.full.contains(CARDS_NOT_KEPT));
        assert_eq!(staged.psx_titles().unwrap(), ["Disc 1"]);
        assert!(!staged.save_enabled);
    }
}
