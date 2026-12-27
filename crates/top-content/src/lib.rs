// SPDX-License-Identifier: MPL-2.0
//! File and archive loading at the host boundary.
//!
//! Disc import lives here. The core receives a finished [`ResidentDisc`]'s
//! `CdToc` and never a path, a codec, or a filesystem object.

pub mod arcade;
mod archive;
mod classify;
mod content_id;
mod disc;
/// The Atari 2600 cartridge resolver, for hosts that may not depend on
/// `top-cart` directly (ADR-0020, "Resolution and firmware").
pub mod a2600 {
    pub use top_cart::a2600::{CatalogueEntry, MapperSource, ResolveError, classify};
    pub use top_cart::{A2600MapperError as MapperError, A2600Scheme as Scheme};
}
/// Why a Virtual Boy game pak cannot be plugged in, and its usual save size.
pub mod vb {
    pub use top_cart::vb::{DEFAULT_RAM_BYTES, PakError};
    pub use top_core::vb::LaunchError;
}
/// The Channel F cartridge reader and firmware, shared by every host.
pub mod channelf {
    pub use top_core::channelf::{Firmware, Image, ImageError, Model, load_cartridge};
}
/// The Nintendo 64 cartridge image and its header, shared by every host.
pub mod n64 {
    pub use top_cart::n64::{
        DeclaredSave, Television, declared_save, in_console_order, television,
    };
}
/// Atari 5200 resolver and mounted cartridge, shared by every host.
pub mod a5200 {
    pub use top_cart::a5200::{
        CATALOGUE_SCHEMA, CartState, Cartridge, CartridgeError, Fact, HeaderEvidence,
        HeaderRejection, Hotspot, Introspect, Provenance, Resolution, ResolveError, Scheme, Window,
        facts, lookup_sha1, resolve,
    };
}

pub mod facts;
pub mod floppy;
pub mod gba;
pub mod gsf;
pub mod intv;
pub mod jag_host;
mod locator;

/// The Atari Lynx cartridge resolver, for hosts that may not depend on
/// `top-cart` directly (ADR-0027 §6.2, "Single shared resolver").
pub mod lynx {
    pub use top_cart::lynx::{
        BOOT_ROM_LEN, BOOT_ROM_SHA1, Bank, BankKind, BoardProfile, BootMode, CatalogueEntry,
        CatalogueStatus, Eeprom, EepromChip, EepromOrg, Foreign, Format, Geometry, HeaderError,
        Model, RawBootProbe, ResolveError, ResolveOptions, Resolved, Rotation, SaveError,
        SaveImport, SaveWarning, SdApi, Warning, classify_sha1, has_bll_signature, lookup_sha1,
        probe_raw_boot, resolve,
    };
}
pub mod firmware;
mod identify;
pub mod marty;
pub mod mmi;
pub mod neogeo;
pub mod nes;
pub mod odyssey2;
pub mod pack;
pub mod patch;
pub mod patch_file;
pub mod pce;
pub mod pcfx;
pub mod pyuta;
mod region;
pub mod rom_overlay;
pub mod snes;
mod snes_msu1;

pub use archive::{
    ArchiveError, ArchiveFormat, ArchiveScan, CartridgeKind, MAX_ARCHIVE_ENTRIES,
    MAX_INITIAL_MISSES, MAX_ROM_CANDIDATES, Member, MemberId, Source, jaguar_headerless,
    read_prefix,
};
pub use classify::{DiscClass, classify_disc};
pub use content_id::{ContentId, MediumId, MediumScheme, Profile};
pub use disc::operafs;
pub use disc::{
    AudioCounts, CANON_SCHEMA, DECODER, DECODER_FEATURES, DECODER_OPTIONS, DiscCandidates,
    DiscError, DiscEvidence, DiscFamily, DiscFileProbe, DiscIdentification, DiscManifest,
    ErrorKind, FILE_META_BOUND, FRAME_CACHE_BYTES, FileRecord, FilesReport, GamesExpressEvidence,
    INDEX_META_BOUND, ImportOptions, IndexPoint, IsoDiagnostic, METADATA_CAP, ManifestTrack,
    MdPlusLoop, MdPlusPack, MdPlusTrack, NORMALIZER_MATH, OperaAvatar, OperaDiagnostic,
    OperaDirectoryEntry, OperaIndex, OperaLabelProvenance, OperaProbe, OperaSectorMatch,
    OperaSectorRole, OperaVolumeLabel, OperaVolumeSummary, OverlayError, OverlayProblem,
    PCM_POLICY, PairedDisc, PceCdEvidence, PcfxBoard, PcfxBootRecord, PcfxBootVerdict, PcfxDisc,
    PcfxRecordFault, PlacedFile, Placement, Provenance, RESIDENT_CAP, ResidentDisc, SCRATCH_CAP,
    SECTOR_BYTES, SESSION_SCHEMA, SUBCODE_POLICY, SegaDiscTargetHint, SessionCatalogue,
    SessionDiagnostic, StreamOptions, TRACK_META_BOUND, TRIM_POLICY, TextRecord, TrimRecord,
    VORBIS_TRIM_POLICY, cue_bin_members, cue_watch_paths, disc_read_time, identify_disc,
    import_cooked_iso, import_cue, import_mdplus_cue, import_pro_cue, open_paired_disc,
    overlay_disc, overlay_disc_with_report, playstation_lead_in, probe_disc, probe_disc_file,
    read_disc_playlist, stream_disc,
};
pub use disc::{CdiEvidence, dreamcast_area_symbols, dreamcast_boot_sector};
pub use disc::{GamePreload, PreloadFallback};
pub use identify::{
    AtariChoice, AtariResolution, AtariResolveError, CartridgeLaunch, DeclaredSystem, Family,
    FamilyCandidates, FamilyChoice, FamilyError, FamilyProvenance, FamilyResolution, Foreign, HEAD,
    PBC_KEY, PBC_LABEL, ROM_EXTENSIONS, SmsImageFormat, SmsPayloadError, XegsCartFact,
    has_rom_extension, identify, identify_family, resolve_atari_cartridge, sms_payload,
};
pub use locator::{BuiltInId, Locator};
pub use region::{cartridge_region, preferred_region};
pub use top_cart::{a8, jaguar, lynx::has_bll_signature, releases::is_catalogued_release};
/// Nintendo Sound Format (`NSF` / `NSF2` / `NSFe`) parser re-export for host callers.
pub use top_music::nsf;

mod xband;
pub use xband::{is_xband, read_xband_game, read_xband_pair, xband_compatible};

/// Checked stereo PCM access for host-side players. Reads may block on media.
pub struct CddaReader(top_core::CdToc);

impl CddaReader {
    #[must_use]
    pub fn new(toc: top_core::CdToc) -> Self {
        Self(toc)
    }

    /// # Errors
    /// Rejects data sectors, out-of-range frames and media faults.
    pub fn sector(&self, at: u32) -> Result<Box<[u8; 2352]>, String> {
        let mut frame = top_core::Frame::default();
        self.0
            .read_normalized(at, &mut frame)
            .map_err(|e| e.reason)?;
        if frame.kind != top_core::SectorKind::Audio {
            return Err("Expected an audio sector.".into());
        }
        Ok(Box::new(frame.raw))
    }
}
