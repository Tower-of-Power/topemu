// SPDX-License-Identifier: MPL-2.0
//! Mega LD video overlay: field acceptance, raster projection and keying.
//!
//! # Used in
//!
//! Mega LD (`LaserActive` with the Sega PAC). Registers follow
//! [`super::bridge`]; the transport cursor and stops are in
//! [`super::transport`]; disc-sound levels are in [`super::audio`]. Geometry
//! is in integer samples and lines, zero-based origins. Inclusive ranges
//! assign single-source (ares) \[1] unless marked otherwise.
//!
//! # Overview
//!
//! Pioneer ARP2779 p. 4 and ARP2757 pp. 106, 111–112 (official \[4]) show
//! PAC video and sync, separate video attenuation paths, and audio summing;
//! the PAC supplies FM and PCM, the player has analog and digital disc
//! paths including digital mute for PAC CD-ROM operation. The diagrams do
//! not establish a numerical DAC or gain curve. Assume stable registration
//! on the VDP raster (project approximation, plan D5): do not steer the
//! transport from VDP parity. Source fields nominally arrive at
//! 60,000/1,001 Hz; the pin's author reports relative roll with I0C.3 clear
//! and a stable overlay with it set — the model omits that roll. Clock
//! direction, drift and lock acquisition remain unknown (U-0867) \[1]
//! (`megald.cpp:1969–1994,3085–3151`, `vdp/main.cpp:179–192,244–257`).
//!
//! ```text
//! I01 bits 7-6   Picture                       Eligible disc audio
//! 0              VDP alone (ignore weights)    digital
//! 1              overlay, no field select      I0D.4 clear: digital; set: analog
//! 2 or 3         overlay, field selection      both
//! ```
//!
//! Table from \[1] `megald.cpp:1246–1305,2730–2737,3160–3171`; \[2]
//! `cdd.cpp:203–207`. VDP-only display leaves disc motion and stop
//! detection intact.
//!
//! # Register / port map
//!
//! ```text
//! I01 7-6    display mode (above)
//! I0C .0     field: 0 first, 1 second (latched at acceptance, mode >= 2)
//! I0C .1     memory (field-selection enable, with .3)
//! I0C .2     blank LD video
//! I0C .3     sync (field-selection enable, with .1); genlock input
//! I0C .5     hold stored picture and field settings
//! I0C .7     cancel picture stop
//! I19 .0     possible near-black key (inactive in the pin, U-0868)
//! I1A 7-2    graphics weight (0-63); I1B 7-2 backdrop weight (0-63)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Picture acceptance.** Distinguish the address currently under the
//!    pickup, the picture accepted for the next raster, and the picture
//!    being shown; a picture includes its side, region and index. After the
//!    drive's skip and step decisions \[1]
//!    (`megald.cpp:1953–1995,2574–2611,2679–2755`): I0C.2 disables LD video;
//!    an update under blank with hold clear invalidates the latch; a hold
//!    requested without a valid image waits for the next eligible picture;
//!    blanking while already held preserves it. I0C.5 holds a valid stored
//!    image and its field settings across seeks and register edits; it does
//!    not stop sound or sector progress; releasing allows a subsequent
//!    eligible update; toggling .1 alone does not erase the held picture.
//!    At acceptance, if I01 mode ≥2 and either I0C.1 (memory) or .3 (sync)
//!    is set, latch I0C.0 as first field (0) or second (1); bit 4 alone does
//!    not enable selection. A repeated picture normally bypasses updates,
//!    but still mode can reconsider the field. A change to the field
//!    selector is not a seek.
//! 2. **Raster boundary.** At LD line zero use the pending picture if any,
//!    starting its automatic phase at first field; otherwise toggle phase
//!    only when .5, .3 and .1 are all clear. Explicit selection overrides
//!    that phase. Sample blank for this raster from .2 or requested player
//!    pause without hold — the pin uses the actual pause latch, distinct
//!    from a drive stopped by a picture code. Blank or no picture
//!    contributes black on the LD input, leaving the faders operative. A
//!    failed media read is a fault, never another definition of blank
//!    (plan A1) \[1] (`megald.cpp:3121–3199`).
//! 3. **Projection.** Take one VDP field per output raster and keep its
//!    parity (project projection, plan D5). For an interlaced VDP use the
//!    current parity's row (`2y + parity` in a paired raster) for row `y`,
//!    including the corresponding backdrop flags. Do not weave adjacent LD
//!    fields, use VDP parity to select LD, or change VDP field progression
//!    when I0C.0 changes. The pin doubles the ordinary interlaced viewport
//!    height but overrides lines before its ordinary deinterlacer; its
//!    progressive overlay alignment does not establish true interlaced
//!    output \[1]\[3] (`vdp.cpp:61–121`, `screen.cpp:278–320,450–457`).
//! 4. **NTSC V28 aperture.** Work in a full 1,495 × 262 field. In VDP
//!    counter order `$0E8–0EA`, `$1E5–1FF`, `$000–0E7` map to LD lines 0–2,
//!    3–29 and 30–261. Source row = line plus 0 or 263, capped at 524.
//!    Normal view starts at line 30 (19 omitted and 11 more cropped),
//!    height 224 — the first active rows are 30 and 293. Overscan retains
//!    the full field. Discard columns 0–117 of the 910 × 525 MMI picture
//!    for display only; scale the remaining 792 samples onto 1,495 by area:
//!    for sample `x`, average each channel over the source interval bounded
//!    by `x` and `x+1` scaled by 792/1495, weighting fractional pixel
//!    overlaps, round half up. The pin clamps the last right endpoint to
//!    1494 before scaling, leaving the last LD sample black. Use exact
//!    rational overlaps for deterministic tests (plan D4); float rounding
//!    in the pin can differ \[1][3]
//!    (`megald.cpp:3085–3117,3171–3272,3307–3319`, `vdp.hpp:45–57`,
//!    `vdp.cpp:61–121`, `main.cpp:179–192,244–257`,
//!    `screen.cpp:253–260,278–288,442`).
//!
//!    ```text
//!    Quantity (full-line samples)   H32      H40
//!    Active VDP dots x replication  256 x 5  320 x 4
//!    Start of VDP left border       40       68
//!    Left border length             65       52
//!    First active VDP sample        105      120
//!    Normal view start correction   0        -15
//!    Normal LD interval (exclusive) [105,1385) [105,1385)
//!    ```
//!
//!    The pin offsets the mixed row by 40 in both cases, then takes a
//!    viewport at 65, width 1,280 (nominal 320 at ¼ scale); H40 therefore
//!    shows 15 samples before its active origin and trims 15 at the other
//!    end. Apply the correction once, only without overscan; it is in
//!    output samples, **not** 15 H40 dots. Overscan starts at zero. The
//!    offsets are empirical \[1] (`megald.cpp:3173–3180,3311–3319`), with no
//!    measured universal calibration. Tests: mark the H40 active origin at
//!    normal `x=15` and H32 at `x=0`.
//! 5. **Backdrop key.** Resolve MD layers and intensity first
//!    (`crates/top-vdp/src/lib.rs`). Use the resulting pixel's origin even if a
//!    solid tile has the same RGB or palette index as the backdrop; a
//!    sprite shadow/highlight operator that reveals the underlying pixel
//!    retains that pixel's origin. Apply intensity to the VDP colour before
//!    blending. Ordinary generated borders, disabled-display fill and CRAM
//!    dots in the pin carry the backdrop marker. At positions with no VDP
//!    row or before its border origin the pin instead supplies zero,
//!    without that marker — do not infer the marker from black \[1][3]
//!    (`dac.cpp:1–55,68–109`, `main.cpp:305–337`, `megald.cpp:3274–3298`).
//!    Projection choice (ADR-0005 §3, MD DAC levels): map each three-bit
//!    component through the selected DAC profile's normal, shadow or
//!    highlight row (default `measured/1`); a blank with no signal
//!    contributes black; keep the marker out of the colour lookup; for pin
//!    comparisons record the palette used (`color.cpp:1–21`). Test: at
//!    I1A=FC and I1B=00 a tile stays opaque while an identical-colour
//!    backdrop shows LD; repeat with an operator sprite and border.
//! 6. **Weights.** Sample I1A bits 7–2 for graphics and I1B bits 7–2 for
//!    backdrop at line composition, including writes made during input
//!    staging. A level `k` of 0–63 gives roughly `k/63` VDP and the
//!    complement LD; zero is LD alone, 63 VDP alone. The pin's integer
//!    rounding for one channel, with V and L already 8-bit intensities: the
//!    VDP coefficient `W` is the six-bit pattern repeated to fill 16 bits,
//!    most significant bits first; LD gets `65536 − W`. Each contribution is
//!    `floor(channel × 257 × coefficient / 65536)`. For their sum plus 128,
//!    called `N`, the output is `floor((N − floor(N/256))/256)`. Output is
//!    opaque \[1] (`megald.cpp:2142–2161,3203–3215,3274–3303`). Test: at
//!    `k=32`, V=255, L=0 expect 130.
//! 7. **Near-black key.** The author's observations suggest I19.0 can expose
//!    full VDP over dark **LD** with a history-dependent delay on bright
//!    edges. The pin stores the bit and applies no such key. Threshold and
//!    lag are unknown (U-0868); follow the pin \[1]
//!    (`megald.cpp:2113–2141,3282–3298`).
//! 8. **Tests.** With I01=80 and I0C=02/03, alternate two field markers on
//!    accepted pictures; repeat under hold, explicit blank and pause.
//!    Vary VDP parity independently of LD selection; check equal picture
//!    identities, flags, weights and resolved colour digests across a
//!    restore under hold and during overload with an opposite-sign third
//!    source; include a cold picture miss and disabled delivery (plan T2b).
//!    Timestamps stay absolute until the session closes the VDP field,
//!    including any resumed opening fragment.
//!
//! # Known unknowns
//!
//! - [U-0867] — Clock lock and parity (genlock).
//! - [U-0868] — Near-black classification and attenuation.
//! - [U-0869] — Audio phase, mute and transfer curves (see [`super::audio`]).
//!
//! # References
//!
//! 1. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/megald.cpp` (R). Inclusive ranges; single-source (ares).
//! 2. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/mcd/cdd.cpp` (D), same pin.
//! 3. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/md/vdp/` (V) and `ares/ares/node/video/screen.cpp` (S), same pin.
//! 4. Pioneer, ARP2779 p. 4 and ARP2757
//!    pp. 106, 111–112 (official).
//! 5. Tower of Power, [ADR-0005][adr5] and [ADR-0017][adr17] (projection
//!    choices, not hardware claims).
//!
//! [adr5]: archived source
//! [adr17]: archived source
//! [U-0867]: archived source
//! [U-0868]: archived source
//! [U-0869]: archived source
use super::{LdSide, transport::Picture};
use alloc::vec::Vec;
use top_bus::av::Field;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum LdRegion {
    LeadIn = 0,
    Active = 1,
    LeadOut = 2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PictureKey {
    pub side: [u8; 32],
    pub region: LdRegion,
    pub index: u32,
}

impl Picture {
    pub(super) fn key(self, sides: &[LdSide]) -> PictureKey {
        let side = &sides[self.side as usize];
        let first = side.regions.lead_in;
        let end = first + side.regions.active;
        let (region, offset) = if self.index < first {
            (LdRegion::LeadIn, 0)
        } else if self.index < end {
            (LdRegion::Active, first)
        } else {
            (LdRegion::LeadOut, end)
        };
        PictureKey {
            side: side.identity,
            region,
            index: self.index - offset,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LdMix {
    pub picture: Option<PictureKey>,
    pub second: bool,
    pub mode: u8,
    pub graphics: u8,
    pub backdrop: u8,
    pub blank: bool,
    pub hold: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LdRun {
    pub start: u32,
    pub len: u32,
    pub mix: LdMix,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LdLine {
    pub raster: u16,
    pub runs: core::ops::Range<usize>,
}

#[derive(Default)]
pub(crate) struct Tracks {
    pub backdrop: Vec<u8>,
    edges: Vec<(u64, LdMix)>,
    // A provisional run may replace its opening edge when a control
    // change maps to the very first MD tick. Save that edge as well.
    prefix: (usize, usize, Option<(u64, LdMix)>),
    lines: Vec<LdLine>,
    runs: Vec<LdRun>,
}

impl Tracks {
    pub(crate) fn checkpoint(&mut self) {
        self.prefix = (
            self.backdrop.len(),
            self.edges.len(),
            self.edges.last().copied(),
        );
    }

    pub(crate) fn rollback(&mut self) {
        let (codes, count, last) = self.prefix;
        self.backdrop.truncate(codes);
        self.edges.truncate(count.saturating_sub(1));
        self.edges.extend(last);
    }

    pub fn record(&mut self, at: u64, mix: LdMix) {
        if self.edges.last().is_some_and(|e| e.0 == at) {
            self.edges.pop();
        }
        if self.edges.last().is_none_or(|e| e.1 != mix) {
            self.edges.push((at, mix));
        }
    }

    fn resolve(&mut self, field: &Field<'_>) -> Option<LdVideo<'_>> {
        self.lines.clear();
        self.runs.clear();
        if !field.info.complete
            || field.codes.len() != self.backdrop.len()
            || field.lines.is_empty()
        {
            return None;
        }
        let mut edges = self.edges.iter().copied().peekable();
        let mut current = None;
        for line in field.lines {
            let last = field.spans.get(
                line.first_span
                    .checked_add(line.span_count)?
                    .checked_sub(1)? as usize,
            )?;
            let end = line
                .origin
                .checked_add(
                    last.start
                        .checked_add(u64::from(last.count).checked_mul(last.period)?)?,
                )?
                .min(field.info.end);
            let first = self.runs.len();
            let mut tick = line.origin;
            while tick < end {
                while edges.peek().is_some_and(|e| e.0 <= tick) {
                    current = Some(edges.next()?.1);
                }
                let next = edges.peek().map_or(end, |e| e.0.min(end));
                self.runs.push(LdRun {
                    start: u32::try_from(tick - line.origin).ok()?,
                    len: u32::try_from(next - tick).ok()?,
                    mix: current?,
                });
                tick = next;
            }
            if self.runs.len() == first {
                return None;
            }
            self.lines.push(LdLine {
                raster: line.raster,
                runs: first..self.runs.len(),
            });
        }
        Some(LdVideo {
            backdrop: &self.backdrop,
            lines: &self.lines,
            runs: &self.runs,
        })
    }
}

#[derive(Clone, Copy)]
pub struct LdVideo<'a> {
    pub backdrop: &'a [u8],
    pub lines: &'a [LdLine],
    pub runs: &'a [LdRun],
}

impl crate::MdOutput {
    /// Start a new PAC field. Omit this on a stop/resume to retain all tracks.
    pub fn start_ld_field(&mut self) {
        let tracks = self.ld.get_or_insert_with(Default::default);
        tracks.backdrop.clear();
        tracks.edges.clear();
        tracks.backdrop.reserve(self.codes.capacity());
    }
    /// Join the timed tracks to this output's completed canonical VDP field.
    pub fn ld_video(&mut self, field: &Field<'_>) -> Option<LdVideo<'_>> {
        self.ld.as_mut()?.resolve(field)
    }
}
