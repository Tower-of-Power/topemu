// SPDX-License-Identifier: MPL-2.0
//! NAOMI clock grid constants, dual 93C46 serial EEPROMs (×16 mainboard and
//! ×8 MIE), JVS wire framing/escaping/checksum codec, and standard Type 1
//! (`837-13551`) cabinet I/O node (`README.md` §§2, 3, 6; `plan.md` §§4, 5).

use alloc::vec::Vec;
use top_eeprom_93c46::{
    Eeprom93c46, Organization, State as Eeprom93c46State, Timing as EepromTiming,
};
use top_state::{MemBlock, MemId, Pod, StateError, Stateful};
use top_time::{ClockRatio, DomainId};

/// NAOMI rational scheduler grid on `DomainId::Arcade` (`plan.md` §4).
pub const GRID_DOMAIN: DomainId = DomainId::Arcade;
pub const GRID_HZ: u64 = 529_200_000_000;
pub const GRID_RATIO: ClockRatio = ClockRatio::new(GRID_HZ, 1);

/// Nominal clock rates and exact grid periods (`README.md` §2, `plan.md` §4).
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
pub const JVS_115200_HZ: u64 = 115_200;
pub const JVS_115200_PERIOD: u64 = 4_593_750;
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
    assert!(GRID_HZ == JVS_115200_HZ * JVS_115200_PERIOD);
};

// ---------------------------------------------------------------------------
// NAOMI Serial EEPROMs (93C46 ×16 mainboard & ×8 MIE)
// ---------------------------------------------------------------------------

/// Capacity of each NAOMI 93C46 serial EEPROM (`128` bytes = `1024` bits).
pub const EEPROM_BYTES: usize = 128;

/// Canonical `top-state` memory block IDs for path `[8, 0, i, 0]` (`plan.md` §4).
pub const MAINBOARD_EEPROM_MEM_ID: MemId = MemId {
    path: [8, 0, 0, 0],
    key: 1,
};
pub const MIE_EEPROM_MEM_ID: MemId = MemId {
    path: [8, 0, 1, 0],
    key: 1,
};

/// Mainboard SH-4 port bits driving the ×16 93C46 (`README.md` §3).
pub const SH4_EEPROM_CLK_BIT: u8 = 1 << 2;
pub const SH4_EEPROM_DI_BIT: u8 = 1 << 3;
pub const SH4_EEPROM_DO_BIT: u8 = 1 << 4;
pub const SH4_EEPROM_CS_BIT: u8 = 1 << 5;

/// MIE GPIO 3 / GPIO 5 bits driving the ×8 93C46 (`README.md` §3).
pub const MIE_GPIO3_DI_BIT: u8 = 1 << 4;
pub const MIE_GPIO3_CS_BIT: u8 = 1 << 5;
pub const MIE_GPIO3_CLK_BIT: u8 = 1 << 6;
pub const MIE_GPIO5_DO_BIT: u8 = 1 << 7;
/// MIE GPIO 5 bit 0 reflects `SW1:1` (`1` = 31 kHz, `0` = 15 kHz; `README.md` §2).
pub const MIE_GPIO5_MONITOR_31KHZ_BIT: u8 = 1 << 0;
/// MIE GPIO 5 bit 4 reports active-low cabinet Test switch (`0` = pressed; `README.md` §6).
pub const MIE_GPIO5_TEST_N_BIT: u8 = 1 << 4;
/// MIE GPIO 5 bit 5 reports active-low cabinet Service switch (`0` = pressed; `README.md` §6).
pub const MIE_GPIO5_SERVICE_N_BIT: u8 = 1 << 5;
/// MIE GPIO 5 bit 6 is a second active-low Service input. Its purpose is not
/// certain, so nothing is wired to it and it reads released (`README.md` §6).
pub const MIE_GPIO5_SERVICE2_N_BIT: u8 = 1 << 6;

/// Provisional 5 V 93C46 programming timing in Arcade ticks (`5 ms` per write /
/// erase, `10 ms` for whole-chip ops; `U-5642`).
pub const DEFAULT_EEPROM_TIMING: EepromTiming = EepromTiming {
    write: 5_000 * 529_200,
    erase: 5_000 * 529_200,
    write_all: 10_000 * 529_200,
    erase_all: 10_000 * 529_200,
};

/// Combined POD state for both NAOMI 93C46 devices (mainboard ×16 and MIE ×8).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct NaomiEepromsState {
    #[id(1)]
    pub mainboard: Eeprom93c46State,
    #[id(2)]
    pub mie: Eeprom93c46State,
}

impl NaomiEepromsState {
    #[must_use]
    pub const fn reset_state() -> Self {
        Self {
            mainboard: Eeprom93c46State::reset(Organization::X16),
            mie: Eeprom93c46State::reset(Organization::X8),
        }
    }

    /// Validate both EEPROM states against their fixed physical organisations.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if either device state fails
    /// `top-eeprom-93c46` validation or carries the wrong organisation.
    pub fn validate(&self) -> Result<(), StateError> {
        Eeprom93c46::validate(&self.mainboard, &Organization::X16)?;
        Eeprom93c46::validate(&self.mie, &Organization::X8)?;
        Ok(())
    }
}

/// Pair of physically distinct NAOMI 93C46 serial EEPROMs:
/// - Mainboard SH-4 ×16 `93C46` (64 × 16-bit words)
/// - MIE controller ×8 `93C46` (128 × 8-bit bytes)
///
/// Kept completely independent even though both arrays are 128 bytes
/// (`README.md` §3).
pub struct NaomiEeproms {
    mainboard: Eeprom93c46,
    mie: Eeprom93c46,
}

impl NaomiEeproms {
    /// Construct both EEPROMs from persisted 128-byte images and timing.
    #[must_use]
    pub fn new(
        mainboard_bytes: &[u8; EEPROM_BYTES],
        mie_bytes: &[u8; EEPROM_BYTES],
        timing: EepromTiming,
    ) -> Self {
        Self {
            mainboard: Eeprom93c46::new(
                MAINBOARD_EEPROM_MEM_ID,
                Organization::X16,
                timing,
                mainboard_bytes,
            ),
            mie: Eeprom93c46::new(MIE_EEPROM_MEM_ID, Organization::X8, timing, mie_bytes),
        }
    }

    /// Construct both EEPROMs erased (`0xFF`) with [`DEFAULT_EEPROM_TIMING`].
    #[must_use]
    pub fn erased() -> Self {
        let erased = [0xFF; EEPROM_BYTES];
        Self::new(&erased, &erased, DEFAULT_EEPROM_TIMING)
    }

    /// Drive the mainboard ×16 EEPROM via the SH-4 port byte (`bits 2, 3, 5`).
    pub fn write_mainboard_port(&mut self, now: u64, port_value: u8) {
        let cs = port_value & SH4_EEPROM_CS_BIT != 0;
        let sk = port_value & SH4_EEPROM_CLK_BIT != 0;
        let di = port_value & SH4_EEPROM_DI_BIT != 0;
        self.mainboard.drive(now, cs, sk, di);
    }

    /// Sample the mainboard ×16 EEPROM `DO` pin on SH-4 port bit 4 (side-effect-free).
    #[must_use]
    pub fn read_mainboard_port_do(&self) -> u8 {
        if self.mainboard.data_out() {
            SH4_EEPROM_DO_BIT
        } else {
            0
        }
    }

    /// Drive the MIE ×8 EEPROM via GPIO 3 (bit 4 = DI, 5 = CS, 6 = SK).
    pub fn write_mie_gpio3(&mut self, now: u64, gpio3: u8) {
        let cs = gpio3 & MIE_GPIO3_CS_BIT != 0;
        let sk = gpio3 & MIE_GPIO3_CLK_BIT != 0;
        let di = gpio3 & MIE_GPIO3_DI_BIT != 0;
        self.mie.drive(now, cs, sk, di);
    }

    /// Sample the MIE ×8 EEPROM `DO` pin on GPIO 5 bit 7 (side-effect-free).
    #[must_use]
    pub fn read_mie_gpio5_do(&self) -> u8 {
        if self.mie.data_out() {
            MIE_GPIO5_DO_BIT
        } else {
            0
        }
    }

    /// Advance both EEPROM programming timers to `now`.
    pub fn advance(&mut self, now: u64) {
        self.mainboard.advance(now);
        self.mie.advance(now);
    }

    #[must_use]
    pub const fn mainboard(&self) -> &Eeprom93c46 {
        &self.mainboard
    }

    #[must_use]
    pub const fn mainboard_mut(&mut self) -> &mut Eeprom93c46 {
        &mut self.mainboard
    }

    #[must_use]
    pub const fn mie(&self) -> &Eeprom93c46 {
        &self.mie
    }

    #[must_use]
    pub const fn mie_mut(&mut self) -> &mut Eeprom93c46 {
        &mut self.mie
    }

    /// Side-effect-free view of mainboard ×16 EEPROM bytes.
    #[must_use]
    pub fn mainboard_bytes(&self) -> &[u8] {
        self.mainboard.bytes()
    }

    /// Side-effect-free view of MIE ×8 EEPROM bytes.
    #[must_use]
    pub fn mie_bytes(&self) -> &[u8] {
        self.mie.bytes()
    }

    /// Visit both durable `MemBlock`s in canonical `MemId` order.
    pub fn visit_blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        self.mainboard.blocks(&mut visit);
        self.mie.blocks(&mut visit);
    }

    /// Mutably visit both durable `MemBlock`s in canonical `MemId` order.
    pub fn visit_blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        self.mainboard.blocks_mut(&mut visit);
        self.mie.blocks_mut(&mut visit);
    }

    #[must_use]
    pub fn save_state(&self) -> NaomiEepromsState {
        let mut mainboard = Eeprom93c46State::reset(Organization::X16);
        let mut mie = Eeprom93c46State::reset(Organization::X8);
        self.mainboard.save_scalars(&mut mainboard);
        self.mie.save_scalars(&mut mie);
        NaomiEepromsState { mainboard, mie }
    }

    /// Validate and restore both EEPROM states without mutating on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if either state is invalid.
    pub fn load_state(&mut self, state: NaomiEepromsState) -> Result<(), StateError> {
        state.validate()?;
        self.mainboard.load_scalars(&state.mainboard);
        self.mie.load_scalars(&state.mie);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// JVS Wire Framing, Escaping, Checksum Validation & Command Codec
// ---------------------------------------------------------------------------

/// JVS frame start sync byte (never escaped when starting a frame).
pub const JVS_SYNC: u8 = 0xE0;
/// JVS escape prefix inside body/checksum (`0xD0` -> `D0 CF`, `0xE0` -> `D0 DF`).
pub const JVS_MARK: u8 = 0xD0;
/// JVS host address (`0x00`).
pub const JVS_HOST_ADDR: u8 = 0x00;
/// JVS broadcast destination (`0xFF`).
pub const JVS_BROADCAST_ADDR: u8 = 0xFF;
/// Maximum payload bytes in one JVS frame (`length = payload.len() + 1 <= 255`).
pub const JVS_MAX_PAYLOAD: usize = 254;

/// JVS reply packet status codes (`README.md` §6).
pub const JVS_STATUS_OK: u8 = 0x01;
pub const JVS_STATUS_UNKNOWN_CMD: u8 = 0x02;
pub const JVS_STATUS_CHECKSUM_ERR: u8 = 0x03;
pub const JVS_STATUS_OVERFLOW: u8 = 0x04;

/// JVS per-command report codes.
pub const JVS_REPORT_OK: u8 = 0x01;
pub const JVS_REPORT_PARAM_ERR: u8 = 0x02;
pub const JVS_REPORT_DATA_ERR: u8 = 0x03;
pub const JVS_REPORT_BUSY: u8 = 0x04;

/// JVS command opcodes (`README.md` §6).
pub const JVS_CMD_RESET: u8 = 0xF0;
pub const JVS_CMD_RESET_ARG: u8 = 0xD9;
pub const JVS_CMD_SET_ADDR: u8 = 0xF1;
pub const JVS_CMD_IO_IDENT: u8 = 0x10;
pub const JVS_CMD_CMD_REV: u8 = 0x11;
pub const JVS_CMD_JVS_REV: u8 = 0x12;
pub const JVS_CMD_COMM_REV: u8 = 0x13;
pub const JVS_CMD_FEATURES: u8 = 0x14;
pub const JVS_CMD_MAIN_ID: u8 = 0x15;
pub const JVS_CMD_READ_SWITCHES: u8 = 0x20;
pub const JVS_CMD_READ_COINS: u8 = 0x21;
pub const JVS_CMD_READ_ANALOG: u8 = 0x22;
pub const JVS_CMD_READ_ROTARY: u8 = 0x23;
pub const JVS_CMD_READ_SCREEN_POS: u8 = 0x25;
pub const JVS_CMD_SUB_COIN: u8 = 0x30;
pub const JVS_CMD_ADD_COIN: u8 = 0x31;
pub const JVS_CMD_WRITE_GPO: u8 = 0x32;
pub const JVS_CMD_WRITE_GPO_BIT: u8 = 0x38;

/// Sega Type 1 `837-13551` identification string (`README.md` §6).
pub const TYPE1_IO_IDENT: &[u8] = b"SEGA ENTERPRISES,LTD.;I/O BD JVS;837-13551 ;Ver1.00;98/10";
/// Type 1 coin counter modulus (`16,384` = 14-bit counter; `README.md` §6).
pub const TYPE1_COIN_MODULUS: u16 = 16_384;
/// Number of players supported on Type 1 `837-13551`.
pub const TYPE1_PLAYERS: u8 = 2;
/// Number of switch bits per player on Type 1 `837-13551`.
pub const TYPE1_SWITCH_BITS: u8 = 13;
/// Number of coin slots on Type 1 `837-13551`.
pub const TYPE1_COIN_SLOTS: u8 = 2;
/// Number of analog channels on Type 1 `837-13551`.
pub const TYPE1_ANALOG_CHANNELS: u8 = 8;
/// Resolution bits per analog channel on Type 1 `837-13551`.
pub const TYPE1_ANALOG_BITS: u8 = 10;
/// Number of general-purpose outputs on Type 1 `837-13551` (high 6 bits).
pub const TYPE1_GPO_COUNT: u8 = 6;
/// Valid output mask for a 6-output board (`bits 7..=2`; `README.md` §6).
pub const TYPE1_GPO_MASK: u8 = 0xFC;

/// Decoded JVS packet (unescaped, checksum verified).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JvsPacket {
    pub node: u8,
    pub payload: Vec<u8>,
}

/// Errors encoding or decoding a JVS wire frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JvsFrameError {
    /// Payload exceeds 254 bytes (`length = payload + 1` does not fit in `u8`).
    PayloadTooLarge,
    /// Frame does not start with sync byte `0xE0`.
    MissingSync,
    /// Frame ended before destination, length, payload and checksum completed.
    Truncated,
    /// Trailing `0xD0` escape marker with no following byte.
    DanglingEscape,
    /// Byte following `0xD0` did not decode to reserved `0xD0` (`0xCF`) or
    /// `0xE0` (`0xDF`).
    InvalidEscape(u8),
    /// Unescaped `0xE0` sync appeared inside the frame body.
    UnexpectedSync,
    /// Length byte was `0` (must be at least `1` for the checksum byte).
    ZeroLength,
    /// Unescaped body length did not match the declared length byte.
    LengthMismatch { expected: usize, actual: usize },
    /// Checksum byte did not match `(node + length + sum(payload)) mod 256`.
    BadChecksum { expected: u8, actual: u8 },
}

fn push_escaped(out: &mut Vec<u8>, byte: u8) {
    if byte == JVS_MARK || byte == JVS_SYNC {
        out.push(JVS_MARK);
        out.push(byte - 1);
    } else {
        out.push(byte);
    }
}

/// Encode a JVS frame with sync `0xE0`, escaping (`0xD0`/`0xE0` -> `0xD0, b-1`)
/// across node, length, payload and checksum (`README.md` §6).
///
/// # Errors
/// Returns [`JvsFrameError::PayloadTooLarge`] if `payload.len() > 254`.
pub fn encode_jvs_frame(node: u8, payload: &[u8]) -> Result<Vec<u8>, JvsFrameError> {
    if payload.len() > JVS_MAX_PAYLOAD {
        return Err(JvsFrameError::PayloadTooLarge);
    }
    let length = u8::try_from(payload.len() + 1).map_err(|_| JvsFrameError::PayloadTooLarge)?;
    let mut sum = node.wrapping_add(length);
    for &b in payload {
        sum = sum.wrapping_add(b);
    }

    let mut out = Vec::with_capacity(payload.len() + 4);
    out.push(JVS_SYNC);
    push_escaped(&mut out, node);
    push_escaped(&mut out, length);
    for &b in payload {
        push_escaped(&mut out, b);
    }
    push_escaped(&mut out, sum);
    Ok(out)
}

/// Decode and validate a single JVS wire frame (`README.md` §6).
///
/// Unescapes `0xD0 0xCF -> 0xD0` and `0xD0 0xDF -> 0xE0`, verifies the
/// unescaped length (`payload.len() + 1`) and checks `(node + len + sum) mod 256`.
///
/// # Errors
/// Returns a [`JvsFrameError`] describing any framing, escape, length or
/// checksum violation.
pub fn decode_jvs_frame(wire: &[u8]) -> Result<JvsPacket, JvsFrameError> {
    let Some((&first, rest)) = wire.split_first() else {
        return Err(JvsFrameError::Truncated);
    };
    if first != JVS_SYNC {
        return Err(JvsFrameError::MissingSync);
    }

    let mut unescaped = Vec::with_capacity(rest.len());
    let mut iter = rest.iter().copied();
    while let Some(b) = iter.next() {
        match b {
            JVS_SYNC => return Err(JvsFrameError::UnexpectedSync),
            JVS_MARK => {
                let next = iter.next().ok_or(JvsFrameError::DanglingEscape)?;
                if next == JVS_MARK - 1 || next == JVS_SYNC - 1 {
                    unescaped.push(next + 1);
                } else {
                    return Err(JvsFrameError::InvalidEscape(next));
                }
            }
            _ => unescaped.push(b),
        }
    }

    if unescaped.len() < 3 {
        return Err(JvsFrameError::Truncated);
    }
    let node = unescaped[0];
    let length = unescaped[1];
    if length == 0 {
        return Err(JvsFrameError::ZeroLength);
    }
    let expected_body = usize::from(length);
    let actual_body = unescaped.len() - 2;
    if actual_body != expected_body {
        return Err(JvsFrameError::LengthMismatch {
            expected: expected_body,
            actual: actual_body,
        });
    }

    let payload_end = unescaped.len() - 1;
    let payload = &unescaped[2..payload_end];
    let actual_sum = unescaped[payload_end];
    let mut expected_sum = node.wrapping_add(length);
    for &b in payload {
        expected_sum = expected_sum.wrapping_add(b);
    }
    if actual_sum != expected_sum {
        return Err(JvsFrameError::BadChecksum {
            expected: expected_sum,
            actual: actual_sum,
        });
    }

    Ok(JvsPacket {
        node,
        payload: payload.to_vec(),
    })
}

// ---------------------------------------------------------------------------
// Standard Cabinet Inputs & Type 1 (837-13551) JVS I/O Node
// ---------------------------------------------------------------------------

/// Active-high logical player digital input bits (13 bits per player on Type 1).
pub const PLAYER_START: u16 = 1 << 0;
pub const PLAYER_SERVICE: u16 = 1 << 1;
pub const PLAYER_UP: u16 = 1 << 2;
pub const PLAYER_DOWN: u16 = 1 << 3;
pub const PLAYER_LEFT: u16 = 1 << 4;
pub const PLAYER_RIGHT: u16 = 1 << 5;
pub const PLAYER_PUSH1: u16 = 1 << 6;
pub const PLAYER_PUSH2: u16 = 1 << 7;
pub const PLAYER_PUSH3: u16 = 1 << 8;
pub const PLAYER_PUSH4: u16 = 1 << 9;
pub const PLAYER_PUSH5: u16 = 1 << 10;
pub const PLAYER_PUSH6: u16 = 1 << 11;
pub const PLAYER_PUSH7: u16 = 1 << 12;
pub const PLAYER_VALID_MASK: u16 = 0x1FFF;

/// Active-high logical cabinet switch bits.
pub const CABINET_TEST: u8 = 1 << 0;
pub const CABINET_TILT: u8 = 1 << 1;
pub const CABINET_COIN1: u8 = 1 << 2;
pub const CABINET_COIN2: u8 = 1 << 3;
pub const CABINET_SERVICE: u8 = 1 << 4;
pub const CABINET_VALID_MASK: u8 = 0x1F;

/// Centered 16-bit analog channel resting value.
pub const ANALOG_CENTER: u16 = 0x8000;

/// Encode a 13-bit active-high logical player mask into the two big-endian JVS
/// `0x20` player switch bytes (`README.md` §6).
#[must_use]
pub const fn encode_jvs_player_switches(player_bits: u16, extra_service: bool) -> [u8; 2] {
    let mut hi = 0u8;
    let mut lo = 0u8;
    if player_bits & PLAYER_START != 0 {
        hi |= 1 << 7;
    }
    if player_bits & PLAYER_SERVICE != 0 || extra_service {
        hi |= 1 << 6;
    }
    if player_bits & PLAYER_UP != 0 {
        hi |= 1 << 5;
    }
    if player_bits & PLAYER_DOWN != 0 {
        hi |= 1 << 4;
    }
    if player_bits & PLAYER_LEFT != 0 {
        hi |= 1 << 3;
    }
    if player_bits & PLAYER_RIGHT != 0 {
        hi |= 1 << 2;
    }
    if player_bits & PLAYER_PUSH1 != 0 {
        hi |= 1 << 1;
    }
    if player_bits & PLAYER_PUSH2 != 0 {
        hi |= 1 << 0;
    }
    if player_bits & PLAYER_PUSH3 != 0 {
        lo |= 1 << 7;
    }
    if player_bits & PLAYER_PUSH4 != 0 {
        lo |= 1 << 6;
    }
    if player_bits & PLAYER_PUSH5 != 0 {
        lo |= 1 << 5;
    }
    if player_bits & PLAYER_PUSH6 != 0 {
        lo |= 1 << 4;
    }
    if player_bits & PLAYER_PUSH7 != 0 {
        lo |= 1 << 3;
    }
    [hi, lo]
}

/// Encode system switches (Test bit 7, Tilt bit 6) for JVS `0x20`.
#[must_use]
pub const fn encode_jvs_system_byte(cabinet_switches: u8) -> u8 {
    let mut out = 0u8;
    if cabinet_switches & CABINET_TEST != 0 {
        out |= 1 << 7;
    }
    if cabinet_switches & CABINET_TILT != 0 {
        out |= 1 << 6;
    }
    out
}

/// Serializable POD state of the Type 1 JVS I/O node and standard cabinet
/// inputs (path `[8, 0, 2, 0]` in `plan.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct JvsIoState {
    /// Assigned JVS address (`0` = unassigned; `1..=0xFE` = assigned).
    #[id(1)]
    pub address: u8,
    /// Active-high player switch states (`[P1, P2]`).
    #[id(2)]
    pub players: [u16; 2],
    /// Active-high cabinet switches (`CABINET_*`).
    #[id(3)]
    pub switches: u8,
    /// Previous coin level bits (`bit 0 = coin 1`, `bit 1 = coin 2`) for
    /// single-edge detection across updates and state restores.
    #[id(4)]
    pub prev_coin_levels: u8,
    /// Per-slot 14-bit coin counters (`0..16,384`; `README.md` §6).
    #[id(5)]
    pub coin_counts: [u16; 2],
    /// 8 × 16-bit analog channels (big-endian on wire).
    #[id(6)]
    pub analog: [u16; 8],
    /// Latched 6-output digital register (high 6 bits: `bits 7..=2`).
    #[id(7)]
    pub outputs: u8,
    /// Count of JVS `F0 D9` resets received.
    #[id(8)]
    pub reset_count: u32,
}

impl JvsIoState {
    #[must_use]
    pub const fn reset_state() -> Self {
        Self {
            address: 0,
            players: [0; 2],
            switches: 0,
            prev_coin_levels: 0,
            coin_counts: [0; 2],
            analog: [ANALOG_CENTER; 8],
            outputs: 0,
            reset_count: 0,
        }
    }

    /// Validate JVS I/O state invariants before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if address, switch masks, coin
    /// counters or output mask violate Type 1 hardware bounds.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.address == JVS_BROADCAST_ADDR {
            return Err(StateError::InvalidScalar);
        }
        if self.players[0] & !PLAYER_VALID_MASK != 0 || self.players[1] & !PLAYER_VALID_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        if self.switches & !CABINET_VALID_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        if self.prev_coin_levels & !0x03 != 0 {
            return Err(StateError::InvalidScalar);
        }
        if self.coin_counts[0] >= TYPE1_COIN_MODULUS || self.coin_counts[1] >= TYPE1_COIN_MODULUS {
            return Err(StateError::InvalidScalar);
        }
        if self.outputs & !TYPE1_GPO_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Standard Sega Type 1 (`837-13551`) JVS cabinet I/O node (`README.md` §6).
pub struct JvsIoNode {
    state: JvsIoState,
}

impl JvsIoNode {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: JvsIoState::reset_state(),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &JvsIoState {
        &self.state
    }

    #[must_use]
    pub const fn save_state(&self) -> JvsIoState {
        self.state
    }

    /// Validate and restore POD state without mutating live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` fails validation.
    pub const fn load_state(&mut self, state: JvsIoState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        self.state = state;
        Ok(())
    }

    #[must_use]
    pub const fn address(&self) -> Option<u8> {
        if self.state.address == 0 {
            None
        } else {
            Some(self.state.address)
        }
    }

    /// JVS sense-line output toward upstream nodes: `true` (`2.5 V` / ready to
    /// claim) while unassigned, `false` (`0 V` / grounded) once addressed.
    #[must_use]
    pub const fn sense_out(&self) -> bool {
        self.state.address == 0
    }

    #[must_use]
    pub const fn coin_counts(&self) -> [u16; 2] {
        self.state.coin_counts
    }

    #[must_use]
    pub const fn outputs(&self) -> u8 {
        self.state.outputs
    }

    /// Update 2P digital, cabinet switches and 8 analog channels.
    ///
    /// Coin counters increment strictly on rising edges (`0 -> 1`) modulo
    /// `16,384`. Holding a coin switch across repeated updates or polling JVS
    /// `0x21` multiple times never mints a duplicate credit (`README.md` §9
    /// quirk 7).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if undefined player or cabinet
    /// switch bits are set.
    pub const fn set_inputs(
        &mut self,
        players: [u16; 2],
        switches: u8,
        analog: [u16; 8],
    ) -> Result<(), StateError> {
        if players[0] & !PLAYER_VALID_MASK != 0
            || players[1] & !PLAYER_VALID_MASK != 0
            || switches & !CABINET_VALID_MASK != 0
        {
            return Err(StateError::InvalidScalar);
        }
        let next_coins = ((switches & CABINET_COIN1) != 0) as u8
            | ((((switches & CABINET_COIN2) != 0) as u8) << 1);
        let rising = next_coins & !self.state.prev_coin_levels;
        if rising & 0x01 != 0 {
            self.state.coin_counts[0] = (self.state.coin_counts[0] + 1) % TYPE1_COIN_MODULUS;
        }
        if rising & 0x02 != 0 {
            self.state.coin_counts[1] = (self.state.coin_counts[1] + 1) % TYPE1_COIN_MODULUS;
        }
        self.state.prev_coin_levels = next_coins;
        self.state.players = players;
        self.state.switches = switches;
        self.state.analog = analog;
        Ok(())
    }

    /// Process a raw JVS wire frame given the downstream `sense_in` state
    /// (`false` at the far end of the bus or when all downstream nodes are
    /// already addressed, `true` when an unassigned node still sits downstream).
    ///
    /// Returns:
    /// - `Ok(Some(reply_wire))`: valid encoded reply frame addressed to host `0x00`
    /// - `Ok(None)`: packet was not addressed to this node, or was a silent
    ///   broadcast reset (`F0 D9`)
    /// - `Err(JvsFrameError)`: framing or checksum error on the wire
    ///
    /// # Errors
    /// Propagates [`JvsFrameError`] from frame decoding/validation.
    pub fn handle_wire_frame(
        &mut self,
        wire: &[u8],
        downstream_unassigned: bool,
    ) -> Result<Option<Vec<u8>>, JvsFrameError> {
        let packet = decode_jvs_frame(wire)?;
        let Some(reply_payload) = self.handle_packet(&packet, downstream_unassigned) else {
            return Ok(None);
        };
        encode_jvs_frame(JVS_HOST_ADDR, &reply_payload).map(Some)
    }

    /// Process a decoded JVS packet and return the reply payload (starting with
    /// packet status byte) if this node should reply.
    #[must_use]
    pub fn handle_packet(
        &mut self,
        packet: &JvsPacket,
        downstream_unassigned: bool,
    ) -> Option<Vec<u8>> {
        let is_broadcast = packet.node == JVS_BROADCAST_ADDR;
        if !is_broadcast && (self.state.address == 0 || packet.node != self.state.address) {
            return None;
        }

        let mut reply = Vec::new();
        reply.push(JVS_STATUS_OK);
        let mut produced_reply = false;
        let mut cursor = 0usize;
        let data = &packet.payload;

        while cursor < data.len() {
            let cmd = data[cursor];
            cursor += 1;
            match cmd {
                JVS_CMD_RESET => {
                    if data.get(cursor) == Some(&JVS_CMD_RESET_ARG) {
                        cursor += 1;
                        self.state.address = 0;
                        self.state.outputs = 0;
                        self.state.reset_count = self.state.reset_count.saturating_add(1);
                    } else {
                        return Some(alloc::vec![JVS_STATUS_UNKNOWN_CMD]);
                    }
                }
                JVS_CMD_SET_ADDR => {
                    let Some(&new_addr) = data.get(cursor) else {
                        return Some(alloc::vec![JVS_STATUS_OK, JVS_REPORT_PARAM_ERR]);
                    };
                    cursor += 1;
                    if is_broadcast
                        && self.state.address == 0
                        && !downstream_unassigned
                        && new_addr != JVS_HOST_ADDR
                        && new_addr != JVS_BROADCAST_ADDR
                    {
                        self.state.address = new_addr;
                        reply.push(JVS_REPORT_OK);
                        produced_reply = true;
                    }
                }
                _ if is_broadcast => return None,
                _ => {
                    if !self.dispatch_addressed_cmd(cmd, data, &mut cursor, &mut reply) {
                        return Some(alloc::vec![JVS_STATUS_UNKNOWN_CMD]);
                    }
                    produced_reply = true;
                }
            }
        }

        if produced_reply { Some(reply) } else { None }
    }

    fn dispatch_addressed_cmd(
        &mut self,
        cmd: u8,
        data: &[u8],
        cursor: &mut usize,
        reply: &mut Vec<u8>,
    ) -> bool {
        match cmd {
            JVS_CMD_IO_IDENT => {
                reply.push(JVS_REPORT_OK);
                reply.extend_from_slice(TYPE1_IO_IDENT);
                reply.push(0x00);
            }
            JVS_CMD_CMD_REV => reply.extend_from_slice(&[JVS_REPORT_OK, 0x11]),
            JVS_CMD_JVS_REV => reply.extend_from_slice(&[JVS_REPORT_OK, 0x20]),
            JVS_CMD_COMM_REV => reply.extend_from_slice(&[JVS_REPORT_OK, 0x10]),
            JVS_CMD_FEATURES => {
                reply.push(JVS_REPORT_OK);
                reply.extend_from_slice(&[
                    0x01,
                    TYPE1_PLAYERS,
                    TYPE1_SWITCH_BITS,
                    0x00,
                    0x02,
                    TYPE1_COIN_SLOTS,
                    0x00,
                    0x00,
                    0x03,
                    TYPE1_ANALOG_CHANNELS,
                    TYPE1_ANALOG_BITS,
                    0x00,
                    0x12,
                    TYPE1_GPO_COUNT,
                    0x00,
                    0x00,
                    0x00,
                ]);
            }
            JVS_CMD_MAIN_ID => {
                while *cursor < data.len() {
                    let b = data[*cursor];
                    *cursor += 1;
                    if b == 0 {
                        break;
                    }
                }
                reply.push(JVS_REPORT_OK);
            }
            JVS_CMD_READ_SWITCHES | JVS_CMD_READ_COINS | JVS_CMD_READ_ANALOG => {
                self.handle_read_cmd(cmd, data, cursor, reply);
            }
            JVS_CMD_SUB_COIN | JVS_CMD_ADD_COIN | JVS_CMD_WRITE_GPO | JVS_CMD_WRITE_GPO_BIT => {
                self.handle_write_cmd(cmd, data, cursor, reply);
            }
            _ => return false,
        }
        true
    }

    fn handle_read_cmd(&self, cmd: u8, data: &[u8], cursor: &mut usize, reply: &mut Vec<u8>) {
        match cmd {
            JVS_CMD_READ_SWITCHES => {
                let (Some(&players), Some(&bytes_per_player)) =
                    (data.get(*cursor), data.get(*cursor + 1))
                else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    *cursor = data.len();
                    return;
                };
                *cursor += 2;
                if players > TYPE1_PLAYERS || bytes_per_player > 2 {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    return;
                }
                reply.push(JVS_REPORT_OK);
                reply.push(encode_jvs_system_byte(self.state.switches));
                let b_count = usize::from(bytes_per_player);
                for p in 0..usize::from(players) {
                    let extra_service = p == 0 && (self.state.switches & CABINET_SERVICE != 0);
                    let bytes = encode_jvs_player_switches(self.state.players[p], extra_service);
                    reply.extend_from_slice(&bytes[..b_count]);
                }
            }
            JVS_CMD_READ_COINS => {
                let Some(&slots) = data.get(*cursor) else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    *cursor = data.len();
                    return;
                };
                *cursor += 1;
                if slots > TYPE1_COIN_SLOTS {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    return;
                }
                reply.push(JVS_REPORT_OK);
                for s in 0..usize::from(slots) {
                    let count = self.state.coin_counts[s] & 0x3FFF;
                    reply.extend_from_slice(&count.to_be_bytes());
                }
            }
            JVS_CMD_READ_ANALOG => {
                let Some(&channels) = data.get(*cursor) else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    *cursor = data.len();
                    return;
                };
                *cursor += 1;
                if channels > TYPE1_ANALOG_CHANNELS {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    return;
                }
                reply.push(JVS_REPORT_OK);
                for ch in 0..usize::from(channels) {
                    reply.extend_from_slice(&self.state.analog[ch].to_be_bytes());
                }
            }
            _ => {}
        }
    }

    fn handle_write_cmd(&mut self, cmd: u8, data: &[u8], cursor: &mut usize, reply: &mut Vec<u8>) {
        match cmd {
            JVS_CMD_SUB_COIN | JVS_CMD_ADD_COIN => {
                let (Some(&slot), Some(&hi), Some(&lo)) = (
                    data.get(*cursor),
                    data.get(*cursor + 1),
                    data.get(*cursor + 2),
                ) else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    *cursor = data.len();
                    return;
                };
                *cursor += 3;
                if slot == 0 || slot > TYPE1_COIN_SLOTS {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    return;
                }
                let delta = u16::from_be_bytes([hi, lo]);
                let idx = usize::from(slot - 1);
                if cmd == JVS_CMD_SUB_COIN {
                    self.state.coin_counts[idx] = self.state.coin_counts[idx].saturating_sub(delta);
                } else {
                    let sum = u32::from(self.state.coin_counts[idx]) + u32::from(delta);
                    let wrapped = sum % u32::from(TYPE1_COIN_MODULUS);
                    self.state.coin_counts[idx] = u16::try_from(wrapped).unwrap_or(0);
                }
                reply.push(JVS_REPORT_OK);
            }
            JVS_CMD_WRITE_GPO => {
                let Some(&count) = data.get(*cursor) else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    *cursor = data.len();
                    return;
                };
                *cursor += 1;
                let count_usize = usize::from(count);
                if *cursor + count_usize > data.len() {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    *cursor = data.len();
                    return;
                }
                if count_usize >= 1 {
                    self.state.outputs = data[*cursor] & TYPE1_GPO_MASK;
                }
                *cursor += count_usize;
                reply.push(JVS_REPORT_OK);
            }
            JVS_CMD_WRITE_GPO_BIT => {
                let (Some(&index), Some(&val)) = (data.get(*cursor), data.get(*cursor + 1)) else {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    *cursor = data.len();
                    return;
                };
                *cursor += 2;
                if index == 0 || index > TYPE1_GPO_COUNT {
                    reply.push(JVS_REPORT_PARAM_ERR);
                    return;
                }
                let bit = 1u8 << (8 - index);
                if val != 0 {
                    self.state.outputs |= bit;
                } else {
                    self.state.outputs &= !bit;
                }
                reply.push(JVS_REPORT_OK);
            }
            _ => {}
        }
    }
}

impl Default for JvsIoNode {
    fn default() -> Self {
        Self::new()
    }
}
