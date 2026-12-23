// SPDX-License-Identifier: MPL-2.0
//! 315-5313 (Yamaha YM7101) — Mega Drive / Genesis VDP: raster, ports, DMA,
//! FIFO, slots and Mode 5 rendering.
//!
//! # Used in
//!
//! Mega Drive / Genesis (NTSC and PAL), including 32X and Mega CD compositions
//! and the later integrated ASICs below. Unless a revision row says otherwise,
//! the behaviour is the discrete 315-5313 / YM7101 behaviour. The part number
//! programmers meet is the 315-5313; early boards use the Yamaha YM7101, the
//! same VDP die family. Later boards fold that VDP into FC1004, FF1004,
//! Toshiba T9N13BF / TC6158AF, FJ3002 or FQ8007 \[11]. Revision deltas are
//! mostly unsettled (U-0003, U-0004).
//!
//! Chipset per board, from the `SEGAChips` revision table. Photos exist for some rows (`hw-measured` identity); the behavioural notes are `single-source` unless a second source is named.
//!
//! | boards | VDP silicon | note |
//! |---|---|---|
//! | MD1 VA0–VA3 | YM7101 | Discrete. EDCLK is a separate circuit (VA0 discrete, VA1 315-5339, VA2 315-5345, VA3 inside the arbiter). |
//! | MD1 VA4–VA6.8 | YM7101 or FC1001 | FC1001 is the YM7101 on a thinner process. VA5 arbiter is 315-5402 (TMSS disputed, `U-0011`). VA6+ arbiter is 315-5433. |
//! | MD1 VA7, MD2 VA0–VA1.8, VA3, CDX, Wondermega, Nomad (FF1004), Mega Jet, `LaserActive`, Mega PC | FC1004 or FF1004 | VDP, arbiter, I/O, FM and TMSS in one ASIC. FM is the YM3438 cell. |
//! | MD2 VA2 / VA2.3 | Toshiba T9N13BF or TC6158AF | Discrete YM2612 beside the ASIC. TC6158AF is reported to have broken shadow/highlight. `single-source`. `U-0004`. |
//! | MD2 VA4, Genesis 3 VA1 | FJ3002 | 68000 and Z80 integrated. 128 KiB remap is the Genesis 3 formula above. |
//! | Genesis 3 VA2, Pico, clones | FQ8007 | Same class as FJ3002 for the purposes of this spec. Differences are `U-0004`. |
//! | Teradrive | YM7101 | Discrete YM3438. 128 KiB of VRAM actually fitted. |
//!
//! Sega Retro has claimed that the VA7 integrated VDP has broken PAL. The docs census records that claim as unverified and in conflict with other revision notes. `unknown`, `U-0004`, `U-0015`.
//!
//! Debug-register plane-AND instability is concentrated on early 315-5313 / YM7101, not on the integrated ASICs. `U-0003`.
//!
//! # Overview
//!
//! Pixel coordinates: display X = 0 is the first active pixel, increasing to
//! the right. In H40 and H32 that pixel leaves the DAC while internal H reads
//! `0x01A`, so display X = (internal H at the DAC) - `0x01A`. A slot's internal
//! H is where its memory access starts, not the DAC instant: a CRAM write in a
//! slot starting at internal H `h` reaches the DAC at `h + 2`. Display Y = 0 is
//! the first active line. Internal H and V are the 9-bit counters; a 68000 read
//! of `$C00008` returns the external 8-bit counters defined under Horizontal
//! counter below.
//!
//! `Raster` in this module owns clocks, registers, counters, interrupts and
//! status. The slot schedules and their per-slot tables are in
//! `crates/top-vdp/src/slots.rs` (`Width`, `Access`, `Line`). The command port,
//! FIFO, DMA, 128 KiB mode and debug register are in
//! `crates/top-vdp/src/ports.rs` (`Ports`, `DmaPhase`). Mode 5 rendering,
//! planes and the window, sprites, shadow/highlight and the video DAC are in
//! `crates/top-vdp/src/ports/render.rs`. The native Mode 4 sketch is in
//! `crates/top-vdp/src/mode4.rs`; the PBC byte-strobe path is in
//! `crates/top-vdp/src/ports/pbc.rs`. Field prediction is in
//! `crates/top-vdp/src/field.rs`. [`Ports::render_until`] outputs timestamped
//! spans to a session-owned sink and [`Ports::step_video`] exposes the same
//! path one DAC sample at a time. [`VideoHackDefaults::DEFAULT`] selects the
//! registered timing and picture hypotheses; strict mode reports each disabled
//! [`HackId`] required by the next dot. Undefined DMA destinations stop in
//! [`DmaPhase::Unsupported`].
//!
//! A memory slot is the unit of VRAM, CRAM and VSRAM access: rendering,
//! refresh, the FIFO and DMA consume slots, not 68000 cycles directly. Vertical
//! timing does not change the slot pattern; a PAL line and an NTSC line of the
//! same horizontal mode are the same length. Whether any rate-dependent
//! divergence exists beyond that is U-0015.
//!
//! # Register / port map
//!
//! ```text
//! CPU address        Access   Function
//! $C00000, $C00002   R/W word Data port (same port)
//! $C00004, $C00006   R word   Status register
//! $C00004, $C00006   W word   Control port: register write or command half
//! $C00008            R word   External HV counter unless the latch is armed
//! $C0000A            R word   HV counter mirror treated as consensus (see below)
//! $C00011            W byte   PSG inside the VDP (see crates/top-psg/src/lib.rs)
//! $C00018            W word   Debug-register selector, bits 11-8 (ports.rs)
//! $C0001C            W word   Debug / test data port (ports.rs)
//!
//! Reg  Field
//! $00  Mode set 1: LCB, IE1, M4 legacy, M3/HV-latch, bit 0 no Mode 5 effect
//! $01  Mode set 2: 128K, DISP, IE0, M1/DMA, M2/V30, M5
//! $02  Plane A nametable base A15-A13 ($2000-aligned); bit 6 = A16 in 128 KiB
//! $03  Window nametable base A15-A11 ($800-aligned; A11 ignored in H40)
//! $04  Plane B nametable base A15-A13; bit 3 = A16 in 128 KiB
//! $05  Sprite attribute table base A15-A9; bit 7 = A16 (cache compare)
//! $06  Sprite pattern base; bit 5 = pattern A16 in 128 KiB, unused in 64 KiB
//! $07  Backdrop palette (bits 5-4) and colour (bits 3-0)
//! $08  Unused in Mode 5 (legacy H scroll)
//! $09  Unused in Mode 5 (legacy V scroll)
//! $0A  Horizontal interrupt reload
//! $0B  Mode set 3: IE2, V-scroll size, H-scroll mode
//! $0C  Mode set 4: RS0, VS, HS, EXT, S/H, LSM1-0 interlace, RS1
//! $0D  Horizontal scroll table base A15-A10 (bit 6 = A16 in 128 KiB, ares \[8])
//! $0E  Pattern generator A16: A bit 0, B bit 4 only with bit 0 (single-source)
//! $0F  Auto-increment (unsigned byte, modulo 2^17)
//! $10  Plane size: vertical bits 5-4, horizontal bits 1-0 (all 16 codes, below)
//! $11  Window X: RIGT bit 7, WHP bits 4-0 (16-pixel units)
//! $12  Window Y: DOWN bit 7, WVP bits 4-0 (8-line units)
//! $13  DMA length low byte (0 means 65536)
//! $14  DMA length high byte
//! $15  DMA source SA8-SA1
//! $16  DMA source SA16-SA9
//! $17  DMA source SA22-SA17, SA23/type bits 7-6 (see ports.rs)
//! $18-$1F No Mode 5 register; writes ignored (outside Mode 5, > $0A ignored)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Clocks.** NTSC master 53,693,175 Hz and PAL 53,203,424 Hz, 68000 at
//!    master / 7 and Z80 at master / 15 (consensus \[1]\[2]\[7]\[8]\[9]). One
//!    H32 pixel is 10 master clocks and one normal H40 pixel outside stretched
//!    sync is 8 (hw-measured \[7]). Normal line length is 3420 master clocks
//!    with 420 H40 or 342 H32 pixels and 210 or 171 memory slots of two pixels
//!    (hw-measured \[2]\[7]). Fast H32 ($0C = $80) is unsettled: 2736 (Kabuto
//!    \[2], single author) or 2795 (Exodus EDCLK converter \[7]); U-0118.
//! 2. **Registers.** A register write is a control word with top bits `10`;
//!    bit 13 is ignored, the number is bits 12-8 and data is bits 7-0. It does
//!    not consume a pending command second half when the latch is clear; when
//!    the latch is set the word is the second half whatever its top bits are
//!    (consensus \[3]\[8]\[9]). All 24 registers exist in Mode 5; outside
//!    Mode 5 numbers above $0A are ignored and earlier values are retained
//!    (consensus on the cutoff, hw-measured on retention \[2]). Bit 1 of $00
//!    arms the HV latch on its rising edge and HL recaptures while armed
//!    (hw-measured, Exodus \[7]; instant U-0014). Changing $0C bit 7 can
//!    corrupt VRAM (hw-measured, single author \[2]).
//! 3. **Plane size $10.** All 16 VSZ/HSZ combinations are adopted, including
//!    the prohibited horizontal `10` and vertical `10` aliases in the table
//!    below (official for the six legal codes \[1], single-source for the
//!    aliases and the 8 KiB truncation from `Plane-tests` \[4]; U-0105).
//! 4. **Counters.** External H is internal H >> 1 \[2]\[7]; the full per-value
//!    dwell tables are below. V increments and HINT flag on the same transition
//!    (H32 `0x109`->`0x10A`, H40 `0x149`->`0x14A`); VINT flags at `0x000`->`0x001`
//!    of the first blank line (hw-measured \[7]). Display X = 0 at internal H
//!    `0x01A` in both modes (hw-measured, Exodus and die analysis \[7]\[12]);
//!    the H32 Exodus table two pixels earlier is a divergence, U-0304.
//! 5. **Interrupts and status.** Auto-vectors 6 (V), 4 (H) and 2 (external)
//!    \[1]. V blank sets at V `0x0E0`/`0x0F0` and clears at `0x1FF`
//!    (hw-measured \[2][7][8]). Status bit 3 is vertical blank OR display
//!    disabled (consensus of four cores plus Exodus hardware-test comment
//!    \[7][8][9][10]; mid-line U-0001). Status read clears the command latch
//!    (consensus \[7][8][9][10]). HINT reload-without-decrement on blank lines
//!    is consensus for the effect, unknown for the boundary (U-0119). The
//!    level-4 acknowledge quirk is U-0103 and selectable in [`Level4Ack`].
//! 6. **Slots, FIFO and DMA (ports.rs, slots.rs).** One slot is two pixels;
//!    refresh is not external and the slot after a refresh is not a DMA source
//!    slot (hw-measured / consensus \[2][8][9]). The FIFO is 4 deep, a 64 KiB
//!    VRAM word takes two slots and CRAM/VSRAM/128 KiB VRAM take one
//!    (hw-measured \[2][8][9]). Address increments at push, not at write
//!    (hw-measured \[2]). 68k->VDP DMA holds the bus until length reaches 0
//!    while the FIFO may still drain (hw-measured \[2][8][9]); fill writes the
//!    initial word then single-byte beats (consensus); copy is one byte per
//!    beat over two slots with no bus (consensus \[8]\[9]). FIFO pop delay
//!    (3 vs 2) and DMA startup (3 vs preload 7) are divergences, U-0102.
//! 7. **Command codes (ports.rs).** CRAM read is code `1000` ($00000020);
//!    code `1100` is the 8-bit VRAM read; `0010` cannot be issued. Writes
//!    decode on the low four bits so CD4 does not select the target; a read
//!    with CD4 set is invalid and locks the data port (hw-measured lock-up as
//!    reported \[7], consensus code map \[3][10]). Further CD4 effects are
//!    U-0116. A control write during the VRAM-read prefetch window can be
//!    `ANDed` with the address (hw-measured \[2]; window U-0112).
//! 8. **Rendering (render.rs).** Priority is high sprite, high A, high B, low
//!    sprite, low A, low B, backdrop (consensus \[2][8]). Sprite caps are
//!    64/16/256 in H32 and 80/20/320 in H40; the count cap sets SOVR, pixel-cap
//!    SOVR is unknown (U-0117). X = 0 masks the rest of the line only after a
//!    sprite with X != 0 (hw-measured \[2]; H32 U-0110). Sprite tiles are
//!    column-major and flips mirror the whole sprite (hw-measured by die
//!    analysis \[12], consensus \[8][9][10]). The window is the OR of its
//!    horizontal and vertical tests, latched once per line (hw-measured by
//!    die analysis \[12], consensus). Interlace-2 sprite Y is 10 bits with
//!    bias 256 (die analysis \[12]).
//! 9. **Shadow/highlight and DAC (render.rs).** Operators are sprite colours
//!    `0x3E` (shadow) and `0x3F` (highlight); low-nibble 14 forces normal
//!    (hw-measured \[2], consensus \[8]). Each RGB channel has a 17-tap
//!    non-linear ladder; Mode 5 normal uses even taps, shadow `L[c]` and
//!    highlight `L[c+7]` over `0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172,
//!    187, 206, 228, 255` (0-951 mV), Mode 4 `0, 99, 162, 255`
//!    (hw-measured, `TmEE` \[18]; coarse cross-check \[21]; U-0106).
//! 10. **128 KiB and debug (ports.rs).** On a 64 KiB board a 128 KiB word write
//!     stores only the low byte at Kabuto's Model 1 remap; Genesis 3 uses
//!     `a XOR 1` (hw-measured \[2]). Debug bits 6, 7 and 8 force planes on MD1
//!     (hw-measured \[2]); bits 11-9 are the PSG volume override, bits 12-14
//!     freeze sprite phases, and bits 0, 2, 4, 15 are not established no-ops
//!     (single-source / unknown, U-0003).
//! 11. **Reset and power-on.** No official source states register, FIFO, latch
//!     or RAM power-on values. The safe boot state is display disabled, DMA
//!     idle, command latch clear and FIFO empty (single-source); VRAM, CRAM,
//!     VSRAM and the sprite cache are undefined, not zero (U-0010). HV and
//!     status reads immediately after reset must not hang.
//! 12. **Revisions.** Integrated-ASIC differences (shadow/highlight on
//!     TC6158AF, PAL behaviour, timing) are single-source or unknown
//!     (U-0004, U-0015). Debug plane-AND instability concentrates on early
//!     315-5313 / YM7101 (U-0003).
//!
//! The claim index below records each claim with its citation and confidence;
//! the Divergences section records where sources disagree and which rule this
//! implementation adopts. Test expectations that an implementation test must
//! pin are listed after the claim index.
//!
//! ### Clocks
//!
//! | quantity | value | confidence |
//! |---|---|---|
//! | NTSC master clock | 53 693 175 Hz | `consensus` (every cycle-accurate core; the integer `BlastEm`, ares and Exodus all schedule against) |
//! | PAL master clock | 53 203 424 Hz | `consensus` |
//! | 68000 clock | master / 7 | `official` (Genesis Software Manual, system timing) and `consensus` |
//! | Z80 clock | master / 15 | `consensus` |
//! | One H32 pixel | 10 master clocks | `hw-measured` (Exodus logic-analyser tables, 2012-11-02/03) |
//! | One H40 pixel, outside the stretched horizontal sync | 8 master clocks | `hw-measured` (same Exodus tables) |
//! | Normal line length, H32, and H40 with register `$0C` bits 7 and 0 both set | 3420 master clocks | `hw-measured` (Kabuto; Exodus totals) |
//! | H40 pixels in that line | 420 | `hw-measured` (Exodus) |
//! | H32 pixels in that line | 342 | `hw-measured` (Exodus) |
//! | Memory slots in an H40 line | 210 | `hw-measured` (Kabuto) |
//! | Memory slots in an H32 line | 171 | `hw-measured` (Kabuto) |
//! | One memory slot | 2 pixels | `hw-measured` (Kabuto: one access every 2 VDP cycles; a cycle there is a pixel) |
//!
//! Fast clock-select combinations, measured by Kabuto on a scope (`hw-measured`, single author):
//!
//! | `$0C` bit 7 | `$0C` bit 0 | name | pixel clock | master clocks per line |
//! |---|---|---|---|---|
//! | 1 | 1 | H40 | 8 master clocks per pixel, stretched for 32 pixel-clocks in horizontal sync | 3420 |
//! | 0 | 1 | fast H40 | 8 master clocks per pixel, no stretch | 3360 |
//! | 1 | 0 | fast H32 | 8 master clocks per pixel | 2736 (Kabuto) or 2795 (Exodus EDCLK) |
//! | 0 | 0 | H32 | 10 master clocks per pixel | 3420 |
//!
//! Fast H32 is the unsettled row. Kabuto measured `$0C` = `$80` as 2736 master clocks (342 pixels × 8) and wrote that, as far as he knew, this mode does not stretch in the borders the way normal H40 does. `hw-measured`, one author, and he marked the no-stretch claim as uncertain. Exodus's clock converter for RS0 set and RS1 clear, which is an H32 counter fed from the EDCLK pin, totals 2795 master clocks: sync subtotal 253, front-porch subtotal 206, `mclkTicksPerLine = 2795` (`exodus@08f388f77040:Devices/315-5313/S315-5313_Timing.cpp:1772`). On a Mega Drive, EDCLK is generated outside the VDP from HSYNC, and that circuit does not see RS1, which favours 2795 on a real board. A bare VDP with a fixed pixel clock can be 2736. No core schedules the line at either length except that Exodus converter. Carry both. The test ROM counts master clocks, or 68000 clocks, across one line with bit 7 set and bit 0 clear. Confidence: `single-source` for each length, `unknown` which one a Mega Drive produces.
//!
//! The stretched H40 horizontal-sync region is 32 pixels long and does not cover active pixels. It starts 24 pixels after the right edge of the active picture (10 pixels after the last pixel the VDP actually rendered into the right border). Kabuto. Exodus breaks that same region into EDCLK divider runs whose master-clock costs sum with the rest of the line to 3420; the section table is under Horizontal sections.
//!
//! A memory slot is the unit of VRAM, CRAM and VSRAM access. Rendering, refresh, the FIFO and DMA all consume these slots. They do not consume 68000 clock cycles directly. A 68000 access that finds the FIFO full or a read buffer empty is stalled until a later slot frees it (see FIFO).
//!
//! Vertical timing does not change the slot pattern. A PAL line and an NTSC line of the same horizontal mode are the same 3420 (or 3360 / 2736) master clocks. The frame differs only in how many lines are produced and in where the vertical counter jumps. Whether any *rate-dependent* divergence exists beyond that is `U-0015`.
//!
//! ### Address map
//!
//! The VDP is on the 68000 bus. Byte order is the 68000's: a word write puts the high byte on D15–D8.
//!
//! | CPU address | access | function |
//! |---|---|---|
//! | `$C00000`, `$C00002` | R/W word | Data port. The two addresses are the same port. |
//! | `$C00004`, `$C00006` | R word | Status register. |
//! | `$C00004`, `$C00006` | W word | Control port: register write, or one half of a command. |
//! | `$C00008` | R word | External HV counter, unless the latch is armed (see register `$00` bit 1). |
//! | `$C00011` | W byte | PSG (SN76489-compatible generator inside the VDP). Even addresses of this port do nothing. The PSG's tone, noise and envelope behaviour is not this spec. |
//! | `$C0001C` | W word; selector-15 read unresolved | Debug / test data port. Register-0 writes are specified below; selector-15 readback remains U-0003. See Debug register. |
//! | `$C00018` | W word | Debug-register selector, bits 11–8; see Debug register. A read is not selector read-back. |
//!
//! The Genesis Software Manual marks `$C0000A`, `$C0000C` and `$C0000E` as prohibited. Accurate cores still treat `$C0000A` as the HV port. Treat the manual as `official` and the mirror as `consensus` of ares, `BlastEm` and Exodus; do not invent further mirrors.
//!
//! Kabuto observed bus residue on word reads of `$C00018` / `$C0001C` in
//! his tested context (`hw-measured`), not a universal absence of debug readback.
//! The debug selector for those observations is not established here; they do
//! not settle selector-15 readback, which remains U-0003 (`Debug-doc` describes
//! it as readable, `single-source`). In the observed residue case, the 68000
//! has already prefetched the following instruction, so the read usually
//! returns that opcode; when the bus is delayed it returns `$FFFF` from the
//! pull-ups. The top 6 bits of a status read are the same kind of residue
//! (usually the top 6 bits of the prefetched opcode, otherwise 1s).
//!
//! ### Registers
//!
//! A register write is a word store to the control port whose top two bits are `10`:
//!
//! ```text
//! bit 15 14 | 13 | 12 11 10 9 8 | 7 6 5 4 3 2 1 0
//!     1  0  |  x |   register    |      data
//! ```
//!
//! Bit 13 is ignored. The register number is bits 12–8 (0–31). The data is bits 7–0. This write does **not** consume the second half of a pending command, and it does not set the command latch, but only when the latch is already clear. If the latch is set, the word is the second half of a command instead, whatever its top bits are. See Command port.
//!
//! In Mode 5, all 24 registers below exist. In Mode 4 (and other non-Mode-5 modes) a write whose register number is greater than `$0A` is ignored. Values written to the Mode 5 registers *before* leaving Mode 5 are retained. ares `io.cpp` (mode check); Kabuto (retention). `consensus` on the `$0A` cutoff, `hw-measured` on retention.
//!
//! Registers are write-only. Nothing in this spec defines a read-back.
//!
//! Bits described as "write 0" are the bits programmer manuals tell software to leave clear. Where the bit has a known hardware effect, that effect is stated and the "write 0" advice is only the safe value.
//!
//! #### `$00` — mode set 1
//!
//! | bit | name | effect |
//! |---|---|---|
//! | 7 | — | No Mode 5 effect found. Write 0. |
//! | 6 | — | No Mode 5 effect found. Write 0. |
//! | 5 | LCB | 1: replace the leftmost 8 active pixels with the backdrop colour. |
//! | 4 | IE1 | 1: horizontal interrupt may be asserted. |
//! | 3 | — | No Mode 5 effect found. Write 0. |
//! | 2 | M4 | Legacy mode select. With register `$01` bit 2 clear, 1 selects SMS Mode 4 and 0 selects the older TMS9918-style modes. Ignored for rendering while Mode 5 is on. |
//! | 1 | M3 / HV latch | See below. |
//! | 0 | — | ares stores this as an overlay enable and never reads it. No Mode 5 effect is established. Write 0. `single-source` that the bit is even latched. |
//!
//! Bit 1, rising edge (0 to 1): the external HV counter is copied into the latch. While the bit stays 1, the HV port returns the latch rather than the live counter. A pulse on the controller-port HL line (TH, active low) while the bit is 1 captures a new sample. This is the light-gun hook. The instant of the capture relative to the gun's photodiode is `U-0014`. The VDP-side rule (arm on the rising edge, recapture on HL) is Exodus hardware testing, `hw-measured`.
//!
//! #### `$01` — mode set 2
//!
//! | bit | name | effect |
//! |---|---|---|
//! | 7 | 128K | 1: 128 KiB VRAM address map. 0: 64 KiB map. See 128 KiB mode. On a normal 64 KiB board, setting this does not add memory. |
//! | 6 | DISP | 1: display enabled. 0: display disabled. See Display disabled. |
//! | 5 | IE0 | 1: vertical interrupt may be asserted. |
//! | 4 | M1 / DMA | 1: setting command bit CD5 may start DMA. 0: CD5 is ignored and a DMA that is already running is not newly armed by a control write. |
//! | 3 | M2 / V30 | 0: 28-cell vertical picture (224 active lines). 1: 30-cell picture (240). The counter consequences differ by region; see Vertical counter. |
//! | 2 | M5 | 1: Mega Drive Mode 5. 0: legacy modes. Software sets this before using the rest of the chip. |
//! | 1 | — | No Mode 5 effect found. Write 0. |
//! | 0 | — | No Mode 5 effect found. Write 0. |
//!
//! #### `$02` — plane A nametable
//!
//! Bits 5–3 are VRAM byte-address bits A15–A13. The table is `$2000`-aligned. Bit 6 is byte-address bit A16, and matters only in 128 KiB mode. Other bits: write 0.
//!
//! #### `$03` — window nametable
//!
//! Bits 5–1 are byte-address bits A15–A11. The table is `$800`-aligned. In H40, bit 1 (A11) must be written 0, so the table is `$1000`-aligned; the fetch hardware ignores that bit in H40. Bit 6 is A16 in 128 KiB mode.
//!
//! The die model shows why: in H40, address bit A11 of a window fetch comes from the row counter, not from the register, because an H40 window row is 128 bytes. In H32 it comes from register bit 1. The layout is in Planes and the window. Nuked-MD sim, gate equations read and pixel output (`hw-measured`, die analysis); `BlastEm` masks the base with `$F000`/`$F800`, ares drops the same bit (`consensus`).
//!
//! #### `$04` — plane B nametable
//!
//! Bits 2–0 are byte-address bits A15–A13 (`$2000`-aligned). Bit 3 is A16 in 128 KiB mode.
//!
//! #### `$05` — sprite attribute table
//!
//! Bits 6–0 are byte-address bits A15–A9 (`$200`-aligned). In H40 the least significant of those bits (A9) is ignored, so the table is `$400`-aligned. Bit 7 of the register is A16 and is decoded for the sprite cache even in 64 KiB mode: the cache compares the full address, including A16, against the write address. Kabuto, `hw-measured`.
//!
//! #### `$06` — sprite pattern base
//!
//! Bit 5 is the pattern-generator A16 in 128 KiB mode. In 64 KiB Mode 5 the register has no address effect. In legacy modes it is the SMS sprite-generator base. Other bits: write 0.
//!
//! #### `$07` — backdrop
//!
//! | bits | name | effect |
//! |---|---|---|
//! | 5–4 | palette | Backdrop palette, 0–3. |
//! | 3–0 | colour | Colour index inside that palette. |
//! | 7–6 | — | Write 0. |
//!
//! The backdrop is a CRAM index, not "transparent". It is what remains after every opaque pixel test has failed. Index 0 of a palette is a real colour when selected as the backdrop; it is transparent only when it comes from a tile or a sprite.
//!
//! #### `$08`, `$09`
//!
//! Unused in Mode 5. Writes are accepted and ignored. In legacy modes these are the SMS horizontal and vertical scroll registers. Do not invent Mode 5 behaviour for them.
//!
//! #### `$0A` — horizontal interrupt reload
//!
//! All 8 bits are the reload value. See Interrupts.
//!
//! #### `$0B` — mode set 3
//!
//! | bit | name | effect |
//! |---|---|---|
//! | 7–4 | — | Write 0. |
//! | 3 | IE2 | 1: external interrupt (level 2) may be asserted. |
//! | 2 | V scroll | 0: one vertical scroll value for the whole plane (VSRAM words 0 and 1). 1: a pair of values per 16-pixel column. |
//! | 1–0 | H scroll | `00` whole screen. `01` eight-line strips, then the pattern repeats (line index masked with 7). `10` one value per tile row (line index masked to a multiple of 8). `11` one value per line. |
//!
//! #### `$0C` — mode set 4
//!
//! | bit | name | effect |
//! |---|---|---|
//! | 7 | RS0 | Horizontal mode, paired with bit 0. See the clock table above. |
//! | 6 | VS | 1: drive the VSYNC pin. Used by the 32X and by video hardware; a bare Mega Drive writes 0. |
//! | 5 | HS | 1: drive the HSYNC pin. Same note. |
//! | 4 | EXT | 1: substitute external pixel-bus colour for the VDP's own colour on the digital video pins. This is the 32X mix hook. A bare Mega Drive writes 0. The 32X-side delay is `U-0051`, not this spec. |
//! | 3 | S/H | 1: shadow/highlight operator mode. |
//! | 2–1 | LSM1, LSM0 | `00` progressive. `01` interlace mode 1. `10` not a defined mode; treat as progressive unless a test says otherwise (`unknown`). `11` interlace mode 2 (double vertical resolution). |
//! | 0 | RS1 | Horizontal mode, paired with bit 7. |
//!
//! Changing bit 7 switches the VDP between the two horizontal counter/clock sources. Kabuto measured that the switch itself can corrupt VRAM. `hw-measured`, single author.
//!
//! #### `$0D` — horizontal scroll table
//!
//! Bits 5–0 are byte-address bits A15–A10 (`$400`-aligned). That is the 64 KiB map, and it is what `BlastEm` fetches (`(register & 0x3F) << 10`) and what Genesis Plus GX stores (`(d << 10) & 0xFC00`). In 128 KiB mode, ares also takes bit 6 as scroll-table A16 (`data.bit(0,6) << 9` on a word address). `BlastEm` and Genesis Plus GX mask that bit off. The 64 KiB statement stays. Bit 6 as A16 is `single-source` (ares). See 128 KiB mode.
//!
//! #### `$0E` — pattern generator A16
//!
//! | bit | effect |
//! |---|---|
//! | 0 | Plane A pattern base A16. |
//! | 4 | Plane B pattern base A16, and only if bit 0 is also set. |
//! | others | Write 0. |
//!
//! Ignored for addressing in 64 KiB mode. ares. `single-source` for the "bit 4 requires bit 0" coupling; Kabuto confirms that pattern A16 is register-controlled in 128 KiB mode without stating the coupling.
//!
//! #### `$0F` — auto-increment
//!
//! Unsigned 8-bit byte increment added to the VRAM/CRAM/VSRAM address after every data-port access and after every DMA beat. The addition is modulo 2^17 on the 17-bit address (A16 is real in 128 KiB mode; in 64 KiB mode A16 still exists in the register and in the sprite-cache compare, but the DRAM ignores it).
//!
//! #### `$10` — plane size
//!
//! Bits 5–4 are the vertical size code, bits 1–0 the horizontal size code.
//!
//! Sega's *Genesis Software Manual*, printed p. 16, §13 "SCROLL SIZE",
//! defines `00`/`01`/`11` as 32/64/128 cells and prohibits `10` (`official`).
//! That prohibition is programming advice, not a hardware exception. Both
//! scroll planes share the register; the window has its own layout.
//!
//! **Evidence for prohibited settings.** `Plane-tests` below is `TmEE`'s
//! 2017-04-28 report explicitly testing all combinations. It corrects Kabuto's
//! earlier recollection about vertical `10`. Adopt its results as `single-source`:
//! the post does not identify a board or publish a named-hardware run log.
//! Do not label these expectations `hw-measured` or infer universality across
//! revisions. U-0105
//! retains that qualification. The prior emulator disagreement is superseded
//! by this public test report; no emulator source was read for this amendment.
//!
//! ##### Plane-size address generation (Mode 5, 64 KiB)
//!
//! Let `x`, `y` be **cell coordinates after scroll addition**, before wrapping;
//! they are not screen pixels or tile-pattern coordinates. Reduce signed values
//! by their low seven bits (e.g. −1 becomes 127). For interlace mode 2, obtain
//! the cell row after dividing the scrolled vertical pixel coordinate by 16;
//! otherwise divide by 8. This does not change pattern-row addressing.
//!
//! The following is a mathematical restatement of `Plane-tests` and the base
//! register map, not source-derived pseudocode. `s` is log2 of the row stride in
//! entries, `X` and `Y` are masks on cell coordinates. Addresses are byte addresses.
//!
//! ```text
//! column = x AND X
//! row = y AND Y
//! offset = 2 * ((row * 2^s) + column)
//! name_address = base OR offset
//! ```
//!
//! `base` is `(R02 AND $38) * $400` for A, `(R04 AND $07) * $2000`
//! for B. `offset` never exceeds `$1FFE`: A15–A13 stay from the base,
//! with no carry into the next table. An equivalent way to derive `Y` for
//! horizontal codes other than `10` is
//! `((VSZ * 32) OR 31) AND (4095 >> s)`. Horizontal `10` overrides
//! that derivation and sets `Y = 0`. Confidence: `official` for base bits
//! (manual, plane-base registers); `single-source` for prohibited aliases and
//! the 8 KiB truncation (`Plane-tests`, `TmEE` and Mask of Destiny, 2017-04-28).
//!
//! | R10 | VSZ | HSZ | s | X | Y | Effective cells / row rule | Evidence |
//! |---|---|---|---:|---|---|---|---|
//! | `$00` | 00 | 00 | 5 | `$1F` | `$1F` | 32 × 32 | `official` |
//! | `$01` | 00 | 01 | 6 | `$3F` | `$1F` | 64 × 32 | `official` |
//! | `$02` | 00 | 10 | 5 | `$1F` | `$00` | 32 × 1 | `single-source` |
//! | `$03` | 00 | 11 | 7 | `$7F` | `$1F` | 128 × 32 | `official` |
//! | `$10` | 01 | 00 | 5 | `$1F` | `$3F` | 32 × 64 | `official` |
//! | `$11` | 01 | 01 | 6 | `$3F` | `$3F` | 64 × 64 | `official` |
//! | `$12` | 01 | 10 | 5 | `$1F` | `$00` | 32 × 1 | `single-source` |
//! | `$13` | 01 | 11 | 7 | `$7F` | `$1F` | 128 × 32 | `single-source` |
//! | `$20` | 10 | 00 | 5 | `$1F` | `$5F` | 32 columns; non-contiguous rows | `single-source` |
//! | `$21` | 10 | 01 | 6 | `$3F` | `$1F` | 64 × 32 | `single-source` |
//! | `$22` | 10 | 10 | 5 | `$1F` | `$00` | 32 × 1 | `single-source` |
//! | `$23` | 10 | 11 | 7 | `$7F` | `$1F` | 128 × 32 | `single-source` |
//! | `$30` | 11 | 00 | 5 | `$1F` | `$7F` | 32 × 128 | `official` |
//! | `$31` | 11 | 01 | 6 | `$3F` | `$3F` | 64 × 64 | `single-source` |
//! | `$32` | 11 | 10 | 5 | `$1F` | `$00` | 32 × 1 | `single-source` |
//! | `$33` | 11 | 11 | 7 | `$7F` | `$1F` | 128 × 32 | `single-source` |
//!
//! For `$20`, row identities through y = 0..127 are
//! `0..31, 0..31, 64..95, 64..95`; the period is 128, **not** 64.
//! For `$13`, `$31`, `$33`, high row bits are discarded rather than
//! addressing a 16/32 KiB table. Every HSZ `10` repeats row zero.
//! These are `single-source` consequences of `Plane-tests`.
//!
//! Implementation policy: all 16 rows above are adopted, including in strict
//! mode; project policy permits `single-source` models with tagged tests.
//! No plane-size hack is needed within this scope. Do not retain
//! `RenderError::PlaneSize` just because Sega called a setting prohibited.
//! This amendment does **not** settle mid-fetch R10 changes, unused R10 bits
//! 7–6/3–2, Mode 4 addressing, or the prohibited settings in 128 KiB mode.
//! Those extensions stay U-0105; do not silently extrapolate this table to them.
//!
//! ##### Plane-size implementer checklist and vectors
//!
//! - Replace size validation with the table above in the existing A/B name-fetch
//!   path. Preserve the current memory-slot schedule and scroll calculations.
//! - Separate cell selection from within-cell pixel selection; repeating row
//!   zero does not freeze the tile's pixel row. Leave the window independent.
//! - Test A and B, H32 and H40, signed scroll wrap, and progressive/interlace-2
//!   cell conversion. Do not infer different plane sizes from display width.
//! - Session fault code 5 (`UnsupportedPlaneSize`, U-0105) remains for
//!   unsupported extended configurations. The adopted combinations use normal
//!   A/B name fetches in both normal and strict mode.
//! - Keep raw R10 and writer PC observable on the control-port trace.
//!
//! For every row of the size table, with `base = $C000`, check `(0,0) → $C000`,
//! `(X,0) → $C000 + 2X`, `(X+1,0) → $C000`, and
//! `(X,Y) → $C000 + 2 * (Y * 2^s + X)`.
//! Do not use `Y+1` as a generic vertical period for the non-contiguous `$20` mask.
//! The following fixed vectors additionally distinguish the aliases. All
//! numbers in the address column are hexadecimal; coordinates are decimal.
//! Vectors are arithmetic derived from the table and inherit its confidence.
//!
//! | R10 | base | (x,y) | Expected name address |
//! |---|---|---|---|
//! | `$00` | `$C000` | (35,35) | `$C0C6` |
//! | `$01` | `$C000` | (35,35) | `$C1C6` |
//! | `$02` | `$C000` | (35,35) | `$C006` |
//! | `$03` | `$C000` | (35,35) | `$C346` |
//! | `$10` | `$C000` | (35,35) | `$C8C6` |
//! | `$11` | `$C000` | (35,35) | `$D1C6` |
//! | `$12` | `$C000` | (35,35) | `$C006` |
//! | `$13` | `$C000` | (35,35) | `$C346` |
//! | `$20` | `$C000` | (35,35) | `$C0C6` |
//! | `$21` | `$C000` | (35,35) | `$C1C6` |
//! | `$22` | `$C000` | (35,35) | `$C006` |
//! | `$23` | `$C000` | (35,35) | `$C346` |
//! | `$30` | `$C000` | (35,35) | `$C8C6` |
//! | `$31` | `$C000` | (35,35) | `$D1C6` |
//! | `$32` | `$C000` | (35,35) | `$C006` |
//! | `$33` | `$C000` | (35,35) | `$C346` |
//! | `$20` | `$C000` | (0,31) / (0,32) / (0,63) | `$C7C0` / `$C000` / `$C7C0` |
//! | `$20` | `$C000` | (0,64) / (0,96) / (0,128) | `$D000` / `$D000` / `$C000` |
//! | `$21` | `$C000` | (0,64) | `$C000` |
//! | `$13`, `$23`, `$33` | `$C000` | (127,31) / (0,32) | `$DFFE` / `$C000` |
//! | `$31` | `$E000` | (63,63) / (0,64) | `$FFFE` / `$E000` |
//! | `$22` | `$C000` | (−1,127) | `$C03E` |
//! | `$30` | `$0000` | (31,127) / (32,128) | `$1FFE` / `$0000` |
//!
//! #### `$11` — window X
//!
//! | bit | effect |
//! |---|---|
//! | 7 | RIGT. 0: window occupies cells strictly to the left of the split. 1: window occupies cells at and to the right of the split. |
//! | 4–0 | WHP. Split in units of 16 pixels (two cells). |
//! | 6–5 | Write 0. |
//!
//! #### `$12` — window Y
//!
//! | bit | effect |
//! |---|---|
//! | 7 | DOWN. 0: window is above the split. 1: window is below the split. |
//! | 4–0 | WVP. Split in units of 8 lines (one cell row). In interlace mode 2 the unit is 8 counter lines, which is 16 displayed lines. |
//! | 6–5 | Write 0. |
//!
//! Where the window is active it replaces plane A, not plane B. A pixel that fails the window test uses plane A's nametable.
//!
//! **Exact test.** Let `c` be the two-cell column being fetched (0 to 19 in H40, 0 to 15 in H32; it is internal H bits 8–4 at the plane-A nametable slot) and `r` the cell row (internal V bits 7–3, in every interlace mode). Then:
//!
//! - horizontal window: `(c ≥ WHP) == RIGT`, and never for the leftmost partial column (the column −1 fetch, which happens with internal H in `0x180`–`0x1FF`);
//! - vertical window: `(r < WVP) != DOWN`;
//! - the column is window if **either** test is true. The vertical test therefore wins: a line inside the vertical window is window across its whole width, whatever `$11` says.
//!
//! Consequences: WHP = 0 with RIGT = 0 gives no horizontal window. WHP = 0 with RIGT = 1 gives a full-width window. A WHP past the screen width (above 19 in H40, above 15 in H32) gives a full-width window with RIGT = 0 and no horizontal window with RIGT = 1. The same three readings hold for WVP against 28 or 30 rows.
//!
//! **Latch.** `$11` and `$12` are copied into internal latches once per line, when internal H reaches `0x148` (H40) or `0x108` (H32), two pixels before the V-counter increment. A write takes effect for the fetches of the next line. It is not sampled per cell. Mode 4 has no window; the `$12` latch is gated by the Mode 5 bit there.
//!
//! Confidence: `hw-measured` (die analysis). The test and the latch point are read from Nuked-MD's gate equations. The test cases above were also simulated, with the pixel output decoded, in H40 and H32. A mid-line write was not simulated. `consensus` with `BlastEm` (`window_h_latch`/`window_v_latch` loaded at the line change; OR of the two ranges), ares (`Window::begin` latch per line; OR) and Genesis Plus GX (`window_clip`: full line when the vertical test passes, WHP beyond the width fills the line).
//!
//! #### `$13`, `$14` — DMA length
//!
//! `$13` is bits 7–0, `$14` is bits 15–8, of an unsigned 16-bit count. Zero means 65 536, not zero. The count is in words for 68k→VDP DMA and for fill, and in bytes for copy. See DMA. The official manual describes all three as words; the byte-sized copy count is emulator `consensus` (`BlastEm`, ares) checked against the FIFO test suite, not a sentence in the manual.
//!
//! #### `$15`, `$16`, `$17` — DMA source and type
//!
//! `$15` is source bits SA8–SA1, `$16` is SA16–SA9, `$17` bits 5–0 are SA22–SA17. SA0 is always 0 (word aligned). `$17` bit 6 is SA23 when bits 7–6 are not a fill or a copy, and is the low type bit otherwise.
//!
//! | `$17` bits 7–6 | operation |
//! |---|---|
//! | 00 | 68k→VDP DMA, SA23 = 0 |
//! | 01 | 68k→VDP DMA, SA23 = 1 |
//! | 10 | Fill |
//! | 11 | Copy |
//!
//! Writing `$17` with bit 7 clear sets a flag that Kabuto found is cleared only by a DMA actually running. A later VRAM address command while the flag is set crashed the console he measured. `hw-measured`, one author, one board generation. Model it as a real hazard, not as a no-op. The flag's exact reset conditions beyond "a DMA clears it" are a new unknown.
//!
//! #### `$18`–`$1F`
//!
//! No Mode 5 register. Writes are ignored. `$1C` on the control port is not the debug register; the debug register is a store to address `$C0001C`.
//!
//! ### Horizontal sections
//!
//! Internal H counts one step per pixel. The ranges are the internal H count at which each kind of pixel leaves the DAC. The H40 ranges are Exodus's, from logic-analyser captures on 2012-11-02 and 2012-11-03 (`hw-measured`), and the die model reproduces every H40 row exactly. The H32 rows are the die model's; Exodus's H32 table differs by two pixels and is kept beside it. Master-clock columns sum to 3420.
//!
//! **How the die model was read (2026-11-30, VDP-H40).** Nuked-MD sim, NTSC V28, line 100, display on, backdrop one colour, plane A filled with a second colour, and cell columns 0 and 31 (H32) or 39 (H40) given a third tile. The DAC RGB output and the H counter `l106` were sampled on every rising edge of the VDP's `i_clk1` input, which runs at twice the pixel rate, and both samples of every pixel agree. Cell column 0 leaves the DAC at internal H `0x01A`–`0x021` in both modes. The last column ends at `0x159` (H40) and `0x119` (H32). HSYNC (`o_hsync` low), the H blank status bit and the counter jumps land where Exodus puts them in both modes (see Horizontal counter), so the H32 difference is in the picture position alone, not in the counter or the sync.
//!
//! H40, register `$0C` = normal (bits 7 and 0 set). Internal H:
//!
//! | section | internal H | pixels | master clocks per pixel | master clocks |
//! |---|---|---:|---|---:|
//! | Left border | `0x00D`–`0x019` | 13 | 8 | 104 |
//! | Active | `0x01A`–`0x159` | 320 | 8 | 2560 |
//! | Right border | `0x15A`–`0x167` | 14 | 8 | 112 |
//! | Front porch, right blank | `0x168`–`0x16C`, then `0x1C9`–`0x1CC` | 9 | 8 | 72 |
//! | Horizontal sync | `0x1CD`–`0x1EC` | 32 | mixed, see below | 314 |
//! | Back porch, left blank | `0x1ED` (1 pixel) then `0x1EE`–`0x00C` | 32 | first pixel 10, then 8 | 258 |
//! | Total | | 420 | | 3420 |
//!
//! Confidence for the H40 rows: `hw-measured` twice, by Exodus's logic analyser and by die analysis, which agree to the pixel. Kabuto's 13 left and 14 right border pixels and his stretch "24 pixels after the right edge, 10 after the last rendered pixel" agree as well.
//!
//! The sync region's 314 master clocks are Exodus's subdivided run (15, 2, 15, 2, 15, 2, 13 EDCLK ticks at the dividers in the Timing.cpp header comment). Implement that budget. ares approximates the same stretch as 17 slots whose EDCLK pattern sums to 332 master clocks while the counter is in external `0xE6`–`0xF6`. Applied naively on top of a 211-step counter that is otherwise 16 master clocks per step, that code sums to 3436, which is not 3420. **Divergence.** The line length to hit is 3420. `BlastEm` does hit 3420: 210 slots, 17 of them replaced by the stretched costs `19,20,20,20,18,20,20,20,18,20,20,20,18,20,20,20,19` (those 17 sum to 332, and 210×16 − 17×16 + 332 = 3420).
//!
//! H32. The first three columns are the die model's and are the ones to implement. The last two are Exodus's table, kept because they disagree:
//!
//! | section | internal H (die model) | pixels | master clocks | Exodus internal H | Exodus pixels |
//! |---|---|---:|---:|---|---:|
//! | Left border | `0x00C`–`0x019` | 14 | 140 | `0x00B`–`0x017` | 13 |
//! | Active | `0x01A`–`0x119` | 256 | 2560 | `0x018`–`0x117` | 256 |
//! | Right border | `0x11A`–`0x127` | 14 | 140 | `0x118`–`0x125` | 14 |
//! | Front porch, right blank | `0x1D2`–`0x1D8` | 7 | 70 | `0x126`–`0x127`, then `0x1D2`–`0x1D8` | 9 |
//! | Horizontal sync | `0x1D9`–`0x1F2` | 26 | 260 | `0x1D9`–`0x1F2` | 26 |
//! | Back porch, left blank | `0x1F3`–`0x00B` | 25 | 250 | `0x1F3`–`0x00A` | 24 |
//! | Total | | 342 | 3420 | | 342 |
//!
//! Every H32 pixel in this mode is 10 master clocks. There is no stretched sub-region.
//!
//! In the die model the H32 picture starts at the same internal H as the H40 picture (`0x01A`), and the right border runs to the last count before the jump (`0x127`). Exodus puts the H32 picture two pixels earlier and its left border one pixel wider at the blank end (13 pixels from `0x00B`, against the die model's 14 from `0x00C`). Sync and the counter are the same in both. Three things favour the die model as the default. It reproduces Exodus's H40 table exactly, so its sampling and Exodus's capture line up. The slot schedule, and therefore every fetch, is at the same internal H in both modes up to slot 140, and the die model's write-to-DAC delay is two pixels in both modes. And the H32 X column (E1 at X = −3), which is itself die-derived, needs an H32 active start of `0x01A`. With Exodus's `0x018`, the same delay would put every H32 dot two pixels to the right (E1 at X = −1). Kabuto measured only H40 here. He wrote that H32 is "probably alike" (13 + 14 border pixels), which is a guess, not a measurement. Confidence: `hw-measured` (die analysis) for the die rows, contradicted by Exodus's `hw-measured` table. **Divergence**, U-0304.
//!
//! ### Horizontal counter
//!
//! Internal H is 9 bits, one tick per pixel, along the ranges above. After the last value of the first range it jumps to the first value of the blanking range. It does not pass through the values in the hole.
//!
//! External H, returned in the low byte of `$C00008`, is internal H shifted right by 1 (the top 8 of the 9 bits). Most values dwell for two pixels. In H40 the value at each end of the hole dwells for one pixel: external `0xB6` is only internal `0x16C`, and external `0xE4` is only internal `0x1C9`. H32 has no single-pixel values. There are 211 distinct external values in an H40 line and 171 in an H32 line. There are 210 H40 slots and 171 H32 slots. Do not equate "one external-H step" with "one slot" on H40 across the jump.
//!
//! Events, internal H, Exodus logic analyser (`hw-measured`). The external value a CPU read observes is the shifted value; where Exodus notes a half-pixel, the status bit changes between the two pixels that share an external value, so a CPU read of the external counter cannot see the half.
//!
//! | event | H32 internal transition | H40 internal transition |
//! |---|---|---|
//! | H blank set in status | `0x125` → `0x126` | `0x165` → `0x166`, and the capture says the flag is at `0x166.5` |
//! | H blank clear in status | `0x009` → `0x00A` | `0x00A` → `0x00B`, and the capture says the flag clears at `0x00B.5` |
//! | V counter increments | `0x109` → `0x10A` | `0x149` → `0x14A` |
//! | Horizontal interrupt flagged on the IPL pins | same cycle as the V increment | same cycle as the V increment |
//! | Vertical interrupt flagged on the IPL pins | `0x000` → `0x001` | `0x000` → `0x001` |
//! | Odd flag toggles | `0x001` → `0x002` | `0x001` → `0x002` |
//!
//! The die model agrees with this table in both modes (Nuked-MD sim, 2026-11-30): the H blank status bit sets on `0x125`→`0x126` (H32) and `0x165`→`0x166` (H40) and clears on `0x009`→`0x00A` and `0x00A`→`0x00B`, within the half-pixel Exodus notes for H40. HSYNC is low on `0x1D9`–`0x1F2` (H32) and `0x1CD`–`0x1EC` (H40). The counter jumps `0x127`→`0x1D2` and `0x16C`→`0x1C9`. The H blank bit is therefore set two pixels (H32) or one to two pixels (H40) before the right border stops leaving the DAC, and cleared a pixel or two before the left border starts. The flag and the picture are separate signals.
//!
//! Kabuto's external-counter statement of the same events: V increments when external H goes `0x84`→`0x85` (H32) or `0xA4`→`0xA5` (H40); H blank sets on `0x92`→`0x93` or `0xB2`→`0xB3`; H blank clears on `0x04`→`0x05` or `0x05`→`0x06`. Those match the shift of the internal transitions, with the H40 clear landing on the external step `0x05`→`0x06` because the internal clear is at `0x00B.5`.
//!
//! ### H40 external H counter, one row per value the CPU can read
//!
//! | pixel | internal H (9-bit) | external H (port, 8-bit) | pixels this value dwells |
//! |---:|---:|---:|---:|
//! | 0 | `0x000`–`0x001` | `0x00` | 2 |
//! | 2 | `0x002`–`0x003` | `0x01` | 2 |
//! | 4 | `0x004`–`0x005` | `0x02` | 2 |
//! | 6 | `0x006`–`0x007` | `0x03` | 2 |
//! | 8 | `0x008`–`0x009` | `0x04` | 2 |
//! | 10 | `0x00a`–`0x00b` | `0x05` | 2 |
//! | 12 | `0x00c`–`0x00d` | `0x06` | 2 |
//! | 14 | `0x00e`–`0x00f` | `0x07` | 2 |
//! | 16 | `0x010`–`0x011` | `0x08` | 2 |
//! | 18 | `0x012`–`0x013` | `0x09` | 2 |
//! | 20 | `0x014`–`0x015` | `0x0a` | 2 |
//! | 22 | `0x016`–`0x017` | `0x0b` | 2 |
//! | 24 | `0x018`–`0x019` | `0x0c` | 2 |
//! | 26 | `0x01a`–`0x01b` | `0x0d` | 2 |
//! | 28 | `0x01c`–`0x01d` | `0x0e` | 2 |
//! | 30 | `0x01e`–`0x01f` | `0x0f` | 2 |
//! | 32 | `0x020`–`0x021` | `0x10` | 2 |
//! | 34 | `0x022`–`0x023` | `0x11` | 2 |
//! | 36 | `0x024`–`0x025` | `0x12` | 2 |
//! | 38 | `0x026`–`0x027` | `0x13` | 2 |
//! | 40 | `0x028`–`0x029` | `0x14` | 2 |
//! | 42 | `0x02a`–`0x02b` | `0x15` | 2 |
//! | 44 | `0x02c`–`0x02d` | `0x16` | 2 |
//! | 46 | `0x02e`–`0x02f` | `0x17` | 2 |
//! | 48 | `0x030`–`0x031` | `0x18` | 2 |
//! | 50 | `0x032`–`0x033` | `0x19` | 2 |
//! | 52 | `0x034`–`0x035` | `0x1a` | 2 |
//! | 54 | `0x036`–`0x037` | `0x1b` | 2 |
//! | 56 | `0x038`–`0x039` | `0x1c` | 2 |
//! | 58 | `0x03a`–`0x03b` | `0x1d` | 2 |
//! | 60 | `0x03c`–`0x03d` | `0x1e` | 2 |
//! | 62 | `0x03e`–`0x03f` | `0x1f` | 2 |
//! | 64 | `0x040`–`0x041` | `0x20` | 2 |
//! | 66 | `0x042`–`0x043` | `0x21` | 2 |
//! | 68 | `0x044`–`0x045` | `0x22` | 2 |
//! | 70 | `0x046`–`0x047` | `0x23` | 2 |
//! | 72 | `0x048`–`0x049` | `0x24` | 2 |
//! | 74 | `0x04a`–`0x04b` | `0x25` | 2 |
//! | 76 | `0x04c`–`0x04d` | `0x26` | 2 |
//! | 78 | `0x04e`–`0x04f` | `0x27` | 2 |
//! | 80 | `0x050`–`0x051` | `0x28` | 2 |
//! | 82 | `0x052`–`0x053` | `0x29` | 2 |
//! | 84 | `0x054`–`0x055` | `0x2a` | 2 |
//! | 86 | `0x056`–`0x057` | `0x2b` | 2 |
//! | 88 | `0x058`–`0x059` | `0x2c` | 2 |
//! | 90 | `0x05a`–`0x05b` | `0x2d` | 2 |
//! | 92 | `0x05c`–`0x05d` | `0x2e` | 2 |
//! | 94 | `0x05e`–`0x05f` | `0x2f` | 2 |
//! | 96 | `0x060`–`0x061` | `0x30` | 2 |
//! | 98 | `0x062`–`0x063` | `0x31` | 2 |
//! | 100 | `0x064`–`0x065` | `0x32` | 2 |
//! | 102 | `0x066`–`0x067` | `0x33` | 2 |
//! | 104 | `0x068`–`0x069` | `0x34` | 2 |
//! | 106 | `0x06a`–`0x06b` | `0x35` | 2 |
//! | 108 | `0x06c`–`0x06d` | `0x36` | 2 |
//! | 110 | `0x06e`–`0x06f` | `0x37` | 2 |
//! | 112 | `0x070`–`0x071` | `0x38` | 2 |
//! | 114 | `0x072`–`0x073` | `0x39` | 2 |
//! | 116 | `0x074`–`0x075` | `0x3a` | 2 |
//! | 118 | `0x076`–`0x077` | `0x3b` | 2 |
//! | 120 | `0x078`–`0x079` | `0x3c` | 2 |
//! | 122 | `0x07a`–`0x07b` | `0x3d` | 2 |
//! | 124 | `0x07c`–`0x07d` | `0x3e` | 2 |
//! | 126 | `0x07e`–`0x07f` | `0x3f` | 2 |
//! | 128 | `0x080`–`0x081` | `0x40` | 2 |
//! | 130 | `0x082`–`0x083` | `0x41` | 2 |
//! | 132 | `0x084`–`0x085` | `0x42` | 2 |
//! | 134 | `0x086`–`0x087` | `0x43` | 2 |
//! | 136 | `0x088`–`0x089` | `0x44` | 2 |
//! | 138 | `0x08a`–`0x08b` | `0x45` | 2 |
//! | 140 | `0x08c`–`0x08d` | `0x46` | 2 |
//! | 142 | `0x08e`–`0x08f` | `0x47` | 2 |
//! | 144 | `0x090`–`0x091` | `0x48` | 2 |
//! | 146 | `0x092`–`0x093` | `0x49` | 2 |
//! | 148 | `0x094`–`0x095` | `0x4a` | 2 |
//! | 150 | `0x096`–`0x097` | `0x4b` | 2 |
//! | 152 | `0x098`–`0x099` | `0x4c` | 2 |
//! | 154 | `0x09a`–`0x09b` | `0x4d` | 2 |
//! | 156 | `0x09c`–`0x09d` | `0x4e` | 2 |
//! | 158 | `0x09e`–`0x09f` | `0x4f` | 2 |
//! | 160 | `0x0a0`–`0x0a1` | `0x50` | 2 |
//! | 162 | `0x0a2`–`0x0a3` | `0x51` | 2 |
//! | 164 | `0x0a4`–`0x0a5` | `0x52` | 2 |
//! | 166 | `0x0a6`–`0x0a7` | `0x53` | 2 |
//! | 168 | `0x0a8`–`0x0a9` | `0x54` | 2 |
//! | 170 | `0x0aa`–`0x0ab` | `0x55` | 2 |
//! | 172 | `0x0ac`–`0x0ad` | `0x56` | 2 |
//! | 174 | `0x0ae`–`0x0af` | `0x57` | 2 |
//! | 176 | `0x0b0`–`0x0b1` | `0x58` | 2 |
//! | 178 | `0x0b2`–`0x0b3` | `0x59` | 2 |
//! | 180 | `0x0b4`–`0x0b5` | `0x5a` | 2 |
//! | 182 | `0x0b6`–`0x0b7` | `0x5b` | 2 |
//! | 184 | `0x0b8`–`0x0b9` | `0x5c` | 2 |
//! | 186 | `0x0ba`–`0x0bb` | `0x5d` | 2 |
//! | 188 | `0x0bc`–`0x0bd` | `0x5e` | 2 |
//! | 190 | `0x0be`–`0x0bf` | `0x5f` | 2 |
//! | 192 | `0x0c0`–`0x0c1` | `0x60` | 2 |
//! | 194 | `0x0c2`–`0x0c3` | `0x61` | 2 |
//! | 196 | `0x0c4`–`0x0c5` | `0x62` | 2 |
//! | 198 | `0x0c6`–`0x0c7` | `0x63` | 2 |
//! | 200 | `0x0c8`–`0x0c9` | `0x64` | 2 |
//! | 202 | `0x0ca`–`0x0cb` | `0x65` | 2 |
//! | 204 | `0x0cc`–`0x0cd` | `0x66` | 2 |
//! | 206 | `0x0ce`–`0x0cf` | `0x67` | 2 |
//! | 208 | `0x0d0`–`0x0d1` | `0x68` | 2 |
//! | 210 | `0x0d2`–`0x0d3` | `0x69` | 2 |
//! | 212 | `0x0d4`–`0x0d5` | `0x6a` | 2 |
//! | 214 | `0x0d6`–`0x0d7` | `0x6b` | 2 |
//! | 216 | `0x0d8`–`0x0d9` | `0x6c` | 2 |
//! | 218 | `0x0da`–`0x0db` | `0x6d` | 2 |
//! | 220 | `0x0dc`–`0x0dd` | `0x6e` | 2 |
//! | 222 | `0x0de`–`0x0df` | `0x6f` | 2 |
//! | 224 | `0x0e0`–`0x0e1` | `0x70` | 2 |
//! | 226 | `0x0e2`–`0x0e3` | `0x71` | 2 |
//! | 228 | `0x0e4`–`0x0e5` | `0x72` | 2 |
//! | 230 | `0x0e6`–`0x0e7` | `0x73` | 2 |
//! | 232 | `0x0e8`–`0x0e9` | `0x74` | 2 |
//! | 234 | `0x0ea`–`0x0eb` | `0x75` | 2 |
//! | 236 | `0x0ec`–`0x0ed` | `0x76` | 2 |
//! | 238 | `0x0ee`–`0x0ef` | `0x77` | 2 |
//! | 240 | `0x0f0`–`0x0f1` | `0x78` | 2 |
//! | 242 | `0x0f2`–`0x0f3` | `0x79` | 2 |
//! | 244 | `0x0f4`–`0x0f5` | `0x7a` | 2 |
//! | 246 | `0x0f6`–`0x0f7` | `0x7b` | 2 |
//! | 248 | `0x0f8`–`0x0f9` | `0x7c` | 2 |
//! | 250 | `0x0fa`–`0x0fb` | `0x7d` | 2 |
//! | 252 | `0x0fc`–`0x0fd` | `0x7e` | 2 |
//! | 254 | `0x0fe`–`0x0ff` | `0x7f` | 2 |
//! | 256 | `0x100`–`0x101` | `0x80` | 2 |
//! | 258 | `0x102`–`0x103` | `0x81` | 2 |
//! | 260 | `0x104`–`0x105` | `0x82` | 2 |
//! | 262 | `0x106`–`0x107` | `0x83` | 2 |
//! | 264 | `0x108`–`0x109` | `0x84` | 2 |
//! | 266 | `0x10a`–`0x10b` | `0x85` | 2 |
//! | 268 | `0x10c`–`0x10d` | `0x86` | 2 |
//! | 270 | `0x10e`–`0x10f` | `0x87` | 2 |
//! | 272 | `0x110`–`0x111` | `0x88` | 2 |
//! | 274 | `0x112`–`0x113` | `0x89` | 2 |
//! | 276 | `0x114`–`0x115` | `0x8a` | 2 |
//! | 278 | `0x116`–`0x117` | `0x8b` | 2 |
//! | 280 | `0x118`–`0x119` | `0x8c` | 2 |
//! | 282 | `0x11a`–`0x11b` | `0x8d` | 2 |
//! | 284 | `0x11c`–`0x11d` | `0x8e` | 2 |
//! | 286 | `0x11e`–`0x11f` | `0x8f` | 2 |
//! | 288 | `0x120`–`0x121` | `0x90` | 2 |
//! | 290 | `0x122`–`0x123` | `0x91` | 2 |
//! | 292 | `0x124`–`0x125` | `0x92` | 2 |
//! | 294 | `0x126`–`0x127` | `0x93` | 2 |
//! | 296 | `0x128`–`0x129` | `0x94` | 2 |
//! | 298 | `0x12a`–`0x12b` | `0x95` | 2 |
//! | 300 | `0x12c`–`0x12d` | `0x96` | 2 |
//! | 302 | `0x12e`–`0x12f` | `0x97` | 2 |
//! | 304 | `0x130`–`0x131` | `0x98` | 2 |
//! | 306 | `0x132`–`0x133` | `0x99` | 2 |
//! | 308 | `0x134`–`0x135` | `0x9a` | 2 |
//! | 310 | `0x136`–`0x137` | `0x9b` | 2 |
//! | 312 | `0x138`–`0x139` | `0x9c` | 2 |
//! | 314 | `0x13a`–`0x13b` | `0x9d` | 2 |
//! | 316 | `0x13c`–`0x13d` | `0x9e` | 2 |
//! | 318 | `0x13e`–`0x13f` | `0x9f` | 2 |
//! | 320 | `0x140`–`0x141` | `0xa0` | 2 |
//! | 322 | `0x142`–`0x143` | `0xa1` | 2 |
//! | 324 | `0x144`–`0x145` | `0xa2` | 2 |
//! | 326 | `0x146`–`0x147` | `0xa3` | 2 |
//! | 328 | `0x148`–`0x149` | `0xa4` | 2 |
//! | 330 | `0x14a`–`0x14b` | `0xa5` | 2 |
//! | 332 | `0x14c`–`0x14d` | `0xa6` | 2 |
//! | 334 | `0x14e`–`0x14f` | `0xa7` | 2 |
//! | 336 | `0x150`–`0x151` | `0xa8` | 2 |
//! | 338 | `0x152`–`0x153` | `0xa9` | 2 |
//! | 340 | `0x154`–`0x155` | `0xaa` | 2 |
//! | 342 | `0x156`–`0x157` | `0xab` | 2 |
//! | 344 | `0x158`–`0x159` | `0xac` | 2 |
//! | 346 | `0x15a`–`0x15b` | `0xad` | 2 |
//! | 348 | `0x15c`–`0x15d` | `0xae` | 2 |
//! | 350 | `0x15e`–`0x15f` | `0xaf` | 2 |
//! | 352 | `0x160`–`0x161` | `0xb0` | 2 |
//! | 354 | `0x162`–`0x163` | `0xb1` | 2 |
//! | 356 | `0x164`–`0x165` | `0xb2` | 2 |
//! | 358 | `0x166`–`0x167` | `0xb3` | 2 |
//! | 360 | `0x168`–`0x169` | `0xb4` | 2 |
//! | 362 | `0x16a`–`0x16b` | `0xb5` | 2 |
//! | 364 | `0x16c` | `0xb6` | 1 |
//! | 365 | `0x1c9` | `0xe4` | 1 |
//! | 366 | `0x1ca`–`0x1cb` | `0xe5` | 2 |
//! | 368 | `0x1cc`–`0x1cd` | `0xe6` | 2 |
//! | 370 | `0x1ce`–`0x1cf` | `0xe7` | 2 |
//! | 372 | `0x1d0`–`0x1d1` | `0xe8` | 2 |
//! | 374 | `0x1d2`–`0x1d3` | `0xe9` | 2 |
//! | 376 | `0x1d4`–`0x1d5` | `0xea` | 2 |
//! | 378 | `0x1d6`–`0x1d7` | `0xeb` | 2 |
//! | 380 | `0x1d8`–`0x1d9` | `0xec` | 2 |
//! | 382 | `0x1da`–`0x1db` | `0xed` | 2 |
//! | 384 | `0x1dc`–`0x1dd` | `0xee` | 2 |
//! | 386 | `0x1de`–`0x1df` | `0xef` | 2 |
//! | 388 | `0x1e0`–`0x1e1` | `0xf0` | 2 |
//! | 390 | `0x1e2`–`0x1e3` | `0xf1` | 2 |
//! | 392 | `0x1e4`–`0x1e5` | `0xf2` | 2 |
//! | 394 | `0x1e6`–`0x1e7` | `0xf3` | 2 |
//! | 396 | `0x1e8`–`0x1e9` | `0xf4` | 2 |
//! | 398 | `0x1ea`–`0x1eb` | `0xf5` | 2 |
//! | 400 | `0x1ec`–`0x1ed` | `0xf6` | 2 |
//! | 402 | `0x1ee`–`0x1ef` | `0xf7` | 2 |
//! | 404 | `0x1f0`–`0x1f1` | `0xf8` | 2 |
//! | 406 | `0x1f2`–`0x1f3` | `0xf9` | 2 |
//! | 408 | `0x1f4`–`0x1f5` | `0xfa` | 2 |
//! | 410 | `0x1f6`–`0x1f7` | `0xfb` | 2 |
//! | 412 | `0x1f8`–`0x1f9` | `0xfc` | 2 |
//! | 414 | `0x1fa`–`0x1fb` | `0xfd` | 2 |
//! | 416 | `0x1fc`–`0x1fd` | `0xfe` | 2 |
//! | 418 | `0x1fe`–`0x1ff` | `0xff` | 2 |
//!
//! ### H32 external H counter, one row per value the CPU can read
//!
//! | pixel | internal H (9-bit) | external H (port, 8-bit) | pixels this value dwells |
//! |---:|---:|---:|---:|
//! | 0 | `0x000`–`0x001` | `0x00` | 2 |
//! | 2 | `0x002`–`0x003` | `0x01` | 2 |
//! | 4 | `0x004`–`0x005` | `0x02` | 2 |
//! | 6 | `0x006`–`0x007` | `0x03` | 2 |
//! | 8 | `0x008`–`0x009` | `0x04` | 2 |
//! | 10 | `0x00a`–`0x00b` | `0x05` | 2 |
//! | 12 | `0x00c`–`0x00d` | `0x06` | 2 |
//! | 14 | `0x00e`–`0x00f` | `0x07` | 2 |
//! | 16 | `0x010`–`0x011` | `0x08` | 2 |
//! | 18 | `0x012`–`0x013` | `0x09` | 2 |
//! | 20 | `0x014`–`0x015` | `0x0a` | 2 |
//! | 22 | `0x016`–`0x017` | `0x0b` | 2 |
//! | 24 | `0x018`–`0x019` | `0x0c` | 2 |
//! | 26 | `0x01a`–`0x01b` | `0x0d` | 2 |
//! | 28 | `0x01c`–`0x01d` | `0x0e` | 2 |
//! | 30 | `0x01e`–`0x01f` | `0x0f` | 2 |
//! | 32 | `0x020`–`0x021` | `0x10` | 2 |
//! | 34 | `0x022`–`0x023` | `0x11` | 2 |
//! | 36 | `0x024`–`0x025` | `0x12` | 2 |
//! | 38 | `0x026`–`0x027` | `0x13` | 2 |
//! | 40 | `0x028`–`0x029` | `0x14` | 2 |
//! | 42 | `0x02a`–`0x02b` | `0x15` | 2 |
//! | 44 | `0x02c`–`0x02d` | `0x16` | 2 |
//! | 46 | `0x02e`–`0x02f` | `0x17` | 2 |
//! | 48 | `0x030`–`0x031` | `0x18` | 2 |
//! | 50 | `0x032`–`0x033` | `0x19` | 2 |
//! | 52 | `0x034`–`0x035` | `0x1a` | 2 |
//! | 54 | `0x036`–`0x037` | `0x1b` | 2 |
//! | 56 | `0x038`–`0x039` | `0x1c` | 2 |
//! | 58 | `0x03a`–`0x03b` | `0x1d` | 2 |
//! | 60 | `0x03c`–`0x03d` | `0x1e` | 2 |
//! | 62 | `0x03e`–`0x03f` | `0x1f` | 2 |
//! | 64 | `0x040`–`0x041` | `0x20` | 2 |
//! | 66 | `0x042`–`0x043` | `0x21` | 2 |
//! | 68 | `0x044`–`0x045` | `0x22` | 2 |
//! | 70 | `0x046`–`0x047` | `0x23` | 2 |
//! | 72 | `0x048`–`0x049` | `0x24` | 2 |
//! | 74 | `0x04a`–`0x04b` | `0x25` | 2 |
//! | 76 | `0x04c`–`0x04d` | `0x26` | 2 |
//! | 78 | `0x04e`–`0x04f` | `0x27` | 2 |
//! | 80 | `0x050`–`0x051` | `0x28` | 2 |
//! | 82 | `0x052`–`0x053` | `0x29` | 2 |
//! | 84 | `0x054`–`0x055` | `0x2a` | 2 |
//! | 86 | `0x056`–`0x057` | `0x2b` | 2 |
//! | 88 | `0x058`–`0x059` | `0x2c` | 2 |
//! | 90 | `0x05a`–`0x05b` | `0x2d` | 2 |
//! | 92 | `0x05c`–`0x05d` | `0x2e` | 2 |
//! | 94 | `0x05e`–`0x05f` | `0x2f` | 2 |
//! | 96 | `0x060`–`0x061` | `0x30` | 2 |
//! | 98 | `0x062`–`0x063` | `0x31` | 2 |
//! | 100 | `0x064`–`0x065` | `0x32` | 2 |
//! | 102 | `0x066`–`0x067` | `0x33` | 2 |
//! | 104 | `0x068`–`0x069` | `0x34` | 2 |
//! | 106 | `0x06a`–`0x06b` | `0x35` | 2 |
//! | 108 | `0x06c`–`0x06d` | `0x36` | 2 |
//! | 110 | `0x06e`–`0x06f` | `0x37` | 2 |
//! | 112 | `0x070`–`0x071` | `0x38` | 2 |
//! | 114 | `0x072`–`0x073` | `0x39` | 2 |
//! | 116 | `0x074`–`0x075` | `0x3a` | 2 |
//! | 118 | `0x076`–`0x077` | `0x3b` | 2 |
//! | 120 | `0x078`–`0x079` | `0x3c` | 2 |
//! | 122 | `0x07a`–`0x07b` | `0x3d` | 2 |
//! | 124 | `0x07c`–`0x07d` | `0x3e` | 2 |
//! | 126 | `0x07e`–`0x07f` | `0x3f` | 2 |
//! | 128 | `0x080`–`0x081` | `0x40` | 2 |
//! | 130 | `0x082`–`0x083` | `0x41` | 2 |
//! | 132 | `0x084`–`0x085` | `0x42` | 2 |
//! | 134 | `0x086`–`0x087` | `0x43` | 2 |
//! | 136 | `0x088`–`0x089` | `0x44` | 2 |
//! | 138 | `0x08a`–`0x08b` | `0x45` | 2 |
//! | 140 | `0x08c`–`0x08d` | `0x46` | 2 |
//! | 142 | `0x08e`–`0x08f` | `0x47` | 2 |
//! | 144 | `0x090`–`0x091` | `0x48` | 2 |
//! | 146 | `0x092`–`0x093` | `0x49` | 2 |
//! | 148 | `0x094`–`0x095` | `0x4a` | 2 |
//! | 150 | `0x096`–`0x097` | `0x4b` | 2 |
//! | 152 | `0x098`–`0x099` | `0x4c` | 2 |
//! | 154 | `0x09a`–`0x09b` | `0x4d` | 2 |
//! | 156 | `0x09c`–`0x09d` | `0x4e` | 2 |
//! | 158 | `0x09e`–`0x09f` | `0x4f` | 2 |
//! | 160 | `0x0a0`–`0x0a1` | `0x50` | 2 |
//! | 162 | `0x0a2`–`0x0a3` | `0x51` | 2 |
//! | 164 | `0x0a4`–`0x0a5` | `0x52` | 2 |
//! | 166 | `0x0a6`–`0x0a7` | `0x53` | 2 |
//! | 168 | `0x0a8`–`0x0a9` | `0x54` | 2 |
//! | 170 | `0x0aa`–`0x0ab` | `0x55` | 2 |
//! | 172 | `0x0ac`–`0x0ad` | `0x56` | 2 |
//! | 174 | `0x0ae`–`0x0af` | `0x57` | 2 |
//! | 176 | `0x0b0`–`0x0b1` | `0x58` | 2 |
//! | 178 | `0x0b2`–`0x0b3` | `0x59` | 2 |
//! | 180 | `0x0b4`–`0x0b5` | `0x5a` | 2 |
//! | 182 | `0x0b6`–`0x0b7` | `0x5b` | 2 |
//! | 184 | `0x0b8`–`0x0b9` | `0x5c` | 2 |
//! | 186 | `0x0ba`–`0x0bb` | `0x5d` | 2 |
//! | 188 | `0x0bc`–`0x0bd` | `0x5e` | 2 |
//! | 190 | `0x0be`–`0x0bf` | `0x5f` | 2 |
//! | 192 | `0x0c0`–`0x0c1` | `0x60` | 2 |
//! | 194 | `0x0c2`–`0x0c3` | `0x61` | 2 |
//! | 196 | `0x0c4`–`0x0c5` | `0x62` | 2 |
//! | 198 | `0x0c6`–`0x0c7` | `0x63` | 2 |
//! | 200 | `0x0c8`–`0x0c9` | `0x64` | 2 |
//! | 202 | `0x0ca`–`0x0cb` | `0x65` | 2 |
//! | 204 | `0x0cc`–`0x0cd` | `0x66` | 2 |
//! | 206 | `0x0ce`–`0x0cf` | `0x67` | 2 |
//! | 208 | `0x0d0`–`0x0d1` | `0x68` | 2 |
//! | 210 | `0x0d2`–`0x0d3` | `0x69` | 2 |
//! | 212 | `0x0d4`–`0x0d5` | `0x6a` | 2 |
//! | 214 | `0x0d6`–`0x0d7` | `0x6b` | 2 |
//! | 216 | `0x0d8`–`0x0d9` | `0x6c` | 2 |
//! | 218 | `0x0da`–`0x0db` | `0x6d` | 2 |
//! | 220 | `0x0dc`–`0x0dd` | `0x6e` | 2 |
//! | 222 | `0x0de`–`0x0df` | `0x6f` | 2 |
//! | 224 | `0x0e0`–`0x0e1` | `0x70` | 2 |
//! | 226 | `0x0e2`–`0x0e3` | `0x71` | 2 |
//! | 228 | `0x0e4`–`0x0e5` | `0x72` | 2 |
//! | 230 | `0x0e6`–`0x0e7` | `0x73` | 2 |
//! | 232 | `0x0e8`–`0x0e9` | `0x74` | 2 |
//! | 234 | `0x0ea`–`0x0eb` | `0x75` | 2 |
//! | 236 | `0x0ec`–`0x0ed` | `0x76` | 2 |
//! | 238 | `0x0ee`–`0x0ef` | `0x77` | 2 |
//! | 240 | `0x0f0`–`0x0f1` | `0x78` | 2 |
//! | 242 | `0x0f2`–`0x0f3` | `0x79` | 2 |
//! | 244 | `0x0f4`–`0x0f5` | `0x7a` | 2 |
//! | 246 | `0x0f6`–`0x0f7` | `0x7b` | 2 |
//! | 248 | `0x0f8`–`0x0f9` | `0x7c` | 2 |
//! | 250 | `0x0fa`–`0x0fb` | `0x7d` | 2 |
//! | 252 | `0x0fc`–`0x0fd` | `0x7e` | 2 |
//! | 254 | `0x0fe`–`0x0ff` | `0x7f` | 2 |
//! | 256 | `0x100`–`0x101` | `0x80` | 2 |
//! | 258 | `0x102`–`0x103` | `0x81` | 2 |
//! | 260 | `0x104`–`0x105` | `0x82` | 2 |
//! | 262 | `0x106`–`0x107` | `0x83` | 2 |
//! | 264 | `0x108`–`0x109` | `0x84` | 2 |
//! | 266 | `0x10a`–`0x10b` | `0x85` | 2 |
//! | 268 | `0x10c`–`0x10d` | `0x86` | 2 |
//! | 270 | `0x10e`–`0x10f` | `0x87` | 2 |
//! | 272 | `0x110`–`0x111` | `0x88` | 2 |
//! | 274 | `0x112`–`0x113` | `0x89` | 2 |
//! | 276 | `0x114`–`0x115` | `0x8a` | 2 |
//! | 278 | `0x116`–`0x117` | `0x8b` | 2 |
//! | 280 | `0x118`–`0x119` | `0x8c` | 2 |
//! | 282 | `0x11a`–`0x11b` | `0x8d` | 2 |
//! | 284 | `0x11c`–`0x11d` | `0x8e` | 2 |
//! | 286 | `0x11e`–`0x11f` | `0x8f` | 2 |
//! | 288 | `0x120`–`0x121` | `0x90` | 2 |
//! | 290 | `0x122`–`0x123` | `0x91` | 2 |
//! | 292 | `0x124`–`0x125` | `0x92` | 2 |
//! | 294 | `0x126`–`0x127` | `0x93` | 2 |
//! | 296 | `0x1d2`–`0x1d3` | `0xe9` | 2 |
//! | 298 | `0x1d4`–`0x1d5` | `0xea` | 2 |
//! | 300 | `0x1d6`–`0x1d7` | `0xeb` | 2 |
//! | 302 | `0x1d8`–`0x1d9` | `0xec` | 2 |
//! | 304 | `0x1da`–`0x1db` | `0xed` | 2 |
//! | 306 | `0x1dc`–`0x1dd` | `0xee` | 2 |
//! | 308 | `0x1de`–`0x1df` | `0xef` | 2 |
//! | 310 | `0x1e0`–`0x1e1` | `0xf0` | 2 |
//! | 312 | `0x1e2`–`0x1e3` | `0xf1` | 2 |
//! | 314 | `0x1e4`–`0x1e5` | `0xf2` | 2 |
//! | 316 | `0x1e6`–`0x1e7` | `0xf3` | 2 |
//! | 318 | `0x1e8`–`0x1e9` | `0xf4` | 2 |
//! | 320 | `0x1ea`–`0x1eb` | `0xf5` | 2 |
//! | 322 | `0x1ec`–`0x1ed` | `0xf6` | 2 |
//! | 324 | `0x1ee`–`0x1ef` | `0xf7` | 2 |
//! | 326 | `0x1f0`–`0x1f1` | `0xf8` | 2 |
//! | 328 | `0x1f2`–`0x1f3` | `0xf9` | 2 |
//! | 330 | `0x1f4`–`0x1f5` | `0xfa` | 2 |
//! | 332 | `0x1f6`–`0x1f7` | `0xfb` | 2 |
//! | 334 | `0x1f8`–`0x1f9` | `0xfc` | 2 |
//! | 336 | `0x1fa`–`0x1fb` | `0xfd` | 2 |
//! | 338 | `0x1fc`–`0x1fd` | `0xfe` | 2 |
//! | 340 | `0x1fe`–`0x1ff` | `0xff` | 2 |
//!
//! ### Vertical counter
//!
//! Internal V is 9 bits. It increments by 1 when internal H takes the V-increment transition in the table above, except when the current value is the end of a range below, in which case the next line's value is the start of the following range (the jump).
//!
//! External V is the high byte of `$C00008`. The mapping depends on interlace (Exodus, and the same packing is what `BlastEm` returns):
//!
//! | mode (`$0C` bits 2–1) | external bit i (i = 1..7) | external bit 0 |
//! |---|---|---|
//! | 00 progressive | internal bit i | internal bit 0 |
//! | 01 interlace | internal bit i | internal bit 8 |
//! | 11 interlace double | internal bit (i−1), after the internal value has been shifted left by 1 | internal bit 8 of that shifted value |
//!
//! Mode `10` has no mapping in either source. `unknown`.
//!
//! Active picture, borders and sync, non-interlace. Line counts are Exodus, and they match Kabuto's frame sizes (NTSC 262, PAL 313; V30 steals 16 active lines from the borders, 8 from each side, in Kabuto's picture-size note).
//!
//! NTSC, V28:
//!
//! | section | internal V | lines |
//! |---|---|---:|
//! | Active | `0x000`–`0x0DF` | 224 |
//! | Bottom border | `0x0E0`–`0x0E7` | 8 |
//! | Bottom blank | `0x0E8`–`0x0EA` | 3 |
//! | Vertical sync | `0x1E5`–`0x1E7` | 3 |
//! | Top blank | `0x1E8`–`0x1F4` | 13 |
//! | Top border | `0x1F5`–`0x1FF` | 11 |
//! | Total | | 262 |
//!
//! The jump is from `0x0EA` to `0x1E5`.
//!
//! NTSC, V30: the counter runs `0x000`–`0x1FF` with no jump (512 values). Kabuto and Exodus agree on that progression. Kabuto also describes a stable picture whose active area grew by 8 lines at each border, which is a 262-line frame with 240 active lines. Exodus says no border, blanking or sync is generated, only 240 lines are sent, and the rendered row loses lock with the counter, and Exodus marks that desync as not confirmed on hardware. **Die model (2026-11-30):** with NTSC V30 selected and the display on, the counter runs `0x000`–`0x1FF` with no jump, the VSYNC output is never asserted, and no line is blanked. Lines `0x000`–`0x0EF` draw the planes, and lines `0x0F0`–`0x1FF` (272 lines) output the backdrop as border. In V28 the same model blanks exactly `0x0E8`–`0x0EA`, `0x1E5`–`0x1F4` and asserts VSYNC on `0x1E5`–`0x1E7`, as the table above says. Nuked-MD sim; `hw-measured` by die analysis for the VDP outputs. So the VDP side is Exodus's model: a 512-line raster with no vertical sync and no vertical blanking. What a television then shows, and whether Kabuto's stable 262-line picture comes from the set or from a board circuit, is analogue and stays in U-0100. V blank sets when the counter goes `0x0EF`→`0x0F0` and clears on `0x1FE`→`0x1FF`, by the same rule as PAL V30. Do not invent a 262-line jump that neither source shows.
//!
//! The interrupt period is not part of that unknown. V blank, and therefore the vertical interrupt, is set on `0x0EF`→`0x0F0` and the counter is 512 lines long, so the pending bit is raised once per 512 lines. The NTSC line rate is 53 693 175 / 3420 ≈ 15 700.34 Hz, and 15 700.34 / 512 ≈ 30.66 Hz. An implementation must not emit a 59.92 Hz vertical interrupt in NTSC V30. Exodus states the slower rate explicitly and separately from the unconfirmed picture. The picture desync stays `unknown`. The half-rate interrupt is a consequence of the counter (`hw-measured` for the counter, so the period follows).
//!
//! PAL, V28:
//!
//! | section | internal V | lines |
//! |---|---|---:|
//! | Active | `0x000`–`0x0DF` | 224 |
//! | Bottom border | `0x0E0`–`0x0FF` | 32 |
//! | Bottom blank | `0x100`–`0x102` | 3 |
//! | Vertical sync | `0x1CA`–`0x1CC` | 3 |
//! | Top blank | `0x1CD`–`0x1D9` | 13 |
//! | Top border | `0x1DA`–`0x1FF` | 38 |
//! | Total | | 313 |
//!
//! Jump from `0x102` to `0x1CA`.
//!
//! PAL, V30:
//!
//! | section | internal V | lines |
//! |---|---|---:|
//! | Active | `0x000`–`0x0EF` | 240 |
//! | Bottom border | `0x0F0`–`0x107` | 24 |
//! | Bottom blank | `0x108`–`0x10A` | 3 |
//! | Vertical sync | `0x1D2`–`0x1D4` | 3 |
//! | Top blank | `0x1D5`–`0x1E1` | 13 |
//! | Top border | `0x1E2`–`0x1FF` | 30 |
//! | Total | | 313 |
//!
//! Jump from `0x10A` to `0x1D2`.
//!
//! Interlace changes the jump. NTSC V28 is agreed. PAL is not, and the even-field jumps in the previous draft of this table were the non-interlace jumps.
//!
//! NTSC V28, both cores that model it and Exodus: even field jumps `0x0EA` → `0x1E5` (262 lines). Odd field inserts `0x1E4` and then runs `0x1E5` onward (263 lines). Exodus uses the same active-scan maximum for interlace and non-interlace on NTSC. `hw-measured` for the 262/263 pair via Kabuto's frame size plus the Exodus capture table. Implement this.
//!
//! PAL, two models, neither confirmed on a console:
//!
//! | mode | Exodus, odd flag clear | Exodus, odd flag set | `BlastEm` and ares |
//! |---|---|---|---|
//! | PAL V28 | active maximum `0x101`, jump to `0x1CA`. 312 lines. The non-interlace jump is `0x102` → `0x1CA` (313). | one line at `0x1C9`, then `0x1CA`–`0x1FF`. 313 lines. | always the non-interlace jump. 313 lines on both fields. ares `frameHeight` is 313. |
//! | PAL V30 | active maximum `0x109`, jump to `0x1D2`. 312 lines. Non-interlace is `0x10A` → `0x1D2` (313). | one line at `0x1D1`, then `0x1D2`–`0x1FF`. 313 lines. | always 313. |
//!
//! Exodus stores `linesPerFrame` as 313 even for the interlace rows, and the 312 comes from subtracting one from the active-scan maximum. The author left a TODO: confirm that subtraction, which is applied for PAL interlace and not for NTSC. A 625-line PAL television frame is 312+313, so both fields cannot be 313 if the frame is standard, but that is not a measurement of this VDP. Do not treat 312/313 as `hw-measured` or as `consensus`. Confidence: `single-source` for the Exodus model, `single-source` for "always 313", `unknown` which one the silicon does. The test ROM counts internal-V steps per field on a PAL console in interlace mode 1 and mode 2.
//!
//! NTSC V30 has no jump on either field. Exodus uses the same 512-count settings for both. The half-rate interrupt above still applies.
//!
//! V blank flag in the status register:
//!
//! | | set, counter transition | clear |
//! |---|---|---|
//! | V28, both regions | `0x0DF` → `0x0E0` | `0x1FE` → `0x1FF` |
//! | V30, both regions | `0x0EF` → `0x0F0` | `0x1FE` → `0x1FF` |
//!
//! The odd flag (status bit 4) toggles on the H transition in the horizontal-event table, on the line whose V counter is `0x0E0` (V28) or `0x0F0` (V30). It is only meaningful in an interlace mode. Kabuto's "F flag" row is this same line: external H `0x00`→`0x01` while V is `0xE0` or `0xF0`.
//!
//! V sync asserted / cleared (Exodus): NTSC V28 `0x0E7`→`0x0E8` and `0x1F4`→`0x1F5`. PAL V28 `0x0FF`→`0x100` and `0x1D9`→`0x1DA`. PAL V30 `0x107`→`0x108` and `0x1E1`→`0x1E2`. NTSC V30: Exodus says never. That "never" sits inside the unconfirmed NTSC-V30 picture model.
//!
//! #### Opening the vertical border
//!
//! If software selects V30 on an active line and returns to V28 after line 224 and before line 240, the VDP misses the border-start test and keeps the display active through the border. V blank still runs, so the frame stays locked. One VDP cycle of V28 during line 224, or of V30 during line 240, is enough to start the border; the test is continuous, not once per line. The trick works on NTSC and yields 243 active lines. Sprites and horizontal scroll keep working; only the low 8 bits of the line are used for the horizontal-scroll lookup. Planes that are 1024 pixels tall are vertically wrong in the opened border, because the plane line counter is 9 bits and line 511 (the internal value on the line before the first active line) aliases by 512. Horizontal interrupts are not reloaded at the start of the frame while the border is held open. Kabuto, `hw-measured`.
//!
//! ### Interrupts
//!
//! Levels, official (Genesis Software Manual): vertical is 68000 auto-vector level 6, horizontal is level 4, external is level 2. Each is masked by its enable bit (`$01` bit 5, `$00` bit 4, `$0B` bit 3). A level is the OR of "pending and enabled". Acknowledging the level clears the pending bit.
//!
//! Vertical pending is set on the first vertical-blank line, at the H position in the horizontal-event table (internal H `0x000`→`0x001`). The status bit (bit 7) becomes 1 at that same transition, not when the CPU services it. This is distinct from the vertical-blank latch entering V `0x0E0`/`0x0F0` at the earlier V-counter increment (`0x149`→`0x14A` H40, `0x109`→`0x10A` H32). Those two anchors must not be collapsed into one debugger event. This clarification combines the existing Vertical counter table and claims 11 and 15; it adds no new measurement or confidence upgrade.
//!
//! Exodus's 2012-11-02 capture measured the IPL pins in **serial-clock cycles**, not 68000 clocks. The header says 28 SC (H32) and 40 SC (H40) between HSYNC cleared and VINT flagged. Those counts are the distance from the HSYNC-clear transition to this same `0x000`→`0x001` transition. They are not a second delay to add on top of it.
//!
//! | | H32 | H40, Mega Drive EDCLK (RS0 set) |
//! |---|---|---|
//! | HSYNC clears on entry to | `0x1F3` | `0x1ED` |
//! | VINT flagged on entry to | `0x001` | `0x001` |
//! | Pixels in between (the pixel HSYNC just entered, through `0x000`) | 14, all at 10 master clocks | 1 at 10 master clocks (`0x1ED`, still MCLK/5) then 19 at 8 (`0x1EE`–`0x000`) |
//! | Serial clocks | 14 × 2 = 28 | 20 × 2 = 40 |
//! | Master clocks | 140 | 10 + 152 = 162 |
//! | 68000 clocks (master / 7) | 20 exactly | 162/7 ≈ 23.14 |
//!
//! H40 is 162 master clocks, not 160. A uniform MCLK/4 across all 20 pixels would be 160 and would miss the one stretched pixel at `0x1ED` (Exodus front-porch row: that pixel is 2 EDCLK ticks at MCLK/5). Implementing 28 and 40 as 68000 clocks delays the interrupt by 56 master clocks (H32) or about 118 (H40). ares raises the pin 2 (H32) or 3 (H40) of its own H steps after hcounter hits 0, which it describes as about 4–6 pixels. That is a different quantity from the Exodus SC offset. Do not mix them. The H position of the pending bit stays `0x000`→`0x001`.
//!
//! Horizontal: an 8-bit counter. On each line, at the V-increment H position, if the line is one that decrements, the counter decrements. If it decrements from 0, horizontal-pending is set and the counter is loaded from register `$0A`. So `$0A` = 0 fires every such line, 1 fires every second line, and so on. The manual's "just before the line" matches this: the interrupt is for the *next* line's scroll and registers; the line it fires on is already being fetched.
//!
//! While the line is in vertical blank, the counter is reloaded from `$0A` and does not decrement and does not set pending. ares does this when its vblank flag is set. `BlastEm` does it whenever the line state is not ACTIVE. Exodus does it when the hint-advance V counter is greater than `vblankSetPoint`, and otherwise decrements or, at 0, reloads and sets pending. The effect (reload, no decrement, no pending, so the next frame's first active lines obey `$0A`) is `consensus`. The exact boundary — active-versus-not, vblank flag, or `> vblankSetPoint`, and what the border lines do — is `unknown`. Implement the reload on every line that is not an active picture line and not the `0x1FF` prefetch line. The test ROM sweeps `$0A` and records which lines actually fire.
//!
//! While the vertical border is held open by the V28/V30 trick, this reload does not happen at the top of the frame. Kabuto.
//!
//! External: pending is set by the peripheral HL/TH falling edge when IE2 is enabled. The same edge latches HV if register `$00` bit 1 is set. Acknowledge (level 2) clears pending. Gun timing is `U-0014`.
//!
//! Acknowledge quirk: if horizontal and vertical are both pending, ares clears the vertical pending bit on a level-4 acknowledge instead of the horizontal one. The comment names Fatal Rewind as the software that requires it. `single-source`. Listed as a new unknown because one core's comment is not a measurement.
//!
//! Horizontal interrupt flagged versus horizontal sync, same Exodus capture, again in serial clocks: 74 SC (H32) and 78 SC (H40) between the IPL flag and HSYNC asserted. The flag is the V-increment transition (`0x109`→`0x10A` H32, `0x149`→`0x14A` H40). HSYNC is asserted on entry to `0x1D9` (H32) or `0x1CD` (H40).
//!
//! H32 spends 37 pixels in that span: `0x10A`–`0x127` (30) and `0x1D2`–`0x1D8` (7), the counter having jumped the hole. Every H32 pixel is 10 master clocks, so 74 SC = 370 master clocks = 370/7 ≈ 52.86 68000 clocks. H40 spends 39 pixels: `0x14A`–`0x16C` (35) and `0x1C9`–`0x1CC` (4). Sync starts at `0x1CD`, so all 39 are 8 master clocks: 78 SC = 312 master clocks = 312/7 ≈ 44.57 68000 clocks. The SC count is that distance. It is not 74 or 78 68000 clocks, and it is not an extra delay past the V-increment.
//!
//! ### Status register
//!
//! Read of `$C00004` / `$C00006`. Bits 15–10 are not driven by the VDP; they are the bus residue described above.
//!
//! | bit | name | 1 means |
//! |---|---|---|
//! | 0 | PAL | This VDP is the PAL build. Latched from the region pin, not from a register. |
//! | 1 | DMA | A DMA is pending or running (the CD5 flag is set). Clears when the length count hits 0. |
//! | 2 | HBL | Horizontal blank, between the set and clear transitions above. |
//! | 3 | VBL | Vertical blank, between the set and clear transitions above, **or the display is disabled**. See below. |
//! | 4 | ODD | Odd interlace field. See the toggle point. |
//! | 5 | COL | Two non-zero sprite pixels overlapped since the last status read. |
//! | 6 | SOVR | The per-line sprite *count* cap (16 in H32, 20 in H40) was exceeded since the last status read. The pixel cap is a separate question; see below. |
//! | 7 | VINT | Vertical interrupt is pending. |
//! | 8 | FULL | FIFO cannot take another word. |
//! | 9 | EMPT | FIFO has no word waiting. |
//! | 15–10 | — | Bus residue. |
//!
//! Reading status clears COL, SOVR, and the command latch. The latch clear is `consensus` (ares, `BlastEm`, Genesis Plus GX, Exodus). See Command port.
//!
//! The manual's SOVR sentence says "over 17 sprites in 32-cell mode and over 21 in 40-cell mode". The count caps the hardware enforces are 16 and 20 sprites. The manual is counting the sprite that does *not* fit (the 17th, the 21st). The pixel caps are 256 and 320. `official` for the bit's existence. `hw-measured` (Nemesis sprite tests, Kabuto's phase-1 limit) for the numbers 16/20 and 256/320.
//!
//! **Which cap sets SOVR.** The count cap does. Genesis Plus GX sets the bit when the Y/size scan's count reaches the per-line maximum (16 or 20) and then stops the scan. The walk bound (64 or 80) is a separate limit and is not this flag. Exodus separates a sprite-overflow flag from a dot-overflow flag and leaves a TODO asking whether the status bit is the count, the dots, or both. ares has the flag and clears it on status read and on power, and no site in the tree sets it; that is an ares gap, not evidence against the count cap. Implement "count cap sets SOVR" (`consensus`, and the manual's 17/21 wording agrees). Whether the pixel cap also sets it is `unknown`. The Nemesis sprite ROM is the oracle. Do not set SOVR on a pixel-cap drop until that ROM says so.
//!
//! **Display disabled and bit 3.** Implement bit 3 as vertical-blank OR display-disabled. Four cores do this, and it is not an ares-only behaviour:
//!
//! - Exodus ORs the flag with "display not enabled", and the comment says hardware tests confirmed the flag is forced set whenever the display is disabled (`S315-5313_General.cpp` around the vblank update, re-read at `08f388f77040`).
//! - ares reports `vblank() || !displayEnable()` at `io.cpp:157`, and the same line is in upstream `ares@1875ec6`. Its `displayEnable()` is the latched bit AND NOT vblank, so the expression is "vblank, or the display-enable latch is clear".
//! - `BlastEm` sets bit 3 when the line is not active or the display-enable bit is clear.
//! - Genesis Plus GX ORs bit 3 when register `$01` bit 6 is clear, immediately, on top of the ordinary vblank bit.
//!
//! The manual describes bit 3 as vertical blank and does not mention the force. MAME's `315_5313` was not in the local tree and was not re-read; `U-0001` records an older claim that MAME does not force the bit. That claim is unreconfirmed here. Confidence of the force itself: the Exodus author attributes it to hardware tests (`hw-measured` as reported, not re-run here) and the other three cores agree (`consensus`). Confidence that every manual diagram is silent: `official` for what the manual says, which is not the same as a measurement that the bit stays clear.
//!
//! `U-0001` stays open for three leftovers, not for the steady-state rule: the manual's silence, the unreconfirmed MAME side, and mid-line timing. ares copies the register into the latch immediately when the display turns off, and delays the off-to-on copy until the FIFO is empty (the author marks that delay as precautionary). Genesis Plus GX uses the register bit on the status read with no latch. The test ROM is the `U-0001` procedure (display disabled from reset, poll status in a tight loop, timestamp against HV, save RAM, at least one MD1 and one MD2) plus a mid-line toggle of register `$01` bit 6 in both directions, sampling status against HV on the same line. In the netlist (*Nuked-MD static*) the status bit is a plain gate of the register `$01` bit 6 latch and the vertical window, with no FIFO term, so a mid-line toggle shows in the next status read in both directions. Implement that; it agrees with Genesis Plus GX and `BlastEm` and overrides ares's precautionary wait. Until that ROM is run, still implement the OR. Do not implement "vertical blank alone".
//!
//! ### Reset and power-on
//!
//! No official source states the register values, the FIFO occupancy, the command latch, or the VRAM/CRAM/VSRAM contents at power-on or after a 68000 reset.
//!
//! What is safe to implement, because it is the only state in which the boot ROM is known to run:
//!
//! - Display disabled until software sets register `$01` bit 6. This is the observed boot, not a measured reset value of that bit. `single-source`.
//! - DMA not running, command latch clear, FIFO empty. Same confidence: it is the state every boot ROM assumes, not a capture.
//! - VRAM, CRAM, VSRAM, the horizontal-scroll line and the sprite cache are **undefined**. They are not zero. `U-0010`. An implementation that needs determinism uses a seeded pattern recorded in the test log, and does not pretend the seed is silicon.
//!
//! Reading the HV counter and the status register immediately after reset must not hang. The values are whatever the counters do from their own reset, which is not documented. `unknown`.
//!
//! ## Claims, citations and confidence
//!
//! | # | Claim | Citation | Confidence |
//! |---|---|---|---|
//! | 1 | NTSC line is 3420 master clocks in H32 and in normal H40; H40 has 420 pixels, H32 has 342. | Exodus `S315-5313_Timing.cpp` section tables; Kabuto clock paragraph | `hw-measured` |
//! | 2 | H40 has 210 memory slots and H32 has 171, in the pattern expanded in the slot tables. | Kabuto, "Memory access pattern" | `hw-measured` |
//! | 3 | One slot is two pixels; a refresh slot is not an external slot; the slot after a refresh is not a DMA source slot. | Kabuto; `BlastEm` `is_refresh` / `run_dma_src`; ares `tick` | `hw-measured` for the refresh itself, `consensus` for "the next slot is not a source read" |
//! | 4 | FIFO is 4 deep; a 64 KiB VRAM word takes two slots; CRAM, VSRAM and 128 KiB VRAM take one. | Kabuto DMA-speed section; `BlastEm` `external_slot`; ares `FIFO::run` | `hw-measured` |
//! | 5 | Address increments when the word is pushed, not when it is written. | Kabuto, "The VDP ports" | `hw-measured` |
//! | 6 | 68k→VDP DMA holds the 68000 bus from the second command word until the length hits 0, and the FIFO may still be draining after the release. | Kabuto; `BlastEm` control-port write; ares `DMA::synchronize` | `hw-measured` |
//! | 7 | A 64 KiB VRAM fill writes the data-port word as a normal word, then its high byte once per length beat at address XOR 1. | `BlastEm` `external_slot` fill phase; Kabuto byte-lane note | `consensus` |
//! | 8 | Copy moves one byte per length beat, two slots, no 68000 bus. | `BlastEm` copy branch; ares `DMA::copy` | `consensus` |
//! | 9 | Fast DMA costs about `2.4N+5.6` 68000 clocks, slow DMA `max(2.4N+5.6, 4.7N−6)`. The 2.4 is an empirical fit, not a slot count. Kabuto's fast path loses 10 slots a line (five refresh pairs). | Kabuto | `hw-measured` for the formulas; the inactive sixth refresh is a separate row |
//! | 10 | External H is internal H >> 1. H40 values are `0x00`–`0xB6` then `0xE4`–`0xFF`, with `0xB6` and `0xE4` one pixel long. H32 values are `0x00`–`0x93` then `0xE9`–`0xFF`, two pixels each. | Exodus internal ranges; Kabuto external summary | `hw-measured` |
//! | 11 | V blank sets at internal V `0x0E0` (V28) or `0x0F0` (V30) and clears at `0x1FF`. | Kabuto; Exodus; ares `vblankcheck` | `hw-measured` |
//! | 12 | Non-interlace: NTSC V28 is 262 lines, PAL V28 and PAL V30 are 313, active lines 224 or 240. NTSC interlace is 262/263. PAL interlace field length is not settled (Exodus 312/313 with a TODO; `BlastEm` and ares always 313). | Kabuto picture-size; Exodus line counts and the PAL interlace TODO | `hw-measured` for non-interlace and for NTSC 262/263; `unknown` for PAL interlace |
//! | 13 | Interlace external-V bit packing is the three-row table in this spec. | Exodus `GetHVCounter`; `BlastEm` `get_ext_vcounter` | `consensus` |
//! | 14 | Interrupts are auto-vectors 6, 4 and 2. | manual, interrupt section | `official` |
//! | 15 | Vertical IPL is 28 SC (H32, 140 master clocks, 20 68000 clocks) or 40 SC (H40, 162 master clocks, 162/7 68000 clocks) after horizontal sync clears. Horizontal IPL leads horizontal sync by 74 SC (370 master clocks) or 78 SC (312 master clocks). The pending-bit H positions are the event table, and the SC counts are the distance to those positions. | Exodus timing header, captures of 2012-11-02; H40's extra 2 master clocks are the `0x1ED` MCLK/5 pixel | `hw-measured` for the SC counts and the H positions; the master-clock totals are arithmetic on Exodus's per-pixel dividers |
//! | 16 | Sprite caps are 64/16/256 (H32) and 80/20/320 (H40). The count cap (16/20) sets SOVR. Whether the pixel cap sets SOVR is unknown. | manual (with the 17/21 wording); Kabuto phases; GPGX sets the flag at count == max; Exodus leaves a dot-overflow TODO; ares never sets the flag | `hw-measured` for the caps; `consensus` for count-cap SOVR; `unknown` for pixel-cap SOVR |
//! | 17 | X = 0 masks the rest of the line only after a sprite with X ≠ 0. | Kabuto phase 3 | `hw-measured` |
//! | 18 | Priority order is high sprite, high A, high B, low sprite, low A, low B, backdrop. Transparent pixels keep the cell priority for shadow/highlight. | ares `DAC::pixel` and `Layer::patternFetch`; Kabuto S/H | `consensus` |
//! | 19 | Shadow/highlight operators are sprite colours `0x3E` and `0x3F`, and low-nibble 14 forces normal. | Kabuto; ares `DAC::pixel` | `hw-measured` |
//! | 20 | CRAM dots are invisible in blanking, and the first visible H40 opportunity is display X = −3. | Kabuto | `hw-measured` |
//! | 21 | Display-disabled, and deep vertical blank, use the inactive column: former rendering slots become external, and slot 6 becomes a refresh (6/5 refreshes, 204/166 external, 198/161 DMA source). The border is forced a few pixels early. Kabuto's fast path loses 10 slots, not 12. The `0x1FF` line stays on the active column when the display is on. | Kabuto border and "other cycles are access slots"; Exodus inactive-line select; ares slot-6 refresh; `BlastEm` inactive external; GPGX 198/161 | `hw-measured` for the border and for "refresh continues"; `consensus` of implementations for slot 6 as the extra refresh; Kabuto's 10-slot figure is the dissent |
//! | 22 | Status bit 3 is vertical blank OR display disabled, from the live register `$01` bit 6 with no latch and no FIFO wait. The manual's silence, MAME and a console check are still `U-0001`. | Exodus hardware-test comment; ares `io.cpp:157` (same at upstream `1875ec6`); `BlastEm` `vdp_status`; GPGX status read; manual status diagram; `U-0001` | implement the OR. `hw-measured` as reported by Exodus, `consensus` of the four cores. The live mid-line rule is die analysis by static trace; `unknown` for MAME |
//! | 23 | 128 KiB mode on a 64 KiB board stores the low byte only, at Kabuto's remap; Genesis 3 uses `a XOR 1`. | Kabuto | `hw-measured` |
//! | 24 | Debug register bits 6, 7 and 8 force planes as in the bit table, on MD1. | Kabuto | `hw-measured` |
//! | 25 | TC6158AF shadow/highlight is broken. | `SEGAChips` `Models.md` | `single-source` |
//! | 26 | Power-on VRAM, CRAM, VSRAM and the sprite cache are undefined. | `U-0010` | `unknown` |
//! | 27 | Register `$17` bit 7 clear, followed by a VRAM address command, can crash the machine. | Kabuto | `hw-measured` |
//! | 28 | FIFO pop delay is 3 slots (`BlastEm`) or 2 (ares). | `BlastEm` `FIFO_LATENCY`; ares `FIFO::write` | divergence, test ROM decides |
//! | 29 | DMA source-read startup delay is 3 slots (`BlastEm`, FIFO wait test) or a preload of 7 (ares, direct-colour demos). | `BlastEm` control write; ares second command word | divergence |
//! | 30 | NTSC V30 counter runs `0x000`–`0x1FF` with no jump, so VINT is once per 512 lines (about 30.7 Hz). Whether the picture stays 262 lines is unsettled. | Kabuto progression cell; Exodus NTSC V30 comment, marked unconfirmed, which also states the slower VINT | `hw-measured` for the counter and therefore the interrupt period; `unknown` for the picture |
//! | 31 | CRAM read is code `1000` (longword `$00000020`). Code `1100` is an 8-bit VRAM read. Code `0010` cannot be issued. Invalid reads lock the data port. CD4 does not select a write target. | Plutiedev command longwords; GPGX `code & 0x1F` / `code & 0x0F`; Exodus lock-up report; `BlastEm` debugger freeze | `hw-measured` for the lock-up as reported by Exodus; `consensus` for the code map |
//! | 32 | A status read clears the two-word command latch. | ares, `BlastEm`, GPGX, Exodus control-port read | `consensus` |
//! | 33 | HINT reload-from-`$0A` with no decrement and no pending covers blank lines. The exact V threshold differs. | ares `vtick`; `BlastEm` `vdp_advance_line`; Exodus hint-advance block | `consensus` for the effect; `unknown` for the boundary |
//! | 34 | Sprite tiles are column-major (`tile + x·height + y`); H flip and V flip mirror the whole sprite. | Nuked-MD sim (picture and VRAM trace); every core | `hw-measured` (die analysis); `consensus` |
//! | 35 | Window: OR of the vertical and horizontal tests; `(c ≥ WHP) == RIGT`, `(r < WVP) != DOWN`; column −1 never horizontally windowed; registers latched once per line at H `0x148`/`0x108`. | Nuked-MD gate equations and sim; `BlastEm`, ares, GPGX | `hw-measured` (die analysis); `consensus` |
//! | 36 | Window nametable rows are 64 entries (H40) or 32 (H32), 32 rows, no scroll. | Nuked-MD gate equations and sim; `BlastEm`, ares, GPGX | `hw-measured` (die analysis); `consensus` |
//! | 37 | Left window with fine-scrolled plane A: the first `f` pixels after the boundary repeat the next two-cell column. | Nuked-MD sim; ares; GPGX | `hw-measured` (die analysis); `consensus` |
//! | 38 | Interlace mode 2 sprite Y: 10 bits, bias 256 against the doubled line. | Nuked-MD sim; GPGX; ares | `hw-measured` (die analysis); `consensus` |
//! | 39 | Phase 3 for line `L`: slots 175–209 less E17 of row `L − 1` plus slots 1–4, 6, 10 of row `L` (H40); 143–169 less E14, plus the same six (H32). It starts during the last 17 active pixels of line `L − 1`. | Nuked-MD sim; Kabuto slot table | `hw-measured` |
//! | 40 | The active/inactive column switches at internal H `0x14F` (H40) / `0x10F` (H32), slot 179 / 147. The first blank row has four sprite fetches (slots 175–178 / 143–146), and the line-511 burst starts at slot 179 / 147 of the `0x1FE` row. | Nuked-MD sim; Kabuto's four fetches | `hw-measured` (die analysis, NTSC V28 only) |
//! | 41 | Inactive lines (deep blank and display off) have six H40 refreshes (slot 6 added) and five H32 refreshes. | Nuked-MD sim; four cores | `hw-measured` (die analysis); `consensus` |
//! | 42 | H32 dot X column as tabled; H40 dot column reproduced. H32 burst is `~ ~ s×14 ~ s×12 ~` in the die model and `BlastEm`, and the slot table follows it since #169; Kabuto has 13/13. | Nuked-MD sim; `BlastEm` `hslot` 145; Kabuto | `hw-measured` (die analysis) for the column; divergence on E14 (`U-0301`) |
//! | 43 | VRAM copy starts on CD5 with CD4 set; CD3–CD0 ignored; target VRAM. The documented form is code `110000`. | Sega TO p. 45; Address Checker §5.2; Exodus hardware-test comment; GPGX; Nuked-MD sim | `official` for the code; `hw-measured` for the gating |
//! | 44 | Copy with CD4 clear: lock-up (Exodus, GPGX comment) versus no write and no lock-up (die model). | as stated | divergence, `U-0300` |
//! | 45 | NTSC V30: no VSYNC, no vertical blanking, 240 active + 272 border lines on a 512-line raster. | Nuked-MD sim; Exodus comment | `hw-measured` (die analysis) for the VDP outputs; the television picture stays `U-0100` |
//! | 46 | H32 sprite mask follows the H40 X = 0 rule. | Nuked-MD sim; ares | `hw-measured` (die analysis); `consensus` |
//! | 47 | X = 0 leaves the DAC at internal H `0x01A` in H40 and in H32. A CRAM write in a slot that starts at `h` reaches the DAC at `h + 2`, so dot X = `h` − `0x018`. The H40 sections (border `0x00D`–`0x019`, active `0x01A`–`0x159`, border `0x15A`–`0x167`) are Exodus's and the die model's. | Exodus timing header; Nuked-MD sim (DAC output against `l106`); Kabuto border widths and X = −3 | `hw-measured` (logic analyser and die analysis agree) |
//! | 48 | H32 sections: border `0x00C`–`0x019`, active `0x01A`–`0x119`, border `0x11A`–`0x127`, front porch `0x1D2`–`0x1D8`, back porch `0x1F3`–`0x00B`. Exodus has `0x00B`–`0x017`, `0x018`–`0x117`, `0x118`–`0x125`. | Nuked-MD sim; Exodus timing header | `hw-measured` (die analysis) adopted; divergence with Exodus, `U-0304` |
//! | 49 | Each RGB channel has an on-die 17-tap non-linear DAC ladder (15 Mode 5 taps + 2 Mode 4 taps). Mode 5 Normal uses even taps `L[2c]`, Shadow `L[c]`, Highlight `L[c+7]` (`0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172, 187, 206, 228, 255` from `0`–`951 mV`; Mode 4 `0, 99, 162, 255`). | `TmEE`; `Plutiedev-ramp`; `SEGAChips-DAC` (three identical DAC blocks only) | `hw-measured` (`TmEE`; coarse independent cross-check in claim 50; fine-resolution and per-board checks open in `U-0106`) |
//! | 50 | `SpritesMind-4.7V` (0.0–4.7 V, 0.1 V resolution, VDP R and G pins) scales to `0, 27, 49, 71, 87, 103, 119, 130, 146, 157, 174, 190, 206, 228, 255`. That is −3 to +3 against `TmEE`, within half a reading step at 14 of 15 taps, and +0.066 V at index 6. `Plutiedev-ramp` notes per-component and per-revision variation without numbers. | `SpritesMind-4.7V`; `Plutiedev-ramp` warning | `hw-measured` (coarse) for the 4.7 V table; `single-source` for the variation note (`U-0106` per channel and per load, `U-0004` per ASIC or revision) |
//! | 51 | R10 size codes and shared A/B setting; `10` prohibited in the programmer interface. | Genesis Software Manual, printed p. 16, §13; Sega Technical Overview 1.00, §4, SCROLL SIZE | `official` |
//! | 52 | All 16 Mode-5 plane-size aliases in the new R10 table, including `$20` row mask `$5F`, horizontal `10` row-zero repetition, and oversized-table truncation. | `Plane-tests`, `TmEE` 2017-04-28 11:22; base-bit explanation, Mask of Destiny 17:44; mathematical address restatement above | `single-source`; named-revision confirmation remains U-0105 |
//! | 53 | Debug register selection through `$C00018`; register-0 PSG selectors 11–10 are inactive when bit 9 is clear; bit 9 enables selected-volume override. | `Debug-doc`, general remarks and bits 11–9; Kabuto, Debug register bits | `single-source`; exact audio levels and selector reset remain U-0003 |
//! | 54 | Debug bits 0, 2, 4, 15 are not established no-ops; exact mechanisms of bits 1, 3, 5 and transient/revision effects remain unresolved. | Kabuto v1.5, Debug register bits / Debug register write glitches; `Debug-VA5` coarse observations; U-0003 | `unknown` for omitted effects; HACK-0011 is a project fallback, not a hardware claim |
//!
//! `genvdp.txt` (Charles `MacDonald`) was not retrieved. The mirrors tried on 2026-11-29 returned 404 or timed out (`techno-junk.org` via the RHDN mirror and via the Wayback Machine). Register bits that the manual's OCR no longer shows clearly were taken from Plutiedev and checked against ares. Where those three could be compared, they agree on the Mode 5 map used above. `MacDonald`'s text is still a required cross-check for the implementer once a copy is on disk; it is not cited as if it had been read.
//!
//! Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0` was read for this revision, for the quantities in the `GPGX` citation line. Its VDP is scanline-scheduled (emulator census) and is still the wrong oracle for slot order. MAME's `315_5313.cpp` was not in the local `mame-for-ai` tree and was not fetched. MAME is cited only through `U-0001`, and that side was not re-checked.
//!
//!
//! ## Divergences
//!
//! - **Status bit 3 while the display is off.** The steady-state rule is adopted: the bit is set in vertical blank or while the display is disabled. Exodus attributes the force to hardware tests. ares, `BlastEm` and Genesis Plus GX agree. Left open in `U-0001`: the manual never says this, MAME was not re-read, and a mid-line toggle is latched in ares (off-to-on waits for an empty FIFO, and that wait is marked precautionary) and immediate in Genesis Plus GX, `BlastEm` and the netlist (*Nuked-MD static*). The immediate rule is adopted.
//! - **Inactive refresh count.** The active line has five H40 refreshes (slots 38, 70, 102, 134, 166) and four H32 refreshes. The inactive line adds slot 6 in all four cores. Kabuto measured 10 slots lost on the fast path, which is five pairs and no sixth refresh. Implement the sixth. The test ROM can overturn it. This is not "`BlastEm` has six refreshes on the active line".
//! - **H40 master clocks if ares's stretch is counted naively.** 3436 versus the measured 3420. `BlastEm`'s 17 stretched slots on a 210-slot line do sum to 3420. Implement 3420.
//! - **FIFO latency.** 3 slots (`BlastEm`) versus 2 (ares).
//! - **DMA startup.** 3 slots (`BlastEm`, matches the FIFO wait-state test by that author's note) versus preload 7 (ares, direct-colour demos).
//! - **DMA source phase.** ares prefetches the source word on non-refresh slots and pops the FIFO on external slots. `BlastEm`'s active line calls the source read with a slot sentinel of −1, which skips the post-refresh block; its inactive line does not. The block stays. The phase under the 2-versus-3 pop latency is what a direct-colour capture has to separate.
//! - **CRAM/VSRAM fill.** `BlastEm` reads the next-push ring slot on each generated beat and uses the last FIFO push's target. ares latches the next FIFO position at retirement and uses the live target. See the fill contract.
//! - **NTSC V30 picture.** Counter progression is agreed (no jump, `0x000`–`0x1FF`), and VINT therefore fires once per 512 lines. Kabuto's frame is still a 262-line television picture with a taller active area. Exodus's "no sync, renderer desynchronised" is unconfirmed in Exodus's own comment. The picture is the open half. The interrupt period is not.
//! - **PAL interlace field length.** Exodus 312 (odd flag clear) and 313 (odd flag set), with the author's own TODO. `BlastEm` and ares stay on 313 for both fields. Not adopted as fact.
//! - **Plane-size codes other than the six legal ones.** Superseded for Mode 5 / 64 KiB by `Plane-tests` (all combinations, `single-source`). Kabuto's earlier recollection that vertical `10` is always 32 rows misses the width-32 non-contiguous alias; `TmEE`'s later explicit test resolves that discrepancy. Named-revision confirmation and extended modes remain U-0105.
//! - **Pixel-cap SOVR.** Count-cap SOVR is adopted. Exodus asks whether a dot overflow sets the same flag. ares never sets it. Unknown.
//! - **Fast H32 line length.** Kabuto 2736. Exodus EDCLK-input converter 2795. Both carried.
//! - **Column −1 VSRAM.** Late boards: column 0's pair (`BlastEm`). Early boards: AND, zero, or unstable AND, varying by console. ares always ANDs words 38 and 39. The late-board rule is the default.
//! - **Phase-1 scan placement.** Rate is two sprites per slot (Kabuto and ares). Start is +6 slots and the mid-burst hole splits the list 34/46 (Kabuto). ares starts at +4 and has scanned 38 sprites by that hole.
//! - **HINT reload boundary.** The reload-and-do-not-decrement effect is in ares, `BlastEm` and Exodus. The V threshold they use is not the same.
//! - **H32 sprite-burst external slot.** Kabuto's string `~ ~ s×13 ~ s×13 ~` puts E14 at slot 156 (X = 265). The die model and `BlastEm` put it at slot 157 (internal H `0x123`, X = 267). The table uses slot 157 since #169; Kabuto's slot is noted on the slot-156 row. U-0301.
//! - **Copy with CD4 clear.** Exodus and the Genesis Plus GX comment: hard lock-up. Die model: no write, VDP keeps working. `BlastEm`, ares and jgenesis: copy anyway. U-0300.
//! - **Window split sampling.** The earlier text said per cell. The die model, `BlastEm` and ares latch `$11`/`$12` once per line. Settled for per line.
//! - **H32 picture position.** Die model: active `0x01A`–`0x119`, left border from `0x00C` (14 pixels). Exodus: active `0x018`–`0x117`, left border from `0x00B` (13 pixels). The die value is adopted, because it matches Exodus in H40 to the pixel and is the one the H32 CRAM-dot column needs. Sync, the H blank flag and the counter agree. U-0304.
//! - **H blank clear, H40.** Exodus places the status change at internal `0x00B.5`. Kabuto places the external-counter observation at `0x05`→`0x06`. Those are the same instant described at two resolutions.
//! - **VDP DAC ramp (`TmEE` 0–951 mV vs `SpritesMind-4.7V` 0.0–4.7 V) and per-component / per-revision variation.** `TmEE`'s millivolt table (`0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172, 187, 206, 228, 255`) and `SpritesMind-4.7V`'s 0.1 V-resolution table (`0, 27, 49, 71, 87, 103, 119, 130, 146, 157, 174, 190, 206, 228, 255`) agree on the 15-tap shared-ladder topology and S-curve shape, differing by −3 to +3 on the 0–255 scale. That is within 0.1 V rounding on 4.7 V everywhere except index 6, which is 0.066 V off. They are not averaged. `TmEE` is adopted because it is the finer measurement, covers all 17 taps and three channels, and was taken at the encoder input. Separately, `Plutiedev-ramp` warns that ramps can differ slightly per RGB component and per VDP revision, whereas `TmEE` published one combined curve across the MD1 and MD2 boards he tested. Bench cross-check and per-channel confirmation stay in U-0106; per-ASIC revision differences belong to U-0004.
//!
//! Removed this revision, because the re-read showed they were not divergences: status-read clearing the command latch (all four cores clear it), and "CD4 makes a write" (it does not).
//!
//! ## Test expectations
//!
//! Each row is a behaviour an implementation test must pin. "Nemesis FIFO" means the VDP FIFO Testing ROM (test-rom census §2.1). "Nemesis sprite" means the Sprite Masking and Overflow Test ROM. Neither ROM is in this repository; they are named by the census. A "self-measuring ROM" stores results in save RAM against the HV counter, per `U-0002`'s settlement note, and is run on at least one MD1 and one MD2.
//!
//! | behaviour | oracle | confidence the test inherits |
//! |---|---|---|
//! | Slot order, external-slot X, FIFO full/empty timing, read prefetch, DMA startup | Nemesis FIFO, on hardware and against this spec's tables | `hw-measured` |
//! | Fill first word, fill byte lane, copy byte lane, CRAM/VSRAM fill source | Nemesis FIFO | `hw-measured` |
//! | DMA 68000-clock formulas | Self-measuring ROM: length sweep, HV timestamps, compare to `2.4N+5.6` and `4.7N−6`. Do not add 5.6 again on top of a model that already has startup. | `hw-measured` if it matches Kabuto |
//! | Inactive DMA source slots | Same ROM, display off and deep `VBlank` separately, H40 and H32. Four-core expectation: 198 and 161 source words a line. Kabuto's fast path: 10 slots lost (200 H40 if the only difference is the sixth refresh). | `unknown` until the count; the adopted default is the four-core map |
//! | Sprite caps, count-cap SOVR, X = 0 mask, H32 and H40. Pixel-cap SOVR is recorded, not assumed. Phase-1 window: a SAT rewrite in the slot between the 23-sprite and 11-sprite runs leaves the first 34 sprites alone. | Nemesis sprite | `hw-measured` for the caps and the mask; `unknown` for pixel-cap SOVR until the ROM says |
//! | Direct-colour CRAM dots at the external-slot X column | Direct-colour DMA captures (census §2.1). No packaged golden. | `hw-measured` via capture |
//! | HV counter, both regions, V28/V30, both interlace modes, the single-pixel H40 values | Self-measuring ROM reading `$C00008` in a tight loop | `hw-measured` once it matches the tables |
//! | Status HBL/VBL/ODD/VINT edges | Same ROM. VINT pending at internal H `0x000`→`0x001`. The IPL distance is 20 68000 clocks (H32) or 162/7 (H40), not 28 or 40. HINT leads HSYNC by 370/7 or 312/7 68000 clocks, not 74 or 78. | `hw-measured` once it matches |
//! | NTSC V30 VINT period | Same ROM. One pending edge per 512 lines, about 30.7 Hz. The picture lock is a separate observation. | `hw-measured` for the period if the counter matches |
//! | Display-disabled bit 3 | The `U-0001` ROM, plus a mid-line toggle of `$01` bit 6 in both directions with status sampled against HV. Steady state under this spec: bit 3 set for the whole time the display is off, including active lines. Record whether off-to-on waits for an empty FIFO. | the force is `consensus` plus Exodus's hardware-test comment; the immediate mid-line rule is die analysis by static trace until the ROM |
//! | PAL interlace field length | Self-measuring ROM on a PAL console. Count internal-V steps on each field, interlace mode 1 and mode 2. | `unknown` until counted. 312/313 is not the pass condition by itself |
//! | Fast H32 line length | Same ROM, `$0C` = `$80`. 2736 versus 2795 master clocks. | `unknown` until counted |
//! | Command codes | CRAM read longword `$00000020` returns CRAM. Code `1100` returns one VRAM byte at address XOR 1. An invalid read does not complete. A write with CD4 set still hits the low-four-bit target. | `hw-measured` if it matches Exodus's lock-up report and the code map |
//! | Vertical-border open (V30 then V28) | Self-measuring ROM plus a capture. 243 active lines, HINT not reloaded | `hw-measured` if it matches Kabuto |
//! | 128 KiB byte-DMA remap, Model 1 formula and Genesis 3 formula | Self-measuring ROM, two boards | `hw-measured` |
//! | Debug register bits 6–8 and 12–14 | Only on a board that matches Kabuto's MD1 notes. Do not fail a Genesis 3 for a different `$C0001C`. | `hw-measured` on MD1, `unknown` elsewhere (`U-0003`) |
//! | Shadow/highlight operators `0x3E`, `0x3F`, low-nibble 14 | A small ROM and a capture. Canonical `VID2` hashes the digital `PixelCode` + gain symbol (ADR-0005 §3/§6), independent of DAC voltages. | `hw-measured` for the operator choice |
//! | Video DAC profile (`DacProfile`) projection | Verify the 8 normal, 8 shadow and 8 highlight levels per channel against `TmEE`'s 15-tap Mode 5 table (`L[2c]`, `L[c]`, `L[c+7]`) and confirm Shadow(7) == Highlight(0) and Highlight(7) == Normal(7). Bench cross-check on identified MD1 and integrated-ASIC boards remains `U-0106` / `U-0004`. | `hw-measured` (`TmEE`; coarse independent cross-check, claim 50) |
//! | Power-on RAM | `U-0010` ROM. The seeded pattern is a test fixture. | `unknown` |
//! | Overdrive 2 | Runs if slots, DMA, the debug register and shadow/highlight are right. PAL. About 30% of MD1 boards fail it for silicon reasons (`U-0003`), so a failure on a simulated early 315-5313 is not automatically an emulator bug. | `hw-measured` as a suite, not as a single assertion |
//! | Mode 4 boot of a Master System game through the Power Base Converter | Picture roughly right. Slot-accurate Mode 4 is not required for that bar, and this spec does not claim it. | `single-source` |
//! | Sprite tile order and flips | A 4 × 3 sprite with one colour per tile and corner markers, unflipped, H, V, HV: column-major, whole-sprite mirror | `hw-measured` (die analysis) |
//! | Window test, layout and latch | WHP/RIGT/WVP/DOWN cases: left 10 cells; right from cell 10 plus top 5 rows; left plus bottom from row 10; RIGT with WHP = 0; WHP = 31. Row-coded window nametable: entry 64 (H40) or 32 (H32) on row 1. Plane-A scroll does not move the window. A `$11` write mid-line applies from the next line (gate equations; not yet simulated). | `hw-measured` (die analysis) |
//! | Left-window edge sliver | WHP = 5, plane-A hscroll 3: X = 80–82 show plane pixels 93–95, X = 83 onward correct; right window: no sliver | `hw-measured` (die analysis) |
//! | Interlace mode 2 sprite Y | Y = 296 on field line 20 of both fields; Y = 257 on doubled line 1; Y = 128 off-screen | `hw-measured` (die analysis) |
//! | First blank line and line `0x1FE`/`0x1FF` schedule | Four sprite fetches at slots 175–178 (143–146) then inactive; inactive through slot 178 (146) of the `0x1FE` row, active from 179 (147). Sweep FIFO writes across those slots and count accepted pops. | `hw-measured` (die analysis) until a console sweep |
//! | Horizontal picture position | One line, backdrop, plane A with distinct tiles in cell columns 0 and last. Cell column 0 at internal H `0x01A`–`0x021` in both modes; picture ends `0x159` (H40) / `0x119` (H32); borders `0x00D`–`0x019` / `0x15A`–`0x167` (H40) and `0x00C`–`0x019` / `0x11A`–`0x127` (H32). A CRAM write in the slot at `0x015` shows at `0x017`. On hardware: a CRAM write timed by the HV counter, captured against HSYNC. | H40: `hw-measured` (Exodus and die analysis); H32: `hw-measured` (die analysis), `U-0304` |
//! | H32 external-slot X column | CRAM-write loop: dots at the H32 table X values, E14 at 267 | `hw-measured` (die analysis); `U-0301` for the console |
//! | Copy command code | Code `110000` and `110001` copy; `100001` does not write. A CD4-clear copy does not lock the test harness (lint event). | `official` + die analysis; `U-0300` |
//! | NTSC V30 outputs | No VSYNC; no blanked line; 240 drawn + 272 border lines per 512-line field | `hw-measured` (die analysis) |
//!
//! A test that encodes `BlastEm`'s 3-slot FIFO delay or ares's preload of 7 must be tagged `single-source`, not `hw-measured`. A test that encodes "bit 3 follows vertical blank only" contradicts this spec. A test that encodes the inactive sixth refresh is the adopted default and is `consensus`, not `hw-measured`, until the slot-count ROM agrees with it.
//!
//! ## What was not in the sources
//!
//! - Charles `MacDonald`'s `genvdp.txt` and `smstech.txt` were not opened. See the citation note.
//! - Nuked-MD was not reduced in the 2026-11-29 pass. The VDP model is gate-level (`vdp.h` starts from flip-flops), and using it as a number source without a simulation trace would be invention. The 2026-11-30 VDP-Q revision ran that simulation trace (`Nuked-MD sim`). Every number taken from the model comes from a trace or from a gate equation read in `vdp.c`, never from a guess about the netlist.
//! - `SEGAChips` `VDP/FSM.md`, `CRAM.md` and `BGLogic.md` are die floorplans with almost no English behaviour. They were not used for timings. `MDRevisions/Models.md` was used for the chipset table.
//! - No test ROM was executed for this spec.
//!
//! # Known unknowns
//!
//!
//! - Display-disabled status bit 3, narrowed to a console check, the manual's silence, and unreconfirmed MAME. The live OR is the rule above. → `docs/unknowns/U-0001-md-vdp-display-disabled-status.md`
//! - Slot pattern for mid-line H32/H40, mid-line display-disable, 128 KiB fetches, and Mode 4 → `docs/unknowns/U-0002-md-vdp-slot-schedule-all-modes.md`
//! - Debug register per die → `docs/unknowns/U-0003-md-vdp-debug-register-per-revision.md`
//! - ASIC behavioural deltas (shadow/highlight, PAL, timing) → `docs/unknowns/U-0004-md-integrated-asic-revision-differences.md`
//! - Arbiter refresh versus these slots → `docs/unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md`
//! - Z80 while DMA holds the 68000 bus → `docs/unknowns/U-0006-md-z80-banked-access-during-vdp-dma.md`
//! - Power-on RAM and sprite cache → `docs/unknowns/U-0010-md-power-on-undefined-state.md`
//! - VSRAM population and VRAM map per board → `docs/unknowns/U-0012-md-board-revision-fingerprint-behaviours.md`
//! - Light-gun latch instant → `docs/unknowns/U-0014-md-light-gun-latch-timing.md`
//! - PAL versus NTSC beyond "same slots, different line count" → `docs/unknowns/U-0015-md-pal-ntsc-timing-equivalence.md`
//!
//!
//! 1. NTSC V30 picture — U-0100
//! 2. Hardware confirmation of the CRAM/VSRAM DMA-fill word source — U-0101
//! 3. FIFO pop delay and DMA startup — U-0102
//! 4. Settled 2026-11-29. A status read clears the command latch. Not filed.
//! 5. Level-4 acknowledge clearing a pending vertical interrupt — U-0103
//! 6. Register `$17` bit 7 flag — U-0104
//! 7. Plane-size alias confirmation per revision / extended modes — U-0105
//! 8. Shadow/highlight analog gains — U-0106
//! 9. Register `$00` bit 0 in Mode 5 — U-0107
//! 10. Register `$0C` interlace code `10` — U-0108
//! 11. Console check of the sprite cache after an odd-address write in 64 KiB mode, and of its fill and copy updates — U-0109
//! 12. H32 sprite mask — U-0110
//! 13. Read-code DMA, or a copy aimed at CRAM/VSRAM — U-0111
//! 14. Control-write window during a VRAM prefetch — U-0112
//! 15. Mode 4 slot list and DMA across the mode switch — U-0002
//! 16. Column −1 VSRAM on early boards, and in H32 — U-0113
//! 17. Sixth refresh on an inactive line — U-0114
//! 18. PAL interlace field length — U-0115
//! 19. CD4 beyond destination select — U-0116
//! 20. Pixel-cap SOVR — U-0117
//! 21. Fast H32 line length — U-0118
//! 22. HINT reload boundary — U-0119
//! 23. Settled 2026-11-30 by die analysis (claim 40). First line of vertical blank slot list; console confirmation — U-0303
//! 24. Sprite index of 80 or more — U-0128
//! 25. Phase-1 sprite scan start (34 vs 38) — U-0129
//! 26. HV counter and status values at reset — U-0010
//! 27. VRAM copy with CD4 clear: lock-up or no-op — U-0300
//! 28. H32 sprite-burst external slot (Kabuto 156, die model 157) — U-0301
//! 29. Phase 3 writes the sprite line buffer while the previous line's last 17 pixels are still being shown — U-0302
//! 30. Console confirmation of the die-model results of 2026-11-30 (VDP-Q) — U-0303
//! 31. H32 picture position against the H counter (die model `0x01A`, Exodus `0x018`) — U-0304
//!
//! # References
//!
//! 1. `manual` — Genesis Software Manual, Sega, scan transcribed as `archived project notes/references/text/segaretro-mega-drive-official/genesissoftwaremanual.txt`. OCR is poor; bit positions were taken from the diagrams that are still legible and from Plutiedev's register reference, which matches those diagrams.
//! 2. `Kabuto` — *SEGA Mega Drive / Genesis hardware notes*, mirror `https://plutiedev.com/mirror/kabuto-hardware-notes`, the text extracted for this spec. Hardware notes from Overdrive 2, 2017-04-19 public text.
//! 3. `Plutiedev` — `https://plutiedev.com/vdp-registers` and `https://plutiedev.com/vdp-commands`, both fetched 2026-11-29.
//! 4. `Plane-tests` — [SpritesMind, *Titan's Mega Drive tech docs including Debug Register*, page 2](https://gendev.spritesmind.net/forum/viewtopic.php?t=2604&start=15), fetched 2026-12-07: Kabuto, 2017-04-27 12:26 (`$22` use in Overdrive 2) and 20:31 (recollection); Mask of Destiny, 2017-04-27 20:54 (explicitly a hypothesis); `TmEE`, **2017-04-28 11:22** (all 16 combinations tested, plus the non-contiguous vertical alias); Mask of Destiny, 2017-04-28 17:44 (base address bits). Cite the later test, not the earlier hypothesis, for the table. Board/revision and exact test-program run are not identified: `single-source`.
//! 5. `Debug-doc` — [Plutiedev, *VDP debug port*](https://plutiedev.com/vdp-debug), fetched 2026-12-07, general remarks and register-0 §§bits 8–6, 11–9, 14–12. `single-source` documentation; does not establish a per-die matrix.
//! 6. `Debug-VA5` — [SpritesMind, *VDP Debug Register — $C0001C*](https://gendev.spritesmind.net/forum/viewtopic.php?t=1206), tristanseifert, 2012-07-27 07:06, named Model 1 VA5 NTSC, with/without Sega CD. `hw-measured` only for the coarse effects explicitly observed there, not the later exact phase/PSG interpretation.
//! 7. `Exodus` — `exodus-linux@ec0056151f3ff1c334d09ee375abb30a68fdfec5:Devices/315-5313/`. The timing header comments cite logic-analyser captures of 2012-11-02 and 2012-11-03. Lines re-read for the 2026-11-29 revision were `exodus@08f388f77040af28d16d44fdfbddb73252953161`. The spec pin differs from that tree by a comment and by spacing in the general and rendering units; those units behave the same.
//! 8. `ares` — `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/vdp/`. Status bit 3 was checked against upstream `ares@1875ec6ec4942e162b1ac84ed482dc8d960ed69f` and the line matches.
//! 9. `BlastEm` — `libretro/blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb`, `vdp.c` / `vdp.h`.
//! 10. `GPGX` — `ekeeke/Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/vdp_ctrl.c` and `core/vdp_render.c`. Used for command codes, blank DMA rates, status bit 3, the `$0D` mask, and count-cap SOVR. Not a slot-order oracle.
//! 11. `SEGAChips` — `emu-russia/SEGAChips@1b378b45c8f0a88501ba593cc480dc5159149a8d:MDRevisions/Models.md`.
//! 12. `Nuked-MD` — `nukeykt/Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078`. Gate-level YM7101 model derived from die photographs (Fritzchens Fritz, ogamespec) and andkorzh's deroute. The board model is an FC1004 build with an NMOS 68000. The 2026-11-29 pass did not reduce it.
//! 13. `Nuked-MD sim` — our simulation of that model, 2026-11-30 (VDP-Q). A headless driver ran the unmodified chip models (`vdp.c`, `fc1004.c`, `68k.c`, `z80.c`, `arbiter.c`, `iochip.c`, `tmss.c`, `vram.c`) one half master clock at a time, with the dummy TMSS boot. The 68000 ran short test programs written for this purpose: a register-and-VRAM script interpreter, plus a CRAM-write loop. No game ROM or BIOS was used. Traced signals: VRAM RAS, CAS, OE, WE0/WE1 and address, with the internal H and V counters (`l106`, `l105`), classified by the table regions the test placed in VRAM; and the DAC RGB output, decoded back to CRAM indices through a palette of 64 distinct colours. Configurations: NTSC; V28 and V30; H40 and H32; progressive and interlace mode 2; display on and off. Results are labelled `hw-measured` by die analysis, as `docs/process/CLEAN-ROOM.md` allows. They describe the die-derived model, and their console confirmations are queued in `docs/unknowns/HARDWARE-LAB-QUEUE.md`. The harness and test programs were scratch tooling and are not in the repository. They are described here so the runs can be repeated.
//! 14. `Sega TO` — *Sega Technical Overview 1.00*, transcribed as `archived project notes/references/text/segaretro-mega-drive-official/genesistechnicaloverview.txt` (VRAM FILL p. 40, VRAM COPY p. 45).
//! 15. `Address Checker` — *Mega Drive/32X Address Checker Spec*, §5.2 "VDP Address Set Value Table", in `genesistechnicalbulletins.txt` of the same folder.
//! 16. `jgenesis` — `jsgroth/jgenesis@c00da91eaf406d7bef8775a498646b2e2db51d6c`, `backend/genesis-components/src/vdp.rs`.
//! 17. `Exodus@07fe89d` — `exodus-linux@07fe89d6071f87c66cd763a227a9229534edaa6d:Devices/315-5313/S315-5313_General.cpp`, read for the copy code only.
//! 18. `TmEE` — Tiido Priimägi (`TmEE`). Primary posts on `SpritesMind`, all fetched 2026-12-04: `https://gendev.spritesmind.net/forum/viewtopic.php?t=2188` ("MD VDP color levels"; `p27350`, 2015-10-20, the 8-bit Mode 5 table and the models and channels tested; `p27361`, 2015-10-21, the millivolt list, the probe point, the noise and the test ROMs) and `https://gendev.spritesmind.net/forum/viewtopic.php?t=2189` ("SMS and SMS mode output levels"; `p27367`, 2015-10-22, the Mode 4 levels on MD1 and MD2 with a 952 mV peak; `p37497`–`p37498`, 2022, the loaded and unloaded output). The consolidated 17-tap table with the die-shot description is `NESdev` `https://forums.nesdev.org/viewtopic.php?p=233530` (`t=18403`, 2019-02-03, fetched 2026-12-04).
//! 19. `Plutiedev-ramp` — `https://plutiedev.com/vdp-color-ramp` (fetched 2026-12-04). It carries 8-bit Mode 5 and Mode 4 tables identical to `TmEE`'s, without naming a source, so it is not an independent measurement. It states the normal/shadow/highlight indexing, describes the ladder taps as evenly spaced, and adds a warning, placed under Mode 4, that ramps can vary slightly per component and per VDP revision.
//! 20. `SEGAChips-DAC` — `emu-russia/SEGAChips` `VDP/RGB_DAC.md` (commit `c4b90308`, 2022-07-15) and `VDP/Revisions.md`, fetched 2026-12-04. Documentation pages, not code. `RGB_DAC.md` is two unannotated micrographs: a die overview and a strip with three identical blocks beside five pads. It has no text, labels or voltages. `Revisions.md` lists YM7101 rev C, D and E and FC1001 rev C. (`VDP/RGB.md` is the RGB encoder, not the DAC.)
//! 21. `SpritesMind-4.7V` — 15 levels from 0.0 to 4.7 V, read to 0.1 V by Eke (`p10063`, 2010-01-08) from `HardWareMan`'s oscilloscope records (`p10040`, 2010-01-07). The capture was DC-coupled, taken directly at the VDP's R and G pins in an RGB-connected console. Thread order suggests it was `TmEE`'s S/H test ROM (`p10034`), but the post does not say so. Source: `https://gendev.spritesmind.net/forum/viewtopic.php?f=22&t=519&start=82` (page 6 of "Megadrive video timings"; posts `p10034`–`p10040` are on the previous page). Eke reposted the table in `t=2188` `p27358`. All fetched 2026-12-04. The console model is not stated.
//! 22. `Nuked-MD static` — reading of the `Nuked-MD` netlist at the pin above, 2026-12-22 (issue #188). Nothing was compiled or simulated. Sprite-cache compare and write strobes `vdp.c:3379–3415`, `3500–3515`, `3754–3761`; port data latches and lane flags `vdp.c:1236–1297`, `1320–1335`, `1525–1595`; layer selection and forcing `vdp.c:5521–5640`; display enable `vdp.c:2334–2336`, `2384`, `5451–5455`, `5654`, `6349`.
//! 23. Cores read for the same pass — `ares@99a40a48677075c4b6b120ef69c656fe48fbed98` (`ares/md/vdp/sprite.cpp:1–15`, `fifo.cpp:33–80`, `dac.cpp:7–55`, `main.cpp:50–53`), `libretro/blastem@ef8917cf581954fe19ced558a0fa4f7dc17665d6` (`vdp.c:861–873`, `909–929`, `1403–1590`, `1594–1677`, `2195–2245`), `Genesis-Plus-GX@6f6d34f43e4bb691588361f99f0733b78424c698` (`core/vdp_ctrl.c:2201–2231`).
//!
//! `genvdp.txt` (Charles `MacDonald`) was not retrieved, and MAME `315_5313.cpp` was not re-read for this move; MAME is cited only through U-0001. `RasterScroll`, `GameTechWiki` and other DAC leads were not adopted as sources beyond the `TmEE`, Plutiedev-ramp, SEGAChips-DAC and SpritesMind-4.7V entries above.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod field;
mod legacy_picture;
mod mode4;
mod mode4_planes;
#[cfg(feature = "span-coverage")]
pub mod span_coverage;
pub use field::{FieldInterval, VideoCursor};
pub use mode4::{Mode4Access, Mode4Run};
mod ports;
mod slots;
pub mod sms;
pub mod ti;
pub use ports::{
    CommitPreview, DebugView, DmaPhase, DotSink, FifoEntryView, FifoView, HackId, PortRead,
    PortScalars, PortView, Ports, RenderError, VideoDot, VideoHackDefaults, VideoHacks,
};
pub use slots::{Access, Line, Width};
pub use ti::TiVdp;
use top_state::{MemBlock, StateError, Stateful, pod_struct};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Ntsc,
    Pal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PalInterlace {
    Fixed313,
    Alternate312And313,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Level4Ack {
    Horizontal,
    VerticalIfBoth,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub region: Region,
    pub pal_interlace: PalInterlace,
    pub level4_ack: Level4Ack,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum BorderGate {
    Waiting,
    Closed224,
    Closed240,
    Open,
}
top_state::pod_enum!(BorderGate:u8 { Waiting=0,Closed224=1,Closed240=2,Open=3 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scalars {
    reg: [u8; 24],
    h: u16,
    v: u16,
    captured: u16,
    reload_counter: u8,
    pending: u8,
    odd: bool,
    vblank: bool,
    border: BorderGate,
    second: bool,
    address: u32,
    code: u8,
}

pod_struct!(Scalars {
    1 => reg: [u8;24],
    2 => h: u16 => 0..512,
    3 => v: u16 => 0..512,
    4 => captured: u16,
    5 => reload_counter: u8,
    6 => pending: u8 => 0..8,
    7 => odd: bool,
    8 => vblank: bool,
    9 => second: bool,
    10 => address: u32 => 0..131_072,
    11 => code: u8 => 0..64,
    12 => border: BorderGate,
});

impl Scalars {
    /// The 68000 interrupt level that pending interrupts and their
    /// enables drive.
    #[must_use]
    pub fn ipl(&self) -> u8 {
        let reg = &self.reg;
        if self.pending & 4 != 0 && reg[1] & 32 != 0 {
            6
        } else if self.pending & 2 != 0 && reg[0] & 16 != 0 {
            4
        } else if self.pending & 1 != 0 && reg[11] & 8 != 0 {
            2
        } else {
            0
        }
    }

    /// Whether the Z80 INT line can stand asserted at this raster position.
    /// The line rises at H=1 of the first blank line and falls no later than
    /// the next V counter step (`Raster::z80_vint_edge`,
    /// `Raster::z80_vint_end`). While it stands, V therefore still holds the
    /// first blank line, 192, 224 or 240, whatever the mode registers have
    /// done since.
    #[must_use]
    pub const fn z80_int_may_stand(&self) -> bool {
        matches!(self.v, 192 | 224 | 240)
    }
}

#[derive(Clone, Copy)]
pub struct Raster {
    config: Config,
    state: Scalars,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Register,
    Ignored,
    FirstWord,
    Command {
        address: u32,
        code: u8,
    },
    /// A source-high write followed by a VRAM command without DMA running.
    /// The composition records this observation (reference 151 F3).
    DmaSourceHazard,
    /// Copy command with CD4 clear. Composition records U-0300.
    CopyWithoutCd4,
}

impl Raster {
    /// Deterministic initial phase. Reset counter values are undocumented (U-0010).
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            config,
            state: Scalars {
                reg: [0; 24],
                h: 0,
                v: 0,
                captured: 0,
                reload_counter: 0,
                pending: 0,
                odd: false,
                vblank: false,
                border: BorderGate::Waiting,
                second: false,
                address: 0,
                code: 0,
            },
        }
    }

    pub(crate) const fn mode4(&self) -> bool {
        self.state.reg[0] & 4 != 0 && self.state.reg[1] & 4 == 0
    }

    /// The port rules follow M5 alone (`mode4.rs`, native ports).
    pub(crate) const fn mode5(&self) -> bool {
        self.state.reg[1] & 4 != 0
    }

    /// Internal H at which V increments.
    #[inline]
    pub(crate) fn v_step(&self) -> u16 {
        if self.mode4() {
            mode4::NATIVE_V_STEP
        } else if self.width() == Width::H32 {
            0x10a
        } else {
            0x14a
        }
    }

    fn clock_select(&self) -> u8 {
        if self.mode4() {
            0
        } else {
            self.state.reg[12] & 0x81
        }
    }

    #[inline]
    #[must_use]
    pub fn width(&self) -> Width {
        if self.clock_select() & 1 == 0 {
            Width::H32
        } else {
            Width::H40
        }
    }
    #[inline]
    fn active_lines(&self) -> u16 {
        if self.mode4() {
            ports::pbc::HEIGHT
        } else if self.state.reg[1] & 8 == 0 {
            224
        } else {
            240
        }
    }
    fn interlace(&self) -> u8 {
        if self.mode4() {
            0
        } else {
            (self.state.reg[12] >> 1) & 3
        }
    }
    fn live_hv(&self) -> u16 {
        let v = self.state.v;
        let vertical = match self.interlace() {
            1 => (v & 0xfe) | (v >> 8),
            3 => ((v << 1) & 0xfe) | ((v >> 7) & 1),
            // SPEC-QUESTION: 2 (U-0108), reserved encoding treated as progressive.
            _ => v & 0xff,
        };
        (vertical << 8) | (self.state.h >> 1)
    }
    #[must_use]
    pub fn hv(&self) -> u16 {
        if self.state.reg[0] & 2 != 0 {
            self.state.captured
        } else {
            self.live_hv()
        }
    }
    pub fn hl_falling(&mut self) {
        if self.state.reg[0] & 2 != 0 {
            self.state.captured = self.live_hv();
        }
        if self.state.reg[11] & 8 != 0 {
            self.state.pending |= 1;
        }
    }
    pub fn write_control(&mut self, word: u16) -> Control {
        if !self.mode5() && word >> 14 != 2 {
            // One word is the whole command. CD5 belongs to a running DMA.
            self.state.second = false;
            self.state.address = u32::from(word & 0x3fff);
            self.state.code = (self.state.code & 0x20) | word.to_be_bytes()[0] >> 6;
            return Control::Command {
                address: self.state.address,
                code: self.state.code,
            };
        }
        if self.mode5() && self.state.second {
            self.state.second = false;
            self.state.address = (self.state.address & 0x3fff) | (u32::from(word & 7) << 14);
            let mask = if self.state.reg[1] & 16 != 0 {
                0x3c
            } else {
                0x1c
            };
            self.state.code = (self.state.code & !mask) | ((word.to_le_bytes()[0] >> 2) & mask);
            return Control::Command {
                address: self.state.address,
                code: self.state.code,
            };
        }
        if word >> 14 != 2 {
            self.state.second = true;
            self.state.address = (self.state.address & 0x1c000) | u32::from(word & 0x3fff);
            self.state.code = (self.state.code & 0x3c) | word.to_be_bytes()[0] >> 6;
            return Control::FirstWord;
        }
        let [high, data] = word.to_be_bytes();
        let index = usize::from(high & 31);
        if index >= 24 || (index > 10 && self.state.reg[1] & 4 == 0) {
            return Control::Ignored;
        }
        if index == 0 && data & 2 != 0 && self.state.reg[0] & 2 == 0 {
            self.state.captured = self.live_hv();
        }
        if index == 1 && self.config.region == Region::Ntsc {
            if self.state.reg[1] & 8 != 0
                && data & 8 == 0
                && (225..240).contains(&self.state.v)
                && self.state.border == BorderGate::Waiting
            {
                self.state.border = BorderGate::Open;
            }
            if (self.state.v == 224 && data & 8 == 0) || (self.state.v == 240 && data & 8 != 0) {
                self.state.border = if self.state.v == 224 {
                    BorderGate::Closed224
                } else {
                    BorderGate::Closed240
                };
            }
        }
        self.state.reg[index] = data;
        if !self.mode5() {
            self.state.second = false;
            self.state.address &= 0x3fff;
            self.state.code &= 0x23;
        }
        Control::Register
    }

    /// A data-port access cancels any incomplete command.
    pub fn cancel_command(&mut self) {
        self.state.second = false;
    }

    /// Classify the current V counter. Sample at slot zero for a whole table row.
    #[must_use]
    pub fn line(&self) -> Line {
        self.line_at(self.state.v)
    }
    fn line_at(&self, v: u16) -> Line {
        if self.state.reg[1] & 64 == 0 {
            Line::Inactive
        } else if self.picture_active(v) && !self.picture_active(v + 1) && v != 511 {
            Line::LastActive
        } else if self.picture_active(v) || v == 511 {
            Line::Active
        } else if v == 510 {
            Line::BeforePrefetch
        } else if v == self.active_lines() {
            Line::FirstBlank
        } else {
            Line::Inactive
        }
    }

    #[inline]
    fn picture_active(&self, v: u16) -> bool {
        match self.state.border {
            BorderGate::Open => !(232..501).contains(&v),
            BorderGate::Closed224 => v < 224,
            BorderGate::Closed240 => v < 240,
            BorderGate::Waiting => v < self.active_lines(),
        }
    }

    fn advance_line(&mut self) {
        let v = self.state.v;
        let active = self.active_lines();
        // SPEC-QUESTION: 3 (U-0119), reload on non-active rows except prefetch.
        if v >= active && v != 511 && self.state.border != BorderGate::Open {
            self.state.reload_counter = self.state.reg[10];
        } else if self.state.reload_counter == 0 {
            self.state.pending |= 2;
            self.state.reload_counter = self.state.reg[10];
        } else {
            self.state.reload_counter -= 1;
        }
        let (last, first) = self.field_rows(self.parity());
        self.state.v = if v == last {
            first & 511
        } else {
            (v + 1) & 511
        };
        if self.state.v == 0 {
            self.state.border = BorderGate::Waiting;
        }
        if self.state.v == active {
            self.state.border = if active == 192 {
                BorderGate::Waiting
            } else if self.state.v == 224 {
                BorderGate::Closed224
            } else {
                BorderGate::Closed240
            };
            self.state.vblank = true;
        }
        if self.state.v == 511 {
            self.state.vblank = false;
        }
    }
    /// Advance to the next pixel edge; the H40 hole has two single-pixel external counts.
    #[inline]
    pub fn tick_pixel(&mut self) {
        let (jump_from, jump_to) = match self.width() {
            Width::H32 => (0x127, 0x1d2),
            Width::H40 => (0x16c, 0x1c9),
        };
        let h = if self.state.h == jump_from
            || (self.mode4() && (jump_from..jump_to).contains(&self.state.h))
        {
            jump_to
        } else {
            (self.state.h + 1) & 511
        };
        self.state.h = h;
        // The V step, VINT (0x000→0x001) and the odd toggle (0x001→0x002) are
        // the only per-pixel events; every other pixel only moves H.
        if h == self.v_step() {
            self.advance_line();
        } else if matches!(h, 1 | 2) {
            self.first_blank_events(h);
        }
    }
    fn first_blank_events(&mut self, h: u16) {
        if self.state.v == self.active_lines() {
            if h == 1 {
                self.state.pending |= 4;
            } else if self.interlace() & 1 != 0 {
                self.state.odd = !self.state.odd;
            }
        }
    }
    /// Only these dot transitions can change V, vertical blank or pending IRQs.
    #[must_use]
    pub fn observation_transition_due(&self) -> bool {
        self.state.h == 0 || self.state.h == self.v_step() - 1
    }
    #[must_use]
    pub fn observed_irq(&self) -> top_bus::observe::Irq {
        let s = &self.state;
        top_bus::observe::Irq {
            pending: s.pending,
            enabled: ((s.reg[11] >> 3) & 1) | ((s.reg[0] >> 3) & 2) | ((s.reg[1] >> 3) & 4),
            ipl: s.ipl(),
        }
    }
    #[must_use]
    pub fn observed_position(&self) -> top_bus::observe::RasterPosition {
        let s = &self.state;
        top_bus::observe::RasterPosition {
            v: s.v,
            h: s.h,
            blank: s.vblank,
            odd: s.odd,
            mode: [s.reg[0], s.reg[1], s.reg[12]],
        }
    }
    #[must_use]
    pub fn observed_command(&self) -> top_bus::observe::Command {
        top_bus::observe::Command {
            address: self.state.address,
            code: self.state.code,
            second: self.state.second,
        }
    }
    #[must_use]
    pub fn z80_vint_edge(&self) -> bool {
        self.state.h == 1 && self.state.v == self.active_lines()
    }

    /// The interim Z80 INT profile ends at the Mode 5 V-counter increment of
    /// the selected width. A switch from H40 to native Mode 4 can skip that
    /// dot; the pulse then ends with the V step instead of outliving its line.
    #[must_use]
    pub fn z80_vint_end(&self) -> bool {
        self.state.h
            == if self.width() == Width::H40 {
                0x14a
            } else {
                0x10a
            }
            || (self.mode4() && self.state.h == mode4::NATIVE_V_STEP)
    }

    #[must_use]
    pub fn ipl(&self) -> u8 {
        self.state.ipl()
    }
    pub fn acknowledge(&mut self, level: u8) {
        // With M5 clear only a status read clears the requests.
        if !self.mode5() {
            return;
        }
        self.state.pending &= !match level {
            // SPEC-QUESTION: 5 (U-0103), disputed level-4 acknowledge.
            4 if self.state.pending & 6 == 6
                && self.config.level4_ack == Level4Ack::VerticalIfBoth =>
            {
                4
            }
            6 => 4,
            4 => 2,
            2 => 1,
            _ => 0,
        };
    }
    /// Only raster-owned status bits. Composition supplies DMA, FIFO, sprite
    /// flags and bus residue. A status read consumes the command latch, and
    /// with M5 clear also the pending interrupts.
    pub fn read_raster_status(&mut self, second_half_pixel: bool) -> u16 {
        self.cancel_command();
        let h = self.state.h;
        let hblank = match self.width() {
            Width::H32 => !(0xa..0x126).contains(&h),
            Width::H40 => match h {
                0xb => !second_half_pixel,
                0x166 => second_half_pixel,
                _ => !(0xc..0x166).contains(&h),
            },
        };
        // SPEC-QUESTION: 6 (U-0001), use immediate display enable on status reads.
        let vblank = self.state.vblank || self.state.reg[1] & 64 == 0;
        let status = u16::from(self.config.region == Region::Pal)
            | u16::from(hblank) << 2
            | u16::from(vblank) << 3
            | u16::from(self.state.odd && self.interlace() & 1 != 0) << 4
            | u16::from(self.state.pending & 4 != 0) << 7;
        if !self.mode5() {
            self.state.pending = 0;
        }
        status
    }
}

impl Stateful for Raster {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"VDPR";
    const VERSION: u16 = 2;
    fn config(&self) -> &Config {
        &self.config
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.state = *src;
    }
    fn validate(s: &Scalars, _: &Config) -> Result<(), StateError> {
        if s.h > 511 || s.v > 511 || s.pending > 7 || s.address > 0x1ffff || s.code > 63 {
            Err(StateError::InvalidScalar)
        } else {
            Ok(())
        }
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

/// Master clocks of the pixel at internal H on normal H40: 64 EDCLK ticks
/// in HSYNC, grouped 15/2/15/2/15/2/13, and a 10-clock first back-porch pixel.
pub(crate) const fn h40_clocks(h: u16) -> u8 {
    const fn divisor(i: u16) -> u8 {
        if matches!(i, 15..=16 | 32..=33 | 49..=50) {
            4
        } else {
            5
        }
    }
    if h == 0x1ed {
        return 10;
    }
    if h < 0x1cd || h >= 0x1ed {
        return 8;
    }
    let edge = 2 * (h - 0x1cd);
    divisor(edge) + divisor(edge + 1)
}

impl Raster {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        self.state
    }
    /// Width of the current pixel on normal MD clock selects and fast H40.
    /// Fast H32's board-dependent EDCLK division is unresolved (U-0118).
    #[must_use]
    pub fn pixel_master_clocks(&self) -> Option<u8> {
        match self.clock_select() {
            0 => Some(10),
            1 => Some(8),
            // SPEC-QUESTION: 10, fast H32 is 2736 or 2795 clocks per line.
            0x80 => None,
            _ => Some(h40_clocks(self.state.h)),
        }
    }
    /// Stable H40 only. Slot 22 begins at display X=-3 (internal H=0x015).
    /// Returns None for H32 and for the second pixel of an H40 slot.
    #[must_use]
    pub fn h40_slot(&self) -> Option<u16> {
        if self.width() != Width::H40 {
            return None;
        }
        let pixel = match self.state.h {
            h @ 0..=0x16c => h,
            h @ 0x1c9..=0x1ff => h - 92,
            _ => return None,
        };
        let offset = (pixel + 23) % 420;
        (offset % 2 == 0).then_some(offset / 2)
    }
}
