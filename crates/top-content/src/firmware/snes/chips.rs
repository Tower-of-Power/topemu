// SPDX-License-Identifier: MPL-2.0
//! Firmware of the chips on SNES cartridges
//! (`corpus/firmware/snes-inventory.toml`, ADR-0028 §7).
//!
//! # Contract
//!
//! 1. A chip runs its own program or tables. There is no replacement for a
//!    missing image, so a game with such a chip does not start without it, and
//!    the image of another revision is not used in its place.
//! 2. Size, SHA-1 and SHA-256 identify an image; its name does not. An image
//!    is found under any name, loose or in a ZIP archive.
//! 3. A name is used for one thing: a file that has the expected name and is
//!    not the image is reported by that name, so that a bad dump is not
//!    reported as a missing one.
//! 4. A NEC DSP has a program and a data ROM. They are read from one file, the
//!    program first, or from two. The words of either may be in the other byte
//!    order, and those of the program padded to four bytes (`nec_dsp.rs`
//!    note 10). The digests are those of the packed little-endian words.
//! 5. Only names, sizes and digests live here.

use std::{
    ffi::OsStr,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_cart::snes::{
    BoardProfile, CANONICAL_CX4_DATA, Cx4FirmwareSpec, Mapper, NecChip, NecDataEncoding,
    NecFirmwarePair, NecProgramEncoding, normalize_data, normalize_program,
};

use crate::firmware::{
    identity::{self, local_first},
    images,
};

/// A cartridge chip that needs an image from the player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChipRom {
    /// Capcom Cx4: 1024 table words of 24 bits.
    Cx4,
    /// NEC DSP: a program ROM and a data ROM. The DSP-1A has the images of the
    /// DSP-1, and is that chip here.
    Nec(NecChip),
}

impl ChipRom {
    pub const ALL: [Self; 8] = [
        Self::Cx4,
        Self::Nec(NecChip::Dsp1),
        Self::Nec(NecChip::Dsp1b),
        Self::Nec(NecChip::Dsp2),
        Self::Nec(NecChip::Dsp3),
        Self::Nec(NecChip::Dsp4),
        Self::Nec(NecChip::St010),
        Self::Nec(NecChip::St011),
    ];

    /// The chip of `board` that needs an image, if it has one.
    #[must_use]
    pub const fn of(board: &BoardProfile) -> Option<Self> {
        match (board.mapper, board.nec) {
            (Mapper::Cx4 { .. }, _) => Some(Self::Cx4),
            (_, Some(part)) => Some(Self::Nec(match part.chip {
                NecChip::Dsp1a => NecChip::Dsp1,
                chip => chip,
            })),
            _ => None,
        }
    }

    /// The key of the row in Settings → BIOS.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Cx4 => "snes-cx4",
            Self::Nec(chip) => chip.canonical_pair().stem,
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|chip| chip.key() == key)
    }

    /// The chip as a player knows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cx4 => "Capcom Cx4",
            Self::Nec(chip) => chip.name(),
        }
    }

    /// The name of the row in Settings → BIOS.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cx4 => "Capcom Cx4 data ROM (SNES)",
            Self::Nec(NecChip::Dsp1 | NecChip::Dsp1a) => "DSP-1 firmware (SNES)",
            Self::Nec(NecChip::Dsp1b) => "DSP-1B firmware (SNES)",
            Self::Nec(NecChip::Dsp2) => "DSP-2 firmware (SNES)",
            Self::Nec(NecChip::Dsp3) => "DSP-3 firmware (SNES)",
            Self::Nec(NecChip::Dsp4) => "DSP-4 firmware (SNES)",
            Self::Nec(NecChip::St010) => "SETA ST010 firmware (SNES)",
            Self::Nec(NecChip::St011) => "SETA ST011 firmware (SNES)",
        }
    }

    /// The files that a refusal asks for.
    #[must_use]
    pub fn files(self) -> String {
        Recipe::of(self).files()
    }
}

/// What one file holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Slot {
    /// Every image of the chip.
    Whole,
    Program,
    Data,
}

/// The digests of the images of a chip.
#[derive(Clone, Copy, Debug)]
enum Images {
    Cx4(Cx4FirmwareSpec),
    Nec(NecFirmwarePair),
}

/// How the images of a chip are named, sized and checked.
#[derive(Clone, Copy, Debug)]
struct Recipe {
    chip: ChipRom,
    images: Images,
}

fn is(bytes: &[u8], sha1: &[u8; 20], sha256: &[u8; 32]) -> bool {
    Sha1::digest(bytes)[..] == *sha1 && Sha256::digest(bytes)[..] == *sha256
}

/// The packed little-endian program words of `raw`, in any order it may have.
fn program(pair: &NecFirmwarePair, raw: &[u8]) -> Option<Vec<u8>> {
    [
        NecProgramEncoding::PackedLe,
        NecProgramEncoding::PackedBe,
        NecProgramEncoding::PaddedBe,
    ]
    .into_iter()
    .filter_map(|encoding| normalize_program(raw, encoding, pair).ok())
    .find(|words| is(words, &pair.program_sha1, &pair.program_sha256))
}

/// The packed little-endian data words of `raw`, in either order.
fn data(pair: &NecFirmwarePair, raw: &[u8]) -> Option<Vec<u8>> {
    [NecDataEncoding::PackedLe, NecDataEncoding::PackedBe]
        .into_iter()
        .filter_map(|encoding| normalize_data(raw, encoding, pair).ok())
        .find(|words| is(words, &pair.data_sha1, &pair.data_sha256))
}

/// `8192` as `8,192`.
fn grouped(bytes: usize) -> String {
    if bytes < 1000 {
        bytes.to_string()
    } else {
        format!("{},{:03}", bytes / 1000, bytes % 1000)
    }
}

/// The answer to [`Recipe::question`] for a file with the images.
const HOLDS: &str = "yes";

impl Recipe {
    const fn of(chip: ChipRom) -> Self {
        Self {
            chip,
            images: match chip {
                ChipRom::Cx4 => Images::Cx4(CANONICAL_CX4_DATA),
                ChipRom::Nec(nec) => Images::Nec(*nec.canonical_pair()),
            },
        }
    }

    const fn slots(&self) -> &'static [Slot] {
        match self.images {
            Images::Cx4(_) => &[Slot::Whole],
            Images::Nec(_) => &[Slot::Whole, Slot::Program, Slot::Data],
        }
    }

    /// The name that the refusals ask for.
    fn name(&self, slot: Slot) -> String {
        let key = self.chip.key();
        let base = key.strip_prefix("snes-").unwrap_or(key);
        match (self.images, slot) {
            (Images::Cx4(_), _) | (_, Slot::Data) => format!("{base}.data.rom"),
            (_, Slot::Program) => format!("{base}.program.rom"),
            (_, Slot::Whole) => format!("{base}.rom"),
        }
    }

    /// The size of a file with packed words, and of one with padded words.
    const fn sizes(&self, slot: Slot) -> [usize; 2] {
        match (&self.images, slot) {
            (Images::Cx4(spec), _) => [spec.bytes; 2],
            (Images::Nec(pair), Slot::Data) => [pair.data_bytes; 2],
            (Images::Nec(pair), Slot::Program) => [pair.program_bytes, pair.padded_program_bytes()],
            (Images::Nec(pair), Slot::Whole) => [
                pair.program_bytes + pair.data_bytes,
                pair.padded_program_bytes() + pair.data_bytes,
            ],
        }
    }

    fn fits(&self, slot: Slot, size: u64) -> bool {
        self.sizes(slot).iter().any(|&bytes| bytes as u64 == size)
    }

    fn file(&self, slot: Slot) -> String {
        let [bytes, _] = self.sizes(slot);
        format!("{} ({} bytes)", self.name(slot), grouped(bytes))
    }

    fn files(&self) -> String {
        match self.images {
            Images::Cx4(_) => self.file(Slot::Whole),
            Images::Nec(_) => format!(
                "{}, or {} and {}",
                self.file(Slot::Whole),
                self.file(Slot::Program),
                self.file(Slot::Data)
            ),
        }
    }

    /// The question "do these bytes hold the images of `slot`" for
    /// [`images::Image::fact`]. It names the digests that answer it.
    fn question(&self, slot: Slot) -> String {
        let digests = match &self.images {
            Images::Cx4(spec) => identity::hex(&spec.sha256),
            Images::Nec(pair) => format!(
                "{}+{}",
                identity::hex(&pair.program_sha256),
                identity::hex(&pair.data_sha256)
            ),
        };
        format!("snes-chip {slot:?} {digests}")
    }

    fn answer(&self, slot: Slot, raw: &[u8]) -> String {
        self.read(slot, raw).map_or("no", |_| HOLDS).to_owned()
    }

    /// The verified images of `slot` in `raw`, in canonical word order. Those
    /// of [`Slot::Whole`] follow one another, the program first.
    fn read(&self, slot: Slot, raw: &[u8]) -> Option<Vec<u8>> {
        match (&self.images, slot) {
            (Images::Cx4(spec), _) => is(raw, &spec.sha1, &spec.sha256).then(|| raw.to_vec()),
            (Images::Nec(pair), Slot::Program) => program(pair, raw),
            (Images::Nec(pair), Slot::Data) => data(pair, raw),
            (Images::Nec(pair), Slot::Whole) => {
                let split = raw.len().checked_sub(pair.data_bytes)?;
                let (program_raw, data_raw) = raw.split_at(split);
                let mut whole = program(pair, program_raw)?;
                whole.extend(data(pair, data_raw)?);
                Some(whole)
            }
        }
    }

    /// The firmware that the verified bytes of [`Slot::Whole`] make.
    fn found(&self, mut whole: Vec<u8>, files: Vec<PathBuf>) -> FoundChip {
        let firmware = match (self.images, self.chip) {
            (Images::Nec(expected), ChipRom::Nec(chip)) => {
                let data = whole.split_off(expected.program_bytes);
                ChipFirmware::Nec {
                    chip,
                    expected,
                    program: whole,
                    data,
                }
            }
            (Images::Cx4(expected), _) => ChipFirmware::Cx4 {
                expected,
                data: whole,
            },
            (Images::Nec(_), ChipRom::Cx4) => unreachable!("a recipe has the images of its chip"),
        };
        FoundChip { firmware, files }
    }

    fn missing(&self, files: String) -> ChipFirmwareError {
        ChipFirmwareError::Missing {
            chip: self.chip,
            files,
        }
    }

    /// The slots that a file of `size` bytes can have.
    fn slots_of(&self, path: &Path, size: u64) -> Result<Vec<Slot>, ChipFirmwareError> {
        let slots = self.slots().iter().copied();
        let fitting: Vec<_> = slots.filter(|&slot| self.fits(slot, size)).collect();
        if fitting.is_empty() {
            return Err(ChipFirmwareError::WrongSize {
                file: images::label(path),
                expected: self.sizes(Slot::Whole)[0],
                actual: size,
            });
        }
        Ok(fitting)
    }

    /// Read the file that the player chose. The other half of a NEC DSP comes
    /// from the folder of that file.
    fn read_file(&self, path: &Path) -> Result<FoundChip, ChipFirmwareError> {
        let (raw, size) = self.read_raw(path)?;
        let slots = self.slots_of(path, size)?;
        let read = |slot| Some((slot, self.read(slot, &raw)?));
        let Some((slot, bytes)) = slots.into_iter().find_map(read) else {
            return Err(unverified(path, &raw));
        };
        self.with_chosen(path, slot, Some(bytes)).assemble(self)
    }

    /// The files that [`Self::read_file`] uses, from what is known of them.
    fn inspect_file(&self, path: &Path) -> Result<Vec<PathBuf>, ChipFirmwareError> {
        let unreadable = |error: io::Error| unreadable(path, &error);
        let size = images::size(path).map_err(unreadable)?;
        for slot in self.slots_of(path, size)? {
            let answer = images::fact(path, &self.question(slot), |raw| self.answer(slot, raw));
            if answer.map_err(unreadable)? == HOLDS {
                return self.with_chosen(path, slot, None).files_of(self);
            }
        }
        Err(ChipFirmwareError::Unverified {
            file: images::label(path),
            sha1: images::identify(path).map_err(unreadable)?.sha1_hex(),
        })
    }

    /// The images of the folder of `path`, after the one in that file.
    fn with_chosen(&self, path: &Path, slot: Slot, bytes: Option<Vec<u8>>) -> ChipFolder {
        let folder = path
            .ancestors()
            .skip(1)
            .find(|folder| folder.is_dir())
            .filter(|_| slot != Slot::Whole);
        let mut scan = folder.map_or_else(ChipFolder::default, |folder| {
            ChipFolder::scan_recipes(folder, &[*self])
        });
        let chosen = Found {
            key: self.chip.key(),
            slot,
            path: path.to_owned(),
            bytes,
        };
        scan.found.insert(0, chosen);
        scan
    }

    fn read_raw(&self, path: &Path) -> Result<(Vec<u8>, u64), ChipFirmwareError> {
        let sizes = self.slots().iter().flat_map(|&slot| self.sizes(slot));
        let limit = sizes.max().unwrap_or_default() as u64;
        images::read(path, limit).map_err(|error| unreadable(path, &error))
    }
}

/// The verified images of one chip, ready to boot with.
///
/// Boot checks the bytes against `expected` again. The lookup of this module
/// gives the canonical digests only; a test may give those of an image it made.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChipFirmware {
    Cx4 {
        expected: Cx4FirmwareSpec,
        data: Vec<u8>,
    },
    /// Both images in packed little-endian words.
    Nec {
        chip: NecChip,
        expected: NecFirmwarePair,
        program: Vec<u8>,
        data: Vec<u8>,
    },
}

impl ChipFirmware {
    /// Name and SHA-256 of each image.
    #[must_use]
    pub fn digests(&self) -> Vec<(String, [u8; 32])> {
        match self {
            Self::Cx4 { expected, .. } => vec![("Capcom Cx4 data ROM".into(), expected.sha256)],
            Self::Nec { chip, expected, .. } => vec![
                (
                    format!("{} program ROM", chip.name()),
                    expected.program_sha256,
                ),
                (format!("{} data ROM", chip.name()), expected.data_sha256),
            ],
        }
    }
}

/// Images and the files they came from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundChip {
    pub firmware: ChipFirmware,
    pub files: Vec<PathBuf>,
}

/// Why a chip has no usable firmware.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChipFirmwareError {
    Missing {
        chip: ChipRom,
        /// The files that would complete it.
        files: String,
    },
    WrongSize {
        file: String,
        expected: usize,
        actual: u64,
    },
    Unverified {
        file: String,
        sha1: String,
    },
    Unreadable {
        file: String,
        message: String,
    },
}

impl fmt::Display for ChipFirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { chip, files } => write!(
                f,
                "{} firmware is missing. Put {files} in the BIOS folder.",
                chip.name(),
            ),
            Self::WrongSize {
                file,
                expected,
                actual,
            } => write!(
                f,
                "{file} has the wrong size: expected {expected} bytes, found {actual} bytes."
            ),
            Self::Unverified { file, sha1 } => {
                write!(f, "{file} is not a verified dump (SHA-1 {sha1}).")
            }
            Self::Unreadable { file, message } => write!(f, "Could not read {file}: {message}"),
        }
    }
}

impl std::error::Error for ChipFirmwareError {}

fn unreadable(path: &Path, error: &io::Error) -> ChipFirmwareError {
    ChipFirmwareError::Unreadable {
        file: images::label(path),
        message: error.to_string(),
    }
}

fn unverified(path: &Path, bytes: &[u8]) -> ChipFirmwareError {
    ChipFirmwareError::Unverified {
        file: images::label(path),
        sha1: format!("{:x}", Sha1::digest(bytes)),
    }
}

/// A verified file.
#[derive(Debug)]
struct Found {
    key: &'static str,
    slot: Slot,
    path: PathBuf,
    /// The images, when they were read already.
    bytes: Option<Vec<u8>>,
}

/// The chip images of one folder. It has their paths: [`Self::firmware`]
/// reads and verifies those it uses.
#[derive(Debug, Default)]
pub struct ChipFolder {
    found: Vec<Found>,
    refused: Vec<(&'static str, Slot, ChipFirmwareError)>,
}

impl ChipFolder {
    /// Find the images of every chip. A folder that cannot be opened
    /// has none.
    #[must_use]
    pub fn scan(folder: &Path) -> Self {
        Self::scan_recipes(folder, &ChipRom::ALL.map(Recipe::of))
    }

    fn scan_recipes(folder: &Path, recipes: &[Recipe]) -> Self {
        let mut scan = Self::default();
        let slots = || {
            recipes
                .iter()
                .flat_map(|recipe| recipe.slots().iter().map(move |&slot| (recipe, slot)))
        };
        let wanted = |size| slots().any(|(recipe, slot)| recipe.fits(slot, size));
        let _ = images::visit(folder, wanted, |image| {
            for (recipe, slot) in slots() {
                if !recipe.fits(slot, image.identity.size) {
                    continue;
                }
                let key = recipe.chip.key();
                let answer = image.fact(&recipe.question(slot), |raw| recipe.answer(slot, raw));
                let Some(answer) = answer else { continue };
                if answer == HOLDS {
                    scan.found.push(Found {
                        key,
                        slot,
                        path: image.path.to_owned(),
                        bytes: None,
                    });
                } else if image.path.file_name() == Some(OsStr::new(&recipe.name(slot))) {
                    let error = ChipFirmwareError::Unverified {
                        file: images::label(image.path),
                        sha1: image.identity.sha1_hex(),
                    };
                    scan.refused.push((key, slot, error));
                }
            }
        });
        for (recipe, slot) in slots() {
            let name = recipe.name(slot);
            if let Ok(file) = fs::metadata(folder.join(&name))
                && file.is_file()
                && !recipe.fits(slot, file.len())
            {
                let error = ChipFirmwareError::WrongSize {
                    file: name,
                    expected: recipe.sizes(slot)[0],
                    actual: file.len(),
                };
                scan.refused.push((recipe.chip.key(), slot, error));
            }
        }
        scan
    }

    /// The files with the images of `recipe`, the program first. A file that
    /// has the name of an image and is not it is the reason when no other file
    /// is that image.
    fn pick(&self, recipe: &Recipe) -> Result<Vec<&Found>, ChipFirmwareError> {
        let key = recipe.chip.key();
        let image = |slot| {
            self.found
                .iter()
                .find(|found| found.key == key && found.slot == slot)
        };
        if let Some(whole) = image(Slot::Whole) {
            return Ok(vec![whole]);
        }
        let halves = (image(Slot::Program), image(Slot::Data));
        if let (Some(program), Some(data)) = halves {
            return Ok(vec![program, data]);
        }
        for &slot in recipe.slots() {
            let refused = self
                .refused
                .iter()
                .find(|(of, at, _)| *of == key && *at == slot);
            if image(slot).is_none()
                && let Some((_, _, error)) = refused
            {
                return Err(error.clone());
            }
        }
        Err(recipe.missing(match halves {
            (Some(_), None) => recipe.file(Slot::Data),
            (None, Some(_)) => recipe.file(Slot::Program),
            _ => recipe.files(),
        }))
    }

    fn files_of(&self, recipe: &Recipe) -> Result<Vec<PathBuf>, ChipFirmwareError> {
        let files = self.pick(recipe)?;
        Ok(files.into_iter().map(|found| found.path.clone()).collect())
    }

    /// Read the firmware of `recipe` and verify it.
    fn assemble(&self, recipe: &Recipe) -> Result<FoundChip, ChipFirmwareError> {
        let mut images = Vec::new();
        for found in self.pick(recipe)? {
            if let Some(bytes) = &found.bytes {
                images.extend_from_slice(bytes);
            } else {
                let (raw, _) = recipe.read_raw(&found.path)?;
                let read = recipe.read(found.slot, &raw);
                images.extend(read.ok_or_else(|| unverified(&found.path, &raw))?);
            }
        }
        Ok(recipe.found(images, self.files_of(recipe)?))
    }

    /// The files with the images of `chip`, without reading them again.
    ///
    /// # Errors
    /// As [`Self::firmware`].
    pub fn files(&self, chip: ChipRom) -> Result<Vec<PathBuf>, ChipFirmwareError> {
        self.files_of(&Recipe::of(chip))
    }

    /// The firmware of `chip`.
    ///
    /// # Errors
    /// Reports a missing image, or the file that has its name and is another.
    pub fn firmware(&self, chip: ChipRom) -> Result<FoundChip, ChipFirmwareError> {
        self.assemble(&Recipe::of(chip))
    }
}

/// Read the file that the player chose for `chip`. When it holds one image of
/// two, the other comes from the same folder.
///
/// # Errors
/// Reports an unreadable file, one that is not the image, or the image that
/// the file does not have.
pub fn read_chip(chip: ChipRom, path: &Path) -> Result<FoundChip, ChipFirmwareError> {
    Recipe::of(chip).read_file(path)
}

/// The files that [`read_chip`] uses, without reading those that are known.
///
/// # Errors
/// As [`read_chip`].
pub fn inspect_chip(chip: ChipRom, path: &Path) -> Result<Vec<PathBuf>, ChipFirmwareError> {
    Recipe::of(chip).inspect_file(path)
}

/// The firmware of `chip`: the file the player chose, else the images of
/// `folder`.
///
/// # Errors
/// Reports a missing or wrong image by its file name.
pub fn resolve_chip(
    chip: ChipRom,
    chosen: Option<&Path>,
    folder: Option<&Path>,
) -> Result<FoundChip, ChipFirmwareError> {
    match (chosen, folder) {
        // The other half of a chip can be in any file beside the chosen one.
        (Some(path), _) => local_first(|| read_chip(chip, path), Result::is_ok),
        (None, Some(folder)) => local_first(
            || ChipFolder::scan_recipes(folder, &[Recipe::of(chip)]).firmware(chip),
            Result::is_ok,
        ),
        (None, None) => ChipFolder::default().firmware(chip),
    }
}

/// Whether an image of a chip can be in a file of `size` bytes.
#[must_use]
pub fn is_stored(size: u64) -> bool {
    ChipRom::ALL.into_iter().map(Recipe::of).any(|recipe| {
        let mut slots = recipe.slots().iter();
        slots.any(|&slot| recipe.fits(slot, size))
    })
}

/// Every form in which `file` can be read as images of a chip, each image on
/// its own and in canonical word order. The caller knows the digest of the one
/// it wants.
#[must_use]
pub fn stored_images(file: &[u8]) -> Vec<Vec<u8>> {
    images_in(file, &ChipRom::ALL.map(Recipe::of))
}

fn images_in(file: &[u8], recipes: &[Recipe]) -> Vec<Vec<u8>> {
    recipes
        .iter()
        .flat_map(|recipe| recipe.slots().iter().map(move |&slot| (recipe, slot)))
        .filter(|(recipe, slot)| recipe.fits(*slot, file.len() as u64))
        .filter_map(|(recipe, slot)| {
            let mut first = recipe.read(slot, file)?;
            let second = match (&recipe.images, slot) {
                (Images::Nec(pair), Slot::Whole) => Some(first.split_off(pair.program_bytes)),
                _ => None,
            };
            Some([Some(first), second])
        })
        .flatten()
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DSP1B: ChipRom = ChipRom::Nec(NecChip::Dsp1b);
    const PROGRAM: [u8; 6] = [1, 2, 3, 4, 5, 6];
    const PROGRAM_BE: [u8; 6] = [3, 2, 1, 6, 5, 4];
    const PROGRAM_PADDED: [u8; 8] = [3, 2, 1, 0xff, 6, 5, 4, 0xff];
    const DATA: [u8; 4] = [7, 8, 9, 10];
    const DATA_BE: [u8; 4] = [8, 7, 10, 9];

    /// A chip whose images this test made.
    fn made_up_nec() -> Recipe {
        Recipe {
            chip: DSP1B,
            images: Images::Nec(NecFirmwarePair {
                program_bytes: PROGRAM.len(),
                data_bytes: DATA.len(),
                program_sha1: Sha1::digest(PROGRAM).into(),
                program_sha256: Sha256::digest(PROGRAM).into(),
                data_sha1: Sha1::digest(DATA).into(),
                data_sha256: Sha256::digest(DATA).into(),
                ..*NecChip::Dsp1b.canonical_pair()
            }),
        }
    }

    fn images_of(found: &FoundChip) -> (&[u8], &[u8]) {
        let ChipFirmware::Nec { program, data, .. } = &found.firmware else {
            panic!("{found:?}");
        };
        (program, data)
    }

    #[test]
    fn a_missing_chip_image_is_asked_for_by_file_name() {
        let folder = tempfile::tempdir().unwrap();
        for folder in [Some(folder.path()), None] {
            let error = resolve_chip(ChipRom::Cx4, None, folder).unwrap_err();
            assert_eq!(
                error.to_string(),
                "Capcom Cx4 firmware is missing. Put cx4.data.rom (3,072 bytes) in the BIOS folder."
            );
            let error = resolve_chip(DSP1B, None, folder).unwrap_err();
            assert_eq!(
                error.to_string(),
                "DSP-1B firmware is missing. Put dsp1b.rom (8,192 bytes), or dsp1b.program.rom (6,144 bytes) and dsp1b.data.rom (2,048 bytes) in the BIOS folder."
            );
        }
        assert_eq!(
            ChipRom::Nec(NecChip::St010).files(),
            "st010.rom (53,248 bytes), or st010.program.rom (49,152 bytes) and st010.data.rom (4,096 bytes)"
        );
    }

    #[test]
    fn a_wrong_chip_image_is_refused_by_its_file_name() {
        let folder = tempfile::tempdir().unwrap();
        for (chip, name, size) in [
            (ChipRom::Cx4, "cx4.data.rom", 3072),
            (DSP1B, "dsp1b.rom", 8192),
        ] {
            let path = folder.path().join(name);
            fs::write(&path, [0; 100]).unwrap();
            for chosen in [None, Some(path.as_path())] {
                let error = resolve_chip(chip, chosen, Some(folder.path())).unwrap_err();
                assert_eq!(
                    error.to_string(),
                    format!("{name} has the wrong size: expected {size} bytes, found 100 bytes.")
                );
            }

            fs::write(&path, vec![0; size]).unwrap();
            for chosen in [None, Some(path.as_path())] {
                let error = resolve_chip(chip, chosen, Some(folder.path())).unwrap_err();
                assert!(matches!(error, ChipFirmwareError::Unverified { .. }));
                assert!(error.to_string().starts_with(&format!("{name} is not")));
            }
        }

        let absent = folder.path().join("absent.bin");
        let error = resolve_chip(ChipRom::Cx4, Some(&absent), None).unwrap_err();
        assert!(matches!(error, ChipFirmwareError::Unreadable { .. }));
    }

    #[test]
    fn an_image_is_found_by_its_digests_under_any_name() {
        let bytes: Vec<u8> = (0..=255).cycle().take(3072).collect();
        let recipe = Recipe {
            chip: ChipRom::Cx4,
            images: Images::Cx4(Cx4FirmwareSpec {
                sha1: Sha1::digest(&bytes).into(),
                sha256: Sha256::digest(&bytes).into(),
                ..CANONICAL_CX4_DATA
            }),
        };
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("a.bin"), &bytes).unwrap();
        // The bad dump under the expected name does not hide the good one.
        fs::write(folder.path().join("cx4.data.rom"), [0; 3072]).unwrap();
        let scan = ChipFolder::scan_recipes(folder.path(), &[recipe]);
        let found = scan.assemble(&recipe).unwrap();
        assert_eq!(found.files, [folder.path().join("a.bin")]);
        assert!(matches!(found.firmware, ChipFirmware::Cx4 { data, .. } if data == bytes));

        fs::remove_file(folder.path().join("a.bin")).unwrap();
        let scan = ChipFolder::scan_recipes(folder.path(), &[recipe]);
        assert!(matches!(
            scan.assemble(&recipe),
            Err(ChipFirmwareError::Unverified { .. })
        ));
    }

    #[test]
    fn a_dsp_is_read_from_one_file_or_two_in_either_word_order() {
        let recipe = made_up_nec();
        for program in [&PROGRAM[..], &PROGRAM_BE, &PROGRAM_PADDED] {
            for data in [DATA, DATA_BE] {
                let whole = [program, &data].concat();
                for files in [vec![whole.as_slice()], vec![program, &data]] {
                    let folder = tempfile::tempdir().unwrap();
                    let paths: Vec<_> = (0..files.len())
                        .map(|index| folder.path().join(format!("{index}.bin")))
                        .collect();
                    for (path, bytes) in paths.iter().zip(&files) {
                        fs::write(path, bytes).unwrap();
                    }
                    let scan = ChipFolder::scan_recipes(folder.path(), &[recipe]);
                    let found = scan.assemble(&recipe).unwrap();
                    assert_eq!(images_of(&found), (&PROGRAM[..], &DATA[..]));
                    assert_eq!(found.files, paths);
                    // Choosing either file finds the other.
                    for path in &paths {
                        assert_eq!(recipe.inspect_file(path).unwrap(), found.files);
                        assert_eq!(recipe.read_file(path).unwrap(), found);
                    }
                }
            }
        }
    }

    #[test]
    fn each_image_of_a_file_is_given_in_canonical_order() {
        let recipes = [made_up_nec()];
        let whole = [&PROGRAM_PADDED[..], &DATA_BE].concat();
        assert_eq!(images_in(&whole, &recipes), [&PROGRAM[..], &DATA[..]]);
        assert_eq!(images_in(&PROGRAM_BE, &recipes), [PROGRAM]);
        assert_eq!(images_in(&DATA, &recipes), [DATA]);
        assert!(images_in(&[0; 4], &recipes).is_empty());

        assert!(stored_images(&[0; 8192]).is_empty());
        assert!(is_stored(3072) && is_stored(8192) && is_stored(53_248));
        assert!(!is_stored(100));
    }

    #[test]
    fn half_of_a_dsp_asks_for_the_other_half() {
        let recipe = made_up_nec();
        for (name, bytes, missing) in [
            ("a.bin", &PROGRAM[..], "Put dsp1b.data.rom (4 bytes) in"),
            ("b.bin", &DATA[..], "Put dsp1b.program.rom (6 bytes) in"),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join(name);
            fs::write(&path, bytes).unwrap();
            let scan = ChipFolder::scan_recipes(folder.path(), &[recipe]);
            for error in [
                scan.assemble(&recipe).unwrap_err(),
                recipe.inspect_file(&path).unwrap_err(),
                recipe.read_file(&path).unwrap_err(),
            ] {
                assert!(error.to_string().contains(missing), "{error}");
            }
        }
    }

    #[test]
    fn each_chip_has_its_own_key_and_names() {
        for (index, chip) in ChipRom::ALL.into_iter().enumerate() {
            assert_eq!(ChipRom::from_key(chip.key()), Some(chip));
            for other in &ChipRom::ALL[..index] {
                assert_ne!(chip.name(), other.name());
                assert_ne!(chip.label(), other.label());
                assert_ne!(chip.files(), other.files());
            }
        }
        assert_eq!(ChipRom::from_key("snes-smp-ipl"), None);
    }
}
