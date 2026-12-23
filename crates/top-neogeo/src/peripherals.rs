// SPDX-License-Identifier: MPL-2.0
//! Neo Geo MVS special controllers and the `$380001` controller-select mux
//! (S-NG-MVS quirks 10–19, I-NG-PAD2 #931).
//!
//! # Used in
//!
//! Single-slot MVS cabinets and multi-slot boards with 15-pin controller ports
//! or the MV-1B/MV-1C 8-pin special-controller header:
//!
//! - Arcade mahjong panel on 15-pin port 1 (`MV-1`, `MV-1F`, `MV-2*`, `MV-4*`,
//!   `MV-6*`; DIP 3 on selects it).
//! - Irritating Maze trackball and 16-bit serial output register on the 8-pin
//!   header (`MV-1B`, game-carried BIOS `236-bios.sp1`).
//! - Kizuna Encounter 4-player splitter (`NEO-FTC1B`) on the 8-pin header
//!   (`MV-1B`, `MV-1C`; DIP 2 on selects 4-player mode).
//! - Pop 'n Bounce dual-player edge dial cabinet.
//!
//! # Overview
//!
//! Writing an odd byte to `$380001` latches six select lines (bits 2..0 for
//! 15-pin port 1, bits 5..3 for 15-pin port 2, and bits 5..0 for the 8-pin
//! header). Power-on value is zero (MAME contract, U-2463). All reads of
//! `$300000`, `$340000` and `$380000` are pure functions of the live input
//! levels and the latched select register, so debugger peeks and bus reads
//! always agree.
//!
//! # Register / port map (muxed player bytes)
//!
//! ```text
//! Register           Standard       Mahjong (P1 port)          Irritating Maze      Kizuna 4P (FTC1B)          Pop 'n Bounce dial
//! $380001 (w, odd)   select [5..0]  row bits [2..0]            X/Y + serial [3..1]  pair [0], test [2]         dial/joy [0]
//! $300000 (r, even)  !P1            !edge_P1 & rows(sel[2..0]) X (b0=0) / Y (b0=1)  P1 (b0=0) / P3 (b0=1) (*)  dial P1 (b0=0) / joy P1 (b0=1)
//! $340000 (r, even)  !P2            !P2                        buttons b4..b7 (**)   P2 (b0=0) / P4 (b0=1) (*)  dial P2 (b0=0) / joy P2 (b0=1)
//! $380000[3..0] (r)  !start_select  !start_select              !P1_start only       selected starts, sel=1     !start_select
//! ```
//!
//! - `(*)`: While select bit 2 is set, `NEO-FTC1B` forces button A (bit 4)
//!   active when select bit 0 is 0, and button B (bit 5) active when select
//!   bit 0 is 1, on both `$300000` and `$340000` (presence test).
//! - `(**)`: Irritating Maze `$340000` carries P1 A (bit 4), P1 B (bit 5),
//!   P2 A (bit 6) and P2 B (bit 7), active low; bits 0..3 read 1.
//!
//! # Behaviour and quirks
//!
//! 1. **Mahjong panel (S-NG-MVS quirk 16, U-2463).** Active-low matrix on
//!    `$300000` bits 0..6, bit 7 always 1: select bit 0 selects A..G, bit 1
//!    selects H..N, bit 2 selects PON, CHI, KAN, RON, REACH (bits 0..4; bits
//!    5..6 read 1). Every selected row is combined by bitwise AND; selecting
//!    zero bits reads `0xFF`. The panel result is combined by AND with edge P1. The
//!    arcade panel has no select key. Contract: MAME (`single-source`). \[1]\[2]
//! 2. **Irritating Maze trackball (S-NG-MVS quirk 17, U-2462).** `$300000`
//!    returns the 8-bit wrapping X counter when select bit 0 is 0 and Y when
//!    select bit 0 is 1 (`consensus` MAME/Geolith on select). Both axes are
//!    reversed (MAME contract, U-2462). `$340000` returns active-low buttons
//!    P1 A/B and P2 A/B on bits 4..7 with bits 0..3 high, combining by OR the active-high
//!    trackball button bits with edge pad A/B bits so both bindings work.
//!    Status B reports P1
//!    start on bit 0 only (bits 1..3 high). On the 8-pin header, a rising edge
//!    of select bit 2 shifts select bit 1 into a 16-bit serial register, and
//!    a rising edge of select bit 3 while select bit 1 is set latches that
//!    shift register to the cabinet outputs (air jets; outputs only, never fed
//!    back into the machine). Contract: MAME. \[1]\[3]
//! 3. **Kizuna Encounter 4P (`NEO-FTC1B`, S-NG-MVS quirk 18, U-2461).**
//!    Select bit 0 = 0 exposes players 1 and 2 on `$300000`/`$340000` and
//!    Status B bits 0 and 2; select bit 0 = 1 exposes players 3 and 4. Status
//!    B select bits (1 and 3) always read 1. Select bit 2 runs the presence
//!    test: bit 4 forced low when bit 0 is 0, bit 5 forced low when bit 0 is
//!    1, on both player bytes (`consensus` all three). Cannot be combined with
//!    mahjong panels. Contract: MAME. \[1]\[4]
//! 4. **Pop 'n Bounce dial (S-NG-MVS quirk 19, U-2464).** While select bit 0
//!    is 0, `$300000` and `$340000` return the players' 8-bit wrapping dial
//!    counters. While select bit 0 is 1, each returns the player's joystick
//!    with button 1 (active-high input bit 4) wired to both bit 4 and bit 7
//!    (active-low output). Counter direction is wrapping addition (U-2464
//!    records the divergence between references). Contract: MAME. \[1]\[5]
//! 5. **Soft reset.** The select register and pending serial shift register
//!    clear to zero on reset; live input levels, wrapping counters and latched
//!    cabinet outputs stay intact (U-2462, U-2463).
//!
//! # Known unknowns
//!
//! - [U-2461] — NEO-FTC1B four-player splitter pairing and select decode
//! - [U-2462] — Irritating Maze trackball direction, select decode and outputs
//! - [U-2463] — Controller select power-on value and mahjong multi-row scan
//! - [U-2464] — Pop 'n Bounce dial select decode, direction and button bit
//!
//! # References
//!
//! 1. S-NG-MVS, `crates/top-neogeo/src/mvs.rs:182-279,696-703`
//!    (quirks 10–19 and controller-select masks).
//! 2. `docs/unknowns/U-2463-neogeo-controller-select-and-mahjong-scan.md`
//! 3. `docs/unknowns/U-2462-neogeo-irritating-maze-trackball.md`
//! 4. `docs/unknowns/U-2461-neogeo-ftc1b-four-player-splitter.md`
//! 5. `docs/unknowns/U-2464-neogeo-pop-n-bounce-dial.md`

use crate::{mvs, regs::Inputs};
use top_state::{pod_enum, pod_struct};

/// Mask of valid keys in mahjong row 0 (A..G, bits 0..=6).
pub const MAHJONG_ROW0_MASK: u8 = 0x7f;
/// Mask of valid keys in mahjong row 1 (H..N, bits 0..=6).
pub const MAHJONG_ROW1_MASK: u8 = 0x7f;
/// Mask of valid keys in mahjong row 2 (PON, CHI, KAN, RON, REACH, bits 0..=4).
pub const MAHJONG_ROW2_MASK: u8 = 0x1f;

/// Controller select bit 0: X/Y (Irritating Maze), player pair (`kizuna4p`),
/// dial/joystick (Pop 'n Bounce), mahjong row 0.
pub const SELECT_BIT0: u8 = 0x01;
/// Controller select bit 1: serial data / latch gate (Irritating Maze),
/// mahjong row 1.
pub const SELECT_BIT1: u8 = 0x02;
/// Controller select bit 2: serial clock (Irritating Maze), presence test
/// (`kizuna4p`), mahjong row 2.
pub const SELECT_BIT2: u8 = 0x04;
/// Controller select bit 3: serial output latch clock (Irritating Maze).
pub const SELECT_BIT3: u8 = 0x08;

/// Player-byte bit 4: button A / button 1 (active high in `Inputs`, low on bus).
pub const BUTTON_A: u8 = 0x10;
/// Player-byte bit 5: button B / button 2 (active high in `Inputs`, low on bus).
pub const BUTTON_B: u8 = 0x20;
/// Player-byte bit 7: button D (wired to button 1 on Pop 'n Bounce dial panel).
pub const BUTTON_D: u8 = 0x80;

/// Mask of Irritating Maze trackball buttons (P1 A, P1 B, P2 A, P2 B).
pub const IRRMAZE_BUTTONS_MASK: u8 = 0x0f;
/// Mask of extra player starts for `kizuna4p` (bit 0 = P3 Start, bit 1 = P4 Start).
pub const EXTRA_STARTS_MASK: u8 = 0x03;

/// Active peripheral wiring of one Neo Geo machine (ADR-0021 identity).
/// Discriminants are append-only for savestate compatibility.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum ControllerKind {
    /// Standard two-player edge joysticks (empty 15-pin ports drive `0xFF`).
    #[default]
    Standard = 0,
    /// Arcade mahjong panel on 15-pin port 1 (S-NG-MVS quirk 16, U-2463).
    Mahjong = 1,
    /// Irritating Maze trackball and 16-bit serial outputs on 8-pin header (quirk 17, U-2462).
    IrrMaze = 2,
    /// `kizuna4p` NEO-FTC1B four-player splitter on 8-pin header (quirk 18, U-2461).
    Kizuna4p = 3,
    /// Pop 'n Bounce dual-player edge dial (quirk 19, U-2464).
    PopBounceDial = 4,
}

pod_enum!(ControllerKind: u8 {
    Standard = 0,
    Mahjong = 1,
    IrrMaze = 2,
    Kizuna4p = 3,
    PopBounceDial = 4,
});

impl ControllerKind {
    /// Every supported controller wiring.
    pub const ALL: [Self; 5] = [
        Self::Standard,
        Self::Mahjong,
        Self::IrrMaze,
        Self::Kizuna4p,
        Self::PopBounceDial,
    ];

    /// Stable option slug.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Mahjong => "mahjong",
            Self::IrrMaze => "irrmaze",
            Self::Kizuna4p => "kizuna4p",
            Self::PopBounceDial => "popbounce-dial",
        }
    }

    /// Human-readable label.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Standard => "Standard joysticks",
            Self::Mahjong => "Mahjong panel (port 1)",
            Self::IrrMaze => "Irritating Maze trackball",
            Self::Kizuna4p => "Kizuna 4P adapter (NEO-FTC1B)",
            Self::PopBounceDial => "Pop 'n Bounce dial",
        }
    }

    /// Parse a controller option slug (case-sensitive).
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }

    /// Whether this peripheral attaches to the MV-1B/MV-1C 8-pin header
    /// (S-NG-MVS quirks 17 and 18).
    #[must_use]
    pub const fn requires_8pin_header(self) -> bool {
        matches!(self, Self::IrrMaze | Self::Kizuna4p)
    }

    /// Whether this peripheral plugs into a board's 15-pin mahjong port
    /// (S-NG-MVS quirk 16).
    #[must_use]
    pub const fn requires_mahjong_port(self) -> bool {
        matches!(self, Self::Mahjong)
    }
}

/// Live state of the `$380001` controller-select register and the four
/// S-NG-MVS special peripherals.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Peripherals {
    /// Latched low 6 bits written to `$380001` (power-on 0, quirk 10, U-2463).
    select: u8,
    /// Arcade mahjong panel rows 0 (A..G), 1 (H..N), 2 (PON..REACH), active high.
    mahjong_rows: [u8; 3],
    /// Irritating Maze 8-bit wrapping trackball X/Y counters (reversed, U-2462).
    irrmaze_pos: [u8; 2],
    /// Irritating Maze active-high buttons: bits 0..3 = P1 A, P1 B, P2 A, P2 B.
    irrmaze_buttons: u8,
    /// Irritating Maze 16-bit serial shift register (quirk 17).
    irrmaze_shift: u16,
    /// Irritating Maze latched 16-bit cabinet outputs (air jets, quirk 17).
    irrmaze_outputs: u16,
    /// `kizuna4p` players 3 and 4 edge bytes (active high, same order as `Inputs.pads`).
    extra_pads: [u8; 2],
    /// `kizuna4p` player 3 (bit 0) and player 4 (bit 1) start buttons (active high).
    extra_starts: u8,
    /// Pop 'n Bounce 8-bit wrapping dial counters for players 1 and 2 (quirk 19).
    dial: [u8; 2],
}

pod_struct!(Peripherals {
    1 => select: u8,
    2 => mahjong_rows: [u8; 3],
    3 => irrmaze_pos: [u8; 2],
    4 => irrmaze_buttons: u8,
    5 => irrmaze_shift: u16,
    6 => irrmaze_outputs: u16,
    7 => extra_pads: [u8; 2],
    8 => extra_starts: u8,
    9 => dial: [u8; 2],
});

impl Default for Peripherals {
    fn default() -> Self {
        Self::power_on()
    }
}

impl Peripherals {
    /// Power-on state: select lines zero, all inputs released, counters zero.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            select: 0,
            mahjong_rows: [0; 3],
            irrmaze_pos: [0; 2],
            irrmaze_buttons: 0,
            irrmaze_shift: 0,
            irrmaze_outputs: 0,
            extra_pads: [0; 2],
            extra_starts: 0,
            dial: [0; 2],
        }
    }

    /// Soft reset: clears the select lines and serial shift register. Live
    /// inputs, wrapping counters and latched cabinet outputs stay intact
    /// (U-2462, U-2463).
    pub const fn reset(&mut self) {
        self.select = 0;
        self.irrmaze_shift = 0;
    }

    /// Latched low 6 bits of `$380001`.
    #[must_use]
    pub const fn select(self) -> u8 {
        self.select
    }

    /// Apply a byte write to `$380001` (S-NG-MVS quirks 10 and 17).
    pub const fn write_select(&mut self, kind: ControllerKind, value: u8) {
        let prev = self.select;
        let next = value & mvs::SELECT_HEADER_MASK;
        self.select = next;
        if matches!(kind, ControllerKind::IrrMaze) {
            // Rising edge of bit 2 shifts in bit 1 into the 16-bit serial register.
            if (prev & SELECT_BIT2) == 0 && (next & SELECT_BIT2) != 0 {
                self.irrmaze_shift = (self.irrmaze_shift << 1) | ((next & SELECT_BIT1 != 0) as u16);
            }
            // Rising edge of bit 3 while bit 1 is set latches the shift register to outputs.
            if (prev & SELECT_BIT3) == 0 && (next & SELECT_BIT3) != 0 && (next & SELECT_BIT1) != 0 {
                self.irrmaze_outputs = self.irrmaze_shift;
            }
        }
    }

    /// Set one active-high mahjong key row (0 = A..G, 1 = H..N, 2 = PON..REACH).
    /// Out-of-range row indices are ignored.
    pub const fn set_mahjong_row(&mut self, row: usize, pressed: u8) {
        match row {
            0 => self.mahjong_rows[0] = pressed & MAHJONG_ROW0_MASK,
            1 => self.mahjong_rows[1] = pressed & MAHJONG_ROW1_MASK,
            2 => self.mahjong_rows[2] = pressed & MAHJONG_ROW2_MASK,
            _ => {}
        }
    }

    /// Active-high key mask for mahjong row `row` (0..=2).
    #[must_use]
    pub const fn mahjong_row(self, row: usize) -> u8 {
        if row < 3 { self.mahjong_rows[row] } else { 0 }
    }

    /// Advance the Irritating Maze 8-bit trackball counters by relative motion.
    /// Both axes are reversed per the adopted MAME contract (U-2462).
    pub const fn add_irrmaze_delta(&mut self, dx: i16, dy: i16) {
        self.irrmaze_pos[0] = self.irrmaze_pos[0].wrapping_sub(dx.to_le_bytes()[0]);
        self.irrmaze_pos[1] = self.irrmaze_pos[1].wrapping_sub(dy.to_le_bytes()[0]);
    }

    /// Set the active-high Irritating Maze button bits (0..3: P1 A, P1 B, P2 A, P2 B).
    pub const fn set_irrmaze_buttons(&mut self, buttons: u8) {
        self.irrmaze_buttons = buttons & IRRMAZE_BUTTONS_MASK;
    }

    /// Current 8-bit trackball X/Y counters.
    #[must_use]
    pub const fn irrmaze_pos(self) -> [u8; 2] {
        self.irrmaze_pos
    }

    /// Current active-high Irritating Maze button bits (0..3).
    #[must_use]
    pub const fn irrmaze_buttons(self) -> u8 {
        self.irrmaze_buttons
    }

    /// Current 16-bit serial shift register value (Irritating Maze, quirk 17).
    #[must_use]
    pub const fn irrmaze_shift(self) -> u16 {
        self.irrmaze_shift
    }

    /// Latched 16-bit cabinet output word (Irritating Maze air jets, quirk 17).
    #[must_use]
    pub const fn irrmaze_outputs(self) -> u16 {
        self.irrmaze_outputs
    }

    /// Set player 3 (`player_offset = 0`) or player 4 (`player_offset = 1`) edge
    /// button state for `kizuna4p` (active high).
    pub const fn set_extra_pad(&mut self, player_offset: usize, pressed: u8) {
        if player_offset < 2 {
            self.extra_pads[player_offset] = pressed;
        }
    }

    /// Set player 3 (bit 0) and player 4 (bit 1) start buttons for `kizuna4p`
    /// (active high).
    pub const fn set_extra_starts(&mut self, starts: u8) {
        self.extra_starts = starts & EXTRA_STARTS_MASK;
    }

    /// Current active-high player 3 and player 4 bytes.
    #[must_use]
    pub const fn extra_pads(self) -> [u8; 2] {
        self.extra_pads
    }

    /// Current active-high player 3 (bit 0) and player 4 (bit 1) start bits.
    #[must_use]
    pub const fn extra_starts(self) -> u8 {
        self.extra_starts
    }

    /// Advance one Pop 'n Bounce 8-bit wrapping dial counter (0 = P1, 1 = P2).
    pub const fn add_dial_delta(&mut self, port: usize, delta: i16) {
        if port < 2 {
            self.dial[port] = self.dial[port].wrapping_add(delta.to_le_bytes()[0]);
        }
    }

    /// Set one Pop 'n Bounce dial counter directly (0 = P1, 1 = P2).
    pub const fn set_dial(&mut self, port: usize, value: u8) {
        if port < 2 {
            self.dial[port] = value;
        }
    }

    /// Current 8-bit wrapping dial counters `[P1, P2]`.
    #[must_use]
    pub const fn dial(self) -> [u8; 2] {
        self.dial
    }

    /// Active-low `$300000` (even) player 1 byte readback. Side-effect free.
    #[must_use]
    pub const fn read_p1(self, kind: ControllerKind, inputs: Inputs) -> u8 {
        match kind {
            ControllerKind::Standard => !inputs.pads[0],
            ControllerKind::Mahjong => (!inputs.pads[0]) & self.mahjong_panel_byte(),
            ControllerKind::IrrMaze => {
                if (self.select & SELECT_BIT0) == 0 {
                    self.irrmaze_pos[0]
                } else {
                    self.irrmaze_pos[1]
                }
            }
            ControllerKind::Kizuna4p => {
                let raw = if (self.select & SELECT_BIT0) == 0 {
                    inputs.pads[0]
                } else {
                    self.extra_pads[0]
                };
                (!raw) & self.kizuna_presence_mask()
            }
            ControllerKind::PopBounceDial => {
                if (self.select & SELECT_BIT0) == 0 {
                    self.dial[0]
                } else {
                    dial_joystick_byte(inputs.pads[0])
                }
            }
        }
    }

    /// Active-low `$340000` (even) player 2 byte readback. Side-effect free.
    #[must_use]
    pub const fn read_p2(self, kind: ControllerKind, inputs: Inputs) -> u8 {
        match kind {
            ControllerKind::Standard | ControllerKind::Mahjong => !inputs.pads[1],
            ControllerKind::IrrMaze => {
                let p1_ab = (inputs.pads[0] >> 4) & 0x03;
                let p2_ab = (inputs.pads[1] >> 4) & 0x03;
                let active = (self.irrmaze_buttons & IRRMAZE_BUTTONS_MASK) | p1_ab | (p2_ab << 2);
                0x0f | !(active << 4)
            }
            ControllerKind::Kizuna4p => {
                let raw = if (self.select & SELECT_BIT0) == 0 {
                    inputs.pads[1]
                } else {
                    self.extra_pads[1]
                };
                (!raw) & self.kizuna_presence_mask()
            }
            ControllerKind::PopBounceDial => {
                if (self.select & SELECT_BIT0) == 0 {
                    self.dial[1]
                } else {
                    dial_joystick_byte(inputs.pads[1])
                }
            }
        }
    }

    /// Active-low Status B (`$380000`) button nibble (bits 3..=0).
    /// Side-effect free.
    #[must_use]
    pub const fn read_status_b_buttons(self, kind: ControllerKind, inputs: Inputs) -> u8 {
        match kind {
            ControllerKind::Standard | ControllerKind::Mahjong | ControllerKind::PopBounceDial => {
                !inputs.start_select & 0x0f
            }
            ControllerKind::IrrMaze => 0x0e | (!inputs.start_select & 0x01),
            ControllerKind::Kizuna4p => {
                if (self.select & SELECT_BIT0) == 0 {
                    let s1 = inputs.start_select & 0x01;
                    let s2 = (inputs.start_select >> 2) & 0x01;
                    0x0a | (!(s1 | (s2 << 2)) & 0x05)
                } else {
                    let s3 = self.extra_starts & 0x01;
                    let s4 = (self.extra_starts >> 1) & 0x01;
                    0x0a | (!(s3 | (s4 << 2)) & 0x05)
                }
            }
        }
    }

    /// Whether every field is valid for the configured `kind` on savestate load.
    #[must_use]
    pub const fn valid(self, kind: ControllerKind) -> bool {
        if self.select > mvs::SELECT_HEADER_MASK
            || self.mahjong_rows[0] > MAHJONG_ROW0_MASK
            || self.mahjong_rows[1] > MAHJONG_ROW1_MASK
            || self.mahjong_rows[2] > MAHJONG_ROW2_MASK
            || self.irrmaze_buttons > IRRMAZE_BUTTONS_MASK
            || self.extra_starts > EXTRA_STARTS_MASK
        {
            return false;
        }
        let mahjong_idle =
            self.mahjong_rows[0] == 0 && self.mahjong_rows[1] == 0 && self.mahjong_rows[2] == 0;
        let irrmaze_idle = self.irrmaze_pos[0] == 0
            && self.irrmaze_pos[1] == 0
            && self.irrmaze_buttons == 0
            && self.irrmaze_shift == 0
            && self.irrmaze_outputs == 0;
        let kizuna_idle =
            self.extra_pads[0] == 0 && self.extra_pads[1] == 0 && self.extra_starts == 0;
        let dial_idle = self.dial[0] == 0 && self.dial[1] == 0;
        match kind {
            ControllerKind::Standard => mahjong_idle && irrmaze_idle && kizuna_idle && dial_idle,
            ControllerKind::Mahjong => irrmaze_idle && kizuna_idle && dial_idle,
            ControllerKind::IrrMaze => mahjong_idle && kizuna_idle && dial_idle,
            ControllerKind::Kizuna4p => mahjong_idle && irrmaze_idle && dial_idle,
            ControllerKind::PopBounceDial => mahjong_idle && irrmaze_idle && kizuna_idle,
        }
    }

    const fn mahjong_panel_byte(self) -> u8 {
        let sel = self.select & mvs::SELECT_PORT_1_MASK;
        let mut out = 0xff;
        if (sel & SELECT_BIT0) != 0 {
            out &= !(self.mahjong_rows[0] & MAHJONG_ROW0_MASK);
        }
        if (sel & SELECT_BIT1) != 0 {
            out &= !(self.mahjong_rows[1] & MAHJONG_ROW1_MASK);
        }
        if (sel & SELECT_BIT2) != 0 {
            out &= !(self.mahjong_rows[2] & MAHJONG_ROW2_MASK);
        }
        out
    }

    const fn kizuna_presence_mask(self) -> u8 {
        if (self.select & SELECT_BIT2) == 0 {
            0xff
        } else if (self.select & SELECT_BIT0) == 0 {
            !BUTTON_A
        } else {
            !BUTTON_B
        }
    }
}

/// Pop 'n Bounce joystick byte with button 1 wired to both bits 4 and 7
/// (active low; S-NG-MVS quirk 19, U-2464).
const fn dial_joystick_byte(pressed: u8) -> u8 {
    let wired = (pressed & !BUTTON_D) | if pressed & BUTTON_A != 0 { BUTTON_D } else { 0 };
    !wired
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use top_state::{Pod, Put};

    struct Wire(Vec<u8>);

    impl Put for Wire {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    fn round_trip<T: Pod + Default + core::fmt::Debug + Eq>(value: T) -> T {
        let mut buf = Wire(Vec::new());
        value.put(&mut buf);
        assert_eq!(buf.0.len(), T::WIRE_LEN);
        let mut slice = buf.0.as_slice();
        let mut out = T::default();
        out.get(&mut slice).unwrap();
        assert!(slice.is_empty());
        assert_eq!(out, value);
        out
    }

    #[test]
    fn standard_readback_inverts_edge_bytes_and_masks_select_to_six_bits() {
        let mut p = Peripherals::power_on();
        let inputs = Inputs {
            pads: [0x15, 0xa2],
            start_select: 0x05,
            ..Inputs::default()
        };
        assert_eq!(p.select(), 0);
        assert_eq!(p.read_p1(ControllerKind::Standard, inputs), !0x15);
        assert_eq!(p.read_p2(ControllerKind::Standard, inputs), !0xa2);
        assert_eq!(
            p.read_status_b_buttons(ControllerKind::Standard, inputs),
            0x0a
        );
        p.write_select(ControllerKind::Standard, 0xff);
        assert_eq!(p.select(), mvs::SELECT_HEADER_MASK);
        p.reset();
        assert_eq!(p.select(), 0);
    }

    #[test]
    fn mahjong_key_scan_ands_selected_rows_keeps_bit7_high_and_ands_edge_p1() {
        let mut p = Peripherals::power_on();
        p.set_mahjong_row(0, 0b100_0001); // G and A
        p.set_mahjong_row(1, 0b000_0100); // J
        p.set_mahjong_row(2, 0b001_0001); // REACH and PON
        // Out-of-range bits in row 2 and row 3 are masked/ignored.
        p.set_mahjong_row(2, 0b1111_0001); // only bits 0..4 kept -> 0b1_0001
        assert_eq!(p.mahjong_row(2), 0b0001_0001);
        p.set_mahjong_row(3, 0xff);

        let idle = Inputs::default();
        // No select bit set -> all ones.
        assert_eq!(p.read_p1(ControllerKind::Mahjong, idle), 0xff);
        // One-hot row 0 (A, G pressed -> bits 0, 6 low; bit 7 high).
        p.write_select(ControllerKind::Mahjong, 0x01);
        assert_eq!(p.read_p1(ControllerKind::Mahjong, idle), 0b1011_1110);
        // One-hot row 1 (J pressed -> bit 2 low; bit 7 high).
        p.write_select(ControllerKind::Mahjong, 0x02);
        assert_eq!(p.read_p1(ControllerKind::Mahjong, idle), 0b1111_1011);
        // One-hot row 2 (PON, REACH -> bits 0, 4 low; bits 5..7 high).
        p.write_select(ControllerKind::Mahjong, 0x04);
        assert_eq!(p.read_p1(ControllerKind::Mahjong, idle), 0b1110_1110);
        // Multiple select bits AND every selected row (MAME contract, quirk 16).
        p.write_select(ControllerKind::Mahjong, 0x03);
        assert_eq!(p.read_p1(ControllerKind::Mahjong, idle), 0b1011_1010);
        p.write_select(ControllerKind::Mahjong, 0x07);
        assert_eq!(p.read_p1(ControllerKind::Mahjong, idle), 0b1010_1010);
        // Edge P1 byte is ANDed with the 15-pin port (quirk 13).
        let with_edge = Inputs {
            pads: [0x08, 0x40], // P1 Right, P2 C
            start_select: 0x01, // P1 Start only (no select key on panel)
            ..Inputs::default()
        };
        assert_eq!(
            p.read_p1(ControllerKind::Mahjong, with_edge),
            0b1010_1010 & !0x08
        );
        assert_eq!(p.read_p2(ControllerKind::Mahjong, with_edge), !0x40);
        assert_eq!(
            p.read_status_b_buttons(ControllerKind::Mahjong, with_edge),
            0x0e
        );
        // High select bits (port 2) do not affect port 1 rows.
        p.write_select(ControllerKind::Mahjong, 0x38);
        assert_eq!(p.read_p1(ControllerKind::Mahjong, idle), 0xff);
    }

    #[test]
    fn irrmaze_trackball_reverses_axes_maps_buttons_and_shifts_16_bit_outputs() {
        let mut p = Peripherals::power_on();
        // MAME contract: both axes reversed, 8-bit wrapping counters.
        p.add_irrmaze_delta(10, -20);
        assert_eq!(p.irrmaze_pos(), [246, 20]);
        p.add_irrmaze_delta(-15, 25);
        assert_eq!(p.irrmaze_pos(), [5, 251]);

        let inputs = Inputs {
            pads: [BUTTON_A, BUTTON_B], // P1 A, P2 B
            start_select: 0x0f,         // All pressed, but only P1 start reads active
            ..Inputs::default()
        };
        p.set_irrmaze_buttons(0b0010); // Trackball P1 B

        // Select bit 0 = 0 -> X; bit 0 = 1 -> Y (other bits ignored for mux).
        p.write_select(ControllerKind::IrrMaze, 0x00);
        assert_eq!(p.read_p1(ControllerKind::IrrMaze, inputs), 5);
        p.write_select(ControllerKind::IrrMaze, 0x01);
        assert_eq!(p.read_p1(ControllerKind::IrrMaze, inputs), 251);
        p.write_select(ControllerKind::IrrMaze, 0x06);
        assert_eq!(p.read_p1(ControllerKind::IrrMaze, inputs), 5);
        p.write_select(ControllerKind::IrrMaze, 0x07);
        assert_eq!(p.read_p1(ControllerKind::IrrMaze, inputs), 251);

        // $340000: bits 0..3 high, bit 4 P1 A, bit 5 P1 B, bit 6 P2 A, bit 7 P2 B (active low).
        // Combined active: P1 A (bit 0), P1 B (bit 1), P2 B (bit 3) -> 0b1011.
        assert_eq!(p.read_p2(ControllerKind::IrrMaze, inputs), 0b0100_1111);
        // Status B: bit 0 is P1 start only, bits 1..3 stay high.
        assert_eq!(
            p.read_status_b_buttons(ControllerKind::IrrMaze, inputs),
            0x0e
        );
        assert_eq!(
            p.read_status_b_buttons(ControllerKind::IrrMaze, Inputs::default()),
            0x0f
        );

        // 16-bit serial output shift register: shift 0xA5C3 MSB-first.
        let pattern: u16 = 0xa5c3;
        p.reset();
        for bit_index in (0..16).rev() {
            let data = if (pattern >> bit_index) & 1 != 0 {
                SELECT_BIT1
            } else {
                0
            };
            p.write_select(ControllerKind::IrrMaze, data);
            p.write_select(ControllerKind::IrrMaze, data | SELECT_BIT2);
        }
        assert_eq!(p.irrmaze_shift(), pattern);
        assert_eq!(p.irrmaze_outputs(), 0);
        // Rising edge of bit 3 with bit 1 low does NOT latch.
        p.write_select(ControllerKind::IrrMaze, 0);
        p.write_select(ControllerKind::IrrMaze, SELECT_BIT3);
        assert_eq!(p.irrmaze_outputs(), 0);
        // Rising edge of bit 3 while bit 1 is set DOES latch.
        p.write_select(ControllerKind::IrrMaze, SELECT_BIT1);
        p.write_select(ControllerKind::IrrMaze, SELECT_BIT1 | SELECT_BIT3);
        assert_eq!(p.irrmaze_outputs(), pattern);
        // Reset clears select and shift, preserves latched outputs and position.
        p.reset();
        assert_eq!(p.select(), 0);
        assert_eq!(p.irrmaze_shift(), 0);
        assert_eq!(p.irrmaze_outputs(), pattern);
        assert_eq!(p.irrmaze_pos(), [5, 251]);
    }

    #[test]
    fn kizuna4p_muxes_player_pairs_starts_and_presence_test() {
        let mut p = Peripherals::power_on();
        let inputs = Inputs {
            pads: [0x01, 0x02], // P1 Up, P2 Down
            start_select: 0x0f, // P1 start + select, P2 start + select
            ..Inputs::default()
        };
        p.set_extra_pad(0, 0x04); // P3 Left
        p.set_extra_pad(1, 0x08); // P4 Right
        p.set_extra_starts(0x01); // P3 start only (P4 released)

        // Pair 0 (bit 0 = 0): P1/P2 bytes and starts; select bits (1, 3) high.
        p.write_select(ControllerKind::Kizuna4p, 0x00);
        assert_eq!(p.read_p1(ControllerKind::Kizuna4p, inputs), !0x01);
        assert_eq!(p.read_p2(ControllerKind::Kizuna4p, inputs), !0x02);
        assert_eq!(
            p.read_status_b_buttons(ControllerKind::Kizuna4p, inputs),
            0b1010
        );

        // Pair 1 (bit 0 = 1): P3/P4 bytes and starts; select bits (1, 3) high.
        p.write_select(ControllerKind::Kizuna4p, 0x01);
        assert_eq!(p.read_p1(ControllerKind::Kizuna4p, inputs), !0x04);
        assert_eq!(p.read_p2(ControllerKind::Kizuna4p, inputs), !0x08);
        assert_eq!(
            p.read_status_b_buttons(ControllerKind::Kizuna4p, inputs),
            0b1110
        );

        // Presence test: select bit 2 forces button A (bit 4) when bit 0 = 0,
        // and button B (bit 5) when bit 0 = 1, on BOTH player bytes.
        p.write_select(ControllerKind::Kizuna4p, SELECT_BIT2);
        assert_eq!(
            p.read_p1(ControllerKind::Kizuna4p, inputs),
            (!0x01) & !BUTTON_A
        );
        assert_eq!(
            p.read_p2(ControllerKind::Kizuna4p, inputs),
            (!0x02) & !BUTTON_A
        );
        p.write_select(ControllerKind::Kizuna4p, SELECT_BIT2 | SELECT_BIT0);
        assert_eq!(
            p.read_p1(ControllerKind::Kizuna4p, inputs),
            (!0x04) & !BUTTON_B
        );
        assert_eq!(
            p.read_p2(ControllerKind::Kizuna4p, inputs),
            (!0x08) & !BUTTON_B
        );
    }

    #[test]
    fn pop_n_bounce_dial_switches_on_bit0_and_mirrors_button1_to_bit7() {
        let mut p = Peripherals::power_on();
        p.add_dial_delta(0, 250);
        p.add_dial_delta(0, 10); // wraps mod 256 -> 4
        p.add_dial_delta(1, -5); // wraps -> 251
        assert_eq!(p.dial(), [4, 251]);

        let released = Inputs {
            pads: [0x01 | BUTTON_D, 0x02], // P1 Up + raw bit 7 ignored, P2 Down
            ..Inputs::default()
        };
        let pressed = Inputs {
            pads: [BUTTON_A, BUTTON_A | 0x04],
            ..Inputs::default()
        };

        // Dial mode (select bit 0 = 0).
        p.write_select(ControllerKind::PopBounceDial, 0x00);
        assert_eq!(p.read_p1(ControllerKind::PopBounceDial, pressed), 4);
        assert_eq!(p.read_p2(ControllerKind::PopBounceDial, pressed), 251);

        // Joystick mode (select bit 0 = 1): button 1 drives both bits 4 and 7.
        p.write_select(ControllerKind::PopBounceDial, 0x01);
        assert_eq!(p.read_p1(ControllerKind::PopBounceDial, released), !0x01);
        assert_eq!(p.read_p2(ControllerKind::PopBounceDial, released), !0x02);
        assert_eq!(
            p.read_p1(ControllerKind::PopBounceDial, pressed),
            !(BUTTON_A | BUTTON_D)
        );
        assert_eq!(
            p.read_p2(ControllerKind::PopBounceDial, pressed),
            !(BUTTON_A | BUTTON_D | 0x04)
        );
    }

    #[test]
    fn validation_and_pod_round_trip() {
        assert!(Peripherals::power_on().valid(ControllerKind::Standard));
        let mut m = Peripherals::power_on();
        m.set_mahjong_row(0, 0x05);
        assert!(m.valid(ControllerKind::Mahjong));
        assert!(!m.valid(ControllerKind::Standard));
        assert!(!m.valid(ControllerKind::Kizuna4p));
        let m = round_trip(m);
        assert_eq!(m.mahjong_row(0), 0x05);

        let mut i = Peripherals::power_on();
        i.add_irrmaze_delta(3, -4);
        i.set_irrmaze_buttons(0x0a);
        assert!(i.valid(ControllerKind::IrrMaze));
        assert!(!i.valid(ControllerKind::PopBounceDial));
        let i = round_trip(i);
        assert_eq!(i.irrmaze_buttons(), 0x0a);

        assert_eq!(
            round_trip(ControllerKind::Kizuna4p),
            ControllerKind::Kizuna4p
        );
        assert_eq!(
            ControllerKind::from_key("popbounce-dial"),
            Some(ControllerKind::PopBounceDial)
        );
        assert!(ControllerKind::Kizuna4p.requires_8pin_header());
        assert!(ControllerKind::IrrMaze.requires_8pin_header());
        assert!(ControllerKind::Mahjong.requires_mahjong_port());
    }
}
