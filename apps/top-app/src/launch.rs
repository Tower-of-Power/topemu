// SPDX-License-Identifier: MPL-2.0
//! Starting a file. Everything that can refuse it, from reading the file to
//! importing its save, is checked here before the running game is touched,
//! so a refusal leaves that game running as it was (Q93).
use std::{
    fmt::Write as _,
    fs,
    io::{self, Read},
    num::NonZeroU64,
    path::Path,
};

use top_content::{Family, FamilyError, FamilyProvenance, FamilyResolution, Locator, Source};
use top_host_api::{OptionSet, patch_entry, wire::Entry};
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    content::{
        CARTRIDGE_SYSTEM, CartridgeLaunch, LinkedBootError, PBC_LABEL, cartridge_system,
        family_label, seat_label,
    },
    content_key,
};
use top_session::{
    DebugSession, Format, MdSettings, PbcLaunch, Provenance, SmsBatterySave, SmsBoard,
    SmsBoardChoice, SmsSaveKey, SmsSession, SmsSettings, describe_board, short_board,
};
use top_ui::shell::BoardSource;

use crate::{
    GameRuntime, game_key,
    load_error::{self, Problem},
    native, settings,
};

pub(crate) use settings_key::{cartridge_key, neogeo_key, settings_key};

pub(crate) mod a2600;
pub(crate) mod a5200;
pub(crate) mod a7800;
pub(crate) mod a7800_symbols;
pub(crate) mod a8;
pub(crate) mod channelf;
pub(crate) mod clock;
pub(crate) mod coleco;
pub(crate) mod dc;
pub(crate) mod family;
pub(crate) mod gb;
pub(crate) mod gba;
pub(crate) mod intv;
pub(crate) mod jag;
pub(crate) mod libretro;
pub(crate) mod lynx;
pub(crate) mod mld;
pub(crate) mod mode1;
pub(crate) mod n64;
mod neo_symbols;
pub(crate) mod neogeo;
pub(crate) mod nes;
pub(crate) mod ngcd;
pub(crate) mod ngp;
pub(crate) mod odyssey;
pub(crate) mod overlay;
pub(crate) mod pce;
pub(crate) mod pcecd;
pub(crate) mod pceld;
pub(crate) mod pcfx;
mod pcfx_symbols;
pub(crate) mod pro;
pub(crate) mod psx;
mod settings_key;
pub(crate) mod snes;
mod source;
pub(crate) mod tdo;
mod unfit_save;
pub(crate) mod vb;
pub(crate) mod xband;

/// A file that did not start: why, and the game's key once it is known,
/// so its settings can offer a cartridge board.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub locator: Box<Locator>,
    pub key: Option<String>,
    pub choose_system: bool,
    pub disc_choice: Option<Box<ngcd::Candidate>>,
    pub lynx_geometry: Option<Box<lynx::GeometryChoice>>,
    pub libretro_choice: Option<Box<libretro::LibretroChoice>>,
    /// An Atari 5200 file that fits two cartridge types.
    pub a5200_scheme: Option<Box<a5200::SchemeChoice>>,
    /// An Atari XEGS file that fits several cartridge types.
    pub a8_type: Option<Box<a8::TypeChoice>>,
    pub nes_board: Option<Box<nes::BoardChoicePrompt>>,
    /// The game key of a `HuCard` whose bit order the player has to choose.
    pub pce_order: Option<Box<str>>,
    /// A 7800 image waiting for the player to pick its cartridge layout.
    pub a7800_board: Option<Box<a7800::BoardPrompt>>,
    pub problem: Box<Problem>,
}

impl Refusal {
    fn new(source: &Source, key: Option<String>, problem: Problem) -> Self {
        Self::of(source.into(), key, problem)
    }

    /// A refusal of a title that may have no file.
    pub(crate) fn of(locator: Locator, key: Option<String>, problem: Problem) -> Self {
        Self {
            locator: Box::new(locator),
            key,
            choose_system: false,
            disc_choice: None,
            lynx_geometry: None,
            libretro_choice: None,
            a5200_scheme: None,
            a8_type: None,
            nes_board: None,
            pce_order: None,
            a7800_board: None,
            problem: Box::new(problem),
        }
    }
}

pub(crate) struct BoardStatus {
    pub short: String,
    pub full: String,
    pub source: BoardSource,
    pub sms_profile: Option<top_session::SmsBoard>,
}

pub(crate) const fn board_source(provenance: Provenance) -> BoardSource {
    match provenance {
        Provenance::PlainLinear => BoardSource::Linear,
        Provenance::HeaderDefault(_) => BoardSource::Header,
        Provenance::Unverified(_) => BoardSource::Unverified,
        Provenance::SaveDisabled => BoardSource::SaveDisabled,
        Provenance::Exception => BoardSource::Exception,
        Provenance::Revision => BoardSource::Revision,
        Provenance::Explicit => BoardSource::Explicit,
    }
}

/// Filesystem companion lookup captured by the cartridge loading worker.
pub(crate) struct Discovery {
    pub mdplus: Option<std::path::PathBuf>,
    pub cd: Result<Option<std::path::PathBuf>, String>,
}

/// The settings of an ordered Mega CD disc set.
pub(crate) struct DiscGame {
    /// Holds this game's choice of console. The game's own key follows the
    /// machine, so it cannot name the choice that decides the machine.
    pub key: String,
    /// What the disc in the tray at power-on declares.
    pub region: Option<top_session::CdRegion>,
}

impl DiscGame {
    pub(crate) fn new<'a>(
        discs: impl IntoIterator<Item = &'a top_content::ResidentDisc>,
        region: Option<top_session::CdRegion>,
    ) -> Self {
        let discs = discs
            .into_iter()
            .map(top_content::ResidentDisc::fingerprint);
        Self {
            key: content_key::mega_cd_set(discs),
            region,
        }
    }
}

/// Shared disc-boot preflight, used by desktop and headless. Without `game`
/// the tray is empty and Automatic is the USA console.
pub(crate) fn no_disc_media(
    config: Option<&Config>,
    default_bios: Option<&Path>,
    explicit_bios: Option<&Path>,
    region: Option<top_session::CdRegion>,
    game: Option<&DiscGame>,
    strict: bool,
) -> io::Result<top_runtime::mdcd::NoDiscMedia> {
    let key = game.map_or("", |game| game.key.as_str());
    let mut settings =
        config.map_or_else(MdSettings::default, |config| crate::settings(config, key));
    settings.detect_region(game.and_then(|game| game.region));
    if let Some(region) = region {
        settings.set_cd_region(region);
    }
    settings
        .cd_region()
        .ok_or_else(|| io::Error::other("The selected machine region has no Mega CD BIOS slot."))?;
    let path = match explicit_bios {
        Some(path) => path.to_owned(),
        None => crate::bios::MdFirmware::resolve(config, key, Path::new(""), default_bios)
            .cd_path(&settings)?,
    };
    top_runtime::mdcd::NoDiscMedia::prepare(&settings, &path, strict)
}

#[cfg(test)]
pub(crate) fn stage_no_disc(
    config: &Config,
    folders: &crate::folders::Folders,
    region: Option<top_session::CdRegion>,
    resolved_bios: Option<&Path>,
) -> io::Result<Staged> {
    stage_tray(config, folders, region, resolved_bios, None)
}

fn stage_tray(
    config: &Config,
    folders: &crate::folders::Folders,
    region: Option<top_session::CdRegion>,
    resolved_bios: Option<&Path>,
    game: Option<&DiscGame>,
) -> io::Result<Staged> {
    let media = no_disc_media(
        Some(config),
        Some(&folders.default_bios()),
        resolved_bios,
        region,
        game,
        false,
    )
    .map_err(|error| {
        io::Error::other(if error.to_string().contains("Settings → BIOS") {
            error.to_string()
        } else {
            format!("{error} Choose a Mega CD BIOS in Settings → BIOS.")
        })
    })?;
    let key = content_key::mega_cd_empty(media.region());
    let files = crate::folders::GameFiles {
        save: folders
            .path(top_ui::settings::DataFolder::Saves, config)
            .join(media.region().bram_filename()),
        slots: std::array::from_fn(|i| {
            folders
                .path(top_ui::settings::DataFolder::States, config)
                .join(format!("{key}-nodisc.slot{}.state", i + 1))
        }),
        notice: None,
    };
    top_runtime::mdcd::NoDiscMedia::check_bram(&files.save).map_err(|error| {
        io::Error::other(format!(
            "Mega CD backup RAM at {} could not be loaded: {error}",
            files.save.display()
        ))
    })?;
    Ok(Staged {
        trace: crate::load_trace::Trace::start(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: Source::file(Path::new("Mega CD")).into(),
        key,
        files,
        board: BoardStatus {
            short: "Mega CD".into(),
            full: media.status(),
            source: BoardSource::Explicit,
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        family: Family::MegaDrive,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::MegaCd(Box::new(media)),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

/// Whether the game is one ROM image, which a cartridge patch can change: not
/// a disc, a PC-FX program or a Neo Geo set. Reads the disk.
pub(crate) fn is_single_rom(source: &Source) -> bool {
    if source.merged_set_name().is_some() {
        return false;
    }
    source.member.is_some()
        || !(mld::is_mmi(&source.path)
            || pcfx::is_huexe(&source.path)
            || disc_launch_path(&source.path)
            || neogeo::scan_file(&source.path).is_some())
}

pub(crate) fn disc_launch_path(path: &Path) -> bool {
    if path.extension().is_some_and(|ext| {
        ["cue", "iso", "chd", "m3u"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    }) {
        return true;
    }
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
    {
        return false;
    }
    let Some(cue) = top_runtime::companion_cue(path).ok().flatten() else {
        return false;
    };
    // Data-track CUEs are game discs, even with an MD header at $100.
    if let Ok(text) = fs::read_to_string(cue) {
        for line in text.lines() {
            let mut words = line.split_whitespace();
            if words
                .next()
                .is_some_and(|w| w.eq_ignore_ascii_case("TRACK"))
            {
                let _ = words.next();
                if words
                    .next()
                    .is_some_and(|w| w.to_ascii_uppercase().starts_with("MODE"))
                {
                    return true;
                }
                break;
            }
        }
    }
    let mut prefix = Vec::new();
    let read = fs::File::open(path)
        .and_then(|file| file.take(512).read_to_end(&mut prefix))
        .is_ok();
    read && ([0, 0x10]
        .iter()
        .any(|&offset| prefix.get(offset..offset + 14) == Some(b"SEGADISCSYSTEM"))
        || prefix.get(0x100..0x104) != Some(b"SEGA"))
}

fn stage_disc_boot(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    imported: Vec<(std::path::PathBuf, top_content::ResidentDisc)>,
    initial: usize,
    region: Option<top_session::CdRegion>,
    trace: &crate::load_trace::Trace,
) -> io::Result<Staged> {
    let game = DiscGame::new(imported.iter().map(|(_, disc)| disc), region);
    let mut staged = stage_tray(config, folders, None, None, Some(&game))?;
    staged.machine_key = Some(game.key);
    let Launch::MegaCd(media) = staged.launch else {
        unreachable!()
    };
    let media = media.with_imported_discs(imported, initial);
    staged.trace = trace.clone();
    let session = media.session(None)?;
    let id = session.mounted_media();
    staged.key = content_key::mega_cd_machine(id.machine_fingerprint);
    staged.files.slots = std::array::from_fn(|i| {
        folders
            .path(top_ui::settings::DataFolder::States, config)
            .join(format!("{}.slot{}.state", staged.key, i + 1))
    });
    staged.locator = source.into();
    staged.board.full = media.status();
    staged.launch = Launch::MegaCd(Box::new(media));
    Ok(staged)
}

/// Resolved media descriptor used to identify a staged session for
/// `RetroAchievements` (ADR-0022 §4, ADR-0005 §10.5).
pub(crate) enum AchievementMedia<'a> {
    Cartridge {
        console: top_host_api::achievements::AchievementConsole,
        bytes: &'a [u8],
        path_hint: Option<&'a str>,
        is_patched: bool,
    },
    DiscPath {
        console: top_host_api::achievements::AchievementConsole,
        path: &'a Path,
    },
    Hosted {
        core_name: &'a str,
        core_version: &'a str,
        system_name: &'a str,
        extension: &'a str,
        core_options: &'a [(String, String)],
        rom_path: Option<&'a Path>,
        rom_bytes: Option<&'a [u8]>,
        is_disc: bool,
    },
}

/// The active-entry list's row of a patch applied from a file (ADR-0042 §2.4).
pub(crate) fn file_patch(base: &[u8], patch: &[u8], result: &[u8]) -> Vec<Entry> {
    vec![patch_entry(0, [base, patch, result].map(sha256).to_vec())]
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(bytes).into()
}

/// A file checked and ready to start.
pub(crate) struct Staged {
    pub trace: crate::load_trace::Trace,
    pub discovery: Option<Discovery>,
    pub mdplus_off: Option<String>,
    pub mdplus: Option<(
        std::sync::Arc<top_runtime::megasd::MegaSdMedia>,
        top_session::MegaSdFirmware,
    )>,
    pub patch_title: Option<String>,
    /// Rows of the active-entry list that the session does not know.
    pub content: Vec<Entry>,
    pub locator: Locator,
    pub key: String,
    pub files: crate::folders::GameFiles,
    pub board: BoardStatus,
    pub svp_cartridge_boot: bool,
    pub family: Family,
    pub(crate) disc_targets: Vec<crate::disc_target::Member>,
    /// [`DiscGame::key`] of a Mega CD disc boot.
    pub(crate) machine_key: Option<String>,
    launch: Launch,
    save_enabled: bool,
    bytes: Vec<u8>,
}

enum Launch {
    MegaCd(Box<top_runtime::mdcd::NoDiscMedia>),
    X32Cd(Box<X32CdLaunch>),
    Ngcd(Box<ngcd::Media>),
    Tdo(Box<tdo::Media>),
    Pcfx(Box<pcfx::Media>),
    Psx(Box<psx::Media>),
    Dc(Box<dc::Media>),
    Mld(Box<mld::Media>),
    Md(Box<MdLaunch>),
    Sms(SmsLaunch),
    A2600(Box<a2600::A2600Launch>),
    A7800(Box<a7800::A7800Start>),
    A5200(Box<a5200::A5200Start>),
    A8(Box<a8::A8Start>),
    Coleco(Box<coleco::ColecoStart>),
    Gb(Box<gb::GbStart>),
    Gba(Box<gba::GbaStart>),
    Lynx(Box<lynx::LynxStart>),
    Odyssey(Box<odyssey::OdysseyStart>),
    Intv(Box<intv::IntvStart>),
    Vb(vb::VbStart),
    Channelf(Box<channelf::ChannelfStart>),
    N64(Box<n64::N64Start>),
    Jag(Box<jag::Start>),
    Ngp(Box<ngp::NgpStart>),
    NeoGeo(Box<neogeo::NeoGeoStart>),
    Snes(Box<snes::SnesStart>),
    Nes(Box<nes::NesStart>),
    Pce(Box<pce::PceStart>),
    Linked(Box<LinkedLaunch>),
    Pbc(Box<PbcStart>),
    Libretro(Box<libretro::LibretroLaunch>),
    /// A family that `top_runtime::family` starts.
    Family(Box<FamilyLaunch>),
}

struct FamilyLaunch {
    start: Box<dyn top_runtime::start::FamilyStart>,
    content_id: top_content::ContentId,
    unfit: Option<unfit_save::UnfitSave>,
}

struct X32CdLaunch {
    media: top_runtime::x32cd::X32CdMedia,
    bram: std::path::PathBuf,
    mode1: Option<Mode1Boot>,
}

struct Mode1Boot {
    tmss: Box<[u8]>,
    slot_dir: String,
}

struct LinkedLaunch {
    seats: [top_session::GgPairBoard<'static>; 2],
    saves: std::path::PathBuf,
}

pub(crate) struct GgInsert {
    pub source: Source,
    pub patch: Option<(String, std::sync::Arc<Vec<u8>>)>,
}

impl GgInsert {
    pub fn title(&self) -> String {
        self.patch
            .as_ref()
            .map_or_else(|| self.source.title(), |(title, _)| title.clone())
    }
}

impl LinkedLaunch {
    fn clone(&self) -> Self {
        Self {
            seats: self.seats.each_ref().map(|seat| top_session::GgPairBoard {
                payload: seat.payload.clone(),
                wiring: seat.wiring,
                save: None,
                bios: seat.bios.clone(),
                enhanced_psg: seat.enhanced_psg,
            }),
            saves: self.saves.clone(),
        }
    }

    fn boot(self) -> io::Result<top_runtime::LinkedGgSession> {
        top_runtime::content::boot_gg_pair(self.seats, &self.saves)
    }
}

pub(crate) struct MdLaunch {
    bram_dir: std::path::PathBuf,
    mars: MarsBoard,
    pub firmware: crate::bios::MdFirmware,
    pub settings: top_session::MdSettings,
    pub symbols: Sidecars,
    xband: Option<xband::Game>,
    pro: Option<top_session::ProMount>,
    /// The movie to play on the machine of its manifest, without a save.
    movie: Option<std::sync::Arc<top_runtime::movie::BenchMovie>>,
}

/// Frozen before preflight. The desktop has only unwired firmware boards.
/// A wired SCI machine must never use the cooperative constructor.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MarsBoard {
    Serial,
    Cooperative,
}

impl MarsBoard {
    fn configured(config: &Config, key: &str, system: top_ui::game_list::System) -> Self {
        if config.launch_profile(system, key) == top_host_api::ExecutionProfile::Fast {
            Self::Cooperative
        } else {
            Self::Serial
        }
    }

    fn label(self, config: &Config) -> String {
        let locale = launch_locale(config);
        match self {
            Self::Serial => top_i18n::t!(locale => "execution-exact"),
            Self::Cooperative => top_i18n::t!(locale => "execution-fast"),
        }
    }

    fn slot_tag(self, cd: bool) -> &'static str {
        match self {
            Self::Serial => "exact",
            Self::Cooperative if cd => "32xcd-play",
            Self::Cooperative => "32x-play",
        }
    }
}

#[derive(Default)]
pub(crate) struct Sidecars {
    symbols: top_session::Symbols,
    pub diagnostics: Vec<String>,
}

impl Sidecars {
    const MAX_ELF_BYTES: usize = 64 * 1024 * 1024;

    pub fn discover(rom: &Path) -> Self {
        let mut imports = Self::default();
        let mut z80 = Vec::new();
        for ext in ["sym", "map"] {
            let path = rom.with_extension(ext);
            if let Some(result) = Self::read_if_present(&path) {
                match result {
                    Ok(data) if z80_table(&data) => z80.push((path, data)),
                    Ok(data) => {
                        imports.import(&path, &data);
                    }
                    Err(error) => imports.failed(&error),
                }
            }
        }
        // A linked z88dk map has final addresses, while its matching .sym
        // has section-relative offsets for those same labels.
        let mut linked_z88dk = false;
        for (path, data) in z80.into_iter().rev() {
            let z88dk =
                std::str::from_utf8(&data).is_ok_and(top_session::Symbols::is_z88dk_symbol_table);
            if !(z88dk && linked_z88dk) {
                linked_z88dk = imports.import(&path, &data) && z88dk;
            }
        }
        for ext in ["lst", "sld", "sld.txt", "elf"] {
            let path = rom.with_extension(ext);
            if let Some(result) = Self::read_if_present(&path) {
                match result {
                    Ok(data) => {
                        imports.import(&path, &data);
                    }
                    Err(error) => imports.failed(&error),
                }
            }
        }
        imports
    }

    fn read_if_present(path: &Path) -> Option<Result<Vec<u8>, String>> {
        (!matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound))
            .then(|| Self::read(path))
    }

    fn read(path: &Path) -> Result<Vec<u8>, String> {
        let limit = match path.extension().and_then(std::ffi::OsStr::to_str) {
            Some("elf") => Self::MAX_ELF_BYTES,
            Some("lst") => top_session::Symbols::MAX_VASM_LISTING_BYTES,
            _ => top_session::Symbols::MAX_Z80_SIDECAR_BYTES,
        };
        read_sidecar(path, limit).map_err(|error| {
            format!(
                "{}: {error}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )
        })
    }

    pub fn load(&mut self, path: &Path) {
        match Self::read(path) {
            Ok(data) => {
                self.import(path, &data);
            }
            Err(error) => self.failed(&error),
        }
    }

    fn import(&mut self, path: &Path, data: &[u8]) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let ext = path.extension().and_then(std::ffi::OsStr::to_str);
        let sld = ext == Some("sld") || name.ends_with(".sld.txt");
        let result = if ext == Some("elf") {
            self.symbols.add_elf(&name, data)
        } else {
            std::str::from_utf8(data)
                .map_err(|_| format!("{name}: invalid UTF-8"))
                .and_then(|text| {
                    if sld {
                        self.symbols.add_sjasmplus_sld(&name, text)
                    } else if ext == Some("lst") {
                        self.symbols.add_listing(&name, text)
                    } else if top_session::Symbols::is_z80_symbol_table(text) {
                        self.symbols.add_z80_symbols(&name, text)
                    } else {
                        self.symbols.add_map(&name, text)?;
                        Ok(Vec::new())
                    }
                })
        };
        match result {
            Ok(warnings) => {
                if sld || matches!(ext, Some("lst" | "elf")) {
                    source::load(&mut self.symbols, path);
                }
                self.diagnostics.extend(warnings);
                true
            }
            Err(reason) => {
                self.failed(&reason);
                false
            }
        }
    }

    fn failed(&mut self, reason: &str) {
        self.diagnostics
            .push(format!("symbols not loaded: {reason}"));
    }

    pub fn symbols(&self) -> &top_session::Symbols {
        &self.symbols
    }

    pub fn install(self, session: &mut top_session::DebugSession) {
        *session.symbols() = self.symbols;
    }
}

fn z80_table(data: &[u8]) -> bool {
    std::str::from_utf8(data).is_ok_and(top_session::Symbols::is_z80_symbol_table)
}

fn read_sidecar(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    let oversized = || io::Error::other("file exceeds the debugger's size limit");
    if metadata.len() > limit as u64 {
        return Err(oversized());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(oversized());
    }
    Ok(bytes)
}

struct SmsLaunch {
    settings: SmsSettings,
    bios: Option<top_session::SmsBios>,
    save: Option<(SmsSaveKey, usize)>,
    /// The movie to play. `bios` is then the one that it runs.
    movie: Option<std::sync::Arc<top_runtime::movie::BenchMovie>>,
}

pub(crate) fn system_choice<'a>(config: &'a Config, key: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)?
        .get(CARTRIDGE_SYSTEM)
        .map(String::as_str)
}

pub(crate) fn resolve(
    source: &Source,
    bytes: &[u8],
    config: &Config,
    key: &str,
) -> Result<CartridgeLaunch, FamilyError> {
    cartridge_system(
        source.game_path(),
        bytes,
        bytes.len() as u64,
        system_choice(config, key),
        top_content::intv::declared(source, bytes.len() as u64),
    )
}

pub(crate) fn pbc_option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|options| options.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

#[derive(Clone)]
pub(crate) struct PbcStart {
    launch: PbcLaunch,
    settings: MdSettings,
    board: SmsBoardChoice,
}

impl PbcStart {
    pub(crate) fn new(config: &Config, key: &str) -> io::Result<Self> {
        if crate::pairing::saved(config, key).is_some_and(|choice| choice != "off") {
            return Err(io::Error::other(
                "Detach the CD before using the Power Base Converter.",
            ));
        }
        let option = |name| pbc_option(config, key, name);
        Ok(Self {
            launch: PbcLaunch::resolve(
                option(PbcLaunch::HOST),
                option(PbcLaunch::SLOT),
                option(PbcLaunch::PAD),
            )
            .map_err(io::Error::other)?,
            settings: settings(config, key),
            board: sms_board_choice(config, key),
        })
    }

    pub(crate) fn load(&self, bytes: Vec<u8>, save: Option<&[u8]>) -> io::Result<DebugSession> {
        let mut session = self
            .launch
            .load(
                &self.settings,
                bytes.into_boxed_slice(),
                self.board,
                NonZeroU64::MIN,
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
        if let Some(save) = save {
            session
                .import_save(save)
                .map_err(|_| io::Error::other("The battery save does not fit this cartridge."))?;
        }
        Ok(session)
    }

    pub(crate) fn status(&self) -> String {
        let region = if self.settings.region() == top_session::CdRegion::Europe {
            "PAL"
        } else {
            "NTSC"
        };
        let slot = self.launch.slot_label();
        format!(
            "{PBC_LABEL} ({}, {region}, {slot}). {}.",
            self.launch.host_label(),
            PbcLaunch::PICTURE_TIMING
        )
    }

    pub(crate) fn card(&self) -> bool {
        self.launch.is_card()
    }
}

/// The save file and the state slots of a game, under the names that every
/// family has unless an older rule names them: `<key>-<game>.sav` and
/// `<key>-<game>.slotN.state`. A family that never saves writes no save file.
pub(crate) fn own_save_files(
    folders: &crate::folders::Folders,
    config: &Config,
    family: Family,
    game: &str,
) -> crate::folders::GameFiles {
    state_files(folders, config, &format!("{}-{game}", family.key()))
}

/// The save file and the state slots under a stem.
fn state_files(
    folders: &crate::folders::Folders,
    config: &Config,
    stem: &str,
) -> crate::folders::GameFiles {
    let saves = folders.path(top_ui::settings::DataFolder::Saves, config);
    let states = folders.path(top_ui::settings::DataFolder::States, config);
    crate::folders::GameFiles {
        save: saves.join(format!("{stem}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("{stem}.slot{}.state", i + 1))),
        notice: None,
    }
}

pub(crate) fn read(source: &Source) -> io::Result<(Vec<u8>, Source)> {
    source.read_library_payload()
}

fn enhanced_psg(config: &Config, key: &str) -> bool {
    use top_host_api::{ENHANCED_PSG_KEY, EnhancedPsgOverride};

    let global =
        EnhancedPsgOverride::from_key(config.options.get(ENHANCED_PSG_KEY).map(String::as_str));
    let game = config
        .game_options
        .get(key)
        .and_then(|options| options.get(ENHANCED_PSG_KEY))
        .is_some_and(|value| value == "on");
    global.resolve(game)
}

pub(crate) fn sms_settings(
    family: Family,
    config: &Config,
    key: &str,
    payload: &[u8],
) -> Result<SmsSettings, top_session::UnsupportedCartridgeFamily> {
    let board = match family {
        Family::MasterSystem => SmsBoard::for_sms_cartridge_with_tv(
            payload,
            system_choice(config, key),
            pbc_option(config, key, top_session::SMS_TV_KEY) == Some("pal"),
        ),
        Family::GameGear => SmsBoard::GameGear3155378Ntsc,
        Family::Sg1000 | Family::Sc3000 => {
            SmsBoard::for_sg_cartridge(family == Family::Sc3000, system_choice(config, key))
        }
        _ => {
            return Err(top_session::UnsupportedCartridgeFamily(family.label()));
        }
    };
    let option = |name| {
        config
            .game_options
            .get(key)
            .and_then(|options| options.get(name))
            .or_else(|| config.options.get(name))
            .map(String::as_str)
    };
    let mut settings = SmsSettings::new(board)
        .with_enhanced_psg(!board.is_discrete_ti() && enhanced_psg(config, key))
        .with_overscan(option(top_session::SMS_APERTURE_KEY) == Some("overscan"))
        .with_swap_eyes(option(top_session::SMS_SWAP_EYES_KEY) == Some("on"))
        .with_glasses(option(top_session::SMS_GLASSES_KEY) == Some("on"))
        .with_3d(option(top_session::SMS_3D_KEY).unwrap_or(top_session::SMS_3D_DEFAULT))
        .with_anaglyph_colour(option(top_session::SMS_ANAGLYPH_COLOUR_KEY).unwrap_or("colour"))
        .with_cartridge_board(sms_board_choice(config, key));
    for (port, name) in (0..).zip(top_session::SMS_PORT_KEYS) {
        if let Some(device) = option(name) {
            settings = settings.with_device(port, device);
        }
    }
    Ok(settings)
}

pub(crate) fn sms_board_choice(config: &Config, key: &str) -> SmsBoardChoice {
    config
        .game_boards
        .get(key)
        .map_or_else(SmsBoardChoice::default, |value| {
            SmsBoardChoice::from_key(value)
        })
}

pub(crate) fn load_sms(
    settings: SmsSettings,
    bytes: Vec<u8>,
    battery: Option<SmsBatterySave<'_>>,
    bios: Option<top_session::SmsBios>,
) -> io::Result<SmsSession> {
    settings
        .load_with_firmware(
            bytes.into_boxed_slice(),
            None,
            battery,
            bios,
            NonZeroU64::MIN,
        )
        .map_err(|_| io::Error::other("Could not start this cartridge."))
}

fn read_save(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn system_status(resolution: FamilyResolution) -> BoardStatus {
    let short = family_label(resolution.family);
    if resolution.conflicting_hints && resolution.provenance == FamilyProvenance::Explicit {
        return BoardStatus {
            short: short.into(),
            full: format!(
                "You chose {short}, but this file looks like it is for another system. Choose Auto if it does not start."
            ),
            source: BoardSource::Explicit,
            sms_profile: None,
        };
    }
    let (source, evidence) = match resolution.provenance {
        FamilyProvenance::Explicit => (BoardSource::Explicit, "You chose this system."),
        FamilyProvenance::Header => (BoardSource::Header, "Identified by the cartridge header."),
        FamilyProvenance::Extension => (BoardSource::Header, "Identified by the file extension."),
        FamilyProvenance::Catalogue => (
            BoardSource::Header,
            "Identified by the cartridge catalogue.",
        ),
        FamilyProvenance::BoardProfile => (
            BoardSource::Exception,
            "Identified by the cartridge board profile.",
        ),
        FamilyProvenance::Vectors => (
            BoardSource::Header,
            "Identified from the start of the program.",
        ),
        FamilyProvenance::Declaration => (BoardSource::Explicit, "Set by the launcher."),
    };
    BoardStatus {
        short: short.into(),
        full: format!("{short}. {evidence}"),
        sms_profile: None,
        source,
    }
}

/// Check `rom` all the way to a built session with its save on disk. To
/// reopen the running game, write that game's save first: this reads the
/// save that the new start will use.
#[cfg(test)]
pub(crate) fn stage(config: &Config, root: &Path, rom: &Path) -> Result<Staged, Refusal> {
    stage_game(
        config,
        &crate::folders::Folders::legacy(root.to_owned()),
        &Source::file(rom),
        None,
    )
}

#[cfg(test)]
pub(crate) fn stage_game(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    fallback: Option<(&str, &crate::folders::GameFiles)>,
) -> Result<Staged, Refusal> {
    stage_game_traced(
        config,
        folders,
        source,
        fallback,
        &crate::load_trace::Trace::default(),
    )
}

/// The Arcade row requests the single-slot MVS cabinet explicitly. Keep the
/// set's settings key, and never retry a refused cabinet as a home console.
pub(crate) fn stage_mvs(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    let key = neogeo_key(source);
    let mut staged = family::stage_set(
        config,
        folders,
        source,
        Some(Family::Arcade),
        key.as_deref(),
    )
    .ok_or_else(|| Refusal::new(source, key, Problem::not_in_library()))??;
    staged.trace = trace.clone();
    Ok(staged)
}

#[allow(clippy::too_many_lines)] // Dispatch native and hosted libretro staging paths.
pub(crate) fn stage_game_traced(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    fallback: Option<(&str, &crate::folders::GameFiles)>,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    let paired = mode1::saved_at_source(config, source).is_some();
    if source.member.is_none() && mld::is_mmi(&source.path) {
        if let Ok(info) = top_content::mmi::MediaInfo::probe(&source.path)
            && info.system == top_content::mmi::LdSystem::LdRom2
        {
            return pceld::stage(config, folders, source, trace, &info);
        }
        return mld::stage(config, folders, source, None, trace);
    }
    if source.member.is_none() && pcfx::is_huexe(&source.path) {
        return pcfx::stage_huexe(config, folders, source, trace);
    }
    if !paired && source.member.is_none() && disc_launch_path(source.game_path()) {
        return stage_disc(config, folders, source, trace, false);
    }
    if !paired && let Some(result) = family::stage_set(config, folders, source, None, None) {
        let mut staged = result?;
        staged.trace = trace.clone();
        return Ok(staged);
    }
    if !paired
        && source.member.is_none()
        && let Some(scan) = neogeo::scan_file(&source.path)
    {
        let key = neogeo::settings_key(&scan);
        if let Some(chosen) = system_choice(config, &key).and_then(Family::from_key)
            && let Some(result) =
                family::stage_set(config, folders, source, Some(chosen), Some(&key))
        {
            let mut staged = result?;
            staged.trace = trace.clone();
            return Ok(staged);
        }
        let resolution = top_content::FamilyResolution {
            family: Family::NeoGeo,
            conflicting_hints: false,
            provenance: top_content::FamilyProvenance::Header,
        };
        let mut staged = neogeo::stage(config, folders, source.clone(), key, resolution)?;
        staged.trace = trace.clone();
        return Ok(staged);
    }
    let read_span = trace.step("file_read_unpack");
    let (bytes, source) = match read(source) {
        Ok(read_result) => read_result,
        Err(error) => {
            if !paired
                && source.member.is_none()
                && !matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::PermissionDenied
                        | io::ErrorKind::IsADirectory
                )
            {
                if let Some(pinned) = libretro::pinned_game_core(config, "", source) {
                    let mut staged =
                        libretro::stage_explicit(config, folders, &pinned, Some(source), None)?;
                    staged.trace = trace.clone();
                    return Ok(staged);
                }
                let ext = libretro::normalized_extension(source.game_path());
                if !ext.is_empty() {
                    if let Some(configured) = libretro::configured_extension_core(config, &ext) {
                        let mut staged = libretro::stage_explicit(
                            config,
                            folders,
                            &configured,
                            Some(source),
                            None,
                        )?;
                        staged.trace = trace.clone();
                        return Ok(staged);
                    }
                    if libretro::has_existing_catalog_dir(folders, config) {
                        let catalog = libretro::scan_catalog(folders, config);
                        if !catalog.cores().is_empty() {
                            match libretro::resolve_core_for_extension(&catalog, config, &ext) {
                                libretro::CoreResolution::Selected(core_path) => {
                                    let mut staged = libretro::stage_explicit(
                                        config,
                                        folders,
                                        &core_path,
                                        Some(source),
                                        None,
                                    )?;
                                    staged.trace = trace.clone();
                                    return Ok(staged);
                                }
                                libretro::CoreResolution::Ambiguous(candidates) => {
                                    return Err(libretro::picker_refusal(
                                        source, ext, candidates, None,
                                    ));
                                }
                                libretro::CoreResolution::NoMatch => {}
                            }
                        }
                    }
                }
            }
            return Err(Refusal {
                locator: Box::new(source.clone().into()),
                key: None,
                choose_system: false,
                disc_choice: None,
                lynx_geometry: None,
                libretro_choice: None,
                a5200_scheme: None,
                a8_type: None,
                nes_board: None,
                pce_order: None,
                a7800_board: None,
                problem: Box::new(mode1::cartridge_read_problem(paired, &error)),
            });
        }
    };
    drop(read_span);
    let span = trace.step("sha256");
    let key = game_key(&bytes);
    drop(span);
    if let Some(pair) = mode1::tray(config, &source, &key, &bytes)? {
        return mode1::stage(
            config,
            folders,
            &source,
            (bytes, key),
            pair,
            fallback,
            trace,
        );
    }
    let mut staged = stage_bytes_with_key(config, folders, source, bytes, key, fallback, trace)?;
    staged.trace = trace.clone();
    Ok(staged)
}

#[allow(clippy::too_many_lines)] // Route one opened disc to its system.
pub(crate) fn stage_disc(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    trace: &crate::load_trace::Trace,
    retry_mega_cd: bool,
) -> Result<Staged, Refusal> {
    use top_content::{DiscFamily, DiscIdentification};
    if crate::disc_target::is_playlist(&source.path) {
        // A playlist is a Sega set unless its first disc is of a system that
        // takes playlists too.
        // An unreadable one keeps the Sega path's diagnosis.
        let set = top_content::read_disc_playlist(&source.path)
            .ok()
            .and_then(|members| members.into_iter().next())
            .and_then(|member| {
                ngcd::inspect(
                    &member,
                    &top_content::ImportOptions::new(),
                    &ngcd::launch_options(folders, config),
                )
                .ok()
            })
            .and_then(|probe| match probe.evidence.identification {
                DiscIdentification::Identified(
                    family @ (DiscFamily::PcFx
                    | DiscFamily::PlayStation
                    | DiscFamily::Dreamcast
                    | DiscFamily::Marty
                    | DiscFamily::Pippin),
                ) => Some((probe, family)),
                _ => None,
            });
        let (choice, family) = match set {
            Some((probe, family)) => (
                Some(ngcd::Candidate {
                    path: source.path.clone(),
                    probe,
                }),
                family,
            ),
            None => (None, DiscFamily::Sega),
        };
        return stage_selected_disc(config, folders, source, choice, family, trace);
    }
    let refuse = |error: String| Refusal {
        locator: Box::new(source.clone().into()),
        key: None,
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        a8_type: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(Problem::new(error, "Disc import")),
    };
    let path = top_runtime::mdcd::disc_image_path(&source.path)
        .map_err(|error| refuse(error.to_string()))?;
    let probe = ngcd::inspect(
        &path,
        &top_content::ImportOptions::new(),
        &ngcd::launch_options(folders, config),
    )
    .map_err(|error| refuse(error.to_string()))?;
    // An explicit Mega CD for a disc of another system (ADR-0064 §6.3, rule 5).
    if retry_mega_cd
        && let DiscIdentification::Identified(
            family @ (DiscFamily::NeoGeoCd
            | DiscFamily::Tdo
            | DiscFamily::PcFx
            | DiscFamily::PlayStation
            | DiscFamily::Dreamcast
            | DiscFamily::Saturn),
        ) = probe.evidence.identification
    {
        let name = family.label();
        return Err(refuse(format!(
            "This is a {name} disc, not a Mega CD disc. Open it again to start it as {name}."
        )));
    }
    let explicit_sega = retry_mega_cd
        && match probe.evidence.identification {
            DiscIdentification::Identified(
                DiscFamily::PceCd
                | DiscFamily::JaguarCd
                | DiscFamily::PcFx
                | DiscFamily::PlayStation
                | DiscFamily::Dreamcast
                | DiscFamily::Saturn,
            ) => false,
            DiscIdentification::Identified(family) if family.is_import_only() => false,
            DiscIdentification::Ambiguous { candidates }
                if candidates.contains(DiscFamily::PceCd)
                    || candidates.contains(DiscFamily::JaguarCd)
                    || candidates.contains(DiscFamily::PcFx)
                    || candidates.contains(DiscFamily::PlayStation)
                    || candidates.contains(DiscFamily::Dreamcast)
                    || candidates.contains(DiscFamily::Saturn)
                    || candidates.iter().any(DiscFamily::is_import_only) =>
            {
                candidates.contains(DiscFamily::Sega)
            }
            _ => true,
        };
    let family = probe
        .evidence
        .identification
        .select(explicit_sega.then_some(DiscFamily::Sega))
        .or_else(|| {
            // Preserve the legacy direct BIN boot for an audio or unidentified CUE.
            (source
                .path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
                && matches!(
                    probe.evidence.identification,
                    DiscIdentification::AudioOnly | DiscIdentification::Unidentified
                ))
            .then_some(DiscFamily::Sega)
        });
    let choice = ngcd::Candidate { path, probe };
    if let Some(family) = family {
        return stage_selected_disc(config, folders, source, Some(choice), family, trace);
    }
    let mut summary = match choice.probe.evidence.identification {
        DiscIdentification::Ambiguous { candidates } => ambiguous_disc_summary(candidates),
        DiscIdentification::AudioOnly => "This audio disc has no console boot signature.".into(),
        _ => "This disc has no recognized console boot signature.".to_owned(),
    };
    // A flattened Jaguar CD CHD reads as a plain audio disc.
    if choice.probe.evidence.session_diagnostic == top_content::SessionDiagnostic::MissingLayout {
        summary.push(' ');
        summary.push_str(&top_i18n::t!("jaguar-disc-flattened-hint"));
    }
    let detail = ngcd::disc_details(&choice.probe.evidence);
    Err(Refusal {
        locator: Box::new(source.clone().into()),
        key: None,
        choose_system: false,
        disc_choice: Some(Box::new(choice)),
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        a8_type: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(Problem::new(summary, detail)),
    })
}

fn ambiguous_disc_summary(candidates: top_content::DiscCandidates) -> String {
    use top_content::DiscFamily;

    match candidates.as_slice() {
        [DiscFamily::Sega, DiscFamily::NeoGeoCd] => {
            "This disc contains both Sega and Neo Geo CD boot signatures.".into()
        }
        [DiscFamily::Sega, DiscFamily::Tdo] => {
            "This disc contains both Sega and 3DO boot signatures.".into()
        }
        [DiscFamily::NeoGeoCd, DiscFamily::Tdo] => {
            "This disc contains both Neo Geo CD and 3DO boot signatures.".into()
        }
        [DiscFamily::Sega, DiscFamily::NeoGeoCd, DiscFamily::Tdo] => {
            "This disc contains Sega, Neo Geo CD, and 3DO boot signatures.".into()
        }
        _ => {
            let names = candidates
                .iter()
                .map(DiscFamily::label)
                .collect::<Vec<_>>()
                .join(", ");
            format!("This disc contains competing boot signatures for {names}.")
        }
    }
}

pub(crate) fn stage_selected_disc(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    imported: Option<ngcd::Candidate>,
    family: top_content::DiscFamily,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    if family.is_import_only() {
        return Err(Refusal::new(
            source,
            None,
            Problem::new(
                format!("{} disc launch is not available.", family.label()),
                "Disc import",
            ),
        ));
    }
    if matches!(
        family,
        top_content::DiscFamily::Sega
            | top_content::DiscFamily::NeoGeoCd
            | top_content::DiscFamily::Tdo
    ) && let Some(choice) = &imported
    {
        choice
            .probe
            .evidence
            .check_track_one_layout()
            .map_err(|error| {
                Refusal::new(source, None, Problem::new(error.to_string(), "Disc import"))
            })?;
    }
    // A probe may already own the first disc, including after the system
    // chooser. Keep that budget for every sibling and overlay.
    let mut streaming = ngcd::launch_options(folders, config);
    if let Some(game) = imported
        .as_ref()
        .and_then(|choice| choice.probe.preload.clone())
    {
        streaming.preload = Some(game);
    }
    let imported = imported
        .map(|choice| choice.open(&streaming))
        .transpose()
        .map_err(|error| {
            Refusal::new(source, None, Problem::new(error.to_string(), "Disc import"))
        })?;
    let mut staged = match family {
        top_content::DiscFamily::NeoGeoCd => ngcd::stage(config, folders, source, imported, trace),
        top_content::DiscFamily::Sega => {
            stage_sega_disc_set(config, folders, source, imported, trace, &streaming)
        }
        top_content::DiscFamily::Tdo => tdo::stage(config, folders, source, imported, trace),
        top_content::DiscFamily::JaguarCd => {
            stage_jaguar_disc(config, folders, source, imported, trace, &streaming)
        }
        top_content::DiscFamily::PceCd => pcecd::stage(config, folders, source, imported, trace),
        top_content::DiscFamily::PcFx => pcfx::stage(config, folders, source, imported, trace),
        top_content::DiscFamily::PlayStation => {
            psx::stage(config, folders, source, imported, trace)
        }
        top_content::DiscFamily::Dreamcast => dc::stage(config, folders, source, imported, trace),
        top_content::DiscFamily::Saturn => {
            let mut disc =
                family::stage_saturn_disc(config, folders, source, imported, &streaming)?;
            disc.trace = trace.clone();
            Ok(disc)
        }
        top_content::DiscFamily::Cdi
        | top_content::DiscFamily::Marty
        | top_content::DiscFamily::Pippin => {
            unreachable!("import-only family refused above")
        }
    }?;
    preload_notice(&mut staged.files, streaming.preload.as_ref());
    Ok(staged)
}

pub(crate) fn preload_notice(
    files: &mut crate::folders::GameFiles,
    preload: Option<&top_content::GamePreload>,
) {
    files.set_preload_notice(preload_message(preload));
}

pub(crate) fn preload_message(preload: Option<&top_content::GamePreload>) -> Option<String> {
    Some(match preload?.fallback()? {
        top_content::PreloadFallback::Limit => top_i18n::t!("settings-preload-limit"),
        top_content::PreloadFallback::Unavailable => top_i18n::t!("settings-preload-unavailable"),
    })
}

/// A Jaguar CD disc needs a session layout; a file without one is refused with
/// what is known about it.
fn stage_jaguar_disc(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    imported: Option<ngcd::Choice>,
    trace: &crate::load_trace::Trace,
    streaming: &top_content::StreamOptions,
) -> Result<Staged, Refusal> {
    use top_content::SessionDiagnostic;
    let refuse =
        |summary: String, detail: String| Refusal::new(source, None, Problem::new(summary, detail));
    let imported = if let Some(choice) = imported {
        choice
    } else {
        let path = top_runtime::mdcd::disc_image_path(&source.path)
            .map_err(|error| refuse(error.to_string(), "Disc import".into()))?;
        let probe = ngcd::probe(&path, &top_content::ImportOptions::new(), streaming)
            .map_err(|error| refuse(error.to_string(), "Disc import".into()))?;
        ngcd::Choice {
            path,
            probe,
            streaming: streaming.clone(),
        }
    };
    let layout = match imported.probe.evidence.session_diagnostic {
        SessionDiagnostic::None => None,
        SessionDiagnostic::MissingLayout => Some(top_i18n::t!("jaguar-disc-flattened")),
        SessionDiagnostic::AmbiguousLayout => Some(top_i18n::t!("jaguar-disc-ambiguous")),
        SessionDiagnostic::ContradictoryLayout => Some(top_i18n::t!("jaguar-disc-contradictory")),
    };
    if let Some(summary) = layout {
        return Err(refuse(
            summary,
            ngcd::disc_details(&imported.probe.evidence),
        ));
    }
    let mut staged = jag::stage_disc(config, folders, source, imported.probe.disc)?;
    staged.trace = trace.clone();
    Ok(staged)
}

/// One ordered set of Sega discs, before any firmware is chosen.
struct SegaDiscSet {
    targets: Vec<crate::disc_target::Member>,
    imported: Vec<(std::path::PathBuf, top_content::ResidentDisc)>,
    initial: usize,
    region: Option<top_session::CdRegion>,
}

impl SegaDiscSet {
    fn x32cd_key(&self) -> String {
        content_key::x32cd_set(self.imported.iter().map(|(_, disc)| disc.fingerprint()))
    }
}

fn import_sega_disc_set(
    streaming: &top_content::StreamOptions,
    source: &Source,
    mut selected: Option<ngcd::Choice>,
) -> io::Result<SegaDiscSet> {
    use top_content::{DiscFamily, DiscIdentification};

    let (paths, initial) = top_runtime::mdcd::disc_set_selection(&source.path)?;
    let options = top_content::ImportOptions::new();
    let mut imported = Vec::with_capacity(paths.len());
    let mut targets = Vec::with_capacity(paths.len());
    let mut regions = Vec::with_capacity(paths.len());
    for path in paths {
        let explicit = selected.as_ref().is_some_and(|choice| choice.path == path);
        let probe = if explicit {
            selected.take().unwrap().probe
        } else {
            ngcd::probe(&path, &options, streaming)
                .map_err(|error| io::Error::other(format!("{}: {error}", path.display())))?
        };
        if !explicit && !probe.evidence.allows_sega_tray() {
            if probe.evidence.identification == DiscIdentification::Identified(DiscFamily::PceCd) {
                return Err(io::Error::other(format!(
                    "{} is a PC Engine CD. Open it separately to play it.",
                    path.display(),
                )));
            }
            return Err(io::Error::other(format!(
                "{} cannot be selected in a Sega CD tray. Open it separately to choose its system.",
                path.display(),
            )));
        }
        let member = crate::disc_target::Member::new(&path, probe.evidence.sega_target_hint);
        targets.push(member);
        regions.push(probe.evidence.sega_region);
        imported.push((path, probe.disc));
    }
    Ok(SegaDiscSet {
        targets,
        imported,
        initial,
        region: regions.get(initial).copied().flatten(),
    })
}

/// Where a game's settings are kept, and the region Automatic gives it.
pub(crate) struct GameConsole {
    pub key: String,
    /// [`DiscGame::key`], when it is not `key`.
    pub machine_key: Option<String>,
    pub region: Option<top_session::CdRegion>,
    /// Whether the game runs with the CD unit, and so with its BIOS.
    pub cd: bool,
}

impl GameConsole {
    /// The key of the choices that decide the console and its BIOS.
    pub fn settings_key(&self) -> &str {
        self.machine_key.as_ref().unwrap_or(&self.key)
    }
}

/// The settings of a Mega CD or 32X CD game that is not running. A disc that
/// cannot start, such as one whose chosen region has no BIOS, still has them:
/// they are where that choice is undone.
pub(crate) fn sega_disc_console(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
) -> io::Result<GameConsole> {
    let trace = crate::load_trace::Trace::default();
    // Settings only needs the console and identity. Neither the probe nor
    // the staged session will be retained for play.
    let mut settings = std::borrow::Cow::Borrowed(config);
    if config.preload_game_in_ram {
        settings.to_mut().preload_game_in_ram = false;
    }
    let refusal = match stage_game_traced(&settings, folders, source, None, &trace) {
        Ok(staged) => {
            return Ok(GameConsole {
                region: staged.automatic_region(),
                key: staged.key,
                machine_key: staged.machine_key,
                cd: true,
            });
        }
        Err(refusal) => refusal,
    };
    let set = import_sega_disc_set(&ngcd::stream_options(folders, config), source, None)
        .map_err(|_| io::Error::other(refusal.problem.summary))?;
    let key = if crate::disc_target::uses_32x_cd(&set.targets, config) {
        set.x32cd_key()
    } else {
        DiscGame::new(set.imported.iter().map(|(_, disc)| disc), set.region).key
    };
    Ok(GameConsole {
        key,
        machine_key: None,
        region: Some(set.region.unwrap_or(top_session::CdRegion::Usa)),
        cd: true,
    })
}

#[allow(clippy::too_many_lines)] // Classify and stage one ordered disc set.
fn stage_sega_disc_set(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    selected: Option<ngcd::Choice>,
    trace: &crate::load_trace::Trace,
    streaming: &top_content::StreamOptions,
) -> Result<Staged, Refusal> {
    let refuse = |error: io::Error| {
        Refusal::new(
            source,
            None,
            Problem::new(error.to_string(), "Sega disc boot preflight"),
        )
    };
    let set = import_sega_disc_set(streaming, source, selected).map_err(refuse)?;
    let x32cd_key = crate::disc_target::uses_32x_cd(&set.targets, config).then(|| set.x32cd_key());
    let SegaDiscSet {
        targets,
        imported,
        initial,
        region,
    } = set;
    let mut staged = if let Some(key) = x32cd_key {
        let mut settings = MdSettings::default();
        settings.add_x32cd_options();
        let mut settings = crate::configure_settings(settings, config, &key);
        settings.detect_region(region);
        let (firmware, dump) = match crate::bios::x32cd_firmware(
            config,
            &key,
            &folders.default_bios(),
            &settings,
        ) {
            Ok(firmware) => firmware,
            Err(error) => {
                let mut problem = Problem::x32cd_firmware(error);
                problem.mega_cd_retry = matches!(
                    problem.kind,
                    crate::load_error::ProblemKind::X32CdFirmware(
                        crate::load_error::X32CdFirmwareProblem::Missing(slot)
                        | crate::load_error::X32CdFirmwareProblem::InvalidDump(slot)
                    ) if matches!(slot, top_runtime::firmware::Slot::Mars68k | top_runtime::firmware::Slot::MarsMaster | top_runtime::firmware::Slot::MarsSlave)
                ) && stage_disc_boot(
                    config, folders, source, imported, initial, region, trace,
                )
                .is_ok();
                return Err(Refusal::new(source, None, problem));
            }
        };
        if settings.value("md_strict_video") == Some("on")
            && settings.x32cd_profile() == top_session::S32xCdProfile::Play
        {
            let mut problem = Problem::execution_strict_video();
            problem.mega_cd_retry =
                stage_disc_boot(config, folders, source, imported, initial, region, trace).is_ok();
            return Err(Refusal::new(source, None, problem));
        }
        let mut media = top_runtime::x32cd::X32CdMedia::new(&settings, firmware, &dump);
        media.cd = media.cd.with_imported_discs(imported, initial);
        if pro_selected(config, &key) {
            let saves = folders.path(top_ui::settings::DataFolder::Saves, config);
            let (mount, battery) =
                pro::disc_mount(config, &key, &source.path, &saves).map_err(|error| {
                    Refusal::new(
                        source,
                        Some(key.clone()),
                        pro::media_problem(&error, &source.path),
                    )
                })?;
            media = media.with_pro(mount, battery);
        } else if let Some(pcb) = targets.first().and_then(|member| member.pcb(config)) {
            media = media.with_pcb(
                pcb,
                &folders.path(top_ui::settings::DataFolder::Saves, config),
            );
        }
        stage_x32cd(config, folders, source, key, media, trace)
            .map_err(|error| Refusal::new(source, None, Problem::x32cd_boot(&error)))?
    } else {
        stage_disc_boot(config, folders, source, imported, initial, region, trace)
            .map_err(refuse)?
    };
    staged.board.source = if crate::disc_target::is_chosen(&targets, config) {
        BoardSource::Explicit
    } else {
        BoardSource::Detected
    };
    staged.disc_targets = targets;
    Ok(staged)
}

pub(crate) fn pro_selected(config: &Config, key: &str) -> bool {
    config
        .game_boards
        .get(key)
        .is_some_and(|board| board == top_runtime::pro::KEY)
}

enum ProCue {
    Auto,
    Off,
    File(std::path::PathBuf),
}

fn pro_cue(config: &Config, key: &str, source: &Path) -> ProCue {
    let dir = source.parent().unwrap_or_else(|| Path::new("."));
    match config
        .game_options
        .get(key)
        .and_then(|options| options.get("mdplus_cue"))
    {
        None => ProCue::Auto,
        Some(value) if value == "off" => ProCue::Off,
        Some(value) => ProCue::File(dir.join(value)),
    }
}

fn prepare_pro(config: &Config, key: &str, source: &Path) -> io::Result<top_session::ProMount> {
    let cue = match pro_cue(config, key, source) {
        ProCue::File(path) => Some(path),
        ProCue::Auto | ProCue::Off => None,
    };
    let sd = pro::sd(config, key);
    top_runtime::pro::prepare(cue.as_deref(), sd.as_deref())
}

pub(crate) fn prepare_cartridge_pro(
    config: &Config,
    key: &str,
    source: &Path,
    bytes: &[u8],
    require_m92: bool,
    explicit_cue: Option<&Path>,
) -> io::Result<Option<top_session::ProMount>> {
    let cue = pro_cue(config, key, source);
    let cue = match (explicit_cue, &cue) {
        (Some(path), _) => Some(Some(path)),
        (None, ProCue::Auto) => None,
        (None, ProCue::Off) => Some(None),
        (None, ProCue::File(path)) => Some(Some(path.as_path())),
    };
    let sd = pro::sd(config, key);
    top_runtime::pro::prepare_cartridge(
        source,
        bytes,
        pro_selected(config, key),
        require_m92,
        cue,
        sd.as_deref(),
    )
}

/// The staging worker runs outside the desktop's localized UI pass.
fn launch_locale(config: &Config) -> top_i18n::LocaleSnapshot {
    top_i18n::LocaleSnapshot::resolve(top_i18n::LanguageSetting::from_config(&config.language))
}

fn stage_x32cd(
    config: &Config,
    folders: &crate::folders::Folders,
    source: &Source,
    key: String,
    media: top_runtime::x32cd::X32CdMedia,
    trace: &crate::load_trace::Trace,
) -> io::Result<Staged> {
    let save = folders
        .path(top_ui::settings::DataFolder::Saves, config)
        .join(media.cd.region().bram_filename());
    top_runtime::mdcd::NoDiscMedia::check_bram(&save)?;
    let states = folders.path(top_ui::settings::DataFolder::States, config);
    // Historical Play and Exact disc slots shared the unscoped directory.
    // Leave those files alone. Paired cartridges already bind a machine digest.
    let board = match media.profile() {
        top_session::S32xCdProfile::Exact => MarsBoard::Serial,
        top_session::S32xCdProfile::Play => MarsBoard::Cooperative,
    };
    let slots = if content_key::is_x32cd(&key) {
        crate::folders::GameFiles::profile_slots(&states, &key, board.slot_tag(true))?
    } else {
        crate::folders::GameFiles::numbered_slots(&states, &key)
    };
    let profile = launch_locale(config).t(match media.profile() {
        top_session::S32xCdProfile::Exact => "option-32xcd-profile-exact",
        top_session::S32xCdProfile::Play => "option-32xcd-profile-play",
    });
    Ok(Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.clone().into(),
        key,
        files: crate::folders::GameFiles {
            save: save.clone(),
            slots,
            notice: None,
        },
        board: BoardStatus {
            short: media.pcb_slot().map_or_else(
                || {
                    if media.uses_pro() {
                        "32X CD · Mega EverDrive PRO".into()
                    } else {
                        "32X CD".into()
                    }
                },
                |slot| format!("32X CD · Battery {}", slot.number()),
            ),
            full: media.status_with_profile_label(&profile),
            source: BoardSource::Explicit,
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        family: Family::MegaDrive,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::X32Cd(Box::new(X32CdLaunch {
            media,
            bram: save,
            mode1: None,
        })),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

pub(crate) fn x32cd_game_key(key: &str) -> bool {
    content_key::is_x32cd(key)
}

/// Offline lookup cannot reconstruct a paired machine's mounted tray digest.
pub(crate) fn mars_library_slots(
    folders: &crate::folders::Folders,
    config: &Config,
    key: &str,
) -> Option<[std::path::PathBuf; 10]> {
    use top_ui::{game_list::System, settings::DataFolder};

    let cd = content_key::is_x32cd(key);
    if !cd && crate::pairing::Mode1::exists(config, key) {
        return None;
    }
    let system = if cd { System::X32Cd } else { System::S32x };
    let tag = MarsBoard::configured(config, key, system).slot_tag(cd);
    let states = folders.path(DataFolder::States, config);
    crate::folders::GameFiles::profile_slots(&states, key, tag).ok()
}

/// A disc's regional backup RAM is shared and is never a save of that game.
pub(crate) fn mars_library_files(
    folders: &crate::folders::Folders,
    config: &Config,
    key: &str,
) -> Option<crate::folders::GameFiles> {
    let slots = mars_library_slots(folders, config, key)?;
    if content_key::is_x32cd(key) {
        return Some(crate::folders::GameFiles {
            save: std::path::PathBuf::new(),
            slots,
            notice: None,
        });
    }
    let mut files = folders.library_save_files(config, key)?;
    files.slots = slots;
    Some(files)
}

fn report_conflicting_hints(resolution: FamilyResolution) {
    if resolution.conflicting_hints && resolution.provenance == FamilyProvenance::Header {
        crate::diagnostic_log::stderr!(
            "topemu: Auto selected {} from the matching extension and header. Both Mega Drive and TMR SEGA headers were found.",
            family_label(resolution.family),
        );
    }
}

#[cfg(test)]
pub(crate) fn stage_bytes(
    config: &Config,
    folders: &crate::folders::Folders,
    source: Source,
    bytes: Vec<u8>,
    fallback: Option<(&str, &crate::folders::GameFiles)>,
) -> Result<Staged, Refusal> {
    stage_bytes_traced(
        config,
        folders,
        source,
        bytes,
        fallback,
        &crate::load_trace::Trace::default(),
    )
}

pub(crate) fn stage_pce_patched(
    config: &Config,
    folders: &crate::folders::Folders,
    source: Source,
    bytes: Vec<u8>,
    card: top_content::pce::Options,
    family: Family,
) -> Result<Staged, Refusal> {
    let key = game_key(&bytes);
    // The patched image has a new key, so the system the original resolved to
    // is given again: a choice saved for it does not follow the new key.
    let resolution = cartridge_system(
        source.game_path(),
        &bytes,
        bytes.len() as u64,
        Some(family.key()),
        None,
    )
    .map_err(|error| {
        Refusal::new(
            &source,
            Some(key.clone()),
            load_error::family_problem(error),
        )
    })?
    .payload;
    pce::stage(config, folders, source, key, bytes, resolution, Some(card))
}

pub(crate) fn stage_bytes_traced(
    config: &Config,
    folders: &crate::folders::Folders,
    source: Source,
    bytes: Vec<u8>,
    fallback: Option<(&str, &crate::folders::GameFiles)>,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    let span = trace.step("sha256");
    let key = game_key(&bytes);
    drop(span);
    stage_bytes_with_key(config, folders, source, bytes, key, fallback, trace)
}

/// Stage a title wherever it comes from. `entry` is the library's declaration
/// of a title of the build: its family starts it, with no file to read.
pub(crate) fn stage_located(
    config: &Config,
    folders: &crate::folders::Folders,
    locator: &Locator,
    entry: Option<&crate::library::built_in::Entry>,
    fallback: Option<(&str, &crate::folders::GameFiles)>,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    let id = match locator {
        Locator::File(source) => {
            return stage_game_traced(config, folders, source, fallback, trace);
        }
        Locator::BuiltIn(id) => id,
    };
    let Some(entry) = entry else {
        let problem = Problem::new("This version does not have this title.", id.as_str());
        return Err(Refusal::of(locator.clone(), None, problem));
    };
    let mut staged = (entry.start)(config, folders, entry)?;
    // The marks are stored under it, so it is not left to the family.
    staged.locator = locator.clone();
    staged.trace = trace.clone();
    Ok(staged)
}

#[allow(clippy::too_many_lines)] // Stage metadata, firmware and saves under one cartridge identity.
fn stage_bytes_with_key(
    config: &Config,
    folders: &crate::folders::Folders,
    source: Source,
    bytes: Vec<u8>,
    key: String,
    fallback: Option<(&str, &crate::folders::GameFiles)>,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    let rom = &source.path;
    let refuse = |key: Option<&String>, problem| Refusal::new(&source, key.cloned(), problem);
    if let Some(core_path) = libretro::pinned_game_core(config, &key, &source) {
        return libretro::stage_explicit(
            config,
            folders,
            &core_path,
            Some(&source),
            Some((key, bytes)),
        );
    }
    let span = trace.step("system_resolution");
    let resolution = match resolve(&source, &bytes, config, &key) {
        Ok(resolution) => resolution,
        Err(error) => {
            if !a2600::looks_like_tape(&source, &bytes)
                && system_choice(config, &key).is_none()
                && matches!(
                    error,
                    FamilyError::Foreign(
                        top_content::Foreign::OtherSystem(_)
                            | top_content::Foreign::NotCartridge
                            | top_content::Foreign::NotJaguar
                            | top_content::Foreign::DiscFile(_)
                            | top_content::Foreign::Archive(_)
                    )
                )
            {
                let ext = libretro::normalized_extension(source.game_path());
                if !ext.is_empty() {
                    if let Some(core_path) = libretro::configured_extension_core(config, &ext) {
                        return libretro::stage_explicit(
                            config,
                            folders,
                            &core_path,
                            Some(&source),
                            Some((key, bytes)),
                        );
                    }
                    if libretro::has_existing_catalog_dir(folders, config) {
                        let catalog = libretro::scan_catalog(folders, config);
                        if !catalog.cores().is_empty() {
                            match libretro::resolve_core_for_extension(&catalog, config, &ext) {
                                libretro::CoreResolution::Selected(core_path) => {
                                    return libretro::stage_explicit(
                                        config,
                                        folders,
                                        &core_path,
                                        Some(&source),
                                        Some((key, bytes)),
                                    );
                                }
                                libretro::CoreResolution::Ambiguous(candidates) => {
                                    return Err(libretro::picker_refusal(
                                        &source,
                                        ext,
                                        candidates,
                                        Some((key, bytes)),
                                    ));
                                }
                                libretro::CoreResolution::NoMatch => {
                                    if matches!(
                                        error,
                                        FamilyError::Foreign(top_content::Foreign::OtherSystem(_))
                                    ) {
                                        return Err(refuse(
                                            Some(&key),
                                            load_error::libretro_no_core(&ext),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let mut refusal = Refusal {
                choose_system: matches!(
                    error,
                    FamilyError::Ambiguous { .. }
                        | FamilyError::AmbiguousAtari
                        | FamilyError::Foreign(
                            top_content::Foreign::NotCartridge | top_content::Foreign::NotJaguar
                        )
                ),
                ..refuse(Some(&key), load_error::family_problem(error))
            };
            if a2600::looks_like_tape(&source, &bytes) {
                refusal.choose_system = false;
                refusal.problem.retext(a2600::TAPE_ELSEWHERE);
            }
            return Err(refusal);
        }
    };
    drop(span);
    let span = trace.step("settings_and_save_paths");
    if resolution.pbc {
        return stage_pbc(config, folders, source, key, bytes);
    }
    let resolution = resolution.payload;
    report_conflicting_hints(resolution);
    if resolution.family == Family::Atari7800 {
        return a7800::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::Atari2600 {
        return a2600::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::Atari5200 {
        return a5200::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::Coleco {
        return coleco::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::Atari8Bit {
        return a8::stage(config, folders, &source, &key, bytes, resolution);
    }
    if resolution.family.is_pocket() {
        return ngp::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family.is_game_boy() {
        return gb::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::GameBoyAdvance {
        return gba::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::Snes {
        return snes::stage(config, folders, source, key, bytes, resolution);
    }
    if matches!(resolution.family, Family::Nes | Family::Fds) {
        return nes::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::Jaguar {
        return jag::stage_cartridge(config, folders, source, key, &bytes, resolution);
    }
    if resolution.family == Family::Intellivision {
        return intv::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::VirtualBoy {
        return vb::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::Channelf {
        return channelf::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::N64 {
        return n64::stage(config, folders, source, key, bytes, resolution);
    }
    if resolution.family == Family::Lynx {
        return lynx::stage(config, folders, source, key, bytes, resolution);
    }
    if let Some(runtime) = top_runtime::family::starting(resolution.family) {
        return family::stage(config, folders, source, key, bytes, resolution, runtime);
    }
    if resolution.family.is_pc_engine() {
        return pce::stage(config, folders, source, key, bytes, resolution, None);
    }
    if !matches!(resolution.family, Family::MegaDrive | Family::S32x) {
        return stage_sms(config, folders, source, key, bytes, resolution, true);
    }
    let settings = crate::cartridge_settings(config, &key, resolution.family, &bytes);
    // A running fallback can still flush to the legacy save during hold().
    // Retry its migration only after that runtime releases the files.
    let mut files = match fallback {
        Some((running, files)) if running == key => files.clone(),
        _ => folders
            .game(config, &key, Some(&source.title()))
            .map_err(|error| refuse(Some(&key), load_error::from_start(&error, rom)))?,
    };
    drop(span);
    let (mars, pro) = if resolution.family == Family::S32x {
        let board = MarsBoard::configured(config, &key, top_ui::game_list::System::S32x);
        if board == MarsBoard::Cooperative && settings.value("md_strict_video") == Some("on") {
            return Err(refuse(Some(&key), Problem::execution_strict_video()));
        }
        let states = folders.path(top_ui::settings::DataFolder::States, config);
        files.slots =
            crate::folders::GameFiles::profile_slots(&states, &key, board.slot_tag(false))
                .map_err(|error| refuse(Some(&key), load_error::from_start(&error, rom)))?;
        let pro = prepare_cartridge_pro(config, &key, rom, &bytes, false, None)
            .map_err(|error| refuse(Some(&key), pro::media_problem(&error, rom)))?;
        (board, pro)
    } else {
        (MarsBoard::Serial, None)
    };
    if pro.is_some() {
        let root = folders.path(top_ui::settings::DataFolder::Saves, config);
        files.save = root.join(format!("{key}.pro.ram"));
        files.notice = None;
    }
    let span = trace.step("board_profile");
    // The loader's own selection, so the board shown is the one in use.
    let mut board = if let Some(pro) = &pro {
        let live = pro.fpga != top_session::ProFpgaModel::Ssf;
        let label = match pro.fpga {
            top_session::ProFpgaModel::Orfx => "ORFX",
            top_session::ProFpgaModel::CartFxHur => "CartFX-HUR",
            top_session::ProFpgaModel::IremM92 => "Live Irem M92",
            top_session::ProFpgaModel::Ssf => "Mega EverDrive PRO",
        };
        BoardStatus {
            short: format!("32X · {label}"),
            full: if live {
                format!("Mega EverDrive PRO · {label}")
            } else {
                top_runtime::pro::LABEL.into()
            },
            source: if live || !pro_selected(config, &key) {
                BoardSource::CartridgeFiles
            } else {
                BoardSource::Explicit
            },
            sms_profile: None,
        }
    } else {
        md_board_status(&settings, &bytes, &files.save)
            .map_err(|problem| refuse(Some(&key), problem))?
    };
    if resolution.provenance == FamilyProvenance::Explicit {
        let system = system_status(resolution);
        board.full.push(' ');
        board.full.push_str(&system.full);
    }
    drop(span);
    let span = trace.step("sram_read");
    let save_enabled = board.source != BoardSource::SaveDisabled;
    let on_disk = save_enabled
        .then(|| read_save(&files.save))
        .transpose()
        .map_err(|error| refuse(Some(&key), load_error::from_start(&error, &files.save)))?
        .flatten();
    drop(span);
    let span = trace.step("firmware_scan");
    // The same build the runtime makes, so its refusal arrives now.
    let firmware =
        crate::bios::MdFirmware::resolve(Some(config), &key, rom, Some(&folders.default_bios()));
    drop(span);
    let span = trace.step("core_preflight");
    let svp_cartridge_boot = if resolution.family == Family::S32x {
        preflight_mars(
            mars,
            &settings,
            &bytes,
            &firmware,
            pro.clone(),
            on_disk.as_deref(),
        )
        .map_err(|error| refuse(Some(&key), load_error::from_start(&error, rom)))?;
        if pro.is_none() {
            board.short = "32X".into();
            board.full = "32X cartridge adapter".into();
        }
        let profile = mars.label(config);
        for text in [&mut board.short, &mut board.full] {
            text.push_str(" · ");
            text.push_str(&profile);
        }
        false
    } else {
        native(&settings, &bytes, &firmware, on_disk.as_deref())
            .map_err(|error| refuse(Some(&key), load_error::from_start(&error, &files.save)))?
            .using_svp_cartridge_boot()
    };
    drop(span);
    let span = trace.step("symbol_sidecars");
    let symbols = Sidecars::discover(rom);
    drop(span);
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board,
        svp_cartridge_boot,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Md(Box::new(MdLaunch {
            mars,
            firmware,
            bram_dir: folders.path(top_ui::settings::DataFolder::Saves, config),
            settings,
            symbols,
            xband: None,
            pro,
            movie: None,
        })),
        save_enabled,
        bytes,
    })
}

#[allow(clippy::result_large_err)] // Cold launch-error path.
fn md_board_status(
    settings: &MdSettings,
    bytes: &[u8],
    save: &Path,
) -> Result<BoardStatus, Problem> {
    settings
        .board_in_use(bytes, Format::Auto)
        .map(|board| BoardStatus {
            short: short_board(&board),
            full: describe_board(&board),
            source: board_source(board.provenance),
            sms_profile: None,
        })
        .map_err(|error| load_error::refused(error, save))
}

// Keep the full adapter machine out of the scan/open caller's stack frame.
fn preflight_mars(
    board: MarsBoard,
    settings: &MdSettings,
    bytes: &[u8],
    firmware: &crate::bios::MdFirmware,
    pro: Option<top_session::ProMount>,
    save: Option<&[u8]>,
) -> io::Result<()> {
    match board {
        MarsBoard::Serial => mars_session::<true>(settings, bytes, firmware, pro, save).map(drop),
        MarsBoard::Cooperative => {
            mars_session::<false>(settings, bytes, firmware, pro, save).map(drop)
        }
    }
}

pub(crate) fn mars_session<const PEER: bool>(
    settings: &MdSettings,
    bytes: &[u8],
    firmware: &crate::bios::MdFirmware,
    pro: Option<top_session::ProMount>,
    save: Option<&[u8]>,
) -> io::Result<top_session::NativeSession<top_session::S32xProfile<false, true, PEER>>> {
    let bios = top_runtime::firmware::mars_bios(&firmware.mars)?;
    if let Some(pro) = pro {
        return settings
            .load_s32x_pro_profile::<PEER>(bytes, firmware.tmss(settings)?, bios, pro, save)
            .map_err(|e| match e {
                top_session::MdLoadError::MegaEverDrivePro(
                    reason @ (top_session::ProLoadError::RendererPlayOnly
                    | top_session::ProLoadError::LiveM92PlayOnly),
                ) => io::Error::other(reason),
                _ => io::Error::other(load_error::Refused(e)),
            });
    }
    settings
        .load_s32x_profile::<PEER>(
            bytes,
            Format::Auto,
            firmware.tmss(settings)?,
            bios,
            NonZeroU64::MIN,
            save,
        )
        .map_err(|e| io::Error::other(format!("32X cartridge launch failed: {e:?}")))
}

fn stage_pbc(
    config: &Config,
    folders: &crate::folders::Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
) -> Result<Staged, Refusal> {
    let refuse = |error: &io::Error, path: &Path| Refusal {
        locator: Box::new(source.clone().into()),
        key: Some(key.clone()),
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        a8_type: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(Problem::new(error.to_string(), path.display().to_string())),
    };
    let pbc = PbcStart::new(config, &key).map_err(|error| refuse(&error, &source.path))?;
    let session = pbc
        .load(bytes.clone(), None)
        .map_err(|error| refuse(&error, &source.path))?;
    let stem = format!("pbc-{key}");
    let save_name = session.battery_save_filename();
    let save_enabled = save_name.is_some();
    let files = crate::folders::GameFiles {
        save: folders
            .path(top_ui::settings::DataFolder::Saves, config)
            .join(save_name.unwrap_or_else(|| format!("{stem}.srm"))),
        slots: std::array::from_fn(|i| {
            folders
                .path(top_ui::settings::DataFolder::States, config)
                .join(format!("{stem}.slot{}.state", i + 1))
        }),
        notice: None,
    };
    if let Some(battery) = session.battery_ram() {
        let disk = read_save(&files.save).map_err(|error| refuse(&error, &files.save))?;
        if let Some(disk) = disk.filter(|disk| disk.len() != battery.bytes.len()) {
            return Err(Refusal {
                problem: Box::new(load_error::battery_size(
                    &files.save,
                    disk.len(),
                    battery.bytes.len(),
                )),
                ..refuse(&io::Error::other("Battery save size mismatch"), &files.save)
            });
        }
    }
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(&error, &source.path))?;
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        board: BoardStatus {
            short: PBC_LABEL.into(),
            full: pbc.status(),
            source: BoardSource::Converter,
            sms_profile: None,
        },
        locator: source.into(),
        key,
        files,
        svp_cartridge_boot: false,
        family: Family::MegaDrive,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Pbc(Box::new(pbc)),
        save_enabled,
        bytes,
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "Stage one 8-bit Sega cartridge in order."
)]
fn stage_sms(
    config: &Config,
    folders: &crate::folders::Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
    standalone: bool,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal {
        locator: Box::new(source.clone().into()),
        key: Some(key.clone()),
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        a8_type: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(problem),
    };
    let rom = &source.path;
    let sms = sms_settings(resolution.family, config, &key, &bytes)
        .map_err(|error| refuse(load_error::unsupported_family(error)))?;
    let bios = crate::bios::sms_firmware(sms.board(), config, Some(&folders.default_bios()))
        .map_err(|error| {
            refuse(Problem::new(
                format!("Could not load the BIOS file. {error}"),
                error.to_string(),
            ))
        })?;
    let session = load_sms(sms.clone(), bytes.clone(), None, bios.clone())
        .map_err(|error| refuse(load_error::from_start(&error, rom)))?;
    let family = resolution.family;
    let stem = format!("{}-{key}", family.key());
    let save_name = session.battery_save_filename();
    let save_enabled = save_name.is_some();
    let board_warning = config
        .game_boards
        .get(&key)
        .filter(|value| SmsBoardChoice::parse_key(value).is_none())
        .map(|value| format!("Unknown cartridge board {value:?}. Using Auto."));
    let bios_warning = bios
        .as_ref()
        .filter(|bios| bios.revision().is_none())
        .map(top_session::SmsBios::notice);
    let notice = match (board_warning, bios_warning) {
        (Some(board), Some(bios)) => Some(format!("{board} {bios}")),
        (board, bios) => board.or(bios),
    };
    let files = crate::folders::GameFiles {
        save: folders
            .path(top_ui::settings::DataFolder::Saves, config)
            .join(save_name.unwrap_or_else(|| format!("{stem}.srm"))),
        slots: std::array::from_fn(|i| {
            folders
                .path(top_ui::settings::DataFolder::States, config)
                .join(format!("{stem}.slot{}.state", i + 1))
        }),
        notice: notice.map(Into::into),
    };
    let save = session
        .battery_ram()
        .map(|battery| (battery.key, session.persisted_save().len()));
    if let Some((_, expected)) = save.filter(|_| standalone) {
        let disk = read_save(&files.save)
            .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?;
        if let Some(disk) = disk.filter(|disk| disk.len() != expected) {
            return Err(refuse(load_error::battery_size(
                &files.save,
                disk.len(),
                expected,
            )));
        }
    }
    // Reserve the shared preferences name after the cartridge and save checks.
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, rom)))?;
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board: {
            let mut board = system_status(resolution);
            board.sms_profile = Some(sms.board());
            if let Some(identity) = session.session_identity().discrete
                && let Some(notice) = sms.discrete_cartridge_notice(identity.payload)
            {
                board.full.push(' ');
                board.full.push_str(&notice);
            }
            board
        },
        family,
        svp_cartridge_boot: false,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Sms(SmsLaunch {
            settings: sms,
            bios,
            save,
            movie: None,
        }),
        save_enabled,
        bytes,
    })
}

fn stage_gg_seat(
    config: &Config,
    folders: &crate::folders::Folders,
    insert: &GgInsert,
    seat: top_session::GgSeat,
) -> Result<Staged, Refusal> {
    let (bytes, source) = match &insert.patch {
        Some((_, bytes)) => (bytes.as_ref().clone(), insert.source.clone()),
        None => read(&insert.source).map_err(|error| {
            seat_refusal(
                seat,
                Refusal {
                    locator: Box::new(insert.source.clone().into()),
                    key: None,
                    choose_system: false,
                    disc_choice: None,
                    lynx_geometry: None,
                    libretro_choice: None,
                    a5200_scheme: None,
                    a8_type: None,
                    nes_board: None,
                    pce_order: None,
                    a7800_board: None,
                    problem: Box::new(load_error::unreadable(&error)),
                },
            )
        })?,
    };
    let key = game_key(&bytes);
    let resolve_error = |problem| {
        seat_refusal(
            seat,
            Refusal {
                locator: Box::new(source.clone().into()),
                key: Some(key.clone()),
                choose_system: false,
                disc_choice: None,
                lynx_geometry: None,
                libretro_choice: None,
                a5200_scheme: None,
                a8_type: None,
                nes_board: None,
                pce_order: None,
                a7800_board: None,
                problem: Box::new(problem),
            },
        )
    };
    let launch = resolve(&source, &bytes, config, &key)
        .map_err(|error| resolve_error(load_error::family_problem(error)))?;
    if launch.pbc || launch.payload.family != Family::GameGear {
        return Err(resolve_error(Problem::new(
            "Choose a native Game Gear cartridge.",
            format!(
                "The cartridge resolves to {}.",
                family_label(launch.payload.family)
            ),
        )));
    }
    let mut staged = stage_sms(config, folders, source, key, bytes, launch.payload, false)
        .map_err(|refusal| seat_refusal(seat, refusal))?;
    staged.patch_title = insert.patch.as_ref().map(|(title, _)| title.clone());
    Ok(staged)
}

fn seat_refusal(seat: top_session::GgSeat, mut refusal: Refusal) -> Refusal {
    refusal.problem.for_seat(seat_label(seat));
    refusal
}

/// Resolve both inserts and check the actual battery slots before holding the
/// running game. The core thread repeats the reads after any pending writes.
pub(crate) fn stage_gg_pair(
    config: &Config,
    folders: &crate::folders::Folders,
    a: &GgInsert,
    b: Option<&Source>,
) -> Result<Staged, Refusal> {
    use top_session::GgSeat;
    let mut a = stage_gg_seat(config, folders, a, GgSeat::A)?;
    let b = b
        .map(|source| {
            stage_gg_seat(
                config,
                folders,
                &GgInsert {
                    source: source.clone(),
                    patch: None,
                },
                GgSeat::B,
            )
        })
        .transpose()?;
    let linked = LinkedLaunch {
        seats: [a.gg_board(), b.as_ref().unwrap_or(&a).gg_board()],
        saves: folders.path(top_ui::settings::DataFolder::Saves, config),
    };
    let pair = linked
        .clone()
        .boot()
        .map_err(|error| a.link_refusal(&error))?;
    let mut stem = String::from("gg-link-");
    for byte in pair.content_hash() {
        write!(stem, "{byte:02x}").expect("writing to a string");
    }
    a.files.slots = std::array::from_fn(|i| {
        folders
            .path(top_ui::settings::DataFolder::States, config)
            .join(format!("{stem}.slot{}.state", i + 1))
    });
    if a.patch_title.is_none() {
        a.bytes.clear();
    }
    a.save_enabled = false;
    a.launch = Launch::Linked(Box::new(linked));
    Ok(a)
}

fn diagnostic_sms_bios(bios: &top_session::SmsBios) -> crate::diagnostic_log::Firmware {
    crate::diagnostic_log::Firmware::sha256(
        bios.revision().unwrap_or("Unrecognized Sega 8-bit BIOS"),
        &bios.sha256(),
    )
}

fn diagnostic_sega_cd(
    info: &mut crate::diagnostic_log::Media,
    system: &'static str,
    media: &top_runtime::mdcd::NoDiscMedia,
) {
    use crate::diagnostic_log::{Disc, Firmware};

    info.system = system;
    info.is_disc_boot = true;
    info.region = Some(top_runtime::mdcd::cd_region_label(media.region()).into());
    info.firmware
        .push(Firmware::sha256(&media.name, &media.bios_identity().sha256));
    info.discs
        .extend(media.diagnostic_discs().iter().map(Disc::from_toc));
}

fn diagnostic_adapter(
    media: &top_runtime::x32cd::X32CdMedia,
) -> impl Iterator<Item = crate::diagnostic_log::Firmware> + '_ {
    use sha2::{Digest, Sha256};
    use top_runtime::firmware::Slot;

    [Slot::Mars68k, Slot::MarsMaster, Slot::MarsSlave]
        .into_iter()
        .zip(media.adapter_bios())
        .map(|(slot, bytes)| {
            crate::diagnostic_log::Firmware::sha256(
                crate::bios::slot_label(slot).0,
                &Sha256::digest(bytes).into(),
            )
        })
}

impl Staged {
    #[allow(clippy::too_many_lines)]
    pub fn diagnostic_media(
        &self,
        attached: Option<&top_runtime::mdcd::MdCdMedia>,
    ) -> crate::diagnostic_log::Media {
        use crate::diagnostic_log::{Disc, Firmware, Media};
        use top_host_api::OptionSet as _;
        use top_runtime::mdcd::cd_region_label;

        let mut info = Media {
            system: family_label(self.family),
            ..Media::default()
        };
        match &self.launch {
            Launch::Md(md) => {
                info.region = md
                    .settings
                    .cd_region()
                    .map(cd_region_label)
                    .map(str::to_owned);
                if md.settings.value(top_session::TMSS_KEY) == Some("on") {
                    info.firmware.push(
                        md.firmware
                            .tmss
                            .as_ref()
                            .map_or_else(crate::bios::diagnostic_open_tmss, |path| {
                                Firmware::File("TMSS boot ROM", path.clone())
                            }),
                    );
                }
                if self.family == Family::S32x {
                    info.execution_profile = Some(match md.mars {
                        MarsBoard::Serial => "Exact",
                        MarsBoard::Cooperative => "Fast",
                    });
                    for (name, image) in [
                        "32X 68000 BIOS",
                        "32X master SH-2 BIOS",
                        "32X slave SH-2 BIOS",
                    ]
                    .into_iter()
                    .zip(&md.firmware.mars)
                    {
                        if let Some(path) = image {
                            info.firmware.push(Firmware::File(name, path.clone()));
                        }
                    }
                }
                if self.board.short.contains("SVP")
                    && let Some(path) = &md.firmware.svp
                {
                    info.firmware
                        .push(Firmware::File("SVP internal ROM", path.clone()));
                }
                if let Some(attached) = attached {
                    info.system = "Mega Drive + Mega CD";
                    info.firmware.push(Firmware::sha256(
                        &attached.bios_name,
                        &attached.bios_identity().sha256,
                    ));
                    info.discs.push(Disc::from_toc(attached.toc()));
                }
                if let Some((media, firmware)) = &self.mdplus {
                    info.discs.push(Disc::from_toc(media.pack.toc()));
                    info.firmware.push(Firmware::Known(
                        format!("MegaSD {firmware:?}"),
                        "Emulated firmware selection".into(),
                    ));
                }
            }
            Launch::MegaCd(media) => diagnostic_sega_cd(&mut info, "Mega CD", media),
            Launch::X32Cd(launch) => {
                let mode1 = launch.mode1.is_some();
                let label = if mode1 { "32X CD Mode 1" } else { "32X CD" };
                diagnostic_sega_cd(&mut info, label, &launch.media.cd);
                info.execution_profile = Some(if self.x32cd_play() { "Fast" } else { "Exact" });
                info.is_disc_boot = !mode1;
                info.firmware.extend(diagnostic_adapter(&launch.media));
            }
            Launch::Ngcd(media) => return media.diagnostic_media(),
            Launch::Tdo(media) => return media.diagnostic_media(),
            Launch::Pcfx(media) => return media.diagnostic_media(),
            Launch::Psx(media) => return media.diagnostic_media(),
            Launch::Dc(media) => return media.diagnostic_media(),
            Launch::Jag(jaguar) => {
                use top_runtime::launch::jag::ExecutionProfile;

                info.system = "jag";
                info.execution_profile = Some(match jaguar.launch.machine_options.execution {
                    ExecutionProfile::Exact => "Exact",
                    ExecutionProfile::Play => "Fast",
                });
                info.firmware.extend(jaguar.diagnostic_firmware());
            }
            Launch::Mld(media) => return media.diagnostic_media(),
            Launch::A2600(a2600) => info.region = Some(a2600.region()),
            Launch::A7800(a7800) => {
                info.region = Some(a7800.region_label().into());
                info.firmware.push(a7800.diagnostic_firmware());
            }
            Launch::A5200(start) => {
                info.region = Some("NTSC".into());
                info.firmware.push(start.diagnostic_firmware());
            }
            Launch::A8(start) => {
                info.region = Some(start.region().into());
                info.firmware.extend(start.diagnostic_firmware());
            }
            Launch::Coleco(start) => {
                info.region = Some("NTSC".into());
                info.firmware.push(start.diagnostic_firmware());
            }
            Launch::Gb(gb) => {
                info.region = Some(gb.console().into());
                info.firmware.extend(gb.diagnostic_firmwares());
            }
            Launch::Gba(gba) => info.firmware.push(gba.diagnostic_firmware()),
            Launch::Family(launch) => {
                let facts = launch.start.facts();
                info.region = facts.model.map(str::to_owned);
                let files = facts.firmware.into_iter();
                info.firmware.extend(files.map(|(image, path)| {
                    let name = crate::bios::slot_label(image.slot).0;
                    match path {
                        Some(path) => Firmware::File(name, path),
                        None => Firmware::Known(name.into(), format!("SHA-1 {}", image.sha1)),
                    }
                }));
            }
            Launch::Intv(start) => {
                info.region = Some(start.model_label().into());
                info.firmware.extend(start.diagnostic_firmware());
            }
            Launch::Channelf(start) => {
                info.region = Some(start.model_label().into());
                info.firmware.extend(start.diagnostic_firmware());
            }
            Launch::N64(start) => {
                info.region = Some(start.standard_label().into());
                info.firmware.extend(start.diagnostic_firmware());
            }
            Launch::Lynx(lynx) => {
                info.region = Some(lynx.model_label().into());
                info.firmware.push(lynx.diagnostic_firmware());
            }
            Launch::Odyssey(start) => info.region = Some(start.board_label().into()),
            Launch::Ngp(ngp) => info.region = Some(ngp.console().into()),
            // One model for every country, and no firmware.
            Launch::Vb(_) => {}
            Launch::NeoGeo(ng) => return ng.diagnostic_media(),
            Launch::Snes(snes) => return snes.diagnostic_media(),
            Launch::Nes(nes) => return nes.diagnostic_media(),
            Launch::Pce(pce) => {
                if let Some(disc) = pce.disc_diagnostics() {
                    return disc;
                }
                info.region = Some(pce.console().into());
            }
            Launch::Sms(sms) => {
                info.region = Some(sms.settings.board().label().into());
                info.firmware
                    .extend(sms.bios.iter().map(diagnostic_sms_bios));
            }
            Launch::Linked(linked) => {
                info.region = Some("Game Gear link".into());
                info.firmware.extend(
                    linked
                        .seats
                        .iter()
                        .filter_map(|s| s.bios.as_ref())
                        .map(diagnostic_sms_bios),
                );
            }
            Launch::Pbc(pbc) => {
                info.system = top_content::PBC_LABEL;
                info.region = pbc
                    .settings
                    .cd_region()
                    .map(cd_region_label)
                    .map(str::to_owned);
            }
            Launch::Libretro(hosted) => return hosted.diagnostic_media(),
        }
        info
    }

    /// The names and source lines found beside a Neo Geo image, and nothing for
    /// another system.
    pub fn neo_symbols(&self) -> Option<&neo_symbols::NeoSidecars> {
        if let Launch::Ngcd(media) = &self.launch {
            Some(&media.symbols)
        } else {
            None
        }
    }

    /// This start asked for a virgin Pocket console profile, which a boot
    /// consumes: the one-shot setting must be cleared once it did.
    pub(crate) fn pocket_factory(&self) -> bool {
        matches!(&self.launch, Launch::Ngp(ngp) if ngp.factory())
    }

    pub(crate) fn tdo_titles(&self) -> Option<&[String]> {
        match &self.launch {
            Launch::Tdo(media) => Some(&media.titles),
            _ => None,
        }
    }

    pub(crate) fn psx_titles(&self) -> Option<&[String]> {
        match &self.launch {
            Launch::Psx(media) => Some(&media.titles),
            _ => None,
        }
    }

    pub(crate) fn dc_titles(&self) -> Option<&[String]> {
        match &self.launch {
            Launch::Dc(media) => Some(&media.titles),
            _ => None,
        }
    }

    /// A PC-FX launch's disc titles, and whether its FX-BMP card is fitted.
    pub(crate) fn pcfx(&self) -> Option<(&[String], bool)> {
        match &self.launch {
            Launch::Pcfx(media) => Some((&media.titles, media.fxbmp())),
            _ => None,
        }
    }

    /// The V810 names a PC-FX launch found beside what it opened.
    pub(crate) fn pcfx_symbols(&self) -> Option<&pcfx_symbols::PcfxSidecars> {
        match &self.launch {
            Launch::Pcfx(media) => Some(&media.symbols),
            _ => None,
        }
    }

    /// Replace those names with the ones in files the user named.
    pub(crate) fn name_pcfx_symbols(&mut self, paths: &[std::path::PathBuf]) {
        if let Launch::Pcfx(media) = &mut self.launch {
            media.symbols = pcfx_symbols::PcfxSidecars::import(paths);
        }
    }

    pub(crate) fn fds_titles(&self) -> Option<&[String]> {
        match &self.launch {
            Launch::Nes(nes) => nes.fds_titles(),
            _ => None,
        }
    }

    pub fn ngcd_titles(&self) -> Option<&[String]> {
        if let Launch::Ngcd(media) = &self.launch {
            Some(&media.titles)
        } else {
            None
        }
    }

    pub fn mld(&self) -> Option<&mld::Media> {
        if let Launch::Mld(media) = &self.launch {
            Some(media)
        } else {
            None
        }
    }

    pub fn no_disc(&self) -> Option<&top_runtime::mdcd::NoDiscMedia> {
        self.sega_cd().filter(|media| !media.has_discs())
    }

    /// The save stores an Atari 7800 locks while it runs.
    pub(crate) fn hardware_family(&self) -> Family {
        if matches!(self.launch, Launch::A7800(_)) {
            Family::Atari7800
        } else {
            self.family
        }
    }

    /// The content identity of this staged title for `FamilyRuntime::key_names`
    /// (ADR-0066, ADR-0067 C1).
    pub(crate) fn content_id(
        &self,
        built_in: Option<&crate::library::built_in::Entry>,
    ) -> Option<top_content::ContentId> {
        if let Launch::Family(family) = &self.launch {
            return Some(family.content_id.clone());
        }
        if let Some(entry) = built_in {
            return Some(entry.content.clone());
        }
        if !self.bytes.is_empty() {
            let profile = top_content::Profile::from_key(self.family.system().info().key)?;
            return Some(top_content::ContentId {
                profile,
                media: vec![top_runtime::attachment::image_medium(
                    "cartridge",
                    &self.bytes,
                )],
            });
        }
        None
    }

    pub(crate) fn a7800_stores(&self) -> Vec<std::path::PathBuf> {
        match &self.launch {
            Launch::A7800(start) => start.stores().map(Path::to_path_buf).collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn pcb_path(&self) -> Option<&Path> {
        match &self.launch {
            Launch::X32Cd(launch) => launch.media.pcb_path(),
            _ => None,
        }
    }

    /// Whether a Mega CD disc runs without the 32X.
    pub(crate) fn is_mega_cd(&self) -> bool {
        matches!(&self.launch, Launch::MegaCd(_))
            || (!self.disc_targets.is_empty() && !self.is_x32cd())
    }

    /// The machine's name for a host that reports it.
    pub(crate) fn system_label(&self) -> String {
        match &self.launch {
            Launch::X32Cd(_) => "Mega CD 32X".into(),
            Launch::Ngcd(_) => "Neo Geo CD".into(),
            Launch::Tdo(_) => "3DO".into(),
            Launch::Pcfx(_) => "PC-FX".into(),
            Launch::Mld(_) => "Mega LD".into(),
            _ if self.is_mega_cd() => "Mega CD".into(),
            _ => self.family.label().into(),
        }
    }

    pub fn is_x32cd(&self) -> bool {
        matches!(&self.launch, Launch::X32Cd(_))
    }

    pub(crate) fn x32cd_play(&self) -> bool {
        matches!(&self.launch, Launch::X32Cd(launch) if launch.media.profile() == top_session::S32xCdProfile::Play)
    }

    /// What preflight actually prepared, independent of later settings edits.
    pub(crate) fn staged_profile(&self) -> Option<top_host_api::ExecutionProfile> {
        use top_host_api::ExecutionProfile::{Exact, Fast};

        let lighter = match &self.launch {
            Launch::Md(md) if self.family == Family::S32x => md.mars == MarsBoard::Cooperative,
            Launch::X32Cd(cd) => return Some(cd.media.execution_profile()),
            Launch::Dc(dc) => return Some(dc.execution),
            Launch::Jag(jag) => {
                jag.launch.machine_options.execution
                    == top_runtime::launch::jag::ExecutionProfile::Play
            }
            Launch::Tdo(tdo) => tdo.uses_play_schedule(),
            _ => return None,
        };
        Some(if lighter { Fast } else { Exact })
    }

    pub fn mode1_slot_dir(&self) -> Option<&str> {
        match &self.launch {
            Launch::X32Cd(launch) => launch.mode1.as_ref().map(|boot| boot.slot_dir.as_str()),
            _ => None,
        }
    }

    pub fn sega_cd(&self) -> Option<&top_runtime::mdcd::NoDiscMedia> {
        match &self.launch {
            Launch::MegaCd(media) => Some(media),
            Launch::X32Cd(launch) => Some(&launch.media.cd),
            _ => None,
        }
    }

    /// Resolve filesystem companions on the loading worker too. Imported media
    /// still goes through its existing validation and cancellation path.
    pub fn discover(&mut self) {
        if self.is_libretro()
            || self.sega_cd().is_some()
            || self.ngcd_titles().is_some()
            || self.mld().is_some()
            || self.family != Family::MegaDrive
            || self.is_pbc()
            || self.is_xband()
        {
            return;
        }
        let Some(source) = self.locator.file().filter(|file| file.member.is_none()) else {
            return;
        };
        let path = &source.path;
        let cd = top_runtime::companion_cue(path).map_err(|error| error.to_string());
        let mdplus = cd
            .as_ref()
            .ok()
            .and_then(|cue| cue.as_ref())
            .filter(|cue| top_runtime::megasd::audio_only_candidate(cue))
            .cloned();
        self.discovery = Some(Discovery { mdplus, cd });
    }

    /// SHA-1 of the primary cartridge bytes the session starts with, or the
    /// catalogue identity of a PC Engine disc. A Neo Geo game is named by its
    /// normalized 68000 program.
    pub fn rom_sha1(&self) -> String {
        if let Some(sha1) = self.pce_disc_sha1() {
            return sha1.into();
        }
        let bytes = match &self.launch {
            Launch::Linked(linked) => &*linked.seats[0].payload,
            Launch::Snes(snes) => snes.canonical_rom_bytes(),
            Launch::Libretro(hosted) => hosted.rom_bytes.as_deref().unwrap_or(&[]),
            Launch::Nes(nes) => nes.canonical_payload(),
            Launch::Pce(pce) => pce.canonical_rom_bytes(),
            Launch::NeoGeo(neogeo) => neogeo.cheat_program().unwrap_or(&[]),
            Launch::Jag(jag) => jag.program_bytes(),
            _ => self.bytes.as_slice(),
        };
        crate::games_index::rom_sha1(bytes)
    }

    /// Whether symbols or source lines were found beside the image.
    pub(crate) fn has_symbols(&self) -> bool {
        match &self.launch {
            Launch::Md(md) => !md.symbols.symbols().is_empty(),
            Launch::Gba(start) => !start.symbols.is_empty(),
            Launch::A2600(start) => !start.symbols.is_empty(),
            Launch::A5200(start) => !start.symbols().is_empty(),
            Launch::A7800(start) => start.has_symbols(),
            Launch::Ngp(start) => !start.symbols().is_empty(),
            Launch::Ngcd(media) => !media.symbols.symbols().is_empty(),
            Launch::Pce(start) => !start.symbols.is_empty(),
            Launch::Pcfx(media) => media.symbols.has_symbols(),
            _ => false,
        }
    }

    /// Whether the cartridge is a known release, and `None` for a system
    /// with no release catalogue.
    pub(crate) fn catalogued_release(&self) -> Option<bool> {
        top_content::is_catalogued_release(self.family, &self.bytes)
    }

    /// Whether [`Self::rom_sha1`] names one game, so its cheats have a place.
    pub(crate) fn names_one_game(&self) -> bool {
        !matches!(&self.launch, Launch::NeoGeo(neogeo) if neogeo.cheat_program().is_none())
    }

    pub(crate) fn pce_disc_sha1(&self) -> Option<&str> {
        match &self.launch {
            Launch::Pce(pce) => pce.disc_sha1(),
            _ => None,
        }
    }

    /// The saves folder and installed memories of a PC Engine start.
    pub(crate) fn pce_saves(&self) -> Option<(std::path::PathBuf, [Option<String>; 3])> {
        match &self.launch {
            Launch::Pce(pce) => Some(pce.saves()),
            _ => None,
        }
    }

    /// Whether a GBA start carries an e-Reader cartridge.
    pub(crate) fn gba_ereader(&self) -> bool {
        matches!(&self.launch, Launch::Gba(gba) if gba.has_ereader())
    }

    /// Why the staged machine can never hold Hardcore, when its family
    /// knows before the start.
    pub(crate) fn hardcore_blocker(&self) -> Option<&'static str> {
        match &self.launch {
            Launch::Gba(gba) => gba.claim_refusal(),
            _ => None,
        }
    }

    /// The mounted Channel F cartridge's writable range in the cheat editor.
    pub(crate) fn channelf_ram(&self) -> Option<std::ops::Range<u32>> {
        match &self.launch {
            Launch::Channelf(start) => start.cartridge_ram.clone(),
            _ => None,
        }
    }

    /// The game code of a GBA cartridge's header.
    pub(crate) fn gba_game_id(&self) -> Option<u32> {
        match &self.launch {
            Launch::Gba(gba) => gba.game_id(),
            _ => None,
        }
    }

    pub(crate) fn libretro(&self) -> Option<&libretro::LibretroLaunch> {
        match &self.launch {
            Launch::Libretro(hosted) => Some(hosted),
            _ => None,
        }
    }

    /// The catalogue's key names of a staged Atari 5200 game.
    pub(crate) fn a5200_labels(&self) -> Option<&'static str> {
        match &self.launch {
            Launch::A5200(start) => start.labels(),
            _ => None,
        }
    }

    pub(crate) fn a5200_symbols(&self) -> Option<&top_session::a5200_symbols::A5200Symbols> {
        match &self.launch {
            Launch::A5200(start) => Some(start.symbols()),
            _ => None,
        }
    }

    /// Why an Atari 5200 sidecar was not loaded.
    pub(crate) fn a5200_symbol_diagnostics(&self) -> Option<&[String]> {
        match &self.launch {
            Launch::A5200(start) => Some(start.symbol_diagnostics()),
            _ => None,
        }
    }

    /// Why the TopEmu boot ROM starts a Jaguar cartridge without being asked for.
    pub(crate) fn jag_boot_fallback(&self) -> Option<jag::BootFallback> {
        match &self.launch {
            Launch::Jag(start) => start.boot_fallback(),
            _ => None,
        }
    }

    pub(crate) fn a5200_bios_fallback(&self) -> bool {
        matches!(&self.launch, Launch::A5200(start) if start.bios_fallback())
    }

    /// The notice for a start on firmware that TopEmu carries and nobody chose.
    pub(crate) fn firmware_notice(&self) -> Option<String> {
        if self.a5200_bios_fallback() {
            return Some(top_i18n::t!("shell-notice-a5200-open-bios"));
        }
        self.jag_boot_fallback().map(jag::BootFallback::notice)
    }

    pub(crate) fn gba_sensors(&self) -> Option<top_runtime::gba_sensors::GbaSensorHost> {
        match &self.launch {
            Launch::Gba(gba) => gba.sensor_host(),
            _ => None,
        }
    }

    /// The controllers in the Atari 5200 jacks of this start.
    pub(crate) fn a5200_jacks(&self) -> Option<[top_host_api::a5200::Profile; a5200::JACKS]> {
        match &self.launch {
            Launch::A5200(start) => Some(start.jacks()),
            _ => None,
        }
    }

    pub(crate) fn is_libretro(&self) -> bool {
        matches!(self.launch, Launch::Libretro(_))
    }

    /// Returns the resolved media and `RetroAchievements` console ID for this
    /// staged launch, or `None` when unsupported (for example Mega LD) or
    /// deferred (`Neo Geo` cartridges per ADR-0022 §4 / `#960`).
    /// A disc under overlay packs has none until it is identified from the
    /// result instead of its file (ADR-0043, step O5).
    ///
    /// Must be called before [`Self::take_patch_bytes`], which moves `self.bytes`.
    #[expect(clippy::too_many_lines, reason = "One arm per system.")]
    pub(crate) fn achievement_media(&self) -> Option<AchievementMedia<'_>> {
        use top_host_api::achievements::AchievementConsole;
        let file = self.locator.file();
        let path_hint = file
            .and_then(|file| file.game_path().file_name())
            .and_then(|n| n.to_str());
        let is_patched = self.patch_title.is_some() || self.is_xband();
        match &self.launch {
            // An overlaid disc is another game than the file it came from,
            // and may not take that file's achievements (ADR-0043 §6.2).
            Launch::MegaCd(_) | Launch::X32Cd(_) | Launch::Ngcd(_) if is_patched => None,
            Launch::MegaCd(media) => media.has_discs().then_some(AchievementMedia::DiscPath {
                console: AchievementConsole::SegaCd,
                path: &file?.path,
            }),
            // 32X CD maps to RC_CONSOLE_SEGA_CD = 9 (U-0084, ADR-0022 §4).
            Launch::X32Cd(_) => Some(AchievementMedia::DiscPath {
                console: AchievementConsole::SegaCd,
                path: &file?.path,
            }),
            Launch::Ngcd(media) => {
                (!media.titles.is_empty()).then_some(AchievementMedia::DiscPath {
                    console: AchievementConsole::NeoGeoCd,
                    path: &file?.path,
                })
            }
            Launch::Md(_) => Some(AchievementMedia::Cartridge {
                console: if self.family == Family::S32x {
                    AchievementConsole::Sega32x
                } else {
                    AchievementConsole::MegaDrive
                },
                bytes: &self.bytes,
                path_hint,
                is_patched,
            }),
            // Power Base Converter runs SMS software on MD hardware (ADR-0022 §4).
            Launch::Pbc(_) => Some(AchievementMedia::Cartridge {
                console: AchievementConsole::MasterSystem,
                bytes: &self.bytes,
                path_hint,
                is_patched,
            }),
            Launch::Sms(sms) => {
                let board = sms.settings.board();
                let console = if board.is_discrete_ti() {
                    AchievementConsole::Sg1000
                } else if board.is_gg() {
                    AchievementConsole::GameGear
                } else {
                    AchievementConsole::MasterSystem
                };
                Some(AchievementMedia::Cartridge {
                    console,
                    bytes: &self.bytes,
                    path_hint,
                    is_patched,
                })
            }
            Launch::Linked(linked) => Some(AchievementMedia::Cartridge {
                console: AchievementConsole::GameGear,
                bytes: &linked.seats[0].payload,
                path_hint,
                is_patched,
            }),
            Launch::Gba(_) => Some(AchievementMedia::Cartridge {
                console: AchievementConsole::GameBoyAdvance,
                bytes: &self.bytes,
                path_hint,
                is_patched,
            }),
            Launch::Family(_) => {
                let console = crate::family::of(self.family).achievements()?;
                Some(AchievementMedia::Cartridge {
                    console,
                    bytes: &self.bytes,
                    path_hint,
                    is_patched,
                })
            }
            Launch::A2600(_) => Some(AchievementMedia::Cartridge {
                console: AchievementConsole::Atari2600,
                bytes: &self.bytes,
                path_hint,
                is_patched,
            }),
            Launch::Ngp(_) => Some(AchievementMedia::Cartridge {
                console: AchievementConsole::NeoGeoPocket,
                bytes: &self.bytes,
                path_hint,
                is_patched,
            }),
            Launch::Snes(snes) => Some(AchievementMedia::Cartridge {
                console: AchievementConsole::Snes,
                bytes: snes.canonical_rom_bytes(),
                path_hint,
                is_patched,
            }),
            Launch::Channelf(_) if !self.bytes.is_empty() => Some(AchievementMedia::Cartridge {
                console: AchievementConsole::ChannelF,
                bytes: &self.bytes,
                path_hint,
                is_patched,
            }),
            Launch::Vb(_) => Some(AchievementMedia::Cartridge {
                console: AchievementConsole::VirtualBoy,
                bytes: &self.bytes,
                path_hint,
                is_patched,
            }),
            Launch::Libretro(hosted) => Some(AchievementMedia::Hosted {
                core_name: &hosted.core_name,
                core_version: &hosted.core_version,
                system_name: &hosted.system_name,
                extension: &hosted.extension,
                core_options: &hosted.core_options,
                rom_path: hosted.rom_path.as_deref(),
                rom_bytes: hosted.rom_bytes.as_deref(),
                is_disc: hosted.is_disc,
            }),
            // ADR-0022 §4: MLD has no RA console ID; Neo Geo is deferred to #960; GB/Lynx RA memory maps land separately (#727), and §4 names no PC Engine map yet.
            _ => None,
        }
    }

    /// Mark this launch as the patched `image`. A family that hands its
    /// cartridge over at staging kept no bytes here, so the image fills them.
    /// `content` says how the image came about: see [`file_patch`] and
    /// [`overlay::Overlaid`].
    pub fn set_patch(&mut self, title: String, image: Vec<u8>, content: Vec<Entry>) {
        self.patch_title = Some(title);
        self.content = content;
        if self.bytes.is_empty() {
            self.bytes = image;
        }
    }

    /// Keep a patched cartridge available to Tools while the session is
    /// running. A titled disc has no such image.
    pub fn take_patch_bytes(&mut self) -> Option<std::sync::Arc<Vec<u8>>> {
        self.patch_title
            .as_ref()
            .map(|_| std::mem::take(&mut self.bytes))
            .filter(|bytes| !bytes.is_empty())
            .map(std::sync::Arc::new)
    }

    /// Prepare a replay using the recorded machine and the local media.
    pub fn set_movie(
        &mut self,
        movie: top_runtime::movie::BenchMovie,
        config: &Config,
        folders: &crate::folders::Folders,
    ) -> io::Result<()> {
        if let Launch::Channelf(start) = &mut self.launch {
            return start.set_movie(movie);
        }
        if let Launch::Sms(sms) = &mut self.launch {
            let folder = folders.default_bios();
            sms.bios = top_runtime::launch::sms::movie_bios(&movie).and_then(|(board, sha256)| {
                crate::bios::sms_movie_firmware(board, sha256, config, &folder)
            });
            sms.movie = Some(std::sync::Arc::new(movie));
            return Ok(());
        }
        let unsupported = || io::Error::other(top_i18n::t!("shell-notice-movie-not-here"));
        if !matches!(self.family, Family::MegaDrive | Family::S32x) || self.mdplus.is_some() {
            return Err(unsupported());
        }
        let Launch::Md(md) = &mut self.launch else {
            return Err(unsupported());
        };
        // The Fast board of the 32X is for local play only.
        if md.xband.is_some() || md.pro.is_some() || md.mars == MarsBoard::Cooperative {
            return Err(unsupported());
        }
        md.movie = Some(std::sync::Arc::new(movie));
        Ok(())
    }

    /// The movie that this start is to play.
    pub fn movie(&self) -> Option<&top_runtime::movie::BenchMovie> {
        if let Launch::Channelf(start) = &self.launch {
            return start.movie.as_deref();
        }
        if let Launch::Sms(sms) = &self.launch {
            return sms.movie.as_deref();
        }
        self.md().and_then(|md| md.movie.as_deref())
    }

    /// Start the console of `movie`. There is no save path: a playback writes
    /// nothing to the user's files.
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn spawn_replay(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        md: &MdLaunch,
        movie: &std::sync::Arc<top_runtime::movie::BenchMovie>,
    ) -> Result<GameRuntime, Refusal> {
        let refuse = |error: io::Error| self.refusal(&error);
        let movie = movie.clone();
        let settings = md.settings.clone();
        let symbols = md.symbols.symbols.clone();
        let bytes = self.bytes.clone();
        // Another image than the movie's is left aside by its hash, so what
        // the user has is offered whatever the settings say.
        let tmss = md.firmware.tmss(&settings).map_err(refuse)?;
        if self.family == Family::S32x {
            let bios = top_runtime::firmware::mars_bios(&md.firmware.mars).map_err(refuse)?;
            return Runtime::spawn_with(clock, None, options, move |_| {
                let media = top_runtime::launch::x32::X32Media {
                    cartridge: &bytes,
                    tmss: &tmss,
                    firmware: &bios,
                };
                top_runtime::launch::x32::from_movie(&movie, media, &settings)
                    .map_err(|error| io::Error::other(error.to_string()))
            })
            .map(GameRuntime::new)
            .map_err(refuse);
        }
        let svp = match &md.firmware.svp {
            Some(path) => crate::svp_irom(path).map_err(refuse)?,
            None => Vec::new(),
        };
        Runtime::spawn_with(clock, None, options, move |_| {
            let media = top_runtime::launch::md::MdMedia {
                cartridge: &bytes,
                tmss: &tmss,
                svp: &svp,
                ..top_runtime::launch::md::MdMedia::default()
            };
            let mut session = top_runtime::launch::md::from_movie(&movie, media, &settings)
                .map_err(|error| io::Error::other(error.to_string()))?;
            *session.symbols() = symbols;
            Ok(session)
        })
        .map(GameRuntime::new)
        .map_err(refuse)
    }

    pub fn is_linked(&self) -> bool {
        matches!(self.launch, Launch::Linked(_))
    }

    fn gg_board(&self) -> top_session::GgPairBoard<'static> {
        let Launch::Sms(sms) = &self.launch else {
            unreachable!("resolved GG seat")
        };
        top_session::GgPairBoard {
            payload: self.bytes.clone().into_boxed_slice(),
            wiring: Some(sms.settings.cartridge_board(self.bytes.len() as u64).board),
            save: None,
            bios: sms.bios.clone(),
            enhanced_psg: sms.settings.enhanced_psg(),
        }
    }

    pub fn is_pbc(&self) -> bool {
        matches!(self.launch, Launch::Pbc(_))
    }

    /// Whether this is a Game Boy cartridge running on a GBA.
    pub fn gb_on_gba(&self) -> bool {
        matches!(&self.launch, Launch::Gb(start) if start.on_gba())
    }

    /// PC Engine sidecar names and import diagnostics.
    pub fn pce_symbols(&self) -> Option<(&top_session::pce_symbols::PceSymbols, &[String])> {
        match &self.launch {
            Launch::Pce(start) => Some((&start.symbols, &start.symbol_diagnostics)),
            _ => None,
        }
    }

    /// GBA sidecar names and import diagnostics.
    pub fn gba_symbols(&self) -> Option<(&top_session::gba_symbols::GbaSymbols, &[String])> {
        match &self.launch {
            Launch::Gba(start) => Some((&start.symbols, &start.symbol_diagnostics)),
            _ => None,
        }
    }

    /// Pocket sidecar names, and why a file beside the image was not loaded.
    pub fn ngp_symbols(&self) -> Option<(&top_session::ngp_symbols::NgpSymbols, &[String])> {
        match &self.launch {
            Launch::Ngp(start) => Some((start.symbols(), start.symbol_diagnostics())),
            _ => None,
        }
    }

    /// Why a colour pack for a Virtual Boy game was left out.
    pub(crate) fn vb_pack_notice(&self) -> Option<String> {
        match &self.launch {
            Launch::Vb(start) => start.pack_notice(),
            _ => None,
        }
    }

    /// Sidecar discovery diagnostics for an Atari 2600, 7800 or XEGS launch.
    pub fn atari_symbol_diagnostics(&self) -> Option<&[String]> {
        match &self.launch {
            Launch::A2600(a2600) => Some(&a2600.symbols.diagnostics),
            Launch::A7800(a7800) => Some(&a7800.symbol_diagnostics),
            Launch::A8(a8) => Some(a8.sidecars.diagnostics()),
            _ => None,
        }
    }

    pub(crate) fn snes(&self) -> Option<&snes::SnesStart> {
        match &self.launch {
            Launch::Snes(snes) => Some(snes),
            _ => None,
        }
    }

    /// The region Automatic gives this Mega Drive family game.
    pub fn automatic_region(&self) -> Option<top_session::CdRegion> {
        let settings = match &self.launch {
            Launch::Md(md) => &md.settings,
            Launch::MegaCd(media) => media.settings(),
            Launch::X32Cd(launch) => launch.media.cd.settings(),
            _ => return None,
        };
        Some(settings.automatic_region())
    }

    /// Give a cartridge a console its attached CD unit has a BIOS for.
    pub fn fit_attached_cd(&mut self) {
        if let Launch::Md(md) = &mut self.launch {
            md.firmware.fit_attached_cd(&mut md.settings);
        }
    }

    pub fn md(&self) -> Option<&MdLaunch> {
        match &self.launch {
            Launch::Md(md) => Some(md),
            _ => None,
        }
    }

    pub(crate) fn live_m92(&self) -> bool {
        self.md()
            .and_then(|md| md.pro.as_ref())
            .is_some_and(|pro| pro.fpga == top_session::ProFpgaModel::IremM92)
    }

    pub fn enhanced_psg(&self) -> Option<bool> {
        match &self.launch {
            Launch::Sms(sms) => {
                (!sms.settings.board().is_discrete_ti()).then(|| sms.settings.enhanced_psg())
            }
            _ => None,
        }
    }

    /// Start the runtime, paused. The session is built again on the core
    /// thread from the save the runtime reads. The file can change after
    /// `stage` read it, so this can still refuse: the caller keeps the
    /// running game until it has the new one (reference 341).
    pub(crate) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> Result<GameRuntime, Refusal> {
        self.spawn_with_media(clock, options, None)
    }

    #[allow(clippy::too_many_lines)] // Dispatch the staged launch before moving its media.
    pub fn spawn_with_media(
        &self,
        clock: impl Clock + Send + 'static,
        mut options: RuntimeOptions,
        media: Option<std::sync::Arc<top_runtime::mdcd::MdCdMedia>>,
    ) -> Result<GameRuntime, Refusal> {
        options.content.clone_from(&self.content);
        let save_path = self.save_enabled.then(|| self.files.save.clone());
        if let Some(path) = &save_path {
            fs::create_dir_all(path.parent().expect("save has a folder"))
                .map_err(|error| self.refusal(&error))?;
        }
        if let Launch::MegaCd(media) = &self.launch {
            return self.spawn_no_disc(clock, options, media.as_ref().clone());
        }
        if let Launch::X32Cd(launch) = &self.launch {
            return self.spawn_x32cd(clock, options, save_path, launch);
        }
        if let Some(media) = self.mld() {
            return media
                .spawn(clock, &self.files.save, options)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Ngcd(media) = &self.launch {
            let directory = self.files.save.parent().expect("memory card folder");
            return media
                .spawn(clock, directory, options)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Tdo(media) = &self.launch {
            return media
                .spawn(clock, &self.files.save, options)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Pcfx(media) = &self.launch {
            return media
                .spawn(clock, &self.files.save, options)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Psx(media) = &self.launch {
            return media
                .spawn(clock, &self.files.save, options)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Dc(media) = &self.launch {
            return media
                .spawn(clock, &self.files.save, options)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Linked(linked) = &self.launch {
            fs::create_dir_all(&linked.saves).map_err(|error| self.refusal(&error))?;
            let owned = linked.as_ref().clone();
            return Runtime::spawn_with(clock, None, options, move |_| owned.boot())
                .map(GameRuntime::new)
                .map_err(|error| self.link_refusal(&error));
        }
        let bytes = self.bytes.clone();
        if let Launch::A2600(a2600) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "An Atari 2600 cartridge cannot start with a companion disc.",
                )));
            }
            return a2600
                .spawn(clock, options, save_path, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Gb(gb) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A Game Boy cartridge cannot start with a companion disc.",
                )));
            }
            return gb
                .spawn(clock, options, save_path, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Gba(gba) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A Game Boy Advance cartridge cannot start with a companion disc.",
                )));
            }
            return gba
                .spawn(clock, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Jag(jag) = &self.launch {
            return jag.spawn(clock, options).map_err(|error| {
                self.refusal(&io::Error::other(top_i18n::t!(
                    "jaguar-start-failed",
                    error = error.to_string()
                )))
            });
        }
        if let Launch::A7800(a7800) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "An Atari 7800 cartridge cannot start with a companion disc.",
                )));
            }
            return a7800
                .spawn(clock, options)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::A5200(start) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "An Atari 5200 cartridge cannot start with a companion disc.",
                )));
            }
            return start
                .spawn(clock, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::A8(start) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "An Atari XEGS start cannot take a companion disc.",
                )));
            }
            return start
                .spawn(clock, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Coleco(start) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A ColecoVision cartridge cannot start with a companion disc.",
                )));
            }
            let saves = save_path.and_then(|file| Some(file.parent()?.to_owned()));
            return start
                .spawn(clock, saves, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Family(launch) = &self.launch {
            if media.is_some() {
                let family = self.family.label();
                let article = if family.starts_with(['A', 'E', 'I', 'O', 'U']) {
                    "An"
                } else {
                    "A"
                };
                return Err(self.refusal(&io::Error::other(format!(
                    "{article} {family} cartridge cannot start with a companion disc."
                ))));
            }
            let saves = save_path
                .and_then(|file| Some(file.parent()?.to_owned()))
                .map(|path| unfit_save::folder(path, launch.unfit.as_ref()));
            return launch
                .start
                .spawn(Box::new(clock), saves, options)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Odyssey(start) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "An Odyssey card cannot start with a companion disc.",
                )));
            }
            return start
                .spawn(clock, options)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Intv(start) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "An Intellivision cartridge cannot start with a companion disc.",
                )));
            }
            let saves = save_path.and_then(|file| Some(file.parent()?.to_owned()));
            return start
                .spawn(clock, saves, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Channelf(start) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A Channel F cartridge cannot start with a companion disc.",
                )));
            }
            return start
                .spawn(clock, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::N64(start) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A Nintendo 64 cartridge cannot start with a companion disc.",
                )));
            }
            return start
                .spawn(clock, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Vb(start) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A Virtual Boy cartridge cannot start with a companion disc.",
                )));
            }
            let saves = save_path.and_then(|file| Some(file.parent()?.to_owned()));
            return start
                .spawn(clock, saves, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| {
                    let file = self.locator.file().map_or(Path::new(""), |file| &file.path);
                    let problem = vb::refused(&error, file);
                    Refusal::of(self.locator.clone(), Some(self.key.clone()), problem)
                });
        }
        if let Launch::Lynx(lynx) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "An Atari Lynx cartridge cannot start with a companion disc.",
                )));
            }
            return lynx
                .spawn(clock, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Ngp(ngp) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A Neo Geo Pocket cartridge cannot start with a companion disc.",
                )));
            }
            return ngp
                .spawn(clock, options, bytes)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::NeoGeo(neogeo) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A Neo Geo cartridge cannot start with a companion disc.",
                )));
            }
            return neogeo
                .spawn(clock, options)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Libretro(hosted) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A hosted libretro core cannot start with a companion disc.",
                )));
            }
            return hosted
                .spawn(clock, options, save_path)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Snes(snes) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A Super Nintendo cartridge cannot start with a companion disc.",
                )));
            }
            return snes
                .spawn(clock, options, save_path)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Pce(pce) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A PC Engine cartridge cannot start with a companion disc.",
                )));
            }
            return pce
                .spawn(clock, options)
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Nes(nes) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "A NES / Famicom cartridge cannot start with a companion disc.",
                )));
            }
            return nes
                .spawn(clock, options, save_path)
                .map_err(|error| self.refusal(&error));
        }
        if let Launch::Sms(sms) = &self.launch {
            let settings = sms.settings.clone();
            let battery = sms.save;
            let bios = sms.bios.clone();
            if let Some(movie) = sms.movie.clone() {
                // No save path: a playback writes nothing to the user's files.
                return Runtime::spawn_with(clock, None, options, move |_| {
                    let media = top_runtime::launch::sms::SmsMedia {
                        cartridge: &bytes,
                        bios: bios.as_ref(),
                    };
                    top_runtime::launch::sms::from_movie(&movie, media, &settings)
                        .map_err(|error| io::Error::other(error.to_string()))
                })
                .map(GameRuntime::new)
                .map_err(|error| self.refusal(&error));
            }
            return Runtime::spawn_with(clock, save_path, options, move |save| {
                let battery = if let Some(((key, expected), bytes)) = battery.zip(save) {
                    if bytes.len() != expected {
                        return Err(io::Error::other(
                            "The battery save does not fit this cartridge.",
                        ));
                    }
                    Some(SmsBatterySave { key, bytes })
                } else {
                    None
                };
                load_sms(settings, bytes, battery, bios)
            })
            .map(GameRuntime::new)
            .map_err(|error| self.refusal(&error));
        }
        if let Launch::Pbc(pbc) = &self.launch {
            if media.is_some() {
                return Err(self.refusal(&io::Error::other(
                    "Detach the CD before using the Power Base Converter.",
                )));
            }
            let pbc = pbc.clone();
            return Runtime::spawn_with(clock, save_path, options, move |save| {
                pbc.load(bytes, save)
            })
            .map(GameRuntime::new)
            .map_err(|error| self.refusal(&error));
        }
        let md = self.md().expect("staged Mega Drive");
        if let Some(game) = &md.xband {
            return self.spawn_xband(clock, options, game);
        }
        if let Some(movie) = &md.movie {
            return self.spawn_replay(clock, options, md, movie);
        }
        let settings = md.settings.clone();
        let firmware = md.firmware.clone();
        if self.family == Family::S32x {
            if media.is_some() {
                return Err(Refusal::of(
                    self.locator.clone(),
                    Some(self.key.clone()),
                    Problem::new(
                        "A 32X cartridge cannot start with a companion disc yet.",
                        "Remove the companion disc to start the 32X cartridge.",
                    ),
                ));
            }
            let pro = md.pro.clone();
            return match md.mars {
                MarsBoard::Serial => Runtime::spawn_with(clock, save_path, options, move |save| {
                    mars_session::<true>(&settings, &bytes, &firmware, pro, save)
                }),
                MarsBoard::Cooperative => {
                    Runtime::spawn_with(clock, save_path, options, move |save| {
                        mars_session::<false>(&settings, &bytes, &firmware, pro, save)
                    })
                }
            }
            .map(GameRuntime::new)
            .map_err(|error| self.refusal(&error));
        }
        if let Some((media, identity)) = &self.mdplus {
            return self.spawn_megasd(clock, options, save_path, bytes, media.clone(), *identity);
        }
        if let Some(media) = media {
            return self.spawn_cd(clock, options, save_path, bytes, media);
        }
        let symbols = md.symbols.symbols.clone();
        Runtime::spawn_with(clock, save_path, options, move |save| {
            let mut session = native(&settings, &bytes, &firmware, save)?;
            *session.symbols() = symbols;
            Ok(session)
        })
        .map(GameRuntime::new)
        .map_err(|error| self.refusal(&error))
    }

    fn spawn_cd(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save_path: Option<std::path::PathBuf>,
        bytes: Vec<u8>,
        media: std::sync::Arc<top_runtime::mdcd::MdCdMedia>,
    ) -> Result<GameRuntime, Refusal> {
        let md = self.md().expect("staged Mega Drive");
        let settings = md.settings.clone();
        let firmware = md.firmware.clone();
        let (send, receive) = std::sync::mpsc::channel();
        let bram_path = md.bram_dir.join(media.region().bram_filename());
        fs::create_dir_all(bram_path.parent().expect("BRAM folder"))
            .map_err(|error| self.refusal(&error))?;
        let runtime = Runtime::spawn_with_bram(
            clock,
            save_path,
            Some(bram_path),
            options,
            move |save, bram| {
                let mut session = media.session(top_runtime::mdcd::CartridgeLaunch {
                    settings: &settings,
                    rom: &bytes,
                    format: Format::Auto,
                    tmss: firmware.tmss(&settings)?,
                    svp_path: firmware.svp.as_deref(),
                    save,
                    instance: std::num::NonZeroU64::MIN,
                })?;
                if let Some(bram) = bram {
                    session
                        .load_initial_cd_bram(bram)
                        .map_err(|e| io::Error::other(format!("Invalid backup RAM: {e:?}")))?;
                }
                let _ = send.send(session.mounted_media());
                Ok(session)
            },
        )
        .map_err(|error| self.refusal(&error))?;
        let mut game = GameRuntime::new(runtime);
        game.media = Some(receive.recv().map_err(|error| {
            self.refusal(&io::Error::other(format!(
                "Disc session did not report its mounted identity: {error}"
            )))
        })?);
        Ok(game)
    }

    fn spawn_x32cd(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        cart_save: Option<std::path::PathBuf>,
        launch: &X32CdLaunch,
    ) -> Result<GameRuntime, Refusal> {
        let path = launch.bram.clone();
        let refuse = |error| {
            Refusal::of(
                self.locator.clone(),
                Some(self.key.clone()),
                Problem::x32cd_boot(&error),
            )
        };
        fs::create_dir_all(path.parent().expect("BRAM folder")).map_err(refuse)?;
        let media = launch.media.clone();
        if let Some(boot) = &launch.mode1 {
            media.spawn_mode1(
                clock,
                (cart_save, path),
                self.bytes.clone(),
                boot.tmss.clone(),
                options,
            )
        } else {
            media.spawn(clock, path, options)
        }
        .map(GameRuntime::new)
        .map_err(refuse)
    }

    fn spawn_no_disc(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        media: top_runtime::mdcd::NoDiscMedia,
    ) -> Result<GameRuntime, Refusal> {
        fs::create_dir_all(self.files.save.parent().expect("BRAM folder"))
            .map_err(|e| self.refusal(&e))?;
        Runtime::spawn_with_bram(
            clock,
            None,
            Some(self.files.save.clone()),
            options,
            move |_, bram| media.session(bram),
        )
        .map(GameRuntime::new)
        .map_err(|e| self.refusal(&e))
    }

    fn spawn_megasd(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save_path: Option<std::path::PathBuf>,
        bytes: Vec<u8>,
        media: std::sync::Arc<top_runtime::megasd::MegaSdMedia>,
        identity: top_session::MegaSdFirmware,
    ) -> Result<GameRuntime, Refusal> {
        let md = self.md().expect("staged MegaSD cartridge");
        let settings = md.settings.clone();
        let firmware = md.firmware.clone();
        let symbols = md.symbols.symbols.clone();
        Runtime::spawn_with(clock, save_path, options, move |save| {
            let mut session = media
                .session(
                    top_runtime::mdcd::CartridgeLaunch {
                        settings: &settings,
                        rom: &bytes,
                        format: Format::Auto,
                        tmss: firmware.tmss(&settings)?,
                        svp_path: None,
                        save,
                        instance: std::num::NonZeroU64::MIN,
                    },
                    identity,
                )
                .map_err(|error| io::Error::other(load_error::Refused(error)))?;
            *session.symbols() = symbols;
            Ok(session)
        })
        .map(GameRuntime::new)
        .map_err(|error| self.refusal(&error))
    }

    fn link_refusal(&self, error: &io::Error) -> Refusal {
        let problem = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<LinkedBootError>())
            .map_or_else(
                || Problem::new("Could not start the linked Game Gears.", error.to_string()),
                |error| Problem::new(error.to_string(), error.detail()),
            );
        Refusal {
            locator: Box::new(self.locator.clone()),
            key: Some(self.key.clone()),
            choose_system: false,
            disc_choice: None,
            lynx_geometry: None,
            libretro_choice: None,
            a5200_scheme: None,
            a8_type: None,
            nes_board: None,
            pce_order: None,
            a7800_board: None,
            problem: Box::new(problem),
        }
    }

    pub(crate) fn refusal(&self, error: &io::Error) -> Refusal {
        Refusal {
            locator: Box::new(self.locator.clone()),
            key: Some(self.key.clone()),
            choose_system: false,
            disc_choice: None,
            lynx_geometry: None,
            libretro_choice: None,
            a5200_scheme: None,
            a8_type: None,
            nes_board: None,
            pce_order: None,
            a7800_board: None,
            problem: Box::new(load_error::from_start(error, &self.files.save)),
        }
    }
}

#[cfg(test)]
#[path = "../../../crates/top-probe/tests/support/elf.rs"]
mod elf_fixture;

#[cfg(test)]
#[path = "../tests/support/s32x.rs"]
pub(crate) mod mars_fixture;

#[cfg(test)]
pub(crate) mod identity_tests;

#[cfg(test)]
mod save_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::load_error::tests::synthetic_cartridge;
    use std::path::PathBuf;
    use top_runtime::{Command, MonotonicClock, Reply};

    pub(crate) struct Scratch(pub PathBuf);

    impl Scratch {
        pub(crate) fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("top-app-launch-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn sidecar_source_paths_fall_back_to_the_elf_directory() {
        let scratch = tempfile::tempdir().unwrap();
        let cart = scratch.path().join("test.md");
        let elf = cart.with_extension("elf");
        fs::write(
            &elf,
            include_bytes!("../../../crates/top-probe/tests/fixtures/source-lines/dwarf5.elf"),
        )
        .unwrap();
        let source = scratch.path().join("source.c");
        let text = include_str!("../../../crates/top-probe/tests/fixtures/source-lines/source.c");
        let recorded = "/build/source-lines/source.c";
        let missing = Sidecars::discover(&cart);
        assert!(missing.diagnostics.is_empty());
        assert!(
            missing
                .symbols()
                .source_lines()
                .text(recorded)
                .unwrap()
                .is_err()
        );

        fs::write(source, text).unwrap();
        let found = Sidecars::discover(&cart);
        assert!(found.diagnostics.is_empty());
        assert_eq!(
            found.symbols().source_lines().text(recorded),
            Some(Ok(text))
        );
    }

    #[test]
    fn vasm_listing_discovery_loads_source_text() {
        let scratch = tempfile::tempdir().unwrap();
        let cart = scratch.path().join("test.md");
        let listing = include_str!("../../../crates/top-probe/tests/fixtures/vasm/game.lst");
        let helper = include_str!("../../../crates/top-probe/tests/fixtures/vasm/helper part.s");
        fs::write(cart.with_extension("lst"), listing).unwrap();
        fs::write(scratch.path().join("helper part.s"), helper).unwrap();

        let imports = Sidecars::discover(&cart);
        assert!(imports.diagnostics.is_empty(), "{:?}", imports.diagnostics);
        let lines = imports.symbols().source_lines();
        assert_eq!(lines.line_for(0x208), Some(("helper part.s", 3)));
        assert_eq!(lines.text("helper part.s"), Some(Ok(helper)));
        assert_eq!(
            imports.symbols().lookup("Helper.loop"),
            Some((top_session::SymbolCpu::M68k, 0x208))
        );
    }

    #[test]
    fn oversized_elf_sidecar_is_reported_without_hiding_other_symbols() {
        let scratch = tempfile::tempdir().unwrap();
        let cart = scratch.path().join("game.md");
        fs::write(cart.with_extension("sym"), "m68k 100 start\n").unwrap();
        fs::File::create(cart.with_extension("elf"))
            .unwrap()
            .set_len(Sidecars::MAX_ELF_BYTES as u64 + 1)
            .unwrap();

        let imports = Sidecars::discover(&cart);
        assert_eq!(
            imports.symbols().lookup("start"),
            Some((top_session::SymbolCpu::M68k, 0x100))
        );
        assert_eq!(
            imports.diagnostics,
            ["symbols not loaded: game.elf: file exceeds the debugger's size limit"]
        );
    }

    #[test]
    fn z80_sidecars_use_linked_addresses_and_load_sld_source_from_the_host() {
        let scratch = tempfile::tempdir().unwrap();
        let cart = scratch.path().join("game.md");
        let sld = include_str!("../../../crates/top-probe/tests/fixtures/z80/sj-driver.sld");
        let helper = include_str!("../../../crates/top-probe/tests/fixtures/z80/sj-helper.inc");
        let sym = include_str!("../../../crates/top-probe/tests/fixtures/z80/z88-driver.sym");
        let map = include_str!("../../../crates/top-probe/tests/fixtures/z80/z88-driver.map");
        fs::write(cart.with_extension("sym"), sym).unwrap();
        fs::write(cart.with_extension("map"), map).unwrap();
        fs::write(cart.with_extension("sld.txt"), sld).unwrap();
        fs::write(scratch.path().join("sj-helper.inc"), helper).unwrap();

        let imports = Sidecars::discover(&cart);
        let cpu = top_session::SymbolCpu::Z80;
        assert_eq!(imports.symbols().lookup("z80:entry"), Some((cpu, 0x100)));
        let lines = imports.symbols().source_lines_for(cpu);
        assert_eq!(lines.line_for(0x102), Some(("sj-helper.inc", 1)));
        assert_eq!(lines.text("sj-helper.inc"), Some(Ok(helper)));
        assert!(lines.text("sj-driver.asm").unwrap().is_err());
    }

    #[test]
    fn author_maps_take_priority_and_a_bad_sld_leaves_symbols_available() {
        let scratch = tempfile::tempdir().unwrap();
        let cart = scratch.path().join("game.md");
        fs::write(cart.with_extension("sym"), "start: EQU 0x00000100\n").unwrap();
        fs::write(cart.with_extension("map"), "z80 234 start\n").unwrap();
        fs::write(cart.with_extension("sld"), "|SLD.data.version|99\n").unwrap();

        let imports = Sidecars::discover(&cart);
        assert_eq!(
            imports.symbols().lookup("z80:start"),
            Some((top_session::SymbolCpu::Z80, 0x234))
        );
        assert!(
            imports
                .diagnostics
                .iter()
                .any(|message| message.contains("conflicts"))
        );
        assert!(
            imports
                .diagnostics
                .iter()
                .any(|message| message.contains("symbols not loaded: game.sld"))
        );
    }

    /// A cartridge whose header declares 8 KiB of SRAM on the odd lane.
    pub(crate) fn with_sram(mut cart: Vec<u8>, title: u8) -> Vec<u8> {
        cart[0x150] = title;
        cart[0x1b0..0x1bc].copy_from_slice(&[
            b'R', b'A', 0xf8, 0x20, 0x00, 0x20, 0x00, 0x01, 0x00, 0x20, 0x3f, 0xff,
        ]);
        cart
    }

    pub(crate) fn command(game: &mut GameRuntime, command: Command) -> Reply {
        let tag = game.send(command).unwrap();
        loop {
            let event = game
                .runtime
                .events()
                .recv()
                .expect("core thread closed before replying");
            if let top_runtime::Event::Command { tag: t, result } = event
                && t == tag
            {
                return result.unwrap();
            }
        }
    }

    pub(crate) fn state(game: &mut GameRuntime) -> Vec<u8> {
        let Reply::State(bytes) = command(
            game,
            Command::Save {
                label: "test".into(),
            },
        ) else {
            panic!("no state");
        };
        bytes
    }

    #[test]
    fn library_refuses_a_play_only_m92_project_across_rebuilds() {
        let scratch = Scratch::new("mars-m92-project");
        mars_fixture::install(&scratch.0);
        let path = scratch.0.join("demo.32x");
        fs::rename(scratch.0.join("fixture.md"), &path).unwrap();
        let mut config = Config::default();
        config.bios.insert(
            "folder".into(),
            toml::Value::String(scratch.0.display().to_string()),
        );
        let model = scratch.0.join("demo.32x.fpga");
        fs::write(&model, "m92").unwrap();
        for revision in 0..2 {
            let mut rom = fs::read(&path).unwrap();
            rom[0x180] = b'A' + revision;
            fs::write(&path, rom).unwrap();
            let refusal = stage(&config, &scratch.0, &path).err().unwrap();
            assert!(refusal.problem.summary.contains("Fastest"));
        }
        fs::remove_file(model).unwrap();
        assert!(!stage(&config, &scratch.0, &path).unwrap().live_m92());
    }

    #[test]
    fn library_launches_32x_with_configured_firmware() {
        let scratch = Scratch::new("mars-library");
        mars_fixture::install(&scratch.0);
        let path = scratch.0.join("fixture.32x");
        fs::rename(scratch.0.join("fixture.md"), &path).unwrap();
        let scan = crate::library::scan(
            std::slice::from_ref(&scratch.0),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let game = scan.games.iter().find(|g| g.source.path == path).unwrap();
        assert_eq!(game.family, Some(Family::S32x));
        let mut config = Config::default();
        config.bios.insert(
            "folder".into(),
            toml::Value::String(scratch.0.display().to_string()),
        );
        let bios = crate::bios::Settings::new(&config, scratch.0.clone());
        for key in ["32x_68000", "32x_master", "32x_slave"] {
            let row = bios.page.rows.iter().find(|row| row.key == key).unwrap();
            assert!(row.status.contains("Test image"), "{}", row.status);
        }
        let staged = stage(&config, &scratch.0, &game.source.path).unwrap();
        assert_eq!(
            staged.board.short,
            format!("32X · {}", MarsBoard::Serial.label(&config))
        );
        assert!(staged.files.slots[0].parent().unwrap().ends_with("exact"));
        let running = staged
            .spawn(MonotonicClock::default(), RuntimeOptions::default())
            .unwrap();
        let report = running.runtime.inspect(|_, live| live.execution).unwrap();
        assert_eq!(
            report.recv().unwrap(),
            Some(top_host_api::ExecutionReport::EXACT)
        );
        running.runtime.shutdown().unwrap();
    }

    #[test]
    fn cooperative_cartridge_preflight_and_spawn_agree_and_refuse_strict_video() {
        use top_host_api::ExecutionProfile::{Exact, Fast};
        use top_ui::game_list::System::S32x;

        let scratch = Scratch::new("mars-cooperative");
        mars_fixture::install(&scratch.0);
        let path = scratch.0.join("fixture.32x");
        fs::rename(scratch.0.join("fixture.md"), &path).unwrap();
        let mut config = Config::default();
        config.bios.insert(
            "folder".into(),
            toml::Value::String(scratch.0.display().to_string()),
        );
        let serial = stage(&config, &scratch.0, &path).unwrap();
        assert_eq!(serial.staged_profile(), Some(Exact));
        assert!(config.set_launch_profile(S32x, Some(&serial.key), Fast, Some(Fast)));
        let staged = stage(&config, &scratch.0, &path).unwrap();
        assert_eq!(staged.staged_profile(), Some(Fast));
        let label = launch_locale(&config).t("execution-fast");
        assert!(staged.board.short.ends_with(&label));
        assert!(staged.board.full.ends_with(&label));
        assert_eq!(staged.files.save, serial.files.save);
        assert_ne!(staged.files.slots, serial.files.slots);
        let folders = crate::folders::Folders::legacy(scratch.0.clone());
        assert_eq!(
            mars_library_slots(&folders, &config, &staged.key).unwrap(),
            staged.files.slots
        );
        config.options.insert("md_strict_video".into(), "on".into());
        let refusal = stage(&config, &scratch.0, &path).err().unwrap();
        let locale = top_i18n::LocaleSnapshot::for_tag("es");
        assert_eq!(
            refusal.problem.message_in(&locale),
            locale.t("execution-strict-video-requires-exact")
        );
        assert!(config.set_launch_profile(S32x, Some(&serial.key), Exact, Some(Exact)));
        assert_eq!(
            stage(&config, &scratch.0, &path).unwrap().staged_profile(),
            Some(Exact)
        );
        // Later edits cannot change the constructor selected at preflight.
        let running = staged
            .spawn(MonotonicClock::default(), RuntimeOptions::default())
            .unwrap();
        let report = running.runtime.inspect(|_, live| live.execution).unwrap();
        let report = report.recv().unwrap().unwrap();
        assert_eq!(Some(report.selected), staged.staged_profile());
        assert_eq!(
            report.identity.tag(),
            MarsBoard::Cooperative.slot_tag(false)
        );
        assert_ne!(report.identity.tag(), MarsBoard::Serial.slot_tag(false));
        running.runtime.shutdown().unwrap();
    }

    #[test]
    fn sg_sc_launch_and_basic_choices_follow_the_payload_across_reopen() {
        use std::io::Write as _;
        use top_core::cartridge::sms::{Board, SgWiring};
        use top_runtime::config::ConfigFile;

        let scratch = Scratch::new("sg-sc-payload");
        let folders = crate::folders::Folders::legacy(scratch.0.join("data"));
        let prefs = scratch.0.join("config.toml");
        let mut config = ConfigFile::open(prefs.clone()).unwrap();
        let mut bytes = vec![0; 0x8000];
        bytes[0] = 0x76; // HALT
        let key = game_key(&bytes);
        let mut sc = Source::file(scratch.0.join("keyboard.sc"));
        for (ext, family, board) in [
            ("sg", Family::Sg1000, SmsBoard::Sg1000Ntsc),
            ("sg1000", Family::Sg1000, SmsBoard::Sg1000Ntsc),
            ("sc", Family::Sc3000, SmsBoard::Sc3000Ntsc),
            ("sc3000", Family::Sc3000, SmsBoard::Sc3000Ntsc),
        ] {
            let path = sc.path.with_extension(ext);
            fs::write(&path, &bytes).unwrap();
            let staged = stage_game(&config.settings, &folders, &Source::file(path), None).unwrap();
            assert_eq!(staged.family, family);
            assert_eq!(staged.key, key);
            assert_eq!(staged.board.sms_profile, Some(board));
            assert!(!staged.save_enabled);
        }
        let archive = Source::file(scratch.0.join("pack.zip"));
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive.path).unwrap());
        zip.start_file(
            "folder/Keyboard.sc",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(&bytes).unwrap();
        zip.finish().unwrap();
        let renamed = sc.path.with_file_name("renamed.sc");
        fs::rename(&sc.path, &renamed).unwrap();
        sc.path = renamed;
        config
            .settings
            .game_options
            .entry(key.clone())
            .or_default()
            .insert(
                top_runtime::content::CARTRIDGE_SYSTEM.into(),
                SmsBoard::Sc3000Pal.key().into(),
            );
        for (choice, wiring) in [
            ("sc-basic-ii-a", SgWiring::BasicIIA),
            ("sc-basic-ii-b", SgWiring::BasicIIB),
            ("sc-basic-iii-a", SgWiring::BasicIIIA),
            ("sc-basic-iii-b", SgWiring::BasicIIIB),
        ] {
            config
                .settings
                .game_boards
                .insert(key.clone(), choice.into());
            config.save().unwrap();
            let reopened = ConfigFile::open(prefs.clone()).unwrap();
            for source in [&sc, &archive] {
                let staged = stage_game(&reopened.settings, &folders, source, None).unwrap();
                assert_eq!(staged.key, key);
                assert!(staged.board.full.contains(Board::sg(wiring).label()));
                assert!(staged.board.full.contains("You chose this board."));
                assert_eq!(staged.board.sms_profile, Some(SmsBoard::Sc3000Pal));
                assert!(!staged.save_enabled);
                assert!(!staged.files.save.exists());
            }
        }
        config.settings.game_boards.remove(&key);
        config.save().unwrap();
        let reopened = ConfigFile::open(prefs).unwrap();
        let staged = stage_game(&reopened.settings, &folders, &archive, None).unwrap();
        assert!(staged.board.full.contains("SG/SC linear"));
        assert!(
            staged
                .board
                .full
                .contains("ROM addressable through 32768 of 32768 bytes.")
        );
    }

    #[test]
    fn sidecar_errors_allow_boot_and_report_the_file() {
        let scratch = Scratch::new("symbol-errors");
        let cart = scratch.0.join("game.bin");
        fs::write(&cart, synthetic_cartridge()).unwrap();
        let boot = || {
            let staged = stage(&Config::default(), &scratch.0, &cart).unwrap();
            let running = staged
                .spawn(MonotonicClock::default(), RuntimeOptions::default())
                .unwrap();
            running.runtime.shutdown().unwrap();
            staged
        };
        assert!(boot().md().unwrap().symbols.diagnostics.is_empty());
        for ext in ["sym", "map", "lst", "elf"] {
            let path = cart.with_extension(ext);
            let check = || {
                let staged = boot();
                let messages = &staged.md().unwrap().symbols.diagnostics;
                assert_eq!(messages.len(), 1);
                assert!(
                    messages[0].starts_with(&format!("symbols not loaded: game.{ext}:")),
                    "{messages:?}"
                );
            };
            for data in [b"unknown dialect".as_slice(), b"m68k 100", &[0xff]] {
                fs::write(&path, data).unwrap();
                check();
            }
            fs::remove_file(&path).unwrap();
            fs::create_dir(&path).unwrap();
            check();
            fs::remove_dir(&path).unwrap();
        }
    }

    #[test]
    fn sidecar_maps_and_elf_merge_in_the_running_session() {
        let scratch = Scratch::new("symbol-merge");
        let cart = scratch.0.join("game.bin");
        fs::write(&cart, synthetic_cartridge()).unwrap();
        fs::write(cart.with_extension("sym"), "m68k 200 first").unwrap();
        fs::write(cart.with_extension("map"), "m68k 200 alias\nm68k 208 entry").unwrap();
        fs::write(
            cart.with_extension("elf"),
            super::elf_fixture::executable(true),
        )
        .unwrap();
        let staged = stage(&Config::default(), &scratch.0, &cart).unwrap();
        assert!(staged.md().unwrap().symbols.diagnostics[0].contains("conflicts with game.map:2"));
        let mut game = staged
            .spawn(MonotonicClock::default(), RuntimeOptions::default())
            .unwrap();
        let Reply::EventSymbols(symbols) = command(&mut game, Command::CaptureEvents(Some(1)))
        else {
            panic!("missing symbols")
        };
        let (cpu, address) = symbols.lookup("alias").unwrap();
        assert_eq!(address, 0x200);
        assert_eq!(symbols.resolve(cpu, address), Some(("first", 0)));
        assert_eq!(symbols.lookup("entry"), Some((cpu, 0x208)));
        assert_eq!(symbols.lookup("inner"), Some((cpu, 0x204)));
        game.runtime.shutdown().unwrap();
    }

    #[test]
    fn bios_svp_cartridge_uses_an_override_then_the_sidecar_then_cartridge_boot() {
        let scratch = Scratch::new("svp-optional");
        let cart = scratch.0.join("game.bin");
        let mut rom = synthetic_cartridge();
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
        fs::write(&cart, &rom).unwrap();
        let mut config = Config::default();

        let staged = stage(&config, &scratch.0, &cart).unwrap();
        assert_eq!(staged.board.source, BoardSource::Header);
        assert!(staged.svp_cartridge_boot);
        let _runtime = staged
            .spawn(MonotonicClock::default(), RuntimeOptions::default())
            .unwrap();

        let irom = cart.with_file_name("svp.bin");
        fs::write(&irom, [0; 2048]).unwrap();
        assert!(
            !stage(&config, &scratch.0, &cart)
                .unwrap()
                .svp_cartridge_boot
        );
        fs::write(irom, []).unwrap();
        assert!(stage(&config, &scratch.0, &cart).is_err());

        let picked = scratch.0.join("override.irom");
        fs::write(&picked, [1; 2048]).unwrap();
        config
            .bios
            .insert("svp".into(), picked.to_str().unwrap().into());
        let staged = stage(&config, &scratch.0, &cart).unwrap();
        assert!(!staged.svp_cartridge_boot);
        assert_eq!(
            staged.md().unwrap().firmware.svp.as_deref(),
            Some(picked.as_path())
        );
    }

    #[test]
    fn sms_settings_swap_eyes_inherits_and_preserves_existing_options() {
        let mut config = Config::default();
        config
            .options
            .insert(top_session::SMS_GLASSES_KEY.into(), "on".into());
        config
            .options
            .insert(top_session::SMS_3D_KEY.into(), "left".into());
        config.options.insert(
            top_session::SMS_ANAGLYPH_COLOUR_KEY.into(),
            "half-colour".into(),
        );
        let resolve =
            |config: &Config| sms_settings(Family::MasterSystem, config, "cart", &[]).unwrap();
        let old = resolve(&config);
        assert_eq!(old.value(top_session::SMS_SWAP_EYES_KEY), Some("off"));
        assert_eq!(old.value(top_session::SMS_3D_KEY), Some("left"));
        assert_eq!(old.value(top_session::SMS_GLASSES_KEY), Some("on"));
        assert_eq!(
            old.value(top_session::SMS_ANAGLYPH_COLOUR_KEY),
            Some("half-colour")
        );
        config
            .options
            .insert(top_session::SMS_SWAP_EYES_KEY.into(), "on".into());
        assert_eq!(
            resolve(&config).value(top_session::SMS_SWAP_EYES_KEY),
            Some("on")
        );
        config
            .game_options
            .entry("cart".into())
            .or_default()
            .insert(top_session::SMS_SWAP_EYES_KEY.into(), "off".into());
        assert_eq!(
            resolve(&config).value(top_session::SMS_SWAP_EYES_KEY),
            Some("off")
        );
        config
            .game_options
            .get_mut("cart")
            .unwrap()
            .remove(top_session::SMS_SWAP_EYES_KEY);
        assert_eq!(
            resolve(&config).value(top_session::SMS_SWAP_EYES_KEY),
            Some("on")
        );
    }

    #[test]
    fn sms_pal_profile_selection_reuses_the_md_video_standard() {
        let mut bytes = vec![0; 0x2000];
        bytes[0x1ff0..0x1ff8].copy_from_slice(b"TMR SEGA");
        bytes[0x1fff] = 0x4a;
        let mut config = Config::default();
        let select = |config: &Config, family| {
            sms_settings(family, config, "cart", &bytes)
                .unwrap()
                .board()
        };
        assert_eq!(
            select(&config, Family::MasterSystem),
            SmsBoard::Sms2ExportNtsc
        );

        config.options.insert("sms_tv".into(), "pal".into());
        assert_eq!(
            select(&config, Family::MasterSystem),
            SmsBoard::Sms2ExportPal
        );
        assert_eq!(
            select(&config, Family::GameGear),
            SmsBoard::GameGear3155378Ntsc
        );
        config
            .game_options
            .entry("cart".into())
            .or_default()
            .insert("sms_tv".into(), "ntsc".into());
        assert_eq!(
            select(&config, Family::MasterSystem),
            SmsBoard::Sms2ExportNtsc
        );
        for board in [SmsBoard::Sms1ExportPal, SmsBoard::Sms2ExportPal] {
            config
                .game_options
                .entry("cart".into())
                .or_default()
                .insert(CARTRIDGE_SYSTEM.into(), board.key().into());
            assert_eq!(select(&config, Family::MasterSystem), board);
        }
    }

    #[test]
    fn enhanced_psg_override_keeps_the_saved_payload_choice() {
        use top_host_api::ENHANCED_PSG_KEY;

        let mut config = Config::default();
        let key = crate::game_key(b"game");
        let other = crate::game_key(b"another game");
        assert!(!enhanced_psg(&config, &key));
        config
            .game_options
            .entry(key.clone())
            .or_default()
            .insert(ENHANCED_PSG_KEY.into(), "on".into());
        for (global, first, second) in [
            ("game", true, false),
            ("off", false, false),
            ("on", true, true),
            ("game", true, false),
        ] {
            config
                .options
                .insert(ENHANCED_PSG_KEY.into(), global.into());
            assert_eq!(enhanced_psg(&config, &key), first);
            assert_eq!(enhanced_psg(&config, &other), second);
            assert_eq!(config.game_options[&key][ENHANCED_PSG_KEY], "on");
        }
    }

    #[test]
    fn a_patched_launch_keeps_its_image_and_a_titled_disc_keeps_none() {
        let scratch = Scratch::new("patch-image");
        let cart = scratch.0.join("game.sms");
        let image = vec![0; 0x8000];
        fs::write(&cart, &image).unwrap();
        let folders = crate::folders::Folders::legacy(scratch.0.join("data"));
        let stage = || {
            let source = Source::file(&cart);
            stage_bytes(&Config::default(), &folders, source, image.clone(), None).unwrap()
        };

        let mut patched = stage();
        let content = file_patch(b"base", b"patch", &image);
        assert_eq!(
            content[0].digests,
            [sha256(b"base"), sha256(b"patch"), sha256(&image)]
        );
        patched.set_patch("Patch".into(), image.clone(), content.clone());
        assert_eq!(patched.content, content);
        assert_eq!(patched.take_patch_bytes().as_deref(), Some(&image));
        // Jaguar staging hands the cartridge over and keeps no bytes.
        let mut handed_over = stage();
        handed_over.bytes.clear();
        handed_over.set_patch("Patch".into(), image.clone(), Vec::new());
        assert_eq!(handed_over.take_patch_bytes().as_deref(), Some(&image));
        // A LaserDisc title is named the same way and has no image.
        let mut disc = stage();
        disc.bytes.clear();
        disc.patch_title = Some("Disc".into());
        assert_eq!(disc.take_patch_bytes(), None);
        assert_eq!(stage().take_patch_bytes(), None);
    }

    #[test]
    fn sms_board_override_uses_full_payload_key_and_distinct_save_file() {
        let scratch = Scratch::new("sms-board");
        let cart = scratch.0.join("game.sms");
        let bytes = vec![0; 0x8000];
        fs::write(&cart, &bytes).unwrap();
        let folders = crate::folders::Folders::legacy(scratch.0.join("data"));
        let source = Source::file(&cart);
        let mut config = Config::default();

        let auto = stage_game(&config, &folders, &source, None).unwrap();
        assert!(!auto.save_enabled);

        config
            .game_boards
            .insert(game_key(&bytes), "sms-codemasters-sram".into());
        let forced = stage_game(&config, &folders, &source, None).unwrap();
        assert!(forced.save_enabled);
        assert!(
            forced
                .files
                .save
                .ends_with(format!("sms-{}-codemasters-8k.srm", forced.key))
        );

        let mut changed = bytes;
        changed.push(0x5a);
        fs::write(cart, changed).unwrap();
        let other_payload = stage_game(&config, &folders, &source, None).unwrap();
        assert!(!other_payload.save_enabled);
    }

    #[test]
    fn archive_rom_uses_the_loose_game_identity_and_only_archive_sidecars() {
        use std::io::Write as _;
        use zip::{ZipWriter, write::SimpleFileOptions};

        let dir = Scratch::new("archive-identity");
        let root = dir.0.join("data");
        let loose = dir.0.join("Loose.md");
        let archive_dir = dir.0.join("library");
        fs::create_dir(&archive_dir).unwrap();
        let archive = archive_dir.join("Collection.zip");
        let mut rom = synthetic_cartridge();
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
        fs::write(&loose, &rom).unwrap();
        let mut writer = ZipWriter::new(fs::File::create(&archive).unwrap());
        for (name, bytes) in [
            ("folder/Member.md", rom.as_slice()),
            ("folder/Member.sym", b"unreadable symbol map".as_slice()),
            ("folder/svp.bin", &[0; 2048]),
        ] {
            writer
                .start_file(
                    name,
                    SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
                )
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
        // These are beside the loose ROM or named for a member. Only
        // Collection.sym and svp.bin beside Collection.zip may be used.
        fs::write(dir.0.join("svp.bin"), [0; 2048]).unwrap();
        fs::write(archive_dir.join("Member.sym"), b"unreadable symbol map").unwrap();

        let config = Config::default();
        let folders = crate::folders::Folders::legacy(root);
        let plain = stage_game(&config, &folders, &Source::file(&loose), None).unwrap();
        let packed = stage_game(&config, &folders, &Source::file(&archive), None).unwrap();
        assert_eq!(
            packed.locator.file().unwrap().game_path(),
            Path::new("Member.md")
        );
        assert_eq!(packed.key, game_key(&rom));
        assert_eq!(packed.key, plain.key);
        assert_eq!(packed.files.save, plain.files.save);
        assert_eq!(packed.files.slots, plain.files.slots);
        assert!(packed.svp_cartridge_boot);
        assert!(!plain.svp_cartridge_boot);
        assert!(packed.md().unwrap().symbols.diagnostics.is_empty());

        let symbols = archive.with_extension("sym");
        fs::write(&symbols, "bad format").unwrap();
        fs::write(archive_dir.join("svp.bin"), [0; 2048]).unwrap();
        let packed = stage_game(&config, &folders, packed.locator.file().unwrap(), None).unwrap();
        assert_eq!(
            packed.md().unwrap().symbols.diagnostics,
            ["symbols not loaded: Collection.sym:1: unknown CPU"]
        );
        assert!(!packed.svp_cartridge_boot);
    }

    #[test]
    fn disabled_saves_leave_an_existing_save_for_a_future_override() {
        let scratch = Scratch::new("disabled-save");
        let cart = scratch.0.join("game.bin");
        let mut rom = synthetic_cartridge();
        rom[0x1b0..0x1b2].copy_from_slice(b"FL");
        fs::write(&cart, &rom).unwrap();
        let mut config = Config::default();
        let root = scratch.0.join("config");
        let key = game_key(&rom);
        let data = root.join("games").join(&key);
        fs::create_dir_all(&data).unwrap();
        let save = data.join("save.ram");
        let save_bytes = [0x9a; 128];
        fs::write(&save, save_bytes).unwrap();

        let staged = stage(&config, &root, &cart).unwrap();
        assert_eq!(staged.board.source, BoardSource::SaveDisabled);
        let running = staged
            .spawn(MonotonicClock::default(), RuntimeOptions::default())
            .unwrap();
        running.runtime.shutdown().unwrap();
        assert_eq!(fs::read(&save).unwrap(), save_bytes);

        config.game_boards.insert(key, "eeprom-sega-x24c01".into());
        let staged = stage(&config, &root, &cart).unwrap();
        assert_eq!(staged.board.source, BoardSource::Explicit);
        assert_eq!(staged.board.short, "EEPROM");
    }

    #[test]
    fn opening_lynx_stock_cart_without_boot_rom_points_to_bios_settings() {
        let scratch = Scratch::new("lynx");
        let cart = scratch.0.join("game.lnx");
        let mut bytes = vec![0u8; 64 + 64 * 1024];
        bytes[0..4].copy_from_slice(b"LYNX");
        bytes[4..6].copy_from_slice(&256u16.to_le_bytes());
        bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
        fs::write(&cart, &bytes).unwrap();

        let refusal = stage(&Config::default(), &scratch.0.join("config"), &cart)
            .err()
            .expect("stock Lynx launch without lynx-boot should be refused");
        assert!(refusal.problem.firmware);
        assert_eq!(
            refusal.problem.firmware_system,
            Some(top_ui::game_list::System::Lynx)
        );
        assert!(matches!(
            refusal.problem.kind,
            crate::load_error::ProblemKind::LynxFirmware(
                top_runtime::launch::lynx::LynxFirmwareError::Missing
            )
        ));
    }

    #[test]
    fn atari_cartridge_stages_with_its_scheme_and_a_shared_eeprom_file() {
        let scratch = Scratch::new("a26");
        let cart = scratch.0.join("game.a26");
        let mut bytes = vec![0xea; 4096];
        bytes[0xffc] = 0x00;
        bytes[0xffd] = 0xf0;
        fs::write(&cart, &bytes).unwrap();

        let staged = stage(&Config::default(), &scratch.0.join("config"), &cart).unwrap();
        assert_eq!(staged.family, Family::Atari2600);
        assert_eq!(staged.board.short, "4K");
        assert_eq!(staged.board.source, BoardSource::Detected);
        assert_eq!(
            staged.files.save.file_name().and_then(|name| name.to_str()),
            Some(a2600::EEPROM_FILE),
            "the SaveKey image belongs to the profile, not the game",
        );
        assert!(staged.enhanced_psg().is_none());
    }

    #[test]
    fn atari_cartridge_with_no_scheme_asks_for_one_before_creating_a_session() {
        let scratch = Scratch::new("a26-scheme");
        let cart = scratch.0.join("game.a26");
        fs::write(&cart, vec![0; 5000]).unwrap();

        let refusal = stage(&Config::default(), &scratch.0.join("config"), &cart)
            .err()
            .expect("an image of no known size has no scheme");
        assert!(refusal.choose_system, "{:?}", refusal.problem);
        assert!(refusal.problem.summary.contains("Cartridge settings"));
    }

    #[test]
    fn a_supercharger_image_without_its_bios_points_at_the_bios_settings() {
        let scratch = Scratch::new("a26-ar");
        let cart = scratch.0.join("loader.a26");
        let bytes = vec![0; 8448];
        fs::write(&cart, &bytes).unwrap();
        let mut config = Config::default();
        config
            .game_boards
            .insert(crate::game_key(&bytes), "AR".into());

        let refusal = stage(&config, &scratch.0.join("config"), &cart)
            .err()
            .expect("the BIOS is missing");
        assert!(refusal.problem.firmware, "{:?}", refusal.problem);
        assert!(refusal.problem.summary.contains("Settings → BIOS"));

        // A file of the right size that the catalogue does not know is no BIOS.
        let decoy = scratch.0.join("decoy.bin");
        fs::write(&decoy, vec![0; 2048]).unwrap();
        config.bios.insert(
            a2600::BIOS_KEY.into(),
            decoy.to_str().unwrap().to_owned().into(),
        );
        let refusal = stage(&config, &scratch.0.join("config"), &cart)
            .err()
            .expect("a placeholder is not the BIOS");
        assert!(refusal.problem.summary.contains("not a known dump"));
    }

    /// A licensed Pocket cartridge of 512 KiB whose mode byte is `mode`.
    fn pocket_image(mode: u8) -> Vec<u8> {
        let mut image = vec![0xff; 0x8_0000];
        image[..64].fill(0);
        image[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
        image[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
        image[35] = mode;
        image[36..48].copy_from_slice(b"TOPEMU TEST ");
        image
    }

    #[test]
    fn a_pocket_cartridge_picks_its_library_row_from_the_header() {
        let config = Config::default();
        for (mode, family) in [(0, Family::NeoGeoPocket), (0x10, Family::NeoGeoPocketColor)] {
            let image = pocket_image(mode);
            let source = Source::file(Path::new("game.bin"));
            let resolved = resolve(&source, &image, &config, &crate::game_key(&image)).unwrap();
            assert_eq!(resolved.payload.family, family);
            assert!(!resolved.pbc);
        }
    }

    #[test]
    fn a_pocket_cartridge_without_its_bios_says_which_one_and_where_to_add_it() {
        let scratch = Scratch::new("ngp-bios");
        let cart = scratch.0.join("game.ngc");
        let bytes = pocket_image(0x10);
        fs::write(&cart, &bytes).unwrap();
        let mut config = Config::default();
        let refusal = stage(&config, &scratch.0.join("config"), &cart)
            .err()
            .expect("the BIOS is missing");
        assert!(refusal.problem.firmware, "{:?}", refusal.problem);
        assert!(
            refusal
                .problem
                .summary
                .contains("Neo Geo Pocket Color BIOS")
        );
        assert!(refusal.problem.summary.contains("Settings → BIOS"));
        // Auto is the colour console, so the way out is named.
        assert!(refusal.problem.summary.contains("set this game's console"));
        // One sentence names the console once; the way out names the other.
        assert_eq!(refusal.problem.summary.matches("Color").count(), 1);

        // Choosing the monochrome console asks for the other BIOS.
        config.options.insert("ngp.model".into(), "ngp".into());
        let refusal = stage(&config, &scratch.0.join("config"), &cart)
            .err()
            .expect("the other BIOS is missing");
        assert!(refusal.problem.summary.contains("Neo Geo Pocket BIOS"));
        assert!(!refusal.problem.summary.contains("Color"));

        // A file of the right size that the catalogue does not know is no BIOS.
        let decoy = scratch.0.join("decoy.bin");
        fs::write(&decoy, vec![0; 0x1_0000]).unwrap();
        config.bios.insert(
            ngp::BIOS_KEY_MONO.into(),
            decoy.to_str().unwrap().to_owned().into(),
        );
        let refusal = stage(&config, &scratch.0.join("config"), &cart)
            .err()
            .expect("a placeholder is not the BIOS");
        assert!(refusal.problem.summary.contains("not a known dump"));
    }

    #[test]
    fn an_image_with_no_pocket_header_asks_for_a_system_choice() {
        let scratch = Scratch::new("ngp-header");
        let cart = scratch.0.join("homebrew.ngp");
        let mut bytes = pocket_image(0x10);
        bytes[..28].fill(0);
        fs::write(&cart, &bytes).unwrap();
        let mut config = Config::default();
        let refusal = stage(&config, &scratch.0.join("config"), &cart)
            .err()
            .expect("the header is not recognised");
        assert!(refusal.choose_system);
        // Choosing the system admits the unlicensed header and moves on to the BIOS.
        config
            .game_options
            .entry(crate::game_key(&bytes))
            .or_default()
            .insert(top_runtime::content::CARTRIDGE_SYSTEM.into(), "ngpc".into());
        let refusal = stage(&config, &scratch.0.join("config"), &cart)
            .err()
            .expect("the BIOS is missing");
        assert!(refusal.problem.firmware, "{:?}", refusal.problem);
    }

    #[test]
    fn a_recording_starts_only_through_the_explicit_tape_path() {
        let scratch = Scratch::new("a26-wav");
        let tape = scratch.0.join("tape.wav");
        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&36_u32.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        fs::write(&tape, &wav).unwrap();

        // The library path and Open game refuse the recording and point at Open tape.
        let refusal = stage(&Config::default(), &scratch.0.join("config"), &tape)
            .err()
            .expect("a recording is not a cartridge");
        assert!(
            refusal.problem.summary.contains("Open tape"),
            "{:?}",
            refusal.problem
        );

        // The tape path asks for the BIOS before it reads the recording.
        let folders = crate::folders::Folders::legacy(scratch.0.join("config"));
        let refusal = a2600::stage_tape(&Config::default(), &folders, &Source::file(&tape))
            .err()
            .expect("the BIOS is missing");
        assert!(refusal.problem.firmware, "{:?}", refusal.problem);
    }

    #[test]
    fn a_chosen_scheme_that_does_not_fit_the_image_is_refused() {
        let scratch = Scratch::new("a26-fit");
        let cart = scratch.0.join("game.a26");
        let bytes = vec![0xea; 4096];
        fs::write(&cart, &bytes).unwrap();
        let mut config = Config::default();
        config
            .game_boards
            .insert(crate::game_key(&bytes), "F4".into());

        let refusal = stage(&config, &scratch.0.join("config"), &cart)
            .err()
            .expect("F4 needs 32 KiB");
        assert!(refusal.choose_system);
        assert!(refusal.problem.summary.contains("does not fit"));
    }

    /// The review's case (reference 341): a second cartridge with valid SRAM
    /// metadata and a one-byte save. Its refusal must come before the
    /// running game is touched, and leave that game as it was.
    #[test]
    fn a_refused_save_leaves_the_running_game_alone() {
        let scratch = Scratch::new("save");
        let root = scratch.0.join("config");
        let config = Config::default();
        let first = scratch.0.join("first.bin");
        fs::write(&first, with_sram(synthetic_cartridge(), b'A')).unwrap();
        let second = scratch.0.join("second.bin");
        let second_rom = with_sram(synthetic_cartridge(), b'B');
        fs::write(&second, &second_rom).unwrap();
        let second_save = root.join("games").join(game_key(&second_rom));
        fs::create_dir_all(&second_save).unwrap();
        fs::write(second_save.join("save.ram"), [0]).unwrap();

        let running = stage(&config, &root, &first).unwrap();
        let mut game = running
            .spawn(MonotonicClock::default(), RuntimeOptions::default())
            .unwrap();
        // A whole field, so the state has a settled cut to save.
        command(&mut game, Command::RunField);
        let before = state(&mut game);
        let cut = game.runtime.status().cut;
        let refusal = stage(&config, &root, &second)
            .err()
            .expect("a one-byte save is refused");
        assert_eq!(refusal.problem.detail, "MdLoadError::Cartridge(SaveLength)");
        assert_eq!(refusal.key, Some(game_key(&second_rom)));
        // The first game still answers, in the same state.
        assert_eq!(state(&mut game), before);
        assert_eq!(game.runtime.status().cut, cut);
        game.runtime.shutdown().unwrap();
    }
}

#[cfg(test)]
pub(crate) mod no_disc_tests {
    use super::*;

    pub(crate) fn stand_in() -> Vec<u8> {
        let mut bytes = vec![0; top_core::CD_BIOS_LEN];
        bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        bytes[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
        bytes[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
        bytes
    }

    pub(crate) fn writing_stand_in() -> Vec<u8> {
        battery_writer(false)
    }

    pub(crate) fn battery_writer(with_cart: bool) -> Vec<u8> {
        let mut bytes = stand_in();
        let mut words = Vec::new();
        let mut write = |address: u32, value| {
            words.extend([
                0x33fc,
                value,
                u16::try_from(address >> 16).unwrap(),
                u16::try_from(address & 0xffff).unwrap(),
            ]);
        };
        if with_cart {
            write(0x70_0000, 1);
            write(0x60_0000, 0xa5);
        }
        for (address, value) in [
            (0x02_0000, 7),
            (0x02_0002, 0xfff0),
            (0x02_0004, 0),
            (0x02_0006, 0x80),
        ] {
            write(address, value);
        }
        // Authored Sub: MOVE.B #$5A,$FE0001; STOP #$2700.
        for (index, word) in [0x13fc, 0x5a, 0x00fe, 1, 0x4e72, 0x2700]
            .into_iter()
            .enumerate()
        {
            write(0x02_0080 + 2 * u32::try_from(index).unwrap(), word);
        }
        words.extend([0x13fc, 1, 0x00a1, 0x2001, 0x60fe]); // Release Sub reset and bus request.
        for (dst, word) in bytes[0x200..].as_chunks_mut::<2>().0.iter_mut().zip(words) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
        bytes
    }

    pub(crate) fn x32cd_bios(config: &mut Config, dir: &Path) {
        use top_runtime::firmware::Slot;

        let path = dir.join("cd-firmware");
        fs::write(&path, writing_stand_in()).unwrap();
        crate::bios::set_path(config, Slot::CdUsa.key(), path.to_str());
        // Authored cartridge 32X test firmware already recognized by the normal catalog.
        // Combined C2 test firmware uses a separate, opt-in loader.
        let bios = mars_fixture::firmware();
        for (slot, bytes) in [
            (Slot::Mars68k, bios.overlay.as_slice()),
            (Slot::MarsMaster, bios.master.as_slice()),
            (Slot::MarsSlave, bios.slave.as_slice()),
        ] {
            fs::write(dir.join(slot.key()), bytes).unwrap();
        }
        crate::bios::set_path(config, crate::bios::FOLDER, dir.to_str());
    }

    #[test]
    fn sega_32x_cd_launches_cue_bin_and_playlist_with_the_same_firmware_rules() {
        use crate::disc_target::{Member, tests::cue};
        use crate::load_error::{ProblemKind, X32CdFirmwareProblem};
        use top_runtime::firmware::Slot;
        use top_ui::game_list::DiscTargetChoice;

        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let (ordinary, _) = cue(dir.path(), "Ordinary", false);
        let (enhanced, bin) = cue(dir.path(), "Enhanced", true);
        let playlist = dir.path().join("Set.m3u");
        fs::write(&playlist, "Ordinary.cue\nEnhanced.bin\n").unwrap();
        let mut config = Config::default();
        for path in [&enhanced, &bin, &playlist] {
            let problem = stage_game(&config, &folders, &Source::file(path), None)
                .err()
                .unwrap()
                .problem;
            assert_eq!(
                problem.kind,
                ProblemKind::X32CdFirmware(X32CdFirmwareProblem::Missing(Slot::CdUsa))
            );
            assert!(problem.summary.contains("Settings → BIOS"));
            assert!(!problem.mega_cd_retry);
        }

        x32cd_bios(&mut config, dir.path());
        let overlay = dir.path().join(Slot::Mars68k.key());
        let original = fs::read(&overlay).unwrap();
        let mut c2_overlay = [0; 256];
        // Authored vectors from testroms/32xcd/firmware/x32-vectors.s.
        for vector in c2_overlay.as_chunks_mut::<4>().0 {
            *vector = 0xff_2000_u32.to_be_bytes();
        }
        c2_overlay[..4].copy_from_slice(&0xff_fffc_u32.to_be_bytes());
        fs::write(&overlay, c2_overlay).unwrap();
        let folder = top_runtime::firmware::Folder::scan(dir.path()).unwrap();
        assert!(
            folder
                .x32cd_firmware_with_c2_doubles(top_core::Board::EARLY_NTSC, |slot| {
                    crate::bios::path(&config, slot.key()).map(Path::to_owned)
                })
                .is_ok()
        );
        let problem = stage_game(&config, &folders, &Source::file(&enhanced), None)
            .err()
            .unwrap()
            .problem;
        assert_eq!(
            problem.kind,
            ProblemKind::X32CdFirmware(X32CdFirmwareProblem::InvalidDump(Slot::Mars68k))
        );
        assert!(problem.mega_cd_retry);
        let bram = folders
            .path(top_ui::settings::DataFolder::Saves, &config)
            .join("mega-cd-usa.brm");
        fs::create_dir_all(bram.parent().unwrap()).unwrap();
        fs::write(&bram, [0]).unwrap();
        assert!(
            !stage_game(&config, &folders, &Source::file(&enhanced), None)
                .err()
                .unwrap()
                .problem
                .mega_cd_retry
        );
        fs::remove_file(bram).unwrap();
        fs::write(&overlay, original).unwrap();

        let mut single_key = None;
        for (path, count) in [(&enhanced, 1), (&bin, 1), (&playlist, 2)] {
            let staged = stage_game(&config, &folders, &Source::file(path), None).unwrap();
            assert!(staged.is_x32cd());
            assert!(staged.board.full.contains("Disc acceptance unverified"));
            assert!(staged.board.full.starts_with("32X CD · USA"));
            assert_eq!(staged.diagnostic_media(None).region.as_deref(), Some("USA"));
            assert_eq!(staged.sega_cd().unwrap().disc_titles().len(), count);
            assert_eq!(staged.disc_targets.len(), count);
            if path == &enhanced {
                single_key = Some(staged.key);
            } else if path == &bin {
                assert_eq!(Some(staged.key), single_key);
            }
        }
        Member::new(&fs::canonicalize(&enhanced).unwrap(), None)
            .set_choice(&mut config, DiscTargetChoice::MegaCd);
        for path in [&enhanced, &bin, &playlist] {
            let staged = stage_game(&config, &folders, &Source::file(path), None).unwrap();
            assert!(!staged.is_x32cd());
            assert!(staged.sega_cd().is_some());
        }
        Member::new(&fs::canonicalize(&ordinary).unwrap(), None)
            .set_choice(&mut config, DiscTargetChoice::X32Cd);
        assert!(
            stage_game(&config, &folders, &Source::file(&ordinary), None)
                .unwrap()
                .is_x32cd()
        );
    }

    #[test]
    fn x32cd_desktop_defaults_to_exact_and_rejects_legacy_play() {
        use top_host_api::ExecutionProfile::{Exact, Fast};
        use top_ui::game_list::System::X32Cd;

        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let (cue, _) = crate::disc_target::tests::cue(dir.path(), "Enhanced", true);
        let source = Source::file(cue);
        let mut config = Config::default();
        x32cd_bios(&mut config, dir.path());

        config.language = "en-US".into();
        let fresh = stage_game(&config, &folders, &source, None).unwrap();
        assert!(!fresh.x32cd_play());
        assert!(fresh.board.full.contains("Accurate"));
        assert!(fresh.files.slots[0].parent().unwrap().ends_with("exact"));
        config.language = "es".into();
        config
            .game_options
            .entry(fresh.key)
            .or_default()
            .insert(top_session::X32CD_PROFILE_KEY.into(), "play".into());
        let exact = stage_game(&config, &folders, &source, None).unwrap();
        assert!(!exact.x32cd_play());
        assert!(exact.board.full.contains("Preciso"));
        assert_eq!(exact.staged_profile(), Some(Exact));
        assert!(config.set_launch_profile(X32Cd, Some(&exact.key), Fast, Some(Fast)));
        config.language = "ja".into();
        let locale = top_i18n::LocaleSnapshot::for_tag("ja");
        let fast = stage_game(&config, &folders, &source, None).unwrap();
        assert_eq!(fast.staged_profile(), Some(Fast));
        assert!(fast.board.full.contains(&locale.t("execution-fast")));
        assert_eq!(fast.files.save, exact.files.save);
        assert_ne!(fast.files.slots, exact.files.slots);
        assert_eq!(
            mars_library_slots(&folders, &config, &exact.key).unwrap(),
            fast.files.slots
        );
        assert!(
            fast.files.slots[0]
                .parent()
                .unwrap()
                .ends_with("32xcd-play")
        );
        config.options.insert("md_strict_video".into(), "on".into());
        let refusal = stage_game(&config, &folders, &source, None).err().unwrap();
        assert_eq!(
            refusal.problem.message_in(&locale),
            locale.t("execution-strict-video-requires-exact")
        );
        let Launch::X32Cd(launch) = exact.launch else {
            panic!("expected 32X CD media");
        };
        let mut session = launch.media.session(None).unwrap();
        assert_eq!(
            top_host_api::CoreSession::probe(&mut session)
                .unwrap()
                .cpus()
                .len(),
            5
        );
    }

    #[test]
    fn x32cd_discs_share_one_pcb_slot_and_prevent_clearing_it_while_mounted() {
        use crate::disc_target::Member;
        use top_core::{PcbCapacity, PcbSlot};
        use top_runtime::{MonotonicClock, x32cd::erase_pcb_slot};

        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let mut config = Config::default();
        x32cd_bios(&mut config, dir.path());
        let slot = PcbSlot::new(4).unwrap();
        let capacity = PcbCapacity::Mib16;
        let (first, _) = crate::disc_target::tests::cue(dir.path(), "First game", true);
        let (second, second_bin) = crate::disc_target::tests::cue(dir.path(), "Second game", true);
        let mut second_sector = fs::read(&second_bin).unwrap();
        second_sector[0x210] = 2;
        fs::write(second_bin, second_sector).unwrap();
        for (disc, protect) in [(&first, false), (&second, true)] {
            Member::new(&fs::canonicalize(disc).unwrap(), None).set_pcb(
                &mut config,
                Some(slot),
                protect,
            );
        }
        let one = stage_game(&config, &folders, &Source::file(&first), None).unwrap();
        let two = stage_game(&config, &folders, &Source::file(&second), None).unwrap();
        assert_ne!(one.key, two.key);
        assert!(
            two.board
                .full
                .contains("Battery 4 · Emulator-only · Write protected")
        );
        let battery = one.pcb_path().unwrap();
        assert_eq!(two.pcb_path(), Some(battery));
        assert_ne!(one.files.save, battery);
        assert_eq!(battery.file_name().unwrap(), "RAM Cart 16 MB-4.ram");
        let saves = battery.parent().unwrap();

        erase_pcb_slot(saves, capacity, slot, false).unwrap();
        assert!(erase_pcb_slot(saves, capacity, slot, false).is_err());
        let prefix = [0x12, 0x34, 0x56];
        fs::write(battery, prefix).unwrap();
        for staged in [&one, &two] {
            let game = staged
                .spawn(MonotonicClock::default(), RuntimeOptions::default())
                .unwrap();
            assert!(erase_pcb_slot(saves, capacity, slot, true).is_err());
            game.runtime.commit_save().unwrap().recv().unwrap().unwrap();
            game.runtime.shutdown().unwrap();
            let bytes = fs::read(battery).unwrap();
            assert_eq!(bytes.len(), capacity.len_bytes());
            assert_eq!(&bytes[..prefix.len()], &prefix);
            assert!(bytes[prefix.len()..].iter().all(|&b| b == 0xff));
        }
        assert!(!one.files.save.exists());
        erase_pcb_slot(saves, capacity, slot, true).unwrap();
        assert!(fs::read(battery).unwrap().iter().all(|&b| b == 0xff));
    }

    #[test]
    fn x32cd_desktop_exact_flushes_shared_bram_and_retries_a_failed_write() {
        use top_runtime::{Command, MonotonicClock};

        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let (disc, _) = crate::disc_target::tests::cue(dir.path(), "Enhanced", true);
        let mut config = Config::default();
        x32cd_bios(&mut config, dir.path());
        let staged = stage_game(&config, &folders, &Source::file(&disc), None).unwrap();
        let path = &staged.files.save;
        assert_eq!(
            path,
            &stage_no_disc(&config, &folders, None, None)
                .unwrap()
                .files
                .save
        );
        assert_eq!(path.file_name().unwrap(), "mega-cd-usa.brm");
        assert!(!path.exists());
        let mut game = staged
            .spawn(MonotonicClock::default(), RuntimeOptions::default())
            .unwrap();
        let cart = path.with_file_name("backup-cart.srm");
        fs::write(&cart, [0x73; 8192]).unwrap();
        game.runtime.hold().unwrap().recv().unwrap().unwrap();
        assert!(!path.exists());

        // Directory in place of the regional file makes the first flush fail.
        fs::create_dir(path).unwrap();
        tests::command(&mut game, Command::RunField);
        assert!(game.runtime.status().cut.edge > 0);
        assert!(matches!(
            tests::command(&mut game, Command::NativeCapture),
            top_runtime::Reply::NativeCapture(Some(_))
        ));
        assert!(game.runtime.hold().unwrap().recv().unwrap().is_err());
        fs::remove_dir(path).unwrap();
        game.runtime.hold().unwrap().recv().unwrap().unwrap();
        game.runtime.shutdown().unwrap();

        let bytes = fs::read(path).unwrap();
        assert_eq!(bytes.len(), 8192);
        assert_eq!(bytes[0], 0x5a);
        assert_eq!(fs::read(cart).unwrap(), [0x73; 8192]);
        let cd = stage_no_disc(&config, &folders, None, None).unwrap();
        let ordinary = cd.no_disc().unwrap().session(Some(&bytes)).unwrap();
        assert_eq!(ordinary.export_cd_bram(), bytes);

        let cd_bios = dir.path().join("cd-firmware");
        crate::bios::set_path(&mut config, "mega_cd_europe", cd_bios.to_str());
        config.options.insert("md_region".into(), "europe".into());
        let europe = stage_game(&config, &folders, &Source::file(&disc), None).unwrap();
        assert_eq!(europe.files.save, path.with_file_name("mega-cd-europe.brm"));
        assert!(!europe.files.save.exists());

        config.options.insert("md_board".into(), "domestic".into());
        let refusal = stage_game(&config, &folders, &Source::file(&disc), None)
            .err()
            .unwrap();
        assert_eq!(
            refusal.problem.kind,
            crate::load_error::ProblemKind::X32CdFirmware(
                crate::load_error::X32CdFirmwareProblem::UnsupportedBoard
            ),
        );
        assert!(refusal.problem.summary.contains("Match the region"));
        assert!(!refusal.problem.mega_cd_retry);
        config.options.remove("md_region");
        crate::bios::set_path(&mut config, "mega_cd_japan", cd_bios.to_str());
        let japan = stage_game(&config, &folders, &Source::file(&disc), None).unwrap();
        assert_eq!(japan.files.save, path.with_file_name("mega-cd-japan.brm"));
        assert!(!japan.files.save.exists());

        config.options.remove("md_board");
        fs::write(path, [0; 7]).unwrap();
        let refusal = stage_game(&config, &folders, &Source::file(&disc), None)
            .err()
            .unwrap();
        assert!(refusal.problem.summary.contains("is 7 bytes"));
        assert!(refusal.problem.summary.contains("8,192 bytes"));
    }

    /// A game with nothing set runs on the console it declares.
    #[test]
    fn games_choose_their_own_region_until_the_user_does() {
        use top_session::CdRegion;

        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let mut config = Config::default();
        let bios = dir.path().join("authored.bin");
        fs::write(&bios, stand_in()).unwrap();
        for region in [CdRegion::Japan, CdRegion::Europe] {
            let key = top_runtime::firmware::Slot::for_cd(region).key();
            crate::bios::set_path(&mut config, key, bios.to_str());
        }

        let cart = |territory: u8| {
            let path = dir.path().join(format!("{}.md", char::from(territory)));
            let mut bytes = crate::load_error::tests::synthetic_cartridge();
            bytes[0x1f0] = territory;
            fs::write(&path, bytes).unwrap();
            Source::file(&path)
        };
        for (territory, region, overseas, pal) in [
            (b'J', CdRegion::Japan, false, false),
            (b'U', CdRegion::Usa, true, false),
            (b'E', CdRegion::Europe, true, true),
        ] {
            let staged = stage_game(&config, &folders, &cart(territory), None).unwrap();
            assert_eq!(staged.automatic_region(), Some(region));
            let board = staged.md().unwrap().settings.load_board();
            assert_eq!((board.overseas, board.pal), (overseas, pal));
        }

        let disc = |territory: u8| {
            let title = format!("Disc {}", char::from(territory));
            let (cue, bin) = crate::disc_target::tests::cue(dir.path(), &title, false);
            let mut sector = fs::read(&bin).unwrap();
            sector[0x10 + 0x1f0] = territory;
            fs::write(bin, sector).unwrap();
            Source::file(&cue)
        };
        let save = |config: &Config, disc: &Source| {
            let staged = stage_game(config, &folders, disc, None).unwrap();
            let name = staged.files.save.file_name().unwrap();
            name.to_str().unwrap().to_owned()
        };
        let (japanese, european) = (disc(b'J'), disc(b'E'));
        assert_eq!(save(&config, &japanese), "mega-cd-japan.brm");
        assert_eq!(save(&config, &european), "mega-cd-europe.brm");

        // This game's choice wins, and it survives the change of machine.
        let staged = stage_game(&config, &folders, &european, None).unwrap();
        let machine = staged.machine_key.clone().unwrap();
        assert_ne!(machine, staged.key);
        config
            .game_options
            .entry(machine.clone())
            .or_default()
            .insert("md_region".into(), "japan".into());
        let forced = stage_game(&config, &folders, &european, None).unwrap();
        assert_eq!(forced.machine_key, Some(machine.clone()));
        assert_eq!(forced.automatic_region(), Some(CdRegion::Europe));
        assert_eq!(save(&config, &european), "mega-cd-japan.brm");
        assert_eq!(save(&config, &japanese), "mega-cd-japan.brm");

        // A disc never runs on another region because of a missing BIOS.
        config
            .game_options
            .get_mut(&machine)
            .unwrap()
            .insert("md_region".into(), "usa".into());
        let refusal = stage_game(&config, &folders, &european, None)
            .err()
            .unwrap();
        assert!(refusal.problem.summary.contains("USA"));
        config.game_options.clear();
        crate::bios::set_path(&mut config, "mega_cd_europe", None);
        let refusal = stage_game(&config, &folders, &european, None)
            .err()
            .unwrap();
        assert!(refusal.problem.summary.contains("Europe"));
    }

    /// A cartridge with the CD unit runs whole on a region that has a BIOS.
    #[test]
    fn an_attached_cd_unit_moves_only_the_automatic_region() {
        use top_session::CdRegion;

        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let mut config = Config::default();
        let bios = dir.path().join("authored.bin");
        fs::write(&bios, stand_in()).unwrap();
        crate::bios::set_path(&mut config, "mega_cd_japan", bios.to_str());
        let mut bytes = crate::load_error::tests::synthetic_cartridge();
        bytes[0x1f0] = b'E';
        let path = dir.path().join("Europe.md");
        fs::write(&path, &bytes).unwrap();
        let region = |config: &Config| {
            let mut staged = stage_game(config, &folders, &Source::file(&path), None).unwrap();
            assert_eq!(staged.md().unwrap().settings.region(), CdRegion::Europe);
            staged.fit_attached_cd();
            staged.md().unwrap().settings.region()
        };
        assert_eq!(region(&config), CdRegion::Japan);
        crate::bios::set_path(&mut config, "mega_cd_usa", bios.to_str());
        assert_eq!(region(&config), CdRegion::Usa);
        config.options.insert("md_region".into(), "europe".into());
        assert_eq!(region(&config), CdRegion::Europe);
        config.options.clear();
        crate::bios::set_path(&mut config, "mega_cd_europe", bios.to_str());
        assert_eq!(region(&config), CdRegion::Europe);

        // An export board cannot be a Japanese console, so its BIOS is no way out.
        crate::bios::set_path(&mut config, "mega_cd_usa", None);
        config.options.insert("md_board".into(), "export".into());
        bytes[0x1f0] = b'J';
        fs::write(&path, &bytes).unwrap();
        let mut staged = stage_game(&config, &folders, &Source::file(&path), None).unwrap();
        staged.fit_attached_cd();
        let settings = &staged.md().unwrap().settings;
        assert_eq!(settings.cd_region(), Some(CdRegion::Europe));
    }

    #[test]
    fn disc_boot_refusals_keep_bios_bram_import_and_playlist_context() {
        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let disc = dir.path().join("Game.cue");
        let mut data = [0; 2048];
        data[..14].copy_from_slice(b"SEGADISCSYSTEM");
        fs::write(dir.path().join("Game.bin"), data).unwrap();
        fs::write(
            &disc,
            "FILE \"Game.bin\" BINARY\n TRACK 01 MODE1/2048\n INDEX 01 00:00:00\n",
        )
        .unwrap();
        let source = Source::file(&disc);
        let mut config = Config::default();
        let refusal = stage_game(&config, &folders, &source, None).err().unwrap();
        assert!(refusal.problem.summary.contains("Settings → BIOS"));
        let bios = dir.path().join("authored.bin");
        crate::bios::set_path(&mut config, "mega_cd_usa", bios.to_str());
        let refusal = stage_game(&config, &folders, &source, None).err().unwrap();
        assert!(refusal.problem.summary.contains("Settings → BIOS"));
        fs::write(&bios, stand_in()).unwrap();
        let staged = stage_no_disc(&config, &folders, None, None).unwrap();
        fs::create_dir_all(staged.files.save.parent().unwrap()).unwrap();
        fs::write(&staged.files.save, [0; 7]).unwrap();
        let refusal = stage_game(&config, &folders, &source, None).err().unwrap();
        assert!(refusal.problem.summary.contains("backup RAM"));
        assert!(!refusal.problem.summary.contains("Settings → BIOS"));
        fs::remove_file(&staged.files.save).unwrap();
        fs::write(&disc, "not a CUE").unwrap();
        let refusal = stage_game(&config, &folders, &source, None).err().unwrap();
        assert_eq!(refusal.problem.detail, "Disc import");
        assert!(!refusal.problem.summary.contains("Settings → BIOS"));
        let playlist = dir.path().join("Game.m3u");
        fs::write(&playlist, "Game.cue\nGame.cue\n").unwrap();
        let refusal = stage_game(&config, &folders, &Source::file(&playlist), None)
            .err()
            .unwrap();
        assert!(
            refusal
                .problem
                .summary
                .contains("Duplicate disc playlist member")
        );
    }

    /// Two images of one region: both listed, and the disc starts with the
    /// one chosen for all games or for itself.
    #[test]
    #[allow(clippy::too_many_lines)] // One configuration walks every kind of choice.
    fn a_disc_starts_with_the_bios_chosen_from_two_of_its_region() {
        use top_runtime::firmware::Slot;

        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let bios = folders.default_bios();
        fs::create_dir_all(&bios).unwrap();
        let first = stand_in();
        let mut second = stand_in();
        *second.last_mut().unwrap() = 1;
        fs::write(bios.join("first.bin"), &first).unwrap();
        fs::write(bios.join("second.bin"), &second).unwrap();
        let sha1 = |name: &str| Slot::CdUsa.inspect(&bios.join(name)).unwrap().sha1;
        let (first, second) = (sha1("first.bin"), sha1("second.bin"));

        for enhanced in [false, true] {
            let (cue, _) = crate::disc_target::tests::cue(dir.path(), "Game", enhanced);
            let source = Source::file(&cue);
            let mut config = Config::default();
            if enhanced {
                x32cd_bios(&mut config, dir.path());
                for name in ["first.bin", "second.bin"] {
                    fs::copy(bios.join(name), dir.path().join(name)).unwrap();
                }
                config.bios.remove(Slot::CdUsa.key());
            }
            // The image the disc starts with, or the reason it does not.
            let launch = |config: &Config| {
                let staged = stage_game(config, &folders, &source, None)
                    .map_err(|refusal| refusal.problem.summary)?;
                Ok::<_, String>(staged.sega_cd().unwrap().status())
            };
            let console = sega_disc_console(&config, &folders, &source).unwrap();
            let settings_key = console.settings_key().to_owned();
            let desktop = crate::shading::DesktopOptions::default();
            let row = |config: &Config| {
                let page = crate::bios::Settings::new(config, bios.clone()).page;
                let console = sega_disc_console(config, &folders, &source).unwrap();
                assert_eq!(console.settings_key(), settings_key);
                crate::bios::cd_option(config, &page, &console, desktop.region_option()).unwrap()
            };

            // Unverified images are listed as such, and never automatic.
            let listed = row(&config);
            assert_eq!(listed.key, "mega_cd_usa");
            assert_eq!(listed.default, "auto");
            assert!(listed.takes_effect_on_load);
            let mut keys: Vec<_> = listed.values.iter().map(|value| &*value.key).collect();
            assert_eq!(keys.remove(0), "auto");
            assert!(keys.contains(&&*first) && keys.contains(&&*second));
            let label = &listed
                .values
                .iter()
                .find(|value| value.key == second)
                .unwrap()
                .label;
            assert!(
                label.contains("Unverified") && label.contains("second.bin"),
                "{label}"
            );
            assert!(launch(&config).is_err());

            let folder = if enhanced { dir.path() } else { bios.as_path() };
            crate::bios::set_path(
                &mut config,
                Slot::CdUsa.key(),
                folder.join("second.bin").to_str(),
            );
            assert_eq!(row(&config).default, second);
            let status = launch(&config).unwrap();
            assert!(status.contains(&second[..8]), "{status}");

            let choose = |config: &mut Config, value: &str| {
                config
                    .game_options
                    .entry(settings_key.clone())
                    .or_default()
                    .insert(Slot::CdUsa.key().into(), value.into());
            };
            choose(&mut config, &first);
            let status = launch(&config).unwrap();
            assert!(status.contains(&first[..8]), "{status}");
            choose(&mut config, "auto");
            assert!(launch(&config).is_err());

            // A choice that is gone is refused by name, not replaced.
            let gone = "0123456789abcdef0123456789abcdef01234567";
            choose(&mut config, gone);
            let refusal = launch(&config).unwrap_err();
            assert!(refusal.contains("01234567"), "{refusal}");
            let missing = row(&config).values.pop().unwrap();
            assert_eq!(missing.key, gone);
            assert!(missing.label.contains("Missing"), "{}", missing.label);

            // A file for all games that is gone is shown as the reason, not
            // as the automatic choice.
            let mut broken = config.clone();
            broken.game_options.remove(&settings_key);
            crate::bios::set_path(&mut broken, Slot::CdUsa.key(), Some("gone.bin"));
            assert!(launch(&broken).is_err());
            let shown = row(&broken);
            let value = shown
                .values
                .iter()
                .find(|value| value.key == shown.default)
                .unwrap();
            assert!(value.label.contains("gone.bin"), "{}", value.label);
            choose(&mut broken, &shown.default);
            assert!(launch(&broken).is_err());

            // Another region does not see the choice.
            config
                .game_options
                .get_mut(&settings_key)
                .unwrap()
                .insert("md_region".into(), "europe".into());
            assert!(launch(&config).unwrap_err().contains("Europe"));
        }
    }

    #[test]
    fn no_disc_preflight_status_region_names_and_wrong_length() {
        let dir = tempfile::tempdir().unwrap();
        let folders = crate::folders::Folders::legacy(dir.path().into());
        let bios = dir.path().join("authored.bin");
        fs::write(&bios, stand_in()).unwrap();
        let mut config = Config::default();
        assert!(
            no_disc_media(Some(&config), None, None, None, None, false)
                .err()
                .unwrap()
                .to_string()
                .contains("Choose Mega CD BIOS")
        );
        crate::bios::set_path(&mut config, crate::bios::FOLDER, dir.path().to_str());
        assert_eq!(
            no_disc_media(Some(&config), None, None, None, None, false)
                .err()
                .unwrap()
                .to_string(),
            "Choose Mega CD BIOS · USA in Settings → BIOS."
        );
        for (region, name) in [
            (top_session::CdRegion::Usa, "usa"),
            (top_session::CdRegion::Europe, "europe"),
            (top_session::CdRegion::Japan, "japan"),
        ] {
            crate::bios::set_path(
                &mut config,
                top_runtime::firmware::Slot::for_cd(region).key(),
                bios.to_str(),
            );
            let staged = stage_no_disc(&config, &folders, Some(region), None).unwrap();
            assert_eq!(
                staged.files.save,
                dir.path().join(format!("Saves/mega-cd-{name}.brm"))
            );
            assert_eq!(
                staged.files.slots[0],
                dir.path()
                    .join(format!("States/mega-cd-{name}-nodisc.slot1.state"))
            );
            let media = staged.no_disc().unwrap();
            assert_eq!(media.region(), region);
            assert!(media.status().contains("No disc · Unrecognized BIOS"));
            assert!(
                media
                    .launch_line()
                    .contains("Unknown, Candidate) profile=mcd-cd-boot-nonstrict-v15")
            );
            assert!(!staged.files.save.exists());
        }
        fs::create_dir(dir.path().join("Saves")).unwrap();
        let bram = dir.path().join("Saves/mega-cd-usa.brm");
        fs::write(&bram, [0; 7]).unwrap();
        let error = stage_no_disc(&config, &folders, None, None)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("is 7 bytes") && error.contains("8,192 bytes"));
        assert_eq!(fs::read(bram).unwrap(), [0; 7]);
    }
}

#[cfg(test)]
#[test]
fn raw_bin_disc_routing_preserves_a_cartridge_with_an_msu_companion() {
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("Game.bin");
    fs::write(
        bin.with_extension("cue"),
        "FILE \"Game.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
    )
    .unwrap();
    let mut bytes = vec![0; 2352];
    bytes[0x100..0x104].copy_from_slice(b"SEGA");
    fs::write(&bin, &bytes).unwrap();
    assert!(!disc_launch_path(&bin));
    bytes[0x100..0x104].fill(0);
    fs::write(&bin, &bytes).unwrap();
    assert!(disc_launch_path(&bin));
    assert!(disc_launch_path(&bin.with_extension("cue")));
}

#[cfg(test)]
#[test]
fn data_track_bins_route_to_disc_boot_despite_the_md_header() {
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("Game.bin");
    for (size, offset, mode) in [(2048, 0, "MODE1/2048"), (2352, 0x10, "MODE1/2352")] {
        let mut bytes = vec![0; size];
        bytes[offset..offset + 14].copy_from_slice(b"SEGADISCSYSTEM");
        bytes[0x100..0x10f].copy_from_slice(b"SEGA MEGA DRIVE");
        fs::write(&bin, &bytes).unwrap();
        fs::write(
            bin.with_extension("cue"),
            format!("FILE \"Game.bin\" BINARY\n TRACK 01 {mode}\n INDEX 01 00:00:00\n"),
        )
        .unwrap();
        assert!(disc_launch_path(&bin));
        bytes[offset..offset + 14].fill(0);
        fs::write(&bin, &bytes).unwrap();
        assert!(disc_launch_path(&bin)); // CUE type alone settles it.
    }
}
