// SPDX-License-Identifier: MPL-2.0
//! Byte strobes on the MD VDP with /M3 asserted (ADR-0015).
//!
//! Mega Drive Mode 4 through the Power Base Converter (the MD VDP rendering SMS software). Citations refer to the numbered references in `crates/top-vdp/src/sms/mod.rs`.
//!
//! ### Mega Drive Mode 4 through the Power Base Converter
//!
//! There are two CPU interfaces to distinguish. Selecting Mode 4 from a native 68000 program leaves the console in MD bus mode and uses the MD word ports. The Power Base Converter selects the console's hardware compatibility mode (/M3 low). The Z80 runs the cartridge and uses byte ports such as $BE/$BF. It is still the **MD VDP** generating the picture. `crates/top-vdp/src/lib.rs` (native word interface), `crates/top-core/src/md/board.rs`, Sega *Genesis Technical Overview* v1.00, “Backward Compatibility Mode”, \[6] §§2, 13 (`single-source` for combined PBC behaviour).
//!
//! | Property | SMS1 | SMS2 | GG | MD Mode 4 via PBC | Evidence |
//! |---|---|---|---|---|---|
//! | Plane and memory | One 4-bpp tile plane, 14-bit VRAM addresses | Same | Same | Same programmer-visible tile format and 16 KiB view | \[1] pp. 6–11, \[2] pp. 26–29 (`official`), `crates/top-vdp/src/lib.rs`, \[6] §§8–10, 13 (`single-source` for comparison) |
//! | Table and sprites | 64 entries, first eight per line, SMS1 address gates | Same counts, gates removed | Same as SMS2 | Same counts, no SMS1 name-row folding | \[6] §§7, 10, 13, \[23] (`hw-measured` for MD sprite fetch schedule), \[39] (`single-source` for mask differences) |
//! | Modes | Legacy graphics plus 192-line Mode 4 | Also 224 / PAL 240 | Legacy uses CRAM, LCD crop/scale | Legacy selections give black. Follow \[6] §13 provisionally for 192-line Mode 4 only. R1.D2 can select MD Mode 5 on the MD VDP | \[6] §§6, 13–14, \[10], `crates/top-vdp/src/lib.rs` (`single-source`) |
//! | Sprite zoom | Partial horizontal zoom. Which SAT ranks widen remains open [U-0410] | All eight | All eight | None | \[6] §10, \[9], \[16] (`single-source`), \[46] (two-sprite detector only) |
//! | Incomplete control pair | Low byte changes live address | Same | Same | First byte only latched. Old address remains effective until the pair completes | \[6] §3, \[37], \[38] (`consensus` for SMS). \[6] §13, \[53] (`single-source` for the PBC delta) |
//! | Data write and buffer | Write loads read buffer | Same | Same normal byte protocol, extra colour latch | Data write leaves read buffer unchanged | \[6] §3, \[37], \[38] (`consensus` for SMS). GG odd-write echo [U-0409]. \[6] §13, \[54] (`single-source` for the PBC delta) |
//! | Data write after code 10 | VRAM | VRAM | VRAM | `MacDonald` reports CRAM for codes 10 and 11. Genesis Plus GX preserves code 10 after a register command. MAME’s MD-mode-4 byte write also accepts code 10 for CRAM. Its control path resets the code to 00 after a register command in the implemented range. **PBC project choice:** retain code 10 after a register command and direct the next data write to CRAM [U-0411]. | \[6] §13, \[53], \[54], \[38] (`single-source` for disputed post-command case) |
//! | Palette / output | RGB222, SMS1 blue tap | RGB222, SMS2 levels | RGB444 native, RGB222 writes in SMS mode | Same six-bit SMS byte in PBC, MD-specific DAC levels. Native MD word-port CRAM packing is documented separately | \[1] p. 13, \[2] p. 20 (`official`), \[31], `crates/top-vdp/src/lib.rs` (`hw-measured` for voltages) |
//! | Raster edges and slots | SMS test phases | SMS2 bus observation | GG-specific timing failures | Different latch/IRQ/collision phases in the same software test. The indexed MD access slots match the SMS2 observer’s relative positions. GG transfer and output phases remain open | \[18] (`single-source`), \[20], \[23], \[27] (`hw-measured` within their scopes), [U-0002], [U-0400], [U-0401] (`unknown` for remaining cases) |
//!
//! The archived project notes platform note includes Genesis/PBC among the systems supporting 224/240 lines (`single-source`). Its cited port work does not identify a PBC height capture. To resolve the disagreement with \[6] §13, run the same height selections on an identified MD/PBC, log V across the frame and count distinct drawn rows in the video output.
//!
//! [U-0002]: archived source
//! [U-0400]: archived source
//! [U-0401]: archived source
//! [U-0409]: archived source
//! [U-0410]: archived source
//! [U-0411]: archived source
//!
//! PBC picture, timing and sound on the MD VDP in Mode 4. Citations refer to the numbered references in `crates/top-md/src/pbc.rs`.
//!
//! ### Timing and clocks
//!
//! Use these nominal scheduler ratios for progressive 256×192 Mode 4. Count blanking lines in the frame total. Schedule from integer master ticks so rounded rates never accumulate error. `MD clock evidence` (`crates/top-vdp/src/lib.rs` clocks), `SMS regional timing` (`crates/top-core/src/sms/mod.rs`).
//!
//! | Host region | Master Hz | Z80 Hz (master / 15) | H32 line | Lines/frame | Frames/s |
//! |---|---:|---:|---|---:|---:|
//! | NTSC | 53,693,175 | 3,579,545 | 342 dots × 10 ticks = 228 Z80 T-states | 262 | ≈59.923 |
//! | PAL | 53,203,424 | ≈3,546,894.93 | 342 dots × 10 ticks = 228 Z80 T-states | 313 | ≈49.701 |
//!
//! Host oscillators and Z80 divisor are `consensus`. A Genesis running SMS software has 171 two-dot slots per active line (`hw-measured`). Using the host H32 ratios and regional frame totals for both PBC profiles is the project choice pending a named PAL PBC capture. Genesis Mode 4 capture \[8], `U-0503` (`docs/unknowns/U-0503-pbc-bus-timing.md`).
//!
//! **Wait states (project choice).** Use ordinary Z80 bus-cycle lengths with zero additional T-states for cartridge fetch/read/write, WRAM fetch/read/write and VDP I/O. Preserve the CPU’s built-in I/O timing. A VDP port strobe and the internal VRAM transfer are separate events. Service queued byte transfers in order, one per eligible slot strictly after the strobe. Eligible slots are listed under *Slot schedule* below. A buffered data read returns the current byte at the strobe and schedules its refill. Status and control-register accesses take effect at the strobe. Neither the VRAM capture nor Sega’s SMS software spacing guidance establishes a PBC /WAIT penalty. `U-0503` (`docs/unknowns/U-0503-pbc-bus-timing.md`) (`unknown` for bus waits and overrun).
//!
//! ### Slot schedule
//!
//! Slot numbers follow the Genesis capture: slot 0 is the first sprite X/name read, and the `active-line slot table` (`crates/top-vdp/src/sms/raster.rs`) lists what each slot fetches. Dots count from d=0, with source X=0 at d=16.
//!
//! 1. **Phase.** Slot s starts at d=(293+2×(s−14)) modulo 342. In the capture's raw samples \[8] /HSYNC falls 0.3–0.4 dot before the /RAS of slot 14 and rises 0.2 dot before that of slot 27, on both captured lines (`hw-measured`, our reading of the published trace). It has no video channel. The die model \[9] reproduces both edges within 0.15 dot and puts X=0 65 dots after the falling sync edge, so sync falls at d=293. `BlastEm` \[10] has the same 65 dots between slot 14 and X=0 (`consensus` of die model and emulator, no video capture). The earlier d=295 applied an original SMS pin measurement to this chip.
//! 2. **Active schedule.** Slots 12–16, 29–30, 40+16k (k=0…7) and 167–170 are free for the CPU. No slot is a refresh. (`hw-measured` \[8], also \[9] and \[10].)
//! 3. **Blank schedule.** A line outside 0–191 and 511, or any slot with R1.D6 clear, has five refreshes at slots 32, 64, 96, 128 and 160. The other 166 slots are free. The five positions are `single-source` (die model \[9]); the count of 166 is `consensus` (\[9], \[10], Genesis Plus GX). `BlastEm` puts the five elsewhere and calls them a guess. A post in the capture thread assumes TMS9918-style alternate refreshes from an SMS2, which the die model contradicts.
//! 4. **Pre-active line.** V=511 uses the active schedule. (`hw-measured` for sprite preparation on SMS2 \[8], die model \[9] and \[10] for this chip.)
//! 5. **Where the schedule switches.** V increments at d=318 (see *Counter and interrupt events*), while slot 27 is about to start. The schedule follows V five dots later, so slot 29 (d=323) is the first one decoded with the new line. The active schedule runs from slot 29 of the raster row before line 511 to slot 28 of row 191. (`single-source`, die model \[9]. `BlastEm` switches at slot 26.)
//! 6. **Display enable.** R1.D6 is not latched per line. A change selects the schedule of the next slot to start. (`consensus` of \[9] and \[10]; the exact dot is `unknown`.)
//! 7. **Service.** One byte moves per free slot, at the slot start, strictly after its strobe. (`hw-measured` for one byte per slot \[8].) The die model needs the byte one to two dots before the slot and `BlastEm` waits three slots, so the minimum latency is `unknown`.
//!
//! ### Counter and interrupt events
//!
//! /HSYNC falls at d=293 (*Slot schedule*, item 1). Three events of a line follow it by 25 dots, at d=318.
//!
//! 1. **V increment.** The capture thread \[8] reports it 50 capture-clock ticks after /HSYNC falls. Two ticks make one dot, so the distance is 25 dots. (`hw-measured` in Genesis mode; the die model \[9] has the same 25 dots.) Applying it with /M3 asserted is an inference: the counter decode in \[9] does not depend on the bus mode.
//! 2. **Line event.** The same post puts it on the same tick as the increment. The counter in R10 is tested with the new V: it decrements, or raises the request and reloads, for V=0–192, and only reloads for every other V. (`hw-measured` in Genesis mode for the dot.)
//! 3. **Frame flag.** With /M3 asserted the die model \[9] appears to raise it with the increment to V=192. In Genesis mode it comes 48 dots after /HSYNC falls instead. (`single-source`, no capture.) A status read on the dot itself is not covered by any source.
//! 4. **Fetches ahead of the increment.** The sprite reads from slot 0 (d=265) and the scroll latch (d=313) already belong to the next line. They use the value V is about to take. The d=313 position of the scroll latch is a project choice that no source here measures.
//! 5. **Raster line.** The output line changes at d=309, nine dots before V. The host field cut stays at d=256 of row 191. Both are host conventions, not hardware events.
//! 6. **Mode 5.** With R1.D2 set, V steps at the Mode 5 position, d=256. Changing R1.D2 between the two positions therefore steps V twice or not at all on that line, as on the native port (`crates/top-vdp/src/mode4.rs`). No capture covers it.
//!
//! Known differences from the die model, all tracked in `U-0503`:
//!
//! - The queue is lossless. The die model holds four entries and appears to lose data when a fifth arrives; `BlastEm` holds four and delays the writer. Neither has a /WAIT to the Z80. The 512-entry limit is a guard that a Z80 cannot reach, not hardware behaviour.
//! - Sprite and background fetches keep updating the picture latches while R1.D6 is clear. The die model stops them.
//!
//! These rules replaced `HACK-0012`. The native word port has its own schedule in `crates/top-vdp/src/mode4.rs`.
//!
//! \[8] [Genesis Mode 4 VRAM timing thread](https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming), Mask of Destiny's 100 MHz capture `mode4_analysis.zip`, about two active lines of one unidentified console, and `TmEE`'s SMS2 observations.
//! \[9] [Nuked-MD](https://github.com/nukeykt/Nuked-MD) commit `594ca2a4`, die-derived netlist read statically, not simulated: `vdp.c:1801-1861` and `1928-2038` (slot decode), `1888` and `2142-2169` (sync), `1904`, `5454`, `5526`, `5654` (pixel delay), `1192` and `1706-1712` (FIFO).
//! \[10] [`BlastEm`](https://github.com/libretro/blastem) commit `b910633a`: `vdp.c:4619-4730` (slot map), `569-580` (refresh), `932` (display enable), `6082-6110` (full FIFO). Genesis Plus GX commit `6f6d34f4`: `core/vdp_ctrl.c:188`.
//!
//! ### Picture and sound
//!
//! | Observable on MD through PBC | Evidence and confidence |
//! |---|---|
//! | Select Mode 4 with R0.D2 set and R1.D2 clear. Software sees one 4-bpp tile plane, a 16 KiB VRAM address space, 64 sprite entries and up to eight sprites on a line. SMS1 name-table row folding is absent. | `VDP comparison` (`crates/top-vdp/src/sms/mod.rs`), `MacDonald` §§7, 10, 13 \[1] (`single-source`) |
//! | TMS9918 legacy selections display black. R1.D2 can select MD Mode 5, so a game that sets this otherwise unused SMS bit can leave Mode 4. The supported SMS picture is provisionally 256×192. The SMS2 224/240 selections are disputed. | `MacDonald` §13 \[1], `U-0500` (`docs/unknowns/U-0500-pbc-extended-height.md`) (`single-source` for black, Mode 5 select and 192-only behavior, `unknown` for verified extended-height results) |
//! | R1.D1 selects 8×8 or 8×16 sprites. R1.D0 leaves their size unchanged. The 315-5246 doubles sprites on request, and the 315-5124 has partial horizontal doubling. | `SMS VDP sprite evaluation and PBC comparison` (`crates/top-vdp/src/sms/mod.rs`) (`single-source`) |
//! | A lone first control byte leaves the old address effective. A data write leaves the old read buffer intact. Data writes with code 10 or 11 select CRAM. Whether a register write leaves code 10 active is disputed. The provisional choice retains it. | `MacDonald` §13 \[1], `VDP comparison` (`crates/top-vdp/src/sms/mod.rs`), [U-0411] (`single-source` for each PBC observation) |
//! | A CRAM byte supplies two bits per channel, in the order xxBBGGRR. Codes 0–3 select MD DAC levels 0, 99, 162 and 255 on the normalized 8-bit scale. `TmEE` measured approximately 0, 368, 604 and 952 mV in SMS mode on MD1/MD2. | `VDP comparison` (`crates/top-vdp/src/sms/mod.rs`) (`single-source` for PBC byte packing), [TmEE measurement](https://gendev.spritesmind.net/forum/viewtopic.php?t=2189#p27367), `MD DAC, claim 49` (`crates/top-vdp/src/lib.rs` video dac output levels) (`hw-measured` for those boards) |
//! | MD active-line VRAM fetch blocks and CPU access opportunities have a published trace. See *Slot schedule* for other lines and transitions. | [Genesis timing capture](https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#95841) (`hw-measured`), [U-0503] (`unknown` for gaps) |
//!
//! The host’s integrated Sega PSG supplies three tone channels and one noise channel through the SMS write ports. The original converter supplies no YM2413. The native MD YM2612 has no register window in this Z80 map. `MacDonald` reports $FF on reads at $F0–$F2 and ignored writes on his MD/PBC. Use that result for the stock profile. Reports of possible bus contention with external FM hardware leave readback on other board/adapter combinations open. Port map \[7], FM board discussion \[6], `U-0504` (`docs/unknowns/U-0504-pbc-fm-port-readback.md`). `MD PSG` (`crates/top-psg/src/lib.rs`), `system §§1.4, 6.2` (`crates/top-core/src/sms/mod.rs`), PBC hardware \[2] (`single-source` for stock PBC routing).
//!
//!
//! [U-0411]: archived source
//! [U-0500]: archived source
//! [U-0503]: archived source
//! [U-0504]: archived source
use super::{DotSink, MemBlock, MemClass, MemId, Ports, RenderError, StateError, VideoHacks};
use crate::mode4::{self, Mode4Access, Mode4Run};
use crate::sms::render::{self, MdMode4Picture};
use crate::{Raster, Region};
use top_bus::observe::PbcTransfer;
use top_state::{Pod, Put};

const STATE: MemId = MemId {
    path: *b"VDPB",
    key: 1,
};
const VERSION: u8 = 4;
/// Same layout, written while V stepped at d=256 and the line event was at
/// d=313. [`Ports::upgrade_pbc`] converts it on load.
const EARLY_V_VERSION: u8 = 3;
const ADDRESS: usize = 1;
const CODE: usize = 3;
const PHASE: usize = 4;
const BUFFER: usize = 6;
const H_LATCH: usize = 7;
const QUEUE_HEAD: usize = 8;
const QUEUE_COUNT: usize = QUEUE_HEAD + 2;
const QUEUE: usize = QUEUE_COUNT + 2;
// The fastest consecutive guest port instructions take 11 T-states each.
// Even 193 restricted lines can build up fewer than 400 entries at 19
// services per line; the remaining lines drain faster than the guest issues.
const QUEUE_CAPACITY: usize = 512;
const FLAGS: usize = QUEUE + QUEUE_CAPACITY * 4;
const PICTURE: usize = FLAGS + 1;
const LEN: usize = PICTURE + MdMode4Picture::WIRE_LEN;
const READ: u8 = 1;
const VRAM: u8 = 2;
const CRAM: u8 = 3;
const LINE: u8 = 2;
const FRAME: u8 = 4;
const OVERFLOW: u8 = 0x40;
const COLLISION: u8 = 0x20;
pub(crate) const HEIGHT: u16 = 192;
pub(crate) const DOT_TICKS: u16 = 30;
pub(crate) const LINE_TICKS: u16 = 342 * DOT_TICKS;

/// Internal H at which the raster line changes (d=309), ahead of the V step.
pub(crate) const LINE_ORIGIN: u16 = 0x1e9;
/// Internal H of the V increment, line event and frame flag (d=318).
pub(crate) const V_STEP: u16 = 0x1f2;
/// Internal H of the host field cut (d=256), on the last picture row. Fetches
/// from here on belong to the next line, before V increments.
pub(crate) const FIELD_CUT: u16 = 0x10a;
/// Internal H of the scroll latch and sprite overflow test (d=313).
const SCROLL_LATCH: u16 = 0x1ed;

pub(crate) const fn next_h(h: u16) -> u16 {
    match h {
        0x127..=0x1d1 => 0x1d2,
        _ => (h + 1) & 511,
    }
}

pub(crate) const fn rows(region: Region) -> (u16, u16) {
    match region {
        Region::Ntsc => (0xda, 0x1d5),
        Region::Pal => (0xf2, 0x1ba),
    }
}

struct PictureWire<'a>(&'a mut [u8]);

impl Put for PictureWire<'_> {
    fn put(&mut self, bytes: &[u8]) {
        let (head, rest) = core::mem::take(&mut self.0).split_at_mut(bytes.len());
        head.copy_from_slice(bytes);
        self.0 = rest;
    }
}

pub(crate) const fn physical_row(region: Region, v: u16) -> u16 {
    let (last, first) = rows(region);
    if v >= first { last + 1 + v - first } else { v }
}

fn next_v(region: Region, v: u16) -> u16 {
    let (last, first) = rows(region);
    if v == last { first } else { (v + 1) & 511 }
}

fn previous_v(region: Region, v: u16) -> u16 {
    let (last, first) = rows(region);
    if v == first {
        last
    } else {
        v.wrapping_sub(1) & 511
    }
}

pub(crate) fn advance_beam(raster: &mut Raster) {
    let s = &mut raster.state;
    s.h = next_h(s.h);
    if s.h == V_STEP {
        s.v = next_v(raster.config.region, s.v);
        s.vblank = (HEIGHT..511).contains(&s.v);
    }
}

pub(super) struct BytePorts(MemBlock);

impl BytePorts {
    fn new() -> Self {
        let mut block = MemBlock::new(STATE, MemClass::Volatile, LEN);
        assert!(block.set(0, VERSION));
        Self(block)
    }

    fn set(&mut self, offset: usize, value: u8) {
        assert!(self.0.set(offset, value));
    }

    fn take_low(&mut self) -> Option<u8> {
        let phase = self.0.bytes()[PHASE];
        let low = self.0.bytes()[PHASE + 1];
        self.clear_phase();
        (phase != 0).then_some(low)
    }

    fn clear_phase(&mut self) {
        assert!(self.0.write(PHASE, &[0; 2]));
    }

    fn issue(&mut self, kind: u8, value: u8) -> Result<(), RenderError> {
        let bytes = self.0.bytes();
        let count = word(bytes, QUEUE_COUNT);
        if count == QUEUE_CAPACITY {
            return Err(RenderError::PbcTransferBusy);
        }
        let address = u16::from_le_bytes([bytes[ADDRESS], bytes[ADDRESS + 1]]);
        let [lo, hi] = address.to_le_bytes();
        let tail = queue_offset(word(bytes, QUEUE_HEAD) + count);
        self.write(tail, &[kind, lo, hi, value]);
        self.write_count(count + 1);
        self.write(ADDRESS, &((address + 1) & 0x3fff).to_le_bytes());
        Ok(())
    }

    fn dequeue(&mut self) -> Option<[u8; 4]> {
        let bytes = self.0.bytes();
        let count = word(bytes, QUEUE_COUNT);
        if count == 0 {
            return None;
        }
        let head = word(bytes, QUEUE_HEAD);
        let offset = queue_offset(head);
        let transfer = bytes[offset..offset + 4].try_into().unwrap();
        let next_head = if count == 1 {
            0
        } else {
            (head + 1) % QUEUE_CAPACITY
        };
        self.write(offset, &[0; 4]);
        self.write(QUEUE_HEAD, &u16::try_from(next_head).unwrap().to_le_bytes());
        self.write_count(count - 1);
        Some(transfer)
    }

    fn write_count(&mut self, count: usize) {
        self.write(QUEUE_COUNT, &u16::try_from(count).unwrap().to_le_bytes());
    }

    fn picture(&self) -> MdMode4Picture {
        picture(self.0.bytes()).expect("validated PBC picture")
    }

    fn write_picture(&mut self, picture: &MdMode4Picture) {
        let mut wire = [0; MdMode4Picture::WIRE_LEN];
        picture.put(&mut PictureWire(&mut wire));
        self.write(PICTURE, &wire);
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) {
        assert!(self.0.write(offset, bytes));
    }

    pub(super) const fn block(&self) -> &MemBlock {
        &self.0
    }

    pub(super) const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.0
    }
}

impl Ports {
    /// Separately versioned byte-port, transfer and raster continuation block.
    pub const PBC_STATE: MemId = STATE;

    /// Enable the dedicated compatibility-byte interface at cold load.
    pub fn enable_pbc(&mut self) {
        self.pbc = Some(alloc::boxed::Box::new(BytePorts::new()));
    }

    pub(super) fn pbc(&self) -> &BytePorts {
        self.pbc.as_deref().expect("PBC VDP profile")
    }

    fn pbc_mut(&mut self) -> &mut BytePorts {
        self.pbc.as_deref_mut().expect("PBC VDP profile")
    }

    /// Append the PBC-only byte state to the composition description.
    pub fn describe_pbc(w: &mut impl Put) {
        w.put(&STATE.path);
        w.put(&[VERSION]);
        w.put(b"address:u14;code:u2;phase:option-byte;buffer:byte;h:byte;");
        w.put(
            b"transfer:head-u16,count-u16,512(kind-byte,address-u14,value-byte);sprite-flags:byte;",
        );
        MdMode4Picture::describe(w);
    }

    /// # Errors
    /// Rejects invalid PBC command, transfer queue or fetch state before apply.
    pub fn validate_pbc_block(id: MemId, wire: &[u8]) -> Result<(), StateError> {
        if id != STATE {
            return Ok(());
        }
        if wire.len() != LEN
            || !matches!(wire[0], EARLY_V_VERSION | VERSION)
            || wire[ADDRESS + 1] > 0x3f
            || wire[CODE] > 3
            || wire[PHASE] > 1
            || (wire[PHASE] == 0 && wire[PHASE + 1] != 0)
            || wire[FLAGS] & !(OVERFLOW | COLLISION) != 0
            || !valid_queue(wire)
            || !picture(wire)?.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Put V back to the line being drawn when a version 3 image was cut
    /// between the old and the new V step. Runs after its blocks are in place.
    pub(super) fn upgrade_pbc(&mut self) {
        if self
            .pbc
            .as_ref()
            .is_none_or(|pbc| pbc.0.bytes()[0] != EARLY_V_VERSION)
        {
            return;
        }
        self.pbc_mut().set(0, VERSION);
        let region = self.raster.config.region;
        let fixed = self.pbc_fixed_raster();
        let s = &mut self.raster.state;
        if !fixed || !(FIELD_CUT..V_STEP).contains(&s.h) {
            return;
        }
        if s.h >= SCROLL_LATCH && s.v <= HEIGHT {
            // The old line event has run and runs again at the new dot. A
            // request with a full counter is taken as the one it raised.
            s.reload_counter = if s.pending & LINE != 0 && s.reload_counter == s.reg[10] {
                0
            } else {
                s.reload_counter.wrapping_add(1)
            };
        }
        s.v = previous_v(region, s.v);
        s.vblank = (HEIGHT..511).contains(&s.v);
    }

    /// The fixed H32/192-line PBC raster also clocks legacy black output.
    #[must_use]
    pub const fn pbc_fixed_raster(&self) -> bool {
        self.pbc.is_some() && self.raster.state.reg[1] & 4 == 0
    }

    /// Capture the current H byte after the dot at the pin strobe.
    pub fn pbc_latch_h(&mut self) {
        let h = (self.raster.state.h >> 1).to_le_bytes()[0];
        self.pbc_mut().set(H_LATCH, h);
    }

    #[must_use]
    pub fn pbc_h_counter(&self) -> u8 {
        self.pbc().0.bytes()[H_LATCH]
    }

    #[must_use]
    pub fn pbc_v_counter(&self) -> u8 {
        self.raster.state.v.to_le_bytes()[0]
    }

    #[must_use]
    pub fn pbc_peek_data(&self) -> u8 {
        self.pbc().0.bytes()[BUFFER]
    }

    #[must_use]
    pub fn pbc_peek_status(&self) -> u8 {
        let frame = u8::from(self.raster.state.pending & FRAME != 0) << 7;
        frame | self.pbc().0.bytes()[FLAGS]
    }

    #[must_use]
    pub fn pbc_irq(&self) -> bool {
        let s = &self.raster.state;
        (s.pending & FRAME != 0 && s.reg[1] & 0x20 != 0)
            || (s.pending & LINE != 0 && s.reg[0] & 0x10 != 0)
    }

    /// Commit the side effects after the sampled status byte is captured.
    pub fn pbc_acknowledge_status(&mut self) {
        self.raster.state.pending &= !(LINE | FRAME);
        let pbc = self.pbc_mut();
        pbc.clear_phase();
        pbc.set(FLAGS, 0);
    }

    /// Commit a buffered read after sampling the old value.
    ///
    /// # Errors
    /// The PBC transfer queue must have room.
    pub fn pbc_refill_data(&mut self) -> Result<(), RenderError> {
        let pbc = self.pbc_mut();
        pbc.issue(READ, 0)?;
        pbc.clear_phase();
        Ok(())
    }

    /// # Errors
    /// The PBC transfer queue must have room.
    pub fn pbc_write_data(&mut self, value: u8) -> Result<(), RenderError> {
        let pbc = self.pbc_mut();
        let kind = if pbc.0.bytes()[CODE] & 2 == 0 {
            VRAM
        } else {
            CRAM
        };
        pbc.issue(kind, value)?;
        pbc.clear_phase();
        Ok(())
    }

    /// Latch the next byte of a compatibility-port command.
    ///
    /// # Errors
    /// A read command requires room in the PBC transfer queue.
    pub fn pbc_write_control(&mut self, high: u8) -> Result<(), RenderError> {
        let pbc = self.pbc_mut();
        let code = high >> 6;
        if pbc.0.bytes()[PHASE] != 0
            && code == 0
            && word(pbc.0.bytes(), QUEUE_COUNT) == QUEUE_CAPACITY
        {
            return Err(RenderError::PbcTransferBusy);
        }
        let Some(low) = pbc.take_low() else {
            pbc.write(PHASE, &[1, high]);
            return Ok(());
        };
        pbc.write(ADDRESS, &[low, high & 0x3f, code]);
        match code {
            0 => pbc.issue(READ, 0)?,
            2 => {
                let index = usize::from(high & 0x0f);
                let was_mode4 = self.raster.mode4();
                if index <= 10 || self.raster.state.reg[1] & 4 != 0 {
                    self.raster.state.reg[index] = low;
                    if was_mode4 != self.raster.mode4() {
                        self.pbc_mut().write_picture(&MdMode4Picture::default());
                    }
                    if !self.pbc_fixed_raster() {
                        self.refresh_line();
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Clock the MD dot and service before a coincident CPU strobe. The slot
    /// sees only transfers queued before this dot.
    ///
    /// # Errors
    /// Propagates native renderer errors when the guest selects Mode 5.
    pub fn pbc_clock_dot(
        &mut self,
        at: u64,
        hacks: VideoHacks,
        sink: &mut impl DotSink,
    ) -> Result<(), RenderError> {
        if !self.pbc_fixed_raster() {
            if at != 0 {
                self.tick_pixel();
            }
            if self.raster.state.h & 1 == 0 {
                self.pbc_service_byte();
            }
            return self.pbc_render_mode5(at, hacks, sink);
        }
        let mode4 = self.raster.mode4();
        if at != 0 {
            advance_beam(&mut self.raster);
        }
        let h = self.raster.state.h;
        if mode4 {
            self.pbc_mode4_slot(at, sink);
        } else if h & 1 == 0 {
            self.pbc_service_byte();
        }
        match h {
            SCROLL_LATCH if mode4 => {
                let line = next_v(self.raster.config.region, self.raster.state.v);
                self.mode4_latch_scroll(line);
            }
            V_STEP => {
                let s = &mut self.raster.state;
                if s.v == HEIGHT {
                    s.pending |= FRAME;
                }
                if s.v > HEIGHT {
                    s.reload_counter = s.reg[10];
                } else if s.reload_counter == 0 {
                    s.pending |= LINE;
                    s.reload_counter = s.reg[10];
                } else {
                    s.reload_counter -= 1;
                }
            }
            _ => {}
        }
        self.emit_mode4_dot(at, VideoHacks::STRICT, sink);
        Ok(())
    }

    pub(super) fn mode4_output_line(&self) -> u16 {
        let s = &self.raster.state;
        let region = self.raster.config.region;
        // V steps nine dots after the raster line begins on both bus profiles.
        let ahead = if self.pbc.is_none() {
            mode4::NATIVE_LINE_ORIGIN..mode4::NATIVE_V_STEP
        } else {
            LINE_ORIGIN..V_STEP
        };
        if ahead.contains(&s.h) {
            next_v(region, s.v)
        } else {
            s.v
        }
    }

    fn pbc_mode4_slot(&mut self, at: u64, sink: &mut impl DotSink) {
        if let Some((line, dot, slot, true)) = self.mode4_slot() {
            let transfer = self.pbc_service_byte();
            sink.pbc_slot(at, line, dot, slot, transfer);
        }
    }

    /// The converter's slot phase. Native play shares the fetches.
    fn mode4_slot(&mut self) -> Option<(u16, u16, u16, bool)> {
        let s = &self.raster.state;
        let dot = mode4::pbc_dot(s.h);
        let v = s.v;
        let display = s.reg[1] & 0x40 != 0;
        let region = self.raster.config.region;
        if dot == 0 {
            let mut picture = self.fetch_picture();
            picture.start_line();
            self.store_fetch_picture(&picture);
        }
        let slot = mode4::pbc_slot(dot)?;
        // The service schedule wraps at d=0, so the slots after the V step
        // still belong to the previous row.
        let v_step = mode4::pbc_dot(V_STEP);
        let line = if dot >= v_step {
            previous_v(region, v)
        } else {
            v
        };
        let schedule_line = if dot >= mode4::PBC_SCHEDULE_DOT {
            v
        } else {
            line
        };
        let scheduled = (schedule_line < HEIGHT || schedule_line == 511) && display;
        // Sprite reads for the next line start before V names it.
        let fetch_line = if (mode4::pbc_dot(FIELD_CUT)..v_step).contains(&dot) {
            next_v(region, v)
        } else {
            v
        };
        self.mode4_fetch_slot(fetch_line, slot, fetch_line < HEIGHT);
        let external = if scheduled {
            mode4::pbc_external(slot)
        } else {
            !mode4::pbc_blank_refresh(slot)
        };
        Some((line, dot, slot, external))
    }

    pub(super) fn native_mode4_slot(&mut self, read: impl FnOnce(u32) -> Option<u16>) {
        use crate::Access;
        let s = &self.raster.state;
        let (h, v) = (s.h, s.v);
        let display = s.reg[1] & 0x40 != 0;
        if h == 0 {
            self.mode4_picture.start_line();
        } else if h == 0x1ed {
            self.mode4_latch_scroll(v);
        }
        let Some(slot) = mode4::native_slot(h) else {
            return;
        };
        let line = if (mode4::NATIVE_V_STEP..mode4::NATIVE_SCHEDULE_SWITCH).contains(&h) {
            previous_v(self.raster.config.region, v)
        } else {
            v
        };
        let active = line < HEIGHT || line == 511;
        self.mode4_fetch_slot(v, slot, active);
        let access = if active && display {
            if mode4::pbc_external(slot) {
                Access::External
            } else {
                // Any fetch only ages the FIFO and lets the source side run.
                Access::PatternA
            }
        } else if mode4::pbc_blank_refresh(slot) {
            Access::Refresh
        } else {
            Access::External
        };
        self.service_bus_slot(access, read);
    }

    /// Latch the scroll and overflow state of the line about to be drawn.
    fn mode4_latch_scroll(&mut self, line: u16) {
        let mut picture = self.fetch_picture();
        picture.latch_scroll(&self.mode4_registers(), line);
        if line < HEIGHT && picture.overflow() {
            self.mode4_flag(OVERFLOW);
        }
        self.store_fetch_picture(&picture);
    }

    fn fetch_picture(&self) -> MdMode4Picture {
        self.pbc
            .as_ref()
            .map_or_else(|| self.mode4_picture, |pbc| pbc.picture())
    }

    fn store_fetch_picture(&mut self, picture: &MdMode4Picture) {
        if let Some(pbc) = &mut self.pbc {
            pbc.write_picture(picture);
        } else {
            self.mode4_picture = *picture;
        }
    }

    fn mode4_fetch_slot(&mut self, v: u16, slot: u16, sprites: bool) {
        let regs = self.mode4_registers();
        let mut picture;
        match slot {
            0..=11 | 17..=28 if sprites => {
                let (run, offset) = if slot < 12 {
                    (Mode4Run::Sprites0To3, slot)
                } else {
                    (Mode4Run::Sprites4To7, slot - 17)
                };
                picture = self.fetch_picture();
                if slot == 0 {
                    picture.start_sprite_fetch();
                }
                let (index, phase) = match run.access(offset).unwrap() {
                    Mode4Access::SpriteAttributes(index) => (index, 0),
                    Mode4Access::SpritePattern(index) => (index, 1 + offset % 2),
                    _ => unreachable!("sprite slot"),
                };
                picture.sprite(self, &regs, usize::from(index), phase);
            }
            31..=166 => {
                let first_y = mode4::pbc_y_pair(slot);
                let background = v < HEIGHT && slot >= 39 && (slot - 39) % 4 != 1;
                if first_y.is_none() && !background {
                    return;
                }
                picture = self.fetch_picture();
                if slot == 31 {
                    let target = next_v(self.raster.config.region, v);
                    picture.start_scan((target < HEIGHT).then_some(target));
                }
                if let Some(first) = first_y {
                    picture.sprite_y(self, &regs, first);
                }
                if background {
                    picture.background(self, &regs, v, slot);
                }
            }
            _ => return,
        }
        self.store_fetch_picture(&picture);
    }

    /// Sample the winner at the output dot and latch collision at that edge.
    pub(super) fn mode4_pixel(&mut self, x: u16) -> u8 {
        let (pixel, collision) = self.fetch_picture().pixel(x);
        if collision {
            self.mode4_flag(COLLISION);
        }
        pixel
    }

    fn mode4_registers(&self) -> [u8; 11] {
        let mut registers: [u8; 11] = self.raster.state.reg[..11].try_into().unwrap();
        // PBC spec: R1.D0 leaves both sprite dimensions unchanged.
        registers[1] &= !1;
        registers
    }

    fn mode4_flag(&mut self, flag: u8) {
        if let Some(pbc) = &mut self.pbc {
            pbc.set(FLAGS, pbc.0.bytes()[FLAGS] | flag);
        } else {
            self.picture.flags |= flag;
        }
    }

    fn pbc_service_byte(&mut self) -> Option<PbcTransfer> {
        let [kind, lo, hi, value] = self.pbc_mut().dequeue()?;
        let address = u16::from_le_bytes([lo, hi]);
        Some(match kind {
            READ => {
                let value = self.vram.bytes()[usize::from(address ^ 1)];
                self.pbc_mut().set(BUFFER, value);
                PbcTransfer::Read { address, value }
            }
            VRAM => {
                self.store_byte(u32::from(address ^ 1), value);
                PbcTransfer::Vram { address, value }
            }
            CRAM => {
                let index = usize::from(address & 31);
                let colour = u16::from(value);
                let colour = (colour & 3) << 1 | (colour & 0x0c) << 3 | (colour & 0x30) << 5;
                assert!(self.cram.set16(index * 2, colour));
                self.palette[index] = colour;
                PbcTransfer::Cram { address, value }
            }
            _ => unreachable!("validated PBC transfer"),
        })
    }
}

fn word(wire: &[u8], offset: usize) -> usize {
    usize::from(u16::from_le_bytes([wire[offset], wire[offset + 1]]))
}

const fn queue_offset(index: usize) -> usize {
    QUEUE + index % QUEUE_CAPACITY * 4
}

fn valid_queue(wire: &[u8]) -> bool {
    let head = word(wire, QUEUE_HEAD);
    let count = word(wire, QUEUE_COUNT);
    if head >= QUEUE_CAPACITY || count > QUEUE_CAPACITY || (count == 0 && head != 0) {
        return false;
    }
    wire[QUEUE..FLAGS]
        .chunks_exact(4)
        .enumerate()
        .all(|(index, entry)| {
            let queued = (index + QUEUE_CAPACITY - head) % QUEUE_CAPACITY < count;
            if queued {
                (READ..=CRAM).contains(&entry[0])
                    && entry[2] <= 0x3f
                    && (entry[0] != READ || entry[3] == 0)
            } else {
                entry == [0; 4]
            }
        })
}

fn picture(wire: &[u8]) -> Result<MdMode4Picture, StateError> {
    let mut picture = MdMode4Picture::default();
    picture.get(&mut &wire[PICTURE..])?;
    Ok(picture)
}

impl render::Mode4Fetch for Ports {
    fn pair(&self, address: usize) -> [u8; 2] {
        let (word, _) = self.mode4_fetch(u16::try_from(address).expect("Mode 4 logical address"));
        word.to_be_bytes()
    }
}

#[cfg(test)]
mod tests;
