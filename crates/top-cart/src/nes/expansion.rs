// SPDX-License-Identifier: MPL-2.0
//! Famicom cartridge expansion hardware and MMC5 (S-NES-EXP).
//!
//! # Used in
//!
//! Konami VRC6a/b (24/26), Konami VRC7a/b (85), Namco 163/129 (19),
//! Sunsoft FME-7/5A/5B (69), and Nintendo MMC5 `ExROM` (5) boards. Sound
//! requires both an audible board and a console audio return path. The
//! mapper and its IRQ remain active independently of that path (hardware
//! documentation \[1]\[5]\[10]\[14]\[16], project contract \[20]).
//!
//! # Overview
//!
//! VRC6 and MMC5 add pulse channels, N163 holds one multiplexed wavetable
//! output, 5B supplies three PSG stems, and VRC7 uses an independent OPLL
//! oscillator. MMC5 also interposes on PPU reads for rendering features
//! and scanline IRQ detection. `TopEmu` routes mapper-side strobes to sibling
//! audio units via ADR-0029. CPU/PPU peeks have no side effects (project
//! contract \[20]). M2 is the CPU-cycle timebase except for the VRC7 OPLL.
//!
//! # Register / port map
//!
//! Addresses below are CPU addresses. `W` means write only, `R` read only,
//! `RW` read/write. Unmapped reads follow the existing open-bus contract.
//!
//! ## VRC6 (mapper 24 address order) — \[1]\[2]\[3]
//!
//! ```text
//! W  8000..8003   D3:0 16 KiB PRG bank at $8000
//! W  9000/A000    D7 ignore duty, D6:4 duty, D3:0 volume
//! W  B000         D5:0 saw rate
//! W  x001/x002    x=9,A,B: divider low byte / D3:0 high, D7 enable
//! W  9003         D0 halt, D1 shift 4, D2 shift 8
//! W  B003         D7 WRAM enable, D5 paired-bank low bit, D4 CHR NT,
//!                 D3:2 NT mode bits, D1:0 pattern mode
//! W  C000..C003   D4:0 8 KiB PRG bank at $C000
//! W  D000..D003   eight-bit CHR R0..R3
//! W  E000..E003   eight-bit CHR R4..R7
//! W  F000..F002   IRQ reload / control / acknowledge
//! ```
//!
//! ## VRC7 (mapper 85) — \[3]\[5]\[6]\[7]
//!
//! ```text
//! W  8000/8000+x/9000   D5:0 PRG banks at $8000/$A000/$C000
//! W  A000..D000 (+0,+x) eight 1 KiB CHR selectors, two per page
//! W  E000              D1:0 mirror V/H/A/B, D6 sound reset, D7 WRAM
//! W  E000+x/F000/F000+x IRQ reload / control / acknowledge
//! W  9010/9030         audio register select / data on audible A4 board
//! ```
//!
//! Here `x` indicates a select offset of `$008` or `$010` from the
//! page base (e.g. `$8008` or `$8010`). Audio address space is write-only.
//! OPLL registers `$00–$07` define user instrument 0. For channel
//! `c = 0..5`, `$10+c` supplies F-number bits 7:0, `$20+c` supplies
//! bit 8, block (bits 3:1), key (bit 4) and sustain (bit 5), and
//! `$30+c` supplies patch (bits 7:4) and attenuation (bits 3:0) \[5]\[8].
//!
//! ## Namco 163 (mapper 19) — \[10]\[11]\[12]
//!
//! ```text
//! RW 4800..4FFF  internal RAM data (128 bytes, shared with audio)
//! RW 5000..57FF  IRQ counter low
//! RW 5800..5FFF  IRQ counter high D6:0, enable D7
//! W  8000..BFFF  eight 1 KiB CHR bank selectors at $800 strides
//! W  C000..DFFF  four 1 KiB nametable selectors at $800 strides
//! W  E000..E7FF  PRG 0 D5:0, D6 audio disable
//! W  E800..EFFF  PRG 1 D5:0, D6/D7 disable CIRAM for CHR low/high half
//! W  F000..F7FF  PRG 2 D5:0, D7:6 board wiring outputs
//! W  F800..FFFF  D6:0 RAM pointer, D7 auto-inc, also WRAM protect
//! ```
//!
//! ## Sunsoft 5B (mapper 69) — \[13]\[14]\[15]\[20]
//!
//! ```text
//! W  8000..9FFF  FME-7 mapper command D3:0
//! W  A000..BFFF  FME-7 mapper command data
//! W  C000..DFFF  5B PSG register select (upper nibble must be zero)
//! W  E000..FFFF  5B PSG data (audio-capable board only)
//! ```
//!
//! ## MMC5 (mapper 5) — \[16]\[17]\[18]\[19]
//!
//! ```text
//! W  5000/5004    pulse duty D7:6, length halt/loop D5, constant D4, vol D3:0
//! W  5001/5005    unused (no sweep)
//! W  5002/5006    pulse timer low byte
//! W  5003/5007    pulse length index D7:3, timer high D2:0
//! RW 5010         W: PCM IRQ enable D7, read mode D0; R: PCM IRQ status D7
//! W  5011         PCM data in write mode
//! RW 5015         W: pulse enables D1:0; R: nonzero length status D1:0
//! W  5100/5101    PRG / CHR mode D1:0
//! W  5102/5103    WRAM write keys D1:0 (2 and 1, respectively)
//! W  5104         ExRAM mode D1:0
//! W  5105         four nametable sources, two bits each, low quadrant first
//! W  5106/5107    fill tile / fill palette D1:0
//! W  5113..5117   WRAM or PRG window selectors
//! W  5120..5127   A CHR selectors (sprites during 8x16 rendering)
//! W  5128..512B   B CHR selectors (background during 8x16 rendering)
//! W  5130         upper CHR bank bits D1:0
//! W  5200         split enable D7, right side D6, column D4:0
//! W  5201/5202    split vertical scroll / 4 KiB CHR bank
//! W  5203         scanline target
//! RW 5204         W: scanline IRQ enable D7; R: pending D7, in-frame D6
//! RW 5205/5206    W: multiply operands; R: product low/high
//! RW 5C00..5FFF   1 KiB ExRAM (access depends on $5104)
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. VRC6
//!
//! 1. **CPU decode and PRG** (consensus \[1]\[3]\[4]). Mapper 26 swaps
//!    CPU A0/A1 before register selection, including audio and IRQ. Other
//!    low address bits mirror the `$F003` decode. There is a fixed final
//!    8 KiB bank at `$E000`; optional `$6000–$7FFF` WRAM is enabled by
//!    `$B003.7` and otherwise does not drive reads.
//! 2. **Pattern and nametable banks** (single-source (Mesen2) \[3],
//!    hardware documentation \[1], comparison \[4]). In eight 1 KiB
//!    slots, pattern mode 0 uses R0–R7. Mode 1 uses four pairs from
//!    R0–R3. Modes 2 and 3 use four single pages from R0–R3 and two
//!    pairs from R4–R5. Bit 5 clear duplicates each selected pair bank.
//!    Bit 5 set forces the lower/upper slots in a pair to bank bit 0
//!    clear/set. For nametables, bit 4 chooses CHR pages when set and
//!    CIRAM when clear (only the page low bit reaches CIRAM). The four
//!    quadrant selectors, in PPU address order, are:
//!
//!    | Condition on `$B003` | CHR pages | CIRAM pages |
//!    |---|---|---|
//!    | `& $2F` = `$20/$27` | R6 even, R6 odd, R7 even, R7 odd | A B A B |
//!    | `& $2F` = `$23/$24` | R6 even, R7 even, R6 odd, R7 odd | A A B B |
//!    | `& $2F` = `$28/$2F` | R6 even twice, R7 even twice | A A A A |
//!    | `& $2F` = `$2B/$2C` | R6 odd, R7 odd, R6 odd, R7 odd | B B B B |
//!    | Otherwise `& 7` = 0, 6, 7 | R6, R6, R7, R7 | each selector's bit 0 |
//!    | Otherwise `& 7` = 1, 5 | R4, R5, R6, R7 | each selector's bit 0 |
//!    | Otherwise `& 7` = 2, 3, 4 | R6, R7, R6, R7 | each selector's bit 0 |
//!
//! 3. **VRC IRQ** (consensus \[3]\[4], shared with VRC7 \[6]).
//!    Eight-bit up-counter reloads and asserts IRQ on the clock following
//!    `$FF`. Control D0 is enable-after-ack, D1 immediate enable, D2
//!    cycle mode. Control writes acknowledge and, when D1 is set, reload
//!    the counter and initialize the scanline prescaler to 341. Cycle
//!    mode clocks every M2. Scanline mode subtracts 3 per M2 and adds
//!    341 at each crossing (114, 114, 113 M2 intervals). It does not
//!    observe PPU reads. Acknowledge clears IRQ and copies D0 to current
//!    enable without reloading. Keep the CPU-relative prescaler on PAL
//!    and Dendy (single-source (Mesen2), U-1152).
//! 4. **Audio** (hardware documentation \[2], single-source (Mesen2)
//!    starting phase \[3], comparison \[4]). Each channel advances on
//!    an M2 divider of `(P >> s) + 1` for 12-bit P. The shift s is 0,
//!    4 or 8, with bit 2 winning over bit 1. This divides the period
//!    register by 16 or 256 before the terminal-count addition.
//!    The halt bit freezes timer and phase while the held DAC stays
//!    driven; register writes can still change its inputs. Each pulse
//!    uses a 16-position phase, `D+1` high steps for duty D, and always
//!    high when ignore-duty is set and the channel is enabled. Mesen2
//!    advances a phase rising from 0, whereas the public description
//!    uses a falling counter. Use the reference phase until U-1152
//!    settles the observable first edge. Clearing enable resets the
//!    pulse phase or clears the saw step and accumulator, retaining
//!    the pending divider time. The saw advances through 14 positions,
//!    adds its six-bit rate to an eight-bit wrapping accumulator on
//!    positions 2, 4, 6, 8, 10 and 12, and clears at position 0. It
//!    contributes the upper five accumulator bits. The two 4-bit
//!    pulse levels and the 5-bit saw value sum to a linear six-bit
//!    code of 0–61. See note 7 for the analogue level and polarity.
//!
//! ## 2. VRC7
//!
//! 1. **Board variants** (hardware documentation \[5], comparison
//!    \[6]\[7], project contract \[20]). An 8 KiB final PRG window
//!    at `$E000` is fixed and WRAM at `$6000` is gated by `$E000.7`.
//!    Submapper 1 (`VRC7b`) uses A3 and offset `$008`. The known
//!    Tiny Toon Adventures 2 board lacks the oscillator and audio
//!    mixing circuit. Submapper 2 (`VRC7a`) uses A4 and offset `$010`.
//!    The known Lagrange Point board populates both. Use the resolved
//!    board's oscillator/routing metadata for sound. For unresolved
//!    85.0, use the reference combined A3/A4 aliases outside the
//!    audio page, reserve the audio strobes and activate the OPLL
//!    when board evidence resolves it as audible. A verified board
//!    correction can select exact wiring in place of the fallback.
//!    VRC7 uses the VRC IRQ rules above. The A5 distinction separates
//!    the OPLL address and data strobes. A3-wired audio locations
//!    are `$9008/$9028` in the board notation, with no audible
//!    behavior on the known unpopulated board.
//! 2. **OPLL variant** (hw-measured patch dump / hardware documentation
//!    \[5]\[8], project contract \[9]\[20]). Use the existing
//!    `top-ym2413` operator timing and patch field encoding with the
//!    VRC7-specific 15 fixed instruments from the published silicon
//!    patch table and the writable patch 0. The output has six
//!    two-operator melody channels rather than the YM2413's nine.
//!    There is no software-selectable rhythm output. Internally the
//!    DS1001 model forces the rhythm slot schedule and suppresses RO,
//!    so the presence of three drum patches in silicon does not
//!    expose percussion. Do not select the SMS YM2413 patch bank.
//!    The signed MO samples carry the nonnegative active-slot +1
//!    pedestal. Key edges start attack or release, the sustain bit
//!    can select release rate 5, and the channel attenuation is
//!    nominally 3 dB per code. The low nibble of test register
//!    `$0F` overrides envelope output (bit 0), holds the LFO at
//!    zero (bit 1), holds oscillator phase at zero (bit 2), or
//!    speeds up the LFOs (bit 3). A full sample takes 72 master clocks
//!    (18 four-clock operator steps) and emits the melody slots in series.
//!    Asserting `$E000.6` silences the output, clears audio registers
//!    and resets tremolo phase. Vibrato phase survives. Ignore OPLL
//!    port writes while asserted. Mesen2 implements the mute and
//!    write gate without the register clear (comparison \[6]).
//! 3. **Independent sound clock** (project contract \[9]\[20],
//!    U-1153 for over-speed writes). Use the nominal 3.579545 MHz
//!    resonator as `39,375,000/11 Hz`, independent of region and M2.
//!    Half-master ticks per VRC7 clock/step/sample are 12/48/864
//!    on NTSC, and `7,803,169/525,000`, `7,803,169/131,250`,
//!    `23,409,507/21,875` on PAL and Dendy. Ceil rational step
//!    times to the next grid tick, carrying the exact remainder.
//!    Allow **12/84 VRC7 master clocks** after address/data strobes,
//!    respectively, or 3/21 operator steps. Provisionally discard
//!    a strobe issued while its preceding cooldown is still active.
//!    On NTSC these are
//!    **6/42 CPU cycles**. At a shared tick, close the pending mixer
//!    interval, advance the due OPLL step, then commit the CPU write
//!    for later steps. Persist clock origin, step/remainder, write
//!    cooldown, selected register, held output and full OPLL state
//!    in `NVRC` v1. A board without the resonator has no OPLL edges.
//!
//! ## 3. Namco 163
//!
//! 1. **Mapping and IRQ** (hardware documentation \[10], consensus
//!    where reference and comparison agree \[11]\[12]). The three
//!    PRG registers select consecutive CPU windows from `$8000` in
//!    8 KiB units and the final window is fixed. CHR and nametable
//!    selectors below `$E0` choose CHR pages. For CHR selectors
//!    `$E0–$FF`, each `$E800.6/.7` flag determines whether its
//!    pattern half keeps CHR backing or uses CIRAM (bit clear).
//!    Nametable selectors `$E0–$FF` always use CIRAM by the bank
//!    low bit. Optional external WRAM has four 2 KiB protection
//!    regions in the fixed `$6000–$7FFF` window. Writes require
//!    `$F800` high nibble `$4` and the matching low bit clear.
//!    Mesen2 checks only bit 6 (U-1155). The 15-bit IRQ count
//!    increments each enabled M2, saturates at `$7FFF` and asserts
//!    on reaching saturation. Either counter write acknowledges.
//!    The high-byte read includes the enable bit. Read and write
//!    see the live counter. For special pin/debug modes see U-1155.
//! 2. **Wave RAM** (consensus \[10]\[11]\[12]). CPU reads and writes
//!    at the data port advance the seven-bit pointer modulo 128
//!    if auto-increment is enabled. Peeks preserve the pointer.
//!    Battery-backed internal RAM persists even if there is no
//!    external SRAM and is excluded from external PRG-NVRAM size.
//!    Eight channel blocks begin at `$40+8c` (`c=0..7`):
//!
//!    ```text
//!    +0/+2/+4.1:0   frequency, 18-bit unsigned, low through high
//!    +1/+3/+5       phase, 24-bit unsigned, low through high
//!    +4.7:2         length = 256 - (register & $FC) nibbles
//!    +6             start address in nibbles
//!    +7.3:0         linear volume 0..15
//!    $7F.6:4        number of active channels minus one
//!    ```
//!
//! 3. **One 15-M2 slot per channel** (hardware documentation \[10],
//!    single-source (Mesen2) arithmetic \[11], output choice U-1154).
//!    Run from channel 7 downward through `8 - count`, then repeat.
//!    Phase advances by frequency modulo `length * 65536` and is
//!    written back to RAM. Add the upper phase byte to the start
//!    address modulo 256. Even nibble indices read low nibble,
//!    odd indices high nibble. A centered output code is
//!    `(nibble - 8) * volume` in native polarity. Hold that one
//!    channel's output until the next slot. A complete round takes
//!    `15 * count` M2. At eight channels NTSC switching repeats
//!    near 14.9 kHz, and at fewer channels it can extend above
//!    audibility and create alias components when sampled. Mesen2
//!    and ares average retained channel outputs. Drive the actual
//!    held stream into the canonical interval integrator. Treat an
//!    averaged option as a distinct
//!    output policy. `$E000.6` stops audio slot advancement
//!    (single-source (Mesen2)) and project output policy gates the
//!    stem to zero on disable. State includes RAM, cursor, 15-cycle
//!    divider phase, mute and held DAC.
//!
//! ## 4. Sunsoft FME-7 and 5B
//!
//! 1. **Board gate** (single-source hardware documentation \[14],
//!    project contract \[13]\[20], U-1151). Keep the FME-7 PRG/CHR,
//!    mirroring, WRAM and IRQ command behavior in S-NES-BOARD.
//!    Use `TopEmu`'s `69.0` silent fallback and `69.2` silent board
//!    selection. `69.1` or verified full PRG+CHR SHA-256 board
//!    evidence selects the audible 5B. The board must route sound
//!    to the return pin even when the chip is marked 5B. These
//!    numeric gates are a `TopEmu` metadata contract. Resolve
//!    capability before applying the console profile.
//! 2. **Audio port dispatch** (hardware documentation \[14],
//!    project contract \[15]\[20]). Hand qualified PSG select
//!    and data strobes to `top-ay`; the mapper itself has no sound
//!    dependency. A nonzero select high nibble inhibits data and
//!    R14/R15 have no GPIO on 5B. Clock from M2 with the fixed
//!    internal divide by two. Tone flips at `16P` M2, noise
//!    shifts at `32P`, and the 32-code YM-style envelope advances
//!    at `16P`; an AY at the same undivided input toggles tone
//!    at `8P` and has a 16-code envelope. Use the complete
//!    gate/noise/envelope rules and DAC contract in the chip spec.
//!
//! ## 5. MMC5 board and video
//!
//! 1. **PRG windows and layouts** (consensus for modes \[16]\[17]\[19],
//!    board documentation \[16], reset baseline single-source (Mesen2)
//!    \[17]). `$5113` always selects 8 KiB SRAM at `$6000–$7FFF`.
//!    For ROM use bits 6:0 as the 8 KiB page index. Clear the
//!    appropriate low bits for 16/32 KiB windows. `$5117` always
//!    selects ROM. In other selected windows D7 set selects ROM,
//!    and clear selects the board's SRAM geometry. The WRAM keys
//!    gate writes and leave reads available. An unpopulated chip
//!    leaves the bus open. Cold default PRG mode is 3 with
//!    `$5117=$FF`, making the reset vector available.
//!
//!    | Mode | Windows from `$8000` upward |
//!    |---|---|
//!    | 0 | 32 KiB `$5117` |
//!    | 1 | 16 KiB `$5115`, 16 KiB `$5117` |
//!    | 2 | 16 KiB `$5115`, 8 KiB `$5116`, 8 KiB `$5117` |
//!    | 3 | Four 8 KiB windows from `$5114` through `$5117` |
//!
//!    Commercial SRAM wiring uses bit 2 for chip select and bits
//!    1:0 for in-chip pages. ELROM has no SRAM. EKROM maps
//!    selectors 0–3 to its single 8 KiB chip, with 4–7 open.
//!    ETROM uses one 8 KiB chip for 0–3 (battery-backed) and one
//!    for 4–7 (volatile). EWROM uses four 8 KiB pages in a single
//!    32 KiB chip for 0–3, with 4–7 open. CL and SL describe CHR
//!    low-address wiring and are orthogonal to SRAM size. Apply
//!    board wiring before aliasing or declaring a hole. U-1156
//!    covers unusual SRAM sizes and revision reset edges.
//! 2. **CHR windows and split CHR sets** (consensus for maps
//!    \[16]\[17]\[19], hardware documentation for latch bits
//!    \[16], U-1156). Register suffixes select successive windows
//!    in PPU address order:
//!
//!    | Mode | Window | A suffixes | B suffixes |
//!    |---|---|---|---|
//!    | 0 | 8 KiB | 7 | B |
//!    | 1 | 4 KiB | 3, 7 | B, B |
//!    | 2 | 2 KiB | 1, 3, 5, 7 | 9, B, 9, B |
//!    | 3 | 1 KiB | 0–7 | 8–B, 8–B |
//!
//!    With 8x8 sprites use A. With 8x16 sprites use A for
//!    sprite fetches and B for background fetches in-frame. Outside
//!    rendering use the last-written set for PPUDATA with 8x16
//!    sprites; 8x8 sprites reset that selection to A. Distinguish
//!    fetches by observed read sequence. The write index is
//!    `(($5130 & 3) << 8) | data` in current window-size units.
//!    On a bank write, shift that index left by 3, 2, 1 or 0
//!    for modes 0, 1, 2 or 3 and latch the low ten bits. Bit
//!    0 of the latch stores D0 in every mode. For other displaced
//!    low bits where the hardware table is unresolved, use the
//!    corresponding bit of the unshifted index provisionally.
//!    When mapping, replace the low bits corresponding to the
//!    current window size with the PPU's in-window page bits.
//!    Changing `$5130` or the mode leaves the stored latch
//!    intact. Mesen2 reinterprets an unshifted latch on a mode
//!    change (U-1156).
//! 3. **Nametables and `ExRAM`** (consensus \[16]\[17]\[19]).
//!    Each source field in `$5105` chooses CIRAM A, CIRAM B,
//!    `ExRAM` or fill, by values 0–3. Fill drives `$5106` for
//!    tile bytes and the two-bit `$5107` palette repeated across
//!    all four quadrants of each attribute byte (`palette * $55`).
//!    Fill ignores PPU writes. `ExRAM` source reads return zero in
//!    modes 2/3. CPU-side access to the same 1 KiB follows this map:
//!
//!    | `$5104` | CPU read | CPU write | Rendering use |
//!    |---|---|---|---|
//!    | 0 | open bus | data in-frame, zero outside | nametable and split |
//!    | 1 | open bus | data in-frame, zero outside | nametable, split, extended attributes |
//!    | 2 | data | data | none |
//!    | 3 | data | ignored | none |
//!
//!    Mode 1 reads the background tile through the ordinary source
//!    map. For each fetched 8x8 tile, the same offset within `ExRAM`
//!    across all four nametables selects a palette in bits 7:6.
//!    Return that palette repeated on the attribute fetch; use
//!    `ExRAM` bits 5:0 with the live `$5130` as bits 7:6 to select a
//!    4 KiB page for the following low/high pattern reads. The
//!    background tile index, fine row and plane select within that
//!    page. Sprite banking continues normally.
//! 4. **Vertical split** (hardware documentation \[16], reference
//!    fetch sequencing \[17], U-1157). During background rendering
//!    in `ExRAM` mode 0/1, count fetches to obtain the screen column
//!    (including the two prefetch columns for the following line).
//!    With `$5200.7` set, left split applies before the threshold,
//!    right split at and after it. Use `ExRAM` for the split tiles
//!    and ordinary attribute quadrants. Use the independent
//!    `$5201` vertical start/counter, rolling through 0–239;
//!    initial values 240–255 can address attribute bytes as tile
//!    data before wrapping. Horizontal scroll is fixed to screen
//!    columns in the split area. Select a 4 KiB pattern page
//!    directly with `$5202`, ignoring `$5130` and CHR window
//!    size. SL routes the split fine-Y bits from the MMC5; CL
//!    wires them directly from the PPU. Split takes priority
//!    over extended attributes only in its own region.
//! 5. **Scanline detect and multiplier** (hardware documentation
//!    \[16], single-source (Mesen2) edge implementation \[17],
//!    U-1157). Observe actual PPU /RD strobes. Three consecutive
//!    reads of the same raw `$2xxx` address arm the scanline
//!    event on the following read (dot 4 on a normal line).
//!    First event enters the frame at count 0 and acknowledges
//!    stale scanline pending. Later events increment and compare
//!    the eight-bit counter. Target zero disables new matches.
//!    A match sets pending even when disabled; IRQ is pending
//!    AND enable. Reading `$5204` returns the pre-ack flags,
//!    clears pending and leaves the frame counter running. A
//!    real read of either NMI vector byte `$FFFA/$FFFB` exits the
//!    frame, clears match history, resets count and acknowledges.
//!    Three M2 rises without a sampled PPU read exit the frame.
//!    Mesen2 defers raising its in-frame flag until the next
//!    tile fetch after the initial detection; use the documented
//!    fourth-read frame edge and preserve the mismatch as a
//!    hardware witness. Apply rendering-mask and reset quirks
//!    according to revision, with the unsettled races in U-1157.
//!    `$5205/$5206` store independent unsigned operands; reads
//!    return low/high bytes of their current 16-bit product.
//!    CPU-visible open-bus bits and MMC5A's additional control
//!    pins/timer at `$5207–$520A` and `$5800–$5BFF` depend on
//!    revision (U-1156). The timer IRQ source is independent of audio
//!    and scanline pending when present. On MMC5A, `$5207`
//!    selects source and direction for CL3/SL3, `$5208` transfers
//!    pin values, and the low/high bytes at `$5209/$520A` load
//!    the M2 timer. It asserts pending on transition to zero.
//!    Read `$5209` to acknowledge. Named board wiring determines
//!    the effect of mirroring M2 onto the pins via `$5800–$5BFF`.
//!
//! ## 6. MMC5 audio
//!
//! 1. **Pulse pair** (hardware documentation \[18], comparison
//!    \[17]\[19]). Four 2A03 duty patterns (1, 2, 4 and 6 high
//!    steps per eight), 11-bit timer, shared Ricoh length lookup,
//!    per-channel envelope or constant
//!    volume. High timer writes restart duty and request envelope
//!    reload and length load (length only when enabled). Disable
//!    in `$5015` clears length; re-enable permits later loads.
//!    `$5015` reads each length-nonzero bit without clearing it.
//!    Nonzero length and high duty phase permit output.
//!    No sweep hardware or period-below-8 mute. Advance the
//!    sequencer at each timer expiry, including ultrasonic
//!    periods. The envelope and length both tick at about
//!    240 Hz from the chip's own counter; writes to `$4017` do
//!    not drive it. The Mesen2 pulse timer runs every M2, and
//!    ares uses every second M2 equivalent for the pulse period.
//!    Use the APU-style `2 * (period+1)` M2 interval provisionally
//!    with an independent quarter-frame divider (U-1158).
//! 2. **PCM** (hw-measured / hardware documentation \[18],
//!    comparison \[17]\[19], detailed bus races U-1158). In write
//!    mode consume `$5011`; in read mode consume the returned
//!    CPU data on every real `$8000–$BFFF` read, including
//!    repeated/dummy reads, and ignore writes to `$5011`.
//!    A nonzero byte updates the held eight-bit DAC and clears
//!    PCM trip. Zero holds the last DAC value and sets trip.
//!    PCM IRQ is trip AND `$5010.7`; `$5010` read returns the
//!    enabled flag in bit 7 and acknowledges it, independently
//!    from `$5204`. Its bit 0 reports MMC5 revision, with 1 on
//!    MMC5A. Preserve revision/open-bus behavior for other bits.
//!    If scanline and PCM IRQ are both asserted, clearing one
//!    leaves the other active. Mesen2 omits PCM read mode and
//!    IRQ. ares implements an incomplete read-mode path. Use
//!    the hardware description for both modes.
//! 3. **Reset and state** (project contract \[20], data compared
//!    with \[17]\[18]\[19], U-1156/U-1158). Save PRG/CHR latches,
//!    WRAM protection, `ExRAM` and fill, split coordinates, fetch
//!    histories, counters and IRQs in board state. Save both
//!    pulse timers, duties, lengths, envelope state and the
//!    independent clock phase in expansion state, alongside
//!    the PCM mode, held DAC and trip/enable. Initialize fresh
//!    PCM output to zero deterministically. M2-loss reset can
//!    return PCM control to write mode with IRQ disabled and
//!    leaves the DAC voltage held.
//!
//! ## 7. Board and console audio balance
//!
//! Use the cartridge audio loop (native mix out pin 45, cartridge
//! return pin 46) and resolve the two gains together. Relative
//! polarity is measured at their summing node. A later inverter
//! acting on both signals changes absolute polarity only (hw-measured
//! reports / project contract \[18]\[20]\[21]\[22]).
//!
//! | Console/profile | Evidence and interpretation |
//! |---|---|
//! | Stock NES-001/NES-101 and PAL NES | No stock cartridge return to the mixer. Expansion coefficient is zero. NES-001 modified routing has its own identity. \[20] |
//! | Early RF Famicom HVC-CPU-01 through -08 | Native pulse and TND paths use 20 kΩ and 12 kΩ respectively into the mix, with a 100 kΩ inverter feedback path before the cartridge return. Use as the RF reference. \[21] |
//! | Later RF HVC-CPU-GPM | 43 kΩ is reported in the native feedback path on GPM-02. Relative to the early 100 kΩ feedback this nominally lowers native gain to 0.43 at that stage and makes the expansion comparatively stronger. Actual transfer depends on output loading. \[21] |
//! | AV Famicom HVCN-CPU-01/02 | Cartridge return mixes at a different point. The 68 kΩ feedback path and JIO/mix wiring give expansion relatively greater level than early RF. A nominal 68/100 feedback ratio alone does not model the circuit. \[21] |
//! | Sharp Twin Famicom | Traced early AN-500B uses two 56 kΩ paths on the output-side mixer, and its disk path and analogue board change the balance. AN-505-BK test recordings show hardware variation by cartridge. Treat Twin calibration as separate from RF and AV (U-1159). \[21]\[22] |
//!
//! Board considerations (hardware documentation or measured examples
//! \[2]\[8]\[10]\[16]\[18]\[21]\[22]):
//!
//! - **VRC6** uses the same style of linear 3 kΩ/6 kΩ R-2R
//!   DAC on the commercial A/B boards, with a 2 kΩ series
//!   resistor between native input and the return node.
//!   A full single expansion pulse is roughly
//!   the level of one full native pulse. `NESdev` documents opposite
//!   displayed pulse polarity for equivalent duty settings; the
//!   separately reported pin-mix sign is disputed (U-1159).
//! - **VRC7** uses cartridge amplification. Its
//!   module converts FM output current to voltage, low-pass
//!   filters and amplifies it, then mixes it through a separate
//!   resistor with native input. Measurements show FM clipping
//!   near two full-level channels. Use positive relative sign
//!   provisionally, consistent with the comparison report.
//! - **5B** mixes the PSG output through 1 kΩ and native input
//!   through 10 kΩ before AC coupling into the internal
//!   amplifier, with 100 kΩ feedback. For equal source voltages
//!   the input conductance ratio favors the PSG 10:1. The
//!   measured system is loud relative to other cartridges and
//!   shows compression above roughly fixed volume 14. Apply
//!   the provisional positive relative sign. These component
//!   ratios need source-voltage calibration for digital gains. \[14]\[22]
//! - **N163** mixes positive-relative sample codes. Nominal
//!   native-path cartridge resistors observed/reported span 4.7,
//!   10, 15, 22 and 33 kΩ, sometimes with a shunt capacitor. The
//!   code-to-voltage and load can differ by board, so use the
//!   measured differential classes instead of ranking by resistor
//!   alone. Submapper 0 has unspecified level, 1/2 mute, 3 is
//!   +11 to +13 dB, 4 is +16 to +17 dB and 5 is +18 to +19.5 dB
//!   against the NES APU under the documented test stimulus.
//! - **MMC5** inverts its expansion stems relative to native.
//!   Pulse level is approximately comparable to native and PCM
//!   level at an equal code is comparable to DMC, with an extra
//!   bit of headroom. The published HVC-ETROM-02 schematic
//!   shows 15 kΩ inputs with 10 kΩ feedback, giving nominal
//!   gain magnitude 2/3 on each illustrated path. The `ExROM`
//!   board notes document a 6.8 kΩ pulse-path population on
//!   other boards (10/6.8 nominal), with the other inputs
//!   separately loaded. Select the board revision plus its
//!   actual return wiring, independent of SRAM geometry.
//!
//! **Canonical mixer** (project contract \[20], comparison \[23]).
//! Issue #749 owns fixed signed gains per resolved board and console.
//! Mesen2's per-stem coefficients are useful only with its native
//! output units and do not provide RF/AV/Twin calibration. Use fixed
//! integer weights before the canonical 48 kHz interval integrator
//! and the Q16 DC blocker from S-NES-APU/ADR-0029. Apply the console
//! gate separately from board synthesis. Preserve held stems and
//! fractional mixer phase. ADR-0029 starts at `mixer_rev = 1`;
//! version coefficient, polarity and N163 output-policy changes that
//! change canonical PCM and bind the chosen table to identity.
//! Twin measurements inform calibration, with no new console enum
//! assigned here. U-1159 tracks the physical gain table.
//!
//! **Trace witnesses** (project contract \[20]). At the CPU bus,
//! record IRQ assertion and acknowledgement one edge before, on
//! and after the triggering condition. At the PPU bus, capture raw
//! read addresses, selected CHR/nametable source and substituted
//! byte across the scanline and split transitions. At audio output,
//! capture pre-mix stem and held DAC on each transition and the
//! first affected canonical PCM interval. The checked-in mapper-69
//! fixture's SHA-256 is
//! `212497a73e3164d27b7b43227bc71abb529c07dae09602068761f983e9696f5b`
//! (\[24]); its presence in the corpus is evidence of fixture
//! identity. Expansion-only witness coverage needs additional
//! hashed fixtures and hardware run logs.
//!
//! # Known unknowns
//!
//! - [U-1151](../../../../docs/unknowns/U-1151-nes-5b-decode-and-reset.md) — mapper-69 board detection and 5B reset.
//! - [U-1152](../../../../docs/unknowns/U-1152-nes-vrc6-phase-and-irq.md) — pulse phase, halt transitions and regional IRQ.
//! - [U-1153](../../../../docs/unknowns/U-1153-nes-vrc7-clock-and-board-gate.md) — VRC7 busy writes and unverified boards.
//! - [U-1154](../../../../docs/unknowns/U-1154-nes-n163-multiplexing.md) — DAC behavior at mute and channel-count changes.
//! - [U-1155](../../../../docs/unknowns/U-1155-nes-n163-protect-and-test-pins.md) — WRAM protection and test pins.
//! - [U-1156](../../../../docs/unknowns/U-1156-nes-mmc5-board-and-chr-latches.md) — MMC5 variant, reset and CHR latch details.
//! - [U-1157](../../../../docs/unknowns/U-1157-nes-mmc5-ppu-and-split-edges.md) — scanline, split and PPU races.
//! - [U-1158](../../../../docs/unknowns/U-1158-nes-mmc5-audio-edges.md) — pulse divider, PCM races and startup.
//! - [U-1159](../../../../docs/unknowns/U-1159-nes-expansion-mixer-calibration.md) — console and cartridge gain/polarity matrix.
//!
//! # References
//!
//! - \[1] `NESdev`, *VRC6*. <https://www.nesdev.org/wiki/VRC6>
//! - \[2] `NESdev`, *VRC6 audio* and *VRC6 pinout*. <https://www.nesdev.org/wiki/VRC6_audio> and <https://www.nesdev.org/wiki/VRC6_pinout>
//! - \[3] `SourMesen`, Mesen2 at `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` (all Mesen2 paths below), `Core/NES/Mappers/Konami/VRC6.h:19-38`, `Core/NES/Mappers/Konami/VRC6.h:54-275`, `Core/NES/Mappers/Konami/VrcIrq.h:35-95`, `Core/NES/Mappers/Audio/Vrc6Audio.h:28-74`, `Core/NES/Mappers/Audio/Vrc6Pulse.h:24-71` and `Core/NES/Mappers/Audio/Vrc6Saw.h:23-77`. <https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2>
//! - \[4] ares contributors, ares at `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` (all ares paths below), `ares/fc/cartridge/board/konami-vrc6.cpp:14-59` and `ares/fc/cartridge/board/konami-vrc6.cpp:106-242`. <https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558>
//! - \[5] `NESdev`, *VRC7* and the hardware decode discussion. <https://www.nesdev.org/wiki/VRC7> and <https://forums.nesdev.org/viewtopic.php?p=265455>
//! - \[6] Mesen2, `Core/NES/Mappers/Konami/VRC7.h:15-110`, `Core/NES/Mappers/Konami/VrcIrq.h:45-94` and `Core/NES/Mappers/Audio/Vrc7Audio.h:28-90`.
//! - \[7] ares, `ares/fc/cartridge/board/konami-vrc7.cpp:62-154`.
//! - \[8] `NESdev`, *VRC7 audio*, silicon patch extraction and associated board/reset measurements. <https://www.nesdev.org/wiki/VRC7_audio>
//! - \[9] `TopEmu` YM2413, `crates/top-ym2413/src/lib.rs:775-784`, `crates/top-ym2413/src/rom.rs:4-4`, `crates/top-ym2413/src/bus.rs:13-20` and `crates/top-ym2413/src/bus.rs:28-42`.
//! - \[10] `NESdev`, *iNES Mapper 019*, *Namco 163 audio*, and *Namcot 163 family pinout*. <https://www.nesdev.org/wiki/INES_Mapper_019>, <https://www.nesdev.org/wiki/Namco_163_audio> and <https://www.nesdev.org/wiki/Namcot_163_family_pinout>
//! - \[11] Mesen2, `Core/NES/Mappers/Namco/Namco163.h:36-49`, `Core/NES/Mappers/Namco/Namco163.h:88-278` and `Core/NES/Mappers/Audio/Namco163Audio.h:24-191`.
//! - \[12] ares, `ares/fc/cartridge/board/namco-163.cpp:33-175`.
//! - \[13] `TopEmu` S-NES-BOARD and reference mapper, `crates/top-cart/src/nes/mod.rs:538-567`, `crates/top-cart/src/nes/mod.rs:899-933` and `Core/NES/Mappers/Sunsoft/SunsoftFme7.h:55-131`.
//! - \[14] `NESdev`, *Sunsoft FME-7*, *Sunsoft 5B audio* and *Sunsoft 5 pinout*. <https://www.nesdev.org/wiki/Sunsoft_FME-7>, <https://www.nesdev.org/wiki/Sunsoft_5B_audio> and <https://www.nesdev.org/wiki/Sunsoft_5_pinout>
//! - \[15] `TopEmu` AY-family specification, `crates/top-ay/src/lib.rs:21-126`.
//! - \[16] `NESdev`, *MMC5*, *MMC5 pinout* and *`ExROM`*. <https://www.nesdev.org/wiki/MMC5>, <https://www.nesdev.org/wiki/MMC5_pinout> and <https://www.nesdev.org/wiki/ExROM>
//! - \[17] Mesen2, `Core/NES/Mappers/Nintendo/MMC5.h:70-287`, `Core/NES/Mappers/Nintendo/MMC5.h:305-369`, `Core/NES/Mappers/Nintendo/MMC5.h:420-628` and `Core/NES/Mappers/Audio/Mmc5Audio.h:14-149`.
//! - \[18] `NESdev`, *MMC5 audio*, including HVC-ETROM-02 schematic and DAC measurements, and *MMC5 PCM — $5010*. <https://www.nesdev.org/wiki/MMC5_audio> and <https://forums.nesdev.org/viewtopic.php?t=5196>
//! - \[19] ares, `ares/fc/cartridge/board/hvc-exrom.cpp:55-118`, `ares/fc/cartridge/board/hvc-exrom.cpp:155-279`, `ares/fc/cartridge/board/hvc-exrom.cpp:299-393` and `ares/fc/cartridge/board/hvc-exrom.cpp:514-699`.
//! - \[20] `TopEmu` ADR-0029 and S-NES-APU, `docs/adr/0029-nes-family.md:173-196`, `docs/adr/0029-nes-family.md:287-292`, `docs/adr/0029-nes-family.md:303-329`, `docs/adr/0029-nes-family.md:347-350` and `crates/top-apu/src/lib.rs:799-820`.
//! - \[21] Great Hierophant, *Famicom & NES audio balance*, Tim Worthington, *Early Twin AN-500B mixer trace*, and `NESdev`, *Expansion port pinout*. <https://nerdlypleasures.blogspot.com/2018/01/famicom-nes-simple-tweaks-to-restore.html>, <https://mail.etim.net.au/nesrgb/installation-famicomtwin/famicom_twin_audio.pdf> and <https://www.nesdev.org/wiki/Expansion_port_pinout>
//! - \[22] `NESdev` forum, *VRC7 and 5B amplifier investigation*, *Unpotted the VRC7 Hybrid*, *Namcot 163/MMC5/Konami VRC6 Audio Level test*, cartridge mixer circuit discussion, and reported phase comparisons. <https://forums.nesdev.org/viewtopic.php?t=17745>, <https://forums.nesdev.org/viewtopic.php?t=4709>, <https://forums.nesdev.org/viewtopic.php?t=16910>, <https://www.nesdev.org/wiki/Talk:NES_2.0_submappers> and <https://forums.nesdev.org/viewtopic.php?p=248109>
//! - \[23] Mesen2, `Core/NES/NesSoundMixer.cpp:177-191` (relative mixer weights and native units).
//! - \[24] `TopEmu` NES test corpus manifest, `corpus/testroms/nes.sha256:42-42`.
//!
//! # Provenance
//!
//! Stage 1 researcher `gpt-6.2-sol`, issue #740, epic #353. Zero vendor-source
//! exposure. Stage 2 implements from this spec and qualified test evidence. Its
//! author may read the reference emulator source but copies nothing from it.
