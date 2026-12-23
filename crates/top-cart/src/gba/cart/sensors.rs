// SPDX-License-Identifier: MPL-2.0
//! Game Pak solar counter, gyro ADC, tilt ADC and rumble motor.
//!
//! ## Used in
//!
//! Boktai (solar plus RTC), `WarioWare`: Twisted! (Z gyro plus rumble),
//! Drill Dozer (rumble), and Yoshi Topsy-Turvy (X/Y tilt).
//!
//! ## Overview
//!
//! Solar comparison, gyro serial shifting and rumble are driven by
//! GPIO writes. The tilt ADC is on the parallel backup bus and uses the
//! cartridge PHI line. Session inputs provide deterministic light/ADC
//! values. The cartridge signals motor transitions and keeps the on-time the
//! session reports to the host. \[1]\[2]\[3]\[4]
//!
//! ## Register / port map
//!
//! | Device | Write | Read |
//! |---|---|---|
//! | Solar | GPIO 0 clock, GPIO 1 reset | GPIO 3 comparator |
//! | Gyro | GPIO 0 start, GPIO 1 serial clock | GPIO 2 serial data |
//! | Rumble | GPIO 3 motor enable | Output latch via GPIO, when supported |
//! | Tilt | 0E008000=55h, then 0E008100=AAh | 0E008200 X low, 0E008300 X high/status, 0E008400 Y low, 0E008500 Y high |
//!
//! ## Behaviour and quirks
//!
//! 1. **Solar (single-source NanoBoyAdvance, documented board, \[1]\[2]\[3]).**
//!    The 74LV4040 counter drives a resistor-ladder DAC using its low eight
//!    bits. A TLV272 comparator returns high when the ramp exceeds sensor
//!    voltage. Configure GPIO 0/1 as outputs, 3 as input, and keep RTC CS
//!    low for a measurement. GPIO 1 high clears the count. Release reset,
//!    and clock high then low on GPIO 0. NanoBoyAdvance increments on
//!    falling edge and gives reset priority. For a session brightness byte
//!    in 0–255 (dark to bright), set threshold to 255 minus brightness.
//!    GPIO 3 is high when the count is strictly greater than threshold.
//!    NBA does not gate the counter on RTC CS and wraps the eight-bit counter after 255.
//!    mGBA gates on CS low, increments on rising edge, and uses an inclusive
//!    comparison. Measured count codes are board/clock dependent, with
//!    around E8h for darkness, D0h–DFh near a 100 W bulb and 50h–5Fh around
//!    maximum on the Boktai gauge. Software typically tries 256 pulses and
//!    recognizes timeout near the dark end. Exact behavior after the normal
//!    measurement window is U-2661.
//! 2. **Gyro (documented, single-source mGBA for shift edge, \[1]\[3]).**
//!    Configure direction Bh (bit 2 input). With serial clock high, pulse
//!    GPIO 0 high then low to latch a Z-axis sample. Sample the first output
//!    while the clock is high before issuing any falling edges, then move
//!    to the next output with every GPIO 1 falling edge. The first four
//!    bits are zero, then 12 ADC bits MSB first, then zeros. A stable high
//!    start level may resample on writes in mGBA. The guide reports that
//!    game code spaces its clock toggles by at least three sequential ARM
//!    instructions in WS0 with WAITCNT=45B7h. Use latched 12-bit input
//!    000h–FFFh, centered at measured 6C0h (mGBA host centering is 700h).
//!    Example codes: 354h/64Dh/6A3h are shock/fast/slow counterclockwise,
//!    6DAh/73Ah/9E3h slow/fast/shock clockwise. Software can interpret 000h
//!    or `FFFh` as absent sensor. The physical axle orientation is invariant
//!    across front- and back-loading slots.
//! 3. **Tilt (documented, mGBA/Mesen2 consensus for valid sequence,
//!    \[1]\[3]\[4]).** The normal hardware sequence assumes software
//!    has set WAITCNT to 4 MHz PHI and eight backup-bus wait clocks.
//!    Write 55h to arm/reset
//!    the sample latch then `AAh` to commit both axes together. Expose one
//!    12-bit reading per axis (000h–FFFh). Low registers hold eight bits,
//!    high registers hold the top four in bits 3:0. X high bit 7 is ADC
//!    ready, and other high-register bits read zero. Software polls it
//!    before reading. The valid-sequence reference model has immediate
//!    completion and always reads ready. Ignore an `AAh` without a preceding
//!    arm. Mesen2 decodes a wider range using the register page nibble,
//!    while mGBA decodes the six exact offsets and returns `FFh` elsewhere.
//!    Use exact offsets and no synthetic conversion delay as baseline.
//!    GBATEK measures X around 2AFh–477h (center 392h) and Y around
//!    2C3h–480h (center 3A0h). Distinguish representable codes from typical
//!    physical range. Slot orientation/calibration belongs to the session.
//!    Writes of other values to the two control offsets are dropped and
//!    never reach the backup chip.
//! 4. **Rumble (documented, corroborated by mGBA, \[1]\[3]).** Motor state
//!    is on for a driven high GPIO 3 and off for low or input (pulldown).
//!    Maintain the level across unrelated pin activity. Deliver the level
//!    change with emulated time to the host. This is a sustained logic level.
//!    A cart without the motor must not emit motor output.
//!
//! ## Implementation
//!
//! [`SensorState`] is the `GBAN` record, present only on boards with one of
//! these devices, so other machines keep their layout and identity. It holds
//! the last session sample, the solar counter, the gyro shift register, the
//! tilt latches and the motor level. Motor on-time is a running total of
//! emulated edges, from which a host derives the duty of a confirmed field
//! without changing machine state.
//!
//! ## Independent test vectors
//!
//! 1. With direction 7h, select brightness `FDh` (threshold 2) and reset
//!    via data 2h then 0h. The third falling edge is the first with bit
//!    3 high, and the next reset clears it. At brightness 0, bit 3 stays
//!    low through 256 pulses, including wrap to zero. GPIO 0 held high adds no count.
//! 2. Begin a gyro sample with 0xA53 on direction Bh. Read once before the
//!    first falling edge and once after each of 15 falling edges. The
//!    stream is 0000101001010011. Further clocks return zero. Change
//!    session input halfway through and expect the latched bits to survive.
//! 3. Arm/trigger tilt with inputs X=392h and Y=3A0h. Read four result
//!    addresses in order and get 92 83 A0 03h. Set new inputs X=477h,
//!    Y=2C3h and write a lone `AAh`. Results stay the same. A fresh valid
//!    pair gives 77 84 C3 02h.
//! 4. With GPIO 3 output, write data 08h, then 0Bh, then 09h, then 01h.
//!    Expect one motor-on transition and one motor-off transition. Re-drive
//!    bit 3 high then make it input and expect off via the pulldown.
//!
//! ## Known unknowns
//!
//! - U-2661 — Solar wrap/gating at RTC CS and real gyro/solar conversion
//!   settling versus clock spacing. Use the specified digital baselines.
//! - U-2662 — Tilt conversion latency, PHI gating and alias decoding on
//!   hardware, and wiring of rumble-only revisions. Use the observed
//!   firmware-facing protocol and enable features through board metadata.
//!
//! ## References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartsolarsensor),
//!    `gbatek.htm:4294–4305,4382–4545,4560–4577`.
//! 2. [NanoBoyAdvance], `src/nba/src/hw/rom/gpio/solar_sensor.cc:8–36` and
//!    `src/nba/include/nba/rom/gpio/solar_sensor.hh:21–31`.
//! 3. [mGBA], `src/gba/cart/gpio.c:336–484` (gyro, solar, tilt and rumble)
//!    and `src/gba/overrides.c:23–31,54–56,193–200` (board metadata).
//! 4. [Mesen2], `Core/GBA/Cart/GbaTiltSensor.h:73–106`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c

use top_state::Pod;
use top_time::GbaCut;

use super::SensorWiring;
use crate::gba::ports::{RumbleTransition, SensorSample};

/// Solar GPIO pins.
const SOLAR_CLOCK: u8 = 1;
const SOLAR_RESET: u8 = 2;
/// Gyro GPIO pins.
const GYRO_START: u8 = 1;
const GYRO_CLOCK: u8 = 2;
/// Motor GPIO pin.
const MOTOR: u8 = 8;

/// The tilt registers in the 0E region.
const TILT_ARM: u32 = 0x0e00_8000;
const TILT_COMMIT: u32 = 0x0e00_8100;
const TILT_X_LOW: u32 = 0x0e00_8200;
const TILT_X_HIGH: u32 = 0x0e00_8300;
const TILT_Y_LOW: u32 = 0x0e00_8400;
const TILT_Y_HIGH: u32 = 0x0e00_8500;
const TILT_READY: u8 = 0x80;

/// The `GBAN` record: sensor latches, GPIO progress and motor level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct SensorState {
    #[id(1)]
    solar: u8,
    #[id(2)]
    gyro_z: u16,
    #[id(3)]
    tilt_x: u16,
    #[id(4)]
    tilt_y: u16,
    #[id(5)]
    solar_count: u8,
    #[id(6)]
    gyro_shift: u16,
    #[id(7)]
    tilt_armed: bool,
    #[id(8)]
    latched_x: u16,
    #[id(9)]
    latched_y: u16,
    #[id(10)]
    motor: bool,
    /// Edge of the last motor-on transition, zero while off.
    #[id(11)]
    motor_since: u64,
    /// Edges the motor ran before that transition.
    #[id(12)]
    motor_total: u64,
}

impl Default for SensorState {
    fn default() -> Self {
        Self::cold()
    }
}

impl SensorState {
    /// Power-on latches with the neutral sample.
    #[must_use]
    pub fn cold() -> Self {
        let sample = SensorSample::default();
        Self {
            solar: sample.solar,
            gyro_z: sample.gyro_z.get(),
            tilt_x: sample.tilt_x.get(),
            tilt_y: sample.tilt_y.get(),
            solar_count: 0,
            gyro_shift: 0,
            tilt_armed: false,
            latched_x: 0,
            latched_y: 0,
            motor: false,
            motor_since: 0,
            motor_total: 0,
        }
    }

    /// Latch one session sample.
    pub(super) fn sample(&mut self, sample: SensorSample) {
        self.solar = sample.solar;
        self.gyro_z = sample.gyro_z.get();
        self.tilt_x = sample.tilt_x.get();
        self.tilt_y = sample.tilt_y.get();
    }

    /// Console reset. The sample belongs to the session and the on-time total
    /// stays monotonic; protocol progress and the motor return to power-on.
    pub(super) fn reset(&mut self, at: GbaCut) {
        self.set_motor(at, false);
        self.solar_count = 0;
        self.gyro_shift = 0;
        self.tilt_armed = false;
        self.latched_x = 0;
        self.latched_y = 0;
    }

    /// Fan a GPIO write out to the devices. `before` and `after` are the pin
    /// levels the console drives, inputs reading low.
    pub(super) fn pins(
        &mut self,
        at: GbaCut,
        wiring: SensorWiring,
        before: u8,
        after: u8,
    ) -> Option<RumbleTransition> {
        let fell = before & !after;
        if wiring.solar {
            if after & SOLAR_RESET != 0 {
                self.solar_count = 0;
            } else if fell & SOLAR_CLOCK != 0 {
                self.solar_count = self.solar_count.wrapping_add(1);
            }
        }
        if wiring.gyro {
            if after & GYRO_START != 0 {
                self.gyro_shift = self.gyro_z;
            } else if fell & GYRO_CLOCK != 0 {
                self.gyro_shift <<= 1;
            }
        }
        if wiring.rumble {
            self.set_motor(at, after & MOTOR != 0)
        } else {
            None
        }
    }

    /// Levels the devices drive on the GPIO inputs.
    pub(super) const fn drive(&self, wiring: SensorWiring) -> u8 {
        let mut pins = 0;
        if wiring.solar && self.solar_count > u8::MAX - self.solar {
            pins |= 8;
        }
        if wiring.gyro && self.gyro_shift & 0x8000 != 0 {
            pins |= 4;
        }
        pins
    }

    /// A tilt register write. Returns whether the address is one.
    pub(super) fn tilt_write(&mut self, address: u32, value: u8) -> bool {
        match address {
            TILT_ARM => {
                if value == 0x55 {
                    self.tilt_armed = true;
                }
            }
            TILT_COMMIT => {
                if value == 0xaa && self.tilt_armed {
                    self.tilt_armed = false;
                    self.latched_x = self.tilt_x;
                    self.latched_y = self.tilt_y;
                }
            }
            _ => return false,
        }
        true
    }

    /// A tilt register read, `None` at other addresses.
    pub(super) const fn tilt_read(&self, address: u32) -> Option<u8> {
        let [x_low, x_high] = self.latched_x.to_le_bytes();
        let [y_low, y_high] = self.latched_y.to_le_bytes();
        Some(match address {
            TILT_X_LOW => x_low,
            TILT_X_HIGH => TILT_READY | x_high,
            TILT_Y_LOW => y_low,
            TILT_Y_HIGH => y_high,
            _ => return None,
        })
    }

    fn set_motor(&mut self, at: GbaCut, active: bool) -> Option<RumbleTransition> {
        if active == self.motor {
            return None;
        }
        if active {
            self.motor_since = at.edge();
        } else {
            self.motor_total = self.motor_on_edges(at);
            self.motor_since = 0;
        }
        self.motor = active;
        Some(RumbleTransition { at, active })
    }

    /// Edges the motor has run up to `at`.
    #[must_use]
    pub const fn motor_on_edges(&self, at: GbaCut) -> u64 {
        if self.motor {
            self.motor_total
                .saturating_add(at.edge().saturating_sub(self.motor_since))
        } else {
            self.motor_total
        }
    }

    /// Reject values the devices cannot latch.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.gyro_z <= 0x0fff
            && self.tilt_x <= 0x0fff
            && self.tilt_y <= 0x0fff
            && self.latched_x <= 0x0fff
            && self.latched_y <= 0x0fff
            && (self.motor || self.motor_since == 0)
    }
}
