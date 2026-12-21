// SPDX-License-Identifier: MPL-2.0
//! Super Nintendo Entertainment System / Super Famicom — board rows, regions, controller ports, peripherals, expansion port, and reset semantics (`5A22`, `5C77`, `5C78`, `S-CPUN`, `F411`/`F413`).
//!
//! # Used in
//!
//! Retail Super Famicom (`SHVC-001`, `SHVC-101`), North American Super NES
//! (`SNS-001`, `SNS-101`), and PAL Super NES (`SNSP-001A`) motherboards:
//!
//! - Discrete 3-chip NTSC boards (`SHVC-CPU-01` with plug-on `SHVC-SOUND`
//!   daughterboard; `SNS-CPU-GPM-01`/`-02`, `SNS-CPU-APU-01`,
//!   `SNS-CPU-RGB-01`/`-02` with on-board audio), carrying `S-CPU` (`5A22`),
//!   `S-PPU1` (`5C77`), and `S-PPU2` (`5C78`) \[1]\[2]\[6]\[8].
//! - Discrete 3-chip PAL boards (`SNSP-CPU-01`, `SNSP-CPU-02`), carrying
//!   `5A22-02`, `5C77-01`, `5C78-03`, a `17.734475 MHz` reference crystal with
//!   `6/5` master clock synthesis (`21.281370 MHz`), and `F413` lockout \[6]\[8].
//! - Consolidated single-chip boards (`SNS-CPU-1CHIP-01`/`-02`/`-03` NTSC,
//!   `SNSP-CPU-1CHIP-01`/`-02` PAL, and cost-reduced NTSC-only `SNN-CPU-01`
//!   in `SNS-101` / `SHVC-101` Jr.), integrating CPU/PPU1/PPU2 into `S-CPUN`
//!   (reporting `2/1/3`) and audio into `S-APU` \[6]\[8]. `SNN-CPU-01` omits
//!   the 28-pin underside expansion port \[6]\[8].
//!
//! # Overview
//!
//! The console runs two asynchronous clock domains (epic #651 D3) \[9]:
//!
//! - **Main (S-CPU / S-PPU) master clock:** crystal-derived at
//!   `945/44 MHz` (`21,477,272 8/11 Hz`, six times the NTSC colour subcarrier;
//!   Mesen2 truncates to `21,477,270 Hz`) on NTSC boards, and exact
//!   `21,281,370 Hz` (`17,734,475 Hz × 6/5 = 4.8 × f_sc`) on PAL boards
//!   \[1]\[2]\[6].
//! - **APU (S-SMP / S-DSP) clock:** an independent ceramic resonator (`X2`)
//!   nominally rated at `24,576,000 Hz` (`÷24` → `1,024,000 Hz` S-SMP clock,
//!   `÷768` → `32,000 Hz` S-DSP sample rate; Mesen2 baseline) \[1]\[6]. Warmed
//!   retail ceramic resonators frequently drift higher, clustering near
//!   `24,606,720 Hz` (`÷24` → `1,025,280 Hz` S-SMP, `÷768` → `32,040 Hz`
//!   S-DSP; ares and bsnes v115 baseline) \[2]\[3]\[6]. Per D4, the APU clock
//!   is a fixed property of each named board row — hardware configuration, not
//!   an enhancement or free-form slider \[9].
//!
//! Hardware revisions are chosen exclusively from the named, evidenced board
//! rows below (D4); arbitrary `CPU × PPU1 × PPU2 × region × APU clock`
//! matrices are disallowed \[9]. `NTSC-J` and `NTSC-U` share identical
//! silicon, timing, `$213F.4 = 0`, and `F411`/`D411` CIC and are carried as
//! region metadata only \[6]\[9].
//!
//! ```text
//! Board row              Default  CPU/PPU1/PPU2  Region  Master clock (Hz)      APU clock (Hz)  Exp.  Representative PCBs
//! ntsc-3chip-213         yes      2 / 1 / 3      NTSC    21,477,272 8/11 (*1)   24,576,000      yes   late SHVC-CPU-01, GPM-02, APU-01, RGB-01/02
//! ntsc-3chip-213-32040   no       2 / 1 / 3      NTSC    21,477,272 8/11 (*1)   24,606,720      yes   same 3-chip PCBs (warm ceramic-resonator profile)
//! ntsc-shvc-111          no       1 / 1 / 1      NTSC    21,477,272 8/11 (*1)   24,576,000      yes   early SHVC-CPU-01 + SHVC-SOUND (rev-1 5A22 errata)
//! ntsc-shvc-211          no       2 / 1 / 1      NTSC    21,477,272 8/11 (*1)   24,576,000      yes   transitional SHVC-CPU-01 + SHVC-SOUND
//! ntsc-3chip-212         no       2 / 1 / 2      NTSC    21,477,272 8/11 (*1)   24,576,000      yes   transitional SHVC-CPU-01, early SNS-CPU-GPM-01
//! ntsc-1chip-213         no       2 / 1 / 3 *    NTSC    21,477,272 8/11 (*1)   24,576,000      yes   SNS-CPU-1CHIP-01/02/03 (S-CPUN + S-APU)
//! ntsc-jr-213            no       2 / 1 / 3 *    NTSC    21,477,272 8/11 (*1)   24,576,000      no    SNN-CPU-01 (SNS-101 / SHVC-101 Jr.)
//! pal-3chip-213          no       2 / 1 / 3      PAL     21,281,370             24,576,000      yes   SNSP-CPU-01, SNSP-CPU-02
//! pal-3chip-213-32040    no       2 / 1 / 3      PAL     21,281,370             24,606,720      yes   same PAL 3-chip PCBs (warm ceramic-resonator profile)
//! pal-1chip-213          no       2 / 1 / 3 *    PAL     21,281,370             24,576,000      yes   SNSP-CPU-1CHIP-01/02 (S-CPUN + S-APU)
//! ```
//!
//! `(*1)` Exact NTSC crystal formula `945,000,000 / 44 Hz` (`consensus` across
//! hardware schematics, ares \[2], and bsnes v115 \[3]; Mesen2 \[1] rounds to
//! integer `21,477,270 Hz`, see U-1585). `*` denotes `S-CPUN` 1CHIP PPU
//! behaviour (reporting `2/1/3` in `$4210`/`$213E`/`$213F`; PPU-level
//! 1CHIP quirks are owned by S-SNES-PPU #808).
//!
//! # Register / port map
//!
//! System-facing registers in banks `$00–$3F` and `$80–$BF` (access speed in
//! master clocks: Fast = 6, Slow = 8, `XSlow` = 12) \[1]\[2]\[5]\[6]:
//!
//! ```text
//! Address       Name       R/W  Speed  Fields relevant to system / region / ports
//! $2137         SLHV       R    6      Software latch of H/V counters when $4201.7 = 1; returns CPU open bus
//! $213C         OPHCT      R    6      Latched 9-bit H dot counter (low byte then bit 0; b7..1 = PPU2 open bus)
//! $213D         OPVCT      R    6      Latched 9-bit V scanline counter (low byte then bit 0; b7..1 = PPU2 open bus)
//! $213E         STAT77     R    6      b7 TimeOver, b6 RangeOver, b5 0, b4 PPU1 open bus, b3..0 PPU1 rev (1)
//! $213F         STAT78     R    6      b7 Field, b6 ExtLatch flag, b5 PPU2 open bus, b4 Region (0=NTSC, 1=PAL),
//!                                      b3..0 PPU2 rev (1..3); read resets OPHCT/OPVCT byte toggles and clears b6
//! $2180–$2183   WM*        R/W  6      Indirect WRAM data/address port (address preserved/undefined across reset)
//! $2188–$219F   BS-X B-bus R/W  6      Claimed by Satellaview base unit over the 28-pin expansion port (note 11)
//! $4016         JOYSER0    R/W  12     W: b0 CPU OUT0 strobe (both ports), b7..1 ignored.
//!                                      R: b7..2 CPU open bus, b1 Port 1 D1, b0 Port 1 D0; clocks Port 1 /CLK
//! $4017         JOYSER1    R    12     W: ignored.
//!                                      R: b7..5 CPU open bus, b4..2 always 1 ($1C), b1 Port 2 D1, b0 Port 2 D0;
//!                                      clocks Port 2 /CLK
//! $4200         NMITIMEN   W    6      b7 NMI en, b5 V-IRQ en, b4 H-IRQ en, b0 Auto-joypad read enable
//! $4201         WRIO       W    6      b7 Port 2 Pin 6 (IOBit) & PPU2 /EXTLATCH arm, b6 Port 1 Pin 6 (IOBit),
//!                                      b5..0 general open-drain I/O outputs; 1->0 on b7 latches H/V counters
//! $420B–$420C   MDMA/HDMA  W    6      General DMA / HDMA channel enable masks (cleared to $00 on reset)
//! $420D         MEMSEL     W    6      b0 FastROM enable (0 = 8 master clocks, 1 = 6 master clocks in $80-$FF)
//! $4210         RDNMI      R    6      b7 NMI flag, b6..4 CPU open bus, b3..0 5A22 CPU rev (1 or 2)
//! $4212         HVBJOY     R    6      b7 VBlank, b6 HBlank, b5..1 CPU open bus, b0 Auto-joypad busy
//! $4213         RDIO       R    6      Reads 8-bit programmable I/O port (b7 Port 2 IOBit, b6 Port 1 IOBit)
//! $4218–$4219   JOY1L/H    R    6      Auto-read 16-bit shift register for Port 1 D0 (LSB at $4218, MSB at $4219)
//! $421A–$421B   JOY2L/H    R    6      Auto-read 16-bit shift register for Port 2 D0
//! $421C–$421D   JOY3L/H    R    6      Auto-read 16-bit shift register for Port 1 D1
//! $421E–$421F   JOY4L/H    R    6      Auto-read 16-bit shift register for Port 2 D1
//! $4300–$437F   DMA/HDMA   R/W  6      8 DMA channel parameter blocks ($FF at power-on; preserved on reset, note 12)
//! ```
//!
//! Controller port 7-pin connector (identical socket for Port 1 and Port 2;
//! facing console front socket, rectangular end at pin 1, D-shaped end at
//! pin 7) \[5]\[6]:
//!
//! ```text
//! Pin  Signal   Direction         Polarity / Notes
//! 1    +5V      Console -> Dev    Power rail (stays live across soft Reset button)
//! 2    /CLK     Console -> Dev    Active-low shift clock (Port 1: $4016 read; Port 2: $4017 read; or auto-read)
//! 3    OUT0     Console -> Dev    Active-high latch/strobe (shared across Ports 1 & 2: cpu_latch | auto_latch)
//! 4    /D0      Dev -> Console    Active-low serial data 0 (pulled high inside console -> reads 0 when disconnected)
//! 5    /D1      Dev -> Console    Active-low serial data 1 (pulled high inside console -> reads 0 when disconnected)
//! 6    IOBIT    Bidirectional     Open-drain I/O: Port 1 -> $4201/$4213 b6; Port 2 -> $4201/$4213 b7 & PPU2 /EXTLATCH
//! 7    GND      Common            Ground
//! ```
//!
//! Underside 28-pin expansion port (absent on `SNN-CPU-01`; facing console
//! underside socket) \[5]\[6]:
//!
//! ```text
//! Pins     Signal        Role for Satellaview (BS-X) and expansion devices
//! 1–8      PA0–PA7       8-bit B-Bus address ($2100–$21FF decode in banks $00–$3F, $80–$BF)
//! 9–10     /PAWR, /PARD  Active-low B-Bus write and read strobes
//! 11–18    D0–D7         8-bit bidirectional CPU data bus
//! 19       /RESET        Active-low system reset (driven by console reset circuit)
//! 20, 23   VCC, GND      +5 V supply and ground
//! 21, 22   SMPCK, DOTCK  APU clock (~8.192 MHz from S-DSP) and PPU2 dot clock (~5.37 MHz)
//! 24       EXPAND        Presence-detect line (pulled up inside console; routed to cartridge pin 24)
//! 25       MONO-OUT      Console mono audio output
//! 26       /IRQ          Active-low interrupt request routed to 5A22 CPU
//! 27, 28   SL-IN, SR-IN  Analogue stereo Left/Right audio inputs mixed into console output (BS-X Soundlink)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Named board rows and clock domains.** Retail SNES/SFC boards pair
//!    specific silicon revisions rather than arbitrary tuples (`consensus`
//!    \[2]\[6]\[8], binding decision D4 \[9]). Validated combinations are
//!    `1/1/1`, `2/1/1`, `2/1/2`, and `2/1/3` on NTSC, and `2/1/3` on PAL;
//!    `S-PPU1` was never revised past version `1`, and combinations such as
//!    `1/1/2`, `1/1/3`, or PAL `SNN-CPU-01` did not ship at retail (`consensus`
//!    \[6]\[8]). The named default is `ntsc-3chip-213` (CPU rev 2, PPU1 rev 1,
//!    PPU2 rev 3, NTSC, `24,576,000 Hz` nominal APU clock, expansion port
//!    present), matching the revision numbers hard-coded in Mesen2
//!    (`InternalRegisters.cpp:208`, `SnesPpu.cpp:1845,1863`, `Spc.h:29`) \[1].
//!    CPU rev 1 (`ntsc-shvc-111`) carries documented `5A22-01` timing and
//!    errata differences (DRAM refresh starting at `H = 530` vs `538 - (clock
//!    & 7)`, inverted HDMA-init offset polarity, and the simultaneous
//!    DMA+HDMA completion lockup; detailed in S-SNES-CPU #778; `consensus`
//!    \[2]\[6]). `S-CPUN` rows (`ntsc-1chip-213`, `ntsc-jr-213`,
//!    `pal-1chip-213`) report `2/1/3` in `$4210`/`$213E`/`$213F` but carry
//!    1CHIP PPU timing/DAC differences owned by S-SNES-PPU #808 \[6]\[8].
//!    *Divergence on clocks:* Mesen2 uses integer `21,477,270 Hz` NTSC master
//!    clock and `24,576,000 Hz` (`32,000 Hz × 768`) APU clock by default
//!    (`SnesConsole.cpp:181`, `Spc.h:29`, `SettingTypes.h:594`) \[1], whereas
//!    ares (`ares.hpp:67`, `system.hpp:39-40`, `system.cpp:74-81`) \[2] and
//!    bsnes v115 \[3] use exact rational `945/44 MHz` (`21,477,272 8/11 Hz`)
//!    NTSC master clock and `24,606,720 Hz` (`32,040 Hz × 768`) warm ceramic
//!    resonator APU clock. `TopEmu` models the exact rational master clock on
//!    NTSC (`945/44 MHz`) and PAL (`21,281,370 Hz`, exact `17,734,475 × 6/5`,
//!    `consensus` \[1]\[2]\[3]\[6]), assigns `24,576,000 Hz` to the default
//!    nominal rows (`ntsc-3chip-213`, `pal-3chip-213`), and provides explicit
//!    evidenced warm-resonator rows (`ntsc-3chip-213-32040`,
//!    `pal-3chip-213-32040`) at `24,606,720 Hz` so the APU rate remains a
//!    board-row property (D4) \[9] (see U-1585). `NTSC-J` and `NTSC-U` are
//!    non-timing region metadata carried alongside the board row (D4) \[9].
//!
//! 2. **Region observability and CIC lockout.** Software distinguishes NTSC
//!    from PAL in three observable ways:
//!    - **`$213F` (`STAT78`) bit 4:** reads `0` on NTSC boards and `1` on PAL
//!      boards (`official` / `consensus` \[1]\[2]\[5]\[6]).
//!    - **Field and scanline timing:** NTSC has `262` scanlines per
//!      non-interlace field (`263` on even field `$213F.7 = 0` and `262` on
//!      odd field `$213F.7 = 1` in interlace); scanlines are `1364` master
//!      clocks (`340` dots: dots `323` and `327` are `6` master clocks instead
//!      of `4`), except non-interlace odd-field (`$213F.7 = 1`) scanline `240`
//!      is `1360` master clocks (dots `323` and `327` become `4` clocks,
//!      yielding `60.09881... Hz` mean non-interlace field rate) (`hw-measured`
//!      / `consensus` \[1]\[2]\[3]\[6]). PAL has `312` scanlines per
//!      non-interlace field (`313` even / `312` odd in interlace, `50.00698...
//!      Hz` mean non-interlace rate) (`consensus` \[1]\[2]\[3]\[6]).
//!      *Divergence:* ares (`ppu/counter/inline.hpp:39-40`) \[2] and bsnes
//!      v115 \[3] restrict the `1360`-clock short scanline `240` to NTSC
//!      non-interlace odd fields and add a `1368`-clock long scanline `311` on
//!      PAL interlace odd fields; Mesen2 (`SnesPpu.cpp:414`) \[1] omits the
//!      region check on scanline `240` (shortening PAL odd non-interlace line
//!      `240` too) and omits the PAL `1368`-clock line. Hardware and
//!      ares/bsnes confirm PAL non-interlace has no short scanline `240`; the
//!      PAL interlace `1368`-clock dot layout remains unconfirmed on silicon
//!      (see U-1586).
//!    - **CPU-to-APU clock ratio:** the lower PAL master clock (`21.28137 MHz`
//!      vs `21.47727 MHz`) shifts the ratio against the region-independent
//!      `24.576`/`24.60672 MHz` APU clock (`consensus` \[1]\[2]\[6]).
//!    - **CIC lockout (D11):** Milestone 1 admits a **matched-CIC profile**
//!      (`F411`/`D411` on NTSC rows, `F413`/`D413` on PAL rows) and explicitly
//!      defers 4-bit CIC microcontroller emulation \[9]. On real hardware, the
//!      console lock chip (`F411`/`F411A`/`F411B` NTSC or `F413`/`F413A`/
//!      `F413B` PAL, clocked at `3.072 MHz`) continuously exchanges a seeded
//!      polynomial bitstream with the cartridge key (`D411`/`D413` or
//!      coprocessor-hosted `F411`/`F413`) over cartridge pins `24/25/55/56`
//!      (`hw-measured` / `official` \[5]\[6]). If the key is absent or
//!      mismatched (e.g. a `D413` PAL cartridge in an `F411` NTSC console),
//!      the lock chip asserts and **holds `/RESET` continuously low** rather
//!      than pulsing at ~1 Hz as on the NES 10NES: the power LED remains solid
//!      on while CPU, PPU1/2, S-SMP, and S-DSP remain permanently held in
//!      reset, producing a blank screen, no audio, and zero guest execution
//!      (`hw-measured` \[5]\[6]; see U-1587). Software region checks (which
//!      read `$213F.4` or time `VBlank` against the APU) are guest code and run
//!      normally under a matched-CIC profile when the board region differs from
//!      the software's target region.
//!
//! 3. **Controller port wiring, disconnected/unused pins, and `WRIO`/`RDIO`.**
//!    Both front controller ports use identical 7-pin connectors whose data
//!    lines `/D0` (pin 4) and `/D1` (pin 5) are active-low with internal
//!    pull-up resistors inside the console (`official` / `consensus`
//!    \[1]\[2]\[5]\[6]). The 5A22 inverts these inputs so a low voltage
//!    (`0 V`) reads as `1` and a floating/disconnected pin pulled to `+5 V`
//!    reads as **`0`** (`consensus` \[1]\[2]\[5]\[6]):
//!    - Reading **`$4016`** returns `(cpu_mdr & 0xFC) | (p1_d1 << 1) | p1_d0`:
//!      bits `7..2` are CPU open bus, bits `1..0` are Port 1 `D1`/`D0` (`0`
//!      when disconnected or unused, e.g. `D1` on a standard pad) (`consensus`
//!      \[1] `SnesControlManager.cpp:114`, \[2] `cpu/io.cpp:16-18`).
//!    - Reading **`$4017`** returns `(cpu_mdr & 0xE0) | 0x1C | (p2_d1 << 1) |
//!      p2_d0`: bits `7..5` are CPU open bus, bits `4..2` (`$1C`) always read
//!      **`1`** because those 5A22 input pins are tied to `GND` on the
//!      motherboard (inverted to `1`), and bits `1..0` are Port 2 `D1`/`D0`
//!      (`0` when disconnected or unused) (`consensus` \[1]
//!      `SnesControlManager.cpp:114-122`, \[2] `cpu/io.cpp:20-23`, \[5]\[6]).
//!    - Writing **`$4016`** updates the CPU latch register from bit `0` only;
//!      bits `7..1` are ignored on SNES (`consensus` \[1]\[2]\[6]). Writing
//!      **`$4017`** is ignored (`consensus` \[1]\[2]\[6]).
//!    - **`$4201` (`WRIO`) and `$4213` (`RDIO`):** 8-bit open-drain
//!      programmable I/O port powering on to `$FF`. Bit `6` drives/senses Port
//!      1 pin 6 (`IOBit`); bit `7` drives/senses Port 2 pin 6 (`IOBit`) AND
//!      connects directly to PPU2 `/EXTLATCH` (`consensus` \[1]\[2]\[5]\[6]).
//!      A `1 → 0` transition on `$4201.7` (whether driven by software writing
//!      `$4201` or pulled low externally by a Port 2 light gun while `$4201.7
//!      = 1`) latches the PPU H/V counters (`$213C`/`$213D`) and sets
//!      `$213F.6` (`consensus` \[1] `InternalRegisters.cpp:316-318`, \[2]
//!      `cpu/io.cpp:143-146`). Software reads of `$2137` (`SLHV`) latch H/V
//!      counters only while `$4201.7 = 1` (`consensus` \[1]
//!      `SnesPpu.cpp:1744-1748`, \[2] `ppu/io.cpp:96`). *Divergence on
//!      `$213F.6` and `$4213`:* when `$4201.7 = 0`, reading `$213F` does not
//!      clear the latch flag in either reference, but ares (`ppu/io.cpp:172-177`)
//!      forces `$213F.6` to read `1` whenever `$4201.7 = 0`, whereas Mesen2
//!      (`SnesPpu.cpp:1857-1867`) returns the stored latch boolean. Both
//!      Mesen2 (`InternalRegisters.cpp:245`) and ares (`cpu/io.cpp:41`) return
//!      the stored `$4201` latch on `$4213` rather than independently sampling
//!      external wired-AND pull-downs; follow Mesen2 provisionally and track
//!      hardware open-drain readback and `$213F.6` in U-1594.
//!
//! 4. **Serial protocol, latch/clock timing, and manual vs auto-read.**
//!    The latch line `OUT0` (Pin 3 on both ports) is the logical OR of the
//!    CPU's `$4016.0` bit and the 5A22 auto-joypad state machine's strobe:
//!    `OUT0 = cpu_latch | auto_joypad_latch` (`hw-measured` / `consensus`
//!    \[1] `SnesControlManager.cpp:128-151`, \[2] `cpu/io.cpp:123-137`,
//!    \[7]). Manual reads and writes to `$4016`/`$4017` occur in the `$4000–
//!    $41FF` `XSlow` zone at **12 master clocks** per access (`consensus` \[1]
//!    `SnesMemoryManager.cpp:105-107`, \[2]\[6]). A read of `$4016` pulses
//!    Port 1 `/CLK` low and samples `D1:D0`; a read of `$4017` pulses Port 2
//!    `/CLK` low and samples `D1:D0`. Standard shift-register peripherals
//!    continuously reload while `OUT0 = 1`, freeze on the `1 → 0` falling edge
//!    of `OUT0`, and advance to the next bit on each `/CLK` read pulse
//!    (`consensus` \[1] `BaseControlDevice.cpp:58-70`, \[2]\[5]\[6]).
//!
//!    **5A22 Auto-Joypad Read (`$4200.0 = 1`):**
//!    - Driven by the 5A22 internal `master ÷ 128` divider (`128` master
//!      clocks per half-step; `256` master clocks = `64` dots per serial bit)
//!      (`hw-measured` / `consensus` \[1] `InternalRegisters.cpp:54-140`, \[2]
//!      `cpu/timing.cpp:144-194`, \[7]).
//!    - Starts on the first `VBlank` scanline (`V = 225` in 224-line mode,
//!      `V = 240` in 239-line overscan mode) aligned to the first multiple of
//!      `256` master clocks at or after `H = 130` master clocks (dot `32.5`)
//!      (`hw-measured` \[7], `consensus` \[1]\[2]).
//!    - *Contract (Mesen2 baseline, matching undisbeliever hardware tests
//!      \[7]):* `OUT0` strobe asserts (`auto_joypad_latch = $4200.0`) at step
//!      `0`, which is **`128` master clocks before** `$4212.0` (`HVBJOY` busy)
//!      rises. At step `1` (`+128` clocks), if `$4200.0 = 0` auto-read aborts
//!      for the frame; if `$4200.0 = 1`, `$4212.0` rises to `1` and `JOY1..4`
//!      (`$4218–$421F`) clear to `$0000`. At step `2` (`+256` clocks),
//!      `auto_joypad_latch` drops to `0` (256-clock total strobe pulse,
//!      latching all controllers). Over steps `3..34` (`16` bit pairs × `256`
//!      clocks = `4096` clocks), each odd step clocks and samples Port 1 and
//!      Port 2, and the following even step shifts `JOY1..4` left by 1 and
//!      inserts Port 1 `D0` → `JOY1.0`, Port 2 `D0` → `JOY2.0`, Port 1 `D1` →
//!      `JOY3.0`, Port 2 `D1` → `JOY4.0` (so the first bit shifted out lands
//!      in bit `15` of `JOYx`). At step `34`, `$4212.0` clears to `0`, giving
//!      a busy duration of exactly **`4224` master clocks** (`33 × 128`)
//!      (`hw-measured` \[7], `single-source (Mesen2)` for the exact 256-clock
//!      early strobe lead \[1] `InternalRegisters.cpp:54-140`).
//!    - *Divergence:* ares (`cpu/timing.cpp:144-194`) \[2] asserts the
//!      auto-read strobe, clears `JOY1..4`, and sets `$4212.0 = 1` on the
//!      same step `0` (giving a `128`-clock strobe pulse instead of `256`
//!      clocks, while keeping total busy duration `33 × 128 = 4224` clocks)
//!      and notes that latching may need to occur one cycle earlier. Track
//!      exact rev-1 vs rev-2 edge alignment in U-1588.
//!    - **Manual / auto-read interactions:**
//!      - Toggling `$4200.0` during steps `0..1` (first `256` clocks) updates
//!        `auto_joypad_latch` immediately; clearing `$4200.0` at step `≥ 3`
//!        aborts auto-read for the rest of the frame (`single-source (Mesen2)`
//!        \[1] `InternalRegisters.cpp:107-140,287-297`; ares \[2]
//!        `cpu/io.cpp:131-139` matches the abort on step `≥ 2`).
//!      - Manually reading `$4016`/`$4017` while `$4212.0 = 1` inserts extra
//!        `/CLK` pulses on that port, shifting the bit stream captured by the
//!        ongoing auto-read (`consensus` \[1]\[2]\[7]).
//!      - Manually reading `$4218–$421F` while `$4212.0 = 1` returns the
//!        partially shifted-in register value (`consensus` \[1]\[2]\[7]).
//!      - Holding `$4016.0 = 1` across auto-read keeps `OUT0 = 1` (due to
//!        logical OR), preventing the falling-edge latch and causing auto-read
//!        to sample the strobe-high output on all 16 clocks (`consensus`
//!        \[1]\[2]\[7]).
//!
//! 5. **Standard pad (`SHVC-005` / `SNS-005`).** Contains a 16-bit
//!    parallel-in/serial-out shift register (two cascaded 4021-equivalent
//!    stages) wired to `D0` (pin 4); `D1` (pin 5) and `IOBIT` (pin 6) are
//!    unconnected (`official` / `consensus` \[1]\[2]\[5]\[6]).
//!    - **16-bit serial order** (first bit clocked → `JOYx` bit `15`; active
//!      `1` = pressed):
//!      `0: B`, `1: Y`, `2: Select`, `3: Start`, `4: Up`, `5: Down`,
//!      `6: Left`, `7: Right`, `8: A`, `9: X`, `10: L`, `11: R`,
//!      `12..15: 0, 0, 0, 0` (4-bit device ID `0x0`) (`official` / `consensus`
//!      \[1] `SnesController.cpp:58-72`, \[2] `gamepad.cpp:25-44`, \[4]\[5]\[6]).
//!    - **Strobe-high behaviour (`OUT0 = 1`):** continuously reloads the shift
//!      register, so every read returns the live state of button `B` (`bit 0`)
//!      (`consensus` \[1]\[2]\[5]\[6]).
//!    - **Bits 16+ (17th and subsequent reads):** the serial input of the
//!      shift register is tied to `GND` inside an authentic Nintendo pad, so
//!      all reads from index 16 onward return **`1`** (allowing games to
//!      distinguish a connected pad from an empty port, which reads `0`)
//!      (`hw-measured` / `consensus` \[1] `SnesController.cpp:99-100`, \[2]
//!      `gamepad.cpp:46-47`, \[5]\[6]). Some third-party pads tie serial-in
//!      high and return `0` after bit 15 (see U-1589).
//!    - **Opposite D-pad contacts (`Up+Down`, `Left+Right`):** the physical
//!      pivot rocker on a stock Nintendo pad prevents simultaneous opposite
//!      contacts, though worn pads or synthetic inputs can produce them.
//!      *Divergence:* Mesen2 (`SnesController.cpp:43-54`) \[1] clears both
//!      opposing bits in its default configuration (unless opposing-direction
//!      input is explicitly permitted) and passes raw bits through otherwise; ares (`gamepad.cpp:69-79`) \[2] keeps
//!      the newly pressed direction (last-held swap). Contract for `TopEmu`:
//!      follow Mesen2's default suppression of simultaneous opposites at the
//!      input policy boundary while allowing raw bit injection in synthetic
//!      test fixtures (see U-1589).
//!
//! 6. **Super Multitap in Port 2 (5-player Hudson Soft / Multiplayer 5).**
//!    Milestone 1 scope (D11) \[9]. Plugs into **Controller Port 2**
//!    (`$4017`), hosting four controller sub-ports (Players 2, 3, 4, 5
//!    alongside Player 1 in Port 1) (`official` / `consensus` \[1]\[2]\[4]\[5]\[6]).
//!    - **Sub-port multiplexing via `$4201.7` (`IOBit`):**
//!      - `$4201.7 = 1` (default): Port 2 `D0` (`$4017.0` → auto-read `JOY2`)
//!        routes sub-port 1 (Player 2); Port 2 `D1` (`$4017.1` → auto-read
//!        `JOY4`) routes sub-port 2 (Player 3).
//!      - `$4201.7 = 0`: Port 2 `D0` (`$4017.0`) routes sub-port 3 (Player 4);
//!        Port 2 `D1` (`$4017.1`) routes sub-port 4 (Player 5).
//!      - All four sub-ports receive the shared `OUT0` latch signal (`consensus`
//!        \[1] `ControllerHub.h:90-98`, \[2] `super-multitap.cpp:25-30`), while
//!        `/CLK` advances only the currently selected pair (`consensus` \[1]
//!        `Multitap.cpp:18-23`, \[2] `super-multitap.cpp:18-22`).
//!    - **Multitap presence detection (strobe-high ID):** while `OUT0 = 1`,
//!      reading `$4017` returns `D1 = 1, D0 = 0` (bits `1:0` = **`0b10` /
//!      `$02`**; full byte `(mdr & 0xE0) | 0x1E`) (`consensus` \[1]
//!      `Multitap.cpp:25-28`, \[2] `super-multitap.cpp:16`, \[5]\[6]).
//!      *Divergence:* Mesen2 (`Multitap.cpp:21-28`) \[1] reads the selected
//!      sub-ports before checking whether strobe is high to return `$02`,
//!      which clocks a sub-port device (e.g. cycling a Mouse's sensitivity)
//!      while strobe is high, whereas ares (`super-multitap.cpp:16`) \[2]
//!      returns `$02` immediately without clocking sub-ports. Track real MP5
//!      strobe-high gating and `D0` state in U-1590.
//!    - **Typical 5-player read sequence & PPU latch side effect:** with
//!      `$4201.7 = 1`, auto-joypad read captures Player 1 (`JOY1`), Player 2
//!      (`JOY2`), and Player 3 (`JOY4`). Once `$4212.0 = 0`, software clears
//!      `$4201.7 = 0` and manually clocks 16 reads from `$4017` to shift in
//!      Player 4 (`bit 0`) and Player 5 (`bit 1`), then restores `$4201.7 = 1`
//!      (`official` / `consensus` \[5]\[6]). Clearing `$4201.7` (`1 → 0`)
//!      unavoidably triggers a PPU2 H/V counter latch as a hardware side
//!      effect because `$4201.7` is physically shared with `/EXTLATCH`
//!      (`consensus` \[1] `InternalRegisters.cpp:316-318`, \[2]
//!      `cpu/io.cpp:144`).
//!    - **Empty sub-ports:** an empty sub-port returns `0` on all reads
//!      (including bit 16+), whereas a connected standard pad returns `1` on
//!      bit 16+ (`consensus` \[1]\[2]\[6]).
//!
//! 7. **SNES Mouse (`SNS-016` / `SHVC-016`).** May be plugged into either
//!    Port 1 or Port 2 (`consensus` \[1]\[2]\[4]\[5]\[6]). Shifts a **32-bit**
//!    report on `D0` (auto-read captures bits `0..15` in `JOY1`/`JOY2`;
//!    software manually clocks bits `16..31` via `$4016`/`$4017`):
//!    - **Bit layout** (bit `0` shifted first → `JOYx.15`):
//!      - `0..7`: `0, 0, 0, 0, 0, 0, 0, 0` (`$00`).
//!      - `8`: Right button (`1` = pressed).
//!      - `9`: Left button (`1` = pressed).
//!      - `10..11`: Current sensitivity (`00` = slow/0, `01` = medium/1,
//!        `10` = fast/2; `11` never occurs during normal cycling).
//!      - `12..15`: Device ID **`0x1`** (`0, 0, 0, 1`).
//!      - `16`: Y direction (`0` = down / positive, `1` = up / negative).
//!      - `17..23`: 7-bit Y displacement magnitude (`0..127`, MSB first).
//!      - `24`: X direction (`0` = right / positive, `1` = left / negative).
//!      - `25..31`: 7-bit X displacement magnitude (`0..127`, MSB first).
//!      - `32+`: `1` (`consensus` \[1] `SnesMouse.h:76-112`, \[2]
//!        `mouse.cpp:16-58`, \[4]\[5]\[6]).
//!    - **Sensitivity cycling:** clocking `/CLK` (reading `$4016`/`$4017`)
//!      while `OUT0 = 1` advances sensitivity `(sensitivity + 1) mod 3`
//!      (`0 → 1 → 2 → 0`) and returns `0` (`hw-measured` / `consensus` \[1]
//!      `SnesMouse.h:67-71`, \[2] `mouse.cpp:11-14`, \[5]\[6]).
//!    - **Speed / acceleration curves:** on authentic `SNS-016` silicon,
//!      Sensitivity `0` reports linear raw counts (`0..127`), whereas
//!      Sensitivity `1` and `2` apply hardware-measured non-linear lookup
//!      tables indexed by `min(7, |raw_delta|)` (`hw-measured` \[6], adopted
//!      by Mesen2 `SnesMouse.h:15,103-105` \[1]):
//!      - Sensitivity `1` (medium): `[0, 1, 2, 3, 8, 10, 12, 21]` (clamped at
//!        `21` for raw `≥ 7`).
//!      - Sensitivity `2` (fast): `[0, 1, 4, 9, 12, 20, 24, 28]` (clamped at
//!        `28` for raw `≥ 7`).
//!      - *Divergence:* ares (`mouse.cpp:79-85`) \[2] and bsnes v115 \[3]
//!        approximate sensitivities `0/1/2` as linear multipliers `1.0×`,
//!        `1.5×`, and `2.0×` clamped to `127`. Contract follows the
//!        hardware-measured Mesen2 LUTs (`hw-measured` / `single-source
//!        (Mesen2)`).
//!    - **Zero-movement direction-sign retention quirk:** on real hardware and
//!      Mesen2 (`SnesMouse.h:90-98`) \[1], when `dx == 0` (or `dy == 0`), the
//!      direction sign bit (`bit 24` / `bit 16`) retains the last non-zero
//!      movement direction rather than clearing to `0`. *Divergence:* ares
//!      (`mouse.cpp:73-74`) \[2] sets `dx = (cx < 0)` / `dy = (cy < 0)`,
//!      clearing the sign bit to `0` on zero movement. Contract follows Mesen2
//!      (see U-1591).
//!    - **Inter-byte MCU delay:** real Nintendo mouse microcontrollers require
//!      a short settling delay (~`14 µs`, roughly `300` master clocks) between
//!      the first 16 bits and the displacement bytes if read manually at full
//!      CPU speed; neither Mesen2 nor ares models clock-speed overrun errors
//!      (see U-1591).
//!
//! 8. **Super Scope (`SNS-013` / `SHVC-013`).** Wireless infrared light gun
//!    whose receiver plugs into **Controller Port 2** (`$4017`) so its sensor
//!    output can drive Port 2 Pin 6 (`IOBit` → PPU2 `/EXTLATCH`) (`official` /
//!    `consensus` \[1]\[2]\[4]\[5]\[6]). (Plugging into Port 1 cannot latch
//!    PPU H/V counters because Port 1 `IOBit` is not wired to `/EXTLATCH`.)
//!    - **Port-2 H/V counter latch timing:** requires `$4201.7 = 1` so PPU2
//!      `/EXTLATCH` is armed. When the CRT scan reaches the aimed target dot
//!      onscreen, the receiver pulses Port 2 `IOBit` low, latching `OPHCT`
//!      (`$213C`) and `OPVCT` (`$213D`) and setting `$213F.6 = 1` (`official`
//!      / `consensus` \[1] `SuperScope.h:47-55`, `SnesPpu.cpp:1655-1676`, \[2]
//!      `super-scope.cpp:36-47`, \[5]\[6]).
//!    - *Divergences on latch condition and offset:*
//!      - **Mesen2** (`SuperScope.h:51-54`) \[1] arms a PPU latch request only
//!        when `Fire` or `Cursor` is pressed (and coordinates are onscreen),
//!        with target offset `(X + 10, max(0, Y - 3))`.
//!      - **ares** (`super-scope.cpp:39-47`) \[2] pulses Port 2 `IOBit` low
//!        then high on **every** frame while coordinates are onscreen
//!        (`0 <= X < 256` and `0 <= Y < vdisp`), regardless of button state,
//!        at `V = Y, H = (X + 24) * 4` (dot `X + 24`).
//!      - Real hardware uses an ~`85 ms` (~5-frame) IR transmission window
//!        triggered by Fire/Cursor \[5]\[6], and optical/receiver latency
//!        varies by CRT (games provide an in-game calibration screen).
//!        Contract follows Mesen2 as baseline for latch gating and tracks the
//!        IR window and exact calibration offset in U-1592.
//!    - **16-bit serial report** on `D0` (captured directly by auto-read in
//!      `JOY2` `$421A–$421B`; bit `0` shifted first → `JOY2.15`):
//!      - `0`: **Fire** — one-shot (edge-sensitive, `1` for one latch cycle on
//!        press) when Turbo is `0`; level-sensitive (stays `1` while held)
//!        when Turbo is `1` (`consensus` \[1] `SuperScope.h:81-83`, \[2]
//!        `super-scope.cpp:84-93`, \[5]\[6]). *Divergence:* ares
//!        (`super-scope.cpp:109`) clears the Fire bit whenever the aim is
//!        offscreen, whereas Mesen2 (`SuperScope.h:81`) reports Fire unmasked
//!        even when aimed offscreen. Contract follows Mesen2 (see U-1592).
//!      - `1`: **Cursor** — level-sensitive (`1` while held) (`consensus`
//!        \[1]\[2]\[5]\[6]).
//!      - `2`: **Turbo** — physical slide switch state (`0` = Normal, `1` =
//!        Turbo; emulated as toggle-on-press) (`consensus` \[1]\[2]\[5]\[6]).
//!      - `3`: **Pause** — edge-sensitive (`1` for one latch cycle on press)
//!        (`consensus` \[1]\[2]\[5]\[6]).
//!      - `4..5`: `0, 0`.
//!      - `6`: **Offscreen / Null** (`1` = aimed offscreen / no CRT pulse,
//!        `0` = onscreen) (`consensus` \[1]\[2]\[5]\[6]).
//!      - `7`: **Noise** (`1` = ambient IR interference, `0` = clean; both
//!        Mesen2 and ares always report `0`) (`consensus` \[1]\[2], hardware
//!        definition \[5]\[6]; see U-1592).
//!      - `8..15`: `1, 1, 1, 1, 1, 1, 1, 1` (`$FF`; 4-bit device ID `0xF`).
//!      - `16+`: `1` (`consensus` \[1]\[2]\[5]\[6]).
//!
//! 9. **Konami Justifier (single Blue and dual Blue + Pink daisy-chained).**
//!    Wired light gun plugged into **Controller Port 2** (`$4017`) for Port 2
//!    `IOBit` → PPU2 `/EXTLATCH` H/V counter latching; an optional second
//!    (Pink) Justifier plugs into an RJ-11 daisy-chain jack on the base of the
//!    primary (Blue) gun (`official` / `consensus` \[2]\[4]\[5]\[6]).
//!    *Reference note:* Mesen2 (`20ba206`) does **not** implement the
//!    Justifier (`Core/SNES/Input/` contains no Justifier class) \[1]; the
//!    contract therefore uses `consensus` across ares (`justifier.cpp`,
//!    `justifiers.cpp`) \[2], bsnes v115 \[3], MAME (`snes_ctrl/justifier`)
//!    \[4], and fullsnes \[5], with ares-only timing details marked
//!    `single-source (ares)`.
//!    - **32-bit serial report** on `D0` (auto-read captures bits `0..15` in
//!      `JOY2` = `$000E`; software manually clocks bits `16..31` via `$4017`):
//!      - `0..11`: `0` (12 zero bits).
//!      - `12..15`: `1, 1, 1, 0` (4-bit device ID **`0xE`**).
//!      - `16..23`: `0, 1, 0, 1, 0, 1, 0, 1` (fixed signature byte **`$55`**).
//!      - `24`: Gun 1 (Blue) **Trigger** (`1` = pressed).
//!      - `25`: Gun 2 (Pink) **Trigger** (`1` = pressed; `0` if only Gun 1 is
//!        connected).
//!      - `26`: Gun 1 (Blue) **Start** (`1` = pressed).
//!      - `27`: Gun 2 (Pink) **Start** (`1` = pressed; `0` if only Gun 1 is
//!        connected).
//!      - `28`: **Active / previous-frame gun indicator** (`1` = Gun 1 sensor
//!        was latched during the just-completed frame, `0` = Gun 2 sensor was
//!        latched during the just-completed frame).
//!      - `29..31`: `0, 0, 0`.
//!      - `32+`: `1` (`consensus` \[2] `justifiers.cpp:74-122`, \[4]\[5]\[6]).
//!    - **Dual-Justifier alternating selection:** because both guns share the
//!      single Port 2 `IOBit` latch wire, only one gun's phototransistor is
//!      active per frame. On each falling edge of `$4016.0` (`OUT0` `1 → 0`),
//!      the internal `active` flip-flop toggles `0 ↔ 1` **even when only a
//!      single Blue Justifier is connected** (`consensus` \[2]
//!      `justifier.cpp:102-108`, `justifiers.cpp:124-131`, \[5]\[6]). Thus:
//!      - During a frame with `active == 0`, Gun 1's sensor pulses `IOBit` if
//!        onscreen (`$213F.6` becomes `1`); at `VBlank` latch (`1 → 0`), `active`
//!        flips to `1`, so bit `28` of the ensuing report reads **`1`** (naming
//!        Gun 1 as the gun just latched) while arming Gun 2 for the next frame.
//!      - During the next frame with `active == 1`, Gun 2's sensor pulses
//!        `IOBit` if connected and onscreen (if only Gun 1 is present, no H/V
//!        latch occurs and `$213F.6` stays `0`); at `VBlank` latch (`1 → 0`),
//!        `active` flips back to `0`, and bit `28` reads **`0`** (naming Gun 2
//!        as the gun just latched) while re-arming Gun 1.
//!    - **Latch dot offset:** ares (`justifiers.cpp:40-47`) \[2] latches at
//!      `V = Y, H = (X + 24) * 4` (dot `X + 24`, `single-source (ares)`).
//!      Track hardware verification of the exact dot offset and `$4016.0` vs
//!      `$4201.7` toggle edge in U-1593.
//!
//! 10. **XBAND keyboard (port naming only).** The Catapult XBAND keyboard for
//!     SNES attaches to **Controller Port 2** (`$4017`, standard 7-pin
//!     connector powered by Pin 1 `+5V`, using the clock/latch/data pins via
//!     an internal microcontroller without emitting a standard 4-bit joypad
//!     signature) (`consensus` \[5]\[6]). It is mutually exclusive on Port 2
//!     with a Super Multitap, Super Scope, or Justifier, while Port 1 remains
//!     available for a standard pad. All XBAND keyboard handshake timing,
//!     framing, and scancode matrix details are owned by **S-SNES-XBAND
//!     (#943)** and are intentionally omitted here \[9].
//!
//! 11. **Expansion port (what BS-X / Satellaview needs).** All full-size
//!     retail motherboards expose the 28-pin underside connector mapped in the
//!     table above; `SNN-CPU-01` (`ntsc-jr-213`) physically omits it and must
//!     reject Satellaview attachment (`consensus` \[5]\[6]\[8]). For the
//!     Satellaview (BS-X) base unit, the console board layer must provide:
//!     - **B-Bus decode hook (`$2100–$21FF` via `PA0–PA7`, `/PARD`, `/PAWR`,
//!       `D0–D7`):** BS-X claims `$2188–$219F` in banks `$00–$3F` and
//!       `$80–$BF` (two broadcast stream channels, prefix/data queues, status,
//!       LED/stream control, serial ID, and Soundlink/EXT output register
//!       `$2197`) while forwarding all other B-Bus addresses unchanged
//!       (`consensus` \[1] `BsxCart.cpp:25-28`, `BsxSatellaview.cpp:36-97`,
//!       \[2] `expansion/satellaview/satellaview.cpp:4,12-125`).
//!     - **System signals:** `/RESET` (pin 19) to reset expansion state on
//!       both power-on and reset button; `/IRQ` (pin 26) wired-OR with
//!       cartridge `/IRQ` into 5A22; `EXPAND` (pin 24) pulled low by an
//!       attached base unit and routed to cartridge slot pin 24 for presence
//!       detection; and clocks `DOTCK` (pin 22) / `SMPCK` (pin 21) (`official`
//!       / `consensus` \[5]\[6]).
//!     - **Analogue stereo audio injection (`SL-IN` pin 27, `SR-IN` pin 28):**
//!       mixed into the console's stereo audio output for BS-X Soundlink PCM
//!       broadcasts (`official` / `consensus` \[5]\[6]; see U-1596).
//!     - All BS-X protocol semantics, deterministic offline clock/stream
//!       behaviour (no host wall-clock `time()` in `top-core`), PSRAM, and
//!       Memory Pack mapping are owned by **S-SNES-BSX-ST (#918)** \[9].
//!
//! 12. **Reset button versus power cycle semantics.** Pressing the console
//!     Reset button asserts `/RESET` across the S-CPU, S-PPU1/2, S-SMP, S-DSP,
//!     cartridge slot (pin 26), and expansion port (pin 19) without cutting
//!     `+5V` power, whereas a power cycle removes `+5V` from all volatile RAM,
//!     latches, and connected controller peripherals (`official` / `consensus`
//!     \[1]\[2]\[5]\[6]).
//!
//!     ```text
//!     Subsystem / state          Power cycle (cold boot)                      Reset button (warm reset)
//!     -------------------------------------------------------------------------------------------------------------------
//!     65C816 core                E=1, M=1, X=1, I=1, D=0, DBR=K=D=0,          E=1, M=1, X=1, I=1, D=0, DBR=K=D=0,
//!                                S=$01FF, A=X=Y=0 (det.), WAI/STP off,        X.H=Y.H=0, S.H=$01, A/X.L/Y.L/S.L & N/V/Z/C
//!                                fetch $00FFFC/D after ~186 master clocks     preserved, WAI/STP off, fetch $00FFFC/D (*a)
//!     5A22 $4200, $420B, $420C   $00 (NMI/IRQ/auto-joy/DMA/HDMA disabled)     $00; active DMA/HDMA & auto-joypad aborted
//!     5A22 $4201 (WRIO)          $FF                                          Preserved in Mesen2; $FF in ares (*b)
//!     5A22 $4207-$420A, $420D    HTIME=VTIME=$01FF, MEMSEL=$00 (SlowROM)      Preserved in Mesen2; reset in ares (*b)
//!     5A22 $4300-$437F (DMA)     $FF (hardware / Mesen2); $00 in ares         Preserved (hw / Mesen2); $00 in ares (*b)
//!     5A22 $2181-$2183 (WMADD)   $00000 (Mesen2/ares; hw undefined)           Preserved (Mesen2); $00000 (ares) (*b)
//!     5A22 $4016 CPU latch       0 (OUT0 deasserted)                          0 (OUT0 deasserted)
//!     WRAM (128 KiB)             Uninitialized (det. seed / 0 in ref profile) Preserved intact (consensus)
//!     PPU $2100 (INIDISP)        Forced blank asserted ($80 / $8F)            Forced blank asserted; scanline=0, odd=0
//!     Other PPU regs             Reset / deterministic init                   Mostly preserved (Mesen2) vs partial reset (ares)
//!     VRAM, OAM, CGRAM           Uninitialized (det. seed / 0 in ref profile) Preserved intact (hw / Mesen2; ares resets OAM)
//!     S-SMP core & IPL           PC=IPL[$FFFE], $F1=$80 (IPL on), timers off, PC=IPL[$FFFE], $F1=$80 (IPL on), timers off,
//!                                $2140-$2143 & $F4-$F7 ports cleared to $00   $2140-$2143 & $F4-$F7 ports cleared to $00
//!     S-DSP & ARAM (64 KiB)      ARAM uninit (det. seed / 0); FLG=$E0,        ARAM preserved intact; FLG=$E0, noise=$4000,
//!                                noise=$4000, sequencer step=0                sequencer reset; other DSP regs preserved
//!     Cartridge SRAM / coproc    SRAM persisted; coprocessor cold boot        SRAM preserved; /RESET resets coprocessors
//!     Controller peripherals     Cold init (Mouse sens=0, Scope turbo=0,      +5V stays live on hardware (peripherals keep
//!                                Justifier active=0)                          internal state; see U-1595)
//!     ```
//!
//!     - `(*a)` Both Mesen2 (`SnesConsole.cpp:102,135`,
//!       `SnesMemoryManager.cpp:173-177`) \[1] and ares (`cpu/cpu.cpp:54-58`)
//!       \[2] model the ~`186`-master-clock startup offset from `H = 0` until
//!       the first opcode fetch after reset (`consensus`). Mesen2
//!       (`SnesCpu.Shared.h:16-35`) preserves `A`, `X.L`, `Y.L`, `S.L`, and
//!       `N/V/Z/C` on soft reset; ares (`cpu/cpu.cpp:91`) performs a full CPU
//!       power-on re-initialization on both power and reset. Contract follows
//!       Mesen2.
//!     - `(*b)` Mesen2 (`InternalRegisters.cpp:29-51`,
//!       `SnesDmaController.cpp:25-51`, `SnesPpu.cpp:48-83`, `Spc.cpp:66-105`,
//!       `Dsp.cpp:40-55`) \[1] preserves WRAM, VRAM, OAM, CGRAM, ARAM,
//!       `$4300–$437F`, `$4201`, `$4207–$420A`, `$420D`, `$2181–$2183`, and
//!       non-blank PPU registers across soft reset, matching fullsnes \[5] on
//!       RAM and `$4300–$437F`. ares (`cpu/cpu.cpp:91-113`, `ppu/ppu.cpp:95-218`,
//!       `dsp/dsp.cpp:198-216`) \[2] preserves WRAM, VRAM, CGRAM, ARAM, and
//!       DSP registers across soft reset, but resets its 5A22 internal I/O
//!       registers, DMA channel blocks, and OAM entries. Contract follows
//!       Mesen2 as baseline and records the unmeasured register preservation
//!       boundaries in U-1595.
//!
//! ## Required fixtures
//!
//! Project-authored ca65 test ROMs (`#698`) shipped by the implementation cuts
//! (`#876` for board rows/regions/pads/multitap/reset, `#941` for Mouse, Super
//! Scope, and Justifier). Every fixture runs deterministically with zero-filled
//! power-on RAM and explicit board-row and peripheral selection; expected
//! results are checked against the pinned headless Mesen2 oracle (`#720`,
//! excluding Justifier where Mesen2 lacks support and ares serves as
//! comparison) \[1]\[2]\[9].
//!
//! | Fixture | Setup & stimulus | Expected observable result |
//! |---|---|---|
//! | `sys-board-region` | Boot on `ntsc-3chip-213`, `ntsc-shvc-111`, `ntsc-3chip-212`, `pal-3chip-213`. Read `$4210`, `$213E`, `$213F`; measure VBlank-to-VBlank master cycles and APU timer ticks per field. | Version nibbles match `2/1/3`, `1/1/1`, `2/1/2`, `2/1/3`; `$213F.4` is `0` on NTSC rows and `1` on PAL rows; NTSC counts `262` lines/field (with odd non-interlace line `240` = `1360` clocks) and PAL counts `312` lines/field. |
//! | `sys-disconnected-openbus` | Both ports disconnected; load known MDR values before reading `$4016` and `$4017` (both with `OUT0 = 0` and `OUT0 = 1`). | `$4016` returns `(mdr & 0xFC) \| 0x00`; `$4017` returns `(mdr & 0xE0) \| 0x1C`. All 16+ manual reads return `0` in bits `1:0`. |
//! | `sys-manual-vs-autoread` | Standard pad in Port 1 with known 12-button mask; enable `$4200.0 = 1`. Poll `$4212.0` rise/fall edges relative to `VBlank` dot `32.5`; run sub-tests for: (a) clean auto-read vs manual 16-bit + 17th-bit read, (b) reading `$4016` mid-auto-read, (c) holding `$4016.0 = 1` across auto-read, (d) toggling `$4200.0` during strobe vs mid-shift. | (a) `$4212.0` stays `1` for `4224` master clocks; `JOY1` equals manual 16-bit word with ID nibble `0x0`, and 17th+ manual read returns `1`. (b) Mid-auto-read `$4016` shifts `JOY1` left by one extra bit per manual read. (c) `$4016.0 = 1` forces all 16 `JOY1` bits to equal button `B`. (d) Clearing `$4200.0` mid-shift aborts remaining shifts and drops `$4212.0`. |
//! | `sys-multitap-5p` | Standard pad in Port 1; Super Multitap in Port 2 with pads on sub-ports 1, 2, 3 (distinct button masks) and sub-port 4 empty. Probe strobe-high `$4017`, run auto-read with `$4201.7 = 1`, then switch `$4201.7 = 0` and manually clock 17 bits from `$4017`. | With `OUT0 = 1`, `$4017 & 0x03 == 0x02`. Auto-read populates `JOY1` (P1), `JOY2` (P2), `JOY4` (P3). Switching `$4201.7` `1 → 0` sets `$213F.6 = 1` (latch side effect); manual 16-bit read yields P4 on bit 0 (`bit 16 = 1`) and empty P5 on bit 1 (`all 17 bits = 0`). |
//! | `sys-mouse-sensitivity` | SNES Mouse in Port 1. Inject fixed raw deltas `(dx, dy)` including `(0, 0)` after negative motion and `(±4, ±7)`. Cycle sensitivity 3 times via `$4016` reads while `OUT0 = 1`, latching and reading 32 bits after each step. | Device ID bits `12..15` = `0x1`; sensitivity bits `10..11` cycle `00 → 01 → 10 → 00`; strobe-high reads return `0`; deltas match linear (sens 0), LUT `[0,1,2,3,8,10,12,21]` (sens 1), and LUT `[0,1,4,9,12,20,24,28]` (sens 2); `(0, 0)` after negative motion retains sign bit `1`. |
//! | `sys-lightgun-latch` | (a) Super Scope in Port 2 aimed at known onscreen coordinate `(X, Y)` with `$4201.7 = 1`, Fire pressed (Turbo off then Turbo on), Cursor pressed, Pause pressed, and offscreen aim. (b) Single and Dual Justifier in Port 2 aimed at `(X1, Y1)` and `(X2, Y2)` across two consecutive frames. | (a) `$213F.6 = 1`, `OPHCT` (`$213C`) and `OPVCT` (`$213D`) match expected latched `(H, V)` at the known dot; 16-bit report shows ID `0xF` (`$FF` low byte), one-shot Fire when Turbo=0 vs held when Turbo=1, level Cursor, one-shot Pause, bit 6 offscreen. (b) 32-bit report shows ID `0xE`, byte `$55`, Gun 1/2 Trigger and Start in bits `24..27`, bit `28` alternating `1`/`0` on consecutive latches, and `OPHCT`/`OPVCT` matching Gun 1 then Gun 2 (or unlatched `$213F.6 = 0` on Gun 2 frame when single Justifier). |
//! | `sys-reset-vs-power` | Write sentinel bytes to WRAM, VRAM, OAM, CGRAM, ARAM, `$4300–$430B`, `$4201`, `$420D`, and `$2100 = $0F` (display on). Trigger soft Reset, inspect state, then trigger Power cycle and re-inspect. | Soft Reset preserves WRAM, VRAM, OAM, CGRAM, ARAM, and `$4300–$430B`, forces `$2100.7 = 1` (forced blank), clears `$4200/$420B/$420C`, re-enables S-SMP IPL ROM with `$2140–$2143` cleared, and sets S-DSP `FLG = $E0`. Power cycle resets RAM to deterministic cold state and `$4300–$437F` to `$FF`. |
//!
//! # Known unknowns
//!
//! Reserved sub-range for S-SNES-SYS: `U-1585..U-1599` (`U-1597..U-1599` stay
//! free for Stage 2 implementation questions).
//!
//! - `U-1585` — NTSC master clock rounding (`945/44 MHz` vs `21,477,270 Hz`) and ceramic-resonator APU clock drift across board rows.
//! - `U-1586` — PAL `SNSP-CPU-01` PPU2 revision population and PAL interlace odd-field 1368-clock scanline 311 dot layout.
//! - `U-1587` — CIC (`F411`/`F413` + `D411`/`D413`) `/RESET` release timing on matched boot and mismatch lock latency.
//! - `U-1588` — Auto-joypad `OUT0` strobe lead (256 vs 128 master clocks) and manual-conflict edges across `5A22` rev 1 and rev 2.
//! - `U-1589` — Standard pad opposite-direction contact policy and third-party bit-16+ tail polarity.
//! - `U-1590` — Super Multitap strobe-high `D0` level, sub-port `/CLK` gating while latched, and non-pad sub-port devices.
//! - `U-1591` — `SNS-016` Mouse minimum inter-byte MCU settling delay, zero-motion sign retention, and hardware LUT confirmation.
//! - `U-1592` — Super Scope IR transmission window (~85 ms), latch gating (continuous vs Fire/Cursor), Fire offscreen masking, Noise bit, and CRT calibration offset.
//! - `U-1593` — Konami Justifier H/V calibration offset and active-gun flip trigger (`$4016.0` vs `$4201.7`) on single and dual guns.
//! - `U-1594` — `$4201`/`$4213` open-drain wired-AND readback and `$213F.6` latch flag when `$4201.7 = 0` without a prior latch.
//! - `U-1595` — Exact soft-reset preservation boundaries for 5A22 internal registers, PPU registers, S-DSP registers, and live-powered peripherals.
//! - `U-1596` — 28-pin expansion port `EXPAND` pin-24 sense, `/IRQ` sharing, and `SL-IN`/`SR-IN` Soundlink analogue mixing levels.
//!
//! # References
//!
//! \[1] `SourMesen`, [Mesen2](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb)
//! (primary SNES reference, pinned commit `20ba206cef5ba207c21203176d02cb9f43dda9fb`).
//! `Core/SNES/SnesConsole.cpp:83-190`,
//! `Core/SNES/SnesControlManager.cpp:32-151`,
//! `Core/SNES/InternalRegisters.h:83-160`,
//! `Core/SNES/InternalRegisters.cpp:20-140,204-322`,
//! `Core/SNES/SnesMemoryManager.cpp:74-188`,
//! `Core/SNES/SnesCpu.Shared.h:1-35`,
//! `Core/SNES/SnesDmaController.cpp:20-51`,
//! `Core/SNES/SnesPpu.cpp:48-106,412-577,1655-1875`,
//! `Core/SNES/Spc.h:26-30`, `Core/SNES/Spc.cpp:50-135`,
//! `Core/SNES/DSP/Dsp.cpp:10-55`,
//! `Core/SNES/Input/SnesController.cpp:43-108`,
//! `Core/SNES/Input/Multitap.cpp:12-31`,
//! `Core/SNES/Input/SnesMouse.h:14-112`,
//! `Core/SNES/Input/SuperScope.h:47-125`,
//! `Core/SNES/Coprocessors/BSX/BsxCart.cpp:19-30`,
//! `Core/SNES/Coprocessors/BSX/BsxSatellaview.cpp:18-98`,
//! `Core/Shared/BaseControlDevice.cpp:58-70`,
//! `Core/Shared/ControllerHub.h:43-98`,
//! `Core/Shared/SettingTypes.h:566-601`.
//! Deterministic reference profile: zero-filled power-on RAM, deterministic
//! (non-random) power-on register state, zero SPC clock adjustment (nominal
//! 32,000 Hz), zero extra overclock scanlines before or after NMI, explicit
//! region (`NTSC` or `PAL`), and cheats and run-ahead disabled.
//!
//! \[2] ares team, [ares](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558)
//! (comparison reference, pinned local mirror commit `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`).
//! `ares/ares/ares.hpp:65-70`,
//! `ares/sfc/system/system.hpp:35-42`, `ares/sfc/system/system.cpp:69-143`,
//! `ares/sfc/cpu/cpu.hpp:139-185`, `ares/sfc/cpu/cpu.cpp:13-114`,
//! `ares/sfc/cpu/io.cpp:10-185`, `ares/sfc/cpu/timing.cpp:1-195`,
//! `ares/sfc/ppu/ppu.cpp:47-220`, `ares/sfc/ppu/io.cpp:1-6,95-180`,
//! `ares/sfc/ppu/counter/inline.hpp:19-88`,
//! `ares/sfc/smp/smp.cpp:31-46`, `ares/sfc/dsp/dsp.cpp:198-216`,
//! `ares/sfc/controller/port.hpp:1-21`, `ares/sfc/controller/port.cpp:1-47`,
//! `ares/sfc/controller/controller.cpp:16-26`,
//! `ares/sfc/controller/gamepad/gamepad.cpp:18-80`,
//! `ares/sfc/controller/super-multitap/super-multitap.cpp:15-31`,
//! `ares/sfc/controller/mouse/mouse.cpp:10-86`,
//! `ares/sfc/controller/super-scope/super-scope.cpp:36-129`,
//! `ares/sfc/controller/justifier/justifier.cpp:22-108`,
//! `ares/sfc/controller/justifiers/justifiers.cpp:34-132`,
//! `ares/sfc/expansion/port.cpp:1-27`,
//! `ares/sfc/expansion/satellaview/satellaview.cpp:1-125`.
//!
//! \[3] byuu / Near, [bsnes v115](https://github.com/bsnes-emu/bsnes)
//! (comparison reference; shares SFC clock, PPU counter, and peripheral
//! lineage with ares \[2]: `945/44 MHz` NTSC, `21,281,370 Hz` PAL,
//! `32,040 × 768 Hz` APU, PPU2 rev `{1,2,3}`, linear mouse multipliers,
//! Justifier and Super Scope models).
//!
//! \[4] `MAMEdev`, [MAME](https://github.com/mamedev/mame) (`src/devices/bus/snes_ctrl/`,
//! comparison reference for SNES controller slot devices: standard pad,
//! Super Multitap, Mouse, Super Scope, and Konami Justifier).
//!
//! \[5] Martin Korth (nocash), [Fullsnes — SNES Hardware Specifications](https://problemkaputt.de/fullsnes.htm):
//! Controller I/O ports (`$4016`/`$4017`, `$4201`/`$4213`), Standard Pad,
//! Multiplayer 5 (Super Multitap), SNES Mouse, Super Scope, Konami Justifier,
//! XBAND Keyboard port assignment, 28-pin Expansion Port, CIC (`F411`/`F413`/
//! `D411`/`D413`) lockout handshake, and Power-On vs Reset register table.
//!
//! \[6] [SNESdev Wiki (NesDev)](https://snes.nesdev.org/wiki/SNESdev_Wiki)
//! and [SuperFamicom.org Wiki](https://wiki.superfamicom.org/):
//! Board & silicon revisions (`SHVC-CPU-01`, `SNS-CPU-GPM/APU/RGB/1CHIP`,
//! `SNSP-CPU-01/02/1CHIP`, `SNN-CPU-01`), `17.734475 MHz × 6/5` PAL clock
//! synthesis, APU ceramic resonator measurements, controller pinouts,
//! hardware-measured `SNS-016` Mouse sensitivity tables, Super Scope IR
//! window, and Konami Justifier protocol.
//!
//! \[7] Marcus Rowe (undisbeliever), [snes-test-roms](https://github.com/undisbeliever/snes-test-roms)
//! (`src/hardware-tests/` auto-joypad read timing tests, 4224 master cycles,
//! dot 32.5 window, manual read/write conflicts) and `rgalland`,
//! [SNES_S-CPU_Schematics](https://github.com/rgalland/SNES_S-CPU_Schematics/).
//!
//! \[8] Console5 / `RetroSix` / community motherboard surveys: retail PCB
//! population for `SHVC-CPU-01` (`1/1/1`, `2/1/1`, `2/1/2`, `2/1/3`),
//! `SNS-CPU-GPM-01/02`, `SNS-CPU-APU-01`, `SNS-CPU-RGB-01/02`,
//! `SNS-CPU-1CHIP-01/02/03`, `SNSP-CPU-01/02`, `SNSP-CPU-1CHIP-01/02`, and
//! `SNN-CPU-01`.
//!
//! \[9] `TopEmu`, [M-SNES epic #651](https://github.com/Tower-of-Power/topemu/issues/651)
//! (binding decisions D1–D12), [S-SNES-SYS #865](https://github.com/Tower-of-Power/topemu/issues/865),
//! sibling specs `#778`, `#808`, `#852`, `#859`, `#918`, `#943`, family ADR
//! `#869`, and implementation cuts `#876`, `#941`.
//!
//! ## Clean-room provenance
//!
//! Authored in Stage 1 by `gemini-4-neon` from pinned Mesen2 (`20ba206`) and
//! ares (`f14ca40`) source inspection plus public hardware documentation
//! (bsnes v115, MAME, Fullsnes, `SNESdev` Wiki, undisbeliever test ROMs). No
//! Nintendo or Catapult XBAND vendor source was opened in this session, and no
//! snes9x source code was inspected (snes9x compatibility tweaks are excluded
//! per D1). Per `docs/process/CLEAN-ROOM.md` and `#865`, the Stage 1 author
//! (`gemini-4-neon`) may **not** implement `#941` (peripherals) or board-row
//! wiring cuts (`#876`).

use super::board::CpuStepping;
use top_time::SnesTimebase;

/// Named retail board configurations from §1 and ADR-0028 §7.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Board {
    #[default]
    Ntsc3Chip213 = 0,
    NtscShvc111 = 1,
    NtscShvc211 = 2,
    Ntsc3Chip212 = 3,
    Ntsc1Chip213 = 4,
    NtscJr213 = 5,
    Ntsc3Chip21332040 = 6,
    Pal3Chip213 = 7,
    Pal1Chip213 = 8,
    Pal3Chip21332040 = 9,
}

impl Board {
    /// Every named retail SNES / Super Famicom board row in presentation order.
    pub const ALL: [Self; 10] = [
        Self::Ntsc3Chip213,
        Self::Ntsc3Chip21332040,
        Self::NtscShvc111,
        Self::NtscShvc211,
        Self::Ntsc3Chip212,
        Self::Ntsc1Chip213,
        Self::NtscJr213,
        Self::Pal3Chip213,
        Self::Pal3Chip21332040,
        Self::Pal1Chip213,
    ];

    /// Parse a named retail board row from its stable identifier.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|board| board.name() == name)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ntsc3Chip213 => "ntsc-3chip-213",
            Self::NtscShvc111 => "ntsc-shvc-111",
            Self::NtscShvc211 => "ntsc-shvc-211",
            Self::Ntsc3Chip212 => "ntsc-3chip-212",
            Self::Ntsc1Chip213 => "ntsc-1chip-213",
            Self::NtscJr213 => "ntsc-jr-213",
            Self::Ntsc3Chip21332040 => "ntsc-3chip-213-32040",
            Self::Pal3Chip213 => "pal-3chip-213",
            Self::Pal1Chip213 => "pal-1chip-213",
            Self::Pal3Chip21332040 => "pal-3chip-213-32040",
        }
    }

    #[must_use]
    pub const fn pal(self) -> bool {
        matches!(
            self,
            Self::Pal3Chip213 | Self::Pal1Chip213 | Self::Pal3Chip21332040
        )
    }

    #[must_use]
    pub const fn clocks(self) -> SnesTimebase {
        SnesTimebase::new(
            self.pal(),
            matches!(self, Self::Ntsc3Chip21332040 | Self::Pal3Chip21332040),
        )
    }

    #[must_use]
    pub const fn cpu(self) -> CpuStepping {
        match self {
            Self::NtscShvc111 => CpuStepping::SCpuRev1,
            Self::NtscShvc211 | Self::Ntsc3Chip212 => CpuStepping::SCpuA,
            Self::Ntsc1Chip213 | Self::NtscJr213 | Self::Pal1Chip213 => CpuStepping::SCpunA,
            _ => CpuStepping::SCpuB,
        }
    }

    #[must_use]
    pub const fn ppu2_version(self) -> u8 {
        match self {
            Self::NtscShvc111 | Self::NtscShvc211 => 1,
            Self::Ntsc3Chip212 => 2,
            _ => 3,
        }
    }

    /// Whether this motherboard exposes the 28-pin underside expansion port
    /// required by the Satellaview receiver (`sys.rs` note 11).
    #[must_use]
    pub const fn has_expansion_port(self) -> bool {
        !matches!(self, Self::NtscJr213)
    }
}
