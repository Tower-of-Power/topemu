// SPDX-License-Identifier: MPL-2.0
//! Atari Jaguar controller ports — standard pad, `ProController`, Team Tap, rotary and mouse on `$F14000`/`$F14002`.
//!
//! # Used in
//!
//! The two 15-pin controller ports of the Atari Jaguar, with or without the CD unit. The decode is
//! part of Jerry's I/O space. Cartridge EEPROM shares bit 0 of `$F14000` and is specified in
//! `crates/top-cart/src/microwire.rs`.
//!
//! # Overview
//!
//! A controller is a switch matrix, not a shift register. The program writes a 4-bit row code per port
//! to `$F14000` and reads the column lines back from `$F14000` and `$F14002`. All inputs are active low.
//! Attached devices are deterministic functions of the row latch and of host input applied at input
//! boundaries. Nothing here runs on a clock of its own.
//!
//! # Register / port map
//!
//! ```text
//! Address  R/W  Bits
//! $F14000  W    b15 joystick output enable, b8 audio enable (owned by the Jerry audio spec),
//!               b7..b4 port 2 row code, b3..b0 port 1 row code
//! $F14000  R    b15..b12 port 2 J15..J12, b11..b8 port 1 J11..J8,
//!               b7..b1 row-latch readback, b0 cartridge EEPROM data out
//! $F14002  R    b4 1 = NTSC, 0 = PAL (board spec), b3 B3, b2 B2 (port 2),
//!               b1 B1, b0 B0 (port 1), b7 reads 0, all other bits read 1
//! ```
//!
//! Standard row codes (the nibble with exactly one zero):
//!
//! ```text
//! Row  Port 1  Port 2  J8/J12   J9/J13  J10/J14  J11/J15  B1/B3   B0/B2
//! 0    $E      $7      Up       Down    Left     Right    A       Pause
//! 1    $D      $B      keypad * 7       4        1        B       C1
//! 2    $B      $D      keypad 0 8       5        2        C       C2 (port 1), C3 (port 2)
//! 3    $7      $E      keypad # 9       6        3        Option  C3 (port 1), C2 (port 2)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Standard pad.** Seventeen buttons (A, B, C, Option, Pause and the 12 keypad keys) plus four
//!    directions, read through the table above. A pressed switch reads 0. C1, C2 and C3 read 1 on a
//!    standard pad. `consensus` \[1\]\[5\].
//! 2. **Read-back.** With a standard row code selected, `$F14002` starts from `$FF6F`, plus `$10` on
//!    NTSC. In the low byte of `$F14000`, the port 1 row clears bit 1, 2 or 3 for rows 1, 2 and 3, and
//!    the port 2 row clears bit 7, 6, 5 or 4 for rows 0 to 3. Port 1 row 0 would clear bit 0, which
//!    carries the EEPROM instead. `single-source (Virtual Jaguar)` \[1\]. MAME returns a fixed low byte \[5\].
//!    Word writes are the defined access. A byte write replaces only its half of the row latch (bit 15
//!    and audio enable in the high byte, row codes in the low byte); Virtual Jaguar instead stores the
//!    byte as a whole word \[8\], which is not adopted (`U-2872`).
//! 3. **Output disable.** With bit 15 of the last write clear, every J line reads 1 and `$F14002` reads
//!    its base value (no buttons), whatever the row codes. The EEPROM bit still works.
//!    `single-source (Virtual Jaguar)` \[1\].
//! 4. **Other row codes.** Without a Team Tap, any code other than the four standard ones selects
//!    nothing on that port: all its lines read 1. MAME instead combines every row whose select bit is
//!    low, and the Atari manual warns that sockets 1 to 3 may echo socket 0 on hardware.
//!    `single-source (Virtual Jaguar)` \[1\]\[4\]\[5\], `U-2872`.
//! 5. **`ProController`.** It has no identifier and no new register. Its extra controls are wired in
//!    parallel with keypad switches: **X = 9, Y = 8, Z = 7, L = 4, R = 6**. Pressing either the extra
//!    button or the keypad key produces the same bit, and a program cannot tell them apart. The model
//!    therefore is a standard pad whose host mapping feeds those five keypad positions. `official`
//!    (Atari SDK header and developer newsletter, as quoted in \[4\] §9), `consensus` with \[3\].
//! 6. **Team Tap.** The adapter decodes all 16 row codes of a port into four sockets of four rows each.
//!    Each socket holds an ordinary pad, which only ever sees standard row codes:
//!
//!    ```text
//!    Socket   Port 1 codes for rows 0,1,2,3   Port 2 codes for rows 0,1,2,3
//!    0        $E $D $B $7                     $7 $B $D $E
//!    1        $0 $1 $2 $3                     $0 $8 $4 $C
//!    2        $4 $5 $6 $8                     $2 $A $6 $1
//!    3        $9 $A $C $F                     $9 $5 $3 $F
//!    ```
//!
//!    The port 2 code is the port 1 code with its four bits reversed. The tap is detected at socket 3,
//!    row 1: C1 (`B0` port 1, `B2` port 2) reads 0, because only the tap fits that diode. Port 1 uses
//!    code `$A`, port 2 code `$5`. Note that `$F` selects socket 3 row 3 on a tapped port. A tap may be
//!    on either port or both, so there are up to eight pads. Only standard pads and `ProController`s are
//!    modelled behind it. An empty socket reads all ones, like an empty port. The diode belongs to the
//!    adapter's socket 3 wiring here, so detection reads 0 whether or not a pad is in socket 3 or any
//!    other socket. `single-source (Virtual Jaguar)` for the empty-socket cases. `official` (Atari Technical Reference, table reproduced in \[4\] §3),
//!    `consensus` with \[1\].
//! 7. **Rotary.** A pad in which the row 0 Up and Down switches are gone, so J8/J12 and J9/J13 always
//!    read 1 in row 0, and Left and Right carry the two
//!    phases of an encoder: phase A on J10/J14, phase B on J11/J15. The register bit equals the pin
//!    level (0 = low). Rows 1 to 3 are a normal pad. Levels (A, B), turning anticlockwise, step
//!    (0,0) → (1,0) → (1,1) → (0,1); clockwise runs the sequence backwards. Offered on both ports.
//!    `official` for wiring and sequence (as quoted in \[2\]).
//! 8. **Quadrature timing.** The encoder is clocked by the program's polling, not by time, so replay is
//!    exact. Any write to `$F14000` (word, long or byte) arms the port. The next read of `$F14000` (word,
//!    the first word of a long, or either byte) that the device can see moves it **at most one state**
//!    toward the queued motion, then returns the new phase, and disarms. Reads and writes of `$F14002`
//!    neither arm, advance nor disarm, so a program that only polls `$F14002` sees no motion. A rotary
//!    sees only a read with its own port on row 0; other reads leave it armed. Further reads without a
//!    write return the same phase. The arm flag is one for both ports and is cleared when at least one
//!    attached device saw the read. The device takes host motion as a whole number of states (one per
//!    count; any sensitivity scaling is the frontend's, before the input is recorded) and adds it to a
//!    signed queue clamped to ±64. The rest phase after insertion or reset is (1,1), which reads as an
//!    idle pad. `single-source (Virtual Jaguar)` \[2\]\[6\]\[8\], `U-2873`.
//! 9. **Rotary identity.** Many real rotaries answer C2 C3 = 1 1 like a plain pad. That is the default.
//!    A rotary fitted with the identifying diode answers C3 = 0: `$F14002` bit 0 in row 3 on port 1,
//!    bit 2 in row 2 on port 2. `single-source (Virtual Jaguar)` \[2\]\[6\].
//! 10. **Mouse (port 2 only).** An Atari ST or Amiga mouse through a passive adapter. The adapter is not
//!     connected to the row lines, so its state appears **in every row, including unused codes**. Motion
//!     bits replace nothing: they are `ANDed` onto J12 to J15. Left button pulls `B3` (bit 3) low, so it
//!     reads as A, B, C and Option in rows 0 to 3. Right button pulls `B2` (bit 2) low, so it reads as
//!     Pause and as a change of controller type. Keypad "presses" seen in rows 1 to 3 while moving are
//!     correct behaviour. With output disabled (note 3) the mouse is not visible either.
//!
//!     ```text
//!     Wiring                        XA   XB   YA   YB   ($F14000 bit)
//!     ST mouse, ST adapter          13   12   14   15
//!     Amiga mouse, Amiga adapter    13   12   15   14
//!     Amiga mouse, ST adapter       13   15   12   14
//!     ```
//!
//!     Each axis uses the encoder of note 8. A leading B (the increasing sequence of note 7) means right
//!     on X and down on Y. An armed read with any standard port 2 row advances both axes once.
//!     `single-source (Virtual Jaguar)` \[2\]\[7\], `U-2873`.
//! 11. **Insertion and removal.** The console has no presence line and raises no interrupt for a
//!     controller. An empty port reads exactly like an idle standard pad: all lines 1. The program only
//!     learns of a change from what later reads return (input, Team Tap diode, mouse or rotary bits).
//!     `consensus` \[1\]\[5\]. Electrical behaviour while the plug moves is not modelled (`U-2876`).
//! 12. **Emulated insertion edge (project policy).** Connecting, removing or changing the device of a
//!     port or tap socket is an input event. It takes effect only at an input boundary, is recorded in
//!     movies at that position, and takes effect before the first guest access after it. The edge
//!     releases all switches of the affected device and resets its own state (encoder to (1,1), queue
//!     and remainder empty, unarmed). The row latch is console state and does not change. The set of
//!     connected devices and each device's dynamic state are part of the savestate, so loading a state
//!     restores them. A load is not an insertion edge.
//! 13. **Out of scope.** The bank-switching analogue, driving and 6D controllers, the light gun and the
//!     early-board paddle ADC are not part of this slice. Their ports of call are C2 C3 = 0 1
//!     (bank switching) and Tom's light-pen latch \[2\].
//!
//! # Interface for implementers
//!
//! A port is configured as empty, standard pad (host mapping may add the `ProController` controls), Team
//! Tap with four sockets, rotary, or (port 2 only) mouse with one of the three wirings. The module takes
//! the NTSC/PAL bit from the board and the EEPROM data-out bit from the cartridge, and returns the two
//! 16-bit words. Byte accesses see the matching half of the word.
//!
//! # Test vectors
//!
//! - Idle pad, NTSC, write `$81FE`: `$F14002` = `$FF7F`; `$F14000` high byte `$FF`.
//! - A held on port 1, write `$81FE`: `$F14002` = `$FF7D`.
//! - Keypad 9 and `ProController` X give the same words for every row code.
//! - Tap on port 1, write `$81FA`: `$F14002` bit 0 = 0. Without a tap it is 1.
//! - Rotary on port 1, one anticlockwise state queued from rest, write `$81FE`, read twice: J10, J11 give
//!   (0,1) on both reads.
//! - Mouse with left button held: `$F14002` bit 3 = 0 for port 2 row codes `$7`, `$B`, `$D`, `$E`, `$F`.
//!
//! # Known unknowns
//!
//! Sub-range `U-2872..U-2879`, shared with the cartridge spec.
//!
//! - `U-2872` — lines read for non-standard and multiple-row codes, with and without a Team Tap.
//! - `U-2873` — real mouse and rotary timing, rest position, and a program that polls without writing.
//! - `U-2876` — reads during plug insertion and removal.
//!
//! # References
//!
//! `VJ` is [Virtual Jaguar libretro v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e).
//!
//! \[1\] `VJ`, `src/jerry/joystick.c:23-63`, `:106-133`, `:159-344`; `src/jerry/joystick.h:16-63`.
//!
//! \[2\] `VJ`, `src/jerry/inputdev.h` (header comment and emission rule); `src/jerry/inputdev.c:51-55`,
//! `:588-752`, `:845-1016`.
//!
//! \[3\] `VJ`, `libretro.c:4540-4560` (`ProController` mapping).
//!
//! \[4\] `VJ`, `docs/teamtap-procontroller-spike.md` §3 and §9, which quotes the Atari Jaguar Technical
//! Reference (26 April 1995, "4-Player Adaptor"), the Atari SDK `JAGUAR.INC` of 8 August 1995 and Jaguar
//! Developer Weekly of 11 August 1995. The Atari documents were not read directly.
//!
//! \[5\] MAME `492ba87b59b1c76884736f05c209c36cf4d59270`, `src/mame/atari/jaguar.cpp:664-735`,
//! `:1525-1600`.
//!
//! \[6\] `VJ`, `src/jerry/quadrature.h` and `src/jerry/quadrature.c:10-87`.
//!
//! \[7\] `VJ`, `docs/jaguar-mouse-adapter-mapping.md` §4 to §7.
//!
//! \[8\] `VJ`, `src/jerry/jerry.c:542-552`, `:611-614`, `:698-703`, `:805-810`.

use super::{bus::Beat, device::Device};
use top_state::Pod;
use top_time::JagStandard;

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JPRT", [5, 0, 0, 0]);

/// Standard pad switches in row order. Bits 0 to 3 of each row are the
/// four J lines, bit 4 is A/B/C/Option, and bit 5 is Pause on row zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub rows: [u8; 4],
}

/// Empty-port board interface for #642. Ports have neither a bus initiator
/// nor IRQ. Host input is applied before tied MMIO, through this adapter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct Ports {
    #[id(1)]
    row: u16,
}

impl Device for Ports {
    fn reset(&mut self) {
        *self = Self::default();
    }
}

impl Ports {
    // #642 installs the switch matrix and retains it in the port chunk.
    #[expect(clippy::unused_self, reason = "dormant standard pad seam for #642")]
    pub fn set_pad(&mut self, _port: u8, _pad: Pad) {}

    pub fn access(
        &mut self,
        beat: Beat,
        write: bool,
        region: JagStandard,
        eeprom_do: bool,
    ) -> Option<u64> {
        if write {
            if beat.addr & !1 == 0xf1_4000 {
                let (data, mask) = beat.word();
                self.row = self.row & !mask | data;
            }
            return None;
        }
        let value = if beat.addr & !1 == 0xf1_4000 {
            let code = self.row.to_le_bytes()[0];
            let mut rows = 0xff;
            if self.row & 0x8000 != 0 {
                for (port, codes) in [[0xe, 0xd, 0xb, 7], [7, 0xb, 0xd, 0xe]].iter().enumerate() {
                    if let Some(row) = codes.iter().position(|&x| x == (code >> (port * 4)) & 15) {
                        rows &= !(1 << if port == 0 { row } else { 7 - row });
                    }
                }
            }
            0xff00 | u16::from(rows & 0xfe | u8::from(eeprom_do))
        } else {
            0xff6f | if region == JagStandard::Ntsc { 0x10 } else { 0 }
        };
        Some(beat.select_word(value))
    }
}
