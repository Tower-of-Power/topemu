// SPDX-License-Identifier: MPL-2.0
//! Visual K1GE / K2GE graphics viewer for the Neo Geo Pocket debugger workspace
//! (F-NGP-DBG-UI2).
//!
//! Renders the tile sheet, Plane 1 and Plane 2 maps with scroll and window
//! overlays, sprite chains, and native / compatibility / monochrome palettes
//! from the headless [`top_host_api::NgpVideoView`] snapshot (`#348`). Every
//! view is read-only and reuses the existing viewer widgets in `top-ui`.
mod decode;
mod view;

pub use view::{Page, Save, Viewer};
