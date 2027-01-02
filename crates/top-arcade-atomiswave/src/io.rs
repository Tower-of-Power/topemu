// SPDX-License-Identifier: MPL-2.0
//! Atomiswave FT0 cabinet I/O, SW-1/SW-2 DIPs, G2 direct coin/output ports
//! and `DomainId::Arcade` clock grid constants.
//!
//! Logical inputs are active-high (matching `top-arcade` bit layout without
//! depending on `top-arcade`). Hardware active-low polarity is applied at the
//! board boundary (`README.md` §§1, 5–6, `plan.md` §§3.2, 4, U-5900, U-5905,
//! U-5920..U-5922).

use top_state::{Pod, StateError};
use top_time::{ClockRatio, DomainId};

/// Atomiswave rational scheduler grid on `DomainId::Arcade` (`plan.md` §4).
pub const GRID_DOMAIN: DomainId = DomainId::Arcade;
pub const GRID_HZ: u64 = 529_200_000_000;
pub const GRID_RATIO: ClockRatio = ClockRatio::new(GRID_HZ, 1);

/// Nominal clock rates and exact grid periods (`README.md` §1, `plan.md` §4).
pub const CORE_HZ: u64 = 200_000_000;
pub const CORE_PERIOD: u64 = 2_646;
pub const BUS_HZ: u64 = 100_000_000;
pub const BUS_PERIOD: u64 = 5_292;
pub const MODULE_HZ: u64 = 50_000_000;
pub const MODULE_PERIOD: u64 = 10_584;
pub const DOT_FULL_HZ: u64 = 27_000_000;
pub const DOT_FULL_PERIOD: u64 = 19_600;
pub const DOT_HALF_HZ: u64 = 13_500_000;
pub const DOT_HALF_PERIOD: u64 = 39_200;
pub const AUDIO_REF_HZ: u64 = 33_868_800;
pub const AUDIO_REF_PERIOD: u64 = 15_625;
pub const NATIVE_SAMPLE_HZ: u64 = 44_100;
pub const NATIVE_SAMPLE_PERIOD: u64 = 12_000_000;
pub const HOST_SAMPLE_HZ: u64 = 48_000;
pub const HOST_SAMPLE_PERIOD: u64 = 11_025_000;
pub const MAPLE_2M_HZ: u64 = 2_000_000;
pub const MAPLE_2M_PERIOD: u64 = 264_600;
pub const RTC_HZ: u64 = 32_768;

const _: () = {
    assert!(GRID_HZ == CORE_HZ * CORE_PERIOD);
    assert!(GRID_HZ == BUS_HZ * BUS_PERIOD);
    assert!(GRID_HZ == MODULE_HZ * MODULE_PERIOD);
    assert!(GRID_HZ == DOT_FULL_HZ * DOT_FULL_PERIOD);
    assert!(GRID_HZ == DOT_HALF_HZ * DOT_HALF_PERIOD);
    assert!(GRID_HZ == AUDIO_REF_HZ * AUDIO_REF_PERIOD);
    assert!(GRID_HZ == NATIVE_SAMPLE_HZ * NATIVE_SAMPLE_PERIOD);
    assert!(GRID_HZ == HOST_SAMPLE_HZ * HOST_SAMPLE_PERIOD);
    assert!(GRID_HZ == MAPLE_2M_HZ * MAPLE_2M_PERIOD);
};

/// Logical active-high player input bit constants (matching `top-arcade`).
pub const PLAYER_UP: u16 = 1 << 0;
pub const PLAYER_DOWN: u16 = 1 << 1;
pub const PLAYER_LEFT: u16 = 1 << 2;
pub const PLAYER_RIGHT: u16 = 1 << 3;
pub const PLAYER_PUSH1: u16 = 1 << 4;
pub const PLAYER_PUSH2: u16 = 1 << 5;
pub const PLAYER_PUSH3: u16 = 1 << 6;
pub const PLAYER_PUSH4: u16 = 1 << 7;
pub const PLAYER_PUSH5: u16 = 1 << 8;
/// Push 6 is unconnected on the stock 5-button JAMMA harness (`README.md` §5).
pub const PLAYER_PUSH6: u16 = 1 << 9;
pub const PLAYER_START: u16 = 1 << 10;
pub const PLAYER_VALID_MASK: u16 = 0x07FF;

/// Logical active-high cabinet switch bit constants (matching `top-arcade`).
pub const SWITCH_COIN1: u8 = 1 << 0;
pub const SWITCH_COIN2: u8 = 1 << 1;
pub const SWITCH_COIN3: u8 = 1 << 2;
pub const SWITCH_COIN4: u8 = 1 << 3;
pub const SWITCH_SERVICE1: u8 = 1 << 4;
pub const SWITCH_SERVICE2: u8 = 1 << 5;
pub const SWITCH_TEST: u8 = 1 << 6;
pub const SWITCH_TILT: u8 = 1 << 7;

/// FT0 active-low switch bit indices (decimal bit positions in `README.md` §5).
pub const FT0_PUSH3_BIT: u16 = 1 << 0;
pub const FT0_PUSH2_BIT: u16 = 1 << 1;
pub const FT0_PUSH1_BIT: u16 = 1 << 2;
pub const FT0_START_BIT: u16 = 1 << 3;
pub const FT0_UP_BIT: u16 = 1 << 4;
pub const FT0_DOWN_BIT: u16 = 1 << 5;
pub const FT0_LEFT_BIT: u16 = 1 << 6;
pub const FT0_RIGHT_BIT: u16 = 1 << 7;
pub const FT0_PUSH5_BIT: u16 = 1 << 9;
pub const FT0_PUSH4_BIT: u16 = 1 << 10;
pub const FT0_SERVICE_BIT: u16 = 1 << 13;
pub const FT0_TEST_BIT: u16 = 1 << 14;
/// Idle FT0 digital switch mask (all bits released = 1).
pub const FT0_IDLE_MASK: u16 = 0xFFFF;
/// Centred 8-bit analogue axis resting value (`README.md` §5).
pub const FT0_AXIS_CENTER: u8 = 0x80;

/// DIP switch bit masks in the logical packed DIP byte (`plan.md` §3.2).
pub const DIP_SW1_BIT: u8 = 1 << 0;
pub const DIP_SW2_BIT: u8 = 1 << 1;
pub const DIP_VALID_MASK: u8 = DIP_SW1_BIT | DIP_SW2_BIT;

/// Direct G2 cabinet I/O addresses (`0x0060_0000` base, `README.md` §5).
pub const G2_IO_BASE: u32 = 0x0060_0000;
pub const G2_COIN_OFFSET: u16 = 0x280;
pub const G2_EXT_ID_OFFSET: u16 = 0x284;
pub const G2_METER_LOCKOUT_OFFSET: u16 = 0x288;
pub const G2_EXT_OUT_OFFSET: u16 = 0x28C;

/// Monitor scan-rate selection controlled by DIP SW-1 (`README.md` §6).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum VideoMode {
    /// SW-1 off: 15 kHz cabinet RGB on JAMMA pins 12/N/13/P.
    Rgb15kHz = 0,
    /// SW-1 on: 31 kHz VGA on the 15-pin connector.
    Vga31kHz = 1,
}

/// Logical active-high SW-1 / SW-2 DIP settings (`plan.md` §3.2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct DipSwitches {
    #[id(1)]
    bits: u8,
}

impl DipSwitches {
    /// Both switches off: 15 kHz and a normal start. The cabinet of the
    /// emulator starts with SW-1 on (`top_arcade::romset::atomiswave::DIPS`).
    pub const OPERATOR_DEFAULT: Self = Self { bits: 0 };

    /// Construct from logical packed bits (`0..=3`), rejecting undefined bits.
    #[must_use]
    pub const fn from_packed(bits: u8) -> Option<Self> {
        if bits & !DIP_VALID_MASK != 0 {
            None
        } else {
            Some(Self { bits })
        }
    }

    #[must_use]
    pub const fn new(video: VideoMode, test_menu_on_boot: bool) -> Self {
        let sw1 = match video {
            VideoMode::Rgb15kHz => 0,
            VideoMode::Vga31kHz => DIP_SW1_BIT,
        };
        let sw2 = if test_menu_on_boot { DIP_SW2_BIT } else { 0 };
        Self { bits: sw1 | sw2 }
    }

    #[must_use]
    pub const fn packed(self) -> u8 {
        self.bits
    }

    /// Active-low hardware polarity at the board edge (`U-5905`).
    #[must_use]
    pub const fn hardware_active_low(self) -> u8 {
        (!self.bits) & DIP_VALID_MASK
    }

    #[must_use]
    pub const fn video_mode(self) -> VideoMode {
        if self.bits & DIP_SW1_BIT != 0 {
            VideoMode::Vga31kHz
        } else {
            VideoMode::Rgb15kHz
        }
    }

    #[must_use]
    pub const fn test_menu_on_boot(self) -> bool {
        self.bits & DIP_SW2_BIT != 0
    }
}

/// Extension peripheral type code encoded in `0x0060_0284` bits 5–4 and 7–6.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ExtensionKind {
    Controller = 0,
    LightGun = 1,
    Mouse = 2,
    MouseAlt = 3,
}

/// FT0 Get Condition payload (active-low LE 16-bit mask + 6 analogue bytes).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ft0Condition {
    pub buttons_active_low: u16,
    pub axes: [u8; 6],
}

impl Ft0Condition {
    /// Encode as the 8-byte FT0 condition payload (transport byte order kept
    /// explicit: little-endian 16-bit switch mask followed by 6 axes).
    #[must_use]
    pub const fn to_le_bytes(self) -> [u8; 8] {
        let [lo, hi] = self.buttons_active_low.to_le_bytes();
        [
            lo,
            hi,
            self.axes[0],
            self.axes[1],
            self.axes[2],
            self.axes[3],
            self.axes[4],
            self.axes[5],
        ]
    }
}

/// Map active-high logical player bits + cabinet switches to an active-low
/// 16-bit FT0 digital mask for Maple port `port` (`0..=3`).
///
/// - Player bits `0..=3` (U/D/L/R) → FT0 bits `4, 5, 6, 7`
/// - Player bits `4..=8` (Push 1..5) → FT0 bits `2, 1, 0, 10, 9`
/// - Player bit `9` (Push 6) → unconnected (FT0 bit `8` stays released = 1)
/// - Player bit `10` (Start) → FT0 bit `3`
/// - Port 0 only: `SWITCH_SERVICE1` → FT0 bit `13`, `SWITCH_TEST` → bit `14`
/// - Coins (`SWITCH_COIN1..4`) never affect the FT0 mask (`README.md` §5).
#[must_use]
pub const fn map_ft0_buttons(port: u8, player_bits: u16, switches: u8) -> u16 {
    let mut pressed = 0u16;
    if player_bits & PLAYER_UP != 0 {
        pressed |= FT0_UP_BIT;
    }
    if player_bits & PLAYER_DOWN != 0 {
        pressed |= FT0_DOWN_BIT;
    }
    if player_bits & PLAYER_LEFT != 0 {
        pressed |= FT0_LEFT_BIT;
    }
    if player_bits & PLAYER_RIGHT != 0 {
        pressed |= FT0_RIGHT_BIT;
    }
    if player_bits & PLAYER_PUSH1 != 0 {
        pressed |= FT0_PUSH1_BIT;
    }
    if player_bits & PLAYER_PUSH2 != 0 {
        pressed |= FT0_PUSH2_BIT;
    }
    if player_bits & PLAYER_PUSH3 != 0 {
        pressed |= FT0_PUSH3_BIT;
    }
    if player_bits & PLAYER_PUSH4 != 0 {
        pressed |= FT0_PUSH4_BIT;
    }
    if player_bits & PLAYER_PUSH5 != 0 {
        pressed |= FT0_PUSH5_BIT;
    }
    if player_bits & PLAYER_START != 0 {
        pressed |= FT0_START_BIT;
    }
    if port == 0 {
        if switches & SWITCH_SERVICE1 != 0 {
            pressed |= FT0_SERVICE_BIT;
        }
        if switches & SWITCH_TEST != 0 {
            pressed |= FT0_TEST_BIT;
        }
    }
    FT0_IDLE_MASK & !pressed
}

/// Serializable POD state of the Atomiswave cabinet I/O and coin/meter latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CabinetIoState {
    #[id(1)]
    pub dips: DipSwitches,
    #[id(2)]
    pub players: [u16; 4],
    #[id(3)]
    pub switches: u8,
    #[id(4)]
    pub coin_edges: [u32; 4],
    #[id(5)]
    pub last_coin_tick: [u64; 4],
    #[id(6)]
    pub ext_id_latch: u8,
    #[id(7)]
    pub meter_lockout_latch: u8,
    #[id(8)]
    pub meter_edges: [u32; 2],
    #[id(9)]
    pub last_meter_tick: [u64; 2],
    #[id(10)]
    pub ext_out_latch: u16,
    #[id(11)]
    pub last_ext_out_tick: u64,
}

impl CabinetIoState {
    #[must_use]
    pub const fn new(dips: DipSwitches) -> Self {
        Self {
            dips,
            players: [0; 4],
            switches: 0,
            coin_edges: [0; 4],
            last_coin_tick: [0; 4],
            ext_id_latch: 0,
            meter_lockout_latch: 0,
            meter_edges: [0; 2],
            last_meter_tick: [0; 2],
            ext_out_latch: 0,
            last_ext_out_tick: 0,
        }
    }

    /// Validate DIP and player bit masks before restoring a snapshot.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if undefined DIP or player bits
    /// are set.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.dips.packed() & !DIP_VALID_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        let mut i = 0;
        while i < 4 {
            if self.players[i] & !PLAYER_VALID_MASK != 0 {
                return Err(StateError::InvalidScalar);
            }
            i += 1;
        }
        Ok(())
    }
}

/// Atomiswave cabinet I/O endpoint bridging active-high host inputs to
/// active-low FT0 reports and G2 `0x0060_0280..=0x0060_028C` registers.
pub struct CabinetIo {
    state: CabinetIoState,
    port2_ext: ExtensionKind,
    port3_ext: ExtensionKind,
}

impl CabinetIo {
    /// Construct cabinet I/O with the specified DIP switches and default
    /// controller extension IDs on ports 2 and 3.
    #[must_use]
    pub const fn new(dips: DipSwitches) -> Self {
        Self {
            state: CabinetIoState::new(dips),
            port2_ext: ExtensionKind::Controller,
            port3_ext: ExtensionKind::Controller,
        }
    }

    /// Configure the hardware extension types reported in `0x0060_0284`.
    pub const fn set_extension_kinds(&mut self, port2: ExtensionKind, port3: ExtensionKind) {
        self.port2_ext = port2;
        self.port3_ext = port3;
    }

    /// Return the currently configured hardware extension types for ports 2
    /// and 3.
    #[must_use]
    pub const fn extension_kinds(&self) -> (ExtensionKind, ExtensionKind) {
        (self.port2_ext, self.port3_ext)
    }

    #[must_use]
    pub const fn dips(&self) -> DipSwitches {
        self.state.dips
    }

    #[must_use]
    pub const fn state(&self) -> &CabinetIoState {
        &self.state
    }

    #[must_use]
    pub const fn save_state(&self) -> CabinetIoState {
        self.state
    }

    /// Validate and restore cabinet I/O state without mutating live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` fails validation.
    pub const fn load_state(&mut self, state: CabinetIoState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        self.state = state;
        Ok(())
    }

    /// Update active-high logical player and cabinet switch inputs at `now`.
    ///
    /// Coin rising edges (`0 -> 1`) are counted and timestamped per chute
    /// without double-counting held closures. No boot-time coin shortcut is
    /// injected (`README.md` §5, U-5921).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any player bit outside
    /// [`PLAYER_VALID_MASK`] is set.
    pub const fn set_inputs(
        &mut self,
        now: u64,
        players: [u16; 4],
        switches: u8,
    ) -> Result<(), StateError> {
        let mut i = 0;
        while i < 4 {
            if players[i] & !PLAYER_VALID_MASK != 0 {
                return Err(StateError::InvalidScalar);
            }
            i += 1;
        }
        let prev_coins = self.state.switches & 0x0F;
        let next_coins = switches & 0x0F;
        let rising = next_coins & !prev_coins;
        let changed = next_coins ^ prev_coins;
        let mut chute = 0;
        while chute < 4 {
            let bit = 1u8 << chute;
            if rising & bit != 0 {
                self.state.coin_edges[chute] = self.state.coin_edges[chute].saturating_add(1);
            }
            if changed & bit != 0 {
                self.state.last_coin_tick[chute] = now;
            }
            chute += 1;
        }
        self.state.players = players;
        self.state.switches = switches;
        Ok(())
    }

    /// Active-low 16-bit FT0 button mask for Maple `port` (`0..=3`).
    #[must_use]
    pub const fn ft0_mask(&self, port: u8) -> u16 {
        if port >= 4 {
            return FT0_IDLE_MASK;
        }
        map_ft0_buttons(port, self.state.players[port as usize], self.state.switches)
    }

    /// FT0 Get Condition payload for Maple `port` (`0..=3`).
    #[must_use]
    pub const fn ft0_condition(&self, port: u8) -> Ft0Condition {
        Ft0Condition {
            buttons_active_low: self.ft0_mask(port),
            axes: [FT0_AXIS_CENTER; 6],
        }
    }

    /// Active-low coin chute byte read at G2 `0x0060_0280`.
    /// Bits `0..=3` reflect chutes `1..=4` (0 = closed, 1 = open); upper bits
    /// read high (`1`).
    #[must_use]
    pub const fn g2_coin_byte(&self) -> u8 {
        0xF0 | (!self.state.switches & 0x0F)
    }

    /// Extension port 2/3 ID byte read at G2 `0x0060_0284`.
    #[must_use]
    pub const fn g2_ext_id_byte(&self) -> u8 {
        let hw = ((self.port2_ext as u8) << 4) | ((self.port3_ext as u8) << 6);
        (self.state.ext_id_latch & 0xF0) | hw
    }

    /// Coin meter rising-edge counts for chutes 1 and 2 (`0x0060_0288` bits 0–1).
    #[must_use]
    pub const fn meter_edges(&self) -> [u32; 2] {
        self.state.meter_edges
    }

    /// Coin chute rising-edge counts for chutes 1..=4.
    #[must_use]
    pub const fn coin_edges(&self) -> [u32; 4] {
        self.state.coin_edges
    }

    /// Active-high coin lockout bits latched at `0x0060_0288` bits 2–3.
    #[must_use]
    pub const fn lockouts(&self) -> u8 {
        (self.state.meter_lockout_latch >> 2) & 0x03
    }

    /// Read a G2 cabinet register by offset relative to `0x0060_0000`.
    #[must_use]
    pub const fn read_g2(&self, offset: u16) -> Option<u32> {
        match offset {
            G2_COIN_OFFSET => Some(self.g2_coin_byte() as u32),
            G2_EXT_ID_OFFSET => Some(self.g2_ext_id_byte() as u32),
            G2_METER_LOCKOUT_OFFSET => Some(self.state.meter_lockout_latch as u32),
            G2_EXT_OUT_OFFSET => Some(self.state.ext_out_latch as u32),
            _ => None,
        }
    }

    /// Write a G2 cabinet register by offset relative to `0x0060_0000` at `now`.
    ///
    /// Returns `true` if `offset` decoded to a cabinet I/O register. Writing
    /// the same meter bit twice without returning low does not increment the
    /// meter counter (`README.md` §5, U-5921).
    pub const fn write_g2(&mut self, now: u64, offset: u16, value: u32) -> bool {
        let [b0, b1, _, _] = value.to_le_bytes();
        match offset {
            G2_COIN_OFFSET => true,
            G2_EXT_ID_OFFSET => {
                self.state.ext_id_latch = b0 & 0xF0;
                true
            }
            G2_METER_LOCKOUT_OFFSET => {
                let next = b0 & 0x0F;
                let prev = self.state.meter_lockout_latch;
                let rising = next & !prev;
                let mut m = 0;
                while m < 2 {
                    let bit = 1u8 << m;
                    if rising & bit != 0 {
                        self.state.meter_edges[m] = self.state.meter_edges[m].saturating_add(1);
                        self.state.last_meter_tick[m] = now;
                    }
                    m += 1;
                }
                self.state.meter_lockout_latch = next;
                true
            }
            G2_EXT_OUT_OFFSET => {
                let next = u16::from_le_bytes([b0, b1]);
                if next != self.state.ext_out_latch {
                    self.state.ext_out_latch = next;
                    self.state.last_ext_out_tick = now;
                }
                true
            }
            _ => false,
        }
    }
}
