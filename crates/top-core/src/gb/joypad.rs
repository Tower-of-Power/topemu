// SPDX-License-Identifier: MPL-2.0
//! Game Boy joypad — SM83 P1 active-low input matrix.
//!
//! # Used in
//!
//! DMG 0/A/B/C, MGB, CGB 0–E, the AGB compatibility host and the Game Boy
//! side of SGB/SGB2. The SGB host supplies its controller lines separately. \[1]\[2]
//!
//! # Overview
//!
//! Two select outputs share four sensed lines. Deliver input changes at
//! emulated timestamps. The board derives an IF bit 4 event and the STOP
//! wake level from the same sensed nibble. \[1]\[2]\[3]
//!
//! # Register / port map
//!
//! ```text
//! Address  Register  Bits    Read / write
//! FF00     P1/JOYP   7:6     $C0 forced ones
//!                   5       R/W, 0 selects A/B/Select/Start
//!                   4       R/W, 0 selects Right/Left/Up/Down
//!                   3:0     Read only, 0 means pulled low
//!
//! Bit               3       2         1       0
//! Direction         Down    Up        Left    Right
//! Action            Start   Select    B       A
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Steady state** (consensus \[1]\[2]\[3]). Select bits $30 yield nibble $F
//!    on the handheld input. $20 exposes directions and $10 exposes actions.
//!    With $00, each line goes low if either of its two keys is pressed
//!    (AND of the active-low row values). Thus changing select lines can
//!    expose a held key just as pressing a selected key would. SGB multiplayer
//!    can place the controller ID on the unselected nibble through its host
//!    interface. See the SGB cut for that protocol. \[1]\[2]
//!
//! 2. **Interrupt** (consensus \[2]\[3]). Request IF bit 4 when any old sensed
//!    bit was 1 and its new value is 0. One request covers simultaneous
//!    falls. A rise and a stable held key produce no new request, including
//!    after software clears IF. The request is latched even if IE or IME
//!    blocks dispatch. Forward the select and input events through the same
//!    transition detector.
//!
//! 3. **Settling** (single-source (SameBoy) \[2]). Use the following select
//!    transition delays in nominal 4.194304 MHz T-cycles (half the reference's
//!    peripheral time units). Unlisted transitions settle immediately.
//!    During a delayed change, read back the new select bits and sense the
//!    union of the old and new selected rows. At expiry sense only the new
//!    selection and apply the same edge detector. CGB/AGB and SGB use the
//!    immediate path in this baseline. Mechanical bounce is outside the
//!    stable digital input contract. U-2044.
//!
//!    ```text
//!    Old -> new   DMG   MGB
//!    $10 -> $00    24    16
//!    $10 -> $20    24    20
//!    $20 -> $00    12     4
//!    $20 -> $10    12     4
//!    $30 -> $00    24    16
//!    $30 -> $10    12     4
//!    $30 -> $20    24    16
//!    ```
//!
//! 4. **STOP wake** (single-source (SameBoy) \[2]\[4]). W is the level
//!    `P1 & $0F != $0F` at the CPU's STOP sample, including after entry.
//!    This signal bypasses the IE/IME dispatch masks. With both rows
//!    deselected, a handheld key cannot pull W active. Keep servicing
//!    timestamped input while CPU clocks are stopped. The CPU takes two
//!    wake M-cycles and applies the STOP/KEY1 decisions in `top-sm83` §§8–9.
//!
//! # Known unknowns
//!
//! - U-2044 — Electrical settling, bounce filtering and select-change races.
//! - U-2000 — STOP wake timing with IME set and related stopped-state effects.
//!
//! # References
//!
//! 1. gbdev, [Pan Docs](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b)
//!    at `728441ad545534989550d3f6c39782af43800b3b`,
//!    `src/Joypad_Input.md:3–35`, `src/Interrupt_Sources.md:66–81`.
//! 2. Lior Halphon, [SameBoy](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d)
//!    at `ea667ad79aa28409f034b1fd6da7304e1844750d`, `Core/joypad.c:67–159,220–251`,
//!    `Core/memory.c:647–653,1592–1627`, `Core/timing.c:518–553`,
//!    `Core/sm83_cpu.c:385–453,1606–1627`.
//! 3. mGBA authors, [mGBA](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195)
//!    at `568c431e0dbd32c1a1ef24230a423d6414178195`, `src/gb/io.c:385–391,514–533`.
//! 4. TopEmu, `crates/top-sm83/src/lib.rs:455–514` and
//!    `docs/unknowns/U-2000-sm83-stop-modes.md:7–23` at `c6937599426ce93e17dc3c64116220601f5ec503`.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::gb::board::GbProfile;

/// Active-high Game Boy button bitmask constants (directions in bits 3:0, actions in bits 7:4).
pub mod gb_buttons {
    pub const RIGHT: u8 = 1 << 0;
    pub const LEFT: u8 = 1 << 1;
    pub const UP: u8 = 1 << 2;
    pub const DOWN: u8 = 1 << 3;
    pub const A: u8 = 1 << 4;
    pub const B: u8 = 1 << 5;
    pub const SELECT: u8 = 1 << 6;
    pub const START: u8 = 1 << 7;
}

/// Deterministic state of the Game Boy `P1`/`JOYP` (`$FF00`) input matrix.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbJoypadState {
    /// Latched select outputs in bits 5:4 (`$00`, `$10`, `$20`, or `$30`).
    #[id(1)]
    pub select: u8,
    /// Active-high held button state (`gb_buttons::*`).
    #[id(2)]
    pub pressed: u8,
    /// Previous select outputs retained while DMG/MGB settling is active.
    #[id(3)]
    pub settling_old_select: u8,
    /// Remaining base T-cycles (4.194304 MHz) until select settling expires.
    #[id(4)]
    pub settling_ticks: u8,
    /// Last sensed low nibble (`0..=15`) seen by the falling-edge `IF.4` detector.
    #[id(5)]
    pub last_sensed: u8,
}

impl GbJoypadState {
    /// Cold power-on state (`P1` reads `$CF` with both rows selected and no keys held).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            select: 0x00,
            pressed: 0x00,
            settling_old_select: 0x00,
            settling_ticks: 0,
            last_sensed: 0x0f,
        }
    }

    /// Handover state (`P1 = $CF` with no keys held).
    #[must_use]
    pub const fn handover() -> Self {
        Self::cold()
    }

    /// CGB/AGB handover state (`P1 = $FF` with both matrix rows deselected).
    #[must_use]
    pub const fn handover_cgb() -> Self {
        Self {
            select: 0x30,
            pressed: 0x00,
            settling_old_select: 0x30,
            settling_ticks: 0,
            last_sensed: 0x0f,
        }
    }

    /// Select transition settling delay in nominal 4.194304 MHz T-cycles (quirk 3).
    #[must_use]
    pub const fn settling_delay(profile: GbProfile, old_sel: u8, new_sel: u8) -> u8 {
        match profile {
            GbProfile::Dmg0 | GbProfile::DmgA | GbProfile::DmgB | GbProfile::DmgC => {
                match (old_sel & 0x30, new_sel & 0x30) {
                    (0x10, 0x00 | 0x20) | (0x30, 0x00 | 0x20) => 24,
                    (0x20, 0x00 | 0x10) | (0x30, 0x10) => 12,
                    _ => 0,
                }
            }
            GbProfile::Mgb => match (old_sel & 0x30, new_sel & 0x30) {
                (0x10, 0x20) => 20,
                (0x10 | 0x30, 0x00) | (0x30, 0x20) => 16,
                (0x20, 0x00 | 0x10) | (0x30, 0x10) => 4,
                _ => 0,
            },
            GbProfile::Cgb0
            | GbProfile::CgbA
            | GbProfile::CgbB
            | GbProfile::CgbC
            | GbProfile::CgbD
            | GbProfile::CgbE
            | GbProfile::Agb
            | GbProfile::Sgb
            | GbProfile::Sgb2 => 0,
        }
    }

    /// Sense the active-low low nibble (`0..=15`) for a given select mask and held buttons.
    #[must_use]
    pub const fn sense_nibble(select_mask: u8, pressed: u8) -> u8 {
        let mut low = 0x0f_u8;
        if select_mask & 0x10 == 0 {
            low &= !(pressed & 0x0f);
        }
        if select_mask & 0x20 == 0 {
            low &= !((pressed >> 4) & 0x0f);
        }
        low & 0x0f
    }

    /// Effective select mask (union of old and new rows while DMG/MGB settling is active).
    #[must_use]
    const fn effective_select(&self) -> u8 {
        if self.settling_ticks > 0 {
            (self.select & self.settling_old_select) & 0x30
        } else {
            self.select & 0x30
        }
    }

    /// Current sensed low nibble (`P1[3:0]`).
    #[must_use]
    pub const fn sensed_nibble(&self) -> u8 {
        Self::sense_nibble(self.effective_select(), self.pressed)
    }

    /// `STOP` wake signal `W`: true when any sensed `P1[3:0]` bit is low (quirk 4).
    #[must_use]
    pub const fn stop_wake(&self) -> bool {
        self.sensed_nibble() != 0x0f
    }

    /// Read `$FF00` (`P1`/`JOYP`): bits 7:6 forced high, 5:4 latched select, 3:0 sensed.
    #[must_use]
    pub const fn read_p1(&self) -> u8 {
        0xc0 | (self.select & 0x30) | self.sensed_nibble()
    }

    /// Write `$FF00` (`P1`/`JOYP`). Returns `true` if a falling edge requests `IF.4`.
    pub const fn write_p1(&mut self, value: u8, profile: GbProfile) -> bool {
        let old_sel = self.effective_select();
        let new_sel = value & 0x30;
        let delay = Self::settling_delay(profile, old_sel, new_sel);
        self.select = new_sel;
        if delay > 0 {
            self.settling_old_select = old_sel;
            self.settling_ticks = delay;
        } else {
            self.settling_old_select = new_sel;
            self.settling_ticks = 0;
        }
        self.detect_falling_edge()
    }

    /// Update the active-high host button mask. Returns `true` if a falling edge requests `IF.4`.
    pub const fn set_buttons(&mut self, pressed: u8) -> bool {
        self.pressed = pressed;
        self.detect_falling_edge()
    }

    /// Advance select settling by one base 4.194304 MHz T-cycle.
    /// Returns `true` if expiry produces a falling edge requesting `IF.4`.
    pub const fn tick_base_t_cycle(&mut self) -> bool {
        if self.settling_ticks == 0 {
            return false;
        }
        self.settling_ticks -= 1;
        if self.settling_ticks == 0 {
            self.settling_old_select = self.select;
            return self.detect_falling_edge();
        }
        false
    }

    const fn detect_falling_edge(&mut self) -> bool {
        let now = self.sensed_nibble();
        let falling = (self.last_sensed & !now) != 0;
        self.last_sensed = now;
        falling
    }
}

impl Stateful for GbJoypadState {
    type Scalars = GbJoypadState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"GBJP";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Self, (): &()) -> Result<(), StateError> {
        if (s.select & !0x30) != 0
            || (s.settling_old_select & !0x30) != 0
            || s.settling_ticks > 24
            || s.last_sensed > 0x0f
            || (s.settling_ticks == 0 && s.settling_old_select != s.select)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
