// SPDX-License-Identifier: MPL-2.0
//! Why a file did not start, in a player's words, with the technical detail
//! beside it (frontend Q93). Nothing here chooses a board: a cartridge the
//! header does not describe is refused with the reason `Board::select`
//! gives, never run on a guess.
use std::{
    fmt, io,
    path::{Path, PathBuf},
};

#[cfg(test)]
use top_content::identify;
use top_content::{
    Family, FamilyError, Foreign, MediumId, MediumScheme,
    firmware::catalogue::{Cause, Choice, Diagnostic},
};
use top_i18n::{LocaleSnapshot, t};
use top_runtime::{
    attachment::Missing,
    content::family_label,
    start::{FirmwareError, FirmwareFault, StartError},
};
use top_session::{CartError, ImageError, MdLoadError, ProfileReason};

use crate::attached::{Slot, slots};

/// Why the Atari 5200 BIOS cannot be used.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum A5200FirmwareProblem {
    Missing,
    /// The chosen file, with what is wrong with it.
    Unusable(String),
}

/// Why an Atari XEGS start cannot use its firmware.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum A8FirmwareProblem {
    /// No image supplies what this slot holds.
    Missing(top_runtime::firmware::Slot),
    /// The file for this slot, with what is wrong with it.
    Unusable(top_runtime::firmware::Slot, String),
}

/// Why a declared family does not start its content.
#[derive(Debug)]
pub(crate) struct FamilyProblem {
    family: Family,
    error: StartError,
}

impl FamilyProblem {
    /// The slot that the console the player chose does not have.
    fn no_slot(&self) -> Option<&'static Slot> {
        let StartError::NoSlot { role } = &self.error else {
            return None;
        };
        let mut slots = slots(Some(self.family)).iter();
        slots.find(|slot| slot.role == role)
    }
}

/// Two are the same when they say the same: the error of a family has no type
/// here to compare.
impl PartialEq for FamilyProblem {
    fn eq(&self, other: &Self) -> bool {
        self.family == other.family && self.error.to_string() == other.error.to_string()
    }
}

impl Eq for FamilyProblem {}

/// A family launcher's own catalogue message. Keep the arguments until the
/// dialog draws, since the preparation worker has no interface locale.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct LaunchMessage {
    id: &'static str,
    argument: Option<(&'static str, String)>,
}

impl LaunchMessage {
    pub(crate) fn new(id: &'static str) -> Self {
        Self { id, argument: None }
    }

    pub(crate) fn with(mut self, key: &'static str, value: String) -> Self {
        self.argument = Some((key, value));
        self
    }

    pub(crate) fn text(&self, locale: &LocaleSnapshot) -> String {
        let Some((key, value)) = &self.argument else {
            return locale.t(self.id);
        };
        let mut args = top_i18n::FluentArgs::new();
        args.set(*key, value.as_str());
        locale.format(self.id, Some(&args))
    }

    pub(crate) fn problem(self, detail: impl Into<String>) -> Problem {
        Problem::typed(ProblemKind::Catalogue(self), "", detail)
    }
}

/// What went wrong, with the facts its message names (UX-B3). The dialog
/// formats a typed kind in the interface language on every pass, so a
/// language switch reaches an open dialog. A kind that carries no message of
/// its own shows [`Problem::summary`], text another component wrote.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ProblemKind {
    /// Text written elsewhere (an outside error's own words, a launcher's
    /// sentence), shown as [`Problem::summary`] in every language.
    Other,
    Catalogue(LaunchMessage),
    /// The file is not where the library or the request says (UX-A5): the
    /// dialog offers to locate it or to remove its entry. Recognised by
    /// `io::ErrorKind::NotFound`, never by the message's words.
    MissingFile,
    UnsupportedFamily,
    X32CdBoot,
    X32CdFirmware(X32CdFirmwareProblem),
    GbFirmware(top_runtime::launch::gb::GbFirmwareError),
    LynxFirmware(top_runtime::launch::lynx::LynxFirmwareError),
    /// What a declared family refuses. `crate::family` has its words.
    Family(FamilyProblem),
    /// The firmware catalogue has no complete set for this console
    /// (ADR-0091), from a launcher that does not start a declared family.
    FirmwareCatalogue(Box<Diagnostic>),
    /// Media the player attached to the game, with the slot of each, that are
    /// neither where they were nor in the library (ADR-0066 rule B7).
    AttachedMissing(Vec<(&'static Slot, MediumId)>),
    /// The setting of this slot does not say which medium it is.
    AttachedUnreadable(&'static Slot),
    IntvFirmware(top_runtime::launch::intv::FirmwareError),
    IntvCartridge(top_content::intv::ContentError),
    PsxFirmware(top_runtime::launch::psx::FirmwareError),
    PsxNoDisc,
    DcFirmware(top_runtime::launch::dc::FirmwareError),
    DcNoDisc,
    ChannelfFirmware(top_runtime::launch::channelf::FirmwareError),
    ChannelfCartridge(top_content::channelf::ImageError),
    N64Firmware(top_runtime::launch::n64::FirmwareError),
    N64Boot(crate::launch::n64::BootProblem),
    /// The bytes of a file no Virtual Boy cartridge can have.
    VbCartridge(usize),
    GbaFirmware(top_runtime::launch::gba::GbaBiosError),
    ColecoFirmware(top_runtime::launch::coleco::FirmwareError),
    /// A `ColecoVision` image that fits no known cartridge board.
    ColecoCartridge(top_runtime::launch::coleco::CartridgeError),
    FdsFirmware(top_runtime::nes::FdsFirmwareError),
    A7800(A7800Problem),
    /// The Atari 5200 BIOS is missing or is not a known image.
    A5200Firmware(A5200FirmwareProblem),
    /// An Atari 5200 cartridge the resolver cannot start.
    A5200Cartridge(top_content::a5200::ResolveError),
    /// An Atari XEGS ROM the start needs is missing or is not a known image.
    A8Firmware(A8FirmwareProblem),
    /// An Atari XEGS cartridge the resolver cannot start.
    A8Cartridge(top_content::a8::ResolveError),
    X32CdPairing(PairingProblem),
    /// The library entry has no file any more.
    NotInLibrary,
    /// The preparation thread could not be started.
    QueueFailed,
    /// The preparation thread stopped without an answer.
    WorkerStopped,
    /// A step the launch needs failed.
    LaunchSetup(SetupStep),
    SettingsChanged,
    DataFoldersChanged,
    EmptyFile,
    NotCartridge,
    FirmwareFile,
    /// An archive, by its format's name.
    Archive(&'static str),
    MegaCdDisc,
    /// A disc description, by its format's name.
    DiscFile(&'static str),
    Needs32x,
    /// Another console's image, by that console's name.
    OtherSystem(&'static str),
    /// A Jaguar extension over contents that are not for the Jaguar.
    NotJaguar,
    /// The save file at `save` does not fit, and the start can go on without
    /// it.
    UnfitSave {
        save: PathBuf,
    },
    /// The battery save at `save` does not fit the cartridge.
    BatterySize {
        save: PathBuf,
    },
    /// The cartridge could be for either system, by their names.
    AmbiguousFamily {
        first: &'static str,
        second: &'static str,
    },
    Unidentified,
    PermissionDenied,
    Folder,
    Unreadable,
    CouldNotStart,
    /// The SVP internal ROM file at this path cannot be used.
    SvpIromFile(PathBuf),
    /// The running game's save could not be written in `folder`.
    SaveKept {
        folder: PathBuf,
    },
    /// The loader refused the cartridge; `save` is the save-RAM file it was
    /// given, for a save that does not fit.
    Refused {
        error: MdLoadError,
        save: PathBuf,
    },
    /// Hosted libretro core library could not be loaded.
    LibretroLoadCore {
        detail: String,
    },
    /// Hosted libretro core refused or could not load the game content.
    LibretroLoadGame {
        detail: String,
    },
    /// No installed hosted libretro core supports this extension.
    LibretroNoCore {
        extension: String,
    },
    /// Hosted libretro core failed ABI or capability checks (including GPU HW render).
    LibretroCoreIncompatible {
        detail: String,
    },
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum PairingProblem {
    Manifest,
    CartridgeMissing,
    CartridgeMismatch,
    Disc {
        number: usize,
        kind: top_content::ErrorKind,
    },
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum X32CdFirmwareProblem {
    Missing(top_runtime::firmware::Slot),
    InvalidDump(top_runtime::firmware::Slot),
    UnsupportedBoard,
    RegionMismatch {
        expected: top_session::CdRegion,
        actual: top_session::CdRegion,
    },
}

/// A step of a launch that can fail before the game starts.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum SetupStep {
    /// Save Mega CD as a disc's system.
    MegaCdSystem,
    /// Save a Mega CD pairing.
    MegaCdPairing,
    /// Attach the disc described by this file.
    AttachDisc(PathBuf),
    /// Read the game's `MegaSD` firmware setting.
    MegaSdFirmware,
    /// Save the MD+ pack choice.
    MdPlusPack,
}

impl SetupStep {
    /// The selector key of `error-launch-setup`.
    const fn key(&self) -> &'static str {
        match self {
            Self::MegaCdSystem => "mega-cd-system",
            Self::MegaCdPairing => "mega-cd-pairing",
            Self::AttachDisc(_) => "attach-disc",
            Self::MegaSdFirmware => "megasd-firmware",
            Self::MdPlusPack => "mdplus-pack",
        }
    }
}

thread_local! {
    /// The source catalogue, for the `en-US` summary of a typed kind.
    static SOURCE: LocaleSnapshot = LocaleSnapshot::source();
}

/// `id` from `locale`, or `english` when no catalogue has it.
fn keyed(locale: &LocaleSnapshot, id: &str, english: &str) -> String {
    if locale.has_message(id) {
        locale.t(id)
    } else {
        english.to_owned()
    }
}

/// A BIOS slot's name, as the BIOS page names it.
pub(crate) fn slot_name(locale: &LocaleSnapshot, slot: top_runtime::firmware::Slot) -> String {
    let id = format!(
        "settings-bios-slot-{}",
        top_ui::settings::option_text::id_part(slot.key())
    );
    keyed(locale, &id, crate::bios::slot_label(slot).0)
}

/// The selector key of a Mega CD region.
const fn region_key(region: top_session::CdRegion) -> &'static str {
    match region {
        top_session::CdRegion::Japan => "japan",
        top_session::CdRegion::Usa => "usa",
        top_session::CdRegion::Europe => "europe",
    }
}

/// The selector key of the board feature a header leaves open.
const fn feature_key(reason: ProfileReason) -> &'static str {
    match reason {
        ProfileReason::SerialEeprom => "serial-eeprom",
        ProfileReason::ExtendedMapper => "extended-mapper",
        ProfileReason::LargeImage => "large-image",
        ProfileReason::KnownUnresolved => "known-unresolved",
        ProfileReason::WideSsfCapacityExceeded => "wide-ssf",
    }
}

fn path_text(path: &Path) -> String {
    path.display().to_string()
}

impl ProblemKind {
    /// The message in `locale`, or `None` for a kind whose words come from
    /// elsewhere ([`Problem::summary`]).
    #[allow(clippy::too_many_lines)] // One arm per message.
    fn format(&self, locale: &LocaleSnapshot) -> Option<String> {
        Some(match self {
            Self::Other | Self::UnsupportedFamily | Self::X32CdBoot | Self::X32CdPairing(_) => {
                return None;
            }
            Self::Catalogue(message) => message.text(locale),
            Self::X32CdFirmware(problem) => match problem {
                X32CdFirmwareProblem::Missing(slot) => t!(locale => "error-x32cd-firmware-missing",
                    slot = slot_name(locale, *slot)),
                X32CdFirmwareProblem::InvalidDump(slot) => {
                    t!(locale => "error-x32cd-firmware-invalid",
                    slot = slot_name(locale, *slot))
                }
                X32CdFirmwareProblem::UnsupportedBoard => {
                    t!(locale => "error-x32cd-unsupported-board")
                }
                X32CdFirmwareProblem::RegionMismatch { expected, actual } => t!(locale =>
                    "error-x32cd-region-mismatch",
                    expected = region_key(*expected),
                    actual = region_key(*actual)
                ),
            },
            Self::GbFirmware(error) => gb_firmware_text(locale, error),
            Self::LynxFirmware(error) => lynx_firmware_text(locale, error),
            Self::Family(FamilyProblem { family, error }) => {
                let words = crate::family::of(*family).problem(error, locale);
                return words.or_else(|| match error {
                    StartError::Firmware(FirmwareError {
                        fault: FirmwareFault::Catalogue(diagnostic),
                        ..
                    }) => Some(catalogue_firmware_text(locale, diagnostic)),
                    _ => None,
                });
            }
            Self::FirmwareCatalogue(diagnostic) => catalogue_firmware_text(locale, diagnostic),
            Self::AttachedMissing(media) => attached_missing_text(locale, media),
            Self::AttachedUnreadable(slot) => {
                t!(locale => "error-attached-unreadable", slot = locale.t(slot.label))
            }
            Self::IntvFirmware(error) => intv_firmware_text(locale, error),
            Self::PsxFirmware(error) => psx_firmware_text(locale, error),
            Self::PsxNoDisc => t!(locale => "error-psx-no-disc"),
            Self::DcFirmware(error) => dc_firmware_text(locale, error),
            Self::DcNoDisc => t!(locale => "error-dc-no-disc"),
            Self::IntvCartridge(error) => crate::launch::intv::cartridge_text(locale, *error),
            Self::ChannelfFirmware(error) => channelf_firmware_text(locale, error),
            Self::ChannelfCartridge(error) => {
                crate::launch::channelf::cartridge_text(locale, *error)
            }
            Self::N64Firmware(error) => {
                let image = n64_image(locale, error.slot);
                t!(locale => "error-n64-boot-rom-unusable", image = image, detail = error.detail.as_str())
            }
            Self::N64Boot(problem) => crate::launch::n64::problem_text(locale, *problem),
            Self::VbCartridge(size) => {
                t!(locale => "error-vb-cart-size", size = size.to_string())
            }
            Self::GbaFirmware(error) => gba_firmware_text(locale, error),
            Self::ColecoFirmware(error) => coleco_firmware_text(locale, error),
            Self::ColecoCartridge(top_runtime::launch::coleco::CartridgeError::Empty) => {
                t!(locale => "error-empty-file")
            }
            Self::ColecoCartridge(_) => t!(locale => "error-coleco-cartridge"),
            Self::FdsFirmware(error) => fds_firmware_text(locale, error),
            Self::A7800(problem) => a7800_text(locale, *problem),
            Self::A5200Firmware(problem) => a5200_firmware_text(locale, problem),
            Self::A5200Cartridge(error) => a5200_cartridge_text(locale, *error),
            Self::A8Firmware(problem) => a8_firmware_text(locale, problem),
            Self::A8Cartridge(error) => a8_cartridge_text(locale, error),
            Self::MissingFile => t!(locale => "error-file-missing"),
            Self::NotInLibrary => t!(locale => "error-not-in-library"),
            Self::QueueFailed => t!(locale => "error-queue-failed"),
            Self::WorkerStopped => t!(locale => "error-worker-stopped"),
            Self::LaunchSetup(step) => {
                let path = match step {
                    SetupStep::AttachDisc(path) => path_text(path),
                    _ => String::new(),
                };
                t!(locale => "error-launch-setup", step = step.key(), path = path)
            }
            Self::SettingsChanged => t!(locale => "error-settings-changed"),
            Self::DataFoldersChanged => t!(locale => "error-data-folders-changed"),
            Self::EmptyFile => t!(locale => "error-empty-file"),
            Self::NotCartridge => t!(locale => "error-not-cartridge"),
            Self::FirmwareFile => t!(locale => "error-firmware-file"),
            Self::Archive(format) => t!(locale => "error-archive", format = *format),
            Self::MegaCdDisc => t!(locale => "error-mega-cd-disc"),
            Self::DiscFile(format) => t!(locale => "error-disc-file", format = *format),
            Self::Needs32x => t!(locale => "error-needs-32x"),
            Self::OtherSystem(system) => t!(locale => "error-other-system", system = *system),
            Self::NotJaguar => t!(locale => "error-not-jaguar"),
            Self::UnfitSave { save } => {
                t!(locale => "error-unfit-save", path = path_text(save))
            }
            Self::BatterySize { save } => {
                t!(locale => "error-battery-size", path = path_text(save))
            }
            Self::AmbiguousFamily { first, second } => {
                t!(locale => "error-ambiguous-family", first = *first, second = *second)
            }
            Self::Unidentified => t!(locale => "error-unidentified"),
            Self::PermissionDenied => t!(locale => "error-permission-denied"),
            Self::Folder => t!(locale => "error-folder"),
            Self::Unreadable => t!(locale => "error-unreadable"),
            Self::CouldNotStart => t!(locale => "error-could-not-start"),
            Self::SvpIromFile(path) => {
                t!(locale => "error-svp-irom-file", path = path_text(path))
            }
            Self::SaveKept { folder } => {
                t!(locale => "error-save-kept", folder = path_text(folder))
            }
            Self::Refused { error, save } => return refusal_text(locale, *error, save),
            Self::LibretroLoadCore { detail } => {
                t!(locale => "error-libretro-load-core", detail = detail.as_str())
            }
            Self::LibretroLoadGame { detail } => {
                t!(locale => "error-libretro-load-game", detail = detail.as_str())
            }
            Self::LibretroNoCore { extension } => {
                t!(locale => "error-libretro-no-core", extension = extension.as_str())
            }
            Self::LibretroCoreIncompatible { detail } => {
                t!(locale => "error-libretro-core-incompatible", detail = detail.as_str())
            }
        })
    }
}

/// Why the firmware catalogue has no set to start with (ADR-0091 §5). The
/// names come from the catalogue's stable keys, so a family adds only its
/// strings. A key without one shows as it is.
fn catalogue_firmware_text(locale: &LocaleSnapshot, diagnostic: &Diagnostic) -> String {
    use top_ui::settings::option_text::id_part;

    let target = diagnostic.target;
    let machine = id_part(target.machine);
    let name = |id: String, key: &str| keyed(locale, &id, key);
    let role = |key: &str| name(format!("firmware-role-{machine}-{}", id_part(key)), key);
    let revision = |choice: &Choice| match choice {
        Choice::Exact { revision, .. } => name(
            format!("firmware-revision-{machine}-{}", id_part(revision)),
            revision,
        ),
        Choice::Automatic => t!(locale => "error-firmware-catalogue-any-revision"),
    };
    let model = id_part(target.model);
    let region = id_part(target.region);
    let regional = format!("firmware-region-{machine}-{region}");
    let board = t!(
        locale => "error-firmware-catalogue-board",
        machine = name(format!("firmware-machine-{machine}"), target.machine),
        model = name(format!("firmware-model-{machine}-{model}"), target.model),
        region = if locale.has_message(&regional) {
            locale.t(&regional)
        } else {
            name(format!("firmware-region-{region}"), target.region)
        }
    );
    let wanted = revision(&diagnostic.choice);
    match &diagnostic.cause {
        Cause::Missing { role: key, .. } => t!(
            locale => "error-firmware-catalogue-missing",
            board = board,
            role = role(key),
            revision = wanted
        ),
        Cause::Conflict { role: key, other } => t!(
            locale => "error-firmware-catalogue-conflict",
            board = board,
            role = role(key),
            revision = wanted,
            other = revision(other)
        ),
        Cause::Mismatch {
            role: key,
            expected,
            ..
        } => t!(
            locale => "error-firmware-catalogue-mismatch",
            board = board,
            role = match expected.as_slice() {
                [image] if top_content::firmware::Slot::ALL.iter().any(|slot| slot.key() == *key) =>
                    format!("{} (SHA-1 {})", role(key), top_content::neogeo::qualify::hex_lower(&image.sha1)),
                _ => role(key),
            },
            revision = wanted
        ),
        Cause::UnknownRole(key) => t!(
            locale => "error-firmware-catalogue-unknown-role",
            board = board,
            role = role(key),
            revision = wanted
        ),
        Cause::Unsupported => t!(
            locale => "error-firmware-catalogue-unsupported",
            board = board,
            revision = wanted
        ),
        Cause::InvalidSet => t!(
            locale => "error-firmware-catalogue-invalid",
            board = board,
            revision = wanted
        ),
    }
}

fn gb_role_name(locale: &LocaleSnapshot, role: top_content::firmware::gb::Role) -> String {
    let id = format!(
        "settings-bios-slot-{}",
        top_ui::settings::option_text::id_part(role.id())
    );
    keyed(
        locale,
        &id,
        top_runtime::launch::gb::role_display_name(role),
    )
}

fn gb_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::launch::gb::GbFirmwareError,
) -> String {
    use top_runtime::launch::gb::GbFirmwareErrorKind;
    let role = gb_role_name(locale, error.role);
    match &error.kind {
        GbFirmwareErrorKind::MissingOfficial => t!(
            locale => "error-gb-firmware-missing",
            role = role.as_str(),
            fallback = if error.has_open_fallback { "open" } else { "handover" }
        ),
        GbFirmwareErrorKind::WrongLength { expected, found } => t!(
            locale => "error-gb-firmware-wrong-length",
            role = role.as_str(),
            expected = expected.to_string(),
            found = found.to_string()
        ),
        GbFirmwareErrorKind::UnknownDigest { .. } => {
            t!(locale => "error-gb-firmware-unknown", role = role.as_str())
        }
        GbFirmwareErrorKind::WrongRole { found } => t!(
            locale => "error-gb-firmware-wrong-role",
            role = role.as_str(),
            found = gb_role_name(locale, *found)
        ),
        GbFirmwareErrorKind::OpenWhenOfficialRequired { .. } => {
            t!(locale => "error-gb-firmware-open-not-official", role = role.as_str())
        }
        GbFirmwareErrorKind::Unreadable { message, .. } => t!(
            locale => "error-gb-firmware-unreadable",
            role = role.as_str(),
            detail = message.as_str()
        ),
    }
}

fn gba_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::launch::gba::GbaBiosError,
) -> String {
    use top_runtime::launch::gba::GbaBiosError;
    let slot = slot_name(locale, top_runtime::firmware::Slot::GbaBios);
    match error {
        GbaBiosError::Missing => t!(locale => "error-gba-bios-missing", slot = slot.as_str()),
        GbaBiosError::WrongLength { found, .. } => t!(
            locale => "error-gba-bios-wrong-length",
            slot = slot.as_str(),
            expected = top_runtime::firmware::Slot::GbaBios.size().to_string(),
            found = found.to_string()
        ),
        GbaBiosError::UnknownDigest { .. } => {
            t!(locale => "error-gba-bios-unknown", slot = slot.as_str())
        }
        GbaBiosError::Unreadable { message, .. } => t!(
            locale => "error-gba-bios-unreadable",
            slot = slot.as_str(),
            detail = message.as_str()
        ),
    }
}

fn coleco_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::launch::coleco::FirmwareError,
) -> String {
    use top_runtime::launch::coleco::FirmwareError;
    let slot = slot_name(locale, error.slot());
    match error {
        FirmwareError::Missing(_) => {
            t!(locale => "error-coleco-bios-missing", slot = slot.as_str())
        }
        FirmwareError::Unusable(_, detail) => t!(
            locale => "error-coleco-bios-unusable",
            slot = slot.as_str(),
            detail = detail.as_str()
        ),
    }
}

fn lynx_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::launch::lynx::LynxFirmwareError,
) -> String {
    use top_runtime::launch::lynx::LynxFirmwareError;
    let slot = slot_name(locale, top_runtime::firmware::Slot::LynxBoot);
    match error {
        LynxFirmwareError::Missing => {
            t!(locale => "error-lynx-firmware-missing", slot = slot.as_str())
        }
        LynxFirmwareError::WrongLength { found, .. } => t!(
            locale => "error-lynx-firmware-wrong-length",
            slot = slot.as_str(),
            expected = top_content::lynx::BOOT_ROM_LEN.to_string(),
            found = found.to_string()
        ),
        LynxFirmwareError::UnknownDigest { .. } => {
            t!(locale => "error-lynx-firmware-unknown", slot = slot.as_str())
        }
        LynxFirmwareError::Unreadable { message, .. } => t!(
            locale => "error-lynx-firmware-unreadable",
            slot = slot.as_str(),
            detail = message.as_str()
        ),
    }
}

/// Each medium is named by its slot, size and content, never by a file.
fn attached_missing_text(locale: &LocaleSnapshot, media: &[(&'static Slot, MediumId)]) -> String {
    let media: Vec<_> = media
        .iter()
        .map(|(slot, medium)| {
            t!(
                locale => "error-attached-medium",
                slot = locale.t(slot.label),
                size = medium.size.to_string(),
                scheme = match medium.scheme {
                    MediumScheme::Sha256 => "sha256",
                    MediumScheme::Fingerprint => "fingerprint",
                },
                digest = top_runtime::attachment::digest_text(medium)
            )
        })
        .collect();
    t!(locale => "error-attached-missing", media = media.join("\n"))
}

/// The ROM is named by its length and content, never by a file.
fn psx_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::launch::psx::FirmwareError,
) -> String {
    use top_runtime::{firmware::psx::digests, launch::psx::FirmwareError};
    let slot = error.slot();
    let name = slot_name(locale, slot);
    let (size, sha1) = (slot.size().to_string(), digests(slot).join(", "));
    match error {
        FirmwareError::Catalogue { error, .. } => error.to_string(),
        FirmwareError::Unusable { detail, .. } => t!(
            locale => "error-psx-firmware-unusable",
            slot = name.as_str(),
            size = size.as_str(),
            sha1 = sha1.as_str(),
            detail = detail.as_str()
        ),
    }
}

fn dc_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::launch::dc::FirmwareError,
) -> String {
    use top_runtime::{firmware::Slot, firmware::dc::digests, launch::dc::FirmwareError};
    let slot = Slot::DcBoot;
    let name = slot_name(locale, slot);
    let (size, sha1) = (slot.size().to_string(), digests().join(", "));
    match error {
        FirmwareError::Missing => t!(
            locale => "error-dc-firmware-missing",
            slot = name.as_str(),
            size = size.as_str(),
            sha1 = sha1.as_str()
        ),
        FirmwareError::Unusable { detail } => t!(
            locale => "error-dc-firmware-unusable",
            slot = name.as_str(),
            size = size.as_str(),
            sha1 = sha1.as_str(),
            detail = detail.as_str()
        ),
    }
}

fn channelf_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::launch::channelf::FirmwareError,
) -> String {
    use top_runtime::launch::channelf::{FirmwareError, accepted};
    let name = |model, slot| {
        let label = slot_name(locale, slot);
        t!(
            locale => "error-channelf-firmware-image",
            slot = label.as_str(),
            size = slot.size().to_string(),
            images = accepted(model, slot)
        )
    };
    match error {
        FirmwareError::Catalogue { error, .. } => error.to_string(),
        FirmwareError::Unusable {
            model,
            slot,
            detail,
        } => t!(
            locale => "error-channelf-firmware-unusable",
            image = name(*model, *slot),
            detail = detail.as_str()
        ),
    }
}

/// A boot ROM of the Nintendo 64 by its slot, its size and its digest.
pub(crate) fn n64_image(locale: &LocaleSnapshot, slot: top_runtime::firmware::Slot) -> String {
    let label = slot_name(locale, slot);
    t!(
        locale => "error-n64-boot-rom-image",
        slot = label.as_str(),
        size = slot.size().to_string(),
        sha1 = top_runtime::firmware::n64::sha1(slot).unwrap_or_default()
    )
}

fn intv_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::launch::intv::FirmwareError,
) -> String {
    use top_runtime::launch::intv::FirmwareError;
    let name = |slot, image: &top_content::intv::FirmwareIdentity| {
        let slot = slot_name(locale, slot);
        t!(
            locale => "error-intv-firmware-image",
            slot = slot.as_str(),
            size = image.bytes.to_string(),
            sha1 = image.sha1
        )
    };
    match error {
        FirmwareError::Missing(images) => {
            let names: Vec<_> = images
                .iter()
                .map(|(slot, image)| name(*slot, image))
                .collect();
            t!(locale => "error-intv-firmware-missing", images = names.join("; "))
        }
        FirmwareError::Unusable {
            slot,
            image,
            detail,
        } => t!(
            locale => "error-intv-firmware-unusable",
            image = name(*slot, image),
            detail = detail.as_str()
        ),
    }
}

/// Why an Atari 7800 image cannot start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum A7800Problem {
    BiosMissing(top_runtime::firmware::Slot),
    BiosWrong(top_runtime::firmware::Slot),
    BiosAmbiguous(top_runtime::firmware::Slot),
    /// The file is a BIOS or High Score Cartridge ROM.
    FirmwareImage,
    /// The header is damaged or names hardware this build does not know.
    Header,
    /// The board or media needs hardware this build does not emulate.
    Unsupported,
    /// The cartridge needs the music data of its `BupChip`, which is absent.
    MusicMissing,
    /// The music data of the cartridge is there but cannot be used.
    MusicDamaged,
    /// Nothing identifies the cartridge layout; the player picks one.
    BoardNeeded,
    /// No layout the player could pick fits a file of this size.
    NoLayout,
    /// The header and the catalogue disagree about the cartridge.
    Conflict,
}

fn a7800_text(locale: &LocaleSnapshot, problem: A7800Problem) -> String {
    match problem {
        A7800Problem::BiosMissing(slot) => {
            let name = slot_name(locale, slot);
            // The High Score Cartridge is optional hardware, so it can also
            // be unplugged.
            if slot == top_runtime::firmware::Slot::A7800HscRom {
                t!(locale => "error-a7800-hsc-missing", slot = name.as_str())
            } else {
                t!(locale => "error-a7800-bios-missing", slot = name.as_str())
            }
        }
        A7800Problem::BiosWrong(slot) => {
            let slot = slot_name(locale, slot);
            t!(locale => "error-a7800-bios-wrong", slot = slot.as_str())
        }
        A7800Problem::BiosAmbiguous(slot) => {
            let slot = slot_name(locale, slot);
            t!(locale => "error-a7800-bios-ambiguous", slot = slot.as_str())
        }
        A7800Problem::FirmwareImage => t!(locale => "error-a7800-firmware-image"),
        A7800Problem::Header => t!(locale => "error-a7800-header"),
        A7800Problem::Unsupported => t!(locale => "error-a7800-unsupported"),
        A7800Problem::MusicMissing => t!(locale => "error-a7800-music-missing"),
        A7800Problem::MusicDamaged => t!(locale => "error-a7800-music-damaged"),
        A7800Problem::BoardNeeded => t!(locale => "error-a7800-board-needed"),
        A7800Problem::NoLayout => t!(locale => "error-a7800-no-layout"),
        A7800Problem::Conflict => t!(locale => "error-a7800-conflict"),
    }
}

fn a5200_firmware_text(locale: &LocaleSnapshot, problem: &A5200FirmwareProblem) -> String {
    let slot = slot_name(locale, top_runtime::firmware::Slot::A5200Stock);
    match problem {
        A5200FirmwareProblem::Missing => {
            t!(locale => "error-a5200-bios-missing", slot = slot.as_str())
        }
        A5200FirmwareProblem::Unusable(detail) => t!(
            locale => "error-a5200-bios-unusable",
            slot = slot.as_str(),
            detail = detail.as_str()
        ),
    }
}

fn a5200_cartridge_text(
    locale: &LocaleSnapshot,
    error: top_content::a5200::ResolveError,
) -> String {
    use top_content::a5200::ResolveError;
    match error {
        ResolveError::TruncatedHeader => t!(locale => "error-a5200-cart-truncated"),
        ResolveError::InvalidOverride { .. } => t!(locale => "error-a5200-cart-wrong-choice"),
        ResolveError::UnsupportedSize { payload_len } => t!(
            locale => "error-a5200-cart-size",
            bytes = payload_len.to_string()
        ),
        ResolveError::Ambiguous { .. } => t!(locale => "error-a5200-cart-ambiguous"),
    }
}

fn a8_firmware_text(locale: &LocaleSnapshot, problem: &A8FirmwareProblem) -> String {
    use top_runtime::firmware::Slot;
    match problem {
        A8FirmwareProblem::Missing(Slot::A8Basic) => t!(locale => "a8-error-firmware-basic"),
        A8FirmwareProblem::Missing(Slot::A8XegsGame) => t!(locale => "a8-error-firmware-game"),
        A8FirmwareProblem::Missing(_) => t!(locale => "a8-error-firmware-os"),
        A8FirmwareProblem::Unusable(slot, detail) => t!(
            locale => "a8-error-firmware-unusable",
            slot = slot_name(locale, *slot),
            detail = detail.as_str()
        ),
    }
}

fn a8_cartridge_text(locale: &LocaleSnapshot, error: &top_content::a8::ResolveError) -> String {
    use top_content::a8::ResolveError;
    match error {
        ResolveError::TruncatedHeader => t!(locale => "a8-error-cart-truncated"),
        ResolveError::UnsupportedScheme { type_id, .. } => t!(
            locale => "a8-error-cart-unsupported",
            number = type_id.to_string()
        ),
        ResolveError::InvalidOverride { .. } => t!(locale => "a8-error-cart-wrong-choice"),
        ResolveError::InvalidPayloadSize { payload_len, .. } => t!(
            locale => "a8-error-cart-size",
            bytes = payload_len.to_string()
        ),
        ResolveError::AmbiguousScheme { .. } | ResolveError::AmbiguousFamily { .. } => {
            t!(locale => "a8-error-cart-ambiguous")
        }
    }
}

fn fds_firmware_text(
    locale: &LocaleSnapshot,
    error: &top_runtime::nes::FdsFirmwareError,
) -> String {
    use top_runtime::nes::FdsFirmwareError;
    let slot = slot_name(locale, top_runtime::firmware::Slot::FdsBios);
    match error {
        FdsFirmwareError::Missing { .. } => {
            t!(locale => "error-fds-firmware-missing", slot = slot.as_str())
        }
        FdsFirmwareError::WrongSize { found, .. } => t!(
            locale => "error-fds-firmware-wrong-size",
            slot = slot.as_str(),
            expected = top_runtime::nes::FDS_BIOS_SIZE.to_string(),
            found = found.to_string()
        ),
        FdsFirmwareError::UnverifiedHash { .. } => {
            t!(locale => "error-fds-firmware-unverified", slot = slot.as_str())
        }
        FdsFirmwareError::Unreadable { message, .. } => t!(
            locale => "error-fds-firmware-unreadable",
            slot = slot.as_str(),
            detail = message.as_str()
        ),
    }
}

/// The loader's refusal in `locale`; `None` for one the loader words itself.
fn refusal_text(locale: &LocaleSnapshot, error: MdLoadError, save: &Path) -> Option<String> {
    Some(match error {
        MdLoadError::NeedsBoardProfile(ProfileReason::WideSsfCapacityExceeded) => {
            t!(locale => "error-board-wide-ssf-capacity")
        }
        MdLoadError::NeedsBoardProfile(ProfileReason::LargeImage) => {
            t!(locale => "error-board-large-image")
        }
        MdLoadError::NeedsBoardProfile(reason) if !choosable(reason) => {
            t!(locale => "error-board-unsupported", feature = feature_key(reason))
        }
        MdLoadError::NeedsBoardProfile(reason) => {
            t!(locale => "error-board-needs-profile", feature = feature_key(reason))
        }
        MdLoadError::SvpIrom | MdLoadError::SvpIromMissing => t!(locale => "error-svp-irom"),
        MdLoadError::Image(ImageError::Container) => t!(locale => "error-image-container"),
        MdLoadError::Image(ImageError::PartChain) => t!(locale => "error-image-part-chain"),
        MdLoadError::Image(ImageError::Allocation) => t!(locale => "error-image-allocation"),
        MdLoadError::Cartridge(CartError::SaveLength) => {
            t!(locale => "error-save-length", path = path_text(save))
        }
        // As decimal digits, without grouping, like the detail.
        MdLoadError::Cartridge(CartError::ImageTooLarge { bytes, capacity }) => t!(locale =>
            "error-image-too-large",
            bytes = bytes.to_string(),
            capacity = capacity.to_string()
        ),
        MdLoadError::Cartridge(CartError::Board) => t!(locale => "error-board-mismatch"),
        MdLoadError::Cartridge(CartError::NoNativeInterface) => {
            t!(locale => "error-no-native-interface")
        }
        MdLoadError::XbandModemImage => t!(locale => "error-xband-modem-image"),
        MdLoadError::XbandGameBoard => t!(locale => "error-xband-game-board"),
        MdLoadError::MegaEverDrivePro(_) => return None,
        MdLoadError::State(_) | MdLoadError::NeedsProfile => t!(locale => "error-machine-setup"),
    })
}

/// What the launch-failure dialog offers for a missing file (UX-A5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MissingFileAction {
    /// Choose where the file is now, and open it from there.
    Locate,
    /// Drop the entry from the library or from Recently played.
    Remove,
}

impl MissingFileAction {
    pub(crate) const ALL: [Self; 2] = [Self::Locate, Self::Remove];

    /// The button label, in the interface language.
    pub(crate) fn label(self) -> String {
        match self {
            Self::Locate => top_i18n::t!("dialog-locate-file"),
            Self::Remove => top_i18n::t!("dialog-remove-from-library"),
        }
    }
}

/// What the error dialog shows.
#[allow(clippy::struct_excessive_bools)] // Independent offers of the dialog.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Problem {
    pub kind: ProblemKind,
    /// What happened and what to do next, for a player, in `en-US`: a typed
    /// kind formatted against the source catalogue, or the words of the
    /// component that failed. For logs, tests and errors passed on as text;
    /// the dialog formats [`Problem::message`] on every pass instead.
    pub summary: String,
    /// The error as the program names it, for a bug report. Never
    /// translated: Copy and the log carry it verbatim.
    pub detail: String,
    /// Choosing a cartridge board in the game's settings can resolve it:
    /// the dialog offers a button that opens that page.
    pub choose_board: bool,
    pub(crate) firmware: bool,
    pub(crate) firmware_system: Option<top_ui::game_list::System>,
    pub mega_cd_retry: bool,
    /// A paired Mega CD disc is gone: the dialog offers to search the library
    /// for it by content.
    pub find_disc: bool,
    /// The Game Gear of a linked pair that could not start, by name.
    pub(crate) seat: Option<&'static str>,
}

impl Problem {
    /// A problem in another component's words, shown as they are.
    pub(crate) fn new(summary: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            kind: ProblemKind::Other,
            summary: summary.into(),
            detail: detail.into(),
            choose_board: false,
            firmware: false,
            firmware_system: None,
            mega_cd_retry: false,
            find_disc: false,
            seat: None,
        }
    }

    /// A typed problem: the dialog words it in the interface language, and
    /// [`Problem::summary`] holds its `en-US` text. A kind without a message
    /// of its own keeps `fallback`.
    pub(crate) fn typed(
        kind: ProblemKind,
        fallback: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        let summary = SOURCE
            .with(|source| kind.format(source))
            .unwrap_or_else(|| fallback.into());
        Self {
            kind,
            ..Self::new(summary, detail)
        }
    }

    /// What happened and what to do next, in the interface language bound
    /// for this pass. Called on every pass, so a language switch reaches an
    /// open dialog; the detail stays as it is.
    pub(crate) fn message(&self) -> String {
        self.message_in(&top_i18n::active())
    }

    /// [`Problem::message`] in `locale`.
    pub(crate) fn message_in(&self, locale: &LocaleSnapshot) -> String {
        match (self.kind.format(locale), self.seat) {
            (Some(message), Some(seat)) => {
                t!(locale => "error-seat-could-not-start", seat = seat, message = message)
            }
            (Some(message), None) => message,
            // Another component's words, already named by seat in `summary`.
            (None, _) => self.summary.clone(),
        }
    }

    /// Replace the words with another component's sentence: the problem
    /// becomes [`ProblemKind::Other`], its detail and actions unchanged.
    pub(crate) fn retext(&mut self, summary: impl Into<String>) {
        self.kind = ProblemKind::Other;
        self.summary = summary.into();
    }

    /// Name the Game Gear of a linked pair that could not start.
    pub(crate) fn for_seat(&mut self, seat: &'static str) {
        let summary = SOURCE.with(|source| {
            t!(source => "error-seat-could-not-start", seat = seat, message = self.summary.as_str())
        });
        self.summary = summary;
        self.seat = Some(seat);
    }

    pub(crate) fn execution_strict_video() -> Self {
        LaunchMessage::new("execution-strict-video-requires-exact")
            .problem(SOURCE.with(|source| source.t("md-32xcd-strict-profile")))
    }

    /// Keep diagnostic detail stable while the dialog follows language changes.
    pub(crate) fn requires_fast(id: &'static str) -> Self {
        LaunchMessage::new(id)
            .problem("This board cannot run with Accurate. It needs Fastest with Strict video off.")
    }

    pub(crate) fn x32cd_firmware(error: top_runtime::firmware::S32xCdFirmwareError) -> Self {
        use top_runtime::firmware::S32xCdFirmwareError as Error;
        use top_runtime::mdcd::cd_region_label;

        if let Error::InvalidDump { slot, source } = &error
            && crate::bios::is_missing_choice(source)
        {
            return Self {
                firmware: true,
                firmware_system: Some(top_ui::game_list::System::X32Cd),
                ..Self::new(
                    source.to_string(),
                    format!("Missing firmware slot {}", slot.key()),
                )
            };
        }
        let (kind, detail, firmware) = match error {
            Error::Missing(slot) => (
                X32CdFirmwareProblem::Missing(slot),
                format!("Missing firmware slot {}", slot.key()),
                true,
            ),
            Error::InvalidDump { slot, source } => (
                X32CdFirmwareProblem::InvalidDump(slot),
                source.to_string(),
                true,
            ),
            Error::UnsupportedBoard => (
                X32CdFirmwareProblem::UnsupportedBoard,
                "The Japanese board with PAL has no Mega CD BIOS slot.".into(),
                false,
            ),
            Error::RegionMismatch { expected, actual } => (
                X32CdFirmwareProblem::RegionMismatch { expected, actual },
                format!(
                    "32X CD machine region {}, BIOS region {}",
                    cd_region_label(expected),
                    cd_region_label(actual)
                ),
                true,
            ),
        };
        Self {
            firmware,
            firmware_system: firmware.then_some(top_ui::game_list::System::X32Cd),
            ..Self::typed(ProblemKind::X32CdFirmware(kind), "", detail)
        }
    }

    pub(crate) fn gb_firmware(error: top_runtime::launch::gb::GbFirmwareError) -> Self {
        let system = if error.role.is_color() {
            top_ui::game_list::System::GameBoyColor
        } else {
            top_ui::game_list::System::GameBoy
        };
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(system),
            ..Self::typed(ProblemKind::GbFirmware(error), "", detail)
        }
    }

    pub(crate) fn gba_firmware(error: top_runtime::launch::gba::GbaBiosError) -> Self {
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::GameBoyAdvance),
            ..Self::typed(ProblemKind::GbaFirmware(error), "", detail)
        }
    }

    pub(crate) fn coleco_firmware(error: top_runtime::launch::coleco::FirmwareError) -> Self {
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Coleco),
            ..Self::typed(ProblemKind::ColecoFirmware(error), "", detail)
        }
    }

    pub(crate) fn coleco_cartridge(error: top_runtime::launch::coleco::CartridgeError) -> Self {
        Self::typed(ProblemKind::ColecoCartridge(error), "", error.to_string())
    }

    pub(crate) fn lynx_firmware(error: top_runtime::launch::lynx::LynxFirmwareError) -> Self {
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Lynx),
            ..Self::typed(ProblemKind::LynxFirmware(error), "", detail)
        }
    }

    pub(crate) fn family(family: Family, error: StartError) -> Self {
        if let StartError::Firmware(FirmwareError {
            fault: FirmwareFault::Catalogue(diagnostic),
            ..
        }) = error
        {
            return Self::firmware_catalogue(family, diagnostic);
        }
        let firmware = matches!(error, StartError::Firmware(_));
        let detail = match &error {
            StartError::Content(error) => format!("{} cartridge: {error:?}", family.label()),
            error => error.to_string(),
        };
        Self {
            firmware,
            firmware_system: firmware.then(|| family.system()),
            ..Self::typed(
                ProblemKind::Family(FamilyProblem { family, error }),
                detail.clone(),
                detail,
            )
        }
    }

    /// One path-free diagnostic for declared and standalone launchers.
    pub(crate) fn firmware_catalogue(family: Family, diagnostic: Box<Diagnostic>) -> Self {
        let detail = diagnostic.to_string();
        Self {
            firmware: true,
            firmware_system: Some(family.system()),
            ..Self::typed(ProblemKind::FirmwareCatalogue(diagnostic), "", detail)
        }
    }

    /// A game does not start without the media the player attached to it: it
    /// would show other states.
    pub(crate) fn attached_missing(family: Family, missing: &Missing) -> Self {
        let slot = |role: &str| slots(Some(family)).iter().find(|slot| slot.role == role);
        let media = missing
            .media
            .iter()
            .filter_map(|medium| Some((slot(&medium.role)?, medium.clone())))
            .collect();
        Self::typed(ProblemKind::AttachedMissing(media), "", missing.to_string())
    }

    pub(crate) fn attached_unreadable(slot: &'static Slot) -> Self {
        let detail = format!("The setting of the slot {} is not readable", slot.role);
        Self::typed(ProblemKind::AttachedUnreadable(slot), "", detail)
    }

    /// The slots that keep the game from starting. Without their media it can
    /// start.
    pub(crate) fn attached_slots(&self) -> Vec<&'static Slot> {
        match &self.kind {
            ProblemKind::AttachedMissing(media) => media.iter().map(|(slot, _)| *slot).collect(),
            ProblemKind::AttachedUnreadable(slot) => vec![*slot],
            ProblemKind::Family(problem) => problem.no_slot().into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// Whether another file in the slot can help. A console without the slot
    /// takes none.
    pub(crate) fn attached_file_helps(&self) -> bool {
        !matches!(&self.kind, ProblemKind::Family(problem) if problem.no_slot().is_some())
    }

    pub(crate) fn channelf_firmware(error: top_runtime::launch::channelf::FirmwareError) -> Self {
        if let top_runtime::launch::channelf::FirmwareError::Catalogue { error: inner, .. } = error
        {
            return Self::family(Family::Channelf, StartError::Firmware(inner));
        }
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Channelf),
            ..Self::typed(ProblemKind::ChannelfFirmware(error), "", detail)
        }
    }

    pub(crate) fn channelf_cartridge(error: top_content::channelf::ImageError) -> Self {
        Self::typed(
            ProblemKind::ChannelfCartridge(error),
            "",
            format!("Channel F cartridge: {error}"),
        )
    }

    pub(crate) fn n64_firmware(error: top_runtime::launch::n64::FirmwareError) -> Self {
        if let Some(inner) = error.catalogue {
            return Self::family(Family::N64, StartError::Firmware(inner));
        }
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::N64),
            ..Self::typed(ProblemKind::N64Firmware(error), "", detail)
        }
    }

    /// Only a cartridge that needs the boot ROM is a matter of firmware.
    pub(crate) fn n64_boot(problem: crate::launch::n64::BootProblem, detail: String) -> Self {
        let firmware = problem.needs_boot_rom();
        Self {
            firmware,
            firmware_system: firmware.then_some(top_ui::game_list::System::N64),
            ..Self::typed(ProblemKind::N64Boot(problem), "", detail)
        }
    }

    pub(crate) fn intv_firmware(error: top_runtime::launch::intv::FirmwareError) -> Self {
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Intellivision),
            ..Self::typed(ProblemKind::IntvFirmware(error), "", detail)
        }
    }

    pub(crate) fn psx_firmware(error: top_runtime::launch::psx::FirmwareError) -> Self {
        if let top_runtime::launch::psx::FirmwareError::Catalogue { error: inner, .. } = error {
            return Self::family(Family::Psx, StartError::Firmware(inner));
        }
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Psx),
            ..Self::typed(ProblemKind::PsxFirmware(error), "", detail)
        }
    }

    pub(crate) fn psx_no_disc() -> Self {
        Self::typed(ProblemKind::PsxNoDisc, "", "PlayStation without a disc")
    }

    pub(crate) fn dc_firmware(error: top_runtime::launch::dc::FirmwareError) -> Self {
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Dc),
            ..Self::typed(ProblemKind::DcFirmware(error), "", detail)
        }
    }

    pub(crate) fn dc_no_disc() -> Self {
        Self::typed(ProblemKind::DcNoDisc, "", "Dreamcast without a disc")
    }

    pub(crate) fn intv_cartridge(error: top_content::intv::ContentError) -> Self {
        Self::typed(
            ProblemKind::IntvCartridge(error),
            "",
            format!("Intellivision cartridge: {error}"),
        )
    }

    /// `size` is the length of the file in bytes.
    pub(crate) fn vb_cartridge(size: usize) -> Self {
        Self::typed(
            ProblemKind::VbCartridge(size),
            "",
            format!("Virtual Boy cartridge of {size} bytes"),
        )
    }

    pub(crate) fn a7800(problem: A7800Problem, detail: impl Into<String>) -> Self {
        let firmware = matches!(
            problem,
            A7800Problem::BiosMissing(_)
                | A7800Problem::BiosWrong(_)
                | A7800Problem::BiosAmbiguous(_)
        );
        Self {
            firmware,
            firmware_system: firmware.then_some(top_ui::game_list::System::Atari7800),
            ..Self::typed(ProblemKind::A7800(problem), "", detail)
        }
    }

    pub(crate) fn a5200_bios_missing() -> Self {
        Self::a5200_firmware(A5200FirmwareProblem::Missing, "BIOS missing")
    }

    pub(crate) fn a5200_bios_unusable(error: &io::Error) -> Self {
        let detail = error.to_string();
        Self::a5200_firmware(A5200FirmwareProblem::Unusable(detail.clone()), &detail)
    }

    fn a5200_firmware(problem: A5200FirmwareProblem, detail: &str) -> Self {
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Atari5200),
            ..Self::typed(ProblemKind::A5200Firmware(problem), "", detail)
        }
    }

    pub(crate) fn a5200_cartridge(error: top_content::a5200::ResolveError) -> Self {
        Self::typed(
            ProblemKind::A5200Cartridge(error),
            "",
            format!("Atari 5200 cartridge: {error:?}"),
        )
    }

    pub(crate) fn a8_firmware_missing(slot: top_runtime::firmware::Slot) -> Self {
        Self::a8_firmware(A8FirmwareProblem::Missing(slot), "XEGS firmware missing")
    }

    pub(crate) fn a8_firmware_unusable(
        slot: top_runtime::firmware::Slot,
        error: &io::Error,
    ) -> Self {
        let detail = error.to_string();
        Self::a8_firmware(A8FirmwareProblem::Unusable(slot, detail.clone()), &detail)
    }

    fn a8_firmware(problem: A8FirmwareProblem, detail: &str) -> Self {
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Atari8Bit),
            ..Self::typed(ProblemKind::A8Firmware(problem), "", detail)
        }
    }

    pub(crate) fn a8_cartridge(error: top_content::a8::ResolveError) -> Self {
        // A saved type that does not fit is fixed on the game's cartridge page.
        let choose_board = matches!(error, top_content::a8::ResolveError::InvalidOverride { .. });
        let detail = format!("Atari XEGS cartridge: {error}");
        Self {
            choose_board,
            ..Self::typed(ProblemKind::A8Cartridge(error), "", detail)
        }
    }

    pub(crate) fn fds_firmware(error: top_runtime::nes::FdsFirmwareError) -> Self {
        let detail = error.to_string();
        Self {
            firmware: true,
            firmware_system: Some(top_ui::game_list::System::Fds),
            ..Self::typed(ProblemKind::FdsFirmware(error), "", detail)
        }
    }

    pub(crate) fn x32cd_boot(error: &io::Error) -> Self {
        Self {
            kind: ProblemKind::X32CdBoot,
            ..Self::new(error.to_string(), "32X CD preflight")
        }
    }

    pub(crate) fn pairing(
        kind: PairingProblem,
        summary: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            kind: ProblemKind::X32CdPairing(kind),
            ..Self::new(summary, detail)
        }
    }
}

/// Launch failures outside the loader: the library entry, the preparation
/// worker and the desktop's own bookkeeping. Each says what to do next.
impl Problem {
    /// The library entry has no file any more, usually after a rescan.
    pub(crate) fn not_in_library() -> Self {
        Self::typed(
            ProblemKind::NotInLibrary,
            "",
            "The library entry has no file after a rescan.",
        )
    }

    /// The preparation thread could not be started.
    pub(crate) fn queue_failed(error: &io::Error) -> Self {
        Self::typed(
            ProblemKind::QueueFailed,
            "",
            format!("cartridge load thread: {error}"),
        )
    }

    /// The preparation thread ended without an answer: it panicked.
    pub(crate) fn worker_stopped(panic: Option<&str>) -> Self {
        Self::typed(
            ProblemKind::WorkerStopped,
            "",
            panic.map_or_else(
                || "The cartridge loading worker stopped unexpectedly.".to_owned(),
                |message| {
                    format!(
                        "The cartridge loading worker panicked: {}",
                        one_line(message, PANIC_DETAIL_CHARS)
                    )
                },
            ),
        )
    }

    /// A step the launch needs before the game can start failed: saving a
    /// choice it depends on, or reading a setting.
    pub(crate) fn launch_setup(step: SetupStep, error: &io::Error) -> Self {
        Self::typed(ProblemKind::LaunchSetup(step), "", error.to_string())
    }

    /// Settings that preparation reads changed before the game could start,
    /// and the request cannot be repeated on its own.
    pub(crate) fn settings_changed() -> Self {
        Self::typed(
            ProblemKind::SettingsChanged,
            "",
            "Preparation settings changed before installation.",
        )
    }

    /// A data folder moved while the game was loading.
    pub(crate) fn data_folders_changed() -> Self {
        Self::typed(
            ProblemKind::DataFoldersChanged,
            "",
            "Data folders changed before installation.",
        )
    }

    /// The failure kind for the shared log: the problem's kind and the
    /// error as the program names it.
    pub(crate) fn log_kind(&self) -> String {
        match &self.kind {
            ProblemKind::UnsupportedFamily => "unsupported_family".into(),
            ProblemKind::Other => "general".into(),
            ProblemKind::Catalogue(message) => message.id.into(),
            ProblemKind::MissingFile => "missing_file".into(),
            ProblemKind::AttachedMissing(_) => "attached_missing".into(),
            ProblemKind::AttachedUnreadable(_) => "attached_unreadable".into(),
            ProblemKind::Family(problem) if problem.no_slot().is_some() => {
                format!("{}_no_slot", problem.family.key())
            }
            ProblemKind::NotInLibrary => "not_in_library".into(),
            ProblemKind::QueueFailed => "queue_failed".into(),
            ProblemKind::WorkerStopped => "worker_stopped".into(),
            ProblemKind::LaunchSetup(_) => "launch_setup".into(),
            ProblemKind::SettingsChanged => "settings_changed".into(),
            ProblemKind::DataFoldersChanged => "data_folders_changed".into(),
            ProblemKind::EmptyFile => "empty_file".into(),
            ProblemKind::NotCartridge => "not_cartridge".into(),
            ProblemKind::FirmwareFile => "firmware_file".into(),
            ProblemKind::Archive(_) => "archive".into(),
            ProblemKind::MegaCdDisc => "mega_cd_disc".into(),
            ProblemKind::DiscFile(_) => "disc_file".into(),
            ProblemKind::Needs32x => "needs_32x".into(),
            ProblemKind::OtherSystem(_) => "other_system".into(),
            ProblemKind::NotJaguar => "not_jaguar".into(),
            ProblemKind::UnfitSave { .. } => "unfit_save".into(),
            ProblemKind::BatterySize { .. } => "battery_size".into(),
            ProblemKind::AmbiguousFamily { .. } => "ambiguous_family".into(),
            ProblemKind::Unidentified => "unidentified".into(),
            ProblemKind::PermissionDenied => "permission_denied".into(),
            ProblemKind::Folder => "folder".into(),
            ProblemKind::Unreadable => "unreadable".into(),
            ProblemKind::CouldNotStart => "could_not_start".into(),
            ProblemKind::SvpIromFile(_) => "svp_irom_file".into(),
            ProblemKind::SaveKept { .. } => "save_kept".into(),
            ProblemKind::Refused { error, .. } => format!("refused {error:?}"),
            ProblemKind::LibretroLoadCore { .. } => "libretro_load_core".into(),
            ProblemKind::LibretroLoadGame { .. } => "libretro_load_game".into(),
            ProblemKind::LibretroNoCore { .. } => "libretro_no_core".into(),
            ProblemKind::LibretroCoreIncompatible { .. } => "libretro_core_incompatible".into(),
            kind => format!("{kind:?}"),
        }
    }

    /// The recovery the dialog can offer: for a missing file, locating it
    /// or removing its entry; nothing for any other problem.
    pub(crate) fn missing_file_actions(&self) -> &'static [MissingFileAction] {
        if self.kind == ProblemKind::MissingFile {
            &MissingFileAction::ALL
        } else {
            &[]
        }
    }
}

/// How much of a panic message the dialog and the log keep.
const PANIC_DETAIL_CHARS: usize = 300;

/// `text` on one line, at most `max` characters: a log entry stays one
/// line and a dialog stays readable.
pub(crate) fn one_line(text: &str, max: usize) -> String {
    let flat = text
        .split(['\r', '\n'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ⏎ ");
    match flat.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &flat[..cut]),
        None => flat,
    }
}

/// The text of a panic payload, when it has one.
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> Option<&str> {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
}

/// The loader's refusal, carried through the runtime's `io::Error`.
#[derive(Debug)]
pub(crate) struct Refused(pub MdLoadError);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "could not load cartridge: {:?}", self.0)
    }
}

impl std::error::Error for Refused {}

#[derive(Debug)]
pub(crate) struct SvpIromFile {
    pub path: PathBuf,
    /// Why the file could not be read, or was refused.
    pub cause: io::Error,
}

impl fmt::Display for SvpIromFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The 2,048-byte SVP internal ROM at {} could not be used ({}). Choose its file in Settings → BIOS.",
            self.path.display(),
            self.cause
        )
    }
}

// The message has the cause, so `source` does not repeat it.
impl std::error::Error for SvpIromFile {}

pub(crate) fn foreign_problem(foreign: Foreign) -> Problem {
    match foreign {
        Foreign::Empty => Problem::typed(ProblemKind::EmptyFile, "", "file is 0 bytes"),
        Foreign::NotCartridge => Problem::typed(
            ProblemKind::NotCartridge,
            "",
            "Unrecognized cartridge content",
        ),
        Foreign::Firmware => Problem::typed(ProblemKind::FirmwareFile, "", "Firmware image"),
        Foreign::InvalidImage(error) => refused(MdLoadError::Image(error), Path::new("")),
        Foreign::Archive(kind) => Problem::typed(
            ProblemKind::Archive(kind),
            "",
            format!("{kind} archive signature"),
        ),
        Foreign::MegaCdDisc => {
            Problem::typed(ProblemKind::MegaCdDisc, "", "SEGADISCSYSTEM at sector 0")
        }
        Foreign::DiscFile(kind) => {
            Problem::typed(ProblemKind::DiscFile(kind), "", format!("{kind} file"))
        }
        Foreign::S32x => Problem::typed(
            ProblemKind::Needs32x,
            "",
            "system name \"SEGA 32X\" at $100",
        ),
        Foreign::OtherSystem(system) => Problem::typed(
            ProblemKind::OtherSystem(system),
            "",
            format!("{system} header"),
        ),
        Foreign::NotJaguar => Problem::typed(
            ProblemKind::NotJaguar,
            "",
            "No Jaguar boot header, headerless ROM, ABS, COFF or JagServer evidence",
        ),
    }
}

pub(crate) fn battery_size(path: &Path, actual: usize, expected: usize) -> Problem {
    Problem::typed(
        ProblemKind::BatterySize {
            save: path.to_owned(),
        },
        "",
        format!("Expected {expected} bytes of battery SRAM, found {actual}."),
    )
}

/// The player can start without `path` (ADR-0070 B4).
pub(crate) fn unfit_save(path: &Path, actual: usize, expected: usize) -> Problem {
    Problem::typed(
        ProblemKind::UnfitSave {
            save: path.to_owned(),
        },
        "",
        format!("Expected {expected} bytes in the save file, found {actual}."),
    )
}

pub(crate) fn unsupported_family(error: top_session::UnsupportedCartridgeFamily) -> Problem {
    Problem {
        kind: ProblemKind::UnsupportedFamily,
        ..Problem::new(error.to_string(), format!("{error:?}"))
    }
}

pub(crate) fn family_problem(error: FamilyError) -> Problem {
    match error {
        FamilyError::Ambiguous { first, second } => Problem::typed(
            ProblemKind::AmbiguousFamily {
                first: family_label(first),
                second: family_label(second),
            },
            "",
            error.to_string(),
        ),
        FamilyError::AmbiguousAtari => Problem::new(error.to_string(), format!("{error:?}")),
        FamilyError::Foreign(Foreign::NotCartridge) => {
            Problem::typed(ProblemKind::Unidentified, "", error.to_string())
        }
        FamilyError::Foreign(foreign) => foreign_problem(foreign),
    }
}

/// A file that could not be read at all.
pub(crate) fn unreadable(error: &io::Error) -> Problem {
    if let Some(&error) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<FamilyError>())
    {
        return family_problem(error);
    }
    if let Some(archive) = error
        .get_ref()
        .and_then(|error| error.downcast_ref::<top_content::ArchiveError>())
    {
        return Problem::new(archive.to_string(), "Cartridge archive");
    }
    // By the error kind, never by the message's words.
    let kind = match error.kind() {
        io::ErrorKind::NotFound => ProblemKind::MissingFile,
        io::ErrorKind::PermissionDenied => ProblemKind::PermissionDenied,
        io::ErrorKind::IsADirectory => ProblemKind::Folder,
        _ => ProblemKind::Unreadable,
    };
    Problem::typed(kind, "", error.to_string())
}

/// The runtime failed to start the game. `save` is the save-RAM file the
/// game was given, for a save that does not fit.
pub(crate) fn from_start(error: &io::Error, save: &Path) -> Problem {
    if let Some(pro) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<top_session::ProLoadError>())
    {
        let detail = match pro {
            top_session::ProLoadError::UnsupportedFpga(top_session::ProFpgaModel::IremM92) => {
                "Open a standalone 32X cartridge built for the M92 board 0 layout."
            }
            top_session::ProLoadError::UnsupportedFpga(_) => "Use a standard SSF configuration.",
            top_session::ProLoadError::RendererPlayOnly
            | top_session::ProLoadError::LiveM92PlayOnly => {
                let id = if *pro == top_session::ProLoadError::LiveM92PlayOnly {
                    "md-m92-requires-play"
                } else {
                    "md-pro-requires-play"
                };
                return Problem::requires_fast(id);
            }
            top_session::ProLoadError::ProgramTooLarge => {
                "Select a cartridge image of 16 MiB or less."
            }
            top_session::ProLoadError::InvalidSdCard => {
                "Check the files in the virtual SD card folder."
            }
            top_session::ProLoadError::InvalidMusicPack => {
                "Check the audio tracks in the MD+ pack."
            }
        };
        return Problem::new(pro.to_string(), detail);
    }
    if let Some(tmss) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<crate::bios::TmssError>())
    {
        let detail = format!("{}: {}", tmss.path.display(), tmss.error);
        return Problem::new(tmss.to_string(), detail);
    }
    if let Some(FirmwareError {
        family,
        fault: FirmwareFault::Catalogue(diagnostic),
    }) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<FirmwareError>())
    {
        return Problem::firmware_catalogue(*family, diagnostic.clone());
    }
    #[cfg(any(unix, windows))]
    if let Some(libretro) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<top_libretro_host::LoadError>())
    {
        return libretro_load_error(libretro);
    }
    if let Some(file) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<SvpIromFile>())
    {
        return Problem::typed(
            ProblemKind::SvpIromFile(file.path.clone()),
            "",
            format!("MdLoadError::SvpIromMissing: {}", file.cause),
        );
    }
    match error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Refused>())
    {
        Some(Refused(refusal)) => refused(*refusal, save),
        None => Problem::typed(ProblemKind::CouldNotStart, "", error.to_string()),
    }
}

/// Map a hosted libretro [`top_libretro_host::LoadError`] into a typed [`Problem`].
#[cfg(any(unix, windows))]
pub(crate) fn libretro_load_error(error: &top_libretro_host::LoadError) -> Problem {
    use top_libretro_host::LoadError;

    match error {
        LoadError::HardwareRenderUnsupported(api) => {
            let detail = format!(
                "Core requires {api} GPU hardware rendering, which is not yet supported (Tier H2)."
            );
            Problem::typed(
                ProblemKind::LibretroCoreIncompatible { detail },
                "",
                format!("LoadError::HardwareRenderUnsupported({api})"),
            )
        }
        LoadError::Version(version) => Problem::typed(
            ProblemKind::LibretroCoreIncompatible {
                detail: format!("Unsupported libretro API version {version}."),
            },
            "",
            error.to_string(),
        ),
        LoadError::InvalidAvInfo => {
            let detail = error.to_string();
            Problem::typed(
                ProblemKind::LibretroCoreIncompatible {
                    detail: detail.clone(),
                },
                "",
                detail,
            )
        }
        LoadError::NoGameUnsupported
        | LoadError::ContentNeedsPath
        | LoadError::ContentNeedsData
        | LoadError::ContentRefused => {
            let detail = error.to_string();
            Problem::typed(
                ProblemKind::LibretroLoadGame {
                    detail: detail.clone(),
                },
                "",
                detail,
            )
        }
        LoadError::Path(_)
        | LoadError::PathContainsNul
        | LoadError::Library(_)
        | LoadError::Symbol(_, _)
        | LoadError::ImageInUse => {
            let detail = error.to_string();
            Problem::typed(
                ProblemKind::LibretroLoadCore {
                    detail: detail.clone(),
                },
                "",
                detail,
            )
        }
    }
}

/// Refusal when hosted libretro content cannot be prepared for the core.
pub(crate) fn libretro_load_game(detail: impl Into<String>) -> Problem {
    let detail = detail.into();
    Problem::typed(
        ProblemKind::LibretroLoadGame {
            detail: detail.clone(),
        },
        "",
        detail,
    )
}

/// Refusal when no installed hosted libretro core supports a file's extension.
pub(crate) fn libretro_no_core(extension: &str) -> Problem {
    let ext = extension.trim().trim_start_matches('.').to_owned();
    let detail = if ext.is_empty() {
        "No installed libretro core matches this file.".to_owned()
    } else {
        format!("No installed libretro core supports .{ext}")
    };
    Problem::typed(ProblemKind::LibretroNoCore { extension: ext }, "", detail)
}

/// The running game's save could not be written as another file was
/// opened. That game stays, so its progress is not lost.
pub(crate) fn save_kept(error: &io::Error, save: &Path) -> Problem {
    let save = top_runtime::save_error_path(error).unwrap_or(save);
    let folder = save.parent().unwrap_or(save);
    Problem::typed(
        ProblemKind::SaveKept {
            folder: folder.to_owned(),
        },
        "",
        format!("{}: {error}", save.display()),
    )
}

pub(crate) fn refused(error: MdLoadError, save: &Path) -> Problem {
    let detail = format!("MdLoadError::{error:?}");
    // The loader words a flash cartridge's refusal itself.
    let fallback = match error {
        MdLoadError::MegaEverDrivePro(error) => error.to_string(),
        _ => String::new(),
    };
    Problem {
        firmware: false,
        choose_board: match error {
            MdLoadError::NeedsBoardProfile(reason) => choosable(reason),
            MdLoadError::Cartridge(CartError::Board | CartError::ImageTooLarge { .. }) => true,
            _ => false,
        },
        ..Problem::typed(
            ProblemKind::Refused {
                error,
                save: save.to_owned(),
            },
            fallback,
            detail,
        )
    }
}

/// What the Cartridge page says when the loader cannot select a board.
pub(crate) fn board_problem(error: MdLoadError) -> String {
    match error {
        MdLoadError::NeedsBoardProfile(ProfileReason::WideSsfCapacityExceeded) => {
            WIDE_SSF_CAPACITY.into()
        }
        MdLoadError::NeedsBoardProfile(reason) if !choosable(reason) => format!(
            "Auto cannot choose: this cartridge uses {}, and none of the boards below \
             is a match.",
            board_feature(reason)
        ),
        MdLoadError::NeedsBoardProfile(reason) => format!(
            "Auto cannot choose: this cartridge uses {}, which its header does not \
             fully describe. Choose a board below.",
            board_feature(reason)
        ),
        other => refused(other, Path::new("")).summary,
    }
}

const WIDE_SSF_CAPACITY: &str =
    "This ROM exceeds the 128 MiB capacity of the Wide SSF compatibility mapper.";

/// Whether a board in the Cartridge page's list can supply what the header
/// leaves open. SSF and the T-5740 SPI profile each have an explicit choice.
fn choosable(reason: ProfileReason) -> bool {
    matches!(
        reason,
        ProfileReason::ExtendedMapper | ProfileReason::SerialEeprom
    )
}

/// The part of the board the header leaves open, as a player would name it.
fn board_feature(reason: ProfileReason) -> &'static str {
    match reason {
        ProfileReason::SerialEeprom => "a serial EEPROM save chip (a T-5740 board)",
        ProfileReason::ExtendedMapper => "an extended bank-switching mapper (SSF)",
        ProfileReason::LargeImage => "more than 32 MiB of ROM, beyond the default mappers",
        ProfileReason::KnownUnresolved => "a known unresolved board",
        ProfileReason::WideSsfCapacityExceeded => "more than 128 MiB of ROM",
    }
}

#[cfg(test)]
pub(crate) fn assert_catalogue(problem: &Problem, family: Family, labels: &[&str]) {
    assert!(matches!(problem.kind, ProblemKind::FirmwareCatalogue(_)));
    assert!(problem.firmware);
    assert_eq!(problem.firmware_system, Some(family.system()));
    assert!(!problem.detail.contains(['/', '\\']), "{}", problem.detail);
    for tag in ["en-US", "de", "es", "ja", "pt-BR"] {
        let locale = LocaleSnapshot::for_tag(tag);
        let text = problem.message_in(&locale);
        assert!(!text.contains(['/', '\\']), "{tag}: {text}");
        for label in labels {
            let id = format!("firmware-{label}");
            assert!(locale.has_message(&id), "{tag}: {id}");
            let part = locale.t(&id);
            assert!(text.contains(&part), "{tag}: {part} in {text}");
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;
    use top_session::StateError;

    #[test]
    fn x32cd_profile_refusals_follow_the_dialog_language_and_keep_english_details() {
        let german = LocaleSnapshot::for_tag("de");
        let strict = Problem::execution_strict_video();
        assert!(strict.detail.contains("Accurate"));
        assert!(strict.message_in(&german).contains("Präzise"));
        for id in ["md-m92-requires-play", "md-pro-requires-play"] {
            let problem = Problem::requires_fast(id);
            assert!(problem.detail.contains("Accurate"));
            let translated = problem.message_in(&german);
            assert!(translated.contains("Version"));
            assert!(translated.contains("Am schnellsten"));
            assert!(problem.summary.contains("build"));
        }
    }

    #[test]
    fn m92_play_only_refusal_explains_unavailable_profile() {
        let error = io::Error::other(top_session::ProLoadError::LiveM92PlayOnly);
        let problem = from_start(&error, Path::new(""));
        assert!(problem.summary.contains("Fastest profile"));
        assert!(problem.detail.contains("Accurate"));
        let portuguese = LocaleSnapshot::for_tag("pt-BR");
        assert!(problem.message_in(&portuguese).contains("Mais rápido"));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn libretro_hardware_render_refusal_names_gpu_api_and_tier_h2() {
        let error = io::Error::new(
            io::ErrorKind::Unsupported,
            top_libretro_host::LoadError::HardwareRenderUnsupported("OpenGL Core".into()),
        );
        let problem = from_start(&error, Path::new(""));
        assert!(matches!(
            problem.kind,
            ProblemKind::LibretroCoreIncompatible { .. }
        ));
        assert!(
            problem.summary.contains("OpenGL Core"),
            "{}",
            problem.summary
        );
        assert!(
            problem.summary.contains("GPU hardware rendering"),
            "{}",
            problem.summary
        );
        assert!(problem.summary.contains("Tier H2"), "{}", problem.summary);
        assert_eq!(
            problem.detail,
            "LoadError::HardwareRenderUnsupported(OpenGL Core)"
        );
        assert_eq!(problem.log_kind(), "libretro_core_incompatible");

        let content_err = io::Error::other(top_libretro_host::LoadError::ContentRefused);
        let content_problem = from_start(&content_err, Path::new(""));
        assert!(matches!(
            content_problem.kind,
            ProblemKind::LibretroLoadGame { .. }
        ));
        assert_eq!(content_problem.log_kind(), "libretro_load_game");

        let no_core = libretro_no_core(".gba");
        assert_eq!(
            no_core.kind,
            ProblemKind::LibretroNoCore {
                extension: "gba".into()
            }
        );
        assert!(no_core.summary.contains(".gba"), "{}", no_core.summary);
        assert_eq!(no_core.log_kind(), "libretro_no_core");
    }

    fn rom(system: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 0x8000];
        bytes[0x100..0x100 + system.len()].copy_from_slice(system);
        bytes
    }

    fn identify(path: &Path, head: &[u8]) -> Option<Foreign> {
        super::identify(path, head, head.len() as u64).err()
    }

    #[test]
    fn identifies_only_what_it_can_name() {
        let path = Path::new("game.bin");
        assert_eq!(identify(path, &rom(b"SEGA MEGA DRIVE ")), None);
        assert_eq!(identify(path, &rom(b"SEGA GENESIS    ")), None);
        assert_eq!(identify(path, &[0; 16]), Some(Foreign::NotCartridge));
        assert_eq!(identify(path, &[]), Some(Foreign::Empty));
        assert_eq!(
            identify(path, &rom(b"SEGA 32X        ")),
            Some(Foreign::S32x)
        );
        assert_eq!(
            identify(Path::new("game.zip"), b"PK\x03\x04rest"),
            Some(Foreign::Archive("ZIP"))
        );
        assert_eq!(
            identify(path, b"7z\xbc\xaf\x27\x1c"),
            Some(Foreign::Archive("7z"))
        );
        let mut iso = vec![0; 0x800];
        iso[..14].copy_from_slice(b"SEGADISCSYSTEM");
        assert_eq!(identify(path, &iso), Some(Foreign::MegaCdDisc));
        let mut raw = vec![0; 0x930];
        raw[0x10..0x1e].copy_from_slice(b"SEGADISCSYSTEM");
        assert_eq!(identify(path, &raw), Some(Foreign::MegaCdDisc));
        assert_eq!(
            identify(Path::new("Disc.CUE"), b"FILE \"track01.bin\" BINARY"),
            Some(Foreign::DiscFile("cue"))
        );
        assert_eq!(identify(path, b"MComprHD"), Some(Foreign::DiscFile("CHD")));
        assert_eq!(
            identify(path, b"NES\x1a\x02\x01"),
            Some(Foreign::OtherSystem("NES"))
        );
        let mut sms = vec![0; 0x8000];
        sms[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        assert_eq!(
            identify(Path::new("game.sms"), &sms),
            Some(Foreign::OtherSystem("Master System or Game Gear"))
        );
        // A Master System image under a cartridge extension: Z80 code at
        // the start is no 68000 reset vector.
        sms[..8].copy_from_slice(&[0xf3, 0xed, 0x56, 0xc3, 0x85, 0x7f, 0x00, 0x01]);
        assert_eq!(
            identify(path, &sms),
            Some(Foreign::OtherSystem("Master System or Game Gear"))
        );
        // A Mega Drive header wins over a stray Master System tag.
        let mut both = rom(b"SEGA MEGA DRIVE ");
        both[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        assert_eq!(identify(path, &both), None);
    }

    /// The images the review found misread (reference 341): each is one the loader
    /// runs as a Mega Drive cartridge, or a 32X one hidden by byte order.
    pub(crate) fn mega_drive_images() -> Vec<(&'static str, Vec<u8>)> {
        let mut cart = synthetic_cartridge();
        cart[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        let swapped: Vec<u8> = cart.chunks(2).flat_map(|p| [p[1], p[0]]).collect();
        let mut headerless = synthetic_headerless();
        headerless[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        vec![
            ("tagged.bin", cart),
            ("swapped.bin", swapped),
            ("headerless.bin", headerless),
        ]
    }

    /// A cartridge the loader accepts: 68000 vectors, a header, and a
    /// loop at $200. `TMR SEGA` is placed by the callers.
    pub(crate) fn synthetic_cartridge() -> Vec<u8> {
        let mut cart = vec![0; 0x8000];
        cart[..8].copy_from_slice(&[0x00, 0xff, 0xfe, 0x00, 0x00, 0x00, 0x02, 0x00]);
        cart[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        cart[0x1a0..0x1a8].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0x7f, 0xff]);
        cart[0x1f0] = b'J';
        cart[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
        cart
    }

    pub(crate) fn synthetic_headerless() -> Vec<u8> {
        let mut cart = synthetic_cartridge();
        cart[0x100..0x200].fill(0);
        for vector in cart[8..0x80].as_chunks_mut::<4>().0 {
            *vector = 0x204_u32.to_be_bytes();
        }
        cart[12 * 4..15 * 4].fill(0); // Unused entries.
        cart[25 * 4..26 * 4].copy_from_slice(&0x00ff_0400_u32.to_be_bytes());
        cart[0x204..0x206].copy_from_slice(&[0x4e, 0x73]); // RTE
        cart
    }

    #[test]
    fn headerless_cartridges_need_plausible_reset_vectors() {
        let path = Path::new("homebrew");
        let mut cart = synthetic_headerless();
        for stack in [
            0x00ff_fe00_u32,
            0x00ff_e000,
            0x00ff_fffe,
            0x00e0_0000,
            0xffe0_fffe,
            0xffff_8000,
        ] {
            cart[..4].copy_from_slice(&stack.to_be_bytes());
            assert_eq!(identify(path, &cart), None, "stack ${stack:08x}");
        }
        cart[3] |= 1;
        assert_eq!(identify(path, &cart), Some(Foreign::NotCartridge));
        cart[3] &= !1;
        cart[4..8].copy_from_slice(&0x8000_u32.to_be_bytes());
        assert_eq!(identify(path, &cart), Some(Foreign::NotCartridge));
    }

    #[test]
    fn a_valid_stack_and_reset_pc_do_not_make_a_cartridge() {
        let path = Path::new("unrecognized.bin");
        let mut cart = synthetic_headerless();
        cart[8..16].fill(0x55);
        assert_eq!(identify(path, &cart), None, "28 usable vectors");
        cart[31 * 4..32 * 4].fill(0x55);
        assert_eq!(
            identify(path, &cart),
            Some(Foreign::NotCartridge),
            "27 usable vectors"
        );
    }

    #[test]
    fn rejects_untagged_mpeg_audio_even_with_plausible_vectors() {
        for (header, size) in [
            ([0xff, 0xff, 0x84, 0x00], 256), // MPEG-1 Layer I, 256 kb/s at 48 kHz.
            ([0xff, 0xfd, 0x84, 0x00], 384), // MPEG-1 Layer II, 128 kb/s at 48 kHz.
            ([0xff, 0xfb, 0x94, 0x00], 384), // MPEG-1 Layer III, 128 kb/s at 48 kHz.
            ([0xff, 0xf3, 0x84, 0x00], 192), // MPEG-2 Layer III, 64 kb/s at 24 kHz.
        ] {
            let mut cart = synthetic_headerless();
            cart[..4].copy_from_slice(&header);
            cart[size..size + 4].copy_from_slice(&header);
            assert_eq!(
                identify(Path::new("renamed.bin"), &cart),
                Some(Foreign::NotCartridge),
                "frame header {header:02x?}"
            );
        }

        let mut single_frame = [0; 384];
        single_frame[..8].copy_from_slice(b"\xff\xfb\x94\x00\x00\x00\x01\x00");
        assert_eq!(
            identify(Path::new("single-frame.mp3"), &single_frame),
            Some(Foreign::NotCartridge)
        );
    }

    #[test]
    fn rejects_mdat_first_movies_even_with_plausible_vectors() {
        let mut cart = synthetic_headerless();
        // The box size looks like an initial SSP and 'mdat' like a reset PC.
        cart[..8].copy_from_slice(b"\x00\xe0\x00\x00mdat");
        assert_eq!(
            super::identify(Path::new("video.mov"), &cart, 0x00e0_0000),
            Err(Foreign::NotCartridge)
        );
    }

    #[test]
    fn rejects_java_classes_even_with_plausible_vectors() {
        let mut cart = synthetic_headerless();
        cart[..8].copy_from_slice(b"\xca\xfe\xba\xbe\x00\x00\x00\x34");
        assert_eq!(
            identify(Path::new("Java8.class"), &cart),
            Some(Foreign::NotCartridge)
        );
    }

    #[test]
    fn mega_drive_images_with_stray_tags_are_left_to_the_loader() {
        let settings = top_session::MdSettings::default();
        for (name, image) in mega_drive_images() {
            assert_eq!(identify(Path::new(name), &image), None, "{name}");
            assert!(
                settings
                    .load(
                        &image,
                        top_session::Format::Auto,
                        Box::new([]),
                        &[],
                        std::num::NonZeroU64::MIN,
                    )
                    .is_ok(),
                "{name}: the loader runs it"
            );
        }
        let mut x32 = synthetic_cartridge();
        x32[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        let swapped: Vec<u8> = x32.chunks(2).flat_map(|p| [p[1], p[0]]).collect();
        assert_eq!(
            identify(Path::new("game.bin"), &swapped),
            Some(Foreign::S32x)
        );
    }

    #[test]
    fn generic_profile_reasons_name_the_board_feature_and_never_a_board() {
        let save = Path::new("save.ram");
        for (reason, feature) in [
            (ProfileReason::SerialEeprom, "serial EEPROM"),
            (ProfileReason::ExtendedMapper, "bank-switching mapper"),
            (ProfileReason::LargeImage, "more than 32 MiB"),
            (ProfileReason::KnownUnresolved, "known unresolved board"),
        ] {
            let problem = refused(MdLoadError::NeedsBoardProfile(reason), save);
            assert!(problem.summary.contains(feature), "{problem:?}");
            assert_eq!(
                problem.summary.contains("flash cartridge"),
                reason == ProfileReason::LargeImage,
                "{problem:?}"
            );
            let page = board_problem(MdLoadError::NeedsBoardProfile(reason));
            assert!(page.contains(feature));
            assert_eq!(
                problem.detail,
                format!("MdLoadError::NeedsBoardProfile({reason:?})")
            );
            if matches!(
                reason,
                ProfileReason::LargeImage | ProfileReason::KnownUnresolved
            ) {
                assert!(
                    problem.summary.contains("so it cannot start this game."),
                    "{problem:?}"
                );
                assert!(!problem.choose_board);
                assert!(page.ends_with("is a match."), "{page}");
                continue;
            }
            assert!(
                problem
                    .summary
                    .ends_with("Choose a cartridge board in this game's settings."),
                "{problem:?}"
            );
            assert!(
                problem.summary.contains("needs a board profile"),
                "{problem:?}"
            );
            assert!(problem.choose_board);
            assert!(page.ends_with("Choose a board below."), "{page}");
        }
    }

    #[test]
    fn wide_ssf_capacity_refusal_names_actual_bound_without_offering_a_board() {
        let error = MdLoadError::NeedsBoardProfile(ProfileReason::WideSsfCapacityExceeded);
        let problem = refused(error, Path::new(""));
        assert_eq!(
            problem.summary,
            "This ROM exceeds the 128 MiB capacity of the Wide SSF compatibility mapper."
        );
        assert_eq!(board_problem(error), problem.summary);
        assert!(!problem.choose_board);
        assert!(!problem.summary.contains("more than 32 MiB"));
    }

    #[test]
    fn the_runtime_error_keeps_the_refusal() {
        let save = PathBuf::from("/data/games/abc/save.ram");
        let error = io::Error::other(Refused(MdLoadError::Cartridge(CartError::SaveLength)));
        let problem = from_start(&error, &save);
        assert!(
            problem.summary.contains("/data/games/abc/save.ram"),
            "{problem:?}"
        );
        assert_eq!(problem.detail, "MdLoadError::Cartridge(SaveLength)");
        assert!(!problem.choose_board);
        let svp = from_start(&io::Error::other(Refused(MdLoadError::SvpIrom)), &save);
        assert!(svp.summary.contains("SVP"));
        assert!(!svp.choose_board);
        // A split image cannot be opened from one file: no advice to gather
        // the parts that Open could not act on (reference 341 review).
        let split = refused(MdLoadError::Image(ImageError::PartChain), &save);
        assert!(split.summary.contains("single-file copy"), "{split:?}");
        assert!(!split.summary.contains("folder"), "{split:?}");
        let misfit = refused(MdLoadError::Cartridge(CartError::Board), &save);
        assert!(misfit.choose_board);
        // Anything else still says what failed, with the error as detail.
        let other = from_start(&io::Error::other("symbols.elf: bad section"), &save);
        assert_eq!(other.summary, "TopEmu could not start this game.");
        assert_eq!(other.detail, "symbols.elf: bad section");
        let overflow = refused(
            MdLoadError::Cartridge(CartError::ImageTooLarge {
                bytes: 4_194_306,
                capacity: 4_194_304,
            }),
            &save,
        );
        assert!(overflow.choose_board);
        assert!(overflow.summary.contains("4194306 bytes"));
        assert!(overflow.summary.contains("4194304 bytes"));
        let state = refused(MdLoadError::State(StateError::InvalidScalar), &save);
        assert!(state.summary.contains("Settings"));
    }

    #[test]
    fn panic_details_and_log_lines_stay_on_one_short_line() {
        assert_eq!(one_line("a\r\nb\n\nc", 50), "a ⏎ b ⏎ c");
        assert_eq!(one_line("ééééé", 3), "ééé…");
        let long = "x".repeat(5000) + "\nsecond line";
        let problem = Problem::worker_stopped(Some(&long));
        assert!(!problem.detail.contains('\n'));
        assert!(problem.detail.ends_with('…'));
        assert!(
            problem.detail.chars().count() < 400,
            "{}",
            problem.detail.len()
        );
    }

    #[test]
    fn x32cd_region_mismatch_names_both_regions() {
        let problem =
            Problem::x32cd_firmware(top_runtime::firmware::S32xCdFirmwareError::RegionMismatch {
                expected: top_session::CdRegion::Europe,
                actual: top_session::CdRegion::Japan,
            });
        assert_eq!(
            problem.kind,
            ProblemKind::X32CdFirmware(X32CdFirmwareProblem::RegionMismatch {
                expected: top_session::CdRegion::Europe,
                actual: top_session::CdRegion::Japan,
            })
        );
        assert!(problem.firmware);
        assert_eq!(
            problem.summary,
            "The Mega CD BIOS is for Japan. Choose a BIOS for Europe in Settings → BIOS."
        );
    }

    #[test]
    fn absent_native_cartridge_interface_has_a_dedicated_refusal() {
        let problem = refused(
            MdLoadError::Cartridge(CartError::NoNativeInterface),
            Path::new("save.ram"),
        );
        assert_eq!(
            problem.summary,
            "This console profile has no native Mega Drive cartridge interface."
        );
        assert!(!problem.choose_board);
    }

    #[test]
    fn unusable_svp_file_names_the_path_in_the_launch_dialog() {
        let scratch = crate::launch::tests::Scratch::new("svp-message");
        let path = scratch.0.join("svp.bin");
        std::fs::write(&path, [0]).unwrap();
        let error = crate::svp_irom(&path).unwrap_err();
        let problem = from_start(&error, &scratch.0.join("save.ram"));
        assert!(problem.summary.contains("2,048-byte SVP internal ROM"));
        assert!(problem.summary.contains(&path.display().to_string()));
        assert_eq!(
            problem.detail,
            "MdLoadError::SvpIromMissing: Expected 2048 bytes."
        );
        assert!(!problem.choose_board);

        // A file that is gone keeps the system's own reason.
        std::fs::remove_file(&path).unwrap();
        let error = crate::svp_irom(&path).unwrap_err();
        let gone = from_start(&error, &scratch.0.join("save.ram"));
        assert_eq!(gone.kind, ProblemKind::SvpIromFile(path.clone()));
        let reason = std::fs::read(&path).unwrap_err().to_string();
        assert!(gone.detail.contains(&reason), "{}", gone.detail);
    }

    /// UX-A5: a file that is gone is its own kind, found by the error kind
    /// whatever the message says, and offers Locate file… and Remove from
    /// library.
    #[test]
    fn missing_files_are_typed_and_offer_recovery() {
        for error in [
            io::Error::from(io::ErrorKind::NotFound),
            io::Error::new(io::ErrorKind::NotFound, "anything at all"),
        ] {
            let problem = unreadable(&error);
            assert_eq!(problem.kind, ProblemKind::MissingFile);
            assert_eq!(problem.log_kind(), "missing_file");
            assert_eq!(
                problem.missing_file_actions(),
                [MissingFileAction::Locate, MissingFileAction::Remove]
            );
        }
        assert_eq!(MissingFileAction::Locate.label(), "Locate file…");
        assert_eq!(MissingFileAction::Remove.label(), "Remove from library");
        // Words alone do not make a missing file.
        let worded = unreadable(&io::Error::other("No such file or directory"));
        assert_eq!(worded.kind, ProblemKind::Unreadable);
        assert!(worded.missing_file_actions().is_empty());
        let denied = unreadable(&io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(denied.kind, ProblemKind::PermissionDenied);
        assert!(denied.missing_file_actions().is_empty());
    }

    #[test]
    fn unreadable_files_say_what_to_do() {
        let gone = unreadable(&io::Error::from(io::ErrorKind::NotFound));
        assert!(gone.summary.starts_with("The file is no longer there."));
        let denied = unreadable(&io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(denied.summary.contains("permissions"));
        for foreign in [
            Foreign::Empty,
            Foreign::Archive("ZIP"),
            Foreign::MegaCdDisc,
            Foreign::DiscFile("cue"),
            Foreign::S32x,
            Foreign::OtherSystem("NES"),
        ] {
            let problem = foreign_problem(foreign);
            assert!(problem.summary.ends_with('.'), "{problem:?}");
            assert!(!problem.detail.is_empty());
        }
    }

    /// UX-B3: a typed problem is worded in the interface language on every
    /// pass, so switching language reaches an open dialog, while the
    /// summary (logs) and the detail (Copy) stay `en-US` as made.
    #[test]
    fn typed_problems_follow_a_live_language_switch() {
        let source = LocaleSnapshot::source();
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        let gone = unreadable(&io::Error::new(io::ErrorKind::NotFound, "game.md: gone"));
        assert_eq!(gone.message_in(&source), gone.summary);
        let shown = gone.message_in(&pseudo);
        assert!(top_ui::i18n::is_pseudo_text(&shown), "{shown}");
        assert_ne!(shown, gone.summary);
        assert!(gone.summary.starts_with("The file is no longer there."));
        assert_eq!(gone.detail, "game.md: gone");
        // The interface language bound for a pass is the one `message` uses.
        let (english, switched) = (
            top_i18n::with_locale(&source, || gone.message()),
            top_i18n::with_locale(&pseudo, || gone.message()),
        );
        assert_eq!(english, gone.summary);
        assert_eq!(switched, shown);
        // A seat-named problem keeps one seat prefix in either language.
        let mut seat = Problem::worker_stopped(None);
        seat.for_seat("Left Game Gear");
        assert_eq!(seat.message_in(&source), seat.summary);
        assert_eq!(seat.summary.matches("Left Game Gear").count(), 1);
        assert!(top_ui::i18n::is_pseudo_text(&seat.message_in(&pseudo)));
        // Another component's words are shown as they are.
        let mut other = gone;
        other.retext("A tape is open elsewhere.");
        assert_eq!(other.kind, ProblemKind::Other);
        assert_eq!(other.message_in(&pseudo), "A tape is open elsewhere.");
    }

    /// One diagnostic of each cause for a Pippin Atmark that wants ROM 1.0.
    fn pippin_diagnostics() -> [Diagnostic; 6] {
        use top_content::firmware::{
            catalogue::{Class, Measured},
            pippin,
        };
        use top_core::pippin::Model;

        let target = pippin::target(Model::Atmark);
        let exact = |revision| Choice::Exact {
            class: Class::Stock,
            revision,
        };
        let row = pippin::sets()
            .iter()
            .find(|row| row.target == target && row.revision == "1.0")
            .unwrap();
        let lane = &row.roles[3];
        [
            Cause::Missing {
                role: lane.key,
                expected: lane.accepted.clone(),
            },
            Cause::Conflict {
                role: lane.key,
                other: exact("1.3"),
            },
            Cause::Mismatch {
                role: lane.key,
                expected: lane.accepted.clone(),
                found: Measured::file(b"other").image(),
            },
            Cause::UnknownRole("lane-9"),
            Cause::Unsupported,
            Cause::InvalidSet,
        ]
        .map(|cause| Diagnostic {
            target,
            requested: exact("1.0"),
            choice: exact("1.0"),
            cause,
        })
    }

    /// Both routes to the dialog give the same words, name the board, and
    /// have no path.
    #[test]
    fn firmware_catalogue_problems_name_the_board_in_every_language() {
        let source = LocaleSnapshot::source();
        let pseudo = LocaleSnapshot::for_tag("en-XA");
        for diagnostic in pippin_diagnostics() {
            let detail = diagnostic.to_string();
            let with_role = !matches!(diagnostic.cause, Cause::Unsupported | Cause::InvalidSet);
            let direct = Problem::firmware_catalogue(Family::Pippin, Box::new(diagnostic.clone()));
            let declared = Problem::family(
                Family::Pippin,
                StartError::Firmware(FirmwareError {
                    family: Family::Pippin,
                    fault: FirmwareFault::Catalogue(Box::new(diagnostic)),
                }),
            );
            assert_eq!(direct.summary, declared.summary);
            for problem in [&direct, &declared] {
                assert!(problem.firmware);
                assert_eq!(problem.firmware_system, Some(Family::Pippin.system()));
                assert_eq!(problem.detail, detail);
                let text = problem.message_in(&source);
                assert_eq!(text, problem.summary);
                assert!(text.contains("Pippin Atmark (Japan)"), "{text}");
                assert!(text.contains("ROM 1.0"), "{text}");
                assert!(text.contains("Settings → BIOS"), "{text}");
                assert_eq!(text.contains("lane"), with_role, "{text}");
                for id in ["error-firmware", "firmware-"] {
                    assert!(!text.contains(id), "{text}");
                }
                assert!(!format!("{text}{detail}").contains(['/', '\\']), "{text}");
                let shown = problem.message_in(&pseudo);
                assert!(top_ui::i18n::is_pseudo_text(&shown), "{shown}");
                assert_ne!(shown, text);
            }
            for tag in ["de", "es", "ja", "pt-BR"] {
                let text = direct.message_in(&LocaleSnapshot::for_tag(tag));
                assert_ne!(text, direct.summary);
                assert!(text.contains("Pippin Atmark"), "{tag}: {text}");
                assert!(
                    text.contains("1.0") && text.contains("BIOS"),
                    "{tag}: {text}"
                );
            }
        }
    }

    /// The error of a real console start keeps its catalogue facts.
    #[test]
    fn a_pippin_start_without_firmware_names_the_board_and_no_path() {
        use top_host_api::clock::{ClockChoice, HostInstant};
        use top_runtime::{
            config::Config,
            family::pippin::{Console, MODEL_KEY, ROM_KEY},
            start::{Content, StartRequest},
        };

        let scratch = crate::launch::tests::Scratch::new("pippin-firmware");
        let saves = scratch.0.join("saves");
        let mut config = Config::default();
        config.options.insert(ROM_KEY.into(), "1.0".into());
        config.options.insert(MODEL_KEY.into(), "atmark".into());
        let profile = top_content::Profile::from_key("apple.pippin").unwrap();
        let request = StartRequest {
            config: &config,
            key: "disc",
            content: &Content::new(profile, []),
            firmware: &scratch.0,
        };
        let clock = ClockChoice::Host(HostInstant {
            utc: 15,
            offset_seconds: 0,
        });
        let error = Console::open(
            &request,
            top_core::pippin::DiscSet::default(),
            clock,
            Some(saves.clone().into()),
        )
        .err()
        .unwrap();
        let problem = from_start(&error, &saves);
        assert!(matches!(problem.kind, ProblemKind::FirmwareCatalogue(_)));
        assert!(problem.firmware);
        assert_eq!(problem.firmware_system, Some(Family::Pippin.system()));
        assert_eq!(
            problem.summary,
            "Pippin Atmark (Japan) needs lane 1 for ROM 1.0. \
             Add the missing file in Settings → BIOS."
        );
        let portuguese = problem.message_in(&LocaleSnapshot::for_tag("pt-BR"));
        assert!(
            portuguese.contains("Pippin Atmark (Japão) precisa de faixa 1 para ROM 1.0"),
            "{portuguese}"
        );
        for text in [&problem.summary, &problem.detail, &portuguese] {
            assert!(!text.contains(['/', '\\']), "{text}");
        }
        assert!(!saves.exists());
    }

    #[test]
    fn a_missing_pippin_lane_and_a_split_set_read_as_whole_sentences() {
        let [missing, conflict, ..] = pippin_diagnostics();
        let text =
            |diagnostic| Problem::firmware_catalogue(Family::Pippin, Box::new(diagnostic)).summary;
        assert_eq!(
            text(missing),
            "Pippin Atmark (Japan) needs lane 4 for ROM 1.0. \
             Add the missing file in Settings → BIOS."
        );
        assert_eq!(
            text(conflict),
            "Pippin Atmark (Japan) needs lane 4 for ROM 1.0, but the one found belongs to \
             ROM 1.3. Files of different revisions cannot be mixed. \
             Add the matching file in Settings → BIOS."
        );
    }

    /// A family without strings yet still names everything by its keys, and
    /// an automatic choice has no revision to name.
    #[test]
    fn firmware_catalogue_text_falls_back_to_the_catalogue_keys() {
        let [mut missing, .., mut unsupported, _] = pippin_diagnostics();
        for diagnostic in [&mut missing, &mut unsupported] {
            diagnostic.target.machine = "example";
            diagnostic.target.region = "moon";
        }
        unsupported.choice = Choice::Automatic;
        let source = LocaleSnapshot::source();
        let text = catalogue_firmware_text(&source, &missing);
        assert!(
            text.starts_with("example atmark (moon) needs lane-4 for 1.0."),
            "{text}"
        );
        let text = catalogue_firmware_text(&source, &unsupported);
        assert!(text.contains("any known revision"), "{text}");
    }

    /// UX-B3: every typed kind has a whole message in the source catalogue,
    /// so no dialog falls back to an id.
    #[test]
    fn typed_kinds_have_source_messages() {
        let source = LocaleSnapshot::source();
        let gamecom = |error| {
            ProblemKind::Family(FamilyProblem {
                family: Family::Gamecom,
                error,
            })
        };
        for kind in [
            ProblemKind::A5200Firmware(A5200FirmwareProblem::Missing),
            ProblemKind::A5200Cartridge(top_content::a5200::ResolveError::TruncatedHeader),
            ProblemKind::A8Firmware(A8FirmwareProblem::Missing(
                top_runtime::firmware::Slot::A8XegsOs,
            )),
            ProblemKind::A8Firmware(A8FirmwareProblem::Missing(
                top_runtime::firmware::Slot::A8Basic,
            )),
            ProblemKind::A8Firmware(A8FirmwareProblem::Missing(
                top_runtime::firmware::Slot::A8XegsGame,
            )),
            ProblemKind::A8Cartridge(top_content::a8::ResolveError::TruncatedHeader),
            ProblemKind::ColecoFirmware(top_runtime::launch::coleco::FirmwareError::Missing(
                top_runtime::firmware::Slot::ColecoPalBios,
            )),
            ProblemKind::ColecoCartridge(top_runtime::launch::coleco::CartridgeError::Empty),
            ProblemKind::ColecoCartridge(
                top_runtime::launch::coleco::CartridgeError::UnknownBoard { len: 1 },
            ),
            gamecom(StartError::Content(Box::new(
                top_session::GamecomBootError::Cartridge(
                    top_session::gamecom::CartridgeError::Empty,
                ),
            ))),
            ProblemKind::IntvCartridge(top_content::intv::ContentError::Map(
                top_content::intv::MapError::BadJlpFlash,
            )),
            ProblemKind::PsxNoDisc,
            ProblemKind::DcFirmware(top_runtime::launch::dc::FirmwareError::Missing),
            ProblemKind::DcNoDisc,
            ProblemKind::VbCartridge(1025),
            ProblemKind::Family(FamilyProblem {
                family: Family::Odyssey2,
                error: StartError::Content(Box::new(
                    top_runtime::family::odyssey2::SpeechSizeError(1),
                )),
            }),
            ProblemKind::AttachedUnreadable(&slots(Some(Family::Gamecom))[0]),
            gamecom(StartError::NoSlot {
                role: "cartridge.2".into(),
            }),
            ProblemKind::ChannelfCartridge(top_content::channelf::ImageError::Empty),
            ProblemKind::ChannelfCartridge(top_content::channelf::ImageError::TooLong),
            ProblemKind::ChannelfCartridge(top_content::channelf::ImageError::Truncated),
            ProblemKind::ChannelfCartridge(top_content::channelf::ImageError::Unsupported),
            ProblemKind::N64Boot(crate::launch::n64::BootProblem::UnknownBootCode),
            ProblemKind::N64Boot(crate::launch::n64::BootProblem::CartridgeSize(16)),
            ProblemKind::MissingFile,
            ProblemKind::PermissionDenied,
            ProblemKind::Folder,
            ProblemKind::Unreadable,
            ProblemKind::NotInLibrary,
            ProblemKind::QueueFailed,
            ProblemKind::WorkerStopped,
            ProblemKind::SettingsChanged,
            ProblemKind::DataFoldersChanged,
            ProblemKind::CouldNotStart,
            ProblemKind::EmptyFile,
            ProblemKind::NotCartridge,
            ProblemKind::FirmwareFile,
            ProblemKind::MegaCdDisc,
            ProblemKind::Needs32x,
            ProblemKind::NotJaguar,
            ProblemKind::Unidentified,
            ProblemKind::LaunchSetup(SetupStep::MegaCdSystem),
            ProblemKind::LaunchSetup(SetupStep::AttachDisc(PathBuf::from("game.cue"))),
        ]
        .into_iter()
        .chain(pippin_diagnostics().map(|row| ProblemKind::FirmwareCatalogue(Box::new(row))))
        {
            let text = kind.format(&source).unwrap_or_default();
            assert!(
                !text.is_empty() && !text.starts_with("error-") && !text.starts_with("a8-"),
                "{kind:?}: {text}"
            );
        }
    }
}
