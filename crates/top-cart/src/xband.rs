// SPDX-License-Identifier: MPL-2.0
//! Catapult XBAND (USA) modem cartridge — direct and pass-through maps.
//!
//! # Used in
//!
//! Mega Drive / Genesis. Standalone XBAND has the direct reset map. The
//! optional pass-through composition fits a separate game cartridge:
//! launch with `top-run <xband> <fields> --xband-game <game>`, or select
//! the libretro `xband` subsystem and supply XBAND first, then the game.
//! The desktop can use `top_content::read_xband_pair` and
//! `MdSettings::load_xband`. The pass-through supports linear MD boards
//! with ordinary ROM, parallel save RAM or serial EEPROM
//! ([`Board::supports_xband_game`]); the OS's own table decides which game
//! it recognizes. XBAND SRAM uses the standalone `XBAND (USA).srm` file.
//! The game uses its normal `<game>.srm` if its board has a battery device.
//! The libretro subsystem publishes one save ID per slot. In top-run,
//! `--sram-in`/`--sram-out` address XBAND SRAM; `--game-sram-in`/
//! `--game-sram-out` address the game's battery file. File states bind
//! both normalized SHA-256 hashes and both board profiles.
//!
//! The library identifies the 524,288-byte USA program by its full SHA-1
//! `f4d9c4e2b09f1cb9ba9137b5cdc4f5e92d8d8bd6`. SHA-256 is
//! `00f45a0ca9b11d1540a3df7ff17ad65b20425667a876cdc7b6e56680e3d4f73f`.
//! The supplied image has an erased `$100–$1FF` header, an initial SSP of
//! zero and a reset PC of `$000200`. These are observations of this image.
//! See the board table (`docs/specs/md/board-profiles.csv`, data file) for
//! the corresponding exception. See `crate::profiles`.
//!
//! # Overview
//!
//! Catapult describes the powered-on map with the top game disabled.
//! After the processor installs exception vectors in SRAM it exchanges
//! ROM and RAM. A separate control enables the game cartridge. The model
//! implements the two direct maps using both SRAM byte lanes and the low
//! byte strobe for the control latch. Unmapped reads leave the cartridge
//! data pins undriven. The model covers the documented capacities. Flash
//! programming is unimplemented. The bulletin \[2] gives 2400 bit/s and
//! describes the separate modem and custom logic (`official`). The revival
//! service documents use of battery-backed state on working modems
//! (`single-source` \[4]). Neither supplies Genesis idle register values.
//! `BlastEm`'s 0.5.0 release notes report an offline XBAND menu
//! (`single-source` for that release \[5]); the notes do not identify the
//! image by hash. The port-2 keyboard is in `crates/top-io/src/xband.rs`;
//! host pair reading and the built-in game-key fingerprint are in
//! `crates/top-content/src/xband.rs`.
//!
//! # Register / port map
//!
//! ```text
//! Cartridge map ([1] Fig. 3 maps 50/57, Fig. 12; [2] S3.1; [3])
//! 68000 address   Reset, D2 clear        D2 set
//! $000000-$07FFFF 512 KiB program ROM    SRAM $000000-$00FFFF
//! $200000-$27FFFF SRAM $200000-$20FFFF   512 KiB program ROM
//! $3BFE03         address-map control   writing D2 selects high ROM/low SRAM
//! $3BC169/$3BC16B LED data / output enable (same in both maps)
//! $3A0000-$3BFFFF ASIC/modem investigation window (same in both maps)
//!
//! Fred mapping register (fixed pair $3BFE01/$3BFE03; low pair
//! $000181/$000183 in the low-address mapping) ([6] harddefines.h)
//! D6 enable Genesis exceptions   D5 SNES exceptions (assigned)
//! D4 enable fixed internal window D3 enable internal registers
//! D2 select high ROM             D1 enable bounded ROM window
//! D0 select dual-RAM mode        D7 unknown
//! Transition register: D3 force mode change, D2 exception decode,
//! D0 select state hiding the top cartridge.
//!
//! Comparators/overlays ([6] harddefines.h, RoskoSega.c, Exceptions.c)
//! Patch slot s: 3 low-lane bytes at $3BC001+8s, game word address LSB
//!   first; Genesis software also sets D6:D5 of the third byte.
//! Slot enables: D0-D7 at $3BC0D9, D0-D2 at $3BC0DB (slots 0-10).
//! Slot 14 starts at $3BC071; D6 of $3BC0DB is its transition match.
//! D7 of $3BC0DB enables a zero-page overlay.
//! Replacement-word table base: $3BC0D1/$3BC0D3, 32-byte units, low first.
//! SRAM base/limit: $3BC0C1/$3BC0C3, $3BC0C9/$3BC0CB, 64-byte units.
//! ROM limit/base: $3BC0E1, $3BC0E9, 16 KiB units (driver shifts).
//! Range registers $3BC081/$3BC083/$3BC085; range translation
//! $3BC0A1/$3BC0A3/$3BC0A5;
//! address-status bytes $3BC0F9/$3BC0FB.
//!
//! Fred serial bridge ([6] harddefines.h, PModem.c)
//! $3BC121 queue transmit byte; $3BC129 read+consume received byte
//! $3BC141 tx FIFO full D0, empty D1, rx break D2, overrun D3;
//!         D4-D5 smart-card rx retries, D6-D7 smart-card tx retries
//! $3BC131 rx FIFO data D0, framing D1, parity D2, frame tag D3-D4
//! $3BC119 bridge enable/reset D0/D1, char size/stop/parity/break D2-D7
//! $3BC159 smart-card retry enables D0/D1, mode D2, sync D3
//! $3BC111/$3BC113 vertical timing; $3BC149 guard timing (driver name);
//! $3BC151 bit timing; $3BC161 vertical-sync control write
//! ```
//!
//! ```text
//! Rockwell data pump ([6] PModemPriv.h/PModem.c; [7] Tables 3-1/3-2):
//! 32 registers at $3BC181 + 2*index ($00-$1F), separate from Fred bridge.
//! $00 rx byte        $10 tx byte
//! $03 D1 guard tone  $04 D6 software reset request
//! $05 D3 compromise EQ, D6 DTMF detect enable
//! $06 D1-D0 char width, D2 stop-bit count, D3 parity enable, D5-D4 parity
//! $07 D1/D2 loopback modes, D3/D5 loopback responses
//! $08 D0 RTS, D1 retrain request, D3 freeze timing recovery,
//!     D6 parallel tx path, D7 async mode
//! $09 D0 sleep, D2 data mode, D3 leased line, D4 originate/answer,
//!     D5 tone/pulse dial (driver also uses D6 in call-mode setup)
//! $0B D7-D5 tone detectors, D4/D3 answer-tone, D1 DTMF detect,
//!     D0 Bell 103 association
//! $0C D3-D0 decoded digit, D7 detected energy
//! $0D D2-D5 training sequences/scrambler state
//! $0E D2-D0 speed, D3-D5 overrun/framing/parity errors, D7 retraining
//! $0F D7 received line signal/carrier, D5/D4 CTS/DSR, D3 ringing
//! $12 modem configuration select
//! $13 D7-D4 tx attenuation, D3-D2 speaker volume
//! $16/$17 Y RAM low/high, $18/$19 X RAM low/high
//! $1A/$1C select Y/X address; $1B/$1D control access: D0 data vs coeff
//!     RAM, D1 write vs read, D7 access request (driver waits clear);
//!     $1D D3 selects DSP I/O access
//! $1E ($3BC1BD) D0 rx buffer full, D3 tx buffer empty
//! $1F ($3BC1BF) D0 configuration request (driver waits clear), D3 status
//!     change (distinct from $3BC1BD D3)
//! Unlisted bits and unused indices $01,$02,$0A,$11,$14,$15 have no
//! observed use in the reviewed driver; Rockwell covers more functions.
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Bank exchange.** `consensus` for the exchange, from the patent
//!    \[1], hardware backup utility \[3] and the vector copy below;
//!    `official` for 64 KiB battery-backed SRAM, `consensus` for its
//!    switched base. `$3BFE03` is `single-source` for the byte address and
//!    bit, corroborated by the program's word store to `$3BFE02`. The
//!    model implements the two direct maps using both SRAM byte lanes and
//!    the low byte strobe for the control latch; `$3BC169/$3BC16B` (LED) are
//!    `single-source` from the backup utility \[3] and are left
//!    unimplemented. The `$3A0000–$3BFFFF` window is `single-source` for
//!    individual software accesses; the full physical decode, aliases and
//!    readback are U-0601.
//! 2. **Fred mapping and transitions.** Confidence `official (vendor
//!    source)` for the transactions the Genesis vendor code is written to
//!    use \[6]; applying them to a particular retail board is
//!    `single-source` unless corroborated by the patent, backup utility or
//!    USA image trace. Addresses are 68000 byte addresses; the driver
//!    generally addresses the low lane of word-spaced registers. D7 on the
//!    mapping register and the detailed effects of several feature
//!    combinations remain unknown. Crash-recovery code writes both possible
//!    register locations, programs a transition-address comparator, and
//!    reads that address to switch modes. It also uses a read at `$000000`
//!    to recover access to the low register pair.
//! 3. **Comparators and overlays.** Exact range comparison, overlaps and
//!    simultaneous-match priority remain unknown. The patent's preferred
//!    design \[1] describes 16 comparator slots, including a transition
//!    comparator, and an exception counter. An exception can expose the
//!    code windows while the game remains selected. A transition read can
//!    change the mapping after the CPU has prefetched the instructions it
//!    needs. The slot enables and addresses above come from Genesis
//!    software \[6]. The patent's slot count and mapping diagrams are
//!    design evidence (`official` design), with the exact retail slot count
//!    and decoder behavior still open.
//! 4. **Fred serial bridge.** Read the receive time at `$3BC139` before
//!    popping the byte. The frame tag follows the oldest queued byte and
//!    reports the current frame when the queue is empty. The USA trace
//!    includes an even-byte access at `$3BC154`, so an odd-only assumption
//!    for the whole ASIC needs verification. Accessory I/O (same sources):
//!    `$3BC169/$3BC16B` LED output data and direction; `$3BC101` smart-card
//!    clock, data direction and level, reset and power on D0–D4 with more
//!    interface controls on D5–D6; `$3BC103` D0 programming voltage;
//!    `$3BC109` reports card detect, input data, clock, output direction
//!    and data, reset, power and programming voltage on D0–D7.
//! 5. **Header probe.** In the archived Genesis client, the game-header
//!    probe's fixed-register path selects `$00` and restores `$04` from
//!    Work RAM. The source also has a conditional implementation using the
//!    low register pair and a comparator read at `$000064` to change modes
//!    (`official (vendor source)` \[6] GameID.c). It establishes how
//!    software can bring the game and selected XBAND windows into view;
//!    the header probe alone cannot establish that `$00` disables every
//!    Fred window across the 4 MiB aperture.
//! 6. **Rockwell data pump.** The driver distinguishes 2324DP and 2424DP
//!    variants in its dialing setup (`official (vendor source)` \[6]).
//!    Rockwell's compatible data-pump family \[7] documents the full
//!    interface fields, including bits the client never tests. Transfer of
//!    unused fields and power-on values to a particular retail cartridge
//!    remains unverified. The scanned Pocky schematic \[8] shows a separate
//!    modem circuit and telephone interface, but supplies no Genesis
//!    software reset values.
//! 7. **Disconnected line.** The initialization poll at PC `$206406`
//!    follows a data-pump software reset. D3 at `$3BC1BD` means the DSP has
//!    emptied the transmit buffer; the driver waits for it before reading
//!    the self-test result, and also polls it before sending dial digits.
//!    After the modem settles with an empty transmitter, D3 is high
//!    independently of the phone line. During dial-tone detection, D7 of
//!    `$3BC197` reports energy through the call-progress filter; with no
//!    signal reaching the filter it is low and the dial-tone wait expires.
//!    These bit meanings are `official (vendor source)` and corroborated by
//!    Rockwell \[7]. The expected pair of offline bit levels is
//!    `single-source` for the Genesis board. No retail bus recording
//!    establishes how soon D3 rises, what drives the other bits, or the
//!    full bytes software reads. HACK-0022 supplies the expected settled
//!    levels through its existing two-bit approximation; see
//!    `read_xband`.
//! 8. **Cold boot and TMSS.** An unmodified image on an early NTSC MD
//!    started 206 instructions. At 100,000 and 40,000,000 master ticks the
//!    last instruction was still at `$00027E`, with **zero completed 68000
//!    accesses** to `$3A0000–$3BFFFF`. The attempted longword write goes to
//!    the VDP data port at `$C00000`. The program had started a 65,535-byte
//!    VRAM fill, cleared the DMA enable bit and selected CRAM before
//!    completion. The live fill destination became unsupported and held the
//!    data port, with `$FE69` transfers outstanding. The manual \[9]
//!    specifies clearing the enable bit after completion. That hang was a
//!    gap in the VDP model, not unknown hardware: a fill retargeted to CRAM
//!    entered an unsupported state that never accepted the CPU write.
//!    The fill contract is now implemented (U-0101 \[u0101]), and cold boot
//!    passes `$00027E`. Only whether clearing DMA enable stops the fill,
//!    and the exact CPU wait, remain open (U-0602). On the TMSS board, the
//!    built-in open startup firmware stayed in its rejection loop at
//!    `$0002A2` through 40,000,000 ticks with zero window accesses. The
//!    program's own conditional write to `$A14000` near `$000242` can only
//!    run after control reaches it. The selected board exposes its ordinary
//!    ROM at reset and honors the console's firmware selection. No retail
//!    bus capture establishes who supplies the header during TMSS
//!    inspection or what should execute at `$200100` on this unit
//!    \[tmss], U-0600. The archived Genesis loader \[6] confirms the
//!    intended destination at `$200100`: it copies exception vectors to
//!    high SRAM, switches the banks from console Work RAM and then jumps
//!    into the high OS ROM. On the cold path, its TMSS write unlocks the VDP
//!    after the loader has control; this explains the high-ROM jump in the
//!    trace. The archive does not explain the erased bytes in this specific
//!    USA image or establish the CARTRIDGE-bus source for the TMSS security
//!    header.
//! 9. **Controlled warm-path trace.** To inspect the cartridge independently
//!    of the cold VDP stop, a headless diagnostic supplied the normal VDP
//!    unlock and set controller-port 1 direction to `$40` before
//!    transferring control via Work RAM to the image's own SSP/PC. This
//!    selects the existing warm branch at `$00021C–$00022A`. The diagnostic
//!    changed no cartridge bytes; it describes a synthetic initial console
//!    state. The code around `$00029E` copies 30 vector words to high SRAM,
//!    then builds a short routine in Work RAM. Its word store at `$FFE000`
//!    exchanges the banks. Execution continues at `$2002D0` and branches to
//!    the erased area at `$200100`. The processor takes the line-F exception
//!    to `$2016BC`. Its handler eventually reaches further OS
//!    initialization, including the register accesses below. These are
//!    `single-source` findings from instruction analysis and bus traces;
//!    archived project notes independently identified the high code
//!    addresses and port-2 driver entries.
//!
//!    ```text
//!    Completed accesses, in order (24-bit bus addresses, hex values).
//!    All rows occurred once except the final poll. Byte clear operations
//!    produce a read followed by a write. Read values report the bus.
//!    PC        Addr     Width R/W Value
//!    $FFE000   $3BFE02  word  W   $0004
//!    $FFE00E   $3BFE03  byte  W   $10
//!    $FFE01A   $3BC071  byte  W   $00
//!    $FFE020   $3BC073  byte  W   $01
//!    $FFE026   $3BC075  byte  W   $60
//!    $FFE02C   $3BC0C1  byte  W   $80
//!    $FFE032   $3BC0C3  byte  W   $00
//!    $FFE036   $3BC0C9  byte  W   $80
//!    $FFE03C   $3BC0CB  byte  W   $00
//!    $FFE040   $3BC0DB  byte  W   $C0
//!    $FFE046   $3BFE01  byte  W   $08
//!    $FFE072   $3BFE03  byte  W   $04
//!    $FF0EFE   $3BFE03  byte  W   $00
//!    $FF0FE4   $3BFE03  byte  W   $04
//!    $216E2A   $3BC101  byte  W   $00
//!    $216E2E   $3BC103  byte  W   $00
//!    $2063A6   $3BC1B1  byte  R,W $71,$00
//!    $2063AC   $3BC1B3  byte  R,W $71,$00
//!    $2063B2   $3BC1B9  byte  W   $36
//!    $2063BA   $3BC1BB  byte  W   $8A
//!    $2063DA   $3BC1BB  byte  R   $40
//!    $2063E6   $3BC189  byte  W   $40
//!    $206406   $3BC1BD  byte  R   $40, repeated
//!    ```
//!
//!    The last loop tests bit 3 and also checks a deadline based on low RAM
//!    at `$C8`. The emulated open bus returned `$40` on all 849,751 samples
//!    through 1,700,000,000 ticks. Two samples fell across trace-chunk
//!    boundaries before a fresh instruction-start notification. Display
//!    enable remained clear at each 100-million-tick sample. No offline menu
//!    appeared. None of the port-2 keyboard entry points at `$20093C`,
//!    `$200C6E` or `$200DD2` ran during the final 1.6 billion ticks.
//!    Keyboard protocol evidence is in `crates/top-io/src/xband.rs` and
//!    U-0594. For a local image, `cargo run -p top-run -- "$TOP_XBAND_ROM" 4`
//!    exercises the ordinary cold path; add `--tmss` for the firmware path.
//!    The opt-in `xband_library_requires_the_complete_board_hash` test uses
//!    the same environment variable to check loose and archived library
//!    detection.
//! 10. **Composed cartridge and offline policy.** The cartridge and game
//!     keep their independently resolved board wiring and normalized image
//!     identities. The composition implements the following mapping from
//!     the experiments below (`single-source`, observed software use and
//!     emulator traces). The physical reset wiring and the behavior of
//!     unobserved selector values remain open in U-0600 and U-0601. Before
//!     the first selector write, the game supplies the TMSS header at
//!     `$000100–$0001FF`; XBAND supplies its reset vectors and the rest of
//!     the direct map. The header-only experiment found the header alone
//!     sufficient for handoff; the patent's disabled top slot supports using
//!     the modem's own vectors. Retail header wiring still needs a capture.
//!     The observed `$04` and `$10` writes retain XBAND's direct map, with
//!     D2 controlling the bank exchange. An explicit low-lane `$00` write
//!     selects the game's map. The model forwards the full cartridge
//!     aperture and /TIME, keeping the selector write so the OS can restore
//!     `$04`; the game can therefore read at `$3A0000–$3BFFFF`. The extent of
//!     any ASIC overlay in this mode remains U-0601. HACK-0022 supplies the
//!     two status bits used by the OS: D3 of `$3BC1BD` lets modem
//!     initialization finish, D7 of `$3BC197` stays clear so the OS's deadline
//!     returns a phone-line error, and other bits remain undriven. This is a
//!     deterministic offline policy derived from the software checks,
//!     pending Genesis hardware measurements. See `new_xband`, `read_xband`
//!     and `select_xband_game` in `crate::mapper`.
//! 11. **Cold-boot experiment with Mortal Kombat 3 (USA).** Supplying MK3's
//!     header to TMSS was sufficient for firmware handoff in this earlier
//!     experiment. The cold boot still stopped at the VDP write at `$00027E`.
//!     Whether a retail unit obtains its signature from the top cartridge
//!     remains open. The headless experiment used the XBAND hash above, MK3
//!     SHA-1 `55cdcba77f7fcd9994e748524d40c98089344160`, and the 2 KiB retail
//!     TMSS firmware SHA-1 `3f50b76b0529db7f79c396b5e808cc0786ffc311`. Each
//!     row started from power-on with fresh SRAM and no input. Both
//!     cartridges have reset PC `$000200`; the first instruction fetch
//!     differs, so the trace identifies which ROM received control. The cut
//!     was 80 million MD reference ticks without TMSS and 800 million with
//!     retail TMSS.
//!
//!     ```text
//!     Cartridge source          Early NTSC, no TMSS     Retail TMSS, NTSC
//!     XBAND direct reset map,   XBAND stalls            Header rejected.
//!       MK3 attached, inactive  at $00027E              Firmware loops at
//!                                                     $0002C4, no XBAND entry
//!     MK3 drives $100-$1FF,     XBAND stalls            Header accepted.
//!       XBAND vectors+code      at $00027E              XBAND starts at tick
//!                                                     494,909,436, stalls
//!                                                     at $00027E
//!     MK3 also drives vectors   XBAND stalls            Same handoff tick
//!       $000000-$000007         at $00027E              and XBAND stall
//!     Full game pass-through,   MK3 executes, display   Header accepted.
//!       MK3 drives $0-$3FFFFF   enabled                 MK3 executes, enabled
//!     ```
//!
//!     The first row follows Catapult's reset map \[1]; the two partial maps
//!     test hypotheses about the retail header wiring; the last row is a
//!     game-only control consistent with the physical switch. The trace
//!     recorded **zero XBAND ASIC or modem transactions** in every row. In
//!     full pass-through, the 899 reads in `$3A0000–$3BFFFF` by each final
//!     cut were ordinary reads of the 4 MiB game ROM. For the XBAND stalls,
//!     register 1 was `$04` and the uncompleted fill length was `$FE69`
//!     without TMSS and `$FE67` with it. The open TMSS firmware independently
//!     reproduced the header-only result.
//! 12. **Offline modem control (warm).** In the RAM-resident
//!     game-identification routine, PC `$FF0EFE` writes `$00` to `$3BFE03`
//!     and PC `$FF0FE4` restores `$04`. For that interval alone, an
//!     experimental decode exposed MK3 throughout the cartridge aperture
//!     except for the ASIC window. The program made 132 game-ROM reads, from
//!     the first at `$000180` (PC `$FF0F14`) to the last at `$0001DE` (PC
//!     `$FF0FD0`). No cold run reached the selector; its retail electrical
//!     behavior is unverified. Results: undriven modem status — PC `$206406`
//!     read `$40` from `$3BC1BD` 154,319 times by 400 million ticks, display
//!     disabled. Experimental offline status (`$3BC1BD` returns `$08`) — the
//!     poll completed on its first read, display enabled by 250 million
//!     ticks, and at 1.2 billion ticks the OS was running with a centered
//!     warning about game availability over the XBAND background. Driving
//!     only D3 at `$3BC1BD` (other bits undriven) — the read returned `$48`
//!     and reached the same PC and field as the `$08` run. There was no phone
//!     line or carrier simulation; the status override tests a software
//!     condition and does not establish a retail modem reset value. With only
//!     the MK3 header connected and the top game completely deselected, the
//!     same warm initialization and `$08` response produced pixel-identical
//!     warnings at 3.2 billion ticks; no input was sent; the visible result
//!     was an XBAND dialog, and the main menu was not observed.
//!
//!     ```text
//!     Warm accesses after the first modem-status poll (distinct PC,
//!     direction, value combos; hex; each PC includes both halves of R/W):
//!     $3BC109 $216E6A (R $04)
//!     $3BC119 $206502 (W $1F), $206506 (W $1D)
//!     $3BC151 $2064EC (W $82)
//!     $3BC154 $2064F2 (R $19, W $00)
//!     $3BC159 $2064F6 (W $08)
//!     $3BC18D $206540 (R $00), $206548 (W $03)
//!     $3BC18F $206638 (R $71, W $71)
//!     $3BC191 $20650C (R $71, W $F1)
//!     $3BC193 $20641A, $20697C (R $71, W $71)
//!     $3BC1A5 $20694A (W $84)
//!     $3BC1A7 $20644E, $206488 (R $00); $206456 (W $00); $206490 (W $20)
//!     $3BC1AD $2067B6 (W $C0)
//!     $3BC1AF $2067C4 (W $A8)
//!     $3BC1B5 $2067CA (W $21)
//!     $3BC1B7 $2067D8 (R $71,W $71); $2067EA (R $71,W $73);
//!             $2067F2 (R $71,W $F1); $206812 (R $40)
//!     $3BC1BB $206412 (R $71, W $71)
//!     $3BC1BD $206406 (R $08)
//!     $3BC1BF $206422,$20645C,$206496,$206514,$20654E,$206640,$206952,
//!             $206984 (R $71,W $71); $206442,$20647C,$2064B6,$206534,
//!             $20656E,$206660,$206972,$2069A4 (R $40)
//!     ```
//!
//!     The earlier accesses through PC `$2063E6` are the warm trace in
//!     note 9.
//! 13. **MK3 identification.** The OS computes an ID from the selected game's
//!     header, then looks it up in an XBAND resource. Both steps are
//!     `single-source`, from our own analysis of the USA images identified
//!     above and repeated headless bus traces with fresh SRAM, the same warm
//!     reset state, only D3 driven at `$3BC1BD`, and no controller input.
//!     The routine at `$21E7D8` runs from Work RAM at `$FF0EF8`. It writes
//!     `$00` to `$3BFE03`, then makes 132 reads from the low cartridge
//!     aperture, in order (all ranges inclusive):
//!
//!     ```text
//!     PC       Read on MK3                               Contribution
//!     $FF0F14  5 bytes $180-$184                         find hyphen in product
//!     $FF0F2E  2 bytes $185-$186                         skip leading zero
//!     $FF0F56  5 bytes $186-$18A                         pack <=5 decimal digits
//!         into nibbles from bit 16 (MK3: $97116)
//!     $FF0FA0  8 BE words $180,$182,...,$18E             add product/version and
//!         stored Sega checksum to packed value; shift left 16
//!     $FF0FD0  112 BE words $100,$102,...,$1DE           add header through $1DF,
//!         low 32 bits
//!     ```
//!
//!     The word sums for MK3 are `$1FBEB` and `$13EB41`; the resulting ID is
//!     **$6D14EB41**, stored at `$003666` at PC `$21E92C` after restoring `$04`
//!     to `$3BFE03`. The OS uses the stored checksum as one input and never
//!     recomputes it over the game body in this routine. Neither a high ROM
//!     mirror nor a modem/ASIC data register supplied any of the 132 reads.
//!     Two experimental maps (full 4 MiB outside the ASIC window, and only
//!     `$100–$1FF` through) produced identical traces through the sampled
//!     field at 453,900,876 ticks, including all 132 reads, the stored ID and
//!     the same warning; the fields also matched byte for byte. At `$20CE68`
//!     the OS gets the saved ID; its call at `$20CE7A` looks up resource type
//!     `$18`, item `$00` (fresh SRAM payload at `$24DB20`). PC `$21E5D2` reads
//!     successive 32-bit keys at `$24DB24, $24DB30, $24DB3C, $24DB48`; PC
//!     `$21E5D4` compares each with the computed ID. A match returns the value
//!     at key address +8; exhausting the loop returns −1 at `$21E5F0`. Only −1
//!     selects dialog 9 at `$20CE84`. All four comparisons missed for MK3,
//!     establishing that the OS read MK3 correctly and its database did not
//!     recognize it; what data a retail unit might have received from the
//!     service remains open. Positive control: a scratch bus overlay supplied
//!     MK3's computed ID only for the two word reads of the first resource key
//!     at `$24DB24/$24DB26` (game header, return value and OS instructions
//!     original; D3 the only driven modem bit). PC `$21E5E0` returned the
//!     row's value 1 and the OS took the branch to `$20CE92` without dialog 9.
//!     The field ending at tick 1,203,886,356 showed the green XBAND logo and
//!     a prompt to press any button; the modem poll at `$206406` had executed
//!     once, returning `$48`; no button was pressed. A matching local row was
//!     sufficient to get this far; gameplay compatibility and any downloadable
//!     MK3 patch remain untested. The fingerprint algorithm itself is
//!     implemented for host matching in `crates/top-content/src/xband.rs`.
//! 14. **Built-in game keys and storage.** The name lookup at `$21E6C8` loads
//!     resource type `$18`, items `$00` and `$01`, finds the matching key in
//!     item `$00` and uses the same zero-based index to select a
//!     NUL-terminated name from item `$01` at `$24DB64`. The table word at
//!     `$24DB20` is the last index, 3, so the four keys have four names.
//!     Header fingerprints were calculated independently from No-Intro
//!     images; evidence is `single-source` for the ROM structure and headless
//!     observations, and the retail matches agree with the OS name lookup.
//!
//!     ```text
//!     Key addr  Key         OS name            Matching No-Intro release
//!     $24DB24   $AB6348E9   Mortal Kombat      Mortal Kombat (World), v00
//!       SHA-1 first 512 bytes: f03c12eabd7892694c2ab442955ad376406de57f
//!     $24DB30   $E30C296E   NBA Jam            NBA Jam (USA, Europe), v00
//!       SHA-1 first 512 bytes: 39a27acf8e147acce54ca6ce8a70be04aacb012e
//!     $24DB3C   $39677BDB   NBA Jam            NBA Jam (USA, Europe) Rev 1, v01
//!       SHA-1 first 512 bytes: dc113d46d85396aad2b37230e98d623e0bed838e
//!     $24DB48   $0000029A   Stimulator Game    no match in the scan
//!     ```
//!
//!     The archived Genesis source assigns decimal 666 (`$0000029A`) to its
//!     development simulator in place of reading a cartridge header,
//!     identifying the test key's purpose (`official (vendor source)` \[6]
//!     GameID.c). The scan read the first 512 bytes of each of 53 images,
//!     including every region and revision found for Mortal Kombat I–III,
//!     Ultimate MK3, both NBA Jam editions, NBA Live 95/96, Madden 95/96,
//!     NHL 94–96, Super Street Fighter II, `WeaponLord`, Primal Rage, FIFA
//!     95/96, Kawasaki Superbike Challenge, Road Rash 3 and Doom Troopers,
//!     including betas, Sega Channel demos, rereleases, Elitserien 95/96 and
//!     NBA Pro Basketball '94. For 52 headers the full fingerprint was
//!     available; for the USA MK3 beta the serial scan did not finish within
//!     512 bytes and its independently determined low half (`$97EB`) excludes
//!     all four keys. The candidate list includes historical \[10] and
//!     revival-service \[4] titles. After the OS selects high ROM and low
//!     SRAM, the built-in table is in the XBAND program ROM at file offset
//!     `$4DB20`, bus address `$24DB20`; SRAM occupies `$000000–$00FFFF` in
//!     that configuration and `$200000–$20FFFF` at reset. The dynamic lookup
//!     follows the resource list rooted at `$00FD60`, then returns the
//!     selected item's payload. The OS also has a separate update routine at
//!     `$21E626` that submits a new type-$18/item-$00 resource; the
//!     experiment did not exercise a service download. SRAM controls: three
//!     independent power-ons with Mortal Kombat began with 64 KiB of zeroes,
//!     64 KiB of `$FF`, or the save exported after the OS initialized the
//!     `$FF` case; all three read the first key from `$24DB24` and returned 1
//!     from `$24DB2C`, with pixel-identical title fields. In the exported
//!     save, `$00FD60` pointed to `$008326`, the type-$18 directory node was
//!     at `$008310` in SRAM, its item list started at `$24DB5E` (names) and
//!     linked to `$24DB1A` (keys), six bytes before the ROM table payload.
//!     Reusing the initialized save with MK3 still produced four ROM
//!     comparisons and warning 9. A retail save carrying a service-supplied
//!     update was unavailable.
//! 15. **Offline controller run.** All three retail matches took the normal
//!     match branch at `$20CE92` with fresh SRAM and the original compatibility
//!     table; the diagnostic would stop on a request past the 512 bytes
//!     supplied. At 1.2 billion ticks each system displayed the XBAND title.
//!     Port-1 A was pressed at 1.28 billion ticks and released 22 million
//!     ticks later; at 1.85 billion ticks each showed the same four-slot
//!     player-selection screen with upper-left New Player highlighted, so
//!     button input works through the standard MD pad path. While that
//!     screen waited, the OS continued reading `$3BC109` from PC `$216E6A`
//!     and writing LED data at `$3BC169` from PC `$FF3242`; the boot poll at
//!     `$3BC1BD` had completed on its first read. In the Mortal Kombat run,
//!     choosing the first slot opened player creation; the standard pad
//!     operated the on-screen keyboard and character picker, and after a
//!     four-character test name and a portrait the OS returned to the four
//!     slots at 5.6 billion ticks with the new profile highlighted. A fresh
//!     power-on using that exported SRAM restored name and portrait in the
//!     first slot after the title button press, still using `$24DB24` for the
//!     compatibility lookup. Selecting the saved player opened the XBAND main
//!     menu at 6.28 billion ticks (Challenge, Player List, Mailbox, Stats,
//!     Options, Return); during the idle sample the OS read `$3BC109` from
//!     `$216E6A`, the boot poll did not recur, and no compatibility row or
//!     player record was injected. Challenge asked the local player to confirm
//!     registration; confirming in the disconnected diagnostic produced a
//!     dialing screen where modem setup read `$48` at `$3BC1BD` again and a
//!     separate loop at PC `$205FFC` tested D7 of `$3BC197`, receiving `$40`
//!     with D7 clear (also deadline-checked, no additional modem bit driven).
//!     By 8.4 billion ticks the OS had replaced the dialing animation with a
//!     phone-line error asking the player to check the connection and try
//!     again: registration was the first observed step requiring a working
//!     line. In the initial composition experiment, a cold headless run of the
//!     unchanged Mortal Kombat pair recorded its key `$AB6348E9` and sampled
//!     modem status by 180 million MD reference ticks on early NTSC (700
//!     million with the open TMSS); these are `single-source` emulator
//!     observations. The opt-in `xband_mortal_kombat_offline_menu` core test
//!     takes the two private images from `TOP_XBAND_ROM` and
//!     `TOP_XBAND_GAME_ROM` (Mortal Kombat (World), SHA-1
//!     `c098bf38ddd755ab7caa4612d025be2039009eb2`), starts from cold power-on,
//!     creates a local player with pad input, and checks the menu and the
//!     no-line registration result (`cargo test --release -p top-core --test
//!     xband -- --ignored --nocapture`).
//! 16. **Service game patches.** The ROM's compatibility list identifies a
//!     cartridge; the game patch is a separate resource keyed by the same
//!     32-bit header fingerprint. In the archived Genesis software the
//!     downloadable record begins with four big-endian 32-bit fields: game
//!     fingerprint; patch version (nonnegative); flags (D2 indicates a
//!     compressed body); body length in bytes excluding the 16-byte header.
//!     The body starts immediately after the length. The service handler
//!     reads the header and the declared number of body bytes, then submits
//!     the complete record to the patch database. The six Genesis files in
//!     the patch archive all had the declared record size. For compressed
//!     patches the client reads a four-byte compression header before the
//!     LZSS stream: its first word is a checksum field and its second word
//!     is the expanded size. The recorded checksum used to validate the
//!     resident patch is computed separately over the entire resident record.
//!     Confidence is `official (vendor source)` for the format handled by
//!     this client and `single-source` for correspondence to the archived
//!     files \[6].
//! 17. **Patch persistence and validation.** Within 64 KiB of cartridge SRAM,
//!     the Genesis client allocates a persistent database heap separately
//!     from the game runtime heap. The generic resource type for game patches
//!     is 8, with locally allocated item IDs. Lookup walks the items of that
//!     type and compares each payload's fingerprint with the selected game.
//!     The cache keeps an existing same-version item, replaces it on a version
//!     change, and can evict older-used patches for space. If a patch for the
//!     current game fits only in the runtime heap it can still be made
//!     resident for that session; there is no fixed SRAM slot per game.
//!     Database insertion updates the resource type's CRC over its directory
//!     node and SRAM items. On launch the client copies the selected record
//!     to the base of its game heap and, for compression, expands its body
//!     there and updates its flags and length. It checks nonzero length, the
//!     selected fingerprint, a CRC-16/CCITT calculation initialized to
//!     `$FFFF` over the resulting record, and whether it and its data fit in
//!     the game heap without overlapping OS scratch space. The resident CRC
//!     checks integrity against the locally recorded copy; it does not
//!     authenticate the publisher (`official (vendor source)` \[6]).
//! 18. **Patch activation.** The client calls the resident 68000 payload. In
//!     the reviewed archived Genesis patch, the patch installs its own Fred
//!     descriptors and replacement words in SRAM, then enables its selected
//!     comparators. One comparator can substitute an ordinary word from the
//!     replacement table for the addressed game ROM word; to redirect
//!     execution the substituted word is a 68000 TRAP instruction. The game
//!     patch sets the corresponding exception vector to a routine in
//!     cartridge SRAM, so the fetch and subsequent trap transfer execution
//!     without rewriting the top cartridge. The patch also changes Fred
//!     windows and uses a transition comparator when handing control back to
//!     the OS (`official (vendor source)` \[6]; the patent \[1] independently
//!     describes detection and substitution as the hardware mechanism,
//!     `official` design). A loader for user-supplied files would need to
//!     validate record bounds and the fingerprint, then furnish the record to
//!     the game's original client through a format it accepts; a raw SRAM
//!     import would also need the matching client's allocation metadata,
//!     links and resource CRCs. Compatibility with the exact USA image, a
//!     full SRAM import round trip and live comparator behavior remain open
//!     (U-0603). This module has no XBAND service-patch loader or Fred vector
//!     model beyond the cartridge maps above.
//! 19. **Brazil and provenance.** A contemporary Brazilian report announced
//!     Mortal Kombat II, Mortal Kombat 3, Super Street Fighter II, NBA Jam
//!     and FIFA Soccer 95 for Mega Net 2 \[11]. A former Tec Toy executive
//!     describes the Catapult partnership and the same selection \[12]. This
//!     supports a localized XBAND service (`single-source` contemporary
//!     reporting, corroborated by the later interview). A forum participant
//!     also reports shared OS ancestry (`single-source` \[13]). The board,
//!     ROM build and keyboard compatibility require Brazilian evidence; the
//!     USA built-in game table is not the Brazilian launch lineup. Archive
//!     searches of the Genesis client, keyboard firmware and patch archive
//!     index found no material identified as a Mega Net 2 client or keyboard
//!     build.
//!
//! # Known unknowns
//!
//! - [U-0594] — XBAND keyboard discovery IDs, retail timing/queues:
//!   `crates/top-io/src/xband.rs`.
//! - [U-0600] — Reset/TMSS header source and the `$200100` high-ROM entry on
//!   retail hardware.
//! - [U-0601] — ASIC decode and modem status timing on retail hardware; Fred
//!   windows visible while the top game is selected.
//! - [U-0602] — Whether clearing DMA enable stops an active VRAM fill, and
//!   the exact CPU acknowledge wait (the XBAND cold-boot sequence).
//! - [U-0101] — Hardware confirmation of the non-VRAM fill source word.
//! - [U-0603] — Service-patch import format accepted by the USA image.
//!
//! # References
//!
//! 1. Catapult, [patent US5624316A, Figs. 3, 10–15, Fig. 12 and "Memory
//!    Maps"](https://patents.google.com/patent/US5624316A/en) (`official`
//!    design).
//! 2. Sega/Catapult, [technical bulletin 32, §3.1](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf#page=148)
//!    (`official`).
//! 3. Hardware backup utility, [register definitions](https://github.com/g0-07/xband_sak/blob/1c73537f4b720653b4bbc6dba0856423b2d79202/inc/mem_mapper.h)
//!    and [bank switch](https://github.com/g0-07/xband_sak/blob/1c73537f4b720653b4bbc6dba0856423b2d79202/src/mem_mapper.c)
//!    (`single-source`).
//! 4. XBAND revival service documentation, [xband.retrocomputing.network](https://xband.retrocomputing.network/)
//!    (`single-source` for battery-backed state and supported titles).
//! 5. `BlastEm` 0.5.0 release notes (single-source for that release):
//!    [changes](https://www.retrodev.com/blastem/changes.html).
//! 6. Catapult archived Genesis vendor source (`official (vendor source)`),
//!    in `catapult.tar.gz`: `Box/OS/OSCore/harddefines.h`,
//!    `Box/OS/OSCore/Messages.c`, `Box/OS/Misc/ByteSwap.h`,
//!    `Box/OS/Database/DBConstants.h`, `DBTypes.h`, `DB.c`, `PatchDB.h`,
//!    `PatchDB.c`, `PatchDBPriv.h`, `GamePatch.h`,
//!    `Box/OS/Graphics/Decompress.h`, `Box/Comm/PModem.c`,
//!    `Box/Comm/PModemPriv.h`, `Box/Genesis/Hardware/RoskoSega.c`,
//!    `Box/Genesis/Hardware/GenesisMemoryMap.h`,
//!    `Box/Genesis/Runtime/Exceptions.c`,
//!    `Box/Genesis/Cartridge/GameID.c`,
//!    `Box/Genesis/GamePatches/MK/MKCore.a`, `FredSetupEQU.a`,
//!    `Sega1.0/SegaOS/OSCore/ROMLoader.c`; and `XBAND_Game_Patches.zip`
//!    (`XBAND Game Patches/Sega/`), via the compilation at
//!    `bd4caa16fb400c129fc82a6ede5b106f8c9ad82c` in \[13].
//! 7. Rockwell, [RC2324DPL interface, Tables 3-1 and 3-2](https://fresh-eggs.github.io/assets/RC2324DPL.pdf#page=22),
//!    [tone and buffer status definitions, Table 3-2](https://fresh-eggs.github.io/assets/RC2324DPL.pdf#page=26).
//! 8. `Pocky_XBAND.pdf` schematic, sheets 6–9 (separate modem circuit and
//!    telephone interface; no Genesis software reset values).
//! 9. Sega, [Genesis software manual, VRAM fill](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf#page=35)
//!    (`official` programming sequence).
//! 10. [Historical Genesis game list, Eaglesoft](https://www.eaglesoftltd.com/retro/genesis/hardware-projects/xbandpi-noobs).
//! 11. [Ação Games 109, November 1996](https://pt.scribd.com/document/643183074/Acao-Games-109-Novembro-1996-pdf)
//!     (`single-source` contemporary reporting).
//! 12. [Stefano Arnhold interview](https://www.youtube.com/watch?v=-Ci_ahsUDgc)
//!     (former Tec Toy executive).
//! 13. [SpritesMind, January 2017](https://gendev.spritesmind.net/forum/viewtopic.php?p=30824#p30824);
//!     public compilation [Cinghialotto/xband](https://github.com/Cinghialotto/xband/tree/bd4caa16fb400c129fc82a6ede5b106f8c9ad82c)
//!     at `bd4caa16fb400c129fc82a6ede5b106f8c9ad82c`.
//! 14. Tower of Power, MD [TMSS boot sequence][tmss] and [VDP fill
//!     contract][u0101] specs.
//!
//! [tmss]: archived source
//! [u0101]: archived source
//! [U-0101]: archived source
//! [U-0594]: archived source
//! [U-0600]: archived source
//! [U-0601]: archived source
//! [U-0602]: archived source
//! [U-0603]: archived source

use super::{
    Beat, Board, Box, CartConfig, CartError, CartScalars, Cartridge, CycleReq, Driven, Image,
    LinearRom, Mapper, Save, Stateful, Time, xband_asic,
};

/// State instance path for the board fitted to the XBAND slot.
/// It sorts after `CART` and before the later MD devices in the block walk.
pub const XBAND_GAME_PATH: [u8; 4] = *b"CGAM";

const PUMP_BASE: u32 = 0x3b_c180;

pub(super) fn selector_write(beat: Beat, req: &CycleReq) -> bool {
    beat.addr == 0x3b_fe02 && beat.low() && req.kind.is_write()
}

fn pump_register(addr: u32) -> Option<u8> {
    let offset = addr.checked_sub(PUMP_BASE)?;
    if offset < u32::from(xband_asic::PUMP_REGISTER_COUNT) * 2 && offset & 1 == 0 {
        u8::try_from(offset >> 1).ok()
    } else {
        None
    }
}

pub(super) fn logical_address(asic: xband_asic::State, addr: u32) -> Option<u32> {
    let (window, offset) = match addr {
        0..0x08_0000 => (xband_asic::DirectWindow::Low, addr),
        0x20_0000..0x28_0000 => (xband_asic::DirectWindow::High, addr - 0x20_0000),
        0x3a_0000..0x3c_0000 => return Some(addr),
        _ => return None,
    };
    Some(match asic.direct_target(window) {
        xband_asic::DirectTarget::Rom => offset,
        xband_asic::DirectTarget::Sram => 0x20_0000 + offset,
    })
}

impl Board {
    /// Whether this board can be fitted to the XBAND pass-through slot.
    #[must_use]
    pub fn supports_xband_game(self, image: &Image) -> bool {
        image.bytes().len() >= 0x200
            && self.mapper == Mapper::Linear
            && !self.jcart
            && !self.md_plus
            && self.megasd.is_none()
            && !matches!(self.save, Save::Flash(_))
    }
}

impl Cartridge {
    /// Mount the modem and a separately resolved Mega Drive game board.
    /// Each board keeps its own battery storage.
    ///
    /// # Errors
    /// Refuses incompatible boards or invalid cartridge images.
    pub fn new_xband(
        image: Image,
        board: Board,
        game: Image,
        game_board: Board,
        offline: bool,
        path: [u8; 4],
    ) -> Result<Self, CartError> {
        if board.mapper != Mapper::Xband || !game_board.supports_xband_game(&game) {
            return Err(CartError::Board);
        }
        let mut modem = Self::new(image, board, path)?;
        let game = Self::new(game, game_board, XBAND_GAME_PATH)?;
        if modem.xband_sram.is_none() {
            return Err(CartError::Board);
        }
        modem.config.xband_offline = offline;
        modem.xband_game = Some(Box::new(game));
        Ok(modem)
    }

    #[must_use]
    pub fn xband_game_config(&self) -> Option<CartConfig> {
        self.xband_game.as_ref().map(|game| game.config)
    }

    #[must_use]
    pub fn xband_game_scalars(&self) -> Option<CartScalars> {
        self.xband_game.as_ref().map(|game| game.scalars)
    }

    pub fn load_xband_game_scalars(&mut self, scalars: &CartScalars) {
        if let Some(game) = &mut self.xband_game {
            game.load_scalars(scalars);
            self.refresh_output_change();
        }
    }

    pub(super) fn selected_xband_game(&self) -> Option<&Cartridge> {
        self.xband_game
            .as_deref()
            .filter(|_| self.scalars.mapper.xband_game_selected())
    }

    /// The pass-through game's battery image, if it has retained storage.
    #[must_use]
    pub fn xband_game_save(&self) -> Option<&[u8]> {
        let bytes = self.xband_game.as_ref()?.export_save();
        (!bytes.is_empty()).then_some(bytes)
    }

    /// Import the game's battery image independently of the modem SRAM.
    ///
    /// # Errors
    /// Refuses a missing battery device or the wrong byte count.
    pub fn import_xband_game_save(&mut self, bytes: &[u8]) -> Result<(), CartError> {
        self.xband_game
            .as_mut()
            .filter(|game| !game.export_save().is_empty())
            .ok_or(CartError::NoNativeInterface)?
            .import_save(bytes)
    }

    /// Whether this completed beat drives one of the offline status bits.
    #[must_use]
    pub fn xband_offline_status(&self, req: &CycleReq) -> bool {
        if self.xband_game.is_none() || req.kind.is_write() {
            return false;
        }
        let asic = self.scalars.mapper.xband_asic();
        Beat::new(req).is_some_and(|beat| {
            beat.low()
                && pump_register(beat.addr)
                    .and_then(|reg| asic.offline_pump_status(self.config.xband_offline, reg))
                    .is_some()
        })
    }

    pub(super) fn read_xband(&self, beat: Beat, req: &CycleReq, at: Time) -> Option<Driven> {
        let game = self.xband_game.as_deref()?;
        let asic = self.scalars.mapper.xband_asic();
        if asic.is_reset_map() && (0x100..0x200).contains(&beat.addr) {
            return Some(
                LinearRom {
                    bytes: &game.rom,
                    mask: game.config.board.rom_mask,
                    cheats: (!game.cheats.rom_is_empty()).then_some(&game.cheats),
                }
                .read(req),
            );
        }
        if asic.is_game_selected() {
            return Some(game.read_driven(req, at));
        }
        let reg = pump_register(beat.addr)?;
        let byte = asic.offline_pump_status(self.config.xband_offline, reg)?;
        Some(Driven::from_word(
            beat,
            u16::from(byte.data),
            u16::from(byte.mask),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Beat, Mapper, logical_address, pump_register, xband_asic};
    use crate::mapper::Latches;

    #[test]
    fn md_pump_register_decode_matches_rockwell_aperture() {
        assert_eq!(pump_register(0x3b_c17e), None);
        assert_eq!(pump_register(0x3b_c180), Some(0x00));
        assert_eq!(pump_register(0x3b_c181), None);
        assert_eq!(
            pump_register(0x3b_c196),
            Some(xband_asic::PUMP_REG_CALL_PROGRESS)
        );
        assert_eq!(
            pump_register(0x3b_c1bc),
            Some(xband_asic::PUMP_REG_TX_STATUS)
        );
        assert_eq!(pump_register(0x3b_c1be), Some(0x1f));
        assert_eq!(pump_register(0x3b_c1c0), None);
        assert_eq!(pump_register(0x3b_fe02), None);
    }

    #[test]
    fn md_direct_map_exchanges_low_and_high_512k_windows_on_d2() {
        let reset = xband_asic::State::reset();
        assert_eq!(logical_address(reset, 0x00_0000), Some(0x00_0000));
        assert_eq!(logical_address(reset, 0x07_fffe), Some(0x07_fffe));
        assert_eq!(logical_address(reset, 0x08_0000), None);
        assert_eq!(logical_address(reset, 0x20_0000), Some(0x20_0000));
        assert_eq!(logical_address(reset, 0x20_fffe), Some(0x20_fffe));
        assert_eq!(logical_address(reset, 0x27_fffe), Some(0x27_fffe));
        assert_eq!(logical_address(reset, 0x28_0000), None);
        assert_eq!(logical_address(reset, 0x3a_0000), Some(0x3a_0000));
        assert_eq!(logical_address(reset, 0x3b_fffe), Some(0x3b_fffe));
        assert_eq!(logical_address(reset, 0x3c_0000), None);

        let mut high = reset;
        high.set_high_rom(true);
        assert_eq!(logical_address(high, 0x00_0000), Some(0x20_0000));
        assert_eq!(logical_address(high, 0x00_fffe), Some(0x20_fffe));
        assert_eq!(logical_address(high, 0x07_fffe), Some(0x27_fffe));
        assert_eq!(logical_address(high, 0x20_0000), Some(0x00_0000));
        assert_eq!(logical_address(high, 0x27_fffe), Some(0x07_fffe));
        assert_eq!(logical_address(high, 0x3b_fe02), Some(0x3b_fe02));
        assert_eq!(logical_address(high, 0x08_0000), None);
    }

    #[test]
    fn md_selector_trace_preserves_three_states_d2_and_opposite_lane() {
        let mut latches = Latches::reset();
        assert!(latches.valid(Mapper::Xband));
        assert!(latches.xband_asic().is_reset_map());
        assert!(!latches.xband_game_selected());
        assert_eq!(latches.control, 0);

        // Opposite-lane (even-byte) write to $3BFE02 must not change selector or D2.
        let high_only = Beat {
            addr: 0x3b_fe02,
            data: 0x0400,
            mask: 0xff00,
        };
        latches.select_xband_game(high_only);
        latches.write(Mapper::Xband, high_only);
        assert!(latches.xband_asic().is_reset_map());
        assert_eq!(latches.control, 0);

        // Word write $0004 to $3BFE02 (low lane strobed) exchanges banks and leaves reset map.
        let word_04 = Beat {
            addr: 0x3b_fe02,
            data: 0x0004,
            mask: 0xffff,
        };
        latches.select_xband_game(word_04);
        latches.write(Mapper::Xband, word_04);
        assert!(latches.valid(Mapper::Xband));
        assert_eq!(latches.control, 4);
        assert_eq!(latches.xband_asic().slot(), xband_asic::SlotSelect::Xband);
        assert!(latches.xband_asic().high_rom());

        // Low-byte write $10 keeps XBAND selected and clears D2.
        let byte_10 = Beat {
            addr: 0x3b_fe02,
            data: 0x0010,
            mask: 0x00ff,
        };
        latches.select_xband_game(byte_10);
        latches.write(Mapper::Xband, byte_10);
        assert_eq!(latches.control, 0);
        assert_eq!(latches.xband_asic().slot(), xband_asic::SlotSelect::Xband);

        // Low-byte write $00 selects the fitted game and clears D2.
        let byte_00 = Beat {
            addr: 0x3b_fe02,
            data: 0x0000,
            mask: 0x00ff,
        };
        latches.select_xband_game(byte_00);
        latches.write(Mapper::Xband, byte_00);
        assert!(latches.valid(Mapper::Xband));
        assert!(latches.xband_game_selected());
        assert_eq!(latches.control, 0);
        assert_eq!(
            latches
                .xband_asic()
                .offline_pump_status(true, xband_asic::PUMP_REG_TX_STATUS),
            None
        );

        // Low-byte write $04 returns to XBAND with high ROM active.
        let byte_04 = Beat {
            addr: 0x3b_fe02,
            data: 0x0004,
            mask: 0x00ff,
        };
        latches.select_xband_game(byte_04);
        latches.write(Mapper::Xband, byte_04);
        assert!(latches.valid(Mapper::Xband));
        assert!(!latches.xband_game_selected());
        assert_eq!(latches.xband_asic().slot(), xband_asic::SlotSelect::Xband);
        assert_eq!(latches.control, 4);
        assert_eq!(
            latches
                .xband_asic()
                .offline_pump_status(true, xband_asic::PUMP_REG_TX_STATUS),
            Some(xband_asic::OFFLINE_TX_EMPTY)
        );
        assert_eq!(
            latches
                .xband_asic()
                .offline_pump_status(true, xband_asic::PUMP_REG_CALL_PROGRESS),
            Some(xband_asic::OFFLINE_CALL_PROGRESS)
        );

        // Standalone XBAND (no select_xband_game call) toggles D2 while staying Initial.
        let mut standalone = Latches::reset();
        standalone.write(Mapper::Xband, byte_04);
        assert!(standalone.valid(Mapper::Xband));
        assert!(standalone.xband_asic().is_reset_map());
        assert_eq!(standalone.control, 4);
        standalone.write(Mapper::Xband, byte_00);
        assert!(standalone.xband_asic().is_reset_map());
        assert_eq!(standalone.control, 0);
    }
}
