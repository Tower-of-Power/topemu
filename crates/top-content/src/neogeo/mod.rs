// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge content at the host boundary.
//!
//! [`prepared`] is the on-disk form of a normalized cartridge image and [`load`]
//! verifies one into a [`Cartridge`] with typed errors (I-NG-PREP1). [`import`]
//! identifies a user's set or `.neo` file against the catalogue and builds the
//! image (F-NG-CONTENT). [`import_path`] does it for a file and the archives next
//! to it. [`export`] writes a resolved cartridge back as `.neo`
//! and refuses one the format cannot hold (F-NG-NEO). [`recipe`] and [`inventory`] read the two catalogue
//! layers from `data/neogeo/`, which `tools/neogeo_catalogue.py` generates.
//! Later cuts add the load transforms next to them. The per-board firmware rows
//! are in `crate::firmware::neogeo`.
//!
//! The cartridge content specification (S-NG-CART, issue #840) is in the module
//! headers of [`layout`] (regions, load operations, byte order), [`catalogue`]
//! (two catalogue layers and set layouts) and [`neo_format`] (the `.neo`
//! container). The runtime mapping is in `top-cart::neogeo`.

pub mod achievements;
mod bootleg;
pub mod catalogue;
pub mod cmc;
pub mod export;
mod files;
pub mod import;
pub mod inventory;
pub mod k2k2;
pub mod kof98;
pub mod layout;
pub mod load;
pub mod music;
pub mod neo_format;
pub mod patches;
pub mod pcm2;
pub mod prepared;
pub mod pvc;
pub mod qualify;
pub mod qualify_rows;
pub mod recipe;
pub mod sma;

pub use achievements::{
    AchievementIdentity, AchievementSource, NEO_HEADER_BYTES, NEO_MAX_HASH_BYTES, RA_CONSOLE_ARCADE,
};
pub use cmc::{
    CMC50_M1_KEY_SPAN, CMC50_M1_SIZE, CmcChip, CmcError, CmcTitle, CmcTransform, apply_cmc_c,
    apply_cmc50_m1, derive_cmc_s,
};
pub use export::{ExportError, Exporter, Needs, NeoMetadata, RegionFault};
pub use files::import_path;
pub use import::{
    Collection, Conflict, DirStore, EntryInfo, FileKind, ImportError, Imported, Importer,
    MemberStore, MemoryStore, SUPPORTED_DEVICES, UNIDENTIFIED_RECIPE, Unsupported, ZipStore,
    file_kind,
};
pub use inventory::Inventory;
pub use k2k2::{
    K2K2_BLOCK_BYTES, K2K2_ORDER_A_BASE, K2K2_ORDER_A_SPAN, K2K2_ORDER_BC_SPAN, K2k2Error,
    K2k2Order, apply_k2k2_p,
};
pub use kof98::{Kof98TransformError, descramble_p as descramble_kof98_p};
pub use neo_format::{NeoError, NeoFile};
pub use patches::{
    PatchedImportError, RegionPatch, RegionPatchError, RegionPatchVerification,
    apply_cartridge_patches, apply_region_patch, apply_region_patches,
};
pub use pcm2::{
    PCM2_V2_SPAN, Pcm2Error, Pcm2Transform, Pcm2V1BlockSize, Pcm2V2Variant, apply_pcm2,
    apply_pcm2_v1, apply_pcm2_v2,
};
pub use pvc::{PVC_P_8M_BYTES, PVC_P_9M_BYTES, PvcError, PvcTransform, apply_pvc_p};
pub use recipe::{
    Catalogue, CatalogueError, LINK_DEVICE_TOKEN, LINKABLE_BOARD, LINKABLE_SETS, NameError,
    QualStatus, Recipe, Resolved, Support, Via, name_key,
};
pub use sma::{
    P_BYTES as SMA_P_BYTES, SmaTransformError, SmaVariant, descramble_p as descramble_sma_p,
    parse_token as parse_sma_p_token,
};
pub use top_cart::neogeo::LinkProfile;

pub use load::{Cartridge, LoadError, MAX_IMAGE_BYTES, REQUIRED_REGIONS};
pub use music::{
    MusicExportError, cartridge_from_music, export_music_cartridge, export_music_neo,
    music_cartridge,
};
pub use prepared::{
    FORMAT_VERSION, MAGIC, Manifest, ManifestEntry, PreparedError, PreparedImage, RECIPE_MAX,
    Region,
};
