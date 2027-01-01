// SPDX-License-Identifier: MPL-2.0
//! Starting a PC Engine CD-ROM² or TurboGrafx-CD disc (ADR-0033, #570).
//!
//! The console (`pce.model`), the drive unit (`pce.cd_unit`) and the card in
//! the slot (`pce.system_card`) are power-on identity: they apply when the game
//! starts.
//!
//! Auto builds the common machine, a PC Engine with Super CD-ROM², or a
//! `TurboDuo` for a disc tagged as a US release. Both boot System Card 3.0. When
//! only the other region's card is in the BIOS folder, that region is fitted.
//! A Games Express disc gets a Games Express card, the blue one first. These
//! defaults are product choices; every part can be chosen by hand.
//!
//! Each boot card has its own BIOS slot. A file chosen by hand is never
//! replaced by one found in the folder, so a wrong choice is reported.
//!
//! The library key of a disc is `pcecd-` and the catalogue SHA-1 of its
//! program data (`top_content::ResidentDisc::pce_cd_sha1`).

use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use sha2::Sha256;
use top_content::{
    DiscError, PceCdEvidence, ResidentDisc, Source,
    firmware::{identity::local_first, images},
    neogeo::qualify::hex_lower,
    pce::{
        GamesExpressBootError, KNOWN_DUMPS, KnownDump, Options as HuCardOptions, prepare_hucard,
        resolve_games_express,
    },
};
use top_i18n::t;
use top_runtime::{
    CdBoard, CdUnit, FirmwareRole, GamesExpressHardwareError, PceBase, PceError, PceProfile,
    PceRegion, PreparedPceCd, config::Config, content_key,
};
use top_session::pce_symbols::ImageLayout;
use top_ui::{
    game_list::System,
    settings::{BiosRow, DataFolder},
};

use super::{BoardSource, BoardStatus, Launch, Refusal, Staged, ngcd, pce};
use crate::{folders::Folders, load_error::Problem};

pub(crate) const NAME: &str = "PC Engine CD";
/// The drive unit under the console, a power-on choice.
pub(crate) const PCE_CD_UNIT_KEY: &str = "pce.cd_unit";
/// The card in the slot, a power-on choice.
pub(crate) const PCE_SYSTEM_CARD_KEY: &str = "pce.system_card";

/// Whether a library key names a PC Engine CD disc.
pub(crate) fn game_key(key: &str) -> bool {
    content_key::pcecd_digits(key).is_some()
}

/// The library key of a disc, from its catalogue identity.
pub(crate) fn key_of(sha1: [u8; 20]) -> String {
    content_key::pcecd(sha1)
}

/// The library key of `disc`. The catalogue hash reads the whole disc, so it
/// is remembered under the disc's fingerprint in `cache`.
///
/// # Errors
/// Reports a disc that cannot be read.
pub(crate) fn disc_key(disc: &ResidentDisc, cache: Option<&Path>) -> Result<String, DiscError> {
    let entry = cache.map(|cache| {
        cache.join("pcecd").join(format!(
            "{:x}",
            sha2::digest::Output::<Sha256>::from(disc.fingerprint())
        ))
    });
    if let Some(key) = entry.as_deref().and_then(cached_key) {
        return Ok(key);
    }
    let key = key_of(disc.pce_cd_sha1()?);
    if let Some(entry) = entry
        && let Err(error) = remember_key(&entry, &key)
    {
        crate::diagnostic_log::stderr!("topemu: PC Engine CD identity was not cached: {error}");
    }
    Ok(key)
}

fn cached_key(entry: &Path) -> Option<String> {
    let key = fs::read_to_string(entry).ok()?;
    let hash = content_key::pcecd_digits(&key)?;
    (hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(key)
}

fn remember_key(entry: &Path, key: &str) -> io::Result<()> {
    let folder = entry
        .parent()
        .ok_or_else(|| io::Error::other("No parent folder."))?;
    fs::create_dir_all(folder)?;
    let partial = entry.with_extension("partial");
    fs::File::create(&partial)?.write_all(key.as_bytes())?;
    fs::rename(partial, entry)
}

/// A boot card, and the BIOS slot that takes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Card {
    V1,
    V2,
    V2Us,
    V3,
    V3Us,
    GamesExpressBlue,
    GamesExpressGreen,
}

impl Card {
    const ALL: [Self; 7] = [
        Self::V3,
        Self::V3Us,
        Self::V2,
        Self::V2Us,
        Self::V1,
        Self::GamesExpressBlue,
        Self::GamesExpressGreen,
    ];

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|card| card.key() == key)
    }

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::V1 => "pce-syscard1",
            Self::V2 => "pce-syscard2",
            Self::V2Us => "pce-syscard2-us",
            Self::V3 => "pce-syscard3",
            Self::V3Us => "pce-syscard3-us",
            Self::GamesExpressBlue => "pce-gecard-blue",
            Self::GamesExpressGreen => "pce-gecard-green",
        }
    }

    /// The English name of the BIOS slot; the page translates it by its key.
    const fn slot_name(self) -> &'static str {
        match self {
            Self::V1 => "CD-ROM² System Card 1.0",
            Self::V2 => "CD-ROM² System Card 2.x",
            Self::V2Us => "TurboGrafx CD System Card 2.0",
            Self::V3 => "Super CD-ROM² System Card 3.0",
            Self::V3Us => "Super System Card 3.0",
            Self::GamesExpressBlue => "Games Express blue card",
            Self::GamesExpressGreen => "Games Express green card",
        }
    }

    fn label(self) -> String {
        match self {
            Self::V1 => t!("settings-bios-slot-pce-syscard1"),
            Self::V2 => t!("settings-bios-slot-pce-syscard2"),
            Self::V2Us => t!("settings-bios-slot-pce-syscard2-us"),
            Self::V3 => t!("settings-bios-slot-pce-syscard3"),
            Self::V3Us => t!("settings-bios-slot-pce-syscard3-us"),
            Self::GamesExpressBlue => t!("settings-bios-slot-pce-gecard-blue"),
            Self::GamesExpressGreen => t!("settings-bios-slot-pce-gecard-green"),
        }
    }

    /// The catalogue names of the images this slot takes.
    const fn dumps(self) -> &'static [&'static str] {
        match self {
            Self::V1 => &["CD-ROM System v1.0"],
            Self::V2 => &["CD-ROM System v2.1", "CD-ROM System v2.0"],
            Self::V2Us => &["TurboGrafx CD System Card v2.0"],
            Self::V3 => &["Super CD-ROM System v3.0"],
            Self::V3Us => &["Super System Card v3.0"],
            Self::GamesExpressBlue => &["Games Express blue card"],
            Self::GamesExpressGreen => &["Games Express green card"],
        }
    }

    const fn size(self) -> u64 {
        match self {
            Self::GamesExpressBlue => 0x8000,
            Self::GamesExpressGreen => 0x4000,
            _ => 0x4_0000,
        }
    }
}

/// The boot card that an image is.
#[derive(Clone, Copy, Debug)]
struct Identified {
    card: Card,
    name: &'static str,
}

impl Identified {
    fn new(known: &KnownDump) -> Option<Self> {
        let card = Card::ALL
            .into_iter()
            .find(|card| card.dumps().contains(&known.name))?;
        Some(Self {
            card,
            name: known.name,
        })
    }

    /// From what [`normalized`] says of the file.
    fn from_fact(fact: &str) -> Option<Self> {
        let (len, sha1) = fact.split_once(' ')?;
        let len: usize = len.parse().ok()?;
        KNOWN_DUMPS
            .iter()
            .find(|known| known.len == len && hex_lower(&known.sha1) == sha1)
            .and_then(Self::new)
    }
}

/// The name of the question that [`normalized`] answers.
const NORMALIZED: &str = "pce-normalized";

/// The length and SHA-1 of a card image without a copier header and in CPU
/// order. Empty for a file that is no card image.
fn normalized(bytes: &[u8]) -> String {
    prepare_hucard(bytes, HuCardOptions::default(), &[])
        .map(|card| format!("{} {}", card.identity.len, hex_lower(&card.identity.sha1)))
        .unwrap_or_default()
}

/// An identified boot card image, in CPU order.
struct Dump {
    card: Card,
    name: &'static str,
    sha1: [u8; 20],
    rom: Vec<u8>,
}

/// Why a file does not fill a BIOS slot.
enum Fault {
    Read(String),
    Size(u64),
    Unknown,
    /// A catalogued card that belongs to another slot.
    Other(&'static str),
}

impl Fault {
    fn message(&self, card: Card) -> String {
        match self {
            Self::Read(error) => error.clone(),
            Self::Size(length) => t!(
                "pce-bios-size",
                expected = card.size() / 1024,
                actual = *length
            ),
            Self::Unknown => t!("pce-bios-unknown"),
            Self::Other(found) => t!("pce-bios-mismatch", found = *found),
        }
    }
}

/// A boot card's size, with or without a copier header.
fn plausible_size(length: u64) -> bool {
    [0x4000, 0x8000, 0x4_0000]
        .iter()
        .any(|&size| length == size || length == size + 512)
}

fn read_fault(error: &io::Error) -> Fault {
    Fault::Read(error.to_string())
}

fn identify(path: &Path) -> Result<Identified, Fault> {
    let length = images::size(path).map_err(|error| read_fault(&error))?;
    if !plausible_size(length) {
        return Err(Fault::Size(length));
    }
    let fact = images::fact(path, NORMALIZED, normalized).map_err(|error| read_fault(&error))?;
    Identified::from_fact(&fact).ok_or(Fault::Unknown)
}

/// Check a file for a slot, without reading a file that is known.
fn inspect_slot(card: Card, path: &Path) -> Result<Identified, Fault> {
    let length = images::size(path).map_err(|error| read_fault(&error))?;
    let fits = length == card.size() || length == card.size() + 512;
    match identify(path) {
        Ok(found) if found.card == card => Ok(found),
        Ok(found) => Err(Fault::Other(found.name)),
        Err(Fault::Unknown | Fault::Size(_)) if !fits => Err(Fault::Size(length)),
        Err(fault) => Err(fault),
    }
}

/// Read the image for a slot and check the bytes that the console gets.
fn read_slot(card: Card, path: &Path) -> Result<Dump, Fault> {
    inspect_slot(card, path)?;
    let length = images::size(path).map_err(|error| read_fault(&error))?;
    let (bytes, _) = images::read(path, length).map_err(|error| read_fault(&error))?;
    let prepared =
        prepare_hucard(&bytes, HuCardOptions::default(), &[]).map_err(|_| Fault::Unknown)?;
    let found = prepared.known.and_then(Identified::new);
    match found.ok_or(Fault::Unknown)? {
        found if found.card == card => Ok(Dump {
            card,
            name: found.name,
            sha1: prepared.identity.sha1,
            rom: prepared.rom,
        }),
        other => Err(Fault::Other(other.name)),
    }
}

/// Check a file the player chose for a BIOS slot.
///
/// # Errors
/// Says what is wrong with the file.
pub(crate) fn inspect_bios(card: Card, path: &Path) -> io::Result<()> {
    inspect_slot(card, path)
        .map(drop)
        .map_err(|fault| io::Error::other(fault.message(card)))
}

/// The boot cards found by content in the BIOS folder.
struct Inventory(Vec<(Card, &'static str, PathBuf)>);

impl Inventory {
    fn scan(folder: &Path) -> Self {
        let found = images::scan(folder, plausible_size, |image| {
            let found = Identified::from_fact(&image.fact(NORMALIZED, normalized)?)?;
            Some((found.card, found.name))
        });
        Self(
            found
                .into_iter()
                .map(|((card, name), path)| (card, name, path))
                .collect(),
        )
    }

    /// The image for a slot, in the slot's order of preference.
    fn find(&self, card: Card) -> Option<&Path> {
        card.dumps().iter().find_map(|name| {
            self.0
                .iter()
                .find(|(_, found, _)| found == name)
                .map(|(_, _, path)| path.as_path())
        })
    }

    fn has(&self, config: &Config, card: Card) -> bool {
        crate::bios::path(config, card.key()).is_some() || self.find(card).is_some()
    }
}

/// The BIOS page rows, one per boot card.
pub(crate) fn bios_rows(config: &Config, folder: &Path) -> Vec<BiosRow> {
    let inventory = Inventory::scan(folder);
    let system_card = [Card::V3, Card::V3Us]
        .into_iter()
        .any(|card| inventory.has(config, card));
    Card::ALL
        .into_iter()
        .map(|card| {
            let explicit = crate::bios::path(config, card.key());
            let (status, warning) = match explicit.or_else(|| inventory.find(card)) {
                Some(path) => match inspect_slot(card, path) {
                    Ok(dump) => (format!("{} · {}", images::label(path), dump.name), false),
                    Err(fault) => (
                        format!("{} · {}", path.display(), fault.message(card)),
                        true,
                    ),
                },
                // Only one System Card 3.0 is needed for the usual machine.
                None => (
                    t!("pce-bios-missing"),
                    !system_card && matches!(card, Card::V3 | Card::V3Us),
                ),
            };
            BiosRow {
                key: card.key(),
                label: card.slot_name(),
                status,
                detail: card.dumps().join(", "),
                overridden: explicit.is_some(),
                warning,
                alternative_boot: None,
                candidates: Vec::new(),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum UnitChoice {
    #[default]
    Auto,
    /// CD-ROM² on a PC Engine, `TurboGrafx`-CD on a TurboGrafx-16.
    Interface,
    SuperCd,
    Duo,
    /// The LT, which takes the Super CD-ROM² unit through the PI-AD18.
    Lt,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum CardChoice {
    #[default]
    Auto,
    V1,
    V2,
    V3,
    ArcadePro,
    ArcadeDuo,
    GamesExpressBlue,
    GamesExpressGreen,
}

fn unit_choice(value: Option<&str>) -> UnitChoice {
    match value {
        Some("interface") => UnitChoice::Interface,
        Some("super") => UnitChoice::SuperCd,
        Some("duo") => UnitChoice::Duo,
        Some("lt") => UnitChoice::Lt,
        _ => UnitChoice::Auto,
    }
}

fn card_choice(value: Option<&str>) -> CardChoice {
    match value {
        Some("v1") => CardChoice::V1,
        Some("v2") => CardChoice::V2,
        Some("v3") => CardChoice::V3,
        Some("arcade_pro") => CardChoice::ArcadePro,
        Some("arcade_duo") => CardChoice::ArcadeDuo,
        Some("gex_blue") => CardChoice::GamesExpressBlue,
        Some("gex_green") => CardChoice::GamesExpressGreen,
        _ => CardChoice::Auto,
    }
}

/// What the slot holds, before the image names the exact role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Slot {
    /// An empty slot on Super CD hardware, which boots its own System Card.
    Integrated,
    SystemCard,
    ArcadePro,
    ArcadeDuo,
    GamesExpress,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Plan {
    base: PceBase,
    unit: CdUnit,
    slot: Slot,
    /// The BIOS slot that supplies the boot image.
    card: Card,
}

/// Parts that no real machine can put together, or that are not there.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Unfit {
    JapanOnly,
    SuperCdJapanOnly,
    LtJapanOnly,
    DuoNotSuperGrafx,
    ArcadeDuoNeedsSuperCd,
    GamesExpressTurboGrafx,
    Missing(Card),
}

impl Unfit {
    fn message(self) -> String {
        match self {
            Self::JapanOnly => t!("pce-cd-japan-only"),
            Self::SuperCdJapanOnly => t!("pce-cd-super-japan-only"),
            Self::LtJapanOnly => t!("pce-cd-lt-japan-only"),
            Self::DuoNotSuperGrafx => t!("pce-cd-duo-supergrafx"),
            Self::ArcadeDuoNeedsSuperCd => t!("pce-cd-arcade-duo-needs-super-cd"),
            Self::GamesExpressTurboGrafx => t!("pce-cd-gex-turbografx"),
            Self::Missing(card) => t!("pce-cd-card-missing", card = card.label()),
        }
    }
}

#[derive(Clone, Copy)]
struct Request {
    /// The console the player chose, or `None` for Auto.
    console: Option<PceBase>,
    /// The region tag of the file name.
    name_region: Option<PceRegion>,
    unit: UnitChoice,
    card: CardChoice,
    games_express_disc: bool,
}

const fn regional(region: PceRegion, japan: Card, us: Card) -> Card {
    match region {
        PceRegion::Japan => japan,
        PceRegion::UnitedStates => us,
    }
}

/// The console an Auto setting fits: the disc's region, unless the choices
/// need the Japanese one or only the other region's card is at hand.
fn auto_base(
    name_region: Option<PceRegion>,
    unit: UnitChoice,
    card: CardChoice,
    japan_only: bool,
    has: &impl Fn(Card) -> bool,
) -> PceBase {
    if japan_only || unit == UnitChoice::Lt {
        return PceBase::PcEngine;
    }
    let mut region = name_region.unwrap_or(PceRegion::Japan);
    let (japan, us) = match card {
        CardChoice::V2 => (Card::V2, Card::V2Us),
        _ => (Card::V3, Card::V3Us),
    };
    let other = match region {
        PceRegion::Japan => PceRegion::UnitedStates,
        PceRegion::UnitedStates => PceRegion::Japan,
    };
    let us_unfit = other == PceRegion::UnitedStates && unit == UnitChoice::SuperCd;
    if !has(regional(region, japan, us)) && has(regional(other, japan, us)) && !us_unfit {
        region = other;
    }
    match region {
        PceRegion::Japan => PceBase::PcEngine,
        PceRegion::UnitedStates => PceBase::TurboGrafx16,
    }
}

/// Pick the machine. `has` says which boot cards are at hand.
fn compose(request: Request, has: impl Fn(Card) -> bool) -> Result<Plan, Unfit> {
    let Request {
        console,
        name_region,
        unit,
        card,
        games_express_disc,
    } = request;
    let games_express = matches!(
        card,
        CardChoice::GamesExpressBlue | CardChoice::GamesExpressGreen
    ) || (card == CardChoice::Auto && games_express_disc);
    let japan_only = games_express || matches!(card, CardChoice::V1 | CardChoice::ArcadePro);
    let base = console.unwrap_or_else(|| auto_base(name_region, unit, card, japan_only, &has));
    let region = match base {
        PceBase::TurboGrafx16 => PceRegion::UnitedStates,
        PceBase::PcEngine | PceBase::SuperGrafx => PceRegion::Japan,
    };
    if japan_only && region != PceRegion::Japan {
        return Err(Unfit::JapanOnly);
    }
    let unit = match (unit, base) {
        (UnitChoice::Auto, PceBase::TurboGrafx16) | (UnitChoice::Duo, _)
            if base != PceBase::SuperGrafx =>
        {
            CdUnit::Duo
        }
        (UnitChoice::Duo, _) => return Err(Unfit::DuoNotSuperGrafx),
        (UnitChoice::Interface, PceBase::TurboGrafx16) => CdUnit::TurboGrafxCd,
        (UnitChoice::Interface, _) => CdUnit::Ifu30,
        (UnitChoice::SuperCd, PceBase::TurboGrafx16) => return Err(Unfit::SuperCdJapanOnly),
        (UnitChoice::Lt, PceBase::TurboGrafx16 | PceBase::SuperGrafx) => {
            return Err(Unfit::LtJapanOnly);
        }
        (UnitChoice::Auto | UnitChoice::SuperCd | UnitChoice::Lt, _) => CdUnit::SuperCd,
    };
    let super_cd = matches!(unit, CdUnit::SuperCd | CdUnit::Duo);
    let system3 = regional(region, Card::V3, Card::V3Us);
    let (slot, wanted) = if games_express {
        if unit == CdUnit::TurboGrafxCd {
            return Err(Unfit::GamesExpressTurboGrafx);
        }
        let wanted = match card {
            CardChoice::GamesExpressGreen => Card::GamesExpressGreen,
            CardChoice::Auto if !has(Card::GamesExpressBlue) && has(Card::GamesExpressGreen) => {
                Card::GamesExpressGreen
            }
            _ => Card::GamesExpressBlue,
        };
        (Slot::GamesExpress, wanted)
    } else {
        match card {
            CardChoice::V1 => (Slot::SystemCard, Card::V1),
            CardChoice::V2 => (Slot::SystemCard, regional(region, Card::V2, Card::V2Us)),
            CardChoice::ArcadePro => (Slot::ArcadePro, Card::V3),
            CardChoice::ArcadeDuo if !super_cd => return Err(Unfit::ArcadeDuoNeedsSuperCd),
            CardChoice::ArcadeDuo => (Slot::ArcadeDuo, system3),
            _ if super_cd => (Slot::Integrated, system3),
            CardChoice::Auto => {
                // An original unit still runs ordinary discs on an older card.
                let older = [regional(region, Card::V2, Card::V2Us), Card::V1];
                let wanted = if has(system3) {
                    system3
                } else {
                    older
                        .into_iter()
                        .find(|&card| (card != Card::V1 || region == PceRegion::Japan) && has(card))
                        .unwrap_or(system3)
                };
                (Slot::SystemCard, wanted)
            }
            _ => (Slot::SystemCard, system3),
        }
    };
    if !has(wanted) {
        return Err(Unfit::Missing(wanted));
    }
    Ok(Plan {
        base,
        unit,
        slot,
        card: wanted,
    })
}

/// The core's name for the card in the slot.
fn role(slot: Slot, dump: &Dump) -> FirmwareRole {
    match (slot, dump.card) {
        (Slot::Integrated, _) => FirmwareRole::IntegratedSystem3,
        (Slot::ArcadePro, _) => FirmwareRole::ArcadePro,
        (Slot::ArcadeDuo, _) => FirmwareRole::ArcadeDuo,
        (_, Card::V1) => FirmwareRole::System10Jp,
        (_, Card::V2) if dump.name == "CD-ROM System v2.0" => FirmwareRole::System20Jp,
        (_, Card::V2) => FirmwareRole::System21Jp,
        (_, Card::V2Us) => FirmwareRole::System20Us,
        (_, Card::V3) => FirmwareRole::System30Jp,
        (_, Card::V3Us) => FirmwareRole::System30Us,
        (_, Card::GamesExpressBlue) => FirmwareRole::GamesExpressBlue,
        (_, Card::GamesExpressGreen) => FirmwareRole::GamesExpressGreen,
    }
}

fn profile(base: PceBase) -> PceProfile {
    match base {
        PceBase::SuperGrafx => PceProfile::supergrafx(),
        PceBase::PcEngine => PceProfile::default(),
        PceBase::TurboGrafx16 => PceProfile {
            base,
            region: PceRegion::UnitedStates,
            ..PceProfile::default()
        },
    }
}

const fn unit_name(unit: CdUnit, base: PceBase) -> &'static str {
    match (unit, base) {
        (CdUnit::Ifu30, PceBase::SuperGrafx) => "SuperGrafx + CD-ROM²",
        (CdUnit::Ifu30, _) => "PC Engine + CD-ROM²",
        (CdUnit::TurboGrafxCd, _) => "TurboGrafx-16 + TurboGrafx-CD",
        (CdUnit::SuperCd, PceBase::SuperGrafx) => "SuperGrafx + Super CD-ROM²",
        (CdUnit::SuperCd, _) => "PC Engine + Super CD-ROM²",
        (CdUnit::Duo, PceBase::TurboGrafx16) => "TurboDuo",
        (CdUnit::Duo, _) => "PC Engine Duo",
    }
}

fn core_message(error: &PceError) -> String {
    match error {
        PceError::ArcadeDuoNeedsSuperCd => t!("pce-cd-arcade-duo-needs-super-cd"),
        PceError::ArcadeSlotOccupied => t!("pce-cd-arcade-slot-occupied"),
        PceError::GamesExpressHardware(GamesExpressHardwareError::TurboGrafxCd) => {
            t!("pce-cd-gex-turbografx")
        }
        PceError::GamesExpressHardware(_) => t!("pce-cd-japan-only"),
        _ => t!("pce-cd-start-failed"),
    }
}

fn games_express_message(error: GamesExpressBootError) -> String {
    match error {
        GamesExpressBootError::MissingDiscEvidence => t!("pce-cd-gex-other-disc"),
        GamesExpressBootError::ConflictingDiscEvidence => t!("pce-cd-gex-conflicting-disc"),
        GamesExpressBootError::Hardware(GamesExpressHardwareError::TurboGrafxCd) => {
            t!("pce-cd-gex-turbografx")
        }
        GamesExpressBootError::Hardware(_) => t!("pce-cd-japan-only"),
        GamesExpressBootError::MissingCdUnit
        | GamesExpressBootError::MissingFirmware
        | GamesExpressBootError::UnknownFirmware => t!("pce-cd-start-failed"),
    }
}

fn firmware_problem(summary: String, detail: String) -> Problem {
    let mut problem = Problem::new(summary, detail);
    problem.firmware = true;
    problem.firmware_system = Some(System::PcEngineCd);
    problem
}

const fn board_source(request: Request) -> BoardSource {
    if request.console.is_some()
        || !matches!(request.unit, UnitChoice::Auto)
        || !matches!(request.card, CardChoice::Auto)
    {
        BoardSource::Explicit
    } else {
        BoardSource::Detected
    }
}

/// Everything a disc start needs from the player's settings and BIOS files.
struct Machine {
    profile: PceProfile,
    board: CdBoard,
    firmware: Vec<u8>,
    card_name: &'static str,
    card_sha1: [u8; 20],
    source: BoardSource,
}

fn machine(
    config: &Config,
    folder: &Path,
    key: &str,
    source: &Source,
    evidence: PceCdEvidence,
) -> Result<Machine, Box<Problem>> {
    let request = Request {
        console: pce::chosen_console(config, key),
        name_region: pce::us_name(source),
        unit: unit_choice(pce::option(config, key, PCE_CD_UNIT_KEY)),
        card: card_choice(pce::option(config, key, PCE_SYSTEM_CARD_KEY)),
        games_express_disc: evidence.games_express.is_some() && !evidence.licensed,
    };
    let (inventory, plan) = local_first(
        || {
            let inventory = Inventory::scan(folder);
            let plan = compose(request, |card| inventory.has(config, card));
            (inventory, plan)
        },
        |(_, plan)| plan.is_ok(),
    );
    let plan = plan.map_err(|unfit| {
        let detail = format!("{unfit:?}\n{}", folder.display());
        Box::new(match unfit {
            Unfit::Missing(_) => firmware_problem(unfit.message(), detail),
            _ => Problem::new(unfit.message(), detail),
        })
    })?;
    let path = crate::bios::path(config, plan.card.key())
        .or_else(|| inventory.find(plan.card))
        .ok_or_else(|| {
            Box::new(firmware_problem(
                Unfit::Missing(plan.card).message(),
                folder.display().to_string(),
            ))
        })?;
    // What is known of a chosen file must not refuse it.
    let dump = local_first(|| read_slot(plan.card, path), Result::is_ok).map_err(|fault| {
        Box::new(firmware_problem(
            t!(
                "pce-cd-card-invalid",
                card = plan.card.label(),
                reason = fault.message(plan.card)
            ),
            path.display().to_string(),
        ))
    })?;
    let profile = profile(plan.base);
    let (board, firmware) = if plan.slot == Slot::GamesExpress {
        let boot = resolve_games_express(evidence, profile, Some(plan.unit), Some(&dump.rom))
            .map_err(|error| {
                Box::new(Problem::new(
                    games_express_message(error),
                    format!("{error:?}"),
                ))
            })?;
        (boot.board, boot.firmware)
    } else {
        (
            CdBoard {
                unit: plan.unit,
                firmware: role(plan.slot, &dump),
            },
            dump.rom,
        )
    };
    Ok(Machine {
        profile,
        board,
        firmware,
        card_name: dump.name,
        card_sha1: dump.sha1,
        source: board_source(request),
    })
}

/// Stage a disc for the desktop. Nothing of a running game changes when this
/// refuses.
///
/// # Errors
/// Reports an unreadable disc, a missing or wrong boot card, or parts that
/// cannot be put together.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    mounted: Option<ngcd::Choice>,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    let Some(choice) = mounted else {
        return Err(Refusal::new(
            source,
            None,
            Problem::new(t!("pce-cd-start-failed"), NAME),
        ));
    };
    let cache = ngcd::stream_options(folders).cache_dir;
    let key = disc_key(&choice.probe.disc, cache.as_deref()).map_err(|error| {
        Refusal::new(source, None, Problem::new(error.to_string(), "Disc import"))
    })?;
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let default = folders.default_bios();
    let folder = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(&default);
    let machine = machine(config, folder, &key, source, choice.probe.evidence.pce_cd)
        .map_err(|problem| refuse(*problem))?;
    let disc_sha1 = content_key::pcecd_digits(&key)
        .unwrap_or_default()
        .to_owned();
    // Sidecars bind only where the disc's boot record places the program.
    let layout = choice
        .probe
        .disc
        .data_sector(1)
        .ok()
        .flatten()
        .and_then(|record| ImageLayout::cd_boot(record.as_slice()));
    let mut profile = machine.profile;
    profile.controller = pce::controller(config, &key);
    let prepared = PreparedPceCd::new(
        profile,
        machine.board,
        machine.firmware,
        choice.probe.disc.into_parts().0,
        pce::live_options(config, &key),
    );
    // The Tennokoe 2 shares the rear port with the CD unit.
    let mut accessories = pce::accessories(config, &key);
    let unplugged = std::mem::take(&mut accessories.tennokoe2);
    // Build the machine once so that a refusal leaves the running game alone.
    prepared
        .boot_with_accessories(accessories, std::num::NonZeroU64::MIN)
        .map_err(|error| refuse(Problem::new(core_message(&error), format!("{error:?}"))))?;
    let base = machine.profile.base;
    let unit = unit_name(machine.board.unit, base);
    let mut full = format!("{unit} · {}", machine.card_name);
    if unplugged {
        full.push('\n');
        full.push_str(&t!("pce-cd-tennokoe-unplugged"));
    }
    let board = BoardStatus {
        short: unit.into(),
        full,
        source: machine.source,
        sms_profile: None,
    };
    let files = pce::save_files(folders, config, &key);
    let mut start = pce::PceStart::disc(
        prepared,
        accessories,
        folders.path(DataFolder::Saves, config),
        disc_sha1,
        (machine.card_name, machine.card_sha1),
    );
    if let Some(layout) = layout {
        start.load_disc_symbols(&source.path, layout);
    }
    Ok(Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.clone().into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        movie: None,
        family: if base == PceBase::SuperGrafx {
            top_content::Family::SuperGrafx
        } else {
            top_content::Family::PcEngine
        },
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Pce(Box::new(start)),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTO: Request = Request {
        console: None,
        name_region: None,
        unit: UnitChoice::Auto,
        card: CardChoice::Auto,
        games_express_disc: false,
    };

    fn all(_: Card) -> bool {
        true
    }

    #[allow(clippy::unnecessary_wraps)] // Compared against what `compose` returns.
    fn plan(base: PceBase, unit: CdUnit, slot: Slot, card: Card) -> Result<Plan, Unfit> {
        Ok(Plan {
            base,
            unit,
            slot,
            card,
        })
    }

    #[test]
    fn auto_fits_the_common_machine_of_the_disc_and_the_cards_at_hand() {
        assert_eq!(
            compose(AUTO, all),
            plan(
                PceBase::PcEngine,
                CdUnit::SuperCd,
                Slot::Integrated,
                Card::V3
            )
        );
        let usa = Request {
            name_region: Some(PceRegion::UnitedStates),
            ..AUTO
        };
        assert_eq!(
            compose(usa, all),
            plan(
                PceBase::TurboGrafx16,
                CdUnit::Duo,
                Slot::Integrated,
                Card::V3Us
            )
        );
        assert_eq!(
            compose(AUTO, |card| card == Card::V3Us),
            plan(
                PceBase::TurboGrafx16,
                CdUnit::Duo,
                Slot::Integrated,
                Card::V3Us
            )
        );
        assert_eq!(compose(AUTO, |_| false), Err(Unfit::Missing(Card::V3)));
        let games_express = Request {
            games_express_disc: true,
            name_region: Some(PceRegion::UnitedStates),
            ..AUTO
        };
        assert_eq!(
            compose(games_express, |card| card == Card::GamesExpressGreen),
            plan(
                PceBase::PcEngine,
                CdUnit::SuperCd,
                Slot::GamesExpress,
                Card::GamesExpressGreen
            )
        );
    }

    #[test]
    fn an_original_unit_falls_back_to_an_older_system_card() {
        let interface = Request {
            unit: UnitChoice::Interface,
            ..AUTO
        };
        assert_eq!(
            compose(interface, |card| card == Card::V2),
            plan(PceBase::PcEngine, CdUnit::Ifu30, Slot::SystemCard, Card::V2)
        );
        let american = Request {
            console: Some(PceBase::TurboGrafx16),
            ..interface
        };
        assert_eq!(
            compose(american, all),
            plan(
                PceBase::TurboGrafx16,
                CdUnit::TurboGrafxCd,
                Slot::SystemCard,
                Card::V3Us
            )
        );
        assert_eq!(
            compose(american, |card| card == Card::V1),
            Err(Unfit::Missing(Card::V3Us))
        );
    }

    #[test]
    fn parts_that_do_not_go_together_are_refused() {
        let us = Request {
            console: Some(PceBase::TurboGrafx16),
            ..AUTO
        };
        for card in [
            CardChoice::V1,
            CardChoice::ArcadePro,
            CardChoice::GamesExpressBlue,
        ] {
            assert_eq!(compose(Request { card, ..us }, all), Err(Unfit::JapanOnly));
        }
        assert_eq!(
            compose(
                Request {
                    unit: UnitChoice::SuperCd,
                    ..us
                },
                all
            ),
            Err(Unfit::SuperCdJapanOnly)
        );
        assert_eq!(
            compose(
                Request {
                    unit: UnitChoice::Lt,
                    ..us
                },
                all
            ),
            Err(Unfit::LtJapanOnly)
        );
        let supergrafx = Request {
            console: Some(PceBase::SuperGrafx),
            unit: UnitChoice::Duo,
            ..AUTO
        };
        assert_eq!(compose(supergrafx, all), Err(Unfit::DuoNotSuperGrafx));
        let arcade_duo = Request {
            unit: UnitChoice::Interface,
            card: CardChoice::ArcadeDuo,
            ..AUTO
        };
        assert_eq!(compose(arcade_duo, all), Err(Unfit::ArcadeDuoNeedsSuperCd));
    }

    #[test]
    fn the_lt_and_the_arcade_cards_have_their_own_route() {
        let lt = Request {
            unit: UnitChoice::Lt,
            name_region: Some(PceRegion::UnitedStates),
            ..AUTO
        };
        assert_eq!(
            compose(lt, all),
            plan(
                PceBase::PcEngine,
                CdUnit::SuperCd,
                Slot::Integrated,
                Card::V3
            )
        );
        let pro = Request {
            unit: UnitChoice::Interface,
            card: CardChoice::ArcadePro,
            ..AUTO
        };
        assert_eq!(
            compose(pro, all),
            plan(PceBase::PcEngine, CdUnit::Ifu30, Slot::ArcadePro, Card::V3)
        );
        let duo = Request {
            card: CardChoice::ArcadeDuo,
            ..AUTO
        };
        assert_eq!(
            compose(duo, all),
            plan(
                PceBase::PcEngine,
                CdUnit::SuperCd,
                Slot::ArcadeDuo,
                Card::V3
            )
        );
    }

    #[test]
    fn every_boot_card_of_the_catalogue_has_one_slot() {
        for dump in top_content::pce::KNOWN_DUMPS {
            let slots = Card::ALL
                .into_iter()
                .filter(|card| card.dumps().contains(&dump.name))
                .collect::<Vec<_>>();
            assert_eq!(slots.len(), 1, "{}", dump.name);
            assert_eq!(slots[0].size(), dump.len as u64, "{}", dump.name);
        }
        for card in Card::ALL {
            assert_eq!(Card::from_key(card.key()), Some(card));
        }
    }

    #[test]
    fn a_slot_names_what_is_wrong_with_a_file() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path();
        let short = folder.join("short.pce");
        fs::write(&short, [0; 100]).unwrap();
        assert!(matches!(
            inspect_slot(Card::V3, &short),
            Err(Fault::Size(100))
        ));
        let unknown = folder.join("unknown.pce");
        fs::write(&unknown, vec![0; 0x4_0000]).unwrap();
        assert!(matches!(
            inspect_slot(Card::V3, &unknown),
            Err(Fault::Unknown)
        ));
        assert!(matches!(
            inspect_slot(Card::V3, &folder.join("absent.pce")),
            Err(Fault::Read(_))
        ));
        assert!(Inventory::scan(folder).0.is_empty());
    }

    #[test]
    fn a_remembered_identity_is_read_back_only_when_whole() {
        let scratch = tempfile::tempdir().unwrap();
        let entry = scratch.path().join("pcecd").join("fingerprint");
        assert_eq!(cached_key(&entry), None);
        let key = key_of([0xab; 20]);
        remember_key(&entry, &key).unwrap();
        assert_eq!(cached_key(&entry), Some(key));
        fs::write(&entry, "pcecd-1234").unwrap();
        assert_eq!(cached_key(&entry), None);
    }

    #[test]
    fn board_source_follows_explicit_machine_choices() {
        assert_eq!(board_source(AUTO), BoardSource::Detected);
        let tagged = Request {
            name_region: Some(PceRegion::UnitedStates),
            games_express_disc: true,
            ..AUTO
        };
        assert_eq!(board_source(tagged), BoardSource::Detected);
        let console = Request {
            console: Some(PceBase::SuperGrafx),
            ..AUTO
        };
        assert_eq!(board_source(console), BoardSource::Explicit);
        let unit = Request {
            unit: UnitChoice::Duo,
            ..AUTO
        };
        assert_eq!(board_source(unit), BoardSource::Explicit);
        let card = Request {
            card: CardChoice::V2,
            ..AUTO
        };
        assert_eq!(board_source(card), BoardSource::Explicit);
    }
}
