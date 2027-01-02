// SPDX-License-Identifier: MPL-2.0
//! Host-side cartridge launch helpers and typed firmware diagnostics.

pub mod a2600;
pub mod a5200;
pub mod a7800;
pub mod a8;
/// The Atari 5200 cold-entry types its hosts name.
pub use top_core::a5200 as a5200_board;
pub(crate) mod catalogue;
pub mod channelf;
/// `ColecoVision`: board, firmware image and controllers.
pub mod coleco;
pub mod dc;
pub mod gb;
pub mod gba;
pub mod intv;
pub mod jag;
pub mod ld;
pub mod lynx;
/// Mega CD, 32X CD and Mega LD.
pub mod mcd;
pub mod md;
pub mod n64;
pub mod neogeo;
pub mod nes;
/// Neo Geo Pocket and Pocket Color.
pub mod ngp;
pub mod odyssey;
pub mod pce;
/// PC-FX and PC-FXGA.
pub mod pcfx;
pub mod psx;
/// Movies of every family, opened from files.
pub mod replay;
pub mod sh2;
pub mod sms;
pub mod snes;
pub(crate) mod tower;
pub mod vb;
pub mod vb_pack;
pub mod x32;
