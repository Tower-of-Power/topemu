// SPDX-License-Identifier: MPL-2.0
//! Frozen CART v3 MD+ state; never change this layout.
use top_state::pod_struct;
/// Playback intent for P3 to extend with a PCM cursor. Tags are explicit policy:
/// source 0 none / 1 track / 2 range; play 0 stopped / 1 playing / 2 paused /
/// 3 ended; loop provenance 0 command / 1 CUE. Fade is a request, not elapsed PCM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent overlay, busy, loop and diagnostic latches.
pub(crate) struct StateV3 {
    pub firmware: u8,
    pub overlay: bool,
    pub command: u16,
    pub pending: bool,
    pub completion_tick: u64,
    pub parameters: [u8; 12],
    pub response: u16,
    pub shared: [u8; 2048],
    pub source: u8,
    pub track: u8,
    pub start_sector: u32,
    pub end_sector: u32,
    pub looping: bool,
    pub loop_sector: u32,
    pub loop_from_cue: bool,
    pub play: u8,
    pub volume: u8,
    pub fade_sectors: u8,
    pub fade_start_tick: u64,
    pub fade_start_volume: u8,
    /// Sticky opcode capability bits, including unavailable firmware commands.
    pub unsupported: [u8; 32],
    pub rejected_busy: u32,
    pub invalid_requests: u32,
    /// Frozen layout marker with no meaning: once the activation flag of a
    /// retired provisional model. Always true for an installed profile.
    pub hack_active: bool,
    /// Attachment diagnostic, recomputed from live immutable metadata on load.
    /// True means the bound track projection is missing; play cannot select it.
    pub tracks_not_installed: bool,
}
pod_struct!(StateV3 { 1 => firmware: u8, 2 => overlay: bool, 3 => command: u16,
    4 => pending: bool, 5 => completion_tick: u64, 6 => parameters: [u8; 12],
    7 => response: u16, 8 => shared: [u8; 2048], 9 => source: u8 => 0..3,
    10 => track: u8 => 0..100, 11 => start_sector: u32, 12 => end_sector: u32,
    13 => looping: bool, 14 => loop_sector: u32, 15 => loop_from_cue: bool,
    16 => play: u8 => 0..4, 17 => volume: u8, 18 => fade_sectors: u8,
    20 => unsupported: [u8; 32], 21 => rejected_busy: u32,
    22 => invalid_requests: u32, 23 => hack_active: bool, 24 => fade_start_tick: u64,
    25 => fade_start_volume: u8, 26 => tracks_not_installed: bool });
