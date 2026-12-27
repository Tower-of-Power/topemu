// SPDX-License-Identifier: MPL-2.0
//! Cartridge family identification from a byte prefix and optional host hints.

use sha1::{Digest, Sha1};

pub use top_families::Family;

use crate::{Image, ImageError, a2600, a7800, cart_envelope, jaguar, lynx, nes, ngp, sms};

/// A file this build recognises and does not run, named by its contents
/// (or, for a disc's text files, its extension).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Foreign {
    Empty,
    NotCartridge,
    Firmware,
    InvalidImage(ImageError),
    Archive(&'static str),
    MegaCdDisc,
    /// A `.cue`, `.m3u` or `.chd`: a disc, or a description of one.
    DiscFile(&'static str),
    S32x,
    /// Another console's image, positively identified by its header.
    OtherSystem(&'static str),
    /// A file under an extension only the Jaguar uses, whose contents are no
    /// Jaguar cartridge or executable.
    NotJaguar,
}

/// Ordinary identification prefix, covering the Master System check at
/// `$7ff0` and an SMD image's first `$4200` bytes. Known headerless boards
/// require the entire image to verify their digest.
pub const HEAD: usize = crate::gb::HEAD;

/// Conventional cartridge extensions of the older resolvers, used when
/// selecting archive members. Declared families add their extensions through
/// [`top_families::Claims`]; [`has_rom_extension`] checks both. BLL objects
/// require a signature.
pub const ROM_EXTENSIONS: &[&str] = &[
    "md", "bin", "gen", "smd", "32x", "68k", "sgd", "rom", "mgd", "sms", "gg", "sg", "sg1000",
    "sc", "sc3000", "a26", "ngp", "ngc", "npc", "gb", "gbc", "cgb", "sgb", "lnx", "lyx", "o",
    "sfc", "smc", "swc", "fig", "nes", "unf", "unif", "fds", "qd", "a52", "car", "a78", "pce",
    "sgx", "gba", "agb", "mb", "j64", "jag", "abs", "cof", "int", "itv", "vb", "chf", "col", "z64",
    "n64", "v64",
];

/// Whether an extension warrants inspecting an archive member.
#[must_use]
pub fn has_rom_extension(extension: &str) -> bool {
    ROM_EXTENSIONS
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
        || Family::ALL.iter().any(|family| {
            let claims = family.claims();
            claims.has_extension(extension) || claims.has_shared_extension(extension)
        })
        || a2600::mapper_extension(extension).is_some()
}

/// A candidate for the full-image board-table lookup. The erased header and
/// length only limit I/O. They cannot establish a cartridge's identity.
#[must_use]
pub fn needs_board_digest(head: &[u8], len: u64) -> bool {
    cfg!(feature = "board-exceptions")
        && len == 0x8_0000
        && head
            .get(0x100..0x200)
            .is_some_and(|h| h.iter().all(|&b| b == 0xff))
}

#[cfg(feature = "board-exceptions")]
fn known_board(bytes: &[u8], len: u64) -> bool {
    bytes.len() as u64 == len
        && needs_board_digest(bytes, len)
        && crate::profiles::headerless_xband(bytes)
}

#[cfg(not(feature = "board-exceptions"))]
fn known_board(_: &[u8], _: u64) -> bool {
    false
}

/// Optional filename hints from a host. Classification itself uses no paths or I/O.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileName<'a> {
    pub base: Option<&'a str>,
    pub extension: Option<&'a str>,
}

impl FileName<'_> {
    fn has_extension(self, extension: &str) -> bool {
        self.extension
            .is_some_and(|hint| hint.eq_ignore_ascii_case(extension))
    }

    fn check_supported(self) -> Result<(), Foreign> {
        // Pocket Challenge V2 uses the ASWAN SoC with a 9-button keypad,
        // pin-strapped row-1 boot (4000:0010), no internal EEPROM, and KARNAK
        // cartridges whose footer byte 13 matches Bandai 2001 (ADR-0051 §9,
        // U-4388). It is not yet a declared desktop system.
        if self
            .extension
            .is_some_and(crate::wswan::is_pocket_challenge_v2_extension)
        {
            return Err(Foreign::OtherSystem("Pocket Challenge V2"));
        }
        Ok(())
    }
}

/// Legacy MD recognition distinguishes a known foreign format from bytes
/// that simply lack MD evidence. The latter can still be an SMS/GG payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MdEvidenceError {
    Foreign(Foreign),
    Unclassified,
    InvalidImage(ImageError),
    EightBit,
    Headerless(Family),
}

impl From<MdEvidenceError> for Foreign {
    fn from(error: MdEvidenceError) -> Self {
        match error {
            MdEvidenceError::Foreign(reason) => reason,
            MdEvidenceError::Unclassified => Self::NotCartridge,
            MdEvidenceError::InvalidImage(error) => Self::InvalidImage(error),
            MdEvidenceError::EightBit => Self::OtherSystem("Master System or Game Gear"),
            MdEvidenceError::Headerless(family) => Self::OtherSystem(family.label()),
        }
    }
}

/// Check whether a file can be a Mega Drive cartridge, before board selection.
/// Known headerless exceptions require all bytes. Other images use the prefix.
/// The scanner also uses the returned header for display metadata.
///
/// # Errors
/// Returns the identified reason when the file is not a Mega Drive cartridge.
pub fn identify(name: FileName<'_>, head: &[u8], len: u64) -> Result<Option<[u8; 0x200]>, Foreign> {
    name.check_supported()?;
    let hints = a7800::hints(head, len);
    if matches!(hints.role, Some(a7800::MediaRole::Firmware(_))) {
        return Err(Foreign::Firmware);
    }
    if hints.header || hints.role.is_some() || name.has_extension("a78") {
        return Err(Foreign::OtherSystem(Family::Atari7800.label()));
    }
    if nes::corrections::known_headerless(head, len) {
        return Err(Foreign::OtherSystem("NES"));
    }
    if known_board(head, len) {
        return Ok(None);
    }
    if let Some(family) = cart_header_family(name, head, len) {
        return Err(Foreign::OtherSystem(family.label()));
    }
    if a5200_extension(name) {
        return Err(Foreign::OtherSystem(Family::Atari5200.label()));
    }
    if gba_extension(name) {
        return Err(Foreign::OtherSystem(Family::GameBoyAdvance.label()));
    }
    if let Some(family) = declared_foreign(name, head, len) {
        return Err(Foreign::OtherSystem(family.label()));
    }
    if n64_extension(name) || crate::n64::has_magic(head) {
        return Err(Foreign::OtherSystem(Family::N64.label()));
    }
    if name.has_extension("vb") {
        return Err(Foreign::OtherSystem(Family::VirtualBoy.label()));
    }
    if name.has_extension("chf") || crate::channelf::is_container(head) {
        return Err(Foreign::OtherSystem(Family::Channelf.label()));
    }
    if intv_extension(name)
        || (intv_evidence(head, len).is_some()
            && !head.get(0x100..0x110).is_some_and(has_md_signature))
    {
        return Err(Foreign::OtherSystem(Family::Intellivision.label()));
    }
    let jaguar = jaguar::classify(name.extension, head, len).is_some();
    if jaguar_extension(name) {
        return Err(if jaguar {
            Foreign::OtherSystem(Family::Jaguar.label())
        } else {
            Foreign::NotJaguar
        });
    }
    let result = identify_md(name, head, len);
    // A shared extension: a header of its own outranks this evidence. An
    // interleaved or copier image shows it only once put in order.
    let header = match &result {
        Ok(Some(header)) => header.as_slice(),
        _ => head,
    };
    if jaguar
        && matches!(
            result,
            Ok(_) | Err(MdEvidenceError::Unclassified | MdEvidenceError::InvalidImage(_))
        )
        && !header.get(0x100..0x110).is_some_and(has_md_signature)
    {
        return Err(Foreign::OtherSystem(Family::Jaguar.label()));
    }
    result.map_err(Foreign::from)
}

#[allow(clippy::too_many_lines)] // Sequential magic and signature guards for legacy MD probing.
fn identify_md(
    name: FileName<'_>,
    head: &[u8],
    len: u64,
) -> Result<Option<[u8; 0x200]>, MdEvidenceError> {
    let foreign = MdEvidenceError::Foreign;
    let head = &head[..head.len().min(HEAD)];
    if head.is_empty() {
        return Err(foreign(Foreign::Empty));
    }
    let at = |offset: usize, tag: &[u8]| head.get(offset..offset + tag.len()) == Some(tag);
    for (magic, kind) in [
        (b"PK\x03\x04".as_slice(), "ZIP"),
        (b"PK\x05\x06", "ZIP"),
        (b"7z\xbc\xaf\x27\x1c", "7z"),
        (b"\x1f\x8b", "gzip"),
        (b"Rar!\x1a\x07", "RAR"),
    ] {
        if at(0, magic) {
            return Err(foreign(Foreign::Archive(kind)));
        }
    }
    if at(0, b"MComprHD") {
        return Err(foreign(Foreign::DiscFile("CHD")));
    }
    // A 2048-byte-sector image starts with the system ID; a raw 2352-byte
    // one has the 16-byte sync and header first.
    if at(0, b"SEGADISCSYSTEM") || at(0x10, b"SEGADISCSYSTEM") {
        return Err(foreign(Foreign::MegaCdDisc));
    }
    // Common non-cartridge formats found alongside games.
    if [
        b"\x89PNG\r\n\x1a\n".as_slice(),
        b"\xff\xd8\xff",
        b"GIF87a",
        b"GIF89a",
        b"II*\0",
        b"MM\0*",
        b"fLaC",
        b"OggS\0",
        b"ID3",
        b"%PDF-",
        b"\xca\xfe\xba\xbe", // Java class file.
    ]
    .iter()
    .any(|magic| at(0, magic))
        || (at(0, b"RIFF") && [b"WEBP", b"WAVE", b"AVI "].iter().any(|tag| at(8, *tag)))
        || (at(0, b"\x7fELF") && !a2600::arm_elf_header(head))
        || (at(0, b"BM") && at(6, &[0; 4]))
        || is_iso_media(head, len)
        || is_mpeg_audio(head, len)
    {
        return Err(foreign(Foreign::NotCartridge));
    }
    reject_lynx_media_for_md(head, len)?;
    if name.has_extension("a78") {
        return Err(foreign(Foreign::OtherSystem(Family::Atari7800.label())));
    }
    if is_text(head, len) {
        return Err(foreign(if name.has_extension("cue") {
            Foreign::DiscFile("cue")
        } else if name.has_extension("m3u") {
            Foreign::DiscFile("m3u")
        } else {
            Foreign::NotCartridge
        }));
    }
    let raw = match Image::header_from_prefix(head, len) {
        Ok(raw) => raw,
        Err(error) => return Err(MdEvidenceError::InvalidImage(error)),
    };
    let normalized = raw.as_ref().map_or(head, |header| header.as_slice());
    let system = normalized.get(0x100..0x110).unwrap_or_default();
    if is_firmware(name, head, normalized, len) {
        return Err(foreign(Foreign::Firmware));
    }
    if system.starts_with(b"SEGA 32X") {
        return Err(foreign(Foreign::S32x));
    }
    if has_md_signature(system) {
        return Ok(raw);
    }
    if at(0, b"NES\x1a") {
        return Err(foreign(Foreign::OtherSystem("NES")));
    }
    if at(0, b"FDS\x1a") || at(0, b"\x01*NINTENDO-HVC*") {
        return Err(foreign(Foreign::OtherSystem("Famicom Disk System")));
    }
    if at(0x104, &[0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d]) {
        return Err(foreign(Foreign::OtherSystem("Game Boy")));
    }
    if at(4, &[0x24, 0xff, 0xae, 0x51, 0x69, 0x9a]) {
        return Err(foreign(Foreign::OtherSystem("Game Boy Advance")));
    }
    // HuCards have no header, so the name is the only evidence. Every positive
    // signature above outranks it, as do the ones checked here.
    if (name.has_extension("pce") || name.has_extension("sgx"))
        && ![0x7ff0, 0x3ff0, 0x1ff0].iter().any(|&o| at(o, b"TMR SEGA"))
        && !a2600::catalogue_match(head, len)
    {
        // The Sega checks reject a `HuCard`, which the routes of
        // `Family::PcEngine` and `Family::SuperGrafx` accept.
        return Err(foreign(Foreign::OtherSystem(Family::PcEngine.label())));
    }
    if let Some(family) = sg_family(name) {
        return Err(MdEvidenceError::Headerless(family));
    }
    let has_vectors = has_68000_vectors(normalized, len);
    let master_system_name = name.has_extension("sms") || name.has_extension("gg");
    if [0x7ff0, 0x3ff0, 0x1ff0].iter().any(|&o| at(o, b"TMR SEGA"))
        && (master_system_name || !has_vectors)
    {
        return Err(MdEvidenceError::EightBit);
    }
    if has_vectors {
        Ok(raw)
    } else {
        Err(MdEvidenceError::Unclassified)
    }
}

fn reject_lynx_media_for_md(head: &[u8], len: u64) -> Result<(), MdEvidenceError> {
    if len == lynx::BOOT_ROM_LEN
        && head.len() as u64 == len
        && lynx::BOOT_ROM_SHA1.contains(&alloc::format!("{:x}", Sha1::digest(head)).as_str())
    {
        return Err(MdEvidenceError::Foreign(Foreign::Firmware));
    }
    if (len > 64 && (head.starts_with(b"LYNX") || head.starts_with(b"LNX2")))
        || lynx::has_bll_signature(head, len)
    {
        return Err(MdEvidenceError::Foreign(Foreign::OtherSystem(
            Family::Lynx.label(),
        )));
    }
    Ok(())
}

impl From<sms::System> for Family {
    fn from(system: sms::System) -> Self {
        match system {
            sms::System::MasterSystem => Self::MasterSystem,
            sms::System::GameGear => Self::GameGear,
            sms::System::Sg1000 => Self::Sg1000,
            sms::System::Sc3000 => Self::Sc3000,
        }
    }
}

const fn is_atari(family: Family) -> bool {
    matches!(
        family,
        Family::Atari2600 | Family::Atari5200 | Family::Atari8Bit
    )
}

fn sg_family(name: FileName<'_>) -> Option<Family> {
    [
        (["sg", "sg1000"], Family::Sg1000),
        (["sc", "sc3000"], Family::Sc3000),
    ]
    .into_iter()
    .find_map(|(extensions, family)| {
        extensions
            .into_iter()
            .any(|ext| name.has_extension(ext))
            .then_some(family)
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclaredSystem {
    Supported(Family),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FamilyChoice {
    #[default]
    Auto,
    Explicit(Family),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FamilyError {
    Ambiguous {
        first: Family,
        second: Family,
    },
    /// A headerless Atari candidate needs an explicit family choice.
    AmbiguousAtari,
    Foreign(Foreign),
}

impl core::fmt::Display for FamilyError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Ambiguous { first, second } => {
                write!(
                    out,
                    "Choose a cartridge system ({} or {}).",
                    first.label(),
                    second.label()
                )
            }
            Self::AmbiguousAtari => {
                out.write_str("Choose a cartridge system for this possible Atari image. Automatic Atari 7800 detection needs an A78 header or a known hash.")
            }
            Self::Foreign(reason) => write!(out, "Unidentified cartridge: {reason:?}"),
        }
    }
}

impl core::error::Error for FamilyError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FamilyProvenance {
    BoardProfile,
    Catalogue,
    Explicit,
    Declaration,
    Header,
    Extension,
    Vectors,
}

/// Evidence shared by scan, Open and callers with only a memory buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent evidence flags shared across content scanning and open paths"
)]
pub struct FamilyCandidates {
    pub extension: Option<Family>,
    pub sega_header: Option<sms::Header>,
    pub md_header: bool,
    pub md_vectors: bool,
    pub declaration: Option<Family>,
    /// A caller's declaration that disagrees with a full-image inventory.
    /// Keep it until resolution so archive scans can retain the candidate.
    other_declaration: Option<Family>,
    known_md_board: bool,
    /// A recognised Pocket header at offset zero (ADR-0019 "Content, model
    /// and firmware resolution"). The file name never supplies it.
    ngp: Option<ngp::Header>,
    /// A recognised Game Boy cartridge header (`$0104` logo prefix and `$0143`
    /// CGB flag, ADR-0025 §7). The file name never overrides it.
    gb_header: Option<Family>,
    /// An iNES or UNIF header, or a verified raw PRG + CHR layout (ADR-0029 §6.2).
    nes: Option<FamilyProvenance>,
    /// A recognised fwNES (`FDS\x1a`) or Quick Disk (`\x01*NINTENDO-HVC*`) header (ADR-0029 §6.2).
    fds_header: bool,
    atari: AtariEvidence,
    a7800: Option<FamilyProvenance>,
    a7800_footer: bool,
    md_error: Option<MdEvidenceError>,
    gba_explicit_name: bool,
    /// The family named by a `CART` envelope, for either Atari cartridge line.
    cart_header: Option<Family>,
    /// The contents are a Jaguar cartridge or executable ([`jaguar`]).
    jaguar: bool,
    /// A `ColecoVision` cartridge header under a name that says nothing.
    coleco: bool,
    /// First declared family whose mark or evidence matched the prefix
    /// (ADR-0064 §5).
    declared_marked: Option<Family>,
    /// Second declared family whose mark or evidence also matched, for
    /// [`FamilyError::Ambiguous`].
    declared_marked_second: Option<Family>,
    /// First two declared families claiming the file's extension in
    /// `shared_extensions`.
    shared_extension: Option<(Family, Family)>,
    /// The file starts as a Nintendo 64 cartridge does.
    n64: bool,
    /// The whole image is a known Intellivision cartridge, or the prefix
    /// starts an Intellicart container ([`intv_evidence`]).
    intv: Option<FamilyProvenance>,
    /// The prefix starts a `.chf` container of the Channel F.
    channelf: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FamilyResolution {
    pub family: Family,
    pub provenance: FamilyProvenance,
    pub conflicting_hints: bool,
}

/// The detected payload and the explicitly requested converter host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartridgeLaunch {
    pub payload: FamilyResolution,
    pub pbc: bool,
}

pub const PBC_KEY: &str = "pbc";
pub const PBC_LABEL: &str = "Mega Drive with Power Base Converter";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AtariEvidence {
    None,
    Candidate,
    Catalogue,
}

impl FamilyCandidates {
    fn with_inventory(mut self, inventory: Option<Family>) -> Self {
        if let Some(family) = inventory {
            self.other_declaration = self
                .declaration
                .replace(family)
                .filter(|&old| old != family);
        }
        self
    }

    /// The full image matches the headerless USA XBAND board profile.
    #[must_use]
    pub const fn is_xband(self) -> bool {
        self.known_md_board
    }

    /// Select a host while retaining the SMS payload family for the converter.
    ///
    /// # Errors
    /// Rejects identified foreign media, including MD and GG payloads for PBC.
    pub fn resolve_launch(
        self,
        choice: FamilyChoice,
        pbc: bool,
    ) -> Result<CartridgeLaunch, FamilyError> {
        let payload = if pbc {
            if let Some(family) = self.cart_header {
                return Err(FamilyError::Foreign(Foreign::OtherSystem(family.label())));
            }
            let foreign = [
                (self.extension == Some(Family::Atari7800)).then_some(Family::Atari7800),
                self.has_lynx_header().then_some(Family::Lynx),
                self.declared_marked,
                self.n64.then_some(Family::N64),
                self.intv.map(|_| Family::Intellivision),
                self.channelf.then_some(Family::Channelf),
                self.a7800.map(|_| Family::Atari7800),
                (self.atari == AtariEvidence::Catalogue).then_some(Family::Atari2600),
                self.known_md_board.then_some(Family::MegaDrive),
                self.ngp.map(|_| Family::NeoGeoPocket),
                self.gb_header,
                self.nes.map(|_| Family::Nes),
                self.fds_header.then_some(Family::Fds),
            ];
            if let Some(family) = foreign.into_iter().flatten().next() {
                return Err(FamilyError::Foreign(Foreign::OtherSystem(family.label())));
            }
            if self.md_error == Some(MdEvidenceError::Foreign(Foreign::S32x))
                || self.extension == Some(Family::S32x)
            {
                return Err(FamilyError::Foreign(Foreign::S32x));
            }
            let payload = self.resolve(FamilyChoice::Explicit(Family::MasterSystem))?;
            let foreign = if self.md_header || self.declaration == Some(Family::MegaDrive) {
                Some("Mega Drive")
            } else if self.extension == Some(Family::GameGear)
                || self.declaration == Some(Family::GameGear)
                || self.sega_header.and_then(sms::Header::system) == Some(sms::System::GameGear)
            {
                Some("Game Gear")
            } else {
                [self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .find(|family| {
                        !matches!(
                            family,
                            Family::MasterSystem
                                | Family::MegaDrive
                                | Family::GameGear
                                | Family::S32x
                        )
                    })
                    .map(Family::label)
            };
            if let Some(system) = foreign {
                return Err(FamilyError::Foreign(Foreign::OtherSystem(system)));
            }
            payload
        } else {
            self.resolve(choice)?
        };
        Ok(CartridgeLaunch { payload, pbc })
    }

    fn resolve_adapter(
        self,
        choice: FamilyChoice,
        adapter_header: bool,
    ) -> Result<FamilyResolution, FamilyError> {
        let sg = |family| matches!(family, Family::Sg1000 | Family::Sc3000);
        let sg_hint = [self.extension, self.declaration]
            .into_iter()
            .flatten()
            .find(|&family| sg(family));
        let auto_hint = sg_hint.or(self.extension.filter(|&family| family == Family::Atari2600));
        match (choice, auto_hint) {
            (FamilyChoice::Explicit(family), _) if sg(family) => Ok(FamilyResolution {
                family,
                provenance: FamilyProvenance::Explicit,
                conflicting_hints: true,
            }),
            (FamilyChoice::Explicit(second), _) if second != Family::S32x => {
                Err(FamilyError::Ambiguous {
                    first: Family::S32x,
                    second,
                })
            }
            (FamilyChoice::Auto, Some(first)) => Err(FamilyError::Ambiguous {
                first,
                second: Family::S32x,
            }),
            _ => Ok(FamilyResolution {
                family: Family::S32x,
                provenance: if adapter_header {
                    FamilyProvenance::Header
                } else {
                    FamilyProvenance::Extension
                },
                conflicting_hints: false,
            }),
        }
    }

    fn resolve_atari(self, choice: FamilyChoice, adapter_header: bool) -> Option<FamilyResolution> {
        if !adapter_header && matches!(self.md_error, Some(MdEvidenceError::Foreign(_))) {
            return None;
        }
        let catalogue = self.atari == AtariEvidence::Catalogue;
        let named = self.extension == Some(Family::Atari2600);
        let (family, provenance) = match choice {
            FamilyChoice::Explicit(family) if family == Family::Atari2600 || catalogue || named => {
                (family, FamilyProvenance::Explicit)
            }
            FamilyChoice::Auto if catalogue => (Family::Atari2600, FamilyProvenance::Catalogue),
            _ => return None,
        };
        Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: [
                self.extension,
                self.declaration,
                (self.md_header || self.known_md_board).then_some(Family::MegaDrive),
                adapter_header.then_some(Family::S32x),
                self.sega_header
                    .and_then(sms::Header::system)
                    .map(Family::from),
                catalogue.then_some(Family::Atari2600),
            ]
            .into_iter()
            .flatten()
            .any(|hint| hint != family),
        })
    }

    /// Resolve the collected hints or apply a supported pre-load override.
    ///
    /// # Errors
    /// Returns typed disagreement or an unidentified/foreign cartridge.
    pub fn resolve(self, choice: FamilyChoice) -> Result<FamilyResolution, FamilyError> {
        if choice == FamilyChoice::Auto
            && let (Some(first), Some(second)) = (self.other_declaration, self.declaration)
        {
            return Err(FamilyError::Ambiguous { first, second });
        }
        let mut result = self.resolve_hints(choice)?;
        result.conflicting_hints |= self.other_declaration.is_some();
        Ok(result)
    }

    fn resolve_hints(self, choice: FamilyChoice) -> Result<FamilyResolution, FamilyError> {
        if choice == FamilyChoice::Auto && self.extension == Some(Family::Jaguar) && !self.jaguar {
            return Err(FamilyError::Foreign(Foreign::NotJaguar));
        }
        let gba = Family::GameBoyAdvance;
        if choice == FamilyChoice::Explicit(gba) || self.extension == Some(gba) {
            let explicit = choice == FamilyChoice::Explicit(gba);
            if explicit && !self.gba_explicit_name && self.extension != Some(gba) {
                return Err(FamilyError::Foreign(Foreign::NotCartridge));
            }
            if explicit || choice == FamilyChoice::Auto {
                return Ok(FamilyResolution {
                    family: gba,
                    provenance: if explicit {
                        FamilyProvenance::Explicit
                    } else {
                        FamilyProvenance::Extension
                    },
                    conflicting_hints: self.declaration.is_some_and(|family| family != gba)
                        || self.strong_family_hint().is_some()
                        || self.a7800.is_some(),
                });
            }
        }
        if let Some(result) = self.resolve_atari8(choice)? {
            return Ok(result);
        }
        // A78 reserves the route even for malformed envelopes.
        let named = self.extension == Some(Family::Atari7800);
        let explicit = choice == FamilyChoice::Explicit(Family::Atari7800);
        let legacy = self.resolve_other(choice);
        let competing = self.strong_family_hint();
        if choice == FamilyChoice::Auto
            && !named
            && self.a7800.is_some()
            && let Some(second) = competing
        {
            return Err(FamilyError::Ambiguous {
                first: Family::Atari7800,
                second,
            });
        }
        let provenance = if explicit {
            Some(FamilyProvenance::Explicit)
        } else if named {
            self.a7800.or(Some(FamilyProvenance::Extension))
        } else if choice == FamilyChoice::Auto {
            self.a7800.or_else(|| {
                (self.declaration == Some(Family::Atari7800))
                    .then_some(FamilyProvenance::Declaration)
            })
        } else {
            None
        };
        if let Some(provenance) = provenance {
            return Ok(FamilyResolution {
                family: Family::Atari7800,
                provenance,
                conflicting_hints: competing.is_some()
                    || [self.extension, self.declaration]
                        .into_iter()
                        .flatten()
                        .any(|hint| hint != Family::Atari7800)
                    || matches!(choice, FamilyChoice::Explicit(family) if family != Family::Atari7800),
            });
        }
        if choice == FamilyChoice::Auto
            && self.a7800_footer
            && legacy == Err(FamilyError::Foreign(Foreign::NotCartridge))
        {
            return Err(FamilyError::AmbiguousAtari);
        }
        legacy.map(|mut resolution| {
            resolution.conflicting_hints |= self.a7800.is_some();
            resolution
        })
    }

    fn resolve_atari8(self, choice: FamilyChoice) -> Result<Option<FamilyResolution>, FamilyError> {
        let a8 = Family::Atari8Bit;
        let (family, provenance) = match choice {
            FamilyChoice::Explicit(family) if family == a8 => (family, FamilyProvenance::Explicit),
            FamilyChoice::Auto => match (self.cart_header, self.declaration) {
                (Some(header), _) => (header, FamilyProvenance::Header),
                (_, Some(family)) if family == a8 => (family, FamilyProvenance::Declaration),
                _ => return Ok(None),
            },
            FamilyChoice::Explicit(_) => return Ok(None),
        };
        let mut conflicts = [
            self.cart_header,
            self.extension,
            self.declaration,
            self.strong_family_hint(),
            self.a7800.map(|_| Family::Atari7800),
        ]
        .into_iter()
        .flatten()
        .filter(|&other| other != family);
        let competing = conflicts.next();
        if choice == FamilyChoice::Auto
            && let Some(second) = competing
        {
            return Err(FamilyError::Ambiguous {
                first: family,
                second,
            });
        }
        Ok(Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: competing.is_some(),
        }))
    }

    fn strong_family_hint(self) -> Option<Family> {
        [
            (self.md_header || self.known_md_board).then_some(Family::MegaDrive),
            (self.md_error == Some(MdEvidenceError::Foreign(Foreign::S32x)))
                .then_some(Family::S32x),
            (self.atari == AtariEvidence::Catalogue).then_some(Family::Atari2600),
            self.sega_header
                .and_then(sms::Header::system)
                .map(Family::from),
            self.gb_header,
            self.ngp.map(|h| {
                if h.color {
                    Family::NeoGeoPocketColor
                } else {
                    Family::NeoGeoPocket
                }
            }),
            self.nes.map(|_| Family::Nes),
            self.fds_header.then_some(Family::Fds),
            self.has_lynx_header().then_some(Family::Lynx),
            self.declared_marked,
            self.n64.then_some(Family::N64),
            (self.intv == Some(FamilyProvenance::Catalogue)).then_some(Family::Intellivision),
            self.channelf.then_some(Family::Channelf),
        ]
        .into_iter()
        .flatten()
        .next()
    }

    fn resolve_other(self, choice: FamilyChoice) -> Result<FamilyResolution, FamilyError> {
        if let Some(resolution) = self.resolve_lynx(choice) {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_declared(choice)? {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_marked(Family::N64, self.n64, choice) {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_intv(choice) {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_channelf(choice) {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_jaguar(choice) {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_coleco(choice) {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_by_name(Family::VirtualBoy, choice) {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_pocket(choice)? {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_game_boy(choice)? {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_nes(choice)? {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_fds(choice)? {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_snes(choice)? {
            return Ok(resolution);
        }
        if let Some(resolution) = self.resolve_pce(choice)? {
            return Ok(resolution);
        }
        let adapter_header = self.md_error == Some(MdEvidenceError::Foreign(Foreign::S32x));
        if let Some(resolution) = self.resolve_atari(choice, adapter_header) {
            return Ok(resolution);
        }
        let sega = self.resolve_sega(choice, adapter_header);
        // Two bytes are weak evidence: only an image nothing else claims.
        if choice == FamilyChoice::Auto
            && self.coleco
            && self.declaration.is_none()
            && self.a7800.is_none()
            && matches!(
                sega,
                Err(FamilyError::AmbiguousAtari
                    | FamilyError::Foreign(Foreign::NotCartridge | Foreign::InvalidImage(_)))
            )
        {
            return Ok(FamilyResolution {
                family: Family::Coleco,
                provenance: FamilyProvenance::Header,
                conflicting_hints: false,
            });
        }
        sega
    }

    /// Declared cartridge detection (ADR-0064 §5.2).
    fn resolve_declared(
        self,
        choice: FamilyChoice,
    ) -> Result<Option<FamilyResolution>, FamilyError> {
        let md_foreign = matches!(self.md_error, Some(MdEvidenceError::Foreign(_)));
        let marked = |family| {
            self.declared_marked == Some(family) || self.declared_marked_second == Some(family)
        };
        let may_join =
            |family: Family| family.claims().is_declared() && (marked(family) || !md_foreign);
        if let FamilyChoice::Explicit(family) = choice {
            if !may_join(family) {
                return Ok(None);
            }
            let yields = family.claims().name == top_families::Name::Yields;
            let competing = yields
                && (self.strong_family_hint().is_some_and(|hint| hint != family)
                    || self.a7800.is_some());
            return Ok(Some(FamilyResolution {
                family,
                provenance: FamilyProvenance::Explicit,
                conflicting_hints: competing
                    || [self.extension, self.declaration]
                        .into_iter()
                        .flatten()
                        .any(|hint| hint != family),
            }));
        }
        if let (Some(first), Some(second)) = (self.declared_marked, self.declared_marked_second) {
            return Err(FamilyError::Ambiguous { first, second });
        }
        if let Some(family) = self.declared_marked {
            return Ok(Some(FamilyResolution {
                family,
                provenance: FamilyProvenance::Header,
                conflicting_hints: [self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .any(|hint| hint != family),
            }));
        }
        if md_foreign {
            return Ok(None);
        }
        let competing = self.strong_family_hint().is_some() || self.a7800.is_some();
        if let Some(family) = self.extension
            && family.claims().is_declared()
        {
            let yields = family.claims().name == top_families::Name::Yields;
            if !yields || !competing {
                return Ok(Some(FamilyResolution {
                    family,
                    provenance: FamilyProvenance::Extension,
                    conflicting_hints: (yields && competing)
                        || [self.extension, self.declaration]
                            .into_iter()
                            .flatten()
                            .any(|hint| hint != family),
                }));
            }
        }
        if let Some((first, second)) = self.shared_extension
            && !competing
        {
            return Err(FamilyError::Ambiguous { first, second });
        }
        if let Some(family) = self.declaration
            && family.claims().is_declared()
            && family.claims().database
        {
            return Ok(Some(FamilyResolution {
                family,
                provenance: FamilyProvenance::Declaration,
                conflicting_hints: [self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .any(|hint| hint != family),
            }));
        }
        Ok(None)
    }

    /// Identify `ColecoVision` for routing. The board loader decides whether
    /// the image fits a cartridge. A filename does not outrank the contents
    /// of another system.
    fn resolve_coleco(self, choice: FamilyChoice) -> Option<FamilyResolution> {
        let coleco = Family::Coleco;
        if matches!(
            self.md_error,
            Some(MdEvidenceError::Foreign(reason)) if reason != Foreign::NotCartridge
        ) {
            return None;
        }
        let other = self.strong_family_hint();
        let provenance = match choice {
            FamilyChoice::Explicit(family) if family == coleco => FamilyProvenance::Explicit,
            FamilyChoice::Auto if other.is_some() => return None,
            FamilyChoice::Auto if self.extension == Some(coleco) => FamilyProvenance::Extension,
            FamilyChoice::Auto if self.declaration == Some(coleco) => FamilyProvenance::Declaration,
            _ => return None,
        };
        Some(FamilyResolution {
            family: coleco,
            provenance,
            conflicting_hints: [self.extension, self.declaration, other]
                .into_iter()
                .flatten()
                .any(|family| family != coleco),
        })
    }

    fn has_lynx_header(self) -> bool {
        self.md_error
            == Some(MdEvidenceError::Foreign(Foreign::OtherSystem(
                Family::Lynx.label(),
            )))
    }

    /// Identify Lynx for routing. The Lynx media loader owns container validity
    /// and raw geometry. A filename hint cannot supersede positive evidence.
    fn resolve_lynx(self, choice: FamilyChoice) -> Option<FamilyResolution> {
        let header = self.has_lynx_header();
        if !header && matches!(self.md_error, Some(MdEvidenceError::Foreign(_))) {
            return None;
        }
        let provenance = match choice {
            FamilyChoice::Explicit(Family::Lynx) => FamilyProvenance::Explicit,
            FamilyChoice::Auto if header => FamilyProvenance::Header,
            FamilyChoice::Auto if self.extension == Some(Family::Lynx) => {
                FamilyProvenance::Extension
            }
            FamilyChoice::Auto if self.declaration == Some(Family::Lynx) => {
                FamilyProvenance::Declaration
            }
            _ => return None,
        };
        Some(FamilyResolution {
            family: Family::Lynx,
            provenance,
            conflicting_hints: self.extension.is_some_and(|family| family != Family::Lynx)
                || self
                    .declaration
                    .is_some_and(|family| family != Family::Lynx),
        })
    }

    /// The header mark names the family under any file name. The name stands
    /// for an image whose mark is absent, as in some Nintendo 64 homebrew.
    /// The console's own loader checks the image.
    fn resolve_marked(
        self,
        family: Family,
        marked: bool,
        choice: FamilyChoice,
    ) -> Option<FamilyResolution> {
        if !marked && matches!(self.md_error, Some(MdEvidenceError::Foreign(_))) {
            return None;
        }
        let provenance = match choice {
            FamilyChoice::Explicit(explicit) if explicit == family => FamilyProvenance::Explicit,
            FamilyChoice::Auto if marked => FamilyProvenance::Header,
            FamilyChoice::Auto if self.extension == Some(family) => FamilyProvenance::Extension,
            FamilyChoice::Auto if self.declaration == Some(family) => FamilyProvenance::Declaration,
            _ => return None,
        };
        Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: [self.extension, self.declaration]
                .into_iter()
                .flatten()
                .any(|hint| hint != family),
        })
    }

    /// The name or the player selects a family whose dumps have no signature:
    /// an Odyssey² dump is program code from its first byte and shares its
    /// sizes with Atari 2600 cartridges, and nothing in a Virtual Boy header is
    /// fixed. A signature of another system outranks the name. The cartridge
    /// decoder checks the length.
    fn resolve_by_name(self, family: Family, choice: FamilyChoice) -> Option<FamilyResolution> {
        if matches!(self.md_error, Some(MdEvidenceError::Foreign(_))) {
            return None;
        }
        let competing = self.strong_family_hint().is_some() || self.a7800.is_some();
        let provenance = match choice {
            FamilyChoice::Explicit(chosen) if chosen == family => FamilyProvenance::Explicit,
            FamilyChoice::Auto if self.extension == Some(family) && !competing => {
                FamilyProvenance::Extension
            }
            _ => return None,
        };
        Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: competing
                || [self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .any(|hint| hint != family),
        })
    }

    /// A known image counts under any file name. The mark of a container is
    /// three bytes, so any other evidence comes first. A plain image that is
    /// not known says nothing about itself: `.int` and `.itv` stand for it,
    /// and under `.bin` or `.rom` the player chooses the system.
    fn resolve_intv(self, choice: FamilyChoice) -> Option<FamilyResolution> {
        let family = Family::Intellivision;
        let known = self.intv == Some(FamilyProvenance::Catalogue);
        if !known && matches!(self.md_error, Some(MdEvidenceError::Foreign(_))) {
            return None;
        }
        let alone = self.strong_family_hint().is_none()
            && self.sega_header.is_none()
            && self.extension.is_none_or(|hint| hint == family);
        let provenance = match choice {
            FamilyChoice::Explicit(explicit) if explicit == family => FamilyProvenance::Explicit,
            FamilyChoice::Auto if known => FamilyProvenance::Catalogue,
            FamilyChoice::Auto if self.intv.is_some() && alone => FamilyProvenance::Header,
            FamilyChoice::Auto if self.extension == Some(family) => FamilyProvenance::Extension,
            FamilyChoice::Auto if self.declaration == Some(family) => FamilyProvenance::Declaration,
            _ => return None,
        };
        Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: [self.extension, self.declaration, self.strong_family_hint()]
                .into_iter()
                .flatten()
                .any(|hint| hint != family),
        })
    }

    /// The 16 characters of the container count under any file name. A plain
    /// dump has nothing of its own, whatever its name ends in.
    fn resolve_channelf(self, choice: FamilyChoice) -> Option<FamilyResolution> {
        let family = Family::Channelf;
        if !self.channelf {
            return self.resolve_by_name(family, choice);
        }
        let provenance = match choice {
            FamilyChoice::Explicit(explicit) if explicit == family => FamilyProvenance::Explicit,
            FamilyChoice::Auto => FamilyProvenance::Header,
            FamilyChoice::Explicit(_) => return None,
        };
        Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: [self.extension, self.declaration]
                .into_iter()
                .flatten()
                .any(|hint| hint != family),
        })
    }

    /// An extension of its own names the family once the contents agree
    /// ([`FamilyCandidates::resolve`] refuses the rest). Under `.rom`, which
    /// other systems use too, any other evidence comes first.
    fn resolve_jaguar(self, choice: FamilyChoice) -> Option<FamilyResolution> {
        let provenance = match choice {
            FamilyChoice::Explicit(Family::Jaguar) => FamilyProvenance::Explicit,
            FamilyChoice::Auto if self.extension == Some(Family::Jaguar) => {
                FamilyProvenance::Extension
            }
            FamilyChoice::Auto
                if self.jaguar
                    && self.strong_family_hint().is_none()
                    && self.sega_header.is_none()
                    && self
                        .declaration
                        .is_none_or(|family| family == Family::Jaguar)
                    && !matches!(self.md_error, Some(MdEvidenceError::Foreign(_))) =>
            {
                FamilyProvenance::Header
            }
            _ => return None,
        };
        Some(FamilyResolution {
            family: Family::Jaguar,
            provenance,
            conflicting_hints: self.md_header
                || self
                    .declaration
                    .is_some_and(|family| family != Family::Jaguar),
        })
    }

    /// Game Boy and Game Boy Color library rows over one native family
    /// (ADR-0025 §7). A recognised GB header selects DMG vs CGB independently
    /// of filename extension; `.gb`, `.gbc`, `.cgb` and `.sgb` resolve raw or
    /// custom-logo payloads when no stronger foreign signature applies.
    fn resolve_game_boy(
        self,
        choice: FamilyChoice,
    ) -> Result<Option<FamilyResolution>, FamilyError> {
        let hard_foreign = matches!(
            self.md_error,
            Some(MdEvidenceError::Foreign(reason))
                if !matches!(reason, Foreign::S32x | Foreign::OtherSystem("Game Boy"))
        );
        if hard_foreign {
            return Ok(None);
        }
        let adapter_header = self.md_error == Some(MdEvidenceError::Foreign(Foreign::S32x));
        let other = adapter_header
            .then_some(Family::S32x)
            .or_else(|| {
                self.sega_header
                    .and_then(sms::Header::system)
                    .map(Family::from)
            })
            .or_else(|| (self.md_header || self.known_md_board).then_some(Family::MegaDrive))
            .or_else(|| (self.atari == AtariEvidence::Catalogue).then_some(Family::Atari2600));
        let gb_extension = self.extension.filter(|family| family.is_game_boy());
        let (family, provenance) = match choice {
            FamilyChoice::Explicit(family) if family.is_game_boy() => {
                (family, FamilyProvenance::Explicit)
            }
            FamilyChoice::Auto => {
                if let Some(header) = self.gb_header {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: header,
                            second: competing,
                        });
                    }
                    if let Some(declared) = self.declaration
                        && !declared.is_game_boy()
                    {
                        return Err(FamilyError::Ambiguous {
                            first: declared,
                            second: header,
                        });
                    }
                    (header, FamilyProvenance::Header)
                } else if let Some(ext_family) = gb_extension {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: ext_family,
                            second: competing,
                        });
                    }
                    if let Some(declared) = self.declaration
                        && declared != ext_family
                    {
                        return Err(FamilyError::Ambiguous {
                            first: declared,
                            second: ext_family,
                        });
                    }
                    (ext_family, FamilyProvenance::Extension)
                } else if let Some(declared) = self.declaration
                    && declared.is_game_boy()
                {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: declared,
                            second: competing,
                        });
                    }
                    (declared, FamilyProvenance::Declaration)
                } else {
                    return Ok(None);
                }
            }
            FamilyChoice::Explicit(_) => return Ok(None),
        };
        Ok(Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: other.is_some()
                || [self.gb_header, self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .any(|hint| hint != family),
        }))
    }

    /// NES / Famicom cartridges routed by iNES / NES 2.0 (`NES\x1a`) or UNIF
    /// (`UNIF`) header, exact raw payload, `.nes` / `.unf` / `.unif` extension, explicit choice,
    /// or launcher declaration. Detailed container, timing, console, and board
    /// validation belong to `top_cart::nes::loader` (ADR-0029 §6.2).
    fn resolve_nes(self, choice: FamilyChoice) -> Result<Option<FamilyResolution>, FamilyError> {
        let hard_foreign = matches!(
            self.md_error,
            Some(MdEvidenceError::Foreign(reason))
                if !matches!(reason, Foreign::S32x | Foreign::OtherSystem("NES"))
        );
        if hard_foreign {
            return Ok(None);
        }
        let adapter_header = self.md_error == Some(MdEvidenceError::Foreign(Foreign::S32x));
        let other = adapter_header
            .then_some(Family::S32x)
            .or_else(|| {
                self.sega_header
                    .and_then(sms::Header::system)
                    .map(Family::from)
            })
            .or_else(|| (self.md_header || self.known_md_board).then_some(Family::MegaDrive))
            .or_else(|| (self.atari == AtariEvidence::Catalogue).then_some(Family::Atari2600));
        let provenance = match choice {
            FamilyChoice::Explicit(Family::Nes) => FamilyProvenance::Explicit,
            FamilyChoice::Auto => {
                if let Some(source) = self.nes {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: Family::Nes,
                            second: competing,
                        });
                    }
                    if let Some(declared) = self.declaration
                        && declared != Family::Nes
                    {
                        return Err(FamilyError::Ambiguous {
                            first: declared,
                            second: Family::Nes,
                        });
                    }
                    source
                } else if self.extension == Some(Family::Nes) {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: Family::Nes,
                            second: competing,
                        });
                    }
                    if let Some(declared) = self.declaration
                        && declared != Family::Nes
                    {
                        return Err(FamilyError::Ambiguous {
                            first: declared,
                            second: Family::Nes,
                        });
                    }
                    FamilyProvenance::Extension
                } else if self.declaration == Some(Family::Nes) {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: Family::Nes,
                            second: competing,
                        });
                    }
                    FamilyProvenance::Declaration
                } else {
                    return Ok(None);
                }
            }
            FamilyChoice::Explicit(_) => return Ok(None),
        };
        Ok(Some(FamilyResolution {
            family: Family::Nes,
            provenance,
            conflicting_hints: other.is_some()
                || [self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .any(|hint| hint != Family::Nes),
        }))
    }

    /// Famicom Disk System disks routed by fwNES (`FDS\x1a`) or Quick Disk
    /// (`\x01*NINTENDO-HVC*`) header, `.fds` / `.qd` extension, explicit
    /// choice, or launcher declaration (ADR-0029 §§1.3–1.4, 6.2).
    fn resolve_fds(self, choice: FamilyChoice) -> Result<Option<FamilyResolution>, FamilyError> {
        let hard_foreign = matches!(
            self.md_error,
            Some(MdEvidenceError::Foreign(reason))
                if !matches!(
                    reason,
                    Foreign::S32x | Foreign::OtherSystem("Famicom Disk System")
                )
        );
        if hard_foreign {
            return Ok(None);
        }
        let adapter_header = self.md_error == Some(MdEvidenceError::Foreign(Foreign::S32x));
        let other = adapter_header
            .then_some(Family::S32x)
            .or_else(|| {
                self.sega_header
                    .and_then(sms::Header::system)
                    .map(Family::from)
            })
            .or_else(|| (self.md_header || self.known_md_board).then_some(Family::MegaDrive))
            .or_else(|| (self.atari == AtariEvidence::Catalogue).then_some(Family::Atari2600));
        let provenance = match choice {
            FamilyChoice::Explicit(Family::Fds) => FamilyProvenance::Explicit,
            FamilyChoice::Auto => {
                if self.fds_header {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: Family::Fds,
                            second: competing,
                        });
                    }
                    if let Some(declared) = self.declaration
                        && declared != Family::Fds
                    {
                        return Err(FamilyError::Ambiguous {
                            first: declared,
                            second: Family::Fds,
                        });
                    }
                    FamilyProvenance::Header
                } else if self.extension == Some(Family::Fds) {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: Family::Fds,
                            second: competing,
                        });
                    }
                    if let Some(declared) = self.declaration
                        && declared != Family::Fds
                    {
                        return Err(FamilyError::Ambiguous {
                            first: declared,
                            second: Family::Fds,
                        });
                    }
                    FamilyProvenance::Extension
                } else if self.declaration == Some(Family::Fds) {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: Family::Fds,
                            second: competing,
                        });
                    }
                    FamilyProvenance::Declaration
                } else {
                    return Ok(None);
                }
            }
            FamilyChoice::Explicit(_) => return Ok(None),
        };
        Ok(Some(FamilyResolution {
            family: Family::Fds,
            provenance,
            conflicting_hints: other.is_some()
                || [self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .any(|hint| hint != Family::Fds),
        }))
    }

    /// Super Nintendo / Super Famicom cartridges routed by `.sfc`, `.smc`,
    /// `.swc`, `.fig` extension, explicit choice, or launcher declaration.
    /// Detailed copier-header, interleave, and board validation belong to
    /// `top_content::snes` (ADR-0028 §8).
    fn resolve_snes(self, choice: FamilyChoice) -> Result<Option<FamilyResolution>, FamilyError> {
        let hard_foreign = matches!(
            self.md_error,
            Some(MdEvidenceError::Foreign(reason)) if reason != Foreign::S32x
        );
        if hard_foreign {
            return Ok(None);
        }
        let adapter_header = self.md_error == Some(MdEvidenceError::Foreign(Foreign::S32x));
        let other = adapter_header
            .then_some(Family::S32x)
            .or_else(|| {
                self.sega_header
                    .and_then(sms::Header::system)
                    .map(Family::from)
            })
            .or_else(|| (self.md_header || self.known_md_board).then_some(Family::MegaDrive))
            .or_else(|| (self.atari == AtariEvidence::Catalogue).then_some(Family::Atari2600));
        let provenance = match choice {
            FamilyChoice::Explicit(Family::Snes) => FamilyProvenance::Explicit,
            FamilyChoice::Auto => {
                if self.extension == Some(Family::Snes) {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: Family::Snes,
                            second: competing,
                        });
                    }
                    if let Some(declared) = self.declaration
                        && declared != Family::Snes
                    {
                        return Err(FamilyError::Ambiguous {
                            first: declared,
                            second: Family::Snes,
                        });
                    }
                    FamilyProvenance::Extension
                } else if self.declaration == Some(Family::Snes) {
                    if let Some(competing) = other {
                        return Err(FamilyError::Ambiguous {
                            first: Family::Snes,
                            second: competing,
                        });
                    }
                    FamilyProvenance::Declaration
                } else {
                    return Ok(None);
                }
            }
            FamilyChoice::Explicit(_) => return Ok(None),
        };
        Ok(Some(FamilyResolution {
            family: Family::Snes,
            provenance,
            conflicting_hints: other.is_some()
                || [self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .any(|hint| hint != Family::Snes),
        }))
    }

    /// `HuCard` images have no header, so the file name, a manifest
    /// declaration or an explicit choice is the only evidence. Positive
    /// evidence of another system makes that a question, never a guess.
    fn resolve_pce(self, choice: FamilyChoice) -> Result<Option<FamilyResolution>, FamilyError> {
        let hard_foreign = matches!(
            self.md_error,
            Some(MdEvidenceError::Foreign(reason))
                if reason != Foreign::S32x && reason != Foreign::OtherSystem(Family::PcEngine.label())
        );
        if hard_foreign {
            return Ok(None);
        }
        let other = (self.md_error == Some(MdEvidenceError::Foreign(Foreign::S32x)))
            .then_some(Family::S32x)
            .or_else(|| {
                self.sega_header
                    .and_then(sms::Header::system)
                    .map(Family::from)
            })
            .or_else(|| (self.md_header || self.known_md_board).then_some(Family::MegaDrive))
            .or_else(|| (self.atari == AtariEvidence::Catalogue).then_some(Family::Atari2600));
        let (family, provenance) = match choice {
            FamilyChoice::Explicit(family) if family.is_pc_engine() => {
                (family, FamilyProvenance::Explicit)
            }
            FamilyChoice::Auto => {
                let (family, provenance) = if let Some(family) =
                    self.extension.filter(|family| family.is_pc_engine())
                {
                    (family, FamilyProvenance::Extension)
                } else if let Some(family) = self.declaration.filter(|family| family.is_pc_engine())
                {
                    (family, FamilyProvenance::Declaration)
                } else {
                    return Ok(None);
                };
                if let Some(competing) = other {
                    return Err(FamilyError::Ambiguous {
                        first: family,
                        second: competing,
                    });
                }
                if let Some(declared) = self.declaration
                    && declared != family
                {
                    return Err(FamilyError::Ambiguous {
                        first: declared,
                        second: family,
                    });
                }
                (family, provenance)
            }
            FamilyChoice::Explicit(_) => return Ok(None),
        };
        Ok(Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: other.is_some()
                || [self.extension, self.declaration]
                    .into_iter()
                    .flatten()
                    .any(|hint| hint != family),
        }))
    }

    /// The Pocket families. A licensed header at offset zero selects the row
    /// its mode byte names; an explicit choice or a manifest declaration is
    /// validated later, when the cartridge is staged. A Sega-only payload
    /// stays Sega whatever the file is called.
    fn resolve_pocket(self, choice: FamilyChoice) -> Result<Option<FamilyResolution>, FamilyError> {
        let sega = self
            .sega_header
            .and_then(sms::Header::system)
            .map(Family::from)
            .or_else(|| (self.md_header || self.known_md_board).then_some(Family::MegaDrive));
        let row = |header: ngp::Header| {
            if header.color {
                Family::NeoGeoPocketColor
            } else {
                Family::NeoGeoPocket
            }
        };
        let (family, provenance) = match choice {
            FamilyChoice::Explicit(family) if family.is_pocket() => {
                (family, FamilyProvenance::Explicit)
            }
            FamilyChoice::Auto => match (self.ngp, self.declaration) {
                (Some(header), _) => {
                    if let Some(other) = sega {
                        return Err(FamilyError::Ambiguous {
                            first: row(header),
                            second: other,
                        });
                    }
                    (row(header), FamilyProvenance::Header)
                }
                (None, Some(declared)) if declared.is_pocket() => {
                    (declared, FamilyProvenance::Declaration)
                }
                _ => return Ok(None),
            },
            FamilyChoice::Explicit(_) => return Ok(None),
        };
        Ok(Some(FamilyResolution {
            family,
            provenance,
            conflicting_hints: sega.is_some()
                || self.ngp.is_some_and(|header| row(header) != family),
        }))
    }

    fn resolve_sega(
        self,
        choice: FamilyChoice,
        adapter_header: bool,
    ) -> Result<FamilyResolution, FamilyError> {
        if adapter_header
            || !self.known_md_board
                && self.extension == Some(Family::S32x)
                && self.md_error.is_none()
        {
            return self.resolve_adapter(choice, adapter_header);
        }
        if let Some(MdEvidenceError::Foreign(reason)) = self.md_error {
            return Err(FamilyError::Foreign(reason));
        }
        let eight_bit = self
            .sega_header
            .and_then(sms::Header::system)
            .map(Family::from);
        let disagreement = |first, second| FamilyError::Ambiguous { first, second };
        let resolution = |family, provenance| FamilyResolution {
            family,
            provenance,
            conflicting_hints: (family == Family::MegaDrive
                && provenance == FamilyProvenance::Header
                && self.extension == Some(family)
                && self.sega_header.is_some())
                || [
                    self.extension,
                    self.declaration,
                    eight_bit,
                    (self.md_header
                        || self.known_md_board
                        || self.md_vectors && eight_bit.is_none() && self.extension.is_none())
                    .then_some(Family::MegaDrive),
                ]
                .into_iter()
                .flatten()
                .any(|hint| hint != family),
        };
        if let FamilyChoice::Explicit(family) = choice {
            return Ok(resolution(family, FamilyProvenance::Explicit));
        }
        if self.known_md_board {
            let atari_extension = self.extension.filter(|&family| is_atari(family));
            if let Some(other) = atari_extension.or(self.declaration)
                && other != Family::MegaDrive
            {
                return Err(disagreement(other, Family::MegaDrive));
            }
            return Ok(resolution(
                Family::MegaDrive,
                FamilyProvenance::BoardProfile,
            ));
        }
        let discrete = |family| matches!(family, Family::Sg1000 | Family::Sc3000);
        if let Some(MdEvidenceError::InvalidImage(error)) = self.md_error
            && (self.extension.is_some_and(discrete) || self.declaration.is_some_and(discrete))
        {
            return Err(FamilyError::Foreign(Foreign::InvalidImage(error)));
        }
        let md = self.md_header.then_some(Family::MegaDrive);
        let header = match (self.extension, md, eight_bit) {
            (Some(Family::MegaDrive), Some(md), _) => Some(md),
            (Some(extension), _, Some(header)) if extension == header => Some(header),
            (Some(extension), _, Some(header)) | (Some(extension), Some(header), None) => {
                return Err(disagreement(extension, header));
            }
            (None, Some(md), Some(header)) => return Err(disagreement(md, header)),
            _ => eight_bit.or(md),
        };
        let inferred = header
            .map(|family| (family, FamilyProvenance::Header))
            .or_else(|| {
                // MD filenames remain subject to the existing loader's
                // signature/vector validation; they are not enough alone.
                self.extension
                    .filter(|family| *family != Family::MegaDrive)
                    .map(|family| (family, FamilyProvenance::Extension))
            })
            .or_else(|| {
                // ADR-0015: even an unclassified Sega 8-bit header is
                // competing evidence. Vectors cannot supply its system.
                (self.md_vectors && self.sega_header.is_none())
                    .then_some((Family::MegaDrive, FamilyProvenance::Vectors))
            });
        if let Some(declared) = self.declaration {
            if let Some((inferred, _)) = inferred
                && declared != inferred
            {
                return Err(disagreement(declared, inferred));
            }
            if declared == Family::Atari2600 && inferred.is_none() {
                return Err(FamilyError::AmbiguousAtari);
            }
            return Ok(resolution(declared, FamilyProvenance::Declaration));
        }
        if inferred.is_none()
            && self.atari == AtariEvidence::Candidate
            && self.sega_header.is_none()
        {
            return Err(FamilyError::AmbiguousAtari);
        }
        inferred
            .map(|(family, source)| resolution(family, source))
            .ok_or(FamilyError::Foreign(match self.md_error {
                Some(MdEvidenceError::InvalidImage(error)) => Foreign::InvalidImage(error),
                _ => Foreign::NotCartridge,
            }))
    }
}

fn cart_raw_name(name: FileName<'_>) -> bool {
    name.extension.is_none() || name.has_extension("bin") || name.has_extension("rom")
}

fn cart_family(head: &[u8], len: u64) -> Option<Family> {
    let (_, header) = cart_envelope::split(head).ok()?;
    let header = header?;
    if len <= cart_envelope::HEADER_LEN as u64 || header.reserved != 0 {
        return None;
    }
    // A type ID routes the envelope to its family. The owning resolver
    // verifies checksum, payload geometry and mapper support.
    Some(
        if crate::a5200::Scheme::from_cart_type(header.type_id).is_some() {
            Family::Atari5200
        } else {
            Family::Atari8Bit
        },
    )
}

fn cart_header_family(name: FileName<'_>, head: &[u8], len: u64) -> Option<Family> {
    if name.has_extension("car") || cart_raw_name(name) {
        cart_family(head, len)
    } else {
        None
    }
}

fn gba_extension(name: FileName<'_>) -> bool {
    name.has_extension("gba") || name.has_extension("agb") || name.has_extension("mb")
}

fn a5200_extension(name: FileName<'_>) -> bool {
    name.has_extension("a52") || name.has_extension("car")
}

/// The two bytes the console's firmware looks for at the start of a cartridge
/// of an original or Activision board, in an image that fits.
fn coleco_header(name: FileName<'_>, head: &[u8], len: u64) -> bool {
    cart_raw_name(name)
        && ((0x1000..=0x8000).contains(&len) || len == 0x1_0000)
        && (head.starts_with(&[0xaa, 0x55]) || head.starts_with(&[0x55, 0xaa]))
}

/// The first declared family whose claims match `name` or `head` (ADR-0064 §5).
fn declared_foreign(name: FileName<'_>, head: &[u8], len: u64) -> Option<Family> {
    Family::ALL.iter().copied().find(|family| {
        let claims = family.claims();
        claims.is_declared()
            && (name
                .extension
                .is_some_and(|ext| claims.has_extension(ext) || claims.has_shared_extension(ext))
                || claims.has_mark(head, len))
    })
}

/// The first two declared families whose marks or evidence match `head`.
fn declared_marks(head: &[u8], len: u64) -> (Option<Family>, Option<Family>) {
    let mut matches = Family::ALL
        .iter()
        .copied()
        .filter(|family| family.claims().has_mark(head, len));
    (matches.next(), matches.next())
}

/// The first two declared families claiming `name.extension` as shared.
fn shared_extension_claimants(name: FileName<'_>) -> Option<(Family, Family)> {
    let ext = name.extension?;
    let mut matches = Family::ALL
        .iter()
        .copied()
        .filter(|family| family.claims().has_shared_extension(ext));
    Some((matches.next()?, matches.next()?))
}

fn n64_extension(name: FileName<'_>) -> bool {
    ["z64", "n64", "v64"]
        .into_iter()
        .any(|extension| name.has_extension(extension))
}

fn intv_extension(name: FileName<'_>) -> bool {
    name.has_extension("int") || name.has_extension("itv")
}

/// What the bytes say about an Intellivision cartridge: a known image, if all
/// of it is in the prefix, or the start of an Intellicart container.
fn intv_evidence(head: &[u8], len: u64) -> Option<FamilyProvenance> {
    if head.len() as u64 == len && crate::intv::maps::lookup(head).is_some() {
        Some(FamilyProvenance::Catalogue)
    } else {
        crate::intv::rom::has_mark(head).then_some(FamilyProvenance::Header)
    }
}

fn jaguar_extension(name: FileName<'_>) -> bool {
    name.extension.is_some_and(jaguar::owned_extension)
}

fn extension_family(name: FileName<'_>) -> Option<Family> {
    sg_family(name).or_else(|| {
        name.extension.and_then(|ext| {
            if ext.eq_ignore_ascii_case("a26") {
                Some(Family::Atari2600)
            } else if a5200_extension(name) {
                Some(Family::Atari5200)
            } else if ext.eq_ignore_ascii_case("a78") {
                Some(Family::Atari7800)
            } else if ext.eq_ignore_ascii_case("32x") {
                Some(Family::S32x)
            } else if ext.eq_ignore_ascii_case("pce") {
                Some(Family::PcEngine)
            } else if ext.eq_ignore_ascii_case("sgx") {
                Some(Family::SuperGrafx)
            } else if ext.eq_ignore_ascii_case("sms") {
                Some(Family::MasterSystem)
            } else if ext.eq_ignore_ascii_case("gg") {
                Some(Family::GameGear)
            } else if ext.eq_ignore_ascii_case("gb") || ext.eq_ignore_ascii_case("sgb") {
                Some(Family::GameBoy)
            } else if ext.eq_ignore_ascii_case("gbc") || ext.eq_ignore_ascii_case("cgb") {
                Some(Family::GameBoyColor)
            } else if gba_extension(name) {
                Some(Family::GameBoyAdvance)
            } else if let Some(family) = Family::ALL
                .iter()
                .copied()
                .find(|family| family.claims().has_extension(ext))
            {
                Some(family)
            } else if ext.eq_ignore_ascii_case("vb") {
                Some(Family::VirtualBoy)
            } else if ext.eq_ignore_ascii_case("chf") {
                Some(Family::Channelf)
            } else if jaguar_extension(name) {
                Some(Family::Jaguar)
            } else if ext.eq_ignore_ascii_case("col") {
                Some(Family::Coleco)
            } else if intv_extension(name) {
                Some(Family::Intellivision)
            } else if n64_extension(name) {
                Some(Family::N64)
            } else if ["sfc", "smc", "swc", "fig"]
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
            {
                Some(Family::Snes)
            } else if ["nes", "unf", "unif"]
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
            {
                Some(Family::Nes)
            } else if ["fds", "qd"]
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
            {
                Some(Family::Fds)
            } else if ["md", "gen", "smd"]
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
            {
                Some(Family::MegaDrive)
            } else {
                None
            }
        })
    })
}

/// Read cartridge hints from a scan prefix or a complete hash candidate.
/// A header can lie beyond [`HEAD`], as on large Game.com cartridges.
/// A declaration can come from the caller's manifest.
///
/// # Errors
/// Returns identification errors encountered while collecting hints.
pub fn identify_family(
    name: FileName<'_>,
    head: &[u8],
    len: u64,
    declared: Option<DeclaredSystem>,
) -> Result<FamilyCandidates, FamilyError> {
    name.check_supported().map_err(FamilyError::Foreign)?;
    let a7800 = a7800::hints(head, len);
    if matches!(a7800.role, Some(a7800::MediaRole::Firmware(_))) {
        return Err(FamilyError::Foreign(Foreign::Firmware));
    }
    let inventory = crate::tvboy::matches(head, len).then_some(Family::Tvboy);
    if name.has_extension("o") && !lynx::has_bll_signature(head, len) {
        return Err(FamilyError::Foreign(Foreign::NotCartridge));
    }
    let mut extension = extension_family(name);
    // Only the licensed form, and only from the bytes: a suffix invites
    // inspection but decides nothing.
    let pocket = ngp::classify_prefix(head, len, false, false).ok();
    let atari_catalogue = a2600::catalogue_match(head, len);
    let atari_suggestion = name.extension.and_then(a2600::mapper_extension).is_some()
        || a2600::suggests_family(head, len);
    let nes = nes_evidence(head, len);
    let known_md_board = known_board(head, len);
    let intv = intv_evidence(head, len);
    let count = usize::try_from(len).unwrap_or(usize::MAX).min(head.len());
    let (declared_marked, declared_marked_second) = declared_marks(&head[..count], len);
    let head = &head[..count.min(HEAD)];
    let legacy = identify_md(name, head, len);
    let gb_header = gb_header_family(head, len, name.extension);
    let fds_header =
        len >= 16 && (head.starts_with(b"FDS\x1a") || head.starts_with(b"\x01*NINTENDO-HVC*"));
    // Keep the existing MD recognition of verified copier formats. Sega
    // 8-bit metadata is parsed only from the extracted payload itself.
    let normalized = legacy
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map_or(head, <[u8; 0x200]>::as_slice);
    let sega_header = sms::Header::parse(head);
    let eight_bit = sega_header.and_then(sms::Header::system);
    let md_header = normalized
        .get(0x100..normalized.len().min(0x110))
        .is_some_and(|field| {
            field.starts_with(b"SEGA") || (legacy.is_ok() && has_md_signature(field))
        });
    let md_vectors = has_68000_vectors(normalized, len)
        && (legacy.is_ok()
            || matches!(extension, Some(Family::MasterSystem | Family::GameGear))
            || eight_bit.is_some());
    let foreign = matches!(legacy, Err(MdEvidenceError::Foreign(_)));
    if (name.has_extension("lnx") || name.has_extension("lyx"))
        && !foreign
        && !known_md_board
        && !md_header
        && sega_header.is_none()
        && pocket.is_none()
        && !atari_catalogue
    {
        extension = Some(Family::Lynx);
    }
    // `.car` names the 5200 unless the envelope says which line it is for.
    let cart_header = cart_header_family(name, head, len);
    if cart_header.is_some() && name.has_extension("car") {
        extension = None;
    }
    Ok(FamilyCandidates {
        jaguar: jaguar::classify(name.extension, head, len).is_some(),
        coleco: coleco_header(name, head, len),
        declared_marked,
        declared_marked_second,
        shared_extension: shared_extension_claimants(name),
        n64: crate::n64::has_magic(head),
        intv,
        channelf: crate::channelf::is_container(head),
        gba_explicit_name: name.extension.is_none() || name.has_extension("bin"),
        cart_header,
        extension,
        sega_header,
        md_header,
        md_vectors,
        declaration: declared.map(|DeclaredSystem::Supported(family)| family),
        other_declaration: None,
        known_md_board,
        ngp: pocket,
        gb_header,
        nes,
        fds_header,
        // A non-constant prefix may prompt a choice. It never selects Atari.
        atari: if atari_catalogue {
            AtariEvidence::Catalogue
        } else if atari_suggestion
            || (name.extension.is_none() || name.has_extension("bin"))
                && a2600::candidate_size(len)
                && head
                    .first()
                    .is_some_and(|first| head.iter().any(|byte| byte != first))
        {
            AtariEvidence::Candidate
        } else {
            AtariEvidence::None
        },
        a7800: if a7800.role.is_some() {
            Some(FamilyProvenance::Catalogue)
        } else {
            a7800.header.then_some(FamilyProvenance::Header)
        },
        a7800_footer: a7800.footer && (name.extension.is_none() || name.has_extension("bin")),
        md_error: if known_md_board { None } else { legacy.err() },
    }
    .with_inventory(inventory))
}

fn nes_evidence(head: &[u8], len: u64) -> Option<FamilyProvenance> {
    if len >= 16 && (head.starts_with(b"NES\x1a") || head.starts_with(b"UNIF")) {
        Some(FamilyProvenance::Header)
    } else {
        nes::corrections::known_headerless(head, len).then_some(FamilyProvenance::Catalogue)
    }
}

fn gb_header_family(head: &[u8], len: u64, extension: Option<&str>) -> Option<Family> {
    // Keep the CORE1 short signature for legacy callers. The native resolver
    // verifies a logo checksum before using that evidence for board selection.
    let label = crate::gb::prefix_label(head, len, extension).or_else(|| {
        if head.len() < 0x150
            || len < 0x150
            || matches!(len, 1008 | 2304)
            || head.get(0x104..0x10a) != Some(&[0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d])
        {
            return None;
        }
        Some(crate::gb::CgbSupport::from_flag(head[0x143]).label())
    })?;
    Some(match label {
        crate::gb::LibraryLabel::GameBoy => Family::GameBoy,
        crate::gb::LibraryLabel::GameBoyColor => Family::GameBoyColor,
    })
}

fn has_md_signature(field: &[u8]) -> bool {
    let start = field.iter().take_while(|&&byte| byte == b' ').count();
    field[start..].starts_with(b"SEGA")
}

fn is_iso_media(head: &[u8], len: u64) -> bool {
    if !matches!(
        head.get(4..8),
        Some(b"mdat" | b"moov" | b"wide" | b"free" | b"ftyp")
    ) {
        return false;
    }
    let Some(&size) = head.first_chunk() else {
        return false;
    };
    match u32::from_be_bytes(size) {
        0 => len >= 8, // The box extends to EOF.
        1 => head
            .get(8..)
            .and_then(<[u8]>::first_chunk)
            .is_some_and(|&size| (16..=len).contains(&u64::from_be_bytes(size))),
        size => (8..=len).contains(&u64::from(size)),
    }
}

fn is_mpeg_audio(head: &[u8], len: u64) -> bool {
    let Some((stream, size)) = mpeg_audio_frame(head) else {
        return false;
    };
    // A real stack pointer can start with the sync bits. Confirm that the
    // frame fills the file or ends at a compatible next frame header.
    size as u64 == len
        || head
            .get(size..)
            .and_then(mpeg_audio_frame)
            .is_some_and(|(next, _)| next == stream)
}

/// Stream fields and frame size for a header with a defined bitrate.
/// See the [MPEG header layout](https://samples.ffmpeg.org/A-codecs/sf/mpeg_header.html)
/// and [ITU-R BR.1352](https://www.itu.int/rec/R-REC-BR.1352).
fn mpeg_audio_frame(head: &[u8]) -> Option<([u8; 2], usize)> {
    let &[0xff, flags, format, mode] = head.first_chunk()? else {
        return None;
    };
    if flags & 0xe0 != 0xe0 || mode & 3 == 2 {
        return None;
    }
    let version = (flags >> 3) & 3;
    let layer = (flags >> 1) & 3;
    let divisor = match version {
        3 => 1,
        2 => 2,
        0 => 4,
        _ => return None,
    };
    let rates = match (version, layer) {
        (3, 3) => [
            32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
        ],
        (3, 2) => [
            32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
        ],
        (3, 1) => [
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ],
        (_, 3) => [
            32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
        ],
        (_, 1 | 2) => [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        _ => return None,
    };
    let bitrate = rates.get(usize::from(format >> 4).checked_sub(1)?)? * 1000;
    let sample_rate = [44_100, 48_000, 32_000].get(usize::from((format >> 2) & 3))? / divisor;
    let padding = usize::from((format >> 1) & 1);
    let size = match (version, layer) {
        (_, 3) => 4 * (12 * bitrate / sample_rate + padding),
        (0 | 2, 1) => 72 * bitrate / sample_rate + padding,
        _ => 144 * bitrate / sample_rate + padding,
    };
    Some(([flags & 0x1e, format & 0x0c], size))
}

fn is_text(head: &[u8], len: u64) -> bool {
    if is_utf16(head, len) {
        return true;
    }
    let text = match core::str::from_utf8(head) {
        Ok(text) => text,
        Err(error) if error.error_len().is_none() && len > head.len() as u64 => {
            core::str::from_utf8(&head[..error.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return false,
    };
    text.chars()
        .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
}

/// BOM plus valid UTF-16 is sufficient to exclude a text resource, even with
/// up to four stray controls/NULs in the prefix. Real headerless ROMs may use
/// aliased reset vectors, so tighten text recognition instead of restricting
/// their address high byte. The control limit avoids treating zero-filled
/// binary data as text just because its stack pointer starts with a BOM.
fn is_utf16(head: &[u8], len: u64) -> bool {
    let decode = match head.get(..2) {
        Some([0xff, 0xfe]) => u16::from_le_bytes,
        Some([0xfe, 0xff]) => u16::from_be_bytes,
        _ => return false,
    };
    let mut bytes = &head[2..];
    if bytes.len() % 2 != 0 {
        return false;
    }
    if len > head.len() as u64
        && bytes
            .last_chunk()
            .is_some_and(|&word| (0xd800..=0xdbff).contains(&decode(word)))
    {
        bytes = &bytes[..bytes.len() - 2];
    }
    let mut controls = 0;
    char::decode_utf16(bytes.chunks_exact(2).map(|word| decode([word[0], word[1]]))).all(|c| {
        c.is_ok_and(|c| {
            if c.is_control() && !matches!(c, '\n' | '\r' | '\t') {
                controls += 1;
            }
            controls <= 4
        })
    })
}

fn is_firmware(name: FileName<'_>, head: &[u8], normalized: &[u8], len: u64) -> bool {
    if len == 2048
        && name
            .base
            .is_some_and(|name| name.eq_ignore_ascii_case("svp.bin"))
    {
        return true;
    }
    if matches!(len, 64 | 256 | 1024 | 2048 | 2304) && head.len() as u64 == len {
        // The small firmware images fit entirely within the scan prefix.
        // Match the retail digests from the BIOS settings catalog.
        let digest = alloc::format!("{:x}", Sha1::digest(head));
        return matches!(
            (len, digest.as_str()),
            (64, "97e352553e94242ae823547cd853eecda55c20f0")
                | (
                    256,
                    "dbebd76a448447cb6e524ac3cb0fd19fc065d944"
                        | "8bd501e31921e9601788316dbd3ce9833a97bcbc"
                        | "4ed31ec6b0b175bb109c0eb5fd3d193da823339f"
                        | "4e68f9da03c310e84c523654b9026e51f26ce7f0"
                        | "aa2f50a77dfb4823da96ba99309085a3c6278515"
                        | "93407ea10d2f30ab96a314d8eca44fe160aea734"
                )
                | (1024, "4103668c1bbd66c5e24558e73d4f3f92061a109a")
                | (
                    2048,
                    "3f50b76b0529db7f79c396b5e808cc0786ffc311"
                        | "1e5b0b2441a4979b6966d942b20cc76c413b8c5e"
                        | "0b951ea9c6094b3c34e4f0b64d031c75c237564f"
                )
                | (
                    2304,
                    "df5a0d2d49de38fbd31cc2aab8e62c8550e655c0"
                        | "1293d68bf9643bc4f36954c1e80e38f39864528d"
                        | "fa5287e24b0fa533b3b5ef2b28a81245346c1a0f"
                )
        );
    }
    if len == crate::nes::fds::FDS_BIOS_LEN as u64 && head.len() as u64 == len {
        let digest = alloc::format!("{:x}", Sha1::digest(head));
        if matches!(
            digest.as_str(),
            "57fe1bdee955bb48d357e463ccbf129496930b62"
                | "af5af53f66982e749643fdf8b2acbb7d4d3ed229"
                | "e4e41472c454f928e53eb10e0509bf7d1146ecc1"
        ) {
            return true;
        }
    }
    // A Mega CD BIOS exceeds the scan prefix. Its header can identify it
    // without reading 128 KiB to compare a full-file digest.
    len == 128 * 1024
        && normalized.get(0x100..0x180).is_some_and(|header| {
            [
                b"MEGA-CD".as_slice(),
                b"MEGA CD",
                b"SEGA-CD",
                b"SEGA CD",
                b"CD-ROM SYSTEM",
            ]
            .iter()
            .any(|tag| {
                header
                    .windows(tag.len())
                    .any(|field| field.eq_ignore_ascii_case(tag))
            })
        })
}

/// Headerless images need a plausible reset pair and exception vector table.
/// Sample vectors 2–31. Unused vectors may be zero, and up to two entries
/// can hold other data without disqualifying the cartridge.
fn has_68000_vectors(head: &[u8], len: u64) -> bool {
    let Some(table) = head.get(..32 * 4) else {
        return false;
    };
    let mut vectors = table
        .chunks_exact(4)
        .map(|word| u32::from_be_bytes([word[0], word[1], word[2], word[3]]) & 0x00ff_ffff);
    let in_work_ram = |addr| (0x00e0_0000..=0x00ff_ffff).contains(&addr);
    let in_image = |addr| u64::from(addr) + 2 <= len;
    let sp = vectors.next().expect("stack vector");
    let pc = vectors.next().expect("reset vector");
    if sp % 2 != 0 || !in_work_ram(sp) || pc % 2 != 0 || pc < 8 || !in_image(pc) {
        return false;
    }
    vectors
        .filter(|&handler| {
            handler == 0 || (handler % 2 == 0 && (in_image(handler) || in_work_ram(handler)))
        })
        .count()
        >= 28
}

#[cfg(test)]
mod tests {
    #[test]
    fn tvboy_filename_keeps_both_atari_mapper_suffixes() {
        let identify = |extension| {
            let name = FileName {
                base: Some("game"),
                extension: Some(extension),
            };
            identify_family(name, &[0x86; 4096], 4096, None).unwrap()
        };
        for extension in ["tvboy", "TVB"] {
            assert_eq!(
                a2600::mapper_extension(extension),
                Some(a2600::Scheme::TvBoy)
            );
            let hints = identify(extension);
            assert_eq!(
                hints.resolve(FamilyChoice::Auto),
                Err(FamilyError::AmbiguousAtari)
            );
            let chosen = hints
                .resolve(FamilyChoice::Explicit(Family::Atari2600))
                .unwrap();
            assert_eq!(chosen.family, Family::Atari2600);
            assert!(!chosen.conflicting_hints);
        }
        assert_eq!(a2600::mapper_extension("ctvboy"), None);
        let gakken = identify("CTVBOY").resolve(FamilyChoice::Auto).unwrap();
        assert_eq!(gakken.family, Family::Tvboy);
        assert_eq!(gakken.provenance, FamilyProvenance::Extension);
        assert!(!gakken.conflicting_hints);
    }

    #[test]
    fn tvboy_inventory_does_not_erase_a_competing_declaration() {
        let candidate = |declared| {
            let name = FileName {
                base: None,
                extension: Some("bin"),
            };
            // Supply inventory evidence without a retail image.
            identify_family(name, &[0x86; 4096], 4096, declared)
                .unwrap()
                .with_inventory(Some(Family::Tvboy))
        };
        for declared in [None, Some(DeclaredSystem::Supported(Family::Tvboy))] {
            let hit = candidate(declared).resolve(FamilyChoice::Auto).unwrap();
            assert_eq!(hit.family, Family::Tvboy);
            assert_eq!(hit.provenance, FamilyProvenance::Declaration);
            assert!(!hit.conflicting_hints);
        }
        let hints = candidate(Some(DeclaredSystem::Supported(Family::Nes)));
        assert_eq!(
            hints.resolve(FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: Family::Nes,
                second: Family::Tvboy
            })
        );
        for family in [Family::Tvboy, Family::Nes] {
            let hit = hints.resolve(FamilyChoice::Explicit(family)).unwrap();
            assert_eq!(hit.family, family);
            assert_eq!(hit.provenance, FamilyProvenance::Explicit);
            assert!(hit.conflicting_hints);
        }
    }

    #[test]
    fn activision_header_is_weak_evidence_only_at_the_board_size() {
        let name = FileName {
            base: None,
            extension: Some("bin"),
        };
        let mut bytes = vec![0; 65536];
        bytes[..2].copy_from_slice(&[0x55, 0xaa]);
        let resolution = identify_family(name, &bytes, 65536, None)
            .unwrap()
            .resolve(FamilyChoice::Auto)
            .unwrap();
        assert_eq!(resolution.family, Family::Coleco);
        assert_eq!(resolution.provenance, FamilyProvenance::Header);
        assert!(!super::coleco_header(name, &bytes, 65535));
        assert!(!super::coleco_header(name, &bytes, 65537));
    }

    #[test]
    fn raw_nes_and_atari7800_bin_require_a_complete_catalogue_match() {
        let mut nes = vec![0xab; 32 * 1024];
        nes.resize(40 * 1024, 0x87);
        let mut atari = vec![0x56; 131_072];
        atari[131_071] = 0xab;
        for (mut bytes, family) in [(nes, Family::Nes), (atari, Family::Atari7800)] {
            let name = FileName {
                base: None,
                extension: Some("bin"),
            };
            let len = bytes.len() as u64;
            let probe = |data: &[u8]| {
                identify_family(name, data, len, None).and_then(|c| c.resolve(FamilyChoice::Auto))
            };
            let hit = probe(&bytes).unwrap();
            assert_eq!(hit.family, family);
            assert_eq!(hit.provenance, FamilyProvenance::Catalogue);
            assert!(matches!(
                identify(name, &bytes, len),
                Err(Foreign::OtherSystem(_))
            ));
            assert_ne!(probe(&bytes[..HEAD]), Ok(hit));
            *bytes.last_mut().unwrap() ^= 1;
            assert_ne!(probe(&bytes), Ok(hit));
        }
    }

    #[test]
    fn a78_extension_routes_even_a_malformed_envelope() {
        let name = FileName {
            base: Some("example.A78"),
            extension: Some("A78"),
        };
        let candidates = identify_family(name, &[0], 1, None).unwrap();
        let resolution = candidates.resolve(FamilyChoice::Auto).unwrap();
        assert_eq!(resolution.family, Family::Atari7800);
        assert_eq!(resolution.provenance, FamilyProvenance::Extension);
        assert_eq!(resolution.family.frame_cut(), 3);
        assert!(has_rom_extension("A78"));
    }

    #[test]
    fn wswan_names_select_one_family_but_pc2_needs_karnak() {
        let mut rom = vec![0; 0x1_0000];
        rom[0xfff0..0xfff5].copy_from_slice(&[0xea, 0, 0, 0, 0xf0]);
        for extension in ["ws", "WSC", "WsC"] {
            let name = FileName {
                base: None,
                extension: Some(extension),
            };
            assert!(has_rom_extension(extension));
            let found = identify_family(name, &rom, rom.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto)
                .unwrap();
            assert_eq!(found.family, Family::Wswan);
            assert_eq!(found.provenance, FamilyProvenance::Extension);
            assert_eq!(
                identify(name, &rom, rom.len() as u64),
                Err(Foreign::OtherSystem("WonderSwan"))
            );
        }
        for extension in ["pc2", "PC2", "pcv2", "PcV2"] {
            assert!(crate::wswan::is_pocket_challenge_v2_extension(extension));
            assert!(!has_rom_extension(extension));
            let name = FileName {
                base: None,
                extension: Some(extension),
            };
            assert_eq!(
                identify(name, &rom, rom.len() as u64),
                Err(Foreign::OtherSystem("Pocket Challenge V2"))
            );
            for declared in [None, Some(DeclaredSystem::Supported(Family::Wswan))] {
                assert!(matches!(
                    identify_family(name, &rom, rom.len() as u64, declared),
                    Err(FamilyError::Foreign(Foreign::OtherSystem(
                        "Pocket Challenge V2"
                    )))
                ));
            }
        }
        assert!(!crate::wswan::is_pocket_challenge_v2_extension("ws"));
        assert!(!crate::wswan::is_pocket_challenge_v2_extension("wsc"));
        let footer = crate::wswan::Footer::from_rom(&rom).unwrap();
        assert_eq!(footer.mapper(), Some(crate::wswan::Mapper::Bandai2001));
        assert_eq!(
            footer.mapper_for_pocket_challenge_v2(),
            Some(crate::wswan::Mapper::Karnak)
        );
    }

    #[test]
    fn gamecom_only_claims_the_mark_at_the_mapped_address() {
        let name = FileName {
            extension: Some("bin"),
            ..FileName::default()
        };
        let auto = FamilyChoice::Auto;
        let claims = |head: &[u8], len| {
            identify_family(name, head, len, None)
                .and_then(|hints| hints.resolve(auto))
                .is_ok_and(|found| found.family == Family::Gamecom)
        };
        let mut bytes = vec![0; 0x4_000e];
        bytes[5..14].copy_from_slice(b"TigerDMGC");
        assert!(claims(&bytes[..14], 0x1c_0000));
        assert!(!claims(&bytes, 0x20_0000));
        assert!(!claims(&bytes, 0x8001));
        bytes[5] ^= 1;
        bytes[0x4_0005..].copy_from_slice(b"TigerDMGC");
        assert!(!claims(&bytes, 0x1c_0000));
        assert!(!claims(&bytes, 0x20_0001));
        assert!(!claims(&bytes[..0x4_000d], 0x20_0000));
        assert!(claims(&bytes, 0x20_0000));
        bytes[0x4_000d] ^= 1;
        assert!(!claims(&bytes, 0x20_0000));
    }

    #[test]
    fn gamecom_late_mark_competes_with_other_declared_families() {
        let mut bytes = vec![0; 0x4_0020];
        let arcade = Family::Arcade.claims().marks[0].bytes;
        bytes[..arcade.len()].copy_from_slice(arcade);
        bytes[0x4_0005..0x4_000e].copy_from_slice(b"TigerDMGC");
        let hints = identify_family(FileName::default(), &bytes, 0x10_0000, None).unwrap();
        assert_eq!(
            hints.resolve(FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: Family::Arcade,
                second: Family::Gamecom,
            })
        );
        for family in [Family::Arcade, Family::Gamecom] {
            let found = hints.resolve(FamilyChoice::Explicit(family)).unwrap();
            assert_eq!(found.family, family);
            assert_eq!(found.provenance, FamilyProvenance::Explicit);
        }
    }

    #[test]
    fn game_com_goes_by_its_header_mark_or_its_own_extension() {
        let resolve = |extension, image: &[u8], choice| {
            let name = FileName {
                base: None,
                extension: Some(extension),
            };
            identify_family(name, image, image.len() as u64, None)
                .and_then(|candidates| candidates.resolve(choice))
        };
        let found = |extension, image: &[u8], choice| {
            let resolution = resolve(extension, image, choice).unwrap();
            assert_eq!(resolution.family, Family::Gamecom);
            assert!(!resolution.conflicting_hints);
            resolution.provenance
        };
        let auto = FamilyChoice::Auto;
        let plain = vec![0xa5; 0x8000];
        let mut marked = plain.clone();
        marked[5..14].copy_from_slice(b"TigerDMGC");

        assert_eq!(found("bin", &marked, auto), FamilyProvenance::Header);
        assert_eq!(found("TGC", &plain, auto), FamilyProvenance::Extension);
        assert!(has_rom_extension("TGC"));
        let explicit = FamilyChoice::Explicit(Family::Gamecom);
        assert_eq!(found("bin", &plain, explicit), FamilyProvenance::Explicit);
        // Without the mark a neutral name says nothing.
        assert!(!matches!(
            resolve("bin", &plain, auto),
            Ok(resolution) if resolution.family == Family::Gamecom
        ));
        // Neither the converter nor the Mega Drive loader takes one.
        let name = FileName::default();
        let candidates = identify_family(name, &marked, 0x8000, None).unwrap();
        assert!(candidates.resolve_launch(auto, true).is_err());
        assert_eq!(
            identify(name, &marked, 0x8000),
            Err(Foreign::OtherSystem(Family::Gamecom.label()))
        );
    }

    #[test]
    fn intellivision_goes_by_its_container_or_its_own_extensions() {
        let intv = Family::Intellivision;
        let resolve = |extension, image: &[u8], choice| {
            let name = FileName {
                base: None,
                extension: Some(extension),
            };
            identify_family(name, image, image.len() as u64, None)
                .and_then(|candidates| candidates.resolve(choice))
        };
        let found = |extension, image: &[u8], choice| {
            let resolution = resolve(extension, image, choice).unwrap();
            assert_eq!(resolution.family, intv);
            assert!(!resolution.conflicting_hints);
            resolution.provenance
        };
        let auto = FamilyChoice::Auto;
        let plain = vec![0xa5; 0x4000];
        let mut container = plain.clone();
        container[..5].copy_from_slice(&[0xa8, 0x01, 0xfe, 0x50, 0x5f]);

        for extension in ["int", "ITV"] {
            assert_eq!(found(extension, &plain, auto), FamilyProvenance::Extension);
            assert!(has_rom_extension(extension));
        }
        for extension in ["rom", "bin"] {
            assert_eq!(found(extension, &container, auto), FamilyProvenance::Header);
            let explicit = FamilyChoice::Explicit(intv);
            assert_eq!(
                found(extension, &plain, explicit),
                FamilyProvenance::Explicit
            );
            assert!(!matches!(
                resolve(extension, &plain, auto),
                Ok(resolution) if resolution.family == intv
            ));
        }
        // The name of another system outranks a mark of three bytes.
        assert_eq!(
            resolve("a52", &container, auto).unwrap().family,
            Family::Atari5200
        );
        // A segment that ends before it starts is no container.
        container[3] = 0x60;
        assert!(!matches!(
            resolve("rom", &container, auto),
            Ok(resolution) if resolution.family == intv
        ));
        container[3] = 0x50;
        // Neither the converter nor the Mega Drive loader takes one.
        let name = FileName::default();
        let candidates = identify_family(name, &container, 0x4000, None).unwrap();
        assert!(candidates.resolve_launch(auto, true).is_err());
        assert_eq!(
            identify(name, &container, 0x4000),
            Err(Foreign::OtherSystem(intv.label()))
        );
    }

    #[test]
    fn a_channel_f_container_counts_under_any_name_and_a_dump_under_its_own() {
        let family = Family::Channelf;
        let resolve = |extension, image: &[u8], choice| {
            let name = FileName {
                base: None,
                extension: Some(extension),
            };
            identify_family(name, image, image.len() as u64, None)
                .and_then(|candidates| candidates.resolve(choice))
        };
        let (auto, chosen) = (FamilyChoice::Auto, FamilyChoice::Explicit(family));
        let plain = vec![0xa5; 0x800];
        let mut container = plain.clone();
        container[..16].copy_from_slice(b"CHANNEL F       ");

        assert!(has_rom_extension("CHF"));
        for (extension, image, choice, provenance) in [
            ("CHF", &plain, auto, FamilyProvenance::Extension),
            ("chf", &container, auto, FamilyProvenance::Header),
            ("bin", &container, auto, FamilyProvenance::Header),
            ("bin", &plain, chosen, FamilyProvenance::Explicit),
            ("bin", &container, chosen, FamilyProvenance::Explicit),
        ] {
            let resolution = resolve(extension, image, choice).unwrap();
            assert_eq!(resolution.family, family, "{extension}");
            assert_eq!(resolution.provenance, provenance, "{extension}");
            assert!(!resolution.conflicting_hints);
        }
        assert!(!matches!(
            resolve("bin", &plain, auto),
            Ok(resolution) if resolution.family == family
        ));
        // The contents outrank the name of another system, and say so.
        let resolution = resolve("a52", &container, auto).unwrap();
        assert_eq!(resolution.family, family);
        assert!(resolution.conflicting_hints);
        // Neither the converter nor the Mega Drive loader takes one.
        let name = FileName::default();
        let candidates = identify_family(name, &container, 0x800, None).unwrap();
        assert!(candidates.resolve_launch(auto, true).is_err());
        assert_eq!(
            identify(name, &container, 0x800),
            Err(Foreign::OtherSystem(family.label()))
        );
    }

    #[test]
    fn pce_name_is_recognised_without_taking_other_systems_files() {
        use super::{FamilyChoice, FamilyError, FileName, HEAD, identify_family};
        let resolve = |extension, image: &[u8], choice| {
            let name = FileName {
                base: None,
                extension: Some(extension),
            };
            identify_family(name, image, image.len() as u64, None)
                .and_then(|found| found.resolve(choice))
        };
        let pce = Ok(super::Family::PcEngine);
        let resolve = |extension, image: &[u8], choice| {
            resolve(extension, image, choice).map(|found| found.family)
        };
        // Valid 68000 vectors would otherwise make this a Mega Drive image.
        let mut image = alloc::vec![0; HEAD];
        image[..4].copy_from_slice(&0x00ff_fe00_u32.to_be_bytes());
        image[4..8].copy_from_slice(&0x0200_u32.to_be_bytes());
        for extension in ["pce", "PCE"] {
            assert_eq!(resolve(extension, &image, FamilyChoice::Auto), pce);
        }
        assert_ne!(resolve("bin", &image, FamilyChoice::Auto), pce);
        let sgx = Ok(super::Family::SuperGrafx);
        assert_eq!(resolve("sgx", &image, FamilyChoice::Auto), sgx);
        assert_eq!(
            resolve(
                "pce",
                &image,
                FamilyChoice::Explicit(super::Family::SuperGrafx)
            ),
            sgx
        );
        let mut md = image.clone();
        md[0x100..0x104].copy_from_slice(b"SEGA");
        assert_ne!(resolve("pce", &md, FamilyChoice::Auto), pce);
        let mut sms = image.clone();
        sms[0x1ff0..0x1ff8].copy_from_slice(b"TMR SEGA");
        sms[0x1fff] = 0x4c;
        assert_ne!(resolve("pce", &sms, FamilyChoice::Auto), pce);
        assert_eq!(
            resolve("pce", &md, FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: super::Family::PcEngine,
                second: super::Family::MegaDrive,
            })
        );
        // A dump named otherwise runs when the player chooses the system.
        assert_eq!(
            resolve(
                "bin",
                &image,
                FamilyChoice::Explicit(super::Family::PcEngine)
            ),
            pce
        );
        image[..4].copy_from_slice(b"NES\x1a");
        assert_eq!(
            resolve("pce", &image, FamilyChoice::Auto),
            Ok(super::Family::Nes)
        );
    }

    fn pocket_image(mode: u8) -> alloc::vec::Vec<u8> {
        let mut image = alloc::vec![0xff; 0x8_0000];
        image[..64].fill(0);
        image[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
        image[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
        image[35] = mode;
        image
    }

    #[test]
    fn a_licensed_pocket_header_picks_its_row_whatever_the_file_is_called() {
        for (mode, family) in [(0, Family::NeoGeoPocket), (0x10, Family::NeoGeoPocketColor)] {
            let image = pocket_image(mode);
            for extension in [Some("ngp"), Some("ngc"), Some("bin"), None] {
                let name = FileName {
                    base: None,
                    extension,
                };
                let found = identify_family(name, &image[..HEAD], image.len() as u64, None)
                    .unwrap()
                    .resolve(FamilyChoice::Auto)
                    .unwrap();
                assert_eq!(found.family, family, "{extension:?}");
                assert_eq!(found.provenance, FamilyProvenance::Header);
                assert!(!found.conflicting_hints);
            }
        }
    }

    #[test]
    fn a_pocket_suffix_alone_decides_nothing_and_a_sega_payload_stays_sega() {
        let name = FileName {
            base: None,
            extension: Some("ngc"),
        };
        let mut bytes = alloc::vec![0; HEAD];
        bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        let found = identify_family(name, &bytes, bytes.len() as u64, None)
            .unwrap()
            .resolve(FamilyChoice::Auto)
            .unwrap();
        assert_eq!(found.family, Family::MegaDrive);
        let blank = alloc::vec![0; 0x8_0000];
        assert!(
            identify_family(name, &blank[..HEAD], blank.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto)
                .is_err()
        );
    }

    #[test]
    fn an_explicit_choice_admits_an_unlicensed_pocket_image() {
        let mut image = pocket_image(0x10);
        image[..28].fill(0);
        let candidates = identify_family(
            FileName::default(),
            &image[..HEAD],
            image.len() as u64,
            None,
        )
        .unwrap();
        assert!(candidates.resolve(FamilyChoice::Auto).is_err());
        let found = candidates
            .resolve(FamilyChoice::Explicit(Family::NeoGeoPocket))
            .unwrap();
        assert_eq!(found.family, Family::NeoGeoPocket);
        assert_eq!(found.provenance, FamilyProvenance::Explicit);
    }

    #[test]
    fn a_pocket_header_against_a_sega_header_is_a_typed_conflict() {
        let mut image = pocket_image(0);
        image[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        let candidates = identify_family(
            FileName::default(),
            &image[..HEAD],
            image.len() as u64,
            None,
        )
        .unwrap();
        assert_eq!(
            candidates.resolve(FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: Family::NeoGeoPocket,
                second: Family::MegaDrive,
            })
        );
    }

    #[test]
    fn atari_filename_disagrees_with_sega_headers() {
        let name = FileName {
            base: None,
            extension: Some("a26"),
        };
        let mut bytes = alloc::vec![0; HEAD];
        for (family, offset, header) in [
            (Family::MegaDrive, 0x100, b"SEGA MEGA DRIVE ".as_slice()),
            (Family::MasterSystem, 0x7ff0, b"TMR SEGA\0\0\0\0\0\0\0\x4c"),
            (Family::S32x, 0x100, b"SEGA 32X        "),
        ] {
            bytes.fill(0);
            bytes[offset..offset + header.len()].copy_from_slice(header);
            let candidates = identify_family(name, &bytes, bytes.len() as u64, None).unwrap();
            assert_eq!(
                candidates.resolve(FamilyChoice::Auto),
                Err(FamilyError::Ambiguous {
                    first: Family::Atari2600,
                    second: family,
                })
            );
        }
    }

    #[test]
    fn atari_audio_filename_override_keeps_md_header() {
        let mut bytes = [0; 4096];
        bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        for extension in ["wav", "mp3"] {
            let name = FileName {
                base: None,
                extension: Some(extension),
            };
            assert_eq!(
                identify_family(name, &bytes, bytes.len() as u64, None)
                    .unwrap()
                    .resolve(FamilyChoice::Auto)
                    .unwrap()
                    .family,
                Family::MegaDrive
            );
        }
    }

    #[test]
    fn atari_catalogue_evidence_takes_precedence_over_md_header() {
        let mut bytes = [0; 4096];
        bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        let mut candidates =
            identify_family(FileName::default(), &bytes, bytes.len() as u64, None).unwrap();
        assert!(candidates.md_header);
        candidates.atari = AtariEvidence::Catalogue;
        assert_eq!(
            candidates.resolve(FamilyChoice::Auto),
            Ok(FamilyResolution {
                family: Family::Atari2600,
                provenance: FamilyProvenance::Catalogue,
                conflicting_hints: true,
            })
        );
    }

    #[test]
    fn atari_declaration_competes_with_inferred_sega_family() {
        let declared = Some(DeclaredSystem::Supported(Family::Atari2600));
        let mut bytes = [0; 4096];
        bytes[0] = 0xff;
        let probe = |bytes: &[u8]| {
            identify_family(FileName::default(), bytes, bytes.len() as u64, declared)
                .unwrap()
                .resolve(FamilyChoice::Auto)
        };
        assert_eq!(probe(&bytes), Err(FamilyError::AmbiguousAtari));
        bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        assert_eq!(
            probe(&bytes),
            Err(FamilyError::Ambiguous {
                first: Family::Atari2600,
                second: Family::MegaDrive,
            })
        );
    }

    use super::*;
    use alloc::vec;

    #[test]
    fn malformed_md_copier_hint_requires_explicit_discrete_choice() {
        let mut image = vec![0; 0x8000];
        image[8..11].copy_from_slice(&[0xaa, 0xbb, 0x06]);
        let len = image.len() as u64;
        for (extension, family) in [("sg", Family::Sg1000), ("sc", Family::Sc3000)] {
            let named = identify_family(
                FileName {
                    extension: Some(extension),
                    ..FileName::default()
                },
                &image,
                len,
                None,
            )
            .unwrap();
            let anonymous = identify_family(FileName::default(), &image, len, None).unwrap();
            let declared = identify_family(
                FileName::default(),
                &image,
                len,
                Some(DeclaredSystem::Supported(family)),
            )
            .unwrap();
            assert!(matches!(
                anonymous.md_error,
                Some(MdEvidenceError::InvalidImage(_))
            ));
            for candidate in [named, declared] {
                assert!(matches!(
                    candidate.md_error,
                    Some(MdEvidenceError::InvalidImage(_))
                ));
                assert!(matches!(
                    candidate.resolve(FamilyChoice::Auto),
                    Err(FamilyError::Foreign(Foreign::InvalidImage(_)))
                ));
            }
            assert_eq!(
                anonymous
                    .resolve(FamilyChoice::Explicit(family))
                    .unwrap()
                    .family,
                family,
            );
        }
    }

    #[test]
    fn sg_and_sc_extensions_preserve_strong_md_evidence() {
        let mut image = vec![0; 0x8000];
        image[0x100..0x110].copy_from_slice(b" SEGA MEGA DRIVE");
        let len = image.len() as u64;
        for (extensions, family) in [
            (["sg", "SG1000"], Family::Sg1000),
            (["sc", "SC3000"], Family::Sc3000),
        ] {
            for extension in extensions {
                let name = FileName {
                    extension: Some(extension),
                    ..FileName::default()
                };
                let candidates = identify_family(name, &image, len, None).unwrap();
                assert!(candidates.md_header);
                assert_eq!(
                    candidates.resolve(FamilyChoice::Auto),
                    Err(FamilyError::Ambiguous {
                        first: family,
                        second: Family::MegaDrive
                    }),
                );
                let choice = candidates.resolve(FamilyChoice::Explicit(family)).unwrap();
                assert_eq!(choice.family, family);
                assert!(choice.conflicting_hints);
            }
        }
    }

    #[test]
    fn sc_extension_can_retry_a_32x_header_conflict() {
        let mut image = vec![0; 0x8000];
        image[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        let name = FileName {
            extension: Some("sc"),
            ..FileName::default()
        };
        let candidates = identify_family(name, &image, image.len() as u64, None).unwrap();
        assert_eq!(
            candidates.resolve(FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: Family::Sc3000,
                second: Family::S32x
            })
        );
        let explicit = candidates
            .resolve(FamilyChoice::Explicit(Family::Sc3000))
            .unwrap();
        assert_eq!(explicit.family, Family::Sc3000);
        assert!(explicit.conflicting_hints);
        let anonymous =
            identify_family(FileName::default(), &image, image.len() as u64, None).unwrap();
        assert_eq!(
            anonymous.resolve(FamilyChoice::Auto).unwrap().family,
            Family::S32x
        );
    }

    #[test]
    fn an_aliased_stack_pointer_matching_a_bom_does_not_make_binary_text() {
        let mut cart = vec![0; 1024];
        cart[..4].copy_from_slice(&0xfffe_2000_u32.to_be_bytes());
        cart[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
        assert!(!is_utf16(&cart, cart.len() as u64));
        assert!(identify(FileName::default(), &cart, cart.len() as u64).is_ok());
    }

    #[test]
    fn utf16_endianness_controls_and_split_surrogates() {
        let name = FileName {
            extension: Some("bin"),
            ..FileName::default()
        };
        for little in [true, false] {
            let encode = if little {
                u16::to_le_bytes
            } else {
                u16::to_be_bytes
            };
            let mut text = vec![0; HEAD + 2];
            text[..2].copy_from_slice(&encode(0xfeff));
            for (i, word) in text[2..].chunks_exact_mut(2).enumerate() {
                word.copy_from_slice(&encode(if i % 2 == 0 {
                    u16::from(b'/')
                } else {
                    u16::from(b' ')
                }));
            }
            assert!(is_utf16(&text[..HEAD], text.len() as u64));
            text[HEAD - 2..HEAD].copy_from_slice(&encode(0xd83d));
            text[HEAD..HEAD + 2].copy_from_slice(&encode(0xde00));
            assert!(is_utf16(&text[..HEAD], text.len() as u64));
            assert!(is_utf16(&text, text.len() as u64));
            assert!(
                !is_utf16(&text[..HEAD], HEAD as u64),
                "unpaired surrogate at EOF"
            );
            assert_eq!(
                identify(name, &text, text.len() as u64),
                Err(Foreign::NotCartridge)
            );
            text[0x300..0x302].copy_from_slice(&encode(0));
            text[0x302..0x304].copy_from_slice(&encode(7));
            assert!(is_utf16(&text[..HEAD], text.len() as u64));
            assert_eq!(
                identify(name, &text, text.len() as u64),
                Err(Foreign::NotCartridge)
            );
            text[HEAD - 2..HEAD].copy_from_slice(&encode(0));
            assert!(is_utf16(&text[..HEAD], HEAD as u64));
        }
    }

    fn gb_image(cgb_flag: u8) -> alloc::vec::Vec<u8> {
        let mut image = alloc::vec![0u8; 0x8000];
        image[0x104..0x10a].copy_from_slice(&[0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d]);
        image[0x143] = cgb_flag;
        image
    }

    #[test]
    fn gb_family_uses_frame_cut_3_and_routes_headers_and_extensions() {
        assert_eq!(Family::GameBoy.frame_cut(), 3);
        assert_eq!(Family::GameBoyColor.frame_cut(), 3);
        assert!(Family::GameBoy.is_game_boy());
        assert!(Family::GameBoyColor.is_game_boy());
        assert!(!Family::MegaDrive.is_game_boy());
        assert_eq!(Family::GameBoy.label(), "Game Boy");
        assert_eq!(Family::GameBoyColor.label(), "Game Boy Color");

        // Header flag drives the library row independently of filename extension.
        for (flag, expected) in [
            (0x00, Family::GameBoy),
            (0x80, Family::GameBoyColor),
            (0xc0, Family::GameBoyColor),
            (0x84, Family::GameBoy),
        ] {
            let image = gb_image(flag);
            for ext in [
                Some("gb"),
                Some("gbc"),
                Some("cgb"),
                Some("sgb"),
                Some("bin"),
                None,
            ] {
                let name = FileName {
                    base: None,
                    extension: ext,
                };
                let found = identify_family(name, &image, image.len() as u64, None)
                    .unwrap()
                    .resolve(FamilyChoice::Auto)
                    .unwrap();
                assert_eq!(found.family, expected, "flag={flag:#x} ext={ext:?}");
                assert_eq!(found.provenance, FamilyProvenance::Header);
            }
        }

        // Raw/homebrew payloads without a standard logo route by .gb/.gbc/.cgb/.sgb.
        let mut raw = alloc::vec![0u8; 0x8000];
        raw[0] = 0xc3;
        for (ext, expected) in [
            ("gb", Family::GameBoy),
            ("sgb", Family::GameBoy),
            ("gbc", Family::GameBoyColor),
            ("cgb", Family::GameBoyColor),
        ] {
            let name = FileName {
                base: None,
                extension: Some(ext),
            };
            let found = identify_family(name, &raw, raw.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto)
                .unwrap();
            assert_eq!(found.family, expected);
            assert_eq!(found.provenance, FamilyProvenance::Extension);
        }

        // Legacy MD identify still reports a GB header as Foreign::OtherSystem.
        let dmg = gb_image(0x00);
        assert_eq!(
            identify(FileName::default(), &dmg, dmg.len() as u64),
            Err(Foreign::OtherSystem("Game Boy"))
        );

        // Hard foreign formats renamed .gb still stay Foreign.
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let name = FileName {
            base: Some("fake.gb"),
            extension: Some("gb"),
        };
        assert_eq!(
            identify_family(name, png, png.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto),
            Err(FamilyError::Foreign(Foreign::NotCartridge))
        );
    }

    #[test]
    fn nes_family_uses_frame_cut_1_and_routes_headers_and_extensions() {
        assert_eq!(Family::Nes.frame_cut(), 1);
        assert_eq!(Family::Nes.label(), "NES / Famicom");

        let mut ines = alloc::vec![0u8; 16 + 16 * 1024];
        ines[..4].copy_from_slice(b"NES\x1a");
        ines[4] = 1;
        // Legacy MD identify keeps Foreign::OtherSystem("NES").
        assert_eq!(
            identify(FileName::default(), &ines, ines.len() as u64),
            Err(Foreign::OtherSystem("NES"))
        );
        // Header drives NES / Famicom even without extension.
        for ext in [Some("nes"), Some("bin"), None] {
            let found = identify_family(
                FileName {
                    base: None,
                    extension: ext,
                },
                &ines,
                ines.len() as u64,
                None,
            )
            .unwrap()
            .resolve(FamilyChoice::Auto)
            .unwrap();
            assert_eq!(found.family, Family::Nes);
            assert_eq!(found.provenance, FamilyProvenance::Header);
        }

        // UNIF header and .unf/.unif extensions route to Family::Nes.
        let mut unif = alloc::vec![0u8; 32];
        unif[..4].copy_from_slice(b"UNIF");
        let found = identify_family(FileName::default(), &unif, unif.len() as u64, None)
            .unwrap()
            .resolve(FamilyChoice::Auto)
            .unwrap();
        assert_eq!(found.family, Family::Nes);
        assert_eq!(found.provenance, FamilyProvenance::Header);

        // Hard foreign formats renamed .nes stay Foreign.
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        assert_eq!(
            identify_family(
                FileName {
                    base: Some("fake.nes"),
                    extension: Some("nes"),
                },
                png,
                png.len() as u64,
                None,
            )
            .unwrap()
            .resolve(FamilyChoice::Auto),
            Err(FamilyError::Foreign(Foreign::NotCartridge))
        );
    }

    #[test]
    fn fds_family_uses_frame_cut_1_and_routes_fds_and_qd_containers() {
        assert_eq!(Family::Fds.frame_cut(), 1);
        assert_eq!(Family::Fds.label(), "Famicom Disk System");
        assert!(Family::Fds.is_nes_family());
        assert!(Family::Nes.is_nes_family());

        // Headered fwNES (.fds) routes to Family::Fds by header regardless of extension.
        let mut headered = alloc::vec![0u8; 16 + 65_500];
        headered[..4].copy_from_slice(b"FDS\x1a");
        headered[4] = 1;
        headered[16..31].copy_from_slice(b"\x01*NINTENDO-HVC*");
        headered[16 + 56] = 2;
        assert_eq!(
            identify(FileName::default(), &headered, headered.len() as u64),
            Err(Foreign::OtherSystem("Famicom Disk System"))
        );
        for ext in [Some("fds"), Some("bin"), None] {
            let candidates = identify_family(
                FileName {
                    base: None,
                    extension: ext,
                },
                &headered[..HEAD],
                headered.len() as u64,
                None,
            )
            .unwrap();
            let found = candidates.resolve(FamilyChoice::Auto).unwrap();
            assert_eq!(found.family, Family::Fds);
            assert_eq!(found.provenance, FamilyProvenance::Header);
            assert_eq!(
                candidates.resolve_launch(FamilyChoice::Auto, true),
                Err(FamilyError::Foreign(Foreign::OtherSystem(
                    "Famicom Disk System"
                )))
            );
        }

        // Headerless fwNES and QD (.qd) both start with Block 1 magic and route to Family::Fds.
        let mut qd = alloc::vec![0u8; 65_536];
        qd[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
        qd[58] = 2;
        for ext in [Some("qd"), Some("fds"), None] {
            let found = identify_family(
                FileName {
                    base: None,
                    extension: ext,
                },
                &qd[..HEAD],
                qd.len() as u64,
                None,
            )
            .unwrap()
            .resolve(FamilyChoice::Auto)
            .unwrap();
            assert_eq!(found.family, Family::Fds);
            assert_eq!(found.provenance, FamilyProvenance::Header);
        }

        // Hard foreign formats renamed .fds or .qd stay Foreign.
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        for ext in ["fds", "qd"] {
            assert_eq!(
                identify_family(
                    FileName {
                        base: Some("fake"),
                        extension: Some(ext),
                    },
                    png,
                    png.len() as u64,
                    None,
                )
                .unwrap()
                .resolve(FamilyChoice::Auto),
                Err(FamilyError::Foreign(Foreign::NotCartridge))
            );
        }
    }

    #[test]
    fn jaguar_is_named_by_its_extension_or_the_players_choice() {
        use super::{FamilyChoice, FileName, identify_family};
        let mut rom = alloc::vec![0_u8; 0x2000];
        rom[0x400..0x404].copy_from_slice(&[4; 4]);
        let resolve = |file: &'static str, choice| {
            let name = FileName {
                base: Some(file),
                extension: file.rsplit_once('.').map(|(_, ext)| ext),
            };
            identify_family(name, &rom, rom.len() as u64, None)
                .unwrap()
                .resolve(choice)
                .map(|resolution| resolution.family)
        };
        for file in ["game.j64", "GAME.J64", "game.jag"] {
            assert_eq!(resolve(file, FamilyChoice::Auto), Ok(Family::Jaguar));
        }
        assert_ne!(resolve("game.bin", FamilyChoice::Auto), Ok(Family::Jaguar));
        assert_eq!(
            resolve("game.bin", FamilyChoice::Explicit(Family::Jaguar)),
            Ok(Family::Jaguar)
        );
        for extension in ["j64", "JAG", "abs", "COF", "rom"] {
            assert!(has_rom_extension(extension), "{extension}");
        }
    }

    #[test]
    fn jaguar_files_need_jaguar_contents() {
        let resolve = |extension: &'static str, bytes: &[u8], choice| {
            let name = FileName {
                base: Some("game"),
                extension: Some(extension),
            };
            let len = bytes.len() as u64;
            let head = &bytes[..bytes.len().min(HEAD)];
            let family = identify_family(name, head, len, None)
                .and_then(|candidates| candidates.resolve(choice))
                .map(|resolution| resolution.family);
            (family, identify(name, head, len))
        };
        let auto = FamilyChoice::Auto;
        let jaguar = (
            Ok(Family::Jaguar),
            Err(Foreign::OtherSystem(Family::Jaguar.label())),
        );

        // An ABS program of four bytes for $4000.
        let mut program = alloc::vec![0_u8; 0x28];
        program[..2].copy_from_slice(&[0x60, 0x1b]);
        program[0x05] = 4;
        program[0x18] = 0x40;
        // A cartridge image without its boot header: MOVE.W #$7FFF,VI.
        let mut headerless = alloc::vec![0_u8; 0x7_e000];
        headerless[..8].copy_from_slice(&[0x33, 0xfc, 0x7f, 0xff, 0x00, 0xf0, 0x00, 0x4e]);
        for extension in ["rom", "abs", "cof", "jag"] {
            for bytes in [&program, &headerless] {
                assert_eq!(resolve(extension, bytes, auto), jaguar, "{extension}");
            }
        }

        // No evidence: an extension of its own is refused, but the player can
        // still name the system. A shared one keeps its old answer.
        let blank = alloc::vec![0_u8; 0x1234];
        for extension in ["abs", "cof", "jag"] {
            assert_eq!(
                resolve(extension, &blank, auto),
                (
                    Err(FamilyError::Foreign(Foreign::NotJaguar)),
                    Err(Foreign::NotJaguar)
                )
            );
            assert_eq!(
                resolve(extension, &blank, FamilyChoice::Explicit(Family::Jaguar)).0,
                Ok(Family::Jaguar)
            );
        }
        let shared = resolve("rom", &blank, auto).0;
        assert_ne!(shared, Ok(Family::Jaguar));
        assert_ne!(shared, Err(FamilyError::Foreign(Foreign::NotJaguar)));
    }

    #[test]
    fn a_jaguar_looking_rom_file_never_takes_another_systems_header() {
        let mut image = alloc::vec![0_u8; 0x7_e000];
        image[0x20..0x24].copy_from_slice(&[0x00, 0xf0, 0x00, 0x4e]);
        let name = FileName {
            base: Some("game"),
            extension: Some("rom"),
        };
        let family = |bytes: &[u8]| {
            identify_family(name, &bytes[..HEAD], bytes.len() as u64, None)
                .and_then(|candidates| candidates.resolve(FamilyChoice::Auto))
                .map(|resolution| resolution.family)
        };
        assert_eq!(family(&image), Ok(Family::Jaguar));
        let mut mega_drive = image.clone();
        mega_drive[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        assert_eq!(family(&mega_drive), Ok(Family::MegaDrive));

        // Behind a copier header that itself looks like Jaguar code.
        let mut copied = alloc::vec![0_u8; 0x200];
        copied[..6].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x80, 0x20, 0x00]);
        copied.extend_from_slice(&[0; 0x100]);
        copied.extend_from_slice(b"SEGA MEGA DRIVE ");
        copied.resize(0x200 + 0x8_0000, 0);
        let len = copied.len() as u64;
        assert!(crate::jaguar::classify(name.extension, &copied[..HEAD], len).is_some());
        assert!(matches!(
            identify(name, &copied[..HEAD], len),
            Ok(Some(header)) if header[0x100..0x110] == *b"SEGA MEGA DRIVE "
        ));
        assert!(identify(name, &mega_drive[..HEAD], mega_drive.len() as u64).is_ok());
        let mut nes = image.clone();
        nes[..4].copy_from_slice(b"NES\x1a");
        assert_eq!(family(&nes), Ok(Family::Nes));
        let mut sms = image;
        sms[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        sms[0x7fff] = 0x40;
        assert_ne!(family(&sms), Ok(Family::Jaguar));
    }

    #[test]
    fn declared_claims_table_is_sound() {
        let generic = ["bin", "rom", "img", "iso", "cue", "chd", "zip", "7z", "rar"];
        let mut unique = alloc::vec::Vec::<(&str, Family)>::new();
        let mut shared = alloc::vec::Vec::<(&str, Family)>::new();
        let mut marks = alloc::vec::Vec::<(Family, top_families::Mark)>::new();

        for &family in Family::ALL {
            let claims = family.claims();
            for &ext in claims.extensions {
                assert!(
                    !generic.iter().any(|g| ext.eq_ignore_ascii_case(g)),
                    "{family:?} claims generic extension {ext}"
                );
                assert!(
                    !ROM_EXTENSIONS
                        .iter()
                        .any(|old| ext.eq_ignore_ascii_case(old)),
                    "{family:?} duplicates legacy extension {ext}"
                );
                assert!(
                    a2600::mapper_extension(ext).is_none(),
                    "{family:?} duplicates Atari 2600 extension {ext}"
                );
                assert!(
                    !unique
                        .iter()
                        .any(|(seen, _)| seen.eq_ignore_ascii_case(ext)),
                    "{family:?} duplicates declared extension {ext}"
                );
                assert!(
                    !shared
                        .iter()
                        .any(|(seen, _)| seen.eq_ignore_ascii_case(ext)),
                    "{family:?} claims shared extension {ext} as unique"
                );
                assert!(
                    has_rom_extension(ext),
                    "{ext} missing from has_rom_extension"
                );
                unique.push((ext, family));
            }
            for &ext in claims.shared_extensions {
                assert!(
                    !generic.iter().any(|g| ext.eq_ignore_ascii_case(g)),
                    "{family:?} claims generic shared extension {ext}"
                );
                assert!(
                    !ROM_EXTENSIONS
                        .iter()
                        .any(|old| ext.eq_ignore_ascii_case(old)),
                    "{family:?} duplicates legacy extension {ext}"
                );
                assert!(
                    a2600::mapper_extension(ext).is_none(),
                    "{family:?} duplicates Atari 2600 extension {ext}"
                );
                assert!(
                    !unique
                        .iter()
                        .any(|(seen, _)| seen.eq_ignore_ascii_case(ext)),
                    "{family:?} shares extension {ext} already claimed as unique"
                );
                assert!(
                    has_rom_extension(ext),
                    "{ext} missing from has_rom_extension"
                );
                shared.push((ext, family));
            }
            for &mark in claims.marks {
                assert!(
                    mark.bytes.len() >= 4,
                    "{family:?} mark is shorter than four bytes"
                );
                for &(other, existing) in &marks {
                    if other != family {
                        let overlap = existing
                            .bytes
                            .windows(mark.bytes.len())
                            .any(|w| w == mark.bytes)
                            || mark
                                .bytes
                                .windows(existing.bytes.len())
                                .any(|w| w == existing.bytes);
                        assert!(!overlap, "{family:?} mark overlaps with {other:?} mark");
                    }
                }
                marks.push((family, mark));
            }
        }
    }

    #[test]
    fn unsigned_declared_families_never_claim_generic_dumps() {
        let sizes = [2048_usize, 3072, 4096, 8192, 12_288, 16_384, 32_768];
        for &family in Family::ALL {
            let claims = family.claims();
            if !claims.is_declared() || !claims.marks.is_empty() || claims.evidence.is_some() {
                continue;
            }
            for len in sizes {
                let zeros = alloc::vec![0_u8; len];
                let counting: alloc::vec::Vec<u8> = (0..=u8::MAX).cycle().take(len).collect();
                for bytes in [&zeros, &counting] {
                    for ext in [Some("bin"), Some("rom"), None] {
                        let name = FileName {
                            base: Some("game"),
                            extension: ext,
                        };
                        let resolved = identify_family(
                            name,
                            &bytes[..bytes.len().min(HEAD)],
                            bytes.len() as u64,
                            None,
                        )
                        .and_then(|c| c.resolve(FamilyChoice::Auto));
                        assert_ne!(
                            resolved.ok().map(|r| r.family),
                            Some(family),
                            "unsigned {family:?} claimed {ext:?} of {len} bytes"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn declared_extensions_obey_name_precedence_against_foreign_marks() {
        let mut md = alloc::vec![0_u8; 0x8000];
        md[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        let mut sms = alloc::vec![0_u8; 0x8000];
        sms[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        sms[0x7fff] = 0x40;
        let mut gamecom = alloc::vec![0_u8; 0x8000];
        gamecom[5..14].copy_from_slice(b"TigerDMGC");
        let foreign_marks: &[(Family, &[u8])] = &[
            (Family::MegaDrive, &md),
            (Family::MasterSystem, &sms),
            (Family::Gamecom, &gamecom),
        ];
        for &family in Family::ALL {
            let claims = family.claims();
            if !claims.is_declared() {
                continue;
            }
            for &ext in claims.extensions {
                for &(other, bytes) in foreign_marks {
                    if other == family {
                        continue;
                    }
                    let name = FileName {
                        base: Some("game"),
                        extension: Some(ext),
                    };
                    let resolved = identify_family(
                        name,
                        &bytes[..bytes.len().min(HEAD)],
                        bytes.len() as u64,
                        None,
                    )
                    .and_then(|c| c.resolve(FamilyChoice::Auto));
                    match claims.name {
                        top_families::Name::Holds => {
                            assert_eq!(
                                resolved.ok().map(|r| r.family),
                                Some(family),
                                "{family:?} (.{ext}) should hold against {other:?}"
                            );
                        }
                        top_families::Name::Yields => {
                            assert_ne!(
                                resolved.ok().map(|r| r.family),
                                Some(family),
                                "{family:?} (.{ext}) should yield to {other:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn two_declared_marks_or_shared_extension_are_ambiguous() {
        let plain = alloc::vec![0_u8; 0x8000];
        let base = identify_family(
            FileName {
                base: Some("game"),
                extension: Some("bin"),
            },
            &plain[..plain.len().min(HEAD)],
            plain.len() as u64,
            None,
        )
        .unwrap();

        let mut two_marks = base;
        two_marks.declared_marked = Some(Family::Gamecom);
        two_marks.declared_marked_second = Some(Family::Odyssey2);
        assert_eq!(
            two_marks.resolve(FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: Family::Gamecom,
                second: Family::Odyssey2,
            })
        );

        let mut shared = base;
        shared.shared_extension = Some((Family::Gamecom, Family::Odyssey2));
        assert_eq!(
            shared.resolve(FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: Family::Gamecom,
                second: Family::Odyssey2,
            })
        );
    }
}
