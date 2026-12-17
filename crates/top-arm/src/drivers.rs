// SPDX-License-Identifier: MPL-2.0
//! DPC+, CDF, CDFJ and CDFJ+ cartridge driver protocols: what the 6507 sees on the cartridge
//! bus, and the shared RAM layout the custom ARM code works on.
//!
//! **A2600-specific.** The ARM core is [`crate::armv4t`], its memory system is
//! [`crate::lpc2103`], and entry, exit and time are [`crate::harmony`]. The implementation
//! will live in `crates/top-core/src/a2600/cart/` (I-ARMCART #420); the cartridge header
//! there (`mod.rs` note 14) already reserves these four schemes as "unsupported".
//!
//! # Used in
//!
//! | Scheme | Authors of the format | Hardware | Notes |
//! |---|---|---|---|
//! | DPC+ | Darrell Spice Jr. | Harmony, Melody | 32 KiB image, 6 banks |
//! | CDF | Chris Walton, Darrell Spice Jr., Fred Quimby | Harmony, Melody | 32 KiB, 7 banks |
//! | CDFJ | CDF plus John Champeau | Harmony, Melody | 32 KiB, 7 banks, two jump queues |
//! | CDFJ+ | same | Harmony, Melody, larger-flash `LPC213x` | up to 512 KiB, 8 banks |
//!
//! The names come from the authors listed in Stella's header \[1] (`CartCDF.hxx`, class
//! comment). BUS (Chris Walton's "bus stuffing", a fifth ARM scheme in Stella `CartBUS.cxx`)
//! is **not** in this issue's scope; the references share most of its structure with CDF.
//!
//! # Overview
//!
//! Each scheme gives the 6507 a window at `$1000-$1FFF` (a 4 KiB bank) with a few dozen
//! **hotspot** addresses. The 6507 reads fast data with `LDA` forms, writes parameters, and
//! runs the ARM by writing a CALLFUNCTION hotspot. The state shared with the ARM (data
//! fetcher pointers, music counters, stream tables) lives in the chip's SRAM, where custom
//! code can read and write it.
//!
//! # Image layouts and starting state
//!
//! ```text
//! DPC+ (32 KiB; a smaller image is placed at the end of a 32 KiB buffer)         \[1]\[2]\[3]
//!   flash 0x0000-0x0BFF  driver (3 KiB)           copied to SRAM 0x4000_0000
//!   flash 0x0C00-0x6BFF  six banks, 4 KiB each; custom ARM code is inside this range
//!   flash 0x6C00-0x7BFF  display data (4 KiB)      copied to SRAM 0x4000_0C00
//!   flash 0x7C00-0x7FFF  frequency table (1 KiB)   copied to SRAM 0x4000_1C00
//!   6507: $1000-$107F = registers (reads $00-$27, writes $28-$7F); $1080-$1FFF = bank.
//!   Start bank 5; $1FF6-$1FFB select banks 0-5 (read or write).
//!
//! CDF, CDFJ (32 KiB)                                                              \[1]\[2]
//!   flash 0x0000-0x07FF  driver (2 KiB)           copied to SRAM 0x4000_0000
//!   flash 0x0800-0x0FFF  custom ARM code (2 KiB); then seven 4 KiB banks (28 KiB)
//!   SRAM 0x4000_0800-0x4000_17FF display/data (4 KiB); 0x4000_1800-0x4000_1FFF variables
//!   Start bank 6; $1FF4-$1FFB: $FF4 and $FFB select bank 6, $FF5-$FFA select banks 0-5.
//!
//! CDFJ+ (image 32 KiB up to 512 KiB)                                             \[1]\[2]
//!   flash 0x0000-0x07FF  driver (2 KiB); banks of 4 KiB follow, code lives in them
//!   SRAM 0x4000_0800-0x4000_7FFF data (32 KiB RAM total on the larger part)
//!   Entry and stack words at image offsets 0x17F8 and 0x17F4 (inside bank 0).
//!   Start bank 0; $1FF4-$1FFA select banks 0-6; $1FFB selects bank 0 (Stella) or 7 (Gopher2600).
//! ```
//!
//! Layouts are consensus \[1]\[2] (Stella `CartDPCPlus.cxx:27-77`, `CartCDF.cxx:55-135`;
//! Gopher2600 `dpcplus/version.go`, `cdf/version.go:80-135`, `cdf/static.go`) except the
//! marked differences (U-1490, U-1492). MAME shows the DPC+ layout in a comment only
//! \[3] (`harmony_melody.cpp:40-52`).
//!
//! **Detecting the scheme from the image** (Stella, single-source \[1]): CDF family: the
//! bytes `CDF` repeated at three consecutive 4-byte slots in the first 2 KiB, the byte after
//! the first `CDF` being the version (`J` = CDFJ, 0 = CDF0, anything else CDF1)
//! (`CartCDF.cxx:798-829`); CDFJ+: the ASCII words `PLUS` then `CDFJ` followed by a 32-bit 1
//! in the first 2 KiB (`:737-770`). DPC+ is by file size and the catalogue.
//!
//! # DPC+ register map (6507 cycle, offsets in the `$1000` window)
//!
//! ```text
//! Reads (offset = function * 8 + index; index = low 3 bits)
//!   $00 RANDOM0NEXT  $01 RANDOM0PRIOR  $02 RANDOM1  $03 RANDOM2  $04 RANDOM3
//!   $05 AMPLITUDE (sum of three waveform bytes)    $06,$07 reserved (0)
//!   $08-$0F DFxDATA   byte at counter x, then counter++ (12-bit, wraps)
//!   $10-$17 DFxDATAW  DFxDATA & window flag (0 outside the window)
//!   $18-$1F DFxFRACDATA byte at fractional counter >> 8, then counter += increment
//!   $20-$23 DFxFLAG   $FF inside the window, 0 outside, fetchers 0-3 only; $24-$27 (0)
//! Writes (offset - $28 = function * 8 + index)
//!   $28-$2F DFxFRACLOW  bits 15:8 of the fractional counter
//!   $30-$37 DFxFRACHI   bits 19:16 (low nibble of the value)
//!   $38-$3F DFxFRACINC  increment (8 bits); clears the low fractional byte of the counter
//!   $40-$47 DFxTOP      window top          $48-$4F DFxBOTTOM  window bottom
//!   $50-$57 DFxLOW      counter low byte    $68-$6F DFxHI      counter high nibble
//!   $58 FASTFETCH (value 0 = on)  $59 PARAMETER  $5A CALLFUNCTION  $5B,$5C reserved
//!   $5D-$5F WAVEFORM0-2 (7 bits: waveform number, 32-byte waveforms in display data)
//!   $60-$67 DFxPUSH     counter--, then store      $78-$7F DFxWRITE  store, then counter++
//!   $70 RRESET (random := $2B435044)  $71-$74 RWRITE0-3 (replace one random byte)
//!   $75-$77 NOTE0-2 (frequency word number; the 32-bit word is read from the table)
//! ```
//!
//! # DPC+ behaviour and quirks
//!
//! 1. **Eight data fetchers.** Each holds a 12-bit counter into the 4 KiB display data. DATA
//!    reads at the counter and increments with 12-bit wrap; DATAW returns data only inside
//!    the window. The window flag is not stored: it is computed on demand as
//!    `(top - low byte) mod 256 > (top - bottom) mod 256` giving $FF, otherwise 0 (so a
//!    low byte outside `[bottom, top]` is "in" the window) \[1]\[2] (consensus, Stella
//!    `CartDPCPlus.cxx:283-287,342-364`, Gopher2600 `dpcplus/registers.go:158-168`;
//!    Gopher2600 explains that an eager flag breaks the DPC+ demonstration ROMs).
//!    Flags exist for fetchers 0-3 only. `DFxPUSH` decrements first; `DFxWRITE` stores first.
//! 2. **Eight fractional fetchers.** A 20-bit counter whose bits 19:8 index the display data
//!    and whose low byte is the fraction. After each read the counter adds the 8-bit
//!    increment and wraps at 20 bits. Writing FRACINC also clears the fraction. FRACLOW
//!    writes bits 15:8 and, on drivers called "stable", also clears the fraction; on
//!    "jitter" drivers it keeps it (consensus on which drivers are which: the four driver
//!    digests of the first 3 KiB in Stella `CartDPCPlus.cxx:62-77` and Gopher2600
//!    `dpcplus/state.go:81-100`).
//! 3. **Random generator.** A 32-bit shift register started at $2B435044. NEXT advances it by
//!    rotating right 11 bits and, if bit 10 of the old value was set, exclusive-ORing in `$10ADAB1E`.
//!    PRIOR is the exact inverse. RANDOM0 returns the low byte after the step, RANDOM1-3 the
//!    other bytes with no step \[1]\[2] (consensus, `CartDPCPlus.cxx:151-165,294-312`,
//!    `dpcplus/registers.go:207-232`).
//! 4. **Music.** Three channels. A waveform is a 32-byte table in display data selected by
//!    7 bits. Each channel has a 32-bit counter advanced by its frequency word times the
//!    number of 20 kHz ticks since the last read or call. AMPLITUDE returns the sum
//!    (mod 256) of the three bytes at `waveform*32 + (counter >> 27)`. The frequency word is
//!    read from the frequency table at 4 x the NOTE value \[1]\[2]. Stella derives ticks as
//!    `20000 x cycles / 6507 clock` with a carried fraction (exact in time,
//!    `CartDPCPlus.cxx:167-182`); Gopher2600 advances every 59th 6507 cycle at the NTSC
//!    clock (an integer divisor, `dpcplus.go:784-800`). Contract: the exact rational
//!    advance of [`crate::harmony`] (ADR-0020's 20,000 Hz DPC rule; U-1488).
//! 5. **Fast fetch.** After FASTFETCH = 0, when the 6507 reads an `LDA #imm` opcode ($A9)
//!    from the bank and the **next read** is the operand byte, and that byte is below $28,
//!    the cartridge returns the register at that offset as if it were read directly. The
//!    flag is consumed by the operand, and a second `$A9` read re-arms it \[1]\[2]
//!    (consensus, Stella `CartDPCPlus.cxx:266-272,430-438`, Gopher2600 `dpcplus.go:201-232`).
//!    Whether a branch or other phantom read counts as the operand is untested (U-1487).
//! 6. **CALLFUNCTION.** Writes to PARAMETER append to a queue of 8 (Stella; further bytes are
//!    dropped) or 4 exactly (Gopher2600 requires 4). Functions: 0 clear queue; 1 copy the
//!    ROM span `[p1:p0, +p3)` to fetcher `p2 & 7`'s counter; 2 fill `p3` bytes with `p0` from
//!    that counter; 254, 255 run custom ARM code ([`crate::harmony`]); anything else is
//!    ignored. Copy bounds differ: Stella bounds-checks against the 29 KiB program image and
//!    4 KiB display data; Gopher2600 reads the data ROM only \[1]\[2] (consensus on the
//!    function numbers and the address base, `CartDPCPlus.cxx:185-232`,
//!    `dpcplus.go:510-548`; U-1489).
//!
//! # CDF, CDFJ and CDFJ+ protocol
//!
//! The driver keeps three tables of 32-bit words in SRAM; custom code reads and writes them.
//!
//! ```text
//! offsets in driver SRAM          CDF0     CDF1     CDFJ, CDFJ+
//! datastream pointers  (x 4 B)    0x06E0   0x00A0   0x0098
//! datastream increments (x 4 B)   0x0768   0x0128   0x0124
//! waveform pointers / sample base 0x07F0   0x01B0   0x01B0
//! streams 0-31 data, 32 COMM, 33 JUMP0, 34 JUMP1 (CDFJ/J+) ; amplitude stream: 0x22 (CDF0, CDF1), 0x23 (CDFJ, J+)
//!
//! pointer word    CDF/CDFJ: PPP.FF--- = 12-bit index (bits 31:20), 8-bit fraction (19:12)
//!                 CDFJ+:    PPPP.FF-- = 16-bit index (31:16), 8-bit fraction (15:8)
//! increment word  low 16 bits IIFF: integer byte, fraction byte (shifted into place)
//! ```
//!
//! Hotspots in the 4 KiB window:
//!
//! ```text
//! write $1FF0 DSWRITE  store the byte at COMM's pointer index, then COMM += 1 whole unit
//! write $1FF1 DSPTR    COMM := (COMM << 8 masked to the index field) | value into the index
//!                      (two writes load a 12-bit index, high byte first; four bits are kept)
//! write $1FF2 SETMODE  bit field, see note 3
//! write $1FF3 CALLFN   $FE or $FF runs custom ARM code ($FE = IRQ-driven audio)
//! read or write $1FF4-$1FFB   bank select (see the layout above)
//! ```
//!
//! # CDF behaviour and quirks
//!
//! 1. **Fast fetch of a stream.** In fast-fetch mode, an `LDA #n` ($A9) whose operand fetch
//!    follows the opcode fetch **immediately** and where `n` is a stream number
//!    (0..amplitude) returns the byte at that stream's index and advances the stream by its
//!    increment. `n` equal to the amplitude number returns the audio sample instead.
//!    CDFJ+ drivers may also enable `LDX #` ($A2) and `LDY #` ($A0) and add an offset to `n`;
//!    Stella finds these by scanning the driver for instruction words \[1]
//!    (`CartCDF.cxx:760-775`), Gopher2600 by scanning for byte patterns \[2]
//!    (`cdf/version.go:179-180`) (single-source each; U-1493). Both require the operand to be
//!    the very next bus cycle: Stella compares cycle counts (`CartCDF.cxx:266-277`),
//!    Gopher2600 arms a two-read counter that every cycle also decrements, so a phantom read
//!    in between cancels it (`cdf.go:300-322,523-530`) (consensus).
//! 2. **Fast jump.** In fast-fetch mode, `JMP abs` ($4C) whose low operand byte, after
//!    masking, is 0 and whose high byte is 0 gets **its operand bytes from a jump stream**:
//!    the next two operand reads return two bytes of the stream (low then high), and the
//!    stream advances by 1 unit each. CDF0 and CDF1 mask nothing (stream JUMP0 only); CDFJ and
//!    CDFJ+ mask the low operand with $FE so $0000 and $0001 pick JUMP0 or JUMP1 \[1]\[2]
//!    (consensus, Stella `CartCDF.cxx:236-263,749-817`, Gopher2600 `cdf.go:216-258`,
//!    `cdf/version.go:147-220`). A phantom read of a `4C 00 00` byte pattern after a branch can
//!    trigger it by accident; Gopher2600 guards against that and Stella does not
//!    (`cdf.go:216-254` comment; U-1493).
//! 3. **SETMODE.** Stella: fast fetch is on only if the **low nibble is 0**, digital audio
//!    is on only if the **high nibble is 0**. Gopher2600: fast fetch is on unless the low
//!    nibble is $F, sample mode unless the high nibble is $F \[1]\[2]
//!    (`CartCDF.cxx:32-33,419-421`, `cdf.go:371-379`). They agree on $00 and $FF and
//!    differ elsewhere (U-1491).
//! 4. **Audio.** Three channels with 32-bit counters advanced 20,000 times a second by the
//!    frequency set through the `SetNote` helper ([`crate::harmony`]). Amplitude in waveform
//!    mode is the sum of three bytes at `pointer[i] - base + (counter[i] >> shift[i])`
//!    in data RAM (shift set by `SetWaveSize`); in sample mode it is the nibble of a packed
//!    sample at `pointer[0] + (counter[0] >> 21)`, high nibble first, selected by bit 20
//!    of the counter (CDFJ+: `>> 13`, bit 12). Stella restricts the sample address to ROM or
//!    SRAM, masks the nibble and wraps waveform reads into data RAM; Gopher2600 reads any
//!    mapped address and does not mask a full byte \[1]\[2] (single-source each,
//!    `CartCDF.cxx:280-325,640-690`, `cdf.go:262-295`; U-1494). The music clock is
//!    20,000 Hz, as for DPC+ (`CartCDF.cxx:164-178`, `cdf.go:522-545`).
//! 5. **Banks.** CDF0, CDF1, CDFJ: eight hotspots, seven banks, start bank 6. CDFJ+:
//!    seven or eight banks, start bank 0 (U-1490).
//!
//! # Known unknowns
//!
//! - U-1486: DPC+ driver variants beyond the four known digests.
//! - U-1487: DPC+ fast-fetch window (phantom reads, branches, reads of `$1028-$107F`:
//!   Stella returns bank bytes, Gopher2600 returns 0).
//! - U-1488: DPC+ music clock rounding (exact vs integer 59 cycles).
//! - U-1489: DPC+ parameter queue length and copy bounds.
//! - U-1490: CDFJ+ bank hotspot `$1FFB`, bank count.
//! - U-1491: SETMODE decoding for mixed nibbles.
//! - U-1492: ARM entry stack for CDF and CDFJ.
//! - U-1493: CDF fast fetch and fast jump trigger rules.
//! - U-1494: CDF digital audio and waveform addressing.
//!
//! # References
//!
//! 1. Stella `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`, `src/emucore/CartDPCPlus.cxx`,
//!    `CartCDF.cxx`, `CartARM.cxx`, `Thumbulator.cxx`.
//! 2. Gopher2600 `ad4c8d52bc797dff10d2a2c8e95a0de679235fa2`,
//!    `hardware/memory/cartridge/dpcplus/`, `cdf/`.
//! 3. MAME `c94e98df8fa5e863db1cd7eca379200a96936d6a`,
//!    `src/devices/bus/vcs/harmony_melody.cpp:40-52` (DPC+ layout comment).
