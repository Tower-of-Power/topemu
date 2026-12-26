// SPDX-License-Identifier: MPL-2.0
//! ZIP/ZIP64 directory admission and verified member ranges.

use std::collections::BTreeMap;
use std::fs::{File, Metadata};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use flate2::{Decompress, FlushDecompress, Status};
use sha2::{Digest, Sha256};
use zip::read::{ArchiveOffset, Config};
use zip::unstable::read::ZipIterable;
use zip::{CompressionMethod, ZipReadOptions};

use crate::disc::{FileRange, METADATA_CAP};

use super::directory::Directory;
use super::{ArchiveFailure, ErrorKind, MemberSource, MmiError};

pub(super) struct Entry {
    name: String,
    method: CompressionMethod,
    start: u64,
    compressed: u64,
    pub len: u64,
    crc: u32,
    directory: bool,
}

impl Entry {
    pub fn stored(&self) -> bool {
        self.method == CompressionMethod::Stored
    }
}

pub(super) struct Archive {
    pub preload: Option<crate::GamePreload>,
    file: Arc<Mutex<File>>,
    before: Metadata,
    entries: BTreeMap<String, Entry>,
    verified: BTreeMap<String, MemberSource>,
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self, MmiError> {
        let file = File::open(path).map_err(archive_error)?;
        let before = file.metadata().map_err(archive_error)?;
        let directory = Directory::read(&file, before.len()).map_err(archive_error)?;
        let mut directory_reader = ZipIterable::try_new(
            directory.zip_reader(&file),
            Config {
                archive_offset: ArchiveOffset::Known(0),
            },
        )
        .map_err(archive_error)?
        .enforce_header_consistency(true);
        if directory_reader.len() != directory.count {
            return Err(archive_error(
                "ZIP reader disagrees with the directory entry count",
            ));
        }
        let mut body = &file;
        let mut entries = BTreeMap::new();
        let mut ranges = Vec::new();
        let mut metadata = 0;
        let directory_start = directory.span.start;
        let mut directory_position = directory_start;
        for entry in directory_reader.files().map_err(archive_error)? {
            let entry = entry.map_err(archive_error)?;
            let name = entry.name().map_err(archive_error)?.into_owned();
            let key = member_key(&name, entry.is_dir())?;
            if entry.central_header_start() != directory_position {
                return Err(archive_error(format!(
                    "{name}: ZIP reader disagrees with the directory offset"
                )));
            }
            directory_position = directory
                .entry_end(&file, directory_position)
                .map_err(archive_error)?;
            // Charge the names, lookup keys and per-entry data before retaining them.
            metadata += 256 + 3 * name.len() as u64;
            if metadata > METADATA_CAP {
                return Err(archive_error(format!(
                    "ZIP directory metadata exceeds {METADATA_CAP} bytes"
                )));
            }
            let header = entry.header_start();
            let entry = read_entry(entry, name, &mut body, directory_start)?;
            ranges.push((header, entry.start + entry.compressed, key.clone()));
            if let Some(duplicate) = entries.insert(key, entry) {
                return Err(archive_error(format!(
                    "{}: ambiguous ZIP member name",
                    duplicate.name
                )));
            }
        }
        directory
            .check_end(&file, directory_position)
            .map_err(archive_error)?;
        let file = Arc::new(Mutex::new(file));
        let whole = FileRange::new(file.clone(), 0, before.len());
        ranges.sort_unstable_by_key(|range| range.0);
        for (index, (start, end, key)) in ranges.iter().enumerate() {
            let entry = &entries[key];
            let limit = ranges.get(index + 1).map_or(directory_start, |next| next.0);
            if end > &limit {
                return Err(archive_error(format!(
                    "{}: overlapping ZIP entries at {start}",
                    entry.name
                )));
            }
            validate_descriptor(&whole, *start, *end, limit, entry)?;
        }
        Ok(Self {
            preload: None,
            file,
            before,
            entries,
            verified: BTreeMap::new(),
        })
    }

    pub fn entry(&self, name: &str) -> Result<Option<&Entry>, MmiError> {
        Ok(self
            .entries
            .get(&member_key(name, false)?)
            .filter(|entry| !entry.directory))
    }

    pub fn verify(&mut self, name: &str, staging_dir: &Path) -> Result<MemberSource, MmiError> {
        let key = member_key(name, false)?;
        if let Some(verified) = self.verified.get(&key) {
            return Ok(verified.clone());
        }
        let entry = self
            .entry(name)?
            .ok_or_else(|| archive_error(format!("missing ZIP member {name:?}")))?;
        let compressed = FileRange::new(self.file.clone(), entry.start, entry.compressed);
        let (data, hash) = if entry.stored() {
            let data = compressed.preload(self.preload.as_ref());
            let hash = verify_payload(entry, &mut data.reader(0), &mut std::io::sink())?;
            (data, hash)
        } else if let Some(mut ram) = self
            .preload
            .as_ref()
            .and_then(|game| game.reserve(entry.len))
        {
            let hash = inflate(entry, &compressed, &mut ram.data.as_mut_slice())?;
            (FileRange::memory(Arc::new(ram)), hash)
        } else {
            let mut staged = tempfile::tempfile_in(staging_dir)
                .map_err(|error| member_error(entry, "create deflate staging file", error))?;
            let hash = inflate(entry, &compressed, &mut staged)?;
            (
                FileRange::new(Arc::new(Mutex::new(staged)), 0, entry.len),
                hash,
            )
        };
        let source = MemberSource {
            name: entry.name.clone(),
            hash,
            data,
        };
        self.verified.insert(key, source.clone());
        Ok(source)
    }

    pub fn metadata(&self, name: &str) -> Result<(Vec<u8>, super::MemberIdentity), MmiError> {
        let entry = self
            .entry(name)?
            .ok_or_else(|| MmiError::new(ErrorKind::ManifestSide, format!("missing {name}")))?;
        if entry.len > METADATA_CAP {
            return Err(MmiError::new(
                ErrorKind::ManifestSide,
                format!("{name}: length {} exceeds {METADATA_CAP} bytes", entry.len),
            ));
        }
        let mut bytes = Vec::new();
        let data = FileRange::new(self.file.clone(), entry.start, entry.compressed);
        let sha256 = if entry.stored() {
            verify_payload(entry, &mut data.reader(0), &mut bytes)?
        } else {
            inflate(entry, &data, &mut bytes)?
        };
        Ok((
            bytes,
            super::MemberIdentity {
                name: entry.name.clone(),
                len: entry.len,
                sha256,
            },
        ))
    }

    pub fn check_unchanged(&self) -> Result<(), MmiError> {
        let after = self
            .file
            .lock()
            .map_err(archive_error)?
            .metadata()
            .map_err(archive_error)?;
        #[cfg(unix)]
        let change_time_matches = {
            use std::os::unix::fs::MetadataExt;
            (self.before.ctime(), self.before.ctime_nsec()) == (after.ctime(), after.ctime_nsec())
        };
        #[cfg(not(unix))]
        let change_time_matches = true;
        if !change_time_matches
            || self.before.len() != after.len()
            || self.before.modified().ok() != after.modified().ok()
        {
            return Err(archive_error("archive changed during admission"));
        }
        Ok(())
    }
}

fn inflate(entry: &Entry, data: &FileRange, out: &mut impl Write) -> Result<[u8; 32], MmiError> {
    let mut decoder = DeflateStream {
        input: BufReader::new(data.reader(0)),
        decoder: Decompress::new(false),
        ended: false,
    };
    let hash = verify_payload(entry, &mut decoder, out)?;
    if decoder.decoder.total_in() != entry.compressed {
        return Err(member_error(
            entry,
            "deflate compressed length",
            format!(
                "expected {}, consumed {}",
                entry.compressed,
                decoder.decoder.total_in()
            ),
        ));
    }
    Ok(hash)
}

fn read_entry(
    entry: zip::read::ZipFileEntry<'_>,
    name: String,
    body: &mut &File,
    directory_start: u64,
) -> Result<Entry, MmiError> {
    let method = entry.compression();
    let len = entry.size();
    let compressed = entry.compressed_size();
    let crc = entry.crc32();
    let directory = entry.is_dir();
    if entry.encrypted() {
        return Err(MmiError::archive(
            ArchiveFailure::Encryption,
            format!("{name}: encrypted ZIP member"),
        ));
    }
    if !matches!(
        method,
        CompressionMethod::Stored | CompressionMethod::Deflated
    ) {
        return Err(MmiError::archive(
            ArchiveFailure::UnsupportedCompression,
            format!("{name}: unsupported ZIP compression {method:?}"),
        ));
    }
    if entry.is_symlink()
        || (directory && len != 0)
        || (method == CompressionMethod::Stored && len != compressed)
    {
        return Err(archive_error(format!(
            "{name}: invalid ZIP entry type or stored length ({len} vs {compressed})"
        )));
    }
    let local = entry
        .with_reader(body, ZipReadOptions::new())
        .map_err(archive_error)?;
    let start = local
        .data_start()
        .ok_or_else(|| archive_error(format!("{name}: missing local data start")))?;
    if start
        .checked_add(compressed)
        .is_none_or(|end| end > directory_start)
    {
        return Err(archive_error(format!(
            "{name}: ZIP member exceeds local data bounds at {start}"
        )));
    }
    Ok(Entry {
        name,
        method,
        start,
        compressed,
        len,
        crc,
        directory,
    })
}

/// Require the deflate end marker as well as exact sizes. A decoder which
/// reports EOF when compressed input runs out can otherwise accept a truncated
/// stream that already emitted all declared bytes.
struct DeflateStream<R> {
    input: R,
    decoder: Decompress,
    ended: bool,
}

impl<R: BufRead> Read for DeflateStream<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.ended || out.is_empty() {
            return Ok(0);
        }
        loop {
            let data = self.input.fill_buf()?;
            let before = self.decoder.total_in();
            let written = self.decoder.total_out();
            let status = self
                .decoder
                .decompress(data, out, FlushDecompress::None)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            let consumed =
                usize::try_from(self.decoder.total_in() - before).map_err(io::Error::other)?;
            let produced =
                usize::try_from(self.decoder.total_out() - written).map_err(io::Error::other)?;
            self.input.consume(consumed);
            self.ended = status == Status::StreamEnd;
            if self.ended || produced != 0 {
                return Ok(produced);
            }
            if consumed == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete deflate stream",
                ));
            }
        }
    }
}

fn verify_payload(
    entry: &Entry,
    input: &mut impl Read,
    out: &mut impl Write,
) -> Result<[u8; 32], MmiError> {
    let mut sha = Sha256::new();
    let mut crc = crc32fast::Hasher::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut remaining = entry.len;
    while remaining > 0 {
        let count = usize::try_from(remaining)
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        let bytes = &mut buffer[..count];
        input
            .read_exact(bytes)
            .map_err(|error| member_error(entry, "read payload", error))?;
        out.write_all(bytes)
            .map_err(|error| member_error(entry, "stage payload", error))?;
        sha.update(&*bytes);
        crc.update(bytes);
        remaining -= count as u64;
    }
    let extra = input
        .read(&mut buffer[..1])
        .map_err(|error| member_error(entry, "end of payload", error))?;
    if extra != 0 {
        return Err(member_error(
            entry,
            "uncompressed length",
            format!("payload exceeds {} bytes", entry.len),
        ));
    }
    let actual = crc.finalize();
    if actual != entry.crc {
        return Err(MmiError::archive(
            ArchiveFailure::ChecksumMismatch,
            format!(
                "{}: CRC-32: expected {:08x}, got {actual:08x}",
                entry.name, entry.crc
            ),
        ));
    }
    Ok(sha.finalize().into())
}

fn validate_descriptor(
    whole: &FileRange,
    header: u64,
    end: u64,
    limit: u64,
    entry: &Entry,
) -> Result<(), MmiError> {
    let mut flags = [0; 2];
    whole
        .read_exact_at(header + 6, &mut flags)
        .map_err(archive_error)?;
    let flags = u16::from_le_bytes(flags);
    // Deflate tuning, data descriptor and UTF-8 are the supported flags.
    if flags & !0x080e != 0 {
        return Err(member_error(
            entry,
            "ZIP flags",
            format!("unsupported flags {flags:#06x}"),
        ));
    }
    if flags & 8 == 0 {
        return Ok(());
    }
    let mut bytes = [0; 24];
    let count = usize::try_from((limit - end).min(24)).map_err(archive_error)?;
    whole
        .read_exact_at(end, &mut bytes[..count])
        .map_err(archive_error)?;
    let crc = entry.crc.to_le_bytes();
    let sizes64 = [entry.compressed.to_le_bytes(), entry.len.to_le_bytes()].concat();
    let sizes32 = u32::try_from(entry.compressed)
        .ok()
        .zip(u32::try_from(entry.len).ok());
    let observed = &bytes[..count];
    let data = [Some(observed), observed.strip_prefix(b"PK\x07\x08")];
    if data
        .into_iter()
        .flatten()
        .filter_map(|bytes| bytes.strip_prefix(&crc))
        .any(|sizes| {
            sizes.starts_with(&sizes64)
                || sizes32.is_some_and(|(packed, plain)| {
                    sizes.starts_with(&[packed.to_le_bytes(), plain.to_le_bytes()].concat())
                })
        })
    {
        return Ok(());
    }
    Err(member_error(
        entry,
        "ZIP data descriptor",
        format!("CRC or lengths disagree with directory at {end}"),
    ))
}

fn member_key(name: &str, directory: bool) -> Result<String, MmiError> {
    let path = if directory {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    if path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(archive_error(format!("unsafe ZIP member path {name:?}")));
    }
    Ok(path.to_ascii_lowercase())
}

fn member_error(entry: &Entry, operation: &str, error: impl std::fmt::Display) -> MmiError {
    archive_error(format!("{}: {operation}: {error}", entry.name))
}

fn archive_error(error: impl std::fmt::Display) -> MmiError {
    MmiError::new(ErrorKind::ArchiveMember, error.to_string())
}
