// SPDX-License-Identifier: MPL-2.0
//! Read-only Atari Lynx `160 × 102` 4-bpp buffer viewer snapshots, `$GBR`
//! palette expansion, collision-ID colour ramp, and double-buffer flip log
//! projected at the session boundary (`#419`, ADR-0027 §§11.3, 12.2).

use alloc::{boxed::Box, vec::Vec};

use crate::Time;

/// Canonical Atari Lynx buffer width in pixels.
pub const LYNX_BUF_WIDTH: usize = 160;
/// Canonical Atari Lynx buffer height in scanlines.
pub const LYNX_BUF_HEIGHT: usize = 102;
/// Bytes per scanline at 4 bpp (two pixels per byte: high nibble even, low nibble odd).
pub const LYNX_BUF_STRIDE: usize = LYNX_BUF_WIDTH / 2;
/// Total byte size of one `160 × 102` 4-bpp Lynx buffer (`80 × 102 = 8,160`).
pub const LYNX_BUF_BYTES: usize = LYNX_BUF_STRIDE * LYNX_BUF_HEIGHT;
/// Total pixel count of one `160 × 102` Lynx buffer (`16,320`).
pub const LYNX_BUF_PIXELS: usize = LYNX_BUF_WIDTH * LYNX_BUF_HEIGHT;
/// Maximum number of retained buffer-flip events in [`LynxBufferFlipLog`].
pub const MAX_LYNX_BUFFER_FLIPS: usize = 256;

/// Sixteen distinct, high-contrast RGB888 colours for Suzy collision IDs `0..=15`.
///
/// ID `0` uses a dark neutral background so untouched cells recede while active
/// collision IDs `1..=15` remain visually distinct across adjacent indices.
pub const LYNX_COLLISION_PALETTE: [[u8; 3]; 16] = [
    [16, 18, 24],    // 0: empty / no collision
    [230, 57, 70],   // 1: crimson red
    [42, 199, 105],  // 2: emerald green
    [58, 134, 255],  // 3: azure blue
    [255, 209, 102], // 4: golden yellow
    [217, 70, 239],  // 5: magenta
    [0, 212, 224],   // 6: cyan
    [255, 127, 17],  // 7: orange
    [155, 93, 229],  // 8: violet
    [163, 230, 53],  // 9: electric lime
    [255, 112, 166], // 10: rose pink
    [20, 184, 166],  // 11: teal
    [253, 186, 116], // 12: warm peach
    [147, 197, 253], // 13: sky blue
    [196, 181, 253], // 14: lavender
    [248, 250, 252], // 15: near-white
];

/// Mask a raw Mikey `DISPADR` register value to its 4-byte aligned effective
/// display base (`DISPADR & $FFFC`, per `crates/top-mikey/src/lib.rs` §3.2).
#[must_use]
pub const fn align_dispadr(raw: u16) -> u16 {
    raw & 0xfffc
}

/// Expand one 12-bit Mikey `$GBR` colour (`bits 11..8 = G`, `7..4 = B`, `3..0 = R`)
/// into RGB888 via pure integer `nibble * 17` scaling (ADR-0027 §11.1, zero floats).
#[must_use]
pub const fn expand_gbr_rgb888(gbr: u16) -> [u8; 3] {
    let [bluered, green] = gbr.to_le_bytes();
    let r = (bluered & 0x0f) * 17;
    let g = (green & 0x0f) * 17;
    let b = (bluered >> 4) * 17;
    [r, g, b]
}

/// Expand all 16 Mikey 12-bit `$GBR` palette entries into RGB888 using
/// [`expand_gbr_rgb888`].
#[must_use]
pub const fn expand_gbr_palette_rgb888(palette_gbr: &[u16; 16]) -> [[u8; 3]; 16] {
    let mut rgb = [[0u8; 3]; 16];
    let mut i = 0;
    while i < 16 {
        rgb[i] = expand_gbr_rgb888(palette_gbr[i]);
        i += 1;
    }
    rgb
}

/// Deterministic high-contrast RGB888 colour for Suzy collision number `id & 0x0F`.
#[must_use]
pub fn collision_id_rgb888(id: u8) -> [u8; 3] {
    LYNX_COLLISION_PALETTE[usize::from(id & 0x0f)]
}

/// Which 64 KiB physical DRAM region the Atari Lynx buffer viewer inspects.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum LynxBufferFollowMode {
    /// Arbitrary 64 KiB DRAM base address (wraps cleanly modulo `$10000`),
    /// rendered with Mikey's live `$GBR` palette.
    Custom(u16),
    /// Auto-follow Mikey's displayed buffer (`DISPADR & $FFFC`), rendered with
    /// Mikey's live `$GBR` palette.
    #[default]
    DispAdr,
    /// Auto-follow Suzy's video draw buffer (`VIDBAS`), rendered with Mikey's
    /// live `$GBR` palette.
    VidBas,
    /// Auto-follow Suzy's collision buffer (`COLLBAS`), colourised by 4-bit
    /// collision number via [`LYNX_COLLISION_PALETTE`].
    CollBas,
}

impl LynxBufferFollowMode {
    /// True when this mode displays Suzy's collision buffer coloured by collision ID.
    #[must_use]
    pub const fn is_collision(self) -> bool {
        matches!(self, Self::CollBas)
    }

    /// Corresponding tracked hardware register when in an auto-follow mode, or
    /// `None` for [`Self::Custom`].
    #[must_use]
    pub const fn tracked(self) -> Option<LynxTrackedBuffer> {
        match self {
            Self::Custom(_) => None,
            Self::DispAdr => Some(LynxTrackedBuffer::DispAdr),
            Self::VidBas => Some(LynxTrackedBuffer::VidBas),
            Self::CollBas => Some(LynxTrackedBuffer::CollBas),
        }
    }
}

/// Hardware base-address register tracked frame-by-frame for double-buffer flips.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum LynxTrackedBuffer {
    /// Mikey displayed buffer (`DISPADR & $FFFC`).
    DispAdr,
    /// Suzy video draw buffer (`VIDBAS`).
    VidBas,
    /// Suzy collision buffer (`COLLBAS`).
    CollBas,
}

impl LynxTrackedBuffer {
    /// All three hardware buffer-base registers in display / draw / collision order.
    pub const ALL: [Self; 3] = [Self::DispAdr, Self::VidBas, Self::CollBas];

    /// Matching [`LynxBufferFollowMode`] for this tracked register.
    #[must_use]
    pub const fn follow_mode(self) -> LynxBufferFollowMode {
        match self {
            Self::DispAdr => LynxBufferFollowMode::DispAdr,
            Self::VidBas => LynxBufferFollowMode::VidBas,
            Self::CollBas => LynxBufferFollowMode::CollBas,
        }
    }
}

/// One observed frame-to-frame base-address flip for `DISPADR`, `VIDBAS`, or `COLLBAS`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxBufferFlipEvent {
    /// Register whose effective base address changed.
    pub buffer: LynxTrackedBuffer,
    /// Effective base address on the preceding tracked frame.
    pub previous_base: u16,
    /// Effective base address on `frame`.
    pub new_base: u16,
    /// Lynx field/frame index at which the flip was observed.
    pub frame: u64,
    /// Exact Lynx timeline cut at which the flip was observed.
    pub at: Time,
}

/// Per-register double-buffer tracking state across completed frames.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LynxBufferTrackState {
    /// Effective base address sampled on the most recent frame.
    pub current_base: Option<u16>,
    /// Effective base address from the frame immediately preceding the most recent sample.
    pub previous_base: Option<u16>,
    /// Frame index of the most recent observed flip, if any.
    pub last_flip_frame: Option<u64>,
    /// True when the most recent sampled frame changed base address vs the prior frame.
    pub flipped_last_frame: bool,
    /// Total flips observed for this register in the current tracking epoch.
    pub flip_count: u64,
}

/// Owned snapshot of the bounded frame-by-frame Atari Lynx buffer flip tracker.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LynxBufferFlipLog {
    /// Whether frame-by-frame flip tracking is currently enabled.
    pub enabled: bool,
    /// Discontinuity epoch bumped on clear, reset, load, or rewind.
    pub epoch: u64,
    /// Tracking summary for `DISPADR` (`& $FFFC`).
    pub dispadr: LynxBufferTrackState,
    /// Tracking summary for Suzy `VIDBAS`.
    pub vidbas: LynxBufferTrackState,
    /// Tracking summary for Suzy `COLLBAS`.
    pub collbas: LynxBufferTrackState,
    /// Bounded flip events, oldest first (at most [`MAX_LYNX_BUFFER_FLIPS`]).
    pub events: Vec<LynxBufferFlipEvent>,
    /// Number of oldest flip events evicted after reaching capacity.
    pub dropped: u64,
}

impl LynxBufferFlipLog {
    /// Return the per-register tracking summary for `buffer`.
    #[must_use]
    pub const fn state_for(&self, buffer: LynxTrackedBuffer) -> LynxBufferTrackState {
        match buffer {
            LynxTrackedBuffer::DispAdr => self.dispadr,
            LynxTrackedBuffer::VidBas => self.vidbas,
            LynxTrackedBuffer::CollBas => self.collbas,
        }
    }
}

/// Read-only `160 × 102` 4-bpp Atari Lynx buffer snapshot captured without side effects.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxBufferView {
    /// Buffer width in pixels (`160`).
    pub width: u32,
    /// Buffer height in scanlines (`102`).
    pub height: u32,
    /// Byte stride per scanline (`80`).
    pub stride: u32,
    /// Effective 16-bit base address (`DISPADR & $FFFC` for `DispAdr`; exact value otherwise).
    pub base: u16,
    /// Unmasked register value (`DISPADR` before `& $FFFC`; equal to `base` otherwise).
    pub raw_base: u16,
    /// Mikey's VBlank-line-2 latched display base (`& $FFFC`), for live-vs-latched inspection.
    pub latched_dispadr: u16,
    /// Follow mode used to select `base` and palette decoding.
    pub follow: LynxBufferFollowMode,
    /// True when decoded with [`LYNX_COLLISION_PALETTE`] (`CollBas`), false for live `$GBR`.
    pub is_collision: bool,
    /// Live Mikey `DISPCTL.1` (`FLIP`) bit at the snapshot cut.
    pub dispctl_flip: bool,
    /// Lynx field/frame counter at the snapshot cut.
    pub frame: u64,
    /// True when the followed register's effective base changed vs the previous tracked frame.
    pub flipped: bool,
    /// Previous frame's effective base address when flip tracking is active for this mode.
    pub previous_base: Option<u16>,
    /// Live Mikey 12-bit `$GBR` palette (`bits 11..8 = G`, `7..4 = B`, `3..0 = R`).
    pub palette_gbr: [u16; 16],
    /// Active 16-entry RGB888 lookup table used to expand `pixels_rgba`.
    pub palette_rgb: [[u8; 3]; 16],
    /// Raw 4-bpp bytes (`8,160` bytes) read from physical 64 KiB DRAM wrapping modulo `$10000`.
    pub raw: Box<[u8]>,
    /// Decoded row-major RGBA8888 pixels (`160 × 102 × 4 = 65,280` bytes).
    pub pixels_rgba: Box<[u8]>,
}

impl LynxBufferView {
    /// 4-bit pen index or collision ID (`0..=15`) at pixel `(x, y)`.
    ///
    /// Atari Lynx 4-bpp buffers pack the even pixel (`x & 1 == 0`) in the high
    /// nibble (`byte >> 4`) and the odd pixel (`x & 1 == 1`) in the low nibble
    /// (`byte & 0x0F`).
    #[must_use]
    pub fn index_at(&self, x: usize, y: usize) -> Option<u8> {
        if x >= LYNX_BUF_WIDTH || y >= LYNX_BUF_HEIGHT {
            return None;
        }
        let byte = *self.raw.get(y * LYNX_BUF_STRIDE + (x >> 1))?;
        Some(if x & 1 == 0 { byte >> 4 } else { byte & 0x0f })
    }

    /// Decoded RGB888 colour `[R, G, B]` at pixel `(x, y)`.
    #[must_use]
    pub fn pixel_rgb(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        let [red, green, blue, _] = self.pixel_rgba(x, y)?;
        Some([red, green, blue])
    }

    /// Decoded RGBA8888 colour `[R, G, B, A]` at pixel `(x, y)`.
    #[must_use]
    pub fn pixel_rgba(&self, x: usize, y: usize) -> Option<[u8; 4]> {
        if x >= LYNX_BUF_WIDTH || y >= LYNX_BUF_HEIGHT {
            return None;
        }
        let offset = (y * LYNX_BUF_WIDTH + x) * 4;
        let slice = self.pixels_rgba.get(offset..offset + 4)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }
}
