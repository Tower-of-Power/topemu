// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 start for a desktop or headless launch (ADR-0059): the boot
//! ROM, what the cartridge says about its console, and the save files.
//!
//! # Rules
//!
//! 1. With the boot ROM of its standard the console starts from it. Without
//!    one it starts from the state that the ROM leaves, which one lockout chip
//!    does not allow (`top_core::n64::Refusal::NeedsBootRom`).
//! 2. A file chosen for the boot ROM that is not the image is an error. It is
//!    never passed over.
//! 3. The digest in the names of saves is that of the file as it is, in
//!    whatever byte order, like the key of the game.
//! 4. The files are those of ADR-0070. Each port has a default Controller Pak
//!    (U6), and all games share it.

use std::{
    fmt::{self, Write as _},
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha1::Sha1;
use sha2::{Digest as _, Sha256};
use top_content::{
    firmware::{
        Slot,
        n64::{BOOT_ROM_LEN, sha1, slot},
    },
    n64::{DeclaredSave, Television, declared_save, in_console_order, television},
};
pub use top_core::n64::{Boot, LaunchError, Refusal, Standard};
use top_core::n64::{
    CONTROLLER_PAK_BYTES, Cic, FlashModel, Launch, MAX_CONTROLLER_PAK_BYTES, SaveKind, save_table,
};
use top_host_api::{CoreSession, HostEvent, HostEventKind, SaveId, StateError, Time};
use top_session::{
    n64::{
        Fitting, N64_TRANSFER_PAK, N64Boot, N64Session, PORTS, SAVES, card_medium,
        cartridge_medium, transfer_first_image, transfer_medium,
    },
    save_set::SaveSet,
};

use crate::{
    save_media::{FileSize, SaveStore},
    save_names::{Holder, SaveFiles, default_unit, save_files, unit_tag},
    save_units::Unit,
    session::{RuntimeRewind, RuntimeSession, no_integrity_gate, runtime_rewind},
};

/// The beginning of the names of files, which is the family's key.
const SLUG: &str = "n64";

/// The file chosen for a boot ROM is not its image, or cannot be read. The
/// text names the image by its length and digest and never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirmwareError {
    pub slot: Slot,
    pub detail: String,
    pub catalogue: Option<crate::start::FirmwareError>,
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { slot, detail, .. } = self;
        let sha1 = sha1(*slot).unwrap_or_default();
        write!(
            f,
            "Unusable Nintendo 64 firmware: {} ({BOOT_ROM_LEN} bytes, SHA-1 {sha1}): {detail}",
            slot.key()
        )
    }
}

impl std::error::Error for FirmwareError {}

/// How the console starts, with the file of the boot ROM if there is one: the
/// file chosen for the slot, or else the BIOS folder's.
///
/// # Errors
/// Refuses a chosen file that is not the image.
pub fn resolve_boot<'a>(
    standard: Standard,
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    bios_dir: &Path,
) -> Result<(Boot, Option<PathBuf>), FirmwareError> {
    use super::catalogue::{Error, load};
    use top_content::firmware::{catalogue::Cause, n64};

    let slot = slot(standard);
    let chosen = explicit(slot);
    let unusable = |detail| FirmwareError {
        slot,
        detail,
        catalogue: None,
    };
    let mut files = match load(
        top_content::Family::N64,
        &[n64::set(standard)],
        &[slot],
        bios_dir,
        |_| chosen.map(Path::to_owned),
    ) {
        Ok(files) => files,
        // Direct start remains the cartridge's decision (ADR-0059). There
        // is no empty PIF set or firmware-free proof in the catalogue.
        Err(Error::Catalogue(error))
            if chosen.is_none()
                && matches!(&error.fault, crate::start::FirmwareFault::Catalogue(diagnostic) if matches!(diagnostic.cause, Cause::Missing { .. })) =>
        {
            return Ok((Boot::Direct, None));
        }
        Err(Error::Catalogue(error)) => {
            return Err(FirmwareError {
                slot,
                detail: error.to_string(),
                catalogue: Some(error),
            });
        }
        Err(Error::Read(_, detail)) => return Err(unusable(detail)),
    };
    let file = files
        .pop()
        .ok_or_else(|| unusable("Missing PIF ROM".into()))?;
    let image = Box::<[u8]>::from(file.bytes)
        .try_into()
        .map_err(|_| unusable("wrong size".into()))?;
    Ok((Boot::Rom(image), Some(file.path)))
}

/// Where a cartridge's [`SaveKind`] came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveProvenance {
    /// Chosen by the player through the `n64.save` option.
    Override,
    /// Declared in a homebrew cartridge header (`ED` marker).
    HomebrewHeader,
    /// Matched by SHA-1 in [`save_table`].
    Table,
    /// Neither declared nor present in [`save_table`]; defaults to
    /// [`SaveKind::None`].
    Unknown,
}

fn hex_sha1(digest: &[u8; 20]) -> String {
    let mut out = String::with_capacity(40);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// A cartridge with the console that it goes into.
#[derive(Clone)]
pub struct Cartridge {
    image: Box<[u8]>,
    /// Digest of the file.
    digest: [u8; 32],
    /// SHA-1 digest of `image` in console byte order, for [`save_table`].
    image_sha1: [u8; 20],
    /// The lockout chip. `None` finds it by the boot code or [`save_table`].
    /// Only the tests set one: their programs have no boot code of a cartridge.
    chip: Option<Cic>,
    fitting: Fitting,
}

impl Cartridge {
    /// Reads a file in any byte order. The options are the player's; the ports
    /// are not read here.
    #[must_use]
    pub fn new<'a>(file: &[u8], options: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut fitting = Fitting::default();
        for (key, value) in options {
            fitting.set(key, value);
        }
        let image = in_console_order(file);
        let image_sha1 = Sha1::digest(&image).into();
        Self {
            image,
            digest: Sha256::digest(file).into(),
            image_sha1,
            chip: None,
            fitting,
        }
    }

    /// The standard that the player chose, or that of the region in the header.
    #[must_use]
    pub fn standard(&self) -> Standard {
        self.fitting
            .standard
            .unwrap_or_else(|| match television(&self.image) {
                Television::Ntsc => Standard::Ntsc,
                Television::Pal => Standard::Pal,
                Television::Mpal => Standard::Mpal,
            })
    }

    /// The save memory and where it came from: player override, homebrew
    /// header, [`save_table`], or none if the cartridge is unknown.
    #[must_use]
    pub fn save_resolution(&self) -> (SaveKind, SaveProvenance) {
        if let Some(save) = self.fitting.save {
            return (save, SaveProvenance::Override);
        }
        if let Some(declared) = declared_save(&self.image) {
            let save = match declared {
                DeclaredSave::None => SaveKind::None,
                DeclaredSave::Eeprom4k => SaveKind::Eeprom4k,
                DeclaredSave::Eeprom16k => SaveKind::Eeprom16k,
                DeclaredSave::Sram => SaveKind::Sram,
                DeclaredSave::SramBanked => SaveKind::SramBanked,
                DeclaredSave::Flash => SaveKind::Flash(FlashModel::default()),
            };
            return (save, SaveProvenance::HomebrewHeader);
        }
        if let Some(entry) = save_table::lookup(&self.image_sha1) {
            return (entry.save, SaveProvenance::Table);
        }
        (SaveKind::None, SaveProvenance::Unknown)
    }

    /// The save memory that the player chose, the homebrew header names, or
    /// [`save_table`] records. Unknown cartridges use [`SaveKind::None`].
    #[must_use]
    pub fn save(&self) -> SaveKind {
        self.save_resolution().0
    }

    /// Where [`Self::save`] came from.
    #[must_use]
    pub fn save_provenance(&self) -> SaveProvenance {
        self.save_resolution().1
    }

    /// Message describing an unknown cartridge that fell back to
    /// [`SaveKind::None`]. `None` when the save kind was determined.
    #[must_use]
    pub fn save_notice(&self) -> Option<String> {
        (self.save_provenance() == SaveProvenance::Unknown).then(|| {
            let sha1 = hex_sha1(&self.image_sha1);
            format!(
                "Nintendo 64 cartridge (SHA-1 {sha1}) is not in the save table; using no cartridge save memory."
            )
        })
    }

    /// The media that a start has, each with its files and its length.
    fn media(&self) -> Vec<(SaveId, SaveFiles, u64)> {
        let save = self.save();
        let cartridge = cartridge_medium(save).map(|id| {
            let holder = Holder::Content(self.digest);
            (id, holder, save.bytes())
        });
        let cards = (0..PORTS).map(|port| {
            let id = card_medium(port);
            let unit = default_unit(SLUG, SAVES[usize::from(id.decl)].key, id.at);
            (id, Holder::Unit(unit), CONTROLLER_PAK_BYTES)
        });
        cartridge
            .into_iter()
            .chain(cards)
            .filter_map(|(id, holder, bytes)| {
                let files = save_files(SLUG, &SAVES, usize::from(id.decl), holder);
                debug_assert!(files.is_ok(), "{id:?}: {files:?}");
                Some((id, files.ok()?, bytes as u64))
            })
            .collect()
    }

    /// The name of the file with the cartridge's save memory. `None` for a
    /// cartridge without one.
    #[must_use]
    pub fn save_name(&self) -> Option<String> {
        let (id, files, _) = self.media().into_iter().next()?;
        (id.at == top_host_api::DevicePath::CONSOLE)
            .then_some(files.memory)
            .flatten()
    }
}

/// Every name that the save memory of a cartridge can have, for a host that
/// looks for the files of a game without its image. `key` is the key of the
/// game, the 64 digits of its digest; another one has no names.
#[must_use]
pub fn cartridge_save_names(key: &str) -> Vec<String> {
    let mut digest = [0; 32];
    if key.len() != 64 {
        return Vec::new();
    }
    for (at, byte) in digest.iter_mut().enumerate() {
        let digits = key.get(2 * at..2 * at + 2);
        let Some(value) = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) else {
            return Vec::new();
        };
        *byte = value;
    }
    (0..SAVES.len())
        .filter_map(|decl| {
            save_files(SLUG, &SAVES, decl, Holder::Content(digest))
                .ok()?
                .memory
        })
        .collect()
}

/// Prepares a Game Boy cartridge for `Command::InsertUnit` in a running
/// Nintendo 64 session. Shelve the ROM on that session each time. The driver
/// locks the unit and supplies its latest battery image before insertion.
///
/// # Errors
/// Refuses a port outside the console or an unusable Game Boy image.
pub fn transfer_pak(
    saves: &mut SaveSet,
    port: u32,
    id: [u8; 16],
    rom: Arc<[u8]>,
) -> io::Result<Unit> {
    let at = transfer_medium(port);
    let row = usize::from(at.decl);
    let first = transfer_first_image(saves, port, rom).map_err(|_| io::ErrorKind::InvalidInput)?;
    Ok(Unit {
        at,
        device: N64_TRANSFER_PAK,
        tag: unit_tag(SLUG, SAVES[row].key, id),
        protected: false,
        files: save_files(SLUG, &SAVES, row, Holder::Unit(id))
            .map_err(|_| io::ErrorKind::InvalidInput)?,
        size: FileSize::Exactly(first.len() as u64),
        first,
    })
}

/// A running console with its save files.
pub struct N64Game {
    session: N64Session,
    store: Option<SaveStore>,
}

impl N64Game {
    /// Switches the console on. `saves` is the folder of save files; without it
    /// everything is new and nothing is kept.
    ///
    /// The options are given again to the session, which takes those of the
    /// ports. A value that does not exist leaves the default.
    ///
    /// # Errors
    /// Holds the [`N64BootError`](top_session::n64::N64BootError) that says why
    /// the console does not start, or names a save file that cannot be used.
    pub fn start(
        cartridge: Cartridge,
        boot: Boot,
        saves: Option<&Path>,
        options: impl IntoIterator<Item = (String, String)>,
    ) -> io::Result<Self> {
        let mut store = saves
            .map(|folder| SaveStore::open(folder.to_owned()))
            .transpose()?;
        let mut save = None;
        let mut cards = [const { None }; PORTS as usize];
        let mut detached = Vec::new();
        for (id, files, size) in cartridge.media() {
            let Some(store) = &mut store else {
                break;
            };
            let limit = if id == card_medium(id.at.port) {
                FileSize::UpTo(MAX_CONTROLLER_PAK_BYTES as u64)
            } else {
                FileSize::Exactly(size)
            };
            let found = store.attach(id, &files, limit)?;
            if id == card_medium(id.at.port) {
                cards[id.at.port as usize] = found.memory;
            } else {
                save = found.memory;
            }
            detached.extend(found.detached.map(|why| (id, why)));
        }
        let chip = cartridge
            .chip
            .or_else(|| save_table::boot_chip(&cartridge.image, &cartridge.image_sha1));
        let launch = Launch {
            standard: cartridge.standard(),
            expansion_pak: cartridge.fitting.expansion_pak,
            boot,
            chip,
            save: cartridge.save(),
            cartridge: cartridge.image,
            clock: false,
            clock_start: top_core::n64::CivilTime::Y2000,
            clock_away: None,
        };
        let boot = N64Boot {
            launch,
            save,
            cards,
            fitting: cartridge.fitting,
        };
        let mut session = N64Session::boot(boot, NonZeroU64::MIN, crate::render_pool())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        for (id, why) in detached {
            session.saves().detach(id, why);
        }
        for (key, value) in options {
            let kind = HostEventKind::Option { key, value };
            // The session refuses what a running console cannot change.
            let _ = session.push_event(HostEvent { at: None, kind });
        }
        Ok(Self { session, store })
    }

    #[must_use]
    pub const fn session(&self) -> &N64Session {
        &self.session
    }
}

runtime_rewind!(
    N64Session,
    no_integrity_gate,
    default = N64Session::rewind_by_default
);

impl RuntimeSession for N64Game {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.session.ticks_per_second()).unwrap_or(NonZeroU64::MIN)
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.session.digests()
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.store.take()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use top_host_api::{DevicePath, OptionSet as _};
    use top_session::{
        n64::{N64_PORT_KEYS, N64_SAVE_KEY, N64_STANDARD_KEY, N64BootError},
        save_set::DetachReason,
    };

    use super::*;

    /// A header without a program. The boot code is that of no cartridge.
    fn file(region: u8) -> Vec<u8> {
        let mut file = vec![0; 0x1000];
        file[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        file[0x3e] = region;
        file
    }

    /// A boot ROM of our own.
    fn own_rom() -> Boot {
        Boot::Rom(Box::new([0; 1984]))
    }

    /// [`file`] with a lockout chip.
    fn own<'a>(options: impl IntoIterator<Item = (&'a str, &'a str)>) -> Cartridge {
        Cartridge {
            chip: Some(Cic::Nus6102),
            ..Cartridge::new(&file(b'E'), options)
        }
    }

    pub(crate) fn game() -> N64Game {
        N64Game::start(own([]), own_rom(), None, []).unwrap()
    }

    pub(crate) fn session() -> N64Session {
        game().session
    }

    #[test]
    fn n64_rewind_is_available_only_by_choice() {
        let mut game = N64Game::start(own([]), Boot::Direct, None, []).unwrap();
        let rewind = game.rewind_session().unwrap();
        assert!(!rewind.rewind_by_default());
        assert_eq!(rewind.rewind_storage(), (0, 0, false));
        assert!(!rewind.configure_rewind(8 * 1024 * 1024, 600));
        assert!(rewind.configure_rewind(512 * 1024 * 1024, 600));
        let first = rewind.capture_rewind().unwrap().unwrap();
        assert_eq!(first.counters().full, 1);
        assert!(rewind.rewind_storage().1 >= 9 * 1024 * 1024);
        rewind.disable_rewind();
        assert_eq!(rewind.rewind_storage(), (0, 0, false));
    }

    #[test]
    fn transfer_pak_unit_keeps_rom_out_of_the_save() {
        let mut session = session();
        let mut rom = vec![0; 0x8000];
        rom[0x147] = 9;
        rom[0x149] = 2;
        let hash: [u8; 32] = Sha256::digest(&rom).into();
        let unit = transfer_pak(session.saves(), 0, [3; 16], rom.into()).unwrap();
        assert_eq!(unit.at, transfer_medium(0));
        assert_eq!(unit.first.len(), 32 + 8192);
        assert_eq!(unit.first[..32], hash);
        assert!(session.saves().shelved(&hash).is_some());
        let image = session.saves().shelve(unit.first.into());
        for kind in [
            HostEventKind::Attach {
                path: unit.at.at,
                device: 0,
            },
            HostEventKind::Insert {
                path: unit.at.at,
                device: unit.device,
                medium: unit.tag,
                image,
                protected: unit.protected,
                away: 0,
            },
        ] {
            session.push_event(HostEvent { at: None, kind }).unwrap();
        }
        assert_eq!(session.saves().unit(unit.at), Some(unit.tag));
        assert_eq!(
            session.ports().socket_device(unit.at.at),
            Some(N64_TRANSFER_PAK)
        );
    }

    #[test]
    fn a_boot_rom_is_taken_by_its_contents_only() {
        let dir = tempfile::tempdir().unwrap();
        let found = resolve_boot(Standard::Pal, |_| None, dir.path()).unwrap();
        assert_eq!(found, (Boot::Direct, None));
        // An unknown image of the right size is passed over in the folder, and
        // refused when the player chose it.
        let path = dir.path().join("private-name.bin");
        fs::write(&path, [0; 1984]).unwrap();
        let found = resolve_boot(Standard::Pal, |_| None, dir.path()).unwrap();
        assert_eq!(found, (Boot::Direct, None));
        let error = resolve_boot(Standard::Pal, |_| Some(&path), dir.path()).unwrap_err();
        assert_eq!(error.slot, Slot::N64PifPal);
        let text = error.to_string();
        assert!(text.contains(sha1(Slot::N64PifPal).unwrap()) && text.contains("1984 bytes"));
        assert!(!text.contains("private-name"), "{text}");
    }

    #[test]
    fn the_cartridge_chooses_its_console_and_the_player_overrules_it() {
        for (region, standard) in [
            (b'E', Standard::Ntsc),
            (b'P', Standard::Pal),
            (b'B', Standard::Mpal),
        ] {
            let mut file = file(region);
            assert_eq!(Cartridge::new(&file, []).standard(), standard);
            let chosen = Cartridge::new(&file, [(N64_STANDARD_KEY, "pal")]);
            assert_eq!(chosen.standard(), Standard::Pal);
            // The other byte orders say the same.
            for pair in file.chunks_exact_mut(2) {
                pair.swap(0, 1);
            }
            assert_eq!(Cartridge::new(&file, []).standard(), standard);
        }
        let mut file = file(b'E');
        let unknown = Cartridge::new(&file, []);
        assert_eq!(unknown.save(), SaveKind::None);
        assert_eq!(unknown.save_provenance(), SaveProvenance::Unknown);
        assert_eq!(unknown.save_name(), None);
        let notice = unknown.save_notice().unwrap();
        assert!(notice.contains("not in the save table"), "{notice}");
        assert!(notice.contains(&hex_sha1(&unknown.image_sha1)), "{notice}");
        // All three byte orders hash the normalised console-order image.
        let mut pairs = file.clone();
        for pair in pairs.chunks_exact_mut(2) {
            pair.swap(0, 1);
        }
        let mut words = file.clone();
        for word in words.chunks_exact_mut(4) {
            word.reverse();
        }
        assert_eq!(Cartridge::new(&pairs, []).image_sha1, unknown.image_sha1);
        assert_eq!(Cartridge::new(&words, []).image_sha1, unknown.image_sha1);

        file[0x3c..0x3e].copy_from_slice(b"ED");
        file[0x3f] = 0x30;
        let homebrew = Cartridge::new(&file, []);
        assert_eq!(
            homebrew.save_resolution(),
            (SaveKind::Sram, SaveProvenance::HomebrewHeader)
        );
        assert_eq!(homebrew.save_notice(), None);
        let chosen = Cartridge::new(&file, [(N64_SAVE_KEY, "eeprom-4k")]);
        assert_eq!(
            chosen.save_resolution(),
            (SaveKind::Eeprom4k, SaveProvenance::Override)
        );
        assert_eq!(chosen.save_notice(), None);

        // Table hit uses the catalogue entry and honours player overrides.
        let entry = save_table::ENTRIES
            .iter()
            .find(|entry| entry.save == SaveKind::Eeprom16k)
            .expect("table contains a 16 Kbit EEPROM entry");
        let base = self::file(b'E');
        let mut known = Cartridge::new(&base, []);
        known.image_sha1 = entry.sha1;
        assert_eq!(known.save_resolution(), (entry.save, SaveProvenance::Table));
        assert_eq!(known.save_notice(), None);
        let mut overridden = Cartridge::new(&base, [(N64_SAVE_KEY, "sram")]);
        overridden.image_sha1 = entry.sha1;
        assert_eq!(
            overridden.save_resolution(),
            (SaveKind::Sram, SaveProvenance::Override)
        );
    }

    #[test]
    fn a_direct_start_refuses_a_boot_code_that_no_chip_accepts() {
        let error = N64Game::start(Cartridge::new(&file(b'E'), []), Boot::Direct, None, [])
            .err()
            .unwrap();
        let inner = error.get_ref().and_then(|inner| inner.downcast_ref());
        let expected = LaunchError::Boot(Refusal::UnknownBootCode);
        assert_eq!(inner, Some(&N64BootError::Launch(expected)));
    }

    #[test]
    fn the_names_of_the_files_are_frozen() {
        let hex = crate::content_key::image(&file(b'E'));
        let names = [
            format!("n64-{hex}.eep"),
            format!("n64-{hex}-sram.sra"),
            format!("n64-{hex}-flash.fla"),
        ];
        assert_eq!(cartridge_save_names(&hex), names);
        assert!(cartridge_save_names(&hex[1..]).is_empty());
        for (value, name) in ["eeprom-16k", "sram-banked", "flash"]
            .into_iter()
            .zip(names)
        {
            let cartridge = Cartridge::new(&file(b'E'), [(N64_SAVE_KEY, value)]);
            assert_eq!(cartridge.save_name(), Some(name));
        }
        let media = Cartridge::new(&file(b'E'), []).media();
        let cards: Vec<_> = media
            .into_iter()
            .map(|(_, files, _)| files.memory.unwrap())
            .collect();
        assert_eq!(
            cards,
            [
                "n64-controller-pak-2f35c9b35a2b4aff5541b3b26ccaf644.mpk",
                "n64-controller-pak-023bdb32e3bc1d6a7b5c9f39f0e30cd3.mpk",
                "n64-controller-pak-aaa9f714b466e157eac6030256ff5c22.mpk",
                "n64-controller-pak-627a6d90e65d451805c0b1835626c580.mpk",
            ]
        );
    }

    #[test]
    fn a_start_reads_the_saves_and_names_one_that_does_not_fit() {
        let dir = tempfile::tempdir().unwrap();
        let cartridge = || own([(N64_SAVE_KEY, "eeprom-4k")]);
        let start = || N64Game::start(cartridge(), own_rom(), Some(dir.path()), []);
        let save = dir.path().join(cartridge().save_name().unwrap());
        fs::write(&save, [5; 512]).unwrap();
        let (_, card, _) = &cartridge().media()[1];
        let card = dir.path().join(card.memory.as_ref().unwrap());
        fs::write(&card, vec![6; CONTROLLER_PAK_BYTES]).unwrap();

        let mut game = start().unwrap();
        assert_eq!(game.session.cartridge_save(), [5; 512]);
        assert_eq!(game.session.controller_pak(0).unwrap()[..9], [6; 9]);
        // A second session does not write to the files of the first.
        let mut second = start().unwrap();
        assert_eq!(second.session.cartridge_save(), [5; 512]);
        let id = cartridge_medium(SaveKind::Eeprom4k).unwrap();
        assert_eq!(
            second.session.saves().detached(id),
            Some(DetachReason::Locked)
        );
        assert_eq!(game.saves().unwrap().detached(id), None);
        assert!(game.take_save_store().is_some());

        fs::write(&save, [5; 2048]).unwrap();
        let error = start().err().unwrap().to_string();
        assert!(error.contains("2048") && error.contains("512"), "{error}");

        // A two-bank (64 KiB) Controller Pak loads and retains both banks.
        fs::write(&save, [5; 512]).unwrap();
        let mut two_banks = vec![1; CONTROLLER_PAK_BYTES];
        two_banks.extend(vec![2; CONTROLLER_PAK_BYTES]);
        fs::write(&card, &two_banks).unwrap();
        let game = start().unwrap();
        assert_eq!(game.session.controller_pak(0), Some(&two_banks[..]));

        // A non-multiple of the bank size is refused.
        fs::write(&card, vec![1; CONTROLLER_PAK_BYTES + 1]).unwrap();
        assert!(start().is_err());
    }

    #[test]
    fn the_ports_take_the_players_choice() {
        let options = [
            (N64_PORT_KEYS[1], "rumble-pak"),
            (N64_PORT_KEYS[2], "mouse"),
        ];
        let options = options.map(|(key, value)| (key.to_owned(), value.to_owned()));
        let mut game = N64Game::start(own([]), own_rom(), None, options).unwrap();
        assert_eq!(game.session.value(N64_PORT_KEYS[1]), Some("rumble-pak"));
        assert_eq!(game.session.value(N64_PORT_KEYS[2]), Some("nothing"));
        assert_eq!(
            game.port_two_device(),
            Some(top_session::n64::N64_CONTROLLER)
        );
        assert!(game.take_save_store().is_none());
        assert!(game.core().ports().controls(DevicePath::port(1)).is_some());
    }
}
