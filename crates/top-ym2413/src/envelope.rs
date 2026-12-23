// SPDX-License-Identifier: MPL-2.0
//! YM2413 envelope generator: KSR, KSL, the 18-bit timer, rate strobes, attack/non-attack steps, level/state transitions and key/rate selection. Citations use the claim IDs in `crates/top-ym2413/src/lib.rs`.
//!
//! ### Envelope generator
//!
//! The manual gives the envelope a 48 dB range and prints a resolution of
//! 0.325 dB. That printed quantum does not divide 48 dB into an integer number
//! of steps. One envelope step is 0.375 dB. Total level is added as
//! `TL << 1`, because the official TL step is 0.75 dB. The raw level is 7 bits,
//! 0 through 127, and `127 × 0.375` = 47.625 dB. andete's amplitude notes use
//! the same 0.375 dB quantum. Attack is the inverted exponential on this 7-bit
//! level. [C11a, D4]
//!
//! States are attack, decay, sustain and release. There is no separate damp
//! state. Damp is the rate-12 path taken when key is on, the state is still
//! release, and the level has not reached the floor. \[C11b]
//!
//! #### Key scale rate
//!
//! The key-scale index is `(block << 1) | F-number bit 8`, from 0 through 15.
//! KSR = 1 uses the index as the rate offset. KSR = 0 uses `index >> 2`, so the
//! offset runs `0,0,0,0, 1,1,1,1, 2,2,2,2, 3,3,3,3`. The encoded rate number is `(R << 2) + offset`. If bit 6 of that sum is
//! set, clamp to `0x3C | (offset & 3)`. A programmed field of 0 does not zero
//! the encoded number: the number equals the offset, which is 0 through 15,
//! and the clamp does not fire. The field of 0 sets a separate zero-rate
//! inhibit. The inhibit forces the low strobe to 0, so a non-attack update
//! adds 0 and an attack update's shift is 0. A golden that shows both the
//! encoded number and the inhibit is showing two fields. Collapsing them to
//! one "rate is 0" loses the number. \[C11a]
//!
//! #### Key scale level
//!
//! The base attenuation, indexed by the top 4 bits of the 9-bit F-number, is
//! the die schedule
//!
//! ```text
//! 0, 32, 40, 45, 48, 51, 53, 55, 56, 58, 59, 60, 61, 62, 63, 64
//! ```
//!
//! Subtract `(8 − block) << 3` and clamp at 0. Shift left by 1. The 2-bit KSL
//! field then selects the slope. Value 0 discards the term. Value 1 shifts
//! right by 2 (1.5 dB/oct). Value 2 shifts right by 1 (3 dB/oct). Value 3 does
//! not shift (6 dB/oct). The whole table is not a measurement. The shifts are
//! the same schedule. \[C12]
//!
//! Block 7 and F-number top nibble `F` produce base `64 − 8 = 56`, then 112
//! after the left shift. Values 1, 2 and 3 therefore yield 28, 56 and 112
//! envelope units. andete filled the block-7 row for each of those three
//! register values, and those rows are 28, 56 and 112 at nibble F. Numeric
//! value 1 is the smaller slope. That slope mapping is what the capture
//! supports. The manual's Table III-4 prints the two middle bit patterns the
//! other way around (`10` as 1.5 dB/oct and `01` as 3 dB/oct, with D7 the high
//! bit). Implement the measured slopes. The printed labels stay a
//! documentation conflict.
//! [ksl.txt](https://github.com/andete/ym2413/blob/master/results/20151216/ksl.txt).
//! [U-0488]. [C12, D5]
//!
//! One other printed cell does not match this schedule. The measurement table
//! gives 98 at KSL 3, block 6, F-number nibble F. The derived table in the
//! same note, and `(64 − 16) × 2` here, give 96. The note also says the two
//! tables match, so the two prints are not enough to decide whether 98 is a
//! transcription error. That cell is unknown. Implement 96. That is the
//! choice.
//! [U-0488]. \[C12]
//!
//! The KSL term is added to `TL << 1` and held for the *next* operator's
//! envelope output, as the age table says. A melody carrier's total level is
//! `volume << 2`: one volume step is 8 envelope steps, 3.0 dB, and fifteen
//! steps are 45 dB. High-hat and tom use `instrument_nibble << 2` in place of
//! the record's total level. [C11a, C13]
//!
//! #### When a rate reaches the level
//!
//! For the operator at phase slot P, with envelope cell `E = (P + 17) mod 18`:
//!
//! | Event | Step |
//! |---|---|
//! | Sample key, floor and current state. If the state is release, the new key is on and the floor is set, select the attack field for this sample and set damp-complete. Otherwise select the field in the priority table. Write the encoded rate and the zero-rate inhibit | `P − 1` (this is also step E) |
//! | Turn that encoded rate into `rate_hi`, the high strobe and the low strobe. Register the sustain bin from the sustain level captured for this step | P |
//! | Update raw level and state of cell E, using those strobes, that sustain bin, and the key, floor and damp-complete bits sampled at `P − 1` | `P + 1` |
//!
//! The sustain bin is registered with the strobes, one step after the rate
//! number those strobes consume. A live sustain write can move the bin one
//! step before it moves the rate number. The level update does not compare
//! against the sustain level that was current when the rate number was
//! written, and it does not compare against a sustain write that lands on the
//! update step itself. \[C11b]
//!
//! #### Envelope timer
//!
//! The timer is 18 bits. Once per operator step it rotates toward the low bit.
//! The bit that enters at bit 17 is the previous bit 0 plus a one-bit
//! increment, reduced modulo 2. The carry out of that sum is stored on its own
//! and is not the same bit as the new top bit. A shift that discards the old
//! low bit and inserts a 0 or a 1 is a different machine. \[C11c]
//!
//! The rotate's increment reads the live sub-counter. The increment is 0 when
//! that live value's low 2 bits are not 3. When they are 3, step 0 of that
//! frame adds 1, and steps 1–17 add the stored carry. The carry then walks
//! across that frame. \[C11c]
//!
//! After the rotate, and only while test bit 3 is set, bit 16 is replaced by
//! D2 of the shared bus byte. The bit the rotate just wrote into bit 16 is
//! discarded. Bit 17 is left as the rotate wrote it. [C11c, C16b]
//!
//! If the shift-stop flag is clear and the new bit 16 is 1, the running shift
//! index becomes this step's number. That test reads the timer after the
//! rotate and after the D2 replacement. On step 0, if the saved sub-counter
//! copy still has low bit 1, latch the timer's low 2 bits as they were
//! *before* this step's rotate, latch the running shift index, force a
//! latched index above 13 to 0, and clear the running index. That test reads
//! the copy left by the previous step. This step has not refreshed it yet.
//! Step 0 then clears the shift-stop flag even when that lock did not fire and
//! even when bit 16 is set. On every step, after the bit-16 test, shift-stop
//! is OR-ed with the new bit 16, and the step-0 clear happens after that OR. \[C11c]
//!
//! The two sub-counter samples on one step are not the same value when the
//! low bits wrap. The rotate's increment, already stated, reads the live
//! counter. The step-0 lock reads the saved copy before this step refreshes
//! it. The level update reads the copy after the refresh. The refresh copies
//! the live counter. Step 17 increments the live counter only after that
//! refresh, so step 17's update still sees the pre-increment phase and step
//! 0's update sees the new phase.
//!
//! Worked wrap, low bits going 3 → 0:
//!
//! | Step | Live counter at entry | Level-update phase | Rotate increment | Step-0 lock |
//! |---|---|---|---|---|
//! | 17 of the old frame | 3 | 3. The refresh copies 3 before the increment | the stored carry, because the live counter is 3 | not a lock step |
//! | 0 of the new frame | 0 | 0. The refresh copies the live 0 before the update | 0, because the live counter is already 0 | the pre-refresh copy is 3, so its low bit is 1 and the lock fires, using pre-rotate timer bits |
//! | 1 | 0 | 0 | 0 | not a lock step |
//!
//! At `rate_hi` 12 with the high strobe 0, a non-attack update adds 1 only
//! when its phase is 3. The step-0 update in this wrap therefore adds 0. The
//! step-17 update is the one that still has phase 3. Steps 1–16 of the new
//! frame also refresh live 0, so they read phase 0. A different step 0, one
//! whose live counter is already 3 at entry, has increment 1, and its level
//! update reads that live 3 after the refresh. The latched timer low bits are
//! shared. Each operator has its own rate. \[C11c]
//!
//! The whole timer machine is the die schedule, single-source as a YM2413
//! capture. The 0.375 dB quantum and the rate-12 damp time are measured. \[C11c]
//!
//! #### Rate strobes
//!
//! `rate_hi` is the rate number shifted right by 2. `rate_lo` is its low 2 bits.
//! The high strobe H, indexed by `rate_lo` and the latched low 2 bits: \[C11c]
//!
//! | `rate_lo` | Latched bits 00, 01, 10, 11 |
//! |---|---|
//! | 0 | 0, 0, 0, 0 |
//! | 1 | 1, 0, 0, 0 |
//! | 2 | 1, 0, 1, 0 |
//! | 3 | 1, 1, 1, 0 |
//!
//! The low strobe L is 0 when `rate_hi` is 12 or more, or when the zero-rate
//! inhibit is set. Otherwise, with `sum = (latched shift index + rate_hi) & 0xF`:
//! sum 12 forces L = 1, sum 13 takes bit 1 of `rate_lo`, sum 14 takes bit 0 of
//! `rate_lo`, and any other sum leaves L = 0. The maximum rate is
//! `rate_hi` = 15. \[C11c]
//!
//! #### Attack step
//!
//! While the state being updated is attack, the key bit for this update is on,
//! the level is not 0, and the rate is not maximum: let `shift` be L when
//! `rate_hi` < 12, otherwise `rate_hi − 11 + H`. Legal non-maximum rates
//! produce a shift of 0 through 4. If `shift` is greater than 0, the step is
//! the arithmetic right shift, by `(5 − shift)`, of the bitwise complement of
//! the level zero-extended to a signed word of at least 32 bits. \[C11c]
//!
//! Level 127 with shift 1: the complement is −128, the shift by 4 is −8, and
//! the level becomes 119. Inverting only the low 7 bits is a different
//! operation. When the level is already 0, the attack formula is not used and
//! the next state is decay. Maximum rate together with the damp-complete bit
//! for this update forces the level to 0 and skips the formula. \[C11c]
//!
//! #### Non-attack step
//!
//! Let `p` be the step phase 0–3 from the sub-counter rule above, and let
//! `p0 = p & 1`. The step added to the level is: \[C11c]
//!
//! | `rate_hi` | Step |
//! |---|---|
//! | 0–11 | 1 when L is 1 and `p` is 3, otherwise 0 |
//! | 12 | 1 when (H is 1 and `p0` is 1) or (H is 0 and `p` is 3), otherwise 0 |
//! | 13 | 1 when H is 1 or `p0` is 1, otherwise 0 |
//! | 14 | 1 when H is 0, and 2 when H is 1 |
//! | 15 | 2 |
//!
//! For `rate_hi` of 12 or more, L is 0, so the first row does not also fire.
//!
//! #### Level and state transitions
//!
//! Apply these in order on the update step. \[C11b]
//!
//! 1. Start from the current raw level and the current state.
//! 2. If the state is not attack, the floor bit for this update is set, and the
//!    damp-complete bit for this update is clear: force the next level to 127
//!    and do not add a step. This is the schedule's write. andete's capture
//!    becomes constant at inferred level 124, which is the floor test
//!    `(level >> 2) == 31`, not a second silence threshold and not a measured
//!    read of the internal register. The write of 127, and that it happens on
//!    this update, is the provisional explanation.
//!    [U-0490]. \[C11b]
//! 3. If the rate is maximum and the damp-complete bit for this update is set:
//!    the next level is 0. The attack formula is not used.
//! 4. Otherwise add a step, with these suppressions. Attack adds the attack
//!    step only when the key bit for this update is on, the level is not 0 and
//!    the rate is not maximum. A clear key adds 0. Decay, sustain and release
//!    add the non-attack step only when the floor bit is clear and
//!    damp-complete is clear. Decay also adds 0 when `(level >> 3)` already
//!    equals the latched sustain bin.
//! 5. Next state from the current state. Attack with level 0 becomes decay.
//!    Decay becomes sustain when `(level >> 3)` equals the latched sustain
//!    bin, and the step is 0. The compare uses the level before the step.
//!    The level stays at that old value only when the floor write in rule 2
//!    did not fire. A live sustain-level write to 15 while decay is already
//!    at 124 meets both tests: `(124 >> 3)` is 15 and `(124 >> 2)` is 31.
//!    The increment is 0. The next state is sustain when the key bit for
//!    this update is on. The provisional floor write still sets the level
//!    to 127.
//!    [U-0490].
//!    Bins are 8 envelope steps wide (3 dB). Under monotone decay with a
//!    fixed sustain level, and with the floor bit clear, a single step is
//!    at most 3, so a bin is not skipped. A live write that puts the new
//!    sustain bin *below* the current bin fails the equality. The operator
//!    stays in decay and keeps falling. It does not jump back, and it does
//!    not enter sustain. Raising the sustain level while the state is
//!    already sustain does not return the operator to decay.
//! 6. If the key bit for this update is clear, the next state is release. This
//!    assignment happens after the step was chosen. Key-off during attack
//!    therefore adds 0 and enters release. It does not apply one more attack
//!    step.
//! 7. If the damp-complete bit for this update is set, the next state is attack.
//!
//! Raw silence, used by the operator, is a raw level of exactly 127. A sum of
//! raw level, KSL, TL and AM that clamps at 127 is a different condition and
//! still has a sign. See [Silence, half-wave and clamping](#silence-half-wave-and-clamping).
//!
//! #### Key and rate cases
//!
//! The programmed field is chosen from the state sampled at step `P − 1`.
//! Release with the new key on and the floor set is rewritten to attack
//! *before* the base row, so the field is the attack rate and damp-complete
//! is set. The higher rows then override. Key-off rows are mutually exclusive
//! with each other because an operator is either modulator-class or
//! carrier-class. The damp row requires the floor to be clear, so it does not
//! override the rewritten attack field. [C11b, C11d]
//!
//! | Priority | Condition, using the state before the release rewrite | Field used |
//! |---|---|---|
//! | rewrite | release, key on, floor set | attack rate, and set damp-complete. Not the release rate |
//! | base | attack, or the rewrite above | attack rate |
//! | base | decay | decay rate |
//! | base | sustain, EG type percussive | release rate |
//! | base | sustain, EG type sustained | 0 |
//! | base | release, channel sustain bit set, rewrite did not fire | 5. The manual states this for key-off |
//! | base | release, sustain bit clear, rewrite did not fire | release rate |
//! | higher | key off, and this operator is a modulator that is not high-hat or tom | 0. The level freezes |
//! | higher | key on, state still release, floor bit clear | 12 (damp) |
//! | higher | key off, sustain bit clear, carrier-class operator, EG type percussive | 7 |
//!
//! Carrier-class steps are those whose phase slot divided by 3 is odd:
//! 3, 4, 5, 9, 10, 11, 15, 16, 17. High-hat and tom are modulator-class by that
//! test, so they are not given rate 7. They are also excluded from the freeze,
//! by being high-hat or tom, and they keep the release rate (or 5 when the
//! sustain bit is set). A programmed field of 0 sets the zero-rate inhibit and
//! leaves the encoded rate equal to the KSR offset. \[C11d]
//!
//! Distinguishing case, cold key-on at the floor, attack rate 15, release rate
//! below 15. The rewrite selects the attack field, so the encoded rate is
//! maximum. Selecting the release field would not be. Two steps later the
//! update writes level 0. The same key-on with a non-maximum attack rate leaves
//! the level at the floor value on that update and enters attack. \[C11b]
//!
//! Distinguishing case, key-off while the state being updated is attack. The
//! update adds 0 and the next state is release. An implementation that applies
//! one more attack step is wrong. \[C11b]
//!
//! andete measured a sustained modulator (EG type 1) holding its modulation
//! depth across key-off, on both the carrier's release and long after the
//! carrier had fallen. That matches the freeze. He also reported a percussive
//! modulator (EG type 0) continuing to decay at the pre-key-off release rate
//! instead of freezing and instead of adopting the carrier's key-off rate. The
//! die schedule freezes that modulator too. Implement the freeze. The
//! percussive case is the open disagreement.
//! [U-0485]. [C11d, D7]
//!
//! <https://github.com/andete/ym2413/blob/master/results/20151231/envelope.txt>
//!
//! Cold key-on at the floor. The operator is in release, the level is at least
//! 124, and key rises. The field rewrite selects the attack rate and sets
//! damp-complete. The rate-12 row does not apply, because the floor bit is
//! set. Two steps later the state becomes attack. The old state on that update
//! is still release, so the attack formula does not run. Damp-complete
//! suppresses the release step. The level stays at the floor value unless the
//! attack field encoded a maximum rate, which forces level 0 on that same
//! update. A non-maximum attack then climbs from the floor value on later
//! samples, after the state has become attack. \[C11b]
//!
//! Rapid key-on below the floor. The state is still release and the floor bit
//! is clear, so the rate is 12 until the floor. Damp-complete is not set until
//! the floor sample. Key that stays 1, with no edge, does not restart an
//! operator that is already in attack, decay or sustain. \[C11b]
//!
//! The manual's Table III-7, attack and decay times in milliseconds, carries
//! transcription errors in Maxim's HTML conversion. Do not treat those
//! milliseconds as the rate law. Use the rules above. Damp at base rate 12 runs
//! from 0 dB to about −48 dB in 10.22 ms at the manual's clock. The manual's
//! small print says the DP phase covers 0 to −48 dB in 10 ms. andete measured
//! the rate-12 damp on 2015-12-31. [C11a, D1]
//!
//! [U-0485]: archived source
//! [U-0488]: archived source
//! [U-0490]: archived source
use top_state::{pod_enum, pod_struct};

use super::{Patch, STEPS, Voice};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum Stage {
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

pod_enum!(Stage: u8 { Attack = 0, Decay = 1, Sustain = 2, Release = 3 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    level: u8,
    stage: Stage,
}

pod_struct!(Cell { 1 => level: u8, 2 => stage: Stage });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Gate {
    key: bool,
    floor: bool,
    restart: bool,
}

pod_struct!(Gate { 1 => key: bool, 2 => floor: bool, 3 => restart: bool });

impl Gate {
    /// Key, floor and restart histories are clear (C16c).
    const COLD: Self = Self {
        key: false,
        floor: false,
        restart: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rate {
    number: u8,
    inhibited: bool,
}

pod_struct!(Rate { 1 => number: u8, 2 => inhibited: bool });

impl Rate {
    /// The first rate sample sets the inhibit; zero registers alone do not
    /// (C16c).
    const COLD: Self = Self {
        number: 0,
        inhibited: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Strobes {
    rate_hi: u8,
    high: u8,
    low: u8,
    sustain: u8,
}

pod_struct!(Strobes { 1 => rate_hi: u8, 2 => high: u8, 3 => low: u8, 4 => sustain: u8 });

impl Strobes {
    /// No rate has been sampled (C16c).
    const COLD: Self = Self {
        rate_hi: 0,
        high: 0,
        low: 0,
        sustain: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Timer {
    word: u32,
    carry: u8,
    running_shift: u8,
    locked_shift: u8,
    locked_low: u8,
    stopped: bool,
    phase: u8,
    sampled_phase: u8,
}

pod_struct!(Timer {
    1 => word: u32, 2 => carry: u8, 3 => running_shift: u8, 4 => locked_shift: u8,
    5 => locked_low: u8, 6 => stopped: bool, 7 => phase: u8, 8 => sampled_phase: u8,
});

impl Timer {
    /// The die schedule's reset (C16c). What a real `IC` pulse leaves here is
    /// U-0487.
    const COLD: Self = Self {
        word: 0,
        carry: 0,
        running_shift: 0,
        locked_shift: 0,
        locked_low: 0,
        stopped: false,
        phase: 0,
        sampled_phase: 0,
    };

    fn clock(&mut self, step: u8, test_bit: Option<u8>) {
        let before = self.word;
        let increment = if self.phase != 3 {
            0
        } else if step == 0 {
            1
        } else {
            self.carry
        };
        let sum = (self.word & 1) + u32::from(increment);
        self.word = (self.word >> 1) | ((sum & 1) << 17);
        self.carry = (sum >> 1) as u8;
        if let Some(bit) = test_bit {
            self.word = (self.word & !(1 << 16)) | (u32::from(bit) << 16);
        }
        let bit = self.word & (1 << 16) != 0;
        if bit && !self.stopped {
            self.running_shift = step;
        }
        self.stopped |= bit;
        if step == 0 {
            if self.sampled_phase & 1 != 0 {
                self.locked_low = (before & 3) as u8;
                self.locked_shift = if self.running_shift <= 13 {
                    self.running_shift
                } else {
                    0
                };
                self.running_shift = 0;
            }
            self.stopped = false;
        }
        self.sampled_phase = self.phase;
        if step == STEPS - 1 {
            self.phase = (self.phase + 1) & 3;
        }
    }

    fn strobes(self, rate: Rate, sustain: u8) -> Strobes {
        const HIGH: [u8; 4] = [0b0000, 0b0001, 0b0101, 0b0111];
        let rate_hi = rate.number >> 2;
        let rate_lo = rate.number & 3;
        let high = (HIGH[usize::from(rate_lo)] >> self.locked_low) & 1;
        let low = if rate_hi >= 12 || rate.inhibited {
            0
        } else {
            match (self.locked_shift + rate_hi) & 15 {
                12 => 1,
                13 => rate_lo >> 1,
                14 => rate_lo & 1,
                _ => 0,
            }
        };
        Strobes {
            rate_hi,
            high,
            low,
            sustain,
        }
    }
}

impl Cell {
    fn sample(self, patch: Patch, key: bool, sustain: bool, voice: Voice) -> (Gate, Rate) {
        let floor = self.level >= 124;
        let restart = self.stage == Stage::Release && key && floor;
        let programmed = match self.stage {
            _ if !key && voice == Voice::Modulator => 0,
            _ if !key && !sustain && voice == Voice::Carrier && !patch.sustained() => 7,
            Stage::Release if restart => patch.attack_decay >> 4,
            Stage::Release if key => 12,
            Stage::Attack => patch.attack_decay >> 4,
            Stage::Decay => patch.attack_decay & 15,
            Stage::Sustain if patch.sustained() => 0,
            Stage::Release if sustain => 5,
            Stage::Release | Stage::Sustain => patch.sustain_release & 15,
        };
        let index = (patch.block << 1) | ((patch.fnum >> 8) as u8);
        let offset = if patch.flags & 0x10 != 0 {
            index
        } else {
            index >> 2
        };
        let mut number = (programmed << 2) + offset;
        if number >= 64 {
            number = 0x3c | (offset & 3);
        }
        (
            Gate {
                key,
                floor,
                restart,
            },
            Rate {
                number,
                inhibited: programmed == 0,
            },
        )
    }

    fn update(&mut self, gate: Gate, strobes: Strobes, phase: u8) {
        let old = self.level;
        let rate = strobes.rate_hi;
        let high = strobes.high;
        let at_sustain = old >> 3 == strobes.sustain;
        self.level = match self.stage {
            _ if gate.restart && rate == 15 => 0,
            Stage::Attack if gate.key && old != 0 && rate != 15 => {
                let shift = if rate < 12 {
                    strobes.low
                } else {
                    rate - 11 + high
                };
                if shift == 0 {
                    old
                } else {
                    (i16::from(old) + (!i16::from(old) >> (5 - shift))) as u8
                }
            }
            Stage::Attack => old,
            _ if gate.floor && !gate.restart => 127,
            _ if gate.restart || (self.stage == Stage::Decay && at_sustain) => old,
            _ => {
                let odd = phase & 1 != 0;
                let step = match rate {
                    0..=11 => u8::from(strobes.low != 0 && phase == 3),
                    12 => u8::from(if high != 0 { odd } else { phase == 3 }),
                    13 => u8::from(high != 0 || odd),
                    14 => 1 + high,
                    _ => 2,
                };
                old + step
            }
        };
        self.stage = match self.stage {
            _ if gate.restart => Stage::Attack,
            _ if !gate.key => Stage::Release,
            Stage::Attack if old == 0 => Stage::Decay,
            Stage::Decay if at_sustain => Stage::Sustain,
            stage => stage,
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Envelope {
    cells: [Cell; STEPS as usize],
    rate: Rate,
    strobes: Strobes,
    next_update: Gate,
    current_update: Gate,
    restarts: u16,
    timer: Timer,
    pub(super) attenuation: u8,
    pub(super) silent: bool,
    level_bias: u8,
}

pod_struct!(Envelope {
    1 => cells: [Cell; STEPS as usize], 2 => rate: Rate, 3 => strobes: Strobes,
    4 => next_update: Gate, 5 => current_update: Gate, 6 => restarts: u16,
    7 => timer: Timer, 8 => attenuation: u8, 9 => silent: bool, 10 => level_bias: u8,
});

impl Envelope {
    /// The die schedule's reset (C16c): all operators released at the floor.
    pub(super) const COLD: Self = Self {
        cells: [Cell {
            level: 127,
            stage: Stage::Release,
        }; STEPS as usize],
        rate: Rate::COLD,
        strobes: Strobes::COLD,
        next_update: Gate::COLD,
        current_update: Gate::COLD,
        restarts: 0,
        timer: Timer::COLD,
        attenuation: 127,
        // Not inferred from the levels: the first operator still reads 0.
        silent: false,
        level_bias: 0,
    };

    pub(super) fn restart(&self, carrier_style: bool) -> bool {
        let bit = if carrier_style { 0 } else { 15 };
        self.restarts & (1 << bit) != 0
    }

    pub(super) fn clock(&mut self, step: u8, patch: Patch, am: u8, test: u8, bus: u8) {
        self.timer
            .clock(step, (test & 8 != 0).then_some((bus >> 2) & 1));
        let update = (step + STEPS - 2) % STEPS;
        let output = (step + STEPS - 1) % STEPS;
        let raw = self.cells[usize::from(output)].level;
        self.cells[usize::from(update)].update(
            self.current_update,
            self.strobes,
            self.timer.sampled_phase,
        );
        self.current_update = self.next_update;
        self.strobes = self.timer.strobes(self.rate, patch.sustain_release >> 4);
        self.silent = raw == 127;
        let am = if patch.flags & 0x80 != 0 { am } else { 0 };
        self.attenuation = if test & 1 != 0 {
            0
        } else {
            (u16::from(raw) + u16::from(self.level_bias) + u16::from(am)).min(127) as u8
        };
    }

    pub(super) fn capture(
        &mut self,
        step: u8,
        patch: Patch,
        key: bool,
        sustain: bool,
        voice: Voice,
    ) {
        const KSL: [u8; 16] = [
            0, 32, 40, 45, 48, 51, 53, 55, 56, 58, 59, 60, 61, 62, 63, 64,
        ];
        (self.next_update, self.rate) =
            self.cells[usize::from(step)].sample(patch, key, sustain, voice);
        self.restarts = (self.restarts << 1) | u16::from(self.next_update.restart);
        let ksl = if patch.ksl == 0 {
            0
        } else {
            let base = KSL[usize::from(patch.fnum >> 5)].saturating_sub((8 - patch.block) << 3);
            (base << 1) >> (3 - patch.ksl)
        };
        self.level_bias = ksl + (patch.total_level << 1);
    }

    pub(super) fn valid(&self) -> bool {
        self.cells.iter().all(|cell| cell.level <= 127)
            && self.attenuation <= 127
            && self.level_bias <= 238
            && self.rate.number <= 63
            && self.strobes.rate_hi <= 15
            && self.strobes.high <= 1
            && self.strobes.low <= 1
            && self.strobes.sustain <= 15
            && self.timer.word < 1 << 18
            && self.timer.carry <= 1
            && self.timer.running_shift < STEPS
            && self.timer.locked_shift <= 13
            && self.timer.locked_low <= 3
            && self.timer.phase <= 3
            && self.timer.sampled_phase <= 3
    }
}
