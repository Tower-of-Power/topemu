// SPDX-License-Identifier: MPL-2.0

//! Family detection and board selection share the project's measured
//! `facts-v1.tsv` rows (parent module, notes 4–5). For a raw BIN the key
//! is the whole file's SHA-1 and byte count. The recipe gives media role,
//! mapper, window, region, sound, IRQ, controllers and expansion. Only
//! a matching row can supply those facts without a header or manual choice.

use sha1::{Digest, Sha1};
use sha2::Sha256;

#[cfg(feature = "identify")]
use super::header::declared_payload;
use super::header::{HEADER_BYTES, has_magic};
use super::{
    BoardConfig, Controller, Expansion, Header, HeaderError, Image, Irq, Mapper, Pokey, Ram,
    RamDecode, Region, Window,
};

#[cfg(not(test))]
const FACTS: &str = include_str!("facts-v1.tsv");

#[cfg(test)]
const FACTS: &str = concat!(
    include_str!("facts-v1.tsv"),
    "\n87430b96d3e863a62e4288ea9ae5d39e70ffa2e1\t131072\t-\t-\t-\tsynthetic\t",
    "game\tsupergame\texfix\tpal\t0450\toff\tproline\tlightgun\t-\n",
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Firmware {
    NtscBios,
    PalBios,
    HighScore,
}

impl Firmware {
    const ROLES: [Self; 3] = [Self::NtscBios, Self::PalBios, Self::HighScore];

    #[must_use]
    pub const fn bytes(self) -> u64 {
        match self {
            Self::NtscBios | Self::HighScore => 4096,
            Self::PalBios => 16_384,
        }
    }

    #[must_use]
    pub const fn sha1(self) -> &'static str {
        match self {
            Self::NtscBios => "d9d134bb6b36907c615a594cc7688f7bfcef5b43",
            Self::PalBios => "5a140136a16d1d83e4ff32a19409ca376a8df874",
            Self::HighScore => "a3af676991391a6dd716c79022d4947206b78164",
        }
    }

    /// Checks the exact firmware image for this role.
    #[must_use]
    pub fn matches(self, bytes: &[u8]) -> bool {
        self.bytes() == bytes.len() as u64
            && digest_matches(&Sha1::digest(bytes).into(), self.sha1())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaRole {
    Game,
    Diagnostic,
    DiagnosticPrototype,
    Monitor,
    DevelopmentRamCard,
    BupChip,
    Firmware(Firmware),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub bytes: u64,
    pub sha256: [u8; 32],
}

/// Select the authority for disputed fields, or supply a complete board.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BoardChoice {
    #[default]
    Auto,
    Header,
    Catalogue,
    Explicit(BoardConfig),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Conflict {
    Mapper,
    Window,
    Pokey,
    Irq,
    Expansion,
    Port1,
    Port2,
    Region,
}

/// Fields where the envelope and catalogue supply different board facts.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub struct Conflicts(u8);

impl Conflicts {
    #[must_use]
    pub const fn contains(self, field: Conflict) -> bool {
        self.0 & (1 << field as u8) != 0
    }

    fn insert(&mut self, field: Conflict) {
        self.0 |= 1 << field as u8;
    }
}

impl core::fmt::Debug for Conflicts {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        out.debug_set()
            .entries(
                [
                    Conflict::Mapper,
                    Conflict::Window,
                    Conflict::Pokey,
                    Conflict::Irq,
                    Conflict::Expansion,
                    Conflict::Port1,
                    Conflict::Port2,
                    Conflict::Region,
                ]
                .into_iter()
                .filter(|&field| self.contains(field)),
            )
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolveError {
    Header(HeaderError),
    Firmware(Firmware),
    Ambiguous {
        plausible_footer: bool,
    },
    Conflict(Conflicts),
    MissingEvidence,
    UnsupportedMedia {
        role: MediaRole,
        requested: Option<BoardConfig>,
    },
}

impl core::fmt::Display for ResolveError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Ambiguous { .. } | Self::MissingEvidence => out.write_str(
                "Automatic board selection needs an A78 header or a known payload SHA-1. Choose the cartridge board manually.",
            ),
            other => write!(out, "{other:?}"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resolution<'a> {
    pub image: Image<'a>,
    pub identity: Identity,
    pub role: MediaRole,
    pub conflicts: Conflicts,
    board: BoardConfig,
    catalogued_game: bool,
    forced_region: bool,
}

impl Resolution<'_> {
    /// Whether the board's television standard differs from any the header
    /// or catalogue names for the title.
    #[must_use]
    pub const fn forced_region(&self) -> bool {
        self.forced_region
    }

    /// Validated cartridge, pass-through and power-on configuration.
    #[must_use]
    pub const fn board(&self) -> &BoardConfig {
        &self.board
    }

    /// The resolved board matches a catalogue entry for this exact game payload.
    #[must_use]
    pub const fn is_catalogued_game(&self) -> bool {
        self.catalogued_game
    }
}

#[derive(Clone, Copy, Default)]
struct Facts {
    mapper: Option<(Mapper, bool)>,
    window: Option<Window>,
    region: Option<Region>,
    pokey: Option<Pokey>,
    irq: Option<Irq>,
    ports: [Option<Controller>; 2],
    expansion: Option<Expansion>,
    ym2151: bool,
}

fn rows() -> impl Iterator<Item = (&'static str, u64, &'static str)> {
    FACTS.lines().filter_map(|line| {
        let (hash, rest) = line.split_once('\t')?;
        let (bytes, recipe) = rest.split_once('\t')?;
        Some((hash, bytes.parse().ok()?, recipe))
    })
}

fn digest_matches(digest: &[u8; 20], hex: &str) -> bool {
    hex.len() == 40
        && digest
            .iter()
            .zip(hex.as_bytes().chunks_exact(2))
            .all(|(&byte, pair)| {
                const DIGITS: &[u8; 16] = b"0123456789abcdef";
                pair == [
                    DIGITS[usize::from(byte >> 4)],
                    DIGITS[usize::from(byte & 15)],
                ]
            })
}

fn known(bytes: &[u8]) -> Option<(MediaRole, Facts)> {
    known_digest(bytes.len() as u64, &Sha1::digest(bytes).into())
}

fn known_digest(len: u64, digest: &[u8; 20]) -> Option<(MediaRole, Facts)> {
    for role in Firmware::ROLES {
        if role.bytes() == len && digest_matches(digest, role.sha1()) {
            return Some((MediaRole::Firmware(role), Facts::default()));
        }
    }
    let (_, _, recipe) =
        rows().find(|&(hash, size, _)| size == len && digest_matches(digest, hash))?;
    decode_recipe(recipe)
}

/// Whether the facts table lists a payload of this length and SHA-1.
#[cfg(feature = "identify")]
pub(crate) fn is_known(len: u64, digest: &[u8; 20]) -> bool {
    known_digest(len, digest).is_some()
}

fn decode_recipe(recipe: &str) -> Option<(MediaRole, Facts)> {
    let mut fields = recipe.split('\t').skip(4);
    let role = match fields.next()? {
        "game" => MediaRole::Game,
        "diagnostic" => MediaRole::Diagnostic,
        "diagnostic-prototype" => MediaRole::DiagnosticPrototype,
        "monitor" => MediaRole::Monitor,
        "ram-card" => MediaRole::DevelopmentRamCard,
        "bupchip" => MediaRole::BupChip,
        "hsc" => MediaRole::Firmware(Firmware::HighScore),
        _ => return None,
    };
    let mapper = match fields.next()? {
        "-" => None,
        "linear" => Some((Mapper::Linear, false)),
        "supergame" => Some((Mapper::SuperGame, false)),
        "bankset" => Some((Mapper::SuperGame, true)),
        "absolute" => Some((Mapper::Absolute, false)),
        "activision" => Some((Mapper::Activision, false)),
        "souper" => Some((Mapper::Souper, false)),
        _ => return None,
    };
    let window = match fields.next()? {
        "-" => None,
        "exrom" => Some(Window::ExRom),
        "exfix" => Some(Window::ExFix),
        "ram16" => Some(Window::Ram(Ram::new(16_384, RamDecode::Full))),
        "high8" => Some(Window::Ram(Ram::new(8192, RamDecode::HighHalf))),
        "mirror2" => Some(Window::Ram(Ram::new(2048, RamDecode::MirrorA8Low4K))),
        "full32" => Some(Window::Ram(Ram::new(32_768, RamDecode::Full))),
        "m2" => Some(Window::Ram(Ram::new(32_768, RamDecode::MasterSelected))),
        "paged" => Some(Window::Ram(Ram::new(32_768, RamDecode::SouperPaged))),
        _ => return None,
    };
    let region = match fields.next()? {
        "-" => None,
        "ntsc" => Some(Region::Ntsc),
        "pal" => Some(Region::Pal),
        _ => return None,
    };
    let pokey = match fields.next()? {
        "-" => None,
        "4000" => Some(Pokey::At4000),
        "0800" => Some(Pokey::At0800),
        "0450" => Some(Pokey::At0450),
        _ => return None,
    };
    let irq = match fields.next()? {
        "-" => None,
        "off" => Some(Irq::default()),
        _ => return None,
    };
    let mut ports = [None; 2];
    for port in &mut ports {
        *port = match fields.next()? {
            "-" => None,
            "snes2atari" => Some(Controller::Snes2Atari),
            "proline" => Some(Controller::ProLine),
            "lightgun" => Some(Controller::LightGun),
            "none" => Some(Controller::None),
            _ => return None,
        };
    }
    let mut ym2151 = false;
    let expansion = match fields.next()? {
        "-" => None,
        "none" => Some(Expansion::None),
        "hsc" => Some(Expansion::HighScore),
        "xm" => Some(Expansion::Xm),
        "xm-ym" => {
            ym2151 = true;
            Some(Expansion::Xm)
        }
        _ => return None,
    };
    Some((
        role,
        Facts {
            mapper,
            window,
            region,
            pokey,
            irq,
            ports,
            expansion,
            ym2151,
        },
    ))
}

/// Number of image bytes needed for additional catalogue or footer evidence.
/// A recognized envelope never requires reading its trailer.
#[must_use]
pub fn probe_length(prefix: &[u8], len: u64) -> u64 {
    if has_magic(prefix) {
        return prefix
            .get(0x31..0x35)
            .and_then(<[u8]>::first_chunk)
            .map(|&word| u64::from(u32::from_be_bytes(word)))
            .filter(|&size| size <= len.saturating_sub(HEADER_BYTES as u64) && catalogue_size(size))
            .map_or(0, |size| HEADER_BYTES as u64 + size);
    }
    if catalogue_size(len) || footer_size(len) {
        len
    } else {
        0
    }
}

fn catalogue_size(len: u64) -> bool {
    Firmware::ROLES.iter().any(|role| role.bytes() == len) || rows().any(|(_, size, _)| size == len)
}

fn footer_size(len: u64) -> bool {
    (8192..=49_152).contains(&len)
        || matches!(
            len,
            65_536 | 98_304 | 106_496 | 131_072 | 147_456 | 262_144 | 278_528 | 524_288 | 540_672
        )
}

fn plausible_footer(bytes: &[u8]) -> bool {
    let len = bytes.len();
    if !footer_size(len as u64) {
        return false;
    }
    let footer = &bytes[len - 8..];
    let covered = u16::from(footer[1] & 0xf0) << 8;
    let reset = u16::from_le_bytes([footer[4], footer[5]]);
    // Treat only the fixed ROM as guaranteed at reset for unknown banked boards.
    let first_rom = 0x1_0000 - if len <= 48 * 1024 { len } else { 8192 };
    footer[0] & 0xf1 == 0xf1
        && matches!(footer[1] & 15, 3 | 7)
        && covered >= 0x4000
        && usize::from(covered) >= first_rom
        && reset >= covered
        && reset < 0xff80
}

#[cfg(feature = "identify")]
pub(crate) struct Hints {
    pub header: bool,
    pub role: Option<MediaRole>,
    pub footer: bool,
}

#[cfg(feature = "identify")]
pub(crate) fn hints(bytes: &[u8], len: u64) -> Hints {
    let header = len >= 10 && has_magic(bytes);
    let payload = if header {
        declared_payload(bytes)
            .filter(|payload| payload.len() as u64 <= len.saturating_sub(HEADER_BYTES as u64))
    } else {
        (bytes.len() as u64 == len).then_some(bytes)
    };
    let role = payload
        .filter(|payload| catalogue_size(payload.len() as u64))
        .and_then(known)
        .map(|(role, _)| role);
    Hints {
        header,
        role,
        footer: !header && payload.is_some_and(plausible_footer),
    }
}

fn refined_ram(header: Window, known: Window) -> bool {
    matches!(
        (header, known),
        (
            Window::Ram(Ram {
                decode: RamDecode::Full,
                ..
            }),
            Window::Ram(Ram {
                decode: RamDecode::Full | RamDecode::HighHalf,
                ..
            })
        ) | (
            Window::Ram(Ram {
                decode: RamDecode::MirrorA8,
                ..
            }),
            Window::Ram(Ram {
                decode: RamDecode::MirrorA8Low4K,
                ..
            })
        )
    )
}

fn merge<T: Copy + Eq>(
    header: Option<T>,
    known: Option<T>,
    default: T,
    choice: BoardChoice,
    field: Conflict,
    conflicts: &mut Conflicts,
) -> T {
    if let (Some(a), Some(b)) = (header, known)
        && a != b
    {
        conflicts.insert(field);
    }
    if choice == BoardChoice::Header {
        header.or(known).unwrap_or(default)
    } else {
        known.or(header).unwrap_or(default)
    }
}

fn select(
    header: Option<(Header, BoardConfig)>,
    facts: Facts,
    choice: BoardChoice,
    expansion_override: Option<Expansion>,
) -> Result<(BoardConfig, Conflicts), ResolveError> {
    if choice == BoardChoice::Header && header.is_none()
        || choice == BoardChoice::Catalogue && facts.mapper.is_none()
    {
        return Err(ResolveError::MissingEvidence);
    }
    let (board, conflicts) = merge_facts(header, facts, choice);
    let ignored_conflicts = expansion_override.map_or(0, |_| 1 << Conflict::Expansion as u8);
    if choice == BoardChoice::Auto && conflicts.0 & !ignored_conflicts != 0 {
        return Err(ResolveError::Conflict(conflicts));
    }
    let mut board = match choice {
        BoardChoice::Explicit(explicit) => explicit,
        _ => board,
    };
    if let Some(expansion) = expansion_override {
        if board.expansion == Expansion::Xm && expansion != Expansion::Xm {
            // The YM2151 hint belonged to the displaced expansion.
            board.ym2151 = false;
            board.irq.ym2151 = false;
        }
        board.expansion = expansion;
    }
    Ok((board, conflicts))
}

fn merge_facts(
    header: Option<(Header, BoardConfig)>,
    facts: Facts,
    choice: BoardChoice,
) -> (BoardConfig, Conflicts) {
    let mut conflicts = Conflicts::default();
    let config = header.map(|(_, board)| board);
    let defaults = BoardConfig::default();
    let (mapper, bankset) = merge(
        config.map(|c| (c.mapper, c.bankset)),
        facts.mapper,
        (defaults.mapper, false),
        choice,
        Conflict::Mapper,
        &mut conflicts,
    );
    let pokey = merge(
        config.map(|c| c.pokey),
        facts.pokey,
        defaults.pokey,
        choice,
        Conflict::Pokey,
        &mut conflicts,
    );
    let window = merge(
        config
            .map(|c| c.window)
            .filter(|&window| !facts.window.is_some_and(|known| refined_ram(window, known))),
        facts.window,
        if mapper == Mapper::SuperGame && pokey != Pokey::At4000 {
            Window::ExFix
        } else {
            defaults.window
        },
        choice,
        Conflict::Window,
        &mut conflicts,
    );
    let irq = merge(
        header.filter(|(h, _)| h.version() >= 3).map(|(_, c)| c.irq),
        facts.irq,
        defaults.irq,
        choice,
        Conflict::Irq,
        &mut conflicts,
    );
    // A clear capability bit is not evidence against a catalogue expansion.
    // The HSC hint is also compatible with the HSC embedded in an XM.
    let expansion = merge(
        config.map(|c| c.expansion).filter(|&value| {
            !matches!(
                (value, facts.expansion),
                (Expansion::None, Some(Expansion::HighScore | Expansion::Xm))
                    | (Expansion::HighScore, Some(Expansion::Xm))
            )
        }),
        facts.expansion,
        defaults.expansion,
        choice,
        Conflict::Expansion,
        &mut conflicts,
    );
    let controllers = [
        merge(
            config.map(|c| c.controllers[0]),
            facts.ports[0],
            defaults.controllers[0],
            choice,
            Conflict::Port1,
            &mut conflicts,
        ),
        merge(
            config.map(|c| c.controllers[1]),
            facts.ports[1],
            defaults.controllers[1],
            choice,
            Conflict::Port2,
            &mut conflicts,
        ),
    ];
    let region = merge(
        config.map(|c| c.region),
        facts.region,
        defaults.region,
        choice,
        Conflict::Region,
        &mut conflicts,
    );
    let board = BoardConfig {
        mapper,
        window,
        bankset,
        pokey,
        irq,
        expansion,
        controllers,
        region,
        // The envelope states the sound device; the catalogue fills in for raw images.
        ym2151: config.map_or(facts.ym2151, |c| c.ym2151),
    };
    (board, conflicts)
}

/// Resolve a complete image and bind its stripped payload identity.
///
/// # Errors
/// Returns malformed or unsupported header data, a metadata conflict, firmware or
/// unsupported media, or ambiguity for a raw dump without enough board evidence.
pub fn resolve(bytes: &[u8], choice: BoardChoice) -> Result<Resolution<'_>, ResolveError> {
    resolve_with_expansion(bytes, choice, None)
}

/// Resolve content with an optional explicit pass-through device selection.
///
/// # Errors
/// Returns the same media and board errors as [resolve], except an explicit
/// expansion selection settles conflicts over that field.
pub fn resolve_with_expansion(
    bytes: &[u8],
    choice: BoardChoice,
    expansion_override: Option<Expansion>,
) -> Result<Resolution<'_>, ResolveError> {
    resolve_with_music(bytes, choice, expansion_override, false)
}

/// Resolve content that may come with the music data of its `BupChip`.
/// Without the data, a catalogued cartridge that carries the device is
/// unsupported media: its game would run without music.
///
/// # Errors
/// Returns the same media and board errors as [`resolve_with_expansion`].
pub fn resolve_with_music(
    bytes: &[u8],
    choice: BoardChoice,
    expansion_override: Option<Expansion>,
    music: bool,
) -> Result<Resolution<'_>, ResolveError> {
    let image = Image::parse(bytes).map_err(|e| ResolveError::Header(e.into()))?;
    let payload = image.payload;
    let (role, facts) = if catalogue_size(payload.len() as u64) {
        known(payload).unwrap_or((MediaRole::Game, Facts::default()))
    } else {
        (MediaRole::Game, Facts::default())
    };
    resolve_with_evidence(image, role, facts, choice, expansion_override, music)
}

fn resolve_with_evidence(
    image: Image<'_>,
    role: MediaRole,
    facts: Facts,
    choice: BoardChoice,
    expansion_override: Option<Expansion>,
    music: bool,
) -> Result<Resolution<'_>, ResolveError> {
    let payload = image.payload;
    if let MediaRole::Firmware(firmware) = role {
        return Err(ResolveError::Firmware(firmware));
    }
    let header = image
        .header
        .zip(image.header_board().map_err(ResolveError::Header)?);
    if role == MediaRole::DevelopmentRamCard
        || role == MediaRole::BupChip && !music
        || matches!(role, MediaRole::Monitor | MediaRole::DiagnosticPrototype)
            && header.is_none()
            && !matches!(choice, BoardChoice::Explicit(_))
    {
        let requested = facts.mapper.and_then(|_| {
            select(header, facts, choice, expansion_override)
                .ok()
                .map(|(board, _)| board)
        });
        return Err(ResolveError::UnsupportedMedia { role, requested });
    }
    if header.is_none() && facts.mapper.is_none() && choice == BoardChoice::Auto {
        return Err(ResolveError::Ambiguous {
            plausible_footer: plausible_footer(payload),
        });
    }
    let (board, conflicts) = select(header, facts, choice, expansion_override)?;
    board
        .validate(payload.len())
        .map_err(|e| ResolveError::Header(e.into()))?;
    let forced_region = [header.map(|(_, config)| config.region), facts.region]
        .into_iter()
        .flatten()
        .any(|region| region != board.region);
    Ok(Resolution {
        forced_region,
        image,
        role,
        board,
        conflicts,
        catalogued_game: role == MediaRole::Game
            && select(header, facts, BoardChoice::Catalogue, None)
                .is_ok_and(|(catalogue, _)| board == catalogue),
        identity: Identity {
            bytes: payload.len() as u64,
            sha256: Sha256::digest(payload).into(),
        },
    })
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::*;
    use crate::a7800::{Malformed, Unsupported};

    fn image(version: u8, size: u32) -> Vec<u8> {
        let mut bytes = vec![0; HEADER_BYTES + size as usize];
        bytes[0] = version;
        bytes[1..10].copy_from_slice(b"ATARI7800");
        bytes[0x31..0x35].copy_from_slice(&size.to_be_bytes());
        bytes
    }

    #[test]
    fn raw_bin_uses_exact_catalogue_board_or_requests_a_choice() {
        use alloc::string::ToString;

        let mut bytes = vec![0x56; 131_072];
        bytes[131_071] = 0xab;
        let found = resolve(&bytes, BoardChoice::Auto).unwrap();
        assert!(found.is_catalogued_game());
        assert_eq!(found.board().mapper, Mapper::SuperGame);
        assert_eq!(found.board().window, Window::ExFix);
        assert_eq!(found.board().region, Region::Pal);
        assert_eq!(found.board().pokey, Pokey::At0450);
        assert_eq!(
            found.board().controllers,
            [Controller::ProLine, Controller::LightGun]
        );
        let board = *found.board();

        bytes[131_071] ^= 1;
        let error = resolve(&bytes, BoardChoice::Auto).unwrap_err();
        assert!(matches!(error, ResolveError::Ambiguous { .. }));
        assert!(
            error
                .to_string()
                .contains("A78 header or a known payload SHA-1")
        );
        let manual = resolve(&bytes, BoardChoice::Explicit(board)).unwrap();
        assert_eq!(manual.board(), &board);
        assert!(!manual.is_catalogued_game());
    }

    #[test]
    fn a_board_standard_against_the_title_evidence_is_forced() {
        let bytes = image(4, 32_768);
        let title = |region, choice| {
            let facts = Facts {
                region,
                ..Facts::default()
            };
            let image = Image::parse(&bytes).unwrap();
            resolve_with_evidence(image, MediaRole::Game, facts, choice, None, false)
                .unwrap()
                .forced_region()
        };
        assert!(!title(None, BoardChoice::Auto));
        assert!(!title(Some(Region::Ntsc), BoardChoice::Auto));
        assert!(title(Some(Region::Pal), BoardChoice::Header));
    }

    #[test]
    fn v4_overrides_legacy_and_payload_identity_excludes_trailers() {
        let mut bytes = image(4, 32_768);
        bytes[0x35..=0x36].fill(0xff);
        bytes[0x37] = 11;
        bytes[0x38] = 0;
        bytes[0x39] = 1;
        bytes[0x43] = 3;
        bytes[0x45] = 2;
        bytes.extend([1, 2, 3]);
        let result = resolve(&bytes, BoardChoice::Auto).unwrap();
        assert_eq!(result.image.trailing_bytes, 3);
        assert_eq!(result.board().pokey, Pokey::Dual0440And0450);
        assert!(result.board().irq.pokey_2);
        assert!(!result.board().irq.pokey_1);
        assert_eq!(
            result.board().controllers,
            [Controller::Snes2Atari, Controller::None]
        );
        assert_eq!(result.board().region, Region::Pal);
        let explicit =
            resolve(result.image.payload, BoardChoice::Explicit(*result.board())).unwrap();
        assert_eq!(result.identity, explicit.identity);
    }

    #[test]
    fn v4_options_compose_with_mapper_and_audio_selection() {
        for (mapper, options, size, window) in [
            (0, 0x80, 106_496, Window::Unclaimed),
            (
                0,
                0x83,
                65_536,
                Window::Ram(Ram::new(32_768, RamDecode::MasterSelected)),
            ),
            (1, 0x80, 262_144, Window::Unclaimed),
            (
                1,
                0x82,
                262_144,
                Window::Ram(Ram::new(8192, RamDecode::MirrorA8)),
            ),
            (
                1,
                0x83,
                262_144,
                Window::Ram(Ram::new(32_768, RamDecode::MasterSelected)),
            ),
            (1, 0x84, 294_912, Window::ExRom),
            (1, 0x85, 524_288, Window::ExFix),
            (
                1,
                6,
                524_288,
                Window::Ram(Ram::new(32_768, RamDecode::LatchSelected)),
            ),
            (
                4,
                0,
                524_288,
                Window::Ram(Ram::new(32_768, RamDecode::SouperPaged)),
            ),
        ] {
            let mut bytes = image(4, size);
            bytes[0x40] = mapper;
            bytes[0x41] = options;
            bytes[0x43] = 4;
            bytes[0x45] = 1;
            let result = resolve(&bytes, BoardChoice::Auto).unwrap();
            assert_eq!(result.board().window, window);
            assert_eq!(result.board().bankset, options & 0x80 != 0);
            assert_eq!(result.board().pokey, Pokey::At0800);
            assert!(result.board().irq.pokey_1);
        }
    }

    #[test]
    fn unsupported_fields_and_malformed_envelopes_remain_distinct_with_override() {
        let mut bytes = image(4, 32_768);
        let choice = BoardChoice::Explicit(BoardConfig::default());
        bytes[0x43] = 0x10;
        assert!(matches!(
            resolve(&bytes, choice),
            Err(ResolveError::Header(HeaderError::Unsupported(
                Unsupported::Hardware(_)
            )))
        ));
        bytes[0] = 5;
        assert_eq!(
            resolve(&bytes, choice),
            Err(ResolveError::Header(HeaderError::Unsupported(
                Unsupported::Version(5)
            )))
        );
        assert_eq!(
            resolve(&bytes[..100], choice),
            Err(ResolveError::Header(HeaderError::Malformed(
                Malformed::ShortHeader
            )))
        );
        assert_eq!(
            resolve(&bytes[..bytes.len() - 1], choice),
            Err(ResolveError::Header(HeaderError::Malformed(
                Malformed::DeclaredLength
            )))
        );
    }

    #[test]
    fn legacy_irq_is_versioned_and_uses_physical_address() {
        let mut bytes = image(2, 32_768);
        bytes[0x35] = 0x80;
        bytes[0x3e] = 0x10;
        assert!(
            !resolve(&bytes, BoardChoice::Auto)
                .unwrap()
                .board()
                .irq
                .pokey_1
        );
        bytes[0] = 3;
        let board = *resolve(&bytes, BoardChoice::Auto).unwrap().board();
        assert_eq!(board.pokey, Pokey::At0800);
        assert!(board.irq.pokey_1);
        bytes[0x3e] = 1;
        assert_eq!(
            resolve(&bytes, BoardChoice::Auto),
            Err(ResolveError::Header(HeaderError::Malformed(
                Malformed::IrqWithoutDevice
            )))
        );
    }

    const DONKEY_KONG_XM_DEMOS: [&str; 2] = [
        "65b723b470d287af51e9888813149c43fb11ac26",
        "7825c1946e3c7492fa9bbfae33029cd68c0d1135",
    ];

    #[test]
    fn all_catalogue_recipes_decode_and_validate_where_geometry_is_evidenced() {
        assert!(rows().next().is_some());
        for (hash, bytes, recipe) in rows() {
            let (role, facts) =
                decode_recipe(recipe).unwrap_or_else(|| panic!("missing recipe for {hash}"));
            if facts.mapper.is_some() {
                let board = select(None, facts, BoardChoice::Catalogue, None).unwrap().0;
                board
                    .validate(usize::try_from(bytes).unwrap())
                    .unwrap_or_else(|error| panic!("{hash}: {error:?}"));
            } else {
                // A game without a mapper claims no other board wiring either.
                assert!(facts.window.is_none() && facts.pokey.is_none(), "{hash}");
                assert_ne!(role, MediaRole::Game, "{hash}");
            }
        }
    }

    #[test]
    fn donkey_kong_xm_demo_headers_and_catalogue_allow_write_only_pokey_over_exrom() {
        for (hash, region) in DONKEY_KONG_XM_DEMOS
            .into_iter()
            .zip([Region::Pal, Region::Ntsc])
        {
            let (_, size, recipe) = rows().find(|&(key, _, _)| key == hash).unwrap();
            let (role, facts) = decode_recipe(recipe).unwrap();
            assert_eq!(role, MediaRole::Game);
            let raw = select(None, facts, BoardChoice::Catalogue, None).unwrap().0;
            assert_eq!(raw.mapper, Mapper::SuperGame);
            assert_eq!(raw.window, Window::ExRom);
            assert_eq!(raw.pokey, Pokey::At4000);
            assert_eq!(raw.region, region);
            assert_eq!(raw.expansion, Expansion::Xm);
            let size = u32::try_from(size).unwrap();
            assert!(raw.pokey_4000_write_only(size as usize));

            let mut legacy = image(1, size);
            legacy[0x36] = 0x0b;
            legacy[0x37] = 1;
            legacy[0x38] = 1;
            legacy[0x39] = u8::from(region == Region::Pal);
            let mut v4 = legacy.clone();
            v4[0] = 4;
            v4[0x40] = 1;
            v4[0x41] = 4;
            v4[0x43] = 5;
            for bytes in [&legacy, &v4] {
                let image = Image::parse(bytes).unwrap();
                let resolved =
                    resolve_with_evidence(image, role, facts, BoardChoice::Auto, None, false)
                        .unwrap();
                assert_eq!(*resolved.board(), raw);
            }
        }
    }

    #[test]
    fn known_bupchip_requirement_is_reported_for_raw_and_souper_envelopes() {
        let mut known_revisions = 0;
        for (_, bytes, recipe) in rows() {
            let (role, facts) = decode_recipe(recipe).unwrap();
            if role != MediaRole::BupChip {
                continue;
            }
            known_revisions += 1;
            let mut wrapped = image(4, u32::try_from(bytes).unwrap());
            wrapped[0x40] = 4;
            // The synthetic envelope agrees with the catalogue's default controllers.
            wrapped[0x37] = 1;
            wrapped[0x38] = 1;
            let requested = select(None, facts, BoardChoice::Catalogue, None).unwrap().0;
            assert_eq!(requested.mapper, Mapper::Souper);
            assert_eq!(
                resolve(&wrapped, BoardChoice::Auto).unwrap().board(),
                &requested
            );
            for bytes in [&wrapped[HEADER_BYTES..], wrapped.as_slice()] {
                let image = Image::parse(bytes).unwrap();
                assert_eq!(
                    resolve_with_evidence(image, role, facts, BoardChoice::Auto, None, false),
                    Err(ResolveError::UnsupportedMedia {
                        role: MediaRole::BupChip,
                        requested: Some(requested),
                    })
                );
                let resolved =
                    resolve_with_evidence(image, role, facts, BoardChoice::Auto, None, true)
                        .unwrap();
                assert_eq!(resolved.board(), &requested);
                assert_eq!(resolved.role, MediaRole::BupChip);
                assert!(!resolved.is_catalogued_game());
            }
        }
        assert_eq!(known_revisions, 3);
    }

    #[test]
    fn firmware_and_development_media_have_distinct_catalogue_roles() {
        let digest = |hash: &str| {
            core::array::from_fn(|i| u8::from_str_radix(&hash[2 * i..2 * i + 2], 16).unwrap())
        };
        for role in Firmware::ROLES {
            let bytes = role.bytes();
            let hash = role.sha1();
            assert_eq!(
                known_digest(bytes, &digest(hash)).unwrap().0,
                MediaRole::Firmware(role)
            );
            assert!(known_digest(bytes + 1, &digest(hash)).is_none());
        }
        let monitor = digest("1cddbc51c924f38ee7f7587bc608aaa71bb16c24");
        assert_eq!(known_digest(8192, &monitor).unwrap().0, MediaRole::Monitor);
    }

    #[test]
    fn high_score_resolves_from_header_and_catalogue_with_cold_override() {
        let mut bytes = image(4, 32_768);
        // The envelope agrees with the title's joystick ports.
        bytes[0x37..0x39].fill(1);
        bytes[0x3a] = 1;
        let hinted = resolve(&bytes, BoardChoice::Auto).unwrap();
        assert_eq!(hinted.board().expansion, Expansion::HighScore);
        let disabled =
            resolve_with_expansion(&bytes, BoardChoice::Auto, Some(Expansion::None)).unwrap();
        assert_eq!(disabled.board().expansion, Expansion::None);
        assert_eq!(hinted.identity, disabled.identity);

        let (_, _, recipe) = rows()
            .find(|&(key, _, _)| key == "4407c39d2de6ef0e71312f314d5c4a085282f733")
            .unwrap();
        let (_, facts) = decode_recipe(recipe).unwrap();
        let header = Image::parse(&bytes).unwrap().header.unwrap();
        bytes[0x3a] = 0;
        let unhinted = Image::parse(&bytes).unwrap().header.unwrap();
        for header in [None, Some((unhinted, unhinted.decode().unwrap()))] {
            let (board, _) = select(header, facts, BoardChoice::Auto, None).unwrap();
            assert_eq!(board.expansion, Expansion::HighScore);
        }
        let (board, _) = select(
            Some((header, header.decode().unwrap())),
            facts,
            BoardChoice::Header,
            None,
        )
        .unwrap();
        assert_eq!(board.expansion, Expansion::HighScore);
    }

    #[test]
    fn competing_catalogue_fields_require_an_explicit_choice() {
        let bytes = image(4, 32_768);
        let header = Image::parse(&bytes).unwrap().header.unwrap();
        let config = header.decode().unwrap();
        let choice = |choice| {
            select(
                Some((header, config)),
                Facts {
                    mapper: Some((Mapper::Linear, false)),
                    region: Some(Region::Pal),
                    ..Facts::default()
                },
                choice,
                None,
            )
        };
        assert!(
            matches!(choice(BoardChoice::Auto), Err(ResolveError::Conflict(fields)) if fields.contains(Conflict::Region))
        );
        let (board, conflicts) = choice(BoardChoice::Catalogue).unwrap();
        assert_eq!(board.region, Region::Pal);
        assert!(conflicts.contains(Conflict::Region));
        assert_eq!(choice(BoardChoice::Header).unwrap().0.region, Region::Ntsc);
    }
}
