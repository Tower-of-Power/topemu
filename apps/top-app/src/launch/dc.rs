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
        BootFirmware, CABLE_KEY, CABLES, CivilTime, ConsoleProfile, ConsoleRegion, DcStart,
        REGION_KEY, REGIONS, cable_label, chosen_cable, chosen_region, disc_region, region_label,
        resolve_firmware,
    },
    mdcd::CdToc,
};
use top_ui::{game_list::System, settings::DataFolder};

use super::{
    BoardSource, BoardStatus, GameRuntime, Launch, Refusal, Source, Staged, ngcd, pcfx::DiscSet,
};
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

struct ConsoleChoice<'a> {
    profile: ConsoleProfile,
    bios: Option<&'a Path>,
    source: BoardSource,
}

/// The board line describes the region, cable and boot ROM. A saved cable
/// choice can select composite even though it is also the fallback.
fn console<'a>(config: &'a Config, key: &str, disc: &CdToc) -> ConsoleChoice<'a> {
    let chosen = chosen_region(ngcd::option(config, key, REGION_KEY));
    let (region, mut source) = if let Some(region) = chosen {
        (region, BoardSource::Explicit)
    } else if let Some(region) = disc_region(disc) {
        (region, BoardSource::Header)
    } else {
        (ConsoleRegion::NorthAmerica, BoardSource::Detected)
    };
    let cable = ngcd::option(config, key, CABLE_KEY)
        .filter(|value| CABLES.iter().any(|(key, _)| key == value));
    let bios = crate::bios::path(config, firmware::Slot::DcBoot.key());
    if cable.is_some() || bios.is_some() {
        source = BoardSource::Explicit;
    }
    let mut profile = ConsoleProfile::retail(region);
    profile.cable = chosen_cable(cable);
    ConsoleChoice {
        profile,
        bios,
        source,
    }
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
    let set = DiscSet::prepare(choice, DiscFamily::Dreamcast, || {
        t!("error-dc-disc-foreign")
    })
    .map_err(|problem| refuse(*problem))?;
    let fingerprints: Vec<_> = set.discs.iter().map(ResidentDisc::fingerprint).collect();
    let discs: Vec<CdToc> = set.discs.iter().map(|disc| disc.toc().clone()).collect();
    let choice = console(config, &key, &discs[set.initial]);
    let firmware = resolve_firmware(choice.bios, &folders.path(DataFolder::Bios, config))
        .map_err(|error| refuse(Problem::dc_firmware(error)))?;
    let files = save_files(folders, config, &state_stem(&key, &discs, &fingerprints));
    let media = Media {
        profile: choice.profile,
        firmware,
        discs,
        initial: set.initial,
        titles: set.titles,
    };
    Ok(staged(source, key, files, media, choice.source, trace))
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

fn staged(
    source: &Source,
    key: String,
    files: GameFiles,
    media: Media,
    board_source: BoardSource,
    trace: &Trace,
) -> Staged {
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
            source: board_source,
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
    use std::{fs, sync::Arc};

    use top_content::{ImportOptions, StreamOptions, stream_disc};
    use top_runtime::launch::dc::Cable;

    use super::*;

    /// A console with a synthetic 2 MiB boot ROM that loops in place, and no disc.
    pub(crate) fn synthetic(folders: &Folders, config: &Config) -> Staged {
        let mut bytes = vec![0u8; 0x20_0000];
        // BRA -2; NOP.
        bytes[0..4].copy_from_slice(&[0xFE, 0xAF, 0x09, 0x00]);
        let key = content_key::dc_disc([0x44; 32]);
        let choice = console(config, &key, &CdToc::default());
        let media = Media {
            profile: choice.profile,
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
            choice.source,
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
    fn board_source_follows_region_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("disc.gdi");
        fs::write(
            &path,
            "3\n1 0 4 2048 low.bin 0\n2 1 0 2352 audio.raw 0\n3 45000 4 2048 high.bin 0\n",
        )
        .unwrap();
        fs::write(dir.path().join("low.bin"), [0; 2048]).unwrap();
        fs::write(dir.path().join("audio.raw"), [0; 2352]).unwrap();
        let mut boot = [0; 2048];
        boot[..16].copy_from_slice(b"SEGA SEGAKATANA ");
        boot[0x30..0x38].copy_from_slice(b"  E     ");
        fs::write(dir.path().join("high.bin"), boot).unwrap();
        let disc = stream_disc(&path, &ImportOptions::new(), &StreamOptions::default()).unwrap();
        let resolved = |config: &Config, key| {
            let choice = console(config, key, disc.toc());
            (choice.profile.region, choice.source)
        };
        let mut config = Config::default();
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
    fn board_source_counts_only_valid_cable_choices() {
        let mut config = Config::default();
        let disc = CdToc::default();
        config.options.insert(CABLE_KEY.into(), "vga".into());
        let choice = console(&config, "game", &disc);
        assert_eq!(choice.profile.cable, Cable::Vga);
        assert_eq!(choice.source, BoardSource::Explicit);
        for (value, cable, source) in [
            ("rgb", Cable::Rgb, BoardSource::Explicit),
            ("composite", Cable::Composite, BoardSource::Explicit),
            ("invalid", Cable::Composite, BoardSource::Detected),
        ] {
            let own = config.game_options.entry("game".into()).or_default();
            own.insert(CABLE_KEY.into(), value.into());
            let choice = console(&config, "game", &disc);
            assert_eq!((choice.profile.cable, choice.source), (cable, source));
        }
    }

    #[test]
    fn staged_board_source_follows_the_boot_rom_choice() {
        let folders = Folders::legacy("root".into());
        let mut config = Config::default();
        let slot = firmware::Slot::DcBoot.key();
        crate::bios::set_path(&mut config, slot, Some(""));
        let automatic = console(&config, "game", &CdToc::default());
        assert_eq!(automatic.profile.region, ConsoleRegion::NorthAmerica);
        assert_eq!(automatic.profile.cable, Cable::Composite);
        assert_eq!(automatic.bios, None);
        assert_eq!(
            synthetic(&folders, &config).board.source,
            BoardSource::Detected
        );
        crate::bios::set_path(&mut config, slot, Some("chosen.bin"));
        let choice = console(&config, "game", &CdToc::default());
        assert_eq!(choice.bios, Some(Path::new("chosen.bin")));
        assert_eq!(
            synthetic(&folders, &config).board.source,
            BoardSource::Explicit
        );
    }

    #[test]
    fn the_console_has_the_titles_of_its_discs() {
        let folders = Folders::legacy("root".into());
        let staged = synthetic(&folders, &Config::default());
        assert_eq!(staged.dc_titles().unwrap(), ["Disc 1"]);
        assert!(!staged.save_enabled);
    }
}
