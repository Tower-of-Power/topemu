// SPDX-License-Identifier: MPL-2.0
//! Desktop admission and construction settings for the native PC-FX session.
//!
//! Each board's BIOS is the one chosen in Settings → BIOS, else one
//! recognised by content in the BIOS folder. The first disc of a set selects
//! the board as `PcfxLaunch::from_discs` does: a catalogued PC-FXGA disc takes
//! the card ROM, any other disc and the empty tray take the console BIOS. A
//! `HuEXE` program (`.ex`, `.huexe`, one file) boots the card without a disc.
//! A missing or refused BIOS and a refused disc or program are reported before
//! anything replaces the running game. The discs are the opened image, or the
//! numbered set or playlist it belongs to, and the tray swaps between them.
//! Internal backup memory and the FX-BMP card are shared by every game and
//! saved apart. Symbol sidecars are read from beside the opened file.
//!
//! The Music tab reads CD-DA tracks independently of the BIOS. CUE synthesises
//! P/Q and has no R–W graphics. CHD can supply R–W, but the layouts remain
//! unconfirmed (U-0571). Both importers accept raw Mode 2 sectors. Neither
//! those sectors nor subcode admission establishes Photo CD or CD+G playback.
//! See `top-content/src/disc/cue.rs:36` and `disc/chd.rs:51-53,1067-1087`.

use std::{
    io::{self, Read as _},
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha2::{Digest, Sha256};
use top_content::{
    DiscFamily, DiscIdentification, PcfxBoard, ResidentDisc,
    firmware::{
        identity::local_first,
        images,
        pcfx::{self as firmware, PcfxFirmwareRole, PcfxLoadError},
    },
    pcfx::{HUEXE_EXTENSIONS, HuExeProgram, disc_board},
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_i18n::t;
use top_runtime::{
    Clock, FrameReceiver, PcfxLaunch, Runtime, RuntimeOptions,
    config::Config,
    content_key,
    launch::pcfx::{PcfxMedia, RecordedStart, from_movie},
    mdcd::CdToc,
    movie::BenchMovie,
};
use top_session::{
    PCFX_FXBMP_KEY, PCFX_MOUSE, PCFX_PAD, PcfxBios, PcfxBiosError, PcfxBiosRevision, PcfxBoot,
    PcfxPortDevice, PcfxProfile, PcfxSaveStore, pcfx_backup_filename,
};
use top_ui::{
    game_list::System,
    settings::{BiosRow, DataFolder},
};

use super::{
    BoardStatus, GameRuntime, Launch, Problem, Refusal, Source, Staged, ngcd,
    pcfx_symbols::PcfxSidecars,
    replay::{Replays, refused},
};
use crate::{
    bios,
    folders::{Folders, GameFiles},
    load_error::LaunchMessage,
    load_trace::Trace,
};

pub(crate) const NAME: &str = "PC-FX";
pub(crate) const PLAYER: &str = "PC-FX (no disc)";
/// The console BIOS in `config.bios`.
pub(crate) const BIOS: &str = "pcfx.bios";
/// The PC-FXGA card ROM in `config.bios`.
pub(crate) const FXGA_BIOS: &str = "pcfx.fxga";
pub(crate) const PORTS: [&str; 2] = ["pcfx.port1", "pcfx.port2"];
const PAGE: &str = "general";
const BIOS_LABEL: &str = "PC-FX BIOS";
const FXGA_LABEL: &str = "PC-FXGA BIOS";
const HUEXE_MAGIC: &[u8; 8] = b"HuEXE001";
const DEVICES: [(&str, &str, u32); 3] = [
    ("none", "Disconnected", 0),
    ("pad", "PC-FX pad", PCFX_PAD),
    ("mouse", "PC-FX mouse", PCFX_MOUSE),
];

pub(crate) fn game_key(key: &str) -> bool {
    content_key::is_pcfx(key)
}

/// Whether `path` is a `HuEXE` program. `.ex` is also the extension of Elixir
/// sources, so the magic decides.
pub(crate) fn is_huexe(path: &Path) -> bool {
    let named = path.extension().is_some_and(|extension| {
        HUEXE_EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    let mut magic = [0; HUEXE_MAGIC.len()];
    named
        && std::fs::File::open(path)
            .and_then(|mut file| file.read_exact(&mut magic))
            .is_ok()
        && magic == *HUEXE_MAGIC
}

/// The settings key of a program with these bytes.
fn program_key(image: &[u8]) -> String {
    content_key::pcfx_program(image)
}

/// # Errors
/// Returns the error reading the program.
pub(crate) fn huexe_key(path: &Path) -> io::Result<String> {
    std::fs::read(path).map(|image| program_key(&image))
}

pub(crate) fn disc_key(disc: &ResidentDisc) -> String {
    content_key::pcfx_disc(disc.fingerprint())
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

/// The `config.bios` key of a board's firmware.
fn bios_key(board: PcfxBoard) -> &'static str {
    match board {
        PcfxBoard::Console => BIOS,
        PcfxBoard::Fxga => FXGA_BIOS,
    }
}

/// Why a file cannot be a board's BIOS.
#[derive(Debug)]
enum BiosFault {
    Missing,
    Size(usize),
    Unknown,
    /// A console revision the core does not admit yet.
    Unqualified,
    WrongBoard,
    FxScsi,
    Unreadable(String),
}

impl BiosFault {
    fn message(&self, board: PcfxBoard) -> LaunchMessage {
        let card = board == PcfxBoard::Fxga;
        match self {
            Self::Missing if card => LaunchMessage::new("pcfx-fxga-missing"),
            Self::Missing => LaunchMessage::new("pcfx-bios-missing"),
            Self::Size(bytes) => {
                let id = if card {
                    "pcfx-fxga-size"
                } else {
                    "pcfx-bios-size"
                };
                LaunchMessage::new(id).with("bytes", bytes.to_string())
            }
            Self::FxScsi if card => LaunchMessage::new("pcfx-fxga-scsi"),
            Self::FxScsi => LaunchMessage::new("pcfx-bios-scsi"),
            Self::WrongBoard if card => LaunchMessage::new("pcfx-fxga-console"),
            Self::WrongBoard => LaunchMessage::new("pcfx-bios-fxga"),
            Self::Unknown if card => LaunchMessage::new("pcfx-fxga-unknown"),
            Self::Unknown => LaunchMessage::new("pcfx-bios-unknown"),
            Self::Unreadable(error) => {
                LaunchMessage::new("pcfx-bios-unreadable").with("error", error.clone())
            }
            Self::Unqualified => LaunchMessage::new("pcfx-bios-unqualified"),
        }
    }

    fn problem(&self, board: PcfxBoard, location: &Path) -> Problem {
        let detail = format!("{} · {}", bios_key(board), location.display());
        Problem {
            firmware: true,
            firmware_system: Some(System::Pcfx),
            ..self.message(board).problem(detail)
        }
    }

    fn refused(error: PcfxBiosError) -> Self {
        match error {
            PcfxBiosError::Missing => Self::Missing,
            PcfxBiosError::Size(bytes) => Self::Size(bytes),
            PcfxBiosError::Unqualified(_) => Self::Unqualified,
            PcfxBiosError::FxgaBoard | PcfxBiosError::ProfileMismatch => Self::WrongBoard,
            _ => Self::Unknown,
        }
    }
}

/// The adapter ROM has a different length. Only identify a rejected file if
/// that length can name it more precisely.
fn is_scsi(path: &Path, size: usize) -> bool {
    firmware::CATALOG.iter().any(|entry| {
        entry.role == PcfxFirmwareRole::FxScsi
            && entry.size == size
            && images::identify_sized(path, size as u64)
                .is_ok_and(|identity| identity.sha1_hex() == entry.sha1)
    })
}

/// Why `path` cannot be used, as its reader says it.
fn fault(path: &Path, error: PcfxLoadError) -> BiosFault {
    match error {
        PcfxLoadError::Unreadable(error) => BiosFault::Unreadable(error),
        PcfxLoadError::Refused(PcfxBiosError::Size(size)) if is_scsi(path, size) => {
            BiosFault::FxScsi
        }
        PcfxLoadError::Refused(error) => BiosFault::refused(error),
    }
}

/// What [`admit`] says of a file, without reading a file that is known.
fn check(path: &Path, board: PcfxBoard) -> Result<(), BiosFault> {
    firmware::inspect_for_board(board, path).map_err(|error| fault(path, error))
}

/// Keep exactly the bytes the core checked, even if the file changes between
/// preparation and the first start.
fn admit(path: &Path, board: PcfxBoard) -> Result<Arc<[u8]>, BiosFault> {
    let bytes = firmware::read_bios(path).map_err(|error| fault(path, error))?;
    firmware::resolve_for_board(board, bytes.clone()).map_err(BiosFault::refused)?;
    Ok(Arc::from(bytes))
}

/// A board's BIOS in the BIOS folder, found by content. Console version 1.00,
/// the admitted one, wins over 1.01, which is still returned alone so that its
/// refusal names it.
fn found(folder: &Path, board: PcfxBoard) -> Option<PathBuf> {
    firmware::scan(folder)
        .into_iter()
        .filter_map(|(entry, path)| {
            let rank = match (board, entry.role) {
                (PcfxBoard::Console, PcfxFirmwareRole::ConsoleV100)
                | (PcfxBoard::Fxga, PcfxFirmwareRole::FxgaCard) => 0,
                (PcfxBoard::Console, PcfxFirmwareRole::ConsoleV101) => 1,
                _ => return None,
            };
            Some((rank, path))
        })
        // The first of equals wins, so a loose file wins over an archive member.
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, path)| path)
}

fn chosen(config: &Config, folder: &Path, board: PcfxBoard) -> Option<PathBuf> {
    bios::path(config, bios_key(board))
        .map(Path::to_owned)
        .or_else(|| found(folder, board))
}

/// # Errors
/// Rejects a file that is not the recognised BIOS of `board`.
pub(crate) fn inspect(path: &Path, board: PcfxBoard) -> Result<(), LaunchMessage> {
    check(path, board).map_err(|fault| fault.message(board))
}

fn row(config: &Config, folder: &Path, board: PcfxBoard) -> BiosRow {
    let key = bios_key(board);
    let card = board == PcfxBoard::Fxga;
    let path = chosen(config, folder, board);
    let checked = path.as_deref().map(|path| check(path, board));
    let mut status = path.as_ref().map_or_else(
        || {
            if card {
                t!("pcfx-fxga-optional")
            } else {
                t!("pcfx-bios-needed")
            }
        },
        |path| path.display().to_string(),
    );
    let detail = match &checked {
        Some(Err(fault)) => fault.message(board).text(&top_i18n::active()),
        _ if card => t!("pcfx-fxga-accepted"),
        _ => t!("pcfx-bios-accepted"),
    };
    // The BIOS page reads the detail aloud but only draws the status.
    if matches!(checked, Some(Err(_))) {
        status.push('\n');
        status.push_str(&detail);
    }
    BiosRow {
        key,
        label: if card { FXGA_LABEL } else { BIOS_LABEL },
        status,
        detail,
        overridden: bios::path(config, key).is_some(),
        // Only PC-FXGA discs and programs need the card ROM.
        warning: match checked {
            Some(checked) => checked.is_err(),
            None => !card,
        },
        alternative_boot: None,
        candidates: Vec::new(),
    }
}

/// The console row and the card row.
pub(crate) fn bios_rows(config: &Config, folder: &Path) -> [BiosRow; 2] {
    [PcfxBoard::Console, PcfxBoard::Fxga].map(|board| row(config, folder, board))
}

/// The admitted BIOS of `board`, or the refusal naming what is wrong with it.
fn admitted(
    config: &Config,
    folders: &Folders,
    board: PcfxBoard,
) -> Result<Arc<[u8]>, Box<Problem>> {
    let default = folders.default_bios();
    let folder = bios::path(config, bios::FOLDER).unwrap_or(&default);
    let path = local_first(|| chosen(config, folder, board), Option::is_some);
    path.as_deref()
        .ok_or(BiosFault::Missing)
        .and_then(|path| admit(path, board))
        .map_err(|fault| Box::new(fault.problem(board, path.as_deref().unwrap_or(folder))))
}

/// An admitted board and its discs or program, ready to boot any number of
/// times.
pub(super) struct Media {
    board: PcfxBoard,
    bios: Arc<[u8]>,
    /// Project-authored firmware, which only tests supply.
    fixture: bool,
    fxbmp: bool,
    discs: Vec<CdToc>,
    /// A card program booted directly, without discs.
    program: Option<HuExeProgram>,
    /// The disc in the tray at power-on.
    initial: usize,
    ports: [u32; 2],
    pub titles: Vec<String>,
    pub symbols: PcfxSidecars,
}

impl Media {
    pub(super) fn fxbmp(&self) -> bool {
        self.fxbmp
    }

    fn firmware(&self) -> io::Result<PcfxBios> {
        let bytes: Box<[u8]> = self.bios.to_vec().into_boxed_slice();
        if self.fixture {
            PcfxBios::synthetic(bytes)
        } else {
            firmware::resolve_for_board(self.board, bytes)
        }
        .map_err(|error| io::Error::other(error.to_string()))
    }

    /// Take the board and the card that `movie` ran, whatever the settings say.
    /// The ports, the disc in the tray and the saves stay in the movie.
    ///
    /// # Errors
    /// The host has no usable BIOS for the board of the movie. One board has
    /// one BIOS that can start, and the launch checks its digest.
    pub(super) fn fit_movie(
        &mut self,
        movie: &BenchMovie,
        config: &Config,
        folders: &Folders,
    ) -> io::Result<()> {
        // The launch refuses a movie of another machine.
        let Some(recorded) = RecordedStart::of_movie(movie) else {
            return Ok(());
        };
        if !self.fixture && recorded.board != self.board {
            self.bios = admitted(config, folders, recorded.board)
                .map_err(|problem| io::Error::other(problem.summary))?;
            self.board = recorded.board;
        }
        self.fxbmp = recorded.fxbmp;
        Ok(())
    }

    /// # Errors
    /// Returns startup or backup folder errors.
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
        let bios = self.firmware()?;
        let boot = match &self.program {
            Some(program) => PcfxBoot::huexe(bios, self.fxbmp, program.clone()),
            None => PcfxBoot::disc(bios, self.fxbmp, self.discs.clone()),
        };
        let ports = self.ports.map(|device| match device {
            PCFX_PAD => PcfxPortDevice::Pad,
            PCFX_MOUSE => PcfxPortDevice::Mouse,
            _ => PcfxPortDevice::None,
        });
        let first = u8::try_from(self.initial).map_err(io::Error::other)?;
        let launch = PcfxLaunch {
            boot: boot.starting_with(ports, first),
            instance: NonZeroU64::MIN,
        };
        let symbols = self.symbols.symbols.clone();
        Runtime::spawn_pcfx_arranged(clock, directory, options, launch, move |session| {
            session.set_symbols(symbols);
            Ok(())
        })
        .map(GameRuntime::new)
    }

    pub(super) fn diagnostic_media(&self) -> crate::diagnostic_log::Media {
        crate::diagnostic_log::Media {
            system: NAME,
            firmware: vec![crate::diagnostic_log::Firmware::sha256(
                bios_key(self.board),
                &Sha256::digest(&self.bios).into(),
            )],
            discs: self
                .discs
                .iter()
                .map(crate::diagnostic_log::Disc::from_toc)
                .collect(),
            is_disc_boot: self.program.is_none(),
            ..crate::diagnostic_log::Media::default()
        }
    }
}

impl<C: Clock + Send + 'static> Replays<C> for Media {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        _bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let media = PcfxMedia {
            bios: self.firmware()?,
            discs: self.discs.clone(),
            program: self.program.clone(),
        };
        let symbols = self.symbols.symbols.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            let mut runtime = from_movie(&movie, media).map_err(refused)?;
            runtime.session().set_symbols(symbols);
            Ok(runtime)
        })
    }
}

/// The discs to boot with and the one to mount, from the opened image.
pub(super) struct DiscSet {
    pub(super) discs: Vec<ResidentDisc>,
    pub(super) titles: Vec<String>,
    pub(super) initial: usize,
}

impl DiscSet {
    /// # Errors
    /// Reports an unreadable member, or another system's disc with the text
    /// of `foreign`.
    pub(super) fn prepare(
        choice: ngcd::Choice,
        system: DiscFamily,
        foreign: &'static str,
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
                None => ngcd::probe(path, &top_content::ImportOptions::new(), &choice.streaming)
                    .map_err(|error| refuse(error.to_string()))?,
            };
            // A later disc of a set may carry no boot record of its own.
            let fits = match probe.evidence.identification {
                DiscIdentification::Identified(family) => family == system,
                DiscIdentification::Ambiguous { candidates } => candidates.contains(system),
                DiscIdentification::AudioOnly
                | DiscIdentification::Empty
                | DiscIdentification::Unidentified => true,
            };
            if !fits {
                return Err(Box::new(LaunchMessage::new(foreign).problem("Disc import")));
            }
            titles.push(path.file_stem().map_or_else(
                || system.label().into(),
                |stem| stem.to_string_lossy().into_owned(),
            ));
            discs.push(probe.disc);
        }
        Ok(Self {
            discs,
            titles,
            initial,
        })
    }
}

/// Stage the board the opened disc set selects, with its admitted BIOS.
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
        || content_key::PCFX_EMPTY.into(),
        |choice| disc_key(&choice.probe.disc),
    );
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let symbols = mounted.as_ref().map_or_else(PcfxSidecars::default, |_| {
        PcfxSidecars::discover(&source.path)
    });
    let set = match mounted {
        Some(choice) => Some(
            DiscSet::prepare(choice, DiscFamily::PcFx, "pcfx-disc-foreign")
                .map_err(|problem| refuse(*problem))?,
        ),
        None => None,
    };
    let (discs, titles, initial) = set.map_or_else(
        || (Vec::new(), Vec::new(), 0),
        |set| (set.discs, set.titles, set.initial),
    );
    let board = disc_board(discs.first())
        .map_err(|error| refuse(Problem::new(error.to_string(), "Disc import")))?;
    let bios = admitted(config, folders, board).map_err(|problem| refuse(*problem))?;
    let media = Media {
        board,
        bios,
        fixture: false,
        fxbmp: fxbmp(config, &key),
        discs: discs.iter().map(|disc| disc.toc().clone()).collect(),
        program: None,
        initial,
        ports: ports(config, &key),
        titles,
        symbols,
    };
    let content = discs.iter().map(ResidentDisc::fingerprint).collect();
    Ok(staged(config, folders, source, key, media, content, trace))
}

/// Stage the PC-FXGA card with the program at `source` uploaded.
///
/// # Errors
/// Reports an unreadable or invalid program, or the missing or refused card
/// ROM.
pub(crate) fn stage_huexe(
    config: &Config,
    folders: &Folders,
    source: &Source,
    trace: &Trace,
) -> Result<Staged, Refusal> {
    let refuse = |key: Option<String>, problem| Refusal::new(source, key, problem);
    let invalid = |error: String| {
        LaunchMessage::new("pcfx-exe-invalid")
            .with("error", error)
            .problem("PC-FXGA")
    };
    let image =
        std::fs::read(&source.path).map_err(|error| refuse(None, invalid(error.to_string())))?;
    let key = program_key(&image);
    let program = HuExeProgram::parse([&image])
        .map_err(|error| refuse(Some(key.clone()), invalid(error.to_string())))?;
    let bios = admitted(config, folders, PcfxBoard::Fxga)
        .map_err(|problem| refuse(Some(key.clone()), *problem))?;
    let media = Media {
        board: PcfxBoard::Fxga,
        bios,
        fixture: false,
        fxbmp: fxbmp(config, &key),
        discs: Vec::new(),
        program: Some(program),
        initial: 0,
        ports: ports(config, &key),
        titles: vec![source.title()],
        symbols: PcfxSidecars::discover(&source.path),
    };
    let content = vec![Sha256::digest(&image).into()];
    Ok(staged(config, folders, source, key, media, content, trace))
}

const fn board_source(board: PcfxBoard, huexe: bool) -> super::BoardSource {
    if huexe {
        super::BoardSource::Header
    } else {
        match board {
            PcfxBoard::Fxga => super::BoardSource::Catalogue,
            PcfxBoard::Console => super::BoardSource::Detected,
        }
    }
}

/// The files, identity and status of an admitted launch. `content` holds the
/// fingerprints of the discs or the program.
fn staged(
    config: &Config,
    folders: &Folders,
    source: &Source,
    key: String,
    media: Media,
    content: Vec<[u8; 32]>,
    trace: &Trace,
) -> Staged {
    // States belong to the firmware, the card and everything that was loaded.
    let mut hash = Sha256::new();
    hash.update(&media.bios);
    hash.update([u8::from(media.fxbmp)]);
    for fingerprint in content {
        hash.update(fingerprint);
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
    let version =
        media.firmware().ok().map(
            |bios| match PcfxProfile::console(&bios, media.fxbmp).bios() {
                PcfxBiosRevision::Synthetic => "test BIOS",
                PcfxBiosRevision::V100 => "BIOS 1.00",
                PcfxBiosRevision::V101 => "BIOS 1.01",
                PcfxBiosRevision::Fxga => "PC-FXGA BIOS",
            },
        );
    let short = version.map_or_else(|| NAME.to_owned(), str::to_owned);
    let mut detail = format!("{NAME} · {short}");
    if let Some(title) = media.titles.get(media.initial) {
        detail.push('\n');
        detail.push_str(title);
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
            full: detail,
            source: board_source(media.board, media.program.is_some()),
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        movie: None,
        family: top_content::Family::Pcfx,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Pcfx(Box::new(media)),
        save_enabled: false,
        bytes: Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn synthetic(config: &Config, folders: &Folders, image: Vec<u8>) -> Staged {
        let key = content_key::PCFX_EMPTY;
        let mut media = fixture(ports(config, key), fxbmp(config, key));
        media.bios = image.into();
        staged(
            config,
            folders,
            &Source::file(PLAYER),
            key.into(),
            media,
            Vec::new(),
            &Trace::default(),
        )
    }

    /// Stage these discs, the last one in the tray, on a BIOS of this project.
    pub(crate) fn synthetic_discs(
        config: &Config,
        folders: &Folders,
        paths: &[PathBuf],
        image: Vec<u8>,
    ) -> Staged {
        let open = |path: &PathBuf| {
            let import = top_content::ImportOptions::new();
            ngcd::probe(path, &import, &top_content::StreamOptions::default())
                .unwrap()
                .disc
        };
        let discs: Vec<ResidentDisc> = paths.iter().map(open).collect();
        let key = disc_key(discs.last().unwrap());
        let mut media = fixture(ports(config, &key), fxbmp(config, &key));
        media.bios = image.into();
        media.discs = discs.iter().map(|disc| disc.toc().clone()).collect();
        media.initial = discs.len() - 1;
        media.titles = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        staged(
            config,
            folders,
            &Source::file(paths.last().unwrap()),
            key,
            media,
            discs.iter().map(ResidentDisc::fingerprint).collect(),
            &Trace::default(),
        )
    }

    /// Drive the same refusal as the retail digest table without a retail image.
    pub(crate) fn refused_bios(board: PcfxBoard, error: PcfxBiosError) -> Refusal {
        let problem = BiosFault::refused(error).problem(board, Path::new("selected.rom"));
        Refusal::new(
            &Source::file(PLAYER),
            Some(content_key::PCFX_EMPTY.into()),
            problem,
        )
    }

    fn fixture(ports: [u32; 2], fxbmp: bool) -> Media {
        Media {
            board: PcfxBoard::Console,
            program: None,
            symbols: PcfxSidecars::default(),
            bios: vec![0; 0x10_0000].into(),
            fixture: true,
            fxbmp,
            discs: Vec::new(),
            initial: 0,
            ports,
            titles: Vec::new(),
        }
    }

    /// The hex is SHA-256 of the firmware, the card and the fingerprint, from a
    /// separate program.
    #[test]
    fn state_files_keep_their_names() {
        let staged = staged(
            &Config::default(),
            &Folders::legacy(PathBuf::new()),
            &Source::file("disc.cue"),
            "pcfx-disc-x".into(),
            fixture([1, 0], true),
            vec![[0x33; 32]],
            &Trace::default(),
        );
        assert_eq!(staged.key, "pcfx-disc-x");
        assert_eq!(
            staged.files.slots[0].file_name().unwrap(),
            "pcfx-2b9f3fb3efd8391884d7844d87d3c3cdd1cabebf52e063d35aea7ffb412ed521.slot1.state"
        );
    }

    #[test]
    fn board_source_follows_how_the_board_was_selected() {
        assert_eq!(
            board_source(PcfxBoard::Console, false),
            super::super::BoardSource::Detected
        );
        assert_eq!(
            board_source(PcfxBoard::Fxga, false),
            super::super::BoardSource::Catalogue
        );
        assert_eq!(
            board_source(PcfxBoard::Fxga, true),
            super::super::BoardSource::Header
        );
    }

    #[test]
    fn a_bios_that_cannot_boot_is_named_before_the_launch() {
        type Judge = fn(&Path, PcfxBoard) -> Result<(), BiosFault>;

        let dir = tempfile::tempdir().unwrap();
        assert_eq!(found(dir.path(), PcfxBoard::Console), None);
        let short = dir.path().join("short.rom");
        std::fs::write(&short, [0; 16]).unwrap();
        let unknown = dir.path().join("unknown.rom");
        std::fs::write(&unknown, vec![0; 0x10_0000]).unwrap();
        let judges: [Judge; 2] = [check, |path, board| admit(path, board).map(drop)];
        for board in [PcfxBoard::Console, PcfxBoard::Fxga] {
            for judge in judges {
                assert!(matches!(judge(&short, board), Err(BiosFault::Size(16))));
                assert!(matches!(judge(&unknown, board), Err(BiosFault::Unknown)));
                assert!(matches!(
                    judge(&dir.path().join("absent.rom"), board),
                    Err(BiosFault::Unreadable(_))
                ));
            }
            // Unrecognised files in the folder are not picked up.
            assert_eq!(found(dir.path(), board), None);
        }

        let mut config = Config::default();
        let [console, card] = bios_rows(&config, dir.path());
        assert!(console.warning && !console.overridden);
        // Nothing needs the card ROM until a PC-FXGA disc or program is opened.
        assert!(!card.warning && !card.overridden);
        for board in [PcfxBoard::Console, PcfxBoard::Fxga] {
            config
                .bios
                .insert(bios_key(board).into(), unknown.display().to_string().into());
        }
        let rows = bios_rows(&config, dir.path());
        for (row, board) in rows.iter().zip([PcfxBoard::Console, PcfxBoard::Fxga]) {
            assert!(row.warning && row.overridden);
            assert_eq!(
                row.detail,
                BiosFault::Unknown.message(board).text(&top_i18n::active())
            );
        }
    }

    #[test]
    fn a_program_is_recognised_by_its_name_and_magic() {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes, expected) in [
            ("demo.ex", &HUEXE_MAGIC[..], true),
            ("demo.HUEXE", &HUEXE_MAGIC[..], true),
            ("demo.bin", &HUEXE_MAGIC[..], false),
            ("mix.ex", &b"defmodule Demo do"[..], false),
            ("short.ex", &b"Hu"[..], false),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(is_huexe(&path), expected, "{name}");
        }
        assert!(!is_huexe(&dir.path().join("absent.ex")));
        assert!(game_key(&huexe_key(&dir.path().join("demo.ex")).unwrap()));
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

    #[test]
    fn staged_game_carries_pcfx_family_and_keeps_names() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::load(dir.path().join("data"), dir.path().join("old")).unwrap();
        let config = Config::default();
        let source = Source::file(dir.path().join("pcfx"));
        let game = staged(
            &config,
            &folders,
            &source,
            content_key::PCFX_EMPTY.into(),
            fixture([PCFX_PAD, 0], false),
            Vec::new(),
            &Trace::default(),
        );
        assert_eq!(game.family, top_content::Family::Pcfx);
        assert_eq!(game.hardware_family(), top_content::Family::Pcfx);
        assert_eq!(game.key, content_key::PCFX_EMPTY);
        assert_eq!(game.system_label(), NAME);
        assert_eq!(
            game.diagnostic_media(None).system,
            top_content::Family::Pcfx.label()
        );
        assert_eq!(
            game.files.save.file_name().and_then(|name| name.to_str()),
            Some(pcfx_backup_filename(PcfxSaveStore::Internal))
        );
        assert!(
            game.files.slots[0]
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("pcfx-") && name.ends_with(".slot1.state"))
        );
    }
}
