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
use top_content::{FamilyError, Foreign};
use top_runtime::content::family_label;
use top_session::{CartError, ImageError, MdLoadError, ProfileReason};

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ProblemKind {
    General,
    /// The file is not where the library or the request says (UX-A5): the
    /// dialog offers to locate it or to remove its entry. Recognised by
    /// `io::ErrorKind::NotFound`, never by the message's words.
    MissingFile,
    UnsupportedFamily,
    X32CdBoot,
    X32CdFirmware(X32CdFirmwareProblem),
    X32CdPairing(PairingProblem),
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
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Problem {
    pub kind: ProblemKind,
    /// What happened and what to do next, for a player.
    pub summary: String,
    /// The error as the program names it, for a bug report.
    pub detail: String,
    /// Choosing a cartridge board in the game's settings can resolve it:
    /// the dialog offers a button that opens that page.
    pub choose_board: bool,
    pub(crate) firmware: bool,
    pub(crate) firmware_system: Option<top_ui::game_list::System>,
    pub mega_cd_retry: bool,
}

impl Problem {
    pub(crate) fn new(summary: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            kind: ProblemKind::General,
            summary: summary.into(),
            detail: detail.into(),
            choose_board: false,
            firmware: false,
            firmware_system: None,
            mega_cd_retry: false,
        }
    }

    pub(crate) fn x32cd_firmware(error: top_runtime::firmware::S32xCdFirmwareError) -> Self {
        use top_runtime::firmware::S32xCdFirmwareError as Error;
        use top_runtime::mdcd::cd_region_label;

        let label = |slot| crate::bios::slot_label(slot).0;
        let (kind, summary, detail, firmware) = match error {
            Error::Missing(slot) => (
                X32CdFirmwareProblem::Missing(slot),
                format!("Choose {} in Settings → BIOS.", label(slot)),
                format!("Missing firmware slot {}", slot.key()),
                true,
            ),
            Error::InvalidDump { slot, source } => (
                X32CdFirmwareProblem::InvalidDump(slot),
                format!(
                    "32X CD could not use the selected {}. Check the file in Settings → BIOS.",
                    label(slot)
                ),
                source.to_string(),
                true,
            ),
            Error::UnsupportedBoard => (
                X32CdFirmwareProblem::UnsupportedBoard,
                "The Japanese board requires NTSC for 32X CD. In Settings → Machine, choose NTSC or select the export board to keep PAL.".into(),
                "The Japanese board with PAL has no Mega CD BIOS slot.".into(),
                false,
            ),
            Error::RegionMismatch { expected, actual } => (
                X32CdFirmwareProblem::RegionMismatch { expected, actual },
                format!(
                    "The Mega CD BIOS is for {}. Choose a BIOS for {} in Settings → BIOS.",
                    cd_region_label(actual),
                    cd_region_label(expected),
                ),
                format!("32X CD machine region {}, BIOS region {}", cd_region_label(expected), cd_region_label(actual)),
                true,
            ),
        };
        Self {
            kind: ProblemKind::X32CdFirmware(kind),
            firmware,
            firmware_system: firmware.then_some(top_ui::game_list::System::X32Cd),
            ..Self::new(summary, detail)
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
        Self::new(
            "This game is no longer in the library. Choose Refresh library, then open it again.",
            "The library entry has no file after a rescan.",
        )
    }

    /// The preparation thread could not be started.
    pub(crate) fn queue_failed(error: &io::Error) -> Self {
        Self::new(
            "TopEmu could not start loading this game. Open it again; if this keeps \
             happening, restart TopEmu.",
            format!("cartridge load thread: {error}"),
        )
    }

    /// The preparation thread ended without an answer: it panicked.
    pub(crate) fn worker_stopped(panic: Option<&str>) -> Self {
        Self::new(
            "This file could not be loaded: TopEmu hit an internal error while reading \
             it. Please report it with the diagnostic log.",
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
    /// choice it depends on, or reading a setting. `step` completes
    /// "`TopEmu could not …`".
    pub(crate) fn launch_setup(step: &str, error: &io::Error) -> Self {
        Self::new(
            format!(
                "TopEmu could not {step}, so the game was not started. Check that the game's \
                 files can be read and that TopEmu's settings folder can be written to, then \
                 try again."
            ),
            error.to_string(),
        )
    }

    /// Settings that preparation reads changed before the game could start,
    /// and the request cannot be repeated on its own.
    pub(crate) fn settings_changed() -> Self {
        Self::new(
            "Settings changed while this game was loading, so it was not started. \
             Open it again to start it with the new settings.",
            "Preparation settings changed before installation.",
        )
    }

    /// A data folder moved while the game was loading.
    pub(crate) fn data_folders_changed() -> Self {
        Self::new(
            "A data folder changed while this game was loading, so it was not started. \
             Open it again.",
            "Data folders changed before installation.",
        )
    }

    /// The failure kind for the shared log: the problem's kind and the
    /// error as the program names it.
    pub(crate) fn log_kind(&self) -> String {
        match &self.kind {
            ProblemKind::UnsupportedFamily => "unsupported_family".into(),
            ProblemKind::General => "general".into(),
            ProblemKind::MissingFile => "missing_file".into(),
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
pub(crate) struct SvpIromFile(pub PathBuf);

impl fmt::Display for SvpIromFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The 2,048-byte SVP internal ROM at {} could not be used. Choose its file in Settings → BIOS.",
            self.0.display()
        )
    }
}

impl std::error::Error for SvpIromFile {}

pub(crate) fn foreign_problem(foreign: Foreign) -> Problem {
    match foreign {
        Foreign::Empty => Problem::new(
            "The file is empty. It may not have finished copying: copy it again.",
            "file is 0 bytes",
        ),
        Foreign::NotCartridge => Problem::new(
            "This file is not a Mega Drive cartridge.",
            "Unrecognized cartridge content",
        ),
        Foreign::Firmware => Problem::new("This file is console firmware.", "Firmware image"),
        Foreign::InvalidImage(error) => refused(MdLoadError::Image(error), Path::new("")),
        Foreign::Archive(kind) => Problem::new(
            format!(
                "This is a {kind} archive. TopEmu cannot open this format: \
                     extract the cartridge from it, then open that file."
            ),
            format!("{kind} archive signature"),
        ),
        Foreign::MegaCdDisc => Problem::new(
            "This is a Mega CD disc. Standalone Mega CD boot is unsupported. Open the companion cartridge to use a soundtrack.",
            "SEGADISCSYSTEM at sector 0",
        ),
        Foreign::DiscFile(kind) => Problem::new(
            format!(
                "This is a disc file ({kind}). Standalone Mega CD boot is unsupported. Open the companion cartridge to use a soundtrack."
            ),
            format!("{kind} file"),
        ),
        Foreign::S32x => Problem::new(
            "This cartridge requires the 32X adapter. Select automatic cartridge system detection.",
            "system name \"SEGA 32X\" at $100",
        ),
        Foreign::OtherSystem(system) => Problem::new(
            format!(
                "This is a {system} image. This build runs Mega Drive, 32X, Master System, Game Gear, SG-1000 and SC-3000 cartridges."
            ),
            format!("{system} header"),
        ),
    }
}

pub(crate) fn battery_size(path: &Path, actual: usize, expected: usize) -> Problem {
    Problem::new(
        format!(
            "The battery save does not fit this cartridge. Move {} aside to start without it.",
            path.display()
        ),
        format!("Expected {expected} bytes of battery SRAM, found {actual}."),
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
        FamilyError::Ambiguous { first, second } => Problem::new(
            format!(
                "The cartridge could be for {} or {}. Choose its cartridge system, then open it again.",
                family_label(first),
                family_label(second),
            ),
            error.to_string(),
        ),
        FamilyError::AmbiguousAtari => Problem::new(error.to_string(), format!("{error:?}")),
        FamilyError::Foreign(Foreign::NotCartridge) => Problem::new(
            "TopEmu could not identify this cartridge. If you know which system it is for, choose its cartridge system and open it again.",
            error.to_string(),
        ),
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
    let summary = match error.kind() {
        io::ErrorKind::NotFound => {
            "The file is no longer there. It may have been moved or renamed."
        }
        io::ErrorKind::PermissionDenied => {
            "TopEmu is not allowed to read this file. Check its permissions."
        }
        io::ErrorKind::IsADirectory => {
            "This is a folder. Add it to the library in Settings → Game list."
        }
        _ => "The file could not be read.",
    };
    let kind = if error.kind() == io::ErrorKind::NotFound {
        ProblemKind::MissingFile
    } else {
        ProblemKind::General
    };
    Problem {
        kind,
        ..Problem::new(summary, error.to_string())
    }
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
                "Turn off Strict video before opening the cartridge."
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
    if let Some(file) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<SvpIromFile>())
    {
        return Problem::new(file.to_string(), "MdLoadError::SvpIromMissing");
    }
    match error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Refused>())
    {
        Some(Refused(refusal)) => refused(*refusal, save),
        None => Problem::new("TopEmu could not start this game.", error.to_string()),
    }
}

/// The running game's save could not be written as another file was
/// opened. That game stays, so its progress is not lost.
pub(crate) fn save_kept(error: &io::Error, save: &Path) -> Problem {
    let save = top_runtime::save_error_path(error).unwrap_or(save);
    let folder = save.parent().unwrap_or(save);
    Problem::new(
        format!(
            "The running game's progress could not be saved, so that game is still \
             running and this file was not opened. Check that this folder can be \
             written to, then open the file again: {}",
            folder.display()
        ),
        format!("{}: {error}", save.display()),
    )
}

pub(crate) fn refused(error: MdLoadError, save: &Path) -> Problem {
    let detail = format!("MdLoadError::{error:?}");
    let summary = match error {
        MdLoadError::NeedsBoardProfile(ProfileReason::WideSsfCapacityExceeded) => {
            WIDE_SSF_CAPACITY.into()
        }
        MdLoadError::NeedsBoardProfile(reason) if !choosable(reason) => format!(
            "This cartridge uses {}. This build has no matching cartridge board, \
             so it cannot start this game.{}",
            board_feature(reason),
            if reason == ProfileReason::LargeImage {
                " Images this large are usually made for a flash cartridge's own \
                 mapper. Please report the file so that mapper can be added."
            } else {
                ""
            }
        ),
        MdLoadError::NeedsBoardProfile(reason) => format!(
            "This cartridge uses {}, which its header does not fully describe, and \
             the loader needs a board profile. Choose a cartridge board in this \
             game's settings.",
            board_feature(reason)
        ),
        MdLoadError::SvpIrom | MdLoadError::SvpIromMissing => {
            "This cartridge needs its 2,048-byte SVP internal ROM with the current settings. \
             Choose the file in Settings → BIOS."
                .into()
        }
        MdLoadError::Image(ImageError::Container) => {
            "The file looks like a copier image (SMD or MDX), but its contents are damaged. \
             Try another copy of the game."
                .into()
        }
        MdLoadError::Image(ImageError::PartChain) => {
            "This is one part of a split copier image. This build opens a game only \
             from a single file, so it cannot start split images: use a single-file \
             copy of the game."
                .into()
        }
        MdLoadError::Image(ImageError::Allocation) => {
            "There was not enough memory to load this file.".into()
        }
        MdLoadError::Cartridge(CartError::SaveLength) => format!(
            "The saved game for this cartridge does not fit its save memory, so the game \
             was not started. To start without it, move this file elsewhere: {}",
            save.display()
        ),
        MdLoadError::Cartridge(CartError::ImageTooLarge { bytes, capacity }) => format!(
            "This cartridge has {bytes} bytes, but the selected board can address only \
             {capacity} bytes. Choose a larger board in this game's settings."
        ),
        MdLoadError::Cartridge(CartError::Board) => {
            "The cartridge board does not fit this cartridge: \"SRAM at the header's \
             range\" needs a header that declares SRAM. Choose another board in this \
             game's settings."
                .into()
        }
        MdLoadError::Cartridge(CartError::NoNativeInterface) => {
            "This console profile has no native Mega Drive cartridge interface.".into()
        }
        MdLoadError::XbandModemImage => "The modem image must be XBAND (USA).".into(),
        MdLoadError::XbandGameBoard => {
            "The game fitted to XBAND must use a supported linear Mega Drive board.".into()
        }
        MdLoadError::MegaEverDrivePro(error) => error.to_string(),
        MdLoadError::State(_) | MdLoadError::NeedsProfile => {
            "The console could not be set up with the current settings. Check Settings → \
             Machine and Input, or return them to their defaults."
                .into()
        }
    };
    Problem {
        firmware: false,
        choose_board: match error {
            MdLoadError::NeedsBoardProfile(reason) => choosable(reason),
            MdLoadError::Cartridge(CartError::Board | CartError::ImageTooLarge { .. }) => true,
            _ => false,
        },
        ..Problem::new(summary, detail)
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
/// leaves open. The menu includes standard SSF for images whose header
/// declares a smaller extended mapper.
fn choosable(reason: ProfileReason) -> bool {
    reason == ProfileReason::ExtendedMapper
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
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;
    use top_session::StateError;

    #[test]
    fn m92_play_only_refusal_explains_strict_video() {
        let error = io::Error::other(top_session::ProLoadError::LiveM92PlayOnly);
        let problem = from_start(&error, Path::new(""));
        assert!(problem.summary.contains("Play profile"));
        assert!(problem.detail.contains("Strict video"));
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
            if reason != ProfileReason::ExtendedMapper {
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
        assert_eq!(problem.detail, "MdLoadError::SvpIromMissing");
        assert!(!problem.choose_board);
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
        assert_eq!(worded.kind, ProblemKind::General);
        assert!(worded.missing_file_actions().is_empty());
        let denied = unreadable(&io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(denied.kind, ProblemKind::General);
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
}
