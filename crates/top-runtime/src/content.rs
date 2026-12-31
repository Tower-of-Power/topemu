// SPDX-License-Identifier: MPL-2.0
//! File-level identification for the content library. A Redump track may
//! belong to several discs: retain every match instead of guessing the disc.

use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    io::BufRead,
    path::{Path, PathBuf},
};
pub use top_content::{CartridgeLaunch, PBC_KEY, PBC_LABEL};
use top_content::{DeclaredSystem, Family, FamilyChoice, FamilyError, Foreign};
pub use top_core::OPEN_TMSS_ROM;
pub use top_session::Territories;
use top_session::{GgPairBootError, GgSeat};

pub const CARTRIDGE_SYSTEM: &str = "cartridge_system";
pub const CARTRIDGE_SYSTEM_PREFIX: &str = "cartridge_system_prefix";
/// The system picker: the older rows as they were written, then each newer
/// family by key (its file name, so the order of [`Family::ALL`]), then the
/// console profiles.
pub const CARTRIDGE_SYSTEMS: &[(&str, &str)] = &{
    let mut rows = [("", ""); OLDER.len() + newer_families() + PROFILES.len()];
    let (mut len, mut at) = (0, 0);
    while at < OLDER.len() {
        rows[len] = OLDER[at];
        (len, at) = (len + 1, at + 1);
    }
    at = 0;
    while at < Family::ALL.len() {
        if is_newer(Family::ALL[at]) {
            rows[len] = (Family::ALL[at].key(), Family::ALL[at].label());
            len += 1;
        }
        at += 1;
    }
    at = 0;
    while at < PROFILES.len() {
        rows[len] = PROFILES[at];
        (len, at) = (len + 1, at + 1);
    }
    rows
};

/// Whether the family joined after the picker's rows were written and has a
/// row. Three older families of files have none of their own: no player chooses
/// the 32X, and the SG-1000 and the SC-3000 are offered by console.
const fn is_newer(family: Family) -> bool {
    let mut at = 0;
    while at < OLDER.len() {
        if same(OLDER[at].0, family.key()) {
            return false;
        }
        at += 1;
    }
    family.single_file() && !matches!(family, Family::S32x | Family::Sg1000 | Family::Sc3000)
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut at = 0;
    while at < a.len() && at < b.len() && a[at] == b[at] {
        at += 1;
    }
    at == a.len() && at == b.len()
}

const fn newer_families() -> usize {
    let (mut at, mut count) = (0, 0);
    while at < Family::ALL.len() {
        if is_newer(Family::ALL[at]) {
            count += 1;
        }
        at += 1;
    }
    count
}

/// Rows whose order has no rule. Nothing is added: a new family joins by its
/// declaration.
const OLDER: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("md", "Mega Drive"),
    (PBC_KEY, PBC_LABEL),
    ("sms", "Master System"),
    ("gg", "Game Gear"),
    ("a26", Family::Atari2600.label()),
    ("a78", Family::Atari7800.label()),
    ("lynx", Family::Lynx.label()),
    ("a52", Family::Atari5200.label()),
    ("a8", Family::Atari8Bit.label()),
    ("gb", Family::GameBoy.label()),
    ("gbc", Family::GameBoyColor.label()),
    ("gba", Family::GameBoyAdvance.label()),
    ("nes", Family::Nes.label()),
    ("fds", Family::Fds.label()),
    ("snes", Family::Snes.label()),
    ("pce", Family::PcEngine.label()),
    ("sgx", Family::SuperGrafx.label()),
    ("jag", Family::Jaguar.label()),
    ("coleco", Family::Coleco.label()),
    ("neogeo", Family::NeoGeo.label()),
    ("odyssey2", Family::Odyssey2.label()),
    ("ngp", Family::NeoGeoPocket.label()),
    ("ngpc", Family::NeoGeoPocketColor.label()),
    ("gamecom", Family::Gamecom.label()),
    ("intv", Family::Intellivision.label()),
    ("vb", Family::VirtualBoy.label()),
    ("channelf", Family::Channelf.label()),
];

const PROFILES: &[(&str, &str)] = &[
    profile(top_session::SmsBoard::Sms1ExportNtsc),
    profile(top_session::SmsBoard::Sms2ExportNtsc),
    profile(top_session::SmsBoard::SmsJapanNtsc),
    profile(top_session::SmsBoard::Mark3Ntsc),
    profile(top_session::SmsBoard::Sms1ExportPal),
    profile(top_session::SmsBoard::Sms2ExportPal),
    profile(top_session::SmsBoard::Sg1000Ntsc),
    profile(top_session::SmsBoard::Sg1000IiNtsc),
    profile(top_session::SmsBoard::Sc3000Ntsc),
    profile(top_session::SmsBoard::Sc3000Pal),
];

const fn profile(board: top_session::SmsBoard) -> (&'static str, &'static str) {
    (board.key(), board.label())
}

#[must_use]
pub const fn family_label(family: Family) -> &'static str {
    family.label()
}

/// Apply a persisted pre-load choice to the hints used by the desktop scanner.
/// `declared` is what a file beside the cartridge says about it. It counts
/// only when the cartridge does not say what it is.
///
/// # Errors
/// Returns typed ambiguity or the reason the cartridge is unsupported.
pub fn cartridge_system(
    path: &Path,
    prefix: &[u8],
    len: u64,
    choice: Option<&str>,
    declared: Option<DeclaredSystem>,
) -> Result<CartridgeLaunch, FamilyError> {
    let resolve = |declared| {
        top_content::identify_family(Some(path), prefix, len, declared)?
            .resolve_launch(family_choice(choice), choice == Some(PBC_KEY))
    };
    match resolve(None) {
        Err(
            FamilyError::Foreign(Foreign::NotCartridge)
            | FamilyError::Ambiguous { .. }
            | FamilyError::AmbiguousAtari,
        ) if declared.is_some() => resolve(declared),
        resolved => resolved,
    }
}

#[must_use]
pub fn family_choice(choice: Option<&str>) -> FamilyChoice {
    let Some(key) = choice else {
        return FamilyChoice::Auto;
    };
    match Family::from_key(key) {
        // The picker offers none of them: a cartridge file cannot be one.
        Some(Family::S32x) => FamilyChoice::Auto,
        Some(family) if !family.single_file() => FamilyChoice::Auto,
        Some(family) => FamilyChoice::Explicit(family),
        None => top_session::SmsBoard::SMS_PROFILES
            .into_iter()
            .chain(top_session::SmsBoard::SG_PROFILES)
            .find(|board| board.key() == key)
            .map_or(FamilyChoice::Auto, |board| {
                FamilyChoice::Explicit(board.cartridge_system().into())
            }),
    }
}

/// The desktop name of a seat in a linked session.
#[must_use]
pub const fn seat_label(seat: GgSeat) -> &'static str {
    match seat {
        GgSeat::A => "Game Gear A",
        GgSeat::B => "Game Gear B",
    }
}

/// A linked boot failure with plain text for the player.
#[derive(Debug)]
pub struct LinkedBootError(GgPairBootError<io::Error>);

impl std::fmt::Display for LinkedBootError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            GgPairBootError::Machine(_) => f.write_str(
                "Could not start the linked Game Gears. These two cartridges cannot be linked.",
            ),
            GgPairBootError::Read { seat, .. } => {
                write!(f, "{} could not read its battery save.", seat_label(*seat))
            }
            GgPairBootError::Save { seat, .. } => {
                write!(
                    f,
                    "The battery save for {} does not fit the cartridge.",
                    seat_label(*seat)
                )
            }
        }
    }
}

impl std::error::Error for LinkedBootError {}

impl LinkedBootError {
    #[must_use]
    pub fn detail(&self) -> String {
        match &self.0 {
            GgPairBootError::Machine(error) => format!("{error:?}"),
            GgPairBootError::Read {
                filename, error, ..
            } => format!("{filename}: {error}"),
            GgPairBootError::Save {
                filename, error, ..
            } => format!("{filename}: {error:?}"),
        }
    }
}

/// Boot two resolved native Game Gear cartridges against the desktop battery store.
///
/// # Errors
/// Returns an error when boot or a battery read fails.
pub fn boot_gg_pair(
    boards: [top_session::GgPairBoard<'_>; 2],
    saves: &Path,
) -> io::Result<crate::session::LinkedGgSession> {
    use top_session::{GgLinkOptions, GgPairSession};
    GgPairSession::boot(
        boards,
        GgLinkOptions::DEFAULT,
        std::num::NonZeroU64::MIN,
        |name| match std::fs::read(saves.join(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        },
    )
    .map(|pair| crate::session::LinkedGgSession::new(pair, saves))
    .map_err(|error| io::Error::other(LinkedBootError(error)))
}

pub type FileHash = [u8; 20];

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DatMatch {
    pub game: String,
    pub member: String,
}

#[derive(Default)]
pub struct GameDb {
    by_hash: BTreeMap<FileHash, BTreeSet<DatMatch>>,
}

impl GameDb {
    /// Import a caller-supplied No-Intro or Redump Logiqx XML DAT. Entries
    /// lacking a SHA-1 (including undumped members) cannot identify a file.
    /// # Errors
    /// Reports malformed XML, records or hashes before changing the database.
    pub fn import_dat(&mut self, xml: &str) -> io::Result<()> {
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let doc = roxmltree::Document::parse_with_options(xml, options)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let root = doc.root_element();
        if !root.has_tag_name("datafile") {
            return Err(invalid("expected a datafile DAT"));
        }
        let mut records = Vec::new();
        for game in root
            .children()
            .filter(|n| n.has_tag_name("game") || n.has_tag_name("machine"))
        {
            for rom in game
                .children()
                .filter(|n| n.has_tag_name("rom") && n.attribute("status") != Some("nodump"))
            {
                let Some(hex) = rom.attribute("sha1") else {
                    continue;
                };
                let hash = decode_hash(hex)?;
                records.push((
                    hash,
                    DatMatch {
                        game: game
                            .attribute("name")
                            .ok_or_else(|| invalid("missing game name"))?
                            .to_owned(),
                        member: rom
                            .attribute("name")
                            .ok_or_else(|| invalid("missing member name"))?
                            .to_owned(),
                    },
                ));
            }
        }
        for (hash, record) in records {
            self.by_hash.entry(hash).or_default().insert(record);
        }
        Ok(())
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn decode_hash(hex: &str) -> io::Result<FileHash> {
    let mut hash = [0; 20];
    if hex.len() != 40 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid("invalid DAT SHA-1"));
    }
    for (index, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16)
            .map_err(|_| invalid("invalid DAT SHA-1"))?;
    }
    Ok(hash)
}

#[derive(Debug, PartialEq, Eq)]
pub struct ContentFile {
    pub path: PathBuf,
    pub sha1: FileHash,
    pub matches: Vec<DatMatch>,
    /// What a Mega Drive cartridge header declares, for display only.
    pub territories: Option<Territories>,
}

/// What a scan found. A file or folder that could not be read is listed in
/// `skipped` with its error, and the rest of the scan goes on.
#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<ContentFile>,
    pub skipped: Vec<(PathBuf, io::Error)>,
}

/// Recursively scan a media directory in path order. A symbolic link to a file
/// is listed under its own path; a link to a folder is not followed, so no link
/// can make the scan loop.
/// Hash the file as stored. Archive extraction and disc assembly belong to E3.4.
/// # Errors
/// Fails only when the top directory cannot be listed.
pub fn scan(directory: &Path, db: &GameDb) -> io::Result<Scan> {
    let mut scan = Scan::default();
    // Pending folders are paths, not open listings, so a wide tree does not
    // hold one descriptor per folder.
    let mut directories = Vec::new();
    scan.list(directory, fs::read_dir(directory)?, &mut directories, db);
    while let Some(dir) = directories.pop() {
        match fs::read_dir(&dir) {
            Ok(listing) => scan.list(&dir, listing, &mut directories, db),
            Err(error) => scan.skipped.push((dir, error)),
        }
    }
    scan.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    scan.skipped.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(scan)
}

impl Scan {
    fn list(
        &mut self,
        dir: &Path,
        listing: fs::ReadDir,
        directories: &mut Vec<PathBuf>,
        db: &GameDb,
    ) {
        for entry in listing {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    self.skipped.push((dir.to_owned(), error));
                    continue;
                }
            };
            let path = entry.path();
            match entry.file_type() {
                Ok(ty) if ty.is_dir() => directories.push(path),
                Ok(ty)
                    if is_media(&path) && (ty.is_file() || (ty.is_symlink() && path.is_file())) =>
                {
                    match identify(&path) {
                        Ok((sha1, territories)) => {
                            let matches = db
                                .by_hash
                                .get(&sha1)
                                .into_iter()
                                .flatten()
                                .cloned()
                                .collect();
                            self.files.push(ContentFile {
                                path,
                                sha1,
                                matches,
                                territories,
                            });
                        }
                        Err(error) => self.skipped.push((path, error)),
                    }
                }
                Ok(_) => {}
                Err(error) => self.skipped.push((path, error)),
            }
        }
    }
}

/// Hash the file as stored and, for a cartridge, keep its first bytes for
/// the header. One streaming read, whatever the size (reference 337).
fn identify(path: &Path) -> io::Result<(FileHash, Option<Territories>)> {
    let cartridge = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["md", "gen", "bin", "smd"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind))
        });
    let keep = if cartridge {
        top_session::CARTRIDGE_HEADER_PREFIX
    } else {
        0
    };
    let mut prefix = Vec::with_capacity(keep);
    let mut len = 0u64;
    let mut digest = Sha1::new();
    let mut file = io::BufReader::with_capacity(1 << 16, fs::File::open(path)?);
    loop {
        let bytes = file.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        digest.update(bytes);
        let wanted = keep.saturating_sub(prefix.len()).min(bytes.len());
        prefix.extend_from_slice(&bytes[..wanted]);
        let count = bytes.len();
        len += count as u64;
        file.consume(count);
    }
    let territories = cartridge
        .then(|| top_session::cartridge_territories(&prefix, len))
        .flatten();
    Ok((digest.finalize().into(), territories))
}

// DAT identification covers individual Redump tracks. The desktop library
// classifies playable cartridges separately and keeps those tracks off the list.
fn is_media(path: &Path) -> bool {
    const EXTENSIONS: &[&str] = &[
        "md", "gen", "bin", "smd", "sms", "gg", "sg", "sg1000", "sc", "sc3000", "32x", "a26",
        "a52", "car", "lnx", "lyx", "o", "ngp", "ngc", "npc", "gb", "gbc", "cgb", "sgb", "gba",
        "agb", "sfc", "smc", "swc", "fig", "nes", "unf", "unif", "fds", "qd", "neo", "iso", "cue",
        "chd", "zip", "7z", "rar", "wav", "flac", "ogg", "mp3", "m3u", "pce", "sgx", "atr", "xfd",
        "atx", "cas", "xex", "obx", "exe", "com", "col",
    ];
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// Returns `true` when `path` starts with the Neo Geo prepared-image magic
/// (`TOPNGPI\0`).
#[must_use]
pub fn is_neogeo_prepared(path: &Path) -> bool {
    let mut head = [0u8; top_content::neogeo::MAGIC.len()];
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    io::Read::read_exact(&mut file, &mut head).is_ok() && head == top_content::neogeo::MAGIC
}

/// Load and verify a prepared Neo Geo cartridge image from `path`.
///
/// # Errors
/// Returns [`top_content::neogeo::LoadError`] if the file cannot be read,
/// exceeds size bounds, or fails manifest/hash validation.
pub fn load_neogeo_prepared(
    path: &Path,
) -> Result<top_content::neogeo::Cartridge, top_content::neogeo::LoadError> {
    top_content::neogeo::Cartridge::from_path(path)
}

pub use top_content::pce::{
    Encoding as PceEncoding, HuCardError as PceHuCardError, MapperChoice as PceMapperChoice,
    Region as PceCardRegion, is_hucard as is_pce_hucard,
};

/// The `HuCard` choices a host resolves before it constructs the machine.
#[derive(Clone, Copy, Debug, Default)]
pub struct PceLaunchOptions {
    pub card: top_content::pce::Options,
    /// A physical console strap, independent of the stored dump's bit order.
    /// Auto uses catalogue metadata, then [`Self::region_hint`], and defaults
    /// to the Japanese PC Engine.
    pub region: Option<top_core::pce::PceRegion>,
    /// The host's guess for a card the catalogue does not know, such as a
    /// region tag in the file name.
    pub region_hint: Option<top_core::pce::PceRegion>,
    /// What is plugged into the controller port, a power-on choice.
    pub controller: top_core::pce::PceController,
    /// Fit the card in a `SuperGrafx`. It was sold only in Japan, so this
    /// overrides the region choices.
    pub supergrafx: bool,
    /// Settings that change while the game runs, as it starts with them.
    pub live: PceLiveOptions,
}

/// The session's presentation settings. Each also applies while the game runs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PceLiveOptions {
    pub viewport: top_session::PceViewport,
    pub run_ahead: Option<std::num::NonZeroU8>,
    /// The GT and `TurboExpress` screen blur.
    pub lcd: bool,
    pub switches: top_session::PcePadSwitches,
}

impl PceLiveOptions {
    /// Set what does not bind a movie, so everything but the pad switches.
    pub(crate) fn present(&self, session: &mut top_session::PceSession) {
        session.set_viewport(self.viewport);
        session.set_run_ahead(self.run_ahead);
        session.set_lcd(self.lcd);
    }
}

/// Normalized `HuCard` media and the physical profile selected for launch.
#[derive(Clone, Debug)]
pub struct PreparedPce {
    card: top_content::pce::Prepared,
    profile: top_core::pce::PceProfile,
    live: PceLiveOptions,
}

impl PreparedPce {
    /// Strip the copier header, normalize bit order, apply ordered patches
    /// and resolve the mapper and console strap, once, before launch.
    ///
    /// # Errors
    /// Refuses invalid media, a bad patch or unresolved dump bit order.
    /// Retry an ambiguous image with `options.card.encoding` set explicitly.
    pub fn from_bytes(
        bytes: &[u8],
        options: PceLaunchOptions,
        patches: &[&[u8]],
    ) -> Result<Self, PceHuCardError> {
        use top_content::pce::Region;
        use top_core::pce::{PceBase, PceProfile, PceRegion};
        let card = top_content::pce::prepare_hucard(bytes, options.card, patches)?;
        let known = card.region().map(|region| match region {
            Region::Us => PceRegion::UnitedStates,
            Region::Japan => PceRegion::Japan,
        });
        let region = options
            .region
            .or(known)
            .or(options.region_hint)
            .unwrap_or(PceRegion::Japan);
        let mut profile = if options.supergrafx {
            PceProfile {
                mapper: card.mapper(),
                ..PceProfile::supergrafx()
            }
        } else {
            PceProfile {
                base: match region {
                    PceRegion::UnitedStates => PceBase::TurboGrafx16,
                    PceRegion::Japan => PceBase::PcEngine,
                },
                region,
                mapper: card.mapper(),
                ..PceProfile::default()
            }
        };
        profile.controller = options.controller;
        Ok(Self {
            card,
            profile,
            live: options.live,
        })
    }

    /// Load a loose `.pce` or `.sgx` file using the shared `HuCard` recognizer.
    /// A `.sgx` name fits the `SuperGrafx` unless a region was chosen.
    ///
    /// # Errors
    /// Refuses unreadable files, invalid images, and unresolved mapper choices.
    pub fn from_path(
        path: &Path,
        options: PceLaunchOptions,
        patches: &[&[u8]],
    ) -> io::Result<Self> {
        use io::Read;
        // Largest recognized HuCard (SF2) plus the optional copier header.
        const MAX_BYTES: u64 = 5 * 0x8_0000 + 512;
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES || !is_pce_hucard(path, &bytes, bytes.len() as u64) {
            return Err(invalid("Expected a PC Engine .pce or .sgx HuCard image"));
        }
        let mut options = options;
        options.supergrafx |= options.region.is_none()
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("sgx"));
        Self::from_bytes(&bytes, options, patches)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Library metadata, including source and normalized content digests.
    #[must_use]
    pub const fn card(&self) -> &top_content::pce::Prepared {
        &self.card
    }

    #[must_use]
    pub const fn profile(&self) -> top_core::pce::PceProfile {
        self.profile
    }

    /// # Errors
    /// Refuses an image whose resolved profile cannot construct the machine.
    pub fn boot(
        &self,
        instance: std::num::NonZeroU64,
    ) -> Result<top_session::PceSession, top_core::pce::PceError> {
        self.boot_with_accessories(top_core::pce::PceAccessories::default(), instance)
    }

    /// # Errors
    /// Refuses an image whose resolved profile cannot construct the machine.
    pub fn boot_with_accessories(
        &self,
        accessories: top_core::pce::PceAccessories,
        instance: std::num::NonZeroU64,
    ) -> Result<top_session::PceSession, top_core::pce::PceError> {
        let mut session = top_session::PceSession::boot_with_accessories(
            self.profile,
            &self.card.rom,
            accessories,
            instance,
        )?;
        self.live.present(&mut session);
        // Queued at the first cut of an empty queue.
        let _ = session.set_pad_switches(self.live.switches);
        Ok(session)
    }

    /// Power on the machine of `movie` with this card. The pad switches and
    /// the backup RAM come from the movie.
    ///
    /// # Errors
    /// Refuses what [`from_movie`](crate::launch::pce::from_movie) refuses.
    pub fn replay(
        &self,
        movie: &crate::movie::BenchMovie,
    ) -> Result<top_session::PceSession, crate::launch::pce::ReplayLaunchError> {
        use crate::launch::pce;
        let rom = &self.card.rom;
        let mut session = pce::from_movie(movie, pce::PceMedia { rom })?;
        self.live.present(&mut session);
        Ok(session)
    }
}

#[cfg(test)]
mod pce_tests {
    use super::*;

    #[test]
    fn pce_preparation_preserves_the_encoding_retry_and_fitted_mapper() {
        let rom = vec![0x10; 0x8_0000];
        assert!(matches!(
            PreparedPce::from_bytes(&rom, PceLaunchOptions::default(), &[]),
            Err(PceHuCardError::AmbiguousEncoding)
        ));
        let options = PceLaunchOptions {
            card: top_content::pce::Options {
                encoding: Some(PceEncoding::BitReversed),
                mapper: PceMapperChoice::Populous,
            },
            region: Some(top_core::pce::PceRegion::UnitedStates),
            ..PceLaunchOptions::default()
        };
        let prepared = PreparedPce::from_bytes(&rom, options, &[]).unwrap();
        assert_eq!(prepared.card().rom[0], 0x08);
        assert_eq!(
            prepared.profile().mapper,
            top_core::pce::PceMapper::Populous
        );
        let session = prepared.boot(std::num::NonZeroU64::MIN).unwrap();
        assert_eq!(session.profile(), prepared.profile());

        // The hint places a card the catalogue does not know; a chosen
        // console still wins.
        let region = |region, region_hint| {
            let options = PceLaunchOptions {
                region,
                region_hint,
                ..options
            };
            PreparedPce::from_bytes(&rom, options, &[])
                .unwrap()
                .profile()
                .region
        };
        let us = Some(top_core::pce::PceRegion::UnitedStates);
        let japan = Some(top_core::pce::PceRegion::Japan);
        assert_eq!(Some(region(None, us)), us);
        assert_eq!(Some(region(japan, us)), japan);
        assert_eq!(Some(region(None, None)), japan);
    }
}
