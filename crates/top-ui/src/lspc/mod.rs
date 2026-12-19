// SPDX-License-Identifier: MPL-2.0
//! LSPC viewer for the Neo Geo family (T-NEO-DBG3).
//!
//! The desktop debugger shows it when the probe answers `Probe::lspc`. Neo Geo CD
//! does. A cartridge session fills the same snapshot from its board peeks, and
//! these pages paint either one. Every read is a peek.
mod decode;
mod view;

pub(crate) use view::Picture;
pub use view::{Page, Save, Viewer};
