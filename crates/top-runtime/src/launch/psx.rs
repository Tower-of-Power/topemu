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
//! 3. Each slot starts with the card that the player chose for the game, or its
//!    default card ([`chosen_cards`]). The player can take it out and put another
//!    in while the game runs ([`card`]).
//! 4. The start locks the files of its cards. The driver writes to them what the
//!    game changes (ADR-0070). A new card has no file until then.
//! 5. [Importing a card](import_card) creates a unit with a file of its own.
//!    No path to the supplied image goes into the start (ADR-0070 §2.6).

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::firmware::{Slot, psx};
pub use top_core::psx::{CARD_LEN, ConsoleProfile, ConsoleRegion};
use top_core::{CdToc, psx::DiscSet};
use top_session::{
    PsxSession,
    psx::{MEMORY_CARD, card_id},
    save_set::SaveKey,
};

use crate::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    family::{PSX_CARD, PSX_SAVES, PSX_SLOTS},
    save_media::{Attached, SaveStore},
    save_names::default_unit,
    save_units::{Choice, Unit, choice_key},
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
    Catalogue {
        slot: Slot,
        error: crate::start::FirmwareError,
    },
    /// The file chosen for the region is no image of it, or cannot be read.
    Unusable { slot: Slot, detail: String },
}

impl FirmwareError {
    #[must_use]
    pub const fn slot(&self) -> Slot {
        match self {
            Self::Catalogue { slot, .. } | Self::Unusable { slot, .. } => *slot,
        }
    }
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let slot = self.slot();
        match self {
            Self::Catalogue { error, .. } => error.fmt(f)?,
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
    use super::catalogue::{Error, load};
    let slot = psx::slot(region);
    let unusable = |detail: String| FirmwareError::Unusable { slot, detail };
    let mut files = load(
        top_content::Family::Psx,
        &psx::sets(region),
        &[slot],
        bios_dir,
        |_| explicit.map(Path::to_owned),
    )
    .map_err(|error| match error {
        Error::Catalogue(error) => FirmwareError::Catalogue { slot, error },
        Error::Read(_, detail) => unusable(detail),
    })?;
    let file = files.pop().ok_or_else(|| unusable("Missing BIOS".into()))?;
    let digest = top_content::neogeo::qualify::hex_lower(&file.sha1);
    let profile = psx::profile(&digest).ok_or_else(|| unusable("Unknown console".into()))?;
    Ok(ConsoleFirmware {
        bytes: file.bytes.into(),
        profile,
        version: file.revision,
        path: file.path,
    })
}

type Card = Box<[u8; CARD_LEN]>;

/// The card with this id, for slot 0 or 1. It goes in with
/// [`Command::InsertUnit`](crate::Command::InsertUnit).
///
/// # Errors
/// Never for the card of this family.
pub fn card(slot: usize, id: [u8; 16]) -> io::Result<Unit> {
    Unit::new("psx", PSX_SAVES, card_id(slot), MEMORY_CARD, id, false)
        .map_err(|error| io::Error::other(format!("Memory card names: {error:?}")))
}

fn default_card(slot: usize) -> io::Result<Unit> {
    let key = PSX_SAVES[PSX_CARD].key;
    card(slot, default_unit("psx", key, card_id(slot).at))
}

/// The file of the default card in slot 0 or 1.
#[must_use]
pub fn card_name(slot: usize) -> Option<String> {
    default_card(slot).ok()?.files.memory
}

/// The settings of a game that say which card is in each slot.
///
/// # Errors
/// Refuses a value that names no card.
pub fn chosen_cards<'a>(option: impl Fn(&str) -> Option<&'a str>) -> io::Result<[Choice; 2]> {
    let mut cards = [Choice::Default; 2];
    for (card, slot) in cards.iter_mut().zip(PSX_SLOTS) {
        *card = Choice::parse(option(&choice_key(PSX_SAVES, slot)))?;
    }
    Ok(cards)
}

/// The cards themselves. One card cannot be in both slots.
fn units(cards: &[Choice; 2]) -> io::Result<[Option<Unit>; 2]> {
    let ids = [0, 1].map(|slot| cards[slot].id("psx", PSX_SAVES, &PSX_SLOTS[slot]));
    if ids[0].is_some() && ids[0] == ids[1] {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The same memory card is in both slots.",
        ));
    }
    let [first, second] = ids;
    Ok([
        first.map(|id| card(0, id)).transpose()?,
        second.map(|id| card(1, id)).transpose()?,
    ])
}

/// Look at the cards of a start without taking them, so that a file that does
/// not fit is refused while another game still runs.
///
/// # Errors
/// Reports a file that cannot be read or is no image of a card, and one card in
/// both slots.
pub fn check_cards(saves: &Path, cards: &[Choice; 2]) -> io::Result<()> {
    let units = units(cards)?;
    for name in units
        .into_iter()
        .flatten()
        .filter_map(|unit| unit.files.memory)
    {
        match std::fs::metadata(saves.join(&name)) {
            Ok(file) if file.len() == CARD_LEN as u64 => {}
            Ok(file) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "The memory card {name} has {} bytes instead of {CARD_LEN}.",
                        file.len()
                    ),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// A console and the files of its cards, until the driver takes them.
pub struct Console {
    pub session: PsxSession,
    pub(crate) files: Option<SaveStore>,
}

/// Everything a console starts with. It can start any number of times.
#[derive(Clone)]
pub struct PsxStart {
    pub firmware: ConsoleFirmware,
    /// The discs of the game, with their lead-in.
    pub discs: Vec<CdToc>,
    /// The disc in the drive when the power comes on.
    pub initial: usize,
    /// The folder of the memory cards. Without one, each slot has a new
    /// card that goes to no file.
    pub saves: Option<PathBuf>,
    /// What is in each slot when the power comes on.
    pub cards: [Choice; 2],
}

impl PsxStart {
    /// Switch the console on.
    ///
    /// # Errors
    /// Refuses too many discs, a firmware image of another size, or a memory
    /// card that cannot be read.
    pub fn open(&self) -> io::Result<Console> {
        let discs = if self.discs.is_empty() {
            DiscSet::default()
        } else {
            DiscSet::new(self.discs.clone().into())
                .ok_or_else(|| io::Error::other("A game has at most 255 discs."))?
        };
        let mut files = self.saves.clone().map(SaveStore::open).transpose()?;
        let mut cards: [Option<(Unit, Card)>; 2] = [None, None];
        let mut detached = [None; 2];
        for (slot, unit) in units(&self.cards)?.into_iter().enumerate() {
            let Some(unit) = unit else { continue };
            let found = match &mut files {
                Some(store) => store.attach(SaveKey::Unit(unit.tag), &unit.files, unit.size)?,
                None => Attached::default(),
            };
            detached[slot] = found.detached;
            let image = found.memory.unwrap_or_else(|| unit.first.clone());
            let image = image.into_boxed_slice().try_into().ok();
            cards[slot] = image.map(|image| (unit, image));
        }
        let mut session = PsxSession::boot(
            self.firmware.profile,
            self.firmware.bytes.to_vec().into(),
            discs,
            cards.each_ref().map(|card| {
                let (unit, image) = card.as_ref()?;
                Some((unit.tag, &**image))
            }),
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
        for (slot, why) in detached.into_iter().enumerate() {
            if let Some(why) = why {
                session.saves().detach(card_id(slot), why);
            }
        }
        Ok(Console { session, files })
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

/// Import one complete card while offline. The returned id selects the new
/// unit in either slot with [`Choice::Unit`]. The source is only read here.
///
/// # Errors
/// Refuses unknown or incomplete images before creating a unit. Reports
/// read errors and failures to store the new card.
pub fn import_card(
    saves: &Path,
    source: &Path,
) -> Result<[u8; 16], crate::save_units::ImportError> {
    use std::io::Read as _;
    use top_core::psx::card_files::{MAX_IMAGE_LEN, import_image};

    // Read one byte past the largest wrapper to detect a trailing byte
    // without loading an arbitrarily large file.
    let mut file = Vec::new();
    std::fs::File::open(source)?
        .take(MAX_IMAGE_LEN as u64 + 1)
        .read_to_end(&mut file)?;
    let image = import_image(&file).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Expected a complete PlayStation memory card (raw, MEM, PSX or GME).",
        )
    })?;
    crate::save_units::import(saves, "psx", &PSX_SAVES[PSX_CARD], image)
}

#[cfg(test)]
pub(crate) mod tests {
    use top_core::psx::MainBoard;

    use super::*;

    /// A console whose program stays in one place, with two new cards.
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
            saves: None,
            cards: [Choice::Default; 2],
        }
    }

    pub(crate) fn session() -> Console {
        start().open().unwrap()
    }

    #[test]
    fn two_imports_of_one_card_keep_separate_saves_across_restarts() {
        use crate::save_media::SaveMedia;

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("external.bin");
        let mut file = vec![0x77; 0xf40 + CARD_LEN];
        file[..12].copy_from_slice(b"123-456-STD\0");
        file[0xf40..0xf42].copy_from_slice(b"MC");
        std::fs::write(&source, &file).unwrap();
        let ids = [(); 2].map(|()| import_card(dir.path(), &source).unwrap());
        assert_ne!(ids[0], ids[1]);
        let start = PsxStart {
            saves: Some(dir.path().to_owned()),
            cards: ids.map(Choice::Unit),
            ..start()
        };
        let original = &file[0xf40..];
        let mut console = start.open().unwrap();
        assert_eq!(console.session.card(0), Some(original));
        assert_eq!(console.session.card(1), Some(original));
        let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
        let mut changed = original.to_vec();
        changed[CARD_LEN - 1] ^= 1;
        console.session.saves().confirm(card_id(0), &changed);
        media
            .commit(std::time::Duration::ZERO, &mut console)
            .unwrap();
        media.close(&mut console).unwrap();
        drop(console);
        assert_eq!(std::fs::read(&source).unwrap(), file);
        std::fs::rename(&source, dir.path().join("moved")).unwrap();
        let next = start.open().unwrap();
        assert_eq!(next.session.card(0), Some(changed.as_slice()));
        assert_eq!(next.session.card(1), Some(original));
    }

    #[test]
    fn refused_card_imports_leave_the_save_folder_absent() {
        let dir = tempfile::tempdir().unwrap();
        let saves = dir.path().join("saves");
        let source = dir.path().join("card.mcr");
        assert!(import_card(&saves, &source).is_err());
        let mut file = vec![0; 0xf40 + CARD_LEN + 1];
        file[..12].copy_from_slice(b"123-456-STD\0");
        file[0xf40..0xf42].copy_from_slice(b"MC");
        for bytes in [&file[..], &file[..file.len() - 2], &file[..CARD_LEN]] {
            std::fs::write(&source, bytes).unwrap();
            assert!(import_card(&saves, &source).is_err());
            assert_eq!(std::fs::read(&source).unwrap(), bytes);
        }
        assert!(!saves.exists());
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
            assert_eq!(error.slot(), slot);
            assert!(matches!(error, FirmwareError::Catalogue { .. }));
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
        assert_eq!(found.slot(), Slot::PsxEurope);
        assert!(matches!(found, FirmwareError::Catalogue { .. }));
        let chosen = resolve_firmware(region, Some(&path), dir.path());
        let chosen = chosen.err().unwrap();
        assert!(
            matches!(&chosen, FirmwareError::Catalogue { error: crate::start::FirmwareError { fault: crate::start::FirmwareFault::Catalogue(diagnostic), .. }, .. } if matches!(diagnostic.cause, top_content::firmware::catalogue::Cause::Mismatch { .. }))
        );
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
    }

    #[test]
    fn each_slot_has_a_card_and_a_file_of_another_size_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let start = PsxStart {
            saves: Some(dir.path().to_owned()),
            ..start()
        };
        let console = start.open().unwrap();
        for slot in 0..2 {
            let blank = console.session.card(slot).unwrap();
            assert!(blank.iter().all(|&byte| byte == 0));
        }
        drop(console);
        let paths = [0, 1].map(|slot| dir.path().join(card_name(slot).unwrap()));
        assert!(!paths[0].exists() && !paths[1].exists());
        for (path, fill) in paths.iter().zip([0x11, 0x22]) {
            std::fs::write(path, vec![fill; CARD_LEN]).unwrap();
        }
        check_cards(dir.path(), &start.cards).unwrap();
        let console = start.open().unwrap();
        assert_eq!(
            [0, 1].map(|slot| console.session.card(slot).unwrap()[5]),
            [0x11, 0x22]
        );
        drop(console);
        std::fs::write(&paths[1], [0; 3]).unwrap();
        for error in [
            check_cards(dir.path(), &start.cards).unwrap_err(),
            start.open().err().unwrap(),
        ] {
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn the_player_chooses_the_card_of_each_slot() {
        let dir = tempfile::tempdir().unwrap();
        let id = [0x5a; 16];
        let name = card(0, id).unwrap().files.memory.unwrap();
        std::fs::write(dir.path().join(name), vec![0x33; CARD_LEN]).unwrap();
        let text = Choice::Unit(id).text();
        let cards = chosen_cards(|key| match key {
            "unit.card@2" => Some("none"),
            "unit.card@3" => text.as_deref(),
            _ => None,
        });
        let start = PsxStart {
            saves: Some(dir.path().to_owned()),
            cards: cards.unwrap(),
            ..start()
        };
        assert_eq!(start.cards, [Choice::Empty, Choice::Unit(id)]);
        let console = start.open().unwrap();
        assert!(console.session.card(0).is_none());
        assert_eq!(console.session.card(1).unwrap()[5], 0x33);
        drop(console);

        assert!(chosen_cards(|_| Some("other")).is_err());
        let cards = [Choice::Unit(id); 2];
        for error in [
            check_cards(dir.path(), &cards).unwrap_err(),
            PsxStart { cards, ..start }.open().err().unwrap(),
        ] {
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }

    /// A second console with the same card plays on without its file.
    #[test]
    fn the_card_belongs_to_one_console_at_a_time() {
        use top_session::save_set::DetachReason;

        let dir = tempfile::tempdir().unwrap();
        let start = PsxStart {
            saves: Some(dir.path().to_owned()),
            ..start()
        };
        let mut first = start.open().unwrap();
        let mut second = start.open().unwrap();
        assert_eq!(first.session.saves().detached(card_id(0)), None);
        let why = second.session.saves().detached(card_id(0));
        assert_eq!(why, Some(DetachReason::Locked));
        drop((first, second));
        let mut third = start.open().unwrap();
        assert_eq!(third.session.saves().detached(card_id(0)), None);
    }

    #[test]
    fn what_a_game_saves_is_on_the_card_of_the_next_start() {
        use crate::save_media::SaveMedia;

        let dir = tempfile::tempdir().unwrap();
        let start = PsxStart {
            saves: Some(dir.path().to_owned()),
            ..start()
        };
        let mut console = start.open().unwrap();
        let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
        let written = console.session.saves();
        written.confirm(card_id(1), &vec![0x33; CARD_LEN]);
        media
            .commit(std::time::Duration::ZERO, &mut console)
            .unwrap();
        media.close(&mut console).unwrap();
        drop(console);
        assert!(!dir.path().join(card_name(0).unwrap()).exists());
        let next = start.open().unwrap();
        assert_eq!(
            [0, 1].map(|slot| next.session.card(slot).unwrap()[5]),
            [0, 0x33]
        );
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
