<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — 32X system, video and sound interface

- System / chip — 32X cartridge interface, system ASIC, VDP, PWM and Mega CD composition
- Status — draft, reviewed (R-32X, corrections applied; see revision history)

SH-2 instruction execution, cache, on-chip peripherals, exception entry and
DMAC programming are covered by [SH7604](sh7604.md) (in progress). This
spec defines the board-side inputs and bus devices those cores see. It
contains no executable firmware or reference implementation code.

## Claims, citations and confidence

Evidence tags in the tables and prose apply to the entire cell or paragraph
unless qualified. Printed page numbers refer to the manual, including where
the PDF page numbering differs.

| Key | Source |
|---|---|
| R4 | Sega [32X Hardware Manual, MAR-32-R4, July 1994](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf) |
| R8 | Sega [32X Hardware Manual, MAR-32-R8, January 1995](https://drive.google.com/file/d/1N4Ykm8mJcuWm9bBqHiEBfW__8kOqUcUD/view), Elliot Gay scan |
| SP1 | Sega [32X Hardware Manual Supplement 1](https://drive.google.com/file/d/15FPuWCSa3WqE7UqBqbDthTFaIqKHsxAZ/view), §§1–3 |
| SP2 | Sega 32X Hardware Manual Supplement 2, MAR-32-R4-SP2-072694 (SH-2 interrupt limitations), archived with SP1 in the archived project notes references |
| TI / A1 | Sega Technical Information MAR-41-R8 and Attachment 1 MAR-42, respectively, indexed in [Exodus TechDocs](https://techdocs.exodusemulator.com/Console/SegaMegaDrive/Documentation.html#32x-documentation) |
| TB | Sega 32X Technical Bulletin, by number, indexed in [Exodus TechDocs](https://techdocs.exodusemulator.com/Console/SegaMegaDrive/Documentation.html#32x-documentation) |
| SM | Sega Genesis 32X Service Manual 012, 1995-06, circuit and block diagrams and IC12 data (printed p. 31) |
| J | ref: jgenesis@c00da91eaf406d7bef8775a498646b2e2db51d6c:backend/s32x-core/src/ (file and line references below) |
| A | ref: ares@1875ec6ec4942e162b1ac84ed482dc8d960ed69f:ares/md/m32x/ (file and line references below) |
| P | ref: picodrive@26ecb2b6358fefba24e3d68b9eb2efba7f10d5ee:pico/32x/ (added in review) |
| HDL | ref: S32X_MiSTer@28ab9a4b5e6807d339f5996fe9acc069a0879989:rtl/32X/ (added in review) |
| Desk | archived project notes, `knowledge/platforms/sega-32x.md`, named sections below. Emulator measurements in this source remain emulator evidence. |
| Deep dive | sh2-deep-dive.md, especially §§7.1–7.2 and the source notes for the additive wait interpretation |

## Behaviour

### Address decoding and boot

Addresses are hexadecimal byte addresses. An even-address byte is the high
byte of the 16-bit word. Table ends are inclusive. The 32X overlays the
host's existing decode where indicated. The host remains responsible for its
RAM, I/O, VDP, Z80 and any Mega CD apertures (R4 pp. 10–18, 74–76,
`official`).

| 68000 address | Decode and effect | Evidence |
|---|---|---|
| `$000000–$3FFFFF`, ADEN=0 | Normal MD cartridge-side address decode. The 32X hardware ID and adapter control are accessible before enabling. | R4 pp. 15, 21, 75 `official` |
| `$000000–$0000FF`, ADEN=1 | 32X vector ROM overlays the low page in both RV states. Exception vectors dispatch through six-byte cartridge jump slots in the cartridge jump table beginning at $880200. The page is not only vectors: TI item 8 has software call a bank-set routine at $C0 inside it. The level-4 vector at $70–$73 is writable. | R4 pp. 15–16, 75 and TI item 8 `official`; A bus-external.cpp:1–8,33–41, J api.rs:306–345 and HDL IF.sv:188 `consensus` for the writable vector |
| `$000100–$3FFFFF`, ADEN=1 | With RV=1 the cartridge is visible at its native offsets. With RV=0 the 32X cartridge does not respond here. In the combo, preserve independently decoded CD resources. | R4 pp. 15–16 `official`; exact composed decode [U-0058](../../unknowns/U-0058-x32cd-combined-interaction-regional-boot.md) `unknown` |
| `$840000–$85FFFF` / `$860000–$87FFFF` | Enabled adapter only. Normal and overwrite windows onto the same 128 KiB CPU draw page. FM must be zero. | R4 pp. 15–16, 41–45 `official` |
| `$880000–$8FFFFF` | ADEN=1, RV=0. Cartridge bytes $000000–$07FFFF at offset from $880000. | R4 pp. 15–16, 75 `official` |
| `$900000–$9FFFFF` | ADEN=1, RV=0. Cartridge address is $100000 × BK plus the offset from $900000. The four BK values expose four successive 1 MiB banks. | R4 pp. 22, 75 `official` |
| `$A130EC–$A130EF` | Adapter ID, bytes `MARS` ($4D415253), independent of ADEN. This is distinct from the padded cartridge header ID `SEGA 32X` at $100–$10F and the module name in the user header. TB #28 assigns the application a jurisdiction/region enable code at $1F0. | R4 p. 15 and [TB #28](https://drive.google.com/file/d/1ynsCctMCU-IT8fy9ugPEL4E_QTyKzTzQ/view) `official` |
| `$A130F1–$A130FF` odd | Cartridge's own mapper (if implemented by that board). Sega directs software to set RV=1 for these accesses. This is separate from BK. FRAM requires RV=1, while Sega gives no such requirement for SRAM. | R4 p. 16, TI items 7–8 `official` |
| `$A15100–$A1517F` | System register aperture, fields below. R4 draws the whole aperture before ADEN, but does not establish which offsets besides adapter control respond on each interface revision before enabling. | R4 pp. 15, 21–27 `official`; pre-enable holes [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md) `unknown` |
| `$A15180–$A1518B` / `$A15200–$A153FF` | VDP registers / 256-word CRAM, enabled adapter and FM=0. Intervening offsets and $A1518C onward have no documented VDP fields. | R4 pp. 15–16, 36–41 `official` |
| Z80 bank window onto the above | The Z80 may read the 32X registers through its 68000 bank window (R4 Table 4.1 marks them Z80-accessible). On retail-class boards (target 2.0B and later) a Z80 **write** to `$840000–$9FFFFF` or `$A15100–$A153FF` locks up the 68000. Separately, after a Z80 PSG access the MD bank output can briefly present the current bank value to the 68000 side; with the bank inside `$000000–$3FFFFF` or `$840000–$9FFFFF` the adapter can treat it as a real access, return its data to the 68000 and corrupt 32X registers. Model these as hazards, not as ordinary cycles. The exact lock-up mechanism and phantom-access window are [U-0206](../../unknowns/U-0206-x32-z80-writes-adapter-windows.md). | R4 pp. 73, 76; TI items 15 and 22 `official`; mechanism `unknown` |

| SH-2 cached / cache-through address | Board resource, both SH-2s | Evidence |
|---|---|---|
| `$00000000 / $20000000` base | Per-CPU boot ROM, distinct master/slave backing. Top of ROM decode and unused mirrors are [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md). | R4 pp. 17–18, 62, 81 `official` |
| `$00004000–$000040FF / $20004000–$200040FF` | System registers. Use cache-through for polling and side effects. | R4 pp. 17–18, 28–34 `official` |
| `$00004100–$0000410B / $20004100–$2000410B` | VDP registers, FM=1, cache-through for current status. | R4 pp. 17–18, 36–41 `official` |
| `$00004200–$000043FF / $20004200–$200043FF` | CRAM, FM=1, word-only. | R4 pp. 17–18, 41, 44 `official` |
| `$02000000–$023FFFFF / $22000000–$223FFFFF` | 4 MiB cartridge aperture, offset from base, independent of MD BK. External ROM access waits while RV=1. A cache hit is internal to the SH-2. R8 lists this as an SH-2 read aperture. | R4 pp. 17–18, 61–63 and R8 §4.4 `official` |
| `$04000000–$0401FFFF / $24000000–$2401FFFF` | Normal draw-page framebuffer, FM=1. | R4 pp. 17–18, 41–43 `official` |
| `$04020000–$0403FFFF / $24020000–$2403FFFF` | Overwrite alias of the same draw page, FM=1. Use cache-through for framebuffer I/O. | R4 pp. 17–18, 41–45 `official` |
| `$06000000–$0603FFFF / $26000000–$2603FFFF` | 256 KiB shared SDRAM, no 68000 mapping. A cache-through alias addresses the same RAM; inter-CPU mailboxes must account for independent caches. | R4 pp. 10–12, 17–18, 61–63 `official` |
| Other address partitions | Hand off purge, cache arrays and on-chip registers to the SH-2 spec. Undocumented external mirrors and driven values in holes are [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md); reserved SH-2 partitions are [U-0035](../../unknowns/U-0035-sh2-address-partitions-100-101-mirrors.md). | R4 p. 63 `official`; reserved decode `unknown` |

**Cold cartridge start.** Power-on starts in the host map. Cartridge startup
detects the adapter, starts the hardware initialization with ADEN=1 and
RES=0, waits for reset, and releases the SH-2s with RES=1. The sample startup
waits about 10 ms between those writes. The mapping changes when ADEN changes,
so the ROM remap must be accounted for before executing from the new map.
Sega's startup performs the security exchange. The master initializes bus and
SDRAM state, validates the cartridge startup, uses the cartridge user header
to copy aligned initial data to SDRAM and obtains entry points and vector
bases. The master publishes `M_OK` at COMM byte offset 0, the slave `S_OK`
at offset 4. The MD startup clears the ready mailboxes to let application
execution proceed. Exact security acceptance, including module-name effects,
is [U-0052](../../unknowns/U-0052-x32-cartridge-header-mars-check.md).
(R4 pp. 15, 21, 81–84 and TB #29, `official`.)

**RV and the live cartridge bus.** RV=1 unmaps both high MD windows and
lets the MD VDP DMA source the native cartridge aperture while a new SH-2
external ROM access waits. Code that raises RV must remain executable
outside the high cartridge windows, including prefetched instruction
boundaries and interrupt paths. Sega requires masking all 68000 interrupts
until RV returns to 0; the vector page remains selected and its handlers
normally point into the now-unavailable ROM window. This is a software
restriction, so RV does not itself clear the 68000's pending IRQ state.
TB #12 identifies three native-window exceptions in RV mode,
$1070–$1073, $2070–$2073 and $3070–$3073. Console observations point
to an absent cartridge response for CPU reads there, while MD VDP DMA
across $1070 has passed a same-data check on hardware. Keep the CPU
and DMA source transactions distinct.
(R4 pp. 15–16, 18, 23, 74–75; TB #9 and #12, `official`;
[jgenesis #556](https://github.com/jsgroth/jgenesis/issues/556)
`hw-measured` for the reported CPU/DMA results; exact driven data
[U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md) `unknown`.)

PicoDrive keeps the native and high ROM windows mapped across RV writes (P `memory.c:448–456,2354–2379`, `single-source`); the divergence report records why we do not adopt it.
The [emulator-only SsfWide8 board](../../../crates/top-cart/src/mapper.rs)
has a separate native SRAM select with RV clear.

### System registers

MD offsets are relative to $A15100, SH-2 offsets relative to $20004000.
B/W indicates byte or word access. W indicates a documented word access.
Fields absent from the table are reserved. A documented write-only field
does not guarantee a read value. Use one side effect per completed word
transaction. Responses to unsupported register widths and holes remain
[U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md). (R4 pp. 19–34 and SP1 §1, `official` for
the registers and access widths.)

**SH-2 longword accesses.** Both SH-2s connect to the interface ASIC on
D0–D15. System registers, VDP registers and CRAM are in physical area 0.
The cache-through alias selects the same pins. BCR1 selects interface and
wait features. BCR2 programs ordinary widths for areas 1–3. The mode pins
select area 0 width. An aligned 32-bit CPU or DMAC access on this 16-bit
port addresses the high word at A, then the low word at A+2. Each strobe
uses the access time and side effects of its own register. For two system
registers this gives two three-SH-clock accesses before contention. A peer
can observe the first word before the second strobe. The existing collision
probe governs an MD access coincident with either strobe. The exact electrical
response of an undocumented half remains U-0201.
(`official`, derived from [Sega Service Manual 012, pp. 7–8, SHII interface D0–D15](https://segaretro.org/images/b/bd/Genesis32XUSManual.pdf#page=7),
[Hitachi SH7604 §§7.2.2, 7.3.1 fig. 7.3 and fig. 9.16](https://antime.kapsi.fi/sega/files/sh7604.pdf),
R4 fig. 3.2 and [SH-side access times, R4 p. 78](https://sega.manymanuals.com/internal-hard-drives/32x/manual-49907/78).)

| MD | SH-2 | Register, access and defined fields | Evidence |
|---|---|---|---|
| $00 | — | Adapter control B/W. Bit 15 FM selects CPU-side VDP ownership (0 MD, 1 SH-2). Bit 7 REN read-only reset-enable status. Bit 1 RES (0 holds SH-2 reset, 1 releases), bit 0 ADEN (0 host decode, 1 32X mapping). FM resets to 0. | R4 p. 21 `official` |
| — | $00 | IRQ mask B/W. Shared FM at 15 R/W; ADEN at 9 read-only; CART at 8 read-only (0 inserted, 1 absent); shared HEN at 7 R/W (blank-period HINT permission). Bits 3 V, 2 H, 1 CMD, 0 PWM, R/W per CPU, 1 enables. Reset HEN and masks zero. | R4 p. 28 `official` |
| $02 | — | CMD request B/W, bit 1 INTS (slave), bit 0 INTM (master). Write 1 to issue. Each bit reads back that CPU's pending CMD request and returns to 0 when that SH-2 writes its CMD clear ($401A); MD software polls this to see the acknowledge. A write of 0 to a pending bit withdraws the request in every inspected implementation; R4 labels 0 "no operation", which reads as the value's meaning, not a no-effect write. Clear races below. | R4/R8 p. 22 (auto-clear, garbled translation) `official`; A io-external.cpp:21–25,194–199, J registers.rs:368–385, P memory.c:427–434 and HDL IF.sv:305–308,519–520 `consensus` for readback, auto-clear and write-0; exact edge [U-0202](../../unknowns/U-0202-x32-irq-latch-hint-counter.md) |
| — | $02 | Standby changer, word write-only, system/boot use. Application writes prohibited. Exact latch/reset side effects [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md). | R4 p. 32 `official` |
| $04 | — | Bank set B/W, bits 1:0 BK, resets to 0. | R4 p. 22 `official` |
| — | $04 | Shared H Count B/W, bits 7:0, interval in lines minus 1, reset 0. | R4 pp. 29, 31, 62 `official` |
| $06 | $06 | DREQ control B/W. MD bit 7 FULL read-only (DREQ FIFO write block occupied). SH-2 bits 15 FULL and 14 EMPTY read-only: Sega labels these "Frame Buffer, Write Cache Full/Empty" in both R4 and R8, while A, J and HDL return DREQ FIFO status there and P returns a constant EMPTY=1, FULL=0. Which signal drives them is [U-0200](../../unknowns/U-0200-x32-sh2-dreq-status-bits.md); do not treat either reading as `official`. Bit 2 68S starts/stops MD FIFO feeding, bit 0 RV selects native ROM. SH-2 sees 68S/RV read-only. Bit 1 diagram shows 0 but the MD labels it writable. Physical function [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md). | R4 pp. 23, 32, R8 pp. 21, 30, SP1 §2 `official` for layout and MD FULL; SH-2 bit meaning `unknown` |
| $08,$0A | $08,$0A | DREQ source W, 24-bit metadata (high register bits 7:0, low register bits 15:1, bit 0 zero). MD R/W, SH-2 read-only. CPU-write DREQ does not fetch from this address. | R4 pp. 23, 32 and R8 pp. 21, 30 (R8 marks the SH-2 side "Read Only", superseding R4's "R/W") `official`; A, J agree; masks [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md) `unknown` |
| $0C,$0E | $0C,$0E | DREQ destination W, same layout per manual, bit 0 shown zero. Optional metadata for receiver; the SH-2 DMAC selects the actual destination. MD R/W, SH-2 read-only. See divergence for the low bit. | R4 pp. 24, 32 and R8 pp. 22, 30 `official`; [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md) `unknown` |
| $10 | $10 | DREQ length W, MD R/W and SH-2 R. 16-bit count in words; writing forces bits 1:0 clear. Initial programmed zero encodes 65,536 words. During transfer, read returns the live count. The count decrements per **accepted MD FIFO write** (producer side), so it reaches zero and clears 68S even when no SH-2 consumes. | R4 pp. 24, 33 and SP1 §2 `official` for the register; producer-side decrement A io-external.cpp:252–258, HDL IF.sv:340–343 and P memory.c:382–395 (comment: "tested" with SH-2s/DMAC inactive) `consensus`; J decrements on SH-2 pop. Exact edge [U-0203](../../unknowns/U-0203-x32-dreq-count-edge-abort.md) |
| $12 | $12 | DREQ FIFO W. MD write-only enqueues a word, SH-2 read-only consumes a word. | R4 pp. 24, 33, SP1 §2 `official` |
| — | $14,$16,$18,$1A,$1C | IRQ clear W, write-only. In order VRES, V, H, CMD, PWM. Write data is immaterial. Each address clears the addressed CPU's source. | R4 pp. 29–31, 62, 87 `official` |
| $1A | — | SEGA TV B/W, bit 0 CM, 0 ROM (initial), 1 DRAM refresh signalling to cartridge. Sega reserves it for its TV application. R4's SH-2 inventory lists it but provides no SH-2 data address; $401A is CMD clear. | R4 pp. 19, 25, 29, 32–34 `official`; [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md) `unknown` |
| $20–$2E | $20–$2E | COMM B/W. Eight shared 16-bit R/W words, one per even offset, with independently addressed byte lanes. | R4 pp. 25, 33, SP1 §1 `official` |
| $30,$32,$34,$36,$38 | $30,$32,$34,$36,$38 | PWM registers below. | R4 pp. 26–27, 34; TI item 19 `official` |

**COMM collisions.** SP1 describes opposite-side simultaneous reads as
legal. Same-byte simultaneous writes have a timing-dependent winner.
Opposite bytes in the same word can be written independently. During
read/write overlap on the same byte, the write commits and a read may sample
a mixture of old and new bits. Cross-side system register reads can likewise
be unreliable during a write. One writer per byte and a separate publication
flag avoid reliance on word atomicity. For other system registers that both
sides can see, SP1 recommends reading twice until two reads agree. SP1 reports that early target boards supported concurrent access that later boards could mishandle. The two SH-2s share a bus, so their external transactions are ordered by its grants. TI item 11 lists
the interface ASICs: 315-5780 (target 2.0, "bug in PWM, chip must be
exchanged"), 315-5818 ("speed is slow", occasional SH-2/68000
communication errors) and 315-5818A ("speed is fast"); retail units mix
5818 and 5818A.
(SP1 §1, TI item 11, R4 p. 62, `official`; physical skew and same-edge
priority [U-0120](../../unknowns/U-0120-all-bus-effect-edge.md),
[U-0124](../../unknowns/U-0124-all-same-instant-write-winner.md) `unknown`.)

### DREQ0, 68000 to SH-2

Use two four-word blocks. The producer fills a block in order; a partial
block cannot be consumed. After four writes the block becomes readable and
the MD write selector toggles. FULL becomes true when the selected write
block is still occupied. The 68000 checks FULL before every group of four.
A write at FULL has undefined hardware results. A ready read block asserts
active-high DREQ0; a word read consumes one entry and DREQ0 goes low before
the next request. After four reads the block becomes reusable and the read
selector toggles. Whether the SH-2 $4006 EMPTY/FULL bits report this
FIFO at all is [U-0200](../../unknowns/U-0200-x32-sh2-dreq-status-bits.md);
where implementations do report it, A uses word granularity, J block
granularity and HDL an eight-word occupancy count. Do not build
software-visible behaviour on them until that is settled.
Use channel 0 external rising-edge request, fixed source $20004012, 16-bit dual-address
transfers, incrementing destination for a linear copy and a programmed DMAC
word count; the interface does not use DACK. The request concerns the shared
FIFO; designate one receiving DMAC. SP1 describes producer completion
independently of consumer completion: on the last accepted MD word, clear
68S and ignore further MD pushes, while continuing DREQ0 until the queued
words drain. Signal consumer completion explicitly through COMM if required.
(R4 pp. 23–24, 32–33, 67, 85–86; SP1 §2, `official`.)

A FIFO write while 68S=0 is ignored (SP1 §2 `official`; P memory.c:382–385
reports it "tested"). Writing 68S=0 during a transfer forces DREQ0 low and invalidates the producer
position according to SP1. At reset the software initialization can use this
force-clear path before arming both sides again. The phase and pulse width
of DREQ0, behavior of two active receivers, a CPU pop from an empty block,
and recovery after mid-block abort are [U-0056](../../unknowns/U-0056-x32-dreq-fifo-dmac-failure-conditions.md)
and [U-0203](../../unknowns/U-0203-x32-dreq-count-edge-abort.md), `unknown`. [SpritesMind t=3206](https://gendev.spritesmind.net/forum/viewtopic.php?t=3206)
reports missed requests and a launch-delay workaround (11 NOPs in two
emulators, `single-source` for emulator behavior). That delay is no hardware
constant. The Desk's CD boot section reports an earlier ares build stalling
and a later master build successfully transferring the same class of
payload. Preserve that distinction when choosing differential oracles.

### Interrupt encoder and reset

The ASIC feeds each SH-2 its own encoded external interrupt level. Use the
highest asserted level on that CPU. The SH-2 handles eligibility against SR.I
and autovector selection. There is no reciprocal SH-2-to-MD CMD line. The four local enables gate request generation
independently; H Count and HEN are shared. The vector numbers below assume
SH-2 autovector mode. See [U-0031](../../unknowns/U-0031-sh2-32x-external-vector-mode.md)
for external vector mode and [U-0032](../../unknowns/U-0032-sh2-vector-mixup-double-acknowledge.md)
for Sega's warning about vector mixups and repeated acknowledgements. R4
recommends leaving at least two SH-2 clocks after clearing an external
interrupt before RTE. (R4 pp. 28–31, 62, 69–71, 87 and TB #27,
`official`; exact mixup mechanism `unknown`.)

| Source | Level / vector (decimal) | Request and acknowledge | Evidence |
|---|---|---|---|
| VRES | 14 / 71 | MD reset button drives a request to both SH-2s. No ASIC enable bit. Each clears its own at $4014. | R4 pp. 29, 71, 87 `official` |
| V | 12 / 70 | VBlank edge to both, local V enable. Clear at $4016. Masking/expiry details below. | R4 pp. 28–31, 71 `official` |
| H | 10 / 69 | Eligible HBlank with counter terminal count, local H enable. Clear at $4018. Subsequent H occurrences within VBlank require HEN. | R4 pp. 28–31, 71 `official` |
| CMD | 8 / 68 | 68000 request independently for either SH-2. A masked CMD is hidden but retains its pending request; enabling exposes it again. Clear at $401A on that CPU. | R4 pp. 22, 29–31, 71 `official` |
| PWM | 6 / 67 | PWM timer interval elapsed, both SH-2s with local enables. Clear at $401C. | R4 pp. 28–31, 34, 71 `official` |

For H Count, reload the running counter after a qualifying HBlank ends
when a write is pending. At each qualifying HBlank start, a zero counter
requests HINT and reloads the interval for the next count, otherwise
decrement. H Count=0 requests every qualifying line. With HEN=0 the
counter survives VBlank without ticking or taking a delayed write in that
interval. Thus writing 2 during eligible line 5 HBlank produces the next
request at line 8. The "pending write reloads at HBlank end" rule is this
spec's reading of R4's two examples, not a printed rule. Implementations
agree on those examples but not on a write that lands mid-count: A
restarts its running count at the write (io-internal.cpp:199–205), HDL
compares a free-running line count against the live register (IF.sv:636–642)
and J defers the write. The console report places the last HINT of a frame
shortly before VINT, with VINT observed at MD HV $E0E8–$E0F1 by a handler
probe. Whether the HBlank that precedes active line 0 is eligible, and so
whether interval zero with HEN=0 yields 224 or 225 requests per 224-line
frame, is not established. The precise timing
comes from the edges, so perform masks and clears per CPU at their actual
bus effect times. (R4 p. 31 for the reload examples, `official`;
[jgenesis #686](https://github.com/jsgroth/jgenesis/issues/686) for the
last-HINT-before-VINT order and the VINT HV values, `hw-measured`; mid-count
writes, per-frame count and simultaneous edges
[U-0202](../../unknowns/U-0202-x32-irq-latch-hint-counter.md) `unknown`.)

**Hot reset.** Distinguish the MD reset button, the RES control line and
power cycling. A normal MD button reset with ADEN/RES still set restarts
the MD at its reset path and raises VRES on the SH-2s. Application handlers
can restart from RAM, clear VRES, and coordinate with the MD. Sega's
recognition sample checks ADEN and RES to decide whether to repeat setup
or take the hot path. It does not require clearing all 32X memory on a
button reset. Keep SH-2 cartridge access out of the 128 MD CPU clock
window after VRES (about 16.7 µs NTSC or 16.8 µs PAL by R4 clocks, roughly
16 µs in Attachment 3). Sega reports undefined cartridge data there and
recommends synchronizing with the MD before resuming. For RV=1 cartridge
software, TI Attachment 1 describes an RV-aware VRES handler and a board
revision that routes the master's watchdog output to system reset. Early
development boards lack that correction. CD-based games are exempt from
that RV=1 VRES software workaround under TB #33. Full reset-domain and
retention mapping is [U-0205](../../unknowns/U-0205-x32-reset-domain-retention.md) and
[U-0044](../../unknowns/U-0044-sh2-manual-reset-on-32x-board.md).
(R4 pp. 21, 29, 83–87, TI item 6 and A1, TB #29 and #33,
[Hardware Manual Attachment 3 p. 1](https://drive.google.com/file/d/15wMIdEWFCpZTG4u7sNWNzL8lR687qZOx/view),
`official`; exact per-board retention `unknown`.)

### VDP, framebuffer and composition

MD / SH-2 addresses below are absolute. FM gates the VDP registers, both
framebuffer aliases and CRAM. When the other side owns the interface,
R4's mapping rules specify undefined reads and ignored writes. R4 states that an FM
write changes access authorization immediately. The cartridge profile
applies the hand-over at the next contract B boundary
([rule B/3](#changes-to-the-sh-visible-video-device-rule-b3)). Before SH-2 software
returns ownership to the MD, drain outstanding framebuffer writes via
a read of framebuffer, VDP registers or CRAM, or a VDP register/CRAM
write. SP1 warns that switching before the write queue drains can
disrupt the pending transaction and lock both sides. (R4 pp. 16, 18,
21, 28, SP1 §3, `official`; see FM divergence for R4's software
coordination wording.)

| MD | SH-2 cache-through | Register, access and defined fields | Evidence |
|---|---|---|---|
| $A15180 | $20004100 | Bitmap mode B/W. 15 region read-only (0 PAL, 1 NTSC), 7 PRI, 6 240-line select (PAL only), 1:0 mode (0 blank, 1 packed, 2 direct, 3 RLE). PRI, height select and mode initialize to 0. Change height during VBlank per the documented PAL setup constraint. R4 warns of abnormal behavior if 240 is set on NTSC. | R4 pp. 36, 40, 56 `official` |
| $A15182 | $20004102 | Shift B/W, bit 0 SFT, one dot left when enabled. Rendering uses the line-latched setting. | R4 pp. 38, 41, 51 and TB #14 `official` |
| $A15184 | $20004104 | Autofill length B/W, bits 7:0. See length convention below. | R4 pp. 38, 53 and R8 p. 36 `official` |
| $A15186 | $20004106 | Autofill start W, read/write 16-bit word address (framebuffer byte address bits 16:1). Page-local low-byte increment. | R4 pp. 38, 53 `official` |
| $A15188 | $20004108 | Autofill data W, read/write word, write starts the operation. | R4 pp. 38, 53 `official` |
| $A1518A | $2000410A | Frame control B/W. Read 15 VBLK, 14 HBLK, 13 PEN (1 palette permitted), 1 FEN (1 framebuffer busy), 0 FS (active display page). Write FS to request page; effect described below. R4 marks FEN/FS together as R/W but defines no software FEN command. | R4 pp. 37, 42–43, 53, 56 `official`; software FEN write [U-0050](../../unknowns/U-0050-x32-framebuffer-access-fen-pen.md) `unknown` |
| $A15200–$A153FF | $20004200–$200043FF | Shared palette W. Entry i uses base + 2i. Format bit 15 through, 14:10 blue, 9:5 green, 4:0 red. CRAM persists across page swaps. | R4 pp. 41–44 `official` |

DRAM0 and DRAM1 each hold 65,536 16-bit words. FS=0 initially displays
DRAM0 and maps DRAM1 for drawing. CPU access always addresses the draw
page. When a swap commits, both roles change together. A request during
active display waits until VBlank. A write in VBlank or while the 32X is
blank is permitted to switch without waiting for the next frame. Read FS
as the active page even when another is requested. Writing the same FS
again requests that page again. It does not toggle. Exact commit timing
inside blank and queued-beat behavior across swaps remain open.
(R4 pp. 37, 41–43, `official`; exact commit [U-0055](../../unknowns/U-0055-x32-vdp-internals-framebuffer-timing.md)
`unknown`.)

A normal word write replaces both bytes including zeros. A normal byte
write of zero is suppressed. For an overwrite word write, test the
two lanes independently and preserve the old value wherever the new
byte is zero. Overwrite byte writes also suppress zero. The two windows
read the same draw-page contents in A and J (A bus-external.cpp:10–13,
bus-internal.cpp:24–28; J api.rs:365–376 and vdp.rs:564–621,
`consensus` for mirrored reads; R4 pp. 41, 45, `official` for writes).

**Scanout.** The first 256 words in each page are the line table. For a
visible row y, take the unsigned 16-bit word at index y in the display page
as the start word address in that page. A 32X nonblank line emits 320
pixels. At 224 or 240 active rows, line entries beyond the active height
are unused. A 320-word direct-color line consumes enough RAM that only
204 independent rows fit alongside the table. Software can reuse row
pointers. Streaming across word $FFFF wraps in both emulators. R4 warns
against crossing the end of the page and describes overwrite-window data
there. The physical boundary behavior remains in U-0055. A also decodes framebuffer mirrors across the broader CS2 range, including the alias at $24040000 discussed in the [32XDK video notes](https://github.com/viciious/32XDK/wiki/Video). The full physical extent and ownership behavior of those aliases are U-0201. (R4 pp. 40,
46–52, `official`; A vdp.cpp:40–66 and J vdp.rs:410–497
`consensus` for wrapped scanout in those models; A bus-internal.cpp:24–28,43–61 `single-source` for full CS2 alias extent.)

| Mode | Interpret scan data | Evidence |
|---|---|---|
| Blank | Suppress 32X output and preserve MD video. | R4 pp. 36, 40, 48 `official` |
| Packed | Two 8-bit CRAM indices per word, high byte first. With SFT=1 start at the low byte of the first word and take the next 320 pixels. SFT is ineffective when the line table entry's low byte is $FF. | R4 pp. 50–51, TB #14 `official`; J vdp.rs:499–503 also reports hardware verification |
| Direct | One BGR555-plus-through word per pixel. CRAM is bypassed. SFT effects outside packed mode are disputed below. | R4 pp. 44, 49, 51 `official` |
| RLE | Each word is high-byte run field and low-byte CRAM index. Emit run field + 1 pixels, including a one-pixel run for zero, and clip the last run at x=320. | R4 Fig. 3.13 (PDF 52), including the high-byte length-minus-one label, `official` |

**Timing.** Use the MD master clock M and the SH-2 clock S. R4 p. 54
gives M=53.693175 MHz NTSC and 53.203424 MHz PAL, MD CPU=M/7 and
S=3M/7 (about 23.01136 and 22.80147 MHz). R4 Figs. 3.15–3.17 describe
the nominal H40 scanline as 3420 M clocks, with 2560 active and 860
blank. Use the clock values printed in the timing figures, as the blank
includes unequal dot periods. They place VBlank assertion 224 M clocks
after HBlank begins on the transition line (marked 27 dots), and the
XHDISP offset at 24 M clocks. PEN opens 24 M clocks after HBlank starts
in palette-driven modes. The mode, PRI and SFT latch is 668 M clocks
after HBlank starts, 192 M clocks before it ends. A write reaching the
latch before that point affects the upcoming line. R4 Fig. 3.17 labels
this point "76 dot (668 Mck)"; the dot count and the printed M clocks
do not convert at a flat 8 M clocks per dot (76 × 8 = 608), because
dots in blank do not all have the same period (R4 Fig. 3.15: blank
100 dot = 860 M clocks, display 320 dot = 2560 M clocks). The printed
668 M clocks is the `official` nominal here. jgenesis instead latches
608 M clocks after its HBlank start (see Divergences), so a write
landing between 608 and 668 M clocks after HBlank start is assigned
to different lines by the two readings; which is right on hardware is
[U-0270](../../unknowns/U-0270-x32-vdp-register-latch-point.md) `unknown`. R4 specifies 40 S
clocks of FEN during VDP-side DRAM refresh, during which DRAM can still
be accessed. The printed field ranges correspond to 224+38 NTSC,
224+89 PAL V28, or 240+73 PAL V30 lines. (R4 pp. 54–56,
`official`; exact MD-relative phase, same-edge behavior and observed
IRQ latency in [U-0055](../../unknowns/U-0055-x32-vdp-internals-framebuffer-timing.md)
and [U-0202](../../unknowns/U-0202-x32-irq-latch-hint-counter.md), `unknown`.)

**PEN and FEN.** In packed/RLE, CRAM is normally available during
HBlank and VBlank after PEN opens. R4 states that a palette transaction
issued at PEN=0 waits until authorized, and cautions against access in
the last 1 µs before PEN falls because data may be unreliable. In
direct and blank modes there is no palette fetch conflict. Apply
ownership before considering this availability. FEN from autofill
requires software to wait before SH-2 framebuffer access. Refresh FEN
still permits access. Access attempts during an active fill, pending
page flip, or the PEN closing edge need hardware validation.
(R4 pp. 37, 44, 53, 56, 85, `official`; [U-0050](../../unknowns/U-0050-x32-framebuffer-access-fen-pen.md)
and [U-0055](../../unknowns/U-0055-x32-vdp-internals-framebuffer-timing.md)
`unknown`.)

**Autofill.** DATA starts a fill on the CPU-side page. Each word receives
the full DATA value, including zero. Increment only the low byte of the
word address (256 words / 512 bytes per page). Use an encoded length
of word count minus one, so $00 is one word and $FF is 256.
For example, writing $0F at start $20FE writes 16 words through
$200D and leaves $200E. Sega's documents contradict each other here:
R4's register text says "word length (0–255)", R8's register text
(p. 36) says "word length − 1 (0–255)", and the Fig. 3.14 worked example,
unchanged in both revisions (R4 p. 53, R8 p. 51), programs $10 and shows
16 words with the address ending at $200E. The minus-one encoding is
adopted because A, J, P and HDL all implement it and R8's register text
agrees; the official example does not support it.
R4 and R8 give a budget of 7 + 3 × length cycles, with "length" undefined
between the two encodings. Interpret the cycle
unit as S provisionally, as A and J do. For 1 and 256 words this
yields 10 and 775 S clocks, roughly 0.435 and 33.68 µs NTSC.
The exact units, individual word effect times, re-trigger and
fill/swap interactions remain
[U-0055](../../unknowns/U-0055-x32-vdp-internals-framebuffer-timing.md).
Keep the fill busy state separate from periodic refresh.
(R4 pp. 38, 53 and R8 pp. 36, 51, Fig. 3.14
`official` but mutually inconsistent on the encoding; A vdp.cpp:86–93,
J vdp/registers.rs:153–185 and vdp.rs:716–739, P memory.c:721–736 and
HDL VDP.sv:141–151,195–204 for count minus one, `consensus`; A and J for
the cycle-unit interpretation, `consensus`.)

**Signal path.** The [independent video mux spec](video-mux.md) defines the
source flags, pixel selection and per-mode tests. In the active aperture, pass
MD for bitmap blank. Otherwise pass 32X if MD signals transparency or PRI
differs from through (R4 Figs. 3.3, 3.9 and SM IC6/IC12, `official`).
Register 7 can select a backdrop whose colour code is nonzero. Its YS
qualification is [U-0333](../../unknowns/U-0333-x32-md-transparency-signal.md).
Timing at the switch and H32 alignment remain in
[U-0051](../../unknowns/U-0051-x32-pixel-switch-delay-h32-mixing.md).

### PWM

Output reconstruction is specified separately in [PWM output reconstruction](pwm.md).
It adopts the owner-selected ares baseline for signed sample conversion, DC
removal, resampling and stream gain; the provisional rectangular-pin audio
projection is superseded. The unsigned pulse-count description below remains
the official register interpretation, with its audio-model divergence recorded
in that contract.

The adapter exposes two pulse generators with independent sample FIFOs
and a common period. The outputs are integrated and mixed into the audio
path. The integration/filter gain depends on the board. TI item 20
describes a resistor revision to change the PWM/FM level balance.
(R4 pp. 13, 57–59, TI item 20, SM, `official`.)

| MD / SH-2 | Register | Defined behavior | Evidence |
|---|---|---|---|
| $A15130 / $20004030 | Control B/W | Bits 11:8 TM timer divisor (0 means 16). Bit 7 RTP enables channel-1 DMA request. TM and RTP are writable from SH-2 only. Bits 3:2 RMD, 1:0 LMD select output routing. For either output 0 disables, 1 selects own sample FIFO, 2 selects opposite sample FIFO, 3 is prohibited. Routing both outputs to the same FIFO is prohibited. | R4 pp. 26, 34, 58 `official` |
| $A15132 / $20004032 | Cycle B/W | Bits 11:0 raw cycle C. Period P = (C − 1) modulo 4096, in SH-2 clock periods. C=0 gives 4095 clocks and C=1 stops operation. Example C=1047 yields about 22.0 kHz NTSC and 21.8 kHz PAL. | R4 pp. 54, 58–59 `official` (period example derived from clocks) |
| $A15134 / $20004034 | Left pulse | Read bit 15 FULL and 14 EMPTY for left FIFO. Write bits 11:0 for one sample. Unwritten read fields are undefined. | R4 pp. 27, 34, 59 `official` |
| $A15136 / $20004036 | Right pulse | Same as left for right FIFO. | R4 pp. 27, 34, 59 `official` |
| $A15138 / $20004038 | Mono pulse | Push the same sample to both FIFOs. Bits 15:14 are status, but hardware reduction with unequal occupancy is [U-0204](../../unknowns/U-0204-x32-pwm-mono-status-byte-latch.md). A and J implement FULL as either FIFO full and EMPTY as both empty; HDL instead treats mono as a mode that drives both outputs from the right FIFO and returns the right FIFO's status here (IF.sv:446–448,698–699). | R4 pp. 27, 34 `official` for "same value to both"; reduction and mechanism `unknown` (A io-internal.cpp:108–112 and J pwm.rs:320–326 agree with each other, HDL differs) |

The two FIFOs each hold three samples, excluding the active pulse width.
On a sampling boundary consume one from each nonempty queue, and retain
the prior width for an empty queue. Both queues advance even when only
one output is enabled. With both disabled there is no period count or
queue drain. A push at full discards the oldest queued sample. After
reset both FIFOs are empty, the held width is zero and RTP is off.
For in-range sample W, the nominal count is W−1 S clocks. R4 calls zero
the maximum positive setting (4095 clocks in the 12-bit width domain).
The physical comparator's output when that count exceeds P, including
W=0 with a shortened cycle, is
[U-0054](../../unknowns/U-0054-x32-pwm-exact-timing.md).
(R4 pp. 26–27, 57–59, `official`; above-period waveform `unknown`.)

Every TM periods, or 16 when TM=0, the timer produces a PWM interrupt
event and requests SH-2 DMAC channel 1 when RTP=1. The interrupt mask
and clear register are local to each CPU. Sega describes a fixed PWM
destination in $4034–$4038, with the choice of source and transfer count
left to software. R4 p. 86 gives two channel-1 control patterns, word
(TS=01) and longword (TS=10); a longword transfer reaches the 16-bit
port as two word writes, consistent with [SH7604](sh7604.md) DREQ1. TI item 19 supersedes the R4 access
table for pulse writes: use words on SH-2, while MD byte writes are
documented in high-then-low order. The later ares byte-write model
latches the high nibble, committing only on a low-byte write even from
SH-2. Control and cycle accept byte writes on both sides. Timer phase
after a rewrite, DREQ1 request duration and receiver arbitration, and
out-of-range routing/waveform remain in U-0054.
(R4 pp. 34, 58–59, 86 and TI item 19, `official`; A
io-external.cpp:277–322, io-internal.cpp:246–294 `single-source` for
the byte-latch model.)

### Bus timing and contention

The following are nominal target costs before contention. “Waits”
are in clocks of the requesting CPU. For targets with additive waits,
add 2 S clocks for SH-2 or 4 MD CPU clocks for 68000. These totals
follow Deep dive §7.2;
use the separately specified SDRAM transfer totals directly. Per-beat
grant and sample points are still unmeasured. (R4 pp. 77–78 and R8 §4.4, `official`; additive conversion from
Deep dive §7.1.)

| Access | SH-2 | 68000 |
|---|---|---|
| Cartridge ROM read | 6–15 waits, 8–17 S total | 0–5 waits, 4–9 MD CPU clocks total |
| Framebuffer read | 5–12 waits, 7–14 S total | 2–4 waits, 6–8 MD CPU clocks total |
| Framebuffer write | 3 S if space in four-word queue, 5 S on sustained/full queue access | 0 waits, 4 MD CPU clocks nominal |
| Palette read/write | 5 waits minimum, 7 S total minimum; waits can stretch up to about 64 µs when scanout owns CRAM | 2 waits minimum read or 3 minimum write, 6 or 7 MD CPU clocks respectively; up to about 64 µs wait |
| VDP register | 5 waits, 7 S total | Read 2 waits, write 0 (6 or 4 MD CPU clocks total) |
| System register | 1 wait, 3 S total | 0 waits, 4 MD CPU clocks total |
| Boot ROM read | 1 wait, 3 S total | No SH-2 boot ROM mapping |
| SDRAM read | 12 S for fixed eight-word burst (16 bytes), including a single cache-through word read whose extra data is discarded | No direct mapping |
| SDRAM write | 2 S per 16-bit word, no burst | No direct mapping |

For sustained framebuffer writes, an idle gap can shorten the next
access by the intervening clocks, down to the 3 S minimum. The two
SH-2s share the external bus. The wired master has default
ownership and grants the slave on request. Internal cache hits do not
compete for external SDRAM, while fills, uncached reads and
write-through stores do. The MD and SH-2 cartridge paths contend on
ROM: an earlier transaction completes before the later one, with SH-2
priority on simultaneous requests. RV can block a new external SH-2
cartridge access independent of normal arbitration. The MD cannot
contend for SDRAM directly. Its framebuffer activity is arbitrated
through FM ownership, with the SH-2 buffered path and the VDP's own
refresh/fill adding separate dependencies. After SH-2 framebuffer
writes, a read or unbuffered VDP access waits for outstanding written
words. TB #32 also documents that internal SH-2 I/O waits if the
other bus master owns the shared bus or DMA holds it. This affects
FRT-based timing probes. Use separate state for bus grant, data
effect, queue drain and IRQ events. (R4 pp. 11, 16, 18, 62, 67–78,
SP1 §3 and [TB #32](https://drive.google.com/file/d/1TtRFAttlplnrRoDB588VDlQpfzhbx02I/view),
`official`; order within a physical burst [U-0037](../../unknowns/U-0037-sh2-sdram-miss-first-address.md),
grant costs [U-0043](../../unknowns/U-0043-sh2-bus-sharing-handover-cost.md),
[U-0049](../../unknowns/U-0049-x32-bus-contention-exact-cycles.md)
and reset during grants [U-0123](../../unknowns/U-0123-all-reset-between-grant-and-effect.md)
`unknown`.)

The development serial peer profile (epoch 26) models one shared SDRAM
backing store. A direct load or store completes in its existing CPU or
DMAC phase, with zero extra target waits. This changes single-SH bandwidth
even with the other SH idle. A cache miss captures one aligned line and
charges 12 SH clocks once. Each SH keeps its own cache, including across
peer writes, DMA and handoffs. TAS retains its lock through writeback.
The cartridge, COMM, video and DMA FIFO paths keep their board arbitration.
These are model choices. Peer contract
and [TAS hardware question](../../unknowns/U-0599-32x-sh-pair-tas-bus-lock.md).

Independent timing observations are limited. [SpritesMind t=3229](https://gendev.spritesmind.net/forum/viewtopic.php?t=3229)
and [t=3230](https://gendev.spritesmind.net/forum/viewtopic.php?t=3230)
report FRT-timed SH-2 instruction and memory loops on PAL hardware
(`hw-measured` for those workloads). These end-to-end measurements
combine pipeline and bus effects. The Desk’s MAME 0.287 framebuffer
measurements are emulator workloads at their respective probe
resolution (`single-source`). No source provides the complete
parallel contention matrix in U-0049.

### Mega CD composition

The 32X remains the display adapter when a Mega CD is present. The
Mega CD moves or transforms data into memory. MD VDP still supplies
the base RGB/sync/backdrop, and the 32X VDP still displays its own two
framebuffers with the same FM and priority rules. There is no direct
Mega CD video plane in the mixer and the Sub CPU has no 32X
SDRAM aperture. A CD workload can stage in Word RAM, hand it to the
Main CPU, then use Main CPU writes to the 32X draw page or DREQ0 to
SH-2 SDRAM. Sega specifically documents undefined data for
Word-RAM-to-VRAM capture DMA with CD. That warning must not be
generalized to CPU-fed DREQ0. (R4 pp. 10–18, 39–48, SM block
diagram and [TB #13](https://drive.google.com/file/d/1z8JABipS0ibNQlEle68WB0sg6emqkavF/view)
`official`; Desk “CD32X boot” for tested software paths
`single-source`.)

**Pure disc and Mode 1.** Pure-disc software boots on the Mega CD
side with an empty 32X slot and reaches the 32X hardware via the Main
CPU. On the documented Desk boot path, CART reads 1 and the Main
CPU enables the adapter and prepares a six-longword parameter block
at MD draw-page byte offset $18 (SDRAM destination and byte length,
master and slave entry points, master and slave vector bases).
The payload begins at offset $38. Main publishes `_CD_` in COMM0.
The existence of the no-cartridge `_CD_` branch in both boot flows is
`official` (R4 Figs. 5.2–5.3, pp. 81–82); the block layout and offsets
are not printed there.
The master claims FM and copies from the draw page to SDRAM. The
ready handshake is `M_OK` / `S_OK` as above. The Desk reports a
$1FFE0-byte size-check limit from firmware analysis. Independently,
a payload starting at $38 can fit only $1FFC8 contiguous bytes
before the 128 KiB page ends. Side effects above this physical fit
limit are unverified. Mode 1 starts from a cartridge and can
use Mega CD for storage/audio while retaining the cartridge boot
path. Neither path requires a firmware implementation in this
system spec. (Desk “CD32X boot” and “Cartridge + CD in one product”,
including the boot probes and [SpritesMind t=1279](https://gendev.spritesmind.net/forum/viewtopic.php?t=1279),
`single-source` for exact handoff and size check.)

**CD control panel and backup RAM.** Set RV before invoking the
CD boot ROM backup cartridge routine or returning to the CD
control panel with ADEN enabled, as specified by Sega. A ROM-cart
VRES workaround for RV=1 is unnecessary for CD-based software.
Region/BIOS acceptance, alternative adapter/cartridge IDs, and
the exact composed map with a backup cart are
[U-0058](../../unknowns/U-0058-x32cd-combined-interaction-regional-boot.md).
([TB #33](https://drive.google.com/file/d/1QCZoLXwDU6gc0bS8I5OptI2UOu_ceLux/view)
`official`; remaining combined behavior `unknown`.)

### Initial state and state to preserve

The R4-documented initial settings are host decode, VDP ownership MD,
BK=0, RV=0, CM=0, H Count/HEN and local interrupt enables zero,
bitmap mode blank, PRI=0, V28 and display page 0. The PWM FIFOs
start empty with held width zero and RTP disabled. The initialization
sequence explicitly clears registers/memory that software needs
initialized. Power-on contents of SDRAM, framebuffer, CRAM and COMM,
reserved bits, the unprogrammed DREQ count, REN/RES sampling details,
and persistence across reset types need a board-specific capture.
(R4 pp. 15, 21–29, 36–37, 59 and initialization example,
`official` for documented values; [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md)
and [U-0205](../../unknowns/U-0205-x32-reset-domain-retention.md) `unknown` for the rest.)

A restorable model needs the FM owner, RV and the bus transactions
they can block, each local IRQ's mask and pending state, the H Count
reload state, both draw pages and active/requested FS, line-latched
VDP settings, palette, refresh and autofill progress, framebuffer
write queue contents, both DREQ buffers and cursors, and both PWM
queues, held widths, timer and DMA request phase. This is a model
requirement derived from the stateful behavior above, including for
save/load during VBlank or in the middle of a transfer.

## Divergences

| Area | Sources and confidence | Resolution boundary |
|---|---|---|
| RV SH-2 read completion | R4 pp. 16, 18 specifies a wait for RV=0. R8 p. 14 and its DREQ Control text also warn of undefined returned data without specifying the read edge (`official`). A bus-internal.cpp:12–21 waits and then reads normally; J bus.rs:389–422 tracks a stalled cartridge read (`single-source` for each model). | Hold the external cycle while RV=1. Exact data for a read initiated under RV=1 is in U-0049. |
| RV=1 native ROM holes | TB #12 (`official`) identifies $1070–$1073, $2070–$2073 and $3070–$3073. [jgenesis #556](https://github.com/jsgroth/jgenesis/issues/556) reports word reads resembling the prefetched instruction and varying longword results. An MD VDP DMA checksum over one hole passes the reporter's hardware Mars Check (`hw-measured` reports). J api.rs:306–332 models native ROM generally with no such holes (`single-source`). | CPU reads exhibit the anomaly and one hardware VDP DMA probe succeeds. Exact driver and byte/long behavior are [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md). |
| DREQ0 | SP1 §2 specifies two four-word blocks and clears 68S on producer completion (`official`). A io-external.cpp:208–260 decrements on accepted write and uses a simplified queue. J registers.rs:97–148, 486–512 models two blocks but decrements on SH-2 pop and clears 68S on consumer completion. HDL IF.sv:338–350 and P memory.c:382–395 decrement on the accepted MD write like A; P's comment reports that this was tested with the SH-2s and DMAC inactive (`single-source` hardware report). Producer-side decrement is therefore `consensus` (A, P, HDL); J alone differs. | Adopt SP1 block and completion semantics and the producer-side count. The exact read edge and abort cases are [U-0203](../../unknowns/U-0203-x32-dreq-count-edge-abort.md). |
| DREQ metadata and TV | R4 pp. 23–25, 32 lists SH-2 source and destination as R/W and both low bits fixed. R8 p. 30 changes the SH-2 side to "Read Only" (`official`, later revision). A io-internal.cpp:170–246 and J registers.rs:306–342 omit writes from SH-2, agreeing with R8. Both permit a destination bit 0 through MD writes (A io-external.cpp:227–243, J registers.rs:470–484, `single-source` each). J registers.rs:284–301 accepts an extra TV bit 8. A io-external.cpp:264–269 implements only CM. | Use metadata for software handoff. Undocumented write and readback masks [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md). |
| IRQ retention and H timing | R4 p. 31 says an enabled V/H/PWM already pending remains when masked, while CMD is hidden until enabled again (`official`). A m32x.cpp:68–92 expires H at the blank edge and V at VBlank end. J registers.rs:58–92, 208–230 expires V at VBlank end and reports that clear V while masked has no effect on hardware (timing/board unspecified in the source comment). J and HDL IF.sv:636–649 latch H, PWM (J) and V (HDL) only if the source is enabled when it occurs. The emulators are each `single-source` for their full logic. | Latch/mask/expire interactions [U-0202](../../unknowns/U-0202-x32-irq-latch-hint-counter.md). |
| Raster phase and VDP register latch | R4 Fig. 3.15 places VBlank at HBlank + 224 M clocks. J vdp.rs:28–44 uses +176 M clocks as a timing adjustment. [jgenesis #686](https://github.com/jsgroth/jgenesis/issues/686) reports observed MD HV values mostly $E0E8–$E0F1 when sampled by a VINT probe and the last HINT just before VINT (`hw-measured`). **Register latch:** R4 Fig. 3.17 (p. 56) gives "76 dot (668 Mck)" after HBlank start, i.e. 192 M clocks before HBlank ends (blank = 860 M clocks, Fig. 3.15) (`official`). J@c00da91 `vdp.rs:36-38` carries the same "76 dots after HBlank begins" count but computes it at a flat 8 M clocks per dot, latching 608 M clocks after its HBlank start and 252 M clocks before its HBlank end (`single-source`). The two agree on the dot count and disagree by 60 M clocks (≈1.12 µs NTSC at 53.693175 MHz; ≈25.7 SH-2 clocks) because R4's blank dots are not uniformly 8 M clocks (76 × 8 = 608 ≠ 668; Fig. 3.15 blank averages 8.6 M clocks per dot). A m32x.cpp:75–82 latches mode at HBlank end (860 M clocks after HBlank start), a third point; R4 p. 41's prose ("read … when a horizontal return line is complete") reads closer to A. | Treat the console HV values as handler observations, including latency. Use the printed 668 M clocks as the nominal latch pending edge capture; a register write between 608 and 668 M clocks after HBlank start cannot be assigned to a line from current evidence. Unresolved: [U-0270](../../unknowns/U-0270-x32-vdp-register-latch-point.md). |
| FEN/PEN and FM | R4 pp. 16, 18 defines denied FM reads/writes, while pp. 74–75 use “wait” language in describing software handoff (`official`). A bus-internal.cpp:24–28,43–62 rejects accesses during framebuffer busy and vdp.cpp:105–112 gates fill and pending swap but leaves refresh incomplete. J vdp.rs:627–660,698–739 simulates a write-queue delay, asserts refresh FEN and commits fill contents atomically before its busy timer expires (each `single-source`). P memory.c:664–673 reports FEN pulsing at MD H counter $80–$F0 on hardware (`single-source`). PEN readback in direct and blank modes differs: A reports PEN=1 whenever palette access is free, J reports VBLK or HBLK regardless of mode (vdp.rs:698–712); R4 p. 37 states access is free in those modes but not what PEN reads. | Separate FM denial, queue wait, refresh FEN and autofill FEN. Access collisions in U-0050 and U-0055. |
| Autofill length | R4 p. 38 text defines the field as count; R8 p. 36 text as count minus one. The Fig. 3.14 example is identical in R4 p. 53 and R8 p. 51 and programs $10 for 16 words, so it supports count and contradicts R8's own text (`official`, inconsistent). A, J, P and HDL all fill length+1 words (`consensus`). The Desk MAME probe observed completion before its first read at the 16-FRT-unit measurement floor (`single-source`). | Use count minus one. Verify $00, $01, $10 and $FF on hardware, including final address and each timing bound in U-0055. |
| Shift and H32 | Sega's SFT narrative only explains packed mode, and TB #14 states the $FF exception (`official`). A vdp.cpp:40–66 shifts packed only and lacks the $FF exception in this path. J vdp.rs:410–503 shifts in all three modes and applies the exception. J vdp.rs:62 uses an expanded-raster H32 offset of 13 units; the corresponding ares correction is described as 2.6 H32 or 3.25 H40 pixels ([ares #2362](https://github.com/ares-emulator/ares/pull/2362)). The core render rules are each `single-source` where they differ. | Test SFT in direct/RLE on hardware and retain H32/encoder delay in U-0051. |
| PWM edges | R4 pp. 27, 59 states overflow drops oldest and empty repeats held width (`official`). A pwm.cpp:12–59 uses a signed converted sample with filtering/clipping, J pwm.rs:373–384 clamps unsigned in its audio model, and the Desk reports MAME remained audible with a stream that fell silent in ares (each `single-source`). A io-internal.cpp:246–294 also latches writes to control bit 4, absent in R4 and J; HDL uses a MONO control bit to route the right FIFO to both outputs. TI item 11 records a PWM bug in the 315-5780 interface chip of target 2.0 boards, so development-board recordings are weak evidence. | U-0054 and [U-0204](../../unknowns/U-0204-x32-pwm-mono-status-byte-latch.md). Probe duty at the PWM pin before the mixing filter. |
| Reset extent | TB #29 checks retained ADEN/RES and supports hot restart (`official`). J registers.rs:244–252 asserts VRES and clears ADEN in that entry point. A m32x.cpp:45–58 clears SDRAM, DREQ and COMM in its power/reset entry point, retaining a vector on reset (each `single-source`). P 32x.c:222 marks REN=1, RES=1 after reset as "verified", and J always reads REN=1 (`single-source` each). These entries may model different user reset actions. | [U-0205](../../unknowns/U-0205-x32-reset-domain-retention.md) requires reset-button and RES-line captures separately. |

## Unknowns filed

The draft proposed N1–N5. All five survived review and are filed below,
with two additions from review (U-0200, U-0206). Each file holds the
question, the evidence with confidence levels and the settling test.

| ID | Draft | Unresolved behaviour |
|---|---|---|
| [U-0200](../../unknowns/U-0200-x32-sh2-dreq-status-bits.md) | new | What SH-2 $4006 bits 15/14 report: frame-buffer write-cache status (Sega's label) or DREQ FIFO status (A, J, HDL), and at what granularity. |
| [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md) | N1 | Pre-enable apertures, boot-ROM holes, DREQ control bit 1, register read/write masks and illegal widths, standby write effect, RV-hole driven data for CPU vs VDP DMA, framebuffer CS2 alias extent. |
| [U-0202](../../unknowns/U-0202-x32-irq-latch-hint-counter.md) | N3 | Latch/mask/expiry per source, CMD readback and write-0 edge, H Count mid-count writes, HEN/VBlank edges and the per-frame HINT count. |
| [U-0203](../../unknowns/U-0203-x32-dreq-count-edge-abort.md) | N2 | Exact DREQ length decrement edge, readback during a partial block, zero-as-65,536 and recovery after a 68S abort. |
| [U-0204](../../unknowns/U-0204-x32-pwm-mono-status-byte-latch.md) | N4 | Mono register status reduction and mechanism, control bit 4, byte-write latch readback. |
| [U-0205](../../unknowns/U-0205-x32-reset-domain-retention.md) | N5 | What each reset (MD button/VRES, adapter RES, ADEN clear, watchdog correction, power-on) clears or retains, per interface ASIC. |
| [U-0206](../../unknowns/U-0206-x32-z80-writes-adapter-windows.md) | new | Mechanism and window of the documented Z80-write lock-up and the post-PSG phantom adapter access. |
| [U-0270](../../unknowns/U-0270-x32-vdp-register-latch-point.md) | R121 | Exact master-clock point of the 32X VDP register latch after HBlank start: R4's printed 668 M clocks vs jgenesis's 608 M clocks (both "76 dots"), with ares at HBlank end as a third point. |

## Cartridge adapter coverage

The fixture names below refer to the live S32x tests in
[x32_serial.rs](../../../crates/top-core/tests/support/x32_serial.rs), except
where another file is linked. “Pass” records agreement with the stated
fixture expectation. The ledger tracks the separate hardware measurements.
Inspect emits adapter observations at their originating edge.
`top-run --32x IMAGE TICKS --strict` reports the first observed unknown
with its tick, initiating master, address and ledger number.

| Crossing | Evidence and confidence | Fixture and expected event | Result and open work |
|---|---|---|---|
| Cartridge arbitration and ready | R4 pp. 16, 74, 77–78, `official` priority and range. [U-0332](../../unknowns/U-0332-x32-cartridge-handover-edge.md) for the handover edge | `live_cart_open_ready_and_reload` grants the tied select to SH at 315, then the MD read completes at 462. `live_cart_later_dma_clock_preserves_ready_marker` delays the waiting DMA slot past ready, restores its marker and counts one sample of $1357. | Pass. The fixed eight-SH-clock minimum reports [U-0049](../../unknowns/U-0049-x32-bus-contention-exact-cycles.md). |
| RV native holes | TB #12, `official` holes. CPU/DMA comparison at $1070, `hw-measured` as cited under Address decoding | `live_cart_rv_hole_selects_dma_but_floats_for_cpu` reports the CPU read at $1070, then DMA samples $1357 and $2468. | Pass. CPU float is [U-0201](../../unknowns/U-0201-x32-system-decode-masks-holes.md). |
| MD cartridge refresh and CM | R4 p. 25, `official` CM output. [MD refresh](../../../crates/top-core/src/md/board.rs) and [U-0005](../../unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md) for native waits | `live_high_window_refresh_observes_cm_at_each_read` reads $880100 with CM clear and $9FFFFE with CM set. Each report names the high bus address and current CM output. | Pass. High-window wait timing is [U-0323](../../unknowns/U-0323-x32-high-window-refresh.md). |
| SH cartridge save | R8 §4.4, `official` ROM aperture. Save-lane reachability `unknown` | `live_sh_save_lane_marks_the_selected_beat` enables save on MD and releases a slave fetch at $22200000. Only selected save words report the attempt. | Pass. Persistence stays on MD. [U-0262](../../unknowns/U-0262-md-32x-side-save-access.md) |
| Z80 banked reads and hazardous writes | R4 Table 4.1 and TI item 15, `official` | `live_cart_z80_banked_read_uses_the_sound_initiator` samples the sentinel. `live_adapter_z80_hazards_and_pin_edges` writes to $880100 and $A15100. Each stops the 68000 work-RAM heartbeat and reports the originating grant once. | Pass. Lock-up mechanism [U-0206](../../unknowns/U-0206-x32-z80-writes-adapter-windows.md). |
| Z80 PSG access | TI item 22, `official` hazard, corruption window `unknown` | `live_adapter_z80_hazards_and_pin_edges` writes $7F11 with four distinct bank values. Only the two hazardous banks produce the post-PSG observation. | Pass. Register corruption and its probability remain [U-0206](../../unknowns/U-0206-x32-z80-writes-adapter-windows.md). |
| BUSREQ | [MD bus](../../../crates/top-core/src/md/board.rs), combined-board response `unknown` | `live_adapter_z80_hazards_and_pin_edges` observes BUSREQ assertion and release around sound RAM upload. | Pass. [U-0053](../../unknowns/U-0053-x32-z80-busreq-through-32x.md) |
| 68000 RESET instruction | [MD 68000](../md/m68000.md), adapter response `unknown` | `live_reset_instruction_emits_both_adapter_pin_edges` runs RESET in work RAM and observes pin assertion and release with no BUSREQ transition. | Pass. [U-0322](../../unknowns/U-0322-x32-m68k-reset-instruction-pin.md) |
| Adapter RES and pair hold | R4 p. 21 and TB #32, `official` | `live_cart_res_cancels_open_sh_select` withdraws an open SH select. [Pair fixture](../../../crates/top-core/src/x32/pair.rs) holds peer FRT I/O behind a cartridge grant. | Pass. Reset during a grant remains [U-0123](../../unknowns/U-0123-all-reset-between-grant-and-effect.md). |
| IRQ masks and clears | R4 pp. 28–31, 71, `official` levels and clear ports | `live_encoder_five_sources_and_local_clears` and `live_encoder_masks_and_command_readback` drive the MD request and SH register paths, including a pending V kept through its mask. `live_cmd_reaches_only_its_cpu_on_the_next_sh_clock` sets INTM alone with both CPUs asleep; `encoder_mask_register_lanes_and_shared_hen` checks the $4000 lanes and shared HEN; `live_encoder_clear_tied_with_arrival` reports a clear on its source's edge. The 4h live tests also drive level 6 from the PWM timer. `raster_drives_local_masks_and_shared_h_count` also checks the live raster source edges and the following SH sampling clocks. | Pass. Masked arrival and coincident effects remain [U-0202](../../unknowns/U-0202-x32-irq-latch-hint-counter.md). |
| 32X line decode, PRI and SFT | [Mux spec](video-mux.md), C4–C6 and C9 (`official`), C13 (`single-source` for direct/RLE SFT) | `shifted_native_rows_include_the_last_source_dot` checks all 320 pixels at ordinary and $xxFF pointers. `mixed_bands_publish_native_dots_across_cuts_and_reload` checks the same timestamped pixels, grants and bus effects across Play and observed execution. | Pass for native source capture. U-0335 covers direct/RLE SFT. The 4g-2b mux and host tap consume these native dots. |
| Pixel switch and host layer tap | [Mux spec](video-mux.md), C1–C4 (`official`), C13 (`single-source` for YS) | `mux_mixed_bands_match_exact_for_black_backdrops_single_source_u0333` crosses PRI and through over black at MD indices $10/$11 in packed, direct, RLE and blank bands. `host_field_exposes_both_sources_and_the_actual_mux_winners` checks source flags, select runs and tap-on/off composite equivalence on two fields. | Native composite dots match Play, Fast and single-step Exact. Register-7 YS is provisional under U-0333. Unsupported active raster phase remains U-0051. |
| FS exchange | R4 frame-buffer control and switching, PDF 37, 42–43 (`official`). In-blank exchange edge U-0055 | `active_fs_request_exchanges_both_page_roles_at_vblank` checks native sentinels. `fs_exchange_reports_outstanding_work_at_vblank_and_blank_latch` checks the non-strict observation for outstanding writes and fill at both swap edges. | Pass for the nominal edges. |
| Button VRES and master WDT | R4 pp. 83–87, Attachment 3, TI A1, `official` | `live_vres_marks_only_overlapping_cart_beats` compares the marked beats with grant/effect intervals. `live_vres_hazard_window_edges` places VRES on beat edges of a reference run to pin both ends of the interval. `live_master_wdt_board_wiring` arms the master through its WDT registers and checks MD reset on both profiles; `live_wdt_and_button_compose_md_reset` checks the button and WDTOVF compose. | Pass. Boot-ROM and SDRAM accesses stay outside the cartridge hazard. See [U-0320](../../unknowns/U-0320-x32-vres-straddling-rom-cycle.md) and [U-0205](../../unknowns/U-0205-x32-reset-domain-retention.md). |

## Test plan

Use the repository test ROM census
§§2.2, 2.6 and 4.1. Mars Check is a private-corpus reference only
(SHA-1 `7654c6d3cf2883c30df51cf38d723ab7902280c4`). The census found
no public comprehensive suite for these devices. Existing ROMs below
provide regression signals. New probes should print a self-checking
word/CRC result and retain a short timestamped trace for edge races.
Run on NTSC and PAL where relevant and record board revision,
clock domain, instruction path and baseline subtraction. Separate
hardware expectations from emulator-only comparison results.

| Behavior | Existing coverage | Self-measuring probe to add |
|---|---|---|
| Maps, enable/reset, ID, RV and cartridge banking | Mars Check and Marsdev examples, plus the console comparison in jgenesis reference 556. | Place distinct sentinels in each bank and around the first/last word of every window. Execute mapper changes from MD work RAM. Compare ROM offset equality, CPU versus VDP DMA reads at the RV holes, SH-2 stall/resume and cache hits. Repeat MD reset/RES cases with RV set and clear and timestamp first usable cartridge transfer. Covers U-0201/U-0205/U-0206. |
| System register masks, widths and COMM | Mars Check, Marsdev boot handshakes. | Log both views for walking-bit and byte-lane writes, negative FM accesses and ro/wo fields. For COMM synchronize opposite-port reads and writes using a separate flag, sweep the relative phase and capture old/new/torn values plus disjoint-byte cases. Covers U-0201 and U-0120/U-0124. |
| DREQ0 | Mars Check and Doom CD32X Fusion streaming regression. | Sequence numbered words with producer/consumer pauses at 0–9 writes and 0–8 reads. Log FULL, EMPTY, length, 68S, DREQ0 and destination checksum. Run aborted, overfilled, two-receiver, 65,536-word and stalled-producer variants on cartridge and pure CD. Covers U-0200/U-0203/U-0056. |
| IRQ and H Count | Mars Check, Sonic Robo Blast 32X raster tests and the VINT HV probe in jgenesis reference 686. | Emit a log per CPU of every acknowledge and current latch. Sweep H Count writes around both HBlank edges, HEN and VBlank, mask sources before and after arrival, and generate overlapping CMD/PWM/H/V/VRES. Compare source pins and handler timing. Covers U-0202 and U-0032. |
| VDP display, palette, shift and mixing | 240p Test Suite 32X, cross-check jgenesis reference 686 mixed-mode probe and the H32 probe cited in ares reference 2362. | Display a deterministic image with repeated line pointers, $FF and $FFFF boundary starts, all bitmap modes, smallest/longest RLE runs and direct/CRAM zero color. Step PRI, through and MD backdrop independently over both H modes. Compare output transitions and frame CRCs, plus RGB/sync timing for subpixel offset. Covers U-0051/U-0055. |
| Ownership, swap, refresh and autofill | Mars Check framebuffer tests and Desk MAME sentinel probe for comparison. | Fill each page with different sentinels. Timestamp writes at FEN/PEN and FS boundaries from both ports, read back both aliases, and verify page choice, suppress-zero behavior, changed word count and final low-byte wrap. Sweep FILL lengths and measure first and last visible word separately from busy. Covers U-0050/U-0055. |
| Shared bus costs | Public PAL loop experiments in SpritesMind t=3229 and t=3230, and the [32X memory benchmark](https://github.com/jsgroth/jgenesis/issues/493) reference. | Read/write byte, word and long at fixed offsets from code in cache. Capture address, grant and effect with each SH-2 alone, then both in phase/opposed, then MD ROM or framebuffer contention, adding refresh and fill separately. Include uncached reads and cache fills off line base. Covers U-0037/U-0043/U-0049. |
| PWM | Mars Check PWM coverage and Chilly Willy MOD playback. | Capture stereo pins, status and DREQ1 with TM=0/1/15, cycle=0/1/2/1047 and out-of-range width, one/both outputs disabled, FIFO under/overrun, unequal mono occupancy, and changes while DMA runs. Add simultaneous writes and master versus slave DMA. Covers U-0204/U-0054. |
| Combined CD path | Pure-disc tests reported in the Desk, Doom CD32X Fusion and official CD32X media by corpus hash when available. | Use synthetic data with a minimal pure-disc boot fixture and a separate Mode 1 cart fixture. Validate handoff CRC, Word RAM lease, both rendered layers, backup-cart control-panel return and independent DREQ progress. Tabulate region/BIOS and adapter revision with empty slot versus backup cart. Covers U-0058. |

## Revision history

| Date | Author | Change |
|---|---|---|
| 2026-11-30 | Codex (gpt-6.2-sol) | Initial draft (prior discussion). |
| 2026-11-30 | opus-5.5 review sub-agent (R-32X) | Independent verification against R4, R8, SP1/SP2, TI and Attachment 1, Attachment 3, TB #9/#13/#14/#27/#28/#32/#33, ares, jgenesis, PicoDrive, S32X_MiSTer and the desk notes. SH-2 $4006 FULL/EMPTY de-officialised (Sega labels them frame-buffer write cache) → U-0200. SH-2 DREQ source/destination made read-only per R8. $A15102 readback, auto-clear on SH-2 acknowledge and write-0 added. DREQ length decrement made producer-side (consensus plus a reported hardware test). Autofill: corrected the claim that R8 revised the worked example; it did not, and the minus-one encoding now rests on R8's text plus four implementations. Removed the unsupported "225 HINTs per frame" claim and recorded the three mid-count H Count models. Added Z80-write lock-up and phantom-access hazards (TI 15, 22), the longword DREQ1 option, TI 11 ASIC list, `_CD_` branch as official, PEN readback and latch-offset divergences. Filed U-0200–U-0206. Review: spec-32x-system-review-opus.md. |
| 2026-11-30 | muse-wonder-1.0 (R121) | Reconciled cross-spec items from prior discussion: RV=1 SH-2 cartridge access is a wait (this spec already stated it; sh7604.md now references this spec instead of saying "denies"). Recorded the VDP register latch divergence precisely: R4 Fig. 3.17 "76 dot (668 Mck)" (`official`) vs jgenesis@c00da91 `vdp.rs:36-38` 76 dots at a flat 8 M clocks/dot = 608 M clocks (`single-source`), a 60 M-clock gap, with ares at HBlank end as a third point; filed U-0270 for the hardware settlement. No behaviour adopted beyond the printed 668 M clocks as nominal. |

<a id="cpu-caused-sh-input-visibility-contract-b"></a>

## CPU-caused SH input visibility (contract B)

| Evidence and confidence | Adopted cartridge profile rule |
|---|---|
| **single-source (ares)** for the 50-SH-clock SH-to-68000 cadence. ares reloads a relative countdown and names Brutal and Chaotix timing regressions. [Pinned reference](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/md/m32x/sh7604.cpp#L61-L96) | Tower chooses a deterministic absolute grid, Q = 350 MD reference ticks. Register/data effects retain their bus timestamps. A 68000/Z80-caused change to an SH input from CMD, reset, DREQ control or IRQ-source reprogramming in [kQ,(k+1)Q) reaches the receiver at (k+1)Q. This includes a 68000/Z80 FIFO access that changes the DREQ level. Independently scheduled timer, raster, PWM and device edges keep their exact timestamps. The absolute phase and physical latency are unverified. Implementation contract · [hardware question](../../unknowns/U-0537-32x-cpu-line-latency.md) |
| **single-source (ares)** for a bounded SH-to-SH cadence. ares checks the other SH after 10 SH clocks when stepping instructions and lets a recompiled run reach a 200-clock block target before the check. It states no maximum skew. Same pinned reference and the sync model's summary. | **Rule B/2 (orchestrator, 2026-12-10).** A change that one SH or its DMAC causes on the **other** SH's inputs uses the same grid: an effect in [kQ,(k+1)Q) reaches the other SH at (k+1)Q. Its effect on the issuing SH's own inputs stays at the bus effect. Tower uses Q for both rules. The value 350 lies between ares's two figures and equals its SH-to-68000 check. No hardware evidence favours 70, 350 or any other value. Choice and cost |

**Who waits for the grid.** For an input of receiver SH r (IRL level, DREQ0, DREQ1, reset) changed by a bus effect of initiator c at time w:

| Cause c | Visible to r |
|---|---|
| r itself, or r's own DMAC | At w. Mask, clear, H-interval, PWM, VDP and FIFO accesses act directly on the issuer |
| 68000 or Z80 | At the next boundary after w |
| The other SH, or the other SH's DMAC | At the next boundary after w (B/2) |
| No CPU cause: a timer, raster, PWM or FIFO edge, or a host pin | At its exact time, generated from the programming r currently sees |

**Each SH has its own view** of the SH-facing generators: H interval and H enable, the raster mode that places H and V edges, the PWM timer programming, and the FIFO request level. An SH's own write updates its view at once. A write by any other CPU updates it at the boundary. Until then the view keeps producing edges from its previous programming, and no edge is produced retroactively at adoption. The mask and pending latches are already per SH and are written only by their owner and by source edges.

**What does not wait.** The registers themselves, their readback, COMM, FIFO data, SDRAM, the frame buffer, the PWM audio output and the scanout all change at the bus effect and are read in exact bus order by every CPU. Only what the *other* CPU's interrupt and DREQ pins see is delayed. An SH that polls a register sees the peer's write at once. An SH that waits for the interrupt sees it at the boundary.

Within one view, newer immediate programming supersedes older pending snapshots of the same kind. At delivery, DREQ0 takes the current FIFO level, so an intervening pop cannot revive an obsolete request. Changes due at one boundary are applied in bus-effect order across all causes.

The rule version is `B/3`. It contains B/2 and the video-device rule below. No build carries a `B/2` identity. Version, origin and Q are part of machine identity and of the execution-table fingerprint. Global Exact and Play implement the same receiver. `B/1` images are refused on load before release, as older images already are.

Wired SCI between the two SHs and every on-chip peripheral keep their SH7604 timing. They are not board-driven adapter inputs and this rule does not touch them.

### Changes to the SH-visible video device (rule B/3)

| Evidence and confidence | Adopted cartridge profile rule |
|---|---|
| R4 pp. 16, 18, 21, 28 state that FM gates the VDP interface and that an FM write changes authorization immediately. R4 pp. 74–75 describe the software hand-over with "wait" language (`official`, see the FM divergence row above). **single-source (ares)**: the 68000's adapter-control write changes ownership directly while each SH runs up to its synchronization skew behind or ahead, so the SH side meets the change with a bounded delay. No reference measures the hand-over latency. | **Rule B/3 (orchestrator, 2026-12-10).** A CPU-caused change to what the SH side sees of the 32X video device reaches the device at the next contract B boundary, Q = 350. Two things are covered: who owns the device (FM), and the raster phase the device takes from the Mega Drive VDP. Stored data is not covered and keeps exact bus order. The boundary is Tower's choice. The physical latency is unverified. [Hardware question](../../unknowns/U-0537-32x-cpu-line-latency.md) |

**Why the device needs it.** Under B/1 and B/2 an SH can run ahead of the 68000 inside one grid cell. Its video accesses are valid only if no 68000 write inside that cell can change whether the access is authorized, when it becomes ready, or what status it reads.

**What moves to the boundary, and what does not.**

| State the SH side sees | Written by | B/3 |
|---|---|---|
| Access authorization (FM ownership) | 68000 or Z80 at `$A15100`, either SH at `$4000` | Hand-over at the boundary, rules below |
| HBLK, VBLK and PEN in the status register | Derived from the raster phase | The device keeps its previous phase until the boundary |
| The PEN wait on a palette access | Raster phase and the latched line mode | Same phase rule |
| Per-line latch of bitmap mode and screen shift | Raster phase | Same phase rule |
| Frame-buffer swap at V blank, the FS status bit and which page is the draw page | Raster phase and the FS request | Same phase rule |
| Position of the 32X scanout | Raster phase | Same phase rule. One raster serves the device and its scanout |
| FEN (autofill busy) and the fill wait | Started by the owner's own write. Ends at an absolute time | Not delayed. Only the owner starts a fill |
| Write-buffer occupancy and its waits | The SH's own frame-buffer writes. Drains at absolute times | Not delayed. Only an SH fills it |
| Bitmap mode, shift, fill length, address and data, FS request, palette words, frame-buffer words | The current owner | Data. Exact bus order, never delayed |
| FM bit readback at `$A15100` and `$4000` | Any CPU | Data. Reads back at once on both sides |
| H and V interrupt edges | The SH-facing raster views | Already on the grid under B/1 and B/2 |

**Ownership hand-over.** The three parties are the Mega Drive side (68000 and Z80), the master SH and the slave SH. Each has its own view of who owns the device. An access is performed only when the issuing party's view says its side owns the device. For an FM write with bus effect at w:

| FM write | Issuer's view | Every other party's view |
|---|---|---|
| Gives the issuer's side the device | Changes at the next boundary | Changes at the next boundary |
| Takes the device from the issuer's side | Changes at w | Changes at the next boundary |

- **A side never gains the device inside a cell.** At every instant at most one side is authorized. This is what keeps frame-buffer, palette and register data in exact order.
- **The previous owner keeps working to the boundary**, unless it issued the write itself.
- **The gaining side waits.** An access by a party whose view is not yet owner, whose readiness check finds that the queued hand-overs leave its side as owner at the boundary, is held on the bus and becomes ready at the first native clock edge at or after that boundary. It is not dropped. Without a pending gain a non-owner access keeps today's behaviour: the write is ignored and the read is undefined.
- **The hold is decided at readiness.** Pending gains are checked when the access's readiness is evaluated, not latched at select. A gain cancelled within the same cell before that check does not hold the access. Conversely, a gain queued while a non-owner access is already in flight can hold it when readiness is checked. A later check uses the then-current queue and authorization view. This is the adopted B/3 rule (orchestrator decision, 2026-12-10); physical hand-over latency remains unverified.
- **Register and authorization can disagree for up to one cell.** A CPU can read FM = 1 and still wait.

| Write | The 68000 side | The SH side |
|---|---|---|
| 68000 sets FM = 0 (takes the device) | Reads FM = 0 at once. Its video accesses wait for the boundary and then their native readiness edge | Both SHs remain authorized to the boundary. Then they are not |
| 68000 sets FM = 1 (gives it away) | Reads FM = 1 at once. Its video accesses are ignored from w | Both SHs read FM = 1 at once. Their accesses wait to the boundary |
| An SH sets FM = 0 | Reads FM = 0 at once. Its accesses wait to the boundary | The issuer is unauthorized from w. The other SH remains authorized to the boundary |
| An SH sets FM = 1 | Remains authorized to the boundary | Both SHs wait to the boundary |
| 68000 rewrites MD VDP timing so the raster phase moves | Its own VDP changes at once. 32X status it reads as owner keeps the old phase to the boundary | Status, PEN waits, the line latch and the swap keep the old phase to the boundary |
| The owner writes video registers, palette or frame buffer | Exact | Exact |

An SH's FM write follows the same table as the 68000's. B/2 alone would not be enough here: the other SH may already have written the frame buffer later in the cell, so neither its loss nor the Mega Drive side's gain can take effect before the boundary.

**Raster phase.** A 68000 or Z80 write that re-phases the Mega Drive raster is queued with the origin it computes at the write. At the boundary the device first completes its scanout to the boundary on the old phase, then adopts the new origin. Adoption does not re-anchor. A write that leaves the phase unchanged queues nothing. The 32X layer can therefore sit on the old phase for up to 350 ticks after a real re-phase, under 15 H40 dots, once per change.

**Boundary, tie and cut rules.**

- A change with effect exactly at boundary b belongs to the next interval.
- At b, apply queued hand-overs and phase adoptions in bus-effect order across all causes, together with the B/1 and B/2 deliveries, before any access or status sample at b.
- A held access becomes ready at the first native clock edge at or after b and then follows the existing same-tick order: buffered drain, Mega Drive readiness, SH readiness and first word, fill completion.
- Several FM writes in one cell are applied in order at b. A side that gives the device away and takes it back inside one cell is unauthorized from its first write and authorized again at b.
- A cut at b leaves the queued changes pending and a held access as an ordinary open granted record. Resuming applies each once.
- Soft reset, host cuts and restore keep the grid phase. Power-on ownership is the Mega Drive side with nothing queued.

**Divergence from R4.** R4 says authorization changes immediately. Tower delays it by at most one cell and never drops the gaining side's access. The difference is observable only to software that accesses the device within 350 ticks of an FM write.
