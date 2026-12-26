// SPDX-License-Identifier: MPL-2.0
//! Cartridge boot, system registers, adapter control and the IRQ encoder.
//!
//! SH-2 instruction execution, cache and on-chip peripherals are in
//! `crates/top-sh7604/src/lib.rs`; this module owns the board-side decode
//! the cores see. Manual citations are numbered in the composition header
//! (`crates/top-core/src/x32/mod.rs`).
//!
//! #### Address decoding and boot
//!
//! Addresses are hexadecimal byte addresses. An even-address byte is the high
//! byte of the 16-bit word. Table ends are inclusive. The 32X overlays the
//! host's existing decode where indicated. The host remains responsible for its
//! RAM, I/O, VDP, Z80 and any Mega CD apertures (\[1] pp. 10–18, 74–76,
//! `official`).
//!
//! | 68000 address | Decode and effect | Evidence |
//! |---|---|---|
//! | `$000000–$3FFFFF`, ADEN=0 | Normal MD cartridge-side address decode. The 32X hardware ID and adapter control are accessible before enabling. | \[1] pp. 15, 21, 75 `official` |
//! | `$000000–$0000FF`, ADEN=1 | 32X vector ROM overlays the low page in both RV states. Exception vectors dispatch through six-byte cartridge jump slots in the cartridge jump table beginning at $880200. The page is not only vectors: \[5] item 8 has software call a bank-set routine at $C0 inside it. The level-4 vector at $70–$73 is writable. | \[1] pp. 15–16, 75 and \[5] item 8 `official`; \[10] bus-external.cpp:1–8,33–41, \[9] api.rs:306–345 and \[12] IF.sv:188 `consensus` for the writable vector |
//! | `$000100–$3FFFFF`, ADEN=1 | With RV=1 the cartridge is visible at its native offsets. With RV=0 the 32X cartridge does not respond here. In the combo, preserve independently decoded CD resources. | \[1] pp. 15–16 `official`; exact composed decode U-0058 `unknown` |
//! | `$840000–$85FFFF` / `$860000–$87FFFF` | Enabled adapter only. Normal and overwrite windows onto the same 128 KiB CPU draw page. FM must be zero. | \[1] pp. 15–16, 41–45 `official` |
//! | `$880000–$8FFFFF` | ADEN=1, RV=0. Cartridge bytes $000000–$07FFFF at offset from $880000. | \[1] pp. 15–16, 75 `official` |
//! | `$900000–$9FFFFF` | ADEN=1, RV=0. Cartridge address is $100000 × BK plus the offset from $900000. The four BK values expose four successive 1 MiB banks. | \[1] pp. 22, 75 `official` |
//! | `$A130EC–$A130EF` | Adapter ID, bytes `MARS` ($4D415253), independent of ADEN. This is distinct from the padded cartridge header ID `SEGA 32X` at $100–$10F and the module name in the user header. \[7] #28 assigns the application a jurisdiction/region enable code at $1F0. | \[1] p. 15 and [\[7] #28](<https://drive.google.com/file/d/1ynsCctMCU-IT8fy9ugPEL4E_QTyKzTzQ/view>) `official` |
//! | `$A130F1–$A130FF` odd | Cartridge's own mapper (if implemented by that board). Sega directs software to set RV=1 for these accesses. This is separate from BK. FRAM requires RV=1, while Sega gives no such requirement for SRAM. | \[1] p. 16, \[5] items 7–8 `official` |
//! | `$A15100–$A1517F` | System register aperture, fields below. \[1] draws the whole aperture before ADEN, but does not establish which offsets besides adapter control respond on each interface revision before enabling. | \[1] pp. 15, 21–27 `official`; ID, adapter control and COMM before enabling as below; other pre-enable offsets U-0201 `unknown` |
//! | `$A15180–$A1518B` / `$A15200–$A153FF` | VDP registers / 256-word CRAM, enabled adapter and FM=0. Intervening offsets and $A1518C onward have no documented VDP fields. | \[1] pp. 15–16, 36–41 `official` |
//! | Z80 bank window onto the above | The Z80 may read the 32X registers through its 68000 bank window (\[1] Table 4.1 marks them Z80-accessible). On retail-class boards (target 2.0B and later) a Z80 **write** to `$840000–$9FFFFF` or `$A15100–$A153FF` locks up the 68000. Separately, after a Z80 PSG access the MD bank output can briefly present the current bank value to the 68000 side; with the bank inside `$000000–$3FFFFF` or `$840000–$9FFFFF` the adapter can treat it as a real access, return its data to the 68000 and corrupt 32X registers. Model these as hazards, not as ordinary cycles. The exact lock-up mechanism and phantom-access window are U-0206. | \[1] pp. 73, 76; \[5] items 15 and 22 `official`; mechanism `unknown` |
//!
//! | SH-2 cached / cache-through address | Board resource, both SH-2s | Evidence |
//! |---|---|---|
//! | `$00000000 / $20000000` base | Per-CPU boot ROM, distinct master/slave backing. Top of ROM decode and unused mirrors are U-0201. | \[1] pp. 17–18, 62, 81 `official` |
//! | `$00004000–$000040FF / $20004000–$200040FF` | System registers. Use cache-through for polling and side effects. | \[1] pp. 17–18, 28–34 `official` |
//! | `$00004100–$0000410B / $20004100–$2000410B` | VDP registers, FM=1, cache-through for current status. | \[1] pp. 17–18, 36–41 `official` |
//! | `$00004200–$000043FF / $20004200–$200043FF` | CRAM, FM=1, word-only. | \[1] pp. 17–18, 41, 44 `official` |
//! | `$02000000–$023FFFFF / $22000000–$223FFFFF` | 4 MiB cartridge aperture, offset from base, independent of MD BK. External ROM access waits while RV=1. A cache hit is internal to the SH-2. \[2] lists this as an SH-2 read aperture. | \[1] pp. 17–18, 61–63 and \[2] §4.4 `official` |
//! | `$04000000–$0401FFFF / $24000000–$2401FFFF` | Normal draw-page framebuffer, FM=1. | \[1] pp. 17–18, 41–43 `official` |
//! | `$04020000–$0403FFFF / $24020000–$2403FFFF` | Overwrite alias of the same draw page, FM=1. Use cache-through for framebuffer I/O. | \[1] pp. 17–18, 41–45 `official` |
//! | `$06000000–$0603FFFF / $26000000–$2603FFFF` | 256 KiB shared SDRAM, no 68000 mapping. A cache-through alias addresses the same RAM; inter-CPU mailboxes must account for independent caches. | \[1] pp. 10–12, 17–18, 61–63 `official` |
//! | Other address partitions | Hand off purge, cache arrays and on-chip registers to the SH-2 spec. Undocumented external mirrors and driven values in holes are U-0201; reserved SH-2 partitions are U-0035. | \[1] p. 63 `official`; reserved decode `unknown` |
//!
//! **Cold cartridge start.** Power-on starts in the host map. Cartridge startup
//! detects the adapter, starts the hardware initialization with ADEN=1 and
//! RES=0, waits for reset, and releases the SH-2s with RES=1. The sample startup
//! waits about 10 ms between those writes. The mapping changes when ADEN changes,
//! so the ROM remap must be accounted for before executing from the new map.
//! Sega's startup performs the security exchange. The master initializes bus and
//! SDRAM state, validates the cartridge startup, uses the cartridge user header
//! to copy aligned initial data to SDRAM and obtains entry points and vector
//! bases. The master publishes `M_OK` at COMM byte offset 0, the slave `S_OK`
//! at offset 4. The MD startup clears the ready mailboxes to let application
//! execution proceed. Exact security acceptance, including module-name effects,
//! is U-0052.
//! (\[1] pp. 15, 21, 81–84 and \[7] #29, `official`.)
//!
//! **RV and the live cartridge bus.** RV=1 unmaps both high MD windows and
//! lets the MD VDP DMA source the native cartridge aperture while a new SH-2
//! external ROM access waits. Code that raises RV must remain executable
//! outside the high cartridge windows, including prefetched instruction
//! boundaries and interrupt paths. Sega requires masking all 68000 interrupts
//! until RV returns to 0; the vector page remains selected and its handlers
//! normally point into the now-unavailable ROM window. This is a software
//! restriction, so RV does not itself clear the 68000's pending IRQ state.
//! \[7] #12 identifies three native-window exceptions in RV mode,
//! $1070–$1073, $2070–$2073 and $3070–$3073. Console observations point
//! to an absent cartridge response for CPU reads there, while MD VDP DMA
//! across $1070 has passed a same-data check on hardware. Keep the CPU
//! and DMA source transactions distinct.
//! (\[1] pp. 15–16, 18, 23, 74–75; \[7] #9 and #12, `official`;
//! [jgenesis #556](https://github.com/jsgroth/jgenesis/issues/556)
//! `hw-measured` for the reported CPU/DMA results; exact driven data
//! U-0201 `unknown`.)
//!
//! `PicoDrive` keeps the native and high ROM windows mapped across RV writes (P `memory.c:448–456,2354–2379`, `single-source`); the divergence report records why we do not adopt it.
//! The emulator-only `SsfWide8` board
//! has a separate native SRAM select with RV clear.
//!
//! #### System registers
//!
//! MD offsets are relative to $A15100, SH-2 offsets relative to $20004000.
//! B/W indicates byte or word access. W indicates a documented word access.
//! Fields absent from the table are reserved. A documented write-only field
//! does not guarantee a read value. Use one side effect per completed word
//! transaction. Responses to unsupported register widths and holes remain
//! U-0201. (\[1] pp. 19–34 and \[3] §1, `official` for
//! the registers and access widths.)
//!
//! **Before ADEN.** Three parts of the adapter answer the 68000 while the
//! host map is still selected, with ordinary register timing.
//!
//! 1. The ID at `$A130EC` and adapter control at `$A15100` (\[1] pp. 15, 21,
//!    `official`).
//! 2. REN reads 1 from the first access after power-on. It does not depend
//!    on ADEN, RES or a front-panel reset, and writes to adapter control
//!    leave it unchanged. Sega's initial program polls it before setting ADEN
//!    (\[1] p. 96, `official` for eventual readiness). The constant level is
//!    `consensus`: \[10] m32x.hpp:221 with io-external.cpp:10–17,150–165,
//!    \[9] registers.rs:347–353 and \[11] 32x.c:218–225. \[11] annotates its
//!    power-on value as verified, without a board or method, so no
//!    measurement is claimed here. The physical rise time is U-0201.
//! 3. All eight COMM words are readable and writable, by byte lane or word.
//!    A write lands in the shared register, survives the ADEN change and SH-2
//!    reset release, and is then visible to both SH-2s. The longword clear of
//!    `$A15128` in the initial program needs both cycles to complete (\[1]
//!    p. 96, `official`). Storage, lanes and readback are `consensus`: \[10]
//!    io-external.cpp:81–84,271–275, \[9] registers.rs:254–266,274–301 and
//!    \[11] memory.c:1189–1230,1238–1328. The initial program writes zero and
//!    cannot confirm retention, so the hardware check stays in U-0201.
//!
//! These rules replace HACK-0018 and HACK-0019. \[9] and \[10] also decode the
//! rest of the register aperture before ADEN; this module still passes it to
//! the host (U-0201).
//!
//! **SH-2 longword accesses.** Both SH-2s connect to the interface ASIC on
//! D0–D15. System registers, VDP registers and CRAM are in physical area 0.
//! The cache-through alias selects the same pins. BCR1 selects interface and
//! wait features. BCR2 programs ordinary widths for areas 1–3. The mode pins
//! select area 0 width. An aligned 32-bit CPU or DMAC access on this 16-bit
//! port addresses the high word at A, then the low word at A+2. Each strobe
//! uses the access time and side effects of its own register. For two system
//! registers this gives two three-SH-clock accesses before contention. A peer
//! can observe the first word before the second strobe. The existing collision
//! probe governs an MD access coincident with either strobe. The exact electrical
//! response of an undocumented half remains U-0201.
//! (`official`, derived from [Sega Service Manual 012, pp. 7–8, SHII interface D0–D15](https://segaretro.org/images/b/bd/Genesis32XUSManual.pdf#page=7),
//! [Hitachi SH7604 §§7.2.2, 7.3.1 fig. 7.3 and fig. 9.16](https://antime.kapsi.fi/sega/files/sh7604.pdf),
//! \[1] fig. 3.2 and [SH-side access times, \[1] p. 78](<https://sega.manymanuals.com/internal-hard-drives/32x/manual-49907/78>).)
//!
//! | MD | SH-2 | Register, access and defined fields | Evidence |
//! |---|---|---|---|
//! | $00 | — | Adapter control B/W. Bit 15 FM selects CPU-side VDP ownership (0 MD, 1 SH-2). Bit 7 REN read-only reset-enable status. Bit 1 RES (0 holds SH-2 reset, 1 releases), bit 0 ADEN (0 host decode, 1 32X mapping). FM resets to 0. | \[1] p. 21 `official` |
//! | — | $00 | IRQ mask B/W. Shared FM at 15 R/W; ADEN at 9 read-only; CART at 8 read-only (0 inserted, 1 absent); shared HEN at 7 R/W (blank-period HINT permission). Bits 3 V, 2 H, 1 CMD, 0 PWM, R/W per CPU, 1 enables. Reset HEN and masks zero. | \[1] p. 28 `official` |
//! | $02 | — | CMD request B/W, bit 1 INTS (slave), bit 0 INTM (master). Write 1 to issue. Each bit reads back that CPU's pending CMD request and returns to 0 when that SH-2 writes its CMD clear ($401A); MD software polls this to see the acknowledge. A write of 0 to a pending bit withdraws the request in every inspected implementation; \[1] labels 0 "no operation", which reads as the value's meaning, not a no-effect write. Clear races below. | \[1]/\[2] p. 22 (auto-clear, garbled translation) `official`; \[10] io-external.cpp:21–25,194–199, \[9] registers.rs:368–385, \[11] memory.c:427–434 and \[12] IF.sv:305–308,519–520 `consensus` for readback, auto-clear and write-0; exact edge U-0202 |
//! | — | $02 | Standby changer, word write-only, system/boot use. Application writes prohibited. Exact latch/reset side effects U-0201. | \[1] p. 32 `official` |
//! | $04 | — | Bank set B/W, bits 1:0 BK, resets to 0. | \[1] p. 22 `official` |
//! | — | $04 | Shared H Count B/W, bits 7:0, interval in lines minus 1, reset 0. | \[1] pp. 29, 31, 62 `official` |
//! | $06 | $06 | DREQ control B/W. MD bit 7 FULL read-only (DREQ FIFO write block occupied). SH-2 bits 15 FULL and 14 EMPTY read-only: Sega labels these "Frame Buffer, Write Cache Full/Empty" in both \[1] and \[2], while A, J and \[12] return DREQ FIFO status there and P returns a constant EMPTY=1, FULL=0. Which signal drives them is U-0200; do not treat either reading as `official`. Bit 2 68S starts/stops MD FIFO feeding, bit 0 RV selects native ROM. SH-2 sees 68S/RV read-only. Bit 1 diagram shows 0 but the MD labels it writable. Physical function U-0201. | \[1] pp. 23, 32, \[2] pp. 21, 30, \[3] §2 `official` for layout and MD FULL; SH-2 bit meaning `unknown` |
//! | $08,$0A | $08,$0A | DREQ source W, 24-bit metadata (high register bits 7:0, low register bits 15:1, bit 0 zero). MD R/W, SH-2 read-only. CPU-write DREQ does not fetch from this address. | \[1] pp. 23, 32 and \[2] pp. 21, 30 (\[2] marks the SH-2 side "Read Only", superseding \[1]'s "R/W") `official`; A, J agree; masks U-0201 `unknown` |
//! | $0C,$0E | $0C,$0E | DREQ destination W, same layout per manual, bit 0 shown zero. Optional metadata for receiver; the SH-2 DMAC selects the actual destination. MD R/W, SH-2 read-only. See divergence for the low bit. | \[1] pp. 24, 32 and \[2] pp. 22, 30 `official`; U-0201 `unknown` |
//! | $10 | $10 | DREQ length W, MD R/W and SH-2 R. 16-bit count in words; writing forces bits 1:0 clear. Initial programmed zero encodes 65,536 words. During transfer, read returns the live count. The count decrements per **accepted MD FIFO write** (producer side), so it reaches zero and clears 68S even when no SH-2 consumes. | \[1] pp. 24, 33 and \[3] §2 `official` for the register; producer-side decrement \[10] io-external.cpp:252–258, \[12] IF.sv:340–343 and \[11] memory.c:382–395 (comment: "tested" with SH-2s/DMAC inactive) `consensus`; J decrements on SH-2 pop. Exact edge U-0203 |
//! | $12 | $12 | DREQ FIFO W. MD write-only enqueues a word, SH-2 read-only consumes a word. | \[1] pp. 24, 33, \[3] §2 `official` |
//! | — | $14,$16,$18,$1A,$1C | IRQ clear W, write-only. In order VRES, V, H, CMD, PWM. Write data is immaterial. Each address clears the addressed CPU's source. | \[1] pp. 29–31, 62, 87 `official` |
//! | $1A | — | SEGA TV B/W, bit 0 CM, 0 ROM (initial), 1 DRAM refresh signalling to cartridge. Sega reserves it for its TV application. \[1]'s SH-2 inventory lists it but provides no SH-2 data address; $401A is CMD clear. | \[1] pp. 19, 25, 29, 32–34 `official`; U-0201 `unknown` |
//! | $20–$2E | $20–$2E | COMM B/W. Eight shared 16-bit R/W words, one per even offset, with independently addressed byte lanes. | \[1] pp. 25, 33, \[3] §1 `official` |
//! | $30,$32,$34,$36,$38 | $30,$32,$34,$36,$38 | PWM registers below. | \[1] pp. 26–27, 34; \[5] item 19 `official` |
//!
//! **COMM collisions.** \[3] describes opposite-side simultaneous reads as
//! legal. Same-byte simultaneous writes have a timing-dependent winner.
//! Opposite bytes in the same word can be written independently. During
//! read/write overlap on the same byte, the write commits and a read may sample
//! a mixture of old and new bits. Cross-side system register reads can likewise
//! be unreliable during a write. One writer per byte and a separate publication
//! flag avoid reliance on word atomicity. For other system registers that both
//! sides can see, \[3] recommends reading twice until two reads agree. \[3] reports that early target boards supported concurrent access that later boards could mishandle. The two SH-2s share a bus, so their external transactions are ordered by its grants. \[5] item 11 lists
//! the interface ASICs: 315-5780 (target 2.0, "bug in PWM, chip must be
//! exchanged"), 315-5818 ("speed is slow", occasional SH-2/68000
//! communication errors) and 315-5818A ("speed is fast"); retail units mix
//! 5818 and 5818A.
//! (\[3] §1, \[5] item 11, \[1] p. 62, `official`; physical skew and same-edge
//! priority U-0120,
//! U-0124 `unknown`.)
//!
//! #### Interrupt encoder and reset
//!
//! The ASIC feeds each SH-2 its own encoded external interrupt level. Use the
//! highest asserted level on that CPU. The SH-2 handles eligibility against SR.I
//! and autovector selection. There is no reciprocal SH-2-to-MD CMD line. The four local enables gate request generation
//! independently; H Count and HEN are shared. The vector numbers below assume
//! SH-2 autovector mode. See U-0031
//! for external vector mode and U-0032
//! for Sega's warning about vector mixups and repeated acknowledgements. \[1]
//! recommends leaving at least two SH-2 clocks after clearing an external
//! interrupt before RTE. (\[1] pp. 28–31, 62, 69–71, 87 and \[7] #27,
//! `official`; exact mixup mechanism `unknown`.)
//!
//! | Source | Level / vector (decimal) | Request and acknowledge | Evidence |
//! |---|---|---|---|
//! | VRES | 14 / 71 | MD reset button drives a request to both SH-2s. No ASIC enable bit. Each clears its own at $4014. | \[1] pp. 29, 71, 87 `official` |
//! | V | 12 / 70 | `VBlank` edge to both, local V enable. Clear at $4016. Masking/expiry details below. | \[1] pp. 28–31, 71 `official` |
//! | H | 10 / 69 | Eligible `HBlank` with counter terminal count, local H enable. Clear at $4018. Subsequent H occurrences within `VBlank` require HEN. | \[1] pp. 28–31, 71 `official` |
//! | CMD | 8 / 68 | 68000 request independently for either SH-2. A masked CMD is hidden but retains its pending request; enabling exposes it again. Clear at $401A on that CPU. | \[1] pp. 22, 29–31, 71 `official` |
//! | PWM | 6 / 67 | PWM timer interval elapsed, both SH-2s with local enables. Clear at $401C. | \[1] pp. 28–31, 34, 71 `official` |
//!
//! **CMD readback at a shared edge.** When a 68000 read of `$A15102` or
//! `$A15103` samples on the reference edge at which an SH-2 `$401A` clear
//! takes effect, the read returns the request bits from before that edge.
//! Strict inspection reports the tie on the clearing CPU, as it does for a
//! 68000 write of that register on the same edge. One reference tick later
//! the read sees the cleared bit. This is the project's choice for the equal
//! edge and not a measured ASIC priority: \[3] §1 only warns that a
//! cross-side read during a write can be unreliable. The unit test
//! `command_read_on_the_sampled_edge_takes_the_earlier_value_and_is_marked`
//! (`crates/top-core/src/md/adapter.rs`) pins the value and the mark. The
//! serial driver makes the report. Physical order U-0202.
//!
//! For H Count, reload the running counter after a qualifying `HBlank` ends
//! when a write is pending. At each qualifying `HBlank` start, a zero counter
//! requests HINT and reloads the interval for the next count, otherwise
//! decrement. H Count=0 requests every qualifying line. With HEN=0 the
//! counter survives `VBlank` without ticking or taking a delayed write in that
//! interval. Thus writing 2 during eligible line 5 `HBlank` produces the next
//! request at line 8. The "pending write reloads at `HBlank` end" rule is this
//! spec's reading of \[1]'s two examples, not a printed rule. Implementations
//! agree on those examples but not on a write that lands mid-count: A
//! restarts its running count at the write (io-internal.cpp:199–205), \[12]
//! compares a free-running line count against the live register (IF.sv:636–642)
//! and J defers the write. The console report places the last HINT of a frame
//! shortly before VINT, with VINT observed at MD HV $E0E8–$E0F1 by a handler
//! probe. Whether the `HBlank` that precedes active line 0 is eligible, and so
//! whether interval zero with HEN=0 yields 224 or 225 requests per 224-line
//! frame, is not established. The precise timing
//! comes from the edges, so perform masks and clears per CPU at their actual
//! bus effect times. (\[1] p. 31 for the reload examples, `official`;
//! [jgenesis #686](https://github.com/jsgroth/jgenesis/issues/686) for the
//! last-HINT-before-VINT order and the VINT HV values, `hw-measured`; mid-count
//! writes, per-frame count and simultaneous edges
//! U-0202 `unknown`.)
//!
//! **Hot reset.** Distinguish the MD reset button, the RES control line and
//! power cycling. A normal MD button reset with ADEN/RES still set restarts
//! the MD at its reset path and raises VRES on the SH-2s. Application handlers
//! can restart from RAM, clear VRES, and coordinate with the MD. Sega's
//! recognition sample checks ADEN and RES to decide whether to repeat setup
//! or take the hot path. It does not require clearing all 32X memory on a
//! button reset. Keep SH-2 cartridge access out of the 128 MD CPU clock
//! window after VRES (about 16.7 µs NTSC or 16.8 µs PAL by \[1] clocks, roughly
//! 16 µs in Attachment 3). Sega reports undefined cartridge data there and
//! recommends synchronizing with the MD before resuming. For RV=1 cartridge
//! software, \[5] Attachment 1 describes an RV-aware VRES handler and a board
//! revision that routes the master's watchdog output to system reset. Early
//! development boards lack that correction. CD-based games are exempt from
//! that RV=1 VRES software workaround under \[7] #33. Full reset-domain and
//! retention mapping is U-0205 and
//! U-0044.
//! (\[1] pp. 21, 29, 83–87, \[5] item 6 and \[6], \[7] #29 and #33,
//! [Hardware Manual Attachment 3 p. 1](https://drive.google.com/file/d/15wMIdEWFCpZTG4u7sNWNzL8lR687qZOx/view),
//! `official`; exact per-board retention `unknown`.)

use top_bus::{CycleReq, HackId, Size};
use top_state::pod_struct;

/// Mounted child and its boot strap, independent of the adapter registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CartridgeSlot {
    Empty,
    Inserted,
    PagedRam,
    Pro,
}

impl CartridgeSlot {
    pub(crate) const fn ram_board(self) -> bool {
        matches!(self, Self::PagedRam | Self::Pro)
    }
}

pub(crate) fn cartridge_aperture(addr: u32, bank: u8) -> Option<u32> {
    match addr {
        0x88_0000..=0x8f_ffff => Some(addr - 0x88_0000),
        0x90_0000..=0x9f_ffff => Some((u32::from(bank) << 20) | (addr & 0xf_ffff)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Select {
    Host,
    Cartridge(u32),
    Float,
    Adapter,
}

/// The SH BSC drives the 32X system-register bus one 16-bit word at a time.
/// The CPU/DMAC retains its longword receipt until both strobes have finished.
pub(super) fn system_long(req: &CycleReq) -> bool {
    req.size == Size::Long && (0x4000..=0x40ff).contains(&(req.addr & !0x2000_0000))
}

pub(super) fn word_beat(req: CycleReq, low: bool) -> CycleReq {
    CycleReq {
        addr: req.addr + 2 * u32::from(low),
        data: if low {
            req.data & 0xffff
        } else {
            req.data >> 16
        },
        size: Size::Word,
        ..req
    }
}

pub(super) const SYSTEM_WORD_TICKS: u64 = 3 * top_time::SH2_TICKS as u64;

pub(super) fn first_beat(record: &top_bus::Transaction, from: u64) -> u64 {
    record
        .pending_effect()
        .filter(|_| system_long(record.req()))
        .map(|end| end.saturating_sub(SYSTEM_WORD_TICKS))
        .filter(|&edge| edge >= from)
        .unwrap_or(u64::MAX)
}

/// Physical register strobe on the shared SH bus at this edge.
pub(super) fn sh_effect(record: &top_bus::Transaction, at: u64) -> Option<CycleReq> {
    let end = record.pending_effect()?;
    let req = *record.req();
    if system_long(&req) {
        if at == end || at == end.saturating_sub(SYSTEM_WORD_TICKS) {
            return Some(word_beat(req, at == end));
        }
        return None;
    }
    (at == end).then_some(req)
}

/// Bits that HACK-0018 and HACK-0019 left in `Map::boot_fired`. Older states
/// can carry them. They have no effect and nothing reports them.
pub(crate) const RETIRED_BOOT_BITS: u32 = crate::VideoHacks::STRICT
    .with(HackId::X32PreEnableComm, true)
    .with(HackId::X32ResetEnable, true)
    .bits();

/// The REN lane. An even byte read of FM does not sample it.
pub(crate) fn ren_read(req: &CycleReq) -> bool {
    !req.kind.is_write()
        && matches!(
            (req.addr, req.size),
            (0xa1_5100, Size::Word) | (0xa1_5101, Size::Byte)
        )
}

/// A 68000 cycle that REN or COMM answers whether or not ADEN is set.
pub(crate) fn answers_before_aden(req: &CycleReq) -> bool {
    req.master == crate::MasterSlot::M68000 as u8
        && (ren_read(req) || Comm::md_offset(req).is_some())
}

/// A 68000 cycle that takes the posted path to the adapter.
pub(crate) fn md_crosses(aden: bool, req: &CycleReq) -> bool {
    answers_before_aden(req) || aden && super::md_stream_port(req)
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent adapter register bits.
pub(crate) struct Map {
    /// Reserved, written 0. See [`RETIRED_BOOT_BITS`].
    pub boot_fired: u32,
    pub sh_read_high: Option<u16>,
    pub aden: bool,
    pub released: bool,
    pub rv: bool,
    pub cm: bool,
    pub irq: Encoder,
    pub vres_at: Option<u64>,
    pub button: bool,
    pub(crate) bank: u8,
    h_vector: [u8; 4],
}
pod_struct!(Map { 1 => aden: bool, 2 => released: bool, 3 => rv: bool, 4 => bank: u8, 5 => h_vector: [u8; 4], 6 => cm: bool, 7 => irq: Encoder, 8 => vres_at: Option<u64>, 9 => button: bool, 10 => boot_fired: u32, 11 => sh_read_high: Option<u16> });

impl Map {
    pub const POWER: Self = Self {
        boot_fired: 0,
        sh_read_high: None,
        aden: false,
        released: false,
        rv: false,
        cm: false,
        irq: Encoder::POWER,
        vres_at: None,
        button: false,
        bank: 0,
        h_vector: [0; 4],
    };
    pub fn enabled(overlay: &[u8]) -> Self {
        Self {
            aden: true,
            released: true,
            h_vector: overlay[0x70..0x74].try_into().unwrap(),
            ..Self::POWER
        }
    }

    pub fn select(self, addr: u32) -> Select {
        match addr {
            0xa1_30ec..=0xa1_30ef | 0xa1_5100..=0xa1_5101 => Select::Adapter,
            _ if !self.aden => Select::Host,
            0..=0xff | 0xa1_5102..=0xa1_5113 | 0xa1_511a..=0xa1_511b | 0xa1_5120..=0xa1_5139 => {
                Select::Adapter
            }
            _ if super::video::selects(addr, false) => Select::Adapter,
            0x100..=0x3f_ffff if self.rv => Select::Cartridge(addr),
            0x88_0000..=0x9f_ffff if !self.rv => {
                Select::Cartridge(cartridge_aperture(addr, self.bank).unwrap())
            }
            0x100..=0x3f_ffff | 0x88_0000..=0x9f_ffff => Select::Float,
            _ => Select::Host,
        }
    }

    pub fn native_wide_ssf_sram_window(self, addr: u32) -> bool {
        self.aden && !self.rv && (0x20_0000..=0x20_3fff).contains(&addr)
    }

    pub fn valid(self) -> bool {
        self.bank < 4 && self.irq.valid()
    }

    pub fn read(self, overlay: &[u8], comm: &Comm, address: u32) -> u8 {
        match address {
            0x70..=0x73 => self.h_vector[(address & 3) as usize],
            0..=0xff => overlay.get(address as usize).copied().unwrap_or(0),
            0xa1_30ec..=0xa1_30ef => b"MARS"[(address & 3) as usize],
            0xa1_5100 => u8::from(self.irq.fm) << 7,
            0xa1_5101 => u8::from(self.aden) | (u8::from(self.released) << 1),
            0xa1_5103 => self.irq.command(),
            0xa1_5105 => self.bank,
            0xa1_5107 => u8::from(self.rv),
            0xa1_511b => u8::from(self.cm),
            0xa1_5120..=0xa1_512f => comm.bytes[(address & 15) as usize],
            _ => 0,
        }
    }

    pub fn write(&mut self, comm: &mut Comm, address: u32, byte: u8) {
        match address {
            0x70..=0x73 => self.h_vector[(address & 3) as usize] = byte,
            0xa1_5100 => self.irq.fm = byte & 0x80 != 0,
            0xa1_5101 => {
                self.aden = byte & 1 != 0;
                self.released = byte & 2 != 0;
            }
            0xa1_5103 => self.irq.set_command(byte),
            0xa1_5105 => self.bank = byte & 3,
            0xa1_5107 => self.rv = byte & 1 != 0,
            0xa1_511b => self.cm = byte & 1 != 0,
            0xa1_5120..=0xa1_512f => comm.bytes[(address & 15) as usize] = byte,
            _ => {}
        }
    }
}

/// R4 pp. 28–31. Bit positions follow the mask register with the
/// unmaskable button latch above V. Only CMD is gated again after latching.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Encoder {
    mask: [u8; 2],
    pending: [u8; 2],
    pub hen: bool,
    h_interval: u8,
    h_remaining: u8,
    h_reload: bool,
    pub fm: bool,
}
pod_struct!(Encoder { 1 => mask: [u8;2], 2 => pending: [u8;2], 3 => hen: bool, 4 => fm: bool, 5 => h_interval: u8, 6 => h_remaining: u8, 7 => h_reload: bool });

impl Encoder {
    const POWER: Self = Self {
        mask: [0; 2],
        pending: [0; 2],
        hen: false,
        h_interval: 0,
        h_remaining: 0,
        h_reload: false,
        fm: false,
    };
    const CMD: u8 = 2;
    pub const VRES: u8 = 16;

    pub(super) fn same_h_timing(self, other: Self) -> bool {
        (self.hen, self.h_interval, self.h_remaining, self.h_reload)
            == (
                other.hen,
                other.h_interval,
                other.h_remaining,
                other.h_reload,
            )
    }
    pub(super) fn copy_h_timing(&mut self, other: Self) {
        self.hen = other.hen;
        self.h_interval = other.h_interval;
        self.h_remaining = other.h_remaining;
        self.h_reload = other.h_reload;
    }
    pub(super) fn valid(self) -> bool {
        self.mask.iter().all(|&m| m < 16) && self.pending.iter().all(|&p| p < 32)
    }

    pub fn command(self) -> u8 {
        (self.pending[0] & Self::CMD) >> 1 | (self.pending[1] & Self::CMD)
    }
    pub(super) fn set_command(&mut self, value: u8) {
        for (cpu, pending) in self.pending.iter_mut().enumerate() {
            *pending = (*pending & !Self::CMD) | (((value >> cpu) & 1) << 1);
        }
    }

    /// The caller reports U-0202 for an event arriving while masked.
    pub fn raise(&mut self, source: u8) -> [bool; 2] {
        let mut masked = [false; 2];
        for ((pending, mask), missed) in self.pending.iter_mut().zip(self.mask).zip(&mut masked) {
            if source == Self::VRES || mask & source != 0 {
                *pending |= source;
            } else {
                *missed = true;
            }
        }
        masked
    }
    pub(super) fn reset_sh_irqs(&mut self) {
        self.mask = [0; 2];
        self.pending = [0; 2];
    }

    pub(super) fn acknowledge_reset(&mut self, chip: usize) {
        self.pending[chip] &= !Self::VRES;
    }

    pub fn levels(self) -> [u8; 2] {
        core::array::from_fn(|cpu| self.level(cpu))
    }
    pub(super) fn level(&self, cpu: usize) -> u8 {
        let eligible = self.pending[cpu] & (!Self::CMD | self.mask[cpu]);
        match eligible {
            0 => 0,
            1 => 6,
            2..4 => 8,
            4..8 => 10,
            8..16 => 12,
            _ => 14,
        }
    }

    pub fn hblank_start(&mut self) -> bool {
        if self.h_remaining == 0 {
            self.h_remaining = self.h_interval;
            true
        } else {
            self.h_remaining -= 1;
            false
        }
    }

    pub fn pending_h_reload(&self) -> bool {
        self.h_reload
    }

    pub fn hblank_end(&mut self) {
        if self.h_reload {
            self.h_remaining = self.h_interval;
            self.h_reload = false;
        }
    }

    pub fn register(req: &CycleReq) -> bool {
        let addr = req.addr & !0x2000_0000;
        matches!(
            (addr, req.size),
            (0x4000 | 0x4004, Size::Word | Size::Byte) | (0x4001 | 0x4005, Size::Byte)
        ) || (req.kind.is_write()
            && req.size == Size::Word
            && matches!(addr, 0x4014 | 0x4016 | 0x4018 | 0x401a | 0x401c))
    }

    pub fn access(&mut self, req: &CycleReq, aden: bool) -> (u32, bool) {
        self.access_with_slot(req, aden, CartridgeSlot::Inserted)
    }

    /// Returns bus data and whether the effect encounters a U-0202 timing ambiguity.
    pub fn access_with_slot(
        &mut self,
        req: &CycleReq,
        aden: bool,
        slot: CartridgeSlot,
    ) -> (u32, bool) {
        let cpu = (usize::from(req.master) - super::M_MASTERS) % 2;
        let addr = req.addr & !0x2000_0000;
        if addr & !1 == 0x4004 {
            let low_lane = req.size == Size::Word || addr & 1 != 0;
            if req.kind.is_write() {
                if low_lane {
                    self.h_interval = req.data.to_le_bytes()[0];
                    self.h_reload = true;
                }
                return (req.data, low_lane && self.h_remaining != 0);
            }
            return (
                if low_lane {
                    u32::from(self.h_interval)
                } else {
                    0
                },
                false,
            );
        }
        if addr >= 0x4014 {
            let source = Self::VRES >> ((addr - 0x4014) / 2);
            let unknown =
                source == 8 && self.pending[cpu] & source != 0 && self.mask[cpu] & source == 0;
            self.pending[cpu] &= !source;
            return (req.data, unknown);
        }
        if req.kind.is_write() {
            if addr == 0x4000 {
                let mask = if req.size == Size::Word { 0x8000 } else { 0x80 };
                self.fm = req.data & mask != 0;
            }
            if req.size == Size::Word || addr == 0x4001 {
                self.mask[cpu] = (req.data & 15) as u8;
                self.hen = req.data & 0x80 != 0;
            }
            return (req.data, false);
        }
        let word = (u32::from(self.fm) << 15)
            | (u32::from(aden) << 9)
            | (u32::from(slot != CartridgeSlot::Inserted) << 8)
            | (u32::from(self.hen) << 7)
            | u32::from(self.mask[cpu]);
        (
            match (req.size, addr) {
                (Size::Word, _) => word,
                (_, 0x4000) => word >> 8,
                _ => word & 255,
            },
            false,
        )
    }
}

#[cfg(test)]
#[test]
fn cart_sense_uses_the_word_and_high_byte_and_ignores_writes() {
    let control = CycleReq {
        master: crate::MasterSlot::MasterSh2 as u8,
        addr: 0x2000_4000,
        size: Size::Word,
        ..CycleReq::default()
    };
    for aden in [false, true] {
        for slot in [CartridgeSlot::Inserted, CartridgeSlot::Empty] {
            let mut irq = Encoder::POWER;
            let cart = u32::from(slot != CartridgeSlot::Inserted) << 8;
            for cart_write in [0, 0x100] {
                irq.access_with_slot(
                    &CycleReq {
                        kind: top_bus::CycleKind::Write,
                        data: 0x808b | cart_write,
                        ..control
                    },
                    aden,
                    slot,
                );
                let expected = 0x808b | (u32::from(aden) << 9) | cart;
                for (offset, size, data) in [
                    (0, Size::Word, expected),
                    (0, Size::Byte, expected >> 8),
                    (1, Size::Byte, expected & 0xff),
                ] {
                    let req = CycleReq {
                        addr: control.addr + offset,
                        size,
                        ..control
                    };
                    assert_eq!(irq.access_with_slot(&req, aden, slot), (data, false));
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Comm {
    pub bytes: [u8; 16],
}
pod_struct!(Comm { 1 => bytes: [u8;16] });

impl Comm {
    pub const EMPTY: Self = Self { bytes: [0; 16] };
    /// Both ports sample before changes. SH data is already applied, so keep its
    /// overlapping lanes when the SH writer comes last in rank order (U-0124).
    pub fn merge_md(
        &mut self,
        md: &Self,
        lanes: core::ops::Range<usize>,
        sh: Option<(usize, usize)>,
        reverse: bool,
    ) {
        for i in lanes {
            if reverse || !sh.is_some_and(|(lo, hi)| (lo..hi).contains(&i)) {
                self.bytes[i] = md.bytes[i];
            }
        }
    }

    pub fn md_offset(req: &CycleReq) -> Option<usize> {
        Self::offset(req.addr, 0xa1_5120, req.size)
    }
    pub fn sh_offset(req: &CycleReq) -> Option<usize> {
        Self::offset(req.addr & !0x2000_0000, 0x4020, req.size)
    }
    fn offset(addr: u32, base: u32, size: Size) -> Option<usize> {
        let offset = addr.checked_sub(base)?;
        ((size == Size::Byte || (size == Size::Word && addr & 1 == 0))
            && offset <= 16 - size as u32)
            .then_some(offset as usize)
    }
    pub fn access(&mut self, req: &CycleReq, offset: usize) -> u32 {
        let lane = &mut self.bytes[offset..offset + req.size as usize];
        let mut data = req.data.to_be_bytes();
        let bytes = &mut data[4 - lane.len()..];
        if req.kind.is_write() {
            lane.copy_from_slice(bytes);
        }
        bytes.copy_from_slice(lane);
        u32::from_be_bytes(data) & (u32::MAX >> ((4 - req.size as u32) * 8))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The PWM aperture selects the adapter but is not COMM storage. `Map::read`
    // never returns a COMM byte for $A15130–$A15139; live MD, Z80 and VDP DMA
    // reads cross to the PWM device instead.
    #[test]
    fn pwm_aperture_does_not_alias_comm() {
        let mut map = Map::POWER;
        let mut comm = Comm::EMPTY;
        map.write(&mut comm, 0xa1_5101, 1);
        for i in 0..16u8 {
            map.write(&mut comm, 0xa1_5120 + u32::from(i), 0x80 | i);
        }
        for address in 0xa1_5130..=0xa1_5139 {
            assert_eq!(map.select(address), Select::Adapter);
            map.write(&mut comm, address, 0x5a);
            assert_eq!(map.read(&[], &comm, address), 0);
        }
        assert_eq!(map.select(0xa1_513a), Select::Host);
        assert!((0..16u8).all(|i| comm.bytes[usize::from(i)] == 0x80 | i));
    }
    #[test]
    fn native_fixed_and_banked_edges_follow_delivered_controls() {
        let overlay = [0xa5; 256];
        let mut map = Map::POWER;
        let mut comm = Comm::EMPTY;
        assert_eq!(map.select(0), Select::Host);
        assert_eq!(map.select(0xa1_30ec), Select::Adapter);
        assert_eq!(
            [0xa1_30ec, 0xa1_30ed, 0xa1_30ee, 0xa1_30ef].map(|a| map.read(&overlay, &comm, a)),
            *b"MARS"
        );
        map.write(&mut comm, 0xa1_5101, 3);
        map.write(&mut comm, 0x71, 0xab);
        for rv in [0, 1] {
            map.write(&mut comm, 0xa1_5107, rv);
            for (addr, byte) in [(0, 0xa5), (0x71, 0xab), (0xff, 0xa5)] {
                assert_eq!(map.select(addr), Select::Adapter);
                assert_eq!(map.read(&overlay, &comm, addr), byte);
            }
            for address in [0x100, 0x3f_ffff] {
                assert_eq!(
                    map.select(address),
                    if rv == 0 {
                        Select::Float
                    } else {
                        Select::Cartridge(address)
                    }
                );
            }
            for offset in [0, 0x7_ffff] {
                assert_eq!(
                    map.select(0x88_0000 + offset),
                    if rv == 0 {
                        Select::Cartridge(offset)
                    } else {
                        Select::Float
                    }
                );
            }
            for bank in 0..4 {
                map.write(&mut comm, 0xa1_5105, bank);
                for offset in [0, 0xf_ffff] {
                    assert_eq!(
                        map.select(0x90_0000 + offset),
                        if rv == 0 {
                            Select::Cartridge((u32::from(bank) << 20) + offset)
                        } else {
                            Select::Float
                        }
                    );
                }
            }
        }
        assert_eq!(map.select(0xa1_30f1), Select::Host);
        assert_eq!(map.select(0xff_1000), Select::Host);
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent board latches, copied without side effects.
pub struct AdapterView {
    pub aden: bool,
    pub released: bool,
    pub rv: bool,
    pub cm: bool,
    pub vres_at: Option<u64>,
    pub button: bool,
    pub bank: u8,
    pub h_vector: [u8; 4],
}
impl Map {
    pub(crate) fn diagnostic_controls(&self) -> crate::DiagnosticEvent {
        crate::DiagnosticEvent::Adapter {
            aden: self.aden,
            rv: self.rv,
            bank: self.bank,
        }
    }

    pub(super) fn inspect(&self) -> AdapterView {
        AdapterView {
            aden: self.aden,
            released: self.released,
            rv: self.rv,
            cm: self.cm,
            vres_at: self.vres_at,
            button: self.button,
            bank: self.bank,
            h_vector: self.h_vector,
        }
    }
}

#[derive(Clone, Copy)]
pub struct EncoderView {
    pub mask: [u8; 2],
    pub pending: [u8; 2],
    pub hen: bool,
    pub h_interval: u8,
    pub h_remaining: u8,
    pub h_reload: bool,
    pub fm: bool,
}
impl Encoder {
    pub(super) fn inspect(&self) -> EncoderView {
        EncoderView {
            mask: self.mask,
            pending: self.pending,
            hen: self.hen,
            h_interval: self.h_interval,
            h_remaining: self.h_remaining,
            h_reload: self.h_reload,
            fm: self.fm,
        }
    }
}
