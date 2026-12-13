// SPDX-License-Identifier: MPL-2.0
//! Mega CD uses the shared RF5C164 device and keeps its bus and clock scheduling here.
pub use top_audio::rf5c164::CONTRACT_VERSION;
pub(super) use top_audio::rf5c164::{FRAME_EDGES, Pcm};
