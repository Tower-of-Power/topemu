// SPDX-License-Identifier: MPL-2.0
//! `RetroAchievements` identification descriptor for Neo Geo AES/MVS import
//! paths (issue #960, ADR-0021 "Content, catalogue and transforms", ADR-0022 §4).
//!
//! # Overview
//!
//! `top-content` is pure Rust and does not depend on `top-rcheevos`
//! (ADR-0022 §2). This module records which `rcheevos` identification path
//! applies to each Neo Geo cartridge import path, while keeping achievement
//! identification strictly separate from `TopEmu`'s verified set identity
//! ([`Cartridge::identity`](super::Cartridge::identity), the manifest SHA-256
//! over recipe id and normalized regions).
//!
//! # Import paths (`rcheevos` `v12.5.0`)
//!
//! ```text
//! Import path          Console ID   rcheevos rule                What is hashed
//! Importer::import_set 27 (Arcade)  rc_hash_arcade               Archive filename stem (or dir name)
//! Importer::import_neo 27 (Arcade)  rc_hash_neogeo_cart          Payload bytes after 4096-byte header
//! Prepared (TOPNGPI\0) none         (no rcheevos path)           Not identifiable by rcheevos
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Arcade identification is distinct from `.neo` content hashing.**
//!    For archive/set imports (`.zip`, `.7z`, or extracted set directories),
//!    `rcheevos` `rc_hash_arcade` hashes only the filename stem (or folder name
//!    when there is no extension) with MD5 and never reads archive member
//!    bytes. For `.neo` files, `rc_hash_neogeo_cart` verifies the 4-byte
//!    `"NEO\x01"` magic, skips the 4096-byte header (so metadata fields do not
//!    affect the hash), and MD5-hashes the payload bytes after offset 4096. \[1]\[2]
//! 2. **Pinned `rcheevos` `v12.5.0` buffer vs file dispatch.**
//!    - `rc_hash_generate_from_buffer(RC_CONSOLE_ARCADE, ...)` always calls
//!      `rc_hash_neogeo_cart`, never `rc_hash_arcade`, even when a `.zip`
//!      virtual path is passed alongside a buffer (`hash.c:559-562,1399-1404`).
//!    - `rc_hash_generate_from_file` / `hash_from_file_with_readers` calls
//!      `rc_hash_neogeo_cart` only when the path extension is `.neo`
//!      (case-insensitive, `hash.c:885-886`); otherwise it calls
//!      `rc_hash_arcade` (`hash.c:888`).
//!    - A 4096-byte `"NEO\x01"` header with zero payload bytes succeeds on the
//!      buffer path (`buffer_size < header_size`, `hash_rom.c:332`) and yields
//!      the MD5 of the empty slice, whereas the file path rejects it
//!      (`size <= header_size`, `hash_rom.c:353`).
//!    - `rc_hash_neogeo_cart` hashes at most `MAX_BUFFER_SIZE` (64 MiB) of
//!      post-header payload bytes (`rc_hash_internal.h:26`, `hash_rom.c:359-363`).
//!    - `rc_hash_arcade` prepends `<parent>_` only for listed `FBNeo` subsystem
//!      folders (`hash_rom.c:77-139`); `neogeo` is not in that table, whereas
//!      `neocd` (console `56`) is. \[1]\[2]\[3]
//! 3. **Prepared images have no `rcheevos` path.** `TopEmu`'s `TOPNGPI\0`
//!    container is project-internal. Passing its bytes to
//!    `hash_from_buffer(ARCADE, ...)` fails the `"NEO\x01"` magic check, and
//!    passing its filename to `rc_hash_arcade` would invent an unrelated hash.
//!    [`AchievementIdentity::for_prepared`] marks it [`AchievementSource::Unsupported`].
//! 4. **Verified set identity stays separate.** `TopEmu`'s verified identity is
//!    [`Cartridge::identity`](super::Cartridge::identity) (manifest SHA-256 of
//!    recipe id, cartridge RAM size, and normalized region SHA-256s).
//!    Renaming an archive changes [`AchievementSource::ArcadeArchive`] without
//!    changing the verified identity; altering `.neo` header metadata changes
//!    neither; importing the same normalized cartridge via archive vs `.neo`
//!    vs prepared image keeps one verified identity while yielding three
//!    distinct [`AchievementSource`] values. Nothing in this module feeds
//!    `PreparedImage`, `Cartridge::identity`, savestate identity, or replay
//!    identity.
//! 5. **No hashing fork.** This module only classifies the import path and
//!    records the pinned parameters; actual MD5 hashing is performed by
//!    `top-rcheevos` (`crates/top-rcheevos/tests/neogeo.rs`).
//!
//! # Known unknowns
//!
//! None for the import-path classification. The 64 MiB `.neo` hash cap in
//! `rcheevos` `v12.5.0` truncates titles whose post-header payload exceeds
//! 64 MiB; that limit is upstream `rcheevos` behaviour, pinned rather than
//! changed here.
//!
//! # References
//!
//! 1. `RetroAchievements/rcheevos` `v12.5.0`
//!    (`1433173220a7eaede6a9ed7a18e94117be1821e0`),
//!    `crates/top-rcheevos/vendor/rcheevos/include/rc_consoles.h:42`
//!    (`RC_CONSOLE_ARCADE = 27`),
//!    `crates/top-rcheevos/vendor/rcheevos/src/rhash/hash.c:559-562,882-889,1216,1264,1296,1399-1404`.
//! 2. `crates/top-rcheevos/vendor/rcheevos/src/rhash/hash_rom.c:32-143`
//!    (`rc_hash_arcade`) and `hash_rom.c:311-395` (`rc_hash_neogeo_cart`).
//! 3. `crates/top-rcheevos/vendor/rcheevos/src/rhash/rc_hash_internal.h:26`
//!    (`MAX_BUFFER_SIZE = 64 * 1024 * 1024`).
//! 4. `crates/top-content/src/neogeo/neo_format.rs:157-159` (`HEADER_BYTES`,
//!    `MAGIC`) and `crates/top-content/src/neogeo/import.rs:752-771,893,1396,1461`
//!    (`file_kind`, `import_set`, `import_neo`, `import_file`).

use super::import::{Collection, FileKind, file_kind};
use super::neo_format;

/// `RetroAchievements` console ID used by `rcheevos` for arcade archives and
/// `.neo` cartridges (`RC_CONSOLE_ARCADE`).
pub const RA_CONSOLE_ARCADE: u32 = 27;

/// Leading `.neo` header bytes skipped by `rc_hash_neogeo_cart`.
pub const NEO_HEADER_BYTES: usize = neo_format::HEADER_BYTES;

/// Maximum post-header payload bytes hashed by `rcheevos` `v12.5.0`
/// (`MAX_BUFFER_SIZE = 64 MiB`).
pub const NEO_MAX_HASH_BYTES: usize = 64 * 1024 * 1024;

// Keep the `.neo` skip offset tied to the container spec constant.
const _: () = {
    assert!(NEO_HEADER_BYTES == 4096);
};

/// Which `rcheevos` identification path applies to an imported Neo Geo source.
///
/// This is intentionally separate from `TopEmu`'s verified set identity
/// ([`super::Cartridge::identity`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AchievementSource {
    /// Arcade set/archive identification (`rc_hash_arcade`): hashes the
    /// archive filename stem (or directory name if extensionless), ignoring
    /// member bytes.
    ArcadeArchive {
        /// Archive file name or directory path supplied to the importer.
        name: String,
    },
    /// `.neo` content hashing (`rc_hash_neogeo_cart`): skips the 4096-byte
    /// header and hashes the payload bytes after it (up to [`NEO_MAX_HASH_BYTES`]).
    NeoContent {
        /// Header bytes skipped before hashing (4096).
        payload_offset: usize,
        /// Maximum payload bytes hashed (64 MiB in `rcheevos` `v12.5.0`).
        max_bytes: usize,
    },
    /// No `rcheevos` identification method exists (for example, `TopEmu`'s
    /// internal `TOPNGPI\0` prepared image).
    Unsupported,
}

/// Achievement-side identification descriptor for a Neo Geo import path.
///
/// Never feeds `TopEmu`'s verified set identity, savestate identity, or replay
/// identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AchievementIdentity {
    /// `RetroAchievements` console ID (`Some(27)` for supported paths, `None`
    /// when unsupported).
    pub console_id: Option<u32>,
    /// The pinned `rcheevos` identification path.
    pub source: AchievementSource,
}

impl AchievementIdentity {
    /// Descriptor for an archive/set import ([`super::Importer::import_set`]).
    #[must_use]
    pub fn for_set(collection: &Collection<'_>) -> Self {
        Self::for_arcade_archive(collection.archive_name())
    }

    /// Descriptor for an arcade archive or directory name.
    #[must_use]
    pub fn for_arcade_archive(name: &str) -> Self {
        Self {
            console_id: Some(RA_CONSOLE_ARCADE),
            source: AchievementSource::ArcadeArchive {
                name: name.to_owned(),
            },
        }
    }

    /// Descriptor for a `.neo` container import ([`super::Importer::import_neo`]).
    #[must_use]
    pub const fn for_neo() -> Self {
        Self {
            console_id: Some(RA_CONSOLE_ARCADE),
            source: AchievementSource::NeoContent {
                payload_offset: NEO_HEADER_BYTES,
                max_bytes: NEO_MAX_HASH_BYTES,
            },
        }
    }

    /// Descriptor for `TopEmu`'s prepared image format (`TOPNGPI\0`).
    #[must_use]
    pub const fn for_prepared() -> Self {
        Self::for_unsupported()
    }

    /// Descriptor for an input with no `rcheevos` identification path.
    #[must_use]
    pub const fn for_unsupported() -> Self {
        Self {
            console_id: None,
            source: AchievementSource::Unsupported,
        }
    }

    /// Descriptor for a single file classified by [`file_kind`].
    #[must_use]
    pub fn for_file(head: &[u8]) -> Self {
        match file_kind(head) {
            FileKind::Neo => Self::for_neo(),
            FileKind::Prepared => Self::for_prepared(),
            FileKind::Other => Self::for_unsupported(),
        }
    }

    /// Whether `rcheevos` has a defined identification path for this source.
    #[must_use]
    pub const fn is_supported(&self) -> bool {
        self.console_id.is_some()
    }

    /// Whether identification hashes container content bytes (`.neo`) rather
    /// than an archive filename stem.
    #[must_use]
    pub const fn is_content_hashed(&self) -> bool {
        matches!(self.source, AchievementSource::NeoContent { .. })
    }

    /// The arcade archive/directory name when this is an arcade import.
    #[must_use]
    pub fn arcade_name(&self) -> Option<&str> {
        match &self.source {
            AchievementSource::ArcadeArchive { name } => Some(name.as_str()),
            AchievementSource::NeoContent { .. } | AchievementSource::Unsupported => None,
        }
    }
}
