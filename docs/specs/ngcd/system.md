<!-- SPDX-License-Identifier: MPL-2.0 -->
# Neo Geo CD board and system bus

Draft for M-NGCD, S-NGCD-SYS, 2026-12-11. This is the clean-room contract for
the 68000 and Z80 buses, board clocks, interrupts, DMA, firmware boot and
persistent card. The CD companion owns drive packets, decoder internals,
media and copy protection. The LSPC and YM2610 companions own their chip
internals. Confidence applies to the observation cited. **Demo policy** is a
deterministic project choice pending hardware evidence.

## 0. Board profiles and evidence

| Board profile | System ROM family | DMA and IRQ controller | Evidence |
|---|---|---|---|
| Front loader, CDROM-2 production board | FRONT-SP1 | LC8953 | [Boards], [Front PCB], [ROM], [N-DMA] (single-source (NeoGeo Development Wiki) for the front PCB chip inventory and single-source (neocd_libretro) for the front mode report) |
| Early top loader, NEO-CDM3-1 / NEO-CDM3-2 family | TOP-SP1 | LC8953, photographed on NEO-CDM3-2 | [Boards], [ROM], [LC8953], [Board survey] (hw-measured for the photographed and inventoried board markings) |
| Late top loader, NEO-CDM4 family | TOP-SP1-2, with a photographed TOP-SP1-3 marking also reported | LC98000 family | [Boards], [ROM], [LC98000], [U-0700] (hw-measured for pictured markings, single-source (NeoGeo Development Wiki) for replacement identification) |
| CDZ, NEO-CDC1-1 | TOP-SPD | LC8953-compatible DMA programming at the bus interface. Exact package implementing DMA/IRQ remains open. | [Boards], [CDZ PCB], [ROM], [LC8953], [Chip survey], [U-0700] (single-source (NeoGeo Development Wiki) for CDZ programs and package inventory) |

The board inventory places **NEO-CDM3-2 under early top loading** and lists
CDROM-1 and CDROM-2 under front loading. Use the enclosure/mechanism and PCB
marking as separate identifiers. The inventory also lists the later top-loader
NEO-CDM5-1. Its exact ROM/controller pairing remains unqualified here.
[Boards], [ROM], [LC8953], [Board survey], [U-0700] (single-source
(NeoGeo Development Wiki)).

Geolith supplies the default compatibility behavior. Comparisons are against
the pinned sources at the end. This is a source comparison and a limited
static firmware inspection. It includes no emulator runtime trace or new
hardware measurement. The Geolith CD Speed Hack (patches busy waits to
`STOP`), CD DMA Length Limit (rewrites a BIOS upload length), Skip CD Loading
(fast-forward through predicted loading) and 68000 overclock are all off
for the contract. Its CD RAM-copy suppression of blank vectors is
unconditional in this revision and is excluded as a compatibility workaround.
Geolith's source names Double Dragon as the title that crashes without it,
so that crash is the expected regression of this contract ([U-0708]).
NeoCD's CDZ recognition and some modified-ROM checksum patches can apply
independently of its speed option. FBNeo carries its own BIOS, DMA and
loading changes. [G-options], [G-DMA], [N-BIOS], [F-DMA], [F-Speed]
(single-source per implementation).

## 1. Memory and I/O decoding

Addresses are hexadecimal, inclusive and 24-bit on the 68000 data/program bus.
Byte and aligned word accesses below are independent strobes. A longword is
two word cycles in big-endian order. Odd word/long accesses raise the 68000
address-error exception. Interrupt acknowledge occupies CPU space (§3).
[Vectors], [G-map], [M-map] (consensus for the bus model).

| 68000 range | Width, alias and unmapped behavior | Evidence |
|---|---|---|
| $000000–$00007F | First 128 bytes of the 2 MiB program DRAM. Byte and word reads select system ROM or DRAM, while writes always reach DRAM. System ROM is selected before reset vector fetch. `$3A0003` selects ROM and `$3A0013` selects RAM on an odd byte write. | [G-map], [G-reset], [M-map] (consensus on overlay and underlying RAM, single-source (Geolith) on switch strobes for CD) |
| $000080–$1FFFFF | Linear byte/word program DRAM. $100000–$10FFFF is conventional work RAM inside the same array, including BIOS reservation $10F300–$10FFFF. $110000–$1FFFFF is distinct storage. | [G-map], [N-map], [M-map], [Map] (consensus) |
| $200000–$2FFFFF | Unused. Reads $FF/$FFFF, writes ignored. | [G-map], [N-map], [U-0701] (consensus for modeled reads) |
| $300000–$39FFFF | Controller ports, sound mailbox, watchdog kick and status as listed below. Geolith uses the exact listed addresses. Its undefined accesses return $FF/$FFFF or ignore writes. | [G-map], [N-map], [M-base], [U-0701] (single-source (Geolith) for exact decode) |
| $3A0000–$3BFFFF | System-latch strobes below, exact odd bytes in Geolith. Reads $FF/$FFFF. Other writes ignored. | [G-map], [N-map], [M-base], [U-0701] (single-source (Geolith) for extent/width) |
| $3C0000–$3FFFFF | LSPC at $3C0000–$3C000E on aligned word addresses. Geolith also treats an even-address byte write as a word with the byte duplicated on both lanes, with byte reads returning $FF and odd byte writes ignored. Reads at offsets $0/$2/$8/$A return VRAM data, $4/$C return modulo and $6/$E return mode. The rest falls through to $FF/$FFFF. | [G-map], [N-map], [M-base], [U-0701] (single-source (Geolith) for byte behavior and decode) |
| $400000–$7FFFFF | One selected 8 KiB palette bank, mirrored every $2000, two banks and 16 KiB total. Aligned words read/write both lanes. Byte reads use A0. Geolith byte writes use A1 for lane selection in the addressed word (A1 clear high, A1 set low). $3A000F and $3A001F select bank 1 and 0, respectively. | [G-map], [G-pal], [N-map], [N-pal], [M-base], [U-0701] (consensus for banking and word data, single-source (Geolith) on byte writes, consensus with MAME on mirror extent) |
| $800000–$BFFFFF | 8 KiB built-in card on an 8-bit bus, decoded every $4000 in Geolith. §7 specifies lane behavior and reference differences. | [G-map], [N-card], [M-map], [U-0702] (single-source (Geolith) for full mirror extent) |
| $C00000–$CFFFFF | Read-only system ROM, $80000 bytes mirrored at $C80000. Byte and word reads, writes ignored. Zoom ROM has no CPU mapping here. | [G-map], [N-map], [M-map], [ROM] (consensus) |
| $D00000–$DFFFFF | Geolith exposes volatile-in-CD 64 KiB SRAM at $D00000 mirrored every $10000, byte/word, writable after $3A001D and until $3A000D. MAME treats this as an unmapped read, NeoCD reports a bus error and maps no RAM there. Keep Geolith's model for now, independent of the built-in card. | [G-map], [G-save], [M-map], [N-map], [U-0701] (single-source (Geolith)) |
| $E00000–$EFFFFF | Upload aperture. §5.1 gives each target's lanes, gating, wrap and unselected reads. | [G-upload], [N-upload], [M-upload] (consensus for aperture and selectors) |
| $F00000–$FFFFFF | Decode CD register slots by low nine bits in Geolith, including aliases below $FF0000 and above $FF01FF. Undecoded byte slots read zero and ignore writes. Word registers have explicit handlers, with other words split high byte then low byte. | [G-reg], [G-map], [N-map], [M-map], [U-0701] (single-source (Geolith) for full alias range) |

NeoCD's source notes bus faults above palette/card and across several high
ranges, and decodes I/O with broader mirrors. MAME shares the palette mirror extent but limits CD registers to
$FF0000–$FF01FF, defines some unmapped reads using the current instruction
fetch and inherits base-system aliases. Keep Geolith decode and fill values
until the board-specific results are known. The cartridge-side behavior
does not determine CD board holes. [N-map], [M-map], [M-base], [U-0701]
(single-source per implementation).

### 1.1 System I/O and controls

| Address | Access |
|---|---|
| $300000 B R, $340000 B R | Pad 1 and 2. Bits 0–7 are Up, Down, Left, Right, A, B, C, D, active low. An idle or disconnected pad gives $FF. Geolith duplicates the pad byte in both word lanes at those addresses. |
| $300001 B R/W, $300000 W W | DIP/status byte on read, $FF with frontend switches inactive. Any odd byte or aligned word write kicks the watchdog. A word read uses the pad duplication rule. |
| $300081 B R | System type/status. Geolith clears bit 6 in CD mode, with bit 7 high in its idle frontend. |
| $320000 B R/W, W W | Sound result on byte read. Send the byte or the high byte of an aligned word on write. In Geolith a word read at $320000 falls through to $FFFF. |
| $320001 B R | Status A from the frontend. Geolith idle result $07 absent service/extra coins. |
| $380000 B R, W R | Status B. Bits 0–3 are P1 Start, P1 Select, P2 Start, P2 Select, active low. Geolith duplicates the byte for word reads. MAME forces the internal-card status inputs inactive. |
| $380051 B W | No board response to the cartridge RTC control write in Geolith. |
| $3A0001 / $3A0011 B W | Clear / set the LSPC shadow control. |
| $3A0003 / $3A0013 B W | Select BIOS / DRAM vector reads. |
| $3A000D / $3A001D B W | Lock / unlock the modeled $D00000 SRAM. |
| $3A000F / $3A001F B W | Palette bank 1 / 0. |
| $3A0005, $3A0007, $3A0009, $3A000B and +$10 B W | Cartridge card and fix/SM1 selectors have no effect in Geolith CD mode. |

The top-loader front panel has separate P1 and P2 sockets, P1 on the left.
The pad bits and Start/Select positions agree with the CD controller maps.
Word padding, status defaults, alias decoding and system strobes use
Geolith. Controller directions are independent input pins at the board
boundary. Neutralizing opposite directions is Geolith frontend policy.
[SNK] pp. 3–4 (official for the front panel), [M-base], [N-input],
[G-input], [G-map], [Pad], [Registers] (consensus for buttons and
polarity, single-source (Geolith) for I/O padding and status defaults).

### 1.2 CD board register map

B addresses below name an individual byte strobe. W addresses are aligned.
For a byte register on an odd address, an aligned word write reaches the
low lane through Geolith's fallback. Word-only registers do not respond to
single-byte strobes except where a byte slot is independently defined.
The decoder data and communications semantics belong to S-NGCD-CD.
[G-reg], [N-registers], [M-registers], [Registers] (single-source (Geolith)
for access-width details).

| Address | Access | Board effect |
|---|---|---|
| $FF0000 | W W | Stop transfer/play activity at the drive interface, clear active CD-DA and return to idle. The full machine/communications reset is separate. |
| $FF0002 | W W | Decoder and communication masks (§3). |
| $FF0004 | W R/W | VBlank mask and full word readback (§3). |
| $FF0006 / $FF0008 / $FF000A | W W | Startup writes accepted as inert in Geolith. |
| $FF000C / $FF000D / $FF000E / $FF000F | W/byte | $FF000F is CD IRQ status/ack (§3). Other slots inert in Geolith. |
| $FF0011 / $FF0015 / $FF0017 | B | Inert writes, zero reads in Geolith. |
| $FF0061, $FF0064–$FF008E | B / W | DMA registers (§5.2). |
| $FF0101 / $FF0103 | B W / R/W | Decoder register select and data. |
| $FF0105 | B W | Upload target, low three bits (§5.1). |
| $FF0111 / $FF0115 / $FF0119 | B W | Sprite-disable, fix-disable and output-enable controls respectively, each asserted by nonzero. |
| $FF011C | W R | Configuration and lid state (§6). |
| $FF0121 / $FF0123 / $FF0127 / $FF0129 | B W | Request sprite / PCM / Z80 / fix bus. |
| $FF0131 / $FF0133 | B W | Additional sprite / PCM releases in Geolith. |
| $FF0141 / $FF0143 / $FF0147 / $FF0149 | B W | Release sprite / PCM / Z80 / fix bus. |
| $FF0161 / $FF0163 / $FF0165 | B R / W / W | Drive response, command and link control. |
| $FF0167 | B R/W | Drive line status, zero/inert in Geolith. |
| $FF016D | B W | Inert in Geolith. MAME and FBNeo model vector selection here. |
| $FF016F | B W | Zero enables watchdog and clears elapsed count. A nonzero write disables it. MAME records the value as upload-write enable, but bypasses that gate. |
| $FF0181 | B W | Every write resets drive-link pointers and strobe. Nonzero permits communication IRQ events. Geolith's header comment says both CD interrupts need it, but its code gates only the communication IRQ; this spec follows the code. |
| $FF0183 | B W | Zero holds sound CPU reset/stop and resets YM2610. Nonzero reinitializes/releases the sound CPU in Geolith. |
| $FF0188 / $FF018A | W R | CD-DA left/right sample taps, bit-reversed word, zero when inactive. |
| $FF01A1 / $FF01A3 | B W | Sprite bank 0–3 / PCM bank 0–1. |

MAME models $FF011C differently, gates CD IRQs differently at $FF0181 and
uses a different CD register read fill. Keep the table as the Geolith baseline.
The electrical meanings of the inert setup slots, vector-select conflict and
upload-enable interpretation remain [U-0701], [U-0704] and [U-0705].
[G-reg], [M-registers], [F-reg], [Registers] (single-source per implementation).

## 2. Clocks

Sanyo documents the LC8953 divide-by-two clock output (official for the
chip, board wiring still open). [Sanyo] p. 8, [U-0703].

Each reference raster field has 384 pixel clocks per line and 264 lines.
Four master ticks per pixel give 1,536 ticks per line and 405,504 ticks per
field. There are exactly 202,752 68000 clocks, 67,584 Z80 clocks and 135,168
YM2610 input clocks in one field at the proposed divisors.
[G-clock], [N-clock], [M-clock], [Timing] (consensus for the raster totals and
68000/Z80 clock ratios, single-source (MAME) for explicit clock constant of
YM2610 as master / 3, consistent with Geolith's audio cadence).

| Evidence or profile | Master Hz | 68000 / 2 | Z80 / 6 | YM2610 / 3 | Pixel / 4 | Fields per second |
|---|---:|---:|---:|---:|---:|---|
| Proposed for front, early top, late top and CDZ | 24,168,000 | 12,084,000 | 4,028,000 | 8,056,000 | 6,042,000 | 125875/2112 = 59.599905303… |
| MAME's CD driver, by inheritance | 24,000,000 | 12,000,000 | 4,000,000 | 8,000,000 | 6,000,000 | 15625/264 = 59.185606060… |

Geolith's 59.599484 is its AES frame-rate constant, reused for every non-MVS system, so it is not CD-board evidence; the only CD-specific evidence is NeoCD's 24.168 MHz constant and its author's stopwatch reading below. The proposed contract therefore departs from the rate Geolith implies (about 7 ppm). Geolith reports exactly the host decimal 59.599484 for every CD profile,
with the same 405,504 master ticks per field. Reading that decimal as an
exact rate implies 24,167,829.159936 Hz. It is consistent with the wiki's
24,167,829 Hz **AES** figure, whose exact field ratio would be
8055943/135168, and is 0.000421303… Hz below the proposed CD field rate.
Geolith's separate decoder timer constants are calculated using 24,000,000
and expressed in integer master ticks. They do not establish the crystal
frequency. NeoCD supplies an explicit 24,168,000 Hz timebase, and reports
about 59.5983 VBlank IRQs/s in a stopwatch observation without identifying
the board revision. FBNeo uses 15,625 lines/s and 264 lines with the 24 MHz
family CPU constants. [G-clock], [G-sector], [N-clock], [N-IRQ], [M-clock],
[F-clock], [Clock] (single-source per reported timing). The wiki also
lists 59.52 Hz with a question mark for CD and no named-board source.
[Framerate] (unknown).

**Demo policy.** Prefer the Geolith CD cadence family. Use the explicit NeoCD
24,168,000 Hz nominal for all four profiles pending per-board measurement.
Keep all ratios integer and derive raster, emulated chip time and frontend
pacing from that one clock. Drive/decoder event periods come from the CD
companion and require their own exact conversion. A region-only override
does not change the CD timing profile. Exact oscillator markings, the audio
clock and any PAL or board-specific variation remain [U-0703].

## 3. 68000 interrupts and reset

The interrupt level determines priority and SR masking. The vector number
is the byte supplied at acknowledge, with a handler pointer found at four
times that number in the selected vector table. CD boards route video
sources to the following levels/vectors. NeoCD reports probing SR in the
handlers, and MAME explicitly substitutes video vectors in CPU space.
[G-IRQ], [N-IRQ], [M-IRQ], [Vectors] (consensus for levels and vectors of the
four modeled sources).

| Source | Level | Vector number → table byte address | Gate | Software acknowledge |
|---|---:|---|---|---|
| LSPC VBlank | 1 | $1A → $68 | $FF0004 bits 5 and 4 both set ($0030). An event while masked is latched once and issued on the first enabling write in Geolith. | $3C000C bit 2 |
| CD decoder | 2 | $15 → $54 | $FF0002 bits 10 and 8 both set ($0500), and decoder enabled, its IRQ enabled and asserted during the sector event. | $FF000F bit 5 ($20) |
| Drive communication | 2 | $16 → $58 | $FF0002 bits 6 and 4 both set ($0050), and $FF0181 nonzero. Occurs on drive communication ticks, including idle. | $FF000F bit 4 ($10) |
| LSPC timer | 3 | $19 → $64 | Enable and reload control go through $3C0006 and $3C0008/$3C000A. Geolith uses the LSPC enable only and has no separate board mask for this source. | $3C000C bit 1. Bit 0 clears the same level in Geolith. |

[G-reg], [G-sector], [G-IRQ], [G-LSPC], [N-IRQ], [N-masks], [M-IRQ]
(consensus on $FF0002 masks with NeoCD and VBlank mask with NeoCD/FBNeo,
single-source (Geolith) for masked VBlank replay, timer gate and acknowledge
side effects). Preserve all bits of the VBlank mask register for stack
save/restore. NeoCD additionally requires $FF0004 & $0300 == $0300 for
the raster IRQ and drops masked VBlank edges. FBNeo and MAME generally
favor communication over decoder when both are pending and model a third
level-2 source at $17 → $5C. NeoCD also favors communication. Geolith
favors decoder. MAME connects a third-source callback at the consumer,
with no corresponding assertion found in its temporary CD device.
Geolith logs writes acknowledging bit 3/$5C and bit 2/$60
without generating these events. [G-reg], [G-IRQ], [N-IRQ], [N-masks],
[N-timers], [F-IRQ], [M-IRQ], [M-CD], [U-0704] (single-source per implementation).

Geolith keeps latched CD readback bits at $FF000F separately from CPU
pending bits. A level-2 CPU acknowledge removes the winning pending bit,
leaves the status bit set and presents the other source if pending.
A software acknowledge clears the selected status and pending bits. It
does not acknowledge the decoder device's independent status. Level 1
and 3 CPU acknowledges also clear their presented levels in Geolith.
This permits testing the difference between taking an interrupt and writing
its board acknowledge. The CPU-space access is separate from an ordinary
memory access to $FFFFFx. [G-reg], [G-IRQ], [G-sector], [M-IRQ], [U-0704]
(single-source (Geolith) for pending and software status lifetimes).

### 3.1 Power, reset and watchdog

- **Cold start.** Map BIOS vectors before reading SSP/PC. Initialize the
  program, sprite, PCM, fix and Z80 memories to zero for deterministic
  startup, then run the chosen guest firmware. Initial masks, upload
  selection/banks and DMA registers are clear. Keep the Z80 held for BIOS
  upload until released and keep the watchdog disabled initially. Apply
  persisted internal card before the first instruction. Zero RAM is an
  emulator initialization policy. [G-reset], [N-reset], [M-map], [U-0706]
  (consensus for BIOS reset-vector source and cold RAM model, demo policy
  for ordering and held Z80).
- **Warm board reset.** Re-select ROM vectors before the CPU reset, clear
  sound latches, reset Z80/YM2610 and LSPC control, clear CD requests,
  DMA and drive/decoder latches and restart the firmware's startup path. Clear the watchdog counter and
  preserve its enable state until firmware writes $FF016F. Preserve card and ordinary RAM arrays as in Geolith's warm reset. Reset
  both the request latch and its corresponding Z80 hold on the next boot.
  Geolith distinguishes board initialization from its reset path and leaves
  some local state out of its reset routines. NeoCD clears volatile RAM
  on its reset. A Geolith hard-reset flag also asserts level 3, which
  uses the timer vector in CD mode. Leave this extra event out of the
  baseline pending board evidence. [G-reset], [G-IRQ], [N-reset], [M-map],
  [U-0706] (single-source (Geolith) for reset scope, demo policy for
  coherent bus release and the extra pulse).
- **Watchdog.** With $FF016F zero written, count from that strobe. A kick at
  $300001 or a word write at $300000 clears elapsed ticks. At 3,244,030
  master ticks since enable or kick, use the warm reset path. A nonzero
  enable-register write stops counting. NeoCD models approximately
  0.13516792 seconds on its clock. FBNeo's timeout is cart-only.
  [G-clock], [G-reg], [G-map], [G-reset], [N-clock], [N-registers],
  [F-clock], [Watchdog], [U-0706] (single-source (Geolith) for threshold
  and reset path).

The SNK top-loader manual describes powering into the main menu, returning
there by a controller chord and restarting by Start. It documents both
A+B+C+Select for restarting and A+B+C+Start for ending/removing the disc,
with exceptions during loading. Treat the pad chords as guest actions
through the input bits. A host reset or power cycle is a separate board
event. [SNK] pp. 9–12 (official).

## 4. Sound CPU bus and mailbox

Z80 program space $0000–$FFFF is one 64 KiB, byte-wide read/write RAM.
The 68000 can upload to every byte through §5.1. Port reads $08–$0B
have no effect on the CD memory map. The wiki suggests a possible
write-protect split at $F800 on real hardware. Geolith, NeoCD and MAME
allow writing all 64 KiB. [G-Z80], [N-Z80], [M-Z80], [Z80], [U-0707]
(consensus for emulator RAM behavior).

| Z80 I/O low byte | Read | Write |
|---|---|---|
| $00 | Latest command, retained after read | Clear command to zero |
| $04 / $05 | YM2610 A status / data | YM2610 A address / data |
| $06 / $07 | YM2610 B status / data | YM2610 B address / data |
| $08–$0B | Zero, no banking effect | Enable command NMI |
| $0C | Zero | Replace result byte |
| $18 | Zero | Disable command NMI |
| $C0 | Zero | Clear command to zero |
| Others | Zero | Ignore |

The high byte of the I/O address is ignored for the listed functions.
An upper-lane main-CPU command write replaces the command byte before
pulsing NMI. The pulse occurs only when the sound reset control permits
operation and the Z80 NMI gate is enabled. Masked commands still update
the latch, and enabling NMI alone raises no new pulse. A write to the
result latch updates the byte read by the 68000 at $320000 without a
68000 IRQ. The Z80 always takes NMI at $0066. The YM2610 interrupt
drives the maskable Z80 IRQ independently, with the BIOS's interrupt
mode selecting its entry. [G-map], [G-Z80], [N-Z80], [M-Z80], [Z80]
(consensus for the two mailboxes and YM2610, single-source (Geolith) for
aliases $09–$0B/$C0 and the NMI pulse ordering).

NeoCD delays posting by one master tick, uses only port $08 for NMI enable
and returns the result in the upper lane of a 68000 word read. MAME
connects the command latch's pending output to its NMI path and also uses
the $08/$18 pair. Use the Geolith pulse at the command strobe, and make any
scheduler tie with the Z80 read or reset explicit in ADR-0016. During
upload BUSREQ withholds Z80 execution but does not stop YM2610 clocks.
A board reset disables NMIs. The Geolith $FF0183 sound-only controls
leave its NMI enable latch alone. NMI retention across holds, exact reset edges and port aliases remain
[U-0707]. [N-Sound], [N-Z80], [M-Z80], [M-Sound], [G-Z80], [G-clock]
(single-source per implementation).

## 5. Upload and DMA

The LC8953 includes a programmable interrupt handler, 68000 bus-master
signals, high/low data strobes, and a one-channel DMA engine with a
16-instruction microprogram, comparison and conditional jumps. The
LC98000 is reported as the later compatible part. This documents the
observable transfers covered by the references. Its arbitrary instruction
encoding and wire timings remain [U-0708] and [U-0709]. [Sanyo] pp. 1,
5–6 and 8 (official for LC8953 features), [LC8953], [LC98000]
(single-source (NeoGeo Development Wiki) for board application and LC98000).

### 5.1 68000 upload aperture

The board uses 7 MiB of program, sprite and PCM DRAM, plus separate
128 KiB fix PSRAM and 64 KiB sound program RAM. The physical arrangement
of the DRAM packages varies by board. [DRAM], [G-reset], [M-map], [N-map]
(consensus for capacities, single-source (NeoGeo Development Wiki) for
physical organization).

Let `o` be the byte offset from $E00000. Request and release writes are
strobes independent of the written byte and independently latched per target.
Selecting another area does not release an existing request. For CPU
access, selection and a request for the selected target must both match.
[G-reg], [G-upload], [N-registers], [N-upload] (consensus except request
release aliases $FF0131/$FF0133, single-source (Geolith)).

| $FF0105 low three bits | Target and bandwidth | Index within RAM | Request / release |
|---:|---|---|---|
| 0 | 4 MiB sprite, 16-bit, both byte lanes | $FF01A1 bits 1:0 select a 1 MiB bank. Index is bank × $100000 + `o`. No submirror. | $FF0121 / $FF0141 or $FF0131 |
| 1 | 1 MiB PCM, 8-bit, odd/low lane | $FF01A3 bit 0 selects a 512 KiB bank. Index is bank × $80000 + `o / 2` rounded down. No submirror. | $FF0123 / $FF0143 or $FF0133 |
| 4 | 64 KiB Z80, 8-bit, odd/low lane | `(o >> 1) & $FFFF`, eight $20000-byte aliases | $FF0127 / $FF0147 |
| 5 | 128 KiB fix, 8-bit, odd/low lane | `(o >> 1) & $1FFFF`, four $40000-byte aliases | $FF0129 / $FF0149 |
| 2, 3, 6, 7 | Unselected | None | None |

For the 8-bit targets, an even byte reads $FF and an aligned word reads
$FFxx. An even byte write is ignored and a word write contributes its
low byte. An unrequested or unselected area reads $FF/$FFFF and ignores
writes. For sprites, aligned words use big-endian lane order. Raw sprite
bytes are handed to the LSPC companion at the logical upload address.
[G-upload], [N-upload], [Desk] (consensus for Geolith and NeoCD, with the
MAME divergences below).

Geolith and NeoCD apply the request condition to CPU accesses. Geolith
holds Z80 execution immediately at the request strobe, and lets its own
DMA access the selected target without the CPU request gate. NeoCD's DMA
goes through the mapped RAM handlers and observes that gate. MAME
bypasses its global upload write-enable check, accepts both byte strobes
on several 8-bit upload areas, bounds Z80 uploads to the first $20000
and can redirect a Z80-selected write to PCM when the Z80 owns its bus.
It transforms sprite bytes for its rendering storage. NeoCD's author also
reports that requesting sprite ownership blanks sprites on a real machine
and that a released aperture can show unstable bits. In Geolith the sprite
and fix bus requests do not change the separate video-disable latches.
Keep the Geolith ownership and lane rules for the baseline. Display and
audio behavior while a bus is taken, upper bank bits and physical
BUSACK/DTACK timing remain [U-0705]. [G-reg], [G-upload], [G-DMA],
[G-Z80], [N-registers], [N-upload], [N-DMA], [M-upload]
(single-source per implementation or observation).

### 5.2 Programming and operations

All offsets here are in $FF0000. A1 and A2 name DMA address **registers**,
independent of their use as source or destination. Their high and low
halves are written independently. The normal BIOS transaction clears
the controller, loads the program words and operands, and writes $40 to
start. [Registers], [LC8953], [G-reg], [N-registers], [M-registers]
(consensus for register locations and the firmware-facing sequence).

| Offset | Access | Fields and side effects |
|---|---|---|
| $061 | B R/W | A write of $00 clears control and operands. $40 starts. Others ignored in Geolith. Read $40 while active, else $00. MAME starts on any low-lane value with bit 6 set. |
| $064 / $066 | W W | A1 high / low. |
| $068 / $06A | W W | A2 high / low. |
| $06C / $06E | W W | Fill operands. Geolith takes $06C and ignores $06E. MAME and FBNeo also latch $06E but their known fills use $06C. |
| $070 / $072 | W W | 32-bit iteration count, high / low. Units depend on the operation. |
| $07E, $080–$08E | 9 W W | 144-bit packed program (16 × 9-bit instructions). Geolith dispatches on the first word and ignores the remaining eight. They may be retained for diagnostics, with zero readback as in Geolith. |

The table describes one iteration. Subsequent iterations use the updated
internal addresses. Unless stated otherwise, each word store advances its
CPU-space destination by two. An 8-bit destination accepts the low byte of
each word. [G-DMA], [N-DMA], [M-DMA], [F-DMA], [LC8953].

| Program first word | Operation | A1 / A2 | Evidence |
|---|---|---|---|
| $FFC5, $FF89 | One big-endian decoder-buffer word to destination. Advance buffer address by two. | Destination / unused | [G-DMA], [N-DMA] (consensus for copy result on program RAM for ordinary armed transfers, $FF89 reported on front loader). MAME/FBNeo use individual byte stores for $FFC5, diverging on narrow destinations. |
| $FC2D | One decoder word `$HHLL` becomes word stores `$00HH`, `$HHLL` at D and D+2. Advances decoder address by two, D by four. Narrow destinations retain H then L. | Destination / unused | [G-DMA], [N-DMA], [M-DMA], [F-DMA] (single-source (Geolith) for the full-width result against MAME/FBNeo's two byte writes at D and D+2) |
| $FE3D, $FE6D | One 16-bit word copied forward, source and destination both +2. Use underlying program RAM, including under the vector overlay, and permit explicit writes of zero vectors as part of the unpatched baseline. | Source / destination | [G-DMA], [N-DMA], [M-DMA], [F-DMA], [LC8953] (consensus for transfer direction and ordinary RAM data, CDZ and CDM4 program distinction in the wiki) |
| $E2DD, $F2DD | One source word `$HHLL` becomes `$LLHH` at D and `$HHLL` at D+2. Source +2, destination +4. Narrow destinations retain H then L. | Source / destination | [G-DMA], [N-DMA], [M-DMA], [F-DMA], [LC8953] (single-source (Geolith) for full-width result where others zero-extend each byte) |
| $FFCD, $FFDD | One word of the fill operand at $FF006C. | Destination / unused | [G-DMA], [N-DMA], [M-DMA], [F-DMA], [LC8953] (consensus) |
| $FEF5 | Two words containing the current destination's 32-bit address, high word then low word. Destination +4. | Destination / unused | [G-DMA], [N-DMA], [M-DMA], [F-DMA] (consensus) |
| $CFFD | Four word stores from the current 32-bit destination address. The stored words take the low 16 bits after shifting the address right by 24, 16, 8 and 0, respectively. Their low bytes spell the address high byte first on 8-bit targets. Destination +8. | Destination / unused | [G-DMA], [M-DMA], [F-DMA] (consensus for the four stores) |

Geolith resolves destination geometry from the first address (program
DRAM, palette, or the selected upload area) and keeps that target for the
operation. Index wrap is within the selected array/bank, including at a
window boundary. For memory-to-memory modes it first requires A1 to
resolve to one of these regions, then resolves A2 independently and reads
from program DRAM indexed by the low 21 bits of A1. Source words read
forward from RAM as it exists at that iteration, including prior writes
by an overlapping copy. NeoCD and MAME route reads through more of the
ordinary memory map. Successful Geolith transfers leave the programmed
A1, A2 and count intact. [G-DMA], [N-DMA], [M-DMA], [U-0708]
(single-source (Geolith) for region restrictions and operand writeback).

### 5.3 Completion, IRQ and unsupported programs

1. A start with nonzero count runs synchronously inside the triggering 68000
   strobe in Geolith. The 68000 does not issue intervening cycles and cannot
   observe partial writes from another instruction. The public reference
   supplies no separate cycle charge. MAME has per-mode idle placeholders whose helper only returns its argument. Sanyo
   documents bus grant pins and I/O strobes, so this atomic behavior is
   the current emulation baseline, with the physical ownership selected
   by the DMA sequencer and measured latency unresolved. Because a
   transfer is atomic, no snapshot can land inside one; the state that
   persists across save/restore is the programmed registers, the board
   busy flag, any armed decoder transfer and a pending completion IRQ, and
   DMA1 tests restore at those boundaries (before the start strobe, after
   completion with the IRQ still pending). [G-DMA], [G-reg],
   [M-DMA], [Sanyo] pp. 5–6, [U-0709] (single-source (Geolith) for
   visibility and timing, official for pins).
2. Decoder-sourced modes require a decoder transfer already armed. With the
   decoder reporting idle, clear board busy without copying or completing a
   decoder transfer. Otherwise copy the programmed count capped to
   `floor((decoder byte-count + 1) / 2)` when that limit is nonzero.
   Source addressing wraps across the 64 KiB decoder buffer. If the limit
   computes zero, Geolith uses the programmed count. The optional
   $400-word limit and BIOS length rewrite are excluded. NeoCD and FBNeo
   have their own length workarounds. The MAME CD device rejects an
   unarmed transfer, a disabled output, or a request whose source plus
   length exceeds its decoder buffer. [G-DMA],
   [G-sector], [N-DMA], [F-DMA], [M-CD], [U-0710] (single-source (Geolith)).
3. Publish all stores first, then signal decoder end-of-transfer for those
   two decoder-sourced operations. Geolith observes decoder idle,
   advances the decoder address by its pre-clear byte-count plus one,
   clears that count and sets the decoder transfer-end flag. Clear
   board busy last. This callback sets a decoder flag without asserting
   a new level-2 interrupt. Decoder sector-ready and drive communication
   IRQs remain separate. NeoCD's end handler lacks the transfer-end flag
   and MAME sets its modeled transfer status while suppressing a separate
   completion IRQ. [G-DMA], [G-DMA-end], [N-DMA-end], [M-IRQ], [M-CD],
   [U-0704], [U-0709]
   (single-source (Geolith) for completion flag/IRQ ordering).
4. With a nonzero count and an unsupported first word or target, diagnose
   and finish with busy clear, without a write, decoder completion or
   interrupt. The first-word dispatch recognizes that word even with
   different extension words. Count zero is a Geolith special case that
   makes no writes and leaves board busy set. A clear, reset or subsequent completed start
   releases that state.
   Record the raw arguments for diagnostics and preserve them in a state
   snapshot if they can affect subsequent reads or writes. [G-reg],
   [G-DMA], [N-DMA], [M-DMA], [U-0708] (single-source (Geolith) for status
   after completion and zero count).

The owner's FMV source programs a 1,024-word $FFC5 transfer to program
DRAM for each data sector, with separate CPU uploads to sprite and PCM and
explicit bank selection. Its published benchmark tested a CDZ image in
MAME 0.285 through frame 1,800 and two PCM-bank transitions. This is
reference-software usage and emulator-run evidence for a sustained path.
[FMV-source], [FMV-run], [Desk] (single-source (owner's homebrew and MAME
run)).

## 6. Firmware startup and disc handoff

The board runs the selected system ROM from its own reset vectors. Firmware
owns its tests, logo, player, media recognition and transfer setup. System ROM
contains the local startup graphics, sound data and Z80 program, so each
boot must support memory upload before the decoder delivers any disc data.
[ROM], [Boot], [SNK] pp. 8–9, 15, [G-reset] (single-source (NeoGeo
Development Wiki) for contents and initial stages, official for player UI).

### 6.1 Board responses during startup

- A setup-time read of $FF0004 returns the last word written, even before a
  VBlank. Boot may write small values like $0001 during IRQ setup. The
  known enable pair remains $0030. Legacy setup slots at
  $FF0006/$FF0008/$FF000A accept writes independently of the decoded
  mask registers. $FF0017 and $FF0167 read zero in Geolith.
  [G-reg], [N-registers], [Registers], [Boot] (single-source (Geolith) for
  placeholder returns).
- For a closed mechanism, Geolith's $FF011C word is $DF00/$DE00/$DD00
  (Japan/US/Europe) on front/early top/late top, or
  $CF00/$CE00/$CD00 on CDZ. Low byte is zero. Its hardcoded mechanism
  bit 13 is zero for all profiles. The wiki identifies bit 13 as
  the front mechanism indicator and indicates reversed lid polarity
  on CDZ. NeoCD models reversed polarity too, with different fixed bits.
  MAME reads $EFFF or $EEFF on its Japan/US CDZ variants and does not
  sample a lid. [G-reg], [N-registers], [M-registers], [M-BIOS],
  [Registers], [U-0711] (single-source per implementation).
- **Demo policy for opening/closing.** Keep Geolith's fixed bits and
  nationality encoding. Open changes only bit 12 relative to the closed
  result. Insert/eject/media-present are separate from the lid switch.
  On open, stop drive reading and CD-DA and let the link finish status
  exchanges without decoding a sector. On close with media the CD
  companion performs media detection. [G-reg], [N-registers],
  [Registers], [SNK] pp. 8–11, 15, [U-0711] (demo policy with single-source
  lid polarity).
- **Demo policy for empty boot.** The drive link is operational with no
  disc. Initialize the link reset/strobe state and valid responses.
  Closed-empty and open both report **idle** status (`$0`) and zero
  tracks, matching [cd.md](cd.md) and [U-0716]. Geolith starts in
  stopped only because its frontend always mounts a disc, and its TOC
  query moves idle to stopped only when the disc has tracks, so it gives
  no basis for "stopped" without media; status `$9` means stopped *with*
  a TOC. Preserve the Geolith first-track placeholder of 1 in the empty
  reply. If a BIOS boot status poll does not finish on idle, CORE1
  records that as evidence for [U-0716]/[U-0711] rather than changing
  this policy silently. Idle communication events continue whenever
  enabled with no sector-ready events, no fabricated decoder data and
  silent $FF0188/$FF018A. A read/play request without accessible media
  leaves the drive nonplaying with an empty result through the CD
  interface. A BIOS-local upload or self-test DMA still works.
  Geolith initializes already mounted media to stopped and requires
  a disc path in its frontend. The closed-empty/open behavior above
  extends those observations, with exact response and spin-down
  ordering owned by S-NGCD-CD. [G-drive], [G-sector], [G-reg],
  [G-reset], [G-load], [SNK] p. 15, [U-0711] (demo policy).
- Enable display and sound when their guest control writes arrive. The Z80
  request and reset are independent holds: upload can access the sound
  RAM during both, and running sound code requires both released.
  [G-reg], [G-Z80], [M-upload], [M-map], [ROM] (consensus on separate
  controls, demo policy for cold hold in §3.1).

### 6.2 Ordered outlines by firmware family

The release-ROM startup observations below are a static inspection of the
listed hashes, following the reset entry and direct branches/calls until
the path needs conditional resolution. They establish accesses and some
relative order, with execution, tested-memory bounds, branch predicates
and IRQ ordering still to verify. The TOP-SP1 initialization order has an
independent wiki outline. Read the common handoff below after each row.
[Corpus], [Boot], [ROM], [U-0712] (single-source for firmware inspection
and for the wiki outline).

| BIOS family | Reset and local board services | To player / game dispatch |
|---|---|---|
| FRONT-SP1 | Reset into BIOS, stage video off and layers disabled, initialize decoder and drive, clear CD source enables and write the VBlank-mask setup value, read $FF011C, initialize local RAM and hold Z80 for upload. Front-loader code probes $FF0017/$FF0167. Its reference transfer set includes $FF89 decoder copy and $F2DD narrow copy. | Finish firmware-local media-independent uploads and bring up the player. A closed data disc continues through recognition and the common handoff. Front tray/eject status needs a physical trace. [Corpus], [G-reg], [N-registers], [N-DMA], [ROM], [U-0711] |
| TOP-SP1 (early) | Set up CD auxiliary slots and link, disable video and layers, initialize decoder, gates and RAM, establish BIOS vectors, then upload firmware video and sound data with interrupt state controlled by firmware. The wiki reports $FF0006/$FF0008/$FF000A of $71FF/$0000/$7E40 and startup writes $07/$00 to $FF0015/$FF0017. Static inspection also found $FF0002 cleared, $FF0004 written $0001, and $FF0181 cleared before configuration reads. | Restore interrupt/display operation and reach the main menu. On eligible game media, Start or the menu's game command dispatches the common handoff. [Corpus], [Boot], [Registers], [SNK] pp. 8–10 |
| Top prototype v0.02 | Static prefix disables layers, initializes decoder and drive registers, reads $FF011C and selects DRAM vectors. Its startup access shape resembles the early top firmware. | Exact player and game-handoff behavior unverified. Keep this as a diagnostic override. [Corpus], [M-BIOS], [U-0712] |
| TOP-SP1-2 / TOP-SP1-3 (late) | Use the early top outline provisionally at the board interface. The wiki records late CDM4-family self-test copy $FE6D and byte expansion $F2DD. The boot checks and order of each late firmware revision remain unverified. | Same target milestones as early top. A late-board/early-ROM override is a separate profile. No hash-identified native late image was located. [ROM], [LC8953], [U-0700], [U-0712] |
| TOP-SPD (CDZ) | Same early service groups, with $7E00 at $FF000A per register notes, and zero on the last decoder setup data write where the inspected front/top paths write $10. Read configuration, hold sound reset and load firmware assets, using CDZ transfer programs including $FE3D and $E2DD. Wait for stopped/ready or process lid-open state. | CDZ player and game recognition are guest code. A closed recognized game disc continues through CDZ firmware checks and the common handoff. [Corpus], [Registers], [G-reset], [LC8953], [Desk] |
| Universe BIOS CD 3.3 / 3.2 | 3.3 reset prefix switches the vector source, sets up video and kicks the watchdog. It reaches a CDZ-style player on supported mechanisms and exposes its own region/mode controls. Service the underlying board throughout, including geometry, reset, uploads and idle media link. The 3.2 prefix reads region early, sets up the decoder and masks, then saves $FF0004 around local fix, Z80, PCM and sprite uploads. It holds and releases $FF0183 around the Z80 upload. Both revisions reach the settings menu on an empty CDZ with a blank card (see the trace below). | Reach the guest player's menu. Its own game selection/patches lead to the common ISO/upload path when appropriate. Keep guest configuration in the shared card. Geolith's initial card customization is an emulator choice. [Corpus], [Universe], [G-reset], [G-load], [N-BIOS], [M-BIOS], [U-0712] |
| SMKDan debug variants | The 0.07b front and top prefixes program the $7E40 setup, and 0.07b CDZ uses $7E00. They then set layer/video controls and decoder startup values matching their corresponding base family, with their own entry path. 0.07 release top/CDZ startup has not been traced by hash. | Follow the base mechanism's player and data path with the guest's debug facilities. NeoCD recognizes the mods and patches checksums for some variants. An emulator run that requires that additional patch is insufficient to qualify the unchanged image. [Corpus], [SMK], [N-BIOS], [U-0712] |

**Universe CD on CDZ with a fresh card (reference 747).**
Single-source firmware observations from [Corpus] §8 hashes and local
`top-core` traces at `8c94994e`, Japan strap, native speed, initially zeroed
8 KiB card, CHD SHA-256
`267c37b2bba481773d2a633ee47bfa622f5a54d5f7d9ad0e77f1e58401e5c29f`.
These are guest observations under the §6.1 lid model, pending hardware
confirmation [U-0711], [U-0712].

- Universe 3.2 and 3.3 initialize **SYSTEM** to **TOPLOAD**. Their player
  polls $10F6D8 at $C0A6DA–$C0A6E0. The interrupt handler clears the
  flag and the main loop sets it again each field. The lid check reads
  $FF011C and chooses bit 12 polarity using the model at $10FE32.
  With model 0, closed CDZ ($CF00) looks open. Start + A at fields
  180, 350 and 550 produces only Status exchanges through field 1200.
  Communication IRQs continue ($10 acknowledgements at $FF000F),
  with no sector publication or decoder transfer.
- In the player, Select → Down → Right → C changes SYSTEM to **CDZ**
  and saves it. The firmware sets bit 1 of card byte offset 2 ($800005),
  and reads back model 2 after restart. The board still returns $CF00.
  Both revisions then issue the same TOC, recognition and Play sequence
  as Universe 3.3 on closed front ($DF00, model 0) and TOP-SPD on CDZ.
  Leave the card to the firmware per §7.

| First distinct requests in order (packed, including checksum) | Replies on this disc |
|---|---|
| Status `000000000A` at startup | `000000000A` |
| Track range `2004000004`, lead-out `2003000005`, track 1 `2005010002` | `940101000B`, `9300174002`, `9500028011` |
| Recognition `2007000001`, Play `3000021301` | `970000000A`, `1201000006` |

For reproduction, press P1 Start + A for ten fields at 180, 800 and 1000.
Between those presses hold Select at 400–419, Down at 500–503, Right at
550–553 and C at 600–603 (zero-based). First LBA 13 and first USER
($0122) occur at fields 702 and 1307 for 3.2, 832 and 1506 for 3.3.
The front and stock CDZ controls first publish LBA 13 at 233 and 191
respectively with the original input. The packet values above predate
the optional protection policy in [cd.md](cd.md#5-owner-question--copy-protection).

**Card reopen check.** In a separate headless run with the reference 746 drive
changes, the desktop's default P1 bindings and `NgcdSession` saved CDZ
mode in the empty player on both revisions. Cold booting the same CHD
with that card and Start alone at 180, 350 and 550 (ten fields each)
reached USER at field 856 on both. This verifies the guest selection
and input mapping, with no speed qualification implied. For a private
synthetic-disc regression set `TOP_NGCD_BIOS_DIR` to the firmware directory
and run `cargo test --release -p top-run --bin top-run universe_cdz_reads_qualification_disc_after_card_reopen -- --ignored`.

**Common data-disc handoff.** After the media link supplies a data TOC, the
firmware recognizes an eligible volume, reads its boot manifest `IPL.TXT`,
and uses the filename types and area/bank/offset directives to load program
DRAM, sprite, fix, PCM and Z80 RAM. Sector data can arrive in program DRAM
through decoder DMA, with the CPU or further DMA responsible for the
upload destinations. Restore normal device ownership, establish guest
vectors, and invoke the first game USER entry at $0122. The reference
boot material includes an owner test where adding ABS.TXT, BIB.TXT and
CPY.TXT made an otherwise identical test disc boot in MAME 0.285
with CDZ BIOS. That observation establishes the tested firmware path
and fixture, with protection policy and minimum files per firmware
owned by the CD spec. [Desk], [Loading], [FMV-source], [HK97], [U-0712]
(single-source (owner's homebrew and MAME run) for the observed handoff).

## 7. Built-in memory card

Each console has one 8 KiB internal backed SRAM for all games. The canonical
68000 aperture is $800000–$803FFF. Address $800001 is the first card byte,
$803FFF the last. Odd byte reads return data, even byte reads return $FF,
and an aligned word reads $FFxx. Word writes store the low byte. Geolith
also aliases even byte writes to the same index and repeats the aperture
through $BFFFFF. NeoCD and MAME ignore even byte writes. NeoCD mirrors
within $800000–$8FFFFF and MAME maps only the canonical window. FBNeo accepts odd bytes in a
$4000-byte subrange of each $20000-byte interval. Keep
Geolith's writes/mirrors pending confirmation. The board card is
independent from the $D00000 region and from cartridge card switches.
[G-map], [N-card], [M-map], [F-card], [Card], [SNK] pp. 12–14, 25, [U-0702]
(consensus for size, base, read lanes and word writes, single-source
(Geolith) for the even writes and full mirror, official for built-in
persistence and shared menu).

**Demo policy.** Begin with the existing card image for that console profile,
or a blank zeroed 8 KiB image. Formatting and game allocation belong to
guest firmware. Persist one image per console profile, shared by disc
titles and unaffected by eject or reset. Keep speculative writes in
emulated state until committed by the host. Geolith seeds guest settings
on a fresh Universe BIOS card, and its libretro adapter uses a content
name to find backup RAM. The demo leaves fresh-card formatting and
guest region/mode to the guest with any initial profile policy decided
in ADR-0016. SNK documents data retention without power for the original
hardware. Host wall time has no role in this emulated card. [G-reset],
[G-load], [N-card], [M-map], [Card], [SNK] pp. 12–14, 25
(demo policy except stated implementation/hardware observations).

## 8. Firmware inventory and region rows

Firmware SHA-1 is over the file bytes. The paired MAME and NeoCD stock
names below were confirmed as exact 16-bit byte-order aliases by hashing
both byte layouts. The canonical firmware identity should be derived from
the normalized image and include the selected board and guest configuration
profile. The load contract always recognizes the content by hash, with
human filenames given as lookup hints. [Corpus], [M-BIOS], [N-BIOS],
[N-catalog] (consensus for recognized stock firmware families and array
format, single-source (corpus) for the paired-file comparison).

| System firmware, 512 KiB | SHA-1 | Verification or catalog citation |
|---|---|---|
| FRONT-SP1, `front-sp1.bin` | `53bc1f283cdf00fa2efbb79f2e36d4c8038d743a` | [Corpus], [M-BIOS], [N-catalog]. |
| FRONT-SP1 byte-order alias, `neocd_f.rom` | `a5f4a7a627b3083c979f6ebe1fabc5d2df6d083b` | [Corpus], [N-catalog]. |
| TOP-SP1, `top-sp1.bin` | `235f4d1d74364415910f73c10ae5482d90b4274f` | [Corpus], [M-BIOS], [N-catalog]. |
| TOP-SP1 byte-order alias, `neocd_t.rom` | `cc92b54a18a8bff6e595aabe8e5c360ba9e62eb5` | [Corpus], [N-catalog]. |
| Top prototype v0.02, `prototype_neocd_ver_0.02.bin` | `58f966724778d56c9c099c452e33e2264b5e1c0e` | [Corpus], [M-BIOS]. |
| TOP-SP1-2 / TOP-SP1-3 | Unknown | Photographed markings in [ROM]. The reported TOP-SP1-2 dump attempt supplies no validated hash. No verified corpus member. [Late], [U-0700] |
| TOP-SPD, `neocd.bin` | `7bb26d1e5d1e930515219cb18bcde5b7b23e2eda` | [Corpus], [M-BIOS], [F-catalog] (CRC32), [N-catalog]. |
| TOP-SPD byte-order alias, `neocd_z.rom` | `b0f1c4fa8d4492a04431805f6537138b842b549f` | [Corpus], [N-catalog]. |
| Universe BIOS CD 3.2, `uni-bioscd32.rom` | `5158b728e62b391fb69493743dcf7abbc62abc82` | [Corpus], [M-BIOS], [F-catalog] (CRC32). |
| Universe BIOS CD 3.3, `uni-bioscd.rom` / `uni-bioscd33.rom` | `5142f205912869b673a71480c5828b1eaed782a8` | [Corpus], [M-BIOS], [F-catalog] (CRC32), [N-catalog]. |
| SMKDan front 0.07b, `neocd_sf.rom` | `4a94719ee5d0e3f2b981498f70efc1b8f1cef325` | [Corpus], [N-catalog]. |
| SMKDan top 0.07b, `neocd_st.rom` | `19729b51bdab60c42aafef6e20ea9234c7eb8410` | [Corpus], [N-catalog]. |
| SMKDan CDZ 0.07b, `neocd_sz.rom` | `6a947457031dd3a702a296862446d7485aa89dbb` | [Corpus], [N-catalog], [F-catalog] (CRC32). |
| SMKDan top and CDZ 0.07 release | Unknown | Patch family in [SMK], signatures in [N-BIOS]. No SHA-1 in the pinned manifests, and no verified corpus member. |

**Auxiliary ROM.** The 128 KiB `000-lo.lo` (SHA-1
`5992277debadeb64d1c1c64b0a92d9293eaf7e4a`) supplies the LSPC sprite
vertical zoom lookup for every board and every system firmware. MAME lists it in both CD sets. Geolith's front/top configuration gets it from `neocdz.zip`
even though the BIOS comes from `neocd.zip`. NeoCD synthesizes
its table. Require the hashed image for the proposed profile with
no inferred substitute. [ROM], [Corpus], [M-BIOS], [G-load],
[N-map] (consensus for the CD LSPC lookup and M-NGCD policy for
its input image).

Stock CD nationality is board input and firmware interprets it.
The photographed top-board country table and Geolith map put Japan, USA, Europe
at low nibble $F, $E, $D of the high byte of $FF011C. Asia is an
unverified frontend choice and Geolith aliases it to Europe there.
Universe BIOS CD has its own guest settings that can override visible
nationality and mode. Geolith's fresh card convenience writes come from
the frontend region and use its CDZ system selection. These do not
establish hardware straps and must not silently overwrite an existing
card. [G-reg], [G-reset], [M-BIOS], [F-reg], [Universe], [Country straps], [U-0713]
(single-source for the top strap table / Geolith readback, guest behavior
and historical distribution where cited).

| Board × compatible firmware | Region rows with evidence | Override-only or still unqualified |
|---|---|---|
| Front × FRONT-SP1 | Japan stock family and Geolith board profile | US/Europe/Asia overrides. No stock front export board established. [Boards], [ROM], [Distribution], [G-load] |
| Early top × TOP-SP1 | Japan, USA and Europe top-loader region choices, with explicit strap values in Geolith's top-board documentation | Asia aliases Europe. Regional PCB/hash binding beyond the known early TOP-SP1 needs confirmation. [ROM], [G-reg], [Distribution] |
| Late top × TOP-SP1-2/3 | Late physical ROM markings, Japan/US/Europe possible through the top-board interface | Exact shipped board × hash × region rows unqualified. Running early TOP-SP1 on this row is an explicit override. [ROM], [Late], [U-0700], [U-0713] |
| CDZ × TOP-SPD | Japan stock; MAME/FBNeo provide CDZ export options | US/Europe/Asia overrides. MAME's US set name establishes an emulated choice only. [ROM], [Distribution], [M-BIOS], [F-catalog], [F-reg] |
| CDZ × Universe BIOS CD 3.2/3.3 | Firmware support in MAME and FBNeo for both; Geolith profiles 3.3 as CDZ. Region chosen by guest options. | Exact 3.2 vs 3.3 guest region and card defaults are unqualified here. [M-BIOS], [F-catalog], [G-load], [Universe] |
| Front / top × Universe BIOS CD 3.3 | Published install and CD-player support on front/top mechanisms. Preserve the chosen mainboard with its native drive interface and use the guest region menu. | Separate early/late traces and 3.2 coverage still needed. Geolith's CD Universe selection models a CDZ and is insufficient evidence of other pairings. [Universe], [G-load], [U-0712] |
| Front / early top / CDZ × matching SMKDan | Firmware authorship and mechanism-targeted mods, and the 0.07b hashes above | Modified guest execution and region override rows, with late top and mismatched mechanisms unqualified. [SMK], [N-BIOS], [F-catalog] |
| Top prototype × early-model experiment | MAME's prototype catalog | Hardware board and region unknown. Explicit diagnostic override only. [M-BIOS], [U-0700] |

**Corpus verification.** Members were verified against the hashes above. Universe BIOS CD 3.2 and 3.3 were verified. Late-top and SMKDan 0.07 remain unqualified. [Corpus], [U-0714].

## 9. Acceptance points and ADR-0016

- A reset reads SSP and PC from BIOS even when underlying vector RAM has
  different data. A BIOS read followed by a DRAM write under the overlay
  has the read and write reach their corresponding views. The two vector-select strobes affect the next read.
  Exercise the upper address aliases and byte-lane cases in §1 separately.
  [G-map], [G-reset], [M-map].
- Exercise each upload area with distinct bank values and data per lane.
  Check the selected-but-unrequested CPU case, Z80 hold/release, and
  DMA to mapped RAM with a request clear. With source $1234, check both
  full-width expansion outputs and narrow destination bytes for $FC2D
  and $E2DD, then clear DMA and try an unsupported program and zero count.
  [G-upload], [G-reg], [G-DMA].
- Use t−1/t/t+1 traces around decoder completion, simultaneous CD IRQs,
  VBlank enable after a masked edge, and sound NMI vs. Z80 latch access.
  Assert the selected vector, remaining pending bits and decoder flags
  independently. [G-IRQ], [G-sector], [G-DMA-end], [G-Z80].
- For each admitted firmware row verify hash and byte order, observe
  return to the player with no disc and lid open, then use a synthetic
  data-disc fixture to exercise file dispatch and USER handoff. Compare
  an owner homebrew streaming trace only with the same profile and
  reference options stated. Exercise one persisted card across two
  titles. [Corpus], [Boot], [Desk], [FMV-run], [SNK].

ADR-0016 must choose the master timebase and exact drive conversion,
the visibility and tie ordering of CPU/IRQ/raster/DMA/sound strobes,
and specify reset and serialization for the corresponding pending state. It also must
define supported vs. override-only firmware rows, raw and normalized hash
identity, integrity eligibility for guest mods and any registered options,
and card profile scope and commit semantics. The no-media boot fixture
must exercise the same board registers as mounted boot and run the real
selected firmware. Milestone.

## Evidence index

### Geolith

- **G-options** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro_core_options.h:339-381`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:776-802`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1151-1172`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1912-1978`.
- **G-clock** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:48-54`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:759-826`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.h:68-69`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_mixer.c:40-54`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1057-1068`.
- **G-sector** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:232-237`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1759-1824`.
- **G-map** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1462-1742`.
- **G-reg** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:983-1286`.
- **G-reset** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:482-536`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:732-756`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1982-2072`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:233-242`.
- **G-Z80** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:51-60`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:130-242`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:268-306`.
- **G-upload** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1288-1426`.
- **G-pal** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_lspc.c:400-439`.
- **G-LSPC** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_lspc.c:1012-1044`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:771-800`.
- **G-IRQ** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c:1339-1366`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c:1280-1286`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:150-189`.
- **G-DMA** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:651-980`.
- **G-DMA-end** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_lc8951.c:236-248`.
- **G-drive** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:114-120`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:318-381`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:432-448`.
- **G-input** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:232-258`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:306-420`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:481-514`.
- **G-save** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:378-405`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:433-462`.
- **G-load** `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:204-240`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1193-1270`, `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1315-1333`.

### neocd_libretro

- **N-clock** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/timer.h:13-38`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/audio.cpp:18-38`.
- **N-map** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:26-45`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:76-104`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:184-253`.
- **N-reset** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/neogeocd.cpp:76-104`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:148-170`.
- **N-Z80** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/z80intf.cpp:8-82`.
- **N-Sound** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_z80comm.cpp:10-45`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/timergroup.cpp:216-228`.
- **N-input** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_input.cpp:5-43`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_input.cpp:52-136`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/libretro_input.cpp:98-128`.
- **N-pal** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_paletteram.cpp:5-27`.
- **N-card** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_backupram.cpp:5-27`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:193-195`.
- **N-IRQ** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/neogeocd.cpp:195-252`.
- **N-masks** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/neogeocd.h:86-104`.
- **N-timers** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/timergroup.cpp:14-67`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/timergroup.cpp:165-214`.
- **N-registers** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_cdintf.cpp:13-22`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_cdintf.cpp:75-402`.
- **N-upload** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_mapped.cpp:5-167`.
- **N-DMA** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:255-356`, `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:365-600`.
- **N-DMA-end** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/lc8951.cpp:376-382`.
- **N-BIOS** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/bios.cpp:149-288`.
- **N-catalog** `ref: neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:README.md:41-74`.

### MAME

- **M-clock** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.h:32-40`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo_spr.h:9-15`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1924-1960`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:1083-1092`.
- **M-map** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:157-170`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:845-935`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:988-993`.
- **M-base** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1016-1033`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1709-1720`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1748-1756`.
- **M-Z80** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:955-979`.
- **M-Sound** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:885-889`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1002-1006`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1954-1958`.
- **M-IRQ** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:862-863`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:938-945`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:1006-1067`.
- **M-registers** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:179-398`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:483-523`.
- **M-upload** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:268-315`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:410-481`.
- **M-DMA** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:527-530`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:580-836`.
- **M-CD** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1117-1141`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1160-1173`, `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1224-1256`.
- **M-BIOS** `ref: MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:1126-1176`.

### FBNeo

- **F-clock** `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:86-87`, `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:4278-4286`, `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:4915-4952`.
- **F-reg** `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:3351-3580`.
- **F-IRQ** `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:1825-1899`, `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:4718-4740`, `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:5195-5217`.
- **F-DMA** `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:2662-2701`, `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:2949-3216`.
- **F-card** `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:2563-2579`, `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:4154-4165`.
- **F-Speed** `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:5288-5295`.
- **F-catalog** `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/d_neogeo.cpp:2010-2029`.

### Board, firmware and bench material

- **Sanyo** LC8953, ENN3411B, pp. 1, 5–6 and 8. Manufacturer datasheet, independent of Neo Geo CD board wiring.
- **SNK** Neo Geo CD instruction booklet, top loader T1-CDP, pp. 8–17 and 25. Manufacturer user instructions.
- **Corpus** ZIP central directory and streaming member verification on 2026-12-11. The §8 hashes identify the byte streams. Static board-transaction observations use the same normalized images.
- **Desk** archived project notes, `7928a1d1da4e0d0620e85539629aee9c7418306f:knowledge/platforms/neo-geo-cd.md:9-43,100-112`. The adjacent `knowledge/platforms/neo-geo.md` is principally AES/MVS and supplies no independent CD bus or startup measurements for this spec.
- **FMV-source / FMV-run** Owner's `archived Neo Geo CD homebrew reference@0fc8cef97b705b71084c2ef0189ed3e093791dff:src/main.asm:35-62,112-130,173-210`, `docs/architecture.md:75-104`, and `docs/benchmarks.md:19-35`.
- **HK97** Owner's `archived Neo Geo CD port reference@bf74576a5fc2f258d3ff4b73f6f3f0464b020cb4:Makefile:44,130-133` and `tests/smoke.sh:2-41`.
- **Wiki archive** archived project notes `references/text/neogeodev-wiki/`, including 68k memory map, DRAM, PSRAM, mapped registers, loading files, BIOS RAM, joypad, palette and watchdog notes. The linked wiki pages also cover board photographs, DMA and additional system details.

[G-options]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/libretro/libretro_core_options.h#L339-L381
[G-clock]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L48-L54
[G-sector]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L232-L237
[G-map]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L1462-L1742
[G-reg]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L983-L1286
[G-reset]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L482-L536
[G-Z80]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_z80.c#L51-L60
[G-upload]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L1288-L1426
[G-pal]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_lspc.c#L400-L439
[G-LSPC]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_lspc.c#L1012-L1044
[G-IRQ]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_m68k.c#L1339-L1366
[G-DMA]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L651-L980
[G-DMA-end]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_lc8951.c#L236-L248
[G-drive]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L114-L120
[G-input]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/libretro/libretro.c#L232-L258
[G-save]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L378-L405
[G-load]: https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L204-L240
[N-clock]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/timer.h#L13-L38
[N-map]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory.cpp#L26-L45
[N-reset]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/neogeocd.cpp#L76-L104
[N-Z80]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/z80intf.cpp#L8-L82
[N-Sound]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_z80comm.cpp#L10-L45
[N-input]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_input.cpp#L5-L43
[N-pal]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_paletteram.cpp#L5-L27
[N-card]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_backupram.cpp#L5-L27
[N-IRQ]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/neogeocd.cpp#L195-L252
[N-masks]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/neogeocd.h#L86-L104
[N-timers]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/timergroup.cpp#L14-L67
[N-registers]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_cdintf.cpp#L13-L22
[N-upload]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_mapped.cpp#L5-L167
[N-DMA]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory.cpp#L255-L356
[N-DMA-end]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/lc8951.cpp#L376-L382
[N-BIOS]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/bios.cpp#L149-L288
[N-catalog]: https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/README.md#L41-L74
[M-clock]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeo.h#L32-L40
[M-map]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L157-L170
[M-base]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeo.cpp#L1016-L1033
[M-Z80]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L955-L979
[M-Sound]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeo.cpp#L885-L889
[M-IRQ]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L862-L863
[M-registers]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L179-L398
[M-upload]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L268-L315
[M-DMA]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L527-L530
[M-CD]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/shared/megacdcd.cpp#L1224-L1256
[M-BIOS]: https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L1126-L1176
[F-clock]: https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L86-L87
[F-reg]: https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L3351-L3580
[F-IRQ]: https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L1825-L1899
[F-DMA]: https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L2662-L2701
[F-card]: https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L2563-L2579
[F-Speed]: https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L5288-L5295
[F-catalog]: https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/d_neogeo.cpp#L2010-L2029
[DRAM]: https://wiki.neogeodev.org/index.php/DRAM
[Front PCB]: https://wiki.neogeodev.org/index.php/CDROM-2_board
[CDZ PCB]: https://wiki.neogeodev.org/index.php?title=CDZ&oldid=4971
[Chip survey]: https://wiki.neogeodev.org/index.php/Category:Chips
[Board survey]: https://www.neogeocdworld.info/html/fiche/cartes.htm
[Country straps]: https://www.neogeocdworld.info/medias/pdf/mod_krau.pdf#page=1
[Boards]: https://wiki.neogeodev.org/index.php?title=CD_hardware_versions&oldid=8764
[ROM]: https://wiki.neogeodev.org/index.php/System_ROM
[LC8953]: https://wiki.neogeodev.org/index.php/LC8953
[LC98000]: https://wiki.neogeodev.org/index.php/LC98000
[Sanyo]: https://manuals.plus/m/c5322c995be37ddadc75e13c9a77ad19dd309b20a266f3ba92178bd677830de1
[SNK]: https://media.gamemedium.com/Neo-Geo-CD-Manual-Consall.pdf
[Vectors]: https://wiki.neogeodev.org/index.php/68k_vector_table
[Map]: https://wiki.neogeodev.org/index.php/68k_memory_map
[Registers]: https://wiki.neogeodev.org/index.php/Memory_mapped_registers
[Timing]: https://wiki.neogeodev.org/index.php/Display_timing
[Framerate]: https://wiki.neogeodev.org/index.php?title=Framerate&oldid=5921
[Clock]: https://wiki.neogeodev.org/index.php/Clock
[Watchdog]: https://wiki.neogeodev.org/index.php/Watchdog
[Z80]: https://wiki.neogeodev.org/index.php/Z80
[Pad]: https://wiki.neogeodev.org/index.php/Joypad
[Boot]: https://wiki.neogeodev.org/index.php/Boot_process
[Loading]: https://wiki.neogeodev.org/index.php/Loading_files
[Card]: https://wiki.neogeodev.org/index.php/Memory_card
[Late]: https://github.com/libretro/neocd_libretro/issues/96
[Universe]: https://consolemods.org/wiki/Neo_Geo:UNIVERSE_BIOS_(UniBIOS)
[SMK]: https://smkdan.eludevisibility.org/ngcd/
[Distribution]: https://en.wikipedia.org/wiki/Neo_Geo_CD
[Corpus]: #8-firmware-inventory-and-region-rows
[Desk]: #board-firmware-and-bench-material
[FMV-source]: #board-firmware-and-bench-material
[FMV-run]: #board-firmware-and-bench-material
[HK97]: #board-firmware-and-bench-material
[U-0700]: ../../unknowns/U-0700-ngcd-board-and-late-top-firmware.md
[U-0701]: ../../unknowns/U-0701-ngcd-bus-decode-and-open-bus.md
[U-0702]: ../../unknowns/U-0702-ngcd-card-mirror-and-write-lanes.md
[U-0703]: ../../unknowns/U-0703-ngcd-board-clock.md
[U-0704]: ../../unknowns/U-0704-ngcd-irq-controller.md
[U-0705]: ../../unknowns/U-0705-ngcd-upload-ownership.md
[U-0706]: ../../unknowns/U-0706-ngcd-reset-and-watchdog.md
[U-0707]: ../../unknowns/U-0707-ngcd-z80-sound-latch.md
[U-0708]: ../../unknowns/U-0708-ngcd-dma-program-semantics.md
[U-0709]: ../../unknowns/U-0709-ngcd-dma-bus-timing.md
[U-0710]: ../../unknowns/U-0710-ngcd-oversized-decoder-dma.md
[U-0711]: ../../unknowns/U-0711-ngcd-empty-drive-and-lid.md
[U-0716]: ../../unknowns/U-0716-mechanism-states-and-boot.md
[U-0712]: ../../unknowns/U-0712-ngcd-firmware-boot-traces.md
[U-0713]: ../../unknowns/U-0713-ngcd-firmware-region-matrix.md
[U-0714]: ../../unknowns/U-0714-ngcd-unverified-firmware-inventory.md
