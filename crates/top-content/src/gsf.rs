// SPDX-License-Identifier: MPL-2.0
//! GSF / miniGSF soundtracks: the Game Boy Advance variant of the PSF container.
//!
//! # Overview
//!
//! A GSF file carries an excerpt of a GBA program that plays one or more
//! songs. A miniGSF is a few bytes (usually a song number) laid over a shared
//! `.gsflib`. This module parses the container, resolves the library chain
//! into one program image and reads the tags. It runs nothing: the headless
//! player is `top-runtime`'s `audio::gba_gsf`.
//!
//! # Container map (little-endian)
//!
//! ```text
//! +0   "PSF"            signature
//! +3   u8               version: $22 for GSF
//! +4   u32 R            reserved area size
//! +8   u32 N            compressed program size
//! +12  u32              CRC-32 of the N compressed bytes
//! +16  R bytes          reserved area (unused by GSF)
//!      N bytes          zlib stream: the program section
//!      "[TAG]" text     optional tags, to the end of the file
//! ```
//!
//! The decompressed GSF program section is `u32 entry`, `u32 offset`,
//! `u32 size`, then `size` bytes to place at `offset`.
//!
//! # Behaviour and quirks
//!
//! 1. The CRC covers the compressed program only. A mismatch rejects the
//!    file. \[1\]
//! 2. Tags are `name=value` lines. Bytes `01`..`20` are whitespace and are
//!    trimmed around names and values, names are ASCII case-insensitive, and a
//!    repeated name continues the value on a new line. Text that is not UTF-8
//!    is read as Latin-1. \[1\]
//! 3. `length` and `fade` are `[[hours:]minutes:]seconds[.decimal]`, with a
//!    comma accepted for the point. Only the opened file's tags count, not its
//!    libraries'. `volume` is not applied. \[1\]
//! 4. Load order: `_lib` (recursively), then this file's program over it,
//!    then `_lib2`, `_lib3`, ... up to the first gap. The entry point of the
//!    `_lib` chain wins over the file's own. \[1\]
//! 5. `entry` selects the image: region `02` is a multiboot program in EWRAM,
//!    regions `08`..`0D` are a cartridge. A section offset is an address in
//!    the same region, or a bare offset into the image (region `00`), so ROM
//!    mirrors fold to 32 MiB and EWRAM mirrors to 256 KiB. \[2\]
//!    The player uses the entry word only to choose the image: it starts at
//!    the direct-boot address (`08000000`, or `020000C0` for multiboot), so a
//!    program that needs another start address is not supported.
//! 6. Library names are relative to the including file. Absolute names, drive
//!    letters and `..` are refused, and the loader never leaves the opened
//!    file's folder, through links either. Recursion stops at
//!    [`MAX_LIB_DEPTH`], a cycle is an error, and the number of files and the
//!    total decompressed bytes are bounded. These limits are this project's,
//!    except for the depth of 10 suggested by \[1\].
//!
//! # Known unknowns
//!
//! The M-GBA unknown block is full, so these have no U-id.
//!
//! - No published prose specification of the GSF program section or its
//!   offset addressing was reachable. The layout and note 5 are the common
//!   convention of GSF rips and are unverified against a reference.
//! - Whether rips depend on an offset mask other than the region's mirror.
//!
//! # References
//!
//! 1. Neill Corlett, PSF specification v1.4 (the generic container, tags and
//!    library rules), [mirror](https://gist.github.com/SaxxonPike/a0b47f8579aad703b842001b24d40c00).
//! 2. [Portable Sound Format](https://en.wikipedia.org/wiki/Portable_Sound_Format)
//!    (GSF as the GBA member of the family; no layout detail).

use std::{
    collections::BTreeMap,
    fmt, fs,
    io::{self, Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
};

use flate2::read::ZlibDecoder;

/// Version byte of a GSF container.
pub const GSF_VERSION: u8 = 0x22;
/// Largest `.gsf`, `.minigsf` or `.gsflib` file accepted.
pub const MAX_GSF_FILE_BYTES: u64 = 40 * 1024 * 1024;
/// Largest cartridge image a library chain may describe.
pub const MAX_CARTRIDGE_BYTES: usize = 32 * 1024 * 1024;
/// Largest multiboot image.
pub const MAX_MULTIBOOT_BYTES: usize = 256 * 1024;
/// Smallest multiboot image: the header and the RAM entry point.
const MIN_MULTIBOOT_BYTES: usize = 0xc8;
/// Deepest library chain, counting the opened file.
pub const MAX_LIB_DEPTH: usize = 10;
/// Most files one load may read.
const MAX_FILES: usize = 32;
/// Most program bytes one load may decompress, across all its files.
const MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;
/// Most tag bytes read from one file.
const MAX_TAG_BYTES: u64 = 50_000;
/// Longest accepted `length` or `fade`.
const MAX_DURATION_MS: u64 = 60 * 60 * 1000;
const HEADER_LEN: usize = 16;
const SECTION_HEADER_LEN: usize = 12;
const TAG_MARKER: &[u8; 5] = b"[TAG]";

/// Why a GSF file or its library chain was refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GsfError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion(u8),
    CrcMismatch,
    Decompress,
    TooLarge,
    InvalidEntry(u32),
    InvalidOffset(u32),
    EmptyProgram,
    UnsafeLibraryName(String),
    LibraryCycle(String),
    TooManyLibraries,
    Library { name: String, detail: String },
    Io(String),
}

impl fmt::Display for GsfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("truncated GSF file"),
            Self::InvalidMagic => f.write_str("not a PSF file"),
            Self::UnsupportedVersion(v) => write!(f, "PSF version ${v:02X} is not GSF"),
            Self::CrcMismatch => f.write_str("GSF program checksum mismatch"),
            Self::Decompress => f.write_str("GSF program does not decompress"),
            Self::TooLarge => f.write_str("GSF data exceeds the size limit"),
            Self::InvalidEntry(a) => write!(f, "invalid GSF entry point ${a:08X}"),
            Self::InvalidOffset(a) => write!(f, "invalid GSF load address ${a:08X}"),
            Self::EmptyProgram => f.write_str("GSF file carries no program"),
            Self::UnsafeLibraryName(name) => write!(f, "unsafe GSF library name {name:?}"),
            Self::LibraryCycle(name) => write!(f, "GSF library {name:?} includes itself"),
            Self::TooManyLibraries => f.write_str("too many GSF libraries"),
            Self::Library { name, detail } => write!(f, "GSF library {name:?}: {detail}"),
            Self::Io(detail) => write!(f, "could not read GSF file: {detail}"),
        }
    }
}

impl std::error::Error for GsfError {}

/// Tags of one file, keyed by lowercase name.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GsfTags(BTreeMap<String, String>);

impl GsfTags {
    /// Parse the text that follows the `[TAG]` marker.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        let text = std::str::from_utf8(bytes).map_or_else(
            |_| bytes.iter().map(|&b| char::from(b)).collect::<String>(),
            str::to_owned,
        );
        let blank = |c: char| c <= ' ';
        let mut tags = BTreeMap::<String, String>::new();
        for line in text.split('\n') {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let name = name.trim_matches(blank).to_ascii_lowercase();
            if name.is_empty() {
                continue;
            }
            let value = value.trim_matches(blank);
            tags.entry(name)
                .and_modify(|old| {
                    old.push('\n');
                    old.push_str(value);
                })
                .or_insert_with(|| value.to_owned());
        }
        Self(tags)
    }

    /// A non-empty tag value.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    /// The `length` tag in milliseconds.
    #[must_use]
    pub fn length_ms(&self) -> Option<u32> {
        self.get("length").and_then(parse_duration_ms)
    }

    /// The `fade` tag in milliseconds.
    #[must_use]
    pub fn fade_ms(&self) -> Option<u32> {
        self.get("fade").and_then(parse_duration_ms)
    }
}

/// `[[hours:]minutes:]seconds[.decimal]`, capped at one hour.
#[must_use]
pub fn parse_duration_ms(text: &str) -> Option<u32> {
    let mut parts = text.trim().rsplit(':');
    let seconds = parts.next()?;
    let (whole, fraction) = seconds.split_once(['.', ',']).unwrap_or((seconds, ""));
    let number = |digits: &str| -> Option<u64> {
        if digits.is_empty() {
            Some(0)
        } else if digits.bytes().all(|b| b.is_ascii_digit()) {
            digits.parse().ok()
        } else {
            None
        }
    };
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let millis = if fraction.bytes().all(|b| b.is_ascii_digit()) {
        fraction
            .bytes()
            .chain(std::iter::repeat(b'0'))
            .take(3)
            .fold(0u64, |ms, b| ms * 10 + u64::from(b - b'0'))
    } else {
        return None;
    };
    let mut total = number(whole)?.checked_mul(1000)?.checked_add(millis)?;
    for scale in [60_000u64, 3_600_000] {
        let Some(part) = parts.next() else { break };
        total = total.checked_add(number(part)?.checked_mul(scale)?)?;
    }
    if parts.next().is_some() {
        return None;
    }
    u32::try_from(total.min(MAX_DURATION_MS)).ok()
}

/// Where a GSF program runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GsfTarget {
    Cartridge,
    Multiboot,
}

/// A resolved library chain: the program image and the opened file's tags.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GsfImage {
    pub target: GsfTarget,
    pub rom: Vec<u8>,
    pub tags: GsfTags,
}

struct Psf {
    program: Vec<u8>,
    tags: GsfTags,
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    let mut raw = [0; 4];
    raw.copy_from_slice(&bytes[offset..offset + 4]);
    u32::from_le_bytes(raw)
}

fn check_header(header: &[u8]) -> Result<(), GsfError> {
    if header.len() < HEADER_LEN {
        return Err(GsfError::Truncated);
    }
    if &header[..3] != b"PSF" {
        return Err(GsfError::InvalidMagic);
    }
    if header[3] != GSF_VERSION {
        return Err(GsfError::UnsupportedVersion(header[3]));
    }
    Ok(())
}

fn tags_after_marker(tail: &[u8]) -> GsfTags {
    tail.strip_prefix(TAG_MARKER)
        .map_or_else(GsfTags::default, |text| {
            let limit = usize::try_from(MAX_TAG_BYTES).unwrap_or(usize::MAX);
            GsfTags::parse(&text[..text.len().min(limit)])
        })
}

fn parse_psf(bytes: &[u8], budget: usize) -> Result<Psf, GsfError> {
    check_header(bytes)?;
    let reserved = usize::try_from(word(bytes, 4)).map_err(|_| GsfError::Truncated)?;
    let compressed = usize::try_from(word(bytes, 8)).map_err(|_| GsfError::Truncated)?;
    let start = HEADER_LEN
        .checked_add(reserved)
        .ok_or(GsfError::Truncated)?;
    let end = start.checked_add(compressed).ok_or(GsfError::Truncated)?;
    let packed = bytes.get(start..end).ok_or(GsfError::Truncated)?;
    let mut program = Vec::new();
    if !packed.is_empty() {
        if crc32fast::hash(packed) != word(bytes, 12) {
            return Err(GsfError::CrcMismatch);
        }
        let limit = budget.min(MAX_CARTRIDGE_BYTES + SECTION_HEADER_LEN);
        ZlibDecoder::new(packed)
            .take(limit as u64 + 1)
            .read_to_end(&mut program)
            .map_err(|_| GsfError::Decompress)?;
        if program.len() > limit {
            return Err(GsfError::TooLarge);
        }
    }
    Ok(Psf {
        program,
        tags: tags_after_marker(&bytes[end..]),
    })
}

/// Normalize a library name against the including file's folder, both relative
/// to the root and `/`-separated.
fn library_path(base: &str, name: &str) -> Result<String, GsfError> {
    let unsafe_name = || GsfError::UnsafeLibraryName(name.to_owned());
    let slashed = name.replace('\\', "/");
    if slashed.starts_with('/') || slashed.contains(':') || slashed.contains('\0') {
        return Err(unsafe_name());
    }
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    let mut named = false;
    for part in slashed.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(unsafe_name()),
            _ => {
                parts.push(part);
                named = true;
            }
        }
    }
    if !named {
        return Err(unsafe_name());
    }
    Ok(parts.join("/"))
}

struct Section {
    offset: u32,
    program: Vec<u8>,
}

struct Chain<'a> {
    read: &'a mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    open: Vec<String>,
    files: usize,
    bytes: usize,
    sections: Vec<Section>,
}

impl Chain<'_> {
    /// Append the sections of `psf` and its libraries in load order and
    /// return the chain's entry point.
    fn load(&mut self, psf: Psf, folder: &str) -> Result<Option<u32>, GsfError> {
        let mut entry = None;
        if let Some(name) = psf.tags.get("_lib") {
            entry = self.library(folder, name)?;
        }
        if !psf.program.is_empty() {
            if psf.program.len() < SECTION_HEADER_LEN {
                return Err(GsfError::Truncated);
            }
            entry = entry.or(Some(word(&psf.program, 0)));
            let offset = word(&psf.program, 4);
            let size = usize::try_from(word(&psf.program, 8)).map_err(|_| GsfError::Truncated)?;
            let mut program = psf.program;
            program.drain(..SECTION_HEADER_LEN);
            if size > program.len() {
                return Err(GsfError::Truncated);
            }
            program.truncate(size);
            self.sections.push(Section { offset, program });
        }
        for number in 2..=MAX_FILES {
            let Some(name) = psf.tags.get(&format!("_lib{number}")) else {
                break;
            };
            let other = self.library(folder, name)?;
            entry = entry.or(other);
        }
        Ok(entry)
    }

    fn library(&mut self, folder: &str, name: &str) -> Result<Option<u32>, GsfError> {
        let path = library_path(folder, name)?;
        if self
            .open
            .iter()
            .any(|open| open.eq_ignore_ascii_case(&path))
        {
            return Err(GsfError::LibraryCycle(path));
        }
        if self.open.len() >= MAX_LIB_DEPTH || self.files >= MAX_FILES {
            return Err(GsfError::TooManyLibraries);
        }
        let bytes = (self.read)(&path).map_err(|detail| GsfError::Library {
            name: path.clone(),
            detail,
        })?;
        let psf = self.admit(&bytes)?;
        let inner = path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
        self.open.push(path);
        let entry = self.load(psf, &inner);
        self.open.pop();
        entry
    }

    fn admit(&mut self, bytes: &[u8]) -> Result<Psf, GsfError> {
        let psf = parse_psf(bytes, MAX_TOTAL_BYTES - self.bytes)?;
        self.files += 1;
        self.bytes += psf.program.len();
        Ok(psf)
    }
}

fn assemble(entry: u32, sections: &[Section]) -> Result<(GsfTarget, Vec<u8>), GsfError> {
    let (target, mask, limit) = match entry >> 24 {
        0x02 => (GsfTarget::Multiboot, 0x0003_ffff, MAX_MULTIBOOT_BYTES),
        0x08..=0x0d => (GsfTarget::Cartridge, 0x01ff_ffff, MAX_CARTRIDGE_BYTES),
        _ => return Err(GsfError::InvalidEntry(entry)),
    };
    let mut rom = Vec::new();
    for section in sections {
        let region = section.offset >> 24;
        let admitted = region == 0
            || match target {
                GsfTarget::Multiboot => region == 0x02,
                GsfTarget::Cartridge => (0x08..=0x0d).contains(&region),
            };
        if !admitted {
            return Err(GsfError::InvalidOffset(section.offset));
        }
        let at = (section.offset & mask) as usize;
        let end = at
            .checked_add(section.program.len())
            .filter(|&end| end <= limit)
            .ok_or(GsfError::TooLarge)?;
        if rom.len() < end {
            rom.resize(end, 0);
        }
        rom[at..end].copy_from_slice(&section.program);
    }
    if rom.is_empty() {
        return Err(GsfError::EmptyProgram);
    }
    if target == GsfTarget::Multiboot {
        rom.resize(rom.len().max(MIN_MULTIBOOT_BYTES).next_multiple_of(4), 0);
    }
    Ok((target, rom))
}

/// Resolve `bytes` into a program image. `read` supplies a library by its
/// normalized `/`-separated path below the opened file's folder or archive
/// root; it is never asked for a path that climbs out of it.
///
/// # Errors
/// Rejects malformed containers, unsafe or cyclic library chains, programs
/// outside the GBA address space and anything over the size limits.
pub fn load_gsf(
    bytes: &[u8],
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<GsfImage, GsfError> {
    let mut chain = Chain {
        read,
        open: vec![String::new()],
        files: 0,
        bytes: 0,
        sections: Vec::new(),
    };
    let psf = chain.admit(bytes)?;
    let tags = psf.tags.clone();
    let entry = chain.load(psf, "")?.ok_or(GsfError::EmptyProgram)?;
    let (target, rom) = assemble(entry, &chain.sections)?;
    Ok(GsfImage { target, rom, tags })
}

fn open_regular(path: &Path) -> io::Result<(fs::File, u64)> {
    // Check before opening so a FIFO cannot block the caller.
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    Ok((file, len))
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, GsfError> {
    let io = |error: io::Error| GsfError::Io(error.to_string());
    let (file, len) = open_regular(path).map_err(io)?;
    if len > MAX_GSF_FILE_BYTES {
        return Err(GsfError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_GSF_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() as u64 > MAX_GSF_FILE_BYTES {
        return Err(GsfError::TooLarge);
    }
    Ok(bytes)
}

/// The library file `name` below `root`, refusing links that lead outside it.
fn confined(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = root
        .join(name)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if path.starts_with(root) {
        Ok(path)
    } else {
        Err("leads outside the soundtrack folder".into())
    }
}

/// Load a `.gsf` or `.minigsf` file with libraries from its own folder.
///
/// # Errors
/// As [`load_gsf`], plus filesystem failures.
pub fn load_gsf_file(path: &Path) -> Result<GsfImage, GsfError> {
    let bytes = read_bounded(path)?;
    let folder = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let root = folder
        .canonicalize()
        .map_err(|error| GsfError::Io(error.to_string()))?;
    load_gsf(&bytes, &mut |name| {
        let path = confined(&root, name)?;
        read_bounded(&path).map_err(|error| error.to_string())
    })
}

/// Read only the tags of a GSF file, without decompressing or following
/// libraries.
///
/// # Errors
/// Rejects files that are not GSF containers, and filesystem failures.
pub fn read_gsf_tags(path: &Path) -> Result<GsfTags, GsfError> {
    let io = |error: io::Error| GsfError::Io(error.to_string());
    let (mut file, len) = open_regular(path).map_err(io)?;
    if len > MAX_GSF_FILE_BYTES {
        return Err(GsfError::TooLarge);
    }
    let mut header = [0; HEADER_LEN];
    file.read_exact(&mut header)
        .map_err(|_| GsfError::Truncated)?;
    check_header(&header)?;
    let end = HEADER_LEN as u64 + u64::from(word(&header, 4)) + u64::from(word(&header, 8));
    if end > len {
        return Err(GsfError::Truncated);
    }
    file.seek(SeekFrom::Start(end)).map_err(io)?;
    let mut tail = Vec::new();
    file.take(MAX_TAG_BYTES + TAG_MARKER.len() as u64)
        .read_to_end(&mut tail)
        .map_err(io)?;
    Ok(tags_after_marker(&tail))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write as _;

    fn psf(entry: u32, offset: u32, data: &[u8], tags: &str) -> Vec<u8> {
        let mut section = Vec::new();
        for value in [entry, offset, u32::try_from(data.len()).unwrap()] {
            section.extend_from_slice(&value.to_le_bytes());
        }
        section.extend_from_slice(data);
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&section).unwrap();
        let packed = encoder.finish().unwrap();
        let mut out = b"PSF\x22".to_vec();
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&u32::try_from(packed.len()).unwrap().to_le_bytes());
        out.extend_from_slice(&crc32fast::hash(&packed).to_le_bytes());
        out.extend_from_slice(&packed);
        if !tags.is_empty() {
            out.extend_from_slice(TAG_MARKER);
            out.extend_from_slice(tags.as_bytes());
        }
        out
    }

    fn no_libs(name: &str) -> Result<Vec<u8>, String> {
        Err(format!("unexpected {name}"))
    }

    #[test]
    fn minigsf_overlays_its_library_and_later_libraries_overlay_it() {
        let base = psf(0x0800_0000, 0x0800_0000, &[1; 8], "length=9:00");
        let patch = psf(0x0800_00c0, 0x0800_0006, &[3, 3], "");
        let mini = psf(
            0x0200_0000,
            0x0800_0002,
            &[2, 2],
            "_lib=a.gsflib\n_lib2=b.gsflib\nlength=1:02.5\nfade=3",
        );
        let image = load_gsf(&mini, &mut |name| match name {
            "a.gsflib" => Ok(base.clone()),
            "b.gsflib" => Ok(patch.clone()),
            other => Err(other.to_owned()),
        })
        .unwrap();
        assert_eq!(image.target, GsfTarget::Cartridge);
        assert_eq!(image.rom, [1, 1, 2, 2, 1, 1, 3, 3]);
        assert_eq!(image.tags.length_ms(), Some(62_500));
        assert_eq!(image.tags.fade_ms(), Some(3_000));
    }

    #[test]
    fn multiboot_entry_pads_to_a_mountable_image() {
        let file = psf(0x0200_0000, 0x0200_0001, &[7], "");
        let image = load_gsf(&file, &mut no_libs).unwrap();
        assert_eq!(image.target, GsfTarget::Multiboot);
        assert_eq!(image.rom.len(), 0xc8);
        assert_eq!(&image.rom[..3], &[0, 7, 0]);
    }

    #[test]
    fn hostile_library_names_cycles_and_addresses_are_refused() {
        for name in ["../x.gsflib", "/etc/x", "C:\\x.gsflib", "a/../../x", "."] {
            let file = psf(0x0800_0000, 0, &[0], &format!("_lib={name}"));
            assert!(
                matches!(
                    load_gsf(&file, &mut no_libs),
                    Err(GsfError::UnsafeLibraryName(_))
                ),
                "{name}"
            );
        }
        let looping = psf(0x0800_0000, 0, &[0], "_lib=loop.gsflib");
        assert_eq!(
            load_gsf(&looping, &mut |_| Ok(looping.clone())),
            Err(GsfError::LibraryCycle("loop.gsflib".into()))
        );
        let mut depth = 0;
        let endless = load_gsf(&looping, &mut |_| {
            depth += 1;
            Ok(psf(0x0800_0000, 0, &[0], &format!("_lib=n{depth}.gsflib")))
        });
        assert_eq!(endless, Err(GsfError::TooManyLibraries));
        for (entry, offset) in [(0x0300_0000, 0), (0x0800_0000, 0x0300_0000)] {
            assert!(load_gsf(&psf(entry, offset, &[0], ""), &mut no_libs).is_err());
        }
        let past = psf(0x0800_0000, 0x09ff_ffff, &[0, 0], "");
        assert_eq!(load_gsf(&past, &mut no_libs), Err(GsfError::TooLarge));
    }

    #[test]
    fn damaged_containers_are_refused() {
        let good = psf(0x0800_0000, 0, &[1, 2, 3], "");
        assert_eq!(
            load_gsf(&good[..good.len() - 1], &mut no_libs),
            Err(GsfError::Truncated)
        );
        let mut crc = good.clone();
        crc[12] ^= 1;
        assert_eq!(load_gsf(&crc, &mut no_libs), Err(GsfError::CrcMismatch));
        let mut version = good.clone();
        version[3] = 1;
        assert_eq!(
            load_gsf(&version, &mut no_libs),
            Err(GsfError::UnsupportedVersion(1))
        );
    }

    #[test]
    fn tags_and_durations_follow_the_container_rules() {
        let tags = GsfTags::parse(b" Title =  Field \r\ncomment=a\ncomment=b\n\nbad line\n");
        assert_eq!(tags.get("title"), Some("Field"));
        assert_eq!(tags.get("comment"), Some("a\nb"));
        assert_eq!(
            GsfTags::parse(b"artist=Jos\xe9").get("artist"),
            Some("Jos\u{e9}")
        );
        assert_eq!(parse_duration_ms("90"), Some(90_000));
        assert_eq!(parse_duration_ms("1:00:00,25"), Some(3_600_000));
        assert_eq!(parse_duration_ms("0:1.2345"), Some(1_234));
        for bad in ["", "-1", "1:2:3:4", "1.x", "a"] {
            assert_eq!(parse_duration_ms(bad), None, "{bad}");
        }
    }

    #[test]
    fn folder_loading_finds_libraries_and_reads_tags_alone() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("set.gsflib"),
            psf(0x0800_0000, 0, &[1; 4], ""),
        )
        .unwrap();
        let path = dir.path().join("01.minigsf");
        fs::write(
            &path,
            psf(0x0800_0000, 1, &[9], "_lib=set.gsflib\ntitle=One"),
        )
        .unwrap();
        assert_eq!(load_gsf_file(&path).unwrap().rom, [1, 9, 1, 1]);
        assert_eq!(read_gsf_tags(&path).unwrap().get("title"), Some("One"));
    }
}
