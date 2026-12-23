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
//!     Because the arm flag of note 8 is shared, any edge disarms it, so an encoder on the other port
//!     waits for the next write too.
//! 13. **Out of scope.** The bank-switching analogue, driving and 6D controllers, the light gun and the
//!     early-board paddle ADC are not part of this slice. Their ports of call are C2 C3 = 0 1
//!     (bank switching) and Tom's light-pen latch \[2\].
//!
//! # Interface for implementers
//!
//! A port is configured as empty, standard pad (host mapping may add the `ProController` controls), Team
//! Tap with four sockets, rotary (with or without the identifying diode), or (port 2 only) mouse with one
//! of the three wirings: the [`Controller`] codes. The module takes the NTSC/PAL bit from the board and
//! the EEPROM data-out bit from the cartridge, and returns the two 16-bit words. Byte accesses see the
//! matching half of the word.
//!
//! Host input reaches a standard pad as `HostEventKind::Pad` (directions,
//! libretro A, B and Y as A, B and C, Select as Option, Start as Pause,
//! libretro X, L, R, L2 and R2 as `ProController` X, Y, Z, L and R) and
//! `HostEventKind::AtariKeypad` (the twelve keys). Each event replaces its
//! own switches and leaves the other group held; the `ProController`
//! switches are held apart from the keypad and merged in the matrix.
//! `HostEventKind::TapPad` and `JagTapKeypad` do the same for a tap socket
//! (socket 0 is also what the port events reach). `HostEventKind::Mouse`
//! carries encoder motion: `+dx` is right (clockwise on a rotary), `+dy` is
//! up. `JagAttach` and `JagTapSocket` are the insertion edges of note 12.
//! A tap starts with a pad in all four sockets. Input for an empty port or
//! socket, or for a device without that control, is dropped.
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
pub(super) const VERSION: u16 = 3;

/// Row codes of port 1 and port 2 for matrix rows 0 to 3 (note 4: any other
/// code selects nothing without a Team Tap).
const ROW_CODES: [[u8; 4]; 2] = [[0xe, 0xd, 0xb, 0x7], [0x7, 0xb, 0xd, 0xe]];

/// Port 1 row codes of the four Team Tap sockets (note 6). Port 2 uses the
/// same codes with their four bits reversed.
const TAP_CODES: [[u8; 4]; 4] = [
    [0xe, 0xd, 0xb, 0x7],
    [0x0, 0x1, 0x2, 0x3],
    [0x4, 0x5, 0x6, 0x8],
    [0x9, 0xa, 0xc, 0xf],
];

/// Levels of encoder phases A and B by position, in the increasing order of
/// note 7. A set bit of `PHASE_A` or `PHASE_B` is a high pin.
const PHASE_A: u8 = 0b0110;
const PHASE_B: u8 = 0b1100;
/// Position (1,1), which reads as an idle pad (note 8).
const REST: u8 = 2;
/// Encoder states the queue holds in either direction.
const QUEUE_LIMIT: i8 = 64;

/// Register bits of XA, XB, YA and YB per mouse wiring (note 10).
const MOUSE_WIRING: [[u8; 4]; 3] = [[13, 12, 14, 15], [13, 12, 15, 14], [13, 15, 12, 14]];

/// What is plugged into a port. The discriminants are the guest device codes
/// of movies, journals and savestates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Controller {
    Empty = 0,
    /// Standard pad or `ProController` (note 5).
    #[default]
    Pad = 1,
    TeamTap = 2,
    /// Rotary that answers like a plain pad (note 9).
    Rotary = 3,
    /// Rotary with the identifying diode.
    RotaryId = 4,
    /// Atari ST mouse on an ST adapter. The mice fit port 2 only.
    MouseSt = 5,
    /// Amiga mouse on an Amiga adapter.
    MouseAmiga = 6,
    /// Amiga mouse on an ST adapter.
    MouseAmigaSt = 7,
}

impl Controller {
    pub const ALL: [Self; 8] = [
        Self::Empty,
        Self::Pad,
        Self::TeamTap,
        Self::Rotary,
        Self::RotaryId,
        Self::MouseSt,
        Self::MouseAmiga,
        Self::MouseAmigaSt,
    ];

    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }

    /// Whether port 0 (the console's port 1) or 1 takes this device.
    #[must_use]
    pub const fn fits(self, port: u8) -> bool {
        port == 1 || port == 0 && !self.is_mouse()
    }

    const fn is_mouse(self) -> bool {
        matches!(self, Self::MouseSt | Self::MouseAmiga | Self::MouseAmigaSt)
    }

    const fn is_rotary(self) -> bool {
        matches!(self, Self::Rotary | Self::RotaryId)
    }
}

/// Pad switches in row order. Bits 0 to 3 of each row are the
/// four J lines, bit 4 is A/B/C/Option, and bit 5 is Pause on row zero.
/// A set bit means the switch is pressed. Rows 1 to 3 carry the keypad on
/// their J lines: `* 7 4 1`, `0 8 5 2` and `# 9 6 3` from bit 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub rows: [u8; 4],
    /// `ProController` X, Y, Z, L and R from bit 0, wired in parallel with
    /// keypad 9, 8, 7, 4 and 6 (note 5).
    pub pro: u8,
}

impl Pad {
    /// Switches the matrix has in each row.
    const FITTED: [u8; 4] = [0x3f, 0x1f, 0x1f, 0x1f];
    /// Matrix row and J line of each `ProController` switch.
    const PRO: [(usize, u8); 5] = [(3, 1), (2, 1), (1, 1), (1, 2), (3, 2)];

    fn fitted(self) -> Self {
        Self {
            rows: core::array::from_fn(|row| self.rows[row] & Self::FITTED[row]),
            pro: self.pro & 0x1f,
        }
    }

    /// The closed switches of one row, keypad aliases included.
    fn switches(self, row: usize) -> u8 {
        Self::PRO
            .iter()
            .enumerate()
            .filter(|&(bit, &(at, _))| at == row && self.pro & (1 << bit) != 0)
            .fold(self.rows[row], |switches, (_, &(_, line))| {
                switches | 1 << line
            })
    }
}

/// One port: the device, its held switches and its encoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Port {
    #[id(1)]
    device: u8,
    /// Occupied Team Tap sockets.
    #[id(2)]
    sockets: u8,
    /// Matrix rows per socket. A device without a tap uses socket 0.
    #[id(3)]
    rows: [[u8; 4]; 4],
    #[id(4)]
    pro: [u8; 4],
    /// Held mouse buttons: left, right.
    #[id(5)]
    buttons: u8,
    /// Encoder positions of X (or the rotary) and Y.
    #[id(6)]
    phase: [u8; 2],
    /// States still to move, positive toward increasing positions.
    #[id(7)]
    queue: [i8; 2],
}

impl Default for Port {
    fn default() -> Self {
        Self::new(Controller::Pad)
    }
}

impl Port {
    fn new(controller: Controller) -> Self {
        Self {
            device: controller as u8,
            sockets: if controller == Controller::TeamTap {
                0xf
            } else {
                0
            },
            rows: [[0; 4]; 4],
            pro: [0; 4],
            buttons: 0,
            phase: [REST; 2],
            queue: [0; 2],
        }
    }

    fn controller(&self) -> Controller {
        Controller::from_code(self.device).unwrap_or(Controller::Empty)
    }

    /// Whether a pad is there to take switches.
    fn has_pad(&self, socket: u8) -> bool {
        match self.controller() {
            Controller::Pad | Controller::Rotary | Controller::RotaryId => socket == 0,
            Controller::TeamTap => socket < 4 && self.sockets & (1 << socket) != 0,
            _ => false,
        }
    }

    fn pad(&self, socket: u8) -> Pad {
        let socket = usize::from(socket);
        // Slices: `Pod::get` shadows `get` on arrays.
        match (
            self.rows.as_slice().get(socket),
            self.pro.as_slice().get(socket),
        ) {
            (Some(&rows), Some(&pro)) => Pad { rows, pro },
            _ => Pad::default(),
        }
    }

    fn set_pad(&mut self, socket: u8, pad: Pad) {
        if !self.has_pad(socket) {
            return;
        }
        let mut pad = pad.fitted();
        // The encoder takes the place of the row zero directions.
        if self.controller().is_rotary() {
            pad.rows[0] &= !0x0f;
        }
        self.rows[usize::from(socket)] = pad.rows;
        self.pro[usize::from(socket)] = pad.pro;
    }

    /// Move an axis at most one state toward its queued motion.
    fn step(&mut self, axis: usize) {
        let by = self.queue[axis].signum();
        self.queue[axis] -= by;
        // Three forward is one back, modulo the four positions.
        let forward = match by {
            1 => 1,
            -1 => 3,
            _ => 0,
        };
        self.phase[axis] = (self.phase[axis] + forward) % 4;
    }

    fn level(&self, axis: usize, phase: u8) -> bool {
        phase & (1 << self.phase[axis]) != 0
    }

    fn valid(&self, port: u8) -> bool {
        let Some(controller) = Controller::from_code(self.device) else {
            return false;
        };
        let tap = controller == Controller::TeamTap;
        let switches = (0..4).all(|socket| {
            let pad = self.pad(socket);
            let mut held = *self;
            held.set_pad(socket, pad);
            held.pad(socket) == pad && (self.has_pad(socket) || pad == Pad::default())
        });
        let axes = if controller.is_mouse() {
            2
        } else {
            usize::from(controller.is_rotary())
        };
        controller.fits(port)
            && self.sockets <= 0xf
            && (tap || self.sockets == 0)
            && switches
            && self.buttons <= if controller.is_mouse() { 3 } else { 0 }
            && self.phase.iter().all(|&phase| phase < 4)
            && self
                .queue
                .iter()
                .all(|queue| (-QUEUE_LIMIT..=QUEUE_LIMIT).contains(queue))
            && (axes..2).all(|axis| self.phase[axis] == REST && self.queue[axis] == 0)
    }
}

/// The controller ports: the program's row latch and the attached devices.
/// Ports have neither a bus initiator nor IRQ. Host input is applied at
/// input boundaries, before tied MMIO.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[retired(2, 3)]
pub(super) struct Ports {
    #[id(1)]
    row: u16,
    /// Set by a `$F14000` write; the next read an encoder sees moves it.
    #[id(4)]
    armed: bool,
    #[id(5)]
    jacks: [Port; 2],
}

impl Default for Ports {
    /// Power-on state with the default pads.
    fn default() -> Self {
        Self {
            // Reset disables the row drivers, `JOYSTICK` bit 15 (Jerry note 30).
            row: 0,
            // Nothing has written `$F14000` yet (note 8).
            armed: false,
            // A pad in each port with every switch released.
            jacks: [Port::new(Controller::Pad); 2],
        }
    }
}

/// A controller jack observed without polling or advancing its encoders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortView {
    pub device: Controller,
    pub sockets: u8,
    pub pads: [Pad; 4],
    pub buttons: u8,
    pub phase: [u8; 2],
    pub queued: [i8; 2],
}

impl Ports {
    pub(super) fn view(&self, region: JagStandard) -> (u16, [u16; 2], [PortView; 2]) {
        let (joy, buttons) = self.words(region);
        let ports = self.jacks.each_ref().map(|port| PortView {
            device: port.controller(),
            sockets: (0..4).fold(0, |mask, socket| {
                mask | (u8::from(port.has_pad(socket)) << socket)
            }),
            pads: [0, 1, 2, 3].map(|socket| port.pad(socket)),
            buttons: port.buttons,
            phase: port.phase,
            queued: port.queue,
        });
        (self.row, [joy, buttons], ports)
    }
}

impl Device for Ports {
    /// Reset clears the console's latch and rests the encoders. Switches the
    /// player holds stay held.
    fn reset(&mut self) {
        self.row = 0;
        self.armed = false;
        for port in &mut self.jacks {
            port.phase = [REST; 2];
            port.queue = [0; 2];
        }
    }
}

impl Ports {
    fn port(&self, port: u8) -> Option<&Port> {
        self.jacks.as_slice().get(usize::from(port))
    }

    fn port_mut(&mut self, port: u8) -> Option<&mut Port> {
        self.jacks.as_mut_slice().get_mut(usize::from(port))
    }

    pub fn controller(&self, port: u8) -> Controller {
        self.port(port).map_or(Controller::Empty, Port::controller)
    }

    /// Plug `controller` into port 0 or 1 (note 12). Plugging in the device
    /// already there is no edge. False when the port does not take it.
    pub fn attach(&mut self, port: u8, controller: Controller) -> bool {
        if !controller.fits(port) {
            return false;
        }
        let index = usize::from(port);
        if self.jacks[index].controller() != controller {
            self.jacks[index] = Port::new(controller);
            self.armed = false;
        }
        true
    }

    /// Plug or unplug the pad of one tap socket. False without a tap.
    pub fn attach_socket(&mut self, port: u8, socket: u8, connected: bool) -> bool {
        let Some(port) = self.jacks.as_mut_slice().get_mut(usize::from(port)) else {
            return false;
        };
        if port.controller() != Controller::TeamTap || socket >= 4 {
            return false;
        }
        if (port.sockets & (1 << socket) != 0) != connected {
            port.sockets ^= 1 << socket;
            port.rows[usize::from(socket)] = [0; 4];
            port.pro[usize::from(socket)] = 0;
            self.armed = false;
        }
        true
    }

    /// Occupied tap sockets of a port, one bit each.
    pub fn sockets(&self, port: u8) -> u8 {
        self.port(port).map_or(0, |port| port.sockets)
    }

    /// Replace the switches of a pad. Without a pad there, nothing happens.
    pub fn set_pad(&mut self, port: u8, socket: u8, pad: Pad) {
        if let Some(port) = self.port_mut(port) {
            port.set_pad(socket, pad);
        }
    }

    pub fn pad(&self, port: u8, socket: u8) -> Pad {
        self.port(port)
            .map_or_else(Pad::default, |port| port.pad(socket))
    }

    /// Queue encoder motion in whole states: `dx` right (clockwise), `dy` up.
    pub fn motion(&mut self, port: u8, dx: i32, dy: i32) {
        let Some(port) = self.port_mut(port) else {
            return;
        };
        let controller = port.controller();
        // Right and down increase a mouse axis; a rotary's increasing order
        // is anticlockwise (notes 7 and 10).
        let states = if controller.is_mouse() {
            [dx, dy.saturating_neg()]
        } else if controller.is_rotary() {
            [dx.saturating_neg(), 0]
        } else {
            return;
        };
        for (queue, states) in port.queue.iter_mut().zip(states) {
            let limit = i32::from(QUEUE_LIMIT);
            let total = i32::from(*queue)
                .saturating_add(states)
                .clamp(-limit, limit);
            *queue = i8::try_from(total).unwrap_or_default();
        }
    }

    /// Replace the held mouse buttons: bit 0 left, bit 1 right.
    pub fn set_mouse_buttons(&mut self, port: u8, buttons: u8) {
        if let Some(port) = self.port_mut(port)
            && port.controller().is_mouse()
        {
            port.buttons = buttons & 3;
        }
    }

    /// True when every port holds a state its device can reach.
    pub fn valid(&self) -> bool {
        (0..2)
            .zip(&self.jacks)
            .all(|(index, port)| port.valid(index))
    }

    /// The row code of a port, and its matrix row when it is a standard one.
    fn selected(&self, port: usize) -> (u8, Option<usize>) {
        let code = (self.row.to_le_bytes()[0] >> (4 * port)) & 15;
        (code, ROW_CODES[port].iter().position(|&x| x == code))
    }

    /// Clock the encoders that see an armed `$F14000` read (note 8).
    fn poll_encoders(&mut self) {
        if !self.armed || self.row & 0x8000 == 0 {
            return;
        }
        for index in 0..2 {
            let row = self.selected(index).1;
            let port = &mut self.jacks[index];
            let controller = port.controller();
            let axes = match row {
                Some(_) if controller.is_mouse() => 2,
                Some(0) if controller.is_rotary() => 1,
                _ => continue,
            };
            for axis in 0..axes {
                port.step(axis);
            }
            // The shared flag was tested on entry, so both ports move.
            self.armed = false;
        }
    }

    /// The words at `$F14000` and `$F14002`, before the EEPROM bit.
    fn words(&self, region: JagStandard) -> (u16, u16) {
        let mut lines = 0xff_u8;
        let mut select = 0xff_u8;
        let mut buttons: u16 = if region == JagStandard::Ntsc {
            0xff7f
        } else {
            0xff6f
        };
        // Bit 15 of the latch enables the output drivers (note 3).
        if self.row & 0x8000 != 0 {
            for (index, port) in self.jacks.iter().enumerate() {
                let (code, standard) = self.selected(index);
                if let Some(row) = standard {
                    select &= !(1 << if index == 0 { row } else { 7 - row });
                }
                let (pressed, pulled) = Self::read_port(port, index, code, standard);
                lines &= !(pressed << (4 * index));
                buttons &= !(u16::from(pulled) << (2 * index));
            }
        }
        (u16::from(lines) << 8 | u16::from(select), buttons)
    }

    /// The J lines a port pulls low (bits 0 to 3), and its button lines:
    /// bit 0 is B0/B2, bit 1 is B1/B3.
    fn read_port(port: &Port, index: usize, code: u8, standard: Option<usize>) -> (u8, u8) {
        // Matrix bit 4 pulls B1/B3, bit 5 pulls B0/B2.
        let matrix = |switches: u8| {
            (
                switches & 15,
                ((switches >> 4) & 1) << 1 | ((switches >> 5) & 1),
            )
        };
        match port.controller() {
            Controller::Empty => (0, 0),
            Controller::Pad => standard.map_or((0, 0), |row| matrix(port.pad(0).switches(row))),
            controller @ (Controller::Rotary | Controller::RotaryId) => {
                let Some(row) = standard else {
                    return (0, 0);
                };
                let (mut pressed, mut pulled) = matrix(port.pad(0).switches(row));
                if row == 0 {
                    pressed = u8::from(!port.level(0, PHASE_A)) << 2
                        | u8::from(!port.level(0, PHASE_B)) << 3;
                }
                // C3 = 0 is the rotary's identity (note 9).
                if controller == Controller::RotaryId && row == 3 - index {
                    pulled |= 1;
                }
                (pressed, pulled)
            }
            Controller::TeamTap => {
                let wired = if index == 0 {
                    code
                } else {
                    code.reverse_bits() >> 4
                };
                let found = (0..4).zip(TAP_CODES).find_map(|(socket, codes)| {
                    let row = codes.iter().position(|&x| x == wired)?;
                    Some((socket, row))
                });
                found.map_or((0, 0), |(socket, row)| {
                    let (pressed, pulled) = matrix(port.pad(socket).switches(row));
                    // The adapter's diode: C1 of socket 3 reads 0.
                    (pressed, pulled | u8::from(socket == 3 && row == 1))
                })
            }
            mouse @ (Controller::MouseSt | Controller::MouseAmiga | Controller::MouseAmigaSt) => {
                let wiring = MOUSE_WIRING[mouse as usize - Controller::MouseSt as usize];
                let levels = [(0, PHASE_A), (0, PHASE_B), (1, PHASE_A), (1, PHASE_B)];
                // The mouse ignores the row lines. Its pins are port 2's
                // J12 to J15, register bits 12 to 15.
                let pressed = wiring
                    .iter()
                    .zip(levels)
                    .filter(|&(_, (axis, phase))| !port.level(axis, phase))
                    .fold(0, |lines, (&bit, _)| lines | 1 << (bit - 12));
                // Left pulls B3, right pulls B2.
                let pulled = (port.buttons & 1) << 1 | (port.buttons >> 1) & 1;
                (pressed, pulled)
            }
        }
    }

    pub fn access(
        &mut self,
        beat: Beat,
        write: bool,
        region: JagStandard,
        eeprom_do: bool,
    ) -> Option<u64> {
        let low_word = beat.addr & !1 == 0xf1_4000;
        if write {
            if low_word {
                let (data, mask) = beat.word();
                self.row = self.row & !mask | data;
                self.armed = true;
            }
            return None;
        }
        if low_word {
            self.poll_encoders();
        }
        let (rows, buttons) = self.words(region);
        let value = if low_word {
            // Bit 0 is the cartridge EEPROM data out, not a row latch bit.
            // It reads 1 while no EEPROM drives it.
            rows & !1 | u16::from(eeprom_do)
        } else {
            buttons
        };
        Some(beat.select_word(value))
    }
}

#[cfg(test)]
mod tests {
    use super::super::bus::Target;
    use super::*;

    fn beat(addr: u32, len: u8, data: [u8; 2]) -> Beat {
        Beat {
            addr,
            target: Target::Asic,
            len,
            lanes: 0xc0,
            byte_enable: u8::MAX,
            data: [data[0], data[1], 0, 0, 0, 0, 0, 0],
        }
    }

    fn write(ports: &mut Ports, word: u16) {
        let beat = beat(0xf1_4000, 2, word.to_be_bytes());
        ports.access(beat, true, JagStandard::Ntsc, true);
    }

    fn read(ports: &mut Ports, addr: u32) -> u64 {
        let beat = beat(addr, 2, [0; 2]);
        ports.access(beat, false, JagStandard::Ntsc, true).unwrap()
    }

    /// Both words with one switch held on `port`, for matrix row `row`.
    fn scan(port: u8, row: usize, switch: u8) -> (u64, u64) {
        let mut rows = [0; 4];
        rows[row] = 1 << switch;
        let mut ports = Ports::default();
        ports.set_pad(port, 0, Pad { rows, pro: 0 });
        // The other port selects no row.
        let code = u16::from(ROW_CODES[usize::from(port)][row]);
        let codes = if port == 0 {
            0xf0 | code
        } else {
            code << 4 | 0x0f
        };
        write(&mut ports, 0x8100 | codes);
        (read(&mut ports, 0xf1_4000), read(&mut ports, 0xf1_4002))
    }

    #[test]
    fn every_switch_on_both_ports_reads_low_on_its_line() {
        // Low byte of $F14000 per port and row. Port 1 row 0 has EEPROM DO.
        let latch: [[u64; 4]; 2] = [[0xff, 0xfd, 0xfb, 0xf7], [0x7f, 0xbf, 0xdf, 0xef]];
        for port in 0..2u8 {
            for (row, &low) in latch[usize::from(port)].iter().enumerate() {
                for line in 0..4u8 {
                    let j = 1u64 << (8 + 4 * port + line);
                    assert_eq!(scan(port, row, line), (0xff00 & !j | low, 0xff7f));
                }
                let button = 1u64 << (1 + 2 * port);
                assert_eq!(scan(port, row, 4), (0xff00 | low, 0xff7f & !button));
            }
            let pause = 1u64 << (2 * port);
            let low = latch[usize::from(port)][0];
            assert_eq!(scan(port, 0, 5), (0xff00 | low, 0xff7f & !pause));
        }
    }

    #[test]
    fn disabled_outputs_and_other_row_codes_select_nothing() {
        let held = Pad {
            rows: Pad::FITTED,
            pro: 0x1f,
        };
        let mut ports = Ports::default();
        ports.set_pad(0, 0, held);
        ports.set_pad(1, 0, held);
        // No row, several low bits, and standard codes with output disabled.
        for code in [0x81ff, 0x8100, 0x8133, 0x007e, 0x017e] {
            write(&mut ports, code);
            assert_eq!(read(&mut ports, 0xf1_4000), 0xffff, "{code:04x}");
            assert_eq!(read(&mut ports, 0xf1_4002), 0xff7f, "{code:04x}");
        }
        // PAL clears the region bit, and EEPROM DO works while disabled.
        let pal = ports.access(beat(0xf1_4002, 2, [0; 2]), false, JagStandard::Pal, true);
        assert_eq!(pal, Some(0xff6f));
        let low = ports.access(beat(0xf1_4000, 2, [0; 2]), false, JagStandard::Ntsc, false);
        assert_eq!(low, Some(0xfffe));
    }

    #[test]
    fn spec_vector_and_byte_writes_replace_half_of_the_latch() {
        let mut ports = Ports::default();
        ports.set_pad(
            0,
            0,
            Pad {
                rows: [0x10, 0, 0, 0],
                pro: 0,
            },
        );
        write(&mut ports, 0x81fe);
        assert_eq!(read(&mut ports, 0xf1_4002), 0xff7d);
        let off = beat(0xf1_4000, 1, [0x01, 0]);
        ports.access(off, true, JagStandard::Ntsc, true);
        assert_eq!(read(&mut ports, 0xf1_4002), 0xff7f);
        let on = beat(0xf1_4000, 1, [0x81, 0]);
        ports.access(on, true, JagStandard::Ntsc, true);
        assert_eq!(read(&mut ports, 0xf1_4002), 0xff7d);
    }

    #[test]
    fn reset_clears_the_latch_and_keeps_held_switches() {
        let mut ports = Ports::default();
        ports.set_pad(
            1,
            0,
            Pad {
                rows: [0x3f, 0xff, 0, 0],
                pro: 0,
            },
        );
        write(&mut ports, 0x8100);
        ports.reset();
        assert_eq!(ports.row, 0);
        assert_eq!(ports.pad(1, 0).rows, [0x3f, 0x1f, 0, 0]);
        assert!(ports.valid());
    }

    /// Select `codes` with output enabled and read both words.
    fn poll(ports: &mut Ports, codes: u8) -> (u64, u64) {
        write(ports, 0x8100 | u16::from(codes));
        (read(ports, 0xf1_4000), read(ports, 0xf1_4002))
    }

    /// Levels of two J lines of `$F14000`, given their register bits.
    fn pins(word: u64, a: u8, b: u8) -> (u64, u64) {
        (word >> a & 1, word >> b & 1)
    }

    #[test]
    fn procontroller_switches_read_as_their_keypad_keys() {
        // X, Y, Z, L, R and the keypad row and J line of 9, 8, 7, 4, 6.
        for (bit, row, line) in [(0, 3, 1), (1, 2, 1), (2, 1, 1), (3, 1, 2), (4, 3, 2)] {
            for port in 0..2 {
                let mut keypad = Pad::default();
                keypad.rows[row] = 1 << line;
                let mut extra = Ports::default();
                extra.set_pad(
                    port,
                    0,
                    Pad {
                        rows: [0; 4],
                        pro: 1 << bit,
                    },
                );
                let mut key = Ports::default();
                key.set_pad(port, 0, keypad);
                for code in 0..=u8::MAX {
                    assert_eq!(poll(&mut extra, code), poll(&mut key, code));
                }
            }
        }
    }

    #[test]
    fn a_tap_reads_its_sockets_and_diode() {
        let mut ports = Ports::default();
        // Spec vector: the diode exists only with a tap.
        assert_eq!(poll(&mut ports, 0xfa).1 & 1, 1);
        for port in 0..2 {
            assert!(ports.attach(port, Controller::TeamTap));
        }
        assert_eq!(poll(&mut ports, 0xfa).1 & 1, 0);
        // Port 2 detects with $5.
        assert_eq!(poll(&mut ports, 0x5f).1 & 4, 0);
        for socket in 0..4 {
            assert!(ports.attach_socket(0, socket, false));
            assert!(ports.attach_socket(1, socket, false));
        }
        // Empty sockets read idle, and the diode stays.
        for code in 0..16_u8 {
            let (lines, buttons) = poll(&mut ports, 0xf0 | code);
            assert_eq!(lines >> 8 & 15, 15);
            assert_eq!(buttons & 3, if code == 0xa { 2 } else { 3 });
        }
        let reversed = [
            [7, 0xb, 0xd, 0xe],
            [0, 8, 4, 0xc],
            [2, 0xa, 6, 1],
            [9, 5, 3, 0xf],
        ];
        for port in 0..2_u8 {
            for socket in 0..4_u8 {
                assert!(ports.attach_socket(port, socket, true));
                for row in 0..4 {
                    let mut pad = Pad::default();
                    pad.rows[row] = 1;
                    ports.set_pad(port, socket, pad);
                    let code = if port == 0 {
                        0xf0 | TAP_CODES[usize::from(socket)][row]
                    } else {
                        reversed[usize::from(socket)][row] << 4 | 0x0f
                    };
                    let (lines, _) = poll(&mut ports, code);
                    assert_eq!(lines >> (8 + 4 * port) & 15, 14, "{port} {socket} {row}");
                    ports.set_pad(port, socket, Pad::default());
                }
            }
        }
        assert!(ports.valid());
    }

    #[test]
    fn a_rotary_steps_once_per_armed_read() {
        let mut ports = Ports::default();
        assert!(ports.attach(0, Controller::Rotary));
        assert_eq!(pins(poll(&mut ports, 0xfe).0, 10, 11), (1, 1));
        // Anticlockwise from rest (note 7), one state per write and read.
        ports.motion(0, -4, 0);
        for levels in [(0, 1), (0, 0), (1, 0), (1, 1), (1, 1)] {
            assert_eq!(pins(poll(&mut ports, 0xfe).0, 10, 11), levels);
            assert_eq!(pins(read(&mut ports, 0xf1_4000), 10, 11), levels);
        }
        // Clockwise runs backwards.
        ports.motion(0, 2, 0);
        for levels in [(1, 0), (0, 0)] {
            assert_eq!(pins(poll(&mut ports, 0xfe).0, 10, 11), levels);
        }
        // Reads of $F14002 and of other rows neither move nor disarm.
        ports.motion(0, 1, 0);
        write(&mut ports, 0x81fd);
        read(&mut ports, 0xf1_4000);
        read(&mut ports, 0xf1_4002);
        assert!(ports.armed);
        assert_eq!(ports.jacks[0].queue[0], -1);
        // The queue saturates.
        ports.motion(0, i32::MIN, 0);
        assert_eq!(ports.jacks[0].queue[0], QUEUE_LIMIT);
        assert!(ports.valid());
    }

    #[test]
    fn a_rotary_identifies_itself_only_with_the_diode() {
        for (controller, low) in [(Controller::Rotary, 0), (Controller::RotaryId, 1)] {
            let mut ports = Ports::default();
            assert!(ports.attach(0, controller));
            assert!(ports.attach(1, controller));
            assert_eq!(poll(&mut ports, 0xf7).1 & 1, 1 - low);
            assert_eq!(poll(&mut ports, 0xdf).1 & 4, (1 - low) << 2);
        }
    }

    #[test]
    fn a_mouse_shows_in_every_row_of_port_two() {
        assert!(!Ports::default().attach(0, Controller::MouseSt));
        // Register bits of XA, XB, YA, YB.
        for (controller, bits) in [
            (Controller::MouseSt, [13, 12, 14, 15]),
            (Controller::MouseAmiga, [13, 12, 15, 14]),
            (Controller::MouseAmigaSt, [13, 15, 12, 14]),
        ] {
            let mut ports = Ports::default();
            assert!(ports.attach(1, controller));
            ports.set_mouse_buttons(1, 1);
            for code in [0x7f, 0xbf, 0xdf, 0xef, 0xff] {
                assert_eq!(poll(&mut ports, code).1 & 0xc, 4, "{code:02x}");
            }
            ports.set_mouse_buttons(1, 2);
            assert_eq!(poll(&mut ports, 0x7f).1 & 0xc, 8);
            // One state right and two down: the increasing order on both.
            ports.motion(1, 1, -2);
            let (first, _) = poll(&mut ports, 0x7f);
            assert_eq!(pins(first, bits[0], bits[1]), (0, 1));
            assert_eq!(pins(first, bits[2], bits[3]), (0, 1));
            let (second, _) = poll(&mut ports, 0xbf);
            assert_eq!(pins(second, bits[0], bits[1]), (0, 1));
            assert_eq!(pins(second, bits[2], bits[3]), (0, 0));
            // With output disabled the mouse is invisible and stays put.
            ports.motion(1, 1, 0);
            write(&mut ports, 0x007f);
            assert_eq!(read(&mut ports, 0xf1_4000), 0xffff);
            assert!(ports.armed);
        }
    }

    #[test]
    fn an_insertion_edge_releases_the_device_and_rests_its_encoder() {
        let mut ports = Ports::default();
        let held = Pad {
            rows: [1, 1, 1, 1],
            pro: 1,
        };
        ports.set_pad(0, 0, held);
        assert!(ports.attach(0, Controller::Pad));
        assert_eq!(ports.pad(0, 0), held, "no change is no edge");
        assert!(ports.attach(0, Controller::Rotary));
        assert_eq!(ports.pad(0, 0), Pad::default());
        ports.motion(0, -1, 0);
        poll(&mut ports, 0xfe);
        ports.motion(0, -5, 0);
        assert!(ports.attach(0, Controller::Empty));
        assert!(ports.attach(0, Controller::Rotary));
        assert!(!ports.armed);
        assert_eq!(ports.jacks[0], Port::new(Controller::Rotary));
        assert!(ports.attach(0, Controller::Empty));
        ports.set_pad(0, 0, held);
        assert_eq!(ports.pad(0, 0), Pad::default());
        assert!(!ports.attach_socket(0, 0, true));
        // An edge on one port disarms the encoder on the other.
        assert!(ports.attach(1, Controller::Rotary));
        write(&mut ports, 0x81ef);
        assert!(ports.attach(0, Controller::TeamTap));
        assert!(!ports.armed);
        write(&mut ports, 0x81ef);
        assert!(ports.attach_socket(0, 1, false));
        assert!(!ports.armed);
        assert!(ports.valid());
    }
}
