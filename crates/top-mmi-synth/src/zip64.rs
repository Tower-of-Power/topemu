// SPDX-License-Identifier: MPL-2.0
//! Streaming ZIP / ZIP64 archive writer with deterministic headers.
//!
//! Supports Stored (method 0) and Deflate (method 8) members, automatic and
//! forced ZIP64 headers (APPNOTE 4.5.3), sparse zero-filled members for >4 GiB
//! offset tests, and targeted header-corruption hooks for negative testing.

use std::io::{self, Seek, SeekFrom, Write};

use crc32fast::Hasher as Crc32Hasher;
use flate2::Compression;
use flate2::write::DeflateEncoder;

const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const ZIP64_EOCD_LOCATOR_SIG: u32 = 0x0706_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_EXTRA_TAG: u16 = 0x0001;

const VERSION_STANDARD: u16 = 20;
const VERSION_ZIP64: u16 = 45;
const UTF8_FLAG: u16 = 0x0800;

/// Fixed deterministic DOS timestamp: 1980-01-01 00:00:00.
const FIXED_DOS_TIME: u16 = 0x0000;
const FIXED_DOS_DATE: u16 = 0x0021;

const U32_SENTINEL: u32 = 0xFFFF_FFFF;
const U16_SENTINEL: u16 = 0xFFFF;

/// ZIP compression method for an archive member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionMethod {
    /// Stored uncompressed (method 0). Mandatory for `RawVideo` per spec.
    Stored,
    /// Raw Deflate (method 8).
    Deflate,
}

impl CompressionMethod {
    #[must_use]
    const fn code(self) -> u16 {
        match self {
            Self::Stored => 0,
            Self::Deflate => 8,
        }
    }
}

/// Per-entry options for [`Zip64Writer`].
#[derive(Debug, Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct EntryOptions {
    /// Compression method (default: Stored).
    pub compression: Option<CompressionMethod>,
    /// Force ZIP64 extra fields even when sizes and offsets fit in 32 bits.
    pub force_zip64: bool,
    /// Reserve a 20-byte ZIP64 extra field in the local header for streamed
    /// entries whose final length may exceed 4 GiB.
    pub may_exceed_4gib: bool,
    /// Deliberately flip bits in the recorded CRC-32 (both local and CD).
    pub corrupt_crc: bool,
    /// Deliberately write a different uncompressed size in the central
    /// directory than in the local file header.
    pub conflicting_cd_metadata: bool,
}

impl EntryOptions {
    /// Stored entry with default (automatic) ZIP64 handling.
    #[must_use]
    pub const fn stored() -> Self {
        Self {
            compression: Some(CompressionMethod::Stored),
            force_zip64: false,
            may_exceed_4gib: false,
            corrupt_crc: false,
            conflicting_cd_metadata: false,
        }
    }

    /// Deflated entry.
    #[must_use]
    pub const fn deflated() -> Self {
        Self {
            compression: Some(CompressionMethod::Deflate),
            force_zip64: false,
            may_exceed_4gib: false,
            corrupt_crc: false,
            conflicting_cd_metadata: false,
        }
    }

    #[must_use]
    const fn method(self) -> CompressionMethod {
        match self.compression {
            Some(m) => m,
            None => CompressionMethod::Stored,
        }
    }
}

/// Metadata recorded for a written archive member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenEntry {
    /// Archive member path.
    pub name: String,
    /// Byte offset of the local file header from the start of the archive.
    pub local_header_offset: u64,
    /// Byte offset of the member's raw payload bytes from the start of the archive.
    pub data_offset: u64,
    /// Compression method used.
    pub method: CompressionMethod,
    /// Recorded CRC-32.
    pub crc32: u32,
    /// Compressed byte count.
    pub compressed_size: u64,
    /// Uncompressed byte count.
    pub uncompressed_size: u64,
}

#[derive(Debug, Clone)]
struct EntryRecord {
    name: Vec<u8>,
    flags: u16,
    method: CompressionMethod,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
    uses_zip64: bool,
    conflicting_cd_metadata: bool,
}

/// Computes the exact IEEE CRC-32 of `len` zero bytes in `O(log len)` time.
#[must_use]
pub fn crc32_of_zeros(mut len: u64) -> u32 {
    let mut result = Crc32Hasher::new();
    let mut pow = Crc32Hasher::new();
    pow.update(&[0u8]);
    while len > 0 {
        if (len & 1) != 0 {
            result.combine(&pow);
        }
        len >>= 1;
        if len > 0 {
            let doubled = pow.clone();
            pow.combine(&doubled);
        }
    }
    result.finalize()
}

/// Streaming ZIP / ZIP64 writer over any `Write + Seek` sink.
pub struct Zip64Writer<W: Write + Seek> {
    inner: W,
    entries: Vec<EntryRecord>,
    force_zip64_archive: bool,
    finished: bool,
}

impl<W: Write + Seek> Zip64Writer<W> {
    /// Creates a new ZIP64 writer.
    #[must_use]
    pub fn new(inner: W, force_zip64_archive: bool) -> Self {
        Self {
            inner,
            entries: Vec::new(),
            force_zip64_archive,
            finished: false,
        }
    }

    /// Writes a complete byte slice as a member.
    ///
    /// # Errors
    ///
    /// Returns any underlying I/O error or invalid name length error.
    pub fn add_bytes(
        &mut self,
        name: &str,
        data: &[u8],
        options: EntryOptions,
    ) -> io::Result<WrittenEntry> {
        let mut opts = options;
        if (data.len() as u64) >= u64::from(U32_SENTINEL) {
            opts.may_exceed_4gib = true;
        }
        self.add_streamed(name, opts, |w| w.write_all(data))
    }

    /// Streams a member through a callback without buffering the whole payload.
    ///
    /// # Errors
    ///
    /// Returns any I/O error from the callback or underlying sink, or an error
    /// if the member exceeds 4 GiB without `may_exceed_4gib` / `force_zip64`.
    #[allow(clippy::too_many_lines, clippy::missing_panics_doc)]
    pub fn add_streamed<F>(
        &mut self,
        name: &str,
        options: EntryOptions,
        write_fn: F,
    ) -> io::Result<WrittenEntry>
    where
        F: FnOnce(&mut dyn Write) -> io::Result<()>,
    {
        if self.finished {
            return Err(io::Error::other("Zip64Writer already finished"));
        }
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "ZIP member name too long"))?;
        let method = options.method();
        let flags = if name.is_ascii() { 0 } else { UTF8_FLAG };
        let local_header_offset = self.inner.stream_position()?;
        let local_uses_zip64 =
            self.force_zip64_archive || options.force_zip64 || options.may_exceed_4gib;
        let version_needed = if local_uses_zip64 {
            VERSION_ZIP64
        } else {
            VERSION_STANDARD
        };
        let extra_len: u16 = if local_uses_zip64 { 20 } else { 0 };

        // Write placeholder local file header; patched once payload finishes.
        write_local_header(
            &mut self.inner,
            version_needed,
            flags,
            method.code(),
            0,
            if local_uses_zip64 { U32_SENTINEL } else { 0 },
            if local_uses_zip64 { U32_SENTINEL } else { 0 },
            name_len,
            extra_len,
            name_bytes,
            local_uses_zip64.then_some((0, 0)),
        )?;
        let data_offset = self.inner.stream_position()?;

        let (uncompressed_size, compressed_size, raw_crc) = match method {
            CompressionMethod::Stored => {
                let mut counting = CrcCountingWriter::new(&mut self.inner);
                write_fn(&mut counting)?;
                counting.flush()?;
                let bytes = counting.bytes_written;
                let crc = counting.hasher.finalize();
                (bytes, bytes, crc)
            }
            CompressionMethod::Deflate => {
                let mut encoder = DeflateEncoder::new(&mut self.inner, Compression::fast());
                let mut counting = CrcCountingWriter::new(&mut encoder);
                write_fn(&mut counting)?;
                counting.flush()?;
                let uncomp = counting.bytes_written;
                let crc = counting.hasher.finalize();
                let inner_ref = encoder.finish()?;
                let end_pos = inner_ref.stream_position()?;
                let comp = end_pos - data_offset;
                (uncomp, comp, crc)
            }
        };

        let end_offset = self.inner.stream_position()?;
        if !local_uses_zip64
            && (uncompressed_size >= u64::from(U32_SENTINEL)
                || compressed_size >= u64::from(U32_SENTINEL))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "ZIP member exceeded 4 GiB without ZIP64 local header reservation",
            ));
        }

        let crc32 = if options.corrupt_crc {
            raw_crc ^ 0xA5A5_5A5A
        } else {
            raw_crc
        };

        let (lh_comp, lh_uncomp, lh_z64) = if local_uses_zip64 {
            (
                U32_SENTINEL,
                U32_SENTINEL,
                Some((uncompressed_size, compressed_size)),
            )
        } else {
            (
                u32::try_from(compressed_size).expect("checked < u32::MAX"),
                u32::try_from(uncompressed_size).expect("checked < u32::MAX"),
                None,
            )
        };

        // Patch local file header with finalized CRC and sizes.
        self.inner.seek(SeekFrom::Start(local_header_offset))?;
        write_local_header(
            &mut self.inner,
            version_needed,
            flags,
            method.code(),
            crc32,
            lh_comp,
            lh_uncomp,
            name_len,
            extra_len,
            name_bytes,
            lh_z64,
        )?;
        self.inner.seek(SeekFrom::Start(end_offset))?;

        let uses_zip64 = local_uses_zip64 || local_header_offset >= u64::from(U32_SENTINEL);
        self.entries.push(EntryRecord {
            name: name_bytes.to_vec(),
            flags,
            method,
            crc32,
            compressed_size,
            uncompressed_size,
            local_header_offset,
            uses_zip64,
            conflicting_cd_metadata: options.conflicting_cd_metadata,
        });

        Ok(WrittenEntry {
            name: name.to_owned(),
            local_header_offset,
            data_offset,
            method,
            crc32,
            compressed_size,
            uncompressed_size,
        })
    }

    /// Writes a stored all-zero member of `len` bytes using `seek` so that
    /// sparse-capable filesystems allocate minimal blocks even when `len > 4 GiB`.
    ///
    /// # Errors
    ///
    /// Returns any I/O error or invalid name length error.
    #[allow(clippy::missing_panics_doc)]
    pub fn add_stored_sparse_zeros(&mut self, name: &str, len: u64) -> io::Result<WrittenEntry> {
        if self.finished {
            return Err(io::Error::other("Zip64Writer already finished"));
        }
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "ZIP member name too long"))?;
        let flags = if name.is_ascii() { 0 } else { UTF8_FLAG };
        let local_header_offset = self.inner.stream_position()?;
        let local_uses_zip64 = self.force_zip64_archive || len >= u64::from(U32_SENTINEL);
        let version_needed = if local_uses_zip64 {
            VERSION_ZIP64
        } else {
            VERSION_STANDARD
        };
        let extra_len: u16 = if local_uses_zip64 { 20 } else { 0 };
        let crc32 = crc32_of_zeros(len);

        let (lh_comp, lh_uncomp, lh_z64) = if local_uses_zip64 {
            (U32_SENTINEL, U32_SENTINEL, Some((len, len)))
        } else {
            let sz = u32::try_from(len).expect("checked < u32::MAX");
            (sz, sz, None)
        };

        write_local_header(
            &mut self.inner,
            version_needed,
            flags,
            CompressionMethod::Stored.code(),
            crc32,
            lh_comp,
            lh_uncomp,
            name_len,
            extra_len,
            name_bytes,
            lh_z64,
        )?;
        let data_offset = self.inner.stream_position()?;

        if len > 0 {
            let target_last_byte = data_offset
                .checked_add(len - 1)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "offset overflow"))?;
            self.inner.seek(SeekFrom::Start(target_last_byte))?;
            self.inner.write_all(&[0u8])?;
        }

        let uses_zip64 = local_uses_zip64 || local_header_offset >= u64::from(U32_SENTINEL);
        self.entries.push(EntryRecord {
            name: name_bytes.to_vec(),
            flags,
            method: CompressionMethod::Stored,
            crc32,
            compressed_size: len,
            uncompressed_size: len,
            local_header_offset,
            uses_zip64,
            conflicting_cd_metadata: false,
        });

        Ok(WrittenEntry {
            name: name.to_owned(),
            local_header_offset,
            data_offset,
            method: CompressionMethod::Stored,
            crc32,
            compressed_size: len,
            uncompressed_size: len,
        })
    }

    /// Writes the central directory and EOCD (plus ZIP64 EOCD + locator when
    /// needed) and returns the inner writer.
    ///
    /// # Errors
    ///
    /// Returns any underlying I/O error.
    #[allow(clippy::too_many_lines, clippy::missing_panics_doc)]
    pub fn finish(mut self) -> io::Result<W> {
        if self.finished {
            return Ok(self.inner);
        }
        self.finished = true;

        let cd_offset = self.inner.stream_position()?;
        let mut any_zip64 = self.force_zip64_archive;

        for entry in &self.entries {
            let cd_uncomp = if entry.conflicting_cd_metadata {
                entry.uncompressed_size.wrapping_add(1)
            } else {
                entry.uncompressed_size
            };
            let need_z64_uncomp = self.force_zip64_archive || cd_uncomp >= u64::from(U32_SENTINEL);
            let need_z64_comp =
                self.force_zip64_archive || entry.compressed_size >= u64::from(U32_SENTINEL);
            let need_z64_offset =
                self.force_zip64_archive || entry.local_header_offset >= u64::from(U32_SENTINEL);
            let has_cd_z64 = need_z64_uncomp || need_z64_comp || need_z64_offset;
            if has_cd_z64 || entry.uses_zip64 {
                any_zip64 = true;
            }

            let mut z64_payload = Vec::with_capacity(24);
            if need_z64_uncomp {
                z64_payload.extend_from_slice(&cd_uncomp.to_le_bytes());
            }
            if need_z64_comp {
                z64_payload.extend_from_slice(&entry.compressed_size.to_le_bytes());
            }
            if need_z64_offset {
                z64_payload.extend_from_slice(&entry.local_header_offset.to_le_bytes());
            }

            let extra_len: u16 = if z64_payload.is_empty() {
                0
            } else {
                u16::try_from(4 + z64_payload.len()).expect("at most 28 bytes")
            };
            let version = if has_cd_z64 || entry.uses_zip64 {
                VERSION_ZIP64
            } else {
                VERSION_STANDARD
            };

            let comp_field = if need_z64_comp {
                U32_SENTINEL
            } else {
                u32::try_from(entry.compressed_size).expect("checked < u32::MAX")
            };
            let uncomp_field = if need_z64_uncomp {
                U32_SENTINEL
            } else {
                u32::try_from(cd_uncomp).expect("checked < u32::MAX")
            };
            let offset_field = if need_z64_offset {
                U32_SENTINEL
            } else {
                u32::try_from(entry.local_header_offset).expect("checked < u32::MAX")
            };
            let name_len = u16::try_from(entry.name.len()).expect("checked on add");

            self.inner
                .write_all(&CENTRAL_DIR_HEADER_SIG.to_le_bytes())?;
            self.inner.write_all(&version.to_le_bytes())?; // version made by
            self.inner.write_all(&version.to_le_bytes())?; // version needed
            self.inner.write_all(&entry.flags.to_le_bytes())?;
            self.inner.write_all(&entry.method.code().to_le_bytes())?;
            self.inner.write_all(&FIXED_DOS_TIME.to_le_bytes())?;
            self.inner.write_all(&FIXED_DOS_DATE.to_le_bytes())?;
            self.inner.write_all(&entry.crc32.to_le_bytes())?;
            self.inner.write_all(&comp_field.to_le_bytes())?;
            self.inner.write_all(&uncomp_field.to_le_bytes())?;
            self.inner.write_all(&name_len.to_le_bytes())?;
            self.inner.write_all(&extra_len.to_le_bytes())?;
            self.inner.write_all(&0u16.to_le_bytes())?; // comment length
            self.inner.write_all(&0u16.to_le_bytes())?; // disk number start
            self.inner.write_all(&0u16.to_le_bytes())?; // internal file attrs
            self.inner.write_all(&0u32.to_le_bytes())?; // external file attrs
            self.inner.write_all(&offset_field.to_le_bytes())?;
            self.inner.write_all(&entry.name)?;
            if !z64_payload.is_empty() {
                self.inner.write_all(&ZIP64_EXTRA_TAG.to_le_bytes())?;
                let payload_len = u16::try_from(z64_payload.len()).expect("at most 24 bytes");
                self.inner.write_all(&payload_len.to_le_bytes())?;
                self.inner.write_all(&z64_payload)?;
            }
        }

        let cd_end = self.inner.stream_position()?;
        let cd_size = cd_end - cd_offset;
        let entry_count = self.entries.len() as u64;

        let need_zip64_eocd = any_zip64
            || entry_count >= u64::from(U16_SENTINEL)
            || cd_size >= u64::from(U32_SENTINEL)
            || cd_offset >= u64::from(U32_SENTINEL);

        if need_zip64_eocd {
            let z64_eocd_offset = self.inner.stream_position()?;
            // ZIP64 End of Central Directory record (56 bytes total; 44 bytes after size field).
            self.inner.write_all(&ZIP64_EOCD_SIG.to_le_bytes())?;
            self.inner.write_all(&44u64.to_le_bytes())?;
            self.inner.write_all(&VERSION_ZIP64.to_le_bytes())?;
            self.inner.write_all(&VERSION_ZIP64.to_le_bytes())?;
            self.inner.write_all(&0u32.to_le_bytes())?; // this disk
            self.inner.write_all(&0u32.to_le_bytes())?; // disk with start of CD
            self.inner.write_all(&entry_count.to_le_bytes())?;
            self.inner.write_all(&entry_count.to_le_bytes())?;
            self.inner.write_all(&cd_size.to_le_bytes())?;
            self.inner.write_all(&cd_offset.to_le_bytes())?;

            // ZIP64 End of Central Directory locator (20 bytes).
            self.inner
                .write_all(&ZIP64_EOCD_LOCATOR_SIG.to_le_bytes())?;
            self.inner.write_all(&0u32.to_le_bytes())?; // disk with ZIP64 EOCD
            self.inner.write_all(&z64_eocd_offset.to_le_bytes())?;
            self.inner.write_all(&1u32.to_le_bytes())?; // total number of disks
        }

        let eocd_entries = u16::try_from(entry_count).unwrap_or(U16_SENTINEL);
        let eocd_cd_size = u32::try_from(cd_size).unwrap_or(U32_SENTINEL);
        let eocd_cd_offset = u32::try_from(cd_offset).unwrap_or(U32_SENTINEL);

        self.inner.write_all(&EOCD_SIG.to_le_bytes())?;
        self.inner.write_all(&0u16.to_le_bytes())?; // this disk
        self.inner.write_all(&0u16.to_le_bytes())?; // disk with CD
        self.inner.write_all(&eocd_entries.to_le_bytes())?;
        self.inner.write_all(&eocd_entries.to_le_bytes())?;
        self.inner.write_all(&eocd_cd_size.to_le_bytes())?;
        self.inner.write_all(&eocd_cd_offset.to_le_bytes())?;
        self.inner.write_all(&0u16.to_le_bytes())?; // comment len
        self.inner.flush()?;
        Ok(self.inner)
    }
}

#[allow(clippy::too_many_arguments)]
fn write_local_header<W: Write>(
    w: &mut W,
    version_needed: u16,
    flags: u16,
    method: u16,
    crc32: u32,
    comp_size: u32,
    uncomp_size: u32,
    name_len: u16,
    extra_len: u16,
    name: &[u8],
    zip64_sizes: Option<(u64, u64)>,
) -> io::Result<()> {
    w.write_all(&LOCAL_FILE_HEADER_SIG.to_le_bytes())?;
    w.write_all(&version_needed.to_le_bytes())?;
    w.write_all(&flags.to_le_bytes())?;
    w.write_all(&method.to_le_bytes())?;
    w.write_all(&FIXED_DOS_TIME.to_le_bytes())?;
    w.write_all(&FIXED_DOS_DATE.to_le_bytes())?;
    w.write_all(&crc32.to_le_bytes())?;
    w.write_all(&comp_size.to_le_bytes())?;
    w.write_all(&uncomp_size.to_le_bytes())?;
    w.write_all(&name_len.to_le_bytes())?;
    w.write_all(&extra_len.to_le_bytes())?;
    w.write_all(name)?;
    if let Some((uncomp64, comp64)) = zip64_sizes {
        w.write_all(&ZIP64_EXTRA_TAG.to_le_bytes())?;
        w.write_all(&16u16.to_le_bytes())?;
        w.write_all(&uncomp64.to_le_bytes())?;
        w.write_all(&comp64.to_le_bytes())?;
    }
    Ok(())
}

struct CrcCountingWriter<W: Write> {
    inner: W,
    hasher: Crc32Hasher,
    bytes_written: u64,
}

impl<W: Write> CrcCountingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Crc32Hasher::new(),
            bytes_written: 0,
        }
    }
}

impl<W: Write> Write for CrcCountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.bytes_written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
