//! Hudson `HuC6260` and `HuC6260A` Video Color Encoder (VCE).
//!
//! # Used in
//!
//! PC Engine, TurboGrafx-16, `SuperGrafx` and their CD and `LaserActive`
//! configurations. PC-FX uses the separate `HuC6261`. \[1]\[2]\[8]
//!
//! # Overview
//!
//! The VCE divides the board master oscillator down to the VDC dot clock,
//! generates sync, and translates the video bus's 9-bit palette indices to
//! color. The `SuperGrafx` routes the selection of its two VDCs through the
//! VPC before this lookup. At this boundary keep the master-clock extent
//! of each pixel span and the color code that applied when it was emitted.
//! Raw GRB333 and colorburst state are sufficient for digital rendering
//! and preserve the inputs for a later analog decoder. \[1]\[2]\[3]\[4]\[8]
//!
//! # Register / port map
//!
//! Byte offsets within the eight-byte aperture below. PC Engine bank $FF
//! maps this aperture repeatedly through offsets $0400–$07FF. Offsets
//! $01, $06 and $07 are unused. The inactive read lanes drive $FF in the
//! PCE reference. \[1] H6-2–H6-5 \[2]\[3]
//!
//! ```text
//! Offset  Write mask  Read                       Write
//! $00     $87         $FF                        CR: D1–0 dot clock,
//!                                                D2 frame length,
//!                                                D7 strip colorburst
//! $01     $00         $FF                        Ignored
//! $02     $FF         $FF                        CTA D7–0
//! $03     $01         $FF                        CTA D8
//! $04     $FF         CTR D7–0                    CTW D7–0
//! $05     $01         $FE | CTR D8, advance CTA  CTW D8, advance CTA
//! $06–07  $00         $FF                        Ignored
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Color table (official, read-fill consensus).** The 512 entries
//!    each store nine bits: G is bits 8–6, R bits 5–3, B bits 2–0.
//!    A palette entry is `(G << 6) | (R << 3) | B`. Each of the two
//!    halves has 16 palettes of 16 entries, with $000–0FF for BG and
//!    $100–1FF for sprites. Color nibble zero is resolved in the
//!    VDC/VPC path before lookup. Plain empty active video selects
//!    $000 and border selects $100. CPU reads still see every stored
//!    entry independently, including the other zero-color entries.
//!    Low and high data writes each immediately change just their
//!    own lane in the selected palette word. There is no two-byte
//!    latch or commit protocol. High data reads and writes use the
//!    old CTA, then increment CTA modulo $200. Low data accesses and
//!    either CTA lane write never increment. The upper seven data
//!    bits read as ones on the high data lane. Reset starts the
//!    reference at CTA=0, /4, 262 lines, with colorburst on and RAM
//!    initialized by the board. \[1] H6-2–H6-5 \[2]\[3]\[4]
//!
//! 2. **CPU port contention and mid-line palette effects.** Palette
//!    changes can split a line at the write time. Independent low and
//!    high writes can leave a visible intermediate color. `MacDonald`
//!    reports snow on active-display data reads and writes. Furrtek's
//!    die inspection and palette experiment identify a CPU-priority
//!    mux on the lookup path: the CPU's palette access can displace the
//!    video lookup, including accesses to entries unrelated to the
//!    on-screen pixel. This is separate from changing the color of an
//!    entry selected later in the line. The precise disturbed dots and
//!    their output value are U-1631. Follow Mesen2's digital contract:
//!    commit the preceding video spans through the access time, do
//!    each byte's update, then use the new table for following spans.
//!    The reference models the palette update without bus-contention
//!    snow. (Hardware evidence for arbitration, single-source Mesen2
//!    for exact digital policy.) \[2]\[5]\[6]
//!
//! 3. **Dot modes and horizontal timing (consensus dividers, measured
//!    line period).** DCC=0 gives /4 (5.3693175 MHz), 1 gives /3
//!    (7.15909 MHz), and 2 or 3 gives /2 (10.738635 MHz) from the
//!    nominal 21.477270 MHz oscillator. The physical /HSYNC is low
//!    for 237 master clocks and high for 1128, independent of divider.
//!    With the /HSYNC rising edge as line origin it falls at h=1128
//!    and rises again at the 1365-clock rollover. The Mesen2 VDC
//!    internal phase convention at rollover is in the parent module.
//!    Apply a change of divider at the control write after bringing
//!    both VDCs' pixel outputs current. Intervals already scheduled in
//!    master clocks keep their outstanding time in the reference.
//!    Use the new d for subsequent conversions and the remaining
//!    span. In particular, keep the 1365-clock master line running.
//!    Phase of the first new-speed dot is U-1632. \[1] H6-3 \[2]\[3]\[4]\[9]
//!
//! 4. **Vertical timing and control writes (consensus line counts,
//!    single-source Mesen2 mid-frame changes).** CR D2 chooses 262
//!    (clear) or 263 (set) lines, giving 357630 or 358995 master
//!    clocks and approximately 60.05 or 59.83 Hz. In the baseline
//!    the write immediately changes N. Complete the current line,
//!    increment the line number, and wrap on reaching or exceeding
//!    the new N. A 262→263 write before rollover can add a line in
//!    that frame, and a 263→262 write before entering line 262 can
//!    omit it. If line 262 is already in progress, it completes before
//!    the short-frame wrap. The VDC checks its sync at line N−3 and
//!    fallback `VBlank` at N−2 using the current N at each edge.
//!    Changing N does not replay a threshold already passed. Geargrafx
//!    latches D2 at frame wrap, while Mednafen uses D2 to choose the
//!    interval when the next VSYNC timing period is armed. The nominal
//!    low VSYNC pulse covers three lines. The exact transition edge
//!    relative to /HSYNC and the physical D2 sample point are U-1632.
//!    \[2]\[3]\[4]\[7]\[9]
//!
//!    D7 strips composite colorburst. Preserve the palette's GRB data
//!    when it changes. Mesen2 applies immediate grayscale to the
//!    active picture path, using 0.299 R + 0.587 G + 0.114 B in its
//!    display filter (RGB channels first expanded to 0–255). Its
//!    border, layer-disabled and VPC no-source fallback paths carry
//!    only GRB. The wiki and capture notes describe frame/line phase
//!    changes in composite when D2 is set, including alternating
//!    chroma phase. Those analog artifacts and D7 across RGB and
//!    composite are U-1632. CR bits 3–6 have no digital behavior in
//!    the baseline. \[2]\[3]\[4]\[7]\[9]
//!
//! 5. **Picture and output spans (single-source Mesen2 presentation).**
//!    VDC HDW/VDW determine which samples are picture and the rest of
//!    the drawable line is border. The VCE line total determines when
//!    a line ends. At a constant divider the pinned reference supplies
//!    floor(1365/d) complete dot intervals per line. Keep raw spans
//!    distinct from the optional display viewport. The pinned viewport
//!    with its default 18 slow-clock dots of lateral overscan per side
//!    uses the following half-open dot intervals, with x=0 at the VDC's
//!    external line origin. Its 242 rows are raw lines 14–255 inclusive.
//!    Reference presentation publishes the captured rows on entering
//!    line 256. The physical frame wraps later at line N. The VDC's
//!    clock, IRQ and VRAM behavior must continue through uncropped rows.
//!    \[3]\[4]
//!
//!    ```text
//!    d   Complete dots/line  Nominal unpadded slice  With reference overscan
//!    4   341                 [48, 304)               [30, 322)
//!    3   455                 [72, 413)               [48, 437)
//!    2   682                 [120, 632)              [84, 668)
//!    ```
//!
//!    Represent successive spans within a line with their actual divider
//!    and master-clock timestamps so changes in clock or palette keep
//!    their raster positions. A single nominal width or row-level clock
//!    tag alone cannot describe a split line. For mid-line restoration
//!    preserve CR, divider/phase, line and frame timing, CTA, palette,
//!    and the progress of the current output span. \[2]\[3]\[4]
//!
//! # Known unknowns
//!
//! - U-1631 — palette-port snow duration and bus output during the conflict.
//! - U-1632 — control-write sampling, dot and sync phase, and analog chroma.
//!
//! # References
//!
//! 1. Hudson Soft, [HuC6260 CMOS Video Color Encoder Manual], §§2.1–2.5.
//! 2. `SourMesen`, [Mesen2] at `20ba206cef5ba207c21203176d02cb9f43dda9fb`.
//!    `Core/PCE/PceVce.cpp:10–94`, `Core/PCE/PceMemoryManager.cpp:210–218,268–276`.
//! 3. Same revision, `Core/PCE/PceConstants.h:7–44`,
//!    `Core/PCE/PceVdc.cpp:731–797,873–979`,
//!    `Core/PCE/PceVpc.cpp:194–302`, `Core/PCE/PceDefaultVideoFilter.h:107–126,164–210`.
//! 4. drhelius, [Geargrafx] at `9e871983493275a77c56829a33d432d940e18f39`.
//!    `src/huc6260.h:27–31,225–240`, `src/huc6260.cpp:220–323`,
//!    `src/huc6260_inline.h:56–243,562–576`.
//! 5. `MagicEngine`, [MagicKit PC Engine VCE documentation], color table data.
//! 6. Furrtek, [Dumping the NEC PC Engine YUV table], palette access mux
//!    and RGB DAC observations.
//! 7. pce-devel, [HuC6260 development notes], control and composite effects,
//!    and Tomaitheous, [VCE notes], capture-card pattern observations.
//! 8. PC-FX development community, [PC-FX Programming Notes], display map.
//! 9. Mednafen PCE, [Beetle PCE] at `974fe085a9842be2069afc95beaf469a90e9ae44`.
//!    `mednafen/pce/vce.cpp:20–24,55,521–539,604–619,700–710`.
//!
//! **Provenance.** Stage 1 inspected Mesen2, Geargrafx and Mednafen and the
//! cited hardware documents. The spec author does no VCE implementation.
//!
//! [HuC6260 CMOS Video Color Encoder Manual]: https://archive.org/download/PCEDev/HuC6260%20-%20CMOS%20Video%20Color%20Encoder%20Manual.pdf
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb/Core/PCE
//! [Geargrafx]: https://github.com/drhelius/Geargrafx/tree/9e871983493275a77c56829a33d432d940e18f39/src
//! [MagicKit PC Engine VCE documentation]: https://magicengine.com/mkit/doc_hard_vce.html
//! [Dumping the NEC PC Engine YUV table]: https://www.furrtek.org/?a=pceyuv
//! [HuC6260 development notes]: https://github.com/pce-devel/huc/wiki/HuC6260
//! [VCE notes]: https://pcedev.wordpress.com/2010/11/17/vce-notes/
//! [PC-FX Programming Notes]: https://github.com/pcfx-devel/PC-FX_Programming_Notes
//! [Beetle PCE]: https://github.com/libretro/beetle-pce-libretro/tree/974fe085a9842be2069afc95beaf469a90e9ae44

/// PCE nominal master oscillator frequency in Hz. \[2]\[3]
pub const MASTER_CLOCK_HZ: u32 = 21_477_270;

/// Master clocks between line boundaries. \[3]\[9]
pub const MASTER_CLOCKS_PER_LINE: u16 = 1365;

/// Dot divider by DCC value. \[2]\[4]\[7]\[9]
pub const DOT_CLOCK_DIVIDERS: [u8; 4] = [4, 3, 2, 2];

/// Line count by CR bit 2. \[2]\[4]\[7]\[9]
pub const FRAME_LINES: [u16; 2] = [262, 263];

/// Number of entries in the nine-bit color table. \[1] H6-4
pub const PALETTE_ENTRIES: usize = 512;

use crate::state::{Wire, wire_fields};
use crate::{Layer, Pixel, RasterTick, StateError};

const CONTROL_MASK: u8 = 0x87;
const PALETTE_MASK: u16 = 0x01ff;
const ACTIVE: u32 = 1 << 10;
const MONO: u32 = 1 << 9;
const BLANK: u32 = 1 << 18;

/// One native digital dot interval, in master clocks. The board assigns the
/// VCE source tag and converts the intervals to its span time domain.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeDot {
    /// Inclusive absolute timestamp of the sample.
    pub master: u64,
    /// Start clock relative to the VCE line origin.
    pub h: u16,
    /// Line number within the physical field.
    pub line: u16,
    /// Physical field ordinal, starting at zero.
    pub field: u64,
    /// Duration in master clocks, clipped at external line end if necessary.
    pub period: u8,
    /// ADR-0033 color and attributes, with the source tag left to the host.
    pub code: u32,
}

impl NativeDot {
    /// Whether this held dot belongs to the active picture.
    #[must_use]
    pub const fn active(self) -> bool {
        self.code & ACTIVE != 0
    }
}

wire_fields!(NativeDot {
    master: u64,
    h: u16,
    line: u16,
    field: u64,
    period: u8,
    code: u32
});

impl NativeDot {
    fn valid(self) -> bool {
        if self.period == 0 {
            return self == Self::default();
        }
        self.period <= 4
            && self.h <= MASTER_CLOCKS_PER_LINE - u16::from(self.period)
            && self.line < FRAME_LINES[1]
            && self.master >= u64::from(self.h)
            && (self.code == BLANK
                || (self.code <= 0x7ff && (self.code & MONO == 0 || self.code & ACTIVE != 0)))
    }
}

/// External timing and sync outputs at one VCE master edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Edge {
    /// VDC inputs. Clock all connected VDCs before sampling their output.
    pub raster: RasterTick,
    /// Physical field ordinal, starting at zero.
    pub field: u64,
    /// Physical active-low horizontal sync is asserted.
    pub hsync_low: bool,
    /// Nominal active-low vertical sync is asserted (U-1632).
    pub vsync_low: bool,
}

/// Read-only timing view, including the next unserviced master edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    /// Next reset-relative master clock.
    pub next_master: u64,
    /// Master clock within the most recent external line.
    pub h: u16,
    /// Line number within the field.
    pub line: u16,
    /// Reset-relative field ordinal.
    pub field: u64,
    /// Current selection for the next field rollover.
    pub frame_lines: u16,
    /// True between advancing to a dot and latching its color.
    pub pending_dot: bool,
}

struct Scalar {
    control: u8,
    address: u16,
    next_master: u64,
    h: u16,
    line: u16,
    field: u64,
    next_dot: u16,
    line_divider: u8,
    split: bool,
    pending_period: u8,
    held: NativeDot,
}

wire_fields!(Scalar {
    control: u8,
    address: u16,
    next_master: u64,
    h: u16,
    line: u16,
    field: u64,
    next_dot: u16,
    line_divider: u8,
    split: bool,
    pending_period: u8,
    held: NativeDot,
});

impl Default for Scalar {
    fn default() -> Self {
        Self {
            control: 0,
            address: 0,
            next_master: 0,
            h: 0,
            line: 0,
            field: 0,
            next_dot: 0,
            line_divider: 4,
            split: false,
            pending_period: 0,
            held: NativeDot::default(),
        }
    }
}

impl Scalar {
    const fn position(&self) -> Position {
        Position {
            next_master: self.next_master,
            h: self.h,
            line: self.line,
            field: self.field,
            frame_lines: FRAME_LINES[((self.control >> 2) & 1) as usize],
            pending_dot: self.pending_period != 0,
        }
    }

    fn valid(&self) -> bool {
        self.control & !CONTROL_MASK == 0
            && self.address <= PALETTE_MASK
            && (2..=4).contains(&self.line_divider)
            && self.h < MASTER_CLOCKS_PER_LINE
            && self.line < FRAME_LINES[1]
            && self.next_master < u64::MAX
            && self.field <= self.next_master
            && self.pending_period <= 4
            && self.held.valid()
            && u64::from(self.h) < self.next_master.max(1)
            && self.next_dot <= self.h + 4
            && (self.next_master == 0 || self.next_dot > self.h)
            && (self.next_master != 0
                || (self.h == 0
                    && self.line == 0
                    && self.field == 0
                    && self.next_dot == 0
                    && self.pending_period == 0
                    && self.held.period == 0))
            && (self.pending_period == 0
                || self.h + u16::from(self.pending_period) <= MASTER_CLOCKS_PER_LINE)
            && (self.held.period == 0
                || (self.held.master < self.next_master && self.held.field <= self.field))
    }
}

/// `HuC6260` timing generator and palette. Clip and scale native dots in the host.
pub struct Vce {
    s: Scalar,
    palette: [u16; PALETTE_ENTRIES],
}

impl Default for Vce {
    fn default() -> Self {
        Self::new()
    }
}

impl Vce {
    /// V1 scalar size in bytes, excluding the palette block.
    pub const SCALAR_BYTES: usize = Scalar::SIZE;
    /// ADR-0033 chip chunk identifier.
    pub const CHUNK_ID: [u8; 4] = *b"6260";
    /// ADR-0033 chip chunk version.
    pub const CHUNK_VERSION: u16 = 1;
    /// Palette block key.
    pub const PALETTE_BLOCK: u16 = 1;

    /// Construct a VCE with a zeroed palette and its first edge at master zero.
    #[must_use]
    pub fn new() -> Self {
        Self {
            s: Scalar::default(),
            palette: [0; PALETTE_ENTRIES],
        }
    }

    /// Reset timing and register latches, preserving initialized palette RAM.
    pub fn reset(&mut self) {
        self.s = Scalar::default();
    }

    /// Master clocks per dot, as selected by the current DCC field.
    #[must_use]
    pub const fn divider(&self) -> u8 {
        DOT_CLOCK_DIVIDERS[(self.s.control & 3) as usize]
    }

    /// Current frame length selection, sampled at the next line rollover.
    #[must_use]
    pub const fn frame_lines(&self) -> u16 {
        FRAME_LINES[((self.s.control >> 2) & 1) as usize]
    }

    /// Next master edge in the chip's reset-relative time domain.
    #[must_use]
    pub const fn next_master(&self) -> u64 {
        self.s.next_master
    }

    /// Inspect the current timing without clocking the encoder.
    #[must_use]
    pub const fn position(&self) -> Position {
        self.s.position()
    }

    /// Validate the saved image and return its timing.
    ///
    /// # Errors
    /// Rejects malformed scalar data.
    pub fn inspect_scalar(input: &[u8]) -> Result<Position, StateError> {
        Self::decode_scalar(input).map(|s| s.position())
    }

    /// Inspect the write-only control register.
    #[must_use]
    pub const fn control(&self) -> u8 {
        self.s.control
    }

    /// Inspect the palette word index without auto-incrementing it.
    #[must_use]
    pub const fn palette_address(&self) -> u16 {
        self.s.address
    }

    /// Inspect a CPU port without advancing the palette address.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        let [lo, hi] = self.palette[usize::from(self.s.address)].to_le_bytes();
        match port & 7 {
            4 => lo,
            5 => 0xfe | hi,
            _ => 0xff,
        }
    }

    /// Read a CPU port. Reading the high data lane advances the palette address.
    pub fn read(&mut self, port: u16) -> u8 {
        let value = self.peek(port);
        if port & 7 == 5 {
            self.increment_address();
        }
        value
    }

    /// Write a CPU port after sampling the dot (if any) due at the same tick.
    pub fn write(&mut self, port: u16, value: u8) {
        match port & 7 {
            0 => self.s.control = value & CONTROL_MASK,
            2 => self.s.address = (self.s.address & 0x100) | u16::from(value),
            3 => self.s.address = (self.s.address & 0xff) | (u16::from(value & 1) << 8),
            4 => {
                let word = &mut self.palette[usize::from(self.s.address)];
                *word = (*word & 0x100) | u16::from(value);
            }
            5 => {
                let word = &mut self.palette[usize::from(self.s.address)];
                *word = (*word & 0xff) | (u16::from(value & 1) << 8);
                self.increment_address();
            }
            _ => {}
        }
    }

    fn increment_address(&mut self) {
        self.s.address = (self.s.address + 1) & PALETTE_MASK;
    }

    /// First edge from [`Self::next_master`] that starts a line or a dot.
    /// Earlier edges only move the position: see [`Self::skip`].
    #[must_use]
    pub const fn next_active(&self) -> u64 {
        let s = &self.s;
        if s.next_master == 0 {
            return 0;
        }
        let target = if s.next_dot > s.h && s.next_dot < MASTER_CLOCKS_PER_LINE {
            s.next_dot
        } else {
            MASTER_CLOCKS_PER_LINE
        };
        s.next_master + (target - s.h - 1) as u64
    }

    /// Next edge that starts a line.
    #[must_use]
    pub const fn next_line(&self) -> u64 {
        if self.s.next_master == 0 {
            0
        } else {
            self.s.next_master + (MASTER_CLOCKS_PER_LINE - self.s.h - 1) as u64
        }
    }

    /// Take `edges` master edges, all before [`Self::next_active`].
    pub fn skip(&mut self, edges: u16) {
        debug_assert!(self.s.next_master + u64::from(edges) <= self.next_active());
        self.s.next_master += u64::from(edges);
        self.s.h += edges;
        self.s.pending_period = 0;
    }

    /// The whole dots of this line that start before master edge `limit`:
    /// the tick of the first one and their number. `None` if a partial dot,
    /// a divider change or a line start comes first.
    #[must_use]
    pub fn dot_run(&self, limit: u64) -> Option<(RasterTick, u16)> {
        let s = &self.s;
        let divider = self.divider();
        if s.next_master == 0 || s.next_dot <= s.h || !(s.split || divider == s.line_divider) {
            return None;
        }
        let master = self.next_active();
        let whole = MASTER_CLOCKS_PER_LINE.checked_sub(s.next_dot)? / u16::from(divider);
        let before = limit.checked_sub(master)?.div_ceil(u64::from(divider));
        let count = u16::try_from(before).map_or(whole, |before| before.min(whole));
        let tick = RasterTick {
            master,
            h: s.next_dot,
            line: s.line,
            line_clocks: MASTER_CLOCKS_PER_LINE,
            frame_lines: self.frame_lines(),
            divider,
            sync_dots: 0,
            frame_start: false,
            vertical_sync: false,
            fallback_vblank: false,
            service: false,
            dot: true,
        };
        (count != 0).then_some((tick, count))
    }

    /// Advance over dots taken from [`Self::dot_run`] and latch their
    /// colors, passing each code to `output`.
    pub fn latch_dots(&mut self, first: RasterTick, pixels: &[Pixel], mut output: impl FnMut(u32)) {
        let mut code = BLANK;
        for pixel in pixels {
            code = self.resolve(pixel.index(), pixel.layer());
            output(code);
        }
        let Some(last) = u16::try_from(pixels.len())
            .ok()
            .and_then(|n| n.checked_sub(1))
        else {
            return;
        };
        let offset = last * u16::from(first.divider);
        self.s.h = first.h + offset;
        self.s.next_dot = self.s.h + u16::from(first.divider);
        self.s.next_master = first.master + u64::from(offset) + 1;
        self.s.pending_period = 0;
        self.s.held = NativeDot {
            master: self.s.next_master - 1,
            h: self.s.h,
            line: self.s.line,
            field: self.s.field,
            period: first.divider,
            code,
        };
    }

    /// Advance exactly one master edge, beginning with edge zero on reset.
    /// If `raster.dot` is true, call [`Self::latch_dot`] before a CPU effect
    /// at this edge or advancing again, even when the host discards output.
    pub fn advance(&mut self) -> Edge {
        let now = self.s.next_master;
        let divider = self.divider();
        let frame_lines = self.frame_lines();
        self.s.next_master += 1;
        if now != 0 {
            self.s.h += 1;
            if self.s.h == MASTER_CLOCKS_PER_LINE {
                self.s.h = 0;
                self.s.line += 1;
                if self.s.line >= frame_lines {
                    self.s.line = 0;
                    self.s.field += 1;
                }
            }
        }
        let h = self.s.h;
        let line = self.s.line;
        if h == 0 {
            self.s.next_dot = 0;
            self.s.line_divider = divider;
            self.s.split = false;
        }
        self.s.pending_period = 0;
        if h == self.s.next_dot {
            self.s.next_dot = h + u16::from(divider);
            self.s.split |= self.s.line_divider != divider;
            if self.s.next_dot <= MASTER_CLOCKS_PER_LINE {
                self.s.pending_period = divider;
            } else if self.s.split {
                self.s.pending_period = (MASTER_CLOCKS_PER_LINE - h).to_le_bytes()[0];
            }
        }
        Edge {
            raster: RasterTick {
                master: now,
                h,
                line,
                line_clocks: MASTER_CLOCKS_PER_LINE,
                frame_lines,
                divider,
                sync_dots: if divider == 3 { 32 } else { 24 },
                frame_start: h == 0 && line == 0,
                vertical_sync: h == 0 && line == frame_lines - 3,
                fallback_vblank: h == 0 && line == frame_lines - 2,
                service: now != 0 && now % 3 == 0,
                dot: self.s.pending_period != 0,
            },
            field: self.s.field,
            hsync_low: h >= 1128,
            vsync_low: line >= frame_lines - 3,
        }
    }

    /// Sample the current VDC or external mixer output. This consumes one
    /// pending sample at the current edge. Palette writes affect later samples.
    pub fn latch_dot(&mut self, pixel: Pixel) -> Option<NativeDot> {
        let period = core::mem::take(&mut self.s.pending_period);
        if period == 0 {
            return None;
        }
        let sample = NativeDot {
            master: self.s.next_master - 1,
            h: self.s.h,
            line: self.s.line,
            field: self.s.field,
            period,
            code: self.resolve(pixel.index(), pixel.layer()),
        };
        self.s.held = sample;
        Some(sample)
    }

    /// Translate a nine-bit VDC or mixer index to the ADR-0033 payload.
    /// This lookup leaves palette addressing and output progress untouched.
    #[must_use]
    pub fn resolve(&self, index: u16, layer: Layer) -> u32 {
        let color = u32::from(self.palette[usize::from(index & PALETTE_MASK)]);
        match layer {
            Layer::Blank => BLANK,
            Layer::Border => color,
            Layer::Disabled => color | ACTIVE,
            _ => color | ACTIVE | if self.s.control & 0x80 == 0 { 0 } else { MONO },
        }
    }

    /// Inspect the most recent latched native dot and its original color.
    #[must_use]
    pub fn held_dot(&self) -> Option<NativeDot> {
        (self.s.held.period != 0).then_some(self.s.held)
    }

    /// Inspect the palette block by native index.
    #[must_use]
    pub fn block(&self, key: u16) -> Option<&[u16]> {
        (key == Self::PALETTE_BLOCK).then_some(&self.palette)
    }

    /// Validate a staged palette block without changing live color RAM.
    ///
    /// # Errors
    /// Returns an error for an unknown key, wrong word count, or non-nine-bit entries.
    pub fn validate_block(&self, key: u16, words: &[u16]) -> Result<(), StateError> {
        if self.block(key).ok_or(StateError::Block)?.len() != words.len() {
            return Err(StateError::Length);
        }
        if words.iter().any(|&entry| entry > PALETTE_MASK) {
            return Err(StateError::Value);
        }
        Ok(())
    }

    /// Load a palette block without touching address or timing latches.
    ///
    /// # Errors
    /// Returns an error if [`Self::validate_block`] rejects the payload.
    pub fn restore_block(&mut self, key: u16, words: &[u16]) -> Result<(), StateError> {
        self.validate_block(key, words)?;
        self.palette.copy_from_slice(words);
        Ok(())
    }

    /// Encode the fixed little-endian scalar image.
    ///
    /// # Errors
    /// Returns an error if `output` is not exactly [`Self::SCALAR_BYTES`] bytes.
    pub fn encode_scalar(&self, output: &mut [u8]) -> Result<(), StateError> {
        self.s.encode(output)
    }

    /// Validate a scalar image without changing palette or timing.
    ///
    /// # Errors
    /// Returns an error if the layout or one of its contents is malformed.
    pub fn validate_scalar(&self, input: &[u8]) -> Result<(), StateError> {
        Self::decode_scalar(input).map(drop)
    }

    /// Restore the scalar image, including a pending dot and split-line phase.
    ///
    /// # Errors
    /// Returns an error if the layout or one of its contents is malformed.
    pub fn restore_scalar(&mut self, input: &[u8]) -> Result<(), StateError> {
        self.s = Self::decode_scalar(input)?;
        Ok(())
    }

    fn decode_scalar(input: &[u8]) -> Result<Scalar, StateError> {
        let scalar = Scalar::decode(input)?;
        if !scalar.valid() {
            return Err(StateError::Value);
        }
        Ok(scalar)
    }
}
