// SPDX-License-Identifier: MPL-2.0
//! # Atari XE Game System board
//!
//! ## Overview
//!
//! The XEGS has 64 KiB of DRAM, two controller jacks, a detachable
//! keyboard, one cartridge slot, and internal OS, BASIC and game ROMs.
//! ANTIC shares a 16-bit address and 8-bit data bus with SALLY (6502C),
//! taking cycles for display, player/missile DMA and DRAM refresh. GTIA
//! drives picture and console I/O. POKEY handles sound, paddle conversion
//! and keyboard scanning. The PIA (6520) supplies the MMU with ROM select
//! levels. (Consensus \[1]\[3]\[6].)
//!
//! Each ANTIC line lasts 114 machine cycles, at two color clocks each.
//! NTSC uses 262 lines at about 1.790 MHz and PAL uses 312 at about
//! 1.773 MHz. In project time, a machine cycle is 90 ticks. NTSC uses
//! 161,079,525 ticks/s and 2,688,120 ticks/field, and PAL uses
//! 159,610,272 ticks/s and 3,201,120 ticks/field. (Manual/reference \[1]\[3] and project decision \[0].)
//!
//! ## Register and address decode
//!
//! All endpoints are inclusive. Underlying RAM covers `$0000–CFFF` and
//! `$D800–FFFF`. The two OS windows and self-test overlay selected RAM;
//! BASIC or the built-in game can occupy the upper cartridge aperture.
//! Undriven reads sample the retained main-bus byte. (Consensus for RAM
//! and ROM decode \[1]\[3]\[5]\[6], Altirra for the undriven bus \[3].)
//!
//! | Range | XEGS decode | Evidence and confidence |
//! |---|---|---|
//! | `$D000–D0FF` | GTIA, register index A4–A0 | Consensus \[1]\[2]\[3]\[5]\[6] |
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
//! | PORTB bit(s) | XEGS function | Evidence and confidence |
//! |---|---|---|
//! | 0 | OS enabled at 1 | Consensus \[1]\[3]\[4]\[5]\[6] |
//! | 1 | BASIC enabled at 0 | Consensus \[1]\[3]\[4]\[5]\[6] |
//! | 2–5 | Unused, may float | Manual and Altirra \[1]\[3]\[4] |
//! | 6 | Game enabled at 0 if BASIC is off | Consensus \[1]\[3]\[4]\[5]\[6] |
//! | 7 | Self-test enabled at 0 if bit 0 is 1 | Consensus \[1]\[3]\[4]\[5]\[6] |
//!
//! ## Behavior and quirks
//!
//! 1. **Mapping priority.** The selected device owns its page in
//!    `$D000–D7FF` even with the OS off. In the cartridge apertures use the
//!    enabled cartridge first (RD4 at `$8000–9FFF`, RD5 at `$A000–BFFF`),
//!    then enabled BASIC, then the enabled built-in game, then RAM. An
//!    enabled OS or self-test window overlays RAM for both masters.
//!    A ROM-selected CPU write leaves underlying RAM intact. Cartridge
//!    writes still reach the selected hardware per #1813. Publish mapping
//!    changes for subsequent accesses. (Consensus \[1]\[3]\[4]\[5]\[6]\[9].)
//!
//! 2. **Undriven data.** A floating read returns the data held from the
//!    preceding bus traffic. A CPU write drives the bus even if no storage
//!    accepts it. A driven ANTIC fetch replaces the retained byte. Refresh
//!    suppresses device selects and retains the byte. Debugger peeks leave
//!    bus history intact. (Manual/reference \[1]\[2]\[3].)
//!
//! 3. **PORTB inputs and controllers.** PORTA low and high nibbles serve
//!    ports 1 and 2. Each nibble reads active-low Up, Down, Left, Right,
//!    in order. The buttons drive GTIA TRIG0 and TRIG1, low when pressed.
//!    Two paddle lines per port go to consecutive POKEY POT inputs
//!    starting at POT0. Unused POT4–7 are grounded. The lower-numbered
//!    paddle button pulls Left low and the higher one pulls Right low.
//!    The optical output of a light gun on either jack drives its TRIG
//!    line and the ANTIC pen input (controller peripherals §2). A
//!    joystick trigger does not latch the pen position.
//!    PIA /IRQA and /IRQB join POKEY /IRQ at the CPU. PORTB bits 2–5 can
//!    float. A floating unused pin released from high may remain high
//!    briefly. Release from low reads low immediately. Mapping inputs
//!    have independent pull-ups. See U-3303. (Manual \[1]\[2], Altirra
//!    for unused POT defaults, PIA decay and IRQ routing \[3]\[4].)
//!
//! 4. **Trigger reuse.** Live TRIG3 is the electrical RD5 level. It is
//!    high while the external cartridge claims `$A000–BFFF`. BASIC, the
//!    built-in game and RD4-only cartridges leave that signal alone.
//!    Live TRIG2 is high with the keyboard connected and low with it
//!    detached. These signals go through the ordinary GTIA trigger
//!    latch when GRACTL bit 2 is set. (Consensus \[1]\[2]\[3]\[5].)
//!
//! 5. **Power-on and System Reset.** At power-on initialize the chips and
//!    cartridge mapping, then present the firmware map before the CPU
//!    reads `$FFFC–FFFD`. Establish cartridge sense, keyboard sense and
//!    held console inputs before the ROM samples them. Initialize DRAM
//!    deterministically with no valid warm-start signature. Firmware
//!    performs its own memory initialization. (Manual/reference
//!    \[1]\[3]\[5] and project policy \[0].)
//!    System Reset asserts hardware reset to the 6502, ANTIC and PIA.
//!    RNMI is pulled high. ANTIC disables DMA and its NMI enables. PIA
//!    returns to input and its mapping pull-ups select OS ROM, leaving
//!    BASIC, self-test and game off before the vector fetch. Preserve RAM,
//!    GTIA, POKEY and cartridge state. Altirra initializes NMIST to `$7F`
//!    at power-on and preserves bit 5 over button reset. Writing NMIRES
//!    clears bit 5. The OS uses its RAM signature and startup checks to
//!    decide whether to resume or cold-start. (Consensus \[1]\[2]\[3]\[5],
//!    Altirra NMIST initialization \[3], firmware \[9]\[12].)
//!
//! 6. **Bus ownership.** SALLY integrates HALT. An ANTIC DMA or refresh
//!    slot stalls the scheduled CPU access, including writes. Resume
//!    when ANTIC releases the bus. WSYNC affects CPU ready independently
//!    and can repeat a read when the CPU owns the bus. (Reference
//!    scheduling \[1]\[2]\[3].)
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
//!    Help is `$11` on the XEGS.
//!    Firmware can record the modified Help code in its RAM flag
//!    `$02DC`. There are no F1–F4 contacts on this keyboard.
//!    Start, Select and Option use active-low GTIA CONSOL bits 0, 1 and
//!    2 at `$D01F`. The corresponding written output bits, when set,
//!    can force those reads low. Bit 3 is the speaker output, and reset
//!    has the separate circuit above. The XEGS console controls remain
//!    available with the keyboard unplugged. (Consensus \[2]\[3]\[6], firmware and panel \[10]\[12].)
//!
//! 8. **Firmware and boot.** The 16 KiB OS rev. 4 maps offsets
//!    `$0000–0FFF` at `$C000`, `$1000–17FF` at `$5000` under self-test,
//!    and `$1800–3FFF` at `$D800`. BASIC or the game occupies 8 KiB at
//!    `$A000`. The 32 KiB combined image holds game, BASIC C, then OS.
//!    (Consensus \[1]\[3]\[5]\[6]\[9]\[11].)
//!    With no cartridge or Option override, a connected keyboard gives
//!    BASIC by default and holding Select requests the game. With the
//!    keyboard detached, Select reverses this choice. The OS samples
//!    TRIG2 and uses PORTB to select the built-in window. Option can reach
//!    self-test. (Official \[10], consensus \[3]\[6]\[11].)
//!
//!    An external cartridge can also start on the project's open OS
//!    when neither stock OS image is present (ADR-0039 §5, #1843).
//!    A requested built-in boot requires its BASIC or game slice. The
//!    default profile has 64 KiB, the keyboard detached and BASIC disabled
//!    at boot. Hold Option during the firmware sample. Subsequent PORTB
//!    writes still control the physical ROM mapping. (Project policy
//!    \[0] and reference boot inputs \[3]\[9]\[10].)
//!
//!    Reference image identities for these boot paths (SHA-1, \[5]\[6]\[11]):
//!
//!    | Image | SHA-1 |
//!    |---|---|
//!    | XEGS OS rev. 4 | `decde89fbae90adb591ad2fc553d35f49030c129` |
//!    | XEGS combined | `0e0625ab2473f8431640df3ac8af61925760b9b9` |
//!    | XEGS built-in game | `a107db7f16a1129cf9d933c9cf4f013b068c9e82` |
//!    | BASIC A | `70cdf57469a208528f78a14275837352e90e20f1` |
//!    | BASIC B | `7ad88dd99ff4a6ee66f6d162074db6f8bef7a9b6` |
//!    | BASIC C | `3693c9cb9bf3b41bae1150f7a8264992468fc8c0` |
//!
//!    The game slice differs from the standalone Missile Command cartridge
//!    (firmware evidence \[11]).
//!
//! ## Known unknowns
//!
//! - U-3303 — Unused PORTB input decay on unmeasured board variants.
//! - U-3306 — Hardware reset qualification within an XEGS bus slot.
//!
//! ## References
//!
//! 0. [M-A8 epic #1805](https://github.com/Tower-of-Power/topemu/issues/1805),
//!    decisions D1–D5 and D9.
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
//!    `source/memorymanager.cpp:575–603,1465–1520` (priority/float),
//!    `source/pia.cpp:515–548,946–988` (unused inputs),
//!    `source/antic.cpp:81–217,588–666,1691–1722,1861–1867,3118–3122` (reset),
//!    and `source/gtia.cpp:1237–1247,3049–3087,3197–3209` (console).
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
//! 9. Atari, [XL OS Addendum](https://seriouscomputerist.atariverse.com/media/pdf/book/Atari%20XL%20Addendum%20-%20Operating%20System%20Manual.pdf),
//!    ROM mapping and PORTB (PDF pp. 23, 30), and
//!    [800XL Field Service Manual](https://www.atarimania.com/documents/Atari%20800XL%20Service%20manual.pdf),
//!    §1 (power-on and console switches, PDF p. 5).
//! 10. Atari, [XE Game System Owner's Manual](https://media.gamemedium.com/Atari-XEGS-Manual-Consall.pdf),
//!     PDF pp. 17, 21–24 (built-ins and self-test).
//! 11. Avery Lee, Altirra Hardware Reference Manual (2026-01-02), app. F
//!     pp. 519–522 (firmware identities).
//! 12. Ian Chadwick, [Mapping the Atari, revised edition (1985)](https://www.atariarchives.org/mapping/appendix12.php),
//!     app. 12 (HELPFG, PUPBT1–3, OS and self-test).

#![no_std]
#![forbid(unsafe_code)]

mod cartridge;
mod controllers;
pub mod debug;
mod input;
mod machine;
mod run;
mod session;
mod state;
mod video;

pub use controllers::ControllerInput;
pub use input::{ConsoleInput, InputError, KeyboardInput};
pub use machine::{Config, Machine};
pub use run::{A8, A8Ext, FieldTarget, PowerOnError};
pub use session::{A8SessionExt, ConsoleContact, GuestInput, GuestLevel};
pub use state::{Parameters, Scalars};
pub use top_a8::{
    MACHINE_TAG,
    board::BusSample,
    console::ConsoleKey,
    controller::{ControllerChange, ControllerDevice, ControllerKind, Direction, Joystick, Paddle},
    controller_peripherals::xg1::Xg1Levels,
    keyboard::{Key as MatrixKey, Modifier as KeyboardModifier},
    mmu::{Io, Region, RomImages},
    open_os::OPEN_OS,
    profile::{BoardProfile, Boot, LaunchError, Model, VideoStandard},
    xegs::MissingGameRom,
};

/// First Atari XEGS board behavior profile (ADR-0039 §6).
pub const BEHAVIOUR_EPOCH: u16 = 1;
/// Ordering of input, arbitration, bus effects and interrupt sampling.
pub const TIE_REVISION: u16 = 1;
