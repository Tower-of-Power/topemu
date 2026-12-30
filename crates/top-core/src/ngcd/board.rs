// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD board and system bus — LC8953/LC98000 DMA and IRQ controller, 68000/Z80 decode, clocks, upload apertures and the built-in card.
//!
//! # Used in
//!
//! Neo Geo CD front loader (CDROM-2 board, FRONT-SP1), early top loader
//! (NEO-CDM3-1/NEO-CDM3-2, TOP-SP1), late top loader (NEO-CDM4 family,
//! TOP-SP1-2/TOP-SP1-3) and CDZ (NEO-CDC1-1, TOP-SPD). The drive and sector
//! decoder are documented in `crates/top-core/src/ngcd/drive.rs` and
//! `crates/top-core/src/ngcd/decoder.rs`; interrupts in
//! `crates/top-ngcd/src/irq.rs`; DMA programs in
//! `crates/top-core/src/ngcd/dma.rs`; the firmware catalogue in
//! `crates/top-content/src/firmware/ngcd.rs`.
//!
//! # Overview
//!
//! Draft for M-NGCD, the NGCD board module
//! (`crates/top-core/src/ngcd/board.rs`), 2026-12-11. This is the clean-room
//! contract for the 68000 and Z80 buses, board clocks, interrupts, DMA,
//! firmware boot and persistent card. The CD companion owns drive packets,
//! decoder internals, media and copy protection. The LSPC and YM2610 companions
//! own their chip internals. Confidence applies to the observation cited.
//! **Demo policy** is a deterministic project choice pending hardware evidence.
//!
//! ## 0. Board profiles and evidence
//!
//! ```text
//! Board profile                                     System ROM family                                               DMA and IRQ controller                                                                                    Evidence
//! Front loader, CDROM-2 production board            FRONT-SP1                                                       LC8953                                                                                                    [1], [2], [3], [4] (single-source (NeoGeo Development Wiki) for the front PCB chip inventory and single-source (neocd_libretro) for the front mode report)
//! Early top loader, NEO-CDM3-1 / NEO-CDM3-2 family  TOP-SP1                                                         LC8953, photographed on NEO-CDM3-2                                                                        [1], [3], [5], [6] (hw-measured for the photographed and inventoried board markings)
//! Late top loader, NEO-CDM4 family                  TOP-SP1-2, with a photographed TOP-SP1-3 marking also reported  LC98000 family                                                                                            [1], [3], [7], [U-0700] (hw-measured for pictured markings, single-source (NeoGeo Development Wiki) for replacement identification)
//! CDZ, NEO-CDC1-1                                   TOP-SPD                                                         LC8953-compatible DMA programming at the bus interface. Exact package implementing DMA/IRQ remains open.  [1], [8], [3], [5], [9], [U-0700] (single-source (NeoGeo Development Wiki) for CDZ programs and package inventory)
//! ```
//!
//! The board inventory places **NEO-CDM3-2 under early top loading** and lists
//! CDROM-1 and CDROM-2 under front loading. Use the enclosure/mechanism and PCB
//! marking as separate identifiers. The inventory also lists the later
//! top-loader NEO-CDM5-1. Its exact ROM/controller pairing remains unqualified
//! here. \[1], \[3], \[5], \[6], [U-0700] (single-source (`NeoGeo` Development
//! Wiki)).
//!
//! Geolith supplies the default compatibility behavior. Comparisons are against
//! the pinned sources at the end. This is a source comparison and a limited
//! static firmware inspection. It includes no emulator runtime trace or new
//! hardware measurement. The Geolith CD Speed Hack (patches busy waits to
//! `STOP`), CD DMA Length Limit (rewrites a BIOS upload length), Skip CD
//! Loading (fast-forward through predicted loading) and 68000 overclock are all
//! off for the contract. Its CD RAM-copy suppression of blank vectors is
//! unconditional in this revision and is excluded as a compatibility
//! workaround. Geolith's source names Double Dragon as the title that crashes
//! without it, so that crash is the expected regression of this contract
//! ([U-0708]). `NeoCD`'s CDZ recognition and some modified-ROM checksum patches
//! can apply independently of its speed option. `FBNeo` carries its own BIOS, DMA
//! and loading changes. \[10], \[11], \[12], \[13], \[14] (single-source per
//! implementation).
//!
//! # Register / port map
//!
//! ## 1. Memory and I/O decoding
//!
//! Addresses are hexadecimal, inclusive and 24-bit on the 68000 data/program
//! bus. Byte and aligned word accesses below are independent strobes. A
//! longword is two word cycles in big-endian order. Odd word/long accesses
//! raise the 68000 address-error exception. Interrupt acknowledge occupies CPU
//! space (§3). \[15], \[16], \[17] (consensus for the bus model).
//!
//! ```text
//! 68000 range      Width, alias and unmapped behavior                                                                                                                                                                                                                                                                                                             Evidence
//! $000000–$00007F  First 128 bytes of the 2 MiB program DRAM. Byte and word reads select system ROM or DRAM, while writes always reach DRAM. System ROM is selected before reset vector fetch. `$3A0003` selects ROM and `$3A0013` selects RAM on an odd byte write.                                                                                              [16], [18], [17] (consensus on overlay and underlying RAM, single-source (Geolith) on switch strobes for CD)
//! $000080–$1FFFFF  Linear byte/word program DRAM. $100000–$10FFFF is conventional work RAM inside the same array, including BIOS reservation $10F300–$10FFFF. $110000–$1FFFFF is distinct storage.                                                                                                                                                                [16], [19], [17], [20] (consensus)
//! $200000–$2FFFFF  Unused. Reads $FF/$FFFF, writes ignored.                                                                                                                                                                                                                                                                                                       [16], [19], [U-0701] (consensus for modeled reads)
//! $300000–$39FFFF  Controller ports, sound mailbox, watchdog kick and status as listed below. Geolith uses the exact listed addresses. Its undefined accesses return $FF/$FFFF or ignore writes.                                                                                                                                                                  [16], [19], [21], [U-0701] (single-source (Geolith) for exact decode)
//! $3A0000–$3BFFFF  System-latch strobes below, exact odd bytes in Geolith. Reads $FF/$FFFF. Other writes ignored.                                                                                                                                                                                                                                                 [16], [19], [21], [U-0701] (single-source (Geolith) for extent/width)
//! $3C0000–$3FFFFF  LSPC at $3C0000–$3C000E on aligned word addresses. Geolith also treats an even-address byte write as a word with the byte duplicated on both lanes, with byte reads returning $FF and odd byte writes ignored. Reads at offsets $0/$2/$8/$A return VRAM data, $4/$C return modulo and $6/$E return mode. The rest falls through to $FF/$FFFF.  [16], [19], [21], [U-0701] (single-source (Geolith) for byte behavior and decode)
//! $400000–$7FFFFF  One selected 8 KiB palette bank, mirrored every $2000, two banks and 16 KiB total. Aligned words read/write both lanes. Byte reads use A0. A byte write stores the byte in both halves of the addressed word (LSPC §4). $3A000F and $3A001F select bank 1 and 0, respectively.                                             [16], [22], [19], [23], [21], [U-0701] (consensus for banking and word data, consensus of the wiki and MAME on byte writes, inferred for CD, U-0734, consensus with MAME on mirror extent)
//! $800000–$BFFFFF  8 KiB built-in card on an 8-bit bus, decoded every $4000 in Geolith. §7 specifies lane behavior and reference differences.                                                                                                                                                                                                                     [16], [24], [17], [U-0702] (single-source (Geolith) for full mirror extent)
//! $C00000–$CFFFFF  Read-only system ROM, $80000 bytes mirrored at $C80000. Byte and word reads, writes ignored. Zoom ROM has no CPU mapping here.                                                                                                                                                                                                                 [16], [19], [17], [3] (consensus)
//! $D00000–$DFFFFF  Geolith exposes volatile-in-CD 64 KiB SRAM at $D00000 mirrored every $10000, byte/word, writable after $3A001D and until $3A000D. MAME treats this as an unmapped read, NeoCD reports a bus error and maps no RAM there. Keep Geolith's model for now, independent of the built-in card.                                                       [16], [25], [17], [19], [U-0701] (single-source (Geolith))
//! $E00000–$EFFFFF  Upload aperture. §5.1 gives each target's lanes, gating, wrap and unselected reads.                                                                                                                                                                                                                                                            [26], [27], [28] (consensus for aperture and selectors)
//! $F00000–$FFFFFF  Decode CD register slots by low nine bits in Geolith, including aliases below $FF0000 and above $FF01FF. Undecoded byte slots read zero and ignore writes. Word registers have explicit handlers, with other words split high byte then low byte.                                                                                              [29], [16], [19], [17], [U-0701] (single-source (Geolith) for full alias range)
//! ```
//!
//! `NeoCD`'s source notes bus faults above palette/card and across several high
//! ranges, and decodes I/O with broader mirrors. MAME shares the palette mirror
//! extent but limits CD registers to $FF0000–$FF01FF, defines some unmapped
//! reads using the current instruction fetch and inherits base-system aliases.
//! Keep Geolith decode and fill values until the board-specific results are
//! known. The cartridge-side behavior does not determine CD board holes. \[19],
//! \[17], \[21], [U-0701] (single-source per implementation).
//! ### 1.1 System I/O and controls
//!
//! ```text
//! Address                                          Access
//! $300000 B R, $340000 B R                         Pad 1 and 2. Bits 0–7 are Up, Down, Left, Right, A, B, C, D, active low. An idle or disconnected pad gives $FF. Geolith duplicates the pad byte in both word lanes at those addresses.
//! $300001 B R/W, $300000 W W                       DIP/status byte on read, $FF with frontend switches inactive. Any odd byte or aligned word write kicks the watchdog. A word read uses the pad duplication rule.
//! $300081 B R                                      System type/status. Geolith clears bit 6 in CD mode, with bit 7 high in its idle frontend.
//! $320000 B R/W, W W                               Sound result on byte read. Send the byte or the high byte of an aligned word on write. In Geolith a word read at $320000 falls through to $FFFF.
//! $320001 B R                                      Status A from the frontend. Geolith idle result $07 absent service/extra coins.
//! $380000 B R, W R                                 Status B. Bits 0–3 are P1 Start, P1 Select, P2 Start, P2 Select, active low. Geolith duplicates the byte for word reads. MAME forces the internal-card status inputs inactive.
//! $380051 B W                                      No board response to the cartridge RTC control write in Geolith.
//! $3A0001 / $3A0011 B W                            Clear / set the LSPC shadow control.
//! $3A0003 / $3A0013 B W                            Select BIOS / DRAM vector reads.
//! $3A000D / $3A001D B W                            Lock / unlock the modeled $D00000 SRAM.
//! $3A000F / $3A001F B W                            Palette bank 1 / 0.
//! $3A0005, $3A0007, $3A0009, $3A000B and +$10 B W  Cartridge card and fix/SM1 selectors have no effect in Geolith CD mode.
//! ```
//!
//! The top-loader front panel has separate P1 and P2 sockets, P1 on the left.
//! The pad bits and Start/Select positions agree with the CD controller maps.
//! Word padding, status defaults, alias decoding and system strobes use
//! Geolith. Controller directions are independent input pins at the board
//! boundary. Neutralizing opposite directions is Geolith frontend policy. \[30]
//! pp. 3–4 (official for the front panel), \[21], \[31], \[32], \[16], \[33],
//! \[34] (consensus for buttons and polarity, single-source (Geolith) for I/O
//! padding and status defaults).
//! ### 1.2 CD board register map
//!
//! B addresses below name an individual byte strobe. W addresses are aligned.
//! For a byte register on an odd address, an aligned word write reaches the low
//! lane through Geolith's fallback. Word-only registers do not respond to
//! single-byte strobes except where a byte slot is independently defined. The
//! decoder data and communications semantics belong to the NGCD drive/decoder
//! modules (`crates/top-core/src/ngcd/drive.rs`,
//! `crates/top-core/src/ngcd/decoder.rs`). \[29], \[35], \[36], \[34]
//! (single-source (Geolith) for access-width details).
//!
//! ```text
//! Address                                Access       Board effect
//! $FF0000                                W W          Stop transfer/play activity at the drive interface, clear active CD-DA and return to idle. The full machine/communications reset is separate.
//! $FF0002                                W W          Decoder and communication masks (§3).
//! $FF0004                                W R/W        VBlank mask and full word readback (§3).
//! $FF0006 / $FF0008 / $FF000A            W W          Startup writes accepted as inert in Geolith.
//! $FF000C / $FF000D / $FF000E / $FF000F  W/byte       $FF000F is CD IRQ status/ack (§3). Other slots inert in Geolith.
//! $FF0011 / $FF0015 / $FF0017            B            Inert writes, zero reads in Geolith.
//! $FF0061, $FF0064–$FF008E               B / W        DMA registers (§5.2).
//! $FF0101 / $FF0103                      B W / R/W    Decoder register select and data.
//! $FF0105                                B W          Upload target, low three bits (§5.1).
//! $FF0111 / $FF0115 / $FF0119            B W          Sprite-disable, fix-disable and output-enable controls respectively, each asserted by nonzero.
//! $FF011C                                W R          Configuration and lid state (§6).
//! $FF0121 / $FF0123 / $FF0127 / $FF0129  B W          Request sprite / PCM / Z80 / fix bus.
//! $FF0131 / $FF0133                      B W          Additional sprite / PCM releases in Geolith.
//! $FF0141 / $FF0143 / $FF0147 / $FF0149  B W          Release sprite / PCM / Z80 / fix bus.
//! $FF0161 / $FF0163 / $FF0165            B R / W / W  Drive response, command and link control.
//! $FF0167                                B R/W        Drive line status, zero/inert in Geolith.
//! $FF016D                                B W          Inert in Geolith. MAME and FBNeo model vector selection here.
//! $FF016F                                B W          Zero enables watchdog and clears elapsed count. A nonzero write disables it. MAME records the value as upload-write enable, but bypasses that gate.
//! $FF0181                                B W          Every write resets drive-link pointers and strobe. Nonzero permits communication IRQ events. Geolith's header comment says both CD interrupts need it, but its code gates only the communication IRQ; this spec follows the code.
//! $FF0183                                B W          Zero holds sound CPU reset/stop and resets YM2610. Nonzero reinitializes/releases the sound CPU in Geolith.
//! $FF0188 / $FF018A                      W R          CD-DA left/right sample taps, bit-reversed word, zero when inactive.
//! $FF01A1 / $FF01A3                      B W          Sprite bank 0–3 / PCM bank 0–1.
//! ```
//!
//! MAME models $FF011C differently, gates CD IRQs differently at $FF0181 and
//! uses a different CD register read fill. Keep the table as the Geolith
//! baseline. The electrical meanings of the inert setup slots, vector-select
//! conflict and upload-enable interpretation remain [U-0701], [U-0704] and
//! [U-0705]. \[29], \[36], \[37], \[34] (single-source per implementation).
//! ### 5.1 68000 upload aperture
//!
//! The board uses 7 MiB of program, sprite and PCM DRAM, plus separate 128 KiB
//! fix PSRAM and 64 KiB sound program RAM. The physical arrangement of the DRAM
//! packages varies by board. \[38], \[18], \[17], \[19] (consensus for
//! capacities, single-source (`NeoGeo` Development Wiki) for physical
//! organization).
//!
//! Let `o` be the byte offset from $E00000. Request and release writes are
//! strobes independent of the written byte and independently latched per
//! target. Selecting another area does not release an existing request. For CPU
//! access, selection and a request for the selected target must both match.
//! \[29], \[26], \[35], \[27] (consensus except request release aliases
//! $FF0131/$FF0133, single-source (Geolith)).
//!
//! ```text
//! $FF0105 low three bits  Target and bandwidth                   Index within RAM                                                                                    Request / release
//! 0                       4 MiB sprite, 16-bit, both byte lanes  $FF01A1 bits 1:0 select a 1 MiB bank. Index is bank × $100000 + `o`. No submirror.                  $FF0121 / $FF0141 or $FF0131
//! 1                       1 MiB PCM, 8-bit, odd/low lane         $FF01A3 bit 0 selects a 512 KiB bank. Index is bank × $80000 + `o / 2` rounded down. No submirror.  $FF0123 / $FF0143 or $FF0133
//! 4                       64 KiB Z80, 8-bit, odd/low lane        `(o >> 1) & $FFFF`, eight $20000-byte aliases                                                       $FF0127 / $FF0147
//! 5                       128 KiB fix, 8-bit, odd/low lane       `(o >> 1) & $1FFFF`, four $40000-byte aliases                                                       $FF0129 / $FF0149
//! 2, 3, 6, 7              Unselected                             None                                                                                                None
//! ```
//!
//! For the 8-bit targets, an even byte reads $FF and an aligned word reads
//! $`FFxx`. An even byte write is ignored and a word write contributes its low
//! byte. An unrequested or unselected area reads $FF/$FFFF and ignores writes.
//! For sprites, aligned words use big-endian lane order. Raw sprite bytes are
//! handed to the LSPC companion at the logical upload address. \[26], \[27],
//! the evidence index below (consensus for Geolith and `NeoCD`, with the MAME
//! divergences below).
//!
//! Geolith and `NeoCD` apply the request condition to CPU accesses. Geolith holds
//! Z80 execution immediately at the request strobe, and lets its own DMA access
//! the selected target without the CPU request gate. `NeoCD`'s DMA goes through
//! the mapped RAM handlers and observes that gate. MAME bypasses its global
//! upload write-enable check, accepts both byte strobes on several 8-bit upload
//! areas, bounds Z80 uploads to the first $20000 and can redirect a
//! Z80-selected write to PCM when the Z80 owns its bus. It transforms sprite
//! bytes for its rendering storage. `NeoCD`'s author also reports that requesting
//! sprite ownership blanks sprites on a real machine and that a released
//! aperture can show unstable bits. In Geolith the sprite and fix bus requests
//! do not change the separate video-disable latches. Keep the Geolith ownership
//! and lane rules for the baseline. Display and audio behavior while a bus is
//! taken, upper bank bits and physical BUSACK/DTACK timing remain [U-0705].
//! \[29], \[26], \[11], \[39], \[35], \[27], \[4], \[28] (single-source per
//! implementation or observation).
//!
//! # Behaviour and quirks
//!
//! ## 2. Clocks
//!
//! Sanyo documents the LC8953 divide-by-two clock output (official for the
//! chip, board wiring still open). \[40] p. 8, [U-0703].
//!
//! Each reference raster field has 384 pixel clocks per line and 264 lines.
//! Four master ticks per pixel give 1,536 ticks per line and 405,504 ticks per
//! field. There are exactly 202,752 68000 clocks, 67,584 Z80 clocks and 135,168
//! YM2610 input clocks in one field at the proposed divisors. \[41], \[42],
//! \[43], \[44] (consensus for the raster totals and 68000/Z80 clock ratios,
//! single-source (MAME) for explicit clock constant of YM2610 as master / 3,
//! consistent with Geolith's audio cadence).
//!
//! ```text
//! Evidence or profile                              Master Hz   68000 / 2   Z80 / 6    YM2610 / 3  Pixel / 4  Fields per second
//! Proposed for front, early top, late top and CDZ  24,168,000  12,084,000  4,028,000  8,056,000   6,042,000  125875/2112 = 59.599905303…
//! MAME's CD driver, by inheritance                 24,000,000  12,000,000  4,000,000  8,000,000   6,000,000  15625/264 = 59.185606060…
//! ```
//!
//! Geolith's 59.599484 is its AES frame-rate constant, reused for every non-MVS
//! system, so it is not CD-board evidence; the only CD-specific evidence is
//! `NeoCD`'s 24.168 MHz constant and its author's stopwatch reading below. The
//! proposed contract therefore departs from the rate Geolith implies (about 7
//! ppm). Geolith reports exactly the host decimal 59.599484 for every CD
//! profile, with the same 405,504 master ticks per field. Reading that decimal
//! as an exact rate implies 24,167,829.159936 Hz. It is consistent with the
//! wiki's 24,167,829 Hz **AES** figure, whose exact field ratio would be
//! 8055943/135168, and is 0.000421303… Hz below the proposed CD field rate.
//! Geolith's separate decoder timer constants are calculated using 24,000,000
//! and expressed in integer master ticks. They do not establish the crystal
//! frequency. `NeoCD` supplies an explicit 24,168,000 Hz timebase, and reports
//! about 59.5983 `VBlank` IRQs/s in a stopwatch observation without identifying
//! the board revision. `FBNeo` uses 15,625 lines/s and 264 lines with the 24 MHz
//! family CPU constants. \[41], \[45], \[42], \[46], \[43], \[47], \[48]
//! (single-source per reported timing). The wiki also lists 59.52 Hz with a
//! question mark for CD and no named-board source. \[49] (unknown).
//!
//! **Demo policy.** Prefer the Geolith CD cadence family. Use the explicit
//! `NeoCD` 24,168,000 Hz nominal for all four profiles pending per-board
//! measurement. Keep all ratios integer and derive raster, emulated chip time
//! and frontend pacing from that one clock. Drive/decoder event periods come
//! from the CD companion and require their own exact conversion. A region-only
//! override does not change the CD timing profile. Exact oscillator markings,
//! the audio clock and any PAL or board-specific variation remain [U-0703].
//! ### 3.1 Power, reset and watchdog
//!
//! - **Cold start.** Map BIOS vectors before reading SSP/PC. Initialize the
//!   program, sprite, PCM, fix and Z80 memories to zero for deterministic
//!   startup, then run the chosen guest firmware. Initial masks, upload
//!   selection/banks and DMA registers are clear. Keep the Z80 held for BIOS
//!   upload until released and keep the watchdog disabled initially. Apply
//!   persisted internal card before the first instruction. Zero RAM is an
//!   emulator initialization policy. \[18], \[50], \[17], [U-0706] (consensus
//!   for BIOS reset-vector source and cold RAM model, demo policy for ordering
//!   and held Z80).
//!
//! - **Warm board reset.** Re-select ROM vectors before the CPU reset, clear
//!   sound latches, reset Z80/YM2610 and LSPC control, clear CD requests, DMA
//!   and drive/decoder latches and restart the firmware's startup path. Clear
//!   the watchdog counter and preserve its enable state until firmware writes
//!   $FF016F. Preserve card and ordinary RAM arrays as in Geolith's warm
//!   reset. Reset both the request latch and its corresponding Z80 hold on the
//!   next boot. Geolith distinguishes board initialization from its reset path
//!   and leaves some local state out of its reset routines. `NeoCD` clears
//!   volatile RAM on its reset. A Geolith hard-reset flag also asserts level
//!   3, which uses the timer vector in CD mode. Leave this extra event out of
//!   the baseline pending board evidence. \[18], \[51], \[50], \[17], [U-0706]
//!   (single-source (Geolith) for reset scope, demo policy for coherent bus
//!   release and the extra pulse).
//!
//! - **Watchdog.** With $FF016F zero written, count from that strobe. A kick at
//!   $300001 or a word write at $300000 clears elapsed ticks. At 3,244,030
//!   master ticks since enable or kick, use the warm reset path. A nonzero
//!   enable-register write stops counting. `NeoCD` models approximately
//!   0.13516792 seconds on its clock. `FBNeo`'s timeout is cart-only. \[41],
//!   [29], \[16], \[18], \[42], \[35], \[47], \[52], [U-0706] (single-source
//!   (Geolith) for threshold and reset path).
//!
//! The SNK top-loader manual describes powering into the main menu, returning
//! there by a controller chord and restarting by Start. It documents both
//! A+B+C+Select for restarting and A+B+C+Start for ending/removing the disc,
//! with exceptions during loading. Treat the pad chords as guest actions
//! through the input bits. A host reset or power cycle is a separate board
//! event. \[30] pp. 9–12 (official).
//! ## 4. Sound CPU bus and mailbox
//!
//! Z80 program space $0000–$FFFF is one 64 KiB, byte-wide read/write RAM. The
//! 68000 can upload to every byte through §5.1. Port reads $08–$0B have no
//! effect on the CD memory map. The wiki suggests a possible write-protect
//! split at $F800 on real hardware. Geolith, `NeoCD` and MAME allow writing all
//! 64 KiB. \[39], \[53], \[54], \[55], [U-0707] (consensus for emulator RAM
//! behavior).
//!
//! ```text
//! Z80 I/O low byte  Read                                 Write
//! $00               Latest command, retained after read  Clear command to zero
//! $04 / $05         YM2610 A status / data               YM2610 A address / data
//! $06 / $07         YM2610 B status / data               YM2610 B address / data
//! $08–$0B           Zero, no banking effect              Enable command NMI
//! $0C               Zero                                 Replace result byte
//! $18               Zero                                 Disable command NMI
//! $C0               Zero                                 Clear command to zero
//! Others            Zero                                 Ignore
//! ```
//!
//! The high byte of the I/O address is ignored for the listed functions. An
//! upper-lane main-CPU command write replaces the command byte before pulsing
//! NMI. The pulse occurs only when the sound reset control permits operation
//! and the Z80 NMI gate is enabled. Masked commands still update the latch, and
//! enabling NMI alone raises no new pulse. A write to the result latch updates
//! the byte read by the 68000 at $320000 without a 68000 IRQ. The Z80 always
//! takes NMI at $0066. The YM2610 interrupt drives the maskable Z80 IRQ
//! independently, with the BIOS's interrupt mode selecting its entry. \[16],
//! \[39], \[53], \[54], \[55] (consensus for the two mailboxes and YM2610,
//! single-source (Geolith) for aliases $09–$0B/$C0 and the NMI pulse ordering).
//!
//! `NeoCD` delays posting by one master tick, uses only port $08 for NMI enable
//! and returns the result in the upper lane of a 68000 word read. MAME connects
//! the command latch's pending output to its NMI path and also uses the $08/$18
//! pair. Use the Geolith pulse at the command strobe, and make any scheduler
//! tie with the Z80 read or reset explicit in ADR-0016. During upload BUSREQ
//! withholds Z80 execution but does not stop YM2610 clocks. A board reset
//! disables NMIs. The Geolith $FF0183 sound-only controls leave its NMI enable
//! latch alone. NMI retention across holds, exact reset edges and port aliases
//! remain [U-0707]. \[56], \[53], \[54], \[57], \[39], \[41] (single-source per
//! implementation).
//! ## 5. Upload and DMA
//!
//! The LC8953 includes a programmable interrupt handler, 68000 bus-master
//! signals, high/low data strobes, and a one-channel DMA engine with a
//! 16-instruction microprogram, comparison and conditional jumps. The LC98000
//! is reported as the later compatible part. This documents the observable
//! transfers covered by the references. Its arbitrary instruction encoding and
//! wire timings remain [U-0708] and [U-0709]. \[40] pp. 1, 5–6 and 8 (official
//! for LC8953 features), \[5], \[7] (single-source (`NeoGeo` Development Wiki)
//! for board application and LC98000).
//! ## 6. Firmware startup and disc handoff
//!
//! The board runs the selected system ROM from its own reset vectors. Firmware
//! owns its tests, logo, player, media recognition and transfer setup. System
//! ROM contains the local startup graphics, sound data and Z80 program, so each
//! boot must support memory upload before the decoder delivers any disc data.
//! \[3], \[58], \[30] pp. 8–9, 15, \[18] (single-source (`NeoGeo` Development
//! Wiki) for contents and initial stages, official for player UI).
//! ### 6.1 Board responses during startup
//!
//! - A setup-time read of $FF0004 returns the last word written, even before a
//!   `VBlank`. Boot may write small values like $0001 during IRQ setup. The
//!   known enable pair remains $0030. Legacy setup slots at
//!   $FF0006/$FF0008/$FF000A accept writes independently of the decoded mask
//!   registers. $FF0017 and $FF0167 read zero in Geolith. \[29], \[35], \[34],
//!   [58] (single-source (Geolith) for placeholder returns).
//!
//! - For a closed mechanism, Geolith's $FF011C word is $DF00/$DE00/$DD00
//!   (Japan/US/Europe) on front/early top/late top, or $CF00/$CE00/$CD00 on
//!   CDZ. Low byte is zero. Its hardcoded mechanism bit 13 is zero for all
//!   profiles. The wiki identifies bit 13 as the front mechanism indicator and
//!   indicates reversed lid polarity on CDZ. `NeoCD` models reversed polarity
//!   too, with different fixed bits. MAME reads $EFFF or $EEFF on its Japan/US
//!   CDZ variants and does not sample a lid. \[29], \[35], \[36], \[59],
//!   [34], [U-0711] (single-source per implementation).
//!
//! - **Demo policy for opening/closing.** Keep Geolith's fixed bits and
//!   nationality encoding. Open changes only bit 12 relative to the closed
//!   result. Insert/eject/media-present are separate from the lid switch. On
//!   open, stop drive reading and CD-DA and let the link finish status
//!   exchanges without decoding a sector. On close with media the CD companion
//!   performs media detection. \[29], \[35], \[34], \[30] pp. 8–11, 15,
//!   [U-0711] (demo policy with single-source lid polarity).
//!
//! - **Demo policy for empty boot.** The drive link is operational with no
//!   disc. Initialize the link reset/strobe state and valid responses.
//!   Closed-empty and open both report **idle** status (`$0`) and zero tracks,
//!   matching cd.md and [U-0716]. Geolith starts in stopped only because its
//!   frontend always mounts a disc, and its TOC query moves idle to stopped
//!   only when the disc has tracks, so it gives no basis for "stopped" without
//!   media; status `$9` means stopped *with* a TOC. Preserve the Geolith
//!   first-track placeholder of 1 in the empty reply. If a BIOS boot status
//!   poll does not finish on idle, CORE1 records that as evidence for
//!   [U-0716]/[U-0711] rather than changing this policy silently. Idle
//!   communication events continue whenever enabled with no sector-ready
//!   events, no fabricated decoder data and silent $FF0188/$FF018A. A
//!   read/play request without accessible media leaves the drive nonplaying
//!   with an empty result through the CD interface. A BIOS-local upload or
//!   self-test DMA still works. Geolith initializes already mounted media to
//!   stopped and requires a disc path in its frontend. The closed-empty/open
//!   behavior above extends those observations, with exact response and
//!   spin-down ordering owned by the NGCD drive/decoder modules
//!   (`crates/top-core/src/ngcd/drive.rs`,
//!   `crates/top-core/src/ngcd/decoder.rs`). \[60], \[45], \[29], \[18],
//!   [61], \[30] p. 15, [U-0711] (demo policy).
//!
//! - Enable display and sound when their guest control writes arrive. The Z80
//!   request and reset are independent holds: upload can access the sound RAM
//!   during both, and running sound code requires both released. \[29], \[39],
//!   [28], \[17], \[3] (consensus on separate controls, demo policy for cold
//!   hold in §3.1).
//!
//! ### 6.2 Ordered outlines by firmware family
//!
//! The release-ROM startup observations below are a static inspection of the
//! listed hashes, following the reset entry and direct branches/calls until the
//! path needs conditional resolution. They establish accesses and some relative
//! order, with execution, tested-memory bounds, branch predicates and IRQ
//! ordering still to verify. The TOP-SP1 initialization order has an
//! independent wiki outline. Read the common handoff below after each row. the
//! evidence index below, \[58], \[3], [U-0712] (single-source for firmware
//! inspection and for the wiki outline).
//!
//! ```text
//! BIOS family                   Reset and local board services                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                To player / game dispatch
//! FRONT-SP1                     Reset into BIOS, stage video off and layers disabled, initialize decoder and drive, clear CD source enables and write the VBlank-mask setup value, read $FF011C, initialize local RAM and hold Z80 for upload. Front-loader code probes $FF0017/$FF0167. Its reference transfer set includes $FF89 decoder copy and $F2DD narrow copy.                                                                                                                                                                                                                                        Finish firmware-local media-independent uploads and bring up the player. A closed data disc continues through recognition and the common handoff. Front tray/eject status needs a physical trace. the evidence index below, [29], [35], [4], [3], [U-0711]
//! TOP-SP1 (early)               Set up CD auxiliary slots and link, disable video and layers, initialize decoder, gates and RAM, establish BIOS vectors, then upload firmware video and sound data with interrupt state controlled by firmware. The wiki reports $FF0006/$FF0008/$FF000A of $71FF/$0000/$7E40 and startup writes $07/$00 to $FF0015/$FF0017. Static inspection also found $FF0002 cleared, $FF0004 written $0001, and $FF0181 cleared before configuration reads.                                                                                                                             Restore interrupt/display operation and reach the main menu. On eligible game media, Start or the menu's game command dispatches the common handoff. the evidence index below, [58], [34], [30] pp. 8–10
//! Top prototype v0.02           Static prefix disables layers, initializes decoder and drive registers, reads $FF011C and selects DRAM vectors. Its startup access shape resembles the early top firmware.                                                                                                                                                                                                                                                                                                                                                                                                    Exact player and game-handoff behavior unverified. Keep this as a diagnostic override. the evidence index below, [59], [U-0712]
//! TOP-SP1-2 / TOP-SP1-3 (late)  Use the early top outline provisionally at the board interface. The wiki records late CDM4-family self-test copy $FE6D and byte expansion $F2DD. The boot checks and order of each late firmware revision remain unverified.                                                                                                                                                                                                                                                                                                                                                  Same target milestones as early top. A late-board/early-ROM override is a separate profile. No hash-identified native late image was located. [3], [5], [U-0700], [U-0712]
//! TOP-SPD (CDZ)                 Same early service groups, with $7E00 at $FF000A per register notes, and zero on the last decoder setup data write where the inspected front/top paths write $10. Read configuration, hold sound reset and load firmware assets, using CDZ transfer programs including $FE3D and $E2DD. Wait for stopped/ready or process lid-open state.                                                                                                                                                                                                                                     CDZ player and game recognition are guest code. A closed recognized game disc continues through CDZ firmware checks and the common handoff. the evidence index below, [34], [18], [5], the evidence index below
//! Universe BIOS CD 3.3 / 3.2    3.3 reset prefix switches the vector source, sets up video and kicks the watchdog. It reaches a CDZ-style player on supported mechanisms and exposes its own region/mode controls. Service the underlying board throughout, including geometry, reset, uploads and idle media link. The 3.2 prefix reads region early, sets up the decoder and masks, then saves $FF0004 around local fix, Z80, PCM and sprite uploads. It holds and releases $FF0183 around the Z80 upload. Both revisions reach the settings menu on an empty CDZ with a blank card (see the trace below).  Reach the guest player's menu. Its own game selection/patches lead to the common ISO/upload path when appropriate. Keep guest configuration in the shared card. Geolith's initial card customization is an emulator choice. the evidence index below, [62], [18], [61], [12], [59], [U-0712]
//! SMKDan debug variants         The 0.07b front and top prefixes program the $7E40 setup, and 0.07b CDZ uses $7E00. They then set layer/video controls and decoder startup values matching their corresponding base family, with their own entry path. 0.07 release top/CDZ startup has not been traced by hash.                                                                                                                                                                                                                                                                                              Follow the base mechanism's player and data path with the guest's debug facilities. NeoCD recognizes the mods and patches checksums for some variants. An emulator run that requires that additional patch is insufficient to qualify the unchanged image. the evidence index below, [63], [12], [U-0712]
//! ```
//!
//! **Universe CD on CDZ with a fresh card (reference 747).** Single-source
//! firmware observations from the evidence index below §8 hashes and local
//! `top-core` traces at `8c94994e`, Japan strap, native speed, initially zeroed
//! 8 KiB card, CHD SHA-256
//! `267c37b2bba481773d2a633ee47bfa622f5a54d5f7d9ad0e77f1e58401e5c29f`. These
//! are guest observations under the §6.1 lid model, pending hardware
//! confirmation [U-0711], [U-0712].
//!
//! - Universe 3.2 and 3.3 initialize **SYSTEM** to **TOPLOAD**. Their player
//!   polls $10F6D8 at $C0A6DA–$C0A6E0. The interrupt handler clears the flag
//!   and the main loop sets it again each field. The lid check reads $FF011C
//!   and chooses bit 12 polarity using the model at $10FE32. With model 0,
//!   closed CDZ ($CF00) looks open. Start + A at fields 180, 350 and 550
//!   produces only Status exchanges through field 1200. Communication IRQs
//!   continue ($10 acknowledgements at $FF000F), with no sector publication or
//!   decoder transfer.
//!
//! - In the player, Select → Down → Right → C changes SYSTEM to **CDZ** and
//!   saves it. The firmware sets bit 1 of card byte offset 2 ($800005), and
//!   reads back model 2 after restart. The board still returns $CF00. Both
//!   revisions then issue the same TOC, recognition and Play sequence as
//!   Universe 3.3 on closed front ($DF00, model 0) and TOP-SPD on CDZ. Leave
//!   the card to the firmware per §7.
//!
//! ```text
//! First distinct requests in order (packed, including checksum)          Replies on this disc
//! Status `000000000A` at startup                                         `000000000A`
//! Track range `2004000004`, lead-out `2003000005`, track 1 `2005010002`  `940101000B`, `9300174002`, `9500028011`
//! Recognition `2007000001`, Play `3000021301`                            `970000000A`, `1201000006`
//! ```
//!
//! For reproduction, press P1 Start + A for ten fields at 180, 800 and 1000.
//! Between those presses hold Select at 400–419, Down at 500–503, Right at
//! 550–553 and C at 600–603 (zero-based). First LBA 13 and first USER ($0122)
//! occur at fields 702 and 1307 for 3.2, 832 and 1506 for 3.3. The front and
//! stock CDZ controls first publish LBA 13 at 233 and 191 respectively with the
//! original input. The packet values above predate the optional protection
//! policy in cd.md. The shared `UNIVERSE_CDZ_CARD_PREP_INPUTS` schedule and
//! `prepare_universe_cdz_card` helper in `ngcd` replay this player menu
//! sequence for both the qualification harness
//! (`tools/top-run/src/ngcd_qualify.rs`) and the desktop opt-in
//! card-preparation action.
//!
//! **Card reopen check.** In a separate headless run with the reference 746
//! drive changes, the desktop's default P1 bindings and `NgcdSession` saved CDZ
//! mode in the empty player on both revisions. Cold booting the same CHD with
//! that card and Start alone at 180, 350 and 550 (ten fields each) reached USER
//! at field 856 on both. This verifies the guest selection and input mapping,
//! with no speed qualification implied. For a private synthetic-disc regression
//! set `TOP_NGCD_BIOS_DIR` to the firmware directory and run `cargo test
//! --release -p top-run --bin top-run
//! universe_cdz_reads_qualification_disc_after_card_reopen -- --ignored`.
//!
//! **Common data-disc handoff.** After the media link supplies a data TOC, the
//! firmware recognizes an eligible volume, reads its boot manifest `IPL.TXT`,
//! and uses the filename types and area/bank/offset directives to load program
//! DRAM, sprite, fix, PCM and Z80 RAM. Sector data can arrive in program DRAM
//! through decoder DMA, with the CPU or further DMA responsible for the upload
//! destinations. Restore normal device ownership, establish guest vectors, and
//! invoke the first game USER entry at $0122. The reference boot material
//! includes an owner test where adding ABS.TXT, BIB.TXT and CPY.TXT made an
//! otherwise identical test disc boot in MAME 0.285 with CDZ BIOS. That
//! observation establishes the tested firmware path and fixture, with
//! protection policy and minimum files per firmware owned by the CD spec. the
//! evidence index below, \[64], the evidence index below, the evidence index
//! below, [U-0712] (single-source (owner's homebrew and MAME run) for the
//! observed handoff).
//! ## 7. Built-in memory card
//!
//! Each console has one 8 KiB internal backed SRAM for all games. The canonical
//! 68000 aperture is $800000–$803FFF. Address $800001 is the first card byte,
//! $803FFF the last. Odd byte reads return data, even byte reads return $FF,
//! and an aligned word reads $`FFxx`. Word writes store the low byte. Geolith
//! also aliases even byte writes to the same index and repeats the aperture
//! through $BFFFFF. `NeoCD` and MAME ignore even byte writes. `NeoCD` mirrors
//! within $800000–$8FFFFF and MAME maps only the canonical window. `FBNeo`
//! accepts odd bytes in a $4000-byte subrange of each $20000-byte interval.
//! Keep Geolith's writes/mirrors pending confirmation. The board card is
//! independent from the $D00000 region and from cartridge card switches. \[16],
//! \[24], \[17], \[65], \[66], \[30] pp. 12–14, 25, [U-0702] (consensus for
//! size, base, read lanes and word writes, single-source (Geolith) for the even
//! writes and full mirror, official for built-in persistence and shared menu).
//!
//! **Demo policy.** Begin with the existing card image for that console
//! profile, or a blank zeroed 8 KiB image. Formatting and game allocation
//! belong to guest firmware. Persist one image per console profile, shared by
//! disc titles and unaffected by eject or reset. Keep speculative writes in
//! emulated state until committed by the host. Geolith seeds guest settings on
//! a fresh Universe BIOS card, and its libretro adapter uses a content name to
//! find backup RAM. The demo leaves fresh-card formatting and guest region/mode
//! to the guest with any initial profile policy decided in ADR-0016. SNK
//! documents data retention without power for the original hardware. Host wall
//! time has no role in this emulated card. \[18], \[61], \[24], \[17], \[66],
//! \[30] pp. 12–14, 25 (demo policy except stated implementation/hardware
//! observations).
//! ## 9. Acceptance points and ADR-0016
//!
//! - A reset reads SSP and PC from BIOS even when underlying vector RAM has
//!   different data. A BIOS read followed by a DRAM write under the overlay
//!   has the read and write reach their corresponding views. The two
//!   vector-select strobes affect the next read. Exercise the upper address
//!   aliases and byte-lane cases in §1 separately. \[16], \[18], \[17].
//!
//! - Exercise each upload area with distinct bank values and data per lane.
//!   Check the selected-but-unrequested CPU case, Z80 hold/release, and DMA to
//!   mapped RAM with a request clear. With source $1234, check both full-width
//!   expansion outputs and narrow destination bytes for $FC2D and $E2DD, then
//!   clear DMA and try an unsupported program and zero count. \[26], \[29],
//!   [11].
//!
//! - Use t−1/t/t+1 traces around decoder completion, simultaneous CD IRQs,
//!   `VBlank` enable after a masked edge, and sound NMI vs. Z80 latch access.
//!   Assert the selected vector, remaining pending bits and decoder flags
//!   independently. \[51], \[45], \[67], \[39].
//!
//! - For each admitted firmware row verify hash and byte order, observe return
//!   to the player with no disc and lid open, then use a synthetic data-disc
//!   fixture to exercise file dispatch and USER handoff. Compare an owner
//!   homebrew streaming trace only with the same profile and reference options
//!   stated. Exercise one persisted card across two titles. the evidence index
//!   below, \[58], the evidence index below, the evidence index below, \[30].
//!
//! ADR-0016 must choose the master timebase and exact drive conversion, the
//! visibility and tie ordering of CPU/IRQ/raster/DMA/sound strobes, and specify
//! reset and serialization for the corresponding pending state. It also must
//! define supported vs. override-only firmware rows, raw and normalized hash
//! identity, integrity eligibility for guest mods and any registered options,
//! and card profile scope and commit semantics. The no-media boot fixture must
//! exercise the same board registers as mounted boot and run the real selected
//! firmware. Milestone.
//!
//! # Known unknowns
//!
//! - [U-0700] — Neo Geo CD PCB assignments and late top-loader ROMs
//! - [U-0708] — Neo Geo CD DMA program decoding and operands
//! - [U-0701] — Neo Geo CD address decoding and undriven lanes
//! - [U-0702] — Neo Geo CD card mirroring and even write strobe
//! - [U-0704] — Neo Geo CD IRQ masks, priority and extra vectors
//! - [U-0705] — Neo Geo CD upload ownership and consumer visibility
//! - [U-0703] — Neo Geo CD board crystal and clock distribution
//! - [U-0706] — Neo Geo CD reset scope and watchdog threshold
//! - [U-0707] — Neo Geo CD sound-mailbox edge and Z80 RAM protection
//! - [U-0709] — Neo Geo CD DMA arbitration, cycle cost and completion edge
//! - [U-0711] — Neo Geo CD no-media and lid-open board responses
//! - [U-0716] — mechanism states and boot
//! - [U-0712] — Neo Geo CD ordered boot traces by firmware revision
//!
//! # References
//!
//! 1. Boards,
//!    [Boards](https://wiki.neogeodev.org/index.php?title=CD_hardware_versions&oldid=8764)
//!
//! 2. Front PCB, [Front
//!    PCB](https://wiki.neogeodev.org/index.php/CDROM-2_board)
//!
//! 3. ROM, [ROM](https://wiki.neogeodev.org/index.php/System_ROM)
//!
//! 4. N-DMA,
//!    [N-DMA](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory.cpp#L255-L356)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:255-356`,
//!    `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:365-600`.
//!
//! 5. LC8953, [LC8953](https://wiki.neogeodev.org/index.php/LC8953)
//!
//! 6. Board survey, [Board
//!    survey](https://www.neogeocdworld.info/html/fiche/cartes.htm)
//!
//! 7. LC98000, [LC98000](https://wiki.neogeodev.org/index.php/LC98000)
//!
//! 8. CDZ PCB, [CDZ
//!    PCB](https://wiki.neogeodev.org/index.php?title=CDZ&oldid=4971)
//!
//! 9. Chip survey, [Chip
//!    survey](https://wiki.neogeodev.org/index.php/Category:Chips)
//!
//! 10. G-options,
//!     [G-options](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/libretro/libretro_core_options.h#L339-L381)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro_core_options.h:339-381`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:776-802`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1151-1172`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1912-1978`.
//!
//! 11. G-DMA,
//!     [G-DMA](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L651-L980)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:651-980`.
//!
//! 12. N-BIOS,
//!     [N-BIOS](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/bios.cpp#L149-L288)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/bios.cpp:149-288`.
//!
//! 13. F-DMA,
//!     [F-DMA](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L2662-L2701)
//!     — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:2662-2701`,
//!     `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:2949-3216`.
//!
//! 14. F-Speed,
//!     [F-Speed](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L5288-L5295)
//!     — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:5288-5295`.
//!
//! 15. Vectors,
//!     [Vectors](https://wiki.neogeodev.org/index.php/68k_vector_table)
//!
//! 16. G-map,
//!     [G-map](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L1462-L1742)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1462-1742`.
//!
//! 17. M-map,
//!     [M-map](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L157-L170)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:157-170`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:845-935`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:988-993`.
//!
//! 18. G-reset,
//!     [G-reset](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L482-L536)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:482-536`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:732-756`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1982-2072`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:233-242`.
//!
//! 19. N-map,
//!     [N-map](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory.cpp#L26-L45)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:26-45`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:76-104`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:184-253`.
//!
//! 20. Map, [Map](https://wiki.neogeodev.org/index.php/68k_memory_map)
//!
//! 21. M-base,
//!     [M-base](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeo.cpp#L1016-L1033)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1016-1033`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1709-1720`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1748-1756`.
//!
//! 22. G-pal,
//!     [G-pal](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_lspc.c#L400-L439)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_lspc.c:400-439`.
//!
//! 23. N-pal,
//!     [N-pal](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_paletteram.cpp#L5-L27)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_paletteram.cpp:5-27`.
//!
//! 24. N-card,
//!     [N-card](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_backupram.cpp#L5-L27)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_backupram.cpp:5-27`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:193-195`.
//!
//! 25. G-save,
//!     [G-save](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L378-L405)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:378-405`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:433-462`.
//!
//! 26. G-upload,
//!     [G-upload](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L1288-L1426)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1288-1426`.
//!
//! 27. N-upload,
//!     [N-upload](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_mapped.cpp#L5-L167)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_mapped.cpp:5-167`.
//!
//! 28. M-upload,
//!     [M-upload](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L268-L315)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:268-315`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:410-481`.
//!
//! 29. G-reg,
//!     [G-reg](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L983-L1286)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:983-1286`.
//!
//! 30. SNK, [SNK](https://media.gamemedium.com/Neo-Geo-CD-Manual-Consall.pdf) —
//!     Neo Geo CD instruction booklet, top loader T1-CDP, pp. 8–17 and 25.
//!     Manufacturer user instructions.
//!
//! 31. N-input,
//!     [N-input](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_input.cpp#L5-L43)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_input.cpp:5-43`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_input.cpp:52-136`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/libretro_input.cpp:98-128`.
//!
//! 32. G-input,
//!     [G-input](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/libretro/libretro.c#L232-L258)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:232-258`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:306-420`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:481-514`.
//!
//! 33. Pad, [Pad](https://wiki.neogeodev.org/index.php/Joypad)
//!
//! 34. Registers,
//!     [Registers](https://wiki.neogeodev.org/index.php/Memory_mapped_registers)
//!
//! 35. N-registers,
//!     [N-registers](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_cdintf.cpp#L13-L22)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_cdintf.cpp:13-22`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_cdintf.cpp:75-402`.
//!
//! 36. M-registers,
//!     [M-registers](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L179-L398)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:179-398`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:483-523`.
//!
//! 37. F-reg,
//!     [F-reg](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L3351-L3580)
//!     — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:3351-3580`.
//!
//! 38. DRAM, [DRAM](https://wiki.neogeodev.org/index.php/DRAM)
//!
//! 39. G-Z80,
//!     [G-Z80](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_z80.c#L51-L60)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:51-60`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:130-242`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_z80.c:268-306`.
//!
//! 40. Sanyo,
//!     [Sanyo](https://manuals.plus/m/c5322c995be37ddadc75e13c9a77ad19dd309b20a266f3ba92178bd677830de1)
//!     — LC8953, ENN3411B, pp. 1, 5–6 and 8. Manufacturer datasheet, independent
//!     of Neo Geo CD board wiring.
//!
//! 41. G-clock,
//!     [G-clock](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L48-L54)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:48-54`, `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:759-826`,
//!     `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.h:68-69`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_mixer.c:40-54`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1057-1068`.
//!
//! 42. N-clock,
//!     [N-clock](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/timer.h#L13-L38)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/timer.h:13-38`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/audio.cpp:18-38`.
//!
//! 43. M-clock,
//!     [M-clock](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeo.h#L32-L40)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.h:32-40`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo_spr.h:9-15`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1924-1960`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:1083-1092`.
//!
//! 44. Timing, [Timing](https://wiki.neogeodev.org/index.php/Display_timing)
//!
//! 45. G-sector,
//!     [G-sector](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L232-L237)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:232-237`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1759-1824`.
//!
//! 46. N-IRQ,
//!     [N-IRQ](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/neogeocd.cpp#L195-L252)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/neogeocd.cpp:195-252`.
//!
//! 47. F-clock,
//!     [F-clock](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L86-L87)
//!     — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:86-87`,
//!     `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:4278-4286`,
//!     `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:4915-4952`.
//!
//! 48. Clock, [Clock](https://wiki.neogeodev.org/index.php/Clock)
//!
//! 49. Framerate,
//!     [Framerate](https://wiki.neogeodev.org/index.php?title=Framerate&oldid=5921)
//!
//! 50. N-reset,
//!     [N-reset](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/neogeocd.cpp#L76-L104)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/neogeocd.cpp:76-104`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:148-170`.
//!
//! 51. G-IRQ,
//!     [G-IRQ](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_m68k.c#L1339-L1366)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c:1339-1366`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c:1280-1286`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:150-189`.
//!
//! 52. Watchdog, [Watchdog](https://wiki.neogeodev.org/index.php/Watchdog)
//!
//! 53. N-Z80,
//!     [N-Z80](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/z80intf.cpp#L8-L82)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/z80intf.cpp:8-82`.
//!
//! 54. M-Z80,
//!     [M-Z80](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L955-L979)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:955-979`.
//!
//! 55. Z80, [Z80](https://wiki.neogeodev.org/index.php/Z80)
//!
//! 56. N-Sound,
//!     [N-Sound](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_z80comm.cpp#L10-L45)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_z80comm.cpp:10-45`,
//!     `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/timergroup.cpp:216-228`.
//!
//! 57. M-Sound,
//!     [M-Sound](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeo.cpp#L885-L889)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:885-889`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1002-1006`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp:1954-1958`.
//!
//! 58. Boot, [Boot](https://wiki.neogeodev.org/index.php/Boot_process)
//!
//! 59. M-BIOS,
//!     [M-BIOS](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L1126-L1176)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:1126-1176`.
//!
//! 60. G-drive,
//!     [G-drive](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L114-L120)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:114-120`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:318-381`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:432-448`.
//!
//! 61. G-load,
//!     [G-load](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo.c#L204-L240)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo.c:204-240`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1193-1270`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:1315-1333`.
//!
//! 62. Universe,
//!     [Universe](https://consolemods.org/wiki/Neo_Geo:UNIVERSE_BIOS_(UniBIOS))
//!
//! 63. SMK, [SMK](https://smkdan.eludevisibility.org/ngcd/)
//!
//! 64. Loading, [Loading](https://wiki.neogeodev.org/index.php/Loading_files)
//!
//! 65. F-card,
//!     [F-card](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L2563-L2579)
//!     — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:2563-2579`,
//!     `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:4154-4165`.
//!
//! 66. Card, [Card](https://wiki.neogeodev.org/index.php/Memory_card)
//!
//! 67. G-DMA-end,
//!     [G-DMA-end](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_lc8951.c#L236-L248)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_lc8951.c:236-248`.
//!
//! Board, firmware and bench material:
//!
//! - **Sanyo** LC8953, ENN3411B, pp. 1, 5–6 and 8. Manufacturer datasheet,
//!   independent of Neo Geo CD board wiring.
//! - **SNK** Neo Geo CD instruction booklet, top loader T1-CDP, pp. 8–17
//!   and 25. Manufacturer user instructions.
//! - **Corpus** ZIP central directory and streaming member verification on
//!   2026-12-11. The firmware-inventory hashes identify the byte streams.
//!   Static board-transaction observations use the same normalized images.
//! - **Desk** archived project notes,
//!   `7928a1d1da4e0d0620e85539629aee9c7418306f:knowledge/platforms/neo-geo-cd.md:9-43,100-112`.
//!   The adjacent `knowledge/platforms/neo-geo.md` is principally AES/MVS
//!   and supplies no independent CD bus or startup measurements for this spec.
//! - **FMV-source / FMV-run** Owner's `archived Neo Geo CD homebrew
//!   reference@0fc8cef97b705b71084c2ef0189ed3e093791dff:src/main.asm:35-62,112-130,173-210`,
//!   `docs/architecture.md:75-104`, and `docs/benchmarks.md:19-35`.
//! - **HK97** Owner's `archived Neo Geo CD port
//!   reference@bf74576a5fc2f258d3ff4b73f6f3f0464b020cb4:Makefile:44,130-133`
//!   and `tests/smoke.sh:2-41`.
//! - **Wiki archive** archived project notes
//!   `references/text/neogeodev-wiki/`, including 68k memory map, DRAM,
//!   PSRAM, mapped registers, loading files, BIOS RAM, joypad, palette and
//!   watchdog notes. The linked wiki pages also cover board photographs,
//!   DMA and additional system details.
//!
//! [U-0700]: archived source
//! [U-0708]: archived source
//! [U-0701]: archived source
//! [U-0702]: archived source
//! [U-0704]: archived source
//! [U-0705]: archived source
//! [U-0703]: archived source
//! [U-0706]: archived source
//! [U-0707]: archived source
//! [U-0709]: archived source
//! [U-0711]: archived source
//! [U-0716]: archived source
//! [U-0712]: archived source
use super::{
    Board, CARD_LEN, Firmware, Grid, IPL, Profile, Region,
    decoder::{DECODER_LEN, Decoder, DecoderTransfer, V2Decoder},
    dma::Dma,
    drive::{Drive, Link, V2Drive},
    later,
    options::{CdSpeed, ProtectionStatus},
};
use crate::profile::{Hooks, Stage};
use top_bus::{CycleKind, CycleReq, CycleStatus, Received, Receiving, Size, Transaction};
use top_lspc::{Graphics, Lspc, PALETTE_BANK_BYTES};
use top_ngcd::irq::Irq;
use top_state::{MemBlock, MemClass, MemId, pod_struct};
use top_time::Time;

pub(super) mod evidence;

pub(super) const WATCHDOG_TICKS: u64 = 3_244_030 * Grid::MASTER;

pub(super) const PROGRAM: usize = 0;
pub(super) const SPRITE: usize = 1;
pub(super) const PCM: usize = 2;
pub(super) const FIX: usize = 3;
pub(super) const SOUND_RAM: usize = 4;
pub(super) const CARD: usize = 5;
const SRAM: usize = 6;
pub(super) const DECODER_RAM: usize = 7;

const BLOCKS: [(MemClass, usize); 8] = [
    (MemClass::Volatile, 0x20_0000),
    (MemClass::Volatile, 0x40_0000),
    (MemClass::Volatile, 0x10_0000),
    (MemClass::Volatile, 0x2_0000),
    (MemClass::Volatile, 0x1_0000),
    (MemClass::Durable, CARD_LEN),
    (MemClass::Volatile, 0x1_0000),
    (MemClass::Volatile, DECODER_LEN),
];

#[derive(Clone, Copy)]
pub(super) struct Sound {
    command: u8,
    result: u8,
    nmi_enabled: bool,
    nmi_id: u64,
    nmi_at: u64,
    pub(super) released: bool,
}

pod_struct!(Sound {
    1 => command: u8, 2 => result: u8, 3 => nmi_enabled: bool, 4 => nmi_id: u64,
    5 => nmi_at: u64, 6 => released: bool,
});

impl Sound {
    /// Cold start (section 3.1, U-0706).
    const POWER_ON: Self = Self {
        // Both latches are clear.
        command: 0,
        result: 0,
        // The Z80 has not enabled NMIs and has seen no edge.
        nmi_enabled: false,
        nmi_id: 0,
        nmi_at: 0,
        // The Z80 stays held until the BIOS uploads its program.
        released: false,
    };

    /// The command latch, for the debugger's mailbox telemetry.
    pub(super) const fn command(self) -> u8 {
        self.command
    }

    /// The reply latch written by the Z80 at port `$0C`.
    pub(super) const fn result(self) -> u8 {
        self.result
    }

    /// Whether the Z80 has enabled command NMIs (port `$08`–`$0B`).
    pub(super) const fn nmi_enabled(self) -> bool {
        self.nmi_enabled
    }

    /// Z80 NMI edges raised since the sound bus was last released.
    pub(super) const fn nmi_id(self) -> u64 {
        self.nmi_id
    }

    pub(super) fn nmi(self, at: u64) -> Received {
        Received {
            edge_id: self.nmi_id - u64::from(self.nmi_id != 0 && self.nmi_at == at),
            ..Received::default()
        }
    }

    pub(super) fn post(&mut self, data: u8, at: u64) {
        self.command = data;
        if self.released && self.nmi_enabled {
            self.nmi_at = at;
            self.nmi_id += 1;
        }
    }

    /// Clear the command/reply latches and NMI state while leaving the Z80
    /// released, matching cartridge `Link::reset` semantics (T-NEO-DBG5).
    pub(super) fn reset_released(&mut self) {
        *self = Self {
            released: true,
            ..Self::POWER_ON
        };
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Separate physical control latches.
pub(super) struct Controls {
    pub(super) records: [Transaction; 2],
    pub(super) irq: Irq,
    pub(super) ipl: Receiving<0>,
    pub(super) sound: Sound,
    pub(super) next_comm: u64,
    pub(super) watchdog: Option<u64>,
    pub(super) open: bool,
    pub(super) pads: [u8; 2],
    pub(super) start_select: u8,
    pub(super) drive: Drive,
    rom_vectors: bool,
    write_sram: bool,
    upload: u8,
    requests: u8,
    sprite_bank: u8,
    pcm_bank: u8,
    /// Bit 0 is the immediate VRAM hypothesis. Bit 1 belonged to the retired
    /// HACK-0025: older states can carry it, and it is never set or reported.
    pub(super) video_hacks_fired: u8,
    pub(super) dma: Dma,
    pub(super) decoder: Decoder,
    pub(super) next_data: u64,
    pub(super) protection: ProtectionStatus,
}

pod_struct!(Controls {
    1 => records: [Transaction; 2], 2 => irq: Irq, 3 => ipl: Receiving<0>,
    4 => sound: Sound, 6 => next_comm: u64, 7 => watchdog: Option<u64>,
    8 => open: bool, 9 => pads: [u8; 2], 10 => start_select: u8, 11 => drive: Drive,
    12 => rom_vectors: bool, 13 => write_sram: bool,
    19 => upload: u8 => 0..8, 20 => requests: u8 => 0..16, 21 => sprite_bank: u8 => 0..4,
    22 => pcm_bank: u8 => 0..2,
    // Field 23 is reserved for the legacy standalone decoder selector.
    24 => dma: Dma, 25 => decoder: Decoder, 26 => video_hacks_fired: u8 => 0..4,
    27 => next_data: u64, 28 => protection: ProtectionStatus,
});

// The v2 File layout held CD1 Drive and Decoder without OPT fields.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Separate physical control latches.
pub(super) struct V2Controls {
    records: [Transaction; 2],
    irq: Irq,
    ipl: Receiving<0>,
    sound: Sound,
    next_comm: u64,
    watchdog: Option<u64>,
    open: bool,
    pads: [u8; 2],
    start_select: u8,
    drive: V2Drive,
    rom_vectors: bool,
    write_sram: bool,
    upload: u8,
    requests: u8,
    sprite_bank: u8,
    pcm_bank: u8,
    video_hacks_fired: u8,
    dma: Dma,
    decoder: V2Decoder,
}

pod_struct!(V2Controls {
    1 => records: [Transaction; 2], 2 => irq: Irq, 3 => ipl: Receiving<0>,
    4 => sound: Sound, 6 => next_comm: u64, 7 => watchdog: Option<u64>,
    8 => open: bool, 9 => pads: [u8; 2], 10 => start_select: u8, 11 => drive: V2Drive,
    12 => rom_vectors: bool, 13 => write_sram: bool,
    19 => upload: u8 => 0..8, 20 => requests: u8 => 0..16, 21 => sprite_bank: u8 => 0..4,
    22 => pcm_bank: u8 => 0..2,
    24 => dma: Dma, 25 => decoder: V2Decoder, 26 => video_hacks_fired: u8 => 0..4,
});

impl V2Controls {
    pub(super) fn seed(current: &Controls) -> Self {
        Self {
            records: current.records,
            irq: current.irq,
            ipl: current.ipl,
            sound: current.sound,
            next_comm: current.next_comm,
            watchdog: current.watchdog,
            open: current.open,
            pads: current.pads,
            start_select: current.start_select,
            drive: V2Drive::seed(&current.drive),
            rom_vectors: current.rom_vectors,
            write_sram: current.write_sram,
            upload: current.upload,
            requests: current.requests,
            sprite_bank: current.sprite_bank,
            pcm_bank: current.pcm_bank,
            video_hacks_fired: current.video_hacks_fired,
            dma: current.dma,
            decoder: V2Decoder::seed(&current.decoder),
        }
    }

    pub(super) fn upgrade(self) -> Controls {
        let drive = self.drive.upgrade();
        let decoder = self.decoder.upgrade();
        let board = if decoder.matches(Board::Cdz) {
            Board::Cdz
        } else {
            Board::Front
        };
        let next_data = if drive.is_data_playing() {
            later(drive.last_data, CdSpeed::Native.data_period(board))
        } else {
            u64::MAX
        };
        Controls {
            records: self.records,
            irq: self.irq,
            ipl: self.ipl,
            sound: self.sound,
            next_comm: self.next_comm,
            watchdog: self.watchdog,
            open: self.open,
            pads: self.pads,
            start_select: self.start_select,
            drive,
            rom_vectors: self.rom_vectors,
            write_sram: self.write_sram,
            upload: self.upload,
            requests: self.requests,
            sprite_bank: self.sprite_bank,
            pcm_bank: self.pcm_bank,
            video_hacks_fired: self.video_hacks_fired,
            dma: self.dma,
            decoder,
            next_data,
            protection: ProtectionStatus::new(),
        }
    }
}

// The v1 File layout held an empty link and the DMA transfer endpoint.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Separate physical control latches.
pub(super) struct LegacyControls {
    records: [Transaction; 2],
    irq: Irq,
    ipl: Receiving<0>,
    sound: Sound,
    next_comm: u64,
    watchdog: Option<u64>,
    open: bool,
    pads: [u8; 2],
    start_select: u8,
    link: Link,
    rom_vectors: bool,
    write_sram: bool,
    upload: u8,
    requests: u8,
    sprite_bank: u8,
    pcm_bank: u8,
    decoder_index: u8,
    video_hacks_fired: u8,
    dma: Dma,
    decoder: DecoderTransfer,
}

pod_struct!(LegacyControls {
    1 => records: [Transaction; 2], 2 => irq: Irq, 3 => ipl: Receiving<0>,
    4 => sound: Sound, 6 => next_comm: u64, 7 => watchdog: Option<u64>,
    8 => open: bool, 9 => pads: [u8; 2], 10 => start_select: u8, 11 => link: Link,
    12 => rom_vectors: bool, 13 => write_sram: bool,
    19 => upload: u8 => 0..8, 20 => requests: u8 => 0..16, 21 => sprite_bank: u8 => 0..4,
    22 => pcm_bank: u8 => 0..2, 23 => decoder_index: u8 => 0..16,
    24 => dma: Dma, 25 => decoder: DecoderTransfer, 26 => video_hacks_fired: u8 => 0..4,
});

impl LegacyControls {
    pub(super) fn seed(current: &Controls) -> Self {
        Self {
            records: current.records,
            irq: current.irq,
            ipl: current.ipl,
            sound: current.sound,
            next_comm: current.next_comm,
            watchdog: current.watchdog,
            open: current.open,
            pads: current.pads,
            start_select: current.start_select,
            rom_vectors: current.rom_vectors,
            write_sram: current.write_sram,
            upload: current.upload,
            requests: current.requests,
            sprite_bank: current.sprite_bank,
            pcm_bank: current.pcm_bank,
            video_hacks_fired: current.video_hacks_fired,
            dma: current.dma,
            link: current.drive.link,
            decoder: current.decoder.transfer,
            decoder_index: 0,
        }
    }

    pub(super) fn upgrade(self, mut decoder: Decoder) -> Controls {
        let mut drive = Drive::new(self.next_comm.saturating_sub(Grid::IDLE_COMM));
        drive.link = self.link;
        decoder.restore_legacy(self.decoder, self.decoder_index);
        Controls {
            records: self.records,
            irq: self.irq,
            ipl: self.ipl,
            sound: self.sound,
            next_comm: self.next_comm,
            watchdog: self.watchdog,
            open: self.open,
            pads: self.pads,
            start_select: self.start_select,
            rom_vectors: self.rom_vectors,
            write_sram: self.write_sram,
            upload: self.upload,
            requests: self.requests,
            sprite_bank: self.sprite_bank,
            pcm_bank: self.pcm_bank,
            video_hacks_fired: self.video_hacks_fired,
            dma: self.dma,
            drive,
            decoder,
            next_data: u64::MAX,
            protection: ProtectionStatus::new(),
        }
    }
}

impl Controls {
    pub(super) fn new(at: u64, board: Board) -> Self {
        Self {
            records: [Transaction::default(); 2],
            irq: Irq::default(),
            ipl: Receiving::new(0, Time::ngcd(at), IPL.filter),
            sound: Sound::POWER_ON,
            next_comm: later(at, Grid::IDLE_COMM),
            watchdog: None,
            open: false,
            pads: [0; 2],
            start_select: 0,
            drive: Drive::new(at),
            rom_vectors: true,
            write_sram: false,
            upload: 0,
            requests: 0,
            sprite_bank: 0,
            pcm_bank: 0,
            video_hacks_fired: 0,
            dma: Dma::new(),
            decoder: Decoder::new(board),
            next_data: u64::MAX,
            protection: ProtectionStatus::new(),
        }
    }

    pub(super) fn reset(&mut self, at: u64, board: Board) {
        let mut next = Self::new(at, board);
        next.drive.inserted = self.drive.inserted;
        next.dma.fired = self.dma.fired;
        next.protection = self.protection;
        *self = Self {
            watchdog: self.watchdog.map(|_| later(at, WATCHDOG_TICKS)),
            open: self.open,
            pads: self.pads,
            start_select: self.start_select,
            video_hacks_fired: self.video_hacks_fired,
            ..next
        };
    }

    pub(super) fn debug_controller(&self) -> super::NgcdController {
        super::NgcdController {
            upload_area: self.upload,
            sprite_bank: self.sprite_bank,
            pcm_bank: self.pcm_bank,
            requests: self.requests,
            rom_vectors: self.rom_vectors,
            cd_mask: self.irq.cd_mask,
            irq_status: self.irq.status,
            irq_pending: self.irq.pending(),
            decoder: self.decoder.debug_snapshot(),
            dma_status: self.dma.status(),
            release_edge: self.dma.release,
        }
    }

    pub(super) const fn sound_requested(self) -> bool {
        self.requests & 4 != 0
    }

    // With both CD interrupts enabled, retain native timing for seek
    // pre-roll and unconfirmed headers. The guest can explicitly reopen
    // the decoder between slots. Polling and dedicated decoder IRQs use
    // the handshake directly.
    pub(super) fn publication_interval(&self, board: Board, speed: CdSpeed) -> u64 {
        if !speed.flow_controlled() {
            return speed.data_period(board);
        }
        let native = self.drive.period(board);
        if !self.decoder.enabled()
            || (self.decoder.irq_enabled() && self.irq.communication_unmasked())
        {
            native
        } else if speed == CdSpeed::Max && !self.decoder.irq_enabled() {
            // Polling software can acknowledge STAT3 before reading HEAD/PT.
            native / 16
        } else {
            speed.data_period(board)
        }
    }

    pub(super) fn valid(self, board: Board, speed: CdSpeed) -> bool {
        let data_ok = if self.drive.is_data_playing() {
            let due = later(self.drive.last_data, speed.data_period(board));
            // An IRQ mask write can rearm at any 68000 strobe between
            // the minimum interval and the native slot. The prior mask
            // and its write time are not stored. Even a DMA hold cannot
            // postpone the native deadline.
            if speed.flow_controlled() {
                let deadline = later(self.drive.last_data, self.drive.period(board));
                (due..=deadline).contains(&self.next_data)
                    && (self.next_data == u64::MAX
                        || self.next_data % u64::from(Grid::M68000.get()) == 0)
            } else {
                self.next_data == due
            }
        } else {
            self.next_data == u64::MAX
        };
        self.next_comm == later(self.drive.last_service, self.drive.period(board))
            && data_ok
            && self.drive.valid(self.open)
            && self.dma.valid()
            && self.irq.valid()
            && Grid.is_live(self.ipl.changed_at)
            && self.ipl.direct_valid(&IPL, 3)
            && self.ipl.level == self.irq.level()
            && self.start_select < 16
            && (self.sound.nmi_id != 0 || self.sound.nmi_at == 0)
    }

    pub(super) fn valid_at(self, cut: u64) -> bool {
        self.ipl.changed_at.edge <= cut
            && self.sound.nmi_at <= cut
            && self.next_comm >= cut
            && self.next_data >= cut
            && self.drive.last_service <= cut
            && self.drive.last_data <= cut
            && self.watchdog.is_none_or(|at| at >= cut)
            && self.dma.release.is_none_or(|at| at >= cut)
    }

    pub(super) fn kick(&mut self, at: u64) {
        if self.watchdog.is_some() {
            self.watchdog = Some(later(at, WATCHDOG_TICKS));
        }
    }
}

pub(super) struct Memory {
    pub(super) firmware: Firmware,
    pub(super) ram: [MemBlock; BLOCKS.len()],
    pub(super) video: Lspc,
}

impl Memory {
    pub(super) fn new(firmware: Firmware, card: Option<&[u8; CARD_LEN]>) -> Self {
        let mut ram = core::array::from_fn(|i| {
            let (class, len) = BLOCKS[i];
            MemBlock::new(
                MemId {
                    path: *b"NGCD",
                    key: if i == DECODER_RAM {
                        9
                    } else {
                        u8::try_from(i + 1).unwrap()
                    },
                },
                class,
                len,
            )
        });
        if let Some(card) = card {
            assert!(ram[CARD].write(0, card));
        }
        Self {
            firmware,
            ram,
            video: Lspc::new(),
        }
    }

    pub(super) fn video_events<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        at: u64,
        irq: &mut Irq,
        hooks: impl Hooks,
    ) {
        let graphics = Graphics {
            sprites: self.ram[SPRITE]
                .bytes()
                .try_into()
                .expect("sprite RAM geometry"),
            fix: self.ram[FIX].bytes().try_into().expect("fix RAM geometry"),
            zoom: self.firmware.zoom.first_chunk().expect("zoom ROM geometry"),
        };
        let events = self.video.service_with_scopes(
            at,
            &graphics,
            || hooks.scope(Stage::LspcTiming),
            || {
                hooks.work(Stage::LspcRender, 1);
                hooks.scope(Stage::LspcRender)
            },
        );
        crate::neo_video::observe(exec, at, &self.video, &graphics, None, false);
        if events.timer {
            irq.timer();
        }
        if events.vblank {
            irq.vblank();
        }
    }

    pub(super) fn sound_ram(&mut self, req: &CycleReq) -> u8 {
        let [lo, hi, ..] = req.addr.to_le_bytes();
        let index = usize::from(u16::from_le_bytes([lo, hi]));
        if req.kind == CycleKind::Write {
            let data = req.data.to_le_bytes()[0];
            assert!(self.ram[SOUND_RAM].set(index, data));
            data
        } else {
            self.ram[SOUND_RAM].bytes()[index]
        }
    }

    pub(super) fn sound_bus(
        &mut self,
        controls: &mut Controls,
        chip: &mut top_opnb::Opnb,
        req: &CycleReq,
    ) -> (u32, CycleStatus) {
        let lo = req.addr.to_le_bytes()[0];
        let data = req.data.to_le_bytes()[0];
        let sampled = match req.kind {
            CycleKind::Fetch | CycleKind::Read | CycleKind::Write => self.sound_ram(req),
            CycleKind::IoRead if lo == 0 => controls.sound.command,
            CycleKind::IoRead if (4..=7).contains(&lo) => chip.read(lo),
            CycleKind::IoRead => 0,
            CycleKind::IoWrite => {
                match lo {
                    0 | 0xc0 => controls.sound.command = 0,
                    4..=7 => chip.write(lo, data),
                    8..=0xb => controls.sound.nmi_enabled = true,
                    0xc => controls.sound.result = data,
                    0x18 => controls.sound.nmi_enabled = false,
                    _ => {}
                }
                data
            }
            CycleKind::Iack => 0xff,
            _ => unreachable!("Z80 cycle kind"),
        };
        (u32::from(sampled), CycleStatus::Ok)
    }

    // The same decoder serves an inline cycle and a retained grant. A
    // write under the vector overlay always reaches program RAM.
    pub(super) fn main_memory(&mut self, c: &Controls, req: &CycleReq) -> Option<u32> {
        let addr = req.addr as usize & 0xff_ffff;
        let word = req.size == Size::Word;
        if req.kind.is_write() {
            let [lo, hi, ..] = req.data.to_le_bytes();
            match addr {
                0..=0x1f_ffff => write(&mut self.ram[PROGRAM], addr, word, lo, hi),
                0xd0_0000..=0xdf_ffff if c.write_sram => {
                    write(&mut self.ram[SRAM], addr & 0xffff, word, lo, hi);
                }
                _ => return None,
            }
            return Some(req.data);
        }
        Some(u32::from(match addr {
            0..=0x7f if c.rom_vectors => read(&self.firmware.system, addr, word),
            0..=0x1f_ffff => read(self.ram[PROGRAM].bytes(), addr, word),
            0xc0_0000..=0xcf_ffff => read(&self.firmware.system, addr & 0x7ffff, word),
            0xd0_0000..=0xdf_ffff => read(self.ram[SRAM].bytes(), addr & 0xffff, word),
            _ => return None,
        }))
    }

    /// One 68000 byte for the debugger, decoded without side effects.
    ///
    /// Only storage decodes answer: the vector overlay, program RAM, palette,
    /// card, system ROM, backup RAM and an open upload window. Device ports
    /// and unmapped addresses answer `None`, so a peek never strobes a latch.
    pub(super) fn debug_main_byte(&self, c: &Controls, addr: usize) -> Option<u8> {
        let addr = addr & 0xff_ffff;
        let narrow = |block: &MemBlock, index: usize| {
            u8::try_from(read_narrow(block, index, addr, false)).ok()
        };
        match addr {
            0..=0x7f if c.rom_vectors => self.firmware.system.get(addr).copied(),
            0..=0x1f_ffff => self.ram[PROGRAM].bytes().get(addr).copied(),
            0x40_0000..=0x7f_ffff => self
                .video
                .palette_bytes()
                .get(palette(self.video.bank(), addr))
                .copied(),
            0x80_0000..=0xbf_ffff => narrow(&self.ram[CARD], (addr >> 1) & (CARD_LEN - 1)),
            0xc0_0000..=0xcf_ffff => self.firmware.system.get(addr & 0x7ffff).copied(),
            0xd0_0000..=0xdf_ffff => self.ram[SRAM].bytes().get(addr & 0xffff).copied(),
            0xe0_0000..=0xef_ffff => {
                let Upload { block, index, .. } = upload(c, addr).filter(|u| u.requested(c))?;
                if block == SPRITE {
                    self.ram[block].bytes().get(index).copied()
                } else if index < self.ram[block].bytes().len() {
                    narrow(&self.ram[block], index)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// The program RAM byte behind a 68000 address, as `(block, offset)`.
    ///
    /// Only program RAM answers: the vector overlay, ROM, ports, the card, the
    /// upload window and backup RAM are not byte pokes (a debugger edit resolves
    /// the logical map to RAM backing only).
    pub(super) fn debug_main_ram(c: &Controls, addr: usize) -> Option<(usize, usize)> {
        let addr = addr & 0xff_ffff;
        match addr {
            0..=0x7f if c.rom_vectors => None,
            0..=0x1f_ffff => Some((PROGRAM, addr)),
            _ => None,
        }
    }

    /// Backup RAM decoded at `0xd00000`, for the debugger's storage view.
    pub(super) fn debug_backup(&self) -> &[u8] {
        self.ram[SRAM].bytes()
    }

    pub(super) fn main_bus(
        &mut self,
        c: &mut Controls,
        profile: Profile,
        req: &CycleReq,
        at: u64,
        cdda: [i16; 2],
    ) -> (u32, CycleStatus) {
        let addr = req.addr as usize & 0xff_ffff;
        match req.kind {
            CycleKind::Iack => {
                return c
                    .irq
                    .acknowledge(u8::try_from((addr >> 1) & 7).unwrap())
                    .map_or((0, CycleStatus::BusError), |vector| {
                        (u32::from(vector), CycleStatus::Ok)
                    });
            }
            CycleKind::Pin => return (req.data, CycleStatus::Ok),
            _ => {}
        }
        let word = req.size == Size::Word;
        if let Some(data) = self.main_memory(c, req) {
            (data, CycleStatus::Ok)
        } else if req.kind.is_write() {
            self.write(c, addr, word, req.data.to_le_bytes(), at);
            (req.data, CycleStatus::Ok)
        } else if let Some(data) = self.read(c, profile, addr, word, at, cdda) {
            (u32::from(data), CycleStatus::Ok)
        } else {
            (if word { 0xffff } else { 0xff }, CycleStatus::OpenBus)
        }
    }

    fn read(
        &self,
        c: &mut Controls,
        profile: Profile,
        addr: usize,
        word: bool,
        at: u64,
        cdda: [i16; 2],
    ) -> Option<u16> {
        let data = match addr {
            0x30_0000 => duplicate(!c.pads[0], word),
            0x30_0001 if !word => 0xff,
            0x34_0000 => duplicate(!c.pads[1], word),
            0x30_0081 if !word => 0xbf,
            0x32_0000 if !word => u16::from(c.sound.result),
            0x32_0001 if !word => 7,
            0x38_0000 => duplicate(!c.start_select, word),
            0x3c_0000..=0x3c_000e if word => self.video.port_read(addr & 15, at),
            0x40_0000..=0x7f_ffff => read(
                self.video.palette_bytes(),
                palette(self.video.bank(), addr),
                word,
            ),
            0x80_0000..=0xbf_ffff => {
                read_narrow(&self.ram[CARD], (addr >> 1) & (CARD_LEN - 1), addr, word)
            }
            0xe0_0000..=0xef_ffff => {
                let Upload { block, index, .. } = upload(c, addr).filter(|u| u.requested(c))?;
                if block == SPRITE {
                    read(self.ram[block].bytes(), index, word)
                } else {
                    read_narrow(&self.ram[block], index, addr, word)
                }
            }
            0xf0_0000..=0xff_ffff => Self::read_cd(c, profile, addr & 0x1ff, word, cdda),
            _ => return None,
        };
        Some(data)
    }

    fn read_cd(c: &mut Controls, profile: Profile, slot: usize, word: bool, cdda: [i16; 2]) -> u16 {
        if word {
            return match slot {
                4 => c.irq.vblank_mask(),
                0x11c => {
                    let region = match profile.region {
                        Region::Japan => 0xf,
                        Region::Usa => 0xe,
                        Region::Europe => 0xd,
                    };
                    let bit = (profile.board == Board::Cdz) == c.open;
                    (0xc0 | (u16::from(bit) << 4) | region) << 8
                }
                0x188 | 0x18a => {
                    u16::from_ne_bytes(cdda[(slot - 0x188) / 2].to_ne_bytes()).reverse_bits()
                }
                _ => {
                    Self::read_cd(c, profile, slot, false, cdda) << 8
                        | Self::read_cd(c, profile, slot + 1, false, cdda)
                }
            };
        }
        match slot {
            0xf => u16::from(c.irq.status),
            0x61 => c.dma.status(),
            0x103 => u16::from(c.decoder.read()),
            0x161 => u16::from(c.drive.link.read()),
            _ => 0,
        }
    }

    fn write(&mut self, c: &mut Controls, addr: usize, word: bool, bytes: [u8; 4], at: u64) {
        let [lo, hi, ..] = bytes;
        match addr {
            0x30_0000 if word => c.kick(at),
            0x30_0001 if !word => c.kick(at),
            0x32_0000 => c.sound.post(if word { hi } else { lo }, at),
            0x3a_0001 if !word => self.video.set_shadow(false),
            0x3a_0011 if !word => self.video.set_shadow(true),
            0x3a_0003 if !word => c.rom_vectors = true,
            0x3a_0013 if !word => c.rom_vectors = false,
            0x3a_000d if !word => c.write_sram = false,
            0x3a_001d if !word => c.write_sram = true,
            0x3a_000f if !word => self.video.select_bank(true),
            0x3a_001f if !word => self.video.select_bank(false),
            0x3c_0000..=0x3c_000e if addr & 1 == 0 => {
                let ack = self.video.port_write(
                    addr & 0xf,
                    u16::from_be_bytes([if word { hi } else { lo }, lo]),
                    at,
                );
                if ack != 0 {
                    c.irq.acknowledge_video(ack);
                }
            }
            0x40_0000..=0x7f_ffff => {
                // A byte write stores the byte in both halves of the addressed
                // word, at an even or an odd address (LSPC §4, U-0734).
                self.video
                    .palette_word_write(addr, u16::from_be_bytes([if word { hi } else { lo }, lo]));
            }
            0x80_0000..=0xbf_ffff => {
                assert!(self.ram[CARD].set((addr >> 1) & (CARD_LEN - 1), lo));
            }
            0xe0_0000..=0xef_ffff => {
                if let Some(Upload { block, index, .. }) =
                    upload(c, addr).filter(|u| u.requested(c))
                {
                    if block == SPRITE {
                        write(&mut self.ram[block], index, word, lo, hi);
                    } else if word || addr & 1 != 0 {
                        assert!(self.ram[block].set(index, lo));
                    }
                }
            }
            0xf0_0000..=0xff_ffff => self.write_cd(c, addr & 0x1ff, word, lo, hi, at),
            _ => {}
        }
    }

    fn write_cd(&mut self, c: &mut Controls, slot: usize, word: bool, lo: u8, hi: u8, at: u64) {
        if word {
            match slot {
                0 => {} // The drive strobe commits after board decode.
                2 => c.irq.cd_mask = u16::from_be_bytes([hi, lo]),
                4 => c.irq.set_vblank_mask(u16::from_be_bytes([hi, lo])),
                0x64..=0x72 | 0x7e..=0x8e => {
                    c.dma.write_operand(slot, u16::from_be_bytes([hi, lo]));
                }
                _ => {
                    self.write_cd(c, slot, false, hi, 0, at);
                    self.write_cd(c, slot + 1, false, lo, 0, at);
                }
            }
            return;
        }
        match slot {
            0xf => c.irq.acknowledge_cd(lo),
            0x61 if lo == 0 => c.dma.clear(),
            0x101 => c.decoder.select(lo),
            0x103 => c.decoder.write(lo, &mut self.ram[DECODER_RAM]),
            0x105 => c.upload = lo & 7,
            0x111 => self.video.disable_sprites(lo != 0),
            0x115 => self.video.disable_fix(lo != 0),
            0x119 => self.video.enable_video(lo != 0),
            0x121 => c.requests |= 1,
            0x123 => c.requests |= 2,
            0x127 => c.requests |= 4,
            0x129 => c.requests |= 8,
            0x131 | 0x141 => c.requests &= !1,
            0x133 | 0x143 => c.requests &= !2,
            0x147 => c.requests &= !4,
            0x149 => c.requests &= !8,
            0x163 => c.drive.link.write(lo),
            0x165 => c.drive.link.control(lo),
            0x16f => c.watchdog = (lo == 0).then(|| later(at, WATCHDOG_TICKS)),
            0x181 => {
                c.irq.comm_enabled = lo != 0;
                c.drive.link.reset_pointers();
            }
            0x183 => {
                c.sound.released = lo != 0;
                c.sound.nmi_at = 0;
                c.sound.nmi_id = 0;
            }
            0x1a1 => c.sprite_bank = lo & 3,
            0x1a3 => c.pcm_bank = lo & 1,
            _ => {}
        }
    }
}

fn read(bytes: &[u8], index: usize, word: bool) -> u16 {
    if word {
        u16::from_be_bytes([bytes[index], bytes[index + 1]])
    } else {
        u16::from(bytes[index])
    }
}

fn write(block: &mut MemBlock, index: usize, word: bool, lo: u8, hi: u8) {
    if word {
        assert!(block.write(index, &[hi, lo]));
    } else {
        assert!(block.set(index, lo));
    }
}

fn duplicate(byte: u8, word: bool) -> u16 {
    if word {
        u16::from_be_bytes([byte; 2])
    } else {
        u16::from(byte)
    }
}

fn read_narrow(block: &MemBlock, index: usize, addr: usize, word: bool) -> u16 {
    if word {
        u16::from_be_bytes([0xff, block.bytes()[index]])
    } else if addr & 1 == 0 {
        0xff
    } else {
        u16::from(block.bytes()[index])
    }
}

fn palette(bank: bool, addr: usize) -> usize {
    usize::from(bank) * PALETTE_BANK_BYTES + (addr & (PALETTE_BANK_BYTES - 1))
}

struct Upload {
    request: u8,
    block: usize,
    index: usize,
    len: usize,
}

impl Upload {
    fn requested(&self, c: &Controls) -> bool {
        c.requests & self.request != 0
    }
}

fn upload(c: &Controls, addr: usize) -> Option<Upload> {
    let offset = addr & 0xf_ffff;
    let narrow = offset >> 1;
    let (request, block, index, len) = match c.upload {
        0 => (
            1,
            SPRITE,
            usize::from(c.sprite_bank) * 0x10_0000 + offset,
            0x10_0000,
        ),
        1 => (
            2,
            PCM,
            usize::from(c.pcm_bank) * 0x8_0000 + narrow,
            0x8_0000,
        ),
        4 => (4, SOUND_RAM, narrow & 0xffff, BLOCKS[SOUND_RAM].1),
        5 => (8, FIX, narrow & 0x1_ffff, BLOCKS[FIX].1),
        _ => return None,
    };
    Some(Upload {
        request,
        block,
        index,
        len,
    })
}

#[derive(Clone, Copy)]
pub(super) struct DmaTarget {
    pub(super) block: Option<usize>,
    base: usize,
    pub(super) offset: usize,
    mask: usize,
    narrow: bool,
}

impl DmaTarget {
    /// The family-wide name of the store this target resolves to (T-NEO-DBG4).
    pub(super) const fn neo(self) -> top_bus::NeoDmaTarget {
        use top_bus::NeoDmaTarget;
        match self.block {
            None => NeoDmaTarget::Palette,
            Some(PROGRAM) => NeoDmaTarget::Program,
            Some(SPRITE) => NeoDmaTarget::Sprite,
            Some(PCM) => NeoDmaTarget::Pcm,
            Some(FIX) => NeoDmaTarget::Fix,
            Some(_) => NeoDmaTarget::SoundRam,
        }
    }

    pub(super) fn resolve(c: &Controls, palette_bank: bool, address: u32) -> Option<Self> {
        // The DMA path uses the 68000 address decode and word lanes, but
        // resolves the aperture without the CPU's bus-request condition.
        let addr = address as usize & 0xff_fffe;
        let (block, index, len, narrow) = match addr {
            0..=0x1f_ffff => (Some(PROGRAM), addr, BLOCKS[PROGRAM].1, false),
            0x40_0000..=0x7f_ffff => (None, palette(palette_bank, addr), PALETTE_BANK_BYTES, false),
            0xe0_0000..=0xef_ffff => {
                let Upload {
                    block, index, len, ..
                } = upload(c, addr)?;
                (Some(block), index, len, block != SPRITE)
            }
            _ => return None,
        };
        let mask = len - 1;
        Some(Self {
            block,
            base: index & !mask,
            offset: index & mask,
            mask,
            narrow,
        })
    }

    const fn stride(&self) -> usize {
        if self.narrow { 1 } else { 2 }
    }

    pub(super) fn skip(&mut self, stores: usize) {
        self.offset = self.offset.wrapping_add(stores.wrapping_mul(self.stride())) & self.mask;
    }

    pub(super) const fn capacity(self) -> usize {
        (self.mask + 1) / self.stride()
    }

    pub(super) fn store(&mut self, memory: &mut Memory, word: u16) {
        let index = self.base + self.offset;
        if let Some(block) = self.block {
            let [hi, lo] = word.to_be_bytes();
            write(&mut memory.ram[block], index, !self.narrow, lo, hi);
        } else {
            memory.video.palette_dma_write(index, word);
        }
        self.skip(1);
    }
}
