// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color link cable (SIO), two-console pair timing,
//! infrared transceivers (`RP`, `HuC1`, `HuC3`) and Game Boy Printer (`MGB-007`).
//!
//! # Used in
//!
//! - **DMG** (`DMG-01` through `DMG-CPU-C`), **MGB / MGL** (Game Boy Pocket and
//!   Light) and **SGB2** (Super Game Boy 2): wired 6-pin serial link port
//!   (`SB`/`SC`); no built-in infrared transceiver. SGB1 omits the link port
//!   connector. \[2]\[3]
//! - **CGB** (`CGB-0` through `CGB-E`): wired serial link port with CGB fast
//!   serial mode (`SC` bit 1) and double-speed scaling (`KEY1`), plus the
//!   built-in top-edge infrared transceiver (`RP`, `$FF56`). \[1]\[2]
//! - **AGB / AGS / GBP** (Game Boy Advance, SP and Game Boy Player in Game Boy
//!   compatibility mode): wired serial link port present; built-in infrared
//!   hardware physically absent (`RP` sensing never asserts). \[1]
//! - **Cartridge infrared transceivers**: Hudson Soft **`HuC1`** and **`HuC3`**
//!   cartridges carry an on-board IR LED and photodiode accessible through
//!   `$A000–$BFFF` in mode `$0E` (cross-referenced with R-CART `#762`). \[1]\[2]\[3]
//! - **Serial peripherals**: Nintendo / Seiko Instruments **Game Boy Printer**
//!   (`MGB-007`) attached as an in-core external-clock serial slave on a single
//!   console's link port. \[1]\[2]
//! - **Reserved future extensions (out of scope here)**: `DMG-07` four-player
//!   adapter (`#839`), network link cable (`#841`), Mobile Adapter GB (`#842`),
//!   Barcode Boy / Pocket Sonar (`#821`), and non-console IR emitters (TV
//!   remotes, Pocket Pikachu 2, Pocket Sakura, Full Changer).
//!
//! Single-console register decode and local board wiring belong to R-SYS
//! (`crates/top-core/src/gb/serial.rs`, `#761`); cartridge ROM/RAM banking and
//! RTC commands belong to R-CART (`crates/top-core/src/gb/cart.rs`, `#762`).
//! This header specifies two-console pair composition (`System<GbPair>`),
//! cross-seat serial and optical protocols, bounded delivery cuts, savestate
//! and save-RAM contracts, and the in-core Game Boy Printer device.
//!
//! # Overview
//!
//! Link communication spans three **strictly separate** hardware domains that
//! must never be conflated in state, routing or host configuration:
//!
//! 1. **Wired serial link (`SIO`)** — synchronous full-duplex 8-bit shift
//!    exchange over crossed data lines (`SOUT` ↔ `SIN`) and a shared shift
//!    clock (`SCK`), controlled by `SB` (`$FF01`) and `SC` (`$FF02`) and
//!    signalling completion through `IF` bit 3 (`$0058`). \[1]\[2] (consensus)
//! 2. **Optical infrared link (`IR`)** — unclocked, interrupt-free baseband
//!    light path (~940 nm) between per-endpoint LEDs and photodiodes (`CGB RP`,
//!    `HuC1`, `HuC3`). Software bit-bangs arbitrary pulse-width protocols
//!    against its own CPU cycles or timers. \[1]\[2]\[4] (consensus)
//! 3. **In-core serial accessories (`MGB-007` Printer)** — occupies a single
//!    seat's serial port as an external-clock slave speaking a half-duplex
//!    packet protocol and emitting canonical thermal print jobs as confirmed,
//!    deduplicated host edge effects. \[1]\[2]\[7]
//!
//! **Shared pair time domain.** Both seats of `System<GbPair>`, the serial
//! cable bridge, the optical IR medium and any attached printer share the
//! `2^24 Hz` (`16,777,216` ticks/s) Game Boy family domain (`DomainId::Gb`,
//! M-GB plan D2) \[7]. All scheduling, wire delivery, printer timers and audio
//! integration use exact integer arithmetic in this domain (zero wall-clock
//! reads, zero host randomness, zero floating point inside `top-core`).
//!
//! ```text
//! Event / rate                                  Frequency / ratio        2^24 Hz ticks
//! --------------------------------------------  -----------------------  ----------------------
//! Family scheduler tick (DomainId::Gb)          16,777,216 Hz            1 (~59.605 ns)
//! Base system crystal (DMG / MGB / CGB)         4,194,304 Hz (2^22 Hz)   4 per T-cycle (16 / M)
//! CGB double-speed CPU clock                    8,388,608 Hz (2^23 Hz)   2 per T-cycle (8 / M)
//! Nominal LCD frame (154 × 456 base T-cycles)   70,224 base T-cycles     280,896 (~59.7275 Hz)
//! Bounded pair delivery slice                   1 nominal LCD frame      280,896 (fixed)
//! Canonical 48 kHz stereo PCM sample            48,000 Hz                131,072 / 375 (exact)
//! SIO internal clock: normal, 1× CPU            8,192 Hz                 2,048 / bit (16,384 / B)
//! SIO internal clock: normal, 2× CGB CPU        16,384 Hz                1,024 / bit (8,192 / B)
//! SIO internal clock: CGB fast, 1× CPU          262,144 Hz               64 / bit (512 / B)
//! SIO internal clock: CGB fast, 2× CGB CPU      524,288 Hz               32 / bit (256 / B)
//! Printer internal countdown tick               16,384 Hz                1,024 (~61.035 us)
//! Causal wire / optical delivery step (rev 1)   —                        1 tick (~59.605 ns)
//! ```
//!
//! Evidence tags follow `docs/process/CLEAN-ROOM.md` \[7]: **hw-measured**
//! (real-hardware measurement or capture), **official** (vendor specification),
//! **consensus** (two or more independent accuracy-focused references agree),
//! **single-source (`SameBoy`)** (reference authority D1 where sources differ or
//! only `SameBoy` models a detail) and **unknown** (recorded under `U-2065`..`U-2071`).
//!
//! # Register / port map
//!
//! ## Physical link connector (DMG-04 / MGB-008 / CGB-003)
//!
//! ```text
//! Pin  Name  Cable wiring (2-player)       Direction / role
//! ---  ----  ----------------------------  -----------------------------------------
//! 1    VCC   Not linked in standard cable  +5 V DC (powers DMG-07 P1 only)
//! 2    SOUT  Crossed to peer pin 3 (SIN)   Serial data out (MSB shifted out first)
//! 3    SIN   Crossed to peer pin 2 (SOUT)  Serial data in (shifted into SB bit 0)
//! 4    P14   Not used                      Unconnected on standard link cables
//! 5    SCK   Straight through to peer 5    Shift clock (driven by master, SC.0 = 1)
//! 6    GND   Straight through to peer 6    Common ground reference
//! ```
//!
//! Physical pinout and cable crossing are consensus \[2]\[3].
//!
//! ## Serial I/O registers
//!
//! ```text
//! Addr   Name  Bits   Access  Reset (DMG / CGB)  Meaning
//! -----  ----  -----  ------  -----------------  ------------------------------------------
//! $FF01  SB    7..0   R/W     $00                Serial shift register (MSB out, LSB in)
//! $FF02  SC    7      R/W     0                  Transfer start / active (cleared on bit 8)
//!              6..2   R       11111              Unused; always read 1
//!              1      R/W*    1 (DMG) / 0 (CGB)  CGB fast clock (0 = 1×, 1 = 32×); DMG R=1
//!              0      R/W     0                  Clock select (0 = external, 1 = internal)
//! $FF0F  IF    3      R/W     0                  Serial transfer-complete IRQ flag ($0058)
//! $FFFF  IE    3      R/W     0                  Serial interrupt enable
//! $FF04  DIV   7..0   R/W*    (board)            Upper 8 bits of 16-bit internal divider;
//!                                                any write clears divider (can clock SIO)
//! $FF4D  KEY1  7      R       0                  CGB double-speed active (doubles SIO clock)
//! ```
//!
//! Register addresses and field roles are consensus \[1]\[2]\[4]\[5]\[6].
//! `SameBoy` initializes `SC` to `$7E` at reset and forces bit 1 to `1` on writes
//! whenever CGB mode is inactive (`single-source (SameBoy)` \[1]).
//!
//! ## Serial internal clock matrix
//!
//! ```text
//! Mode                 CGB mode  SC.1  KEY1.7  DIV bit  Bit rate    CPU T/bit  2^24 ticks/bit  2^24 ticks/byte
//! -------------------  --------  ----  ------  -------  ----------  ---------  --------------  ---------------
//! DMG / normal         no        (1)   0       bit 7    8,192 Hz    512        2,048           16,384
//! CGB normal 1×        yes       0     0       bit 7    8,192 Hz    512        2,048           16,384
//! CGB normal 2×        yes       0     1       bit 7    16,384 Hz   512        1,024           8,192
//! CGB fast 1×          yes       1     0       bit 2    262,144 Hz  16         64              512
//! CGB fast 2×          yes       1     1       bit 2    524,288 Hz  16         32              256
//! ```
//!
//! All four CGB rates and the DMG 8,192 Hz rate are consensus \[1]\[2]\[4]\[5].
//!
//! ## Infrared registers (strictly separate from SIO)
//!
//! ```text
//! Device    Addr         Select / condition     Bits  Access  Polarity / semantics
//! --------  -----------  ---------------------  ----  ------  ----------------------------------------
//! CGB RP    $FF56        CGB mode only          7..6  R/W     Read enable (11 = enabled, else off)
//!                        (DMG / compat: R=$FF,  5..2  R       Unused: 1111 on CGB-0..D / AGB;
//!                         writes ignored)                     bit 4 reads 0 on CGB-E (U-2067)
//!                                               1     R       Sensor input, ACTIVE-LOW (0 = IR seen
//!                                                             when bits 7..6 = 11 on CGB-0..E; always
//!                                                             1 on AGB/AGS/GBP or when disabled)
//!                                               0     R/W     IR LED output (1 = emit, 0 = off)
//! HuC1 IR   $0000-$1FFF  write low nibble $E    3..0  W       Selects IR mode at $A000-$BFFF
//!           $A000-$BFFF  while in IR mode       7..0  W       Bit 0 = IR LED output (1 = emit, 0 = off)
//!                                               7..0  R       $C1 = IR seen (ACTIVE-HIGH), $C0 = dark
//! HuC3 IR   $0000-$1FFF  write low nibble $E    3..0  W       Selects IR mode at $A000-$BFFF
//!           $A000-$BFFF  while in IR mode       7..0  W       Bit 0 = IR LED output (1 = emit, 0 = off)
//!                                               7..0  R       Bit 0 = IR seen (ACTIVE-HIGH); upper
//!                                                             bits unresolved (U-2068)
//! ```
//!
//! `RP` bit 0, bit 1 active-low, bits 7..6 enable and `HuC1` `$C0`/`$C1` active-high
//! are consensus \[1]\[2]\[4]. CGB-E bit 4 readback and AGB physical IR absence
//! are `single-source (SameBoy)` \[1].
//!
//! ## Game Boy Printer (`MGB-007`) wire packet and status map
//!
//! ```text
//! Field          Bytes  GB -> Printer       Printer -> GB  Included in checksum?
//! -------------  -----  ------------------  -------------  ---------------------
//! Magic          2      $88, $33            $00, $00       No
//! Command ID     1      $01/$02/$04/$0F     $00            Yes
//! Compression    1      $00 raw / $01 RLE   $00            Yes
//! Data length    2      len_lo, len_hi (LE) $00, $00       Yes
//! Payload        N      command-specific    $00 × N        Yes (wire bytes)
//! Checksum       2      sum_lo, sum_hi (LE) $00, $00       No
//! Keep-alive ACK 1      $00                 $81            No
//! Status         1      $00                 status byte    No
//!
//! Command  ID   Length  Payload / effect
//! -------  ---  ------  --------------------------------------------------------------
//! INIT     $01  0       Clear image RAM buffer; reset status to $00
//! PRINT    $02  4       [0] sheets (0 = feed only, 1..255); [1] margins (hi=top, lo=bot);
//!                       [2] 2bpp palette ($E4 default); [3] exposure bits 6..0 ($40 mid)
//! DATA     $04  0..$280 2bpp 16-byte GB tiles (max $0280 = 640 B = 160×16 px band per
//!                       packet; length 0 = end-of-data sentinel before PRINT)
//! INQUIRY  $0F  0       No-op status poll and presence probe (ACK = $81)
//!
//! Status bit  Mask  Name              Meaning (Pan Docs / SameBoy contract)
//! ----------  ----  ----------------  ------------------------------------------------
//! 7           $80   Low battery       Supply voltage below threshold
//! 6           $40   Other error       Thermal / voltage fault
//! 5           $20   Paper jam         Motor encoder reported no motion
//! 4           $10   Packet error      Malformed packet / framing / timeout error
//! 3           $08   Unprocessed data  Image data buffered and ready to print
//! 2           $04   Image data full   Print requested / completed band state
//! 1           $02   Printing          Thermal head actively burning paper
//! 0           $01   Checksum error    Received 16-bit LE checksum mismatched sum
//! ```
//!
//! Packet framing, command IDs, `PRINT` payload fields and lower status bits
//! 3..0 are consensus \[1]\[2]\[5]. Upper status bits 7..4 follow Pan Docs \[2];
//! mGBA assigns bits 7..4 differently (see §11 and `U-2069`).
//!
//! # Behaviour and quirks
//!
//! ## 1. SIO transfer mechanics, clock ownership and divider coupling
//!
//! 1. **Bit-by-bit shift exchange.** A transfer exchanges 8 bits MSB-first.
//!    Before each shift edge the outgoing bit is `SB` bit 7 (`SOUT`). On each
//!    shift edge, `SB` shifts left by 1, the sampled peer input (`SIN`) enters
//!    `SB` bit 0, and the local bit counter increments from 0 toward 8. On the
//!    8th shift edge, the bit counter resets to 0, `SC` bit 7 clears, and the
//!    board sets `IF` bit 3 (Serial interrupt, vector `$0058`). During a
//!    transfer, reading `SB` observes the partially shifted mix of remaining
//!    outgoing bits in the upper positions and received bits in the lower
//!    positions (consensus \[1]\[2]\[4]).
//! 2. **Internal clock (`SC.0 = 1`) and `DIV` divider coupling.** The master's
//!    shift clock is not an independent free timer: it is derived from the
//!    falling edge of a selected bit of the 16-bit internal system divider
//!    (`DIV` counter, incremented by 4 every CPU M-cycle) driving a ÷2
//!    master-clock flip-flop (`single-source (SameBoy)` \[1]
//!    `Core/timing.c:238–294`). Bit 7 (`$0080`) is selected in normal SIO mode
//!    and bit 2 (`$0004`) in CGB fast mode (`SC.1 = 1` with CGB mode active).
//!    Each falling edge of the selected divider bit toggles the ÷2 flip-flop;
//!    every `1 -> 0` transition of that flip-flop while `(SC & $81) == $81`
//!    shifts one bit and drives the next outgoing MSB onto `SOUT`. Because the
//!    divider ticks at the CPU clock rate, CGB double speed (`KEY1.7 = 1`)
//!    halves the wall-time period of both normal and fast serial modes, giving
//!    the four rates in the register table (consensus \[1]\[2]\[4]\[5]).
//! 3. **`DIV`-write and `SC`-write phase quirks.** Writing any value to `DIV`
//!    (`$FF04`) clears the 16-bit internal divider to 0; if the currently
//!    selected serial divider bit was `1`, the resulting `1 -> 0` edge clocks
//!    the ÷2 serial flip-flop immediately, analogous to the `TIMA` rapid-toggle
//!    glitch (`single-source (SameBoy)` \[1] `Core/memory.c:1583–1590`,
//!    `Core/timing.c:271–281`, `U-2066`). Writing `SC` (`$FF02`) resets the
//!    local bit counter to 0; if the master-clock flip-flop is currently high
//!    it toggles once before committing the new `SC` value; unused bits 6..2
//!    read `1` (and bit 1 is forced to `1` outside CGB mode); the divider tap
//!    mask updates to bit 2 or bit 7; and if `(value & $81) == $81`, bit 7 of
//!    `SB` is driven onto `SOUT` immediately (`single-source (SameBoy)` \[1]
//!    `Core/memory.c:1747–1763`, `U-2065`).
//! 4. **External clock (`SC.0 = 0`).** An externally clocked console never
//!    generates `SCK` edges and waits indefinitely while `SC.7 = 1` (even
//!    across arbitrarily many frames or irregular clock intervals) until 8
//!    external `SCK` pulses arrive from the peer or accessory (consensus
//!    \[1]\[2]\[3]). On each external shift pulse while `SC.7 = 1` and
//!    `SC.0 = 0`, the console drives its current `SB` bit 7 onto `SOUT`, shifts
//!    `SB` left by 1 with the incoming `SIN` bit at bit 0, and increments its
//!    bit counter; on pulse 8 it clears `SC.7`, sets `IF.3` and resets its bit
//!    counter to 0 (consensus \[1]\[2]\[4]).
//! 5. **Slave disabled (`SC.7 = 0`) when clocked externally.** In the `SameBoy`
//!    reference contract, if the peer clocks a console whose `SC.7 = 0`, the
//!    idle slave presents `0` on `SOUT` (not `1` and not `SB` bit 7), does not
//!    shift `SB`, does not advance its bit counter and does not set `IF.3`
//!    (`single-source (SameBoy)` \[1] `Core/gb.c:1350–1370`, `U-2065`).
//!
//! ## 2. Dual-master collisions, mixed speeds, disconnects and `DMG-07` hook
//!
//! 1. **Both seats set to internal clock simultaneously (`SC.0 = 1` on A and
//!    B).** On real hardware, both consoles actively drive the single shared
//!    `SCK` wire, creating electrical contention with unmeasured edge
//!    corruption (`U-2065`). `TopEmu` adopts the `SameBoy` baseline contract for
//!    deterministic emulation: when a console with `SC.0 = 1` clocks its peer
//!    and the peer also has `SC.0 = 1`, the peer refuses the incoming external
//!    clock edge and returns `1` as its sampled data bit (`single-source
//!    (SameBoy)` \[1] `Core/gb.c:1357–1361,1372–1376`). Consequently, each
//!    seat shifts out on its own internal divider schedule, shifts in `1` bits
//!    (`$FF` across 8 bits if contention persists for the whole byte), and
//!    completes at its own selected rate even under a bit-rate mismatch.
//! 2. **DMG ↔ CGB mixed links and speed switches.** Because the externally
//!    clocked console shifts directly from the peer's `SCK` pin rather than its
//!    own oscillator (`gb-ctr` \[3] `chapter/console/clocks.typ:10`), a DMG
//!    master at 8,192 Hz clocks a CGB slave identically in either 1× or 2× CPU
//!    speed, and a CGB master at 8,192 Hz, 16,384 Hz or 262,144 Hz clocks a DMG
//!    slave directly (Pan Docs \[2] reports DMG accepts external clocks up to
//!    ~500 kHz). CGB double-speed fast mode (524,288 Hz) into a DMG slave sits
//!    above that ~500 kHz figure and is unverified on hardware (`U-2065`); the
//!    baseline contract clocks the DMG slave at the master's edge rate. If one
//!    CGB seat executes a `KEY1` speed switch (`STOP`), its own CPU and `DIV`
//!    pause (SM83 spec §9, `U-2001`), while the peer continues advancing in the
//!    shared `2^24 Hz` domain and may still deliver external `SCK` pulses.
//! 3. **Disconnected cable.** With no peer or accessory attached, `SIN` floats
//!    high (`1`). An internal-clock master shifts in `$FF` over 8 edges, clears
//!    `SC.7` and sets `IF.3`; an external-clock slave stays armed indefinitely
//!    (`SC.7 = 1`) (consensus \[1]\[2]\[4]\[5]\[6]). Pan Docs \[2]
//!    (`Serial_Data_Transfer_(Link_Cable).md:91–94`) records a ~20 µs pull-up
//!    decay on a CGB rev E when physically unplugged mid-byte (allowing `0`
//!    bits to linger across more than one byte at 524,288 Hz); no reference
//!    emulator models this RC decay, and `TopEmu` treats disconnect as immediate
//!    pull-up (`U-2066`).
//! 4. **Extension point for `DMG-07` four-player adapter (`#839`).** Serial
//!    attachment is modelled behind an explicit core topology enum
//!    (`Disconnected`, `PeerConsole`, `Printer`, reserved `FourPlayerAdapter`)
//!    rather than hard-coding two-console callbacks into `SB`/`SC`. The future
//!    `DMG-07` adapter acts as the sole external `SCK` master (~62.66 kHz,
//!    15.95 µs period, Ping and Transmission phases across up to four seats)
//!    \[2] (`Four_Player_Adapter.md:18–56`), plugging into the same bit-edge
//!    port interface without altering the single-console SIO state machine.
//!
//! ## 3. Mid-byte savestate restore and causal wire delivery
//!
//! 1. **Exact mid-byte state.** A savestate cut may fall at any `2^24 Hz` tick,
//!    including between bits 1 and 7 of an active serial transfer or between a
//!    master's `SOUT` assertion and its shift edge. To resume identically with
//!    no lost, duplicated or phase-shifted bits, state must capture:
//!    - **Per seat**: `SB`, `SC`, bit shift counter (`0..=7`), the internal
//!      master-clock ÷2 flip-flop (`bool`), the active `DIV` tap mask
//!      (`$0080` or `$0004`), the full 16-bit internal divider counter, pending
//!      `IF` bit 3, and `KEY1` speed / speed-switch pause state. \[1]
//!    - **On the serial bridge**: per-seat latched outgoing `SOUT` bit, any
//!      in-flight scheduled wire edge (`at`, driving seat, data bit, clock
//!      edge), and the attached topology / accessory state (including the full
//!      printer state machine when `MGB-007` is attached). \[7]
//! 2. **Causal wire propagation (`LINK_DELAY_TICKS = 1`).** Following the
//!    paired Game Gear cable convention (`crates/top-sms/src/link.rs`,
//!    ADR-0002 \[7]), wire transitions driven at tick `t` are batched and
//!    delivered to the peer at `t + 1` tick (~59.6 ns). At every active tick
//!    `t`:
//!    1. Apply accepted host inputs due at `t` in canonical seat order (`A`,
//!       then `B`).
//!    2. Deliver all serial and IR transitions scheduled for `t`, forming one
//!       immutable wire snapshot for `t`.
//!    3. Step whichever seat(s) have a deadline at `t` against that snapshot in
//!       canonical order (`A`, then `B`).
//!    4. Resolve newly driven `SCK`/`SOUT` and IR LED changes and schedule
//!       delivery at `t + 1`.
//!
//!    Because 1 tick is 32× shorter than the fastest CGB double-speed serial
//!    bit (32 ticks) and >60,000× shorter than IR warm-up, no software can tell
//!    it from instantaneous wire travel (`U-2071`), while guaranteeing that
//!    swapping internal `A`/`B` step order at equal ticks cannot change any
//!    observed read (traversal-order and split invariance, `U-0059`).
//!
//! ## 4. Pair delivery clock (`System<GbPair>` vs `GgPair`)
//!
//! 1. **Why Game Boy pairs diverge from `GgPair`.** In
//!    `crates/top-session/src/gg_pair.rs` and `crates/top-core/src/sms/pair.rs`
//!    \[7], both NTSC Game Gear VDPs share a constant 262-line field
//!    (`FIELD_TICKS = 2,688,120` MD ticks) anchored to one common `reset_at`
//!    origin, so `pair_interval` cuts both seats simultaneously on exact frame
//!    boundaries (`first_a == first_b` and synchronized `VBlanks`). Game Boy
//!    consoles violate that invariant in four ways:
//!    - Software on either seat may disable (`LCDC.7 = 0`) and re-enable
//!      (`LCDC.7 = 1`) its LCD at any M-cycle, restarting line 0 from that
//!      exact tick and permanently shifting its `VBlank` phase relative to its
//!      peer (consensus \[1]\[2]).
//!    - Mixed pairs (for example DMG + CGB, or differing boot ROM lengths /
//!      boot-skip configurations) reach their first active frame at different
//!      ticks.
//!    - CGB `STOP` + `KEY1` speed switches freeze or realign one seat's PPU
//!      independently of the peer (`U-2001`).
//!    - Either seat may keep its LCD off for many nominal frames (loading
//!      tiles or waiting on a link menu) while the peer renders live frames.
//! 2. **Rejection of wait-for-both-VBlanks loops.** Stepping two consoles
//!    until both have hit `VBlank` (as in `SameBoy` `libretro/libretro.c:1486–1493`
//!    \[1]) can stretch a delivery slice well beyond one frame when rasters are
//!    out of phase, and deadlocks or stalls audio if one seat keeps `LCDC.7 = 0`.
//! 3. **Bounded common exclusive cut (`PAIR_DELIVERY_TICKS = 280,896`).**
//!    `System<GbPair>` runs both seats, the serial bridge and the IR medium in
//!    one exclusive-cut scheduler on `DomainId::Gb` (`2^24 Hz`). The session
//!    delivery cadence is a fixed, bounded tick grid anchored at cold boot
//!    `t = 0`:
//!    - Delivery slice `k` spans the half-open interval
//!      `[k × 280_896, (k + 1) × 280_896)` ticks (exactly one nominal 154-line
//!      GB frame, `70,224` base T-cycles, ~16.7427 ms, ~59.7275 Hz).
//!    - If a debugger stop, host event or external load pauses execution at an
//!      interior cut `c` inside slice `k`, the resumed call targets the same
//!      slice end `(k + 1) × 280_896`, preserving the slice prefix identically.
//!    - Inside `[from, target)`, the scheduler loop advances directly to
//!      `at = min(next_a, next_b, cable_deadline, ir_deadline)` until
//!      `at >= target`.
//! 4. **Split-invariance guarantee (ADR-0002 \[7]).** Advancing `System<GbPair>`
//!    across `[t0, t2)` in one call and advancing `[t0, t1)` then `[t1, t2)`
//!    for any `t0 <= t1 <= t2` (including mid-byte SIO, mid-IR-pulse, mid-line
//!    PPU, or mid-sample APU cuts) must yield byte-identical machine state
//!    hashes, identical serial and IR event timelines, identical per-seat video
//!    pixels and identical indexed 48 kHz PCM samples.
//!
//! ## 5. Per-seat video, LCD-blanked state and 48 kHz integer-rational PCM
//!
//! 1. **Per-seat video contribution.** Because each seat's PPU phase is
//!    independent of the common `[start, end)` delivery cut, a full `280,896`-
//!    tick slice may contain **0**, **1**, or (if a seat hits `VBlank` early in
//!    the slice, briefly toggles `LCDC.7` off/on and finishes 144 active lines
//!    = `262,656` ticks before `end`) **2** `VBlank` completions for that seat:
//!    - Each seat maintains its own `160 × 144` working raster buffer across
//!      slice cuts so partial scanlines drawn before `end` are retained cleanly
//!      and never torn or dropped at slice boundaries.
//!    - Whenever a seat enters `VBlank` (line 144) inside `[start, end)`, it
//!      commits its completed `160 × 144` picture to its retained presentation
//!      buffer and records its per-frame digest.
//!    - **Canonical LCD-blanked state.** When a seat's `LCDC.7 = 0` persists
//!      past one frame without a `VBlank` commit (or immediately upon LCD-off
//!      blanking per R-PPU `#755`), that seat reports `LcdState::Blanked` and
//!      publishes the canonical blank panel color (DMG off-white / CGB `$7FFF`
//!      white) rather than freezing stale pixels indefinitely.
//!    - At the slice cut `end`, the pair presenter composites Seat A and Seat B
//!      side-by-side (or per host layout option) from each seat's latest
//!      completed picture (or canonical blank panel), while preserving each
//!      seat's independent `partial_scanlines` state for the debugger and the
//!      next slice.
//! 2. **Integer-rational 48 kHz PCM (`131,072 / 375` ticks/sample).**
//!    `16,777,216 / 48,000` reduces in lowest terms (`÷ 128`) to the exact
//!    rational `131,072 / 375` ticks per stereo sample (`~349.5253` ticks).
//!    Each seat's APU resampler holds an integer accumulator `phase` (`0..131_072`)
//!    and monotonic `sample_index: u64` starting at `0` at cold boot:
//!    - Over any elapsed tick span `dt`, add `dt × 375` to `phase`; emit one
//!      stereo 48 kHz sample and increment `sample_index` each time
//!      `phase >= 131_072`, subtracting `131_072`.
//!    - One full `280,896`-tick delivery slice yields `280,896 × 375 / 131,072`
//!      `= 803.64990234375` samples — strictly **803 or 804** stereo frames per
//!      slice, with zero long-term drift and exact split-invariance.
//!    - Both seats always advance their own APUs and resamplers across the
//!      identical `[start, end)` tick interval regardless of DMG vs CGB model
//!      or double-speed switches, keeping `sample_index_a == sample_index_b` at
//!      every cut (`first_a == first_b`, `end_a == end_b`). Changing host audio
//!      focus (Seat A, Seat B, or presentation-only stereo mix) is therefore
//!      glitch-free and never drops, duplicates or skews sample indices. \[7]
//!
//! ## 6. Ordered seat identity, atomic savestates and separate durable saves
//!
//! 1. **Ordered seat identity.** Seats are strictly ordered `GbSeat::A` (`0`)
//!    and `GbSeat::B` (`1`). The pair session manifest records, in `[A, B]`
//!    order: each seat's console model profile, boot ROM digest (or open boot
//!    identity), full cartridge payload SHA-256, resolved mapper wiring, RTC
//!    presence, plus the pair's link topology, IR routing mode, behaviour epoch
//!    and positional schema digest (following `GgPairSessionIdentity` in
//!    `crates/top-core/src/sms/pair.rs:58–90` \[7]). Swapping Seat A and Seat B
//!    produces a distinct manifest.
//! 2. **Atomic two-seat savestate restore.** `System<GbPair>` enforces
//!    `PRESERVES_STATE_ON_LOAD_FAILURE = true`. One pair snapshot (`GBPR` chunk
//!    plus both `[A, B]` seat chunks, serial bridge scalars, optical IR medium
//!    scalars, and any attached printer state) is decoded and validated in
//!    staging — checking manifest, behaviour epoch, schema digest, mid-byte
//!    serial invariants, IR counters and matching cut timestamps — before
//!    mutating live state. A partial or mismatched snapshot fails atomically
//!    without modifying either seat or flushing save RAM. \[7]
//! 3. **Separate durable saves per seat (identical-ROM safe).** Following
//!    `PairSaves` (`crates/top-session/src/persistence.rs:661–687` \[7]), Seat
//!    A and Seat B own independent battery SRAM and RTC durable save slots even
//!    when both seats mount the **exact same cartridge SHA-1 / SHA-256** (for
//!    example two instances of the same Pokémon title trading over link cable):
//!    - Seat A binds to the cartridge's normal standalone save slot (`<stem>.sav`
//!      / RTC companion).
//!    - Seat B binds to a distinct seat-qualified slot (`<stem>-link-b.sav` /
//!      RTC companion). On first boot, if Seat B's `-link-b` slot does not yet
//!      exist, it may be seeded read-only from Seat B's standalone save image
//!      (creating `-link-b` only once a confirmed frame modifies it).
//!    - Both seats flush to disk strictly on confirmed frames (ADR-0003 §10
//!      \[7]); speculative run-ahead, rewind, and savestate loads never write
//!      to disk.
//!
//! ## 7. Infrared link: CGB `RP` (`$FF56`)
//!
//! 1. **Strict separation from `SIO`.** The optical infrared port shares no
//!    wires, clock, shift register or interrupt with `$FF01`/`$FF02`. Enabling,
//!    disconnecting or transferring over the link cable has zero effect on `RP`
//!    or cartridge IR, and vice versa (consensus \[1]\[2]\[4]).
//! 2. **Register readback and model gating.**
//!    - Outside CGB mode (DMG, MGB, SGB, or CGB running in DMG compatibility
//!      mode): reads from `$FF56` return `$FF` and writes are ignored
//!      (consensus \[1]\[2]\[4]).
//!    - In CGB mode on `CGB-0` through `CGB-D`: reads return
//!      `(written & $C1) | $3E` when dark or sensing disabled (`bits 7..6 != 11`),
//!      clearing bit 1 (`& !$02`) when sensing is enabled (`bits 7..6 == 11`)
//!      and effective IR input is high (`consensus` for bits 7..6, 1, 0
//!      \[1]\[2]\[4]).
//!    - On `CGB-E`: bit 4 reads `0` instead of `1`, yielding
//!      `(written & $C1) | $2E` before clearing bit 1 (`single-source (SameBoy)`
//!      \[1] `Core/memory.c:724–727`, `U-2067`).
//!    - On `AGB` / `AGS` / `GBP` in CGB mode: `RP` stores bits 7..6 and 0 like
//!      CGB-0..D, but no physical IR transceiver exists, so bit 1 always reads
//!      `1` regardless of peer optical output (`single-source (SameBoy)` \[1]
//!      `Core/memory.c:728`, `Core/timing.c:145`).
//! 3. **Self-reflection, warm-up, continuous-signal fade and noise.**
//!    - On real CGB hardware, turning on the local LED (`RP.0 = 1`) illuminates
//!      the local photodiode as well as the peer's (`single-source (SameBoy)`
//!      \[1] `Core/memory.c:723`, `Core/timing.c:150`).
//!    - Photodiode warm-up and AC-coupled signal fade (Pan Docs \[2]
//!      `IR.md:47–63` reports ~3 ms fade at 3–3.5 inches and a settling delay
//!      after writing `$C0`): `SameBoy` (`Core/timing.c:127–194` \[1], `single-source
//!      (SameBoy)`, `U-2067`) models both deterministically in 8,388,608 Hz
//!      units (converted below to exact `2^24 Hz` ticks by `× 2`):
//!      - **Warm-up counter** (`0..=68,096` ticks): advances by `+dt` while
//!        sensing is enabled and decays by `-dt` (clamped at `0`) while
//!        disabled. Below `64,000` ticks (~3.815 ms) the receiver outputs dark;
//!        in `[64,000, 68,096)` ticks (~0.244 ms band) it gates input against
//!        a deterministic hash of the console's own divider and display
//!        counters (zero host RNG); at `68,096` ticks it senses steadily.
//!      - **Signal-fade counter** (`0..=96,096` ticks): advances by `+dt` while
//!        receiving light and decays by `-dt` (clamped at `0`) while dark.
//!        Below `46,000` ticks (~2.742 ms) light reads steadily; in
//!        `[46,000, 50,096)` ticks it transitions through the same
//!        deterministic noise window; at `>= 50,096` ticks (~2.986 ms) the
//!        sustained signal fades back to dark (`RP.1 = 1`) until the beam turns
//!        off long enough to recover.
//!    - **Read-enable wake glitch.** Pan Docs \[2] (`IR.md:53–63`) documents
//!      that writing `$00` then `$C0` to `RP` under ambient or bright room
//!      light can momentarily pull `RP.1` low. No reference emulator models
//!      room lighting automatically (`U-2067`); `TopEmu` defaults to dark ambient
//!      and permits an optional deterministic host ambient-light preset without
//!      introducing non-determinism.
//!
//! ## 8. Cartridge IR (`HuC1` / `HuC3`), capability model and optical routing
//!
//! 1. **`HuC1` IR port (cross-ref R-CART `#762`).** Writing a byte whose low
//!    nibble is `$E` to `$0000–$1FFF` maps the `HuC1` IR register over
//!    `$A000–$BFFF`; any other low nibble maps cartridge RAM (consensus \[1]\[2]
//!    `SameBoy Core/memory.c:940–945`, Pan Docs `HuC1.md:18–22`). In IR mode:
//!    - Writes to `$A000–$BFFF` drive the cartridge IR LED from bit 0 (`1` = on,
//!      `0` = off) \[1]\[2].
//!    - Reads from `$A000–$BFFF` return `$C1` when IR light is sensed and `$C0`
//!      when dark — **active-HIGH** bit 0, opposite to CGB `RP` bit 1 (consensus
//!      \[1]\[2] `SameBoy Core/memory.c:409–410`).
//! 2. **`HuC3` IR port (cross-ref R-CART `#762`).** Writing `$0E` (low nibble
//!    `$E`) to `$0000–$1FFF` selects IR mode at `$A000–$BFFF` (consensus
//!    \[1]\[2] `SameBoy Core/memory.c:947–956`, Pan Docs `HuC3.md:30–40`). In
//!    IR mode:
//!    - Writes to `$A000–$BFFF` drive the cartridge IR LED from bit 0 (`1` = on,
//!      `0` = off) (`single-source (SameBoy)` \[1] `Core/memory.c:1095–1102`,
//!      Pan Docs `HuC3.md:83–85`).
//!    - Reads from `$A000–$BFFF` return bit 0 = `1` when IR light is sensed and
//!      `0` when dark (**active-HIGH**). Upper bits `7..1` are unverified on
//!      hardware (Pan Docs notes `D7` is unconnected/open-bus; `SameBoy` returns
//!      `$00`/`$01` with a `TODO` at `Core/memory.c:371`; `U-2068`). Baseline
//!      contract follows `SameBoy` (`$00`/`$01`).
//! 3. **Per-endpoint capability model and bidirectional optical routing.**
//!    Unlike `SameBoy` — whose single shared IR warm-up/fade state breaks if CGB
//!    `RP` and a HuC1/HuC3 cartridge are used simultaneously (`Core/timing.c:144`
//!    \[1]) — `TopEmu` gives each seat an explicit capability set with
//!    independent transceiver states:
//!    - **Console body transceiver**: `None` (DMG, MGB, SGB, SGB2, AGB, AGS,
//!      GBP) or `CgbRp` (CGB-0..CGB-E in CGB mode).
//!    - **Cartridge transceiver**: `None`, `HuC1`, or `HuC3` (determined by
//!      resolved cartridge hardware).
//!    - **Optical peer / routing mode** (host-configured, independent of link
//!      cable attachment): `Disconnected` (facing away; peer beam = `0`,
//!      ambient = deterministic dark or explicit preset), `PairFacing` (Seat A
//!      and Seat B facing each other across `IrMedium`), or reserved
//!      `ExternalEmitter` (future remote / Pocket Pikachu 2 / Full Changer).
//!    - **Optical combining.** All GB/CGB/HuC IR ports emit and sense baseband
//!      ~940 nm light, so in `PairFacing` mode any active emitter on Seat A
//!      (`CgbRp` LED OR cartridge `HuC1`/`HuC3` LED) illuminates Seat B's
//!      active receiver(s) after the causal `1`-tick delivery step, and vice
//!      versa — supporting `CgbRp ↔ CgbRp`, `HuC1 ↔ HuC1`, `HuC3 ↔ HuC3`, and
//!      cross-type `CgbRp ↔ HuC1/HuC3` sessions seamlessly. Each receiver runs
//!      its own warm-up and signal-fade filter (`U-2068`).
//!
//! ## 9. Game Boy Printer (`MGB-007`) protocol and emulated timing
//!
//! 1. **Serial attachment and framing.** The printer attaches to one console's
//!    link port as an external-clock slave (`SC.0 = 0` on the printer side);
//!    the Game Boy clocks every byte using internal clock (`SC = $81`). While
//!    receiving magic, header, payload and checksum bytes, the printer shifts
//!    out `$00` on every byte. After the high checksum byte, the Game Boy sends
//!    two trailing `$00` bytes: the printer replies with keep-alive ACK `$81`
//!    on the first and its 8-bit `status` byte on the second (consensus
//!    \[1]\[2]\[5]).
//! 2. **Magic synchronization and checksum.** The parser waits for `$88`
//!    followed by `$33`. If `$88` is followed by another `$88`, it remains in
//!    the post-`$88` state so a `$88 $88 $33` stream still synchronizes
//!    (`single-source (SameBoy)` \[1] `Core/printer.c:89–95`). The 16-bit
//!    little-endian checksum is the modulo-`2^16` sum of command ID,
//!    compression flag, `len_lo`, `len_hi`, and all `length` **wire** payload
//!    bytes (including compressed run headers/data when compression = `1`),
//!    excluding `$88 $33` and the checksum bytes themselves (consensus
//!    \[1]\[2]\[5]). A checksum mismatch sets status bit 0 (`$01`), still
//!    replies `$81` + status, and suppresses command execution (`Core/printer.c:146–164`
//!    \[1]); the next `$88` magic byte clears bit 0.
//! 3. **Command semantics and RLE decompression.**
//!    - `INIT` (`$01`, length `0`): clears the image buffer cursor to `0`,
//!      resets status to `$00` (cancelling/aborting buffered data). In `SameBoy`,
//!      the status reply of a valid `INIT` packet itself already returns `$00`
//!      (`Core/printer.c:150–153` \[1]).
//!    - `DATA` (`$04`, length `0..$0280`): carries 2bpp 16-byte Game Boy tiles
//!      (2 bytes per 8-pixel row, low bitplane first, MSB leftmost) ordered
//!      left-to-right across 20 tiles (160 px wide). One full packet holds 40
//!      tiles = `640` bytes (`$0280`) = two 8-pixel tile rows (`160 × 16` px).
//!      Standard software sends up to 9 bands (`5,760` bytes = `160 × 144` px);
//!      the printer's 8 KiB SRAM holds up to `160 × 200` px (`8,000` bytes =
//!      25 tile rows = 12.5 bands) (consensus \[1]\[2]).
//!    - **RLE compression** (`compression & 1 == 1`, consensus \[1]\[5]
//!      `SameBoy Core/printer.c:113–135`, `mGBA src/gb/sio/printer.c:115–148`):
//!      the wire payload is decoded as runs headed by byte `H`:
//!      - `H & $80 == 0` (**literal run**): copy the next `(H & $7F) + 1` bytes
//!        (`1..=128` bytes).
//!      - `H & $80 != 0` (**repeat run**): read one byte `V` and emit `V`
//!        `(H & $7F) + 2` times (`2..=129` bytes).
//!
//!      Decoded bytes beyond `$0280` (640 bytes) in a single packet are
//!      discarded while all remaining wire bytes are still consumed and summed
//!      into the checksum (`single-source (SameBoy)` \[1]).
//!    - **Empty `DATA` (`length == 0`)**: conventional end-of-data marker sent
//!      before `PRINT` (Pan Docs \[2] states real hardware ignores `PRINT`
//!      without it; `SameBoy` executes `PRINT` without enforcing it; tracked in
//!      `U-2069`). Leaving the accumulated buffer cursor and status `$08`
//!      intact when `length == 0` satisfies both conforming ROMs and `SameBoy`.
//!    - `PRINT` (`$02`, length `4`): reads `(sheets, margins, palette, exposure)`.
//!      On completion of the `PRINT` packet's status byte, status transitions
//!      to `$06` (`printing | image_full`, clearing `unprocessed` `$08`), the
//!      canonical print job is staged for the host (§10), the buffer cursor
//!      resets to `0`, and the emulated print timer starts (`single-source
//!      (SameBoy)` \[1] `Core/printer.c:21–43,155–163`).
//!    - `INQUIRY` (`$0F`, length `0`): returns current status byte without side
//!      effects; used to detect `$81` presence and poll `$06` → `$04`.
//! 4. **Status transitions, printing time and timeouts.**
//!    - Typical sequence: `INIT` → `$00`; `DATA` (640 B) → `$08` (ready /
//!      unprocessed); empty `DATA` → `$08`; `PRINT` → returns `$08` on its own
//!      status byte then enters `$06` (printing); `INQUIRY` polls `$06` until
//!      printing finishes, then transitions to `$04` (done / full) \[1]\[2].
//!    - **Emulated print duration.** Following `SameBoy` (`Core/timing.c:215–234`,
//!      `Core/printer.c:25` \[1], `single-source (SameBoy)`, `U-2070`), the
//!      printer ticks at `16,384 Hz` (1 printer tick = `1,024` `2^24 Hz` ticks),
//!      scheduling `max(1, height_px × 2,048)` printer ticks =
//!      `max(1,024, height_px × 2,097,152)` `2^24 Hz` ticks — exactly **1.0 s
//!      per 8-pixel tile row** (2.0 s per 16-pixel band, 18.0 s for a 144-pixel
//!      full screen; `1,024` ticks for a 0-height feed-only job).
//!    - **Interrupts.** The printer never asserts unsolicited interrupts; the
//!      Game Boy receives its ordinary `IF.3` (Serial) interrupt after each
//!      8-bit byte it clocks out.
//!    - **Inactivity timeout discrepancy (`U-2069`).** Pan Docs \[2]
//!      (`Gameboy_Printer.md:119–125`) documents a ~100 ms packet inactivity
//!      timeout (~`1,677,722` `2^24 Hz` ticks) that resets both link framing
//!      and image RAM, plus an undocumented inter-byte timeout. `SameBoy`
//!      (`Core/printer.c:187–191` \[1]) checks its `16,384 Hz` idle counter
//!      against `4,194,304` (accidentally 256 s, resetting only parser framing
//!      and bit count). Baseline adopts `SameBoy`'s framing reset and tracks
//!      hardware confirmation of the 100 ms buffer-clearing timeout in `U-2069`.
//!
//! ## 10. Game Boy Printer output contract and confirmed host effects
//!
//! 1. **Canonical integer output payload.** When `PRINT` executes inside
//!    `top-core`, it stages an immutable, deterministic print job record:
//!    - `width`: fixed `160` pixels.
//!    - `height`: `0..=200` pixels (multiple of 8; `0` for feed-only / margin
//!      advance).
//!    - `pixels`: `width × height` canonical 2-bit shade indices (`0..=3`),
//!      already mapped through the `PRINT` packet's 2bpp `palette` byte (`0` =
//!      paper white, `1` = light grey, `2` = dark grey, `3` = black).
//!    - `sheets: u8`, `top_margin: u8` (`0..=15`), `bottom_margin: u8`
//!      (`0..=15`), `palette: u8`, `exposure: u8` (`0..=127`).
//!
//!    No RGB encoding or floating-point thermal curve runs inside `top-core`.
//! 2. **Exposure mapping and strip stitching (presentation layer).**
//!    `top-session` / host presentation maps `(shade, exposure)` to 8-bit
//!    grayscale (nominal `$40` maps shades `0..=3` to `$FF, $AA, $55, $00`,
//!    modulated across the documented −25% at `$00` to +25% darkness at `$7F`;
//!    exact hardware curve tracked in `U-2070`). When consecutive confirmed
//!    jobs carry `bottom_margin == 0` followed by `top_margin == 0` (continuous
//!    multi-band Game Boy Camera prints), the host paper-roll presenter may
//!    stitch them onto one continuous strip without altering core semantics.
//! 3. **Confirmed, deduplicated host effect (ADR-0003 §10, ADR-0006 §1.7 \[7]).**
//!    - The core holds **no** print-output queue in machine state; machine
//!      state holds only the printer's internal hardware state (parser state,
//!      bit shift latches, 8 KiB image RAM, buffer write cursor, status flags,
//!      print countdown timer, inactivity counter, sub-tick prescaler, and RLE
//!      run counters), making job emission a pure function of state and serial
//!      inputs.
//!    - Each `PRINT` command emits a core **edge effect** stamped with
//!      `(time: Time, source: SourceId, ordinal: u32)` into the host effect
//!      sink.
//!    - During speculative execution (run-ahead, rollback prediction), the
//!      session discards staged print edge effects and **never** delivers them
//!      to the host UI or filesystem.
//!    - On retained confirmation, `top-session` deduplicates against its
//!      confirmed-effect journal by `(time, source, ordinal)` (plus timeline
//!      epoch), guaranteeing that rewind, replay, savestate reload and
//!      run-ahead **never double-print** a strip.
//!
//! ## 11. Where the references disagree
//!
//! ```text
//! Topic                     SameBoy (contract) [1]             Gambatte [4] / mGBA [5] / ares [6]
//! ------------------------  ---------------------------------  ---------------------------------------------
//! SIO clock & DIV coupling  Derived from 16-bit DIV falling    Gambatte: aligns end time to cc mask (~0xFF /
//!                           edge + ÷2 flip-flop; DIV write     ~0x07), no DIV-write glitch. mGBA: independent
//!                           can trigger master edge            512/16 event timer. ares: DIV low-9-bit wrap
//!                                                              (8,192 Hz only, ignores SC.1 fast mode).
//! Dual-master (SC.0=1 on    Each master clocks itself, reads   mGBA: atomic master claim lets first writer
//! both seats)               1 ($FF) from peer, ignores peer    own lockstep; second fails claim. Gambatte:
//!                           external edges                     broadcasts clock message; applies if armed.
//!                                                              ares: single-console only (shifts in 1s).
//! Disabled slave (SC.7=0)   Returns 0 bit; no shift, no IF.3   mGBA: lockstep only shifts if SC.7 set;
//! when clocked                                                 staged peer byte holds last SB write ($FF
//!                                                              default). Gambatte: armed state gates receive.
//! CGB fast / double-speed   All 4 rates (8/16/262/524 kHz);    Gambatte & mGBA: all 4 rates supported.
//! SIO                       DMG forces SC.1 = 1                ares: stores SC.1 bit but only clocks 8,192 Hz.
//! Pair stepping / cut       libretro loops until both hit      mGBA: multi-threaded 512-cycle lockstep
//!                           VBlank; Cocoa alternates by        quantum. Gambatte: horizon-based async link
//!                           frequency-scaled delta             bus (32/2048 ticks). ares: no 2-console link.
//!                           (TopEmu uses fixed 280,896 cut)
//! CGB RP ($FF56) readback   CGB-0..D: (RP&$C1)|$3E; CGB-E:     Gambatte: (RP|$3E) with bit 1 cleared by
//! & AGB absence             bit 4 = 0 ($2E); AGB: bit 1 = 1    IR callback; no CGB-E/AGB split. mGBA:
//!                           always (no physical IR)            RP unimplemented (stubbed). ares: returns $02.
//! IR warmup, fade &         Warmup 64k ticks, fade 46k ticks,  Gambatte: ideal zero-fade beam with 128-tick
//! self-reflection           4,096-tick noise window; local     bus latency (no warmup/fade). mGBA & ares:
//!                           LED reflects into local sensor     not modelled.
//! HuC1 / HuC3 cart IR       Both wired to IR callback; HuC1    Gambatte: HuC3 returns synthetic 40 kHz Sony
//!                           R=$C0|$C1, HuC3 R=$00|$01          remote pulse; HuC1 IR absent. mGBA & ares:
//!                           (shares state with CGB RP)         neither HuC1 nor HuC3 IR implemented.
//! Game Boy Printer status   Pan Docs bits 7..0; RLE +1/+2;     mGBA: bits 4..7 swapped ($10 low bat, $20
//! bits, RLE & print time    1.0 s per 8-px row; 160×200 RAM;   timeout, $40 jam, $80 temp); immediate print
//!                           idle reset at 4,194,304 ticks      completion driven by host callback; 11,520 B
//!                           (256 s unit mismatch vs 100 ms)    raw buffer. Gambatte & ares: no printer.
//! ```
//!
//! # Known unknowns
//!
//! - U-2065 — Real-hardware dual-master (`SC.0 = 1`) `SCK` contention, mid-transfer
//!   `SC` writes and zombie slave clocking, `SOUT` level when `SC.7 = 0`, and
//!   exact DMG external-clock ceiling at 524,288 Hz. Use §1–§2 (`SameBoy` baseline).
//! - U-2066 — `DIV`-write serial clock glitch across console revisions, mid-transfer
//!   `SB` writes, and hot-disconnect `SIN` pull-up decay (~20 µs on CGB rev E).
//!   Use §1.3 and §2.3 (`SameBoy` baseline, immediate pull-up).
//! - U-2067 — CGB `RP` (`$FF56`) warm-up, continuous-signal fade curve,
//!   `$00 -> $C0` ambient/bright wake glitch, enclosure self-reflection and
//!   CGB-E bit 4 readback. Use §7 (`SameBoy` parameters, dark ambient default).
//! - U-2068 — `HuC3` IR upper readback bits (`7..1`), HuC1/HuC3 photodiode fade
//!   vs DC sensing, and simultaneous CGB `RP` + cartridge IR behaviour. Use §8
//!   (independent per-endpoint transceivers, `HuC3` `$00`/`$01` baseline).
//! - U-2069 — `MGB-007` Printer upper status bits (`7..4`), packet and inter-byte
//!   inactivity timeouts (100 ms vs `SameBoy`'s 256 s), empty-`DATA` prerequisite
//!   enforcement, `palette == $00`, `sheets != 1`, and fast CGB serial clock
//!   acceptance. Use §9 (Pan Docs status map, `SameBoy` framing/command baseline).
//! - U-2070 — `MGB-007` Printer physical print duration by height/sheets/margins/
//!   exposure, margin-unit pixel scale, and thermal exposure reflectance curve.
//!   Use §9.4 and §10 (1.0 s per 8-pixel row; presentation-layer exposure map).
//! - U-2071 — Independent quartz crystal tolerance (±20–50 ppm) between linked
//!   consoles, tight symmetric IR handshakes under exact-step lockstep, and
//!   observability of the 1-tick causal wire propagation delay. Use §3.2 and §4
//!   (common `2^24 Hz` crystal, `LINK_DELAY_TICKS = 1`).
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at ea667ad79aa2](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    reference authority (plan D1). `Core/timing.c:127–194` (IR warm-up, fade
//!    and noise), `215–235` (printer tick countdown), `238–294` (SIO master
//!    clock edge and `DIV` counter coupling), `522–560` (cycle dispatch);
//!    `Core/memory.c:361–373,409–411,940–956,1095–1102,1274–1282` (HuC1/HuC3 IR),
//!    `665–668,721–731,1441–1447,1583–1590,1745–1777` (`SB`, `SC`, `DIV`, `RP`);
//!    `Core/gb.c:1321–1396,1742–1744` (external serial shift API, disconnect,
//!    reset); `Core/printer.h:6–62`, `Core/printer.c:13–222` (Game Boy Printer);
//!    `libretro/libretro.c:338–370,1483–1494` and `Cocoa/Document.m:549–556,2661–2686`
//!    (two-console link and IR hookup).
//! 2. gbdev, [Pan Docs at 728441ad5455](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/Serial_Data_Transfer_(Link_Cable).md:1–111`,
//!    `src/External_Connectors.md:22–38`, `src/IR.md:1–65`,
//!    `src/Gameboy_Printer.md:1–135`, `src/Four_Player_Adapter.md:1–120`,
//!    `src/HuC1.md:1–53`, `src/HuC3.md:1–166`, `src/CGB_Registers.md:97–110`.
//! 3. Joonas Javanainen, [Game Boy: Complete Technical Reference at 8a7a0128e6cf](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/console/clocks.typ:8–22` (secondary external serial clock domain),
//!    `chapter/cartridges/huc1.typ:1–8`, `chapter/cartridges/huc3.typ:1–9`.
//! 4. Gambatte authors, [gambatte-libretro at c29be25df4e6](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/gambatte-memory.cpp:78–141,192–315,630–689,782–811,1174–1183`,
//!    `libgambatte/src/serial_io.h:1–81`, `libgambatte/src/infrared_io.h:1–73`,
//!    `libgambatte/src/mem/huc3.cpp:75–120`,
//!    `libgambatte/libretro/link_serial.cpp:1–200`,
//!    `libgambatte/libretro/link_infrared.cpp:1–150`.
//! 5. mGBA authors, [mGBA at 568c431e0dbd](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/sio.c:1–106`, `src/gb/sio/lockstep.c:1–284`,
//!    `src/gb/sio/printer.c:1–237`, `include/mgba/internal/gb/sio/printer.h:1–74`,
//!    `src/gb/io.c:75–77,200–210`, `src/gb/mbc/licensed.c:58–83`,
//!    `src/gb/mbc/huc-3.c:118–178`.
//! 6. ares authors, [ares at f14ca4059b78](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cpu/io.cpp:50–60,104–108,162–173,261–264`,
//!    `ares/gb/cpu/timing.cpp:20–51`, `ares/gb/cartridge/board/huc1.cpp:1–85`,
//!    `ares/gb/cartridge/board/huc3.cpp:1–77`.
//! 7. Tower of Power, `crates/top-session/src/gg_pair.rs:1–400`,
//!    `crates/top-core/src/sms/pair.rs:1–758`, `crates/top-sms/src/link.rs:1–80`,
//!    `crates/top-session/src/persistence.rs:661–706`,
//!    `crates/top-session/src/system.rs:726–739`,
//!    `docs/adr/0002-timebase-and-scheduling.md`,
//!    `docs/adr/0003-state-model.md` (§10),
//!    `docs/adr/0006-frontend-core-contract-and-video-backends.md` (§1.7),
//!    `docs/process/CLEAN-ROOM.md`, M-GB epic `#742` and issue `#769`.

use alloc::{vec, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::av::{FrameSink, Level, PcmBatch, PixelCode, Span};
use top_state::{
    Form, MachineIdentity, MemBlock, MemClass, MemId, Pod, Put, Scratch, StateError, Stateful,
    Synced,
};
use top_time::{DomainId, GbTimebase, Time};

use super::{
    GB_PIXEL_BLANK, Gb, GbCart, GbFrameBoundary, GbHostEvent, GbHostInputKind, GbInput, GbOutput,
    GbParameters, GbProfile, GbScalars, GbSerialState, Machine, MapperKind,
};
use crate::{
    Composition, Exec, Execution, Play, ResourceTable, RunOutcome, SubmitError, System, TableKind,
};

/// Fixed delivery grid, independent of both LCDs.
pub const PAIR_DELIVERY_TICKS: u64 = 280_896;
pub const LINK_DELAY_TICKS: u64 = 1;
const PANEL_WIDTH: usize = 160;
const PANEL_HEIGHT: usize = 144;
const PIXEL_BYTES: usize = 4;
const PANEL_BYTES: usize = PANEL_WIDTH * PANEL_HEIGHT * PIXEL_BYTES;
static BLANK_PANEL: [[u8; PIXEL_BYTES]; PANEL_WIDTH * PANEL_HEIGHT] =
    [GB_PIXEL_BLANK.0.to_le_bytes(); PANEL_WIDTH * PANEL_HEIGHT];
const PRINTER_RAM: usize = 8192;
const PRINTER_IMAGE: usize = 8000;
const PRINTER_BAND: usize = 640;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum GbSeat {
    #[default]
    A = 0,
    B = 1,
}

impl GbSeat {
    pub const ALL: [Self; 2] = [Self::A, Self::B];

    #[must_use]
    pub const fn peer(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

/// The wired connection. Each configuration reserves at most one printer.
/// `FourPlayerAdapter` is reserved for R-LINK §2.4 (#839).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SerialTopology {
    Disconnected,
    PeerConsole,
    Printer(GbSeat),
    FourPlayerAdapter,
}

/// Optical routing. `ExternalEmitter` is reserved for R-LINK §8.3.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrRoute {
    Disconnected,
    PairFacing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbPairOptions {
    pub serial: SerialTopology,
    pub infrared: IrRoute,
    pub ambient_light: bool,
}

impl Default for GbPairOptions {
    fn default() -> Self {
        Self {
            serial: SerialTopology::PeerConsole,
            infrared: IrRoute::Disconnected,
            ambient_light: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartIr {
    None,
    HuC1,
    HuC3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrCapabilities {
    pub cgb_rp: bool,
    pub cartridge: CartIr,
}

fn capabilities(board: &Machine) -> IrCapabilities {
    IrCapabilities {
        cgb_rp: board.is_native_cgb() && board.profile() != GbProfile::Agb,
        cartridge: match board.cart.config().mapper {
            MapperKind::Huc1 => CartIr::HuC1,
            MapperKind::Huc3 => CartIr::HuC3,
            _ => CartIr::None,
        },
    }
}

/// Core print payload emitted at the last trailing byte, with a seat-scoped source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrintedPage {
    pub at: Time,
    pub seat: GbSeat,
    pub height: u16,
    pub pixels: Vec<u8>,
    pub sheets: u8,
    pub margins: u8,
    pub palette: u8,
    pub exposure: u8,
}

/// Callbacks for output belonging to this advance. The core retains both LCDs.
pub trait GbPairOutput {
    fn pcm(&mut self, _seat: GbSeat, _batch: PcmBatch<'_>) {}
    fn picture(&mut self, _seat: GbSeat, _boundary: GbFrameBoundary, _pixels: &[u8]) {}
    fn printed(&mut self, _page: PrintedPage) {}
}

impl GbPairOutput for () {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LcdState {
    Blanked,
    Picture,
}

pub struct GbPairLcd<'a> {
    pub state: LcdState,
    /// Row-major canonical pixel codes as little-endian u32 words.
    pub pixels: &'a [u8],
    pub raster: u8,
    pub pixels_on_line: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbPairIdentity {
    pub seats: [(GbParameters, [u8; 32]); 2],
    pub options: GbPairOptions,
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub fingerprint: [u8; 16],
}

#[derive(Clone, Copy, Pod)]
pub(super) struct PanelState {
    #[id(1)]
    pub(super) x: u16,
    #[id(2)]
    pub(super) picture: bool,
}

impl PanelState {
    pub(super) const ZERO: Self = Self {
        x: 0,
        picture: false,
    };
}

pub(super) trait SeatPanelOutput<S> {
    fn pcm(&mut self, seat: S, batch: PcmBatch<'_>);
    fn picture(&mut self, seat: S, boundary: GbFrameBoundary, pixels: &[u8]);
}

impl<O: GbPairOutput> SeatPanelOutput<GbSeat> for O {
    fn pcm(&mut self, seat: GbSeat, batch: PcmBatch<'_>) {
        GbPairOutput::pcm(self, seat, batch);
    }

    fn picture(&mut self, seat: GbSeat, boundary: GbFrameBoundary, pixels: &[u8]) {
        GbPairOutput::picture(self, seat, boundary, pixels);
    }
}

pub(super) struct Panel<'a, O, S> {
    pub(super) seat: S,
    pub(super) state: &'a mut PanelState,
    pub(super) buffers: &'a mut [MemBlock; 2],
    pub(super) outward: &'a mut O,
}

impl<S: Copy, O: SeatPanelOutput<S>> Panel<'_, O, S> {
    pub(super) fn prepare<X: Exec>(
        &mut self,
        board: &mut Machine,
        exec: &mut Execution<'_, X>,
        at: u64,
    ) {
        if board.check_frame_boundary(at)
            && let Some(boundary) = board.board.last_boundary
        {
            self.boundary(boundary);
        }
        board.advance_audio(at, true, self);
        if board
            .board
            .events
            .iter()
            .take_while(|ev| ev.at == Some(at))
            .any(|ev| ev.kind == GbHostInputKind::Reset)
        {
            self.lcd_enable(at, false);
        }
        board.apply_inputs(exec, at);
    }

    fn boundary(&mut self, boundary: GbFrameBoundary) {
        if boundary.blanked {
            self.state.picture = false;
        } else if boundary.reason.is_real() {
            let [working, retained] = &mut *self.buffers;
            let written = retained.write(0, working.bytes());
            debug_assert!(written);
            self.state.picture = true;
        }
        if boundary.reason.is_real() {
            let pixels = if self.state.picture {
                self.buffers[1].bytes()
            } else {
                BLANK_PANEL.as_flattened()
            };
            self.outward.picture(self.seat, boundary, pixels);
        }
    }
}

impl<S: Copy, O: SeatPanelOutput<S>> FrameSink for Panel<'_, O, S> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        let y = usize::from(span.raster);
        if y >= PANEL_HEIGHT {
            return;
        }
        for code in codes {
            let x = usize::from(self.state.x);
            if x == PANEL_WIDTH {
                break;
            }
            let at = (y * PANEL_WIDTH + x) * PIXEL_BYTES;
            let written = self.buffers[0].write(at, &code.0.to_le_bytes());
            debug_assert!(written);
            self.state.x += 1;
        }
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.outward.pcm(self.seat, batch);
    }
}

impl<S: Copy, O: SeatPanelOutput<S>> GbOutput for Panel<'_, O, S> {
    fn raster_start(&mut self, _: u64, _: u8) {
        self.state.x = 0;
    }

    fn lcd_enable(&mut self, _: u64, enabled: bool) {
        if !enabled {
            self.state.picture = false;
            self.state.x = 0;
        }
    }
}

#[derive(Clone, Copy, Pod)]
struct IrReceiver {
    #[id(1)]
    warm: u32,
    #[id(2)]
    fade: u32,
}

impl IrReceiver {
    const ZERO: Self = Self { warm: 0, fade: 0 };
    fn advance(&mut self, dt: u32, enabled: bool, lit: bool) {
        fn move_counter(value: u32, dt: u32, up: bool, ceiling: u32) -> u32 {
            if up {
                value.saturating_add(dt).min(ceiling)
            } else {
                value.saturating_sub(dt)
            }
        }
        self.warm = move_counter(self.warm, dt, enabled, 68_096);
        self.fade = move_counter(self.fade, dt, lit, 96_096);
    }

    fn senses(self, lit: bool, noise: u32) -> bool {
        lit && self.warm >= 64_000
            && self.fade < 50_096
            && noise < (self.warm - 64_000)
            && noise < (50_096 - self.fade)
    }

    const fn valid(self) -> bool {
        self.warm <= 68_096 && self.fade <= 96_096
    }
}

#[derive(Clone, Copy, Pod)]
struct IrMedium {
    #[id(1)]
    receivers: [[IrReceiver; 2]; 2],
    #[id(2)]
    light: [u8; 2],
}

impl IrMedium {
    const ZERO: Self = Self {
        receivers: [[IrReceiver::ZERO; 2]; 2],
        light: [0; 2],
    };
    fn advance(&mut self, boards: &[Machine; 2], options: GbPairOptions, dt: u64) {
        let dt = u32::try_from(dt).unwrap_or(u32::MAX);
        for (i, board) in boards.iter().enumerate() {
            let caps = capabilities(board);
            let peer = options.infrared == IrRoute::PairFacing && self.light[i ^ 1] != 0;
            let ambient = options.ambient_light || peer;
            let [body, cart] = &mut self.receivers[i];
            body.advance(
                dt,
                caps.cgb_rp && board.board.rp_reg & 0xc0 == 0xc0,
                ambient || self.light[i] & 1 != 0,
            );
            cart.advance(
                dt,
                caps.cartridge != CartIr::None,
                ambient || self.light[i] & 2 != 0,
            );
        }
    }

    fn receive(&self, boards: &mut [Machine; 2], options: GbPairOptions) {
        for (i, board) in boards.iter_mut().enumerate() {
            let caps = capabilities(board);
            if !caps.cgb_rp && caps.cartridge == CartIr::None {
                continue;
            }
            let beam = options.ambient_light
                || (options.infrared == IrRoute::PairFacing && self.light[i ^ 1] != 0);
            let [body, cart] = self.receivers[i];
            let counters = (u64::from(board.timer.div_counter) << 16)
                | (u64::from(board.ppu.line) << 8)
                | u64::from(board.ppu.dot);
            let noise = top_state::xxh64(counters, &[0]) & 4095;
            let noise = u32::try_from(noise).unwrap_or_default();
            board.board.ir_rx_light =
                caps.cgb_rp && body.senses(beam || self.light[i] & 1 != 0, noise);
            board
                .cart
                .set_ir_input(cart.senses(beam || self.light[i] & 2 != 0, noise));
        }
    }
}

#[derive(Clone, Copy, Default, Pod)]
struct Drives {
    #[id(1)]
    data: [u8; 2],
    #[id(2)]
    light: [u8; 2],
    #[id(3)]
    clocks: [Option<bool>; 2],
}

impl Drives {
    const ZERO: Self = Self {
        data: [0; 2],
        light: [0; 2],
        clocks: [None; 2],
    };
    const INTERNAL: u8 = 2;
    const ARMED: u8 = 4;

    fn sample(boards: &[Machine; 2], clocks: [Option<bool>; 2]) -> Self {
        Self {
            data: boards.each_ref().map(|b| {
                u8::from(b.serial.sb & 0x80 != 0)
                    | ((b.serial.sc & 1) << 1)
                    | ((b.serial.sc & 0x80) >> 5)
            }),
            light: boards.each_ref().map(|b| {
                (u8::from(capabilities(b).cgb_rp) * (b.board.rp_reg & 1))
                    | (u8::from(b.cart.ir_output().unwrap_or(false)) << 1)
            }),
            clocks,
        }
    }

    const fn sample_peer(self, seat: GbSeat) -> bool {
        let p = self.data[seat.peer() as usize];
        if p & Self::ARMED == 0 {
            return false;
        }
        p & Self::INTERNAL != 0 || p & 1 != 0
    }

    fn valid(self) -> bool {
        self.data.into_iter().all(|v| v < 8) && self.light.into_iter().all(|v| v < 4)
    }
}

#[derive(Clone, Copy, Default, Pod)]
struct WireDelivery {
    #[id(1)]
    at: u64,
    #[id(2)]
    drives: Drives,
}

#[derive(Clone, Copy, Pod)]
struct Bridge {
    #[id(1)]
    drives: Drives,
    #[id(2)]
    pending: Option<WireDelivery>,
    #[id(3)]
    cable_unplugged: bool,
}

impl Bridge {
    const ZERO: Self = Self {
        drives: Drives::ZERO,
        pending: None,
        cable_unplugged: false,
    };
}

#[derive(Clone, Copy, Eq, PartialEq, Pod)]
#[repr(u8)]
enum Packet {
    Magic = 0,
    Sync = 1,
    Command = 2,
    Compression = 3,
    LengthLow = 4,
    LengthHigh = 5,
    Payload = 6,
    CheckLow = 7,
    CheckHigh = 8,
    Ack = 9,
    Status = 10,
}

#[derive(Clone, Copy, Pod)]
struct Printer {
    #[id(1)]
    packet: Packet,
    #[id(2)]
    command: u8,
    #[id(3)]
    compression: u8,
    #[id(4)]
    left: u16,
    #[id(5)]
    sum: u16,
    #[id(6)]
    expected: u16,
    #[id(7)]
    status: u8,
    #[id(8)]
    rx: u8,
    #[id(9)]
    bits: u8,
    #[id(10)]
    band: [u8; PRINTER_BAND],
    #[id(11)]
    decoded: u16,
    #[id(12)]
    saved: u16,
    #[id(13)]
    run: u8,
    #[id(14)]
    repeat: bool,
    #[id(15)]
    printing_until: Option<u64>,
    #[id(16)]
    idle_until: Option<u64>,
    #[id(17)]
    tx: u8,
}

impl Printer {
    fn deadline(&self) -> u64 {
        self.idle_until
            .unwrap_or(u64::MAX)
            .min(self.printing_until.unwrap_or(u64::MAX))
    }

    fn advance(&mut self, at: u64) {
        if self.printing_until == Some(at) {
            self.printing_until = None;
            self.status &= !2;
        }
        if self.idle_until == Some(at) {
            self.idle_until = None;
            self.packet = Packet::Magic;
            self.bits = 0;
            self.rx = 0;
        }
    }

    const fn reply_byte(&self) -> u8 {
        match self.packet {
            Packet::Ack => 0x81,
            Packet::Status => self.status,
            _ => 0,
        }
    }

    fn reply(&self) -> bool {
        let byte = if self.bits == 0 {
            self.reply_byte()
        } else {
            self.tx
        };
        byte & (0x80 >> self.bits) != 0
    }

    fn shift(
        &mut self,
        bit: bool,
        at: u64,
        seat: GbSeat,
        image: &mut MemBlock,
    ) -> Option<PrintedPage> {
        self.idle_until = Some(at.saturating_add(1 << 32));
        if self.bits == 0 {
            self.tx = self.reply_byte();
        }
        self.rx = (self.rx << 1) | u8::from(bit);
        self.bits += 1;
        if self.bits < 8 {
            return None;
        }
        self.bits = 0;
        let byte = core::mem::take(&mut self.rx);
        self.packet = match self.packet {
            Packet::Magic | Packet::Sync if byte == 0x88 => {
                // Clear checksum and packet errors on resync so a malformed packet cannot suppress later PRINTs.
                self.status &= !0x11;
                Packet::Sync
            }
            Packet::Sync if byte == 0x33 => Packet::Command,
            Packet::Magic | Packet::Sync => Packet::Magic,
            Packet::Command => {
                self.command = byte;
                self.sum = u16::from(byte);
                self.decoded = 0;
                self.run = 0;
                self.repeat = false;
                Packet::Compression
            }
            Packet::Compression => {
                self.compression = byte;
                self.add(byte);
                Packet::LengthLow
            }
            Packet::LengthLow => {
                self.left = u16::from(byte);
                self.add(byte);
                Packet::LengthHigh
            }
            Packet::LengthHigh => {
                self.left |= u16::from(byte) << 8;
                self.add(byte);
                if self.left == 0 {
                    Packet::CheckLow
                } else {
                    Packet::Payload
                }
            }
            Packet::Payload => {
                self.add(byte);
                self.decode(byte);
                self.left -= 1;
                if self.left == 0 {
                    Packet::CheckLow
                } else {
                    Packet::Payload
                }
            }
            Packet::CheckLow => {
                self.expected = u16::from(byte);
                Packet::CheckHigh
            }
            Packet::CheckHigh => {
                self.expected |= u16::from(byte) << 8;
                self.accept(image);
                Packet::Ack
            }
            Packet::Ack => Packet::Status,
            Packet::Status => {
                self.packet = Packet::Magic;
                if self.command == 2 && self.status & 0x11 == 0 {
                    return Some(self.print(at, seat, image.bytes()));
                }
                return None;
            }
        };
        None
    }

    fn add(&mut self, byte: u8) {
        self.sum = self.sum.wrapping_add(u16::from(byte));
    }

    fn decode(&mut self, byte: u8) {
        if self.compression & 1 == 0 {
            self.append(byte, 1);
        } else if self.run == 0 {
            self.repeat = byte & 0x80 != 0;
            self.run = (byte & 0x7f) + if self.repeat { 2 } else { 1 };
        } else if self.repeat {
            self.append(byte, self.run);
            self.run = 0;
        } else {
            self.append(byte, 1);
            self.run -= 1;
        }
    }

    fn append(&mut self, byte: u8, count: u8) {
        let start = usize::from(self.decoded);
        let end = (start + usize::from(count)).min(PRINTER_BAND);
        self.band[start..end].fill(byte);
        self.decoded = u16::try_from(end).unwrap_or_default();
    }

    fn accept(&mut self, image: &mut MemBlock) {
        if self.sum != self.expected {
            self.status |= 1;
            return;
        }
        if self.run != 0 {
            self.status |= 0x10;
            return;
        }
        match (self.command, self.decoded) {
            (1, 0) => {
                self.saved = 0;
                self.status = 0;
                self.printing_until = None;
            }
            (2, 4) | (4 | 15, 0) => {}
            (4, len) => {
                let start = usize::from(self.saved);
                let count = usize::from(len).min(PRINTER_IMAGE - start);
                let written = image.write(start, &self.band[..count]);
                debug_assert!(written);
                self.saved += u16::try_from(count).unwrap_or_default();
                if self.saved != 0 {
                    self.status |= 8;
                }
            }
            _ => self.status |= 0x10,
        }
    }

    fn print(&mut self, at: u64, seat: GbSeat, image: &[u8]) -> PrintedPage {
        let sheets = self.band[0];
        let height = if sheets == 0 { 0 } else { self.saved / 320 * 8 };
        let palette = self.band[2];
        let mut pixels = vec![0; PANEL_WIDTH * usize::from(height)];
        for (y, row) in pixels.chunks_exact_mut(PANEL_WIDTH).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                let index = (y / 8 * 20 + x / 8) * 16 + (y % 8) * 2;
                let shift = 7 - x % 8;
                let colour = (image[index] >> shift & 1) | ((image[index + 1] >> shift & 1) << 1);
                *pixel = palette >> (colour * 2) & 3;
            }
        }
        self.saved = 0;
        self.status = 6;
        self.printing_until = Some(at.saturating_add((u64::from(height) * 2_097_152).max(1024)));
        PrintedPage {
            at: Time::gb(at),
            seat,
            height,
            pixels,
            sheets,
            margins: self.band[1],
            palette,
            exposure: self.band[3] & 0x7f,
        }
    }

    fn valid(&self, at: u64) -> bool {
        self.bits < 8
            && self.status & !0x1f == 0
            && (self.status & 2 != 0) == self.printing_until.is_some()
            && usize::from(self.decoded) <= PRINTER_BAND
            && usize::from(self.saved) <= PRINTER_IMAGE
            && self.run <= 129
            && (self.packet != Packet::Payload || self.left != 0)
            && self
                .printing_until
                .is_none_or(|t| t >= at && t - at <= 419_430_400)
            && self.idle_until.is_none_or(|t| t >= at && t - at <= 1 << 32)
    }
}

impl Printer {
    const COLD: Self = Self {
        packet: Packet::Magic,
        command: 0,
        compression: 0,
        left: 0,
        sum: 0,
        expected: 0,
        status: 0,
        rx: 0,
        bits: 0,
        band: [0; PRINTER_BAND],
        decoded: 0,
        saved: 0,
        run: 0,
        repeat: false,
        printing_until: None,
        idle_until: None,
        tx: 0,
    };
}

pub enum GbPair {}

#[derive(Clone, Copy, Pod)]
struct PairState {
    #[id(1)]
    bridge: Bridge,
    #[id(2)]
    panels: [PanelState; 2],
}

#[derive(Clone, Copy, Pod)]
pub struct GbPairScalars {
    #[id(1)]
    pair: PairState,
    #[id(2)]
    boards: [GbScalars; 2],
    #[id(3)]
    infrared: IrMedium,
    #[id(4)]
    printer: Printer,
}

pub struct GbPairMachine {
    boards: [Machine; 2],
    config: ([GbParameters; 2], GbPairOptions),
    bridge: Bridge,
    infrared: IrMedium,
    panels: [PanelState; 2],
    pictures: [[MemBlock; 2]; 2],
    printer: Printer,
    image: Option<MemBlock>,
}

impl Stateful for GbPairMachine {
    type Scalars = GbPairScalars;
    type Config = ([GbParameters; 2], GbPairOptions);
    const CHUNK: [u8; 4] = *b"GBPR";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        for (board, state) in self.boards.iter_mut().zip(&src.boards) {
            board.load_scalars(state);
        }
        self.bridge = src.pair.bridge;
        self.infrared = src.infrared;
        self.panels = src.pair.panels;
        self.printer = src.printer;
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe::<PairState, _>(w, [0; 4], Self::CHUNK, Self::VERSION);
        for prefix in *b"AB" {
            top_state::describe_instance::<Machine, _>([prefix, 0, 0, 0], w);
        }
        describe::<IrMedium, _>(w, *b"IR\0\0", *b"GBIR", 1);
        describe::<Printer, _>(w, *b"PT\0\0", *b"GBPT", 1);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        hash_scalar(&mut f, [0; 4], Self::CHUNK, &s.pair);
        for (prefix, board) in (*b"AB").into_iter().zip(&s.boards) {
            hash_scalar(&mut f, [prefix, 0, 0, 0], Machine::CHUNK, board);
        }
        hash_scalar(&mut f, *b"IR\0\0", *b"GBIR", &s.infrared);
        hash_scalar(&mut f, *b"PT\0\0", *b"GBPT", &s.printer);
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        for (board, params) in s.boards.iter().zip(&config.0) {
            Machine::validate(board, params)?;
        }
        if !s.pair.bridge.drives.valid()
            || s.pair.bridge.drives.clocks != [None; 2]
            || s.infrared.light != s.pair.bridge.drives.light
            || !s
                .infrared
                .receivers
                .into_iter()
                .flatten()
                .all(IrReceiver::valid)
            || s.pair
                .panels
                .iter()
                .any(|panel| usize::from(panel.x) > PANEL_WIDTH)
            || (s.pair.bridge.cable_unplugged && config.1.serial != SerialTopology::PeerConsole)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Self::Scalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        for (board, params) in s.boards.iter().zip(&config.0) {
            Machine::validate_timing(board, params, cut)?;
        }
        if s.boards[0].mixer.index != s.boards[1].mixer.index
            || s.pair
                .bridge
                .pending
                .is_some_and(|p| p.at != cut.edge || !p.drives.valid())
            || !s.printer.valid(cut.edge)
            || (!matches!(config.1.serial, SerialTopology::Printer(_))
                && (s.printer.packet != Packet::Magic || s.printer.deadline() != u64::MAX))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for (board, pictures) in self.boards.iter().zip(&self.pictures) {
            board.blocks(&mut f);
            pictures.iter().for_each(&mut f);
        }
        self.image.iter().for_each(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for (board, pictures) in self.boards.iter_mut().zip(&mut self.pictures) {
            board.blocks_mut(&mut f);
            pictures.iter_mut().for_each(&mut f);
        }
        self.image.iter_mut().for_each(f);
    }
}

pub(super) fn describe<P: Pod, W: Put>(w: &mut W, path: [u8; 4], tag: [u8; 4], version: u16) {
    w.put(&path);
    w.put(&tag);
    version.put(w);
    P::describe(w);
}

pub(super) fn hash_scalar<P: Pod>(
    f: &mut impl FnMut([u8; 4], [u8; 4], u64),
    path: [u8; 4],
    tag: [u8; 4],
    state: &P,
) {
    f(path, tag, top_state::scalar_hash(path, tag, state));
}

pub(super) const fn seat_path(i: usize) -> u8 {
    b"ABCD"[i]
}

pub(super) fn scoped_copy(i: usize, block: &MemBlock) -> MemBlock {
    let old = block.id();
    let id = MemId {
        path: [seat_path(i), old.path[0], old.path[1], old.path[2]],
        key: old.key,
    };
    let mut scoped = MemBlock::new(id, block.class(), block.len());
    let written = scoped.write(0, block.bytes());
    debug_assert!(written);
    scoped
}

static PAIR_TABLE: ResourceTable =
    ResourceTable::exact::<1, { crate::Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"GB/two-seat/one-tick-link/v1")
    });

impl Composition for GbPair {
    type Machine = GbPairMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Gb;

    fn table(_: TableKind) -> &'static ResourceTable {
        &PAIR_TABLE
    }

    fn reference_bounds(_: &GbPairMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        GbTimebase.reference_bounds(from, target)
    }

    fn scalar_seed(m: &GbPairMachine) -> GbPairScalars {
        m.scalars()
    }

    fn run<X: Exec>(m: &mut GbPairMachine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from, &mut ());
    }
}

impl GbPairMachine {
    fn scalars(&self) -> GbPairScalars {
        GbPairScalars {
            boards: self.boards.each_ref().map(Machine::scalars),
            pair: PairState {
                bridge: self.bridge,
                panels: self.panels,
            },
            infrared: self.infrared,
            printer: self.printer,
        }
    }

    const fn topology(&self) -> SerialTopology {
        if self.bridge.cable_unplugged {
            SerialTopology::Disconnected
        } else {
            self.config.1.serial
        }
    }

    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        out: &mut impl GbPairOutput,
    ) {
        let mut previous = from;
        let mut rtc = from.saturating_sub(1);
        loop {
            let deadlines = self.boards.each_ref().map(Machine::next_event_tick);
            let wire = self.bridge.pending.map_or(u64::MAX, |p| p.at);
            let at = deadlines[0]
                .min(deadlines[1])
                .min(wire)
                .min(self.printer.deadline());
            let to = at.min(exec.stop_at);
            self.infrared
                .advance(&self.boards, self.config.1, to - previous);
            for board in &mut self.boards {
                board.cart.tick_rumble(to - previous);
                let through = if at < exec.stop_at {
                    to
                } else {
                    to.saturating_sub(1)
                };
                board.cart.tick_rtc(through.saturating_sub(rtc));
            }
            if at >= exec.stop_at {
                break;
            }
            previous = at;
            rtc = at;
            exec.verify_cut(at);
            self.step(at, deadlines, exec, out);
        }
        for (i, board) in self.boards.iter_mut().enumerate() {
            let mut panel = Panel {
                seat: GbSeat::ALL[i],
                state: &mut self.panels[i],
                buffers: &mut self.pictures[i],
                outward: out,
            };
            board.advance_audio(exec.stop_at, false, &mut panel);
        }
    }

    fn step<X: Exec>(
        &mut self,
        at: u64,
        deadlines: [u64; 2],
        exec: &mut Execution<'_, X>,
        out: &mut impl GbPairOutput,
    ) {
        let due = deadlines.map(|deadline| deadline == at);
        for (i, board) in self.boards.iter_mut().enumerate() {
            if !due[i] {
                continue;
            }
            let mut panel = Panel {
                seat: GbSeat::ALL[i],
                state: &mut self.panels[i],
                buffers: &mut self.pictures[i],
                outward: out,
            };
            panel.prepare(board, exec, at);
        }
        self.deliver(at, out);
        self.printer.advance(at);
        self.infrared.receive(&mut self.boards, self.config.1);
        let topology = self.topology();
        let drives = self.bridge.drives;
        let mut clocks = [None; 2];
        for (i, board) in self.boards.iter_mut().enumerate() {
            let seat = GbSeat::ALL[i];
            board.serial.incoming_line = match topology {
                SerialTopology::PeerConsole => drives.sample_peer(seat),
                SerialTopology::Printer(attached) if attached == seat => self.printer.reply(),
                SerialTopology::Disconnected
                | SerialTopology::Printer(_)
                | SerialTopology::FourPlayerAdapter => true,
            };
            if due[i] {
                let mut panel = Panel {
                    seat,
                    state: &mut self.panels[i],
                    buffers: &mut self.pictures[i],
                    outward: out,
                };
                clocks[i] = step_seat(board, at, exec, &mut panel);
            }
        }
        let next_drives = Drives::sample(&self.boards, clocks);
        if next_drives.data != drives.data
            || next_drives.light != drives.light
            || clocks != [None; 2]
        {
            self.bridge.pending = Some(WireDelivery {
                at: at + LINK_DELAY_TICKS,
                drives: next_drives,
            });
        }
    }

    fn deliver(&mut self, at: u64, out: &mut impl GbPairOutput) {
        if self.bridge.pending.is_none_or(|p| p.at != at) {
            return;
        }
        let Some(delivery) = self.bridge.pending.take() else {
            return;
        };
        let topology = self.topology();
        self.bridge.drives = delivery.drives;
        self.bridge.drives.clocks = [None; 2];
        self.infrared.light = delivery.drives.light;
        for (seat, clock) in GbSeat::ALL.into_iter().zip(delivery.drives.clocks) {
            let Some(bit) = clock else { continue };
            match topology {
                SerialTopology::PeerConsole => {
                    let peer = &mut self.boards[seat.peer() as usize];
                    if peer
                        .serial
                        .clock_external_bit(bit)
                        .is_some_and(|(_, irq)| irq)
                    {
                        peer.board.if_reg |= 0x08;
                    }
                }
                SerialTopology::Printer(attached) if attached == seat => {
                    if let Some(image) = &mut self.image {
                        if let Some(page) = self.printer.shift(bit, at, seat, image) {
                            out.printed(page);
                        }
                    }
                }
                SerialTopology::Disconnected
                | SerialTopology::Printer(_)
                | SerialTopology::FourPlayerAdapter => {}
            }
        }
    }
}

pub(super) fn step_seat<X: Exec>(
    board: &mut Machine,
    at: u64,
    exec: &mut Execution<'_, X>,
    panel: &mut impl GbOutput,
) -> Option<bool> {
    board.check_stop_wake(at);
    let initial = board.serial;
    board.step_cpu_boundary_and_grant::<_, false>(exec, at, None);
    let after_boundary = board.serial;
    board.step_devices_phase1::<_, false>(at, panel, None);
    board.flush_ppu_irqs::<false>(at, None);
    let reload_before = board.timer.reload_phase;
    board.step_cpu_strobe::<_, _, false>(exec, at, panel, None);
    board.flush_ppu_irqs::<false>(at, None);
    if !board.timer.stopped && board.board.next_div_tick_at == at {
        let skip_reload = matches!(reload_before, super::ReloadPhase::Idle)
            && matches!(board.timer.reload_phase, super::ReloadPhase::Pending);
        let tap_before = board.apu_div_level();
        let edges = board
            .timer
            .tick_t_cycle_after_strobe(board.board.double_speed, skip_reload);
        board.apply_divider_edges(edges, tap_before);
        board.board.next_div_tick_at = at.saturating_add(board.board.cpu_t_ticks());
    }
    let after_divider = board.serial;
    board.step_halt_sample(at);
    shifted(initial, after_boundary)
        .or_else(|| shifted(after_boundary, after_divider))
        .or_else(|| shifted(after_divider, board.serial))
}

const fn shifted(before: GbSerialState, after: GbSerialState) -> Option<bool> {
    // Includes forced clock toggles from SC writes and divider resets.
    if before.internal_armed() && before.clock_phase && !after.clock_phase {
        Some(before.sb & 0x80 != 0)
    } else {
        None
    }
}

pub(super) fn queue_input(
    events: &mut [GbHostEvent],
    at: u64,
    input: GbInput,
) -> Result<(), SubmitError> {
    let free = events
        .iter()
        .position(|event| event.at.is_none())
        .ok_or(SubmitError::Full)?;
    let pos = events[..free].partition_point(|event| event.at.is_some_and(|t| t <= at));
    let (kind, value) = match input {
        GbInput::Buttons(mask) => (GbHostInputKind::Buttons, mask),
        GbInput::Reset => (GbHostInputKind::Reset, 0),
    };
    events[pos..=free].rotate_right(1);
    events[pos] = GbHostEvent {
        at: Some(at),
        kind,
        value,
    };
    Ok(())
}

pub(super) fn panel_buffers(i: usize) -> [MemBlock; 2] {
    [1, 2].map(|key| {
        let mut buffer = MemBlock::new(
            MemId {
                path: [seat_path(i), 0xff, 0, 0],
                key,
            },
            MemClass::Volatile,
            PANEL_BYTES,
        );
        let written = buffer.write(0, BLANK_PANEL.as_flattened());
        debug_assert!(written);
        buffer
    })
}

pub(super) fn panel_lcd(state: PanelState, buffers: &[MemBlock; 2], raster: u8) -> GbPairLcd<'_> {
    GbPairLcd {
        state: if state.picture {
            LcdState::Picture
        } else {
            LcdState::Blanked
        },
        pixels: if state.picture {
            buffers[1].bytes()
        } else {
            BLANK_PANEL.as_flattened()
        },
        raster,
        pixels_on_line: state.x,
    }
}

impl System<GbPair> {
    pub const PRESERVES_STATE_ON_LOAD_FAILURE: bool = true;

    /// Couple two already resolved cold-boot GB machines on a common cut.
    ///
    /// # Errors
    /// Rejects advanced or provisional seats and incompatible state layouts.
    pub fn gb_pair_from_seats(
        seats: [System<Gb>; 2],
        options: GbPairOptions,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        for seat in &seats {
            seat.machine.canonical()?;
            if seat.cut() != Time::gb(0) {
                return Err(StateError::InvalidScalar);
            }
        }
        let mut boards = seats.map(|seat| seat.machine.sys);
        let mut digest = Sha256::new();
        digest.update(b"GB pair v1");
        for (i, board) in boards.iter_mut().enumerate() {
            digest.update(board.fingerprint(super::state::POLICY, &[]));
            // Standalone memory remains at its original paths. Each pair seat
            // gets a disjoint subtree including identical cartridge geometries.
            board.blocks_mut(|block| *block = scoped_copy(i, block));
        }
        let topology = match options.serial {
            SerialTopology::Disconnected => 0,
            SerialTopology::PeerConsole => 1,
            SerialTopology::Printer(GbSeat::A) => 2,
            SerialTopology::Printer(GbSeat::B) => 3,
            SerialTopology::FourPlayerAdapter => return Err(StateError::InvalidScalar),
        };
        digest.update([
            topology,
            u8::from(options.infrared == IrRoute::PairFacing),
            u8::from(options.ambient_light),
        ]);
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        let machine = GbPairMachine::new(boards, options);
        let mut machine = Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: super::state::BEHAVIOUR_EPOCH,
                tables: PAIR_TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity: u16::try_from(2 * super::HOST_EVENT_SLOTS).unwrap_or_default(),
            },
        )?;
        machine.set_cut(Time::gb(0));
        Ok(Self::new(machine))
    }

    #[must_use]
    pub fn gb_pair_identity(&self) -> GbPairIdentity {
        GbPairIdentity {
            seats: self
                .machine
                .sys
                .boards
                .each_ref()
                .map(|b| (b.parameters, b.medium.hash)),
            options: self.machine.sys.config.1,
            behaviour_epoch: self.behaviour_epoch(),
            schema: self.machine.schema_digest(),
            fingerprint: self.machine.identity_fingerprint(),
        }
    }

    #[must_use]
    pub const fn gb_pair_topology(&self) -> SerialTopology {
        self.machine.sys.topology()
    }

    /// Set cable presence at the current cut. Printer and optical wiring are fixed.
    ///
    /// # Errors
    /// Rejects a provisional cut or a pair with a different configured accessory.
    pub fn gb_pair_set_cable(&mut self, connected: bool) -> Result<(), StateError> {
        self.machine.canonical()?;
        let m = &mut self.machine.sys;
        if m.config.1.serial != SerialTopology::PeerConsole {
            return Err(StateError::InvalidScalar);
        }
        if m.bridge.cable_unplugged == connected {
            m.bridge.cable_unplugged = !connected;
            if let Some(pending) = &mut m.bridge.pending {
                pending.drives.clocks = [None; 2];
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn gb_pair_ir(&self, seat: GbSeat) -> IrCapabilities {
        capabilities(&self.machine.sys.boards[seat as usize])
    }

    #[must_use]
    pub fn gb_pair_lcd(&self, seat: GbSeat) -> GbPairLcd<'_> {
        let i = seat as usize;
        let m = &self.machine.sys;
        panel_lcd(m.panels[i], &m.pictures[i], m.boards[i].ppu.line)
    }

    #[must_use]
    pub fn gb_pair_pcm_positions(&self) -> [u64; 2] {
        self.machine
            .sys
            .boards
            .each_ref()
            .map(|board| board.mixer.index)
    }

    #[must_use]
    pub fn gb_pair_peek(&self, seat: GbSeat, addr: u16) -> u8 {
        self.machine.sys.boards[seat as usize].peek(addr, self.cut().edge)
    }

    #[must_use]
    pub const fn gb_pair_cart(&self, seat: GbSeat) -> &GbCart {
        &self.machine.sys.boards[seat as usize].cart
    }

    pub fn gb_pair_confirm_saved(&mut self, seat: GbSeat, generation: u64) -> bool {
        self.machine.sys.boards[seat as usize]
            .cart
            .confirm_saved(generation)
    }

    #[must_use]
    pub fn gb_pair_rumble(&self, seat: GbSeat) -> Option<Level> {
        self.gb_pair_cart(seat).rumble_level(u32::from(seat as u8))
    }

    /// Queue a seat's input in timestamp and acceptance order.
    ///
    /// # Errors
    /// Rejects a foreign domain, provisional cut, past tick or full queue.
    pub fn gb_pair_submit(
        &mut self,
        seat: GbSeat,
        at: Time,
        input: GbInput,
    ) -> Result<(), SubmitError> {
        if !GbTimebase.is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        self.machine.canonical().map_err(|_| SubmitError::Invalid)?;
        let events = &mut self.machine.sys.boards[seat as usize].board.events;
        queue_input(events, at.edge, input)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Queue one reset for both seats with all-or-nothing admission.
    ///
    /// # Errors
    /// Rejects invalid timestamps and full queues.
    pub fn gb_pair_reset(&mut self, at: Time) -> Result<(), SubmitError> {
        if self
            .machine
            .sys
            .boards
            .iter()
            .any(|b| b.board.events.last().is_some_and(|e| e.at.is_some()))
        {
            return Err(SubmitError::Full);
        }
        self.gb_pair_submit(GbSeat::A, at, GbInput::Reset)?;
        self.gb_pair_submit(GbSeat::B, at, GbInput::Reset)
    }

    #[must_use]
    pub fn gb_pair_next_cut(&self) -> Time {
        let start = self.cut().edge / PAIR_DELIVERY_TICKS * PAIR_DELIVERY_TICKS;
        Time::gb(
            start
                .saturating_add(PAIR_DELIVERY_TICKS)
                .min(GbTimebase::HORIZON - 1),
        )
    }

    /// Run to an exclusive target, capped by the current pair delivery slice.
    pub fn gb_pair_run(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        out: &mut impl GbPairOutput,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if GbPair::reference_bounds(&self.machine.sys, from, horizon).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self.machine.canonical() {
            return RunOutcome::StateError(error);
        }
        let target = Time::gb(horizon.edge.min(self.gb_pair_next_cut().edge));
        if target != from {
            self.machine.begin_provisional();
            let mut run = Execution::new_reference(exec, target, &PAIR_TABLE);
            self.machine.sys.advance(&mut run, from.edge, out);
            self.machine.set_cut(target);
        }
        RunOutcome::Reached(target)
    }

    #[must_use]
    pub const fn gb_pair_state_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Encode the ordered pair in the positional state envelope.
    ///
    /// # Errors
    /// Rejects a provisional cut or an undersized output buffer.
    pub fn gb_pair_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<GbPairMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// Validate both seat state trees and peripheral state before changing either.
    ///
    /// # Errors
    /// Rejects incompatible identity, schema, malformed data or inconsistent cuts.
    pub fn gb_pair_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<GbPairMachine>,
    ) -> Result<(), StateError> {
        if bytes.len() != self.gb_pair_state_len() {
            return Err(StateError::Layout);
        }
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            bytes,
            scratch,
            GbPairMachine::validate_cut,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}

impl GbPairMachine {
    fn new(boards: [Machine; 2], options: GbPairOptions) -> Self {
        let params = boards.each_ref().map(|board| board.parameters);
        let drives = Drives::sample(&boards, [None; 2]);
        Self {
            config: (params, options),
            boards,
            bridge: Bridge {
                drives,
                ..Bridge::ZERO
            },
            infrared: IrMedium {
                light: drives.light,
                ..IrMedium::ZERO
            },
            panels: [PanelState::ZERO; 2],
            pictures: core::array::from_fn(panel_buffers),
            printer: Printer::COLD,
            image: matches!(options.serial, SerialTopology::Printer(_)).then(|| {
                MemBlock::new(
                    MemId {
                        path: *b"PT\0\0",
                        key: 1,
                    },
                    MemClass::Volatile,
                    PRINTER_RAM,
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_master_receives_zero_from_a_disarmed_internal_peer() {
        let drives = Drives {
            data: [Drives::ARMED | Drives::INTERNAL, Drives::INTERNAL | 1],
            ..Drives::ZERO
        };
        let mut master = GbSerialState::cold();
        master.write_sb(0xff);
        assert!(!master.write_sc(0x81, false));
        for bit in 0..8 {
            master.incoming_line = drives.sample_peer(GbSeat::A);
            assert!(!master.tick_divider_edge());
            assert_eq!(master.tick_divider_edge(), bit == 7);
        }
        assert_eq!(master.read_sb(), 0);
    }

    fn exchange(
        printer: &mut Printer,
        image: &mut MemBlock,
        at: &mut u64,
        byte: u8,
    ) -> (u8, Option<PrintedPage>) {
        let mut reply = 0;
        let mut page = None;
        for shift in (0..8).rev() {
            reply = (reply << 1) | u8::from(printer.reply());
            *at += 2048;
            let finished = printer.shift(byte >> shift & 1 != 0, *at, GbSeat::A, image);
            page = page.or(finished);
        }
        (reply, page)
    }

    fn packet(
        printer: &mut Printer,
        image: &mut MemBlock,
        at: &mut u64,
        payload: &[u8],
        corrupt: bool,
    ) -> (u8, Option<PrintedPage>) {
        for byte in [0x88, 0x88, 0x33] {
            assert_eq!(exchange(printer, image, at, byte).0, 0);
        }
        let sum = payload.iter().map(|&b| u16::from(b)).sum::<u16>() ^ u16::from(corrupt);
        for &byte in payload.iter().chain(&sum.to_le_bytes()) {
            assert_eq!(exchange(printer, image, at, byte).0, 0);
        }
        assert_eq!(exchange(printer, image, at, 0).0, 0x81);
        exchange(printer, image, at, 0)
    }

    #[test]
    fn printer_rejects_bad_checksum_and_maps_rle_tiles_at_the_status_byte() {
        let mut printer = Printer::COLD;
        let mut image = MemBlock::new(
            MemId {
                path: *b"PT\0\0",
                key: 1,
            },
            MemClass::Volatile,
            PRINTER_RAM,
        );
        let mut at = 0;
        let data = [4, 1, 6, 0, 0xff, 0xff, 0xff, 0xff, 0xbc, 0xff];
        assert_eq!(
            packet(&mut printer, &mut image, &mut at, &data, true),
            (1, None)
        );
        assert_eq!(printer.saved, 0);
        assert_eq!(
            packet(&mut printer, &mut image, &mut at, &data, false),
            (8, None)
        );
        let print = [2, 0, 4, 0, 1, 0x12, 0xe4, 0x40];
        let (reply, page) = packet(&mut printer, &mut image, &mut at, &print, false);
        assert_eq!(reply, 8);
        let page = page.unwrap();
        assert_eq!(
            (page.at, page.height, page.margins),
            (Time::gb(at), 8, 0x12)
        );
        assert_eq!(page.pixels, vec![3; 160 * 8]);
        assert_eq!(printer.status, 6);
        printer.advance(at + 16_777_216);
        assert_eq!(printer.status, 4);
    }

    #[test]
    fn ir_receivers_keep_warmup_and_fade_independent() {
        let mut body = IrReceiver::ZERO;
        let mut cart = IrReceiver::ZERO;
        body.advance(68_096, true, false);
        cart.advance(68_096, true, true);
        assert!(body.senses(true, 4095));
        assert!(!cart.senses(true, 0));
        cart.advance(68_096, true, false);
        assert!(cart.senses(true, 4095));
        body.advance(68_096, false, false);
        assert!(!body.senses(true, 0));
    }
}
