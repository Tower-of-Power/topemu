// SPDX-License-Identifier: MPL-2.0
//! # Atari 400/800, XL, XE and XEGS system boards
//!
//! ## Used in
//!
//! Atari 400 and 800, 600XL and 800XL, 65XE, 800XE and 130XE, and the XE Game
//! System. A model selects the board wiring independently of video standard,
//! firmware revision, and any supported RAM upgrade. The table gives the
//! unexpanded profiles. (Project decisions \[0] and consensus \[1]\[5]\[6].)
//!
//! ## Overview
//!
//! A 16-bit address and 8-bit data bus is shared by the NMOS 6502 and ANTIC.
//! ANTIC takes cycles for display, player/missile DMA and DRAM refresh. CTIA
//! or GTIA drives the picture and handles console switches and triggers.
//! POKEY provides sound, paddle conversion, keyboard scan and serial timing.
//! The PIA (6520, see #1810) handles parallel I/O and, on XL/XE/XEGS, supplies
//! the MMU with ROM and RAM select levels. See #1811 for the SIO peripheral
//! side and #1813 for cartridge decoding and bank strobes. (Official
//! \[7]\[8] and consensus \[1]\[3]\[6].)
//!
//! Each ANTIC line lasts 114 machine cycles. A machine cycle is two color
//! clocks. NTSC uses 262 lines at about 1.790 MHz and PAL uses 312 at about
//! 1.773 MHz. In project time, a machine cycle is 90 ticks. NTSC uses
//! 161,079,525 ticks/s and 2,688,120 ticks/field, and PAL uses
//! 159,610,272 ticks/s and 3,201,120 ticks/field. (Manual/reference \[1]\[3] and project decision \[0].)
//!
//! ## Register and address decode
//!
//! All endpoints in the tables are inclusive. `I/O` refers to the common
//! page table below. `L` means fixed OS at `$D800–FFFF`. `X` means the
//! XL-style OS windows at `$C000–CFFF` and `$D800–FFFF`, BASIC at
//! `$A000–BFFF`, and self-test at `$5000–57FF`. `G` adds the XEGS game at
//! `$A000–BFFF`. The table lists RAM where no higher-priority mapping
//! responds. The 64 KiB profiles have RAM beneath the ROM overlays where
//! listed. Every profile has I/O at `$D000–D7FF`. On unexpanded 400/800
//! boards `$C000–CFFF` is undriven. The 800 figure is the stock-profile
//! choice for a fully populated set of 16 KiB cards. (Manual/reference \[1]\[3].)
//!
//! | Model | RAM decode | ROM and cartridge decode | Controller wiring | Undriven reads | Evidence and confidence |
//! |---|---|---|---|---|---|
//! | 400 | 16 KiB at `$0000–3FFF` | L, one cartridge slot | 4 ports, PORTA/B | Main bus | RAM and wiring consensus \[1]\[3]\[5]\[6], bus single-source (Altirra) \[1]\[3] |
//! | 800 | 48 KiB at `$0000–BFFF`, module-dependent | L, left and right slots | 4 ports, PORTA/B | Main and separate I/O bus | RAM and wiring consensus \[1]\[3]\[5]\[6]\[7], split bus single-source (Altirra) \[1]\[3] |
//! | 600XL | 16 KiB at `$0000–3FFF` | X, one slot | 2 ports, PORTA | `$FF` | Decode consensus \[1]\[3]\[5]\[6]\[9], bus pull-ups \[1]\[3] |
//! | 800XL | 64 KiB fitted, underlying RAM at `$0000–CFFF` and `$D800–FFFF` | X, one slot | 2 ports, PORTA | `$FF` | Decode consensus \[1]\[3]\[5]\[6]\[9], bus pull-ups \[1]\[3] |
//! | 65XE | 64 KiB fitted, underlying RAM at `$0000–CFFF` and `$D800–FFFF` | X, one slot | 2 ports, PORTA | Main bus in the XE profile | Decode consensus \[1]\[3]\[5]\[6], pull-ups provisional (U-3301) |
//! | 800XE | 64 KiB fitted, underlying RAM at `$0000–CFFF` and `$D800–FFFF` | X, one slot | 2 ports, PORTA | Main bus in the XE profile | Decode consensus \[1]\[3]\[5]\[6], pull-ups provisional (U-3301) |
//! | 130XE | Same base RAM addresses as 800XL, plus four 16 KiB banks at `$4000–7FFF` | X, one slot | 2 ports, PORTA | Main bus | Base decode consensus \[1]\[3]\[5]\[6], undriven bus single-source (Altirra) \[1]\[3] |
//! | XEGS | 64 KiB fitted, underlying RAM at `$0000–CFFF` and `$D800–FFFF` | X + G, one slot | 2 ports, PORTA | Main bus | Decode consensus \[1]\[3]\[5]\[6], undriven bus single-source (Altirra) \[3] |
//!
//! Early 400 systems shipped with less RAM. The 800 takes 8 or 16 KiB RAM
//! cards up to 48 KiB, and its OS uses RAM contiguous from zero. For an
//! explicitly configured stock-board RAM size, decode only installed RAM.
//! Unpopulated space has the board's normal undriven behavior. (Official \[7]\[8] and contract \[1]\[3] for holes and profile sizes.)
//!
//! | Range | Decode on all eight models | Evidence and confidence |
//! |---|---|---|
//! | `$D000–D0FF` | CTIA/GTIA, register index A4–A0 | Consensus \[1]\[2]\[3]\[5]\[6] |
//! | `$D100–D1FF` | Reserved expansion I/O, undriven on the stock board | Consensus \[1]\[3]\[6] |
//! | `$D200–D2FF` | POKEY, register index A3–A0 | Consensus \[2]\[3]\[5]\[6] |
//! | `$D300–D3FF` | PIA, A1–A0 = 0/1/2/3 (PORTA, PORTB, PACTL, PBCTL); wire A0 to native RS1 and A1 to RS0 | Consensus \[1]\[3]\[5]\[6] |
//! | `$D400–D4FF` | ANTIC, register index A3–A0 | Consensus \[2]\[3]\[5]\[6] |
//! | `$D500–D5FF` | Cartridge control (CCTL), undriven if no cartridge responds | Consensus \[1]\[3]\[5]\[6] |
//! | `$D600–D7FF` | Reserved expansion I/O, undriven on the stock board | Consensus \[1]\[3]\[6] |
//!
//! PORTB is the effective pin level for banking. A DDR bit set to output
//! takes its level from the output latch. A mapping pin configured as an
//! input is high via its pull-up. A change to either the latch or the DDR
//! can change the next bus access. A read of the PIA data register can
//! report floating unused pins. It does not supply the byte to the MMU.
//!
//! | PORTB bit(s) | 400/800 | 600XL/800XL/65XE/800XE | 130XE | XEGS | Evidence and confidence |
//! |---|---|---|---|---|---|---|
//! | 0 | Port 3 Up | OS enabled at 1 | Same | Same | Consensus \[1]\[3]\[4]\[5]\[6] |
//! | 1 | Port 3 Down | BASIC enabled at 0 | Same | Same | Consensus \[1]\[3]\[4]\[5]\[6] |
//! | 2–3 | Port 3 Left/Right | Unused | 16 KiB bank select | Unused | Consensus \[1]\[3]\[4]\[5]\[6] |
//! | 4 | Port 4 Up | Unused | CPU extended RAM at 0 | Unused | Consensus \[1]\[3]\[4]\[5]\[6] |
//! | 5 | Port 4 Down | Unused | ANTIC extended RAM at 0 | Unused | Consensus \[1]\[3]\[4]\[5] |
//! | 6 | Port 4 Left | Unused | Unused | Game enabled at 0 if BASIC is off | Consensus \[1]\[3]\[4]\[5]\[6] |
//! | 7 | Port 4 Right | Self-test enabled at 0 if bit 0 is 1 | Same | Same | Consensus \[1]\[3]\[4]\[5]\[6] |
//!
//! ### Extended RAM decode
//!
//! The window is `$4000–7FFF`. An enabled master reads the selected 16 KiB
//! bank at the offset within the window. CPU writes also target that bank
//! if CPU banking is enabled. Otherwise that master uses its main-RAM
//! address. On split-enable profiles, both masters use the same selected
//! bank when both are enabled. All extra banks are disjoint from base RAM.
//! The selector notation below lists PORTB bits in ascending significance
//! within the index, from its least significant bit. For Altirra numbering,
//! a low pin contributes a 1. This yields bank 0 when all selector pins are
//! high. Bank labels are local to the expansion, independent of how any
//! emulator lays out the physical backing buffer. (Consensus for window
//! behavior \[1]\[4]\[5] and Altirra numbering convention \[4].)
//!
//! | Profile | Base + extended KiB | Selector bits, low to high | CPU on | ANTIC on | ROM conflicts while either master is extended | Evidence and confidence |
//! |---|---|---|---|---|---|---|
//! | Stock 130XE | 64 + 64 (4 banks) | 2, 3 | b4=0 | b5=0 | Self-test overlays selected RAM when enabled | Consensus \[1]\[4]\[5] |
//! | 320 KiB RAMBO | 64 + 256 (16 banks) | 2, 3, 5, 6 | b4=0 | b4=0 | Self-test overlays selected RAM when enabled | Consensus \[1]\[4]\[5] |
//! | 320 KiB COMPY | 64 + 256 (16 banks) | 2, 3, 6, 7 | b4=0 | b5=0 | Self-test suppressed for both masters | Consensus \[1]\[4]\[5] |
//! | 576 KiB RAMBO | 64 + 512 (32 banks) | 2, 3, 5, 6, 1 | b4=0 | b4=0 | Self-test overlays selected RAM when enabled, BASIC suppressed | Consensus on enable and selection bits \[1]\[4]\[5], Altirra bank order \[4] |
//! | 576 KiB COMPY | 64 + 512 (32 banks) | 2, 3, 6, 7, 1 | b4=0 | b5=0 | BASIC and self-test suppressed for both masters | Single-source (Altirra) \[4] |
//! | 1088 KiB RAMBO | 64 + 1024 (64 banks) | 2, 3, 5, 6, 1, 7 | b4=0 | b4=0 | BASIC and self-test suppressed | Consensus on selection bits and enables \[1]\[4]\[5], Altirra bank order \[4] |
//!
//! Suppression is global in the split-enable cases, even when the querying
//! master is using main RAM. With both masters on main RAM the normal ROM
//! rules return. Atari800 packs b1 into the *low* end of the bank index
//! for its larger RAMBO profiles, has no 576 KiB COMPY profile in the
//! pinned revision, and suppresses the built-in XEGS game when the CPU
//! window is extended in profiles of 320 KiB or more. Altirra selects the
//! XEGS game from b6 whenever BASIC is off, even if a configured expansion
//! also uses b6. MAME lacks independent ANTIC selection
//! and leaves the RAMBO/COMPY modifications unimplemented. Use Altirra's
//! ordering and conflict rules. (Single-source divergence \[4]\[5]\[6].)
//!
//! ## Behavior and quirks
//!
//! 1. **Mapping priority.** The selected hardware, expansion I/O, or
//!    cartridge-control device owns its page in `$D000–D7FF`, including
//!    when the OS is off. There is no base RAM behind those pages. In the
//!    cartridge apertures use the enabled cartridge window first (RD4 at
//!    `$8000–9FFF`, RD5 at `$A000–BFFF`). Then choose enabled built-in
//!    BASIC, then the enabled XEGS game, then RAM where fitted. In the OS
//!    windows the enabled OS wins. At `$5000–57FF` enabled self-test takes
//!    precedence over the current RAM selection for both masters. Apply
//!    the extended RAM table's ROM suppression before this priority
//!    check, both for BASIC and for self-test.
//!    A ROM-selected CPU write leaves underlying RAM intact. Cartridge
//!    writes still reach the selected hardware per #1813. Changes take
//!    effect on subsequent accesses and apply to both bus masters except
//!    for the separate RAM enables above. (Consensus \[1]\[3]\[4]\[5]\[6]\[9].)
//!
//! 2. **Undriven data.** A floating main-bus read returns the data held from
//!    the preceding bus traffic. A CPU write drives the bus even if no
//!    storage accepts it. A driven ANTIC fetch replaces the retained byte.
//!    On refresh, all device selects are suppressed and no new byte is
//!    driven. A pulled-up bus reads `$FF` when undriven. Debugger peeks
//!    leave bus history intact. (Manual/reference \[1]\[2]\[3].)
//!    On an 800, use Altirra's split-bus mode for the real board. The
//!    secondary bus carries `$C000–CFFF`, `$D100–D3FF`, `$D500–FFFF`,
//!    and cartridge traffic. CPU writes and driven reads using it update
//!    its retained byte, including a write into an undriven I/O aperture.
//!    Main-only traffic, including GTIA registers, ANTIC registers and RAM fetches,
//!    leaves the I/O byte intact. An undriven I/O read uses that byte.
//!    Altirra 4.40 defaults its common 400/800 profile to the simpler
//!    single-bus configuration and exposes the split as a setting. MAME
//!    uses high unmapped reads and maps `$C000–CFFF` as a ROM region on
//!    the 400/800. Atari800 also has fixed-value reads in its absent RAM
//!    and unused expansion paths. (Single-source contract (Altirra)
//!    \[1]\[3] with divergence \[5]\[6].)
//!
//! 3. **PORTB inputs and controllers.** PORTA low and high nibbles serve
//!    ports 1 and 2. PORTB low and high nibbles serve ports 3 and 4 on the
//!    400/800 only. Each nibble reads active-low Up, Down, Left, Right,
//!    in bit order from low to high. Each port's button goes to the
//!    corresponding GTIA trigger (port 1 to TRIG0), with 0 pressed and
//!    1 released. Two paddle potentiometer lines per port go to consecutive
//!    POKEY POT inputs starting with POT0 for port 1. Stock XL/XE/XEGS
//!    have no external POT4–7. Use the grounded state for all four inputs
//!    on these stock profiles. The lower-numbered paddle button pulls
//!    Left low and the higher-numbered one pulls Right low (manual
//!    \[2], ch. 7 p. 161). PIA /IRQA and /IRQB join POKEY /IRQ
//!    at the CPU (single-source \[3], PIA IRQ connection).
//!    Altirra's optional forced self-test setting
//!    changes POT4 to emulate a jumper used on the 1200XL.
//!    (Official joystick wiring \[8], consensus \[1]\[2]\[6] and
//!    single-source (Altirra) for unused POT defaults \[3].)
//!    On stock XL and 64 KiB XE boards b2–b6 of PORTB can float. On a
//!    130XE only b6 can float, and on XEGS b2–b5 can float. PORTB on
//!    400/800 has all lines pulled up. A floating unused pin released
//!    from a high output can remain high for a time before falling low.
//!    Release from a low output reads low immediately. Any expansion
//!    mapping input is pulled high, independently of decay on unused
//!    pins. See #1810 for the PIA read model and U-3303 for timing and
//!    expansion-mask differences. (Manual and Altirra \[1]\[3]\[4].)
//!
//! 4. **Trigger reuse.** On XL/XE/XEGS, live TRIG3 is the electrical RD5
//!    level. It is 1 while the external cartridge claims
//!    `$A000–BFFF`, falls to 0 if the mapper releases RD5 and is
//!    unaffected by BASIC, the internal game or an RD4-only cartridge.
//!    Live TRIG2 is 1 on XL/XE. On XEGS it is 1 with the keyboard
//!    connected and 0 with it detached. These signals go through the
//!    ordinary GTIA trigger latch if enabled by GRACTL bit 2. MAME uses
//!    a placeholder based on cartridge presence for TRIG3 and leaves
//!    TRIG2 high on XEGS. Follow Altirra's live-line behavior.
//!    (Consensus \[1]\[2]\[3]\[5] with divergence \[6].)
//!
//! 5. **Power-on and System Reset.** At power-on initialize the chip
//!    state, put the cartridge into its power-up mapping (#1813), and
//!    present the firmware map before the CPU reads `$FFFC–FFFD`.
//!    Establish cartridge sense, keyboard sense and held console inputs
//!    before the ROM samples them. Real DRAM contents are undefined.
//!    Start the core from a fixed deterministic power-on RAM state with
//!    no valid XL/XE warm-start signature. Firmware performs its own
//!    memory initialization. (Manual/reference \[1]\[3]\[5]\[8] and
//!    deterministic initialization per project policy \[0].)
//!    On the 400/800, System Reset requests ANTIC's active-low RNMI.
//!    The reference schedules it at the next vertical blank boundary
//!    (Altirra internal line 248, machine cycle 7, deferring by a field
//!    if the request arrives at or after that position). ANTIC sets NMIST
//!    bit 5 and signals the CPU NMI independently of NMIEN. Ordinary VBI
//!    status is set by its own timing. The OS NMI handler checks the reset
//!    condition before servicing VBI. The
//!    button itself preserves RAM and chip state. Atari800 dispatches
//!    the NMI immediately and MAME omits RNMI in its early machine
//!    driver. Use Altirra timing for an accepted reset request. See
//!    U-3302 for the physical input sampling. (Official routing
//!    \[7]\[8], Altirra timing \[3], and divergence
//!    \[2]\[5]\[6].)
//!    On XL/XE/XEGS, System Reset asserts hardware reset to the 6502,
//!    ANTIC, PIA and FREDDIE where fitted. RNMI is pulled high. ANTIC
//!    disables DMA and its NMI enables. PIA returns to input and the
//!    mapping pins see their pull-ups, so OS ROM is back and BASIC,
//!    self-test, extended memory and game are off before the CPU
//!    fetches `$FFFC–FFFD`. Preserve RAM, GTIA, POKEY and cartridge state
//!    across the button reset. Altirra initializes NMIST to `$7F` at
//!    power-on. On XL/XE/XEGS, bit 5 therefore reads 1 until software
//!    writes NMIRES. A button reset preserves bit 5, so it remains 0
//!    after that write. The OS uses its RAM power-up signature and
//!    startup checks to decide whether to resume or cold-start.
//!    (Reset routing consensus \[1]\[2]\[3]\[5], Altirra NMIST
//!    initialization \[3], firmware \[9]\[12].)
//!
//! 6. **External HALT on 400/800.** On early 6502B CPU cards, a flip-flop
//!    and gates handle clock and read/write control, and two tri-state
//!    buffers isolate the CPU address outputs during ANTIC bus ownership.
//!    Later SALLY (6502C) cards and the XL/XE/XEGS incorporate HALT into
//!    the CPU. At the machine-cycle boundary an ANTIC DMA or refresh
//!    slot stalls the scheduled CPU bus access, including writes. Resume
//!    it after ANTIC releases the bus. CPU ready under WSYNC is a
//!    separate mechanism and can repeat a read when the CPU owns the
//!    bus. Use the same bus arbitration behavior as Altirra for both
//!    CPU cards. See U-3300 for subcycle equivalence. (Official board
//!    circuits \[7]\[8] and reference scheduling \[1]\[2]\[3].)
//!
//! 7. **Keyboard panel.** Use the physical contact matrix below, giving
//!    the column index as the low three scan bits and the row index as
//!    the high three. A closed contact lets the selected row reach the
//!    selected sense column (KR1). In the additional KR2 column, Control,
//!    Shift and Break are sampled at scan codes `$00`, `$10` and `$30`.
//!    Two physical Shift keys close the same logical contact. The
//!    diode-less switches can link rows and columns through other
//!    closures, including via KR2. The reference manual illustrates this
//!    with L + J + V forming the sense path for Help on an XE keyboard.
//!    Resolve switch connectivity at scan time.
//!    The POKEY scanner still owns debounce, IRQs, status and KBCODE
//!    (including Shift in bit 6 and Control in bit 7). Break goes to
//!    the dedicated IRQ path and has no ordinary KBCODE entry. The
//!    XEGS detachable panel supplies these contacts only when connected.
//!    (Matrix and scan \[2], consensus \[3]\[6], Altirra for the
//!    shared KR2 paths \[3].)
//!
//!    | Base | +0 | +1 | +2 | +3 | +4 | +5 | +6 | +7 |
//!    |---|---|---|---|---|---|---|---|---|
//!    | `$00` | L | J | Semicolon | — | — | K | Plus | Asterisk |
//!    | `$08` | O | — | P | U | Return | I | Minus | Equals |
//!    | `$10` | V | Help | C | — | — | B | X | Z |
//!    | `$18` | 4 | — | 3 | 6 | Escape | 5 | 2 | 1 |
//!    | `$20` | Comma | Space | Period | N | — | M | Slash | Inverse |
//!    | `$28` | R | — | E | Y | Tab | T | W | Q |
//!    | `$30` | 9 | — | 0 | 7 | Backspace | 8 | Less-than | Greater-than |
//!    | `$38` | F | H | D | — | Caps | G | S | A |
//!
//!    Help is `$11` on XL/XE/XEGS and an open position on the 400/800.
//!    XL/XE firmware can record the modified Help code in its RAM flag
//!    `$02DC`. There are no F1–F4 contacts on the scoped boards.
//!    Start, Select and Option use active-low GTIA CONSOL bits 0, 1 and
//!    2 at `$D01F`. The corresponding written output bits, when set,
//!    can force those reads low. Bit 3 is the speaker output, and reset
//!    has the separate circuit above. The XEGS console controls remain
//!    available with the keyboard unplugged. (Consensus \[2]\[3]\[6], firmware and panel \[10]\[12].)
//!
//! 8. **Firmware and boot.** The board presents real ROM and lets the
//!    6502 run it. The fixed 400/800 10 KiB image maps contiguously from
//!    `$D800` (math pack in the first 2 KiB). The 16 KiB XL/XE image
//!    maps its offsets `$0000–0FFF` at `$C000`, `$1000–17FF` at
//!    `$5000` under self-test, and `$1800–3FFF` at `$D800`. The BASIC
//!    or game image is 8 KiB based at `$A000`. The XEGS combined image
//!    is 32 KiB, ordered game, BASIC C, then XL-format OS rev. 4.
//!    (Consensus \[1]\[3]\[5]\[6]\[9]\[11].)
//!
//!    | Firmware | Boot behavior and board requirements | Evidence and confidence |
//!    |---|---|---|
//!    | 400/800 OS-A (NTSC/PAL), OS-B (NTSC) | The reset vector enters cold initialization. ROM sizes RAM with read/write probes, initializes I/O and display, and uses the cartridge flags/vectors and SIO boot results to select a cartridge, disk, tape or the built-in Memo Pad. Holding Start requests cassette boot. OS-B fixes OS-A's SIO and VBI defects. RNMI normally enters the OS warm path. BASIC requires a cartridge. | Official startup flow \[8], revision and RAM sizing detail \[1]\[11] |
//!    | XL OS rev. 1/2, XE rev. 2/3 | Reset starts with the OS visible. ROM initializes PORTB, samples console/RD5, and manages BASIC and self-test overlays. With a cartridge the firmware follows its startup vectors. The OS can boot a disk with BASIC on or off. Holding Option suppresses BASIC, and with no other boot target the firmware enters self-test. Start requests cassette boot. A BASIC-enabled bare machine reaches the interpreter. Rev. 3 adds 130XE extended RAM diagnostics and changes SIO. | Official \[8]\[9], firmware detail \[3]\[11]\[12] |
//!    | XEGS OS rev. 4 | Retains the XL/XE boot machinery. With no external boot target or Option override, a connected keyboard gives BASIC by default and holding Select requests Missile Command. Without a keyboard the Select choice is reversed. The OS samples TRIG2 and uses PORTB to select the built-in window. Option can reach self-test. | Official \[10], consensus \[3]\[6]\[11] |
//!    | BASIC A/B/C | Starts via its cartridge-style vectors after OS setup, provides the interpreter and READY prompt when selected, and uses the OS device routines. Rev. A is the original 400/800 cartridge, rev. B is found in early XL boards, and rev. C in late XL, XE and XEGS. Revision changes do not change the board decode. | Official cartridge flow \[8], firmware evidence \[9]\[11] |
//!
//!    Normal launch requires an eligible user-supplied OS identified by
//!    hash, both for cartridge and SIO boot. On an XEGS, an identified
//!    standalone OS image is eligible as well as the OS in a recognized
//!    combined image. Built-in boot choices also require the selected
//!    BASIC or game image. Report missing firmware for the requested
//!    boot and stop before CPU execution when the OS is absent. The
//!    reset vector lives in the OS map and there is no firmware bootstrap
//!    without it.
//!    The project's default profile (decision D4 \[0]) is a 64 KiB 800XL
//!    with BASIC disabled at boot. Hold Option during the firmware
//!    sample so the ROM selects the boot behavior. Subsequent PORTB
//!    writes still control the physical ROM mapping. Disk and cassette
//!    boot take place through SIO (#1811).
//!    (Project policy \[0] and reference boot inputs \[3]\[8]\[9]\[10].)
//!
//!    Reference image identities for these boot paths (SHA-1, \[5]\[6]\[11]):
//!
//!    | Image | SHA-1 |
//!    |---|---|
//!    | OS-A NTSC | `f821911f16ed613d72d4b255b3e68ab2d07041ac` |
//!    | OS-A PAL | `6dd53356159a129ed12367beb3b24a771d41adb0` |
//!    | OS-B NTSC | `db1031585968cfc6ec2ecda5c9a5a52f61444a3b` |
//!    | XL OS rev. 1 | `881d030656b40bbe48f15a696b28f22c0b752ab0` |
//!    | XL/XE OS rev. 2 | `ae4f523ba08b6fd59f3cae515a2b2410bbd98f55` |
//!    | XE OS rev. 3 | `f03b9b93000ee84abb9cf8d6367241006f172182` |
//!    | XEGS OS rev. 4 | `decde89fbae90adb591ad2fc553d35f49030c129` |
//!    | XEGS combined | `0e0625ab2473f8431640df3ac8af61925760b9b9` |
//!    | XEGS built-in game | `a107db7f16a1129cf9d933c9cf4f013b068c9e82` |
//!    | BASIC A | `70cdf57469a208528f78a14275837352e90e20f1` |
//!    | BASIC B | `7ad88dd99ff4a6ee66f6d162074db6f8bef7a9b6` |
//!    | BASIC C | `3693c9cb9bf3b41bae1150f7a8264992468fc8c0` |
//!
//!    The Xformer OS-B variant (`f1f0741b1d34fb4350cf7cb8ab3b6ea11cdd8174`)
//!    bypasses the stock RAM-size behavior at its upper bound and skips
//!    PIA DDR initialization. Use the original OS-B for stock boot and
//!    reset evidence. The XEGS game slice also differs from the original
//!    standalone Missile Command cartridge. (Firmware evidence \[11].)
//!
//! ## Known unknowns
//!
//! - U-3300 — External 6502B HALT circuit subcycle timing versus SALLY.
//! - U-3301 — Main-bus pull-up population by 65XE/800XE board revision.
//! - U-3302 — Physical RNMI button sampling and pulse timing on 400/800.
//! - U-3303 — Unused PORTB input decay on unmeasured board variants.
//! - U-3306 — Hardware reset qualification within an XL/XE bus slot.
//!
//! ## References
//!
//! 0. [M-A8 epic #1805](https://github.com/Tower-of-Power/topemu/issues/1805),
//!    decisions D1–D5 and D7–D10.
//! 1. Avery Lee, [Altirra Hardware Reference Manual, 2026-01-02](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf),
//!    ch. 2 pp. 29–40 and ch. 3 introduction. Snapshot SHA-256
//!    `1909927618a7f4a6771d2dc7ef1785ba9b13453edba57122165f57c1504d1c89`.
//! 2. Same reference, ch. 4 pp. 73–78 (NMI/WSYNC), ch. 5 pp. 124–129
//!    (keyboard) and ch. 6 pp. 144, 158 and ch. 7 p. 160 (GTIA and
//!    controllers). See ch. 14 §14.7 for the register listing.
//! 3. Avery Lee, [Altirra 4.40 source release](https://virtualdub.org/altirra.html).
//!    Under `src/Altirra/`: `source/constants.cpp:64–86` (board traits),
//!    `source/simulator.cpp:898–908,981,1318–1320,1450,2174–2315,2353–2388,3344–3357,4720–4779,5018–5224,5247–5347,5350–5378,5424–5458,5499–5507,5823–5843`
//!    (bus, ROMs, board inputs and reset), `h/memorymanager.h:110–125,189–190`
//!    and `source/memorymanager.cpp:575–603,1465–1520` (priority/float),
//!    `source/pia.cpp:515–548,946–988` (unused inputs),
//!    `source/antic.cpp:81–217,588–666,1691–1722,1861–1867,3118–3122` (reset),
//!    `source/gtia.cpp:1237–1247,3049–3087,3197–3209` (console), and
//!    `source/cartridge.cpp:3405–3466` (secondary-bus cartridge traffic).
//!    Under `src/ATAudio/`: `source/pokey.cpp:665–687,815–827,1460–1509,3669–3707`
//!    (matrix). Under `src/ATHelpFile/source/`:
//!    `using-the-emulated-computer.xml:121–134`,
//!    `options-firmware.xml:93–105`, and `options-hardware.xml:23–40`.
//! 4. Altirra 4.40, `src/Altirra/source/mmu.cpp:93–273,410–476`
//!    (bank pins and gating).
//! 5. [Atari800](https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936),
//!    `src/atari.c:209–285`, `src/memory.c:247–321,710–913,1020–1061`,
//!    `src/pia.c:80–168`, `src/pbi.c:225–342`,
//!    `src/sysrom.c:84–109,370–417`.
//! 6. [MAME](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726),
//!    `src/mame/atari/atari400.cpp:526–681,731–852,1891–2027,2142–2182,2234–2307,2388–2476,2500–2515`
//!    and `src/mame/atari/atari400_m.cpp:55–88`.
//! 7. Atari, [400/800 Field Service Manual, FD100001](https://www.retromaniek.pl/wp-content/uploads/2019/09/400_800sm.pdf),
//!    table 1-1/1-2, ch. 4 CPU board and ch. 5 Fig. 5-14 (PDF pp. 41–43,
//!    103). See also the [400/800 PAL service manual](https://atariverse.com/files/technical/Atari%20400-800%20PAL%20Field%20Service%20Manual.pdf),
//!    CPU board diagram (PDF p. 39).
//! 8. Atari, [400/800 Technical Reference Notes](https://www.atarimania.com/documents/atari-800-technical-reference-notes.pdf),
//!    OS User's Manual, system initialization (PDF pp. 118–122), and
//!    [400/800 Hardware Manual](https://www.atarimania.com/documents/atari-400-800-hardware-manual.pdf),
//!    ch. II (DMA, PDF p. 8) and joystick I/O.
//! 9. Atari, [XL OS Addendum](https://seriouscomputerist.atariverse.com/media/pdf/book/Atari%20XL%20Addendum%20-%20Operating%20System%20Manual.pdf),
//!    ROM mapping and PORTB (PDF pp. 23, 30), and
//!    [800XL Field Service Manual](https://www.atarimania.com/documents/Atari%20800XL%20Service%20manual.pdf),
//!    §1 (power-on and console switches, PDF p. 5).
//! 10. Atari, [XE Game System Owner's Manual](https://media.gamemedium.com/Atari-XEGS-Manual-Consall.pdf),
//!     PDF pp. 17, 21–24 (built-ins and self-test).
//! 11. Avery Lee, Altirra Hardware Reference Manual (2026-01-02), app. F
//!     pp. 519–522. The PAL OS-A digest is from the locally identified
//!     10 KiB image matching Atari800's PAL OS-A identification \[5].
//! 12. Ian Chadwick, [Mapping the Atari, revised edition (1985)](https://www.atariarchives.org/mapping/appendix12.php),
//!     app. 12 (HELPFG, PUPBT1–3, OS and self-test).

#![no_std]
#![forbid(unsafe_code)]

mod input;
mod machine;
mod run;
mod state;
mod video;

pub use input::{ConsoleInput, InputError};
pub use machine::{Config, Machine};
pub use run::{A8, A8Ext, FieldTarget, PowerOnError};
pub use state::{Parameters, Scalars};
pub use top_a8::{
    MACHINE_TAG,
    board::BusSample,
    console::ConsoleKey,
    mmu::{BusMaster, Region, RomImages},
    profile::{BoardProfile, Boot, LaunchError, Model, VideoStandard},
};

/// First XL/XE board behavior profile (ADR-0039 §6).
pub const BEHAVIOUR_EPOCH: u16 = 1;
/// Ordering of input, arbitration, bus effects and interrupt sampling.
pub const TIE_REVISION: u16 = 1;
