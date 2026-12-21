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
//! values and the session consumes motor transitions. \[1]\[2]\[3]\[4]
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
//! 4. **Rumble (documented, corroborated by mGBA, \[1]\[3]).** Motor state
//!    is on for a driven high GPIO 3 and off for low or input (pulldown).
//!    Maintain the level across unrelated pin activity. Deliver the level
//!    change with emulated time to the host. This is a sustained logic level.
//!    A cart without the motor must not emit motor output.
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
