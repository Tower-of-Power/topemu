// SPDX-License-Identifier: MPL-2.0
//! Starting a Sega Dreamcast disc (ADR-0060). The console needs the 2 MiB boot
//! ROM; a launch without it is refused and names what is missing.
//!
//! The discs are the opened image, or the numbered set or playlist it belongs
//! to, and the drive swaps between them. The console follows the region of the
//! first disc's IP.BIN area symbols unless the player chose one.

use std::{io, path::Path};

use top_content::{
    ContentId, DiscFamily, Family, MediumId, MediumScheme, Profile, ResidentDisc, firmware,
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_i18n::t;
use top_runtime::{
    Clock, RuntimeOptions,
    config::Config,
    content_key,
    launch::dc::{
        BootFirmware, CABLE_KEY, CABLES, Cable, ConsoleProfile, ConsoleRegion, DcStart, REGION_KEY,
        REGIONS, cable_label, chosen_cable, chosen_region, disc_region, region_label,
        resolve_firmware,
    },
    mdcd::CdToc,
};
use top_time::civil::CivilTime;
use top_ui::{game_list::System, settings::DataFolder};

use super::{BoardStatus, GameRuntime, Launch, Refusal, Source, Staged, ngcd, pcfx::DiscSet};
use crate::{
    diagnostic_log::{self, Firmware},
    folders::{Folders, GameFiles},
    load_error::Problem,
    load_trace::Trace,
};

const GENERAL: &str = "general";

pub(crate) fn game_key(key: &str) -> bool {
    content_key::is_dc(key)
}

pub(crate) fn disc_key(disc: &ResidentDisc) -> String {
    content_key::dc_disc(disc.fingerprint())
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
        description: "The region stored in the console's flash memory. It changes the next time the game starts.".into(),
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
    let cable = OptionDef {
        key: CABLE_KEY.into(),
        label: "Video cable".into(),
        description: "The video cable wired to the console. VGA selects 480p progressive scan; some titles require composite or RGB. It changes the next time the game starts.".into(),
        category: Some(GENERAL.into()),
        values: CABLES
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: CABLES[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    };
    (vec![general], vec![region, cable])
}

/// The region of the console for a game: the choice of the player, or else
/// the region of the first disc's IP.BIN area symbols.
fn region(config: &Config, key: &str, first: &CdToc) -> ConsoleRegion {
    chosen_region(ngcd::option(config, key, REGION_KEY))
        .or_else(|| disc_region(first))
        .unwrap_or(ConsoleRegion::NorthAmerica)
}

fn cable(config: &Config, key: &str) -> Cable {
    chosen_cable(ngcd::option(config, key, CABLE_KEY))
}

/// An admitted console with its discs, ready to start any number of times.
pub(super) struct Media {
    profile: ConsoleProfile,
    firmware: BootFirmware,
    discs: Vec<CdToc>,
    /// The disc in the drive when the power comes on.
    initial: usize,
    pub titles: Vec<String>,
}

impl Media {
    /// # Errors
    /// Returns a startup error.
    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        DcStart {
            firmware: self.firmware.clone(),
            profile: self.profile,
            discs: self.discs.clone(),
            initial: self.initial,
            date: CivilTime::Y2000,
        }
        .spawn(clock, options)
        .map(GameRuntime::new)
    }

    pub(super) fn diagnostic_media(&self) -> diagnostic_log::Media {
        diagnostic_log::Media {
            system: Family::Dc.label(),
            region: Some(region_label(self.profile.region).into()),
            discs: self
                .discs
                .iter()
                .map(diagnostic_log::Disc::from_toc)
                .collect(),
            is_disc_boot: true,
            firmware: vec![Firmware::File(
                "Dreamcast boot ROM",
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
    let profile = Profile::from_key(System::Dc.info().key);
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
    ContentId { profile, media }.set_key(Family::Dc.key())
}

/// Stage the console for an opened disc.
///
/// # Errors
/// Reports a disc that cannot be used, or the boot ROM that is missing.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    mounted: Option<ngcd::Choice>,
    trace: &Trace,
) -> Result<Staged, Refusal> {
    let Some(choice) = mounted else {
        return Err(Refusal::new(source, None, Problem::dc_no_disc()));
    };
    let key = disc_key(&choice.probe.disc);
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let set = DiscSet::prepare(config, folders, choice, DiscFamily::Dreamcast, || {
        t!("error-dc-disc-foreign")
    })
    .map_err(|problem| refuse(*problem))?;
    let fingerprints: Vec<_> = set.discs.iter().map(ResidentDisc::fingerprint).collect();
    let discs: Vec<CdToc> = set.discs.iter().map(|disc| disc.toc().clone()).collect();
    let region = region(config, &key, &discs[set.initial]);
    let mut profile = ConsoleProfile::retail(region);
    profile.cable = cable(config, &key);
    let firmware = resolve_firmware(
        crate::bios::path(config, firmware::Slot::DcBoot.key()),
        &folders.path(DataFolder::Bios, config),
    )
    .map_err(|error| refuse(Problem::dc_firmware(error)))?;
    let files = save_files(folders, config, &state_stem(&key, &discs, &fingerprints));
    let media = Media {
        profile,
        firmware,
        discs,
        initial: set.initial,
        titles: set.titles,
    };
    Ok(staged(source, key, files, media, trace))
}

/// The state files of a game. Flash persistence is not yet wired to a file.
pub(crate) fn save_files(folders: &Folders, config: &Config, stem: &str) -> GameFiles {
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: folders
            .path(DataFolder::Saves, config)
            .join(format!("{stem}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("{stem}.slot{}.state", i + 1))),
        notice: None,
    }
}

fn staged(source: &Source, key: String, files: GameFiles, media: Media, trace: &Trace) -> Staged {
    let name = Family::Dc.label();
    let short = format!(
        "{} · {} · {}",
        region_label(media.profile.region),
        cable_label(media.profile.cable),
        media.firmware.revision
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
            source: super::BoardSource::Explicit,
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        family: Family::Dc,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Dc(Box::new(media)),
        save_enabled: false,
        bytes: Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use super::*;

    /// A console with a synthetic 2 MiB boot ROM that loops in place, and no disc.
    pub(crate) fn synthetic(folders: &Folders, config: &Config) -> Staged {
        let mut bytes = vec![0u8; firmware::dc::LEN as usize];
        // BRA -2; NOP.
        bytes[0..4].copy_from_slice(&[0xFE, 0xAF, 0x09, 0x00]);
        let key = content_key::dc_disc([0x44; 32]);
        let mut profile = ConsoleProfile::retail(ConsoleRegion::NorthAmerica);
        profile.cable = cable(config, &key);
        let media = Media {
            profile,
            firmware: BootFirmware {
                bytes: Arc::from(bytes),
                revision: "0.0",
                path: "dc_boot.bin".into(),
            },
            discs: Vec::new(),
            initial: 0,
            titles: vec!["Disc 1".into()],
        };
        let files = save_files(folders, config, &key);
        staged(
            &Source::file("disc.gdi"),
            key,
            files,
            media,
            &Trace::default(),
        )
    }

    #[test]
    fn a_set_has_one_stem_and_a_single_disc_keeps_its_key() {
        let disc = CdToc::default();
        let one = state_stem("dc-disc-x", std::slice::from_ref(&disc), &[[1; 32]]);
        assert_eq!(one, "dc-disc-x");
        let discs = [disc.clone(), disc];
        let set = state_stem("dc-disc-x", &discs, &[[1; 32], [2; 32]]);
        assert!(set.starts_with("dc-set-") && set.len() == 7 + 64, "{set}");
        assert_eq!(set, state_stem("dc-disc-y", &discs, &[[1; 32], [2; 32]]));
        assert_ne!(set, state_stem("dc-disc-x", &discs, &[[2; 32], [1; 32]]));
    }

    #[test]
    fn the_console_has_the_titles_of_its_discs() {
        let folders = Folders::legacy("root".into());
        let staged = synthetic(&folders, &Config::default());
        assert_eq!(staged.dc_titles().unwrap(), ["Disc 1"]);
        assert!(!staged.save_enabled);
    }
}
