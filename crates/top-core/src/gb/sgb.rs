// SPDX-License-Identifier: MPL-2.0
//! Super Game Boy / Super Game Boy 2 — ICD2 bridge (ICD2-N / ICD2-R) with
//! Sharp SGB-CPU 01 / CPU SGB2.
//!
//! # Used in
//!
//! - **Super Game Boy (SGB1, 1994):** SNES / Super Famicom adapter cartridge
//!   (PCBs `SGB-R-10`, `SGB-N-10`; ROM revisions `SYS-SGB-1`, `SYS-SGB-2`,
//!   `SYS-SGB-NT`; 256 KiB SNES BIOS v1.0/v1.1/v1.2). Pairs an embedded
//!   DMG-derived `SoC` (`SGB-CPU 01`, 256-byte boot ROM role `gb-sgb`) with the
//!   ICD2 bridge ASIC (`ICD2-R` or `ICD2-N`). Runs on both NTSC and PAL SNES
//!   consoles using the host master clock. \[1]\[2]\[4]\[5]\[6]
//! - **Super Game Boy 2 (SGB2, 1998):** Japan-only Super Famicom adapter
//!   cartridge (PCB `SHVC-SGB2-01`; 512 KiB SNES BIOS v1.0). Pairs an embedded
//!   MGB-derived `SoC` (`CPU SGB2`, 256-byte boot ROM role `gb-sgb2`) with the
//!   ICD2 bridge, a dedicated 20.971520 MHz crystal oscillator, a physical
//!   Game Boy link-cable port, and power/link LEDs. \[1]\[2]\[4]\[5]
//! - **Composition scope:** Per ADR-0025 §9 \[10], this module specifies the
//!   ICD2 hardware contract and the Game Boy side of the embeddable device
//!   (`#780`). `#951` (tracked alongside `#820`) implements the GB-side device
//!   adapter here; `#953` implements the SNES-side ICD2 host integration.
//! - **Reference provenance note:** `CLEAN-ROOM.md` names Mesen2 and `ares` as
//!   the primary LLE SGB references. The local `mesen-for-ai` mirror contains
//!   only the Lua/Python bridge and no Mesen2 C++ source tree; this spec
//!   therefore uses `ares` (`f14ca4059b`) as the primary LLE ICD2 reference
//!   and compares it against `SameBoy` (`ea667ad79a`, HLE plus external-host
//!   LLE callbacks), `mGBA` (`568c431e0d`, HLE), `Pan Docs` (`728441ad54`),
//!   `gb-ctr` (`8a7a0128e6`), and `Fullsnes` / hardware test ROMs.
//!   \[1]\[2]\[3]\[4]\[5]\[6]\[7]
//!
//! # Overview
//!
//! The Super Game Boy is a real Game Boy system-on-chip mounted inside an SNES
//! cartridge alongside the **ICD2** bridge ASIC and an SNES program ROM. The
//! embedded Game Boy executes the inserted Game Boy cartridge directly; the
//! ICD2 bridges four hardware paths between the two consoles (consensus
//! \[1]\[2]\[4]\[6]):
//!
//! 1. **Video serialization:** Captures the GB PPU's 2-bit shade stream
//!    (160×144) into a 4-bank ring buffer of 8-line character rows (each bank
//!    holds 320 active 2bpp bytes in a 512-byte stride), letting the SNES
//!    BIOS DMA finished rows into S-PPU VRAM and apply borders, palettes, and
//!    tile attributes.
//! 2. **Command packet reception:** Monitors active-low pulses on the Game Boy
//!    `JOYP` select lines (`P14`/`P15`) to assemble 128-bit (16-byte) command
//!    packets exposed at SNES `$7000–$700F` with a ready latch at `$6002`.
//! 3. **Controller multiplexing:** Relays up to four SNES joypads written at
//!    `$6004–$6007` onto the Game Boy `P10–P13` input lines, cycling player
//!    indices on rising `P15` edges under `$6003` bits 5–4.
//! 4. **Clock generation and reset:** Divides its input oscillator by 4, 5, 7,
//!    or 9 (`$6003` bits 1–0) to drive the embedded Game Boy `XI` pin and
//!    holds or releases the Game Boy reset line via `$6003` bit 7.
//!
//! Game Boy stereo audio does not pass through ICD2 registers: the embedded
//! `SoC`'s analog `SO1`/`SO2` outputs route directly to SNES cartridge edge
//! connector pins 31 (Left) and 62 (Right), where the SNES board analog-mixes
//! them with the S-APU / S-DSP before the AV multi-out. \[4]\[6]\[10]
//!
//! ```text
//! System        Input oscillator (Hz)      Nominal ÷5 GB T-clock (Hz)  vs DMG
//! SGB1 (NTSC)   21,477,272.73 (315/88×6M)   4,295,454.55               +2.41%
//! SGB1 (PAL)    21,281,370.00               4,256,274.00               +1.48%
//! SGB2 (NTSC)   20,971,520.00 (dedicated)   4,194,304.00 (exact 2^22)   0.00%
//! ```
//!
//! # Register / port map
//!
//! ## SNES-side ICD2 window
//!
//! Mapped on SNES banks `$00–$3F` and `$80–$BF` across `$6000–$67FF` and
//! `$7000–$7FFF` (`LoROM` program ROM occupies `$8000–$FFFF` and high-bank
//! mirrors). Partial address decode uses mask `$40F80F` (`A22`, `A15–A11`,
//! `A3–A0`; consensus \[1]\[6], see U-2072 for mirror and open-bus details).
//!
//! ```text
//! Address       Dir  Name / function                  Bit fields
//! ------------  ---  -------------------------------  ------------------------------------------
//! $6000         R    LCD tile row & write-bank index  [7:3] tile row (scanline >> 3, 0..17/$11+)
//!                                                     [2]   0 (reserved)
//!                                                     [1:0] active ring-buffer write bank (0..3)
//! $6001         W    Row-buffer read-bank select      [1:0] read bank (0..3); resets read ptr=0
//! $6002         R    Command packet ready flag        [0]   1 = 16-byte packet available; [7:1]=0
//! $6003         W    GB reset, multiplayer & divider  [7]   0 = GB reset/halt, 1 = GB run
//!                                                     [5:4] players: 00=1P, 01=2P, 10=4P?, 11=4P
//!                                                     [1:0] clock div: 00=÷4, 01=÷5, 10=÷7, 11=÷9
//! $6004–$6007   W    SNES joypad 1..4 data (to GB)    Active-low: [0]=Right [1]=Left [2]=Up
//!                                                     [3]=Down [4]=A [5]=B [6]=Select [7]=Start
//! $6008–$600E   R    Unassigned (revision-dependent)  $21 rev: mirrors $600F; $61 rev: open bus
//! $600F         R    ICD2 chip version (ICD_VER)      $21 or $61 (ICD2-R / ICD2-N stepping)
//! $7000–$700F   R    16-byte command packet buffer    Byte 0..15; reading $7000 clears $6002.0
//! $7800–$780F   R    Character row-buffer data port   Auto-inc 9-bit read ptr (0..319 data,
//!                                                     320..511 = $FF padding, wraps mod 512)
//! ```
//!
//! ## Game Boy-side hardware boundary
//!
//! ```text
//! GB signal / reg   Dir      Function across the ICD2 boundary
//! ----------------  -------  -------------------------------------------------------------------
//! $FF00 JOYP[5:4]   GB->ICD  P15/P14 select outputs: packet pulse protocol & rising-P15 MLT step
//! $FF00 JOYP[3:0]   ICD->GB  P10–P13 active-low keys ($6004–$6007) or $F-player when P14=P15=1
//! LCD LD0/LD1,sync  GB->ICD  2-bit post-palette shade (0..3), horizontal reset, vertical reset
//! XI / /RESET       ICD->GB  Divided clock (÷4/÷5/÷7/÷9) and reset hold/release from $6003
//! SO1 / SO2         GB->SNES Analog stereo audio straight to SNES cart pins 31 (L) and 62 (R)
//! $FF01–$FF02 SIO   GB<->EXT Physical link cable port present on SGB2 only (unconnected on SGB1)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **SNES address decode and ICD2 silicon revisions (`$600F`).**
//!    The ICD2 chip decodes only `A22`, `A15–A11`, and `A3–A0` (mask `$40F80F`)
//!    inside the cartridge I/O window (`00-3F,80-BF:6000-67FF,7000-7FFF`)
//!    (consensus \[1]\[6], `ares/sfc/coprocessor/icd/io.cpp:1-3`,
//!    `mia/Database/Super Famicom Boards.bml:111,572`). Reading `$600F`
//!    (`ICD_VER`) identifies the ICD2 chip stepping: `ares` returns constant
//!    `$21` (`io.cpp:14-17`), while `Fullsnes` and `NESdev` hardware surveys
//!    report `$21` on unbranded-package ICD2-R units and `$61` on logo-marked
//!    ICD2-R units (single-source hardware documentation \[6]). On `$21`
//!    silicon, reads of write-only or unassigned ports leak internal mirrors
//!    (`$6001/$6004–$6005 -> $6000`, `$6003/$6006–$6007 -> $6002`,
//!    `$6008–$600E -> $600F`), whereas `$61` silicon returns SNES open bus
//!    (typically with bit 3 set); `ares` returns `$00` for unmapped reads
//!    (`io.cpp:33`). Adopt `ares`'s `$40F80F` mask and `$600F = $21` as the
//!    default baseline, with revision selection (`$21` vs `$61`) tracked in
//!    U-2072. \[1]\[6]
//!
//! 2. **Row buffer and LCD pixel stream (`$6000`, `$6001`, `$7800–$780F`).**
//!    The ICD2 holds four row banks (write bank `0..3`) of 512 bytes each
//!    (`4 × 512 = 2,048` bytes, initialized to `$FF` on power/reset; consensus
//!    \[1]\[6], `ares/sfc/coprocessor/icd/icd.hpp:44-47`, `icd.cpp:69-72`,
//!    `interface.cpp:1-20`). Each bank stores one 8-scanline character strip
//!    (20 tiles wide × 16 bytes per 2bpp tile = **320 active bytes**, offsets
//!    `0..319`), leaving offsets `320..511` at `$FF`. As the GB PPU emits each
//!    2-bit post-palette shade (`0..3`, after `BGP`/`OBP0`/`OBP1`), the ICD2
//!    steps a horizontal pixel counter `x` (dropping `x >= 160`) against row
//!    offset `y = scanline & 7`, shifting bit 0 into
//!    `bank * 512 + (x / 8) * 16 + y * 2` and bit 1 into the following byte
//!    (MSB first, producing standard 2bpp GB/SNES planar tiles; single-source
//!    (ares) \[1] `interface.cpp:12-20`, consistent with `Fullsnes` \[6]).
//!
//!    - **Sync edges:** At horizontal reset (end of `HBlank` / mode-0 exit in
//!      `ares`, `ares/gb/ppu/ppu.cpp:150-152`, `interface.cpp:1-5`), the pixel
//!      counter clears to 0, the scanline counter increments, and whenever
//!      `(scanline & 7) == 0`, the write bank advances modulo 4. At vertical
//!      reset (exit from `VBlank` / mode-1 exit, `ppu.cpp:154-156`,
//!      `interface.cpp:7-10`), both pixel and scanline counters reset to 0
//!      (the write bank itself is not cleared on vertical reset). `SameBoy`'s
//!      external-host LLE mode exposes matching pixel, horizontal-reset, and
//!      vertical-reset hooks (`Core/display.c:755-795,2147-2148,2247-2248`)
//!      while marking the exact sync-edge timing as unverified.
//!    - **SNES polling and readout:** Reading `$6000` returns the active tile
//!      row in bits 7–3 and the current write bank in bits 1–0 (bit 2 is 0).
//!      `ares` returns `(scanline & ~7) | write_bank` (`io.cpp:5-7`, yielding
//!      tile rows 18–19 during `VBlank` lines 144–153), whereas `Fullsnes`
//!      reports bits 7–3 holding `$11` (row 17) during `VBlank` (U-2072). Writing
//!      `$6001` latches the 2-bit read bank and resets the 9-bit read pointer
//!      to 0 (`io.cpp:39-44`). Each read from `$7800–$780F` returns the byte at
//!      `read_bank * 512 + read_ptr` and post-increments `read_ptr` modulo 512,
//!      yielding `$FF` across offsets `320..511` (`io.cpp:27-31`; consensus
//!      \[1]\[6]).
//!    - **LCD disable and ADR-0025 alignment:** When the GB disables its LCD
//!      (`LCDC.7 = 0`), no new pixel rows arrive and the SNES BIOS freezes the
//!      previous GB picture until active display resumes (consensus \[4]
//!      `SGB_Command_System.md:27-29`). Per ADR-0025 §9 \[10], the GB-side
//!      device delivers timestamped final 2-bit shade pixels, row-position /
//!      row-latch events, and explicit blanking state, retaining partial rows
//!      across composition cuts while the SNES side owns the 4-bank buffer and
//!      DMA composition. Exact pin-level sync timing and live same-bank
//!      read/write hazards are tracked in U-2074.
//!
//! 3. **Clock sources, selectable dividers (`$6003` bits 1–0), and generic
//!    time-source contract.**
//!    The ICD2 divides its input oscillator by a factor chosen in `$6003` bits
//!    1–0 (consensus \[1]\[4]\[5]\[6], `ares/sfc/coprocessor/icd/io.cpp:53-62`,
//!    `gb-ctr/chapter/console/clocks.typ:20-22`):
//!
//!    ```text
//!    $6003[1:0]  Div  SGB1 NTSC (Hz)   SGB1 PAL (Hz)    SGB2 (Hz)        Notes
//!    ----------  ---  ---------------  ---------------  ---------------  ------------------------
//!    00          ÷4   5,369,318.18     5,320,342.50     5,242,880.00     Fast; glitches on real HW
//!    01          ÷5   4,295,454.55     4,256,274.00     4,194,304.00     Nominal BIOS default
//!    10          ÷7   3,068,181.82     3,040,195.71     2,995,931.43     Slow
//!    11          ÷9   2,386,363.64     2,364,596.67     2,330,168.89     Very slow
//!    ```
//!
//!    - **SGB1 clock:** Driven from the SNES master clock (`315/88 × 6 MHz =
//!      21,477,272.73 Hz` NTSC; `(283.75 × 15,625 + 25) × 4.8 = 21,281,370 Hz`
//!      PAL; `ares/ares/ares.hpp:66-69`, `ares/sfc/system/system.cpp:77-81`,
//!      `SameBoy/Core/gb.h:262-263`). At nominal ÷5 this runs the SM83, PPU,
//!      timers, and APU +2.41% fast on NTSC (61.168 Hz LCD frame rate) and
//!      +1.48% fast on PAL (60.610 Hz), raising audio pitch accordingly.
//!    - **SGB2 clock:** Driven by an onboard 20,971,520 Hz Pierce crystal
//!      oscillator (`ares/mia/Database/Super Famicom.bml:1503-1504`,
//!      `gb-ctr/chapter/console/clocks.typ:22`), giving an exact
//!      `4,194,304 Hz` (`2^22 Hz`) GB base clock at ÷5 (59.7275 Hz LCD frame
//!      rate, matching DMG/MGB pitch and speed).
//!    - **Divider switching and ÷4 instability:** `ares` updates the embedded
//!      GB step rate and APU output rate (`frequency / 2`) immediately on a
//!      `$6003` write (`io.cpp:53-62`), noting that ÷4 (`00`) is unstable even
//!      on real hardware. Exact prescaler phase preservation and ÷4 failure
//!      mechanics are unmeasured (U-2073).
//!    - **Generic time-source contract (ADR-0025 §9):** `System<Gb>` is
//!      parameterized by an explicit clock-step adapter providing phase
//!      deadlines and exclusive advance in the owning reference grid. Standalone
//!      uses `GbTimebase` (`2^24 Hz`); SGB1 binds to the SNES host domain using
//!      the latched `$6003[1:0]` divider with timestamped divider changes that
//!      preserve pending fractional phase; SGB2 maps its exact 20,971,520 Hz
//!      crystal (`÷5` nominal, or selected `$6003[1:0]`) against the SNES host
//!      domain via an exact rational epoch and saved phase, using host-reference
//!      comparison (including strict successor for post-stop effects). \[10]
//!
//! 4. **Embedded Game Boy reset and boot phase (`$6003` bit 7).**
//!    Bit 7 of `$6003` controls the embedded Game Boy reset/run state
//!    (consensus \[1]\[6], `ares/sfc/coprocessor/icd/icd.cpp:36-45`,
//!    `io.cpp:42-46`):
//!    - While `$6003.7 == 0`, the embedded Game Boy is held in reset/halted;
//!      no SM83 cycles execute and the audio path outputs silence (`icd.cpp:40-43`).
//!    - On a `0 -> 1` transition of `$6003.7`, the embedded Game Boy releases
//!      from cold reset at `PC = $0000` with its 256-byte boot ROM overlay
//!      mapped (`io.cpp:43-45`). In `ares`, this performs a soft power-reset of
//!      the ICD2 block, also clearing packet latches, row buffers (to `$FF`),
//!      scanline/pixel counters, and the active player index (`icd.cpp:47-84`).
//!    - During startup, the SNES BIOS releases GB reset to receive the six
//!      header packets (`$F1..$FB`), validates the Nintendo logo and header
//!      checksum on the SNES side, and either lets the GB proceed (after
//!      halting/resetting around the SNES intro animation) or repeatedly resets
//!      the GB if validation fails (`boot.rs` note 4 \[8],
//!      `SameBoy/Core/gb.c:1197-1204` \[2]). Exact reset-pin vs clock-gate
//!      mechanics and whether ICD2 internal latches clear on `$6003.7` edges
//!      are tracked in U-2073; exact boot straddle timing is tracked in U-2047.
//!
//! 5. **Controller multiplexing and multiplayer (`$6003` bits 5–4,
//!    `$6004–$6007`, `JOYP`).**
//!    The SNES writes active-low button states for up to four controllers into
//!    `$6004` (P1) through `$6007` (P4): bits 0–3 are Right, Left, Up, Down;
//!    bits 4–7 are A, B, Select, Start (`1` = released, `0` = pressed;
//!    initialized to `$FF` on power-on; consensus \[1]\[6], `icd.cpp:74-77`,
//!    `interface.cpp:32-42`).
//!
//!    - **Line multiplexing:** When the GB writes `JOYP` (`$FF00`), bits 4 and 5
//!      drive `P14` and `P15`. The ICD2 drives the four low `JOYP` sense lines
//!      from `$F` masked as follows (consensus \[1]\[2]\[4],
//!      `interface.cpp:38-42`, `SameBoy/Core/joypad.c:91-125`):
//!      - `P14 = 0, P15 = 1` (`$20`): active player's d-pad (`bits 3:0`).
//!      - `P14 = 1, P15 = 0` (`$10`): active player's buttons (`bits 7:4`).
//!      - `P14 = 0, P15 = 0` (`$00`): wired-AND of d-pad and buttons.
//!      - `P14 = 1, P15 = 1` (`$30`): controller ID `$F - player_index`
//!        (`$F` = P1, `$E` = P2, `$D` = P3, `$C` = P4). In 1-player mode the
//!        player index is always 0, so `$30` always reads `$F`.
//!    - **Rising-edge `P15` stepping (hw-measured):** Every `0 -> 1` transition
//!      of `P15` (`JOYP` bit 5)—even while `P14` remains `0`—increments the
//!      active player index and masks it to the configured player count (`0`
//!      for 1P, `1` for 2P, `3` for 4P; hw-measured via `sgb-mlt-test` \[4]
//!      `SGB_Command_Multiplayer.md:45-48`, \[7]; matched by `ares`
//!      `interface.cpp:22-30` and `SameBoy` `Core/sgb.c:442-447`). Games such
//!      as *Gamera* rely on `P15` rising while `P14` is low rather than writing
//!      `$30` between reads.
//!    - **Mode changes (`$6003` bits 5–4 / `MLT_REQ`):** Switching player count
//!      masks the existing player index with `(players - 1)`: `0` for 1P (`00`),
//!      `1` for 2P (`01`), `3` for 4P (`11`; and `10` tentatively treated as 4P
//!      in `ares`, `interface.cpp:25-28`; `Pan Docs`
//!      `SGB_Command_Multiplayer.md:22-27`). *Known `ares` defect:*
//!      `ares/sfc/coprocessor/icd/io.cpp:47-51` applies bitwise-complement
//!      masks (`~0`, `~1`, `~3`) on `$6003` writes instead of `0`, `1`, `3`;
//!      `TopEmu` adopts the hardware-consistent non-inverted mask (`0`, `1`, `3`)
//!      matching `ares`'s `JOYP` handler and `Pan Docs` (`sgb-mlt-test`).
//!      `SameBoy` additionally models an extra glitch increment for `MLT_REQ`
//!      value `2` (`Core/sgb.c:383-388`, U-2075).
//!    - **Settling and SGB detection:** `JOYP` select settling on SGB uses the
//!      immediate path (`joypad.rs` note 3 \[9], `SameBoy/Core/memory.c:1597`,
//!      U-2044). Software detects active SGB enhancements (as distinct from
//!      SGB2 DMG mode `L+Left` or hardware-only register `C = $14`) by sending
//!      `MLT_REQ` (2P/4P) and observing changing IDs (`$F, $E, ...`) on `$30`
//!      reads, then restoring 1P mode (`SGB_Unlocking.md:29-40` \[4]).
//!
//! 6. **Command packet protocol over `JOYP` (`$6002`, `$7000–$700F`).**
//!    The Game Boy sends 128-bit (16-byte) packets to the ICD2 over `P14`/`P15`
//!    (consensus \[1]\[4], `ares/sfc/coprocessor/icd/interface.cpp:44-94`,
//!    `Pan Docs` `SGB_Command_Packet.md:1-58`):
//!
//!    ```text
//!    P15  P14  JOYP[5:4]  ICD2 packet-receiver meaning
//!    ---  ---  ---------  ------------------------------------------------------
//!     0    0      $00     Reset / Start pulse: arms receiver, clears bit/byte idx
//!     1    0      $20     Data bit 0 (also required as final Stop bit after bit 127)
//!     0    1      $10     Data bit 1
//!     1    1      $30     Idle / separator space between pulses
//!    ```
//!
//!    - **Framing state machine (single-source (ares) \[1] `interface.cpp:44-94`):**
//!      1. A `$00` (`P14=0, P15=0`) pulse arms the receiver, resets byte and
//!         bit counters to 0, clears the stop-bit phase, and requires an idle
//!         `$30` separator before the first data bit.
//!      2. While disarmed (before a `$00` pulse or after completion/abort),
//!         all non-`$00` writes are ignored by the packet receiver.
//!      3. Writing `$30` (`P14=1, P15=1`) clears the separator latch so the
//!         next data pulse is accepted.
//!      4. If a data pulse (`$10` or `$20`) arrives while the separator latch
//!         is still set (missing `$30` space), the packet is malformed: the
//!         receiver disarms and clears the stop-bit phase and counters.
//!      5. Otherwise, each valid data pulse shifts `bit = (P15 == 0)` into the
//!         MSB of an 8-bit shift register (LSB-first across 8 bits), re-arms
//!         the separator latch, and stores each completed byte into `$7000–$700F`
//!         for 16 bytes (128 bits). After byte 15, the receiver enters the
//!         stop-bit phase.
//!      6. In the stop-bit phase, a `0` pulse (`$20`, `P14=0, P15=1`) sets
//!         `$6002` bit 0 (packet ready) and disarms the receiver. A `1` pulse
//!         (`$10`) does not assert `$6002` bit 0 (U-2075).
//!      7. Reading `$7000` on the SNES side clears `$6002` bit 0 (`io.cpp:20-25`,
//!         consensus \[1]\[6], U-2072).
//!    - **Timing tolerances:** Licensed software and the SGB boot ROM hold
//!      pulses low for >= 5 M-cycles and `$30` spaces high for >= 15 M-cycles
//!      (>= 2,600 M-cycles per 130-period packet). Hardware testing via
//!      `sgb-speedtest` verified pulses and spaces down to 2 M-cycles
//!      (hw-measured \[4] `SGB_Command_Packet.md:14-18`). Games wait at least
//!      4 frames (~60 ms) between packets because the SNES BIOS border-erase
//!      ("bomb") tool can stall packet polling for up to 4 frames
//!      (`SGB_Command_Packet.md:27-30`).
//!    - **Multi-packet framing and boot unlock:** Byte 0 of the first packet
//!      is `(command_id << 3) | packet_count` where `packet_count` is `1..7`
//!      (0 is ignored as malformed). Multi-packet commands send `packet_count`
//!      separate 16-byte transfers (up to `15 + 6 × 16 = 111` payload bytes).
//!      During boot, `gb-sgb`/`gb-sgb2` sends six single-packet header frames
//!      with byte 0 = `$F1, $F3, $F5, $F7, $F9, $FB`, byte 1 = 8-bit sum of
//!      bytes `2..15`, and 14 payload bytes per packet covering cartridge
//!      `$0104–$014F` plus 8 zero-pad bytes (`firmware/gb-boot/README.md:107-112`
//!      \[8], `SameBoy/Core/sgb.c:137-177` \[2]). SGB commands unlock only
//!      when cartridge `$0146 == $03` and old licensee `$014B == $33`
//!      (consensus \[2]\[4] `SGB_Unlocking.md:7-12`).
//!
//! 7. **SNES BIOS command catalogue and 4 KiB VRAM transfers.**
//!    The ICD2 hardware itself is command-agnostic—it delivers raw 16-byte
//!    packets to `$7000–$700F` and raw pixel rows to `$7800`. The SNES BIOS
//!    interprets commands `$00–$19` (consensus \[2]\[4] `SGB_Command_Summary.md`,
//!    `SGB_Command_Palettes.md`, `SGB_Command_Attribute.md`,
//!    `SGB_Command_Border.md`, `SGB_Command_Sound.md`, `SGB_Command_System.md`,
//!    `SGB_Command_Prototype.md`, `SGB_Command_Undocumented.md`):
//!
//!    ```text
//!    Code  Name      Pkts  VRAM  Summary of SNES BIOS effect
//!    ----  --------  ----  ----  -----------------------------------------------------------
//!    $00   PAL01       1    -    Set shared colour 0 + colours 1–3 of GB palettes 0 and 1
//!    $01   PAL23       1    -    Set shared colour 0 + colours 1–3 of GB palettes 2 and 3
//!    $02   PAL03       1    -    Set shared colour 0 + colours 1–3 of GB palettes 0 and 3
//!    $03   PAL12       1    -    Set shared colour 0 + colours 1–3 of GB palettes 1 and 2
//!    $04   ATTR_BLK  1..7   -    Up to 18 rectangular attribute sets (inside/line/outside)
//!    $05   ATTR_LIN  1..7   -    Up to 110 horizontal or vertical 1-tile attribute lines
//!    $06   ATTR_DIV    1    -    Split screen H/V at coordinate into low/line/high palettes
//!    $07   ATTR_CHR  1..6   -    Write 1..360 2-bit tile attributes L->R or T->B with wrap
//!    $08   SOUND       1    -    Trigger/stop built-in SPC SFX A/B, pitch/vol/mute, score ID
//!    $09   SOU_TRN     1   4 KiB Upload length/addr/jump blocks to S-APU RAM ($0400–$EEFF)
//!    $0A   PAL_SET     1    -    Load 4 physical palettes from 512 RAM slots + opt ATF/unmask
//!    $0B   PAL_TRN     1   4 KiB Upload 512 × 4-colour RGB555 system palettes (SNES $3000)
//!    $0C   ATRC_EN     1    -    Enable (0) / disable (1) built-in border attract animation
//!    $0D   TEST_EN     1    -    Prototype speed-test mode (no-op on retail SGB BIOS)
//!    $0E   ICON_EN     1    -    Disable bits: [0] built-in pals, [1] pad menu, [2] packets
//!    $0F   DATA_SND    1    -    Write 1..11 direct bytes to SNES WRAM (bank/addr/len/data)
//!    $10   DATA_TRN    1   4 KiB Copy 4 KiB block to SNES RAM (bank/addr; e.g. $7F:0000)
//!    $11   MLT_REQ     1    -    Request 1P (0), 2P (1), or 4P (3) via ICD2 $6003[5:4]
//!    $12   JUMP        1    -    Set SNES 65C816 PC and NMI vector (e.g. Space Invaders)
//!    $13   CHR_TRN     1   4 KiB Upload 128 4bpp border/OBJ tiles (bit 0: $00–$7F / $80–$FF)
//!    $14   PCT_TRN     1   4 KiB Upload 32×28 (+29th row) border map + palettes 4–6
//!    $15   ATTR_TRN    1   4 KiB Upload 45 Attribute Files (ATF 0..44, 90 B each = 4,050 B)
//!    $16   ATTR_SET    1    -    Apply ATF $00–$2C to 20×18 attribute map; bit 6 cancels mask
//!    $17   MASK_EN     1    -    GB window mask: 0=off, 1=freeze, 2=black, 3=backdrop col 0
//!    $18   OBJ_TRN     1   cont  Prototype SNES OBJ mode (24 sprites via bottom GB tile row;
//!                                removed / no-op on retail SGB BIOS)
//!    $19   PAL_PRI     1    -    Bit 0: allow game PAL_* commands to override user palette
//!    $1A–$1D (stub)    1    -    Handler is bare RTS in SGB1 v2 BIOS; $1E–$1F ignored
//!    ```
//!
//!    *Note on `ICD_VER`:* `ICD_VER` is the SNES-side chip version register at
//!    `$600F` (see note 1), not a `JOYP` command packet.
//!    *4 KiB VRAM transfer (`*_TRN`):* To transfer 4 KiB through the video pipe,
//!    the GB places the payload in VRAM `$8000–$8FFF`, maps linear unsigned
//!    tiles `$00–$FF` across the visible screen with `SCX=SCY=0`, no overlapping
//!    OBJs, `BGP=$E4`, and LCD enabled, then sends the `*_TRN` command (usually
//!    while frozen via `MASK_EN = 1`). The SNES BIOS captures the raw 2bpp rows
//!    starting on the next frame and completes by the end of the 5th frame after
//!    the command (`SGB_VRAM_Transfer.md:1-43` \[4]).
//!
//! 8. **Borders, per-region palettes, attribute maps (`ATF`), and `MASK_EN`.**
//!    - **Screen geometry and border (`CHR_TRN` + `PCT_TRN`):** The SNES
//!      outputs 256×224 (32×28 tiles) with the 160×144 (20×18 tile) GB screen
//!      centered at pixel `(48, 40)` (tiles `X=6..25, Y=5..22`). `CHR_TRN`
//!      loads up to 256 4bpp SNES tiles (32 bytes/tile: planes 0–1 interleaved
//!      then planes 2–3 interleaved) in two 4 KiB calls (`bit 0 = 0` for
//!      `$00–$7F`, `1` for `$80–$FF`; `bit 1` BG/OBJ selector is reported to
//!      write the same VRAM range; `SGB_Command_Border.md:10-32` \[4]).
//!      `PCT_TRN` transfers the 32×28 tilemap (`$000–$6FF`, 16-bit entries
//!      `VH01 PP00 NNNN NNNN`, tile `$00–$FF`, palettes 4–6, H/V flip), an
//!      extra 29th row (`$700–$73F`) that prevents 1-line bottom flicker when
//!      `BG1VOFS=0` briefly drops forced blanking during packet processing, and
//!      three 16-colour little-endian RGB555 border palettes (`$800–$85F`,
//!      palettes 4–6; `SGB_Command_Border.md:40-99` \[4]). Colour index 0 in
//!      border tiles is transparent (revealing the GB window or backdrop);
//!      non-zero border pixels inside tiles `6..25 × 5..22` intentionally
//!      overlay the GB screen (used by *Mario's Picross* and *`WildSnake`*).
//!    - **GB palettes and shared backdrop colour 0:** Four 4-colour RGB555
//!      palettes (0–3) colour the GB screen: GB shades White, Light Gray, Dark
//!      Gray, and Black map to SNES palette indices 0, 1, 2, and 3
//!      (`SGB_Color_Palettes.md:39-57` \[4]). Index 0 of every palette is
//!      transparent and displays the single shared SNES backdrop colour (the
//!      most recent colour 0 written by `PAL01/23/03/12` or `PAL_SET`),
//!      giving 13 distinct GB colours (`1 + 4 × 3`) and 15 opaque colours per
//!      border palette. `PAL_TRN` stages 512 4-colour palettes at SNES
//!      `$3000–$3FFF` for fast indirect selection via `PAL_SET` (`$0A`).
//!    - **Per-region attribute maps (`ATF`):** A 20×18 character attribute map
//!      assigns one of palettes 0–3 to each 8×8 GB tile position (non-scrolling).
//!      `ATTR_TRN` (`$15`) uploads 45 ATFs (`$00–$2C`, 90 bytes each: 18 rows ×
//!      5 bytes, 4 tiles/byte MSB-first = 4,050 bytes). `ATTR_SET` (`$16`) and
//!      `PAL_SET` (`$0A` with byte 9 bit 7 set) copy one ATF into the live map.
//!      `ATTR_BLK` (`$04`) updates inside/surround/outside of up to 18
//!      rectangles—when only inside or only outside is selected, the
//!      surrounding border line automatically receives that same palette
//!      (`SGB_Command_Attribute.md:10-29` \[4], `SameBoy/Core/sgb.c:218-226` \[2]).
//!      `ATTR_LIN` (`$05`), `ATTR_DIV` (`$06`), and `ATTR_CHR` (`$07`) update
//!      lines, halves, or sequential tiles (wrapping across rows/columns).
//!    - **Masking (`MASK_EN`, `$17`):** Mode `0` displays the live GB screen;
//!      mode `1` freezes the last captured GB picture (used to hide VRAM
//!      transfer tiles); mode `2` blanks the GB window to black (`$0000`);
//!      mode `3` fills the GB window with backdrop colour 0 (`SGB_Command_System.md:3-30`
//!      \[4]). Bit 6 of `ATTR_SET` byte 1 or `PAL_SET` byte 9 cancels an active
//!      mask (`mode -> 0`). `ICON_EN` (`$0E`) bit 2 suppresses all subsequent
//!      command packets until reset.
//!
//! 9. **Sound channel routing through the SNES and `SOUND` / `SOU_TRN`.**
//!    - **Hardware analog mix:** The embedded `SGB-CPU 01` / `CPU SGB2` APU
//!      generates stereo analog audio (`SO1`/`SO2`) identically to DMG/MGB
//!      (`top-gb-apu` \[11]), routed straight out SNES cartridge edge pins 31
//!      (Left) and 62 (Right). Inside the SNES, decoupling capacitors mix these
//!      cartridge lines with the SNES S-APU / S-DSP analog output before the
//!      AV multi-out (consensus \[4]\[6]). Because SGB1 runs +2.41% fast on
//!      NTSC (+1.48% PAL), GB channels sound slightly sharp relative to the
//!      independent SNES S-APU unless game software detunes its GB driver;
//!      SGB2 eliminates this pitch offset (`SGB_Functions.md:83-104` \[4]).
//!    - **Internal SPC effects (`SOUND`, `$08`) and custom audio (`SOU_TRN`, `$09`):**
//!      `SOUND` triggers built-in SGB BIOS SPC-700 effects on the SNES S-DSP
//!      alongside GB audio: Effect A (byte 1: `$01–$30` percussion / formanto,
//!      `$80` stop, `$00` dummy) uses DSP voices 6–7; Effect B (byte 2:
//!      `$01–$19` sustained/looping, `$80` stop, `$00` dummy) uses voices
//!      0, 1, 4, 5; byte 3 sets pitch (`0..3` low..high) and volume (`0..2`
//!      high..low, `3` on Effect A enables fade-out mute across SGB BGM/SFX);
//!      byte 4 selects a built-in music score (`SGB_Command_Sound.md:1-131` \[4]).
//!      `SOU_TRN` (`$09`) uploads custom SPC-700 code, score data, or BRR
//!      samples via 4 KiB VRAM transfer into APU-RAM (`$0400–$2AFF` program,
//!      `$2B00–$4AFF` score, `$4DB0–$EEFF` samples) as contiguous
//!      `{u16 size, u16 dest, data[size]}` packets terminated by a `{0, jump}`
//!      packet (`$0400` restarts the built-in N-SPC / Kankichi engine;
//!      `SGB_Command_Sound.md:133-167` \[4]).
//!    - **Composition audio contract (ADR-0025 §9):** The embedded GB device
//!      hands the SNES host timestamped native integer stereo spans on the
//!      actual ICD2 clock mapping (no standalone 48 kHz resampler or desktop
//!      session). Exact SNES cartridge-pin mix gain and analog filtering are
//!      tracked in U-2075.
//!
//! 10. **SGB vs SGB2 hardware differences.**
//!     Consensus across `ares` \[1], `SameBoy` \[2], `Pan Docs` \[4],
//!     `gb-ctr` \[5], and `Fullsnes` \[6]:
//!
//!     ```text
//!     Feature              Super Game Boy (SGB1)              Super Game Boy 2 (SGB2)
//!     -------------------  ---------------------------------  ---------------------------------
//!     Release / region     1994, JP / NA / EU (NTSC & PAL)    1998, Japan only (SFC NTSC)
//!     PCB / board          SGB-R-10, SGB-N-10                 SHVC-SGB2-01
//!     Embedded GB SoC      SGB-CPU 01 (DMG-derived)           CPU SGB2 (MGB-derived)
//!     Clock source         SNES master clock (no crystal)     Dedicated 20.971520 MHz crystal
//!     Nominal ÷5 T-clock   4.295 MHz NTSC / 4.256 MHz PAL     4.194304 MHz (exact DMG/MGB)
//!     Speed / pitch delta  +2.41% NTSC / +1.48% PAL           0.00% (standard handheld rate)
//!     Link cable port      Absent (SIO acts unconnected)      Present (external DMG/MGB link)
//!     Status LEDs          None                               Power LED + link activity LED
//!     ICD2 $600F version   $21 or $61 (ICD2-R / ICD2-N)       $21 / $61 (ICD2-R)
//!     GB boot ROM role     gb-sgb (256 B, hands over A=$01)   gb-sgb2 (256 B, hands over A=$FF)
//!     SNES BIOS ROM        256 KiB (v1.0 / v1.1 / v1.2)       512 KiB (v1.0; extra borders,
//!                                                             L+Left DMG compatibility mode)
//!     WRAM / APU quirks    DMG-like power-on WRAM & APU       MGB-like WRAM ($55 p=1/8 flip)
//!                                                             & MGB APU profile (board.rs)
//!     ```
//!
//! 11. **SGB (`gb-sgb`) and SGB2 (`gb-sgb2`) boot ROM handover state.**
//!     Cross-referencing `crates/top-core/src/gb/boot.rs` \[8],
//!     `crates/top-core/src/gb/board.rs` \[9], and `firmware/gb-boot/README.md`
//!     \[8] (without duplicating U-2047):
//!     - **Official 256-byte boot ROM SHA-1s (consensus \[5]\[8]):**
//!       - `gb-sgb`:  `aa2f50a77dfb4823da96ba99309085a3c6278515`
//!       - `gb-sgb2`: `93407ea10d2f30ab96a314d8eca44fe160aea734`
//!     - **Boot flow:** Clears VRAM, stages cartridge `$0104–$014F` into WRAM
//!       `$C000–$C05F`, expands the logo into VRAM `$8010–$819F` as a static
//!       map, sets CH1 period without triggering it (silent GB-side boot), and
//!       sends the six header packets (`$F1, $F3, $F5, $F7, $F9, $FB`) over
//!       `JOYP`, waiting 4 observed `VBlanks` after each packet. Performs **no**
//!       logo or checksum check on the GB side; the SNES BIOS validates the
//!       header and resets the GB via `$6003.7` on failure.
//!     - **Register and I/O handover at `$0100` prefetch (after `$FF50` write):**
//!       - `SGB`:  `AF = $0100`, `BC = $0014`, `DE = $0000`, `HL = $C060`,
//!         `SP = $FFFE`, `PC = $0100`; `$FF50` written with `$01`.
//!       - `SGB2`: `AF = $FF00`, `BC = $0014`, `DE = $0000`, `HL = $C060`,
//!         `SP = $FFFE`, `PC = $0100`; `$FF50` written with `$FF`.
//!       - Common I/O differences from DMG: `NR52 = $F0` (CH1 inactive, silent
//!         boot), `SC = $7E`, `DMA = $FF`, `LCDC = $91`, `BGP = $FC`,
//!         `IF = $E1`, `IE = $00`, `JOYP` host/live, and packet workspace
//!         retained at WRAM `$C000–$C05F`.
//!     - **Header-dependent phase:** `1` bits transmit 1 M-cycle faster than
//!       `0` bits in the official boot ROM, so exact elapsed T-cycles and
//!       `DIV`/`LY`/`STAT` at `$0100` depend on cartridge header bit counts
//!       (including global checksum). Mooneye `boot_div-S` witnesses first
//!       `DIV` rollover after 33 entry NOPs (37 on the alternate fixture,
//!       `DIV = $D8`); Whichboot reports `DIV` `D8.12–D8.19` with `LY = $00`
//!       (`board.rs` \[9]). Exact per-header straddle timing and SNES host
//!       reset/acceptance latency remain tracked in U-2047.
//!
//! 12. **Embeddable device boundary (ADR-0025 §9) and reference divergences.**
//!     Per ADR-0025 §9 \[10], `#951` exposes the GB-side embeddable ICD2
//!     device under `System<Gb>` with: (a) pluggable clock-step adapter (SNES
//!     master + `$6003[1:0]` divider for SGB1; exact 20.971520 MHz rational
//!     epoch for SGB2), (b) timestamped 2-bit LCD shade + row-latch + blanking
//!     events preserving partial rows across cuts, (c) timestamped SNES joypad
//!     inputs into `P1` and ordered `P14`/`P15` transitions out to the ICD2
//!     packet receiver, (d) timestamped native integer stereo audio spans, and
//!     (e) atomic cross-side snapshot validation (`GBSG` chunk).
//!
//!     ```text
//!     Topic            ares (LLE baseline)         SameBoy (HLE + LLE hooks)    mGBA (HLE) / Pan Docs / Fullsnes
//!     ---------------  --------------------------  ---------------------------  -----------------------------------
//!     Architecture     Full LLE ICD2 + SNES BIOS   HLE SNES commands; external  HLE SNES commands only (no SNES
//!                      in SFC core                 LLE exposes pixel/sync/JOYP  CPU); Mesen2 C++ absent locally
//!     $6000 VBlank     Unclamped scanline >> 3     N/A (HLE)                    Fullsnes: bits 7–3 hold $11 in
//!     tile row         (rows 18–19 during VBlank)                               VBlank, bit 2 = 0 (U-2072)
//!     $600F / unused   Constant $21; other reads   N/A (HLE)                    Fullsnes: $21 (internal mirrors)
//!     port readback    return $00                                               vs $61 (open bus, bit 3 set)
//!     $6003[5:4] MLT   Write-side defect (~0/~1/~3 HLE: (players-1) mask plus   Pan Docs / sgb-mlt-test: mask 0/1/3
//!     mode mask        inverted); JOYP uses 0/1/3  glitch inc on code 2         on mode change; TopEmu uses 0/1/3
//!     Packet stop bit  Requires 0 pulse ($20) to   HLE commits on $30 rise;     mGBA: dispatches after bit 127 on
//!     & error abort    set $6002; aborts on miss   accepts either stop bit      $20 pulse; Pan Docs: 0 stop bit
//!     LCD row buffer   4×512 B ($FF init), x>=160  External LLE callbacks;      Fullsnes: 320 active + $FF to 512,
//!     & sync timing    dropped; mode-0/1 exit      marks h/v reset unverified   9-bit wrap (U-2074)
//!     Clock rate &     ÷4/÷5/÷7/÷9 live switch;    Fixed NTSC/PAL ÷5 (SGB1)     mGBA: single NTSC rate $418B1E
//!     dividers         SGB2 20,971,520 Hz crystal  or 4,194,304 Hz (SGB2)       (~4.295454 MHz) for SGB1
//!     $6003.7 reset    0=halt, 0->1 performs full  HLE fakes 96-frame boot      HLE skips SNES BIOS reset loop
//!                      ICD2 + GB soft reset        halt before intro animation
//!     Audio routing    GB APU stream at clk/5/2    GB audio + synthetic HLE     HLE GB audio only; hardware mixes
//!                      + 20 Hz HPF alongside SPC   boot jingle (no SPC SFX)     analog SO1/SO2 via SNES pins 31/62
//!     ```
//!
//! # Known unknowns
//!
//! - U-2072 — ICD2 partial address decode, `$600F` (`$21` vs `$61`) unused-port
//!   mirrors/open bus, `$6000` `VBlank` row clamp, and `$7000` clear edge.
//! - U-2073 — ICD2 clock-divider live switching phase, ÷4 hardware instability
//!   mechanism, and `$6003.7` reset-pin vs clock-gate semantics.
//! - U-2074 — ICD2 LCD pin sync edges (`CPG`/`CP`/`CPL`/`FR`), `x >= 160`
//!   overflow, LCD-off freeze edge, and same-bank `$7800` read/write hazards.
//! - U-2075 — Malformed `JOYP` packet edge cases, `MLT_REQ` code 2 behaviour,
//!   and calibrated SNES cartridge-pin (31/62) analog audio mix/filter response.
//! - Cross-references (owned elsewhere): U-2044 (`JOYP` electrical settling),
//!   U-2047 (SGB/SGB2 header-dependent boot handover and SNES host latency).
//!
//! # References
//!
//! 1. ares authors, [ares at f14ca4059b](https://github.com/paulomanrique/ares-for-ai/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558):
//!    `ares/sfc/coprocessor/icd/icd.hpp:1-85`, `icd.cpp:1-87`,
//!    `interface.cpp:1-95`, `io.cpp:1-78`, `serialization.cpp:1-30`;
//!    `ares/sfc/cartridge/load.cpp:106-122`; `ares/sfc/system/system.cpp:77-81`;
//!    `ares/ares/ares.hpp:66-69`; `ares/gb/ppu/ppu.cpp:146-159`,
//!    `ares/gb/ppu/dmg.cpp:87-90`, `ares/gb/cpu/io.cpp:12-25,154-158`,
//!    `ares/gb/cpu/cpu.cpp:32-37,96-98`, `ares/gb/apu/apu.cpp:13-33`;
//!    `mia/Database/Super Famicom Boards.bml:106-114,567-576`,
//!    `mia/Database/Super Famicom.bml:1483-1505,5245-5263,14201-14219`.
//! 2. Lior Halphon, [SameBoy v1.0.5 at ea667ad79a](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d):
//!    `Core/sgb.h:1-70`, `Core/sgb.c:1-850`, `Core/joypad.c:83-161`,
//!    `Core/display.c:731-795,1335-1420,2142-2149,2243-2249`,
//!    `Core/memory.c:1592-1627`, `Core/gb.h:260-284`,
//!    `Core/gb.c:1197-1204,1418-1426,1930-1970`.
//! 3. mGBA authors, [mGBA at 568c431e0d](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195):
//!    `src/gb/gb.c:23`, `src/gb/io.c:114-152,385-391`,
//!    `include/mgba/internal/gb/gb.h:26,46-71`.
//! 4. gbdev, [Pan Docs at 728441ad54](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b/src):
//!    `SGB_Functions.md:1-104`, `SGB_Command_Packet.md:1-59`,
//!    `SGB_Command_Summary.md:1-32`, `SGB_Command_Palettes.md:1-115`,
//!    `SGB_Command_Attribute.md:1-145`, `SGB_Command_Border.md:1-100`,
//!    `SGB_Command_Multiplayer.md:1-49`, `SGB_Command_Sound.md:1-167`,
//!    `SGB_Command_System.md:1-158`, `SGB_Command_Prototype.md:1-98`,
//!    `SGB_Command_Undocumented.md:1-13`, `SGB_Color_Palettes.md:1-77`,
//!    `SGB_Unlocking.md:1-44`, `SGB_VRAM_Transfer.md:1-43`.
//! 5. Gekkio, [GB: Complete Technical Reference at 8a7a0128e6](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21):
//!    `chapter/console/clocks.typ:14-23`, `chapter/console/intro.typ:45-46`,
//!    `chapter/peripherals/boot-rom.typ:54-55,72-78`,
//!    `chapter/peripherals/p1.typ:3-25`.
//! 6. Martin Korth (nocash), [Fullsnes — Super Game Boy (ICD2-R / ICD2-N) I/O Map and Cartridge Audio](https://problemkaputt.de/fullsnes.htm),
//!    ICD2 registers (`$6000–$7800`, `$600F` `$21`/`$61` revisions, 320/512-byte
//!    row buffer) and SNES cartridge edge pins 31/62.
//! 7. `CasualPokePlayer`, [sgb-mlt-test](https://github.com/CasualPokePlayer/test-roms/blob/sgb-mlt-test/src/intro.asm),
//!    and gb-archive, [sgb-speedtest](https://github.com/gb-archive/sgb-speedtest),
//!    hardware tests for rising-`P15` multiplayer increment and 2 M-cycle
//!    packet pulse width.
//! 8. `TopEmu`, `crates/top-core/src/gb/boot.rs:51-57` and
//!    `firmware/gb-boot/README.md:18-30,68-73,107-166` (R-BOOT #766, U-2047).
//! 9. `TopEmu`, `crates/top-core/src/gb/board.rs:235-236,274-335,371-383` (R-SYS
//!    #761) and `crates/top-core/src/gb/joypad.rs:25-60`.
//! 10. `TopEmu`, [ADR-0025 — Game Boy family §1, §6, §9](https://github.com/Tower-of-Power/topemu/blob/main/docs/adr/0025-game-boy-family.md)
//!     (issue #771; `#780`, `#820`, `#951`, `#953`).
//! 11. `TopEmu`, `crates/top-gb-apu/src/lib.rs:34-40,518-530` (R-APU #759).

use alloc::boxed::Box;
use core::num::NonZeroU64;

use top_bus::av::{FrameSink, PixelCode, Span};
use top_gb_apu::PsgStems;
use top_state::{MachineIdentity, MemBlock, MemId, Pod, StateError, Stateful, Synced};
use top_time::{DomainId, GbTimebase, Time};

use super::{
    BootError, BootRom, BootSource, CART_RAM_ID, CartError, DurableImport, Gb, GbCart, GbOutput,
    GbParameters, GbPowerOnError, GbProfile, GbScalars, Machine, TABLE,
};
use crate::{Execution, Play, System};

/// Oscillator connected to the ICD2 prescaler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SgbClock {
    /// SGB1 follows one oscillator cycle per SNES master cycle in either region.
    Sgb1,
    /// SGB2's independent crystal, mapped against the NTSC SNES master clock.
    Sgb2Ntsc,
    /// SGB2's independent crystal, mapped against the PAL SNES master clock.
    Sgb2Pal,
}

impl SgbClock {
    /// The silicon profile corresponding to the selected oscillator.
    #[must_use]
    pub const fn profile(self) -> GbProfile {
        match self {
            Self::Sgb1 => GbProfile::Sgb,
            Self::Sgb2Ntsc | Self::Sgb2Pal => GbProfile::Sgb2,
        }
    }

    // The accumulator measures progress through one GB reference tick. 1260 is
    // divisible by every ICD2 divider, so a change of rate retains exact phase.
    const fn grid(self) -> (u64, u64) {
        const PHASE: u64 = 1260;
        const CRYSTAL: u64 = 20_971_520;
        match self {
            Self::Sgb1 => (PHASE, 4 * PHASE),
            Self::Sgb2Ntsc => (236_250_000 * PHASE, 4 * PHASE * CRYSTAL * 11),
            Self::Sgb2Pal => (21_281_370 * PHASE, 4 * PHASE * CRYSTAL),
        }
    }

    /// The denominator of timestamps expressed in SNES master cycles.
    #[must_use]
    pub const fn subticks_per_master(self) -> u64 {
        self.grid().1
    }
}

const DIVIDERS: [u64; 4] = [4, 5, 7, 9];
const LCD_WIDTH: usize = 160;

/// Exact SNES master time with a fractional part on the selected clock grid.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SgbStamp {
    /// Numerator in units of [`SgbClock::subticks_per_master`].
    pub subticks: u128,
}

impl SgbStamp {
    /// The first whole SNES master tick strictly after this edge.
    #[must_use]
    pub fn strict_successor(self, clock: SgbClock) -> Option<Time> {
        let whole = u64::try_from(self.subticks / u128::from(clock.subticks_per_master())).ok()?;
        let edge = whole.checked_add(1)?;
        (edge < u64::MAX).then_some(Time::snes_master(edge))
    }
}

/// A signal delivered to the host, in emulated order at its exact timestamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SgbSignal {
    /// The post-palette LCD data pins. A suppressed startup pixel drives shade zero.
    Pixel {
        line: u8,
        x: u8,
        shade: u8,
        blanked: bool,
    },
    /// A visible scanline completed at horizontal reset.
    RowLatch { line: u8, pixels: u8 },
    /// Start of a new scanline following visible display.
    HSync { line: u8 },
    /// Start of a new LCD frame, including after enabling LCDC.
    VSync,
    /// LCDC enable changed, or the host reset line blanked the LCD.
    LcdEnable(bool),
    /// A CPU selector write, including a repeated level used as a packet pulse.
    Joyp { select: u8, sense: u8 },
    /// The packet receiver accepted the stop pulse.
    Packet([u8; 16]),
    /// Sample-and-hold native APU stems. `None` drives silence during reset.
    Audio(Option<PsgStems>),
}

/// A synchronous ICD2 signal sink. The host owns delivered edges and row banks.
pub trait SgbSink {
    fn signal(&mut self, at: SgbStamp, signal: SgbSignal);
}

impl SgbSink for () {
    fn signal(&mut self, _at: SgbStamp, _signal: SgbSignal) {}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct PacketReceiver {
    #[id(1)]
    bytes: [u8; 16],
    #[id(2)]
    bits: u16,
    #[id(3)]
    shift: u8,
    #[id(4)]
    armed: bool,
    #[id(5)]
    needs_idle: bool,
    #[id(6)]
    ready: bool,
}

impl PacketReceiver {
    const ZERO: Self = Self {
        bytes: [0; 16],
        bits: 0,
        shift: 0,
        armed: false,
        needs_idle: false,
        ready: false,
    };

    fn pulse(&mut self, select: u8) -> Option<[u8; 16]> {
        match select {
            0x00 => {
                self.finish();
                self.armed = true;
                self.needs_idle = true;
            }
            0x30 => self.needs_idle = false,
            _ if !self.armed => {}
            _ if self.needs_idle => self.finish(),
            _ if self.bits == 128 => {
                self.finish();
                if select == 0x20 {
                    self.ready = true;
                    return Some(self.bytes);
                }
            }
            _ => {
                self.shift = (self.shift >> 1) | (u8::from(select == 0x10) << 7);
                self.bits += 1;
                self.needs_idle = true;
                if self.bits.trailing_zeros() >= 3 {
                    self.bytes[usize::from(self.bits / 8 - 1)] = self.shift;
                    self.shift = 0;
                }
            }
        }
        None
    }

    fn finish(&mut self) {
        self.armed = false;
        self.needs_idle = false;
        self.bits = 0;
        self.shift = 0;
    }

    fn valid(self) -> bool {
        self.bits <= 128
            && (!self.needs_idle || self.armed)
            && (self.armed || self.bits == 0)
            && self.shift & (0xff >> (self.bits % 8)) == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Pins {
    #[id(1)]
    pads: [u8; 4],
    #[id(2)]
    player: u8,
    #[id(3)]
    player_mask: u8,
    #[id(4)]
    receiver: PacketReceiver,
    #[id(5)]
    row: [u8; LCD_WIDTH],
    #[id(6)]
    line: u8,
    #[id(7)]
    pixels: u8,
}

impl Pins {
    fn cold() -> Self {
        Self {
            pads: [0xff; 4],
            player: 0,
            player_mask: 0,
            receiver: PacketReceiver::ZERO,
            row: [0; LCD_WIDTH],
            line: 0,
            pixels: 0,
        }
    }

    fn clear_row(&mut self, line: u8) {
        self.row = [0; LCD_WIDTH];
        self.line = line;
        self.pixels = 0;
    }

    fn sense(&self, select: u8) -> (u8, u8) {
        let pressed = !self.pads[usize::from(self.player)];
        let sense = if select == 0x30 {
            0x0f - self.player
        } else {
            super::GbJoypadState::sense_nibble(select, pressed)
        };
        (pressed, sense)
    }

    fn valid(&self) -> bool {
        matches!(self.player_mask, 0 | 1 | 3)
            && self.player <= self.player_mask
            && self.receiver.valid()
            && self.line < 154
            && usize::from(self.pixels) <= LCD_WIDTH
            && self.row.iter().all(|&shade| shade <= 3)
            && self.row[usize::from(self.pixels)..]
                .iter()
                .all(|&shade| shade == 0)
    }
}

/// POD state of the complete embedded GB and its ICD2-facing signals.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SgbScalars {
    #[id(1)]
    gb: GbScalars,
    #[id(2)]
    gb_at: u64,
    #[id(3)]
    master_at: u64,
    #[id(4)]
    phase: u64,
    #[id(5)]
    divider: u8,
    #[id(6)]
    running: bool,
    #[id(7)]
    pins: Pins,
    #[id(8)]
    joyp_pending: bool,
}

impl Default for SgbScalars {
    fn default() -> Self {
        Self {
            gb: GbScalars::default(),
            gb_at: 0,
            master_at: 0,
            phase: 0,
            divider: 0,
            running: false,
            pins: Pins::cold(),
            joyp_pending: false,
        }
    }
}

/// Immutable clock and GB configuration used to validate embedded state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SgbConfig {
    clock: SgbClock,
    gb: GbParameters,
}

impl SgbConfig {
    /// Oscillator mapping bound into this embedded configuration.
    #[must_use]
    pub const fn clock(self) -> SgbClock {
        self.clock
    }
}

/// Embeddable GB board with exact oscillator pacing, JOYP, LCD and native APU pins.
///
/// The owning scheduler advances to an exclusive SNES-master cut, then applies
/// inputs tied with that cut before advancing again. The device starts held in
/// reset. See R-SGB quirks 2–6 and 9 and ADR-0025 §9.1.
pub struct SgbCoreDevice {
    config: SgbConfig,
    gb: Machine,
    gb_at: u64,
    master_at: u64,
    phase: u64,
    divider: u8,
    running: bool,
    pins: Pins,
    joyp_pending: bool,
}

impl SgbCoreDevice {
    /// Mount immutable firmware and a GB cartridge, with `$6003.7` low.
    ///
    /// # Errors
    /// Rejects mismatched firmware, missing boot code, or invalid cart/save data.
    pub fn new(
        clock: SgbClock,
        seed: u64,
        boot: BootSource,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
    ) -> Result<Self, GbPowerOnError> {
        let profile = clock.profile();
        let boot = BootRom::resolve(profile, boot).map_err(GbPowerOnError::Boot)?;
        if !boot.has_rom() {
            return Err(GbPowerOnError::Boot(BootError::WrongLength {
                expected: profile.default_boot_role().expected_len(),
                found: 0,
            }));
        }
        let cart = GbCart::new(rom, save_ram, CART_RAM_ID).map_err(GbPowerOnError::Cart)?;
        let gb = Machine::mount(profile, seed, boot, cart);
        Ok(Self::from_parts(clock, gb))
    }

    /// Mount immutable firmware and a GB cartridge with explicit composition
    /// [`MemId`] slots (`[wram, hram, vram, oam, cart_ram]`), starting held in reset.
    ///
    /// # Errors
    /// Rejects mismatched firmware, missing boot code, or invalid cart/save data.
    pub fn new_with_mem_ids(
        clock: SgbClock,
        seed: u64,
        boot: BootSource,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        mem_ids: [MemId; 5],
    ) -> Result<Self, GbPowerOnError> {
        let profile = clock.profile();
        let boot = BootRom::resolve(profile, boot).map_err(GbPowerOnError::Boot)?;
        if !boot.has_rom() {
            return Err(GbPowerOnError::Boot(BootError::WrongLength {
                expected: profile.default_boot_role().expected_len(),
                found: 0,
            }));
        }
        let cart = GbCart::new(rom, save_ram, mem_ids[4]).map_err(GbPowerOnError::Cart)?;
        let gb = Machine::mount_with_mem_ids(
            profile,
            seed,
            boot,
            cart,
            [mem_ids[0], mem_ids[1], mem_ids[2], mem_ids[3]],
        );
        Ok(Self::from_parts(clock, gb))
    }

    fn from_parts(clock: SgbClock, gb: Machine) -> Self {
        Self {
            config: SgbConfig {
                clock,
                gb: gb.parameters,
            },
            gb,
            gb_at: 0,
            master_at: 0,
            phase: 0,
            divider: 0,
            running: false,
            pins: Pins::cold(),
            joyp_pending: false,
        }
    }

    /// Selected oscillator clock mapping.
    #[must_use]
    pub const fn clock(&self) -> SgbClock {
        self.config.clock
    }

    /// Copyable immutable configuration bound into SNES state validation.
    #[must_use]
    pub const fn gb_config(&self) -> SgbConfig {
        self.config
    }

    /// Whether `$6003` bit 7 currently releases the embedded Game Boy from reset.
    #[must_use]
    pub const fn running(&self) -> bool {
        self.running
    }

    /// Latched 2-bit ICD2 clock divider code (`$6003` bits 1..0).
    #[must_use]
    pub const fn divider(&self) -> u8 {
        self.divider
    }

    /// Side-effect-free peek of one byte of the packet latch (`$7000–$700F`).
    #[must_use]
    pub fn peek_packet_byte(&self, index: u8) -> u8 {
        self.pins.receiver.bytes[usize::from(index & 15)]
    }

    /// Hold the child in reset on a SNES console hardware reset without rewinding
    /// monotonic clocks or disturbing durable GB cartridge RAM.
    pub fn console_reset(&mut self) {
        self.running = false;
        self.divider = 0;
        self.phase = 0;
        self.joyp_pending = false;
        self.pins = Pins::cold();
        self.refresh_joyp();
    }

    /// Exact time of the next GB reference edge from a fractional SNES cut
    /// `(self.master_at + cut_rem / ratio_r)` with fractional phase
    /// `(self.phase * ratio_r + phase_rem)`.
    #[must_use]
    pub fn next_edge_fractional(
        &self,
        cut_rem: u32,
        phase_rem: u32,
        ratio_r: u32,
    ) -> Option<SgbStamp> {
        if !self.running || ratio_r == 0 || cut_rem >= ratio_r || phase_rem >= ratio_r {
            return None;
        }
        let r = u128::from(ratio_r);
        let (limit, scale) = self.config.clock.grid();
        let limit_r = u128::from(limit) * r;
        let phase_r = u128::from(self.phase) * r + u128::from(phase_rem);
        if phase_r > limit_r {
            return None;
        }
        let delay_r = (limit_r - phase_r) * self.divisor();
        let frac_num = u128::from(cut_rem) * u128::from(scale) + delay_r;
        if frac_num % r != 0 {
            return None;
        }
        Some(SgbStamp {
            subticks: u128::from(self.master_at) * u128::from(scale) + frac_num / r,
        })
    }

    /// Run all GB reference edges strictly before an exclusive SNES composition
    /// cut `(master_floor + cut_rem / ratio_r)`, preserving exact fractional phase
    /// across S-APU cuts between whole SNES master edges.
    ///
    /// # Errors
    /// Rejects invalid ratios/remainders, backward cuts, unaligned phases, or
    /// cuts at or past the timebase horizon before mutating state.
    pub fn advance_fractional(
        &mut self,
        master_floor: u64,
        cut_rem: u32,
        ratio_r: u32,
        cur_cut_rem: u32,
        phase_rem: &mut u32,
        sink: &mut impl SgbSink,
    ) -> Result<(), StateError> {
        if ratio_r == 0
            || cur_cut_rem >= ratio_r
            || cut_rem >= ratio_r
            || *phase_rem >= ratio_r
            || master_floor == u64::MAX
            || (master_floor, cut_rem) < (self.master_at, cur_cut_rem)
        {
            return Err(StateError::InvalidScalar);
        }
        if self.running {
            let r = u128::from(ratio_r);
            let (limit, scale) = self.config.clock.grid();
            let limit_r = u128::from(limit) * r;
            let phase_r = u128::from(self.phase) * r + u128::from(*phase_rem);
            if phase_r > limit_r {
                return Err(StateError::InvalidScalar);
            }
            let divisor = self.divisor();
            let delay_r = (limit_r - phase_r) * divisor;
            let delta_master = master_floor - self.master_at;
            let delta_pt =
                u128::from(delta_master) * r + u128::from(cut_rem) - u128::from(cur_cut_rem);
            let elapsed_r = delta_pt * u128::from(scale);
            let period_r = limit_r * divisor;
            let count = elapsed_r.saturating_sub(delay_r).div_ceil(period_r);
            let count = u64::try_from(count).map_err(|_| StateError::InvalidScalar)?;
            let end = self
                .gb_at
                .checked_add(count)
                .filter(|&t| t < GbTimebase::HORIZON)
                .ok_or(StateError::InvalidScalar)?;
            let pending_r = (delay_r + u128::from(count) * period_r - elapsed_r) / divisor;
            let new_phase_r = limit_r - pending_r;
            let new_phase =
                u64::try_from(new_phase_r / r).map_err(|_| StateError::InvalidScalar)?;
            let new_phase_rem =
                u32::try_from(new_phase_r % r).map_err(|_| StateError::InvalidScalar)?;
            if count != 0 {
                let frac_num = u128::from(cur_cut_rem) * u128::from(scale) + delay_r;
                if frac_num % r != 0 {
                    return Err(StateError::InvalidScalar);
                }
                let origin = u128::from(self.master_at) * u128::from(scale) + frac_num / r;
                let period = u128::from(limit) * divisor;
                let mut output = MappedOutput {
                    pins: &mut self.pins,
                    sink,
                    origin,
                    first: self.gb_at,
                    period,
                    lcd: self.gb.ppu.lcd_enabled(),
                    audio: self.gb.apu.current_stems([0; 2]),
                };
                let mut play = Play;
                let mut exec = Execution::new_reference(&mut play, Time::gb(end), &TABLE);
                let joyp_pending = core::mem::take(&mut self.joyp_pending);
                self.gb
                    .advance_with(&mut exec, self.gb_at, false, joyp_pending, &mut output);
            }
            self.gb_at = end;
            self.phase = new_phase;
            *phase_rem = new_phase_rem;
        } else {
            *phase_rem = 0;
        }
        self.master_at = master_floor;
        Ok(())
    }

    /// Validate nested [`SgbScalars`] at an exact SNES composition cut
    /// `(master_floor + cut_rem / ratio_r)` with fractional phase `phase_rem`.
    ///
    /// # Errors
    /// Rejects invalid GB internals, mismatched cuts, or unaligned fractional phases.
    pub fn validate_fractional(
        s: &SgbScalars,
        config: &SgbConfig,
        master_floor: u64,
        cut_rem: u32,
        phase_rem: u32,
        ratio_r: u32,
    ) -> Result<(), StateError> {
        if ratio_r == 0 || cut_rem >= ratio_r || phase_rem >= ratio_r || s.master_at != master_floor
        {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, config)?;
        let (limit, scale) = config.clock.grid();
        if !s.running {
            if phase_rem != 0 {
                return Err(StateError::InvalidScalar);
            }
            return Ok(());
        }
        if (s.phase == limit || cut_rem == 0) && phase_rem != 0 {
            return Err(StateError::InvalidScalar);
        }
        let r = u128::from(ratio_r);
        let limit_r = u128::from(limit) * r;
        let phase_r = u128::from(s.phase) * r + u128::from(phase_rem);
        let divisor = u128::from(DIVIDERS[usize::from(s.divider)]);
        let delay_r = (limit_r - phase_r) * divisor;
        if (u128::from(cut_rem) * u128::from(scale) + delay_r) % r != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Compute the expected held native PSG stems directly from validated scalars.
    #[must_use]
    pub fn audio_from_scalars(s: &SgbScalars) -> Option<PsgStems> {
        s.running.then(|| s.gb.apu.current_stems([0; 2]))
    }

    /// Architectural SM83 registers for SNES debugger inspection.
    #[must_use]
    pub const fn sm83_registers(&self) -> top_sm83::Registers {
        self.gb.cpu.registers()
    }

    /// Current SM83 interrupt master enable flag.
    #[must_use]
    pub const fn sm83_ime(&self) -> bool {
        self.gb.cpu.ime()
    }

    /// Current SM83 16-bit program counter.
    #[must_use]
    pub const fn sm83_pc(&self) -> u16 {
        self.gb.cpu.registers().pc
    }

    /// Side-effect-free peek of the child Game Boy 16-bit logical address space.
    #[must_use]
    pub fn peek_bus(&self, addr: u16) -> u8 {
        self.gb.peek(addr, self.gb_at)
    }

    /// Immutable child Game Boy cartridge ROM bytes.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        self.gb.cart.rom()
    }

    /// Child Game Boy work RAM bytes (8 KiB).
    #[must_use]
    pub fn wram(&self) -> &[u8] {
        self.gb.wram.bytes()
    }

    /// Child Game Boy high RAM bytes (127 bytes).
    #[must_use]
    pub fn hram(&self) -> &[u8] {
        self.gb.hram.bytes()
    }

    /// Child Game Boy video RAM bytes (8 KiB).
    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.gb.vram.bytes()
    }

    /// Child Game Boy OAM bytes (160 bytes).
    #[must_use]
    pub fn oam(&self) -> &[u8] {
        self.gb.oam.bytes()
    }

    /// Child Game Boy cartridge interface for durable save codecs.
    #[must_use]
    pub const fn cart(&self) -> &GbCart {
        &self.gb.cart
    }

    /// Seed mapper-specific durable cartridge storage at the initial cold cut.
    ///
    /// # Errors
    /// Rejects non-initial cuts, running devices, or malformed durable payloads.
    pub fn import_durable(
        &mut self,
        bytes: &[u8],
        host_epoch: Option<u64>,
    ) -> Result<DurableImport, CartError> {
        if self.gb_at != 0 || self.master_at != 0 || self.running {
            return Err(CartError::InvalidImportCut);
        }
        self.gb.cart.import_durable(bytes, host_epoch)
    }

    /// Advance the child cartridge RTC by a normalized offline delta at the initial cold cut.
    ///
    /// # Errors
    /// Rejects non-initial cuts, running devices, or cartridges without an RTC.
    pub fn advance_rtc_offline(&mut self, elapsed_seconds: u64) -> Result<(), CartError> {
        if self.gb_at != 0 || self.master_at != 0 || self.running {
            return Err(CartError::InvalidRtcCut);
        }
        if !self.gb.cart.config().mapper.has_rtc_clock() {
            return Err(CartError::NoRtc);
        }
        self.gb.cart.advance_rtc_offline(elapsed_seconds);
        Ok(())
    }

    /// Forward confirmation from the durable save writer for the exact snapshot generation.
    pub fn confirm_saved(&mut self, generation: u64) -> bool {
        self.gb.cart.confirm_saved(generation)
    }

    /// Optional child Game Boy cartridge RAM bytes (durable or volatile).
    #[must_use]
    pub fn cart_ram(&self) -> Option<&[u8]> {
        self.gb.cart.ram_block().map(MemBlock::bytes)
    }

    /// SHA-256 digest of the mounted child Game Boy cartridge ROM.
    #[must_use]
    pub const fn gb_rom_sha256(&self) -> [u8; 32] {
        self.gb.medium.hash
    }

    /// Normalized byte length of the mounted child Game Boy cartridge ROM.
    #[must_use]
    pub const fn gb_rom_len(&self) -> u64 {
        self.gb.medium.len
    }

    /// Physical cartridge RAM capacity in bytes for the mounted GB game.
    #[must_use]
    pub const fn gb_cart_ram_len(&self) -> usize {
        self.config.gb.cart.ram_bytes
    }

    /// Whether the mounted GB cartridge's RAM is battery-backed.
    #[must_use]
    pub const fn gb_cart_battery(&self) -> bool {
        self.config.gb.cart.battery
    }

    /// Fingerprint for an owning composition, binding ROM, firmware, profile and clock.
    #[must_use]
    pub fn identity(&self) -> [u8; 16] {
        let clock = match self.config.clock {
            SgbClock::Sgb1 => 0,
            SgbClock::Sgb2Ntsc => 1,
            SgbClock::Sgb2Pal => 2,
        };
        self.gb.fingerprint(b"topemu/gb/sgb/v1", &[clock])
    }

    /// Bind an isolated device for positional snapshots or rollback slots.
    /// After advancing `sys`, set the wrapper cut to `sys.cut()` before saving.
    ///
    /// # Errors
    /// Rejects a memory block layout that cannot be represented.
    pub fn into_synced(self, instance: NonZeroU64) -> Result<Synced<Self>, StateError> {
        let identity = self.identity();
        let cut = self.cut();
        let mut synced = Synced::new(
            self,
            instance,
            &MachineIdentity {
                fingerprint: identity,
                behaviour_epoch: super::state::BEHAVIOUR_EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity: 0,
            },
        )?;
        synced.set_cut(cut);
        Ok(synced)
    }

    /// The current exclusive cut on the SNES master grid.
    #[must_use]
    pub const fn cut(&self) -> Time {
        Time::snes_master(self.master_at)
    }

    /// The corresponding exclusive cut on the internal GB reference grid.
    #[must_use]
    pub const fn gb_cut(&self) -> Time {
        Time::gb(self.gb_at)
    }

    /// Exact time of the next GB reference edge, even if tied with the cut.
    #[must_use]
    pub fn next_edge(&self) -> Option<SgbStamp> {
        self.running.then(|| SgbStamp {
            subticks: self.master_stamp().subticks + self.delay(),
        })
    }

    /// Physical raster position of the next PPU dot.
    #[must_use]
    pub const fn raster(&self) -> Option<(u8, u16)> {
        if self.running && self.gb.ppu.lcd_enabled() {
            Some((self.gb.ppu.line, self.gb.ppu.dot))
        } else {
            None
        }
    }

    /// Scanline number and the already emitted shade prefix. Across a cut
    /// at `HSync` this can still contain the full preceding row.
    #[must_use]
    pub fn partial_row(&self) -> (u8, &[u8]) {
        (
            self.pins.line,
            &self.pins.row[..usize::from(self.pins.pixels)],
        )
    }

    /// Read the current P14/P15 and ICD2 sense lines, including multiplayer ID.
    #[must_use]
    pub const fn joyp(&self) -> u8 {
        0xc0 | self.gb.joypad.select | self.gb.joypad.last_sensed
    }

    /// Current native audio level for initializing a restored host mixer.
    #[must_use]
    pub fn audio(&self) -> Option<PsgStems> {
        self.running.then(|| self.gb.apu.current_stems([0; 2]))
    }

    /// ICD2 `$6002.0` packet-ready latch.
    #[must_use]
    pub const fn packet_ready(&self) -> bool {
        self.pins.receiver.ready
    }

    /// Read one byte of the packet latch (`$7000–$700F`). Index zero acknowledges it.
    pub fn read_packet_byte(&mut self, index: u8) -> u8 {
        let index = index & 15;
        if index == 0 {
            self.pins.receiver.ready = false;
        }
        self.pins.receiver.bytes[usize::from(index)]
    }

    /// Apply ICD2 `$6003` at the current cut. Divider changes retain phase.
    /// Releasing reset restarts the GB at its firmware entry point on this edge.
    pub fn write_control(&mut self, value: u8, sink: &mut impl SgbSink) {
        let was_running = self.running;
        self.running = value & 0x80 != 0;
        self.divider = value & 3;
        self.pins.player_mask = match (value >> 4) & 3 {
            0 => 0,
            1 => 1,
            _ => 3,
        };
        self.pins.player &= self.pins.player_mask;
        if self.running && !was_running {
            self.gb.reset_board_at(self.gb_at);
            self.gb.ppu.emit_pending_blank_span(self.gb_at, &mut ());
            self.pins.player = 0;
            self.pins.receiver = PacketReceiver::ZERO;
            self.pins.clear_row(0);
            self.phase = self.config.clock.grid().0;
            sink.signal(self.master_stamp(), SgbSignal::Audio(self.audio()));
        } else if !self.running && was_running {
            self.phase = 0;
            self.joyp_pending = false;
            self.pins.clear_row(0);
            sink.signal(self.master_stamp(), SgbSignal::LcdEnable(false));
            sink.signal(self.master_stamp(), SgbSignal::Audio(None));
        }
        self.refresh_joyp();
    }

    /// Write active-low controller bits at the current cut. The port index
    /// is the low two bits, with zero corresponding to `$6004`.
    pub fn write_pad(&mut self, port: u8, active_low: u8) {
        self.pins.pads[usize::from(port & 3)] = active_low;
        self.refresh_joyp();
    }

    fn refresh_joyp(&mut self) {
        let (pressed, sense) = self.pins.sense(self.gb.joypad.select);
        self.joyp_pending |= self.running && sense != self.gb.joypad.last_sensed;
        self.gb.drive_joyp(pressed, sense);
    }

    fn master_stamp(&self) -> SgbStamp {
        SgbStamp {
            subticks: u128::from(self.master_at)
                * u128::from(self.config.clock.subticks_per_master()),
        }
    }

    fn delay(&self) -> u128 {
        u128::from(self.config.clock.grid().0 - self.phase) * self.divisor()
    }

    fn divisor(&self) -> u128 {
        u128::from(DIVIDERS[usize::from(self.divider)])
    }

    /// Run all GB reference edges strictly before an exclusive SNES master target.
    ///
    /// # Errors
    /// Rejects foreign domains, backward cuts, and the terminal horizon before
    /// changing state or emitting signals.
    pub fn advance_to(&mut self, target: Time, sink: &mut impl SgbSink) -> Result<(), StateError> {
        if target.domain != DomainId::SnesMaster
            || target.edge < self.master_at
            || target.edge == u64::MAX
        {
            return Err(StateError::InvalidScalar);
        }
        if self.running {
            let (limit, scale) = self.config.clock.grid();
            let elapsed = u128::from(target.edge - self.master_at) * u128::from(scale);
            let delay = self.delay();
            let divisor = self.divisor();
            let period = u128::from(limit) * divisor;
            let count = elapsed.saturating_sub(delay).div_ceil(period);
            let count = u64::try_from(count).map_err(|_| StateError::InvalidScalar)?;
            let end = self
                .gb_at
                .checked_add(count)
                .filter(|&t| t < GbTimebase::HORIZON)
                .ok_or(StateError::InvalidScalar)?;
            let pending = (delay + u128::from(count) * period - elapsed) / divisor;
            let pending = u64::try_from(pending).map_err(|_| StateError::InvalidScalar)?;
            if count != 0 {
                let mut output = MappedOutput {
                    pins: &mut self.pins,
                    sink,
                    origin: u128::from(self.master_at) * u128::from(scale) + delay,
                    first: self.gb_at,
                    period,
                    lcd: self.gb.ppu.lcd_enabled(),
                    audio: self.gb.apu.current_stems([0; 2]),
                };
                let mut play = Play;
                let mut exec = Execution::new_reference(&mut play, Time::gb(end), &TABLE);
                let joyp_pending = core::mem::take(&mut self.joyp_pending);
                self.gb
                    .advance_with(&mut exec, self.gb_at, false, joyp_pending, &mut output);
            }
            self.gb_at = end;
            self.phase = limit - pending;
        }
        self.master_at = target.edge;
        Ok(())
    }
}

struct MappedOutput<'a, S> {
    pins: &'a mut Pins,
    sink: &'a mut S,
    origin: u128,
    first: u64,
    period: u128,
    lcd: bool,
    audio: PsgStems,
}

impl<S: SgbSink> MappedOutput<'_, S> {
    fn emit(&mut self, at: u64, signal: SgbSignal) {
        let stamp = SgbStamp {
            subticks: self.origin + u128::from(at - self.first) * self.period,
        };
        self.sink.signal(stamp, signal);
    }
}

impl<S: SgbSink> FrameSink for MappedOutput<'_, S> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        if !self.lcd {
            return;
        }
        for (index, code) in codes.iter().enumerate() {
            let x = self.pins.pixels;
            if usize::from(x) >= LCD_WIDTH {
                return;
            }
            let shade = code.0.to_le_bytes()[0] & 3;
            self.pins.row[usize::from(x)] = shade;
            self.pins.pixels += 1;
            let at = span.start + span.period * u64::try_from(index).unwrap_or(0);
            self.emit(
                at,
                SgbSignal::Pixel {
                    line: self.pins.line,
                    x,
                    shade,
                    blanked: code.0 & PixelCode::SOURCE_BLANK != 0,
                },
            );
        }
    }
}

impl<S: SgbSink> GbOutput for MappedOutput<'_, S> {
    const EMBEDDED: bool = true;

    fn joyp(&mut self, at: u64, old: u8, select: u8) -> Option<(u8, u8)> {
        if old & 0x20 == 0 && select & 0x20 != 0 {
            self.pins.player = (self.pins.player + 1) & self.pins.player_mask;
        }
        let (pressed, sense) = self.pins.sense(select);
        self.emit(at, SgbSignal::Joyp { select, sense });
        if let Some(packet) = self.pins.receiver.pulse(select) {
            self.emit(at, SgbSignal::Packet(packet));
        }
        Some((pressed, sense))
    }

    fn raster_start(&mut self, at: u64, line: u8) {
        match line {
            0 => self.emit(at, SgbSignal::VSync),
            1..=144 => {
                self.emit(
                    at,
                    SgbSignal::RowLatch {
                        line: self.pins.line,
                        pixels: self.pins.pixels,
                    },
                );
                self.emit(at, SgbSignal::HSync { line });
            }
            _ => {}
        }
        self.pins.clear_row(line);
    }

    fn lcd_enable(&mut self, at: u64, enabled: bool) {
        self.lcd = enabled;
        self.pins.clear_row(0);
        self.emit(at, SgbSignal::LcdEnable(enabled));
    }

    fn stems(&mut self, at: u64, stems: PsgStems) {
        if stems != self.audio {
            self.audio = stems;
            self.emit(at, SgbSignal::Audio(Some(stems)));
        }
    }
}

impl Stateful for SgbCoreDevice {
    type Scalars = SgbScalars;
    type Config = SgbConfig;
    const CHUNK: [u8; 4] = *b"GBSG";
    const VERSION: u16 = 1;

    fn config(&self) -> &SgbConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut SgbScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &SgbScalars) {
        self.gb.load_scalars(&src.gb);
        self.gb_at = src.gb_at;
        self.master_at = src.master_at;
        self.phase = src.phase;
        self.divider = src.divider;
        self.running = src.running;
        self.pins = src.pins;
        self.joyp_pending = src.joyp_pending;
    }

    fn validate(s: &SgbScalars, config: &SgbConfig) -> Result<(), StateError> {
        Machine::validate_components(&s.gb, &config.gb, true)?;
        Machine::validate_timing(&s.gb, &config.gb, Time::gb(s.gb_at))?;
        if s.master_at == u64::MAX
            || s.divider > 3
            || s.phase > config.clock.grid().0
            || !s.pins.valid()
            || !s.running && (s.phase != 0 || s.joyp_pending)
            || (!s.running || !s.gb.ppu.lcd_enabled()) && s.pins.pixels != 0
        {
            return Err(StateError::InvalidScalar);
        }
        let (pressed, sense) = s.pins.sense(s.gb.joypad.select);
        if s.gb.joypad.pressed != pressed
            || s.gb.joypad.last_sensed != sense
            || s.gb.joypad.settling_ticks != 0
            || s.gb.board.events[0].at.is_some()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &SgbScalars, config: &SgbConfig, cut: Time) -> Result<(), StateError> {
        if cut != Time::snes_master(s.master_at) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, config)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        self.gb.blocks(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        self.gb.blocks_mut(f);
    }
}

impl SgbCoreDevice {
    /// Current scalars for a composition cut or a snapshot scratch seed.
    #[must_use]
    pub fn scalars(&self) -> SgbScalars {
        SgbScalars {
            gb: self.gb.scalars(),
            gb_at: self.gb_at,
            master_at: self.master_at,
            phase: self.phase,
            divider: self.divider,
            running: self.running,
            pins: self.pins,
            joyp_pending: self.joyp_pending,
        }
    }
}

impl System<Gb> {
    /// Synthetic SGB-profile reference on the standalone clock and A/V path.
    /// The provided boot stub must be project-authored test code.
    ///
    /// # Errors
    /// Rejects an invalid test stub or cartridge.
    pub fn gb_sgb_test_reference(
        clock: SgbClock,
        seed: u64,
        stub: Box<[u8]>,
        rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError> {
        let profile = clock.profile();
        let boot =
            BootRom::resolve(profile, BootSource::TestStub(stub)).map_err(GbPowerOnError::Boot)?;
        let cart = GbCart::new(rom, None, CART_RAM_ID).map_err(GbPowerOnError::Cart)?;
        Self::gb_mount(profile, seed, boot, cart, instance)
    }
}
