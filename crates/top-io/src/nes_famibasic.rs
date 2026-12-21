// SPDX-License-Identifier: MPL-2.0
//! Family BASIC Keyboard (HVC-007), Data Recorder (HVC-008) and Famicom 3D System (HVC-031 / HVC-032)
//!
//! # Used in
//!
//! Famicom DA-15 expansion port peripherals on `FamicomRf` (`HVC-001`),
//! `AvFamicom` (`HVC-101`), and `Dendy` boards whose declared wiring exposes a
//! Famicom-compatible DA-15 expansion port (`U-1103`). Stock `Nes001`,
//! `Nes101`, and `PalNes` consoles have no DA-15 expansion connector and refuse
//! direct attachment of these three devices. This header is the Stage 1
//! hardware contract for `#863` (`I-NES-KBD1`: Family BASIC keyboard and data
//! recorder) and `#864` (`I-NES-3D`: Famicom 3D System presentation). Standard
//! light guns, multitaps, Arkanoid Vaus, Power Pad / Family Trainer, Famicom
//! microphone, and SNES mouse are specified separately in `S-NES-PERIPH`
//! (`#849`, unknowns `U-1170`–`U-1174`); console `$4016`/`$4017` bus decode,
//! open-bus masks, `/OE` clocking, and get-to-put `OUT0`–`OUT2` pin latching
//! are owned by `S-NES-SYS` (`#508`, `crates/top-core/src/nes/mod.rs`).
//! \[1]\[3]\[7] (consensus for DA-15 topology, `TopEmu` policy for profile
//! gating).
//!
//! # Overview
//!
//! All three accessories plug into the Famicom 15-pin male DA-15 expansion
//! connector and share the CPU's three latched output lines (`OUT0`–`OUT2`,
//! written via `$4016` D0–D2) and inverted expansion input lines (`$4016` D1
//! and `$4017` D1–D4). Every `$4016` write commits pending `OUT0`–`OUT2` pin
//! levels at the APU get-to-put boundary on the `DomainId::Nes` half-master
//! tick grid (`24` ticks/CPU cycle on NTSC, `32` on PAL, `30` on Dendy;
//! `f_tick = 472,500,000 / 11 Hz` NTSC, `53,203,425 Hz` PAL/Dendy). \[1]\[5]\[7]
//! (consensus).
//!
//! - **Family BASIC Keyboard (`HVC-007`):** 72-key passive switch matrix
//!   organized as 9 active rows (rows `0`–`8`) plus a keyless 10th row (row
//!   `9`), scanned as two 4-bit column nibbles per row via an internal
//!   `CD4017` decade counter, `CD4019` quad AND-OR selector, and `CD4069` hex
//!   inverter. Controlled by `OUT0` (reset row counter), `OUT1` (column nibble
//!   select and falling-edge row clock), and `OUT2` (active-high matrix
//!   enable); read active-low on `$4017` D1–D4. \[1]\[5]\[6] (consensus).
//! - **Family BASIC Data Recorder (`HVC-008`):** Analog cassette deck attached
//!   through two 3.5 mm mono jacks (`SAVE`/`MIC` and `LOAD`/`EAR`) built into
//!   the `HVC-007` keyboard housing. Provides a raw, unframed 1-bit DAC record
//!   output on `$4016` `OUT0` and a shaped 1-bit ADC playback input on `$4016`
//!   D1 (gated by `OUT2 = 1`). All modulation, framing, and baud rate belong to
//!   guest software. \[2]\[5]\[6] (consensus for digital pins, single-source
//!   for analog filter corners).
//! - **Famicom 3D System (`HVC-031` active LCD shutter glasses + `HVC-032`
//!   control adapter):** Drives alternating left/right liquid-crystal shutters
//!   from `$4016` `OUT1` (`0` = left eye open, `1` = right eye open) across
//!   consecutive 60.0988 Hz NTSC fields (~30.05 Hz per eye). Exposes two
//!   3.5 mm TRS headset jacks and a DA-15 pass-through connector. \[3]
//!   (single-source).
//!
//! # Register / port map
//!
//! ## Famicom DA-15 expansion port signals used by these peripherals
//!
//! External DA-15 input pins (`/D1`–`/D4`) are inverted by the console's
//! `74LS368` input buffers before reaching the CPU data bus, so an external low
//! reads as logical `1` and an external high (or pulled-up unconnected line)
//! reads as logical `0`. \[1]\[7] (consensus).
//!
//! ```text
//! DA-15 pin  Signal        CPU reg / bit   Dir  HVC-007 / HVC-008 / HVC-032 role
//! ---------  ------------  --------------  ---  ------------------------------------------
//!  1         GND           —               pwr  Common ground reference
//!  4         /P2 D4        $4017 read D4   in   HVC-007 matrix bit 3 (active-low at CPU)
//!  5         /P2 D3        $4017 read D3   in   HVC-007 matrix bit 2 (active-low at CPU)
//!  6         /P2 D2        $4017 read D2   in   HVC-007 matrix bit 1 (active-low at CPU)
//!  7         /P2 D1        $4017 read D1   in   HVC-007 matrix bit 0 (active-low at CPU)
//! 10         OUT2          $4016 write D2  out  HVC-007 matrix enable & HVC-008 D1 gate
//! 11         OUT1          $4016 write D1  out  HVC-007 col select / row clk; HVC-032 eye
//! 12         OUT0          $4016 write D0  out  HVC-007 row reset; HVC-008 tape record out
//! 13         /P1 D1        $4016 read D1   in   HVC-008 tape playback input (gated by OUT2)
//! 15         +5V           —               pwr  +5 V peripheral supply
//! ```
//!
//! ## Register bit assignments
//!
//! ```text
//! CPU addr  Dir  Bits  Field / function
//! --------  ---  ----  ---------------------------------------------------------------
//! $4016     W    D0    OUT0 — HVC-007 async row reset (1 -> row 0); HVC-008 1-bit DAC
//! $4016     W    D1    OUT1 — HVC-007 col nibble (0/1) & 1->0 row clk; HVC-032 eye sel
//! $4016     W    D2    OUT2 — HVC-007/008 enable (1 = enabled, 0 = disabled/muted)
//! $4016     W    D7..3 Unused by CPU output latch
//! $4016     R    D1    HVC-008 1-bit ADC tape playback (0 when OUT2 = 0 or stopped)
//! $4016     R    D0,D2 Standard pad 1 serial (D0), RF Famicom mic (D2); see S-NES-SYS
//! $4016     R    D7..3 Open bus ($F8 on FamicomRf/AvFamicom; see S-NES-SYS)
//! $4017     R    D4..1 HVC-007 active-low key nibble (0 = pressed, 1 = released;
//!                      all 0 = $00 when OUT2 = 0; all 1 = $1E on keyless row 9)
//! $4017     R    D0    Standard pad 2 / expansion D0; see S-NES-SYS / S-NES-PERIPH
//! $4017     R    D7..5 Open bus ($E0 on FamicomRf/AvFamicom; see S-NES-SYS)
//! ```
//!
//! ## NES 2.0 default expansion device IDs (header byte 15)
//!
//! ```text
//! ID    Device                                Scope
//! ----  ------------------------------------  ------------------------------------
//! $1D   Famicom 3D System (HVC-031/032)       In scope (#862 / #864)
//! $20   Famicom Data Recorder (standalone)    In scope via HVC-007 pass-through
//! $23   Family BASIC Keyboard (HVC-007)       In scope (#862 / #863)
//! $26   Subor Keyboard                        Out of scope (clone matrix; §4)
//! $27   Subor Keyboard + Mouse (3x8-bit)      Out of scope (clone matrix; §4)
//! $28   Subor Keyboard + Mouse (24-bit)       Out of scope (clone matrix; §4)
//! ```
//!
//! \[3]\[5] (consensus for ID table; Mesen2 `NesTypes.h:414-425`).
//!
//! # Behaviour and quirks
//!
//! ## 1. Console connector rules across `NesConsoleProfile`
//!
//! Per `S-NES-SYS` (`crates/top-core/src/nes/mod.rs`) and `ADR-0029`, commit
//! attachment changes only on exposed physical connectors at timestamped host
//! events. These three peripherals require the Famicom DA-15 expansion port.
//! \[1]\[7] (documented hardware topology, `TopEmu` policy for hot-plug).
//!
//! ```text
//! NesConsoleProfile   DA-15 port  HVC-007 / HVC-008   HVC-031 / HVC-032
//! ------------------  ----------  ------------------  --------------------------
//! Nes001              No (48-pin) Refused (no DA-15)  Refused (no DA-15)
//! Nes101              No          Refused (no DA-15)  Refused (no DA-15)
//! FamicomRf (HVC-001) Yes         Supported on DA-15  Supported on DA-15
//! AvFamicom (HVC-101) Yes         Supported on DA-15  Supported on DA-15
//! PalNes              No (48-pin) Refused (no DA-15)  Refused (no DA-15)
//! Dendy               Board dep.  Only if board PCB   Only if board PCB declares
//!                                 declares DA-15      DA-15 (U-1103)
//! ```
//!
//! On `FamicomRf` and `AvFamicom`, `HVC-008` connects electrically through the
//! two 3.5 mm jacks on `HVC-007`; accordingly, Mesen2 and ares both bind the
//! data recorder whenever the Family BASIC keyboard is attached. Software
//! tagged with NES 2.0 expansion ID `$20` (for example *Excitebike*, *Wrecking
//! Crew*, *Lode Runner*, *Mach Rider*, *Nuts & Milk*, *Castle Excellent*, or
//! *Arkanoid II* level editors) also accesses the cassette pins through the
//! same `HVC-007` keyboard interface (and *Lode Runner* explicitly probes
//! `$4017 & $1E` keyboard presence before enabling tape commands). \[1]\[2]\[5]\[6]
//! (consensus).
//!
//! ## 2. Family BASIC Keyboard (`HVC-007`) scanning state machine
//!
//! The keyboard holds three digital state variables: a modulo-10 row index
//! `row` (`0..=9`), a 1-bit column-nibble latch `column` (`0` = low nibble,
//! `1` = high nibble), and a 1-bit matrix enable latch `enabled` (`OUT2`).
//! Cold power-on initializes `row = 0`, `column = 0`, `enabled = false`
//! (`U-1176`). \[1]\[5]\[6] (consensus).
//!
//! When a `$4016` write commits `OUT0` (bit 0), `OUT1` (bit 1), and `OUT2`
//! (bit 2) at the APU get-to-put boundary:
//!
//! 1. **Row-increment falling edge (`OUT1: 1 -> 0`):** Compare the previous
//!    `column` latch against the new `OUT1`. If `prev_column == 1` and
//!    `new_column == 0`, advance `row = (row + 1) % 10`. Incrementing from
//!    row `8` advances to the keyless 10th row (row `9`); incrementing from
//!    row `9` wraps back to row `0`. A rising edge (`0 -> 1`) on `OUT1`
//!    switches from column nibble `0` to column nibble `1` within the same row
//!    without changing `row`. \[1]\[5]\[6] (consensus).
//! 2. **Asynchronous row reset (`OUT0 = 1`):** Applied after the edge check
//!    (matching `CD4017` asynchronous master reset `MR` dominance): whenever
//!    `OUT0 == 1`, force `row = 0` immediately. Holding `OUT0 = 1` across
//!    `OUT1` transitions keeps `row = 0`. \[1]\[5]\[6] (consensus).
//! 3. **Matrix enable (`OUT2`):** Set `enabled = (OUT2 == 1)`. In both
//!    Mesen2 and ares, `OUT1` falling edges still advance `row` modulo 10 even
//!    when `OUT2 == 0` (the clock is not gated on `enabled`); physical
//!    `CD4017` clock gating during `OUT2 = 0` is tracked in `U-1176`. \[5]\[6]
//!    (consensus).
//! 4. **Key nibble readback (`$4017` D1–D4):**
//!    - If `enabled == false` (`OUT2 == 0`), the keyboard drives none of D1–D4
//!      active (external lines stay at +5 V and invert to logical `0` at the
//!      CPU), returning `0x00` in bits D4..D1.
//!    - If `enabled == true` (`OUT2 == 1`) and `row == 9` (the keyless 10th
//!      row), no key switches exist, so all four bits read released (`1`),
//!      returning `0x1E` in bits D4..D1 (`D4 = D3 = D2 = D1 = 1`). Software
//!      uses the contrast between `$1E` (enabled, keyless/idle row) and `$00`
//!      (disabled or unplugged) to detect whether `HVC-007` is attached.
//!    - If `enabled == true` and `row` is in `0..=8`, each bit `k` in `0..4`
//!      maps to `$4017` bit `k + 1` (`D1..D4`): **`0` when the key at
//!      `(row, column, bit k)` is pressed, `1` when released**. \[1]\[5]\[6]
//!      (consensus).
//!
//! Standard Family BASIC / FDS BIOS scan sequence: write `$05` (`OUT2=1,
//! OUT1=0, OUT0=1`) to enable the matrix and reset to row 0, then for each of
//! the 9 rows write `$04` (`OUT2=1, OUT1=0, OUT0=0`), wait, read `$4017` for
//! column `0`, write `$06` (`OUT2=1, OUT1=1, OUT0=0`), wait, read `$4017` for
//! column `1`. The subsequent `$04` write produces the `OUT1` `1 -> 0` falling
//! edge that steps to the next row. \[1]\[5]\[6] (consensus).
//!
//! ## 3. Complete 72-key matrix (`HVC-007`)
//!
//! Every key position below is verified against both Mesen2 (`b9fa69dd`,
//! `FamilyBasicKeyboard.h:13-33,61-77`) and ares (`f14ca405`,
//! `family-keyboard.cpp:104-215`), with 100% agreement across all 72 keys
//! (`consensus`). Physical keycaps carry secondary Japanese kana/symbol
//! legends; the primary ASCII/control legends used by Family BASIC are listed
//! here. `CLR/HOME` is a single keycap (`HOME` unshifted, `CLR` shifted);
//! `DEL` functions as backspace/delete left, `INS` inserts space, `¥` is the
//! Japanese Yen key (ASCII `0x5C` / backslash slot), `CTR` is Control,
//! `GRPH` enters graphic-symbol mode, and `KANA` toggles kana input.
//!
//! ```text
//! Row  Col (OUT1)  $4017 D1 (bit 0)  $4017 D2 (bit 1)  $4017 D3 (bit 2)  $4017 D4 (bit 3)
//! ---  ----------  ----------------  ----------------  ----------------  ----------------
//!  0   0           F8                RETURN            [                 ]
//!  0   1           KANA              R-SHIFT           ¥ (Yen)           STOP
//!  1   0           F7                @                 :                 ;
//!  1   1           _                 /                 -                 ^
//!  2   0           F6                O                 L                 K
//!  2   1           .                 ,                 P                 0
//!  3   0           F5                I                 U                 J
//!  3   1           M                 N                 9                 8
//!  4   0           F4                Y                 G                 H
//!  4   1           B                 V                 7                 6
//!  5   0           F3                T                 R                 D
//!  5   1           F                 C                 5                 4
//!  6   0           F2                W                 S                 A
//!  6   1           X                 Z                 E                 3
//!  7   0           F1                ESC               Q                 CTR (CTRL)
//!  7   1           L-SHIFT           GRPH              1                 2
//!  8   0           CLR/HOME          UP                RIGHT             LEFT
//!  8   1           DOWN              SPACE             DEL               INS
//!  9   0           — (always 1)      — (always 1)      — (always 1)      — (always 1)
//!  9   1           — (always 1)      — (always 1)      — (always 1)      — (always 1)
//! ```
//!
//! **Ghosting, rollover, and capacitive settling delay:** Real `HVC-007`
//! switch contacts lack per-key isolation diodes, so pressing three keys that
//! form three corners of a matrix rectangle can bridge the fourth corner
//! (phantom ghost press). Real `HVC-007` wiring also exhibits parasitic
//! capacitance that requires software wait loops (~12–16 CPU cycles after
//! `$05` reset and ~50 CPU cycles after selecting a column) before `$4017`
//! settles. Both Mesen2 and ares model direct, instantaneous switch contacts
//! without phantom ghost closures or RC settling lag (`consensus` for the
//! digital baseline; hardware characterization is tracked in `U-1175`, compare
//! SC-3000 `U-0522`). All 72 keys are independent contacts in the digital
//! model (full N-key rollover for held chords such as `L-SHIFT`, `R-SHIFT`,
//! `CTR`, `GRPH`, `KANA`, and `STOP`), matching `TopEmu`'s SC-3000 contact
//! contract (`crates/top-core/src/sms/io.rs`, `ADR-0015` Q-14). \[1]\[5]\[6]\[8]
//! (consensus for digital model, single-source for RC/ghosting notes).
//!
//! ## 4. Distinction from the Subor Keyboard (out of scope)
//!
//! Unlicensed Subor (`SB-218`/`SB-286`/`SB-97`) educational famiclone
//! keyboards (NES 2.0 IDs `$26`–`$28`) also use `$4016` `OUT0`–`OUT2` and
//! `$4017` D1–D4, but are **electrically and logically incompatible** with
//! `HVC-007` and are explicitly **out of scope** for `#862`/`#863`:
//!
//! - Subor uses a **13-row × 8-bit (104-position)** PC-style matrix (adding
//!   `F9`–`F12`, numpad, `Alt`, `CapsLock`, `Tab`, `End`, `PageUp`/`PageDown`,
//!   and an extended-keyboard presence bit at row 9, column 1, bit 0) with a
//!   completely different key assignment from `HVC-007`.
//! - Subor wraps `row` modulo `13` (not `10`), gates row increment on
//!   `OUT2 == 1`, resets both `row` and `column` on `OUT0` strobe, and returns
//!   `0x1E` (not `0x00`) on `$4017` when `OUT2 == 0`. \[4]\[5] (single-source
//!   Mesen2 `SuborKeyboard.h:40-128`).
//!
//! ## 5. Family BASIC Data Recorder (`HVC-008`) signal path and pass-through
//!
//! The `HVC-008` cassette recorder does not connect directly to the DA-15
//! port; it connects to two 3.5 mm mono jacks on `HVC-007` (`SAVE`/`MIC` and
//! `LOAD`/`EAR`). \[2]\[5]\[6] (consensus).
//!
//! - **Record output (`$4016` `OUT0`, shared with keyboard reset):** Writing
//!   `$4016` bit 0 (`OUT0`) drives the 1-bit cassette record line through a
//!   passive first-order high-pass filter (~100 Hz corner) and attenuator into
//!   the recorder's microphone input. Crucially, **`OUT0` reaches the tape
//!   record path regardless of `OUT2`**, so software can clear `OUT2 = 0` to
//!   disable keyboard matrix output on `$4017` and mute `$4016` D1 playback
//!   while bit-banging `OUT0` to write tape waveforms. Setting `OUT0 = 1`
//!   still asserts the keyboard's asynchronous row-0 reset simultaneously
//!   (harmless while the keyboard is disabled or not being polled). \[2]\[5]\[6]
//!   (consensus for unconditional `OUT0` pass-through, single-source for analog
//!   filter corner; `U-1177`).
//! - **Playback input (`$4016` D1, gated by `OUT2`):** Audio from the tape
//!   deck's earphone jack passes through `HVC-007`'s analog amplifier, ~800 Hz
//!   high-pass filter, and `CD4069` inverter/comparator stage onto DA-15 pin
//!   13 (`/P1 D1`), which the console inverts into `$4016` bit 1. Both Mesen2
//!   and ares gate `$4016` D1 playback on `OUT2 == 1`: when `OUT2 == 0`,
//!   `$4016` D1 reads `0` regardless of the tape waveform (matching the `NESdev`
//!   hardware note that clearing `OUT2` forces the ADC readback line to +5 V,
//!   inverted to logical `0` at the CPU). When no tape is playing (stopped or
//!   past end-of-tape), `$4016` D1 reads `0`. \[2]\[5]\[6] (consensus; analog
//!   thresholds tracked in `U-1177`).
//! - **Software-defined modulation rates (unframed 1-bit interface):** Neither
//!   `HVC-007` nor `HVC-008` implements a UART or fixed hardware baud rate;
//!   guest CPU timing loops synthesize and measure every pulse directly on the
//!   CPU clock grid:
//!   - *Family BASIC* (`v2.0A`/`v2.1A`/`v3.0`): software-timed square-wave
//!     FSK using tones near `2,100 Hz` and `4,200 Hz` (half-periods of roughly
//!     `426` and `213` NTSC CPU cycles, i.e., `~10,224` and `~5,112` NTSC
//!     half-master ticks).
//!   - *Castle Excellent*: `1,200 baud` CUTS (bit-reversed Kansas City
//!     Standard variant).
//!   - *Wrecking Crew* (and other level-editor titles): Sharp MZ-derived
//!     pulse-width modulation. \[2] (single-source; tolerance bounds tracked in
//!     `U-1178`).
//!
//! ### Emulator sampling-rate divergences
//!
//! ```text
//! Reference  Clock basis            Sample spacing                  Format & edge behaviour
//! ---------  ---------------------  ------------------------------  ----------------------------------------
//! Mesen2     CPU cycles             Fixed 88 CPU cycles / bit       Headerless LSB-first packed 1-bit stream
//!            (GetMasterClock())     (2,112 NTSC / 2,816 PAL /       (~20,338.33 Hz NTSC); WriteRam records
//!                                   2,640 Dendy half-master ticks)  only on $4016 writes with strict `> 88`,
//!                                                                   so trailing held levels before Stop are
//!                                                                   not flushed without a final $4016 write.
//! ares       Master clock           floor(f_master / f_tape) ticks  Externally framed `program.tape` with
//!            (6 × colorburst)       (default f_tape = 44,100 Hz ->  u64 samples; playback compares `> range/2`,
//!                                   ~487 master = 974 half-master   record writes `(range >> 1) + input`;
//!                                   NTSC ticks per sample)          steps continuously on a cooperative thread.
//! ```
//!
//! \[5]\[6] (Mesen2 `FamilyBasicDataRecorder.h:12,94-143`, `NesConsole.cpp:385-393`;
//! ares `famicom-data-recorder.cpp:11,16,56,84-119`, `system.cpp:50-73`).
//!
//! ### Deterministic tape boundary and `#863` save/load round-trip contract
//!
//! Follow `TopEmu`'s SC-3000 cassette boundary (`crates/top-core/src/sms/io.rs:107,1199-1215`,
//! `docs/adr/0015-sms-gg-family.md:542-552`) and the deterministic comparator-bitstream
//! implementation already proven for the Atari 2600 Supercharger
//! (`crates/top-a2600/src/cart/tape.rs:1-17,140-150,397-419` and
//! `crates/top-host-api/src/lib.rs:592-637`):
//!
//! 1. **1-bit comparator pulse buffer (`no_std`, zero floats):** Represent a
//!    loaded or recorded cassette image as an explicit `(sample_rate_hz: u32,
//!    len_samples: u64, bits: packed LSB-first [u8])` comparator stream,
//!    decoupled from any host audio thread or wall clock. Standard mono PCM
//!    `.wav` files convert deterministically at import via sign/midpoint
//!    comparator thresholding (matching `top-a2600`'s `Tape::from_wav`), while
//!    raw 88-CPU-cycle bitstreams (Mesen2 `.fbt` format) can be imported with
//!    an explicit rational sample period (`88 × cpu_ticks` per sample) rather
//!    than guessing from file length (`U-1178`).
//! 2. **Exact rational `DomainId::Nes` anchor arithmetic (zero cumulative
//!    drift):** Transport state stores `(mode: Stopped | Playing | Recording,
//!    anchor_tick: u64, anchor_sample: u64, last_out0: bool)`. Because NTSC
//!    `DomainId::Nes` has rational tick rate `f_tick = tick_num / tick_den`
//!    (`472,500,000 / 11 Hz` NTSC; `53,203,425 / 1 Hz` PAL/Dendy), compute the
//!    sample index at any tick `t >= anchor_tick` strictly from the anchor in
//!    `u128`:
//!    - Fixed Hz rate `R`: `delta = (u128(t - anchor_tick) * u128(R) * u128(tick_den)) / u128(tick_num)`.
//!    - Fixed CPU-cycle period `P_ticks` (e.g., `88 × 24 = 2,112` NTSC ticks):
//!      `delta = (t - anchor_tick) / P_ticks`.
//!    - This guarantees identical sample positions across uninterrupted,
//!      frame-split, and savestate-restored runs.
//! 3. **Continuous held-level recording and confirmed-only persistence:**
//!    During `Recording`, every `$4016` `OUT0` commit advances the recorded
//!    buffer through `t` by filling `[prev_sample, sample_at(t))` with the
//!    previously held `last_out0` level before updating `last_out0 = new_out0`.
//!    On `Stop` (or savestate capture), flush `[prev_sample, sample_at(t))`
//!    with `last_out0` so trailing pulse widths are never truncated (fixing
//!    Mesen2's write-only flush quirk). Per `ADR-0029`, commit recorded tape
//!    bytes to host storage only on confirmed session boundaries (never during
//!    speculative run-ahead or rewind).
//! 4. **Timestamped deck controls and savestate identity:** Transport commands
//!    (`Play`, `Record`, `Stop`, `Rewind`) enter `top-core` strictly as
//!    timestamped host events on `DomainId::Nes` (extending the `TapeKey` /
//!    `TapeStatus` pattern in `crates/top-host-api/src/lib.rs:592-637` with
//!    `Record`). Savestates persist transport mode, anchor tick/sample,
//!    `last_out0`, and any recorded working buffer; playback-only tapes bind
//!    their immutable base media SHA-256 into machine identity.
//! 5. **Mandatory `#863` acceptance round-trip:** An authored fixture records
//!    a known FSK/pulse sequence through `$4016` `OUT0` (testing both
//!    `OUT2 = 0` keyboard-disabled recording and `OUT2 = 1` playback), stops
//!    and rewinds, plays back through `$4016` D1 with `OUT2 = 1`, verifies
//!    `$4016` D1 reads `0` whenever `OUT2 = 0`, and recovers every encoded
//!    pulse/bit identically across straight, split, and savestate-restored
//!    execution. \[7]\[8] (`TopEmu` contract).
//!
//! ## 6. Famicom 3D System (`HVC-031` / `HVC-032`) shutter line and `#864` presentation
//!
//! Neither Mesen2 (`Core/NES/NesTypes.h:414`, `Famicom3dSystem = 0x1D`, marked
//! not supported yet) nor ares (`ares/fc/expansion/port.cpp:13`) implements
//! the Famicom 3D System. The hardware rules below derive from public `NESdev`
//! hardware documentation (`single-source`) paired with `TopEmu`'s proven SMS
//! `SegaScope` 3-D pipeline. \[3]\[5]\[6]\[9].
//!
//! - **Shutter output bit and exact eye polarity (`$4016` `OUT1`):**
//!   `HVC-032` monitors DA-15 pin 11 (`OUT1`, `$4016` write bit 1, committed
//!   at the APU get-to-put boundary):
//!   - **`OUT1 = 0` -> Left eye transparent (open), right eye opaque (closed).**
//!     The upcoming video field is rendered for the **left eye**.
//!   - **`OUT1 = 1` -> Right eye transparent (open), left eye opaque (closed).**
//!     The upcoming video field is rendered for the **right eye**.
//!   - **Critical polarity inversion vs SMS `SegaScope` 3-D:** On Master System
//!     (`crates/top-core/src/sms/bus.rs:657-661`, `crates/top-core/src/sms/io.rs:66,156-162`),
//!     `$FFF8–$FFFB` bit 0 `= 0` selects `ShutterEye::Right` and `1` selects
//!     `ShutterEye::Left`. Famicom `OUT1` is the **exact logical inverse**
//!     (`0 => Left`, `1 => Right`). Stage 2 (`#864`) must map `OUT1` through
//!     this inverted polarity before handing frames to the shared stereo
//!     compositor. \[3]\[9] (single-source for NES polarity, `TopEmu` repo fact
//!     for SMS polarity).
//! - **Electrical drive and headset connector (informational context):**
//!   `HVC-032` drives two 3.5 mm TRS headset jacks using the same pinout as
//!   `SegaScope` 3-D glasses (tip = left eye, ring = right eye, sleeve = ground)
//!   with ±10 V peak zero-DC AC waveforms (sustained DC damages liquid
//!   crystals). Optical liquid-crystal transition latency, static-`OUT1` DC
//!   shutoff, and mid-frame toggle artifacts are tracked in `U-1179` (compare
//!   SMS `U-0453`). `HVC-032` also provides a DA-15 pass-through connector;
//!   concurrent attachment of another `OUT1`-consuming device (such as
//!   `HVC-007`) is rejected in single-device DA-15 mode until pass-through
//!   arbitration is explicitly modeled (`U-1179`). \[3] (single-source).
//! - **Frame-boundary latching cadence vs `VBlank:`** Compatible titles (all
//!   eight official releases: *Tobidase Daisakusen*, *Highway Star*,
//!   *Falsion*, *JJ: Tobidase Daisakusen Part II*, *Attack Animal Gakuen*,
//!   *Famicom Grand Prix II: 3D Hot Rally*, *Fuuun Shourin Ken: Ankoku no
//!   Maou*, and *Cosmic Epsilon*) toggle `$4016` `OUT1` once per frame during
//!   `VBlank` (typically inside NMI or before scanline 0 rendering begins) to
//!   alternate left and right fields at 60.0988 Hz (~30.05 Hz per eye).
//!   - Core records live `shutter_eye: Option<ShutterEye>` whenever `OUT1` is
//!     committed while the Famicom 3D System is attached (initialized `None`
//!     at power-on until the first `$4016` write), and snapshots
//!     `picture_eye: Option<ShutterEye>` at active picture start `(line 0,
//!     dot 0)`, matching SMS's `sample_video` latch
//!     (`crates/top-core/src/sms/io.rs:571-574`,
//!     `crates/top-core/src/sms/mod.rs:2105-2115`).
//!   - Because ordinary Famicom controller polling writes `$01` then `$00` to
//!     `$4016` (`OUT1 = 0` continuously), a static `OUT1 = 0` stream never
//!     produces an opposite-eye field; `EyeHistory` therefore naturally falls
//!     back to raw 2D presentation during title screens, menus, or non-3D
//!     software without freezing or ghosting (`U-1179`). \[3]\[9] (single-source
//!     for `VBlank` cadence, `TopEmu` contract for `(0, 0)` latch).
//! - **Mapping to `TopEmu`'s SMS 3D presentation pipeline (`#864`):**
//!   All stereo compositing lives strictly in `top-session` downstream of
//!   canonical `NESV` v1 video digests (`EnhancementClass::FinalPresentation`),
//!   so core determinism, movie replay, and `NESV` hashes are unaffected by
//!   3D viewing options. Existing SMS 3D code provides:
//!   - `ShutterEye::{Right, Left}` (`crates/top-core/src/sms/io.rs:156-162`) —
//!     generalize or share without altering SMS's `Pod` representation
//!     (`Right = 0, Left = 1`).
//!   - `EyeHistory` (`crates/top-session/src/video/anaglyph.rs:7-155`) —
//!     stores the latest left and right rendered `Surface` buffers on the
//!     confirmed timeline with `MAX_EYE_AGE_FIELDS = 4`, pairing opposite eyes
//!     for `Anaglyph::{RedBlue, RedCyan, GreenMagenta}` in `Colour::{Original,
//!     Half}` (ITU-R BT.601-7 integer luma) with `EyeOrder::{Normal, Swapped}`,
//!     plus `present_monocular` (holds one full-colour eye when 3D glasses
//!     output is off while stereo pairs are active).
//!   - `SMS_3D_VIEWS` (`crates/top-session/src/settings.rs:1917-2013,2252-2314`) —
//!     exposes `anaglyph-red-blue`, `anaglyph-red-cyan`,
//!     `anaglyph-green-magenta`, `left`, `right`, `both` (alternating),
//!     `glasses` (`on`/`off` monocular), `swap_eyes`, and `anaglyph_colour`.
//!   - Speculative-frame isolation (`crates/top-session/src/sms.rs:238-252,832-890`) —
//!     never mutates `EyeHistory` during `ExecutionPhase::Speculative`
//!     (run-ahead / rewind), and clears history on reset, savestate load, or
//!     layout/mode changes.
//!   - **Gap for `#864` (`side-by-side` mode):** As audited on `origin/main`,
//!     `SMS_3D_VIEWS` and `crates/top-session/src/video/anaglyph.rs` implement
//!     anaglyph, monocular, single-eye, and alternating views, **but do not
//!     yet include a stereo `side-by-side` compositor** (side-by-side exists
//!     only for 32X debug views). Issue `#864` should add a shared stereo
//!     `side-by-side` mode alongside `EyeHistory`'s anaglyph modes (respecting
//!     `EyeOrder::{Normal, Swapped}` and `MAX_EYE_AGE_FIELDS = 4`, outputting
//!     left and right eye pictures side by side into a double-width or
//!     aspect-tagged stereo surface), keeping `NESV` v1 unchanged. \[7]\[9]
//!     (verified against `TopEmu` repository).
//!
//! # Known unknowns
//!
//! - `U-1175` — Family BASIC Keyboard (`HVC-007`) parasitic capacitance
//!   settling durations and diode-free multi-key matrix ghosting paths.
//! - `U-1176` — Family BASIC Keyboard (`HVC-007`) `OUT2 = 0` row-counter
//!   clock gating, simultaneous `OUT0`/`OUT1` edge precedence, and cold
//!   power-on row state.
//! - `U-1177` — Family BASIC Data Recorder (`HVC-008` via `HVC-007`) analog
//!   filter/comparator thresholds and `OUT2` gating of playback vs record.
//! - `U-1178` — Family BASIC Data Recorder (`HVC-008`) software speed/jitter
//!   tolerances and cross-emulator tape container interoperability.
//! - `U-1179` — Famicom 3D System (`HVC-031`/`HVC-032`) LCD switching
//!   latency, mid-frame or static `OUT1` behavior, and DA-15 pass-through
//!   contention.
//!
//! # References
//!
//! 1. `NESdev` community, [Family BASIC Keyboard](https://www.nesdev.org/wiki/Family_BASIC_Keyboard),
//!    [Expansion port](https://www.nesdev.org/wiki/Expansion_port), and
//!    [Controller reading](https://www.nesdev.org/wiki/Controller_reading).
//! 2. `NESdev` community, [Family BASIC Data Recorder](https://www.nesdev.org/wiki/Family_BASIC_Data_Recorder).
//! 3. `NESdev` community, [Famicom 3D System](https://www.nesdev.org/wiki/Famicom_3D_System)
//!    and [NES 2.0](https://www.nesdev.org/wiki/NES_2.0) (default expansion
//!    device byte 15).
//! 4. `NESdev` community, [Subor Keyboard](https://www.nesdev.org/wiki/Subor_Keyboard).
//! 5. Sour, [Mesen2 NES input peripherals](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2/Core/NES),
//!    `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`:
//!    `Core/NES/Input/FamilyBasicKeyboard.h:6-118`,
//!    `Core/NES/Input/FamilyBasicDataRecorder.h:9-153`,
//!    `Core/NES/Input/SuborKeyboard.h:6-129`,
//!    `Core/NES/NesControlManager.cpp:112,117,179-182,191-213,238-276`,
//!    `Core/NES/NesConsole.cpp:385-393,561-578`,
//!    `Core/NES/NesConstants.h:9-26`, and
//!    `Core/NES/NesTypes.h:414-425`.
//! 6. ares contributors, [Famicom expansion keyboard and data recorder](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558/ares/fc),
//!    `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`:
//!    `ares/fc/expansion/family-keyboard/family-keyboard.hpp:1-33`,
//!    `ares/fc/expansion/family-keyboard/family-keyboard.cpp:86-235`,
//!    `ares/fc/expansion/family-keyboard/famicom-data-recorder.cpp:1-155`,
//!    `ares/fc/expansion/port.cpp:8-27`,
//!    `ares/fc/cpu/memory.cpp:36-78`, and
//!    `ares/fc/system/system.cpp:50-73`.
//! 7. `TopEmu` contributors, NES system and architecture specifications:
//!    `crates/top-core/src/nes/mod.rs:1-425` (`S-NES-SYS`, `#508`),
//!    `docs/adr/0029-nes-family.md:50-75,115-165` (`ADR-0029`), and
//!    `crates/top-io/src/keyboard.rs:1-85`.
//! 8. `TopEmu` contributors, SC-3000 and deterministic cassette boundaries:
//!    `crates/top-core/src/sms/io.rs:107,1132-1236`,
//!    `docs/adr/0015-sms-gg-family.md:542-552`,
//!    `crates/top-a2600/src/cart/tape.rs:1-17,101-150,397-419`, and
//!    `crates/top-host-api/src/lib.rs:592-637`.
//! 9. `TopEmu` contributors, SMS `SegaScope` 3-D shutter and presentation
//!    pipeline:
//!    `crates/top-core/src/sms/io.rs:66,156-162,345-346,571-574`,
//!    `crates/top-core/src/sms/bus.rs:657-661`,
//!    `crates/top-core/src/sms/mod.rs:2105-2115`,
//!    `crates/top-session/src/video/anaglyph.rs:7-155`,
//!    `crates/top-session/src/settings.rs:1917-2013,2252-2314`, and
//!    `crates/top-session/src/sms.rs:238-252,832-890`.
//!
//! # Provenance
//!
//! Stage 1 researcher `gemini-4-neon`, issue `#862` (`S-NES-FAMIBASIC`),
//! M-NES epic `#353`. Researched Family BASIC Keyboard (`HVC-007`), Family
//! BASIC Data Recorder (`HVC-008`), Subor Keyboard out-of-scope distinction,
//! and Famicom 3D System (`HVC-031` / `HVC-032`) from public `NESdev`
//! documentation, pinned emulator sources (`Mesen2@b9fa69dd`,
//! `ares@f14ca405`), and `TopEmu` repository boundaries. Zero original or leaked
//! vendor source exposure. This Stage 1 researcher must hand implementation of
//! `#863` and `#864` to an independent Stage 2 implementer working strictly
//! from this specification and tests.
//!
//! The Stage 2 implementation fits the keyboard and deck on the RF and AV
//! Famicom profiles. The current timing-only Dendy profile declares no DA-15
//! wiring. Hosts select the device with NES 2.0 ID `$20` or `$23`, or through an
//! explicit Family BASIC configuration. The optional `NESK` continuation owns
//! the contacts, deck anchor and working cassette alongside the existing OUT
//! latches. Recorded and imported media share the digital cassette boundary in
//! `crate::cassette`. The working image holds 8,388,608 samples, and the head
//! stops advancing at its end. Hosts can export the packed waveform, or PCM
//! WAV for supported fixed-Hz images, at a confirmed field cut.
//!

use top_state::Pod;

/// Physical key contacts in row, nibble, then D1–D4 order.
///
/// The discriminant is the stable contact ID used in timestamped key events.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FamilyBasicKey {
    F8,
    Return,
    LeftBracket,
    RightBracket,
    Kana,
    RightShift,
    Yen,
    Stop,
    F7,
    At,
    Colon,
    Semicolon,
    Underscore,
    Slash,
    Minus,
    Caret,
    F6,
    O,
    L,
    K,
    Period,
    Comma,
    P,
    Digit0,
    F5,
    I,
    U,
    J,
    M,
    N,
    Digit9,
    Digit8,
    F4,
    Y,
    G,
    H,
    B,
    V,
    Digit7,
    Digit6,
    F3,
    T,
    R,
    D,
    F,
    C,
    Digit5,
    Digit4,
    F2,
    W,
    S,
    A,
    X,
    Z,
    E,
    Digit3,
    F1,
    Escape,
    Q,
    Control,
    LeftShift,
    Graph,
    Digit1,
    Digit2,
    ClearHome,
    Up,
    Right,
    Left,
    Down,
    Space,
    Delete,
    Insert,
}

impl FamilyBasicKey {
    pub const COUNT: u8 = 72;
}

/// Direct held contacts and the decade counter. The OUT pin levels live on the console.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct FamilyBasicMatrix {
    #[id(1)]
    contacts: [u8; 9],
    #[id(2)]
    row: u8,
}

impl FamilyBasicMatrix {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            contacts: [0; 9],
            row: 0,
        }
    }

    /// Apply committed pins, with OUT0 reset taking precedence over the OUT1 edge.
    pub fn commit(&mut self, previous: u8, pins: u8) {
        if pins & 1 != 0 {
            self.row = 0;
        } else if previous & 2 != 0 && pins & 2 == 0 {
            self.row = (self.row + 1) % 10;
        }
    }

    /// Set a held contact by its stable matrix ID.
    pub fn set_key(&mut self, contact: u8, pressed: bool) {
        if let Some(row) = self.contacts.get_mut(usize::from(contact / 8)) {
            let bit = 1 << (contact % 8);
            *row = (*row & !bit) | if pressed { bit } else { 0 };
        }
    }

    /// Logical D1–D4 levels at the CPU.
    #[must_use]
    pub fn read(&self, pins: u8) -> u8 {
        if pins & 4 == 0 {
            return 0;
        }
        let contacts = self
            .contacts
            .as_slice()
            .get(usize::from(self.row))
            .copied()
            .unwrap_or(0);
        let shift = (pins & 2) * 2;
        ((!contacts >> shift) & 0x0f) << 1
    }

    #[must_use]
    pub const fn valid(&self) -> bool {
        self.row < 10
    }
}

#[cfg(test)]
mod tests {
    use super::{FamilyBasicKey as K, FamilyBasicMatrix};

    const KEYS: [[K; 8]; 9] = [
        [
            K::F8,
            K::Return,
            K::LeftBracket,
            K::RightBracket,
            K::Kana,
            K::RightShift,
            K::Yen,
            K::Stop,
        ],
        [
            K::F7,
            K::At,
            K::Colon,
            K::Semicolon,
            K::Underscore,
            K::Slash,
            K::Minus,
            K::Caret,
        ],
        [
            K::F6,
            K::O,
            K::L,
            K::K,
            K::Period,
            K::Comma,
            K::P,
            K::Digit0,
        ],
        [K::F5, K::I, K::U, K::J, K::M, K::N, K::Digit9, K::Digit8],
        [K::F4, K::Y, K::G, K::H, K::B, K::V, K::Digit7, K::Digit6],
        [K::F3, K::T, K::R, K::D, K::F, K::C, K::Digit5, K::Digit4],
        [K::F2, K::W, K::S, K::A, K::X, K::Z, K::E, K::Digit3],
        [
            K::F1,
            K::Escape,
            K::Q,
            K::Control,
            K::LeftShift,
            K::Graph,
            K::Digit1,
            K::Digit2,
        ],
        [
            K::ClearHome,
            K::Up,
            K::Right,
            K::Left,
            K::Down,
            K::Space,
            K::Delete,
            K::Insert,
        ],
    ];

    #[test]
    fn every_key_closes_only_its_documented_contact() {
        for (key_row, keys) in KEYS.iter().enumerate() {
            for (key_column, key) in keys.iter().enumerate() {
                let mut matrix = FamilyBasicMatrix::cold();
                matrix.set_key(*key as u8, true);
                matrix.commit(0, 5);
                matrix.commit(5, 4);
                for row in 0..10 {
                    for (nibble, (previous, pins)) in [(6, 4), (4, 6)].into_iter().enumerate() {
                        if row != 0 || nibble != 0 {
                            matrix.commit(previous, pins);
                        }
                        let expected = if row == key_row && nibble == key_column / 4 {
                            0x1e ^ (2 << (key_column % 4))
                        } else {
                            0x1e
                        };
                        assert_eq!(matrix.read(pins), expected, "{key:?} at {row}:{nibble}");
                    }
                }
                matrix.commit(6, 4);
                assert_eq!(
                    matrix.read(4),
                    if key_row == 0 && key_column < 4 {
                        0x1e ^ (2 << key_column)
                    } else {
                        0x1e
                    }
                );
            }
        }
    }

    #[test]
    fn disabled_clock_reset_precedence_and_independent_contacts() {
        let mut matrix = FamilyBasicMatrix::cold();
        for key in [K::F8, K::Return, K::F7] {
            matrix.set_key(key as u8, true);
        }
        assert_eq!(matrix.read(0), 0);
        matrix.commit(0, 2);
        matrix.commit(2, 0); // Advances even while disabled.
        matrix.commit(0, 4);
        assert_eq!(matrix.read(4), 0x1c); // No phantom @.
        matrix.commit(4, 6);
        matrix.commit(6, 5); // Falling edge and reset at the same commit.
        assert_eq!(matrix.read(5), 0x18);
        matrix.commit(5, 7);
        matrix.commit(7, 5); // Held reset wins again.
        matrix.set_key(K::Return as u8, false);
        assert_eq!(matrix.read(5), 0x1c);
        matrix.commit(5, 7);
        matrix.commit(7, 4); // Releasing reset on a falling edge clocks row 1.
        assert_eq!(matrix.read(4), 0x1c);
    }
}
