// SPDX-License-Identifier: MPL-2.0
//! Game Boy Four-Player Adapter (`DMG-07`, Motorola `402038`) — deterministic
//! four-seat serial hub and session contract.
//!
//! # Used in
//!
//! - **DMG** (`DMG-01` through `DMG-CPU-C`): primary physical target using
//!   Generation-1 6-pin link connectors; Seat A (Player 1) plugs directly into
//!   the adapter's permanently attached male cable and supplies `+5 V DC`
//!   power. \[1]\[3]
//! - **MGB / MGL / CGB / AGB / AGS / GBP / SGB2**: electrically compatible on
//!   all four ports via passive physical plug adapters (`MGB-004` on Seat A to
//!   carry `+5 V VCC`, and `MGB-010` / universal link cables on Seats B–D).
//!   Mixed console profiles (for example DMG + MGB + CGB in one session) work
//!   natively because the adapter drives every seat's external `SCK` pin
//!   directly. \[1]\[2]\[3]
//! - **Verified software**: licensed DMG-07 titles including *F-1 Race*, *Wave
//!   Race*, *Yoshi's Cookie*, *Faceball 2000*, *Super R.C. Pro-Am*, *Top Rank
//!   Tennis*, *F1 Pole Position* (*Nakajima Satoru F-1 Hero GB '92*), *Nakajima
//!   Satoru F-1 Hero GB World Championship '91*, *Trax*, *Janshirou* I/II,
//!   *Jantaku Boy*, *Jinsei Game Densetsu*, *Super Momotarou Dentetsu*,
//!   *Nekketsu Koukou Dodge Ball-Bu*, *Downtown Nekketsu Koushinkyoku*,
//!   *Chachamaru Panic*, *America Oudan Ultra Quiz*, *Trump Boy II*, *Uno:
//!   Small World* 1/2, plus open-source hardware-verified homebrew (*Den of
//!   Snakes*). \[2]\[3]\[4]
//! - **Relation to R-LINK and R-SYS**: single-console `SB`/`SC`/`IF.3` register
//!   mechanics live in `crates/top-core/src/gb/serial.rs` (R-SYS `#761`); the
//!   two-console link/IR/Printer baseline and the reserved
//!   `SerialTopology::FourPlayerAdapter` hook live in
//!   `crates/top-core/src/gb/pair.rs` (R-LINK `#769`, §2.4). This module
//!   specifies the deterministic four-seat `DMG-07` hub, its wire protocol and
//!   clock model, and the four-console session architecture (`#839`).
//!
//! **Unknown-slot remapping note (`#839`)**: the original `#839` issue text
//! referenced `U-2065..U-2071`, which were already allocated by `#769` R-LINK
//! (`U-2065..U-2071`) and `#780` R-SGB (`U-2072..U-2075`). This specification
//! therefore allocates its unknowns in the free pre-partitioned M-GB slots
//! **`U-2076`..`U-2079`** without touching `U-2065..U-2075` or sibling `#821`
//! slots `U-2018..U-2023`.
//!
//! # Overview
//!
//! Standard Game Boy serial ports (`SB` `$FF01`, `SC` `$FF02`) support only
//! point-to-point full-duplex exchanges between two consoles. The `DMG-07`
//! solves four-player multiplayer by inserting an active microcontroller hub
//! (a mask-ROM Motorola part marked `402038`, associated with the 68HC05
//! family, clocked by an onboard resonator) between up to four handhelds:
//!
//! 1. **Sole external clock master.** The `DMG-07` drives `SCK` (pin 5) to all
//!    four ports simultaneously at a constant ~`62.66 kHz` (`~15.95 µs` bit
//!    period) during active byte bursts. Every connected Game Boy MUST stay in
//!    external-clock mode (`SC = $80`, bit 7 armed, bit 0 clear); asserting
//!    internal clock (`SC.0 = 1`) contends electrically with the hub's clock
//!    driver and corrupts transfers. \[1]\[2]\[3] (hw-measured)
//! 2. **Two operational phases.** On power-up (when Seat A supplies `+5 V`),
//!    the hub enters **Ping / Status** phase, broadcasting 4-byte presence
//!    packets (`$FE, STAT1, STAT2, STAT3`) while collecting `$88/$88`
//!    acknowledgements plus `RATE` and `SIZE` configuration bytes. A `4 × $AA`
//!    start command switches the hub through a `4 × $CC` indicator packet into
//!    **Transmission / Packet** phase, where it double-buffers `SIZE` (`1..=4`)
//!    bytes from each seat and broadcasts the concatenated `4 × SIZE`-byte
//!    packet (`[P1, P2, P3, P4]`) identically to all four seats on the next
//!    cycle. Sending `3..4 × $FF` returns the hub to Ping phase via a full
//!    `4 × SIZE`-byte `$FF` indicator packet. \[1]\[2]\[3]\[4] (hw-measured)
//! 3. **Shared deterministic timebase.** All four consoles, the `DMG-07` hub
//!    state machine and the causal wire latches advance on the single `2^24 Hz`
//!    (`16,777,216` ticks/s) Game Boy family grid (`DomainId::Gb`, ADR-0025
//!    §2) \[8]. Zero wall-clock time, host randomness, thread timing or
//!    floating-point arithmetic enters `top-core`.
//!
//! ```text
//! Event / interval                              Measured / nominal       2^24 Hz ticks (exact)
//! --------------------------------------------  -----------------------  ----------------------
//! Family scheduler tick (DomainId::Gb)          16,777,216 Hz            1 (~59.605 ns)
//! Nominal LCD frame / bounded quad cut          70,224 base T-cycles     280,896 (~16.7427 ms)
//! Causal hub <-> seat wire step (rev 1)         —                        1 (~59.605 ns)
//! Canonical 48 kHz stereo PCM boundary          48,000 Hz                floor(n * 131,072 / 375)
//! DMG-07 SCK bit period (all phases)            ~15.95 us (62.66 kHz)    268 (15.974 us; 62.60 kHz)
//! DMG-07 active 8-bit byte transfer             ~128 us                  2,144 (127.792 us)
//! Ping inter-byte gap (bytes 0->1, 1->2, 2->3)  1.42–1.43 ms             23,824 (1.420 ms)
//! Ping 4-byte active burst                      4.71–4.78 ms             80,048 (4.771 ms)
//! Ping inter-packet gap (power-up default)      12.29 ms                 206,192 (12.290 ms)
//! Ping inter-packet gap (with RATE != $00)      12.20 + (lo * 1.0) ms    204,682 + lo * 16,777
//! Tx inter-byte gap (hi = RATE >> 4)            0.881 + hi * 0.1051 ms   14,781 + hi * 1,764
//! Tx minimum packet period (lo = RATE & $0F)    17.0 + lo * 1.0 ms       285,213 + lo * 16,777
//! Tx trailing gap floor above inter-byte gap    ~0.383 ms (0.36–2.15 ms) 6,426 (0.383 ms)
//! Tx total packet period range (SIZE 1..=4)     ~17.0 to ~41.7 ms        285,213 to 700,586
//! ```
//!
//! Evidence tags follow `docs/process/CLEAN-ROOM.md` \[8]: **hw-measured**
//! (Saleae logic-analyzer captures on OEM `DMG-07` hardware \[1]\[2]),
//! **consensus** (two or more independent references agree),
//! **single-source (<name>)** (one implementation or note where others differ
//! or omit a detail), **inferred** (derived from measured timing/architecture),
//! and **unknown** (recorded under `U-2076`..`U-2079`).
//!
//! # Register / port map
//!
//! ## Physical four-port wiring (`DMG-07`)
//!
//! ```text
//! Port / Seat      Connector on DMG-07   Pin 1 (VCC)       Pin 2/3 (SOUT/SIN)       Pin 5 (SCK)      Pin 6 (GND)
//! ---------------  --------------------  ----------------  -----------------------  ---------------  -----------
//! Seat A (P1, #1)  Captive male Gen-1    +5 V to DMG-07    Console SOUT -> Hub RX   Hub SCK -> GB    Common GND
//!                  plug (fixed cable)    (powers adapter)  Hub TX -> Console SIN    (master out)
//! Seat B (P2, #2)  Female Gen-1 jack     Not required      Console SOUT -> Hub RX   Hub SCK -> GB    Common GND
//!                                        (unpowered)       Hub TX -> Console SIN    (master out)
//! Seat C (P3, #3)  Female Gen-1 jack     Not required      Console SOUT -> Hub RX   Hub SCK -> GB    Common GND
//!                                        (unpowered)       Hub TX -> Console SIN    (master out)
//! Seat D (P4, #4)  Female Gen-1 jack     Not required      Console SOUT -> Hub RX   Hub SCK -> GB    Common GND
//!                                        (unpowered)       Hub TX -> Console SIN    (master out)
//! ```
//!
//! Pin 4 (`P14`) is unused. Port IDs (`1..=4`) are hardwired to the physical
//! jack and never renumber when intermediate seats are absent \[1]\[2]\[3]
//! (hw-measured / consensus).
//!
//! ## Console SIO registers used with `DMG-07`
//!
//! ```text
//! Addr   Name  Bits   Role under DMG-07
//! -----  ----  -----  ----------------------------------------------------------------------
//! $FF01  SB    7..0   Full-duplex shift register: read received hub byte in SIO ISR, then
//!                     write the reply byte to be shifted out on the NEXT hub byte transfer.
//! $FF02  SC    7      Must be 1 (armed) before the hub clocks the next byte; clears on bit 8.
//!              1      Ignored for external SCK (CGB fast bit has no effect on hub clock).
//!              0      Must be 0 (external clock). Setting 1 contends with DMG-07 SCK driver.
//! $FF0F  IF    3      Set on the 8th external SCK pulse of every hub byte ($0058 IRQ).
//! $FFFF  IE    3      Enables Serial interrupt dispatch to service SB before next byte.
//! ```
//!
//! Console register behaviour reuses `GbSerialState` (`serial.rs`) and R-LINK
//! §1 unchanged (consensus \[1]\[5]\[6]\[8]).
//!
//! ## `DMG-07` wire protocol tokens and bitfields
//!
//! ```text
//! Token / Field    Direction     Value / Bits    Meaning
//! ---------------  ------------  --------------  ---------------------------------------------
//! PING HEADER      Hub -> All    $FE             Byte 0 of every 4-byte Ping packet
//! STAT1 / 2 / 3    Hub -> Seat   Bit 7           1 = Seat D (Player 4) acknowledged Ping
//!                                Bit 6           1 = Seat C (Player 3) acknowledged Ping
//!                                Bit 5           1 = Seat B (Player 2) acknowledged Ping
//!                                Bit 4           1 = Seat A (Player 1) acknowledged Ping
//!                                Bit 3           Always 0
//!                                Bits 2..0       Recipient fixed Player ID: 1..=4 (never 0)
//! ACK1 / ACK2      Seat -> Hub   $88, $88        Loaded after $FE and STAT1; registers seat
//! RATE             Seat -> Hub   hi = bits 7..4  Tx inter-byte delay step (~105.1 us / step)
//!                                lo = bits 3..0  Ping & Tx packet-period step (+1.0 ms / step)
//!                                $00             Special no-op (retains prior/default rate)
//! SIZE             Seat -> Hub   1..=4           Payload bytes per player per Tx packet
//!                                                (total broadcast packet = 4 * SIZE = 4..16 B)
//! START XFER CMD   Seat -> Hub   4 x $AA         Switch Ping -> Transmission (3 x $AA + $00
//!                                                also sent by some licensed titles)
//! START XFER IND   Hub -> All    4 x $CC         4-byte sync packet announcing Tx entry
//! RESTART PING CMD Seat -> Hub   3..4 x $FF      Switch Transmission -> Ping (aligned byte 0)
//! RESTART PING IND Hub -> All    (4*SIZE) x $FF  Full-packet all-$FF broadcast announcing Ping
//! ```
//!
//! Wire tokens, `STAT` bit layout, `RATE` nibble split and `SIZE` (`1..=4`) are
//! `hw-measured` \[1]\[2] and corroborated by \[3]\[4].
//!
//! # Behaviour and quirks
//!
//! ## 1. Power, port presence, fixed Player IDs and mixed console profiles
//!
//! 1. **Player 1 power dependency.** On OEM hardware the `DMG-07` receives
//!    `+5 V DC` solely through pin 1 of its permanently attached Seat A (P1)
//!    cable \[1]\[2]. Detaching or powering off Seat A immediately removes
//!    power and performs a cold hardware reset of the hub MCU, clearing phase,
//!    presence bitmap, `RATE`, `SIZE` and buffers. Seats B–D carry no power
//!    dependency on stock cables (`U-2079` tracks third-party back-powering).
//!    (hw-measured \[1]\[2])
//! 2. **Fixed port-to-Player-ID mapping with arbitrary gaps.** Each physical
//!    port encodes a fixed 1-based Player ID in `STAT[2:0]`: Seat A = `1`,
//!    Seat B = `2`, Seat C = `3`, Seat D = `4`. Any non-empty subset of seats
//!    containing Seat A is valid — 1, 2, 3 or 4 consoles, including sparse
//!    configurations such as `{A, D}` with `{B, C}` empty (`STAT = $91` on
//!    Seat A, `$94` on Seat D). Empty ports never shift higher seats down to
//!    lower Player IDs. (hw-measured / consensus \[1]\[2]\[3])
//! 3. **Mixed DMG / MGB / CGB / AGB profiles.** Because all connected Game
//!    Boys run in external-clock mode (`SC.0 = 0`), their SIO shift registers
//!    step directly from the hub's `SCK` pulses (`~62.66 kHz`), well below the
//!    ~500 kHz DMG external-clock limit noted in R-LINK §2.2 \[1]\[8]. A
//!    single `DMG-07` session may therefore freely mix `Dmg*`, `Mgb`, `Cgb*`
//!    (1× or 2× `KEY1` CPU speed) and `Agb` profiles without protocol
//!    adjustment.
//! 4. **Powered-off GBA/GBA SP electrical interference (hardware note).**
//!    Hardware tests on `gbdk-gb-4-player` \[2] (`README.md:54–59`,
//!    `dmg-07 4 player hardware notes.md:4–6`, `single-source (gbdk-gb-4-player)`)
//!    document that leaving a powered-off GBA or GBA SP with a cartridge
//!    inserted plugged into ports 2–4 pulls/bleeds the serial lines and causes
//!    false `$FF` restart-to-Ping triggers during Transmission phase. TopEmu
//!    models unconnected ports as cleanly detached (`Empty`) by default and
//!    tracks the exact electrical loading mechanism in `U-2079`.
//!
//! ## 2. Ping / Status phase (`$FE`, `STAT1..3`, `$88`, `RATE`, `SIZE`)
//!
//! 1. **Autonomous periodic Ping packets.** Immediately upon power-on (Seat A
//!    powered) and after any soft restart to Ping, the hub autonomously clocks
//!    4-byte Ping packets (`byte_index = 0..=3`) to all four ports:
//!    - Byte `0`: `$FE` (`PING HEADER`)
//!    - Byte `1`: `STAT1` (`connected_bitmap | player_id`)
//!    - Byte `2`: `STAT2` (`connected_bitmap | player_id`)
//!    - Byte `3`: `STAT3` (`connected_bitmap | player_id`)
//!    where `connected_bitmap` occupies bits `7..4` (bit `4 + seat_index`,
//!    `0..=3`) and `player_id = seat_index + 1` occupies bits `2..0` (bit 3 is
//!    always `0`). (hw-measured \[1]\[2])
//! 2. **Full-duplex 1-byte ISR reply pipeline (critical alignment).** Because
//!    the Game Boy SIO is full-duplex and software writes the next reply into
//!    `SB` inside its Serial ISR *after* receiving byte `k`, the reply loaded
//!    for byte `k` is physically shifted out onto `SOUT` during transfer
//!    `k + 1` (wrapping from byte `3` to byte `0` of the next packet) \[1]\[2]
//!    (`Four_Player_Adapter.md:62–72`, `dmg-07 4 player hardware notes.md:11–18`):
//!
//!    ```text
//!    Transfer  Hub -> Seat  Seat loads in ISR  Byte shifted Seat -> Hub ON THIS transfer
//!    --------  -----------  -----------------  ------------------------------------------
//!    Byte 0    $FE          ACK1 ($88)         SIZE (loaded after previous packet's STAT3)
//!    Byte 1    STAT1        ACK2 ($88)         ACK1 ($88, loaded after $FE)
//!    Byte 2    STAT2        RATE               ACK2 ($88, loaded after STAT1)
//!    Byte 3    STAT3        SIZE               RATE (loaded after STAT2)
//!    ```
//!
//!    On the very first Ping packet after a console enables `SC = $80`, its
//!    pre-existing `SB` byte shifts out on Byte `0` (ignored until `ACK1/ACK2`
//!    match). (hw-measured \[1]\[2])
//! 3. **Presence bitmap update and mid-packet visibility.** Each seat's
//!    presence bit `1 << (seat_index + 4)` is maintained independently from
//!    its Ping replies:
//!    - Receiving `$88` on Byte `1` (`ACK1`) and `$88` on Byte `2` (`ACK2`)
//!      marks that seat connected (`bit = 1`).
//!    - Failing to reply `$88` on Byte `1` or Byte `2` (including an empty
//!      port, an unarmed console with `SC.7 = 0` whose `SOUT` presents `0` per
//!      R-LINK §1.5, or software intentionally dropping out) clears that
//!      seat's presence bit (`bit = 0`).
//!    - Because `ACK1` and `ACK2` are sampled during `STAT1` (Byte `1`) and
//!      `STAT2` (Byte `2`), real hardware can reflect a newly connected or
//!      dropped seat starting on `STAT2` or `STAT3` of the same Ping packet
//!      (hw-measured \[1]\[2]). Baseline contract updates seat `s`'s presence
//!      bit as soon as its `ACK2` (Byte `2`) completes — so `STAT3` reflects
//!      same-packet changes, and all three `STAT` bytes match on steady-state
//!      packets.
//! 4. **Latching `RATE` and `SIZE`.**
//!    - `RATE` is sampled on Byte `3` (loaded by the Game Boy after `STAT2`)
//!      and `SIZE` is sampled on the following packet's Byte `0` (loaded after
//!      `STAT3`) when that seat has validly acknowledged Ping (`ACK1 == $88`
//!      and `ACK2 == $88`).
//!    - **Master ownership**: Seat A (Player 1) owns `RATE` and `SIZE`
//!      configuration in all verified retail titles (`consensus` \[2]\[3]\[4];
//!      whether non-P1 seats can overwrite `RATE`/`SIZE` is tracked in
//!      `U-2077`).
//!    - **`RATE == $00` no-op rule**: sending `RATE == $00` does NOT alter the
//!      currently active `RATE` setting in either Ping or Transmission phase
//!      (`hw-measured` \[1]\[2]; if `RATE` has never been set since power-on,
//!      Transmission uses the power-on base timing matching upper nibble `0` /
//!      lower nibble `0`, as exercised by *F1 Pole Position*, `U-2076`).
//!    - **Immediate Ping effect**: any non-zero `RATE` takes effect
//!      immediately on the inter-packet gap following that Ping packet
//!      (`hw-measured` \[1]\[2], e.g. *F-1 Race* writing `$28` stretches the
//!      next Ping gap from `12.3 ms` to `20.2 ms`).
//!    - **Valid `SIZE` range (`1..=4`)**: `SIZE` specifies usable data bytes
//!      per player (`1, 2, 3,` or `4`), yielding broadcast packet lengths of
//!      `4, 8, 12,` or `16` bytes (`4 × SIZE`). `SIZE == 0` is invalid;
//!      `SIZE >= 5` malfunctions during Ping-restart on OEM hardware \[2]
//!      (`U-2078`). Baseline contract clamps/retains valid `SIZE` in `1..=4`
//!      (ignoring `0` and preserving the prior valid `SIZE`, defaulting to `1`
//!      at power-on, and rejecting or clamping `> 4` per `U-2078`).
//!
//! ## 3. Transition into Transmission phase (`$AA` -> `$CC`)
//!
//! 1. **Initiating the transition.** While in Ping phase, a connected console
//!    (conventionally Seat A / Player 1; `gbdk-gb-4-player` \[2] reports any
//!    connected console may trigger the switch provided Seat A is connected,
//!    tracked in `U-2077`) requests Transmission phase by loading `$AA` in
//!    reply to `$FE` and continuing for four consecutive transfers
//!    (`AA AA AA AA`, shifted out during `STAT1`, `STAT2`, `STAT3`, and the
//!    following Byte `0`). Some licensed games send only three `$AA` bytes
//!    followed by `$00` (`AA AA AA 00`, \[3]\[4]).
//! 2. **Acceptance rule.** Baseline contract accepts the transition when Seat
//!    A (or any Ping-connected seat while Seat A is connected, `U-2077`)
//!    delivers at least three consecutive `$AA` bytes starting in Ping phase
//!    (aligned to `STAT1..STAT3`, with the 4th byte `$AA` or `$00`), without
//!    overwriting the previously latched `RATE` or `SIZE` with `$AA` and
//!    without clearing that seat's presence bit during the `$AA` sequence
//!    (consensus \[1]\[2]\[3]\[4]).
//! 3. **`4 × $CC` indicator packet.** On the 4-byte packet immediately
//!    following the `$AA` trigger (as the fourth `$AA` shifts in on Byte `0`
//!    per Pan Docs \[1] `Four_Player_Adapter.md:145–174`), the hub broadcasts
//!    four consecutive `$CC` bytes (`CC CC CC CC`) to every connected seat at
//!    Ping byte cadence, while ignoring seat replies (conventionally `$00`).
//!    All consoles switch their local state machines to Transmission phase
//!    upon receiving the fourth consecutive `$CC`. (hw-measured \[1]\[2])
//! 4. **Entry into Transmission.** Immediately after the fourth `$CC` byte
//!    completes, the hub latches the last valid `RATE` and `SIZE` values from
//!    Ping phase, switches to Transmission timing (§6), and begins clocking
//!    `4 × SIZE`-byte data packets.
//!
//! ## 4. Transmission / Packet phase (`4 × SIZE` broadcast, 1-packet pipeline)
//!
//! 1. **Double-buffered 1-packet pipeline.** Transmission phase operates as a
//!    continuous stream of `N = 4 × SIZE` byte transfers (`N` in `{4, 8, 12,
//!    16}`, indexed `j = 0 .. N - 1`). While the hub broadcasts the combined
//!    `N`-byte packet assembled from round `k - 1` identically to all four
//!    seats, each seat simultaneously shifts in its own `SIZE`-byte payload
//!    for round `k`, which will be broadcast during round `k + 1`. There is
//!    therefore a fixed **one-packet latency** between submission and
//!    broadcast across all four seats, regardless of how many seats are
//!    occupied. (hw-measured / consensus \[1]\[2]\[3]\[4])
//! 2. **Exact 1-byte reply alignment (gather indices `1..=SIZE`).** Because
//!    each console's SIO ISR loads its outgoing payload byte `m` (`0..SIZE`)
//!    in response to receiving broadcast byte `m` (Pan Docs \[1]
//!    `Four_Player_Adapter.md:196–224`, `gbdk-gb-4-player` \[2]
//!    `src/4_player_adapter.c:295–305`), the console physically shifts its
//!    `SIZE` payload bytes out on **wire transfer indices `1 ..= SIZE`** of
//!    the `N`-byte packet (not `0 .. SIZE - 1`!). Transfer index `0` shifts
//!    out the trailing pad byte (`$00`) loaded after byte `N - 1` of the
//!    previous packet (or after the fourth `$CC` on packet 0). Example for
//!    `SIZE = 2` (`N = 8` bytes, packet `k` broadcasting round `k - 1`):
//!
//!    ```text
//!    Idx  Hub -> All seats  ISR loads (Seat s)  Shifted Seat s -> Hub  Hub gather action
//!    ---  ----------------  ------------------  ---------------------  --------------------------
//!     0   P1[k-1].byte0     P_s[k].byte0        $00 (prev pad)         Ignored (tail pad)
//!     1   P1[k-1].byte1     P_s[k].byte1        P_s[k].byte0           Capture -> rx_gather[s][0]
//!     2   P2[k-1].byte0     $00 (pad)           P_s[k].byte1           Capture -> rx_gather[s][1]
//!     3   P2[k-1].byte1     $00 (pad)           $00                    Ignored
//!     4   P3[k-1].byte0     $00 (pad)           $00                    Ignored
//!     5   P3[k-1].byte1     $00 (pad)           $00                    Ignored
//!     6   P4[k-1].byte0     $00 (pad)           $00                    Ignored
//!     7   P4[k-1].byte1     $00 (pad)           $00                    Ignored
//!    ```
//!
//!    For `SIZE = 1` (`N = 4`), each seat's single byte is captured on index
//!    `1`; for `SIZE = 4` (`N = 16`), each seat's four bytes are captured on
//!    indices `1, 2, 3, 4`. Both GBE+ \[3] (`dmg07.cpp:589–611`) and
//!    DoubleCherryGB \[4] (`dmg07.cpp:495–505`) capture on indices `1..=SIZE`,
//!    giving `hw-measured` + `consensus` agreement.
//! 3. **Fixed round-robin broadcast order.** At the end of byte `N - 1`, the
//!    hub commits `rx_gather` into `tx_buffer[0..N]` in strict seat order:
//!    - `tx_buffer[0 .. SIZE]` = Seat A (Player 1) bytes `0..SIZE`
//!    - `tx_buffer[SIZE .. 2*SIZE]` = Seat B (Player 2) bytes `0..SIZE`
//!    - `tx_buffer[2*SIZE .. 3*SIZE]` = Seat C (Player 3) bytes `0..SIZE`
//!    - `tx_buffer[3*SIZE .. 4*SIZE]` = Seat D (Player 4) bytes `0..SIZE`
//!    All four seats receive the exact same byte on `SIN` at every transfer
//!    index `0 .. N - 1`. (hw-measured / consensus \[1]\[2]\[3]\[4])
//! 4. **Idle and disconnected seat fill bytes.** Any seat that is physically
//!    unoccupied (`Empty`), detached, or not armed (`SC.7 = 0`, whose `SOUT`
//!    presents `0` per R-LINK §1.5) contributes `$00` for every byte of its
//!    `SIZE`-byte slice in `tx_buffer` (never `$FF`, distinguishing an empty
//!    port from a `$FF` restart-to-Ping command). (hw-measured / consensus
//!    \[1]\[2]\[3]\[4])
//! 5. **First broadcast packet after `$CC`.** On OEM silicon, the initial
//!    `tx_buffer` broadcast on packet 0 contains residual bytes left over from
//!    Ping phase (for example `$AA, $00, $00, $D6` in Pan Docs \[1]
//!    `Four_Player_Adapter.md:175–179`), so games discard at least the first
//!    received packet while immediately writing valid outgoing bytes on byte
//!    indices `0..SIZE - 1` (`U-2077`). For deterministic clean-room
//!    execution with zero uninitialized memory, TopEmu initializes packet 0's
//!    `tx_buffer` to all `$00` (matching GBE+ \[3] and DoubleCherryGB \[4]).
//!
//! ## 5. Soft restart to Ping (`$FF`), hard reset and disconnect recovery
//!
//! 1. **Soft restart command (`3..4 × $FF`).** While in Transmission phase,
//!    any connected console (conventionally Seat A, aligned so the first `$FF`
//!    is loaded in reply to packet byte `0` and shifted out on wire indices
//!    `1, 2, 3[, 4]`) may request a return to Ping phase by transmitting three
//!    or more consecutive `$FF` bytes (licensed games typically send `4 × $FF`
//!    or `3 × $FF + $00`) \[1]\[2]\[3]\[4].
//! 2. **Full-packet `$FF` indicator broadcast.** Once the hub detects the
//!    third consecutive `$FF` from an occupied seat during Transmission phase,
//!    it latches `pending_restart_ping = true`, finishes clocking the
//!    remaining bytes of the current `N`-byte packet normally, and then
//!    transmits one complete **`N`-byte (`4 × SIZE`) indicator packet of all
//!    `$FF` bytes** to every seat (`4` bytes for `SIZE = 1`, `8` for
//!    `SIZE = 2`, `12` for `SIZE = 3`, `16` for `SIZE = 4`) \[1]\[2]\[3]\[4].
//!    Requiring all `4 × SIZE` consecutive `$FF` bytes prevents games from
//!    falsely exiting Transmission when normal payload contains fewer `$FF`
//!    bytes.
//! 3. **Return to Ping phase.** Immediately after the `N`-th `$FF` indicator
//!    byte completes, the hub transitions to Ping phase (`phase = Ping`),
//!    clears the connected bitmap `STAT[7:4]` to `0`, clears gather/broadcast
//!    buffers, resets `byte_index = 0`, and resumes Ping byte/packet timing
//!    (`U-2077` tracks whether the prior `RATE` persists into the restarted
//!    Ping phase or resets to default; baseline resets to power-on Ping
//!    timing matching \[3]\[4]).
//! 4. **Unaligned `$FF` and non-`$FF` repeat hazards.** Hardware observations
//!    \[2] (`dmg-07 4 player hardware notes.md:33–53`, `single-source
//!    (gbdk-gb-4-player)`) note that sending `$FF` unaligned mid-packet can
//!    yield garbled bytes and altered cadence, and hint that some other 3-byte
//!    repeating sequences may also upset the MCU (`U-2077`). Baseline
//!    recognizes `$FF` restarts deterministically on 3+ consecutive `$FF`
//!    bytes without garbling.
//! 5. **Hot disconnect and recovery.**
//!    - **Seat A (P1) detached**: immediately removes hub power (`powered =
//!      false`). While unpowered, the hub emits no `SCK` edges on any port;
//!      all consoles armed with `SC = $80` stall cleanly (just like an
//!      unconnected external-clock cable) until Seat A reconnects, which cold-
//!      boots the hub into Ping phase.
//!    - **Seats B, C, or D detached**: hub remains powered and running. In
//!      Ping phase the detached seat's presence bit clears on the next packet
//!      without `$88/$88`; in Transmission phase its `SIZE`-byte slice fills
//!      with `$00`. Reconnecting a seat while in Ping phase allows it to
//!      re-acquire presence cleanly on the next `$FE / STAT1 / STAT2` cycle.
//!
//! ## 6. Exact timing, `RATE` divider math and clock budget in `GbTimebase`
//!
//! 1. **Bit-level `SCK` cadence (constant across all phases).** Logic-analyzer
//!    captures across all four `SIZE` settings and full `RATE` sweeps (`$01`..
//!    `$FF`) \[1]\[2] prove that the `DMG-07` never slows its serial shift
//!    clock: every byte is always clocked as 8 external `SCK` pulses at
//!    `~15.95 µs` (`62.66 kHz`), taking `~128 µs` per byte. In exact `2^24 Hz`
//!    `GbTimebase` ticks:
//!    - `DMG07_BIT_TICKS = 268` (`15.974 µs`, `62,601.55 Hz`, within `0.15%`
//!      of measured `15.95 µs` / `62.66 kHz`; `67` base DMG T-cycles/bit).
//!    - `DMG07_BYTE_TICKS = 8 × 268 = 2,144` (`127.792 µs`).
//!    - Delivering 8 individual `SCK` edges spaced by `268` ticks through each
//!      seat's `GbSerialState::clock_external_bit` seam preserves authentic
//!      mid-byte `SB` visibility, `IF.3` arrival on bit 8, and mid-byte
//!      savestate precision. (hw-measured \[1]\[2], integer grid `inferred`)
//! 2. **Ping phase and `4 × $CC` sync cadence.**
//!    - Inter-byte gap (from completion of byte `k` to start of byte `k + 1`
//!      for `k = 0, 1, 2`): `DMG07_PING_BYTE_GAP_TICKS = 23,824` (`1.420 ms`;
//!      measured `1.42–1.43 ms` \[1]\[2]).
//!    - Active 4-byte Ping burst duration: `4 × 2,144 + 3 × 23,824 = 80,048`
//!      ticks (`4.771 ms`; Pan Docs reports `4.71 ms`).
//!    - Inter-packet gap (from completion of byte `3` to start of next packet
//!      byte `0`):
//!      - Power-up / before any non-zero `RATE`: `DMG07_PING_DEFAULT_GAP_TICKS
//!        = 206,192` (`12.290 ms`), giving a total packet period of `286,240`
//!        ticks (`17.061 ms`, slightly longer than one `280,896`-tick nominal
//!        LCD frame). (hw-measured \[1])
//!      - After a non-zero `RATE` is latched in Ping phase:
//!        `ping_gap_ticks(rate) = 204_682 + u64::from(rate & 0x0F) * 16_777`
//!        (`12.200 ms + (RATE & $0F) × 1.000 ms`, spanning `12.20..27.20 ms`
//!        inter-packet gap and `16.97..31.97 ms` total packet period; note
//!        Pan Docs \[1] line 92 inadvertently states `12.20..27.21 ms` as the
//!        *total* time instead of the gap alone). (hw-measured \[1]\[2])
//! 3. **Transmission phase (and `$FF` indicator) cadence.** Using the last
//!    latched `RATE` (`hi = RATE >> 4`, `lo = RATE & $0F`) and `N = 4 × SIZE`
//!    (`N` in `{4, 8, 12, 16}`):
//!    - Inter-byte gap (between consecutive bytes `0..N - 2` inside a packet):
//!      `tx_byte_gap_ticks(rate) = 14_781 + u64::from(hi) * 1_764`
//!      (`0.881 ms + hi × 0.10514 ms`, spanning `0.881..2.458 ms`; Pan Docs
//!      linear fit is `0.887 + hi × 0.106` ms, matching within `~10 µs` across
//!      all 16 values of `hi`).
//!    - Active `N`-byte burst duration:
//!      `burst_ticks = N * 2_144 + (N - 1) * tx_byte_gap_ticks(rate)`.
//!    - Lower-nibble minimum packet period:
//!      `min_period_ticks(rate) = 285_213 + u64::from(lo) * 16_777`
//!      (`17.000 ms + lo × 1.000 ms`, spanning `17.0..32.0 ms`).
//!    - Minimum inter-packet gap floor (when `burst_ticks` approaches or
//!      exceeds `min_period_ticks`, e.g. `SIZE = 3..4` with large `hi`):
//!      `floor_gap_ticks(rate) = tx_byte_gap_ticks(rate) + 6_426`
//!      (`tx_byte_gap + 0.383 ms`; exact trailing MCU loop overhead `0.36..
//!      2.15 ms` is tracked in `U-2076`).
//!    - Effective inter-packet gap (between byte `N - 1` completion and next
//!      packet byte `0` start):
//!      `tx_packet_gap_ticks = max(min_period_ticks.saturating_sub(burst_ticks), floor_gap_ticks)`.
//!    - Verification against published Saleae captures \[2]\[4]:
//!
//!      ```text
//!      Title / Capture          SIZE  RATE  Measured byte / pkg gap   Spec formula (ms)       Delta (total period)
//!      -----------------------  ----  ----  ------------------------  ----------------------  --------------------
//!      F-1 Race                 4     $28   1.091 ms / 6.692 ms       1.091 ms / 6.586 ms     -0.4%
//!      F1 Pole Position         4     $00   0.881 ms / 1.864 ms       0.881 ms / 1.740 ms     -0.7%
//!      F-1 Hero GB '91          4     $FF   2.457 ms / 2.840 ms       2.458 ms / 2.841 ms     +0.04%
//!      Top Rank Tennis          3     $85   1.722 ms / 2.105 ms       1.722 ms / 2.105 ms     -0.00%
//!      Yoshi's Cookie           1     $F3   2.458 ms / 12.130 ms      2.458 ms / 12.114 ms    -0.08%
//!      Wave Race / Faceball     1     $FF   2.458 ms / 24.101 ms      2.458 ms / 24.114 ms    +0.04%
//!      Super R.C. Pro-Am        1     $F4   2.458 ms / 13.127 ms      2.458 ms / 13.114 ms    -0.06%
//!      ```
//!
//!      For *F1 Pole Position* (`SIZE = 4, RATE = $00`), the formula gives
//!      `burst = 256,019` ticks and `gap = max(285,213 - 256,019, 21,207) =
//!      29,194` ticks (`1.740 ms`), `0.124 ms` (`-0.7%` of total period) under
//!      the captured `1.864 ms` gap; the `RATE = $00` trailing residual is
//!      tracked in `U-2076`.
//!
//! 4. **Crystal and ceramic-resonator drift considerations.** Real hardware
//!    couples five independent oscillators: four console `4.194304 MHz` quartz
//!    crystals (`±20–50 ppm`) plus the `DMG-07`'s internal ceramic resonator
//!    (typically `±0.5%`). Because every `DMG-07` title synchronizes gameplay
//!    ticks to the hub's serial packets rather than assuming locked LCD
//!    VBlanks \[2], sharing one exact deterministic `2^24 Hz` clock across all
//!    four seats and the hub preserves deterministic replay without breaking
//!    lockstep protocols (`U-2076`, extending `U-2071`).
//!
//! ## 7. Bounded delivery cut (`QUAD_DELIVERY_TICKS = 280,896`) and scheduling
//!
//! 1. **Same fixed cut as `GbPair` (`280,896` ticks) — and why the packet
//!    budget contrasts sharply with 2-seat links.** `System<GbQuad>` uses the
//!    exact same cold-boot-anchored bounded delivery grid as `System<GbPair>`
//!    (R-LINK §4, ADR-0025 §8 \[8]):
//!    - `QUAD_DELIVERY_TICKS = 280_896` (`70,224` base T-cycles, ~`16.7427 ms`,
//!      ~`59.7275 Hz`). Slice `k` spans `[k × 280_896, (k + 1) × 280_896)`.
//!    - **Contrast with `GbPair`**: in a 2-seat link cable session, one byte
//!      takes `256..16,384` ticks (`0.015..0.977 ms`), completing well inside
//!      a single `280,896`-tick slice. By contrast, a `DMG-07` packet period
//!      (`284,730` ticks = `16.97 ms` minimum in Ping phase `[80,048 + 204,682]`,
//!      and `285,213..700,586` ticks = `17.00..41.76 ms` in Transmission phase)
//!      is **always longer** than one `280,896`-tick slice and runs
//!      asynchronously to all four independent LCDs. Consequently, delivery
//!      cuts routinely land **mid-packet** or **mid-byte**, and some slices
//!      contain zero complete packets while others span an entire 4-byte burst.
//!    - Waiting for either "all 4 seats hit VBlank" or "next DMG-07 packet
//!      end" would produce variable `17..42 ms` delivery intervals, stutter
//!      48 kHz audio, and deadlock if any seat keeps `LCDC.7 = 0`. The fixed
//!      `280,896`-tick exclusive cut keeps every slice bounded, audio-locked,
//!      and deadlock-free.
//! 2. **Causal wire delivery (`LINK_DELAY_TICKS = 1`) and tie-break order.**
//!    Extending R-LINK §3.2 and ADR-0025 §3.2 \[8] to four seats plus one hub:
//!    at each active tick `t = min(seat_deadlines[A..D], hub_deadline,
//!    wire_deadline)` strictly before `target`:
//!    1. Recognize any exclusive slice cut or pre-effect stop before mutating
//!       state at `t`.
//!    2. Apply accepted host inputs due at `t` in canonical seat order
//!       (`A`, `B`, `C`, `D`), then any hub hot-plug/disconnect control at `t`.
//!    3. Deliver all hub↔seat wire edges scheduled for `t`, forming one
//!       immutable wire snapshot for `t`.
//!    4. Step every occupied seat due at `t` in canonical order (`A`, `B`,
//!       `C`, `D`) against that snapshot; step the `DMG-07` hub if its
//!       deadline equals `t`.
//!    5. Stage newly driven hub `SCK`/`TX` edges and seat `SOUT` updates for
//!       delivery at `t + LINK_DELAY_TICKS` (`t + 1` tick, ~59.6 ns — 268×
//!       shorter than one `DMG-07` bit period).
//! 3. **Split-invariance guarantee (ADR-0002 \[8]).** Splitting execution across
//!    `[t0, t1)` and `[t1, t2)` at any `2^24 Hz` tick — including mid-bit,
//!    mid-byte, mid-packet, mid-inter-packet-gap, mid-scanline or mid-sample —
//!    must produce byte-identical state hashes, wire timelines, per-seat video
//!    digests and 48 kHz PCM streams as a single `[t0, t2)` run.
//!
//! ## 8. Four-console session architecture, savestates, audio/video and desktop
//!
//! 1. **Ordered four-seat identity (`GbQuadSeat`).**
//!    - Seats are strictly ordered: `GbQuadSeat::A = 0` (P1, required),
//!      `GbQuadSeat::B = 1` (P2, optional), `GbQuadSeat::C = 2` (P3,
//!      optional), `GbQuadSeat::D = 3` (P4, optional).
//!    - `GbQuadIdentity` binds, in `[A, B, C, D]` order: each seat's occupancy
//!      (`Occupied(GbParameters, rom_sha256, boot_digest)` vs `Empty`), the
//!      `DMG-07` hub attachment options, behaviour epoch, and positional
//!      schema digest. Swapping any two seats yields a distinct identity.
//! 2. **Atomic four-console + hub snapshot/restore (`GB4P` v1).**
//!    - Enforces `PRESERVES_STATE_ON_LOAD_FAILURE = true` (ADR-0003 \[8]).
//!    - One versioned container (`GB4P\x00\x01` + xxh64 trailer, mirroring
//!      `GBPR\x00\x01` in `crates/top-session/src/gb_pair.rs` \[8]) encodes
//!      all occupied seat snapshots, the `DMG-07` hub chunk, and in-flight
//!      wire edges. Decode validates identity, schema digest, epoch, cut
//!      equality across all occupied seats and hub invariants in staging
//!      before committing live state.
//!    - **Required mid-packet / mid-byte hub savestate fields** (all integer /
//!      `Pod` scalars, zero heap allocations in core state):
//!      - `powered: bool` (tracks Seat A power connection)
//!      - `port_attached: u8` (4-bit mask of physically plugged seats)
//!      - `presence_mask: u8` (4-bit Ping presence bitmap `STAT[7:4]`)
//!      - `phase: u8` (`Ping = 0`, `SyncCc = 1`, `Transmission = 2`, `RestartFf = 3`)
//!      - `rate: u8`, `pending_rate: u8`, `rate_configured: bool`
//!      - `size: u8` (`1..=4`), `pending_size: u8` (`1..=4`)
//!      - `byte_index: u8` (`0..=15`), `bit_index: u8` (`0..=7`), `in_byte: bool`
//!      - `next_edge_at: u64`, `packet_start_at: u64` (absolute `GbTimebase` ticks)
//!      - `ack_stage: [u8; 4]` (per-seat Ping `$88/$88` and `$AA` progress)
//!      - `ff_streak: [u8; 4]` (per-seat consecutive `$FF` counter in Transmission)
//!      - `pending_start_xfer: bool`, `pending_restart_ping: bool`
//!      - `tx_buffer: [u8; 16]` (active broadcast packet)
//!      - `rx_gather: [[u8; 4]; 4]` (per-seat gathered payload for next packet)
//!      - `shift_out: [u8; 4]`, `shift_in: [u8; 4]` (in-flight 8-bit port shifters)
//!      - `wire_queue` (pending `t + 1` hub->seat `SCK`/`TX` and seat->hub `SOUT` latches)
//!      - Plus each occupied seat's `GbSerialState` (`SB`, `SC`, `clock_phase`,
//!        `bits_shifted`, `DIV`, `IF.3`, `KEY1`).
//! 3. **Per-seat video and canonical LCD-blanked state.**
//!    - Every occupied seat maintains its own `160 × 144` working raster
//!      buffer and retained completed picture across `280,896`-tick slices
//!      (0, 1, or 2 VBlanks per slice per seat), publishing `LcdState::Blanked`
//!      immediately on `LCDC.7 = 0` and on the first restarted frame (R-LINK
//!      §5.1, ADR-0025 §8 \[8]).
//!    - Unoccupied (`Empty`) seats draw a canonical inactive slot panel in the
//!      presenter without running a console.
//!    - **Default composite layout**: 2×2 grid (`[A | B]` top, `[C | D]`
//!      bottom) with `8 px` horizontal and vertical gutters (`328 × 296` px,
//!      aspect `41:37`, matching `GbPairSession`'s `8 px` gutter \[8]), plus
//!      an optional presentation-only single-seat focus view (zero core state
//!      impact).
//! 4. **Integer-rational 48 kHz PCM and audio focus (`A / B / C / D`).**
//!    - Every occupied seat integrates its APU onto the exact ADR-0025 §2.1
//!      floor grid `B(n) = floor(u128(n) * 131_072 / 375)` (`803` or `804`
//!      stereo samples per `280,896`-tick slice), advancing over the identical
//!      `[start, end)` cut so `sample_index` stays lockstep-identical across
//!      all occupied seats.
//!    - Session option `gb.link.audio` (`EnhancementClass::FinalPresentation`)
//!      selects `"a"`, `"b"`, `"c"`, or `"d"` (default `"a"`). Switching focus
//!      at any cut is glitch-free and never drops, duplicates or skews sample
//!      indices. Focusing an `Empty` seat emits deterministic silence aligned
//!      to Seat A's sample index.
//! 5. **Separate per-seat durable battery saves (identical-ROM safe).**
//!    - Extends `GbPair` / `PairSaves` (R-LINK §6.3, ADR-0025 §7.2 \[8]):
//!      - Seat A (P1): `<stem>.sav` (standalone slot + RTC companion)
//!      - Seat B (P2): `<stem>-link-b.sav`
//!      - Seat C (P3): `<stem>-link-c.sav`
//!      - Seat D (P4): `<stem>-link-d.sav`
//!    - Each occupied seat owns an independent confirmed async save writer.
//!      Seats B–D may seed read-only from their standalone save image on first
//!      boot and create their `-link-{b,c,d}` file only upon a confirmed-frame
//!      mutation. Speculative run-ahead, rewind and `StateContext::File` loads
//!      never commit to disk.
//! 6. **Desktop entry and controls contract (`apps/top-app`).**
//!    - Extends `LinkDesk` (`apps/top-app/src/desktop/gb_pair.rs` \[8]) with a
//!      topology selector offering **2-Player Link / IR / Printer** (`GbPair`)
//!      and **DMG-07 Four-Player Adapter** (`GbQuad`, 1–4 seats).
//!    - Setup controls: ROM picker for Seat A (required) and Seats B–D
//!      (optional, with a "Use Seat A ROM for selected seats" convenience
//!      action for single-cartridge 4-player play), per-seat console model
//!      selector (`DmgB` default, `Mgb`, `CgbE`, etc.), and per-seat live
//!      connect/disconnect toggles (noting that unplugging Seat A power-cycles
//!      the `DMG-07`).
//!    - Runtime controls: `PortSet` exposes four controller ports (`0..=3` ->
//!      Seats `A..=D`) with independent gamepad/keyboard bindings; audio focus
//!      selector (`Seat A / Seat B / Seat C / Seat D`); view layout toggle
//!      (`2×2 Grid` vs `Focus A/B/C/D`); Pause / Resume / Reset / End session.
//!    - Serial exclusivity: `DMG-07` occupies the wired serial port on all
//!      participating seats, so `MGB-007` Printer and 2-seat direct link cable
//!      are mutually exclusive with it. Per-seat cartridge rumble remains
//!      available as retained host level effects.
//!
//! ## 9. Where the references disagree
//!
//! ```text
//! Topic                     Hardware captures [1][2]        GBE+ [3]                        DoubleCherryGB [4]
//! ------------------------  ------------------------------  ------------------------------  ------------------------------
//! SCK clock frequency       Constant ~62.66 kHz (15.95 us)  Variable flat shift clock:      Instantaneous byte transfer on
//!                           in all phases; ~128 us/byte     2048 T/bit Ping; 6*RATE+512     seri_occer (537 T-cycle byte
//!                                                           T/bit Tx (no burst/gap model)   term, no bit-level shifting)
//! Ping inter-packet delay   12.29 ms default; RATE != $00   Uniform 2,048 bps stream;       Fixed 12,290 us default;
//! & RATE effect in Ping     sets 12.2 + (lo * 1.0) ms       ignores RATE until Tx phase     hardcoded 13,221 us once any
//!                           immediately on next packet                                      RATE latched (ignores lo)
//! Tx timing formula         Inter-byte: 0.881 + hi*0.1051   Flat 4,194,304 / (6*RATE+512)   16-entry per-game lookup table
//!                           ms; total >= 17 + lo ms (else   bps (no nibble split; fails     of .sal measurements; fallback
//!                           burst + 0.36..2.15 ms)          burst/gap timing)               only for SIZE == 1
//! SC.7 / SC.0 checking      External clock only (SC=$80);   Sets active_transfer on SC      receive_from_linkcable() skips
//!                           unarmed slave outputs 0         write; SC.0=1 sets INACTIVE     SC check (commented out)
//! $AA start-xfer trigger    Any connected seat (P1 active)  P1 only; any single $AA in      P1 only; accepts 1–4 $AA bytes
//!                           sends 4 x $AA (or 3 x $AA+$00)  Ping sets begin_network_sync    in SYNC_PHASE; broadcasts $CC
//! $FF restart-ping trigger  3..4 x $FF aligned -> full      P1 only; 2 x $FF triggers       P1 only; 3 consecutive $FF
//!                           (4*SIZE) x $FF broadcast        (4*SIZE) x $FF broadcast        triggers (4*SIZE) x $FF
//! First Tx packet contents  Ping-residual garbage bytes     Zero-filled (SIZE * 8 ring)     Zero-filled (1-packet delay)
//! Other emulators           SameBoy [5], mGBA [6], Gambatte [7], ares [7] and Mesen2 do NOT implement DMG-07.
//! ```
//!
//! # Known unknowns
//!
//! Allocated in pre-partitioned M-GB slots **`U-2076`..`U-2079`** (remapped
//! from the `#839` issue text's `U-2065..U-2071`, which were already taken by
//! `#769` R-LINK and `#780` R-SGB):
//!
//! - `U-2076` — `DMG-07` Motorola `402038` oscillator/resonator frequency,
//!   exact `RATE == $00` power-on vs mid-Ping semantics, unexplained
//!   `0.36..2.15 ms` trailing inter-packet loop add-on, and oscillator drift
//!   against the four console crystals. Use §6 (integer tick model, shared
//!   `2^24 Hz` grid).
//! - `U-2077` — `DMG-07` phase-transition edge cases: P2–P4 authority for
//!   `RATE`/`SIZE`/`$AA`/`$FF`, unaligned `$AA` and `$FF` behaviour, exact
//!   initial Transmission garbage bytes from Ping phase, non-`$FF` 3-byte
//!   reset sensitivity, and whether `RATE` persists across soft Ping restart.
//!   Use §2–§5 (deterministic `$00` initial buffer, power-on Ping timing on
//!   restart).
//! - `U-2078` — `DMG-07` invalid `SIZE` (`0` and `>= 5`) hardware failure
//!   mode, internal-clock (`SC.0 = 1`) electrical collision with hub `SCK`,
//!   mid-packet unarmed/late-armed slaves (`SC.7 = 0`), and CGB fast/double-
//!   speed interaction. Use §1–§4 (clamp/retain `SIZE` `1..=4`, R-LINK §1.5
//!   and §2.1 baselines).
//! - `U-2079` — `DMG-07` power-pin back-feeding via 6-wire third-party cables
//!   on ports 2–4, exact electrical cause of powered-off GBA/GBA SP false
//!   `$FF` restart triggers, and mid-byte hot-plug/unplug transients. Use §1
//!   and §5.5 (Seat A sole power source, clean `Empty` ports).
//!
//! Related link-layer unknowns owned by R-LINK (`crates/top-core/src/gb/pair.rs`):
//! `U-2065` (dual-master `SCK` contention & disabled-slave `SOUT`), `U-2066`
//! (`DIV`-write serial glitch & hot-disconnect decay), `U-2071` (crystal drift
//! & 1-tick causal wire delay).
//!
//! # References
//!
//! 1. gbdev, [Pan Docs at 728441ad5455](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/Four_Player_Adapter.md:1–328` (power, clock control, Ping and
//!    Transmission phases, `RATE` and `SIZE` timing formulas, `$AA -> $CC` and
//!    `$FF` restart charts), `src/External_Connectors.md:18–38` (link pinout).
//! 2. bbbbbr, [gbdk-gb-4-player (*Den of Snakes*) at 44296d1fcd76](https://github.com/bbbbbr/gbdk-gb-4-player/tree/44296d1fcd76b7d991189a5cdee3cdc3512e8c03),
//!    `hardware_data_and_notes/dmg-07 4 player hardware notes.md:1–92`
//!    (hardware observations, `RATE` / `SIZE` timing, powered-off GBA quirk,
//!    unaligned `$FF` and `SIZE = 5` findings),
//!    `hardware_data_and_notes/logic_analyzer_captures/*.sal` (four Saleae
//!    logic-analyzer captures sweeping `RATE` `$01..$FF` for `SIZE = 1..=4`),
//!    `src/4_player_adapter.h:26–250`, `src/4_player_adapter.c:214–420`,
//!    `README.md:54–62`.
//! 3. D.S. Baxter (Shonumi), [GBE+ at 4db249feade5](https://github.com/shonumi/gbe-plus/tree/4db249feade51e827d9690b28106b1273f2feebe),
//!    `src/docs/technical/DMG_07.txt:1–193` (original reverse-engineering
//!    notes, Motorola `402038` identification, compatible game catalog),
//!    `src/dmg/dmg07.cpp:477–674` (state machine, buffer layout, `RATE`/`SIZE`
//!    capture), `src/dmg/sio.cpp:244,603–612`, `src/dmg/mmu.cpp:1395–1406`.
//! 4. Tim Oelrichs, [DoubleCherryGB at 6be19af844e7](https://github.com/TimOelrichs/doublecherryGB-libretro/tree/6be19af844e7d443aeaeae5bde9bb5d8714fa4f8),
//!    `gb_core/linkcable/include/dmg07.hpp:1–144`,
//!    `gb_core/linkcable/dmg07.cpp:128–600` (state machine, 16 Saleae-measured
//!    per-title timing points, 1-byte reply offset),
//!    `gb_core/linkcable/link_master_device.cpp:27–45`,
//!    `gb_core/cpu.cpp:864–878`.
//! 5. Lior Halphon, [SameBoy at ea667ad79aa2](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    reference authority for single-console SIO (`Core/gb.c:1350–1385`,
//!    `Core/timing.c:238–294`); confirmed to contain no `DMG-07`
//!    implementation.
//! 6. mGBA authors, [mGBA at d1ffd5840ab6](https://github.com/mgba-emu/mgba/tree/d1ffd5840ab672d51bdbb772d28f761222cfead9),
//!    `src/gb/sio/` (`lockstep.c`, `printer.c` only; confirmed to contain no
//!    `DMG-07` implementation).
//! 7. Gambatte (`c29be25df4e6`), ares (`f14ca4059b78`) and Mesen2: confirmed
//!    to contain no `DMG-07` implementation (SIO baseline citations in
//!    `crates/top-core/src/gb/pair.rs` References \[4]\[6]).
//! 8. Tower of Power internal contracts: `crates/top-core/src/gb/pair.rs`
//!    (R-LINK `#769`, `SerialTopology::FourPlayerAdapter` hook §2.4, causal
//!    wire delivery §3.2, `PAIR_DELIVERY_TICKS` §4, per-seat video & 48 kHz
//!    PCM §5, saves §6), `crates/top-core/src/gb/serial.rs` (R-SYS `#761`),
//!    `crates/top-session/src/gb_pair.rs` (`GbPairSession`, `GB_AUDIO_FOCUS_KEY`,
//!    `GBPR` state format), `apps/top-app/src/desktop/gb_pair.rs` (`LinkDesk`),
//!    `docs/adr/0002-timebase-and-scheduling.md`,
//!    `docs/adr/0003-state-model.md`, `docs/adr/0025-game-boy-family.md`
//!    (§2.1, §3.2, §7.2, §8), `docs/process/CLEAN-ROOM.md`, M-GB epic `#742`
//!    and issue `#839`.

use core::{convert::Infallible, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::av::{Level, PcmBatch};
use top_state::{
    Form, Get, MachineIdentity, MemBlock, Pod, Put, Scratch, StateError, Stateful, Synced,
};
use top_time::{DomainId, GbTimebase, Time};

use super::{
    Gb, GbCart, GbFrameBoundary, GbInput, GbParameters, GbScalars, Machine,
    pair::{
        GbPairLcd, Panel, PanelState, SeatPanelOutput, describe, hash_scalar, panel_buffers,
        panel_lcd, queue_input, scoped_copy, seat_path, step_seat,
    },
};
use crate::{
    Composition, Exec, Execution, Play, ResourceTable, RunOutcome, SubmitError, System, TableKind,
};

pub use super::pair::LINK_DELAY_TICKS;

pub const QUAD_DELIVERY_TICKS: u64 = GbTimebase::FIELD;
pub const DMG07_BIT_TICKS: u64 = 268;
pub const DMG07_BYTE_TICKS: u64 = 8 * DMG07_BIT_TICKS;
pub const DMG07_PING_BYTE_GAP_TICKS: u64 = 23_824;
pub const DMG07_PING_DEFAULT_GAP_TICKS: u64 = 206_192;
const FILE_HEADER: &[u8; 6] = b"GB4P\x00\x01";
const DEADLINE_NONE: u64 = u64::MAX;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum GbQuadSeat {
    A = 0,
    B = 1,
    C = 2,
    D = 3,
}

impl GbQuadSeat {
    pub const ALL: [Self; 4] = [Self::A, Self::B, Self::C, Self::D];

    #[must_use]
    pub const fn key(self) -> &'static str {
        ["a", "b", "c", "d"][self as usize]
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        ["Seat A", "Seat B", "Seat C", "Seat D"][self as usize]
    }

    const fn mask(self) -> u8 {
        1 << (self as u8)
    }
}

/// Initial cable attachment. Live changes are part of the hub snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dmg07Options {
    /// Low four bits select the initially attached cables, in seat order.
    /// Bits for absent seats are ignored.
    pub attached: u8,
}

impl Default for Dmg07Options {
    fn default() -> Self {
        Self { attached: 0x0f }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbQuadIdentity {
    /// The boot digest is included in each occupied seat's parameters.
    pub seats: [Option<(GbParameters, [u8; 32])>; 4],
    pub options: Dmg07Options,
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub fingerprint: [u8; 16],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Dmg07Phase {
    Ping = 0,
    SyncCc = 1,
    Transmission = 2,
    RestartFf = 3,
}

#[must_use]
#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
pub const fn tx_byte_gap_ticks(rate: u8) -> u64 {
    14_781 + (rate >> 4) as u64 * 1_764
}

/// Transmission inter-packet gap for a payload of 1–4 bytes per seat.
#[must_use]
#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
pub const fn tx_packet_gap_ticks(rate: u8, size: u8) -> u64 {
    let size = if size == 0 {
        1
    } else if size > 4 {
        4
    } else {
        size
    };
    let count = 4 * size as u64;
    let gap = tx_byte_gap_ticks(rate);
    let burst = count * DMG07_BYTE_TICKS + (count - 1) * gap;
    let remainder = (285_213 + (rate & 0x0f) as u64 * 16_777).saturating_sub(burst);
    let floor = gap + 6_426;
    if remainder > floor { remainder } else { floor }
}

/// Clock/data for the seats and the return bits for the hub can share a tick.
/// Each direction is staged independently and consumed only at delivery.
#[derive(Clone, Copy, Default, Pod)]
struct WireDelivery {
    #[id(1)]
    clock: u8,
    #[id(2)]
    tx: u8,
    #[id(3)]
    replies: u8,
    #[id(4)]
    rx: u8,
}

#[derive(Clone, Copy, Default, Pod)]
struct HubControl {
    #[id(1)]
    at: u64,
    #[id(2)]
    attached: u8,
    #[id(3)]
    reset: bool,
}

/// DMG-07 bit shifters, packet pipeline and pending causal wire delivery.
#[derive(Clone, Copy, Pod)]
pub struct Dmg07Hub {
    #[id(1)]
    powered: bool,
    #[id(2)]
    port_attached: u8,
    #[id(3)]
    presence_mask: u8,
    #[id(4)]
    phase: Dmg07Phase,
    #[id(5)]
    rate: u8,
    #[id(6)]
    pending_rate: u8,
    #[id(7)]
    rate_configured: bool,
    #[id(8)]
    size: u8,
    #[id(9)]
    pending_size: u8,
    #[id(10)]
    byte_index: u8,
    #[id(11)]
    bit_index: u8,
    #[id(12)]
    in_byte: bool,
    #[id(13)]
    next_edge_at: u64,
    #[id(14)]
    packet_start_at: u64,
    #[id(15)]
    ack_stage: [u8; 4],
    #[id(16)]
    ff_streak: [u8; 4],
    #[id(17)]
    pending_start_xfer: bool,
    #[id(18)]
    pending_restart_ping: bool,
    #[id(19)]
    tx_buffer: [u8; 16],
    #[id(20)]
    rx_gather: [[u8; 4]; 4],
    #[id(21)]
    shift_out: [u8; 4],
    #[id(22)]
    shift_in: [u8; 4],
    #[id(23)]
    wire_queue: Option<WireDelivery>,
    #[id(24)]
    wire_at: u64,
    #[id(25)]
    byte_ports: u8,
    #[id(26)]
    control: Option<HubControl>,
}

impl Dmg07Hub {
    const fn new(attached: u8, at: u64) -> Self {
        let powered = attached & GbQuadSeat::A.mask() != 0;
        Self {
            powered,
            port_attached: attached,
            presence_mask: 0,
            phase: Dmg07Phase::Ping,
            rate: 0,
            pending_rate: 0,
            rate_configured: false,
            size: 1,
            pending_size: 1,
            byte_index: 0,
            bit_index: 0,
            in_byte: false,
            next_edge_at: if powered { at } else { DEADLINE_NONE },
            packet_start_at: at,
            ack_stage: [0; 4],
            ff_streak: [0; 4],
            pending_start_xfer: false,
            pending_restart_ping: false,
            tx_buffer: [0; 16],
            rx_gather: [[0; 4]; 4],
            shift_out: [0; 4],
            shift_in: [0; 4],
            wire_queue: None,
            wire_at: DEADLINE_NONE,
            byte_ports: 0,
            control: None,
        }
    }

    #[must_use]
    pub const fn powered(&self) -> bool {
        self.powered
    }

    #[must_use]
    pub const fn attached(&self, seat: GbQuadSeat) -> bool {
        self.port_attached & seat.mask() != 0
    }

    #[must_use]
    pub const fn presence_mask(&self) -> u8 {
        self.presence_mask
    }

    #[must_use]
    pub const fn phase(&self) -> Dmg07Phase {
        self.phase
    }

    #[must_use]
    pub const fn rate(&self) -> u8 {
        self.rate
    }

    #[must_use]
    pub const fn size(&self) -> u8 {
        self.size
    }

    const fn packet_len(&self) -> u8 {
        match self.phase {
            Dmg07Phase::Ping | Dmg07Phase::SyncCc => 4,
            Dmg07Phase::Transmission | Dmg07Phase::RestartFf => 4 * self.size,
        }
    }

    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    const fn ping_gap(&self) -> u64 {
        if self.rate_configured {
            204_682 + (self.rate & 0x0f) as u64 * 16_777
        } else {
            DMG07_PING_DEFAULT_GAP_TICKS
        }
    }

    const fn deadline(&self) -> u64 {
        let at = if self.next_edge_at < self.wire_at {
            self.next_edge_at
        } else {
            self.wire_at
        };
        match self.control {
            Some(control) if control.at < at => control.at,
            _ => at,
        }
    }

    fn apply_control(&mut self, at: u64) {
        let Some(control) = self.control.take_if(|control| control.at == at) else {
            return;
        };
        let attached = control.attached;
        let lost = self.port_attached & !attached;
        let changed = self.port_attached ^ attached;
        if control.reset || changed & GbQuadSeat::A.mask() != 0 {
            *self = Self::new(attached, at);
            return;
        }
        self.port_attached = attached;
        self.byte_ports &= attached;
        if let Some(wire) = &mut self.wire_queue {
            wire.clock &= attached;
            wire.tx &= attached;
            wire.replies &= attached;
            wire.rx &= attached;
            if wire.clock | wire.replies == 0 {
                self.wire_queue = None;
                self.wire_at = DEADLINE_NONE;
            }
        }
        for seat in GbQuadSeat::ALL {
            if lost & seat.mask() != 0 {
                let i = seat as usize;
                self.ack_stage[i] = 0;
                self.ff_streak[i] = 0;
                self.shift_out[i] = 0;
                self.shift_in[i] = 0;
                self.rx_gather[i] = [0; 4];
                let size = usize::from(self.size);
                self.tx_buffer[i * size..(i + 1) * size].fill(0);
            }
        }
        if self.phase == Dmg07Phase::Ping && !self.ack_stage.contains(&4) {
            self.pending_start_xfer = false;
        }
    }

    fn begin_byte(&mut self, at: u64) {
        if self.byte_index == 0 {
            self.packet_start_at = at;
            if self.pending_start_xfer {
                // Three aligned AA bytes predict the first CC. The fourth
                // reply is sampled during this same full-duplex transfer.
                self.phase = Dmg07Phase::SyncCc;
            }
        }
        self.byte_ports = self.port_attached;
        self.shift_in = [0; 4];
        self.shift_out = match self.phase {
            Dmg07Phase::Ping if self.byte_index != 0 => {
                GbQuadSeat::ALL.map(|seat| (self.presence_mask << 4) | (seat as u8 + 1))
            }
            Dmg07Phase::Ping => [0xfe; 4],
            Dmg07Phase::SyncCc => [0xcc; 4],
            Dmg07Phase::Transmission => [self.tx_buffer[usize::from(self.byte_index)]; 4],
            Dmg07Phase::RestartFf => [0xff; 4],
        };
        self.in_byte = true;
    }

    fn step(&mut self, at: u64) {
        if at != self.next_edge_at {
            return;
        }
        if self.in_byte && self.bit_index == 0 {
            self.complete_byte(at);
            return;
        }
        if !self.in_byte {
            self.begin_byte(at);
        }
        let tx = self
            .shift_out
            .iter_mut()
            .enumerate()
            .fold(0, |mask, (i, data)| {
                let bit = (*data >> 7) << i;
                *data <<= 1;
                mask | bit
            });
        if self.byte_ports != 0 {
            self.stage_wire(
                at,
                WireDelivery {
                    clock: self.byte_ports,
                    tx: tx & self.byte_ports,
                    ..WireDelivery::default()
                },
            );
        }
        self.bit_index = (self.bit_index + 1) & 7;
        self.next_edge_at = at.saturating_add(DMG07_BIT_TICKS);
    }

    fn stage_wire(&mut self, at: u64, edge: WireDelivery) {
        self.wire_at = at + LINK_DELAY_TICKS;
        let wire = self.wire_queue.get_or_insert_with(WireDelivery::default);
        wire.clock |= edge.clock;
        wire.tx |= edge.tx;
        wire.replies |= edge.replies;
        wire.rx |= edge.rx;
    }

    fn receive_ping(&mut self) {
        match self.byte_index {
            0 => {
                if self.presence_mask & 1 != 0 && self.shift_in[0] != 0 {
                    self.pending_size = self.shift_in[0].min(4);
                    self.size = self.pending_size;
                }
                self.ack_stage.fill(0);
            }
            1..=3 => {
                let connected = self.presence_mask & 1 != 0;
                for seat in GbQuadSeat::ALL {
                    let i = seat as usize;
                    let reply = self.shift_in[i];
                    let stage = &mut self.ack_stage[i];
                    match (self.byte_index, reply, *stage) {
                        (1, 0x88, _) => *stage = 1,
                        (1, 0xaa, _) if connected && self.presence_mask & seat.mask() != 0 => {
                            *stage = 2
                        }
                        (1, _, _) => *stage = 0,
                        (2, 0xaa, 2) => *stage = 3,
                        (2, 0x88, 1) => self.presence_mask |= seat.mask(),
                        (2, _, _) => {
                            self.presence_mask &= !seat.mask();
                            *stage = 0;
                        }
                        (3, 0xaa, 3) => {
                            *stage = 4;
                            self.pending_start_xfer = true;
                        }
                        (3, _, 3) => {
                            self.presence_mask &= !seat.mask();
                            *stage = 0;
                        }
                        (3, rate, 1) if seat == GbQuadSeat::A && rate != 0 => {
                            self.pending_rate = rate;
                            self.rate = self.pending_rate;
                            self.rate_configured = true;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn receive_payload(&mut self) {
        for seat in GbQuadSeat::ALL {
            let i = seat as usize;
            let data = self.shift_in[i];
            if (1..=self.size).contains(&self.byte_index) {
                self.rx_gather[i][usize::from(self.byte_index - 1)] = data;
            }
            if data == 0xff && self.attached(seat) {
                self.ff_streak[i] = (self.ff_streak[i] + 1).min(3);
                self.pending_restart_ping |= self.ff_streak[i] == 3;
            } else {
                self.ff_streak[i] = 0;
            }
        }
    }

    const fn byte_gap(&self) -> u64 {
        match self.phase {
            Dmg07Phase::Ping | Dmg07Phase::SyncCc => DMG07_PING_BYTE_GAP_TICKS,
            Dmg07Phase::Transmission | Dmg07Phase::RestartFf => tx_byte_gap_ticks(self.rate),
        }
    }

    fn complete_byte(&mut self, at: u64) {
        self.in_byte = false;
        self.byte_ports = 0;
        match self.phase {
            Dmg07Phase::Ping => self.receive_ping(),
            Dmg07Phase::SyncCc if self.pending_start_xfer => {
                self.pending_start_xfer = false;
                let mut accepted = false;
                for seat in GbQuadSeat::ALL {
                    let i = seat as usize;
                    if self.ack_stage[i] == 4 {
                        if self.attached(seat) && matches!(self.shift_in[i], 0xaa | 0) {
                            accepted = true;
                        } else {
                            self.presence_mask &= !seat.mask();
                        }
                    }
                }
                self.ack_stage.fill(0);
                if !accepted || self.presence_mask & 1 == 0 {
                    self.phase = Dmg07Phase::Ping;
                }
            }
            Dmg07Phase::Transmission => self.receive_payload(),
            _ => {}
        }
        self.shift_in = [0; 4];
        if self.byte_index + 1 < self.packet_len() {
            self.byte_index += 1;
            self.next_edge_at = at.saturating_add(self.byte_gap());
            return;
        }

        self.byte_index = 0;
        let gap = match self.phase {
            Dmg07Phase::Ping => self.ping_gap(),
            Dmg07Phase::SyncCc => {
                self.phase = Dmg07Phase::Transmission;
                tx_packet_gap_ticks(self.rate, self.size)
            }
            Dmg07Phase::Transmission => {
                if self.pending_restart_ping {
                    self.phase = Dmg07Phase::RestartFf;
                    self.pending_restart_ping = false;
                    self.ff_streak = [0; 4];
                }
                let size = usize::from(self.size);
                for (i, data) in self.rx_gather.iter().enumerate() {
                    self.tx_buffer[i * size..(i + 1) * size].copy_from_slice(&data[..size]);
                }
                self.rx_gather = [[0; 4]; 4];
                tx_packet_gap_ticks(self.rate, self.size)
            }
            Dmg07Phase::RestartFf => {
                let size = self.size;
                *self = Self::new(self.port_attached, at);
                self.size = size;
                self.pending_size = size;
                DMG07_PING_DEFAULT_GAP_TICKS
            }
        };
        self.next_edge_at = at.saturating_add(gap);
    }

    fn valid(&self, occupied: u8) -> bool {
        let powered = self.port_attached & 1 != 0;
        self.powered == powered
            && self.port_attached & !occupied == 0
            && self.presence_mask & !occupied == 0
            && self.byte_ports & !self.port_attached == 0
            && self
                .control
                .is_none_or(|control| control.attached & !occupied == 0)
            && (1..=4).contains(&self.size)
            && self.pending_size == self.size
            && self.pending_rate == self.rate
            && self.rate_configured == (self.rate != 0)
            && self.byte_index < self.packet_len()
            && self.bit_index < 8
            && (self.in_byte
                || (self.bit_index == 0 && self.byte_ports == 0 && self.shift_in == [0; 4]))
            && self.ack_stage.iter().all(|&stage| stage <= 4)
            && self.ff_streak.iter().all(|&streak| streak <= 3)
            && (!self.pending_restart_ping || self.phase == Dmg07Phase::Transmission)
            && (!self.pending_start_xfer
                || (self.byte_index == 0
                    && matches!(self.phase, Dmg07Phase::Ping | Dmg07Phase::SyncCc)))
            && self.wire_queue.is_none_or(|wire| {
                self.powered
                    && self.in_byte
                    && (wire.clock | wire.replies) != 0
                    && (wire.clock | wire.replies) & !self.byte_ports == 0
                    && wire.tx & !wire.clock == 0
                    && wire.rx & !wire.replies == 0
            })
            && (self.wire_queue.is_none() == (self.wire_at == DEADLINE_NONE))
            && self.valid_deadline()
            && (powered || self.cold_unpowered())
    }

    fn valid_deadline(&self) -> bool {
        if let Some(wire) = self.wire_queue {
            let delay = match (wire.clock != 0, wire.replies != 0) {
                (true, false) => LINK_DELAY_TICKS,
                (false, true) => 2 * LINK_DELAY_TICKS,
                _ => return false,
            };
            if self.wire_at.saturating_add(DMG07_BIT_TICKS - delay) != self.next_edge_at {
                return false;
            }
        }
        // Between packets the prior phase determines the gap. Within a
        // packet every edge is an exact offset from its first byte.
        if self.in_byte || self.byte_index != 0 {
            let bits = if !self.in_byte {
                0
            } else if self.bit_index == 0 {
                8
            } else {
                self.bit_index
            };
            let offset = u64::from(self.byte_index) * (DMG07_BYTE_TICKS + self.byte_gap())
                + u64::from(bits) * DMG07_BIT_TICKS;
            return self.next_edge_at == self.packet_start_at.saturating_add(offset);
        }
        true
    }

    fn cold_unpowered(&self) -> bool {
        self.phase == Dmg07Phase::Ping
            && self.next_edge_at == DEADLINE_NONE
            && self.presence_mask == 0
            && self.rate == 0
            && self.size == 1
            && self.byte_index == 0
            && !self.in_byte
            && !self.pending_start_xfer
            && self.ack_stage == [0; 4]
            && self.ff_streak == [0; 4]
            && self.rx_gather == [[0; 4]; 4]
            && self.tx_buffer == [0; 16]
    }
}

/// Output from an exclusive advance. Clock callbacks observe delivery time.
pub trait GbQuadOutput {
    fn pcm(&mut self, _seat: GbQuadSeat, _batch: PcmBatch<'_>) {}
    fn picture(&mut self, _seat: GbQuadSeat, _boundary: GbFrameBoundary, _pixels: &[u8]) {}
    fn clock(&mut self, _seat: GbQuadSeat, _at: u64, _to_seat: bool, _from_seat: bool) {}
}

impl GbQuadOutput for () {}

impl<O: GbQuadOutput> SeatPanelOutput<GbQuadSeat> for O {
    fn pcm(&mut self, seat: GbQuadSeat, batch: PcmBatch<'_>) {
        GbQuadOutput::pcm(self, seat, batch);
    }

    fn picture(&mut self, seat: GbQuadSeat, boundary: GbFrameBoundary, pixels: &[u8]) {
        GbQuadOutput::picture(self, seat, boundary, pixels);
    }
}

/// A seeded optional scalar slot. In the positional format, empty seats have
/// fixed-width zero padding and can only decode another empty slot.
#[derive(Clone, Copy)]
struct SeatScalars(Option<GbScalars>);

impl Pod for SeatScalars {
    const WIRE_LEN: usize = 1 + GbScalars::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        if let Some(scalars) = self.0 {
            true.put(w);
            scalars.put(w);
        } else {
            w.put(&[0; Self::WIRE_LEN]);
        }
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        match (r.get::<1>()?, &mut self.0) {
            ([1], Some(scalars)) => scalars.get(r),
            ([0], None) if r.get::<{ GbScalars::WIRE_LEN }>()? == [0; GbScalars::WIRE_LEN] => {
                Ok(())
            }
            _ => Err(StateError::InvalidScalar),
        }
    }

    fn describe<W: Put>(w: &mut W) {
        bool::describe(w);
        GbScalars::describe(w);
    }
}

#[derive(Clone, Copy, Pod)]
struct AdapterState {
    #[id(1)]
    hub: Dmg07Hub,
    #[id(2)]
    panels: [PanelState; 4],
}

#[derive(Clone, Copy, Pod)]
pub struct GbQuadScalars {
    #[id(1)]
    adapter: AdapterState,
    #[id(2)]
    boards: [SeatScalars; 4],
}

pub enum GbQuad {}

pub struct GbQuadMachine {
    boards: [Option<Machine>; 4],
    config: [Option<GbParameters>; 4],
    options: Dmg07Options,
    hub: Dmg07Hub,
    panels: [PanelState; 4],
    pictures: [Option<[MemBlock; 2]>; 4],
}

impl GbQuadMachine {
    fn scalars(&self) -> GbQuadScalars {
        GbQuadScalars {
            adapter: AdapterState {
                hub: self.hub,
                panels: self.panels,
            },
            boards: self
                .boards
                .each_ref()
                .map(|board| SeatScalars(board.as_ref().map(Machine::scalars))),
        }
    }

    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        out: &mut impl GbQuadOutput,
    ) {
        let mut previous = from;
        let mut rtc = from.saturating_sub(1);
        loop {
            let deadlines = self.boards.each_ref().map(|board| {
                board
                    .as_ref()
                    .map_or(DEADLINE_NONE, Machine::next_event_tick)
            });
            let at = deadlines.into_iter().fold(self.hub.deadline(), u64::min);
            let to = at.min(exec.stop_at);
            let through = if at < exec.stop_at {
                to
            } else {
                to.saturating_sub(1)
            };
            for board in self.boards.iter_mut().flatten() {
                board.cart.tick_rumble(to - previous);
                board.cart.tick_rtc(through.saturating_sub(rtc));
            }
            if at >= exec.stop_at {
                break;
            }
            previous = at;
            rtc = at;
            exec.verify_cut(at);
            self.step(at, deadlines.map(|deadline| deadline == at), exec, out);
        }
        for (i, (board, buffers)) in self.boards.iter_mut().zip(&mut self.pictures).enumerate() {
            if let (Some(board), Some(buffers)) = (board, buffers) {
                let mut panel = Panel {
                    seat: GbQuadSeat::ALL[i],
                    state: &mut self.panels[i],
                    buffers,
                    outward: out,
                };
                board.advance_audio(exec.stop_at, false, &mut panel);
            }
        }
    }

    fn step<X: Exec>(
        &mut self,
        at: u64,
        due: [bool; 4],
        exec: &mut Execution<'_, X>,
        out: &mut impl GbQuadOutput,
    ) {
        for (i, (board, buffers)) in self.boards.iter_mut().zip(&mut self.pictures).enumerate() {
            if due[i]
                && let (Some(board), Some(buffers)) = (board, buffers)
            {
                let mut panel = Panel {
                    seat: GbQuadSeat::ALL[i],
                    state: &mut self.panels[i],
                    buffers,
                    outward: out,
                };
                panel.prepare(board, exec, at);
            }
        }
        self.hub.apply_control(at);
        self.deliver(at, out);
        for (i, (board, buffers)) in self.boards.iter_mut().zip(&mut self.pictures).enumerate() {
            if due[i]
                && let (Some(board), Some(buffers)) = (board, buffers)
            {
                let mut panel = Panel {
                    seat: GbQuadSeat::ALL[i],
                    state: &mut self.panels[i],
                    buffers,
                    outward: out,
                };
                let _ = step_seat(board, at, exec, &mut panel);
            }
        }
        self.hub.step(at);
    }

    fn deliver(&mut self, at: u64, out: &mut impl GbQuadOutput) {
        if self.hub.wire_at != at {
            return;
        }
        let Some(wire) = self.hub.wire_queue.take() else {
            return;
        };
        self.hub.wire_at = DEADLINE_NONE;
        let mut rx = 0;
        for seat in GbQuadSeat::ALL {
            let i = seat as usize;
            let mask = seat.mask();
            if wire.replies & mask != 0 {
                self.hub.shift_in[i] = (self.hub.shift_in[i] << 1) | u8::from(wire.rx & mask != 0);
            }
            if wire.clock & mask != 0
                && let Some(board) = &mut self.boards[i]
            {
                let incoming = wire.tx & mask != 0;
                let outgoing =
                    board
                        .serial
                        .clock_external_bit(incoming)
                        .is_some_and(|(bit, irq)| {
                            if irq {
                                board.board.if_reg |= 0x08;
                            }
                            bit
                        });
                rx |= u8::from(outgoing) << i;
                out.clock(seat, at, incoming, outgoing);
            }
        }
        if wire.clock != 0 {
            self.hub.stage_wire(
                at,
                WireDelivery {
                    replies: wire.clock,
                    rx,
                    ..WireDelivery::default()
                },
            );
        }
    }
}

impl Stateful for GbQuadMachine {
    type Scalars = GbQuadScalars;
    type Config = [Option<GbParameters>; 4];
    const CHUNK: [u8; 4] = *b"GB4P";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        for (board, state) in self.boards.iter_mut().zip(src.boards) {
            if let (Some(board), SeatScalars(Some(scalars))) = (board, state) {
                board.load_scalars(&scalars);
            }
        }
        self.hub = src.adapter.hub;
        self.panels = src.adapter.panels;
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe::<AdapterState, _>(w, [0; 4], Self::CHUNK, Self::VERSION);
        for i in 0..4 {
            top_state::describe_instance::<Machine, _>([seat_path(i), 0, 0, 0], w);
        }
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
        self.config.each_ref().map(Option::is_some).put(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        hash_scalar(&mut f, [0; 4], Self::CHUNK, &s.adapter);
        for (i, state) in s.boards.iter().enumerate() {
            if let Some(board) = &state.0 {
                hash_scalar(&mut f, [seat_path(i), 0, 0, 0], Machine::CHUNK, board);
            }
        }
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        let mut occupied = 0;
        for seat in GbQuadSeat::ALL {
            let i = seat as usize;
            let panel = s.adapter.panels[i];
            match (s.boards[i].0.as_ref(), config[i].as_ref()) {
                (Some(board), Some(params)) if panel.x <= 160 => {
                    Machine::validate(board, params)?;
                    occupied |= seat.mask();
                }
                (None, None) if panel.x == 0 && !panel.picture => {}
                _ => return Err(StateError::InvalidScalar),
            }
        }
        if occupied & 1 == 0 || !s.adapter.hub.valid(occupied) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Self::Scalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let hub = &s.adapter.hub;
        let index = s.boards[0]
            .0
            .as_ref()
            .ok_or(StateError::InvalidScalar)?
            .mixer
            .index;
        if hub.packet_start_at > cut.edge
            || hub.next_edge_at < cut.edge
            || hub.wire_queue.is_some() && hub.wire_at != cut.edge
            || hub.control.is_some_and(|control| control.at != cut.edge)
            || u128::from(index) != (u128::from(cut.edge) * 375).saturating_sub(1) / 131_072
        {
            return Err(StateError::InvalidScalar);
        }
        for (state, params) in s.boards.iter().zip(config) {
            if let (Some(board), Some(params)) = (&state.0, params) {
                Machine::validate_timing(board, params, cut)?;
                if board.mixer.index != index {
                    return Err(StateError::InvalidScalar);
                }
            }
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for (board, buffers) in self.boards.iter().zip(&self.pictures) {
            if let (Some(board), Some(buffers)) = (board, buffers) {
                board.blocks(&mut f);
                buffers.iter().for_each(&mut f);
            }
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for (board, buffers) in self.boards.iter_mut().zip(&mut self.pictures) {
            if let (Some(board), Some(buffers)) = (board, buffers) {
                board.blocks_mut(&mut f);
                buffers.iter_mut().for_each(&mut f);
            }
        }
    }
}

static QUAD_TABLE: ResourceTable =
    ResourceTable::exact::<1, { crate::Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"GB/four-seat/dmg07/one-tick-link/v1")
    });

impl Composition for GbQuad {
    type Machine = GbQuadMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Gb;

    fn table(_: TableKind) -> &'static ResourceTable {
        &QUAD_TABLE
    }

    fn reference_bounds(_: &GbQuadMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        GbTimebase.reference_bounds(from, target)
    }

    fn scalar_seed(m: &GbQuadMachine) -> GbQuadScalars {
        m.scalars()
    }

    fn run<X: Exec>(m: &mut GbQuadMachine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from, &mut ());
    }
}

impl System<GbQuad> {
    pub const PRESERVES_STATE_ON_LOAD_FAILURE: bool = true;

    /// Couple the occupied cold-boot seats. A console is required in Seat A.
    ///
    /// # Errors
    /// Rejects advanced seats, invalid options and incompatible layouts.
    pub fn gb_quad_from_seats(
        seats: [Option<System<Gb>>; 4],
        mut options: Dmg07Options,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        if seats[0].is_none() || options.attached & !0x0f != 0 {
            return Err(StateError::InvalidScalar);
        }
        let mut occupied = 0;
        for seat in GbQuadSeat::ALL {
            if let Some(system) = &seats[seat as usize] {
                system.machine.canonical()?;
                if system.cut() != Time::gb(0) {
                    return Err(StateError::InvalidScalar);
                }
                occupied |= seat.mask();
            }
        }
        options.attached &= occupied;
        let mut boards = seats.map(|seat| seat.map(|system| system.machine.sys));
        let mut digest = Sha256::new();
        digest.update(b"GB four-seat DMG-07 v1");
        digest.update([occupied, options.attached]);
        for (i, board) in boards.iter_mut().enumerate() {
            if let Some(board) = board {
                digest.update(board.fingerprint(super::state::POLICY, &[]));
                board.blocks_mut(|block| *block = scoped_copy(i, block));
            }
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        let config = boards
            .each_ref()
            .map(|board| board.as_ref().map(|board| board.parameters));
        let pictures = core::array::from_fn(|i| boards[i].as_ref().map(|_| panel_buffers(i)));
        let mut machine = Synced::new(
            GbQuadMachine {
                boards,
                config,
                options,
                hub: Dmg07Hub::new(options.attached, 0),
                panels: [PanelState::default(); 4],
                pictures,
            },
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: super::state::BEHAVIOUR_EPOCH,
                tables: QUAD_TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity: u16::try_from(4 * super::HOST_EVENT_SLOTS + 1)
                    .unwrap_or_default(),
            },
        )?;
        machine.set_cut(Time::gb(0));
        Ok(Self::new(machine))
    }

    #[must_use]
    pub fn gb_quad_identity(&self) -> GbQuadIdentity {
        let m = &self.machine.sys;
        GbQuadIdentity {
            seats: m
                .boards
                .each_ref()
                .map(|board| board.as_ref().map(|b| (b.parameters, b.medium.hash))),
            options: m.options,
            behaviour_epoch: self.behaviour_epoch(),
            schema: self.machine.schema_digest(),
            fingerprint: self.machine.identity_fingerprint(),
        }
    }

    #[must_use]
    pub const fn gb_quad_hub(&self) -> &Dmg07Hub {
        &self.machine.sys.hub
    }

    #[must_use]
    pub fn gb_quad_lcd(&self, seat: GbQuadSeat) -> Option<GbPairLcd<'_>> {
        let m = &self.machine.sys;
        let i = seat as usize;
        let board = m.boards[i].as_ref()?;
        Some(panel_lcd(
            m.panels[i],
            m.pictures[i].as_ref()?,
            board.ppu.line,
        ))
    }

    #[must_use]
    pub fn gb_quad_pcm_positions(&self) -> [Option<u64>; 4] {
        self.machine
            .sys
            .boards
            .each_ref()
            .map(|board| board.as_ref().map(|board| board.mixer.index))
    }

    #[must_use]
    pub const fn gb_quad_cart(&self, seat: GbQuadSeat) -> Option<&GbCart> {
        match &self.machine.sys.boards[seat as usize] {
            Some(board) => Some(&board.cart),
            None => None,
        }
    }

    pub fn gb_quad_confirm_saved(&mut self, seat: GbQuadSeat, generation: u64) -> bool {
        self.machine.sys.boards[seat as usize]
            .as_mut()
            .is_some_and(|board| board.cart.confirm_saved(generation))
    }

    #[must_use]
    pub fn gb_quad_rumble(&self, seat: GbQuadSeat) -> Option<Level> {
        self.gb_quad_cart(seat)?.rumble_level(u32::from(seat as u8))
    }

    #[must_use]
    pub fn gb_quad_peek(&self, seat: GbQuadSeat, addr: u16) -> Option<u8> {
        self.machine.sys.boards[seat as usize]
            .as_ref()
            .map(|board| board.peek(addr, self.cut().edge))
    }

    /// Queue a cable change at the current cut, ahead of any wire delivery.
    ///
    /// # Errors
    /// Rejects an empty seat or a provisional cut.
    pub fn gb_quad_set_cable(
        &mut self,
        seat: GbQuadSeat,
        attached: bool,
    ) -> Result<(), StateError> {
        self.machine.canonical()?;
        let at = self.cut().edge;
        let m = &mut self.machine.sys;
        if m.boards[seat as usize].is_none() {
            return Err(StateError::InvalidScalar);
        }
        let control = m.hub.control.get_or_insert(HubControl {
            at,
            attached: m.hub.port_attached,
            reset: false,
        });
        if attached {
            control.attached |= seat.mask();
        } else {
            // An unplug and replug admitted at the same tick still loses power.
            control.reset |= seat == GbQuadSeat::A && control.attached & seat.mask() != 0;
            control.attached &= !seat.mask();
        }
        Ok(())
    }

    /// Queue a controller event in timestamp and acceptance order.
    ///
    /// # Errors
    /// Rejects a past/foreign cut or a full queue.
    pub fn gb_quad_submit(
        &mut self,
        seat: GbQuadSeat,
        at: Time,
        input: GbInput,
    ) -> Result<(), SubmitError> {
        self.check_input_time(at)?;
        if let Some(board) = &mut self.machine.sys.boards[seat as usize] {
            queue_input(&mut board.board.events, at.edge, input)?;
            self.debug_admissions = self.debug_admissions.wrapping_add(1);
        }
        Ok(())
    }

    fn check_input_time(&self, at: Time) -> Result<(), SubmitError> {
        if !GbTimebase.is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        self.machine.canonical().map_err(|_| SubmitError::Invalid)
    }

    /// Soft-reset all occupied consoles and the adapter at the current cut.
    ///
    /// # Errors
    /// Rejects a provisional cut or a full seat event queue.
    pub fn gb_quad_reset(&mut self) -> Result<(), SubmitError> {
        let at = self.cut();
        self.check_input_time(at)?;
        let m = &mut self.machine.sys;
        if m.boards
            .iter()
            .flatten()
            .any(|board| board.board.events.last().is_some_and(|e| e.at.is_some()))
        {
            return Err(SubmitError::Full);
        }
        for board in m.boards.iter_mut().flatten() {
            queue_input(&mut board.board.events, at.edge, GbInput::Reset)?;
        }
        let control = m.hub.control.get_or_insert(HubControl {
            at: at.edge,
            attached: m.hub.port_attached,
            reset: false,
        });
        control.reset = true;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    #[must_use]
    pub fn gb_quad_next_cut(&self) -> Time {
        let start = self.cut().edge / QUAD_DELIVERY_TICKS * QUAD_DELIVERY_TICKS;
        Time::gb(
            start
                .saturating_add(QUAD_DELIVERY_TICKS)
                .min(GbTimebase::HORIZON - 1),
        )
    }

    /// Run to an exclusive target within the current delivery slice.
    pub fn gb_quad_run(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        out: &mut impl GbQuadOutput,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if GbQuad::reference_bounds(&self.machine.sys, from, horizon).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self.machine.canonical() {
            return RunOutcome::StateError(error);
        }
        let target = Time::gb(horizon.edge.min(self.gb_quad_next_cut().edge));
        if target != from {
            self.machine.begin_provisional();
            let mut run = Execution::new_reference(exec, target, &QUAD_TABLE);
            self.machine.sys.advance(&mut run, from.edge, out);
            self.machine.set_cut(target);
        }
        RunOutcome::Reached(target)
    }

    #[must_use]
    pub const fn gb_quad_state_len(&self) -> usize {
        FILE_HEADER.len() + top_state::size_bound(&self.machine) + 8
    }

    /// Encode a complete GB4P v1 image.
    ///
    /// # Errors
    /// Rejects a provisional cut or an incorrectly sized output.
    pub fn gb_quad_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<GbQuadMachine>,
    ) -> Result<(), StateError> {
        if out.len() != self.gb_quad_state_len() {
            return Err(StateError::Layout);
        }
        let (body, trailer) = out.split_at_mut(out.len() - 8);
        body[..FILE_HEADER.len()].copy_from_slice(FILE_HEADER);
        top_state::encode(
            &self.machine,
            Form::Positional,
            &mut body[FILE_HEADER.len()..],
            scratch,
        )?;
        trailer.copy_from_slice(&top_state::xxh64(0, body).to_be_bytes());
        Ok(())
    }

    /// Validate the complete GB4P image before changing any seat or the hub.
    ///
    /// # Errors
    /// Rejects corrupted state, mismatched identities and inconsistent cuts.
    pub fn gb_quad_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<GbQuadMachine>,
    ) -> Result<(), StateError> {
        if input.len() != self.gb_quad_state_len() {
            return Err(StateError::Layout);
        }
        let (body, trailer) = input.split_at(input.len() - 8);
        if trailer != top_state::xxh64(0, body).to_be_bytes() {
            return Err(StateError::Envelope);
        }
        let payload = body.strip_prefix(FILE_HEADER).ok_or(StateError::Envelope)?;
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            payload,
            scratch,
            GbQuadMachine::validate_cut,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}
