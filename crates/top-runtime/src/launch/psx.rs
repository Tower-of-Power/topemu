// SPDX-License-Identifier: MPL-2.0
//! `PlayStation` start for a desktop or headless host (ADR-0053): the region of
//! the console, its firmware, the memory cards and the discs.
//!
//! # Rules
//!
//! 1. The drive of a console plays the discs of its own region only. So the
//!    region follows the first disc unless the player chose one, and a disc
//!    that names no region gets a North American console (`choice`).
//! 2. The firmware is a file of the player's, known by its digest. The console
//!    is the first model that shipped with the image.
//! 3. The first slot always holds the default card. The second one holds its
//!    default card if that file is there.
//! 4. The cards are read here and not written back: the writer of ADR-0070 step
//!    4 does that.

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::firmware::{Folder, Slot, psx};
pub use top_core::psx::{CARD_LEN, ConsoleProfile, ConsoleRegion};
use top_core::{CdToc, psx::DiscSet};
use top_host_api::DevicePath;
use top_session::PsxSession;

use crate::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    family::{PSX_CARD, PSX_SAVES},
    save_names::{Holder, default_unit, save_files},
};

/// The settings key of the console region.
pub const REGION_KEY: &str = "psx.region";
/// The values of [`REGION_KEY`] and their names. The first follows the disc.
pub const REGIONS: [(&str, &str); 4] = [
    ("auto", "Automatic"),
    ("japan", "Japan"),
    ("usa", "North America"),
    ("europe", "Europe"),
];

/// The region the player chose. `None` follows the disc.
#[must_use]
pub fn chosen_region(value: Option<&str>) -> Option<ConsoleRegion> {
    match value? {
        "japan" => Some(ConsoleRegion::Japan),
        "usa" => Some(ConsoleRegion::NorthAmerica),
        "europe" => Some(ConsoleRegion::Europe),
        _ => None,
    }
}

/// The region that a disc was sold in, from the characters of its lead-in.
#[must_use]
pub fn disc_region(disc: &CdToc) -> Option<ConsoleRegion> {
    match &disc.lead_in().wobble? {
        b"SCEI" => Some(ConsoleRegion::Japan),
        b"SCEA" => Some(ConsoleRegion::NorthAmerica),
        b"SCEE" => Some(ConsoleRegion::Europe),
        _ => None,
    }
}

/// Name of a region in the board status.
#[must_use]
pub const fn region_label(region: ConsoleRegion) -> &'static str {
    match region {
        ConsoleRegion::Japan => "Japan",
        ConsoleRegion::NorthAmerica => "North America",
        ConsoleRegion::Europe => "Europe",
        ConsoleRegion::Asia => "Asia",
    }
}

/// Why there is no firmware. The text names images by length and digest and
/// never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// No image of this region was found.
    Missing(Slot),
    /// The file chosen for the region is no image of it, or cannot be read.
    Unusable { slot: Slot, detail: String },
}

impl FirmwareError {
    #[must_use]
    pub const fn slot(&self) -> Slot {
        match self {
            Self::Missing(slot) | Self::Unusable { slot, .. } => *slot,
        }
    }
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let slot = self.slot();
        match self {
            Self::Missing(_) => f.write_str("Missing PlayStation firmware")?,
            Self::Unusable { detail, .. } => {
                write!(f, "Unusable PlayStation firmware: {detail}")?;
            }
        }
        let digests = psx::digests(slot).join(", ");
        write!(
            f,
            " {} ({} bytes, SHA-1 one of {digests})",
            slot.key(),
            slot.size()
        )
    }
}

impl std::error::Error for FirmwareError {}

/// A firmware image and the console that runs it.
#[derive(Clone)]
pub struct ConsoleFirmware {
    pub bytes: Arc<[u8]>,
    pub profile: ConsoleProfile,
    /// "Version 3.0".
    pub version: &'static str,
    pub path: PathBuf,
}

/// Read the firmware of a region: the file chosen for it, or else the BIOS
/// folder's.
///
/// # Errors
/// Names the image that is missing, or says why the chosen file is refused.
pub fn resolve_firmware(
    region: ConsoleRegion,
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<ConsoleFirmware, FirmwareError> {
    let slot = psx::slot(region);
    let path = explicit
        .map(Path::to_owned)
        .or_else(|| {
            let folder = Folder::scan(bios_dir).ok()?;
            folder.detected(slot).map(|dump| dump.path.clone())
        })
        .ok_or(FirmwareError::Missing(slot))?;
    let unusable = |detail: String| FirmwareError::Unusable { slot, detail };
    let (bytes, dump) = slot
        .read_identified(&path)
        .map_err(|error| unusable(error.to_string()))?;
    let (profile, version) = psx::profile(&dump.sha1)
        .zip(dump.revision())
        .ok_or_else(|| unusable("Not a known image.".into()))?;
    Ok(ConsoleFirmware {
        bytes: bytes.into(),
        profile,
        version,
        path,
    })
}

/// The connectors of the two card slots (ADR-0065 §1).
const CARD_PORTS: [u32; 2] = [2, 3];

/// The file of the default card in slot 0 or 1.
#[must_use]
pub fn card_name(slot: usize) -> Option<String> {
    let at = DevicePath::port(*CARD_PORTS.get(slot)?);
    let id = default_unit("psx", PSX_SAVES[PSX_CARD].key, at);
    save_files("psx", PSX_SAVES, PSX_CARD, Holder::Unit(id))
        .ok()?
        .memory
}

type Card = Box<[u8; CARD_LEN]>;

/// Read the cards that the console starts with (rule 3).
///
/// # Errors
/// Reports a file that cannot be read or is no image of a card.
pub fn read_cards(saves: &Path) -> io::Result<[Option<Card>; 2]> {
    let read = |slot: usize| -> io::Result<Option<Card>> {
        let Some(name) = card_name(slot) else {
            return Ok(None);
        };
        let bytes = match std::fs::read(saves.join(&name)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if slot != 0 {
                    return Ok(None);
                }
                vec![0; CARD_LEN]
            }
            Err(error) => return Err(error),
        };
        let found = bytes.len();
        bytes.into_boxed_slice().try_into().map(Some).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("The memory card {name} has {found} bytes instead of {CARD_LEN}."),
            )
        })
    };
    Ok([read(0)?, read(1)?])
}

/// Everything a console starts with. It can start any number of times.
#[derive(Clone)]
pub struct PsxStart {
    pub firmware: ConsoleFirmware,
    /// The discs of the game, with their lead-in.
    pub discs: Vec<CdToc>,
    /// The disc in the drive when the power comes on.
    pub initial: usize,
    pub cards: [Option<Card>; 2],
}

impl PsxStart {
    /// Switch the console on.
    ///
    /// # Errors
    /// Refuses too many discs or a firmware image of another size.
    pub fn open(&self) -> io::Result<PsxSession> {
        let discs = if self.discs.is_empty() {
            DiscSet::default()
        } else {
            DiscSet::new(self.discs.clone().into())
                .ok_or_else(|| io::Error::other("A game has at most 255 discs."))?
        };
        let mut session = PsxSession::boot(
            self.firmware.profile,
            self.firmware.bytes.to_vec().into(),
            discs,
            self.cards.each_ref().map(Option::as_deref),
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(format!("PlayStation: {error:?}")))?;
        if self.initial > 0 {
            use top_host_api::MediaControl as _;
            // Before the first instruction, so the program sees the lid move
            // once and finds this disc.
            u32::try_from(self.initial)
                .map_err(|_| top_host_api::ControlError::Invalid)
                .and_then(|disc| {
                    session.set_ejected(true)?;
                    session.set_image_index(disc)?;
                    session.set_ejected(false)
                })
                .map_err(|error| io::Error::other(format!("PlayStation lid: {error:?}")))?;
        }
        Ok(session)
    }

    /// # Errors
    /// Returns the errors of [`Self::open`] and of the runtime.
    pub fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.open())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use top_core::psx::MainBoard;

    use super::*;

    /// A console whose program stays in one place, with nothing but the first
    /// card.
    pub(crate) fn start() -> PsxStart {
        let mut bytes = vec![0; 0x8_0000];
        // BEQ R0, R0, -1.
        bytes[..4].copy_from_slice(&0x1000_ffff_u32.to_le_bytes());
        PsxStart {
            firmware: ConsoleFirmware {
                bytes: bytes.into(),
                profile: ConsoleProfile::new(MainBoard::Pu18, ConsoleRegion::NorthAmerica),
                version: "test",
                path: PathBuf::new(),
            },
            discs: Vec::new(),
            initial: 0,
            cards: [vec![0; CARD_LEN].into_boxed_slice().try_into().ok(), None],
        }
    }

    pub(crate) fn session() -> PsxSession {
        start().open().unwrap()
    }

    #[test]
    fn a_refusal_names_the_region_the_length_and_the_digests() {
        let dir = tempfile::tempdir().unwrap();
        for (region, slot) in [
            (ConsoleRegion::Japan, Slot::PsxJapan),
            (ConsoleRegion::NorthAmerica, Slot::PsxAmerica),
            (ConsoleRegion::Asia, Slot::PsxAmerica),
            (ConsoleRegion::Europe, Slot::PsxEurope),
        ] {
            let error = resolve_firmware(region, None, dir.path()).err().unwrap();
            assert_eq!(error, FirmwareError::Missing(slot));
            let text = error.to_string();
            assert!(
                text.contains(slot.key()) && text.contains("524288"),
                "{text}"
            );
            for sha1 in psx::digests(slot) {
                assert!(text.contains(sha1), "{text}");
            }
        }
        // The right size with the wrong contents is no image, found or chosen.
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; 0x8_0000]).unwrap();
        let region = ConsoleRegion::Europe;
        let found = resolve_firmware(region, None, dir.path()).err().unwrap();
        assert_eq!(found, FirmwareError::Missing(Slot::PsxEurope));
        let chosen = resolve_firmware(region, Some(&path), dir.path());
        let chosen = chosen.err().unwrap();
        assert!(matches!(chosen, FirmwareError::Unusable { .. }));
        assert!(!chosen.to_string().contains("private-name"), "{chosen}");
    }

    /// The names are on players' disks. The digits are from a separate program
    /// (ADR-0070 U6).
    #[test]
    fn the_default_cards_have_their_files() {
        assert_eq!(
            [0, 1].map(|slot| card_name(slot).unwrap()),
            [
                "psx-card-af07e62f6a66f5ef5e2e190d7e012c8d.mcr",
                "psx-card-66c9a620967f832e95c89194bbb2f9f8.mcr",
            ]
        );
        assert_eq!(card_name(2), None);
    }

    #[test]
    fn the_first_slot_always_has_a_card_and_a_file_of_another_size_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let [first, second] = read_cards(dir.path()).unwrap();
        assert!(first.unwrap().iter().all(|&byte| byte == 0));
        assert!(second.is_none());
        for (slot, fill) in [(0, 0x11), (1, 0x22)] {
            let path = dir.path().join(card_name(slot).unwrap());
            std::fs::write(path, vec![fill; CARD_LEN]).unwrap();
        }
        let cards = read_cards(dir.path()).unwrap();
        assert_eq!(
            cards.each_ref().map(|card| card.as_ref().unwrap()[5]),
            [0x11, 0x22]
        );
        let session = PsxStart { cards, ..start() }.open().unwrap();
        assert_eq!(
            [0, 1].map(|slot| session.card(slot).unwrap()[5]),
            [0x11, 0x22]
        );
        std::fs::write(dir.path().join(card_name(1).unwrap()), [0; 3]).unwrap();
        let error = read_cards(dir.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_chosen_region_wins_and_the_rest_follows_the_disc() {
        assert_eq!(chosen_region(None), None);
        let chosen = REGIONS.map(|(key, _)| chosen_region(Some(key)));
        assert_eq!(
            chosen,
            [
                None,
                Some(ConsoleRegion::Japan),
                Some(ConsoleRegion::NorthAmerica),
                Some(ConsoleRegion::Europe),
            ]
        );
        let disc = |wobble| {
            let mut lead_in = CdToc::default().lead_in();
            lead_in.wobble = wobble;
            CdToc::default().with_lead_in(lead_in)
        };
        for (wobble, region) in [
            (Some(*b"SCEI"), Some(ConsoleRegion::Japan)),
            (Some(*b"SCEA"), Some(ConsoleRegion::NorthAmerica)),
            (Some(*b"SCEE"), Some(ConsoleRegion::Europe)),
            (Some(*b"SCEW"), None),
            (None, None),
        ] {
            assert_eq!(disc_region(&disc(wobble)), region);
        }
    }
}
