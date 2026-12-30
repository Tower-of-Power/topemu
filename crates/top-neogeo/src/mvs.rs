// SPDX-License-Identifier: MPL-2.0
//! Neo Geo MVS cabinet interface: hard DIP switches, coins, coin counters and
//! lockouts, test and service buttons, the 64 KiB backup RAM, controller
//! select and the special peripherals (mahjong panel, Irritating Maze
//! trackball, the NEO-FTC1B four-player splitter, the Pop 'n Bounce dial).
//!
//! This is the main part of the S-NG-MVS specification (issue #845, plan M-NG
//! phase 1). The header and the cited constants are the specification; the
//! cabinet outputs, the DIP classes and the backup RAM rules below the
//! constants implement the part that I-NG-MVS1 (issue #881) owns. The
//! no-partner link window stub is [`super::cart_link`] (I-NG-LINK1, #1063). The
//! controller select and the peripherals are I-NG-PAD2, the slot switch and the
//! displays I-NG-SLOTS1. The calendar chip is [`super::rtc`], the
//! memory card [`super::card`], slot switching and the LED displays
//! [`super::slots`]. The 68000 map, the status-register layout, the system
//! latch, the watchdog and the sense bits are S-NG-SYS ([`super::board`]);
//! this header refers to them and does not repeat them.
//!
//! # Used in
//!
//! The MVS boards. What each board fits (MAME board table, the only source for
//! the per-board columns, `single-source (MAME comment)`): \[1]
//!
//! ```text
//! Board            Edge   Coins  Counters  Lockouts  Mahjong ports  8-pin header
//! MV-1, MV-1F      JAMMA  2      2         2         2              no
//! MV-1FZ           JAMMA  2      2         2         0              no
//! MV-1A, MV-1AX    JAMMA  2      2         0         0              no
//! MV-1B, MV-1C     JAMMA  2      2         0         0              yes
//! MV-2B, MV-2F     MVS    4      2         2         2              no
//! MV-4, MV-4F,     MVS    4      2         2         2              no
//!   MV-6
//! ```
//!
//! The AES has none of this: no DIPs, coins, counters, test button, backup RAM
//! or calendar (S-NG-SYS). Its two controller ports use the same select
//! register (quirk 15).
//!
//! # Overview
//!
//! The cabinet reaches the board through the edge connector (JAMMA on most
//! single-slot boards, SNK's own MVS pinout on the multi-slot ones), two
//! 15-pin controller ports (used on the MVS for mahjong panels) and, on
//! MV-1B and MV-1C, an 8-pin header for special controllers. Eight DIP
//! switches sit on the board. All of these are plain input levels that the
//! 68000 reads whenever it reads the register; the board latches none of
//! them. The outputs are the coin counters and lockouts (this header), the
//! LED displays and marquee ([`super::slots`]) and the controller-select
//! lines. \[1]\[6]\[7]\[8]
//!
//! # Register / port map (cabinet side; full map in S-NG-SYS)
//!
//! ```text
//! Address          Dir    Bits                                                         Source
//! 300000 (even)    read   P1 byte: edge P1 AND 15-pin port 1 (quirk 13)                consensus
//! 300001 (odd)     read   hard DIP byte, 0 = switch on (table below)                    consensus
//! 300081 (odd)     read   bit 7 test button, 0 = pressed                                consensus
//! 320001 (odd)     read   bit 0 coin 1, 1 coin 2, 2 service, 3 coin 3, 4 coin 4;        consensus
//!                         0 = active
//! 340000 (even)    read   P2 byte: edge P2 AND 15-pin port 2                            consensus
//! 380000 (even)    read   bit 0 P1 start, 2 P2 start (edge AND ports); bits 1 and 3:    consensus
//!                         select from the 15-pin ports on one-slot boards, next/previous
//!                         game on multi-slot boards (slots.rs)
//! 380001           write  controller select: bits 2..0 → port 1, bits 5..3 → port 2,     consensus on address
//!                         bits 5..0 → 8-pin header (MV-1B, MV-1C)
//! 380061 / 3800E1  write  coin counter 1 off / on   (data ignored)                      MAME, Geolith
//! 380063 / 3800E3  write  coin counter 2 off / on                                       MAME, Geolith
//! 380065 / 3800E5  write  coin lockout 1 off / on                                       MAME, Geolith
//! 380067 / 3800E7  write  coin lockout 2 off / on                                       MAME, Geolith
//! D00000-D0FFFF    r/w    backup RAM, 64 KiB (mirror and write protect: S-NG-SYS)        consensus
//! ```
//!
//! ## Hard DIP switches (`300001`, bit n = switch n+1, 0 = on)
//!
//! ```text
//! Bit  MAME                 Geolith comment        FBNeo                    wiki                   Class (D8)
//! 0    setting mode         settings mode          setting mode             settings menu at boot  boot
//! 1    cabinet: normal/VS   1 or 2 chutes          coin chutes (1/2, 2/4)   coin chute count       boot
//!      (kizuna4p: players)  (4-player option)
//! 2    joystick / mahjong   normal / mahjong       mahjong panel (fake DIP) mahjong controller     boot
//! 3-4  link cabinet number  comm. ID               communication (bits 3-5) link cabinet number    boot
//! 5    link enable          multiplayer enable     (part of the above)      link enable            boot
//! 6    free play            free play              free play                free play              live
//! 7    freeze               stop mode              stop mode                freeze (software)      live
//! ```
//!
//! The bit positions agree in all four sources; the meanings belong to the
//! BIOS and differ in naming only, except `FBNeo`, which reads bits 3..5 as
//! one 3-bit link setting (U-2450). \[1]\[7]\[8]\[9]\[11]
//!
//! # Behaviour and quirks
//!
//! 1. **DIPs are live levels.** The board reads the switches through a buffer
//!    on every access to `300001`; nothing latches them at reset (all three
//!    references read the current value on every access, consensus). The core
//!    models one 8-bit level input with timestamped changes. \[1]\[6]\[8]
//! 2. **DIP classes (plan D8).** The class is a contract for the frontend and
//!    for movies, not a hardware property: **live** switches may change at any
//!    input instant; **boot** switches are boot inputs, and changing one
//!    means a new boot (the frontend applies it with a reset). Adopted: freeze
//!    (bit 7) and free play (bit 6) live, all others boot. Evidence: the wiki
//!    describes the settings switch as a boot-time check and freeze as a
//!    software pause the BIOS performs while a game runs; the cabinet, chute,
//!    controller and link switches describe wiring that does not change in
//!    service. Which switches the BIOS actually samples after boot is an
//!    oracle task. [U-2450] \[11]
//! 3. **Freeze is software.** No reference stops the hardware: MAME, Geolith
//!    and `FBNeo` expose bit 7 as a plain input, and the wiki says the system
//!    ROM pauses the game (consensus). A frozen MVS is therefore a running
//!    machine whose BIOS loops; its time keeps advancing (RTC, watchdog
//!    kicks by the BIOS). \[1]\[7]\[8]\[11]
//! 4. **Coins, service and test are levels.** Coin 1–4 and service are
//!    active-low bits of `320001`, test is bit 7 of `300081` (consensus). Coin 3
//!    and 4 exist only on MVS-edge boards; on JAMMA boards they read 1 (MAME
//!    connects them only on its multi-slot input port; Geolith forces them to
//!    1 on MVS). The BIOS detects a coin by comparing successive samples of
//!    `320001` (the wiki's backup RAM map keeps the old and new values), so a
//!    coin is a pulse that must span at least one BIOS sample. Contract: the
//!    core sees only levels; the frontend's coin action holds the line active
//!    for two fields (adopted; no reference gives a width). [U-2451]
//!    \[1]\[6]\[7]\[11]
//! 5. **Coin counters and lockouts.** The address alone selects the action;
//!    the data byte is ignored (MAME uses address bits only). Address bit 7
//!    (`3800Ex` against `38006x`) is the level written, address bit 2 picks
//!    lockout over counter and address bit 1 picks chute 2 over chute 1
//!    (MAME's decode; Geolith's register names give the same assignment).
//!    `FBNeo`'s comments swap counters and lockouts, with no effect in
//!    `FBNeo`. Adopted: MAME and Geolith (S-NG-SYS records the same). A
//!    counter coil is on while its level is 1; a mechanical counter advances
//!    once per off→on pulse. A lockout at 1 blocks that chute. \[1]\[6]\[8]
//! 6. **Lockouts at reset.** MAME engages both lockouts on every reset, so
//!    coins are refused until the BIOS releases them; Geolith and `FBNeo` do
//!    not model lockouts. Adopted: MAME. Boards without lockouts (MV-1A and
//!    later) ignore the lockout writes. Counters and lockouts are outputs:
//!    they never feed back into the machine. The input layer may drop a coin
//!    action while its chute is locked out (MAME offers this as a framework
//!    option); that policy runs before timestamping, never inside `top-core`.
//!    Which coin bits lockout 2 covers on four-coin boards is not known.
//!    [U-2451] \[1]
//! 7. **Backup RAM.** 64 KiB of battery-backed RAM at `D00000` (mirror and
//!    the Q6 write protect: S-NG-SYS). Byte and word accesses act on the
//!    addressed lanes only (MAME merges by lane mask; Geolith stores bytes).
//!    A cabinet's first power-on finds it all zeros (MAME's default fill,
//!    Geolith's reset fill, consensus); the BIOS then initialises it.
//!    Contract (plans D8, D9): the initial image is a boot input; one image
//!    per cabinet instance; the image belongs to the BIOS that wrote it
//!    (quirk 8). \[1]\[4]\[6]
//! 8. **Backup RAM layout (BIOS-defined, informational).** The layout below
//!    is written by the BIOS, not by the hardware; the core never interprets
//!    it. Debugger views (soft DIPs, bookkeeping) and the D9 migration policy
//!    use it. Source: the neogeodev wiki, `single-source`; offsets from
//!    `D00000`. [U-2452] \[11]
//!
//!    ```text
//!    0010-001F  signature; if absent the BIOS tests and reinitialises the RAM
//!    0020-0025  coin edge detection (previous and current status A) and an internal coin count
//!    0034-0035  credit counts, players 1 and 2 (BCD)
//!    003A-0046  cabinet settings: coins and credits per player, free-game and
//!               start-compulsion settings, demo sound
//!    0104-0107  current date (YY MM DD weekday)
//!    0108       selected slot; 0109 marquee state
//!    0124-0143  per slot, 4 bytes: the game's NGH number and its block number
//!    0144-0163  per slot, 4 bytes: bookkeeping start date
//!    0220-029F  soft DIP settings, 16 bytes per slot
//!    02A0-031F  game names, 16 bytes per block
//!    0320-831F  eight 4 KiB game save blocks
//!    8320-A49F  bookkeeping: daily, monthly and total play and coin records
//!    A4A0-FFFF  not documented
//!    ```
//!
//!    A game asks the BIOS for its save block through the cartridge's program
//!    header (block pointer at `00010E`, size word at `000112`; S-NG-CART owns
//!    the header). Watchdog-protected games write a flag into this RAM when
//!    no watchdog reset arrives (`FBNeo` names `D00100` as the usual place;
//!    S-NG-SYS quirk 14). \[8]\[11]
//! 9. **BIOS change.** A different BIOS may not recognise another BIOS's
//!    signature or layout and then reinitialises the RAM (wiki: the BIOS
//!    reinitialises when its signature is missing). Contract for D9: the
//!    stored image records the identity of the BIOS that last ran on it; a
//!    BIOS change offers a fresh image or keeps the old one at the user's
//!    choice, and never edits the bytes. [U-2452] \[4]\[11]
//! 10. **Controller select (`380001`).** One write sets three select lines
//!     for each 15-pin port (bits 2..0 port 1, bits 5..3 port 2) and, on MV-1B
//!     and MV-1C, six lines for the 8-pin header (MAME sends bits 5..0 to its
//!     edge device and notes that only those two boards have the output;
//!     Geolith and `FBNeo` hand the whole byte to their input layers). The
//!     lines hold their value until the next write. MAME decodes the
//!     register at `380001` within the `38xxxx` output block (S-NG-SYS output
//!     table). Power-on value: zero in MAME's peripherals and `FBNeo`; not
//!     known on hardware. [U-2463] \[1]\[3]\[6]\[8]
//! 11. **Standard controls.** The edge connector carries, per player, up, down,
//!     left, right, A, B, C and D on bits 0..7 of the player byte, active low,
//!     and start on status B (consensus: MAME's joystick device, Geolith's
//!     bindings, `FBNeo`). Geolith suppresses opposite directions in its input
//!     layer; that is a frontend policy, not hardware, and not part of this
//!     contract. \[2]\[7]\[8]
//! 12. **Start and select.** On MAME's one-slot boards the start bits come from
//!     the edge (combined by AND with the 15-pin ports) and the select bits only
//!     from the 15-pin ports; on its multi-slot boards bits 1 and 3 are the
//!     next/previous-game buttons ([`super::slots`]). \[1]\[2]
//! 13. **Read-back.** `300000` returns the edge P1 byte combined by AND with the byte the
//!     device on 15-pin port 1 drives for the current select lines; `340000`
//!     the same for player 2 (MAME). An empty port drives all ones.
//!     `FBNeo` instead picks one source by the select value (quirks 16, 17, 19).
//!     Adopted: MAME. \[1]\[2]\[8]
//! 14. **Peripheral rows.** The exact rows below are the contract for
//!     I-NG-PAD2; each names its board, BIOS, select decode and read-back.
//! 15. **AES.** The AES uses the same select register for its two controller
//!     ports (MAME decodes its I/O block with a narrower mask and notes that
//!     the AES may decode more loosely). AES peripherals are outside this
//!     spec; MAME's home mahjong controller additionally reads its select key
//!     as pressed while row 2 is selected, which the AES BIOS uses to identify
//!     it. \[1]\[2]
//!
//! ## Peripheral rows
//!
//! 16. **Mahjong panel (arcade).** Plugs into 15-pin port 1 of a board with
//!     mahjong ports; DIP 3 on tells the BIOS to use it. Key matrix, active
//!     low:
//!
//!     ```text
//!     select bit   bits 0..6 of 300000 (even)                 bit 7
//!     bit 0        A B C D E F G                               1
//!     bit 1        H I J K L M N                               1
//!     bit 2        PON CHI KAN RON REACH (bits 0..4), 1 1      1
//!     ```
//!
//!     MAME combines every selected row by AND, so several select bits read several rows
//!     at once and no select bit reads all ones; start is status B bit 0
//!     and the arcade panel has no select key. `FBNeo` reads a row only for
//!     the one-hot values 1, 2 and 4 and the joystick for any other value.
//!     Geolith has no panel. Adopted: MAME. MAME notes that only the Japanese
//!     BIOS supports the panel in its service menu and runs its mahjong
//!     titles on that BIOS with no joystick panel fitted. Titles using the
//!     panel include Mahjong Kyo Retsuden and Bakatonosama Mahjong Manyuuki
//!     (Geolith's list). [U-2463] \[1]\[2]\[6]\[8]
//! 17. **Irritating Maze (trackball).** A single-slot MV-1B cabinet with a
//!     trackball on the 8-pin header and its own BIOS (MAME: Asia MV-1B,
//!     SHA-1 `de369cb4a7df147b55168fa7aaf0b98c753b735e`; a Japanese image MAME
//!     calls a probable hack, SHA-1 `f4aa64bfe0b93e5df07b4fe2e0f638d91c7f2e71`;
//!     the Universe BIOS 2.2 and later allows joystick play as a cheat).
//!     `FBNeo` lists the same two images and forces one of them; Geolith
//!     loads an extra BIOS image for this title. Read-back, consensus of MAME
//!     and Geolith: `300000` returns the trackball X position when select bit
//!     0 is 0 and Y when it is 1; `340000` returns the buttons, bit 4 P1 A,
//!     bit 5 P1 B, bit 6 P2 A, bit 7 P2 B, active low; start is status B
//!     bit 0 only. `FBNeo` reads X only for select value 0, Y for 1 and the
//!     joystick otherwise. The positions are free-running 8-bit counters
//!     that wrap; the direction of each axis differs between the references.
//!     Outputs (MAME only): a 16-bit serial register on the header lines; a
//!     rising edge of select bit 2 shifts in select bit 1, and a rising edge
//!     of select bit 3 while bit 1 is set copies the 16 bits to the cabinet
//!     outputs (`FBNeo`'s comment says the game drives the air jets this
//!     way). Adopted: MAME. [U-2462] \[1]\[2]\[6]\[7]\[8]\[9]
//! 18. **Kizuna Encounter four-player (`kizuna4p`).** The NEO-FTC1B board is
//!     a JAMMA splitter with input multiplexing, video buffering and audio
//!     amplification; it plugs into the 8-pin header of an MV-1B or MV-1C and
//!     runs the ordinary Kizuna Encounter cartridge. MAME says only two BIOS
//!     images work with it: the MV-1C Asia mask ROM (SHA-1
//!     `cdf1f49e3ff2bac528c21ed28449cf35b7957dc1`) and the Japan J3 image
//!     (SHA-1 `e92910e20092577a4523a6b39d578a71d4de7085`). DIP 2 on selects
//!     four players (MAME's port for this set; Geolith's four-player option
//!     clears the same bit). Select bit 0 chooses which pair the two edge
//!     player bytes carry: MAME and `FBNeo` give players 1 and 2 for 0 and
//!     players 3 and 4 for 1; Geolith pairs players 1 and 2 on the P1 byte
//!     and 3 and 4 on the P2 byte. With select bit 2 set, the board forces
//!     button A (bit 4) pressed while bit 0 is 0 and button B (bit 5) while
//!     bit 0 is 1, on both bytes: the BIOS's presence test (consensus of all
//!     three). Status B bits 0 and 2 carry the starts of the selected pair;
//!     select bits read 1. It does not work with mahjong panels (MAME).
//!     Adopted: MAME. [U-2461] \[1]\[2]\[6]\[7]\[8]
//! 19. **Pop 'n Bounce (dial).** A single-slot cabinet with one dial per
//!     player on the edge. MAME: each player byte returns that player's
//!     8-bit dial counter while select bit 0 is 0 and the joystick while it
//!     is 1, and wires button 1 to bits 4 and 7 of the joystick byte (its
//!     comment says the game reads bit 7 in paddle mode). `FBNeo`: the P1
//!     byte returns the dial for select value 0 (bits 2..0) and the joystick
//!     otherwise, the P2 byte the same for bits 5..3. Geolith has no dial.
//!     Adopted: MAME. [U-2464] \[1]\[2]\[8]
//! 20. **V-Liner and Jockey Grand Prix (input profiles named by S-NG-PROT).**
//!     V-Liner has no edge controls or controller ports in MAME: a word read
//!     of `300000` returns the panel joystick (up, down, left, right on bits
//!     8..11) and four buttons (bits 12..15) in the high byte and the DIP
//!     byte in the low byte; the coin and service bits of `320001` are unused
//!     (the coins come through the cartridge's operator panel, S-NG-PROT
//!     quirk 51); status B bits 1 and 3 are read by the game with an unknown
//!     meaning. Geolith matches that profile (no coins or service on
//!     `320001`, panel on the P1 byte). For Jockey Grand Prix MAME notes that
//!     the game freezes while status B bit 0 or bit 2 reads active, and
//!     leaves both inactive. Adopted: MAME; the unknown bits read inactive
//!     (1). \[1]\[7]\[10]
//!
//! # Link cable (multi-play)
//!
//! Research for issue #974 (plan M-NG, "later" items), written 2026-12-17 and
//! amended by issue #1064 (R-NG-LINK) on 2026-12-18. The finding of #974 is that
//! linked-cabinet play **exists**, on three titles and nothing else. Existence,
//! the game list and the DIP switches are `consensus` (MAME and Geolith name the
//! same three games; MAME, Geolith, `FBNeo` and the wiki name the same DIP
//! switches; `FBNeo` itself covers Riding Hero only; none of them measured
//! hardware). Issue #1064 ran the three games under the MAME oracle with link
//! play enabled and recorded every 68000 access to the two-byte window; quirks
//! 23 to 28 carry what those runs show. The label for that evidence is
//! `single-source (game trace)`: it says what the *game code* does at the window
//! (read from the executed routines and counted in the traces, reference 15), it
//! is one oracle run set, and it says nothing about what the cartridge's
//! microcontroller or the cable do. For Riding Hero and League Bowling, public
//! documentation of the part that neither issue had cited fills that gap since
//! #1065: the wiki pages and the annotated listing of reference 16. The protocol
//! is specified in [`crate::comm`]. For Thrash Rally it is still `unknown`.
//!
//! 21. **Games.** Three cartridges support a "Multi-Play" mode: Riding Hero (NGH
//!     006), League Bowling (NGH 019) and Thrash Rally (NGH 038; MAME's driver
//!     titles carry the same numbers). Each ships on a PROG board with a communications
//!     microcontroller: PROG-HERO (Riding Hero, League Bowling) and PROG42G-COM
//!     (Thrash Rally), in both MVS and AES variants. MAME names the controller
//!     part NEO-COMA, a Hitachi HD6301V1, and lists these three games as the ones
//!     that support the mode. Geolith picks the same three NGH numbers for its
//!     "linkable" board. MAME's second Riding Hero set (an unverified program
//!     image) carries the same MCU entry. Consensus on the list. \[1]\[12]\[13]
//! 22. **Link belongs to the cartridge.** MAME's description says the *carts* are
//!     connected to each other by the cable; the console has no link logic of its
//!     own beyond three DIP switches (quirk 23). The MCU is reached from the
//!     68000 through a two-byte window in the cartridge address space (quirk 25)
//!     and from the cable through its own pins. Consequence: link support is a
//!     property of the cartridge board profile, not of the MVS board or of the AES
//!     console, and MAME says the AES, which has no DIPs, always tries to talk to
//!     the MCU. `single-source (MAME comment)`. \[12]
//! 23. **Cabinet switches (MVS).** Switch 6 enables link play (bit 5 of `300001`,
//!     0 = on) and switches 4 and 5 hold the cabinet number (bits 3 and 4);
//!     MAME's multi-play note lists the four settings. Up to four MVS cabinets
//!     (one number each) or two AES consoles can be chained. MAME's own text and
//!     its input-port definition disagreed on which setting is cabinet 2 and which
//!     is cabinet 3. **Measured (U-2426):** Riding Hero reads `300001`, inverts
//!     it and sends the two bits shifted down as a 2-bit cabinet identifier, so
//!     the identifier is 1 for "switch 4 on, switch 5 off" (bits 4,3 = 1,0) and
//!     2 for "switch 4 off, switch 5 on" (bits = 0,1); both off (bits 11) is 0 and
//!     both on (bits 00) is 3. All four settings were run. League Bowling's
//!     start-up routine computes the same identifier from its own copy of the
//!     DIP byte (read from the routine, flow not reached). Numbering the cabinets
//!     from 1 (cabinet = identifier + 1), this is MAME's input-port order, so the
//!     port is right and the prose note in MAME's multi-play text has cabinets 2
//!     and 3 swapped. That numbering is the user-facing convention: the games
//!     never printed a cabinet number in any run (there was no partner), and the
//!     wire value is the 0 to 3 identifier. Thrash Rally's handshake routine
//!     reads no DIP switch, so its identifier path was not traced.
//!     `single-source (game trace)` for the identifier; the numbering
//!     (identifier plus one) is an assumption that agrees with MAME's port.
//!     [U-2426] \[1]\[12]\[14]\[15]
//! 24. **Cable.** A "communicator cable": an ordinary stereo headphone lead with
//!     a plug at each end, daisy-chained between the cartridges. MAME also says
//!     it was reported that an MVS and an AES can be linked together. What the
//!     tip, ring and sleeve carry (a serial pair plus ground is the obvious
//!     guess, not evidence), the signalling levels, speed, framing and whether
//!     the chain is a bus or point-to-point are not documented in any reference
//!     read, and **no 68000-side trace can show them**: the cable ends at the
//!     cartridge's MCU and the 68000 only sees the two window bytes. What the
//!     traces do show is the shape of the 68000's view (quirk 25): a strictly
//!     request and response exchange, one byte per transaction, in which the
//!     partner's data arrives as the result of sending your own, so the cable
//!     itself may be full duplex with the MCU doing the framing; that is an
//!     inference from the 68000 side, not an observation.
//!     `single-source (MAME comment, reported)`. **Amended for #1065:** the wiki
//!     answers it. The lead carries one RS-485 pair, so all cartridges share a
//!     half-duplex bus at 62,500 baud, and the exchange that the 68000 sees is
//!     made by the MCU's buffers, not by the cable ([`crate::comm`] quirks 1, 4 and
//!     7). `single-source (wiki)`. [U-2427] \[12]\[15]\[16]
//! 25. **68000 window.** Two bytes in the program bank window: `200000` (the
//!     even byte of the word) and `200001` (the odd byte); a word read returns
//!     both. `FBNeo`'s comments named them a status byte and a result byte;
//!     Geolith repeats the same two bytes and names `FBNeo` as its basis, so the
//!     two are one source. The traces of #1064 confirm and complete the 68000
//!     side for all three games (`single-source (game trace)`):
//!     - *One transaction* (Riding Hero and League Bowling): read the status
//!       byte to remember its bit 3, write a command byte to `200001`, then read
//!       the status byte up to 4,097 times until its bit 3 differs from the
//!       remembered value; that change is the completion signal. Only then is
//!       `200001` read, and the value is the partner or MCU's answer to this
//!       command. If bit 3 never changes the transaction times out; the
//!       polling loop costs about one frame of 68000 time (an estimate from the
//!       loop's instruction timings, not a measurement). Riding Hero also keeps
//!       its own copy of the expected bit and re-reads the status byte once
//!       after every completed transaction, taking bits 1 and 2 of that read as
//!       flags (below). Both games write the command *before* waiting, so a
//!       write to `200001` with the link idle is normal and must be harmless.
//!     - *Thrash Rally* uses the same two bytes with a different primitive:
//!       it writes its command also to `300001`, and treats **any** change of
//!       the low nibble of the status byte (not only bit 3) as completion, with
//!       the same 4,097-read limit.
//!     - *Commands.* The commands seen are single bytes. Riding Hero: `20` (ask
//!       how many partners or what state; the answer's bits 2 to 7 non-zero
//!       means "there is something to negotiate", bits 0 and 1 are ignored),
//!       `70` (ask which cabinet identifiers are taken: the answer is read as a
//!       bitmask in which bit n is identifier n, and the game aborts the
//!       negotiation if its own bit is set), `10` plus the identifier
//!       (announce my identifier), a header `C0` plus a small number that varies
//!       from frame to frame, `B0` (sent last in every pass, purpose not
//!       traced), and `50` or `51` followed by `4D` and thirteen zero bytes (an
//!       identification probe whose last answer must be the complement of the
//!       one before it). Every frame, once link play is up, Riding Hero sends
//!       the header, then exchanges a 13-byte packet byte by byte (the answer to
//!       each byte is stored as the partner's byte), then sends the complement
//!       of its last byte; the packet is accepted only if status bits 1 and 2
//!       are both set at its end, and the first packet byte carries the
//!       countdown timer of the current screen. League Bowling sends a
//!       per-frame packet of the same shape: `20`, then `50` plus a slot number
//!       that cycles, `A5` as a marker, four data bytes, a fifth, and the
//!       complement of the fifth. Thrash Rally sends `D0` and wants an answer
//!       of `4F` ("O") and then, after a second completion, `4B` ("K"); on
//!       success it continues with a longer set-up sequence (`D1`, `FF`, `DB`,
//!       `00`, `E8`, `E1`, `E2`, `E3`, `DF`, `DC`, `06`, `D6`, `F8` plus
//!       thirteen zeros, and `D4` with `F1`, `F2` and `F3`), whose meanings were
//!       not traced. The three command sets are different; no command can be
//!       assumed to mean the same thing across games.
//!     - *What it is not.* No trace shows two real cartridges. What the MCU does
//!       with the Riding Hero and League Bowling commands, what it returns and
//!       what status bits 0 to 3 mean is in [`crate::comm`] (reference 16). The
//!       Thrash Rally set-up commands remain unknown. The bank window itself is
//!       S-NG-CART.
//!
//!     [U-2427] \[13]\[14]\[15]\[16]
//! 26. **Without a partner (the case that matters).** With no cable the games
//!     still talk to the window, and an unanswered window is expensive: the status
//!     byte reads the cartridge's bank ROM in MAME, its bit 3 never changes, and
//!     every transaction times out after 4,097 reads (about a frame) before the
//!     game carries on. Measured per game (`single-source (game trace)`;
//!     "answered" means the stub below, which toggles status bit 3 on every read
//!     and returns 0 from `200001`):
//!     - *Riding Hero, MVS, link switch off.* The game writes 17 null commands
//!       at start-up and never reads the window again: the BIOS-published
//!       system-type byte (`10FD82`, observed `80` on the MVS BIOS and `00` on
//!       the AES BIOS used) makes it test the link switch before waiting. This
//!       is the "runs normally with the switch off" case. *Link switch on,
//!       unanswered:* the game attempts its whole per-frame sequence (about 22
//!       transactions) and every transaction times out, about 4,090 reads each
//!       (the 4,097-read limit of quirk 25 counts the polls of one transaction;
//!       the average over a run includes the other reads, hence "about") so one
//!       pass takes some twenty frames: slow motion, as MAME reports.
//!       *AES, unanswered:* the same timeouts, and the identification probe.
//!       *Answered (either board):* the first query returns 0, so the game skips
//!       the negotiation and runs the per-frame packet at about 17 transactions
//!       per frame at full speed, through the title, the mode select and into
//!       the first mode. The packets fail the bits-1-and-2 check (the stub
//!       never sets them) and the game takes its link-error path each frame
//!       with no visible effect in the screens run. A non-zero answer (`80`) to
//!       the first query, as `FBNeo`'s comment suggests "gives us more", makes the
//!       game also send the identifier query (`70`) and its announcement on
//!       every pass.
//!     - *League Bowling.* Writes four null commands at start-up and, if the
//!       last of them times out, marks link play inactive in a RAM flag; while
//!       the flag is set every transaction returns at once (after the pre-read
//!       and the write) with no waiting, which is why the game is not slowed
//!       after the first miss. The flag was set in every run: unanswered, with
//!       the stub, and with each of the answers `00`, `01`, `55`, `80` and `FF`
//!       to the null commands, with the link switch on or off. The routine sets
//!       it from a second RAM byte that was already non-zero at that point; where
//!       that byte comes from was not traced. So no run made League Bowling
//!       start link play, and whether any answer does is **not** settled. The
//!       same two bytes are polled (bit 3 toggle, result in `200001`) as in
//!       Riding Hero.
//!     - *Thrash Rally.* The handshake `D0` is tried 11 times per call, and the
//!       game makes one call on the AES, eleven on the MVS with the link switch
//!       off and twenty-two with it on (counts from the runs; unanswered,
//!       answered with 0 or answered with `80` alike). A timeout costs about
//!       0.9 frames, so unanswered it lasts about 10 frames on the AES, 100 on
//!       the MVS with the switch off and 210 with it on; with the stub it
//!       takes about a dozen frames at most. Then the game stops using the window
//!       and carries on. Only the pair `4F`, `4B` is accepted ("OK"); with it the
//!       game moves on to the longer set-up sequence of quirk 25. It polls the
//!       same two bytes as Riding Hero, with the nibble rule of quirk 25.
//!
//!     Adopted contract for the no-partner cabinet, unchanged: the stub
//!     (`FBNeo`: every read of `200000` flips bit 3 of a one-byte value and
//!     returns it, starting at 0 so the first read returns `08`; every read of
//!     `200001` returns 0; writes ignored), `single-source (FBNeo)`, now also
//!     shown sufficient for all three games to run at full speed with a
//!     delay of at most a dozen frames at start-up; the covering test stays
//!     tagged. It is a contract choice, not a measurement of the real MCU,
//!     which might answer the Thrash Rally handshake with "OK" even with
//!     nothing on the cable (unknown). Geolith's start value for the
//!     flipped bit is not established and is not needed: either start works,
//!     because the games compare against the previous read. [U-2428]
//!     \[1]\[12]\[13]\[14]\[15]
//! 27. **MCU firmware.** MAME carries an 8 KiB HD6301V1 image for Riding Hero,
//!     taken from a *prototype with external ROM*, "not 100% confirmed" to match
//!     a final board or the other two games; for League Bowling and Thrash Rally
//!     it lists a 4 KiB image as not dumped, and its multi-play note says the
//!     part has a 4 KiB internal ROM that has not been dumped. MAME declares the
//!     region but wires no CPU to it and flags all three games (and the second
//!     Riding Hero set) with its missing-LAN-support machine flag. No reference
//!     implements the MCU. The firmware is third-party data; it may only be
//!     loaded from the user's own files at run time, never committed. The #1064
//!     traces add one fact: the three games drive three different command sets
//!     at the window (quirk 25), so one MCU image does not serve all three
//!     unless the firmware is a general byte-exchange engine whose commands the
//!     games define, or the images differ per game; the traces cannot tell
//!     which. **Amended for #1065:** the images differ. A description of the
//!     boards says that Riding Hero and League Bowling carry one production part
//!     (K78) and Thrash Rally another (M58), neither of them dumped
//!     (`single-source`, not verified here). A public annotated listing of the
//!     prototype image explains the commands that the first two games use.
//!     [`crate::comm`] is written from that behaviour and runs no image.
//!     [U-2429] \[12]\[15]\[16]
//! 28. **Scope for the core.** Level 1, a single cabinet: the stub of quirk 26
//!     on the three cartridges, selected by the cartridge profile (the NGH number
//!     in the program header, or the catalogue row), always installed on both
//!     boards. This revises #974's "enabled on the MVS by the link-enable DIP":
//!     only Riding Hero gates its waiting on the switch (it never reads the
//!     window with the switch off), while Thrash Rally runs its handshake and
//!     League Bowling its start-up writes with the switch off too, and without
//!     an answer the former loses about 100 frames to timeouts. Installing the
//!     stub whatever the switch says costs Riding Hero nothing. Level 2, two or more
//!     cabinets: needs the protocol (quirks 24 and 25) and either an MCU model fed
//!     from a user-supplied dump or a protocol re-derived from the games'
//!     behaviour. The traces give the 68000-side shape for Riding Hero and League
//!     Bowling (byte exchange, per-frame packet, toggle bit, identifier
//!     negotiation) and the Thrash Rally handshake, but no partner-side values
//!     and no Thrash Rally set-up semantics, so a protocol re-derived from them
//!     would still be a guess for those parts; hardware or an MCU image is
//!     needed for the rest. A level-2 core would be a composed pair or group of
//!     Neo Geo machines on one scheduler, like the Game Gear pair, so that a
//!     link is deterministic and movies and savestates cover it. Wire-level
//!     netplay is outside this spec. **Amended for #1065:** level 2 exists for
//!     Riding Hero and League Bowling. Two to four machines of one kind, each
//!     with [`crate::comm`] in place of the stub, run on the bench of ADR-0040.
//!     Thrash Rally keeps the stub and cannot be cabled (U-2429). A cable
//!     between an MVS and an AES is not supported: the bench joins machines of
//!     one clock rate only. \[12]\[13]\[14]\[15]\[16]
//!
//! # Known unknowns
//!
//! - [U-2426] — Link cabinet-number encoding (MVS DIP switches 4 and 5); the
//!   encoding is settled by the #1064 traces, the printed cabinet number is not
//! - [U-2427] — Link cable protocol and the 68000 window; known for Riding Hero
//!   and League Bowling except exact timing, open for Thrash Rally
//! - [U-2428] — Link games without a partner; the no-partner stub is shown
//!   sufficient, the real MCU's answer is open
//! - [U-2429] — Link MCU firmware identity and availability; neither production
//!   part is dumped
//! - [U-2450] — Hard DIP classes and BIOS sampling
//! - [U-2451] — Coin pulse width, counters and lockouts
//! - [U-2452] — Backup RAM layout and BIOS migration
//! - [U-2461] — NEO-FTC1B four-player splitter
//! - [U-2462] — Irritating Maze trackball and outputs
//! - [U-2463] — Controller select and the mahjong key scan
//! - [U-2464] — Pop 'n Bounce dial
//!
//! # References
//!
//! Pinned revisions are those in `docs/process/CLEAN-ROOM.md` (Neo Geo AES /
//! MVS cartridge row). Citations name behaviour; nothing is copied. Hashes
//! are SHA-1 values from MAME's set definitions; no image is committed.
//!
//! 1. MAME `src/mame/snk/neogeo.cpp` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp`:
//!    board tables 63–87 and 150–170, edge pinout 457–493, watchdog
//!    protection note 497–515, mahjong notes 524–541, edge and port reads
//!    899–927, controller select 929–946, RTC and coin outputs 948–974, backup
//!    RAM 1043–1054, port and card mapping at start 1574–1606, lockouts at
//!    reset 1673–1680, input ports 1813–1885, backup RAM fill 1999, board
//!    machines 2019–2108, `kizuna4p` 2461–2469, `irrmaze` 2483–2493, mahjong
//!    machine 2759–2773, `popbounc` 2805–2813, mahjong and `kizuna4p` ports
//!    2990–3006, V-Liner and Jockey GP ports 3008–3056 and V-Liner port
//!    installation 1529–1536, `kizuna4p` BIOS list 7315–7327, `irrmaze` BIOS
//!    list 8025–8041.
//! 2. MAME `src/devices/bus/neogeo_ctrl/` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/devices/bus/neogeo_ctrl`:
//!    `ctrl.cpp:191-221` (which device fits which connector), `joystick.cpp:30-42,129-151`,
//!    `mahjong.cpp:21-61,122-161`, `irrmaze.cpp:20-37,87-126`,
//!    `kizuna4p.cpp:7-13,27-77,122-153`, `dial.cpp:19-48,96-126`.
//! 3. S-NG-SYS, [`super::board`]: map, status inputs, output table, latch
//!    (Q6), quirks 9 and 14, U-2408.
//! 4. M-NG plan r2, decisions D8 and D9 and the I-NG-MVS1 and I-NG-PAD2 cuts:
//!    <https://plans.paulo.dev/p/m-ng-neo-geo-aes-mvs-b5b38b21>.
//! 5. `docs/process/CLEAN-ROOM.md`, "Existing emulators are the baseline".
//! 6. Geolith `src/geo_m68k.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c`:
//!    register reads with bit comments 808–868, output writes 1007–1043,
//!    backup RAM accesses 901–902, 972–973, 1147–1149, 1247–1249.
//!    `src/geo.c:516` (backup RAM fill). `src/geo_neo.c:153-161` (mahjong
//!    titles).
//! 7. Geolith `libretro/libretro.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c`:
//!    status A 306–323, status B and the splitter 329–393, test 397–406, DIPs
//!    409–420, splitter bytes 517–550, trackball 553–597, coin 3/4 995–1002,
//!    V-Liner profile 325–327, 385–395, 423–475, trackball BIOS 1302–1313,
//!    input routing 1336–1366.
//! 8. `FBNeo` `src/burn/drv/neogeo/neo_run.cpp` — `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp`:
//!    watchdog protection note 42–55, multiplexed port table 160–178,
//!    trackball BIOS 470–487, splitter 1971–1986, port reads 1988–2046,
//!    output writes 2121–2213, port routing 4251–4276, analog counters
//!    4769–4799.
//! 9. `FBNeo` `src/burn/drv/neogeo/d_neogeo.cpp` — `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/d_neogeo.cpp:807-841,1798-1799`
//!    (DIP list, trackball BIOS entries).
//! 10. S-NG-CART, `crates/top-cart/src/neogeo/mod.rs` (program header owner) and
//!     S-NG-PROT, `crates/top-cart/src/neogeo/protection.rs` quirks 51–52.
//! 11. neogeodev wiki, pages "Backup RAM" (revision of 2026-09-27), "Software
//!     DIPs" (2026-05-10), "Hardware DIPs" (2019-09-02) and "Memory mapped
//!     registers" (2026-08-12), <https://wiki.neogeodev.org/> — community
//!     documentation, `single-source`; read 2026-12-17 through a fetch summary.
//! 12. MAME link notes, for quirks 21 to 28 (issue #974) —
//!     `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp`:
//!     NEO-COMA in the chip list 205, board names 243–251 and 300–308, the AES
//!     driver note 544–548, the DIP port 1818–1831, the multi-play note and its
//!     cabinet table 2928–2948, the MCU regions of `ridhero` 3288–3295,
//!     `ridheroh` 3317–3324, `lbowling` 3818–3823 and `trally` 4481–4488, and the
//!     machine flags 11911–11912, 11927 and 12084. The wiki's "Hardware DIPs"
//!     page (reference 11) names the same three switches.
//! 13. Geolith — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43`:
//!     `src/geo_m68k.c:218-249` (linkable board and its two window handlers),
//!     `src/geo_m68k.c:816-817` (DIP comment), `src/geo_m68k.c:1383-1386` (board
//!     selection), `src/geo_m68k.h:35`, `src/geo_neo.c:142-147` (the three NGH
//!     numbers).
//! 14. `FBNeo` — `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/d_neogeo.cpp`:
//!     the link stub and its comments 2761–2819, its installation for
//!     `ridhero` and `ridheroh` 2829–2845 and 2877–2885; `lbowling` (3442–3452) and
//!     `trally` (11902–11912) use the plain initialiser.
//! 15. Game traces for quirks 23 to 28 (issue #1064, 2026-12-18): the three
//!     link games run under MAME 0.289 (the oracle build qualified by
//!     I-NG-ORACLE0, binary SHA-256
//!     `ee1c59bafc5e5441e99fa4c58108a3e18048e60672f34de865c8a5a976094dba`) on the MVS with the euro
//!     BIOS set and on the AES with the asia BIOS set, with a Lua script that
//!     taps every 68000 access to `200000`/`200001` (program counter, frame,
//!     caller) and, per run, answers the window with none, the no-partner
//!     stub, the stub with result `80`, or a scripted answer keyed on the last
//!     command. Program sets by SHA-1 of the ZIP: Riding Hero
//!     `46e5583b21c278595f00afb15729eb3665483041`, League Bowling
//!     `046b88030fc8f9da4a4d677b105ba87fefae4608`, Thrash Rally
//!     `c567f66b05918a178a22983792f1abf67f40c1e6`; BIOS sets `neogeo.zip`
//!     `deb62b0074b8cae4f162c257662136733cfc76ad`, `aes.zip`
//!     `23c66caa80b93199914fae246a5ea6e84db1be29`. The routines that touch the
//!     window were disassembled for this research; their behaviour is described
//!     above and no listing, address of game code or byte of a game is quoted.
//!     The traces and listings are in the private corpus and are listed by
//!     SHA-256 in the pull request for #1064. `single-source (game trace)`.
//! 16. The communications MCU, for quirks 24, 25, 27 and 28 (issue #1065), read
//!     2026-12-30: neogeodev wiki pages `HD6301V1` (revision of 2019-03-02) and
//!     `Multiplayer`, <https://wiki.neogeodev.org/>; the annotated listing of the
//!     prototype program, `ref: neogeodev/COM-HD6301@716d3e7969327f8aeae61c955a550a8ba31f9cf4:RHCOM.ASM`;
//!     and the description of MAME pull request 16497 (closed without a merge),
//!     for the two production parts. The code of that pull request was not read.
//!
//! Provenance. Written 2026-12-17 by a research agent that read the references
//! above only as evidence. No reference-source file was copied. Scratch clones
//! were fetched at the pinned revisions and removed afterwards. No hardware
//! was measured; `hw-measured` appears nowhere. The link section (issue #974)
//! was added the same day by a research agent that read the three emulator
//! sources above; it has no vendor source, hardware trace or MCU image, and
//! that agent may also implement the link.
//!
//! Amended 2026-12-18 for issue #1064 by a research agent that ran the three
//! link games under the MAME oracle and read the game routines that touch the
//! window (reference 15). It read no vendor source and no MCU image, measured no
//! hardware, and did not read emulator source again for this amendment. The
//! link devices (I-NG-LINK1 #1063, I-NG-LINK2 #1065) are separate work that
//! any agent may take, this one included. The ROM and BIOS ZIPs were
//! fetched to a scratch directory and deleted after the traces were captured.
//!
//! Amended 2026-12-30 for issue #1065 by the agent that implemented the link. It
//! read reference 16 and wrote [`crate::comm`] from it. It ran no game, used no
//! MCU image and measured no hardware.

/// 68000 byte address of the hard DIP byte (odd byte). Consensus \[1]\[6]\[8].
pub const DIP_PORT: u32 = 0x30_0001;
/// DIP bit: setting mode (switch 1). Consensus \[1]\[7]\[9]\[11].
pub const DIP_SETTING_MODE: u8 = 0x01;
/// DIP bit: cabinet or chute count (switch 2). Consensus on position \[1]\[7]\[9].
pub const DIP_CABINET: u8 = 0x02;
/// DIP bit: mahjong panel (switch 3). Consensus \[1]\[6]\[11].
pub const DIP_MAHJONG: u8 = 0x04;
/// DIP bits: link cabinet number (switches 4 and 5). MAME, Geolith, wiki \[1]\[6]\[11].
pub const DIP_LINK_ID: u8 = 0x18;
/// DIP bit: link enable (switch 6). MAME, Geolith, wiki \[1]\[6]\[11].
pub const DIP_LINK_ENABLE: u8 = 0x20;
/// DIP bit: free play (switch 7). Consensus \[1]\[6]\[9].
pub const DIP_FREE_PLAY: u8 = 0x40;
/// DIP bit: freeze (switch 8). Consensus \[1]\[6]\[9].
pub const DIP_FREEZE: u8 = 0x80;
/// DIP bits whose changes are live inputs (plan D8 class); the rest are boot
/// inputs. Adopted contract, U-2450.
pub const DIP_LIVE_MASK: u8 = DIP_FREE_PLAY | DIP_FREEZE;

/// 68000 byte address of the link status byte on the three linkable cartridges
/// (program bank window). `single-source (FBNeo)`; Geolith repeats it \[13]\[14].
pub const LINK_STATUS_PORT: u32 = 0x20_0000;
/// 68000 byte address of the link result and command byte. `single-source (FBNeo)`
/// \[13]\[14].
pub const LINK_DATA_PORT: u32 = 0x20_0001;
/// Bit of the link status byte the no-partner stub flips on every read.
/// `single-source (FBNeo)`; contract choice, not a measurement (quirk 26) \[14].
pub const LINK_STATUS_FLIP_BIT: u8 = 0x08;

/// 68000 byte address of the test-button byte (odd byte). Consensus \[1]\[6]\[8].
pub const TEST_PORT: u32 = 0x30_0081;
/// Test button bit (0 = pressed). Consensus \[1]\[6]\[8].
pub const TEST_BUTTON: u8 = 0x80;

/// 68000 byte address of the coin and service byte (odd byte). Consensus \[1]\[6]\[8].
pub const COIN_PORT: u32 = 0x32_0001;
/// Coin 1 (0 = active). Consensus \[1]\[6].
pub const COIN_1: u8 = 0x01;
/// Coin 2 (0 = active). Consensus \[1]\[6].
pub const COIN_2: u8 = 0x02;
/// Service button (0 = pressed). Consensus \[1]\[6].
pub const SERVICE_BUTTON: u8 = 0x04;
/// Coin 3, MVS-edge boards only (0 = active). MAME, Geolith \[1]\[6].
pub const COIN_3: u8 = 0x08;
/// Coin 4, MVS-edge boards only (0 = active). MAME, Geolith \[1]\[6].
pub const COIN_4: u8 = 0x10;
/// Fields a frontend coin action holds the line active. Adopted contract, U-2451.
pub const COIN_PULSE_FIELDS: u32 = 2;

/// Coin counter 1 written off (the `3800Ex` twin writes on). MAME, Geolith \[1]\[6].
pub const COIN_COUNTER_1_OFF: u32 = 0x38_0061;
/// Coin counter 2 written off. MAME, Geolith \[1]\[6].
pub const COIN_COUNTER_2_OFF: u32 = 0x38_0063;
/// Coin lockout 1 written off. MAME, Geolith \[1]\[6].
pub const COIN_LOCKOUT_1_OFF: u32 = 0x38_0065;
/// Coin lockout 2 written off. MAME, Geolith \[1]\[6].
pub const COIN_LOCKOUT_2_OFF: u32 = 0x38_0067;
/// Address bit that turns an "off" write into an "on" write. MAME \[1].
pub const COIN_OUTPUT_ON_BIT: u32 = 0x80;

/// 68000 byte address of the controller-select register (odd byte). Consensus \[1]\[6]\[8].
pub const CONTROLLER_SELECT_PORT: u32 = 0x38_0001;
/// Select lines of 15-pin port 1. MAME \[1].
pub const SELECT_PORT_1_MASK: u8 = 0x07;
/// Select lines of 15-pin port 2 (shifted by three). MAME \[1].
pub const SELECT_PORT_2_MASK: u8 = 0x38;
/// Select lines that reach the 8-pin header (MV-1B, MV-1C). MAME \[1].
pub const SELECT_HEADER_MASK: u8 = 0x3F;

/// First address of the backup RAM. Consensus \[1]\[6].
pub const BACKUP_RAM_BASE: u32 = 0xD0_0000;
/// Size of one BIOS game save block in the backup RAM (informational). Wiki \[11].
pub const BACKUP_GAME_BLOCK_BYTES: usize = 0x1000;

const _: () = {
    assert!(
        DIP_SETTING_MODE
            | DIP_CABINET
            | DIP_MAHJONG
            | DIP_LINK_ID
            | DIP_LINK_ENABLE
            | DIP_FREE_PLAY
            | DIP_FREEZE
            == 0xFF
    );
    assert!(COIN_1 | COIN_2 | SERVICE_BUTTON | COIN_3 | COIN_4 == 0x1F);
    assert!(SELECT_PORT_1_MASK | SELECT_PORT_2_MASK == SELECT_HEADER_MASK);
    // The link status and data bytes are one 16-bit word of the bank window.
    assert!(LINK_DATA_PORT == LINK_STATUS_PORT + 1);
    assert!(LINK_STATUS_FLIP_BIT.is_power_of_two());
    assert!(DIP_LINK_ID & DIP_LINK_ENABLE == 0);
    // Address bit 2 picks lockouts over counters, bit 1 chute 2 over chute 1.
    assert!(COIN_LOCKOUT_1_OFF - COIN_COUNTER_1_OFF == 4);
    assert!(COIN_COUNTER_2_OFF - COIN_COUNTER_1_OFF == 2);
    assert!(COIN_LOCKOUT_2_OFF - COIN_LOCKOUT_1_OFF == 2);
    // Eight game blocks fit the 64 KiB RAM (the wiki's layout ends below it).
    assert!(8 * BACKUP_GAME_BLOCK_BYTES < super::board::BACKUP_RAM_BYTES);
};

/// What a board fits of the cabinet connectors (the table of the module
/// header). The stock BIOS needs none of this to boot, but coin 3 and 4 and
/// the lockouts exist only where the table says (quirks 4 and 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fit {
    /// The board has coin lockout outputs (MV-1, MV-1F, MV-1FZ and the MVS edge boards).
    pub lockouts: bool,
    /// Coins 3 and 4 are wired (the MVS edge boards).
    pub extra_coins: bool,
}

impl Fit {
    /// MVS-edge boards (MV-2B and later): four coins, two lockouts.
    pub const MVS_EDGE: Self = Self {
        lockouts: true,
        extra_coins: true,
    };
    /// JAMMA boards with lockouts (MV-1, MV-1F, MV-1FZ): two coins.
    pub const JAMMA: Self = Self {
        lockouts: true,
        extra_coins: false,
    };
    /// JAMMA boards without lockouts (MV-1A and later): two coins, outputs ignored.
    pub const JAMMA_NO_LOCKOUT: Self = Self {
        lockouts: false,
        extra_coins: false,
    };

    /// One byte for the identity of a machine.
    #[must_use]
    pub const fn identity_byte(self) -> u8 {
        self.lockouts as u8 | (self.extra_coins as u8) << 1
    }
}

impl Default for Fit {
    fn default() -> Self {
        Self::MVS_EDGE
    }
}

/// One decoded write to the coin counter and lockout outputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoinOutput {
    /// Chute 0 or 1.
    pub chute: u8,
    /// A lockout (true) or a counter coil (false).
    pub lockout: bool,
    /// The level written: the address chooses it, the data byte is ignored.
    pub level: bool,
}

const ON: u8 = COIN_OUTPUT_ON_BIT.to_le_bytes()[0];

/// Decode a byte write to `380061..380067` and `3800E1..3800E7` (quirk 5).
/// Any other address is not a coin output.
#[must_use]
pub const fn decode_coin_output(address: u32) -> Option<CoinOutput> {
    if address & 0xff_ff00 != 0x38_0000 {
        return None;
    }
    let low = address.to_le_bytes()[0];
    match low & !ON {
        0x61 | 0x63 | 0x65 | 0x67 => Some(CoinOutput {
            chute: (low >> 1) & 1,
            lockout: low & 4 != 0,
            level: low & ON != 0,
        }),
        _ => None,
    }
}

/// The cabinet outputs: coin counter coils, their mechanical counts and the
/// coin lockouts. Outputs only: nothing here feeds back into the machine
/// (quirk 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cabinet {
    /// The coil level of counter 1 and 2.
    coil: [bool; 2],
    /// Off-to-on pulses seen by each counter since power-on (wrapping).
    counts: [u32; 2],
    /// The lockout level of chute 1 and 2 (true blocks the chute).
    lockout: [bool; 2],
}

top_state::pod_struct!(Cabinet {
    1 => coil: [bool; 2], 2 => counts: [u32; 2], 3 => lockout: [bool; 2],
});

impl Cabinet {
    /// Power-on: coils off, counts zero, both lockouts engaged where fitted.
    #[must_use]
    pub const fn power_on(fit: Fit) -> Self {
        Self {
            coil: [false; 2],
            counts: [0; 2],
            lockout: [fit.lockouts; 2],
        }
    }

    /// A board reset engages both lockouts (MAME, quirk 6). The coils and the
    /// counts are untouched. [U-2451]
    pub fn reset(&mut self, fit: Fit) {
        self.lockout = [fit.lockouts; 2];
    }

    /// Apply a byte write to the output window. Returns the decoded write when
    /// the address is a coin output, whether or not the board fits it.
    pub fn write(&mut self, fit: Fit, address: u32) -> Option<CoinOutput> {
        let out = decode_coin_output(address)?;
        let chute = usize::from(out.chute);
        if out.lockout {
            if fit.lockouts {
                self.lockout[chute] = out.level;
            }
        } else {
            if out.level && !self.coil[chute] {
                self.counts[chute] = self.counts[chute].wrapping_add(1);
            }
            self.coil[chute] = out.level;
        }
        Some(out)
    }

    /// The coil level of counter `index` (0 or 1). Panics for any other index.
    #[must_use]
    pub const fn coil(&self, index: usize) -> bool {
        self.coil[index]
    }

    /// Mechanical counter `index` (0 or 1): off-to-on pulses since power-on. Panics
    /// for any other index.
    #[must_use]
    pub const fn count(&self, index: usize) -> u32 {
        self.counts[index]
    }

    /// Whether chute `index` (0 or 1) is locked out. Panics for any other index.
    #[must_use]
    pub const fn locked_out(&self, index: usize) -> bool {
        self.lockout[index]
    }

    /// Whether the state can exist on a board with this fit.
    #[must_use]
    pub const fn valid(&self, fit: Fit) -> bool {
        fit.lockouts || (!self.lockout[0] && !self.lockout[1])
    }
}

/// The coin and service byte a 68000 read of `320001` shows, from the host
/// levels: coin 3 and 4 read 1 on a board that does not wire them (quirk 4).
/// Bits 6 and 7 belong to the calendar and bit 5 to the slot sense.
#[must_use]
pub const fn coin_status(fit: Fit, byte: u8) -> u8 {
    if fit.extra_coins {
        byte
    } else {
        byte | COIN_3 | COIN_4
    }
}

/// The DIP byte after a live change: the boot-class bits keep their boot
/// value, the live bits follow `requested` (quirk 2).
#[must_use]
pub const fn live_dips(boot: u8, requested: u8) -> u8 {
    (boot & !DIP_LIVE_MASK) | (requested & DIP_LIVE_MASK)
}

/// Whether a DIP byte differs from the boot byte only in live bits.
#[must_use]
pub const fn dips_follow_boot(boot: u8, dips: u8) -> bool {
    (boot ^ dips) & !DIP_LIVE_MASK == 0
}

/// Index into the 64 KiB backup RAM of a 68000 byte address (the range
/// mirrors every 64 KiB, quirk 7).
#[must_use]
pub const fn backup_index(address: u32) -> usize {
    address as usize & (super::board::BACKUP_RAM_BYTES - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The "on" twins of the counter and lockout addresses are the `3800Ex` row.
    #[test]
    fn coin_output_on_addresses() {
        assert_eq!(COIN_COUNTER_1_OFF | COIN_OUTPUT_ON_BIT, 0x38_00E1);
        assert_eq!(COIN_LOCKOUT_2_OFF | COIN_OUTPUT_ON_BIT, 0x38_00E7);
    }

    /// Only freeze and free play are live switches.
    #[test]
    fn live_dip_class() {
        assert_eq!(DIP_LIVE_MASK.count_ones(), 2);
        assert_eq!(DIP_LIVE_MASK & DIP_SETTING_MODE, 0);
    }

    #[test]
    fn the_address_chooses_the_coin_output_and_the_data_is_ignored() {
        let off = decode_coin_output(COIN_COUNTER_1_OFF).unwrap();
        assert_eq!((off.chute, off.lockout, off.level), (0, false, false));
        let on = decode_coin_output(COIN_COUNTER_2_OFF | COIN_OUTPUT_ON_BIT).unwrap();
        assert_eq!((on.chute, on.lockout, on.level), (1, false, true));
        let lock = decode_coin_output(COIN_LOCKOUT_1_OFF | COIN_OUTPUT_ON_BIT).unwrap();
        assert_eq!((lock.chute, lock.lockout, lock.level), (0, true, true));
        let free = decode_coin_output(COIN_LOCKOUT_2_OFF).unwrap();
        assert_eq!((free.chute, free.lockout, free.level), (1, true, false));
        for other in [
            0x38_0001, 0x38_0051, 0x38_0062, 0x38_00e0, 0x38_0161, 0x30_0061,
        ] {
            assert_eq!(decode_coin_output(other), None, "{other:#x}");
        }
    }

    #[test]
    fn counters_advance_once_per_off_to_on_pulse() {
        let fit = Fit::MVS_EDGE;
        let mut cabinet = Cabinet::power_on(fit);
        for write in [0x38_00e1, 0x38_00e1, 0x38_0061, 0x38_00e1, 0x38_00e3] {
            cabinet.write(fit, write);
        }
        assert_eq!((cabinet.count(0), cabinet.count(1)), (2, 1));
        assert!(cabinet.coil(0) && cabinet.coil(1));
    }

    #[test]
    fn lockouts_engage_at_power_on_and_reset_and_follow_the_writes() {
        let fit = Fit::MVS_EDGE;
        let mut cabinet = Cabinet::power_on(fit);
        assert!(cabinet.locked_out(0) && cabinet.locked_out(1));
        cabinet.write(fit, COIN_LOCKOUT_1_OFF);
        cabinet.write(fit, COIN_LOCKOUT_2_OFF);
        assert!(!cabinet.locked_out(0) && !cabinet.locked_out(1));
        cabinet.write(fit, COIN_LOCKOUT_2_OFF | COIN_OUTPUT_ON_BIT);
        assert!(cabinet.locked_out(1));
        cabinet.write(fit, COIN_COUNTER_1_OFF | COIN_OUTPUT_ON_BIT);
        cabinet.reset(fit);
        assert!(cabinet.locked_out(0) && cabinet.locked_out(1));
        assert_eq!(cabinet.count(0), 1, "a reset keeps the counts");
    }

    #[test]
    fn a_board_without_lockouts_ignores_them_and_without_coins_3_and_4_reads_them_open() {
        let fit = Fit::JAMMA_NO_LOCKOUT;
        let mut cabinet = Cabinet::power_on(fit);
        assert!(!cabinet.locked_out(0));
        cabinet.write(fit, COIN_LOCKOUT_1_OFF | COIN_OUTPUT_ON_BIT);
        assert!(!cabinet.locked_out(0));
        assert!(cabinet.valid(fit) && !Cabinet::power_on(Fit::MVS_EDGE).valid(fit));
        assert_eq!(coin_status(fit, 0b1110_0110), 0b1111_1110);
        assert_eq!(coin_status(Fit::MVS_EDGE, 0b1110_0110), 0b1110_0110);
    }

    #[test]
    fn live_dips_change_freeze_and_free_play_only() {
        let boot = 0b0011_1111;
        assert_eq!(live_dips(boot, 0xff), 0xff);
        assert_eq!(live_dips(boot, 0x00), 0x3f);
        assert_eq!(live_dips(boot, 0b0101_0101), 0b0111_1111);
        assert!(dips_follow_boot(boot, 0b1111_1111));
        assert!(!dips_follow_boot(boot, 0b0011_1110));
    }

    #[test]
    fn the_backup_ram_mirrors_every_64_kib() {
        assert_eq!(backup_index(0xd0_0000), 0);
        assert_eq!(backup_index(0xd0_ffff), 0xffff);
        assert_eq!(backup_index(0xd1_0003), 3);
        assert_eq!(backup_index(0xdf_ffff), 0xffff);
    }
}
