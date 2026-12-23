// SPDX-License-Identifier: MPL-2.0
//! # Hudson `HuC6272` KING
//!
//! **Used in** the retail NEC PC-FX. The PC-FXGA also uses the `HuC6272`, with
//! a different KRAM population and board decode. This contract targets the
//! console. \[1]\[6]\[12]
//!
//! ## Overview
//!
//! KING arbitrates two 16-bit KRAM banks. It fetches and prioritizes four
//! background planes for the `HuC6261`, sends compressed video to the `HuC6271`
//! (Rainbow) and ADPCM words to the `HuC6230` (SoundBox), and acts as the host
//! controller for the internal CD drive. The drive is the SCSI target. CD-DA
//! samples come from the drive, through the audio path, independently of the
//! transfer of compressed ADPCM from KRAM. KING's BG sequencer takes OSC,
//! HSYNC, VSYNC, DCK and field timing from the video system. The console
//! reference uses 21,477,273 V810 clocks/s and 1,365 clocks/line. Normal KING
//! output is one pixel per four V810 clocks, 256 active pixels per line.
//! \[1]\[2]\[6]\[12]
//!
//! The numbered notes give the reference behavior where it is implemented
//! and the documented hardware contract where the reference is incomplete.
//! Keep explicit reference divergences available for trace comparisons.
//!
//! ## Register / port map
//!
//! Hex indices. Bit numbers count from the low bit of the register, including
//! upper-halfword fields. R/W is the documented interface. See notes 1 and 2
//! for reference readbacks, reset and IRQ differences. \[1]\[2]\[6]\[7]
//!
//! ```text
//! Port    R                         W
//! 0600    Status low                Indexed address, bits 6:0
//! 0602    Status high               Ignored
//! 0604    Indexed data low          Indexed data low
//! 0606    Indexed data high         Indexed data high
//!
//! Reg     Access    Fields / effects
//! 00      R/W       7:0 current SCSI DB on read, output DB latch on write
//! 01      R/W       7 RST, 4 ACK, 2 SEL, 1 ATN, 0 output drive enable
//! 02      R/W       1 DMA mode, 0 sequential DMA (SED)
//! 03      R/W       Expected phase: 2 MSG, 1 C/D, 0 I/O
//! 04      R         Live bus: 7 RST, 6 BSY, 5 REQ, 4 MSG, 3 C/D, 2 I/O, 1 SEL
//! 05      R/W       R low: 6 DRQ, 4 SCSI IRQ, 3 phase match, 1 ATN, 0 ACK
//!                   W low: arm DMA send (dummy value)
//!                   R/W 23:16: pseudo-DMA byte port, advances handshake
//! 06      R         7:0 latched SCSI byte, no handshake advance
//! 07      R/W       R: acknowledge SCSI block IRQ, return FF
//!                   W: arm initiator DMA receive (dummy value)
//! 08      R/W       R: 7 SCOR, 6 Q, 5 R, 4 S, 3 T, 2 U, 1 V, 0 W
//!                   W: 1 capture IRQ enable, 0 capture enable
//! 09      R/W       SCSI DMA word pointer: 17 A/B, 16:0 address
//! 0A      R/W       SCSI DMA byte count 17:1, write bit 0 as zero
//! 0B      R/W       W: 7 data polarity (0 normal), 1 IRQ enable, 0 DMA enable
//!                   R: 0 END (independent of IRQ enable), clears END and IRQ
//! 0C/0D   R/W       CPU KRAM read/write pointers, respectively
//!                   31 page, 27:18 signed step, 17 A/B, 16:0 word address
//! 0E      R/W       KRAM word at R0C or R0D, followed by pointer step
//!                   Low and high ports each perform a separate word access
//! 0F      R/W       Page selectors: 12 Rainbow, 8 SoundBox, 4 BG, 0 SCSI
//! 10      W         Four mode nibbles, BG0 in 3:0 through BG3 in 15:12
//! 12      W         12 BG0 affine enable, four priorities (3 bits/plane,
//!                   BG0 in 2:0). 0 off, 1 back through 4 front, 5–7 reserved
//! 13      W         3:0 microprogram load pointer
//! 14      W         8:0 microprogram slot, advances load pointer modulo 16
//! 15      W         0 run microprogram
//! 16      W         3:0 sub-screen wrapping enables, bit n for BGn
//! 20/21   W         BG0 main BAT/CG bases
//! 22/23   W         BG0 sub BAT/CG bases
//! 24/25   W         BG1 BAT/CG bases (shared by main and sub)
//! 28/29   W         BG2 BAT/CG bases (shared by main and sub)
//! 2A/2B   W         BG3 BAT/CG bases (shared by main and sub)
//!                   All bases: bit 7 A/B, 6:0 word-address bits 16:10
//! 2C      W         BG0 size exponents: 15:12 sub X, 11:8 sub Y,
//!                   7:4 main X, 3:0 main Y
//! 2D–2F   W         BG1–3 sizes: 7:4 X exponent, 3:0 Y exponent
//! 30/31   W         BG0 X/Y scroll, signed bits 10:0
//! 32/33   W         BG1 X/Y scroll, signed bits 9:0
//! 34/35   W         BG2 X/Y scroll, signed bits 9:0
//! 36/37   W         BG3 X/Y scroll, signed bits 9:0
//! 38–3B   W         BG0 affine A, B, C, D, signed 8.8 each
//! 3C/3D   W         BG0 affine X/Y center, signed 16-bit integer
//! 40      W         Rainbow: 1 raster IRQ enable, 0 transfer enable
//! 41      W         Rainbow start word: 17 A/B, 16:0 address
//! 42      W         Rainbow start raster, 8:0
//! 43      W         Rainbow block count, 4:0
//! 44      W         Raster IRQ compare, 8:0 (runs independently of bit 0 at R40)
//! 50      W         ADPCM: 3:2 divide by 1/2/4/8, 1 channel 2, 0 channel 1
//! 51/52   W         ADPCM ch. 1/2: 2 half IRQ, 1 end IRQ, 0 ring mode
//! 53      R         3 half2, 2 end2, 1 half1, 0 end1. Clears all four and sound IRQ
//! 58/5C   W         ADPCM ch. 1/2 start: 9 A/B, 8:0 word-address bits 16:8
//! 59/5D   W         ADPCM ch. 1/2 end: 17 A/B, 16:0 word address
//! 5A/5E   W         ADPCM ch. 1/2 half: 11 A/B, 10:0 word-address bits 16:6
//! 61      R/W       0 DRAM type, 0 = 1-Mbit devices, 1 = 4-Mbit devices
//!
//! Status low  14 SCSI block IRQ, 13 SCSI DMA IRQ, 12 subcode IRQ,
//!             11 raster IRQ, 10 sound IRQ, 9 KRAM BUSY, 6:0 address
//! Status high 15:8 subcode (R08), 7:0 live SCSI bus (R04)
//! ```
//!
//! ## Behaviour and quirks
//!
//! ### 1. Host ports and reset
//!
//! **Official.** A2 selects direct address/status or indexed data. The index
//! survives every data access. For wide registers the two 16-bit halves can
//! be accessed independently. The manual assigns zero initial values except
//! live SCSI DB (external bias), R05 phase match (1), R07 (FF) and R0A
//! (3FFFF on read). Reset inhibits register access, releases up to two DCK
//! after the reset pin, and KRAM initialization can delay access until ten
//! DCK from release of the pin. Reserved bits and undocumented upper halves
//! have no guaranteed readback. \[1]
//!
//! **Single-source (Mednafen).** The I/O window 0600–06FF mirrors every eight
//! bytes. Byte reads perform the halfword read including its effects, then
//! select the byte. Byte writes supply a halfword with zero on the other
//! byte lane. Board halfword reads at AC000000–AFFFFFFF and writes at
//! BC000000–BFFFFFFF alias 0604. The reference clears registers and fills KRAM
//! with FFFF at system reset. R0A starts at zero. It reads back R10/R15,
//! returns zero at R61 and at otherwise unsupported indices, and never
//! reports KRAM BUSY. Register readback details and actual power-up contents
//! are in U-1724. \[6]\[7]\[13]
//!
//! **Hardware observation.** The `FE_game` page-7 console photos report
//! that selected 10–15 (including raw 90–95 aliases) read BG mode in
//! either halfword, and 0F high reads zero. These observations refine
//! the reference readback for those ports. The same test distinguishes
//! writing R15 from reading it. \[16]
//!
//! ### 2. Interrupt sources and acknowledgements
//!
//! **Official.** The line is the OR of the pending enabled sources and
//! remains asserted until all have been serviced. Status bits report latched
//! requests. SCSI block IRQ comes from reset or phase mismatch and R07
//! acknowledges it. R0B acknowledges DMA END. Subcode IRQ is acknowledged by
//! reading R08 or the status high word. The raster compare raises within two
//! DCK of HSYNC. The manual directs clearing R40 bit 1 and then reading status
//! to clear it. R53 clears SoundBox's four buffer flags and request. \[1]\[2]
//!
//! **Single-source (Mednafen).** The status low read returns the old snapshot
//! and clears raster and subcode pending. Status high only samples the bus
//! and subcode latch. R08 read clears the byte latch and leaves the IRQ
//! pending. Writing R08 clears its pending IRQ. Any R40 write acknowledges
//! raster. R0B write resets END and the DMA byte-pair latch. The low status
//! snapshot exposes DMA IRQ before SCSI IRQ when both are pending, and R05
//! masks its SCSI bit while END is set. The shared IRQ line still sees both
//! sources. This reference behavior is observable and needs a simultaneous
//! hardware test before asserting that silicon implements this priority.
//! Clearing R02 bit 1 also clears the reference's SCSI IRQ. \[6]
//!
//! **Hardware observation and reference divergence.** A real-console Virgin
//! Angel diagnostic reportedly retriggered the KING IRQ for the duration of
//! an asserted SCSI RST, even with repeated R07 reads in the handler. R07
//! can clear the latched reset cause after RST release. Mednafen 1.32.1
//! omits the reset IRQ. See U-1725 for ACK/IRQ edge verification and the
//! subcode and raster acknowledgement divergences. The `FE_game` lab
//! places raster IRQ near the `HuC6261` counter change, about 255 V810
//! clocks before active picture in the tested mode. Keep console source
//! 5 distinct from its board-programmable delivery level. \[6]\[7]\[10]\[16]
//!
//! ### 3. KRAM addressing and arbitration
//!
//! **Official and reference agreement in console mode.** A/B is a bank
//! selector, with eight BG microprogram slots per bank. Page is a separate
//! selector shared by the two banks for each client. In console 4M mode,
//! each bank has two pages of 131,072 words, for 1 MiB total. Within a bank,
//! the physical word address is `page * 0x20000 + offset`. Equivalently a
//! page-major backing store indexes `(page << 18) | (bank << 17) | offset`.
//! R0C/R0D use bank bit 17 and page bit 31. For CPU, SCSI and outbound word
//! addressing, add the step modulo 0x20000 to bits 16:0, preserving bank
//! and page. CPU steps are signed ten-bit values, from −512 to +511, and
//! are applied once per R0E halfword. R09/R41 advance one word per complete
//! transfer word. With R0F = 1011 hex, Rainbow and BG use page 1, SoundBox
//! page 0, and SCSI page 1. In 1M mode the chip forces page 0. The manual
//! depicts 64K words backed per bank in that mode. Mednafen retains the
//! full console KRAM regardless of R61, which suffices after the BIOS has
//! set console mode. The official initialization sequence programs R61
//! once after reset and before accessing KRAM. \[1]\[2]\[6]
//!
//! **Official arbitration.** During display, requests rank BG, Rainbow,
//! SCSI, CPU. During `HBlank`, they rank refresh, SoundBox, Rainbow, SCSI, CPU.
//! Each bank can fetch one BG word independently on a dot. Five refresh
//! operations take place each `HBlank`. A CPU read waits for service. A write
//! can be posted and becomes visible on grant, with BUSY while outstanding.
//! A following R0D access waits for the earlier write. Keep bank, page,
//! captured address and data stable in a pending transfer. \[1]\[2]
//!
//! **Timing evidence.** Mednafen makes CPU writes visible immediately.
//! PCFXemu documents an observer's roughly 16-V810-clock sustained word
//! write measurement and a reported input latch. Its four-grant scheduler,
//! deferred queues and similarly timed emulator regression runs do not
//! establish grant duration or edge placement. U-1726 tracks the wait and
//! retirement schedule. The arbitration order is the official one. \[6]\[9]
//!
//! **Hardware measurements reported in the `FE_game` lab.** Dense writes in
//! blanking measure about 566 ns (approximately 12 V810 clocks at the
//! console frequency), backed by several DIAG runs. One DIAG12 setup got
//! about 378 ns. Selected register writes behind a posted KRAM write
//! also stall, including R38 in the lab. Full-slot BG programs can deny
//! dense writes for a substantial part of display. These are elapsed
//! times for the stated loops. The fitted 73-clock lead, 1,032-clock
//! fetch window and special spaced-write grant policy do not constitute
//! direct K-BUS captures. \[16]
//!
//! ### 4. BG fetch programs and address generation
//!
//! **Official.** A program repeats every eight dots. Slots 0–7 access bank A
//! on dots 0–7. Slots 8–15 access B on the same dots. R13 sets the next load
//! slot. Each R14 low-half write stores a nine-bit word and increments it.
//! Load while stopped. Bit 8 is NOP (remaining bits ignored), 7:6 plane,
//! 5 rotated address generation, 4 BAT fetch (0 CG), 3 BAT-indirect CG
//! (0 bitmap CG, ignored on BAT), and 2:0 CG word offset. Use zero offset
//! for BAT and for all rotated slots. A base register independently selects
//! a bank and a 1,024-word-aligned offset. Match its bank to the program
//! slots for that fetch. All BG accesses share the R0F BG page. \[1]\[2]
//!
//! ```text
//! R10 nibble     Fetch layout                  CG words per 8 pixels
//! 0              Disabled                      0
//! 1 / 9          Bitmap / block BAT, 2 bpp     1
//! 2 / A          Bitmap / block BAT, 4 bpp     2
//! 3 / B          Bitmap / block BAT, 8 bpp     4
//! 4 / C          Bitmap / block BAT, YUV844    8
//! 5 / D          Bitmap / block BAT, YUV888    8
//! 6 / 7 / 8      Reserved                      0 in reference
//! E              Per-dot BAT, YUV844           8 (8 BAT reads)
//! F              Per-pair BAT, YUV888          8 (4 BAT reads)
//! ```
//!
//! **Official slot scheduling.** In modes 1–5 consume CG offsets in ascending
//! order, starting at zero. Slots for one plane can be interleaved with
//! slots for others. In 9–D there is also one BAT read per eight-dot group.
//! Schedule its CG slots from `(BAT slot + 2) mod 8` through slot 7, in
//! ascending order. Early slots use the BAT of the group eight pixels to
//! the left. For example, 64K/16M block mode uses BAT in slot 6 of one bank
//! and CG 0–7 in the other, with that BAT serving the next group. E uses a
//! BAT in every slot of one bank and CG offset 0 in every slot of the other,
//! with each dot's CG read two slots after its BAT. F uses BAT on even
//! slots and its corresponding CG 0 and 1 two and three slots later,
//! including across the group boundary. A rotated plane fetches one CG
//! per dot, and one BAT per dot if indirect, with the same two-slot BAT
//! lead. Use independent A/B slot budgets and at most 16 combined
//! unrotated bits per output dot. The manual has conflicting statements
//! about mixing a 16M plane with a rotated plane. \[1]\[2]\[3]
//!
//! **Official bitmap and block addressing.** Let `(x,y)` be the mapped
//! coordinates in the selected main or sub screen, `W` its pixel width,
//! and `s` its CG words per eight pixels. Add the following displacements
//! to the appropriate BAT or CG base and reduce inside the bank/page:
//!
//! - Internal bitmap CG: `y * (W / 8) * s + (x / 8) * s + slot_offset`.
//! - Block BAT: `(y / 8) * (W / 8) + x / 8`. A 16-bit BAT entry contains
//!   character number in bits 11:0, palette bank in 15:12 for 2/4 bpp.
//!   The high nibble has no color effect in 8 bpp or direct color.
//! - Block CG: `character * (8 * s) + (y mod 8) * s + slot_offset`.
//!   In a rotated plane the single CG word uses the transformed pixel's
//!   word index within its tile row in place of the slot offset.
//! - External dot (E/F): use the row-major BAT sequence of 16-bit entries
//!   at one entry per pixel (E) or pixel pair (F). For a BAT entry `code`,
//!   the CG displacement is `code` in E and `2 * code + slot_offset` in F.
//!   This indexing is inferred from the manual's per-dot/pair layout and
//!   one- or two-word CG records. Its generic CG address text refers back
//!   to the block diagrams without explaining this scaling. It describes
//!   a 256×256 CG access limit in its BAT section but gives larger
//!   coordinates in its pixel diagram. Use nonconsecutive BAT codes and
//!   samples on both sides of that boundary to confirm it (U-1728). \[2]\[3]
//!
//! **Pixel format.** Within each CG word, palette indices go from most to
//! least significant. A zero raw index is transparent regardless of its
//! bank or the palette register. The palette index handed to `HuC6261` is
//! the raw index plus four or sixteen times the BAT palette bank in 2 or
//! 4 bpp, respectively, and the raw byte in 8 bpp. The `HuC6261` adds twice
//! the per-layer palette offset modulo 512. YUV844 places Y in 15:8, U
//! in 7:4 and V in 3:0. Expand U/V by shifting left four. YUV888 uses two
//! words per pair: `Y_left:Y_right` followed by `U:V`, high byte first
//! within each word. Both pixels share U/V and test their own Y for zero
//! transparency. Keep byte order within the KRAM word distinct from the
//! order of displayed pixels. \[1]\[2]\[3]\[6]
//!
//! **Single-source (Mednafen) limits.** E/F are transparent, despite the
//! official modes above. For nonrotated 1–5/9–D, gather CG words in slot
//! visitation order, on the CG base's bank, using each slot's offset and
//! direct/indirect bit. Missing and affine-mismatched CG entries yield
//! zero. A matching BAT slot anywhere on the BAT bank suffices for the
//! reference model, even outside the documented BAT-to-CG latency. An
//! absent BAT supplies code and palette bank zero. The reference assigns
//! priority 1–7 back-to-front, with larger BG number in front on equal
//! priorities. The manual reserves 5–7 and gives no tie rule. U-1727/1728
//! track nonstandard programs and external-dot addressing. The `FE_game`
//! bank-contention test observed the BAT/CG base register's bank being
//! held on a slot even when its program half was the other bank. This
//! measures the contender bank, leaving pixel behavior on misprogrammed
//! slots open. \[1]\[2]\[3]\[6]\[16]
//!
//! ### 5. Scroll, affine and line latching
//!
//! **Official.** A size nibble `n` means `2^n` pixels on that axis,
//! with 3–10 for BG0 and 3–9 for BG1–3. Each output dot starts at the
//! signed scroll plus display position.
//! Positive X scroll moves source content left. The main screen
//! occupies the rectangle from (0,0) inclusive to its configured width
//! and height exclusive. Outside, R16 chooses transparency or sub-screen
//! tiling. For tiling, wrap X and Y independently modulo the sub-screen
//! dimensions, with the tiled coordinate system anchored at (0,0). BG1–3
//! reuse the main bases and sizes. BG0 has independent sub-screen settings.
//! The sample is still subject to the selected pixel's transparency.
//! Priority, base addresses, scroll, and affine coefficients/center latch
//! on the next HSYNC. Mode, size, wrap and program control are immediate
//! (within three DCK). Mid-display writes to immediate registers may
//! disturb that raster. \[1]\[2]\[3]
//!
//! **Affine.** Only BG0, with R12 bit 12 and a rotated microprogram. Only
//! 2/4/8 bpp and YUV844. Let `dx = screen_x + scroll_x - center_x` and
//! `dy = screen_y + scroll_y - center_y`, using integer coordinates.
//! With the signed encoded coefficients, form `ax = A*dx + B*dy + 256*center_x`
//! and `ay = C*dx + D*dy + 256*center_y`. Discard the eight low bits
//! after the sum by arithmetic right shift, rounding towards minus infinity.
//! Sample the resulting integer coordinates without interpolation. Moving
//! one output dot to the right adds raw A to ax and raw C to ay. An identity
//! matrix is {0100,0000,0000,0100} hex. With zero center and scroll,
//! A=FF80 gives source X=−1 at output X=1. Use the same BAT/CG pixel
//! selection after transformation. The equations are official. Rounding
//! and width are from the reference, which uses 32-bit accumulators and
//! keeps a 16-bit coordinate after shifting. Actual overflow width and
//! negative-edge behavior need confirmation (U-1729). \[1]\[2]\[3]\[6]
//!
//! **Reference line contract.** Mednafen samples BG registers and renders
//! the BG line at active start, with screen Y = raster − 22 on rasters
//! 22–261. Its line consists of 1,024 active clocks, 48 clocks to raster
//! increment, then 165+128 clocks (normal dot clock) until active start.
//! The reference models register effects at line granularity. For plain
//! scrolling it reduces tile coordinates modulo 256 and reduces
//! out-of-range dimensions to eight pixels, with an invalid width
//! suppressing row-base arithmetic. With R16 clear, its general renderer
//! may still fetch sub data inside the rectangle of maximum main/sub
//! dimensions. Its affine path repeats the main screen when R16 is set,
//! even if the sub-screen settings differ. It also bypasses CG slot remaps
//! for supported affine modes. These are reference divergences from the
//! documented screen selection. Test scroll/latch edges and unequal
//! screens separately (U-1729). \[1]\[2]\[3]\[6]
//!
//! ### 6. Outbound engines
//!
//! **SoundBox (official).** R50 independently starts two KRAM readers.
//! Page is R0F bit 8. On start, load `R58/R5C << 8` (including bank).
//! The first transfer happens in the next `HBlank`, playback starts in the
//! following blank, and clearing enable takes effect immediately. Per
//! enabled channel, transfer one word every `2 << divider` lines. The
//! base ADPCM rate is about 31.47 kHz and each word supplies four samples,
//! low nibble first. Half address is `R5A/R5E << 6`. End is inclusive.
//! On encountering half/end, latch the matching flag regardless of that
//! flag's IRQ enable. At end reload the start in ring mode, or clear that
//! channel enable and cease fetching in linear mode. Both channels can
//! transfer in the same `HBlank`. The SoundBox handles codec state and mixing.
//! \[1]\[2]
//!
//! **SoundBox reference boundary.** Mednafen reloads the start immediately
//! on a 0→1 enable and transfers a word on SoundBox's nibble demand. The
//! half flag fires when the incremented next pointer equals the half
//! address. The end test is equivalent to using the last word inclusive
//! and takes precedence over half if both would fire. Repeat/stop and
//! event masks match the register table. U-1730 tracks the phase and
//! half/end coincidence on a console. \[6]\[14]
//!
//! **Rainbow (official).** With R40 bit 0 on, a match at R42 loads R41 and
//! R43 for a new transfer. Page is R0F bit 12. Send low byte then high
//! byte of each word on the K-R bus, incrementing after the pair, with
//! the source bank/page held over wrap. The decoder indicates demand
//! with REQR. Each block consumes 16 raster periods and takes effect on
//! the 16th HSYNC after its header. After a block the decoder stops
//! requesting, but KING has already read ahead. Pad each compressed block
//! with three zero words. The next block receives prefetched data first.
//! For continuous playback resume the cursor across blocks. After the
//! count (valid 1–16) a subsequent raster match reloads the programmed
//! origin, enabling split playback and repeat each field. Writes to origin
//! and count during transfer affect later transfer work, and changing the
//! start raster during a run schedules the next match after the current
//! run. Clearing enable stops the documented transfer. At raster 262,
//! there is no noninterlaced presentation, and in interlace only the
//! field that contains 262 can match. \[1]\[2]
//!
//! **Rainbow reference boundary.** Mednafen schedules a block at active
//! start, then calls the decoder for the compressed bytes at that time.
//! It swaps output buffers after 16 subsequent rasters less than 262.
//! The byte cursor leaves its bank fixed and wraps modulo 0x40000 bytes.
//! Raster 262 can schedule a pending start serviced at raster 0. R40
//! disable drops blocks yet to start and lets the active block's 16-line
//! countdown finish. Mednafen does not model timed read-ahead. PCFXemu's
//! grant and prefetch experiments use the manual's guard size and provide
//! emulator regression results. The actual fetch/REQ phase, mid-run
//! write timing and prefetched depth remain U-1731. \[6]\[9]
//!
//! ### 7. SCSI selection, phases and handshakes
//!
//! **Official.** KING is an initiator on an eight-bit asynchronous bus.
//! A one in the status registers means the corresponding line is asserted
//! (normally low on the wire). The internal drive has target ID 2. To select,
//! place the target bit on DB (and the initiator's ID if identifying the
//! initiator), drive DB via R01 and assert SEL with BSY deasserted. Wait
//! for BSY, then release SEL. The PC-FX SDK uses no arbitration and
//! supplies no target-mode API. \[1]\[2]\[4]\[5]\[12]
//!
//! ```text
//! Phase          BSY  MSG C/D I/O   R03 value   Driver of DB
//! Bus free        0    0   0   0       0       Neither
//! Command         1    0   1   0       2       Initiator
//! Data out        1    0   0   0       0       Initiator
//! Data in         1    0   0   1       1       Target
//! Status          1    0   1   1       3       Target
//! Message out     1    1   1   0       6       Initiator
//! Message in      1    1   1   1       7       Target
//! ```
//!
//! The target asserts REQ when ready for a byte. On input to the host it
//! presents DB before asserting REQ. On output, the host puts its byte on
//! DB before asserting ACK. The receiver accepts it once per handshake;
//! target releases REQ, host releases ACK, and only then can another byte
//! or phase begin. For PIO use R00 for DB, R04 for REQ/phase, and R01 bit 4
//! for ACK, preserving other initiator outputs. Read status and then message
//! with the same handshake. Message 00 means command complete, after which
//! the target releases BSY. R03 matches `(R04 >> 2) & 7`. A REQ in a
//! mismatched phase with DMA mode enabled raises the block IRQ. \[1]\[2]\[6]\[8]
//!
//! **Abort and reset.** Official READ abort requires asserting ATN and
//! continuing DATA IN handshakes until the target notices ATN at a block
//! boundary. Send MESSAGE OUT 06 (ABORT), release ATN during the final
//! handshake and wait for BUS FREE. Releasing ACK between every byte is
//! still necessary. RST aborts the transaction and returns the target to
//! bus free. The reference resets mode pages, clears pending data work,
//! stops CD-DA and clears the KING R00/R02/R03 and pseudo-DMA latch
//! on a rising reset. The target's bus reset retains the last valid Q
//! and pending sense, which are cleared by full chip power-on. It enters COMMAND on SEL without testing DB, intercepts ATN
//! whenever REQ and ACK are both low, and treats every MESSAGE OUT byte as
//! ABORT. Physical selection and abort boundaries remain U-1732. \[2]\[4]\[6]\[8]
//!
//! ### 8. Pseudo-DMA, SCSI DMA and subcode capture
//!
//! **Pseudo-DMA.** Clear R0B enable, set R02 bit 1 and match R03 to the
//! bus phase. In DATA IN write R07 to arm, wait for R05 low bit 6 and
//! consume R05 high low byte. Reading it grants ACK and clears DRQ.
//! R06 reads the same latch without taking the byte. In DATA OUT assert
//! bus drive, write R05 low to arm, wait for DRQ, then write the byte
//! to R05 high. COMMAND and MESSAGE OUT take bytes the same way. The
//! controller raises ACK when presenting that byte and
//! reasserts DRQ for the next byte, the last one included. A byte written
//! after the arm but before the first DRQ is kept: a retail game sends its
//! CDBs like that and waits for DRQ after each byte
//! (`single-source (corpus)`). Release ACK once REQ falls. End by
//! clearing DMA mode and, on send, bus drive, then take status/message by
//! PIO. Mednafen paces the automatic handshake on a ten-V810-clock pump.
//! It accepts send starts even without mode set, checks only I/O in the
//! send pump, and checks C/D=0 and I/O=1 in the receive pump. A falling
//! R02 DMA bit clears DRQ, releases ACK and disarms both directions. \[1]\[2]\[6]
//!
//! **Real DMA (official).** Transfer from DATA IN to KRAM, selecting page
//! with R0F bit 0 and bank/offset with R09. Set the even byte count in R0A,
//! R02 DMA, R0B enable and optional END IRQ, then arm with R07. Accept the
//! first byte into the low latch. Accept the second into the high lane and
//! write the pair as one word, then advance R09 within its bank. Where a
//! grant is needed for the word, the controller can hold off acceptance
//! using REQ/ACK backpressure. Once the count ends, clear enable, latch
//! END and optionally raise DMA IRQ. R0B read acknowledges it. R00–R07
//! reads can wait during DMA and writes to those SCSI controls are
//! prohibited. For another chunk of a continuing DATA IN phase, set SED,
//! clear DMA, clear SED, and program the next address/count and re-arm.
//! A new CDB is needed only for a new SCSI transaction. \[1]\[2]\[5]
//!
//! **DMA count and phase edges.** The manual decrements after each byte
//! and describes programmed zero as 256 KiB. Mednafen decrements by two
//! at complete word acceptance modulo 0x40000, clears enable at zero
//! and stops accepting bytes as DMA on a non-DATA-IN phase, leaving
//! a mismatch IRQ if R03 still expects DATA IN. That phase change and
//! DMA END are separate. A zero initial count underflows to 3FFFE after
//! the first pair and completes after 0x40000 bytes or leaves the byte
//! count unfinished at phase change. Firmware can use the phase IRQ to
//! finish a short or phase-driven read. PCFXemu validates per-byte count
//! by emulator tests. Its exact-length trailing-handshake hypothesis is
//! opt-in, with reports of a particular homebrew hang but no bus capture
//! proving an extra byte requirement. Retail driver traces under PCFXemu
//! show bounded chunk re-arms, and SDK title traces show count-zero
//! transfers, both using READ(10). These traces confirm the software's
//! requests. A separate console PIO probe shows long reads can fail with
//! a fast timer IRQ and only recover after SCSI reset. The observation
//! does not settle the failing edge or justify a deterministic IRQ-rate
//! threshold. Keep these timing questions in U-1733. \[1]\[2]\[6]\[9]\[10]
//!
//! **Subcode capture.** R08 enable captures the serialized CD subcode.
//! Each sector has S0, S1 and 96 P–W symbols. KING replaces P with SCOR:
//! return 00 for S0, 80 for S1 and bits 6:0 of each subsequent symbol,
//! overwriting the old byte and raising the optional capture IRQ.
//! Nominal symbol rate is 7,350 Hz. The manual describes eight clock
//! pulses to sample SCOR and Q–W within each symbol, and overwriting
//! within about 130 µs. The reference supplies a symbol every six CD-DA
//! sample pairs, including the two sync positions, only while the
//! CD-DA clock is advancing. Target Q-buffer updates on data reads are
//! separate from this KING capture path. \[1]\[2]\[6]\[8]
//!
//! ### 9. CD target command framing and data reads
//!
//! Unless marked official, the command tables specify the Mednafen 1.32.1
//! PC-FX target. Commands use zero-based CDB byte indices, hexadecimal
//! opcodes, and big-endian integers. Send 6 bytes for opcode high nibble
//! 0–1, 12 for A–B, and 10 otherwise. Unnamed request fields are zero for
//! normal commands and response bytes are zero unless specified. Each
//! DATA IN reply is followed by status and message 00. Return status 00
//! on GOOD, 02 on CHECK CONDITION, and 04 on CONDITION MET. Allocation
//! lengths cap the actual reply except where stated. The commands
//! 00, 08, 0B, 1B, 25, 28, 2B, 34, 42–45 (implemented entries), 47–49,
//! 4B, A5, A8–A9, D2, D8–DE require a ready medium in the reference.
//! The first such command after loading a new medium reports unit
//! attention and consumes the disc-change flag. \[4]\[8]
//!
//! The drive manual also defines BUSY (08) and RESERVATION CONFLICT
//! (18), and permits typed addresses for 28, 2B and A8. Bits 7:6 of
//! the last byte select 32-bit LBA, BCD MSF in b2–4, or BCD track
//! in b2, with the remaining address bytes zero in the BCD forms.
//! The reference treats these three commands' address as LBA. \[4]\[8]
//!
//! ```text
//! Code  Command              CDB fields and result
//! 00    TEST UNIT READY      No fields, GOOD once medium checks pass.
//! 01    REZERO UNIT          No fields, GOOD; reference does not move sled.
//! 03    REQUEST SENSE        b4 allocation; reference sends all 18 bytes.
//! 08    READ(6)              b1[4:0], b2, b3 form 21-bit LBA. b4 count,
//!                            zero selects 256 sectors.
//! 0B    SEEK(6)              Same address as 08, no data reply.
//! 0D    NO OPERATION         No fields, GOOD.
//! 12    INQUIRY              b4 allocates up to 36 bytes, see below.
//! 15    MODE SELECT(6)       b1 bit 4 PF, b4 DATA OUT byte count.
//! 1A    MODE SENSE(6)        b1 bit 3 DBD, b2 page control (7:6) and
//!                            page (5:0), b4 allocation.
//! 1B    START/STOP UNIT      b1 bit 0 IMMED, b4 bit 1 LOEJ, bit 0 START.
//!                            Reference returns GOOD, no spindle changes.
//! 1E    PREVENT/ALLOW        b4 bit 0 PREVENT. Reference always 05/27.
//! 25    READ CAPACITY        b2–5 LBA, b8 bit 0 PMI. Reply 4-byte last LBA
//!                            then 4-byte block length (reference 2048).
//! 28    READ(10)             b2–5 LBA, b7–8 sector count (zero = no data).
//! 2B    SEEK(10)             b2–5 LBA; no data reply.
//! 34    PREFETCH             b2–5 LBA, CONDITION MET (04) below lead-out,
//!                            05/25 otherwise. Reference has no data phase.
//! 42    READ SUBCHANNEL      b1 bit 1 MSF, b2 bit 6 SUBQ, b3 format,
//!                            b6 track (format 3), b7–8 allocation.
//! 43    READ TOC             b1 bit 1 MSF, b6 start track, b7–8 allocation.
//! 44    READ HEADER          b1 bit 1 MSF, b2–5 LBA, b7–8 allocation.
//! A8    READ(12)             b2–5 LBA, b6–9 sector count (zero = no data).
//! DB    SET STOP-TIME        b1[4:0] BCD minute, b2 BCD second. Official
//!                            default 10:00, zero disables automatic stop.
//!                            Reference accepts without motor side effects.
//! DC    EJECT                b1 bit 0 IMMED; reference 05/27 on console.
//! DD    READ SUBCODE-Q       b1 allocates up to 10 bytes.
//! DE    DIRECTORY/NEC TOC    b1[1:0] type, b2 selector (types 2 and 3).
//! ```
//!
//! **Sense.** CHECK CONDITION replaces the pending `key/ASC/ASCQ`. REQUEST
//! SENSE sends bytes 0=70, 2=key, 7=0A, 12=ASC, 13=ASCQ, 14=FRU (zero),
//! and consumes the pending tuple. Examples (`key/ASC[/ASCQ]`): tray open
//! 02/0D, empty 02/0B, media changed 06/28, unsupported opcode 05/20,
//! invalid address 05/21, invalid parameter 05/22, end of volume 05/25,
//! invalid request in CDB 05/27, audio inactive 05/2C, data track passed
//! to audio play 03/1C, data read of audio track 03/1D, header 03/16,
//! uncorrectable L-EC 03/11/05. Official fixed sense can duplicate the
//! sub-error in byte 9 and put ID 2 in bits 5:3 of byte 8. It can set
//! byte 0 bit 7 and return an error address in bytes 3–6. The reference
//! leaves those fields zero. The manual uses b4=0 for a four-byte
//! response and otherwise transfers min(b4, 18). It clears old sense
//! on every command except 0D. The reference keeps it until 03 or a
//! new CHECK CONDITION. \[4]\[8]
//!
//! **Inquiry.** First eight bytes `05 80 02 00 1F 00 00 00`, then
//! 8-byte vendor `NEC`, 16-byte product `CD-ROM DRIVE:FX` and 4-byte
//! revision `1.0`, each space-padded. Reference b4=0 yields GOOD without
//! data. The revision's last byte matters: the reference records
//! Miraculum issuing MODE SELECT page 29 when it sees 45 there. The
//! manual lists b1[7:5] as LUN, 7F in response byte 0 for nonzero
//! LUN, and revision `1.0E` on PC-FX Board/FXGA. The console
//! reference ignores LUN. \[4]\[8]
//!
//! **Reading.** The reference starts the data timer one sector interval
//! after a PC-FX READ CDB. Use `floor(2048 * 21477273 / 307200)` V810
//! clocks per sector at the reference's 2× setting. COMMAND drops REQ
//! while waiting. Queue complete sectors in order. Offer one byte per
//! REQ and defer sector production when the target buffer is full
//! (reference capacity 65,536, requires 2,352 free before adding one
//! sector). DATA IN may idle while a later sector arrives. Good status
//! becomes ready only after the final byte has been acknowledged. READ
//! stops CD-DA. Validate the starting track and stop at lead-out. The
//! reference offers 2,048 user bytes at raw offset 16 for mode 1, 24
//! for mode 2 form 1, rejecting other modes and bad EDC/ECC. Its
//! initial data-track test is ineffective, so an audio-sector payload
//! typically fails the raw-sector check with 03/11/05. The documented
//! track-type check can return 03/1D. Actual sector windows programmed
//! by MODE SELECT are in note 10. READ
//! tolerates equality to lead-out through the initial upper-bound check,
//! then fails when it tries to produce a sector there. A zero-length
//! READ at lead-out that reaches the count check reports 03/16. SEEK
//! rejects LBA at or after lead-out with 05/25, otherwise stops CD-DA
//! and returns GOOD immediately without changing the sub-Q position.
//! The reference's idealized transfer timer does not model real seeks,
//! spindle spin-up, rotational delay, retries or the hardware buffer
//! size (U-1734). \[4]\[6]\[8]\[11]
//!
//! **Capacity and header.** 25 with PMI clear returns lead-out minus one.
//! With PMI set, use the sector before the next change of track type
//! (test TOC control bit 2) or lead-out minus one. For LBA before the first
//! track, return first start minus one with PMI. Addresses above 05FF69
//! give 05/25. 44 reads and validates the data sector and returns its
//! mode byte, three zeros, then the header position. That position is
//! four bytes of LBA or `00 mm ss ff` binary absolute MSF. Both commands
//! stop CD-DA on success. For 44 the reference sends all 8 bytes on a
//! nonzero allocation, returns GOOD with no data on zero, and gives
//! 05/22 for address outside the program area. \[4]\[8]
//!
//! **Other documented commands.** 16/17 RESERVE/RELEASE have six-byte
//! CDBs with zero parameters and no data phase, reserving for/releasing
//! the selecting initiator. Bus reset releases the reservation. 1D SEND
//! DIAGNOSTIC has six bytes, b1 bit 2 SELF requests the drive's self-test,
//! with all other arguments zero and no data phase. 2F/AF VERIFY take
//! b2–5 address and the count in b7–8 or b6–9 respectively. Their final
//! byte bits 7:6 select LBA, BCD MSF in b2–4, or BCD track in b2. Verify
//! has no data phase. The manual counts unreadable sectors in page 2A.
//! The 1.32.1 target omits these five opcodes (05/20). PCFXemu reports
//! firmware-handler probes for reservation and zero-count VERIFY, and
//! models them and a healthy 1D as GOOD. Its incomplete diagnostic probe
//! does not establish the real result. U-1734 tracks these and cold-drive
//! timing. Do not select behavior from the optional FX-SCSI board. \[4]\[8]\[11]
//!
//! PCFXemu also reports partial decoding for ten-byte WRITE BUFFER (3B)
//! and READ BUFFER (3C), with b1=01, b2=00 and b9=00. Its modeled reply
//! to that form is 05/20, and other values of those bytes give 05/22.
//! The actual data phase and guest usage remain unverified. In the 1.32.1
//! baseline both opcodes return 05/20. \[8]\[11]
//!
//! ### 10. MODE SELECT and MODE SENSE
//!
//! **Official, PC-FX only.** A zero-length 15 resets mode settings. With
//! PF=0 send 10 bytes, with byte 4 `XA:SH:000:EC:EJ[1:0]` and byte 9 low
//! nibble retry count. Normally XA=SH=EC=EJ=0 and retry=15. For XA media
//! identified by A0 PSEC=20, the default is XA=SH=1 and EJ=01. EC=1
//! requests disabling correction, subject to the sector-type rules in
//! the drive manual. Sector offsets and counts for data reads:
//!
//! ```text
//! PF=0 mode                         Raw offset   Count
//! EJ=10 (all XA, SH settings)           16        2336
//! EJ=11 (all XA, SH settings)           12        2340
//! EJ=00/01, XA=0                        16        2048
//! EJ=00/01, XA=1, SH=0                  16        2056
//! EJ=00/01, XA=1, SH=1                  24        2048
//!
//! PF=1 block length   2048       2056   2324   2332   2336   2340
//! Density 00 offset    16         —      —      —      16     12
//! Density 81 offset    24         16     24     16     16     12
//! ```
//!
//! With PF=1 use a four-byte header (zero, medium type, device-specific,
//! descriptor length), then the optional eight-byte descriptor (density
//! at +0, capacity at +1..3 on MODE SENSE, block length at +5..7) and
//! mode pages. Unsupported density/length pairs are rejected. Return the
//! selected block length in READ CAPACITY and the selected descriptor in
//! MODE SENSE so software can save and restore it. This matters for
//! the Photo CD path and for 2336-byte movie data. PCFXemu's drive note
//! describes an XA-tagged disc with Mode 1 boot sectors failing on
//! console, consistent with the shifted XA default window. Its invalid
//! list sense and detailed Form 2/error retry rules remain U-1734.
//! \[4]\[11]
//!
//! Official vendor MODE SENSE returns a ten-byte page-0 reply: byte 0
//! is 09, byte 1 is the medium type, byte 2 bit 7 is write protect,
//! byte 3 is zero, byte 4 is the current XA/SH/EC/EJ byte, bytes 5–8
//! are zero, and byte 9 is the current retry count. \[4]
//!
//! **Mednafen baseline differences.** 15 with length zero returns GOOD
//! without changing settings. Both PF values use the same parser. Discard
//! an in-bounds multiple-of-eight block descriptor region, and treat
//! special code 00 plus five bytes as a no-op. Other pages need the
//! listed payload lengths. Invalid or truncated lists return 05/22.
//! The supported page payloads are below in response order for page 3F.
//! Input mask bits select which incoming bits update current values.
//!
//! ```text
//! Page  Size   Default payload                          Reported mask / write mask
//! 28     4     00 00 00 00                              all 00 / all FF
//! 29     1     00                                       00 / FF
//! 2A     2     00 11                                    00 00 / FF FF
//! 2B     1     00                                       00 / FF
//! 0E    14     04 00 00 00 00 00 01 FF 02 FF 00 00 00 00
//!              report bits: [0]=04 [3]=01 [6]=01 [8]=02
//!              write bits:  [0]=04 [3]=01 [6]=03 [8]=03
//! ```
//!
//! Page 29 controls buffering in the manual, 2A error counts, 2B pitch,
//! and 0E output ports and immediate status. The reference persists
//! pages 28–2A without changing read behavior. MODE SENSE chooses
//! current, changeable, or default via PC=0/1/2. PC=3 and unknown pages
//! return 05/22. Omit descriptor with DBD; otherwise return density 00,
//! count 00006E, block size 000800. The response header is length minus
//! one (after allocation truncation), medium 00, device-specific 00,
//! descriptor length 0 or 8. Each page is its number, payload length,
//! and payload. Page 00 instead requires DBD=PC=0 and sends
//! `09 00 80 00 00 00 00 00 00 0F` truncated to b4. Allocation zero
//! returns GOOD before validation. \[4]\[8]
//!
//! ### 11. TOC, positions and sub-Q replies
//!
//! Absolute MSF counts `LBA + 150` frames, at 75 frames/s and 60 s/min.
//! Relative MSF counts frames without adding 150. A conventional TOC
//! supplies first/last track, index-1 start LBA, ADR and control for each
//! track, and lead-out LBA. Control bit 2 marks data. In raw sub-Q, pack
//! bit 6 of each of the 96 P–W bytes MSB first, making 12 bytes. A
//! CRC-valid record updates last-valid Q and its ADR cache, with byte 0
//! high nibble CONTROL and low nibble ADR. For position (ADR=1), Q1=track,
//! Q2=index, Q3–5=relative MSF, Q6=0, Q7–9=absolute MSF, Q10–11=CRC.
//! Track/index/MSF in Q are BCD. Preserve the previous record on CRC
//! failure. Reset/medium initialization starts the Q caches empty. \[2]\[4]\[8]
//!
//! **43 READ TOC.** b6=0 starts at track 1 in the reference, AA starts
//! at lead-out, and other values above last track fail with 05/22.
//! b1 other than MSF, b2–5 or b9 nonzero also fail. Allocation zero
//! returns GOOD before checking these fields. The header has a 16-bit
//! length (untruncated length minus two) and first/last track binary.
//! Follow with eight bytes per track through lead-out: zero,
//! `(ADR << 4) | control`, track binary (AA for lead-out), zero,
//! then LBA or `00 mm ss ff` binary absolute MSF. \[4]\[8]
//!
//! **DE NEC directory.** Type 0 returns `first, last, 00, 00` (BCD track).
//! Type 1 returns BCD absolute lead-out MSF and one zero. Type 2 returns
//! the addressed track's BCD start MSF and its control nibble. b2 is
//! the BCD track and must be in the first–last range inclusive, else
//! 05/21. Type 3 starts with a 16-bit count of following bytes and records
//! of ten bytes: `control << 4, 00, point, M,S,F, 00, PM,PS,PF`.
//! A0 gives first track and disc ID in PM/PS, A1 gives last track in PM,
//! and A2 gives lead-out MSF in PM/PS/PF. Select one of these via b2, or
//! b2=00 for all three followed by a record for each track, ascending,
//! with BCD point and absolute start MSF. Reference synthesizes M/S/F
//! starting at 00:00:00 and increments it for successive records.
//! Reference PS for A0 is zero (official 00 ordinary, 10 CD-I, 20 XA).
//! B0 gives two records of zero bytes in the reference, matching the
//! normal single-session disc rule. For hybrid discs the manual specifies
//! the B0 Q-mode-5 records for last and penultimate sessions. Other
//! selectors give 05/21. These raw TOC fields are in U-1735. \[4]\[8]\[11]
//!
//! **DD READ SUBCODE-Q.** Reply starts with audio status (00 playing or
//! scanning, 02 paused, 03 stopped), then Q0–Q5 and Q7–Q9 from the last
//! accepted ADR=1 record. The reference returns min(b1, 10) bytes, even
//! for b1=0 (empty DATA IN followed by status). The NEC manual describes
//! a five-bit byte count. \[4]\[8]
//!
//! **42 READ SUBCHANNEL.** Header `00 status length_hi length_lo` with
//! 11 playing/scanning, 12 paused, 13 stopped and length excluding
//! this header. With SUBQ=0 the payload is empty. With SUBQ=1 start the
//! payload with format. Format 1 then gives ADR/CONTROL with nibbles
//! swapped from Q0, Q1 track and Q2 index (BCD in the reference), four
//! bytes absolute position, four relative. With MSF set the positions are
//! `00 mm ss ff` binary, else 32-bit LBA and signed relative frame count
//! (reference directly converts the unsigned Q digits for relative time).
//! Format 2 pads its format byte with three zero bytes, then 16 zero
//! bytes (unavailable MCN). Format 3 follows the format byte with the
//! swapped ADR/CONTROL, the binary b6 track and zero, then 16 zero
//! bytes (unavailable ISRC). Format 0 uses the format-1 layout followed
//! by two 16-byte zero fields. Nonzero allocation is truncated after
//! forming the header. Format >3 or format 3 with an invalid track
//! returns 05/22. \[4]\[8]
//!
//! ### 12. CD-DA start, stop, scan and output
//!
//! ```text
//! Code   CDB fields and reference action
//! 45/A5  PLAY AUDIO(10/12): b2–5 LBA. Length b7–8 (45) or b6–9 (A5).
//! 47     PLAY AUDIO MSF: b3–5 start, b6–8 end, binary absolute MSF.
//! 48     PLAY TRACK/INDEX: b4 track, b5 index, b7 end track, b8 end
//!        index. Reference uses track starts, ignoring both indices.
//! 49/A9  PLAY TRACK RELATIVE: b2–5 signed relative LBA; start track
//!        b6 (49) or b10 (A9); length b7–8 (49) or b6–9 (A9).
//! 4B     PAUSE/RESUME: b8 bit 0 resumes when set, pauses otherwise.
//! D2     SCAN: b1 bit 0 reverse, bit 1 speed, end address as below.
//! D8     SEARCH: b1 bit 0 starts playback; clear to seek and pause.
//! D9     PLAY TO END: b1[2:0] mode, end address as below.
//! DA     STILL: pause, no fields.
//! ```
//!
//! **Address and range.** D2/D8/D9 use b9[7:6]. In the reference, 0
//! selects 24-bit BE LBA in b3–5 (official drive diagrams allow b2–5).
//! 1 selects BCD absolute MSF in b2–4 and 2 selects BCD track in b2.
//! 3 is invalid (D2 defaults to endpoint zero). For D8/D9 reject zero
//! or non-BCD track and invalid BCD time with 05/22. Last track + 1
//! selects lead-out and higher tracks give 05/25. Audio range start
//! is inclusive, end exclusive. 45/A5, D8 and track-based play using
//! their common path require first track start ≤ start ≤ lead-out,
//! return GOOD for zero length after bounds checks, and reject a
//! nonempty request starting on a data track with 03/1C. Relative plays
//! also require a valid anchor track and strictly exclude lead-out as
//! a start. 48 validates the start track and uses the selected end
//! track's TOC LBA. 47 requires nonnegative start/end and start before
//! lead-out (05/25); reversed ends give 05/21 and equal ends are a
//! successful no-op. The reference 47 does not prevalidate track type.
//! Pause/resume, STILL and D9 give 05/2C if stopped. \[4]\[8]
//!
//! **State transitions.** A fresh play starts the first sector on the
//! next CD-DA sample event. D8 uses lead-out as initial end, in normal
//! playing or silent paused state. D9 keeps the current cursor and
//! installs the end. Modes 0/4 are silent/looping, respectively, and
//! other modes play normally in the reference. Official D9 also defines
//! 1/2 as mono left/right and 5 as holding command completion until
//! play ends or an ABORT; official page 0E bit 2 controls immediate
//! status for standard play commands. The baseline replies immediately.
//! D2 with a nonzero b1[1:0] starts scanning if playback is active.
//! Each sector it steps ±24 sectors, clipped to the scan endpoint.
//! The reference uses the direction bit and no distinct high-speed
//! step. D2 sends GOOD even when stopped, unlike the manual's 05/2C
//! case. A stop, pause or scan keeps the most recent valid sub-Q.
//! \[4]\[8]
//!
//! **Audio path.** A raw 2,352-byte audio sector gives 588 pairs of
//! signed 16-bit L/R PCM in the reference disc interface's little-endian
//! format, at 44,100 pairs/s nominal. Advance the cursor only in play or
//! scan; in play increment one LBA per sector. Check for end before
//! loading the next sector. Loop mode reloads the start; normal and
//! silent modes stop. Lead-out and unavailable media stop even if the
//! requested end is farther away. Refresh Q at each sector, emit 98
//! subcode positions per sector including the sync pair, silence data
//! sectors and silent playback, and apply CD pre-emphasis compensation
//! when the valid Q control nibble bit 0 requests it. Page 0E port selectors
//! default to left for port 0 and right for port 1. In the reference, bit 0
//! chooses left, else bit 1 chooses right, else mute. Page 2B is signed
//! percent pitch adjustment, clamped to ±32 by the reference (rate
//! `44100 + 441 * pitch`), with BIOS settings typically ±10. SoundBox
//! controls the board CD-DA volume per side; decoder resampling and
//! filtering are downstream of the KING transport. \[4]\[8]\[12]\[14]
//!
//! ### 13. Scope of PC Engine CD sharing
//!
//! **Single-source (same target implementation).** PC Engine and PC-FX can
//! share core SCSI phases, per-byte REQ/ACK, disc/TOC abstraction, Q
//! extraction, nominal PCM pacing, and the target concepts behind 00,
//! 03, 08, D8, D9, DA, DD and DE. The same reference target uses different
//! policies for the two systems. The PC Engine host interface has no KING
//! registers, KRAM DMA, phase-match IRQ, ADPCM word shuttling or Rainbow
//! scheduler. Those are PC-FX. \[6]\[8]\[15]
//!
//! On PC Engine the reference returns status 01 for failure, has a
//! 2,048-byte target FIFO with an eight-sector initial READ delay, and
//! uses a different transfer rate. Its D8 treats any nonzero play byte
//! as play, maps track zero to 1 and tracks beyond last to lead-out, and
//! suppresses repeated identical playing starts within ~190 ms. PCE D9
//! mode 0 stops, 1 loops, 2 plays with a completion IRQ, and other
//! values play normally. Its DD always sends ten bytes, with byte 1 set
//! to zero. Its DE types 0/1 send two/three bytes, and type 2 allows AA as
//! lead-out. PC-FX uses the rules above for these opcodes, plus its
//! expanded standard and NEC command tables, MODE SELECT/SENSE and XA
//! sector windows. The reference's common data-sector validator accepts
//! Mode 2 Form 1 for both systems, which does not establish PC Engine
//! hardware support. \[8]\[15]
//!
//! ## Known unknowns
//!
//! - U-1724 — undefined reads and reset state outside the measured register aliases.
//! - U-1725 — coincident IRQ causes, acknowledgement strobes and reset hold.
//! - U-1726 — K-BUS grant phases, CPU posted write visibility and wait timing.
//! - U-1727 — malformed BG programs, contention bank and stale fetch data.
//! - U-1728 — external-dot CG indexing, limits and slot timing on silicon.
//! - U-1729 — scroll/affine boundary, accumulator width and HSYNC sampling.
//! - U-1730 — ADPCM transfer phase and simultaneous half/end flags.
//! - U-1731 — Rainbow REQR, prefetch depth and start/stop races.
//! - U-1732 — SCSI bus selection, abort and handshake timing.
//! - U-1733 — DMA residual/END timing and long PIO reads during timer IRQ.
//! - U-1734 — drive command coverage and error/seek/spindle timing.
//! - U-1735 — lead-in TOC and sub-Q / CD-DA endpoint behavior.
//!
//! ## References
//!
//! Research provenance: Stage 1 inspected Mednafen 1.32.1 emulator source,
//! Hudson/NEC public manuals, board reconstruction and programming notes,
//! and PCFXemu's published investigations. Its hardware runs, software
//! traces, and emulator fits have distinct confidence. Mednafen and
//! PCFXemu share ancestry and count as one emulator lineage. Firmware,
//! ROM images and captures were not opened for this spec. Stage 2 can
//! work from this header and the unknowns ledger.
//!
//! 1. Hudson Soft, *`HuC6272` Device Description*, chapters 1–2,
//!    [original C6272_1.WRI](https://github.com/gameblabla/pcfx_toolchain/blob/0ba9e9814ece14c29206aa9bcad1c74f9432ed19/DOCUMENTATION/ORIGINAL_JPN/C6272_1.WRI).
//!    Translation `C6272_1/C6272_1.md:82–202,246–1237`.
//! 2. Hudson Soft, *`HuC6272` Device Description*, chapter 3,
//!    [original C6272_2.WRI](https://github.com/gameblabla/pcfx_toolchain/blob/0ba9e9814ece14c29206aa9bcad1c74f9432ed19/DOCUMENTATION/ORIGINAL_JPN/C6272_2.WRI).
//!    Translation `C6272_2/C6272_2.md:17–303,319–469,471–837,1186–1243`.
//! 3. Hudson Soft, *`HuC6272` Device Description*, reference appendix,
//!    [original C6272_3.WRI](https://github.com/gameblabla/pcfx_toolchain/blob/0ba9e9814ece14c29206aa9bcad1c74f9432ed19/DOCUMENTATION/ORIGINAL_JPN/C6272_3.WRI).
//!    Translation `C6272_3/C6272_3.md:16–386,387–582,631–950`.
//! 4. NEC, *Explanation of SCSI Commands*,
//!    [SCSICMD.TXT](https://github.com/gameblabla/pcfx_toolchain/blob/0ba9e9814ece14c29206aa9bcad1c74f9432ed19/DOCUMENTATION/ORIGINAL_JPN/SCSICMD.TXT).
//!    Translation `SCSI/SCSICMD_E.txt:76–156,160–1549,1551–1912,1930–2265`.
//! 5. NEC/Hudson, *SCSI Library Overview and Functions*,
//!    `SCDEV_E.txt:25–26,46–85,109–188`, in the pinned toolchain's
//!    `DOCUMENTATION/ENGLISH_TRANSLATION/SCSI`.
//! 6. Mednafen Team, [Mednafen 1.32.1](https://mednafen.github.io/releases/),
//!    `src/pcfx/king.cpp:378–487,659–693,810–884,950–1683,1685–1731,
//!    1820–1884,1887–2380,2489–2556,2623–2658,2975–3095` and
//!    `src/pcfx/king-bgfast.inc:30–201`. PC-FX accurate CPU mode, 2× CD.
//! 7. Mednafen 1.32.1, `src/pcfx/io-handler.inc:23–27,94–98,170–174,242–246`,
//!    `src/pcfx/mem-handler.inc:131–135,316–325`,
//!    `src/pcfx/interrupt.h:24–37`, `src/pcfx/pcfx.h:54–56`.
//! 8. Mednafen 1.32.1, `src/cdrom/scsicd.cpp:177–187,227–295,334–591,
//!    635–1053,1076–1528,1530–2335,2335–2452,2487–2756,2758–3111,
//!    3132–3167`.
//! 9. gameblabla et al., [PCFXemu](https://github.com/gameblabla/pcfxemu/tree/46e09734a9204c0bee09736bc54c68ba358abf55),
//!    `docs/KRAM_POSTED_LATCH_V12.md:3–16,29–54`,
//!    `docs/KRAM_TIMING_DEFAULT_V14.md:13–51`,
//!    `docs/KBUS_REQUESTS_V15.md:27–95`,
//!    `docs/DEFERRED_KBUS_V16.md:3–30`,
//!    `docs/RAINBOW_PREFETCH_V17.md:5–50`,
//!    `docs/SCSI_BACKPRESSURE_V18.md:3–32`. Manual analysis and emulator
//!    regressions. The V12 write throughput is an observer report.
//! 10. PCFXemu at \[9], `docs/king-rst-irq-hold.md:5–29`,
//!     `docs/king-pio-read-erratum.md:16–64`,
//!     `docs/king-dma-erratum.md:3–57`,
//!     `docs/cd-loading-survey.md:3–88`. Console outcomes for RST and PIO,
//!     hypotheses for the DMA trailing byte, and emulator instrumentation
//!     of software command streams.
//! 11. PCFXemu at \[9], `docs/cd-drive-model.md:12–71,95–139`,
//!     `docs/PCFX_CD_MCU.md:79–85,130–160`, `docs/cd-stall.md:1–44`.
//!     Official parameter interpretation, console outcomes and timing
//!     fits, with firmware-handler results reported secondhand.
//! 12. pcfx-devel, [PC-FX Info](https://github.com/pcfx-devel/PC-FX_Info/tree/45b55916458f0b052a89b805ea943d8879297c9f),
//!     `PC-FX/schematics/CD_board/scsi1.kicad_sch:17983–18365`,
//!     `PC-FX/schematics/CD_board/dsp.kicad_sch:10642–10678`,
//!     `PC-FX/schematics/CD_board/pcm.kicad_sch:5579–5615`. Physical CD
//!     board survey and reconstruction establish wiring, with no cycle
//!     measurements for the KING interface.
//! 13. pcfx-devel, [PC-FX Programming Notes](https://github.com/pcfx-devel/PC-FX_Programming_Notes/blob/276ed1ccf348c90f17b4e6b1944c932399fcb824/README.md),
//!     `README.md:79–82,122–146,240–252,275–284,300–307`. Homebrew
//!     guidance and board decode. CPU loop measurements do not measure
//!     the KING register or transfer timing.
//! 14. Mednafen 1.32.1, `src/pcfx/soundbox.cpp:233–240,424–434,467–501,632–635`.
//! 15. Mednafen 1.32.1, `src/cdrom/scsicd-pce-commands.inc:6–258` and
//!     `src/pce/pcecd.cpp:447`.
//! 16. PCFXemu at \[9], `docs/FE_LAB_HW_FIT.md:1–35,54–87` and
//!     `docs/DIAG12_HW_FIT.md:1–38`. Reported console loop measurements,
//!     register readback and contention tests, with fitted emulator
//!     parameters distinguished from observed values.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

/// Number of separately addressed 16-bit KRAM banks in console 4M mode.
pub const KRAM_BANKS: usize = 2;

/// Number of pages in each KRAM bank in console 4M mode.
pub const KRAM_PAGES: usize = 2;

/// Number of 16-bit words in one bank and one page.
pub const KRAM_WORDS_PER_BANK_PAGE: usize = 0x2_0000;

/// Number of programmable background fetch slots across both banks.
pub const BG_PROGRAM_SLOTS: usize = 16;

/// Number of rasters in a Rainbow transfer block.
pub const RAINBOW_BLOCK_LINES: usize = rainbow::WINDOW as usize;

pub mod bus;

mod bg;
mod king;
mod rainbow;
pub mod scsi;
mod scsi_dma;
mod scsi_pio;
mod sound;
mod state;

pub use bg::{Affine, BgFetch, BgPixel, LayerView};
pub use king::{
    ACTIVE_START, CLOCK_HZ, CLOCKS_PER_LINE, FIRST_ACTIVE_RASTER, King, KingDebugView, KramAddress,
    KramBank, KramClient, KramOperation, KramPage, LAST_ACTIVE_RASTER, LINE_PIXELS,
};
pub use rainbow::RainbowPort;
pub use scsi_dma::{DmaEffect, DmaEvent, DmaInitiator, DmaLane};
pub use scsi_pio::SCSI_PUMP_CLOCKS;
pub use sound::SoundChannel;
pub use state::{CHUNK, KRAM_ID, KingState, SCHEMA, VERSION};

#[cfg(test)]
extern crate std;
#[cfg(test)]
mod tests;
