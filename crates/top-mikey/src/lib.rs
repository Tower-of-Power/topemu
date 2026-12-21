// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx Mikey — system controller, timers, audio, LCD DMA and `ComLynx` UART (Lynx I / Lynx II "Hayato", C301719).
//!
//! # Used in
//!
//! - **Atari Lynx I** (1989, original Epyx "Handy" architecture): 68-pin PLCC
//!   custom VLSI Mikey integrating a 65SC02 CPU core (without Rockwell bit
//!   instructions), mono audio output, direct `MAPCTL` readback, and
//!   `MIKEYHREV = $01` (`single-source (Gearlynx)` \[1]\[6]).
//! - **Atari Lynx II** (1991, internal Atari redesign code-named **"Hayato"**,
//!   service part **C301719-001**, 68-pin PLCC): revised Mikey adding stereo
//!   per-channel attenuation and routing (`ATTEN_A–D`, `MPAN`, `MSTEREO`),
//!   inverted bit-7 `MAPCTL` readback (`(val | $70) ^ $80`), `MIKEYHREV = $02`,
//!   and a 65SC02 core with Rockwell `RMB`/`SMB`/`BBR`/`BBS` bit instructions
//!   (`hw-measured` for `MAPCTL` readback \[1]\[2]; `single-source (Gearlynx)`
//!   for `MIKEYHREV` and `REST` blanking \[1]).
//!
//! This crate specifies and implements **all Mikey subsystems outside the
//! 65SC02 CPU core** (the CPU core itself lives in `top-6502`; Suzy lives in
//! `top-suzy`).
//!
//! # Overview
//!
//! Mikey is the master system controller of the Atari Lynx. Driven by a single
//! `16,000,000 Hz` crystal (`62.5 ns` per master tick), it owns the system
//! clock tree, bus arbitration between CPU, Suzy, LCD DMA and DRAM refresh,
//! the `$FFF9` memory-map control latch (`MAPCTL`), and six integrated
//! peripheral blocks mapped into `$FD00–$FDFF` (`official` \[6], `consensus`
//! \[1]\[3]\[4]):
//!
//! - **Eight 8-bit countdown timers (`$FD00–$FD1F`)**: driven from a shared
//!   prescaler (`1, 2, 4, 8, 16, 32, 64 µs`) or fixed link chains
//!   (`T0 -> T2 -> T4` and the closed odd ring
//!   `T1 -> T3 -> T5 -> T7 -> Aud0 -> Aud1 -> Aud2 -> Aud3 -> T1`; `T6` is
//!   isolated). Timers 0, 2 and 4 have fixed hardware roles (LCD horizontal
//!   line, LCD vertical frame, and `ComLynx` UART baud).
//! - **Interrupt controller (`$FD80–$FD81`)**: 8-bit pending latch (`INTRST`
//!   write-1-to-clear, `INTSET` write-1-to-set) wired to Timers 0–3, 5–7 and
//!   the level-sensitive `ComLynx` UART (bit 4).
//! - **LCD DMA and display controller (`$FD92–$FD95`, `$FDA0–$FDBF`)**:
//!   `160×102` 4-bpp paletted framebuffer (`16` pens out of `4,096` 12-bit
//!   RGB444 colours), ten `8`-byte DMA bursts per visible line, preceding-line
//!   prefetch plus a one-off line-0 fetch, `PBKUP` `P4/H` pulse timing, and
//!   256-tick DRAM refresh arbitration.
//! - **Four LFSR audio channels (`$FD20–$FD3F`, plus Lynx II stereo
//!   `$FD40–$FD44`, `$FD50`)**: 12-bit XNOR-feedback shift register per channel
//!   with 9 selectable taps, direct (`±vol`) or saturating integrate mode,
//!   direct CPU DAC writes to `AUDnOUTVAL`, and Lynx II per-ear attenuation
//!   and muting.
//! - **`ComLynx` asynchronous UART (`$FD8C–$FD8D`)**: 11-bit frames over a single
//!   open-collector wired-AND line (producing local self-echo), Timer 4 ÷8
//!   baud clock (plus undocumented `MTEST0.4` 1 MHz turbo clock), parity /
//!   9th-bit mode, break generation/detection, and level-sensitive IRQ bit 4.
//! - **System control, parallel I/O and Suzy handshake (`$FD87`, `$FD8A–$FD8B`,
//!   `$FD90–$FD91`, `$FFF9`)**: cartridge address shift-register strobe and
//!   power latch (`SYSCTL1`), 5-bit bidirectional GPIO (`IODIR`/`IODAT`:
//!   `EXTPW`, `CAD`, `NOEXP`, `REST`, `AUDIN`/EEPROM), Suzy sleep/completion
//!   handshake (`CPUSLEEP`, `SDONEACK`), and `$FC00–$FFFF` overlay control
//!   (`MAPCTL`).
//!
//! **Clock tree and master tick rates (`16,000,000 Hz`, `1 tick = 62.5 ns`):**
//!
//! ```text
//! Subsystem / event                       Rate / period          Master ticks (16 MHz)
//! Master crystal                          16,000,000 Hz          1
//! CPU page-mode instruction fetch         4,000,000 Hz           4
//! CPU normal RAM/ROM/register cycle       3,200,000 Hz           5
//! Timer prescaler s = 0..6                1 MHz .. 15,625 Hz     16, 32, 64, 128, 256, 512, 1024
//! Timer/audio register arbitration ring   1,000,000 Hz           16 (slots 0..=11)
//! LCD pixel transfer (160 px/line)        1,333,333.33 Hz        12 (1,920 ticks active/line)
//! LCD DMA burst cadence (10/line)         83,333.33 Hz           192 (28-tick burst per 8 bytes)
//! PBKUP P4/H quantization step            266,666.67 Hz          60 (3.75 us)
//! Standalone DRAM refresh                 62,500 Hz              256 (4-tick stall when not coalesced)
//! Standard 60 Hz line (T0=158, 1 us)      6,289.31 Hz (159 us)   2,544 (624 non-active + 1,920 active)
//! Standard 60 Hz frame (T2=104, 105 ln)   59.898 Hz (16.695 ms)  267,120 (102 visible + 3 VBlank)
//! UART baud (normal, Timer 4)             f_T4 / ((BKUP+1) * 8)  8 * (TIM4BKUP + 1) * T4_period
//! UART baud (MTEST0.4 turbo)              1,000,000 bps          16 (1 us/bit)
//! ```
//!
//! **Outputs.** `top-mikey` is `#![no_std]` with zero floating-point
//! arithmetic. It emits: (a) a canonical `160×102` 12-bit RGB444 video frame
//! (before host presentation/rotation); (b) four signed 8-bit (`i8`) audio
//! channel stems plus Lynx I mono / Lynx II stereo attenuation parameters for
//! integer resampling and optional board LPF in `top-audio`; (c) resolved
//! open-collector `ComLynx` TX/break signals; (d) active-low CPU `/IRQ` and
//! CPU-sleep/bus-arbitration signals; and (e) cartridge shift/strobe/AUDIN
//! GPIO pins.
//!
//! **Evidence tags and single-author rule.** Confidence labels follow
//! `docs/process/CLEAN-ROOM.md` \[8]: `hw-measured` (backed by published
//! 100 MHz `DSLogic` hardware captures or console measurements), `official`
//! (Epyx / Atari Lynx Hardware Specification \[6]), `consensus` (at least two
//! independent accurate implementations agree — Gearlynx \[1] corroborated by
//! Felix \[3] and/or Holani \[4]), `single-source (Gearlynx)` (Gearlynx \[1]
//! alone, including claims shared only with same-author `lynx-tests` \[2]),
//! and `unknown` ([U-2210]..[U-2222], where Gearlynx \[1] is the
//! provisional contract).
//!
//! # Register / port map
//!
//! Mikey occupies `$FD00–$FDFF` whenever `MAPCTL` bit 1 is `0`, plus the
//! memory-map control latch `MAPCTL` at `$FFF9` (always decoded regardless of
//! `MAPCTL` bits `3..0`; `$FFF8` always accesses RAM) (`official` \[6],
//! `consensus` \[1]\[3]\[4]).
//!
//! Read/write column legend: `R/W` = readable and writable; `R` = read-only
//! (writes ignored); `W` = write-only (read returns value shown in `Readback`);
//! `W1C` = write-1-to-clear; `W1S` = write-1-to-set; `—` = unmapped hole.
//! Reset values follow Gearlynx \[1] (`single-source (Gearlynx)` unless noted;
//! see [U-2211], [U-2217], [U-2221]).
//!
//! ## 1. Timers 0–7 (`$FD00–$FD1F`)
//!
//! Base address for timer `n` (`0..=7`) is `$FD00 + 4*n` (`official` \[6],
//! `consensus` \[1]\[3]\[4]\[5]):
//!
//! ```text
//! Offset  Addr (n=0..7)  Name      Access  Reset  Bit fields (MSB .. LSB) / semantics
//! +0      $FD00+4n       TIMnBKUP  R/W     $00    7..0: Reload backup value (period = (BKUP+1) clocks)
//! +1      $FD01+4n       TIMnCTLA  R/W     $00    7:INT_EN (ignored on T4)  6:RESET_DONE (level!)
//!                                                 5:MAGMODE (legacy odd timers)  4:RELOAD_EN
//!                                                 3:COUNT_EN  2..0:CLK_SRC (0..6=1..64us, 7=LINK)
//! +2      $FD02+4n       TIMnCNT   R/W     $00    7..0: Live 8-bit down-counter (independent of BKUP)
//! +3      $FD03+4n       TIMnCTLB  R/W*    $00    7..4:0 (undoc, U-2212)  3:TIMER_DONE (sticky)
//!                                                 2:LAST_CLOCK  1:BORROW_IN (W 0->1 clocks once)
//!                                                 0:BORROW_OUT
//! ```
//!
//! `*` Writing `TIMnCTLB` with bit 1 rising (`0 -> 1` relative to current
//! `BORROW_IN`) triggers one software borrow-in step; stored bits are then
//! masked to `value & $08` (`TIMER_DONE` only) (`single-source (Gearlynx)` \[1]
//! `mikey_inline.h:781–790`, [U-2212]).
//!
//! ## 2. Audio channels 0–3 (`$FD20–$FD3F`)
//!
//! Base address for channel `c` (`0..=3`) is `$FD20 + 8*c` (`official` \[6],
//! `consensus` \[1]\[3]\[4]\[5]):
//!
//! ```text
//! Offset  Addr (c=0..3)  Name        Access  Reset  Bit fields (MSB .. LSB) / semantics
//! +0      $FD20+8c       AUDcVOL     R/W     $00    7..0: Signed 8-bit volume (-128..+127)
//! +1      $FD21+8c       AUDcSHFTFB  R/W     $00    7:TAP11  6:TAP10  5..0:TAP5..TAP0 (LFSR mask)
//! +2      $FD22+8c       AUDcOUTVAL  R/W     $00    7..0: Signed 8-bit DAC output (direct PCM writeable)
//! +3      $FD23+8c       AUDcL8SHFT  R/W     $00    7..0: LFSR state bits [7:0]
//! +4      $FD24+8c       AUDcTBACK   R/W     $00    7..0: Audio timer reload backup value
//! +5      $FD25+8c       AUDcCTL     R/W     $00    7:TAP7  6:RESET_DONE (level!)  5:INTEGRATE
//!                                                   4:RELOAD_EN  3:COUNT_EN  2..0:CLK_SRC (0..6, 7=LINK)
//! +6      $FD26+8c       AUDcCOUNT   R/W     $00    7..0: Audio timer live down-counter
//! +7      $FD27+8c       AUDcMISC    R/W*    $00    7..4:LFSR[11:8]  3:TIMER_DONE  2:LAST_CLOCK
//!                                                   1:BORROW_IN (W 0->1 clocks once)  0:BORROW_OUT
//! ```
//!
//! `*` Writing `AUDcMISC` with bit 1 rising triggers one audio borrow-in step;
//! stored bits are then masked to `value & $F8` (preserving `LFSR[11:8]` and
//! `TIMER_DONE`) and rebuild the 12-bit LFSR (`single-source (Gearlynx)` \[1]
//! `mikey_inline.h:906–921`, [U-2212]).
//!
//! ## 3. Lynx II stereo mixer (`$FD40–$FD50`)
//!
//! Present on Lynx II only; on Lynx I, reads return `$FD` and writes are
//! ignored (`single-source (Gearlynx)` \[1] `mikey_inline.h:931–987`,
//! [U-2211], [U-2217]):
//!
//! ```text
//! Addr    Name      Access (L2/L1)  Reset  Readback (L1)  Bit fields (MSB .. LSB)
//! $FD40   ATTEN_A   R/W / —         $00    $FD            7..4:CH0 Left (0..15)  3..0:CH0 Right (0..15)
//! $FD41   ATTEN_B   R/W / —         $00    $FD            7..4:CH1 Left (0..15)  3..0:CH1 Right (0..15)
//! $FD42   ATTEN_C   R/W / —         $00    $FD            7..4:CH2 Left (0..15)  3..0:CH2 Right (0..15)
//! $FD43   ATTEN_D   R/W / —         $00    $FD            7..4:CH3 Left (0..15)  3..0:CH3 Right (0..15)
//! $FD44   MPAN      R/W / —         $00    $FD            7..4:CH3..0 Left atten en  3..0:CH3..0 Right atten en
//! $FD45–  (unused)  —               —      $FF ($FD L1)   Unmapped hole (L1 returns $FD in $FD40..$FD50)
//! $FD4F
//! $FD50   MSTEREO   R/W / —         $00    $FD            7..4:CH3..0 Left DISABLE (1=off)  3..0:CH3..0 Right DISABLE
//! $FD51–  (unused)  —               —      $FF            Unmapped hole (writes ignored)
//! $FD7F
//! ```
//!
//! ## 4. Interrupts, system control, I/O, UART, display and test (`$FD80–$FDFF`)
//!
//! ```text
//! Addr         Name        Access    Reset  WO/Rd   Bit fields (MSB .. LSB) / semantics
//! $FD80        INTRST      R / W1C   $00    pending R: irq_pending[7:0]; W: irq_pending &= !val (re-levels UART)
//! $FD81        INTSET      R / W1S   $00    pending R: irq_pending[7:0]; W: irq_pending |= val
//! $FD82–$FD83  (unused)    —         —      $FF     Unmapped hole (writes ignored)
//! $FD84        MAGRDY0     R         $00    $00     Legacy magnetic tape channel 0 ready (unused, reads $00)
//! $FD85        MAGRDY1     R         $00    $00     Legacy magnetic tape channel 1 ready (unused, reads $00)
//! $FD86        AUDIN       R         $80    $80     Audio ADC input (unused in Lynx, reads $80)
//! $FD87        SYSCTL1     W         $02    $80     7..2:-  1:POWERON (0=power off)  0:CART_ADDR_STROBE (0->1 shifts)
//! $FD88        MIKEYHREV   R         $01/$02 rev    Hardware revision: $01 = Lynx I, $02 = Lynx II (writes ignored)
//! $FD89        MIKEYSREV   W         $00    $FF     Software revision (unused/write-only, reads $FF)
//! $FD8A        IODIR       W         $00    $FF     7..5:-  4..0:GPIO direction (0=input, 1=output) for IODAT[4:0]
//! $FD8B        IODAT       R/W       $00    pins    4:AUDIN  3:REST  2:NOEXP  1:CAD  0:EXTPW (see §7.1)
//! $FD8C        SERCTL      R / W*    $A0*   status  W: 7:TXINTEN 6:RXINTEN 5:0 4:PAREN 3:RESETERR 2:TXOPEN 1:TXBRK 0:PAREVEN
//!                                                   R: 7:TXRDY   6:RXRDY   5:TXEMPTY 4:PARERR 3:OVERRUN 2:FRAMERR 1:RXBRK 0:PARBIT
//! $FD8D        SERDAT      R / W*    $00    rx_data W: load TX holding/shifter; R: pop RX head byte
//! $FD8E–$FD8F  (unused)    —         —      $FF     Unmapped hole (writes ignored)
//! $FD90        SDONEACK    W         $00    $FF     Any write clears suzy_done_pending latch
//! $FD91        CPUSLEEP    W         $00    $FF     Write $00 halts CPU for Suzy if busy & bus-en & !done & !irq
//! $FD92        DISPCTL     W         $00    $FF     7..4:0  3:COLOR  2:FOURBIT  1:FLIP  0:DMA_ENABLE
//! $FD93        PBKUP       W         $00    $FF     7..0: LCD P4/H pulse backup (60-tick grid)
//! $FD94        DISPADRL    W         $00    $FF     7..0: Display buffer address low byte (bits [1:0] masked on latch)
//! $FD95        DISPADRH    W         $00    $FF     7..0: Display buffer address high byte
//! $FD96–$FD97  (unused)    —         —      $FF     Unmapped hole (writes ignored)
//! $FD98        (undoc)     R         —      $FD     Undocumented address returning $FD (U-2211)
//! $FD99–$FD9B  (unused)    —         —      $FF     Unmapped hole (writes ignored)
//! $FD9C        MTEST0      W         $00    $FF     4:UART_TURBO (1 = 1 MHz UART clock, U-2219); other bits unused
//! $FD9D        MTEST1      W         $00    $FF     Mikey test register 1 (unused, reads $FF)
//! $FD9E        MTEST2      W         $00    $FF     Mikey test register 2 (unused, reads $FF; see §9 divergence table)
//! $FD9F        (unused)    —         —      $FF     Unmapped hole (writes ignored)
//! $FDA0–$FDAF  GREEN0–F    R/W       $0F    & $0F   7..4:0 (masked on read)  3..0: Pen 0..15 Green (0..15)
//! $FDB0–$FDBF  BLUERED0–F  R/W       $FF    full    7..4: Pen 0..15 Blue (0..15)  3..0: Pen 0..15 Red (0..15)
//! $FDC0–$FDFF  (unused)    —         —      $FF     Unmapped hole (note: Gearlynx $FDC0–$FDC4 debug ports are emu-only)
//! ```
//!
//! `*` `SERCTL` has separate read (status) and write (control) bit layouts; at
//! reset, control bits are `$00` and status reads `$A0` (`TXRDY=1`, `TXEMPTY=1`,
//! all other bits `0`) (`consensus` \[1]\[4]).
//!
//! ## 5. Memory map control (`$FFF9` `MAPCTL` and `$FFF8`)
//!
//! ```text
//! Addr   Name     Access  Reset  Bit fields (MSB .. LSB) / semantics
//! $FFF8  (RAM)    R/W     RAM    Always accesses DRAM regardless of MAPCTL bits [3:0] (consensus [1][3])
//! $FFF9  MAPCTL   R/W     $00    W: 7:SEQUENTIAL_DISABLE (0=page mode on, 1=off)  6..4:unused
//!                                   3:VECTORS_RAM ($FFFA–$FFFF)  2:ROM_RAM ($FE00–$FFF7)
//!                                   1:MIKEY_RAM ($FD00–$FDFF)    0:SUZY_RAM ($FC00–$FCFF)
//!                                R (Lynx I):  written MAPCTL value verbatim (hw-measured [1][2])
//!                                R (Lynx II): (written MAPCTL | $70) ^ $80  (hw-measured [1][2])
//! ```
//!
//! Writes to `$FFF9` are decoded by both Mikey and Suzy, while only Mikey
//! drives reads of `$FFF9` (`official` \[6], `hw-measured` \[2]
//! `lynx-page-mode.md:88–103`). When a bit in `MAPCTL[3:0]` is `0`, the
//! corresponding hardware or 512-byte boot ROM overlay is visible; when `1`,
//! the underlying 64 KiB DRAM is visible (`consensus` \[1]\[3]\[4]\[5]). Even
//! while boot ROM is mapped (`bit 2 = 0`), writes to `$FE00–$FFF7` pass
//! through to underlying DRAM in Gearlynx (`memory_inline.h:195–204`) and
//! Holani (`lynx.rs:141`), whereas Felix ignores writes to ROM
//! (`Core.cpp:768–773`). Provisional contract: writes pass through to
//! underlying DRAM (Gearlynx \[1]).
//!
//! # Behaviour and quirks
//!
//! ## 1. Timers 0–7, shared prescaler and register arbitration
//!
//! 1. **Prescalers and `(N + 1)` countdown period.** Each timer `0..=7` and
//!    audio channel `0..=3` shares the same countdown architecture. Bits `[2:0]`
//!    of `TIMnCTLA` / `AUDcCTL` select either one of seven crystal-derived
//!    clock sources (`s = 0..=6`, period `2^s µs = 16 * 2^s` master ticks:
//!    `16, 32, 64, 128, 256, 512, 1024` ticks) or `s = 7` (linked mode, clocked
//!    by a fixed predecessor) (`official` \[6], `consensus` \[1]\[3]\[4]\[5]).
//!    On each input clock, if `CNT > 0` the counter decrements by 1; if
//!    `CNT == 0` a **terminal borrow** occurs. Starting from `N` therefore
//!    requires `N + 1` input clocks, and a reloading timer with backup `N` has
//!    steady-state period `T = (N + 1) * 2^s µs` (`official` \[6], `consensus`
//!    \[1]\[3]\[4]).
//! 2. **Shared 1024-tick prescaler and empirical tap phases.** Hardware uses a
//!    single free-running prescaler shared across all timers and audio channels
//!    rather than resetting a divider per timer (`official` \[6] notes first
//!    interval spans `N` to `N + 1` periods; `single-source (Gearlynx)` \[1]
//!    `mikey.h:277`, `mikey.cpp:718`, `mikey_inline.h:1045–1120`, [U-2210]).
//!    In the provisional contract (Gearlynx \[1]):
//!    - A 10-bit shared prescaler phase (`0..=1023`) increments once per master
//!      tick, initialized on cold reset to a seeded value in `1..=7`.
//!    - The seven prescaler domains fire when `phase mod period == tap`:
//!
//!      ```text
//!      Selector s   Period (us)   Period (ticks)   Fire condition (phase mod period)
//!      0            1             16               phase & 15   == 1
//!      1            2             32               phase & 31   == 17
//!      2            4             64               phase & 63   == 56
//!      3            8             128              phase & 127  == 120
//!      4            16            256              phase & 255  == 120
//!      5            32            512              phase & 511  == 376
//!      6            64            1024             phase & 1023 == 897
//!      ```
//!
//!    - When a domain fires, all enabled units (`COUNT_EN = 1`) attached to
//!      that selector are clocked in ascending slot order (`Timers 0..=7`, then
//!      `Audio 0..=3`). Because the phase is global, enabling Timer A before
//!      Timer B on the same prescaler guarantees Timer B cannot fire strictly
//!      before Timer A (`single-source (Gearlynx)` \[1]\[2] `timers2/tests.s:321–393`).
//! 3. **16-tick round-robin register-access arbitration.** Mikey services its
//!    12 timer/audio blocks (`slots 0..=7` for Timers 0–7, `slots 8..=11` for
//!    Audio 0–3) in a 16-tick cycle (`single-source (Gearlynx)` \[1]
//!    `mikey_inline.h:692–710,801–836`, [U-2210]). Any CPU read or write to
//!    `$FD00–$FD3F` stalls until the low 4 bits of the shared prescaler phase reach that unit's
//!    slot index `slot`, adding `(slot - phase) & $0F` bus wait ticks on top of
//!    the normal 5-tick CPU cycle, and synchronizes Mikey up to that exact tick
//!    before performing the access. (Non-timer Mikey registers at `$FD40–$FDFF`
//!    incur 0 extra arbitration ticks — a normal 5-tick access.) Felix \[3]
//!    approximates this with `(timer * 16 / 12)` (`Mikey.cpp:113–133`); Holani
//!    \[4] uses fixed delays (`12` read / `5` write, `consts.rs:32–35`).
//! 4. **Linked timer topology (two chains).** Setting `CLK_SRC = 7` clocks a
//!    unit from its fixed predecessor's terminal borrow (`official` \[6],
//!    `consensus` \[1]\[4]\[5]; Felix \[3] mistakenly links Audio 3 to Timer 0
//!    instead of Timer 1 at `Mikey.cpp:101`):
//!
//!    ```text
//!    Even / display / UART chain:
//!      Timer 0  -->  Timer 2  -->  Timer 4
//!
//!    Odd / audio closed ring:
//!      Timer 1  -->  Timer 3  -->  Timer 5  -->  Timer 7
//!         ^                                         |
//!         |                                         v
//!      Audio 3  <--  Audio 2  <--  Audio 1  <--  Audio 0
//!
//!    Isolated:
//!      Timer 6  (no linked input, no linked output)
//!    ```
//!
//!    Timer 0 and Timer 6 have no linked input (`CLK_SRC = 7` never receives
//!    linked ticks); Timer 4 and Timer 6 have no linked output (`official` \[6],
//!    `consensus` \[1]\[4]). When a predecessor borrows out, it queues a
//!    pending tick on its successor and immediately raises the successor's
//!    `BORROW_IN` flag; the successor consumes queued ticks when the 16-tick
//!    phase next hits its slot `0..=11` (`single-source (Gearlynx)` \[1]
//!    `mikey_inline.h:1126–1139,1340–1392`).
//! 5. **One-shot mode, reload mode, and the `TIMER_DONE` stall silicon bug.**
//!    - On terminal borrow (`CNT == 0`), `TIMER_DONE` (`CTLB.3`) is set and
//!      remains sticky until cleared by software (`official` \[6], `consensus`
//!      \[1]\[4]).
//!    - If `RELOAD_EN` (`CTLA.4`) is `1`, `CNT` reloads from `BKUP` and
//!      counting continues even while `TIMER_DONE` stays `1` (`consensus`
//!      \[1]\[4]).
//!    - If `RELOAD_EN` is `0` (one-shot), `CNT` stays at `0`. **Hardware bug:**
//!      a non-reloading timer is completely blocked from counting or borrowing
//!      whenever `TIMER_DONE == 1` (`official` \[6], `consensus` \[1]\[4]
//!      `mikey_inline.h:1285,1319`, `timers/mod.rs:146–149`). Software must
//!      clear `TIMER_DONE` before starting or restarting a one-shot timer.
//!      Clearing `TIMER_DONE` while a one-shot timer is enabled at `CNT == 0`
//!      causes another terminal borrow on the next input clock.
//! 6. **`RESET_DONE` (`CTLA.6`) level-triggered silicon bug.** Bit 6 of
//!    `TIMnCTLA` / `AUDcCTL` was designed as a pulse clear for `TIMER_DONE`
//!    but is wired as a **level** (`official` \[6], `consensus` \[1]\[4]).
//!    Writing `CTLA.6 = 1` clears `TIMER_DONE` immediately, and keeping bit 6
//!    high clears `TIMER_DONE` on every subsequent clock/service step. In
//!    one-shot mode at `CNT == 0`, leaving `RESET_DONE = 1` defeats the
//!    `TIMER_DONE` stop gate and fires a terminal borrow (and IRQ) on every
//!    input clock. Clearing `TIMER_DONE` by writing `$00` to `TIMnCTLB` avoids
//!    the hazard.
//! 7. **`BORROW_IN`, `BORROW_OUT`, `LAST_CLOCK` and software `CTLB.1` strobe.**
//!    In the provisional contract (Gearlynx \[1] `mikey_inline.h:781–790,
//!    1152–1193,1334–1445`, [U-2212]):
//!    - `BORROW_IN` (`CTLB.1`) is set when a unit receives a clock/link tick;
//!      `BORROW_OUT` (`CTLB.0`) is set on terminal borrow. Both expire (clear
//!      via `&= $FC`) when the low 4 bits of the shared prescaler phase next pass the unit's
//!      slot `0..=11`.
//!    - `LAST_CLOCK` (`CTLB.2`) updates only on non-linked (`CLK_SRC < 7`)
//!      units: cleared on decrement (`CNT > 0`), set on terminal borrow.
//!    - Writing `CTLB` with bit 1 transitioning `0 -> 1` injects one immediate
//!      software borrow-in (decrementing `CNT`, or executing terminal borrow
//!      with link propagation and IRQ if `CNT == 0`), even if `COUNT_EN = 0`.
//!      Afterward, stored `TIMnCTLB` keeps only `value & $08` (`AUDcMISC`
//!      keeps `value & $F8`). Read-modify-write instructions on `CTLB` are
//!      hazardous because reading a live `BORROW_IN = 1` and writing it back
//!      can spuriously clock the timer (`official` \[6]).
//! 8. **Mid-count writes to `BKUP`, `CTLA`, and `CNT`.** `BKUP` and `CNT` are
//!    independent latches: writing `BKUP` updates the next reload value (and
//!    recomputes LCD line length for Timer 0 or audio cutoff for audio
//!    channels) without touching `CNT`; writing `CNT` overwrites the current
//!    count without resetting the shared prescaler phase (`single-source
//!    (Gearlynx)` \[1] `mikey_inline.h:725–780`, [U-2213]). Writing `CTLA`
//!    clears queued `internal_pending_ticks` only when `CLK_SRC` changes or
//!    `COUNT_EN` rises `0 -> 1`, preserving prescaler phase.
//! 9. **Fixed hardware roles of Timers 0, 2 and 4.**
//!    - **Timer 0 (horizontal-line timer)**: terminal borrow marks Horizontal Blank /
//!      start of a new display line and clocks linked Timer 2 (`consensus`
//!      \[1]\[3]\[4]\[5]).
//!    - **Timer 2 (vertical-frame timer)**: counts lines per frame (linked to Timer 0),
//!      governs `VBlank`, `REST`, and `DISPADR` latching, and clocks linked
//!      Timer 4 (`consensus` \[1]\[3]\[4]\[5]).
//!    - **Timer 4 (UART baud timer)**: terminal borrow clocks the `ComLynx` UART
//!      ÷8 baud prescaler (unless `MTEST0.4` turbo mode is enabled). **`TIM4CTLA`
//!      bit 7 (`INT_EN`) is NOT wired to the interrupt controller** — IRQ bit 4
//!      is driven exclusively by the UART (`SERCTL[7:6]`) (`official` \[6],
//!      `consensus` \[1]\[4]\[5]).
//!
//! ## 2. Interrupt controller (`INTRST` `$FD80`, `INTSET` `$FD81`)
//!
//! 1. **Bit-to-source wiring.** Both `$FD80` (`INTRST`) and `$FD81` (`INTSET`)
//!    read back the same 8-bit `irq_pending` latch (`official` \[6],
//!    `consensus` \[1]\[3]\[4]\[5]):
//!
//!    ```text
//!    Bit  Mask  Source        Enable mask bit(s)              Trigger type
//!    0    $01   Timer 0       TIM0CTLA.7                      Edge (terminal borrow)
//!    1    $02   Timer 1       TIM1CTLA.7                      Edge (terminal borrow)
//!    2    $04   Timer 2       TIM2CTLA.7                      Edge (terminal borrow)
//!    3    $08   Timer 3       TIM3CTLA.7                      Edge (terminal borrow)
//!    4    $10   ComLynx UART  SERCTL.7 (TX) | SERCTL.6 (RX)   Level-sensitive + latched
//!    5    $20   Timer 5       TIM5CTLA.7                      Edge (terminal borrow)
//!    6    $40   Timer 6       TIM6CTLA.7                      Edge (terminal borrow)
//!    7    $80   Timer 7       TIM7CTLA.7                      Edge (terminal borrow)
//!    ```
//!
//! 2. **Write-1-to-clear (`INTRST`) and write-1-to-set (`INTSET`).** Writing
//!    `val` to `$FD80` executes `irq_pending &= !val`, then immediately
//!    re-evaluates the level-sensitive UART condition (if `(TXINTEN && TXRDY)
//!    || (RXINTEN && RXRDY)` is still true, bit 4 immediately re-latches to `1`)
//!    (`consensus` \[1]\[3], `mikey_inline.h:265–270`, `Mikey.cpp:495–505`).
//!    Writing `val` to `$FD81` executes `irq_pending |= val` (`consensus`
//!    \[1]\[3]\[4]\[5]), allowing software-triggered interrupts if the
//!    corresponding mask bit is enabled.
//! 3. **Masking and independence from `TIMER_DONE`.** The effective IRQ line
//!    asserted to the 65SC02 is `(irq_pending & irq_mask) != 0`, where
//!    `irq_mask` holds `TIMnCTLA.7` for `n != 4` and `(SERCTL.7 | SERCTL.6)`
//!    for bit 4 (`single-source (Gearlynx)` \[1] `mikey_inline.h:460–463,
//!    766–772,1640–1647`). Clearing `TIMnCTLA.7` masks an already-pending bit
//!    without clearing `irq_pending`; clearing `INTRST` does not clear
//!    `TIMnCTLB.3` (`TIMER_DONE`); and clearing `TIMER_DONE` does not clear
//!    `irq_pending` (`official` \[6], `single-source (Gearlynx)` \[1]\[2]).
//!    When `irq_pending & irq_mask` becomes non-zero while the CPU is asleep
//!    (`CPUSLEEP`), Mikey wakes the CPU **even if the 65SC02 `I` flag is set**
//!    (`official` \[6], `consensus` \[1]\[3]\[4], [U-2220]).
//!
//! ## 3. LCD DMA, timing, `PBKUP`, `DISPADR`, `DISPCTL` and DRAM refresh
//!
//! 1. **Standard frame and variable `TIM2BKUP` geometry.** Standard software
//!    sets `TIM0BKUP = 158` (`1 µs` source -> `159 µs = 2,544` ticks/line),
//!    `TIM2BKUP = 104` (linked to Timer 0 -> `105` lines/frame = `16.695 ms`,
//!    `59.898 Hz`), and `PBKUP = 41` (`official` \[6], `hw-measured` \[1]\[2]
//!    `lynx-video-timing.md:14–28`). For arbitrary `TIM2BKUP >= 3`:
//!    `total_lines = TIM2BKUP + 1`, `visible_lines = min(102, TIM2BKUP - 2)`,
//!    and `vblank_lines = total_lines - visible_lines` (minimum `3` `VBlank`
//!    lines; values `> 104` add `VBlank` lines, values `< 104` reduce visible
//!    lines and blank lines `visible_lines..102`; `TIM2BKUP <= 2` yields no
//!    visible lines) (`hw-measured` \[1]\[2] `lynx-video-timing.md:236–254`,
//!    `mikey.cpp:838–864`).
//! 2. **Line-by-line `VBlank` and `DISPADR` / `REST` state transitions.** At
//!    each Timer 0 terminal borrow (after draining remaining pixels
//!    of the ending line), Mikey inspects `TIM2CNT` (`counter`) and `TIM2BKUP`
//!    (`backup`), with `first_visible = (backup >= 104) ? 102 : (backup - 2)`
//!    (`single-source (Gearlynx)` \[1] `mikey.cpp:829–901`, partially
//!    `hw-measured` \[2] `lynx-video-timing.md:31–44`):
//!
//!    ```text
//!    Timer 2 counter       Phase / line         Mikey actions at Timer 0 borrow
//!    counter == 0          VBlank line 0        Enter VBlank; REST = 1; publish frame-ready;
//!                                               clear lines [visible..102) if backup < 104;
//!                                               on Lynx I blank whole frame if REST stayed forced low;
//!                                               record whether REST was released (not forced low).
//!    counter == backup     VBlank line 1        REST = 0 (vertical sync / rest pulse active).
//!    counter == backup-1   VBlank line 2        Latch display address = DISPADR & $FFFC (4-byte aligned).
//!    first_vis >= cnt >= 1 Visible line 0..101  visible_line = first_visible - counter:
//!                                                 line 0: perform one-off initial line-zero DMA fetch; exit VBlank.
//!                                                 line 1: REST = 1.
//!                                                 all visible lines: reset visible-line scan state.
//!    ```
//!
//!    Because `DISPADR` is latched on the third `VBlank` line (one line before
//!    visible line 0) and masked with `$FFFC`, writes to `DISPADRL`/`DISPADRH`
//!    during active scan take effect on the **next** frame (`official` \[6],
//!    `consensus` \[1]\[3]\[4]).
//! 3. **Horizontal timing, 10 DMA groups, preceding-line prefetch and line-0
//!    fetch.** Every visible line ends with a fixed `1,920`-tick (`120 µs`)
//!    active LCD transfer divided into `10` groups (`G0..G9`) of `192` ticks
//!    (`16` pixels at `12` ticks/pixel), preceded by a horizontal non-active
//!    gap `rendering_offset = max(0, line_cycles - 1920)` (`624` ticks / `39 µs`
//!    at standard `159 µs`) (`hw-measured` \[1]\[2] `lynx-video-timing.md:47–83`,
//!    `lcd_screen_inline.h:106–113`, corroborated on `192`/`12`/`10` by
//!    Holani \[4] `consts.rs:41–44`):
//!    - **Double-buffered 32-nibble pen FIFO:** Each DMA burst reads `8` bytes
//!      (`16` 4-bit pens) into alternating halves (`0..15`, `16..31`) of
//!      Mikey's 32-pen buffer while LCD shift-out reads the other half.
//!    - **Line-0 special fetch:** Because visible line 0 has no preceding
//!      visible line, Mikey executes an immediate one-off 8-byte DMA fetch
//!      (initial line-zero fetch) at the Timer 0 borrow starting visible line 0, loading
//!      line 0's `G0` (`pixels 0..15`) before the leading gap (`hw-measured`
//!      \[1]\[2] `lynx-video-timing.md:78–83`, `lcd_screen_inline.h:91–104`).
//!    - **Regular bursts and preceding-line prefetch:** During each visible
//!      line, `10` regular DMA bursts fire at `rendering_offset + 12 + 192*k`
//!      (`k = 0..=9`), approximately `8–12` ticks after group `Gk` starts
//!      shifting out (`hw-measured` \[1]\[2] `lynx-video-timing.md:72–77,178–209`).
//!      Burst `k = 0..8` fetches `G(k+1)` of the current line; burst `k = 9`
//!      (during `G9`, `pixels 144..159`) **prefetches `G0` of the next visible
//!      line**. Thus a CPU/Suzy framebuffer write alters pixels in group `Gn`
//!      only if it lands in DRAM before the burst that fetches `Gn`!
//!    - **Burst bus cost:** Each enabled 8-byte DMA burst takes `28` master
//!      ticks (`consensus` \[1]\[4] `lcd_screen.h:98`, `consts.rs:40`; Felix
//!      \[3] uses `34` ticks = `6*4 + 2*5`, [U-2214]). Video DMA holds the
//!      highest bus priority and steals cycles from CPU or Suzy (Suzy may
//!      overlap internal FIFO work and can take up to `40` ticks documented
//!      worst-case to release the bus, `official` \[6], `suzy_inline.h:76–198`).
//! 4. **`PBKUP` (`$FD93`) and `P4/H` pulse.** `PBKUP` does **not** alter line
//!    length, active transfer duration (`1,920` ticks), or pixel spacing (`12`
//!    ticks); it positions Mikey's physical `P4/H` pin on a `60`-tick (`3.75 µs`)
//!    grid using the official Epyx formula (`official` \[6], `hw-measured`
//!    \[1]\[2] `lynx-video-timing.md:102–157`):
//!    `PBKUP = floor((line_ticks - 8) / 60) - 1` (e.g. `41` at `2,544` ticks /
//!    60 Hz, `49` at `3,040` ticks / 50 Hz, `32` at `2,032` ticks / 75 Hz).
//!    On real LCD glass, an overly high `PBKUP` pushes `P4/H` past line end
//!    (black screen) and an overly low `PBKUP` causes driver desync
//!    ([U-2214]).
//! 5. **`DISPCTL` (`$FD92`) bits.**
//!    - **Bit 0 (`DMA_ENABLE`)**: `1` enables RAM fetches during LCD DMA bursts;
//!      `0` suppresses RAM reads (and bus stealing) and fills the pen buffer
//!      with pen `0` (blanking the display to palette entry 0) (`official` \[6],
//!      `single-source (Gearlynx)` \[1] `lcd_screen_inline.h:150–178`,
//!      [U-2214]).
//!    - **Bit 1 (`FLIP`)**: `0` scans framebuffer upward from the latched display address,
//!      high nibble (`byte >> 4`) first then low nibble (`byte & $0F`),
//!      advancing address by `+8` per burst. `1` starts the initial line-zero DMA fetch at
//!      `latched_dispadr | $0003` (software sets `DISPADR` to the last 4-byte
//!      aligned word of the framebuffer), reads bytes downward (`addr - i`),
//!      emits low nibble (`byte & $0F`) first then high nibble (`byte >> 4`),
//!      and steps address by `-8` per burst (`official` \[6], `consensus`
//!      \[1]\[4]\[5], `lcd_screen_inline.h:97–184`).
//!    - **Bits 2 (`FOURBIT`) and 3 (`COLOR`)**: Required to be `1` for normal
//!      4-bpp colour LCD output (standard boot value `$0D` normal / `$0F`
//!      flipped). Behaviour when cleared is undocumented and unmodelled across
//!      all references (`official` \[6], [U-2214]).
//! 6. **DRAM refresh arbitration.** DRAM requires periodic refresh every `256`
//!    master ticks (`16 µs`). In Gearlynx \[1] (`mikey.h:283–284`,
//!    `mikey.cpp:835`, `mikey_inline.h:2041–2053`, [U-2216]), the refresh
//!    counter resets on every Timer 0 borrow; on active visible lines with
//!    `DISPCTL.0 = 1`, refresh is coalesced with the 192-tick LCD DMA bursts
//!    (no extra stall), whereas during `VBlank` or when `DISPCTL.0 = 0`, each
//!    `256`-tick expiry injects a `4`-tick bus stall. (Holani \[4] injects `5`
//!    ticks every `256` ticks on `M6502_SYNC`; Felix \[3] and MAME \[5] omit
//!    standalone refresh.)
//!
//! ## 4. Palette (`GREEN0–F` `$FDA0–$FDAF`, `BLUERED0–F` `$FDB0–$FDBF`)
//!
//! 1. **Bit widths and readback.** Each pen `0..=15` has a 12-bit RGB444 colour
//!    split across two registers (`official` \[6], `consensus` \[1]\[3]\[4]\[5]):
//!    - `GREENn` (`$FDA0 + n`): bits `[3:0]` = Green (`0..15`). Bits `[7:4]`
//!      are not implemented and always read back `0` (`value & $0F`), so
//!      `INC GREENn` wraps `$0F -> $00` (`consensus` \[1]\[3]\[4],
//!      `memio/tests.s:129–196`).
//!    - `BLUEREDn` (`$FDB0 + n`): bits `[7:4]` = Blue (`0..15`), bits `[3:0]`
//!      = Red (`0..15`); full 8-bit read/write (`$0F + 1 -> $10`, `$FF + 1 ->
//!      $00`).
//! 2. **Visibility window relative to DMA fetch.** LCD DMA buffers **4-bit pen
//!    indices**, not resolved RGB colours (`consensus` \[1]\[4]). Palette
//!    lookup happens later when each pixel is transferred to the LCD drivers
//!    (every `12` master ticks across the `1,920`-tick active window).
//!    Consequently, a CPU write to `GREENn` or `BLUEREDn` takes effect on the
//!    **very next pixel transferred** — even for pixels whose pen indices were
//!    already fetched by an earlier DMA burst — enabling mid-line and mid-frame
//!    palette swaps (`consensus` \[1]\[4] `lcd_screen_inline.h:115–119,187–195`,
//!    `display.rs:97–102`; Felix \[3] only updates on 24-tick byte-pair
//!    boundaries, [U-2215]).
//!
//! ## 5. Audio (4 LFSR channels, integrate mode, DAC and Lynx II stereo)
//!
//! 1. **12-bit LFSR and 9 selectable feedback taps.** Each of the four audio
//!    channels (`0..=3`) holds a 12-bit shift register split between
//!    `AUDcL8SHFT` (bits `7..0`) and `AUDcMISC[7:4]` (bits `11..8`). Nine of
//!    the twelve bit positions can be selected as feedback taps (`official`
//!    \[6], `consensus` \[1]\[3]\[4]\[5]):
//!
//!    ```text
//!    LFSR bit:    11       10      9   8    7         6    5..0
//!    Tap bit:     SHFTFB.7 SHFTFB.6 —  —    AUDcCTL.7 —    SHFTFB[5:0]
//!    ```
//!
//!    Bits `6`, `8`, and `9` have no tap enable bits and never enter the
//!    feedback gate. On each audio timer terminal borrow:
//!    - Compute the **inverted XOR (XNOR)** parity of `lfsr & taps_mask`:
//!      `data_in = (popcount(lfsr & taps_mask) & 1) ^ 1` (note: when
//!      `taps_mask == 0`, `data_in == 1`).
//!    - Shift left by 1 and insert `data_in` at bit 0:
//!      `lfsr = ((lfsr << 1) & $0FFE) | data_in`.
//!    - Mirror the updated `lfsr[7:0]` into `AUDcL8SHFT` and `lfsr[11:8]`
//!      into `AUDcMISC[7:4]`. (`consensus` \[1]\[3]\[4]\[5].)
//! 2. **Output modes: direct, integrate (clamped), and direct CPU DAC writes.**
//!    `AUDcVOL` is a signed 8-bit integer (`-128..=+127`) and `AUDcOUTVAL` is
//!    the signed 8-bit channel DAC latch (`consensus` \[1]\[4]\[5]):
//!    - **Direct mode (`AUDcCTL.5 == 0`):** on each LFSR shift,
//!      `output = clamp(data_in != 0 ? vol : -vol, -128, 127)`. When
//!      `vol = -128` (`$80`) and `data_in = 0`, Gearlynx clamps `+128` to
//!      `+127` (`$7F`) (`single-source (Gearlynx)` \[1] `mikey_inline.h:1580–1585`,
//!      [U-2218]). (Felix \[3] uses inverted `~vol` polarity.)
//!    - **Integrate mode (`AUDcCTL.5 == 1`):** on each LFSR shift,
//!      `output = clamp(output + (data_in != 0 ? vol : -vol), -128, 127)`
//!      (saturating signed 8-bit accumulation; `consensus` \[1]\[4]\[5],
//!      corroborated on clamping by `audio/tests.s:255–395`).
//!    - **Direct DAC / PCM mode:** software may write `AUDcOUTVAL` directly at
//!      any time (typically with `COUNT_EN = 0`) to play digitized PCM samples;
//!      the written signed value drives the channel DAC immediately (`official`
//!      \[6], `consensus` \[1]\[3]\[4]\[5]).
//! 3. **Clocking, odd-ring linking, and ultrasonic cutoff.** Each audio channel
//!    timer obeys all Timer §1 rules (1–64 µs shared prescaler, `COUNT_EN`,
//!    `RELOAD_EN`, `RESET_DONE` level bug, `TIMER_DONE` one-shot stall bug,
//!    16-tick register arbitration at slots `8..=11`), except audio channels
//!    never generate IRQs (`AUDcCTL.7` is `TAP7`, not `INT_EN`). Audio channels
//!    sit inside the odd link ring (`Timer 7 -> Aud0 -> Aud1 -> Aud2 -> Aud3
//!    -> Timer 1`) (`official` \[6], `consensus` \[1]\[4]\[5]). When
//!    `COUNT_EN = 1` and the effective borrow period `(backup + 1) * period`
//!    (accounting for the immediate linked predecessor) is `< 32` master ticks
//!    (`>= 500 kHz`), Gearlynx suppresses the channel from the audio mix while
//!    keeping LFSR and link outputs running (`single-source (Gearlynx)` \[1]
//!    `mikey_inline.h:1607–1638`, [U-2217]); when `COUNT_EN = 0`, direct DAC
//!    output is always mixed.
//! 4. **Lynx I mono vs Lynx II stereo attenuation and routing.**
//!    - **Lynx I:** All four channel `output` values (`i8`) sum equally into a
//!      single mono output (duplicated to L/R in stereo presentation). Reads of
//!      `$FD40–$FD50` return `$FD` and writes are ignored (`official` \[6],
//!      `single-source (Gearlynx)` \[1] `audio_inline.h:67–76`,
//!      `mikey_inline.h:931–987`).
//!    - **Lynx II:** For each channel `c = 0..=3` and ear (`Left` uses bits
//!      `4 + c` of `MSTEREO`/`MPAN` and high nibble `ATTEN[c] >> 4`; `Right`
//!      uses bits `c` of `MSTEREO`/`MPAN` and low nibble `ATTEN[c] & $0F`):
//!      - If `MSTEREO` bit is **`1`**, that channel-ear connection is
//!        **disabled** (contributes `0`).
//!      - Otherwise (`MSTEREO` bit is `0`), if `MPAN` bit is `1`, the channel
//!        sample scales by `atten / 15` (`0` = silent .. `15` = full); if
//!        `MPAN` bit is `0`, attenuation is bypassed (full scale `15/15`).
//!
//!      (`official` \[6], `single-source (Gearlynx)` \[1] `audio_inline.h:34–66`,
//!      corroborated by MAME \[5] `sound/lynx.cpp:504–520`; Felix \[3] swaps
//!      L/R bits and Holani \[4] inverts `MSTEREO`, [U-2217]).
//!
//! ## 6. `ComLynx` UART (`SERCTL` `$FD8C`, `SERDAT` `$FD8D`)
//!
//! 1. **Frame format and baud rate.** `ComLynx` transmits asynchronous **11-bit**
//!    frames on a single half-duplex wire (`official` \[6], `consensus`
//!    \[1]\[4]):
//!    `[Start = 0] [D0..D7 LSB-first] [Parity / 9th bit] [Stop = 1]`.
//!    In normal mode (`MTEST0.4 == 0`), Timer 4 terminal borrows feed an
//!    internal ÷8 prescaler, yielding `baud = f_T4 / ((TIM4BKUP + 1) * 8)`
//!    (e.g. with 1 µs Timer 4: `BKUP = 1 -> 62,500 bps`, `12 -> 9,615 bps`,
//!    `51 -> 2,404 bps`, `103 -> 1,202 bps`, `0 -> 125,000 bps`). When
//!    `MTEST0` bit 4 (`$10`) is set, Gearlynx switches the UART to an
//!    undocumented **1 MHz turbo clock** (`16` master ticks / `1 µs` per bit,
//!    bypassing Timer 4 and the ÷8 prescaler; `single-source (Gearlynx)` \[1]
//!    `mikey_inline.h:618–636,1096–1097`, `uart_turbo_tests.cpp`, [U-2219]).
//! 2. **Parity, 9th bit, and documented parity silicon bug.**
//!    - **`PAREN = 1` (`SERCTL.4`):** Transmitter computes parity across `D0..D7`
//!      so that total ones including the 9th bit are even (`PAREVEN = 1`:
//!      `tx_parbit = odd_ones(data)`) or odd (`PAREVEN = 0`:
//!      `tx_parbit = !odd_ones(data)`). Receiver computes the expected bit from
//!      received data and sets `PARERR` (`SERCTL.4` read) on mismatch
//!      (`consensus` \[1]\[4]).
//!    - **`PAREN = 0`:** 9th-bit mode. Transmitter sends `PAREVEN` (`SERCTL.0`)
//!      verbatim as bit 9. Receiver latches the received 9th bit into `PARBIT`
//!      (`SERCTL.0` read) and sets `PARERR` if `received_9th != PAREVEN`
//!      (`single-source (Gearlynx)` \[1] `mikey_inline.h:1744–1746,1847–1854`,
//!      corroborated by Holani \[4] `uart/mod.rs:235–249`).
//!    - **Silicon bug note:** Period Epyx docs \[6] report a hardware parity
//!      bug affecting interoperability with standard non-Lynx UARTs (whereas two
//!      Lynx units interoperate cleanly and `uart2.lnx` passes both even and odd
//!      in self-loopback; see [U-2219]). Changes to `PAREN`/`PAREVEN` take
//!      effect on the next frame loaded into the transmitter (including a byte
//!      held during `TXBRK` upon break release).
//! 3. **`TXOPEN`, open-collector wire, and local self-echo.** `ComLynx` TX and RX
//!    share one **wired-AND open-collector** line (`official` \[6], `consensus`
//!    \[1]\[3]\[4]). Because the receiver always samples the resolved wire
//!    (`local_tx_level && peer_wire_level`), a transmitting Lynx **always hears
//!    its own echoed frames** even with no cable connected! At reset `TXOPEN`
//!    (`SERCTL.2`) is `0` (TTL push-pull drive); software must set `TXOPEN = 1`
//!    before multi-console cable communication to avoid bus contention. In
//!    Gearlynx \[1] (`mikey_inline.h:420,1754–1776,1931`), `TXOPEN = 0` gates
//!    external cable publishing while local self-echo remains active
//!    ([U-2219]).
//! 4. **TX holding/shift pipeline, `TXRDY`, `TXEMPTY` and `TXBRK`.**
//!    - Writing `SERDAT` to an idle transmitter (`!tx_active && !tx_brk`)
//!      starts a frame with `1` bit-time startup latency before the start bit
//!      reaches the wire (1 start-bit latency), clears `TXRDY` and
//!      `TXEMPTY`, and raises `TXRDY` after `2` bit times.
//!    - Writing `SERDAT` while busy or during `TXBRK` loads (or overwrites!)
//!      the single-byte TX holding register and clears `TXRDY`
//!      and `TXEMPTY` (`single-source (Gearlynx)` \[1] `mikey_inline.h:468–494`,
//!      `uart2/tests.s:890–940`).
//!    - When a frame finishes and `tx_hold_valid` is set, the holding byte
//!      chains immediately on the wire with `TXRDY = 1`; otherwise `TXEMPTY`
//!      rises `1` bit time later for a single idle frame (or `1` cycle after a
//!      chained frame) (`single-source (Gearlynx)` \[1] `mikey_inline.h:1985–2036`,
//!      [U-2219]).
//!    - Asserting `TXBRK = 1` (`SERCTL.1`) drives the wire low (`0`), clears
//!      `TXRDY` and `TXEMPTY`, and stalls normal frame advancement. Releasing
//!      `TXBRK` (`1 -> 0`) with a held byte starts transmission after `3` bit
//!      times; releasing with no held byte restores
//!      `TXRDY = TXEMPTY = 1` (`single-source (Gearlynx)` \[1]
//!      `mikey_inline.h:444–458`).
//! 5. **RX buffering, overrun (`~800 µs` hold window), framing and break.**
//!    - Incoming frames are sampled bit-by-bit from the resolved wire. At the
//!      stop bit (bit 10): `FRAMERR` (`SERCTL.2` read) is set if the stop bit
//!      is `0`; `RXBRK` (`SERCTL.1` read) is set if `stop_bit == 0 && data == 0`
//!      (`single-source (Gearlynx)` \[1] `mikey_inline.h:1856–1859`; Felix \[3]
//!      and Holani \[4] instead count `>= 24` consecutive low bit times,
//!      [U-2219]).
//!    - Mikey has a 2-deep RX queue (head + holding). Reading `SERDAT` pops
//!      the head byte and advances the next queued byte and its associated
//!      `PARBIT`/`PARERR`/`FRAMERR`/`RXBRK` flags into `SERCTL`, clearing
//!      `RXRDY` when empty (`single-source (Gearlynx)` \[1]
//!      `mikey_inline.h:168–190,1673–1689`).
//!    - **Self-echo hold/overrun window:** Gearlynx models an empirical
//!      `800 µs` (`12,800`-tick) receive echo hold window: a
//!      second unread self-echo arriving sooner than `800 µs` after the first
//!      overwrites the slot and sets `OVERRUN` (`SERCTL.3` read), matching
//!      62,500-baud burst echo tests (`uart3.lnx`), whereas a peer frame or a
//!      slower self-echo (`>= 800 µs`, e.g. 9600 baud in `uart2.lnx`) occupies
//!      the second queue slot without overrun (`single-source (Gearlynx)` \[1]
//!      `mikey_defines.h:37–40`, `mikey_inline.h:1691–1732`, [U-2219]).
//!    - Writing `SERCTL` with `RESETERR = 1` (`bit 3`) clears `PARERR`,
//!      `OVERRUN`, `FRAMERR`, and `RXBRK` (`consensus` \[1]\[3]\[4]).
//! 6. **UART interrupts (level-sensitive + latched).** Bit 4 of `INTSET` is
//!    driven by `(TXINTEN && TXRDY) || (RXINTEN && RXRDY)` and `irq_mask.4` is
//!    `TXINTEN || RXINTEN`. Once latched in `irq_pending.4`, the pending bit
//!    is cleared **only** by writing `$10` to `INTRST` — and if the enabled
//!    level condition is still true at the moment of `INTRST`, bit 4
//!    immediately re-latches (`official` \[6], `single-source (Gearlynx)` \[1]
//!    `mikey_inline.h:265–270,1656–1671`, `uart2/tests.s:1039–1157`).
//!
//! ## 7. Parallel I/O (`IODIR`/`IODAT`), `SYSCTL1`, `MAPCTL`, `CPUSLEEP`/`SDONEACK`, Lynx I vs II, and silicon bugs
//!
//! 1. **`IODIR` (`$FD8A`) and `IODAT` (`$FD8B`) pin table.** Bits `[4:0]` of
//!    `IODIR` set direction (`0 = input`, `1 = output`); bits `[7:5]` are
//!    unused and read `0` on `IODAT` (`official` \[6], `consensus`
//!    \[1]\[3]\[4]):
//!
//!    ```text
//!    Bit  Name    Direction / role       Read when input (IODIR=0)    Read when output (IODIR=1)
//!    0    EXTPW   External power sense   1 (power connected)          IODAT.0
//!    1    CAD     Cart address data /    0                            IODAT.1 (0=cart power on,
//!                 cart power control                                  bit shifted on SYSCTL1.0 rise)
//!    2    NOEXP   ComLynx cable detect   1 = no cable, 0 = plugged    IODAT.2
//!    3    REST    LCD vertical REST      0                            IODAT.3 && mikey_rest_signal
//!    4    AUDIN   Audio-in / Cart bank   Cart/EEPROM DO (default 1)   IODAT.4 (drives cart AUDIN /
//!                 select / EEPROM DI/DO                               EEPROM DI)
//!    ```
//!
//!    - **Cartridge shift register (`SYSCTL1` + `IODAT.1`):** Setting
//!      `SYSCTL1.0` (`CART_ADDR_STROBE`) high resets the cartridge's 11-bit
//!      ripple counter (`4040`) to `0`. A rising edge (`0 -> 1`) on `SYSCTL1.0`
//!      shifts `IODAT.1` (`CAD`) into the 8-bit cartridge block shift register
//!      (`74HC164`) (`official` \[6], `consensus` \[1]\[3]\[4]\[5],
//!      `media_inline.h:287–311`).
//!    - **Cartridge 93Cx6 EEPROM wiring:** On cartridges with a Microwire
//!      EEPROM, `CS` is wired to ripple-counter bit 7, `CLK` to ripple-counter
//!      bit 1, `DI` to `IODAT.4` (when `IODIR.4 = 1`), and `DO`/Ready-Busy to
//!      `IODAT.4` (when `IODIR.4 = 0`, defaulting `1` = ready when idle)
//!      (`single-source (Gearlynx)` \[1] `eeprom.cpp:113–138`,
//!      `mikey_inline.h:132–150`).
//!    - **`SYSCTL1.1` (`POWERON`):** Resets to `1` (`SYSCTL1 = $02`). Writing
//!      `0` to bit 1 powers the Lynx off (`official` \[6], `consensus` \[1]\[3],
//!      [U-2221]).
//!    - **`REST` (`IODAT.3`) and Lynx I frame blanking:** Reading `IODAT.3`
//!      when `IODIR.3 = 1` returns `IODAT.3 && mikey_rest` (active-low during
//!      `VBlank` line 1, `VBlank` line 2, and visible line 0). On **Lynx I**, if
//!      software holds `IODIR.3 = 1 && IODAT.3 = 0` continuously across an
//!      entire frame, Mikey blanks the rendered frame (`single-source
//!      (Gearlynx)` \[1] `mikey.cpp:866–871`, [U-2220]).
//! 2. **`MAPCTL` (`$FFF9`) and CPU page mode.** Writing `$FFF9` controls
//!    memory overlays (`bit 0` Suzy `$FC00`, `bit 1` Mikey `$FD00`, `bit 2`
//!    boot ROM `$FE00–$FFF7`, `bit 3` vectors `$FFFA–$FFFF`; `0` = overlay
//!    active, `1` = DRAM) and bit 7 (`SEQUENTIAL_DISABLE`: `0` = CPU 4-tick
//!    page-mode instruction fetches enabled within 16-byte `$xxx1–$xxxF`
//!    blocks, `1` = all fetches 5 ticks; `$xxx0` boundaries and all data/stack
//!    cycles always take 5 ticks) (`hw-measured` \[1]\[2]
//!    `lynx-page-mode.md:30–167`). Reading `$FFF9` returns `MAPCTL` directly
//!    on Lynx I, and `(MAPCTL | $70) ^ $80` on Lynx II — **never use RMW
//!    instructions on `$FFF9`** (`hw-measured` \[1]\[2] `lynx-page-mode.md:92–112`,
//!    [U-2221]).
//! 3. **`CPUSLEEP` (`$FD91`) and `SDONEACK` (`$FD90`) handshake.** Writing any
//!    value to `SDONEACK` clears the `suzy_done_pending` latch (which starts
//!    `true` on reset and is set whenever Suzy completes a sprite list).
//!    Writing `$00` to `CPUSLEEP` halts the 65SC02 and hands the bus to Suzy
//!    **only if all four conditions hold**: (a) Suzy sprite engine is busy,
//!    (b) `SUZYBUSEN` is enabled, (c) `suzy_done_pending == false`, and
//!    (d) `(irq_pending & irq_mask) == 0` (`single-source (Gearlynx)` \[1]
//!    `mikey_inline.h:496–512`, `sdoneack/tests.s:325–570`, [U-2220]).
//!    While halted, either Suzy completion (setting
//!    `suzy_done_pending = true`) or an enabled Mikey IRQ (`effective_irqs !=
//!    0`, regardless of CPU `I` flag) wakes the CPU. An IRQ wake does **not**
//!    set `suzy_done_pending`, allowing the ISR to re-sleep without writing
//!    `SDONEACK`.
//! 4. **Summary of Atari Lynx I vs Atari Lynx II differences:**
//!
//!    ```text
//!    Feature                     Atari Lynx I                Atari Lynx II ("Hayato")       Confidence
//!    MIKEYHREV ($FD88)           $01                         $02                            single-source (Gearlynx) [U-2221]
//!    MAPCTL ($FFF9) readback     MAPCTL verbatim             (MAPCTL | $70) ^ $80           hw-measured [1][2] [U-2221]
//!    Audio $FD40–$FD50           Unmapped (R=$FD, W ignored) ATTEN_A..D, MPAN, MSTEREO      official [6] / single-source [1] [U-2217]
//!    Audio output                Mono sum of 4 channels      Stereo L/R with per-ch atten   official [6]
//!    REST forced low all frame   Blanks output frame         Normal display                 single-source (Gearlynx) [U-2220]
//!    CPU Rockwell bit ops        Absent (1-byte/multi NOPs)  RMB0..7, SMB0..7, BBR/BBS      hw-measured (see top-6502)
//!    ```
//!
//! 5. **Known Mikey silicon bugs (consolidated):**
//!    1. **Broken idle `CPUSLEEP`:** Writing `$00` to `CPUSLEEP` while Suzy is
//!       not taking the bus does not keep the CPU asleep (`official` \[6],
//!       `consensus` \[1]\[4]).
//!    2. **One-shot `TIMER_DONE` stall:** A non-reloading timer cannot count
//!       while `CTLB.3` (`TIMER_DONE`) is `1` (`official` \[6], `consensus`
//!       \[1]\[4]).
//!    3. **Level-sensitive `RESET_DONE`:** `CTLA.6` acts as a continuous level
//!       rather than a pulse, causing repeated terminal borrows on a zeroed
//!       one-shot timer if left set (`official` \[6], `consensus` \[1]\[4]).
//!    4. **UART parity hardware bug:** Documented Epyx erratum affecting
//!       parity interoperability with standard non-Lynx UARTs (`official` \[6],
//!       [U-2219]).
//!    5. **Lynx II inverted `MAPCTL.7` readback:** Reading `$FFF9` on Lynx II
//!       inverts bit 7 (`HIGH_SPEED` vs `SEQUENTIAL_DISABLE`), breaking RMW
//!       instructions on `$FFF9` (`hw-measured` \[1]\[2]).
//!    6. **`ComLynx` power-on TTL drive:** `SERCTL.2` (`TXOPEN`) resets to `0`
//!       (active TTL push-pull high) instead of open-collector, risking bus
//!       contention until software writes `TXOPEN = 1` (`official` \[6]).
//!
//! ## 8. Same-tick tie-case table (M-LYNX ADR input)
//!
//! All Mikey, CPU, Suzy, LCD DMA, DRAM refresh, timer, audio, and `ComLynx`
//! events sit on the common `16 MHz` (`62.5 ns`) master tick grid. When
//! multiple events fall on the same master tick `T`, `TopEmu`'s M-LYNX scheduler
//! adopts the deterministic resolution order below (provisional contract from
//! Gearlynx \[1] `gearlynx_core_inline.h:29–55`, `mikey_inline.h:1005–1140`,
//! `lcd_screen_inline.h:26–47`, `suzy_inline.h:76–198`; tracked in [U-2222]):
//!
//! ```text
//! Tie case (same 16 MHz tick T)                       Winner / deterministic order
//! -------------------------------------------------------------------------------------------------------------
//! 1. Bus mastership (LCD DMA vs Refresh vs CPU vs     Priority: LCD DMA > DRAM refresh > CPU/IRQ > Suzy.
//!    Suzy)                                            Active-line LCD DMA coalesces DRAM refresh (no separate
//!                                                     refresh stall while DISPCTL.0 = 1 and !in_vblank).
//! 2. CPU read/write to $FD00–$FD3F vs Mikey timers    CPU stalls by (slot - phase) & $0F arbitration ticks
//!                                                     first, then Mikey synchronizes up to T before the CPU
//!                                                     read or write takes effect.
//! 3. CPU read/write to $FD40–$FDFF vs Mikey state     Mikey synchronizes up to T (0 arbitration stall ticks)
//!                                                     before sampling status (INTSET/SERCTL/IODAT) or latching
//!                                                     writes (INTRST/SERDAT/palette/DISPCTL/CPUSLEEP).
//! 4. CPU halted (CPUSLEEP) vs Mikey IRQ vs Suzy       Mikey advances before Suzy while CPU is halted. If Mikey
//!    clock on tick T                                  asserts effective IRQ on T, CPU wakes immediately and
//!                                                     Suzy does not advance past T.
//! 5. CPU running vs Suzy bus-stall vs Mikey clock     CPU instruction/bus cycles commit, Suzy applies pending
//!                                                     LCD DMA stolen cycles, Suzy clocks, then Mikey advances.
//! 6. LCD pixel draw vs LCD DMA burst at same tick T   Pixel emission runs before LCD DMA burst fetch (LCD
//!                                                     consumes already-buffered pen before DMA refills the
//!                                                     opposite half).
//! 7. Palette write vs LCD pixel draw at same tick T   CPU read synchronization advances pixel transfers
//!                                                     strictly prior to T; palette write applies at >= T.
//! 8. Multiple prescaler domains firing on same T      Evaluated in ascending selector order (s = 0..=6); within
//!    (e.g. phase 17: 1us & 2us; phase 120: 8us & 16us)each domain, units clock in ascending slot order 0..=11
//!                                                     (Timers 0..7, then Audio 0..3).
//! 9. Shared prescaler clock vs linked slot service    Prescaler domain clocks (at slot 1 or 8) run before
//!    on same tick T                                   timer status-slot expiry and linked timer / audio
//!                                                     tick service for that slot.
//! 10. Timer 0 borrow vs Timer 2 linked decrement      Timer 0 queues a pending tick to Timer 2 and runs
//!                                                     horizontal-blank handling (seeing pre-decrement TIM2CNT),
//!                                                     while Timer 2 consumes its linked tick on its own slot (2).
//! 11. INTRST clear ($FD80) vs UART level IRQ on T     INTRST clears irq_pending &= !val first, then UART
//!                                                     re-evaluates (TXINTEN && TXRDY) || (RXINTEN && RXRDY)
//!                                                     and immediately re-latches bit 4 if still active.
//! 12. SERDAT write / SERCTL write vs UART bit clock   CPU access synchronizes Mikey up to T first; open-collector
//!                                                     wire sampling precedes TX shifting inside each UART bit
//!                                                     clock.
//! 13. Audio borrow vs Audio sample extraction         Mikey timer/audio advancement completes before Audio
//!                                                     samples channel outputs for the tick interval.
//! 14. Suzy completion vs CPUSLEEP on tick T           Suzy completion sets suzy_done_pending = true and wakes CPU;
//!                                                     a subsequent CPUSLEEP without SDONEACK cannot re-halt.
//! ```
//!
//! ## 9. Reference emulator divergence summary
//!
//! ```text
//! Topic                     Gearlynx [1] (contract)      Felix [3]                    Holani [4]                 MAME [5] (legacy)
//! Timer prescaler           Shared 1024-tick phase       Per-timer base tick          Per-timer countdown/2      Independent timer
//! MTEST2 ($FD9E)            Unused, reads $FF            Uses bit 0 (divergence)      Unused                     Unused
//! Timer reg arbitration     (slot - phase) & $0F         (timer * 16 / 12)            Fixed 12 R / 5 W           0 ticks
//! Aud3 -> Timer 1 link      Audio 3 -> Timer 1           Bug: Audio 3 -> Timer 0      Audio 3 -> Timer 1         Callback to Timer 1
//! CTLB.1 software clock     Full BorrowIn + link/IRQ     Stores bit only (no clock)   Dec if cnt > 0 only        Not implemented
//! LCD DMA burst / offset    28 ticks @ offset+12         34 ticks from PBKUP          28 ticks from PBKUP        Full line at HBlank
//! Palette visibility        Per pixel (12 ticks)         Per byte-pair (24 ticks)     Per pixel (12 ticks)       Per scanline
//! DRAM refresh              4 ticks / 256 (VBlank/off)   Not modelled                 5 ticks / 256 (SYNC)       Not modelled
//! Audio direct -$80 / pol.  clamp(±vol), +127 for -$80   ~vol (inverted polarity)     -vol (wrapping in rel.)    -vol (wrapping)
//! Lynx II stereo bits       MSTEREO 1=off, MPAN 1=atten  L/R bits swapped in both     MSTEREO inverted           Matches Gearlynx
//! UART RX queue / overrun   2-deep + 800us echo window   1-deep coarse byte wire      2-deep, no 800us window    1-deep, fixed 176us
//! UART RXBRK / turbo        !stop && data==0; MTEST0.4   >=24 low ticks; no turbo     >=24 low bits; no turbo    Not implemented
//! MIKEYHREV ($FD88)         $01 (L1) / $02 (L2)          $01 at $FD89 (wrong addr!)   $00 (uninitialized)        $01
//! MAPCTL ($FFF9) readback   L1 raw; L2 (val|$70)^$80     Always $F0 | low nibble      No L1/L2 split             Raw MAPCTL
//! ```
//!
//! ## 10. Required fixtures and test ROMs (Stage 2 verification plan)
//!
//! ### A. Public hardware test ROMs (`corpus/testroms/lynx.sha1`, `testroms/lynx/README.md` \[8])
//!
//! All `drhelius/lynx-tests` v1.4.9 ROMs (`b583dc43` \[2]) share Gearlynx's
//! author: per the single-author rule, their built-in pass tables are
//! `single-source (lynx-tests)` unless explicitly noted as backed by published
//! 100 MHz `DSLogic` captures (`hw-measured`).
//!
//! ```text
//! ROM (SHA-1 in lynx.sha1)          Subsystems / inputs                         Expected observations                  Capture backing
//! -------------------------------------------------------------------------------------------------------------------------------------------
//! timers.lnx                        T3/T5: CTLB $0A write, one-shot, IRQ,       7/7 PASS; CTLB=$08 CNT=$7F;            Reported measurements
//!   (0c590b27...34ed58e)            RESET_DONE level, pre-set DONE, link,       one-shot 1 IRQ; link 13 IRQs;          in lynx-timers.md
//!                                   reload DONE.                                reload sets sticky DONE.               (no raw ROM capture)
//! timers2.lnx                       Shared 4us/64us phase, T3/T6 order, CNT     10/10 PASS; 64 timer reads $83/$84,    Reported measurements
//!   (fa86c714...488d348)            & prescaler hot-writes, T4 phase, 64x R/W   writes $83/$84 (T0-1) & $84 (T2-7),    in lynx-timers.md
//!                                   arbitration, generic Mikey R/W, T3->T5.     generic Mikey $4F/$50; T3->T5 cascade. (no raw ROM capture)
//! audio.lnx                         CH0: CTLB $0A write, one-shot, integrate    6/6 PASS; OUT=$7F one-shot; $FF,$FE,   Upstream author check
//!   (25f24e0d...f4c0da4)            LFSR, max-length seed $AB3, ±rail clamp,    $FD integrate; rail clamp to $80;      (no raw capture)
//!                                   4096-borrow dense reload stress.            deterministic LFSR/OUT after 4096.
//! audio2.lnx                        Aud3->T1, T7->Aud0, Aud0->1->2->3 chain,    7/7 PASS; 10 inbound ticks per stage;  Upstream author check
//!   (13890f1c...b938a28)            hot prescaler/feedback/LFSR changes,        expected OUT/CTLB/SHIFT values;        (no raw capture)
//!                                   VOL=$00 LFSR evolution.                     OUT stays $00 while LFSR shifts.
//! memio.lnx (Test 1)                GREEN0–F ($FDA0–$FDAF) & BLUERED0–F         Test 1 PASS: GREEN masks to $0F and    Upstream author check
//!   (81725567...8811fb4)            ($FDB0–$FDBF) patterns + INC wraparound.    wraps $0F->$00; BLUERED full 8-bit.    (no raw capture)
//! page-mode.lnx                     MAPCTL.7 on/off with 200 NOP $03, 200       T6 results: NOP $35/$41, LDX $69/$81,  hw-measured (Lynx II
//!   (59729bfb...230256)             LDX #imm, 100 LDA abs.                      LDA $74-$75/$81.                       lynx2-mikey-page_mode.dsl)
//! refresh-rate.lnx                  Interactive T0/PBKUP/T2 checkerboard        Default 158/41/104 -> 159us/59.90Hz;   hw-measured (Lynx II
//!   (9f8fc371...11ebc1a)            (A/B=T0, U/D=PBKUP, L/R=T2, Opt1=reset).    T2 sweep alters visible/VBlank lines.  lynx2-mikey-refresh_rate-*.dsl)
//! sdoneack.lnx                      10 Suzy/Mikey handshake tests: ACK before/  10/10 PASS; sticky unacked done,       Upstream author check
//!   (597522f2...729e067)            after, sticky, $A5 ack, IRQ resleep,        $A5 clears, pending IRQ blocks sleep   (no raw capture)
//!                                   SEI+IRQ, idle sleep, SUZYBUSEN=0.           even with SEI, idle sleep returns.
//! uart.lnx                          TXEMPTY/TXRDY idle & streaming, IRQ         6/6 PASS across 9600, 2400, 1200,      Upstream author check
//!   (4efef172...1986d5)             latency, TXBRK->TXRDY at 4 baud rates.      62500 bps (T6 64us tick windows).      (no raw capture)
//! uart2.lnx                         RX overrun (2 vs 3 bytes @ 9600), parity    5/5 PASS: 2B ok / 3B OVERRUN; even,    Upstream author check
//!   (3d1330e3...8a8d14c)            & 9th bit, live SERCTL & break changes,     odd & 9th-bit ok; holding overwrite    (no raw capture)
//!                                   holding overwrite (A,B,C->A,C), IRQ level.  A,C; INT4 clears only on INTRST.
//! uart3.lnx                         Single-console 62500 bps self-echo:         6/6 PASS: latency 150-240us, 1-frame   Upstream author check
//!   (aa76d5a1...e4469a2)            latency, gap, burst overrun, TXRDY order,   gap, burst drops 1 byte + OVERRUN,     (no raw capture)
//!                                   slow reader, echo parity.                   slow reader keeps newest + OVERRUN.
//! uart4.lnx                         2-console ComLynx @ 62500 bps: peer burst,  5/5 PASS on master (01) & slave (00);  Upstream author check
//!   (ebf56ab5...8786b5b)            own echo, collision recovery, half-duplex,  clean burst, collision recovery,       (no raw capture)
//!                                   mismatched/matching parity.                 receiver-side parity check.
//! tutorial-interrupts.lnx           Timer IRQ handler incrementing palette      Recurring visible colour cycling.      Interactive probe
//!   (f5f91ff2...8f3c2b9f) [7]       register each interrupt.                                                           (no raw capture)
//! tutorial-serial.lnx               300 bps even-parity external ComLynx RX     Displays received bytes and SERCTL     Interactive probe
//!   (65bd91b4...6549c) [7]          probe.                                      status flags.                          (no raw capture)
//! ```
//!
//! ### B. Synthetic unit / integration fixtures to author for `top-mikey` Stage 2
//!
//! 1. **Register map & reset matrix (`Lynx I` vs `Lynx II`):** verify every
//!    address `$FD00–$FDFF`, `$FFF8`, and `$FFF9` (`MAPCTL` readback verbatim
//!    vs `(val | $70) ^ $80`, `MIKEYHREV` `$01` vs `$02`, `$FD40–$FD50` Lynx I
//!    `$FD` readback and ignored writes, `GREENn` 4-bit mask, write-only
//!    defaults).
//! 2. **Timer phase, arbitration, and odd-ring unit tests:** deterministic
//!    seeded prescaler phase sweep across all 7 taps, 16-tick slot wait ticks
//!    for all 12 units (`0..=11`), one-shot `TIMER_DONE` stall, `RESET_DONE`
//!    level repeat, `CTLB.1` software borrow-in cascade, and full closed odd
//!    ring (`T1 -> T3 -> T5 -> T7 -> Aud0 -> Aud1 -> Aud2 -> Aud3 -> T1`).
//! 3. **LCD DMA race, `FLIP`, `REST` blanking, and mid-line palette fixture:**
//!    verify `DISPADR & $FFFC` latch on `VBlank` line 2, line-0 one-off fetch vs
//!    preceding-line `G9 -> next G0` prefetch, mid-line RAM write before vs
//!    after burst `k`, mid-line `GREENn`/`BLUEREDn` write taking effect on the
//!    very next 12-tick pixel, `DISPCTL.1` flipped address/nibble scan,
//!    `DISPCTL.0 = 0` blanking + 256-tick DRAM refresh, and Lynx I forced-low
//!    `REST` frame blanking.
//! 4. **Audio LFSR, direct DAC, ultrasonic cutoff, and Lynx II stereo mixer
//!    fixture:** verify all 9 feedback taps (`11,10,7,5..0`), XNOR `taps=0`,
//!    direct-mode `vol = -128` (`$80`) clamp to `+127`, integrate-mode
//!    clamping, direct `AUDnOUTVAL` writes with `COUNT_EN = 0`, `< 32`-tick
//!    ultrasonic mix muting, and every `MSTEREO` / `MPAN` / `ATTEN_A–D`
//!    combination.
//! 5. **`ComLynx` UART single- and dual-peer deterministic wire fixture:** verify
//!    `TX_START_BITS = 1`, `TXRDY` / `TXEMPTY` bit delays, `TXBRK` release,
//!    2-deep RX queue across `< 800 µs` vs `>= 800 µs` self-echo gaps,
//!    `MTEST0.4` 1 MHz turbo clock (`16` ticks/bit, 12-bit self-echo latency),
//!    wired-AND collision between two `top-mikey` instances, `INTRST` level
//!    re-latching, and `NOEXP` (`IODAT.2`) cable-present polarity.
//! 6. **Tie-case & `IODAT`/EEPROM fixture:** test every row of §8's tie-case
//!    table plus `SYSCTL1.0` shift-register strobe, `SYSCTL1.1 = 0` power-off,
//!    and `IODIR.4`/`IODAT.4` bidirectional `AUDIN`/EEPROM pin routing.
//!
//! # Known unknowns
//!
//! - [U-2210] — Shared timer prescaler phases and 16-tick register arbitration slots.
//! - [U-2211] — Undocumented and write-only Mikey register readback values.
//! - [U-2212] — Timer `CTLB` upper nibble, transient borrow/last-clock flags, and software borrow-in writes.
//! - [U-2213] — Mid-count writes to timer and audio `CTLA`, `CNT`, and `BKUP` registers.
//! - [U-2214] — LCD DMA burst timing, `PBKUP` failure bounds, and `DISPCTL` mode bits.
//! - [U-2215] — Palette write visibility window relative to pixel transfer and DMA fetch.
//! - [U-2216] — DRAM refresh cadence, duration, DMA coalescing, and CPU page-mode invalidation.
//! - [U-2217] — Audio ultrasonic cutoff, Lynx I/II stereo attenuation curves, and analog output filter.
//! - [U-2218] — Audio volume `-$80` negation in direct mode and live `AUDnOUTVAL` write races.
//! - [U-2219] — `ComLynx` UART pipeline delays, ~800 µs RX hold threshold, `MTEST0` turbo, and parity silicon bug.
//! - [U-2220] — `CPUSLEEP`, `SDONEACK`, IRQ-wake gating, and Lynx I vs II `REST` blanking.
//! - [U-2221] — `MAPCTL` readback, `MIKEYHREV` revisions, `SYSCTL1` power-off, and cold-reset defaults.
//! - [U-2222] — Same-tick tie-breaking order across CPU, Suzy, LCD DMA, refresh, timers, audio, and UART.
//!
//! # References
//!
//! 1. Ignacio Sanchez (`drhelius`), [Gearlynx at `29d44b8045c4`](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9)
//!    (M-LYNX behavioural reference; `LegacySpriteRendering=false`, explicit
//!    Lynx I / Lynx II): `src/mikey_defines.h:31–184`, `src/mikey.h:43–290`,
//!    `src/mikey_inline.h:39–2143`, `src/mikey.cpp:687–1150`,
//!    `src/lcd_screen.h:33–101`, `src/lcd_screen_inline.h:26–202`,
//!    `src/audio_inline.h:25–96`, `src/audio.cpp:54–115`, `src/bus.h:50–55`,
//!    `src/memory_inline.h:47–209`, `src/memory.cpp:85–316`,
//!    `src/gearlynx_core_inline.h:29–68`, `src/eeprom.cpp:113–365`,
//!    `src/media_inline.h:287–330`, `src/suzy_inline.h:76–198`,
//!    `src/m6502_inline.h:33–236`, `tests/uart_turbo_tests.cpp:45–112`, and
//!    100 MHz `DSLogic` captures `tests/logic-analyzer/lynx2-mikey-page_mode.dsl`
//!    and `tests/logic-analyzer/lynx2-mikey-refresh_rate-*.dsl`.
//! 2. Ignacio Sanchez (`drhelius`), [lynx-tests at `a920f01164d3`](https://github.com/drhelius/lynx-tests/tree/a920f01164d37edff94939993fbc0551e5b7000b)
//!    and [release 1.4.9 (`b583dc43d532`)](https://github.com/drhelius/lynx-tests/tree/b583dc43d532d3c41563a6fa35420614fbcead89)
//!    (MIT; same author as Gearlynx — single-author corroboration rule applies):
//!    `lynx-timers.md:1–276`, `lynx-video-timing.md:1–270`,
//!    `lynx-page-mode.md:1–272`, `README.md:1–321`, `timers/tests.s:1–431`,
//!    `timers2/tests.s:1–667`, `audio/tests.s:1–531`, `audio2/tests.s:1–688`,
//!    `memio/tests.s:1–205`, `sdoneack/tests.s:1–570`, `uart/tests.s:1–450`,
//!    `uart2/tests.s:1–1175`, `uart3/tests.s:1–450`, `uart4/tests.s:1–200`.
//! 3. `laoo`, [Felix at `f5a9cda3d056`](https://github.com/laoo/Felix/tree/f5a9cda3d056ac5484fc0a3600dae4d574c62dc9)
//!    (independent second voice): `libFelix/Mikey.hpp:15–129`,
//!    `libFelix/Mikey.cpp:12–522`, `libFelix/TimerCore.hpp:1–68`,
//!    `libFelix/TimerCore.cpp:1–144`, `libFelix/AudioChannel.cpp:1–139`,
//!    `libFelix/DisplayGenerator.cpp:1–152`, `libFelix/ComLynx.cpp:1–254`,
//!    `libFelix/ParallelPort.cpp:1–84`, `libFelix/Core.cpp:173–800`.
//! 4. `LLeny`, [Holani at `7871f5cc6a26`](https://github.com/LLeny/holani/tree/7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338)
//!    (independent research-only comparison voice): `src/consts.rs:19–220`,
//!    `src/bus.rs:1–126`, `src/lynx.rs:73–270`, `src/mikey/mod.rs:42–650`,
//!    `src/mikey/registers.rs:8–355`, `src/mikey/display.rs:1–212`,
//!    `src/mikey/timers/mod.rs:1–358`, `src/mikey/timers/timer.rs:1–291`,
//!    `src/mikey/timers/audio_timer_registers.rs:1–175`,
//!    `src/mikey/uart/mod.rs:1–367`.
//! 5. Peter Trauner and MAME contributors, [MAME `lynx` at `043dda967f58`](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663)
//!    (legacy comparison only): `src/mame/atari/lynx.h:119–285`,
//!    `src/mame/atari/lynx_m.cpp:1200–1890`,
//!    `src/devices/sound/lynx.cpp:20–526`.
//! 6. Epyx / Atari Corporation, *Handy / Atari Lynx Hardware Specification*
//!    (1989–1991 period developer specification, preserved via Bastian Schick's
//!    Lynx documentation and Atari Lynx Vault archives): Mikey `$FD00–$FDFF`
//!    register map, `MAPCTL` `$FFF9`, timer/audio link chains, `PBKUP` formula,
//!    40-tick Suzy bus-grant latency, and Mikey silicon errata (`CPUSLEEP`,
//!    `RESET_DONE`, `TIMER_DONE`, UART parity, `TXOPEN` reset state).
//! 7. `AtariLynx` community, [programming-tutorial at `04b6c588370d`](https://github.com/AtariLynx/programming-tutorial/tree/04b6c588370d8bd41a01a1f5379d7c8ea8e8b6e3):
//!    `interrupts/tutorial-interrupts.lnx`, `serial/tutorial-serial.lnx`.
//! 8. Tower of Power, `corpus/testroms/lynx.sha1`, `testroms/lynx/README.md`,
//!    [LYNX-ORACLE.md][lynx-oracle], [CLEAN-ROOM.md][clean-room], and
//!    [ADR-0002][adr0002].
//!
//! Research provenance for S-LYNX-MIKEY (#380, epic #370): the Stage 1
//! research author inspected Gearlynx (`29d44b80`), `lynx-tests` (`a920f011` /
//! `b583dc43`), Felix (`f5a9cda3`), Holani (`7871f5cc`), MAME (`043dda96`),
//! and period Epyx/Atari Lynx hardware documentation to write this
//! specification in our own words. A separate clean-room Stage 2 agent will
//! implement `top-mikey` solely from this header, the M-LYNX ADR, and tests,
//! without opening any reference emulator source code or running the oracle.
//!
//! [adr0002]: ../../../docs/adr/0002-timebase-and-scheduling.md
//! [clean-room]: ../../../docs/process/CLEAN-ROOM.md
//! [lynx-oracle]: ../../../docs/tools/LYNX-ORACLE.md
//! [U-2210]: ../../../docs/unknowns/U-2210-lynx-mikey-timer-prescaler-phases-and-arbitration.md
//! [U-2211]: ../../../docs/unknowns/U-2211-lynx-mikey-writeonly-and-unmapped-readback.md
//! [U-2212]: ../../../docs/unknowns/U-2212-lynx-mikey-timer-ctlb-flags-and-software-borrow.md
//! [U-2213]: ../../../docs/unknowns/U-2213-lynx-mikey-timer-midcount-register-writes.md
//! [U-2214]: ../../../docs/unknowns/U-2214-lynx-mikey-lcd-dma-pbkup-and-dispctl.md
//! [U-2215]: ../../../docs/unknowns/U-2215-lynx-mikey-palette-write-visibility-window.md
//! [U-2216]: ../../../docs/unknowns/U-2216-lynx-mikey-dram-refresh-and-page-invalidation.md
//! [U-2217]: ../../../docs/unknowns/U-2217-lynx-mikey-audio-cutoff-stereo-and-filter.md
//! [U-2218]: ../../../docs/unknowns/U-2218-lynx-mikey-audio-negation-and-outval-race.md
//! [U-2219]: ../../../docs/unknowns/U-2219-lynx-mikey-uart-pipeline-overrun-turbo-and-parity.md
//! [U-2220]: ../../../docs/unknowns/U-2220-lynx-mikey-cpusleep-sdoneack-and-rest-blanking.md
//! [U-2221]: ../../../docs/unknowns/U-2221-lynx-mikey-mapctl-hrev-sysctl1-and-reset-defaults.md
//! [U-2222]: ../../../docs/unknowns/U-2222-lynx-mikey-same-tick-tie-breaking-order.md
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod audio;
mod lcd;
mod mikey;
mod uart;
pub use audio::{AUDIO_CHUNK, AUDIO_VERSION, Audio, AudioChannelView, AudioDebugView};
pub use lcd::{
    ACTIVE_LINE_TICKS, BusClaim, DMA_BURST_OFFSET, DMA_BURST_TICKS, DMA_GROUP_TICKS, DMA_GROUPS,
    LCD_CHUNK, LCD_HEIGHT, LCD_VERSION, LCD_WIDTH, Lcd, LcdPixel, PBKUP_BASE_TICKS,
    PBKUP_STEP_TICKS, PIXEL_TICKS, REFRESH_TICKS,
};
pub use mikey::{
    CHUNK, CartPins, Edges, Mikey, MikeyDebugView, MikeyState, MikeyTimerView, TimerClocks, VERSION,
};
pub use uart::{UART_CHUNK, UART_VERSION, Uart, UartDebugView};
