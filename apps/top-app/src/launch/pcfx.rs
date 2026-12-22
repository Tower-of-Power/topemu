// SPDX-License-Identifier: MPL-2.0
//! Desktop admission and construction settings for the native PC-FX session.
//!
//! The console BIOS is the one chosen in Settings → BIOS, else one recognised
//! by content in the BIOS folder. A missing or refused BIOS and a refused
//! disc are reported before anything replaces the running game. The discs are
//! the opened image, or the numbered set or playlist it belongs to, and the
//! tray swaps between them. Internal backup memory and the FX-BMP card are
//! shared by every game and saved apart.
//!
//! CD+G and Photo CD are not claimed. CUE import synthesises subchannel data
//! and admits only Mode 1 and audio tracks, and CHD subchannel data is passed
//! through without a confirmed layout (U-0571).

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha2::{Digest, Sha256};
use top_content::{
    DiscFamily, DiscIdentification, PcfxBoard, ResidentDisc,
    firmware::pcfx::{self as firmware, PcfxFirmwareRole, PcfxLoadError},
};
use top_host_api::{
    EnhancementClass, MediaControl as _, OptionCategory, OptionDef, OptionValue, PortSet as _,
};
use top_i18n::t;
use top_runtime::{Clock, PcfxLaunch, Runtime, RuntimeOptions, config::Config, mdcd::CdToc};
use top_session::{
    PCFX_FXBMP_KEY, PCFX_MOUSE, PCFX_PAD, PcfxBios, PcfxBiosError, PcfxBiosRevision, PcfxBoot,
    PcfxProfile, PcfxSaveStore, pcfx_backup_filename,
};
use top_ui::{
    game_list::System,
    settings::{BiosRow, DataFolder},
};

use super::{BoardStatus, GameRuntime, Launch, Problem, Refusal, Source, Staged, ngcd};
use crate::{
    bios,
    folders::{Folders, GameFiles},
    load_trace::Trace,
};

pub(crate) const NAME: &str = "PC-FX";
pub(crate) const PLAYER: &str = "PC-FX (no disc)";
/// The console BIOS in `config.bios`.
pub(crate) const BIOS: &str = "pcfx.bios";
pub(crate) const PORTS: [&str; 2] = ["pcfx.port1", "pcfx.port2"];
const PAGE: &str = "general";
const BIOS_LABEL: &str = "PC-FX BIOS";
const DEVICES: [(&str, &str, u32); 3] = [
    ("none", "Disconnected", 0),
    ("pad", "PC-FX pad", PCFX_PAD),
    ("mouse", "PC-FX mouse", PCFX_MOUSE),
];

pub(crate) fn game_key(key: &str) -> bool {
    key.starts_with("pcfx-disc-") || key == "pcfx-empty"
}

pub(crate) fn disc_key(disc: &ResidentDisc) -> String {
    format!(
        "pcfx-disc-{:x}",
        sha2::digest::Output::<Sha256>::from(disc.fingerprint())
    )
}

pub(crate) fn category() -> OptionCategory {
    OptionCategory {
        key: PAGE.into(),
        label: "General".into(),
        description: "FX-BMP memory card and controller ports.".into(),
    }
}

pub(crate) fn options() -> Vec<OptionDef> {
    let row =
        |key: &str, label: &str, description: &str, values: &[(&str, &str)], default: &str| {
            OptionDef {
                key: key.into(),
                label: label.into(),
                description: description.into(),
                category: Some(PAGE.into()),
                values: values
                    .iter()
                    .map(|&(key, label)| OptionValue {
                        key: key.into(),
                        label: label.into(),
                    })
                    .collect(),
                default: default.into(),
                takes_effect_on_load: !PORTS.contains(&key),
                enhancement: Some(EnhancementClass::Configuration),
            }
        };
    let devices = DEVICES.map(|(key, label, _)| (key, label));
    let [first, second] = PORTS;
    vec![
        row(
            PCFX_FXBMP_KEY,
            "FX-BMP memory card",
            "Fit the 128 KiB backup memory card.",
            &[("off", "Not fitted"), ("on", "Fitted")],
            "off",
        ),
        row(
            first,
            "Controller Port 1",
            "Device in the first controller port.",
            &devices,
            "pad",
        ),
        row(
            second,
            "Controller Port 2",
            "Device in the second controller port.",
            &devices,
            "none",
        ),
    ]
}

fn option<'a>(config: &'a Config, game: &str, key: &str) -> Option<&'a str> {
    ngcd::option(config, game, key)
}

/// The device id each port holds for `game`.
pub(crate) fn ports(config: &Config, game: &str) -> [u32; 2] {
    let [first, second] = PORTS;
    [(PCFX_PAD, first), (0, second)].map(|(default, key)| {
        option(config, game, key)
            .and_then(|value| DEVICES.iter().find(|&&(id, _, _)| id == value))
            .map_or(default, |&(_, _, device)| device)
    })
}

fn fxbmp(config: &Config, game: &str) -> bool {
    option(config, game, PCFX_FXBMP_KEY) == Some("on")
}

/// Why a file cannot be the console BIOS.
#[derive(Debug)]
enum BiosFault {
    Missing,
    Size(usize),
    Unknown,
    /// A console revision the core does not admit yet.
    Unqualified,
    /// A catalogued PC-FX image for another purpose.
    Role(PcfxFirmwareRole),
    Unreadable(String),
}

impl BiosFault {
    fn message(&self) -> String {
        match self {
            Self::Missing => t!("pcfx-bios-missing"),
            Self::Size(bytes) => t!("pcfx-bios-size", bytes = bytes.to_string()),
            Self::Role(PcfxFirmwareRole::FxgaCard) => t!("pcfx-bios-fxga"),
            Self::Role(PcfxFirmwareRole::FxScsi) => t!("pcfx-bios-scsi"),
            Self::Unknown | Self::Role(_) => t!("pcfx-bios-unknown"),
            Self::Unreadable(error) => t!("pcfx-bios-unreadable", error = error.as_str()),
            Self::Unqualified => t!("pcfx-bios-unqualified"),
        }
    }
}

/// The catalogue role of a file, when its length and SHA-1 name one.
fn catalogued(path: &Path) -> Option<PcfxFirmwareRole> {
    let size = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)?
        .len();
    if !firmware::CATALOG
        .iter()
        .any(|entry| entry.size as u64 == size)
    {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let sha1 = format!(
        "{:x}",
        sha1::digest::Output::<sha1::Sha1>::from(<sha1::Sha1 as sha1::Digest>::digest(&bytes))
    );
    firmware::identify(size, &sha1).map(|entry| entry.role)
}

/// The bytes of an admitted console BIOS.
fn admit(path: &Path) -> Result<Arc<[u8]>, BiosFault> {
    match firmware::load(Some(path)) {
        Ok(_) => std::fs::read(path)
            .map(Arc::from)
            .map_err(|error| BiosFault::Unreadable(error.to_string())),
        Err(PcfxLoadError::Unreadable(error)) => Err(BiosFault::Unreadable(error)),
        Err(PcfxLoadError::Refused(error)) => Err(match (catalogued(path), error) {
            (_, PcfxBiosError::Unqualified(_)) => BiosFault::Unqualified,
            (Some(role), _) => BiosFault::Role(role),
            (None, PcfxBiosError::Size(bytes)) => BiosFault::Size(bytes),
            (None, _) => BiosFault::Unknown,
        }),
    }
}

/// A console BIOS in the BIOS folder, found by content. Version 1.00, the
/// admitted one, wins over 1.01, which is still returned alone so that its
/// refusal names it.
fn found(folder: &Path) -> Option<PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let rank = match catalogued(&path)? {
                PcfxFirmwareRole::ConsoleV100 => 0,
                PcfxFirmwareRole::ConsoleV101 => 1,
                PcfxFirmwareRole::FxgaCard | PcfxFirmwareRole::FxScsi => return None,
            };
            Some((rank, path))
        })
        .collect();
    found.sort();
    found.into_iter().next().map(|(_, path)| path)
}

fn chosen(config: &Config, folder: &Path) -> Option<PathBuf> {
    bios::path(config, BIOS)
        .map(Path::to_owned)
        .or_else(|| found(folder))
}

/// # Errors
/// Rejects a file that is not a recognised console BIOS.
pub(crate) fn inspect(path: &Path) -> io::Result<()> {
    admit(path)
        .map(|_| ())
        .map_err(|fault| io::Error::other(fault.message()))
}

pub(crate) fn bios_row(config: &Config, folder: &Path) -> BiosRow {
    let path = chosen(config, folder);
    let checked = path.as_deref().map(admit);
    let status = path
        .as_ref()
        .map_or_else(|| t!("pcfx-bios-needed"), |path| path.display().to_string());
    let detail = match &checked {
        Some(Err(fault)) => fault.message(),
        _ => t!("pcfx-bios-accepted"),
    };
    BiosRow {
        key: BIOS,
        label: BIOS_LABEL,
        status,
        detail,
        overridden: bios::path(config, BIOS).is_some(),
        warning: !matches!(checked, Some(Ok(_))),
        alternative_boot: None,
        candidates: Vec::new(),
    }
}

fn firmware_problem(summary: String, detail: String) -> Problem {
    let mut problem = Problem::new(summary, detail);
    problem.firmware = true;
    problem.firmware_system = Some(System::PcFx);
    problem
}

/// An admitted console and its discs, ready to boot any number of times.
pub(super) struct Media {
    bios: Arc<[u8]>,
    /// Project-authored firmware, which only tests supply.
    fixture: bool,
    fxbmp: bool,
    discs: Vec<CdToc>,
    /// The disc in the tray at power-on.
    initial: usize,
    ports: [u32; 2],
    pub titles: Vec<String>,
}

impl Media {
    pub(super) fn fxbmp(&self) -> bool {
        self.fxbmp
    }

    fn console(&self) -> io::Result<PcfxBios> {
        let bytes: Box<[u8]> = self.bios.to_vec().into_boxed_slice();
        if self.fixture {
            PcfxBios::synthetic(bytes)
        } else {
            PcfxBios::resolve(Some(bytes))
        }
        .map_err(|error| io::Error::other(error.to_string()))
    }

    /// # Errors
    /// Returns startup, backup folder or input configuration errors.
    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        save: &Path,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        let directory = save
            .parent()
            .ok_or_else(|| io::Error::other("The PC-FX backup file has no folder."))?;
        std::fs::create_dir_all(directory)?;
        let launch = PcfxLaunch {
            boot: PcfxBoot {
                bios: self.console()?,
                fxbmp: self.fxbmp,
                discs: self.discs.clone(),
            },
            instance: NonZeroU64::MIN,
        };
        let ports = self.ports;
        let initial = u32::try_from(self.initial).unwrap_or(0);
        Runtime::spawn_pcfx_arranged(clock, directory, options, launch, move |session| {
            let refused = |what: &str, error| io::Error::other(format!("PC-FX {what}: {error:?}"));
            for (port, device) in [0, 1].into_iter().zip(ports) {
                if session.device(port) != Some(device) {
                    session
                        .set_device(port, device)
                        .map_err(|error| refused("controller port", error))?;
                }
            }
            if initial > 0 {
                session
                    .set_ejected(true)
                    .and_then(|()| session.set_image_index(initial))
                    .and_then(|()| session.set_ejected(false))
                    .map_err(|error| refused("disc tray", error))?;
            }
            Ok(())
        })
        .map(GameRuntime::new)
    }

    pub(super) fn diagnostic_media(&self) -> crate::diagnostic_log::Media {
        crate::diagnostic_log::Media {
            system: NAME,
            discs: self
                .discs
                .iter()
                .map(crate::diagnostic_log::Disc::from_toc)
                .collect(),
            is_disc_boot: true,
            ..crate::diagnostic_log::Media::default()
        }
    }
}

/// The discs to boot with and the one to mount, from the opened image.
struct DiscSet {
    discs: Vec<ResidentDisc>,
    titles: Vec<String>,
    initial: usize,
}

impl DiscSet {
    /// # Errors
    /// Reports an unreadable member, a PC-FXGA disc or another system's disc.
    fn prepare(
        config: &Config,
        folders: &Folders,
        choice: ngcd::Choice,
    ) -> Result<Self, Box<Problem>> {
        let refuse = |summary: String| Box::new(Problem::new(summary, "Disc import"));
        let (paths, initial) = top_runtime::mdcd::disc_set_selection(&choice.path)
            .map_err(|error| refuse(error.to_string()))?;
        // A playlist's choice carries its first member's probe.
        let probed_at = if crate::disc_target::is_playlist(&choice.path) {
            0
        } else {
            initial
        };
        let mut opened = Some(choice.probe);
        let mut discs = Vec::with_capacity(paths.len());
        let mut titles = Vec::with_capacity(paths.len());
        for (index, path) in paths.iter().enumerate() {
            let probe = match opened.take_if(|_| index == probed_at) {
                Some(probe) => probe,
                None => ngcd::probe(
                    path,
                    &top_content::ImportOptions::new(),
                    &ngcd::stream_options(folders, config),
                )
                .map_err(|error| refuse(error.to_string()))?,
            };
            if probe
                .evidence
                .pcfx
                .is_some_and(|disc| disc.board == PcfxBoard::Fxga)
            {
                return Err(refuse(t!("pcfx-disc-fxga")));
            }
            // A later disc of a set may carry no boot record of its own.
            let fits = match probe.evidence.identification {
                DiscIdentification::Identified(family) => family == DiscFamily::PcFx,
                DiscIdentification::Ambiguous { candidates } => {
                    candidates.contains(DiscFamily::PcFx)
                }
                DiscIdentification::AudioOnly
                | DiscIdentification::Empty
                | DiscIdentification::Unidentified => true,
            };
            if !fits {
                return Err(refuse(t!("pcfx-disc-foreign")));
            }
            titles.push(
                path.file_stem()
                    .map_or_else(|| NAME.into(), |stem| stem.to_string_lossy().into_owned()),
            );
            discs.push(probe.disc);
        }
        Ok(Self {
            discs,
            titles,
            initial,
        })
    }
}

/// Stage the console with an admitted BIOS and the opened disc set.
///
/// # Errors
/// Reports the missing or refused BIOS, or a disc this console cannot take.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    mounted: Option<ngcd::Choice>,
    trace: &Trace,
) -> Result<Staged, Refusal> {
    let key = mounted.as_ref().map_or_else(
        || "pcfx-empty".into(),
        |choice| disc_key(&choice.probe.disc),
    );
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let default = folders.default_bios();
    let folder = bios::path(config, bios::FOLDER).unwrap_or(&default);
    let bios = chosen(config, folder)
        .ok_or(BiosFault::Missing)
        .and_then(|path| admit(&path))
        .map_err(|fault| {
            refuse(firmware_problem(
                fault.message(),
                folder.display().to_string(),
            ))
        })?;
    let discs = match mounted {
        Some(choice) => {
            Some(DiscSet::prepare(config, folders, choice).map_err(|problem| refuse(*problem))?)
        }
        None => None,
    };
    let fxbmp = fxbmp(config, &key);
    let (discs, titles, initial) = discs.map_or_else(
        || (Vec::new(), Vec::new(), 0),
        |set| (set.discs, set.titles, set.initial),
    );

    // States belong to the firmware, the card and the whole disc set.
    let mut hash = Sha256::new();
    hash.update(&bios);
    hash.update([u8::from(fxbmp)]);
    for disc in &discs {
        hash.update(disc.fingerprint());
    }
    let state_key = format!("pcfx-{:x}", hash.finalize());
    let state_dir = folders.path(DataFolder::States, config);
    let files = GameFiles {
        save: folders
            .path(DataFolder::Saves, config)
            .join(pcfx_backup_filename(PcfxSaveStore::Internal)),
        slots: std::array::from_fn(|i| state_dir.join(format!("{state_key}.slot{}.state", i + 1))),
        notice: None,
    };

    let media = Media {
        bios,
        fixture: false,
        fxbmp,
        discs: discs.iter().map(|disc| disc.toc().clone()).collect(),
        initial,
        ports: ports(config, &key),
        titles,
    };
    let version =
        media
            .console()
            .ok()
            .map(|bios| match PcfxProfile::console(&bios, fxbmp).bios() {
                PcfxBiosRevision::Synthetic => "test BIOS",
                PcfxBiosRevision::V100 => "BIOS 1.00",
                PcfxBiosRevision::V101 => "BIOS 1.01",
            });
    let short = version.map_or_else(|| NAME.to_owned(), str::to_owned);
    let mut detail = format!("{NAME} · {short}");
    if let Some(title) = media.titles.get(media.initial) {
        detail.push('\n');
        detail.push_str(title);
    }
    Ok(Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        source: source.clone(),
        key,
        files,
        board: BoardStatus {
            short,
            full: detail,
            source: super::BoardSource::Explicit,
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        // The cartridge-family enum predates native PC-FX. Desktop dispatch uses Launch::Pcfx.
        family: top_content::Family::NeoGeoCd,
        disc_targets: Vec::new(),
        launch: Launch::Pcfx(Box::new(media)),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(ports: [u32; 2], fxbmp: bool) -> Media {
        Media {
            bios: vec![0; 0x10_0000].into(),
            fixture: true,
            fxbmp,
            discs: Vec::new(),
            initial: 0,
            ports,
            titles: Vec::new(),
        }
    }

    #[test]
    fn a_bios_that_cannot_boot_is_named_before_the_launch() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(found(dir.path()), None);
        let short = dir.path().join("short.rom");
        std::fs::write(&short, [0; 16]).unwrap();
        assert!(matches!(admit(&short), Err(BiosFault::Size(16))));
        let unknown = dir.path().join("unknown.rom");
        std::fs::write(&unknown, vec![0; 0x10_0000]).unwrap();
        assert!(matches!(admit(&unknown), Err(BiosFault::Unknown)));
        assert!(matches!(
            admit(&dir.path().join("absent.rom")),
            Err(BiosFault::Unreadable(_))
        ));
        // Unrecognised files in the folder are not picked up.
        assert_eq!(found(dir.path()), None);

        let mut config = Config::default();
        let row = bios_row(&config, dir.path());
        assert!(row.warning && !row.overridden);
        config
            .bios
            .insert(BIOS.into(), unknown.display().to_string().into());
        let row = bios_row(&config, dir.path());
        assert!(row.warning && row.overridden);
        assert_eq!(row.detail, BiosFault::Unknown.message());
    }

    #[test]
    fn port_devices_resolve_and_game_values_override_global_values() {
        let mut config = Config::default();
        let game = "pcfx-disc-fixture";
        assert_eq!(ports(&config, game), [PCFX_PAD, 0]);
        config.options.insert(PORTS[0].into(), "mouse".into());
        for (value, _, device) in DEVICES {
            config
                .game_options
                .entry(game.into())
                .or_default()
                .insert(PORTS[1].into(), value.into());
            assert_eq!(ports(&config, game), [PCFX_MOUSE, device]);
        }
        assert!(!fxbmp(&config, game));
        config.options.insert(PCFX_FXBMP_KEY.into(), "on".into());
        assert!(fxbmp(&config, game));
    }

    #[test]
    fn only_port_choices_apply_to_a_running_console() {
        for option in options() {
            assert_eq!(
                option.takes_effect_on_load,
                !PORTS.contains(&option.key.as_str()),
                "{}",
                option.key
            );
        }
    }

    #[test]
    fn native_desktop_launch_starts_paused_with_its_ports_and_backups() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir
            .path()
            .join(pcfx_backup_filename(PcfxSaveStore::Internal));
        for fxbmp in [false, true] {
            let core = fixture([PCFX_MOUSE, PCFX_PAD], fxbmp)
                .spawn(
                    top_runtime::MonotonicClock::default(),
                    &save,
                    RuntimeOptions::default(),
                )
                .unwrap();
            let status = core.runtime.status();
            assert!(status.paused);
            assert_eq!(status.port_one_device, Some(PCFX_MOUSE));
            assert_eq!(status.port_two_device, Some(PCFX_PAD));
            assert!(status.cd_tray.is_none());
            core.runtime.shutdown().unwrap();
        }
    }
}
