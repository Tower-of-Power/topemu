// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use core::fmt;

use sha1::{Digest, Sha1};
use sha2::Sha256;

use super::{
    BOOT_ROM_LEN, BOOT_ROM_SHA1, CatalogueEntry, CatalogueStatus, catalogue::hex_sha1, lookup_sha1,
};

const HEADER_LEN: usize = 64;
const BLL_HEADER_LEN: usize = 10;
const BLL_RAM_LIMIT: usize = 0xfc00;
pub(super) const STANDARD_PAGES: [u16; 5] = [0, 256, 512, 1024, 2048];
const MAX_ROM: usize = 2 * 1024 * 1024;
const LEGACY_ORDER: [usize; 4] = [0, 2, 1, 3];
const LNX2_ORDER: [usize; 4] = [0, 1, 2, 3];

/// Cartridge container, independent of board wiring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Lnx,
    Lnx2,
    Lyx,
    Bll,
}

/// Boot contract selected for a resolved Atari Lynx image (ADR-0027 §9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootMode {
    /// Boot through the verified 512-byte stock boot ROM (`lynx-boot`).
    StockBootRom,
    /// Direct DRAM load of a validated BLL `.o` (`BS93`) executable (`HACK-0029`, `U-2258`).
    BllDirectLoad { load_addr: u16, payload_len: u16 },
}

/// Structural classification of an unlisted raw `.lyx` boot frame (`ADR-0027` §10.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawBootProbe {
    /// Leading byte encodes `1..=5` encrypted 51-byte stock boot blocks at offset 0.
    StockBootFrame { blocks: u8 },
    /// Epyx headerless development cart (`410` or `512` leading `$00` bytes; `U-2258`).
    EpyxHeaderless { leading_zeros: u16, blocks: u8 },
    /// No recognized encrypted boot frame header at offset 0.
    Unrecognized,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BankKind {
    #[default]
    Unused,
    Rom,
    Ram,
    PersistentRam,
}

/// One bank's wiring to the shift register and counter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bank {
    pub kind: BankKind,
    pub blocks: u16,
    pub page_size: u16,
}

impl Bank {
    pub(super) const UNUSED: Self = Self {
        kind: BankKind::Unused,
        blocks: 0,
        page_size: 0,
    };

    const fn standard(page_size: u16, kind: BankKind) -> Self {
        if page_size == 0 {
            Self::UNUSED
        } else {
            Self {
                kind,
                blocks: 256,
                page_size,
            }
        }
    }

    #[must_use]
    pub fn capacity(self) -> usize {
        usize::from(self.blocks) * usize::from(self.page_size)
    }

    fn valid(self) -> bool {
        if self.kind == BankKind::Unused {
            return self == Self::UNUSED;
        }
        self.blocks.is_power_of_two()
            && (2..=256).contains(&self.blocks)
            && self.page_size.is_power_of_two()
            && (16..=2048).contains(&self.page_size)
    }
}

/// Banks in wiring order: Bank 0, Bank 0A, Bank 1, Bank 1A.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub banks: [Bank; 4],
}

impl Geometry {
    /// Empty cartridge slot geometry (all banks unused, e.g. BLL `.o` direct RAM load).
    pub const EMPTY: Self = Self {
        banks: [Bank::UNUSED; 4],
    };

    /// Build a 256-page-per-bank ROM geometry with optional paired AUDIN banks.
    #[must_use]
    pub const fn standard(bank0: u16, bank1: u16, audin: bool) -> Self {
        let bank0 = Bank::standard(bank0, BankKind::Rom);
        let bank1 = Bank::standard(bank1, BankKind::Rom);
        Self {
            banks: [
                bank0,
                if audin { bank0 } else { Bank::UNUSED },
                bank1,
                if audin { bank1 } else { Bank::UNUSED },
            ],
        }
    }

    pub(super) const fn legacy(bank0: u16, bank1: u16, audin: bool) -> Self {
        let mut geometry = Self::standard(bank0, bank1, audin);
        if bank1 == 32 {
            geometry.banks[2] = Bank::standard(32, BankKind::PersistentRam);
            // The Bank 1 NVRAM is one chip. AUDIN still selects Bank 0A.
            geometry.banks[3] = Bank::UNUSED;
        }
        geometry
    }

    #[must_use]
    pub fn rom_capacity(self) -> usize {
        self.banks
            .into_iter()
            .filter(|bank| bank.kind == BankKind::Rom)
            .map(Bank::capacity)
            .sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EepromChip {
    C46,
    C56,
    C66,
    C76,
    C86,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EepromOrg {
    X16,
    X8,
}

impl EepromChip {
    #[must_use]
    pub const fn lnx_code(self) -> u8 {
        match self {
            Self::C46 => 1,
            Self::C56 => 2,
            Self::C66 => 3,
            Self::C76 => 4,
            Self::C86 => 5,
        }
    }

    /// Raw `.e2p` byte capacity of the EEPROM array (`128`..=`2048` bytes).
    #[must_use]
    pub const fn byte_len(self) -> usize {
        match self {
            Self::C46 => 128,
            Self::C56 => 256,
            Self::C66 => 512,
            Self::C76 => 1024,
            Self::C86 => 2048,
        }
    }

    /// Microwire wire address-field bit width under the provisional Gearlynx
    /// contract (`U-2254`): `6/7`, `7/8`, `8/9`, `9/10`, `10/11` for `x16`/`x8`.
    #[must_use]
    pub const fn address_bits(self, org: EepromOrg) -> u8 {
        let base = match self {
            Self::C46 => 6,
            Self::C56 => 7,
            Self::C66 => 8,
            Self::C76 => 9,
            Self::C86 => 10,
        };
        match org {
            EepromOrg::X16 => base,
            EepromOrg::X8 => base + 1,
        }
    }

    /// Number of addressable cells (`u16` words for `X16`, bytes for `X8`).
    #[must_use]
    pub const fn word_count(self, org: EepromOrg) -> usize {
        match org {
            EepromOrg::X16 => self.byte_len() / 2,
            EepromOrg::X8 => self.byte_len(),
        }
    }
}

impl EepromOrg {
    #[must_use]
    pub const fn lnx_code(self) -> u8 {
        match self {
            Self::X16 => 0,
            Self::X8 => 0x80,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Eeprom {
    #[default]
    None,
    Microwire(EepromChip, EepromOrg),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    None,
    Cw90,
    Ccw90,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    LynxI,
    LynxII,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SdApi {
    GameDrive,
    ElCheapoSd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardProfile {
    pub geometry: Geometry,
    pub eeprom: Eeprom,
}

/// Caller-supplied values take precedence over catalogue and header metadata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolveOptions {
    pub format: Option<Format>,
    pub geometry: Option<Geometry>,
    pub eeprom: Option<Eeprom>,
    pub rotation: Option<Rotation>,
    pub model: Option<Model>,
    pub sd_api: Option<SdApi>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foreign {
    Empty,
    Archive,
    Firmware,
    NotCartridge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    Truncated,
    Magic,
    Version,
    Geometry,
    Flags,
    Eeprom,
    SdApi,
    PayloadSize,
    BllAddressRange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    Foreign(Foreign),
    InvalidImage(HeaderError),
    AmbiguousRawGeometry(Vec<Geometry>),
    UnsupportedHardware(SdApi),
}

impl fmt::Display for ResolveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Foreign(kind) => write!(out, "Foreign Lynx cartridge input ({kind:?})"),
            Self::InvalidImage(field) => write!(out, "Invalid Lynx cartridge image ({field:?})"),
            Self::AmbiguousRawGeometry(_) => {
                out.write_str("Raw Lynx image needs explicit geometry")
            }
            Self::UnsupportedHardware(api) => write!(out, "Unsupported Lynx SD API ({api:?})"),
        }
    }
}

impl core::error::Error for ResolveError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    HeaderCatalogueMismatch,
    InvalidRotation(u8),
    EpyxHeaderless(u16),
}

/// Checked metadata and original, unpadded bytes borrowed from the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved<'a> {
    format: Format,
    boot_mode: BootMode,
    raw_boot_probe: RawBootProbe,
    board: BoardProfile,
    rotation: Rotation,
    model: Option<Model>,
    required_model: Option<Model>,
    custom: Option<u8>,
    warnings: Vec<Warning>,
    catalogue: Option<CatalogueEntry>,
    image_sha1: [u8; 20],
    payload_sha1: [u8; 20],
    payload_sha256: [u8; 32],
    image: &'a [u8],
    payload: &'a [u8],
}

impl<'a> Resolved<'a> {
    #[must_use]
    pub const fn format(&self) -> Format {
        self.format
    }

    #[must_use]
    pub const fn boot_mode(&self) -> BootMode {
        self.boot_mode
    }

    #[must_use]
    pub const fn raw_boot_probe(&self) -> RawBootProbe {
        self.raw_boot_probe
    }

    /// Hardware blank-fill byte for persistent/volatile cartridge RAM banks:
    /// `$FF` for `LNX2` RAM banks, `$00` for legacy Bank-1 NVRAM (*Eye of the Beholder*).
    #[must_use]
    pub const fn nvram_blank_fill(&self) -> u8 {
        if matches!(self.format, Format::Lnx2) {
            0xff
        } else {
            0x00
        }
    }

    #[must_use]
    pub const fn catalogue_status(&self) -> CatalogueStatus {
        match self.catalogue {
            Some(entry) if entry.hardware_complete() => CatalogueStatus::Known(entry),
            Some(entry) => CatalogueStatus::KnownPartial(entry),
            None => CatalogueStatus::Unknown,
        }
    }

    #[must_use]
    pub const fn board(&self) -> BoardProfile {
        self.board
    }

    #[must_use]
    pub const fn rotation(&self) -> Rotation {
        self.rotation
    }

    #[must_use]
    pub const fn model(&self) -> Option<Model> {
        self.model
    }

    /// Model restriction carried by the media, before applying user overrides.
    #[must_use]
    pub const fn required_model(&self) -> Option<Model> {
        self.required_model
    }

    /// The LNX2 custom header byte, when present.
    #[must_use]
    pub const fn custom(&self) -> Option<u8> {
        self.custom
    }

    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    #[must_use]
    pub const fn catalogue(&self) -> Option<CatalogueEntry> {
        self.catalogue
    }

    #[must_use]
    pub const fn image_sha1(&self) -> [u8; 20] {
        self.image_sha1
    }

    #[must_use]
    pub const fn payload_sha1(&self) -> [u8; 20] {
        self.payload_sha1
    }

    #[must_use]
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.payload_sha256
    }

    #[must_use]
    pub const fn payload(&self) -> &'a [u8] {
        self.payload
    }

    /// Original container bytes surrounding the resolved payload. Raw ROMs
    /// have neither, and BLL images can have a suffix beyond the load extent.
    #[must_use]
    pub fn container_bytes(&self) -> (&'a [u8], &'a [u8]) {
        let header_len = match self.format {
            Format::Lnx | Format::Lnx2 => HEADER_LEN,
            Format::Bll => BLL_HEADER_LEN,
            Format::Lyx => 0,
        };
        (
            &self.image[..header_len],
            &self.image[header_len + self.payload.len()..],
        )
    }

    /// The starting offset of each ROM bank within the unpadded payload.
    #[must_use]
    pub fn rom_offsets(&self) -> [usize; 4] {
        let order = if self.format == Format::Lnx2 {
            LNX2_ORDER
        } else {
            LEGACY_ORDER
        };
        let mut offsets = [0; 4];
        let mut next = 0;
        for index in order {
            let bank = self.board.geometry.banks[index];
            if bank.kind == BankKind::Rom {
                offsets[index] = next;
                next += bank.capacity();
            }
        }
        offsets
    }
}

struct Header<'a> {
    payload: &'a [u8],
    geometry: Option<Geometry>,
    rotation: Rotation,
    eeprom: Eeprom,
    sd_api: Option<SdApi>,
    model: Option<Model>,
    custom: Option<u8>,
    warning: Option<Warning>,
}

/// Resolve complete uncompressed bytes from any caller, including archive members.
///
/// # Errors
/// Returns structured foreign, malformed, ambiguous-geometry and unsupported-hardware errors.
pub fn resolve(image: &[u8], options: ResolveOptions) -> Result<Resolved<'_>, ResolveError> {
    resolve_with_catalogue(image, options, lookup_sha1)
}

pub(super) fn resolve_with_catalogue(
    image: &[u8],
    options: ResolveOptions,
    lookup: impl Fn(&[u8; 20]) -> Option<CatalogueEntry>,
) -> Result<Resolved<'_>, ResolveError> {
    if let Some(api) = options.sd_api {
        return Err(ResolveError::UnsupportedHardware(api));
    }
    check_envelope(image)?;
    let image_sha1: [u8; 20] = Sha1::digest(image).into();
    if is_firmware(image.len(), &image_sha1) {
        return Err(ResolveError::Foreign(Foreign::Firmware));
    }

    let full_fact = lookup(&image_sha1).filter(|fact| fact.size == image.len());
    let format = options
        .format
        .or(full_fact.map(|fact| fact.format))
        .unwrap_or_else(|| {
            if image.starts_with(b"LYNX") {
                Format::Lnx
            } else if image.starts_with(b"LNX2") {
                Format::Lnx2
            } else if image.len() >= BLL_HEADER_LEN
                && image.starts_with(&[0x80, 0x08])
                && image.get(6..10) == Some(b"BS93")
            {
                Format::Bll
            } else {
                Format::Lyx
            }
        });
    let (header, bll) = match format {
        Format::Lnx | Format::Lnx2 => (Some(parse_header(image, format, options)?), None),
        Format::Bll => (None, Some(parse_bll(image)?)),
        Format::Lyx => (None, None),
    };
    let (boot_mode, payload) = if let Some((load_addr, payload_len, bll_payload)) = bll {
        (
            BootMode::BllDirectLoad {
                load_addr,
                payload_len,
            },
            bll_payload,
        )
    } else if let Some(ref header) = header {
        (BootMode::StockBootRom, header.payload)
    } else {
        (BootMode::StockBootRom, image)
    };
    let payload_sha1 = if header.is_some() || bll.is_some() {
        Sha1::digest(payload).into()
    } else {
        image_sha1
    };
    let fact = full_fact.filter(|fact| fact.format == format).or_else(|| {
        if format == Format::Lnx {
            lookup(&payload_sha1)
                .filter(|fact| fact.format == Format::Lyx && fact.size == payload.len())
        } else {
            None
        }
    });
    finish_resolution(
        image,
        payload,
        image_sha1,
        payload_sha1,
        format,
        boot_mode,
        header.as_ref(),
        fact,
        options,
    )
}

pub(super) fn is_firmware(len: usize, sha1: &[u8; 20]) -> bool {
    if len as u64 != BOOT_ROM_LEN {
        return false;
    }
    let hex = hex_sha1(sha1);
    BOOT_ROM_SHA1
        .iter()
        .any(|digest| digest.as_bytes() == hex.as_slice())
}

fn check_envelope(image: &[u8]) -> Result<(), ResolveError> {
    let foreign = if image.is_empty() {
        Foreign::Empty
    } else if [
        b"PK\x03\x04".as_slice(),
        b"PK\x05\x06",
        b"PK\x07\x08",
        b"7z\xbc\xaf\x27\x1c",
        b"Rar!\x1a\x07",
        b"\x1f\x8b",
    ]
    .iter()
    .any(|magic| image.starts_with(magic))
    {
        Foreign::Archive
    } else if image.starts_with(b"NES\x1a") || image.len() > MAX_ROM + HEADER_LEN {
        Foreign::NotCartridge
    } else {
        return Ok(());
    };
    Err(ResolveError::Foreign(foreign))
}

#[allow(clippy::too_many_arguments)]
fn finish_resolution<'a>(
    image: &'a [u8],
    payload: &'a [u8],
    image_sha1: [u8; 20],
    payload_sha1: [u8; 20],
    format: Format,
    boot_mode: BootMode,
    header: Option<&Header<'_>>,
    fact: Option<CatalogueEntry>,
    options: ResolveOptions,
) -> Result<Resolved<'a>, ResolveError> {
    let mut warnings = Vec::new();
    let mut rotation = Rotation::None;
    let mut eeprom = Eeprom::None;
    let mut model = None;
    let mut custom = None;
    let mut geometry = None;
    if let Some(header) = header {
        geometry = header.geometry;
        rotation = header.rotation;
        eeprom = header.eeprom;
        model = header.model;
        custom = header.custom;
        warnings.extend(header.warning);
        if let Some(api) = header.sd_api {
            return Err(ResolveError::UnsupportedHardware(api));
        }
    }
    if let Some(fact) = fact {
        if format == Format::Lnx
            && (geometry != Some(fact.geometry)
                || fact.eeprom.is_some_and(|known| known != eeprom)
                || rotation != fact.rotation)
        {
            warnings.push(Warning::HeaderCatalogueMismatch);
        }
        geometry = Some(fact.geometry);
        eeprom = fact.eeprom.unwrap_or(eeprom);
        rotation = fact.rotation;
    }
    let raw_boot_probe = if format == Format::Lyx {
        let probe = probe_raw_boot(payload);
        if let RawBootProbe::EpyxHeaderless { leading_zeros, .. } = probe {
            warnings.push(Warning::EpyxHeaderless(leading_zeros));
        }
        probe
    } else {
        RawBootProbe::Unrecognized
    };
    let geometry = match options.geometry.or(geometry) {
        Some(geometry) => geometry,
        None if format == Format::Lyx => raw_geometry(payload.len())?,
        None if format == Format::Bll => Geometry::EMPTY,
        None => return Err(ResolveError::InvalidImage(HeaderError::Geometry)),
    };
    if geometry.banks.iter().any(|bank| !bank.valid())
        || (format != Format::Bll
            && geometry
                .banks
                .iter()
                .all(|bank| bank.kind == BankKind::Unused))
    {
        return Err(ResolveError::InvalidImage(HeaderError::Geometry));
    }
    if (format != Format::Bll && payload.len() > geometry.rom_capacity()) || payload.len() > MAX_ROM
    {
        return Err(ResolveError::InvalidImage(HeaderError::PayloadSize));
    }
    Ok(Resolved {
        format,
        boot_mode,
        raw_boot_probe,
        board: BoardProfile {
            geometry,
            eeprom: options.eeprom.unwrap_or(eeprom),
        },
        rotation: options.rotation.unwrap_or(rotation),
        model: options.model.or(model),
        required_model: model,
        custom,
        warnings,
        catalogue: fact,
        image_sha1,
        payload_sha1,
        payload_sha256: Sha256::digest(payload).into(),
        image,
        payload,
    })
}

fn parse_bll(image: &[u8]) -> Result<(u16, u16, &[u8]), HeaderError> {
    if image.len() < BLL_HEADER_LEN {
        return Err(HeaderError::Truncated);
    }
    if !image.starts_with(&[0x80, 0x08]) || &image[6..10] != b"BS93" {
        return Err(HeaderError::Magic);
    }
    if image.len() == BLL_HEADER_LEN {
        return Err(HeaderError::Truncated);
    }
    let load_addr = u16::from_be_bytes([image[2], image[3]]);
    let total_len = u16::from_be_bytes([image[4], image[5]]);
    let total = usize::from(total_len);
    if total <= BLL_HEADER_LEN {
        return Err(HeaderError::PayloadSize);
    }
    if image.len() < total {
        return Err(HeaderError::Truncated);
    }
    let payload_len = total_len - 10;
    if usize::from(load_addr) + usize::from(payload_len) > BLL_RAM_LIMIT {
        return Err(HeaderError::BllAddressRange);
    }
    Ok((load_addr, payload_len, &image[BLL_HEADER_LEN..total]))
}

fn encrypted_frame_blocks(slice: &[u8]) -> Option<u8> {
    let first = *slice.first()?;
    if first == 0 {
        return None;
    }
    let blocks = 256u16 - u16::from(first);
    if !(1..=5).contains(&blocks) {
        return None;
    }
    let needed = 1 + 51 * usize::from(blocks);
    (slice.len() >= needed).then(|| blocks.to_le_bytes()[0])
}

/// Structurally classify a raw `.lyx` buffer for either a stock encrypted boot
/// frame at offset `0` or an Epyx headerless development cart (`410` or `512`
/// leading `$00` bytes; `U-2258`).
#[must_use]
pub fn probe_raw_boot(bytes: &[u8]) -> RawBootProbe {
    if bytes.len() > 410 && bytes[..410].iter().all(|&b| b == 0) {
        if let Some(blocks) = encrypted_frame_blocks(&bytes[410..]) {
            return RawBootProbe::EpyxHeaderless {
                leading_zeros: 410,
                blocks,
            };
        }
        if bytes.len() > 512
            && bytes[410..512].iter().all(|&b| b == 0)
            && let Some(blocks) = encrypted_frame_blocks(&bytes[512..])
        {
            return RawBootProbe::EpyxHeaderless {
                leading_zeros: 512,
                blocks,
            };
        }
    }
    if let Some(blocks) = encrypted_frame_blocks(bytes) {
        return RawBootProbe::StockBootFrame { blocks };
    }
    RawBootProbe::Unrecognized
}

/// Verify and decrypt a stock encrypted first-stage boot frame (`M = C^3 mod N`)
/// using a caller-supplied 51-byte big-endian RSA public modulus.
///
/// `TopEmu` embeds zero copyrighted boot ROM bytes; callers supply the modulus
/// from an owner-provided boot ROM or synthetic test fixture.
#[must_use]
pub fn verify_rsa_boot_frame(bytes: &[u8], modulus: &[u8; 51]) -> Option<Vec<u8>> {
    if modulus.iter().all(|&b| b == 0) {
        return None;
    }
    let blocks = usize::from(encrypted_frame_blocks(bytes)?);
    let mut acc = 0u8;
    let mut plain = Vec::with_capacity(blocks * 50);
    for chunk in bytes[1..1 + blocks * 51].chunks_exact(51) {
        let mut block = [0u8; 51];
        block.copy_from_slice(chunk);
        let decrypted = rsa_cube_mod_51(&block, modulus);
        if decrypted[50] != 0x15 {
            return None;
        }
        for &delta in &decrypted[..50] {
            acc = acc.wrapping_add(delta);
            plain.push(acc);
        }
    }
    (acc == 0).then_some(plain)
}

fn rsa_cube_mod_51(base: &[u8; 51], modulus: &[u8; 51]) -> [u8; 51] {
    let reduced = reduce_mod_51(*base, modulus);
    let squared = mod_mul_51(&reduced, &reduced, modulus);
    mod_mul_51(&squared, &reduced, modulus)
}

fn reduce_mod_51(value: [u8; 51], modulus: &[u8; 51]) -> [u8; 51] {
    let mut rem = [0u8; 51];
    for byte in value {
        for bit in (0..8).rev() {
            let mut carry = u16::from((byte >> bit) & 1);
            for slot in rem.iter_mut().rev() {
                let shifted = (u16::from(*slot) << 1) | carry;
                *slot = shifted.to_le_bytes()[0];
                carry = shifted >> 8;
            }
            if carry != 0 || rem >= *modulus {
                sub_51(&mut rem, modulus);
            }
        }
    }
    rem
}

fn mod_mul_51(a: &[u8; 51], b: &[u8; 51], modulus: &[u8; 51]) -> [u8; 51] {
    let mut acc = [0u8; 51];
    for &byte in b {
        for bit in (0..8).rev() {
            acc = mod_add_51(&acc, &acc, modulus);
            if (byte >> bit) & 1 != 0 {
                acc = mod_add_51(&acc, a, modulus);
            }
        }
    }
    acc
}

fn mod_add_51(a: &[u8; 51], b: &[u8; 51], modulus: &[u8; 51]) -> [u8; 51] {
    let mut sum = [0u8; 51];
    let mut carry = 0u16;
    for i in (0..51).rev() {
        let total = u16::from(a[i]) + u16::from(b[i]) + carry;
        sum[i] = total.to_le_bytes()[0];
        carry = total >> 8;
    }
    if carry != 0 || sum >= *modulus {
        sub_51(&mut sum, modulus);
    }
    sum
}

fn sub_51(lhs: &mut [u8; 51], rhs: &[u8; 51]) {
    let mut borrow = 0i16;
    for i in (0..51).rev() {
        let diff = i16::from(lhs[i]) - i16::from(rhs[i]) - borrow;
        if diff < 0 {
            lhs[i] = (diff + 256).to_le_bytes()[0];
            borrow = 1;
        } else {
            lhs[i] = diff.to_le_bytes()[0];
            borrow = 0;
        }
    }
}

fn raw_geometry(len: usize) -> Result<Geometry, ResolveError> {
    if len == 65_536 {
        return Ok(Geometry::standard(256, 0, false));
    }
    if !matches!(len, 131_072 | 262_144 | 524_288 | 1_048_576) {
        return Err(ResolveError::Foreign(Foreign::NotCartridge));
    }
    let mut candidates = Vec::new();
    for audin in [false, true] {
        for bank0 in STANDARD_PAGES.into_iter().skip(1) {
            for bank1 in STANDARD_PAGES {
                let geometry = Geometry::standard(bank0, bank1, audin);
                if geometry.rom_capacity() == len {
                    candidates.push(geometry);
                }
            }
        }
    }
    Err(ResolveError::AmbiguousRawGeometry(candidates))
}

fn parse_header(
    image: &[u8],
    format: Format,
    options: ResolveOptions,
) -> Result<Header<'_>, HeaderError> {
    let (bytes, payload) = image
        .split_at_checked(HEADER_LEN)
        .ok_or(HeaderError::Truncated)?;
    if payload.is_empty() {
        return Err(HeaderError::Truncated);
    }
    let lnx2 = format == Format::Lnx2;
    if bytes[..4] != *if lnx2 { b"LNX2" } else { b"LYNX" } {
        return Err(HeaderError::Magic);
    }
    if bytes[8..10] != [1, 0] {
        return Err(HeaderError::Version);
    }
    if bytes[0x3b] & !1 != 0 || bytes[0x3d] != 0 || (!lnx2 && bytes[0x3e] != 0) {
        return Err(HeaderError::Flags);
    }
    let flag = bytes[0x3b] & 1 != 0;
    let geometry = if lnx2 {
        Some(Geometry {
            banks: [bytes[4], bytes[5], bytes[6], bytes[7]].map(parse_bank),
        })
    } else {
        let bank0 = u16::from_le_bytes([bytes[4], bytes[5]]);
        let bank1 = u16::from_le_bytes([bytes[6], bytes[7]]);
        let valid =
            STANDARD_PAGES.contains(&bank0) && (STANDARD_PAGES.contains(&bank1) || bank1 == 32);
        valid.then(|| Geometry::legacy(bank0, bank1, flag))
    };
    let (rotation, warning) = match bytes[0x3a] {
        0 => (Rotation::None, None),
        1 => (Rotation::Cw90, None),
        2 => (Rotation::Ccw90, None),
        byte => (Rotation::None, Some(Warning::InvalidRotation(byte))),
    };
    let eeprom_byte = bytes[0x3c];
    let eeprom = parse_eeprom(eeprom_byte).or(options.eeprom.ok_or(HeaderError::Eeprom))?;
    let sd_api = if eeprom_byte & 0x40 == 0 {
        if bytes[0x3f] != 0 {
            return Err(HeaderError::SdApi);
        }
        None
    } else {
        match bytes[0x3f] {
            0 => Some(SdApi::GameDrive),
            1 => Some(SdApi::ElCheapoSd),
            _ => return Err(HeaderError::SdApi),
        }
    };
    Ok(Header {
        payload,
        geometry,
        rotation,
        eeprom,
        sd_api,
        model: (lnx2 && flag).then_some(Model::LynxII),
        custom: lnx2.then_some(bytes[0x3e]),
        warning,
    })
}

fn parse_bank(descriptor: u8) -> Bank {
    let kind = match descriptor >> 6 {
        0 => return Bank::UNUSED,
        1 => BankKind::PersistentRam,
        2 => BankKind::Ram,
        _ => BankKind::Rom,
    };
    Bank {
        kind,
        blocks: 2 << ((descriptor >> 3) & 7),
        page_size: 16 << (descriptor & 7),
    }
}

fn parse_eeprom(byte: u8) -> Result<Eeprom, HeaderError> {
    if byte & 0x38 != 0 {
        return Err(HeaderError::Eeprom);
    }
    let org = if byte & 0x80 == 0 {
        EepromOrg::X16
    } else {
        EepromOrg::X8
    };
    let chip = match byte & 7 {
        0 if org == EepromOrg::X16 => return Ok(Eeprom::None),
        0 | 1 => EepromChip::C46,
        2 => EepromChip::C56,
        3 => EepromChip::C66,
        4 => EepromChip::C76,
        5 => EepromChip::C86,
        _ => return Err(HeaderError::Eeprom),
    };
    Ok(Eeprom::Microwire(chip, org))
}

impl From<HeaderError> for ResolveError {
    fn from(error: HeaderError) -> Self {
        Self::InvalidImage(error)
    }
}
