// SPDX-License-Identifier: MPL-2.0
use std::{fmt, fs, io::Read};

use sha1::{Digest, Sha1};
use top_content::firmware::ngcd::{
    self as firmware, Cause, Request, Revision, Role, Selection, Strap,
};
use top_content::{
    DiscCandidates, DiscError, DiscFamily, DiscIdentification, ImportOptions, ResidentDisc,
    StreamOptions,
};
use top_core::ngcd::{
    Board, CdSpeed, Firmware, Input, NgcdOptions, Profile, ProtectionMode, Region, SPEED_ALLOWLIST,
    is_speed_available, is_speed_qualified, native_only_reason, qualified_speeds,
};
use top_host_api::{EnhancementClass, MediaControl, OptionDef, OptionValue};
use top_session::{
    NGCD_PROTECTION_OPTION_KEY, NGCD_SPEED_OPTION_KEY, NgcdSession, ngcd_card_filename,
    ngcd_protection_option, ngcd_speed_option,
};

use super::{Core, Environment, FileName, Path, PathBuf, Session, abi, core, options, ptr, slice};

pub(super) const ID: u32 = u32::from_be_bytes(*b"NGCD");
pub(super) const EXTENSIONS: &std::ffi::CStr = c"cue|chd|iso";
const SYSTEM: &str = "top_ngcd_system";
const BOARD: &str = "top_ngcd_board";
const BIOS: &str = "top_ngcd_bios";
const REGION: &str = "top_ngcd_region";
const UNIVERSE_CDZ_HINT: &str = "Universe BIOS CD on CDZ defaults to TOPLOAD on a blank card. Once per card, in the CD player press Select, set SYSTEM to CDZ, and press C to save.";

const fn needs_universe_cdz_hint(board: Board, revision: Option<Revision>) -> bool {
    matches!(board, Board::Cdz)
        && matches!(revision, Some(Revision::Universe32 | Revision::Universe33))
}

const BOARDS: [(&str, &str, Board); 4] = [
    ("front", "Front loader", Board::Front),
    ("early-top", "Top loader (early)", Board::EarlyTop),
    ("late-top", "Top loader (late)", Board::LateTop),
    ("cdz", "CDZ", Board::Cdz),
];
const STRAPS: [(&str, &str, Strap); 4] = [
    ("japan", "Japan", Strap::Japan),
    ("usa", "USA", Strap::Usa),
    ("europe", "Europe", Strap::Europe),
    ("asia", "Asia (Europe strap)", Strap::AsiaAlias),
];

fn selected_board(environment: Environment) -> Option<Board> {
    options::variable(environment, BOARD)
        .as_deref()
        .and_then(board)
}

pub(super) struct MenuProfile {
    board: Option<Board>,
    request: Option<Request>,
    firmware: Option<(Board, [u8; 32])>,
}

impl MenuProfile {
    pub(super) const EMPTY: Self = Self {
        board: None,
        request: None,
        firmware: None,
    };

    pub(super) fn refresh(&mut self, environment: Environment) -> bool {
        let board = selected_board(environment);
        let requested = request(environment, None).ok();
        if self.board == board && self.request == requested {
            return false;
        }
        let firmware = requested
            .and_then(|request| load_firmware(environment, request).ok())
            .map(|(profile, firmware, _, _)| (profile.board, firmware.identity().system_sha256));
        let changed = self.board != board || self.firmware != firmware;
        *self = Self {
            board,
            request: requested,
            firmware,
        };
        changed
    }

    fn drive_options(&self) -> [OptionDef; 2] {
        let mut speed = if let Some((board, hash)) = self.firmware {
            ngcd_speed_option(
                Some(board),
                qualified_speeds(board, hash),
                native_only_reason(board, hash),
            )
        } else {
            let speeds = CdSpeed::ALL.into_iter().filter(|&speed| {
                !speed.is_enhanced()
                    || SPEED_ALLOWLIST.iter().any(|row| {
                        self.board.is_none_or(|board| board == row.board)
                            && is_speed_qualified(row.board, row.system_sha256, speed)
                    })
            });
            let mut option = ngcd_speed_option(self.board, speeds, None);
            option
                .description
                .push_str(" The BIOS is checked at load. Unavailable speeds fall back to Native.");
            option
        };
        let mut protection = ngcd_protection_option();
        speed.label = "Neo Geo CD speed".into();
        speed.category = None;
        protection.label = "Neo Geo CD copy protection".into();
        protection.category = None;
        [speed, protection]
    }
}

pub(super) fn definitions(menu: &MenuProfile) -> impl Iterator<Item = OptionDef> + use<> {
    let bios = [
        ("original", "Original"),
        ("unibios-3.3", "Universe BIOS 3.3"),
        ("unibios-3.2", "Universe BIOS 3.2 (CDZ)"),
        ("early-top-stock", "Early top original (late top override)"),
        ("smkdan", "SMKDan 0.07b (diagnostic)"),
        ("prototype", "Early top prototype (diagnostic)"),
    ]
    .into_iter()
    .filter(|(key, _)| match (*key, menu.board) {
        ("unibios-3.2", Some(board)) => board == Board::Cdz,
        ("early-top-stock", Some(board)) => matches!(board, Board::EarlyTop | Board::LateTop),
        ("smkdan", Some(board)) => board != Board::LateTop,
        ("prototype", Some(board)) => board == Board::EarlyTop,
        _ => true,
    })
    .collect();
    [
        (
            SYSTEM,
            "Disc system",
            vec![("auto", "Auto"), ("ngcd", "Neo Geo CD")],
        ),
        (
            BOARD,
            "Neo Geo CD model",
            std::iter::once(("auto", "Auto"))
                .chain(BOARDS.map(|(key, label, _)| (key, label)))
                .collect(),
        ),
        (BIOS, "Neo Geo CD BIOS", bios),
        (
            REGION,
            "Neo Geo CD region",
            std::iter::once(("auto", "Auto (Japan)"))
                .chain(STRAPS.map(|(key, label, _)| (key, label)))
                .collect(),
        ),
    ]
    .into_iter()
    .map(|(key, label, values)| OptionDef {
        key: key.into(),
        label: label.into(),
        description: String::new(),
        category: None,
        default: values[0].0.into(),
        values: values
            .into_iter()
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        takes_effect_on_load: true,
        // Non-stock BIOS choices (Universe, diagnostic overrides) are refused
        // under Hardcore (ADR-0022 §4).
        enhancement: Some(if key == BIOS {
            EnhancementClass::MachineAltering
        } else {
            EnhancementClass::Configuration
        }),
    })
    .chain(menu.drive_options())
}

fn board(value: &str) -> Option<Board> {
    BOARDS
        .iter()
        .find_map(|&(key, _, board)| (key == value).then_some(board))
}

fn strap(value: &str) -> Option<Strap> {
    STRAPS
        .iter()
        .find_map(|&(key, _, strap)| (key == value).then_some(strap))
}

const fn region(strap: Strap) -> Region {
    match strap {
        Strap::Auto | Strap::Japan => Region::Japan,
        Strap::Usa => Region::Usa,
        Strap::Europe | Strap::AsiaAlias => Region::Europe,
    }
}

fn request(environment: Environment, profile: Option<(Board, Strap)>) -> Result<Request, String> {
    let choice = |key| options::variable(environment, key);
    let mut board = match choice(BOARD).as_deref() {
        None | Some("auto") => None,
        Some(value) => Some(board(value).ok_or("Unknown Neo Geo CD model option.")?),
    };
    let mut strap = match choice(REGION).as_deref() {
        None | Some("auto") => Strap::Auto,
        Some(value) => strap(value).ok_or("Unknown Neo Geo CD region option.")?,
    };
    if let Some((model, pins)) = profile {
        if board.is_some_and(|board| board != model)
            || strap != Strap::Auto && region(strap) != region(pins)
        {
            return Err(
                "The Neo Geo CD console profile conflicts with the model or region option.".into(),
            );
        }
        board = Some(model);
        strap = pins;
    }
    let selection = match choice(BIOS).as_deref() {
        None | Some("original") => Selection::Stock,
        Some("unibios-3.3") => Selection::Revision(Revision::Universe33),
        Some("unibios-3.2") => Selection::Revision(Revision::Universe32),
        Some("early-top-stock") => Selection::Revision(Revision::EarlyTopStock),
        Some("prototype") => Selection::Revision(Revision::EarlyTopPrototype002),
        Some("smkdan") => Selection::Revision(match board {
            Some(Board::Front) => Revision::FrontDebug007b,
            Some(Board::Cdz) => Revision::CdzDebug007b,
            _ => Revision::EarlyTopDebug007b,
        }),
        Some(_) => return Err("Unknown Neo Geo CD BIOS option.".into()),
    };
    Ok(Request {
        board,
        strap,
        selection,
    })
}

struct Overrides([abi::ContentInfoOverride; 2]);
// SAFETY: immutable registration pointing only to a static C string.
unsafe impl Sync for Overrides {}
static OVERRIDES: Overrides = Overrides([
    abi::ContentInfoOverride {
        extensions: EXTENSIONS.as_ptr(),
        need_fullpath: true,
        persistent_data: false,
    },
    abi::ContentInfoOverride {
        extensions: ptr::null(),
        need_fullpath: false,
        persistent_data: false,
    },
]);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ContentDelivery {
    Legacy,
    Extended,
}

pub(super) fn register_content(environment: Environment) -> ContentDelivery {
    environment.call(abi::RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME, &mut true);
    if environment.publish(
        abi::RETRO_ENVIRONMENT_SET_CONTENT_INFO_OVERRIDE,
        &OVERRIDES.0,
    ) {
        ContentDelivery::Extended
    } else {
        ContentDelivery::Legacy
    }
}

#[derive(Default)]
pub(super) struct Content<'a> {
    pub(super) path: Option<PathBuf>,
    pub(super) extension: Option<String>,
    pub(super) bytes: &'a [u8],
}

impl<'a> Content<'a> {
    /// SAFETY: the frontend lends the entry and its pointed-to fields for 'a.
    unsafe fn read(game: &'a abi::GameInfo, ext: Option<&abi::GameInfoExt>) -> Self {
        // SAFETY: the frontend supplies nul-terminated paths and extension hints.
        let text = |ptr: *const std::ffi::c_char| {
            (!ptr.is_null())
                .then(|| {
                    unsafe { std::ffi::CStr::from_ptr(ptr) }
                        .to_string_lossy()
                        .into_owned()
                })
                .filter(|s| !s.is_empty())
        };
        let ordinary_path = text(game.path).map(PathBuf::from);
        let extension = ext.and_then(|info| text(info.ext)).or_else(|| {
            ordinary_path
                .as_deref()?
                .extension()?
                .to_str()
                .map(str::to_owned)
        });
        let path = if ext.is_some_and(|info| info.file_in_archive) {
            None
        } else {
            ext.and_then(|info| text(info.full_path))
                .map(PathBuf::from)
                .or(ordinary_path)
        };
        let (data, size) = ext
            .filter(|info| !info.data.is_null())
            .map_or((game.data, game.size), |info| (info.data, info.size));
        let bytes = if !data.is_null() && size > 0 && isize::try_from(size).is_ok() {
            // SAFETY: the frontend lends size readable bytes for the call.
            unsafe { slice::from_raw_parts(data.cast::<u8>(), size) }
        } else {
            &[]
        };
        Self {
            path,
            extension,
            bytes,
        }
    }

    fn format(&self) -> Option<&'static str> {
        let path = self.path.as_deref().unwrap_or_else(|| Path::new(""));
        let extension = self
            .extension
            .as_deref()
            .or_else(|| path.extension()?.to_str())
            .unwrap_or_default();
        if let Some(format) = ["cue", "chd", "iso"]
            .into_iter()
            .find(|ext| extension.eq_ignore_ascii_case(ext))
        {
            return Some(format);
        }
        let head = &self.bytes[..self.bytes.len().min(4096)];
        match top_content::classify_disc(path, head) {
            Some(top_content::DiscClass::Cue) => Some("cue"),
            Some(top_content::DiscClass::Chd) => Some("chd"),
            Some(top_content::DiscClass::Image) if head.starts_with(b"SEGADISCSYSTEM") => {
                Some("iso")
            }
            Some(top_content::DiscClass::Image) => Some("raw"),
            _ if self.bytes.get(16 * 2048 + 1..16 * 2048 + 6) == Some(b"CD001") => Some("iso"),
            _ => None,
        }
    }

    fn disc(&self, format: &str) -> Result<ResidentDisc, LoadError> {
        if format == "raw" {
            return Err(LoadError::RawBin);
        }
        if let Some(path) = self.path.as_deref().filter(|path| path.is_file())
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(format))
        {
            return top_content::stream_disc(
                path,
                &ImportOptions::new(),
                &StreamOptions::default(),
            )
            .map_err(LoadError::Import);
        }
        let cooked_signature = self.bytes.starts_with(b"SEGADISCSYSTEM")
            || self
                .bytes
                .starts_with(&[0x01, 0x5A, 0x5A, 0x5A, 0x5A, 0x5A, 0x01])
            || self.bytes.get(16 * 2048 + 1..16 * 2048 + 6) == Some(b"CD001");
        if format == "iso" && cooked_signature {
            return top_content::import_cooked_iso(self.bytes).map_err(LoadError::Import);
        }
        Err(LoadError::PathRequired(
            format.to_owned(),
            self.path.clone(),
        ))
    }
}

#[derive(Debug)]
enum LoadError {
    UnsupportedDiscFamily(DiscFamily),
    Import(DiscError),
    PathRequired(String, Option<PathBuf>),
    RawBin,
    AmbiguousDisc(DiscCandidates),
    UnidentifiedDisc,
    Setup(String),
}

fn ambiguous_disc_label(candidates: DiscCandidates) -> String {
    match candidates.as_slice() {
        [first, second] => format!("Both {} and {}", first.label(), second.label()),
        [rest @ .., last] => {
            let names = rest
                .iter()
                .map(|family| family.label())
                .collect::<Vec<_>>()
                .join(", ");
            format!("{names} and {}", last.label())
        }
        _ => "Multiple console".to_owned(),
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedDiscFamily(family) => {
                write!(f, "{} discs are not supported by this core yet", family.label())
            }
            Self::PathRequired(format, path) => write!(
                f,
                "A readable disc path is required for {}. Open an extracted CUE with its companion files, a standalone CHD, or a cooked ISO.",
                path.as_ref()
                    .map_or_else(|| format.to_uppercase(), |p| p.display().to_string())
            ),
            Self::Import(error) => write!(
                f,
                "{error}. Open an extracted CUE with all companion files, a standalone CHD, or a cooked ISO."
            ),
            Self::RawBin => f.write_str("Open the CUE sheet that describes this raw disc image, with the BIN file beside it."),
            Self::AmbiguousDisc(candidates)
                if candidates.contains(DiscFamily::PceCd) && !candidates.contains(DiscFamily::NeoGeoCd) =>
                write!(f, "{} signatures found. Choose a core for the intended system.", ambiguous_disc_label(*candidates)),
            Self::AmbiguousDisc(candidates) => write!(
                f,
                "{} signatures found. Set Disc system to Neo Geo CD and retry.",
                ambiguous_disc_label(*candidates)
            ),
            Self::UnidentifiedDisc => f.write_str("No Neo Geo CD IPL signature found. Set Disc system to Neo Geo CD to mount this disc in the player."),
            Self::Setup(error) => f.write_str(error),
        }
    }
}

impl Core {
    pub(super) unsafe fn load_content(&mut self, game: Option<&abi::GameInfo>) -> bool {
        if !self.initialized || self.loaded.is_some() {
            return false;
        }
        if super::nes::FILTERED {
            let Some(game) = game else {
                return false;
            };
            // SAFETY: game and any nested pointers are borrowed for this call.
            let content = unsafe { Content::read(game, None) };
            return self.load_nes(&content);
        }
        if super::pcfx::FILTERED {
            let Some(game) = game else {
                return false;
            };
            // SAFETY: game and any nested pointers are borrowed for this call.
            let content = unsafe { Content::read(game, None) };
            return self.load_pcfx(&content);
        }
        let explicit = options::variable(self.environment, SYSTEM).as_deref() == Some("ngcd");
        let neogeo_explicit =
            options::variable(self.environment, super::neogeo::SYSTEM).as_deref() == Some("neogeo");
        let Some(game) = game else {
            if neogeo_explicit {
                return self.load_neogeo(None, true);
            }
            if !explicit {
                self.diagnostic(
                    abi::LogLevel::Error,
                    "Set Disc system to Neo Geo CD to start an empty console.",
                );
                return false;
            }
            return self.load_ngcd(None, true, None);
        };
        // SAFETY: game and the single extended entry live through this call.
        let extended = unsafe { self.extended::<1>() };
        let content = unsafe { Content::read(game, extended.as_ref().map(|entries| &entries[0])) };
        if let Some(format) = content.format() {
            return self.load_ngcd(Some((&content, format)), explicit, None);
        }
        if explicit {
            self.diagnostic(
                abi::LogLevel::Error,
                "Choose a Neo Geo CD disc (CUE, CHD or ISO), or set Disc system back to Auto to load cartridges.",
            );
            return false;
        }
        if neogeo_explicit || super::neogeo::is_neogeo_content(&content) {
            return self.load_neogeo(Some(&content), neogeo_explicit);
        }
        let name = FileName {
            base: content
                .path
                .as_deref()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str()),
            extension: content.extension.as_deref(),
        };
        !content.bytes.is_empty() && self.load(name, content.bytes)
    }

    unsafe fn extended<const N: usize>(&self) -> Option<[abi::GameInfoExt; N]> {
        let mut entries: *const [abi::GameInfoExt; N] = ptr::null();
        if self.disc_delivery == ContentDelivery::Legacy
            || !self
                .environment
                .call(abi::RETRO_ENVIRONMENT_GET_GAME_INFO_EXT, &mut entries)
        {
            return None;
        }
        // SAFETY: the command guarantees one entry per game info for this load.
        unsafe { entries.as_ref() }.copied()
    }

    fn load_ngcd(
        &mut self,
        content: Option<(&Content<'_>, &str)>,
        explicit: bool,
        profile: Option<(Board, Strap)>,
    ) -> bool {
        match self.resolve_ngcd(content, explicit, profile) {
            Ok((session, universe_cdz_hint)) => {
                let key = ngcd_card_filename(session.profile());
                if !self.install_session(Session::Ngcd(Box::new(session)), false) {
                    return false;
                }
                self.environment
                    .publish(abi::RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE, &DISK);
                if profile.is_none() && content.is_some() {
                    self.diagnostic(abi::LogLevel::Info, &format!("For a card shared across games, use the Neo Geo CD console + disc subsystem or set the frontend save path to {key}."));
                }
                if universe_cdz_hint {
                    // Intentionally ungated here because the libretro frontend owns card persistence.
                    self.diagnostic(abi::LogLevel::Info, UNIVERSE_CDZ_HINT);
                }
                true
            }
            Err(error) => {
                self.diagnostic(abi::LogLevel::Error, &error.to_string());
                false
            }
        }
    }

    fn resolve_ngcd(
        &self,
        content: Option<(&Content<'_>, &str)>,
        explicit: bool,
        profile: Option<(Board, Strap)>,
    ) -> Result<(NgcdSession, bool), LoadError> {
        let request = request(self.environment, profile).map_err(LoadError::Setup)?;
        let disc = content
            .map(|(content, format)| content.disc(format))
            .transpose()?;
        let evidence = top_content::identify_disc(disc.as_ref()).map_err(LoadError::Import)?;
        match evidence.identification {
            DiscIdentification::Identified(DiscFamily::NeoGeoCd) => {}
            DiscIdentification::Identified(family) => {
                return Err(LoadError::UnsupportedDiscFamily(family));
            }
            DiscIdentification::Ambiguous { candidates }
                if explicit
                    && (!candidates.iter().any(|family| {
                        matches!(
                            family,
                            DiscFamily::PlayStation | DiscFamily::Dreamcast | DiscFamily::Saturn
                        ) || family.is_import_only()
                    }) || candidates.contains(DiscFamily::NeoGeoCd))
                    && (!candidates.contains(DiscFamily::PceCd)
                        || candidates.contains(DiscFamily::NeoGeoCd)) =>
            {
                self.diagnostic(
                    abi::LogLevel::Warn,
                    &format!(
                        "{} signatures found. Using the selected Neo Geo CD system.",
                        ambiguous_disc_label(candidates)
                    ),
                );
            }
            DiscIdentification::Ambiguous { candidates } => {
                return Err(LoadError::AmbiguousDisc(candidates));
            }
            _ if explicit => {}
            _ => return Err(LoadError::UnidentifiedDisc),
        }
        evidence
            .check_track_one_layout()
            .map_err(LoadError::Import)?;
        let media = disc
            .as_ref()
            .map(ResidentDisc::ngcd_media)
            .transpose()
            .map_err(LoadError::Import)?;
        let (profile, firmware, strap_override, revision) =
            load_firmware(self.environment, request).map_err(LoadError::Setup)?;
        let universe_cdz_hint = needs_universe_cdz_hint(profile.board, revision);
        let drive = self.ngcd_drive_options(profile.board, firmware.identity().system_sha256);
        let inserted = media.as_ref().map(|_| 0);
        NgcdSession::boot_with_options(
            profile,
            firmware,
            None,
            media.into_iter().collect(),
            inserted,
            drive,
            strap_override,
        )
        .map(|session| (session, universe_cdz_hint))
        .map_err(|error| LoadError::Setup(format!("Neo Geo CD boot failed: {error}")))
    }

    fn ngcd_drive_options(&self, board: Board, hash: [u8; 32]) -> NgcdOptions {
        let mut drive = NgcdOptions::default();
        if let Some(value) = options::variable(self.environment, NGCD_SPEED_OPTION_KEY) {
            if let Some(speed) =
                CdSpeed::from_key(&value).filter(|&speed| is_speed_available(board, hash, speed))
            {
                drive.speed = speed;
            } else {
                let reason = native_only_reason(board, hash)
                    .unwrap_or("The selected console and BIOS do not qualify for that speed.");
                self.diagnostic(
                    abi::LogLevel::Warn,
                    &format!("Neo Geo CD speed '{value}' is unavailable. Using Native. {reason}"),
                );
            }
        }
        if let Some(value) = options::variable(self.environment, NGCD_PROTECTION_OPTION_KEY) {
            if let Some(mode) = ProtectionMode::from_key(&value) {
                drive.protection = mode;
            } else {
                self.diagnostic(
                    abi::LogLevel::Warn,
                    "Unknown Neo Geo CD copy-protection option. Using Off.",
                );
            }
        }
        drive
    }

    pub(super) unsafe fn load_ngcd_profile(&mut self, games: &[abi::GameInfo; 2]) -> bool {
        if !self.initialized || self.loaded.is_some() {
            return false;
        }
        // SAFETY: both entries and any extended entries live through this call.
        let ext = unsafe { self.extended::<2>() };
        let [descriptor, disc] = std::array::from_fn(|i| unsafe {
            Content::read(&games[i], ext.as_ref().map(|entries| &entries[i]))
        });
        let profile = match parse_profile(&descriptor) {
            Ok(profile) => profile,
            Err(error) => {
                self.diagnostic(abi::LogLevel::Error, &error);
                return false;
            }
        };
        let content = if let Some(format) = disc.format() {
            Some((&disc, format))
        } else if disc.path.is_none() && disc.extension.is_none() && disc.bytes.is_empty() {
            None
        } else {
            self.diagnostic(
                abi::LogLevel::Error,
                "The Neo Geo CD disc slot requires CUE, CHD or ISO content.",
            );
            return false;
        };
        self.load_ngcd(content, true, Some(profile))
    }
}

fn parse_profile(content: &Content<'_>) -> Result<(Board, Strap), String> {
    if content.bytes.len() > 1024 {
        return Err("Neo Geo CD console descriptor exceeds 1 KiB.".into());
    }
    let text = std::str::from_utf8(content.bytes)
        .map_err(|_| "Neo Geo CD console descriptor must be UTF-8.")?;
    let table = text
        .parse::<toml::Table>()
        .map_err(|error| format!("Invalid Neo Geo CD console descriptor: {error}"))?;
    let get = |key| table.get(key).and_then(toml::Value::as_str);
    let board = get("board")
        .and_then(board)
        .ok_or("Invalid Neo Geo CD console board.")?;
    let strap = get("strap")
        .and_then(strap)
        .filter(|strap| *strap != Strap::AsiaAlias)
        .ok_or("Invalid Neo Geo CD console strap.")?;
    if table.len() != 3 || table.get("version").and_then(toml::Value::as_integer) != Some(1) {
        return Err(
            "Expected Neo Geo CD console descriptor version 1 with board and strap.".into(),
        );
    }
    let key = ngcd_card_filename(Profile {
        board,
        region: region(strap),
    });
    let stem = content
        .path
        .as_deref()
        .and_then(Path::file_stem)
        .and_then(|stem| stem.to_str());
    if stem != key.strip_suffix(".srm") {
        return Err(format!(
            "Use the console descriptor basename {}.toml.",
            key.trim_end_matches(".srm")
        ));
    }
    Ok((board, strap))
}

fn load_firmware(
    environment: Environment,
    request: Request,
) -> Result<(Profile, Firmware, bool, Option<Revision>), String> {
    let directory =
        super::frontend_directory(environment, abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY)
            .map_err(|error| format!("Cannot read the libretro system directory: {error}"))?;
    #[cfg(feature = "loopback")]
    if let Some(directory) = &directory
        && let Some(result) = synthetic_firmware(directory, request)
    {
        return Ok((result.0, result.1, false, None));
    }
    let missing = match firmware::resolve(request, None, None) {
        Ok(resolved) => {
            return Ok((
                resolved.profile,
                resolved.firmware,
                resolved.strap_override,
                resolved.system.revision,
            ));
        }
        Err(error) => error,
    };
    let mut bios = None;
    let mut zoom = None;
    if matches!(missing.cause, Cause::Missing)
        && let Some(dir) = &directory
    {
        let mut entries = fs::read_dir(dir)
            .map_err(|error| format!("Cannot scan system directory {}: {error}", dir.display()))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        entries.sort();
        for path in entries {
            let Ok(meta) = path.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let role = [Role::System, Role::Zoom]
                .into_iter()
                .find(|role| meta.len() == role.size() as u64);
            let Some(role) = role else { continue };
            let (slot, hashes) = match role {
                Role::System => (&mut bios, missing.accepted.as_slice()),
                Role::Zoom => (&mut zoom, firmware::CATALOG),
            };
            if slot.is_some() {
                continue;
            }
            let mut bytes = Vec::new();
            if fs::File::open(&path)
                .and_then(|file| file.take(role.size() as u64 + 1).read_to_end(&mut bytes))
                .is_err()
                || bytes.len() != role.size()
            {
                continue;
            }
            let sha1 = format!("{:x}", Sha1::digest(&bytes));
            if hashes
                .iter()
                .any(|entry| entry.role() == role && entry.sha1 == sha1)
            {
                *slot = Some(bytes);
            }
        }
    }
    let resolved = firmware::resolve(request, bios, zoom).map_err(|error| {
        let hashes = error.accepted.iter().map(|entry| entry.sha1).collect::<Vec<_>>().join(", ");
        let role = match error.role { Role::System => "system BIOS", Role::Zoom => "L0 zoom ROM" };
        format!("Neo Geo CD {role} for {:?}/{:?}: {:?}. Supply a {}-byte image in the libretro system directory with matching SHA-1 ({hashes}).", error.profile.board, error.profile.region, error.cause, error.required_len)
    })?;
    Ok((
        resolved.profile,
        resolved.firmware,
        resolved.strap_override,
        resolved.system.revision,
    ))
}

static DISK: abi::DiskControlCallback = abi::DiskControlCallback {
    set_eject_state: Some(set_ejected),
    get_eject_state: Some(ejected),
    get_image_index: Some(image_index),
    set_image_index: Some(set_image_index),
    get_num_images: Some(image_count),
    replace_image_index: Some(refuse_replace),
    add_image_index: Some(refuse_add),
};

fn with_ngcd<R: Default>(f: impl FnOnce(&mut NgcdSession) -> R) -> R {
    core(
        |core| match core.loaded.as_mut().map(|loaded| &mut loaded.session) {
            Some(Session::Ngcd(session)) => f(session),
            _ => R::default(),
        },
    )
}

unsafe extern "C" fn set_ejected(open: bool) -> bool {
    with_ngcd(|session| session.set_ejected(open).is_ok())
}
unsafe extern "C" fn ejected() -> bool {
    with_ngcd(|session| session.requested_tray().0)
}
unsafe extern "C" fn image_index() -> u32 {
    with_ngcd(|session| {
        session
            .requested_tray()
            .1
            .map_or(session.image_count(), u32::from)
    })
}
unsafe extern "C" fn set_image_index(index: u32) -> bool {
    with_ngcd(|session| {
        if index == session.image_count() {
            session.submit_input(session.cut(), Input::Eject).is_ok()
        } else {
            session.set_image_index(index).is_ok()
        }
    })
}
unsafe extern "C" fn image_count() -> u32 {
    with_ngcd(|session| session.image_count())
}
unsafe extern "C" fn refuse_replace(_: u32, _: *const abi::GameInfo) -> bool {
    false
}
unsafe extern "C" fn refuse_add() -> bool {
    false
}
#[cfg(feature = "loopback")]
fn synthetic_firmware(
    directory: &std::path::Path,
    request: top_content::firmware::ngcd::Request,
) -> Option<(top_core::ngcd::Profile, Firmware)> {
    let allowed = [
        Request::default(),
        Request {
            board: Some(Board::EarlyTop),
            strap: top_content::firmware::ngcd::Strap::Japan,
            ..Request::default()
        },
    ];
    if !allowed.contains(&request) || !directory.join("top-ngcd-loopback.fixture").is_file() {
        return None;
    }
    Some((
        Profile {
            board: Board::EarlyTop,
            region: Region::Japan,
        },
        super::ngcd_fixture::firmware(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{Board, Revision, UNIVERSE_CDZ_HINT, needs_universe_cdz_hint};

    #[test]
    fn universe_cdz_hint_matches_only_universe_revisions_on_cdz() {
        assert!(needs_universe_cdz_hint(
            Board::Cdz,
            Some(Revision::Universe32)
        ));
        assert!(needs_universe_cdz_hint(
            Board::Cdz,
            Some(Revision::Universe33)
        ));
        assert!(!needs_universe_cdz_hint(
            Board::Cdz,
            Some(Revision::CdzStock)
        ));
        assert!(!needs_universe_cdz_hint(Board::Cdz, None));
        assert!(!needs_universe_cdz_hint(
            Board::Front,
            Some(Revision::Universe33)
        ));
        assert!(!needs_universe_cdz_hint(
            Board::EarlyTop,
            Some(Revision::Universe33)
        ));
        assert!(!needs_universe_cdz_hint(
            Board::LateTop,
            Some(Revision::Universe33)
        ));
        assert!(UNIVERSE_CDZ_HINT.contains("SYSTEM to CDZ"));
    }
}
