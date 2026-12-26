// SPDX-License-Identifier: MPL-2.0
//! Raster counters, status/IRQ phases and VRAM/CRAM service slots. Citations refer to the numbered references in `crates/top-vdp/src/sms/mod.rs`.
//!
//! Proved fast path in `advance_dots_with_video`: between dot zero and
//! the first IRQ phase, stable Mode 4 with no queued transfer needs only
//! the picture and output parts of `step_dot`. No port access can intervene
//! within a call. Single-dot execution (including Inspect) uses `step_dot`.
//!
//! ### Raster, counters and interrupts
//!
//! Use a dot coordinate for video events and a Z80 bus-strobe time for port accesses. A line has 342 dots, 171 pairs of dots and 228 Z80 T-states. Thus two CPU clocks span three dots. On a 10.738635 MHz NTSC master clock the dot divider is two and the CPU divider three. A whole-line renderer cannot resolve a collision first appearing mid-line, a palette change between adjacent pixels, or a write straddling the R8 latch. \[2] p. 33 (`official`), \[48], \[18] collision and scroll tests (`single-source` for NTSC clock configuration and test phases).
//!
//! #### V counter at $7E
//!
//! Count physical lines from zero at the first active line. Each range is **inclusive**, in temporal order, including repeated values. The physical indices mark the first line of each new range. These are counts of the source raster, including the lines outside the handheld window. \[6] §11 reports checks on an NTSC SMS2 fitted with a PAL/NTSC switch. \[15] adds Bock's console runs. \[2] p. 34 independently documents the normal GG sequence.
//!
//! | Region and selected height | Physical line at start of each range (decimal) | V values (hex) | Frame length and evidence |
//! |---|---|---|---|
//! | NTSC 192 | 0, 219 | 00–DA, D5–FF | 262. SMS1/SMS2 and normal GG. \[6] §11, \[15] (`hw-measured`), \[2] (`official` for GG) |
//! | NTSC 224 | 0, 235 | 00–EA, E5–FF | 262. SMS2 extended mode. \[6] §11 (`hw-measured` on switched SMS2) |
//! | NTSC 240 selection | 0, 256 | 00–FF, 00–06 as published | Unstable NTSC output. These inclusive ranges count **263**. A fixed 262-line low-byte model instead ends at 05. No verified final line or stable 240-line frame contract. \[6] §11, \[15], \[47], [U-0402] (`unknown` for endpoint) |
//! | PAL 192 | 0, 243 | 00–F2, BA–FF | 313. SMS1/SMS2. \[6] §11, \[15] (`hw-measured`) |
//! | PAL 224 | 0, 256, 259 | 00–FF, 00–02, CA–FF | 313. SMS2. \[6] §11 (`hw-measured`) |
//! | PAL 240 | 0, 256, 267 | 00–FF, 00–0A, D2–FF | 313. SMS2. \[6] §11 (`hw-measured`) |
//!
//! Vertical regions from the same reference are listed in raster order. Borders show R7. `MacDonald` distinguishes the lighter black of blanking from the darker sync level. These splits describe his SMS timing account. His horizontal breakdown below carries a separate warning about extrapolating measurements to SMS. \[6] §11 (`single-source` for region boundaries and levels).
//!
//! | Region / height | Active | Bottom border | Bottom blank | Vertical sync | Top blank | Top border | Total lines |
//! |---|---:|---:|---:|---:|---:|---:|---:|
//! | NTSC 192 | 192 | 24 | 3 | 3 | 13 | 27 | 262 |
//! | NTSC 224 | 224 | 8 | 3 | 3 | 13 | 11 | 262 |
//! | PAL 192 | 192 | 48 | 3 | 3 | 13 | 54 | 313 |
//! | PAL 224 | 224 | 32 | 3 | 3 | 13 | 38 | 313 |
//! | PAL 240 | 240 | 24 | 3 | 3 | 13 | 30 | 313 |
//!
//! NTSC 240 has no verified stable partition ([U-0402]). The SMS1 retains its 192-line counter sequence when software requests an extended height. Sega documents 262 lines for retail GG. `MacDonald`'s own GG behaved like an NTSC SMS2. A PAL SMS table is relevant to a PAL console, irrespective of where a GG was sold. \[15] (`hw-measured`), \[2] pp. 14–15, 34 (`official`).
//!
//! #### H counter at $7F and TH
//!
//! | Source raster | Internal H byte at a capture edge (hex, inclusive) | Evidence for the sequence |
//! |---|---|---|
//! | GG native, NTSC 192 | 00–93, E9–FF, then 00 | \[2] p. 33 H-counter diagram (`official`) |
//! | SMS NTSC/PAL 192 and SMS2 extended heights | Same 171 values in the common SMS model | \[47] (`single-source`). The NTSC 240 frame period and sync remain [U-0402]. |
//!
//! Each readable count spans two dots. Sega’s GG diagram places the LCD at H=$20…$6F and the V increment at H=$F4. With the centred crop X=48…207, the first source pixel is at H=$08. MacDonald’s §11 horizontal table places active X=0…255 at H=$00…$7F and describes sync with endpoints $8B…$ED spanning the port discontinuity. His sources there were TI and an NTSC Genesis, and he warns that an SMS may differ. The table gives neither the GG jump nor the phase of a TH sample. \[2] pp. 14–15, 33 (`official` for the GG aperture and counter diagram), \[6] §11 (`single-source` for the alternative horizontal phase).
//!
//! **Demo implementation choice (export NTSC SMS2 and native GG, 192 lines).** Number dots d=0…341 from the first dot of H=$00. At d=0…295, H=floor(d/2). At d=296…341, H=$E9+floor((d−296)/2). Use source X=d−16 for d=16…271. Thus X=0/1 share $08, X=48/49 share $20, X=206/207 share $6F, and X=254/255 share $87. H=$F4 covers d=318/319. This extends the GG diagram to the SMS2 demo. It defines output pixels, independently of sprite evaluation, fetch and TH propagation delays. Calibration on both target boards remains [U-0401].
//!
//! On SMS a software read of $7F returns the last captured H. Repeated reads with TH held still leave H unchanged while $7E advances. On export SMS the software edge test sets the TH direction to output with $3F bits 1 (A) or 3 (B) clear, then drives its level low and high using bit 5 (A) or 7 (B). An external light sensor can drive TH as an input. \[18], \[17], \[49] (`single-source` for the low-to-high software capture). The Mark III connector lacks TH. On native GG, benryves's hardware failed the software TH transition test and consistently returned the same H byte. In GG SMS mode the same tester could sample a changing H latch. The particular constant in one native run is not a power-on specification. \[17] (`single-source`), \[20] (`hw-measured` for the two cartridge modes in the named test run).
//!
//! **Divergence on the light gun.** Sega describes both beam coordinates as latched and tells the programmer to poll the negative sensor pulse at $DD D6/D7. `MacDonald` describes live V and captured H, and `FluBBa`'s software test specifically samples a low-to-high transition. Polling a sensor pulse, changing output direction, and capturing H are different observations. For the export SMS2 software $3F test, capture H when the write causes either resolved TH level to rise, including release to a pulled-up input. Apply the write after advancing the dot and leave V live (`system §1.3` (`crates/top-core/src/sms/mod.rs`)). Light Phaser sensor polarity and propagation remain [U-0450]. Native GG software writes to the controller port leave H unchanged. Initialize the H latch to zero as a project seed. Physical capture edges and input delays remain [U-0401]. \[1] pp. 24–25 (`official`), \[6] §11, \[18] (`single-source`).
//!
//! #### Status at $BF and interrupt output
//!
//! | Bit | Meaning and side effect | Evidence |
//! |---|---|---|
//! | D7 | Frame interrupt pending, latched irrespective of the frame interrupt enable. A line interrupt alone leaves it clear. | \[2] p. 16 (`official`), \[6] §§4, 12 (`single-source`) |
//! | D6 | Overflow on ninth eligible Mode 4 sprite. GG manual qualifies generation with active area and D7 clear. `FluBBa`'s SMS tests report overflow with display disabled, and no new overflow in vertical borders. | \[2] p. 16 (`official`), \[18] (`single-source` for SMS edge cases) |
//! | D5 | Collision between two opaque selected sprites. `FluBBa` expects no collision with display off, or for overlap wholly to the right, but reports collisions in the top/bottom border. MAME suppresses collisions in the masked left column. Sega confines the GG flag to the effective area. | \[2] p. 16 (`official` for collision), \[18], \[50] (`single-source` for edge cases) |
//! | D4–0 | Unspecified by Sega in Mode 4. On GG, `MacDonald` reported $10 with the SAT filled with $D0, and changing low bits with other SAT contents. The TI parent specifies a fifth-sprite number in legacy modes. There is no verified cross-chip mapping of these five bits. | \[2] p. 16, \[5] §2.3.3 (`official` within their scopes), \[14] (`hw-measured` for the reported GG case), [U-0406] (`unknown` for general rule) |
//!
//! A status read returns the sampled bits **before** clearing D7/D6/D5 and the hidden line-pending latch, resets the control-byte phase and releases the acknowledged IRQ. A data-port read resets the command phase but does not acknowledge the flags. Sega says the flags are “renewed each frame” and gives a collision example where D5 stays set after the sprites separate. Frame boundaries preserve set flags until a status read or reset. Overlap on a subsequent dot or overflow on a subsequent eligible line can set the respective flag again. CPU interrupt acceptance alone does not clear the VDP request. \[1] pp. 4–5, 14 and \[2] pp. 16–17 (`official`), \[6] §§3–4, 12, \[18] retained-flag cases (`single-source`).
//!
//! An eligible line event with a zero live count sets line-pending and reloads RA. A nonzero count decrements. Other line events reload RA without a request. Writing RA changes the next reload. With constant RA=k, requests are k+1 eligible events apart. The sources differ on **which lines are eligible**. Line numbers below identify the source line just scanned. \[6] §12 (`single-source` for SMS), \[2] pp. 24–25 (`official` for GG).
//!
//! | 192-line picture | Eligible line ends | Reload-only line ends | First requests with constant RA=$01 / $0B preloaded in blanking |
//! |---|---|---|---|
//! | SMS1 VDP (PROFILES1 project choice) | 0…191 inclusive | 192…261 | After 1, 3 / after 11, 23 |
//! | Export NTSC SMS2 demo follows \[6] §12 | 0…192 inclusive (one post-active line) | 193…261 | After 1, 3 / after 11, 23 |
//! | Native GG demo follows \[2] pp. 24–25 | Internal line 511 (last physical line, readable V=$FF), then 0…191 | 192…260 physical | After 0, 2 / after 10, 22 |
//!
//! **Divergence and demo implementation choice.** PROFILES1 uses the SMS1 row on export SMS1, Japanese SMS and Mark III, including extended-height requests. At dot 317 of line 192 it reloads RA without setting line-pending. Whether the 315-5124 clocks a terminal request there is [U-0401] (unknown). The GG row assumes line 511 has already clocked the counter. Its extended-height IRQ window is a project extrapolation from the 192-line rule. The 240-line fallback suppresses the GG frame IRQ ([U-0401], [U-0402], unknown on hardware). On the GG profile, at direct boot the `system §3.2 preset` (`crates/top-core/src/sms/mod.rs`) starts at line 0, dot 0 with RA and the running count both $01 (the SMS2 preset sets RA to Sega's $FF instead). Skip the preceding line 511. With no writes the count reaches zero after line 0 and first sets line-pending after line 1, even though interrupts start disabled. Physical line 261 supplies the first line-511 event. The cold raster phase remains [U-0403]. At other supported SMS heights, \[6] §12 likewise includes the first post-active line. Sega’s GG example preloads $0B, then acknowledges the IRQ after line 10 and writes $00. The counter already reloaded $0B, so the next IRQ is after 22, then 23 and 24. Software writes $5C after 24. The IRQ after 25 loads $5C, and software writes $00. The next IRQ is after 118 (25+93), then after 119. On SMS2 the extra eligible line after active display also permits a terminal request for $C0, contrary to Sega’s SMS programming table. The demo follows the inclusive SMS window there. Compare /INT with the physical line reference as proposed in [U-0401]. \[1] p. 18 (`official`), \[6] §12 (`single-source`), \[2] pp. 24–25, 34 (`official`).
//!
//! The GG demo uses 192 lines. For other selections the emulator provisionally
//! extends the active-line counter window to the selected height and places the
//! 224-line frame request at the end of the last active line. The NTSC 240-line
//! fallback suppresses the frame request. Sega's GG example covers 192 lines
//! only (\[2] pp. 24–25, 34, `official` for 192 lines). The extended GG
//! interrupt windows are unverified ([U-0401], [U-0402], `unknown`).
//!
//! Line-pending is internal. Frame-pending has a status bit. The two enables gate the respective requests onto the same active-low Z80 interrupt input. An already-pending source can assert the pin when enabled. A single status read acknowledges both sources, so D7 = 1 alone cannot exclude a simultaneous line request. \[6] §12 (`single-source`), \[1] pp. 4–5, \[2] p. 16 (`official` for shared level-sensitive interrupt).
//!
//! | Event near end of line | SMS in `FluBBa`'s dot convention | MD in the same test | GG manual |
//! |---|---|---|---|
//! | Frame IRQ assertion | −18, H $F3 | −14, H $F6 | H $F4 at V $C0 in 192-line mode |
//! | Line IRQ assertion | −17, H $F3 | −13, H $F6 | H $F4 |
//! | V advances | −16, H $F4 | −13, H $F6 | H $F4 |
//! | D7 / overflow bit becomes observable | −15, H $F5 | −13, H $F6 | D7 at completion of effective area. No separate overflow dot given |
//! | Collision bit becomes observable | For X=$83 the tester expects the second dot of H=$47 | Tester places it at H $FF | No sub-line edge specified |
//!
//! \[18] is `single-source` for the published dot expectations. \[2] pp. 16, 24–25, 33–34 is `official` for the GG column. \[20] is `hw-measured` evidence that several exact SMS expectations **fail** on a real GG. Use the test's stated dot numbers and H bytes as reported pairs. They are not a calibration of an RGB probe.
//!
//! For example, halving \[18] `HClock` −16 gives −8 ($F8 modulo 256), while the test assigns the V increment at that clock to $F4. Use the reported H byte when placing the event in the demo coordinates.
//!
//! **Frame timing divergence.** \[6] §12 labels the SMS frame event $C1/$E1/$F1. MacDonald’s later /INT capture on an original NTSC SMS puts the falling frame edge on physical line 192, 607 master clocks from its first pixel. He places the line IRQ at 608 clocks from pixel zero of its triggering line. The probe measured 10.738580 MHz. In the demo’s nominal 10.738635 MHz VDP clock domain each clock spans five scheduler ticks, so the two pin offsets correspond to 3035 and 3040 ticks respectively. FluBBa’s test checks that the V sample saved during `VBlank` service was $C1. These observations refer to different instants. Sega documents GG completion with V=$C0 at H=$F4. \[28] (`hw-measured` for that board), \[6] §12, \[29] (`single-source`), \[2] p. 34 (`official`).
//!
//! **Demo implementation choice.** For SMS2 use the SMS column’s H phases. At $F3 use the first dot for frame /INT on line 192, the second for the eligible line event and R8 sample. Advance V at the first dot of $F4 and expose the frame flag at the first dot of $F5. All SMS2 events below use t=0 at source X=0 (d=16) and two 10.738635 MHz master clocks per dot, so t=2×(d−16) at each dot start.
//!
//! | SMS2 event on its applicable line | Dot d | Clock t |
//! |---|---:|---:|
//! | Falling /HSYNC and start of slot 14 | 295 | 558 |
//! | Frame /INT if enabled (physical line 192) | 316 | 600 |
//! | Line counter event and R8 sample | 317 | 602 |
//! | V advances | 318 | 604 |
//! | Frame flag visible (line 192) | 320 | 608 |
//!
//! The slot rotation uses the original SMS sync measurement. The IRQ placements follow the H bytes in \[18] (`single-source`). The demo therefore has 42 and 44 clocks from falling sync to the frame and line IRQ edges, respectively. The original SMS pin observations give 49 and 50. Use the table for SMS2 scheduling. The joint phase on SMS2 remains [U-0400] and [U-0401]. \[28] (`hw-measured` on the original SMS).
//!
//! The collision test point precedes the displayed X=$83 (second dot of $49) by four dots in the chosen coordinates. Use that four-dot lead for SMS2 collision status. For native GG use the first dot of $F4 for the R8 sample, counter event and V increment. At the end of physical line 191, entering V=$C0 sets D7 and asserts enabled frame /INT. Use the source pixel for GG collision timing. For simultaneous CPU strobes, process the VDP event and then the CPU access. IRQ enables gate the pin and preserve pending events until acknowledged. These tie-breaks and chip-specific phases remain open to measurement in [U-0401]. NTSC 240 is [U-0402].
//!
//! ### VRAM and CRAM service time
//!
//! | Machine / operation | Documented programming limit or observation | Confidence |
//! |---|---|---|
//! | SMS | Sega gives 29 Z80 T-states in active video and 16 during `VBlank` for consecutive VDP accesses, including internal register, VRAM and CRAM accesses. The stated numbers are programming limits, not fixed latency penalties. | \[1] p. 12, `official` |
//! | GG | The VRAM read instructions specify a wait of at least 28 CPU clocks after address setup before first data, and between reads, during effective display. The palette write instructions impose the VRAM write wait conditions. Display off and the approximately 4.3 ms from the effective-area completion IRQ to the next effective area remove the VRAM software wait. Status reads and ordinary register writes need no VDP delay. | \[2] pp. 15–21, `official` |
//! | Active-display writes too close together | `MacDonald` saw skipped or misaddressed CRAM updates on SMS2. His identical workload succeeded on a GG and Genesis. Later GG timing tests specifically found sensitivity to access spacing and phase on some twin-ASIC units. | \[6] §15, `hw-measured` for that workload. \[30], `single-source` for the family-wide inference |
//! | Visible palette writes | The GG manual reports flicker when writing CRAM in the scanned area, including border, even with display disabled. A display artefact and loss of a stored write are separate outcomes. | \[2] pp. 20–21, `official` |
//!
//! **Active-line service slots.** Mask of Destiny published the ordered VRAM fetch blocks from a Genesis running an SMS program. Number his first sprite X/name read as slot 0. Each slot spans two dots. The /HSYNC falling edge separates slots 13 and 14. `TmEE` independently located the external slots on an SMS2 and reports the same relative order and positions, with sprite preparation on the pre-active line. He did not capture every fetch with a logic analyser. The table expands the published blocks. \[23] post 95841 (`hw-measured`, Genesis), \[27] post 96236 (`hw-measured` for the SMS2 comparison).
//!
//! | Region in trace order | Inclusive slot indices (decimal) | Slots available for one CPU byte (decimal) |
//! |---|---:|---|
//! | Fetch sprites 0–3, then external accesses straddling sync onset | 0–16 | 12, 13, 14, 15, 16 |
//! | Fetch sprites 4–7, then external accesses | 17–30 | 29, 30 |
//! | SAT Y entries 0–15 in pairs (slot 31+p reads entries 2p and 2p+1, p=0…7) | 31–38 | None |
//! | 32 background columns in groups g=0…7. In group g, slots 44+16g, 48+16g and 52+16g read successive SAT Y pairs starting at entries 16+6g, 18+6g and 20+6g, respectively | 39–166 | 40, 56, 72, 88, 104, 120, 136, 152 |
//! | After background, before the next sprite group | 167–170 | 167, 168, 169, 170 |
//!
//! **Blanking evidence.** The SMS manual gives a `VBlank` interval but leaves forced blank on an otherwise active line unspecified. The GG manual explicitly permits transfers without an added software wait in both cases. Neither manual specifies a CPU slot phase. `TmEE` reports TMS-like vertical-blank timing on SMS2 and distinguishes the last line before display, when sprite preparation resumes. His comparison gives 64 CPU opportunities interleaved with 64 refreshes over the first 256 dots of a TMS blank line and 42 more CPU opportunities in the remainder. On a VA5 GG, lidnariq observed a Mode 4 SAT refresh sequence repeating every eight lines under both R1 blanking and vertical blank. This rules out an idle VRAM bus throughout blanking on that board. \[1] p. 12, \[2] pp. 16–21 (`official` for software spacing), \[26] and \[27] (`hw-measured` for `TmEE`'s SMS2 comparison), \[24] (`hw-measured`, VA5).
//!
//! **Mode 4 CPU service during blanking (implementation choice, reference 521).** On 315-5246, 315-5124 and native GG, allow one pending VRAM or CRAM byte at the first two-dot slot start strictly after its strobe while R1.D6 is clear, including on the pre-active line. Use the same rule on vertical-blank lines with display enabled up to the pre-active line. This models the bandwidth available to ordinary Z80 uploads. The exact CPU grant mask, refresh exclusions and phase when R1.D6 changes are [U-0400] (`unknown`). `PoorAussie`'s four-master-clock blanking window is a timing estimate (`single-source`); the active-display CRAM experiments and public timing tests do not resolve these blanking phases. \[25], \[6] §15, \[30], \[18].
//!
//! The Mega Drive VDP behind the PBC has its own phase and blank schedule, with five refresh slots per blanked line: see *Slot schedule* in `crates/top-vdp/src/ports/pbc.rs`. Those findings belong to the 315-5313 and do not settle this chip.
//!
//! **Demo implementation choice.** Use the 19 opportunities above on display-enabled Mode 4 active and pre-active lines on both demo boards. To rotate trace indices into output coordinates, place the start of slot 14 at d=295 (279 dots after source X=0). `MacDonald` measured /HSYNC falling 558 VDP clocks (279 dots, equivalent to 2790 demo scheduler ticks) after the first pixel on an original NTSC SMS. Applying that alignment to the two demo chips is provisional. Slot s begins at d=(295+2×(s−14)) modulo 342. Sample both Y bytes at slot start for next-line evaluation. For example, slot 44 samples entries 16/17 at d=13 and slot 164 samples entries 62/63 at d=253. A SAT write is visible only to pairs whose slot has not started yet; pairs already sampled keep the old value until their next evaluation. Slot 56 begins at d=37, source X=21. A safely spaced request takes the first available slot starting after its strobe. Use slot start as the commit time and apply a palette commit before sampling that output dot. VRAM writes affect only subsequent fetches. Exact commit-to-pixel phase, GG slot order and overruns remain [U-0400]. \[28] (`hw-measured` for /HSYNC on the original SMS only).
//!
//! \[6] §15 suggests contention for an outstanding request. No source inspected establishes a universal silent drop, fixed Z80 stall or write FIFO on SMS1/SMS2/GG. Which address, data and read-buffer state survive an overrun remains [U-0400] (`unknown`). GG's even/odd colour latch has a further mixed-access question in [U-0409]. The emulator-facing granularity is one source pixel for visible events, with finer ordering for a CPU strobe against a VDP sampling edge. A scanline snapshot alone cannot implement the stated test observations. \[2] pp. 20–25, 33, \[23], \[18].
//!
//! [U-0400]: archived source
//! [U-0401]: archived source
//! [U-0402]: archived source
//! [U-0403]: archived source
//! [U-0406]: archived source
//! [U-0409]: archived source
//! [U-0450]: archived source
//! [U-0503]: archived source
use top_state::pod_struct;

use super::legacy::Mode;
use super::render::{FIRST_X_DOT, SOURCE_WIDTH, VideoSample};
use super::{FrameIrq, Revision, Scalars, Vdp};

pub const DOT_TICKS: u64 = 30;
pub const DOTS_PER_LINE: u16 = 342;
pub const LINES_PER_FIELD: u16 = 262;
pub const PAL_LINES_PER_FIELD: u16 = 313;
pub const FIELD_TICKS: u64 = DOTS_PER_LINE as u64 * LINES_PER_FIELD as u64 * DOT_TICKS;

const SYNC_SLOT_DOT: u16 = 295;
const SYNC_SLOT: u16 = 14;
const FRAME_IRQ_DOT: u16 = 316;
pub(super) const LINE_EVENT_DOT: u16 = 317;
pub(super) const V_ADVANCE_DOT: u16 = 318;
pub(super) const STATUS_DOT: u16 = 320;
const MAX_DOT: u64 = u64::MAX / DOT_TICKS;

impl Revision {
    pub(super) const fn line_event_dot(self) -> u16 {
        match self {
            Self::Sms1 | Self::Sms2 => LINE_EVENT_DOT,
            Self::GameGear3155377 => V_ADVANCE_DOT,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Raster {
    pub(super) next_dot: u64,
    line_counter: u8,
}

pod_struct!(Raster { 1 => next_dot: u64, 2 => line_counter: u8 });

impl Raster {
    /// Start at line 0, dot 0 with the running line count equal to the seed
    /// of RA. The cold raster phase is a project choice (U-0403).
    pub(super) const fn new(line_counter: u8) -> Self {
        Self {
            next_dot: 0,
            line_counter,
        }
    }

    pub(super) const fn valid(self) -> bool {
        self.next_dot <= MAX_DOT + 1
    }
}

impl Default for Raster {
    /// Blank target for decoding an old state, which overwrites both fields.
    fn default() -> Self {
        Self::new(0)
    }
}

impl Vdp {
    /// The next dot start in MD ticks. An exclusive cut leaves this dot due
    /// when its deadline is equal to the cut.
    #[must_use]
    pub const fn next_deadline(&self) -> u64 {
        self.state.next_deadline()
    }

    /// Earliest dot that could change /INT without a port access, in ticks
    /// since reset. Only `step_sms2_timing` and `step_gg_timing` can do so.
    /// Check the whole frame/line/V-advance cluster on every line, even
    /// when a source is masked. Making D7 visible later keeps /INT asserted.
    #[must_use]
    pub fn next_irq_check(&self) -> u64 {
        let next = self.state.raster.next_dot;
        let width = u64::from(DOTS_PER_LINE);
        let dot = next % width;
        let first = u64::from(FRAME_IRQ_DOT);
        let distance = if dot > u64::from(V_ADVANCE_DOT) {
            width - dot + first
        } else {
            first.saturating_sub(dot)
        };
        (next + distance).saturating_mul(DOT_TICKS)
    }

    /// Process one due dot, before any CPU effect at the same tick.
    /// Returns the dot coordinate for tracing when a raster event or
    /// pending CPU transfer ran.
    pub fn advance_dot(&mut self) -> Option<u16> {
        self.advance_dot_with_video(|_| {})
    }

    /// Process one due dot, passing its native colour or blanking sample to the
    /// caller when it is in the source window. A field buffer assembled from
    /// these samples belongs to the caller, including any prefix at a cut.
    pub fn advance_dot_with_video(&mut self, emit: impl FnOnce(VideoSample)) -> Option<u16> {
        let ordinal = self.state.raster.next_dot;
        if ordinal > MAX_DOT {
            return None;
        }
        let position = position(ordinal, self.config.lines_per_field());
        self.step_dot(ordinal, position, emit)
    }

    /// Process every dot that starts before `end`, as repeated
    /// [`Self::advance_dot_with_video`] calls would. `emit` returns whether
    /// its sample raises TH, which latches H at that dot.
    ///
    /// The run stops after a dot that moves /INT and returns that dot's start
    /// tick, so that the board can drive the new level at the right instant.
    /// Port accesses belong between calls. `None` means that `end` is reached.
    pub fn advance_dots_with_video(
        &mut self,
        end: u64,
        mut emit: impl FnMut(VideoSample) -> bool,
    ) -> Option<u64> {
        let end = end.div_ceil(DOT_TICKS).min(MAX_DOT + 1);
        let mut ordinal = self.state.raster.next_dot;
        if ordinal >= end {
            return None;
        }
        let lines = self.config.lines_per_field();
        let (mut line, mut dot) = position(ordinal, lines);
        let irq = self.irq_asserted();
        while ordinal < end {
            if (1..FRAME_IRQ_DOT).contains(&dot) && self.state.transfer.is_none() {
                let height = self.height();
                if self.stable_mode4(height) {
                    // The mode and scroll latches, /INT and legacy evaluator
                    // are idle here. Keep every fetch, collision and TH edge.
                    while ordinal < end && dot < FRAME_IRQ_DOT {
                        self.step_mode4(line, dot, raster_slot(dot), height);
                        if let Some(x) = source_x(dot)
                            && emit(VideoSample {
                                tick: ordinal * DOT_TICKS,
                                line,
                                x,
                                signal: self.mode4_signal(line, x, height),
                            })
                        {
                            self.state.h_latch = h_counter(dot);
                        }
                        ordinal += 1;
                        dot += 1;
                    }
                    self.state.raster.next_dot = ordinal;
                    continue;
                }
            }
            let mut latch = false;
            self.step_dot(ordinal, (line, dot), |sample| latch = emit(sample));
            if latch {
                self.state.h_latch = h_counter(dot);
            }
            if self.irq_asserted() != irq {
                return Some(ordinal * DOT_TICKS);
            }
            ordinal += 1;
            dot += 1;
            if dot == DOTS_PER_LINE {
                dot = 0;
                line = if line + 1 == lines { 0 } else { line + 1 };
            }
        }
        None
    }

    #[inline]
    fn step_dot(
        &mut self,
        ordinal: u64,
        (line, dot): (u16, u16),
        emit: impl FnOnce(VideoSample),
    ) -> Option<u16> {
        let lines = self.config.lines_per_field();
        self.state.raster.next_dot = ordinal + 1;

        if dot == 0 {
            self.start_picture_line(ordinal == 0);
        }
        let mode4 = self.state.legacy.mode == Mode::Mode4;
        let height = self.height();
        // U-0400: provisionally grant every two-dot slot during forced blank
        // and VBlank. Display-enabled active and pre-active lines use 19 slots.
        let display_enabled = self.state.registers[1] & 0x40 != 0;
        let restricted = mode4 && display_enabled && (line < height || line == lines - 1);
        let slot = raster_slot(dot);
        let old_sprite_status = self.state.sprite_status;
        self.step_legacy(line, dot);
        self.step_picture(line, dot, slot, height);
        let sprite_event = old_sprite_status != self.state.sprite_status;
        // Fetch VRAM before the slot's CPU commit. Colour output below
        // samples CRAM after that commit.
        let serviced =
            slot.is_some_and(|slot| !restricted || is_cpu_slot(slot)) && self.service_transfer();
        let raster_event = match self.config.revision {
            Revision::Sms1 | Revision::Sms2 => self.step_sms2_timing(line, dot, height),
            Revision::GameGear3155377 => self.step_gg_timing(line, dot, height),
        };
        if let Some(x) = source_x(dot) {
            emit(VideoSample {
                tick: ordinal * DOT_TICKS,
                line,
                x,
                signal: if mode4 {
                    self.video_signal(line, x, height)
                } else {
                    self.legacy_signal(line, x)
                },
            });
        }
        (raster_event || serviced || sprite_event).then_some(dot)
    }

    fn step_sms2_timing(&mut self, line: u16, dot: u16, height: u16) -> bool {
        // U-0401: /INT can precede readable D7. A status read in between
        // acknowledges the early request and prevents its flag from reappearing.
        match dot {
            FRAME_IRQ_DOT if (height != 240 || self.config.pal) && line == height => {
                if matches!(self.state.frame_irq, FrameIrq::Clear) {
                    self.state.frame_irq = FrameIrq::Asserted;
                }
                true
            }
            LINE_EVENT_DOT => {
                self.clock_line_counter(
                    line < height || self.config.revision == Revision::Sms2 && line == height,
                );
                true
            }
            V_ADVANCE_DOT => {
                // U-0402: the NTSC 240 selection requests IRQ on the V wrap.
                if !self.config.pal && height == 240 && line == LINES_PER_FIELD - 1 {
                    self.state.frame_irq = FrameIrq::Visible;
                }
                true
            }
            STATUS_DOT if matches!(self.state.frame_irq, FrameIrq::Asserted) => {
                self.state.frame_irq = FrameIrq::Visible;
                true
            }
            _ => false,
        }
    }

    fn step_gg_timing(&mut self, line: u16, dot: u16, height: u16) -> bool {
        if dot != V_ADVANCE_DOT {
            return false;
        }
        // The last physical line is internal line 511. At direct boot the
        // first event is on line 0, with no preceding line-511 clock.
        self.clock_line_counter(line < height || line == LINES_PER_FIELD - 1);
        if height != 240 && line + 1 == height {
            self.state.frame_irq = FrameIrq::Visible;
        }
        true
    }

    fn clock_line_counter(&mut self, eligible: bool) {
        let s = &mut self.state;
        if eligible && s.raster.line_counter != 0 {
            s.raster.line_counter -= 1;
        } else {
            s.raster.line_counter = s.registers[10];
            s.line_pending |= eligible;
        }
    }

    /// Live $7E sample from the last processed dot.
    #[must_use]
    pub fn read_v_counter(&self) -> u8 {
        let lines = self.config.lines_per_field();
        let (line, dot) = position(self.state.raster.next_dot.saturating_sub(1), lines);
        encoded_v(
            (line + u16::from(dot >= V_ADVANCE_DOT)) % lines,
            self.height(),
            self.config.pal,
        )
    }

    /// Capture the advanced encoded H on a resolved rising TH edge.
    pub fn latch_h_counter(&mut self) {
        let (_, dot) = position(
            self.state.raster.next_dot.saturating_sub(1),
            self.config.lines_per_field(),
        );
        self.state.h_latch = h_counter(dot);
    }

    #[must_use]
    pub const fn read_h_counter(&self) -> u8 {
        self.state.h_latch
    }

    /// Number of active lines selected by the video mode.
    #[must_use]
    pub fn height(&self) -> u16 {
        if self.config.revision == Revision::Sms1 || self.state.legacy.mode != Mode::Mode4 {
            return 192;
        }
        // U-0408: extended height requires Mode 4 and its documented M bits.
        match self.mode4_bits() {
            0b011 => 224,
            0b110 => 240,
            _ => 192,
        }
    }
}

impl Scalars {
    /// The next dot deadline relative to the VDP reset tick.
    #[must_use]
    pub const fn next_deadline(&self) -> u64 {
        self.raster.next_dot.saturating_mul(DOT_TICKS)
    }
}

pub(super) fn position(ordinal: u64, lines: u16) -> (u16, u16) {
    let line = (ordinal / u64::from(DOTS_PER_LINE)) % u64::from(lines);
    let dot = ordinal % u64::from(DOTS_PER_LINE);
    // Both values are already reduced to less than 512.
    (u16::try_from(line).unwrap(), u16::try_from(dot).unwrap())
}

pub(super) fn encoded_v(line: u16, height: u16, pal: bool) -> u8 {
    let counter = match (pal, height) {
        (true, 192) if line >= 243 => line - 57,
        (true, 224) if line >= 259 => line - 57,
        (true, 240) if line >= 267 => line - 57,
        (false, 192) if line >= 219 => line - 6,
        (false, 224) if line >= 235 => line - 6,
        _ => line,
    };
    counter.to_le_bytes()[0]
}

// U-0400: slots start two dots apart, with slot 14 at the falling sync
// edge. For lines outside the Mode 4 fetch schedule, expose each slot start.
fn raster_slot(dot: u16) -> Option<u16> {
    let mut from_slot_zero = dot + DOTS_PER_LINE + 2 * SYNC_SLOT - SYNC_SLOT_DOT;
    if from_slot_zero >= DOTS_PER_LINE {
        from_slot_zero -= DOTS_PER_LINE;
    }
    (from_slot_zero % 2 == 0).then_some(from_slot_zero / 2)
}

fn is_cpu_slot(slot: u16) -> bool {
    matches!(slot, 12..=16 | 29..=30 | 167..=170)
        || (40..=152).contains(&slot) && (slot - 40) % 16 == 0
}

const fn h_counter(dot: u16) -> u8 {
    if dot < 296 {
        (dot / 2).to_le_bytes()[0]
    } else {
        (0xe9 + (dot - 296) / 2).to_le_bytes()[0]
    }
}

/// Visible source X for the native H phase (U-0401).
#[must_use]
pub const fn source_x(dot: u16) -> Option<u16> {
    if dot >= FIRST_X_DOT && dot < FIRST_X_DOT + SOURCE_WIDTH {
        Some(dot - FIRST_X_DOT)
    } else {
        None
    }
}
