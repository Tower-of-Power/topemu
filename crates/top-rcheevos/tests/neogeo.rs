// SPDX-License-Identifier: MPL-2.0
//! Pins `rcheevos` `v12.5.0` behaviour for Neo Geo AES/MVS import paths
//! (issue #960, ADR-0022 §4):
//!
//! - Console ID `RC_CONSOLE_ARCADE` (`27`) has no built-in memory-region table.
//! - Arcade archive identification (`rc_hash_arcade`) hashes only the filename
//!   stem (or folder name without extension), never opens archive bytes, and
//!   does not prepend a `neogeo_` folder prefix (unlike `neocd_`).
//! - `.neo` container hashing (`rc_hash_neogeo_cart`) verifies `"NEO\x01"`,
//!   skips the 4096-byte header, hashes the post-header payload with MD5, and
//!   ignores the filename.
//! - `hash_from_buffer(ids::ARCADE, ...)` always selects `rc_hash_neogeo_cart`,
//!   even when a `.zip` virtual path is supplied via
//!   `hash_from_buffer_with_path`.
//! - Header-only (exact 4096-byte `"NEO\x01"`) divergence: buffer path
//!   succeeds with MD5(`""`), while file path fails with `GenerationFailed`.
//! - `MAX_BUFFER_SIZE` (64 MiB) caps `.neo` hashing in `rcheevos` `v12.5.0`
//!   (`rc_hash_internal.h:26`, `hash_rom.c:359-363`).
//! - `rc_libretro` disallows Universe BIOS for Neo Geo (`rc_libretro.c:76-77`).

use top_rcheevos::console::{console_memory_regions, console_name, ids};
use top_rcheevos::hash::{
    FileHandle, FileReader, HashError, hash_from_buffer, hash_from_buffer_with_path,
    hash_from_file_with_readers,
};
use top_rcheevos::libretro::is_setting_allowed;

const NEO_HEADER_BYTES: usize = 4096;
const EMPTY_MD5: &str = "d41d8cd98f00b204e9800998ecf8427e";

struct MemFileReader {
    data: Vec<u8>,
    pos: usize,
    opened: bool,
}

impl MemFileReader {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            pos: 0,
            opened: false,
        }
    }
}

impl FileReader for MemFileReader {
    fn open(&mut self, _path_utf8: &str) -> Option<FileHandle> {
        self.opened = true;
        self.pos = 0;
        Some(FileHandle(0))
    }

    fn seek(&mut self, _handle: FileHandle, offset: i64, origin: i32) {
        let base: i64 = match origin {
            0 => 0,
            1 => i64::try_from(self.pos).unwrap_or(0),
            2 => i64::try_from(self.data.len()).unwrap_or(0),
            _ => return,
        };
        let next = base.saturating_add(offset).max(0);
        self.pos = usize::try_from(next)
            .unwrap_or(self.data.len())
            .min(self.data.len());
    }

    fn tell(&mut self, _handle: FileHandle) -> i64 {
        i64::try_from(self.pos).unwrap_or(0)
    }

    fn read(&mut self, _handle: FileHandle, buf: &mut [u8]) -> usize {
        let avail = self.data.len().saturating_sub(self.pos);
        let n = buf.len().min(avail);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        n
    }

    fn close(&mut self, _handle: FileHandle) {}
}

fn raw_md5(bytes: &[u8]) -> String {
    // Console 1 (`MEGA_DRIVE`) performs an unheadered whole-buffer MD5 in
    // `rcheevos` (`hash.c:540-556`).
    hash_from_buffer(ids::MEGA_DRIVE, bytes).expect("raw MD5")
}

fn make_neo(payload: &[u8], name: &str, manufacturer: &str, year: u32) -> Vec<u8> {
    let mut out = vec![0u8; NEO_HEADER_BYTES + payload.len()];
    out[..4].copy_from_slice(b"NEO\x01");
    out[28..32].copy_from_slice(&year.to_le_bytes());
    let name_bytes = name.as_bytes();
    out[44..44 + name_bytes.len().min(32)].copy_from_slice(&name_bytes[..name_bytes.len().min(32)]);
    let mfg_bytes = manufacturer.as_bytes();
    out[77..77 + mfg_bytes.len().min(16)].copy_from_slice(&mfg_bytes[..mfg_bytes.len().min(16)]);
    out[NEO_HEADER_BYTES..].copy_from_slice(payload);
    out
}

#[test]
fn arcade_console_metadata_and_unibios_denylist() {
    assert_eq!(ids::ARCADE, 27);
    assert_eq!(console_name(ids::ARCADE), "Arcade");
    assert!(
        console_memory_regions(ids::ARCADE).is_empty(),
        "rcheevos v12.5.0 defines no memory region table for RC_CONSOLE_ARCADE"
    );

    assert!(
        !is_setting_allowed("FinalBurn Neo", ids::ARCADE, "fbneo-neogeo-mode", "UNIBIOS")
            .expect("fbneo mode lookup")
    );
    assert!(
        !is_setting_allowed(
            "FinalBurn Neo",
            ids::ARCADE,
            "fbneo-dipswitch-mslug",
            "Universe BIOS v4.0"
        )
        .expect("fbneo dipswitch lookup")
    );
}

#[test]
fn arcade_archive_hashes_stem_without_reading_contents() {
    let expected = raw_md5(b"mslug");
    let mut reader = MemFileReader::new(b"archive contents never read".to_vec());

    let zip_hash =
        hash_from_file_with_readers(ids::ARCADE, "roms/mslug.zip", Some(&mut reader), None)
            .expect("zip arcade hash");
    assert_eq!(zip_hash, expected);
    assert!(!reader.opened, "rc_hash_arcade must not open the archive");

    let sevenz_hash = hash_from_file_with_readers(ids::ARCADE, "roms/mslug.7z", None, None)
        .expect("7z arcade hash");
    assert_eq!(sevenz_hash, expected);

    // Extensionless extracted directory hashes the full directory name.
    let dir_hash = hash_from_file_with_readers(ids::ARCADE, "roms/mslug", None, None)
        .expect("folder arcade hash");
    assert_eq!(dir_hash, expected);

    // Renaming the archive changes its arcade hash.
    let renamed_hash = hash_from_file_with_readers(ids::ARCADE, "roms/renamed.zip", None, None)
        .expect("renamed arcade hash");
    assert_eq!(renamed_hash, raw_md5(b"renamed"));
    assert_ne!(renamed_hash, zip_hash);

    // `neogeo` is not a subsystem folder prefix; `neocd` is.
    let neogeo_folder = hash_from_file_with_readers(ids::ARCADE, "neogeo/mslug.zip", None, None)
        .expect("neogeo folder hash");
    assert_eq!(neogeo_folder, expected);
    let neocd_folder = hash_from_file_with_readers(ids::ARCADE, "neocd/mslug.zip", None, None)
        .expect("neocd folder hash");
    assert_eq!(neocd_folder, raw_md5(b"neocd_mslug"));
}

#[test]
fn neo_container_hashes_post_header_payload_and_ignores_filename_and_metadata() {
    let payload = b"synthetic-normalized-neogeo-payload";
    let expected = raw_md5(payload);
    let neo_a = make_neo(payload, "Title One", "SNK", 1996);
    let mut neo_b = make_neo(payload, "Title Two", "OTHER", 2026);
    neo_b[100] = 0xff; // reserved header byte

    // Buffer path skips header and ignores metadata.
    assert_eq!(hash_from_buffer(ids::ARCADE, &neo_a).unwrap(), expected);
    assert_eq!(hash_from_buffer(ids::ARCADE, &neo_b).unwrap(), expected);

    // File path skips header, ignores filename, and matches case-insensitive `.NEO`.
    let mut reader_a = MemFileReader::new(neo_a.clone());
    let file_a =
        hash_from_file_with_readers(ids::ARCADE, "mslug.neo", Some(&mut reader_a), None).unwrap();
    assert_eq!(file_a, expected);
    assert!(reader_a.opened);

    let mut reader_b = MemFileReader::new(neo_b);
    let file_b =
        hash_from_file_with_readers(ids::ARCADE, "RENAMED.NEO", Some(&mut reader_b), None).unwrap();
    assert_eq!(file_b, expected);

    // Distinct from arcade archive filename hash for the same stem.
    let archive_hash = hash_from_file_with_readers(ids::ARCADE, "mslug.zip", None, None).unwrap();
    assert_ne!(file_a, archive_hash);

    // Buffer path always dispatches to `rc_hash_neogeo_cart`, even with a `.zip` path.
    let buf_with_zip_path =
        hash_from_buffer_with_path(ids::ARCADE, "mslug.zip", &neo_a, None, None).unwrap();
    assert_eq!(buf_with_zip_path, expected);
}

#[test]
fn neo_validation_and_header_only_divergence_are_pinned() {
    // Non-`.neo` bytes (including TopEmu's prepared image magic) fail.
    let prepared_magic = b"TOPNGPI\0synthetic";
    assert_eq!(
        hash_from_buffer(ids::ARCADE, prepared_magic),
        Err(HashError::GenerationFailed)
    );
    let mut prep_reader = MemFileReader::new(prepared_magic.to_vec());
    assert_eq!(
        hash_from_file_with_readers(ids::ARCADE, "game.neo", Some(&mut prep_reader), None),
        Err(HashError::GenerationFailed)
    );

    // Wrong magic version and short buffers fail on both paths.
    let mut bad_magic = vec![0u8; NEO_HEADER_BYTES + 16];
    bad_magic[..4].copy_from_slice(b"NEO\x00");
    assert_eq!(
        hash_from_buffer(ids::ARCADE, &bad_magic),
        Err(HashError::GenerationFailed)
    );
    let mut bad_reader = MemFileReader::new(bad_magic);
    assert_eq!(
        hash_from_file_with_readers(ids::ARCADE, "bad.neo", Some(&mut bad_reader), None),
        Err(HashError::GenerationFailed)
    );

    let short = [b'N', b'E', b'O', 1];
    assert_eq!(
        hash_from_buffer(ids::ARCADE, &short),
        Err(HashError::GenerationFailed)
    );
    let mut short_reader = MemFileReader::new(short.to_vec());
    assert_eq!(
        hash_from_file_with_readers(ids::ARCADE, "short.neo", Some(&mut short_reader), None),
        Err(HashError::GenerationFailed)
    );

    // Header-only (exact 4096-byte `"NEO\x01"`) divergence in rcheevos v12.5.0:
    // buffer path checks `buffer_size < 4096`, file path checks `size <= 4096`.
    let header_only = make_neo(&[], "Empty", "SYNTH", 2026);
    assert_eq!(
        hash_from_buffer(ids::ARCADE, &header_only).unwrap(),
        EMPTY_MD5
    );
    let mut header_reader = MemFileReader::new(header_only);
    assert_eq!(
        hash_from_file_with_readers(ids::ARCADE, "empty.neo", Some(&mut header_reader), None),
        Err(HashError::GenerationFailed)
    );
}
