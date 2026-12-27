// SPDX-License-Identifier: MPL-2.0
//! Two-pole resonant low-pass filter, filter bypass and attenuation bypass
//! (AICA-08).
//!
//! Register layouts and nominal envelope times follow Sega's System
//! Architecture document (`official`). The two-pole difference equation,
//! coefficient scaling, carry rule, pass-through shortcut and register `28`
//! bit-6 attenuation bypass follow R-04 (`single-source (Flycast)`,
//! `docs/research/dc/aica.md`, U-5252).

use top_aica::chip::Chip;
use top_aica::common::{MASTER, MONITOR_ENVELOPE, MONITOR_SELECT};
use top_aica::envelope::{ATTACK, DECAY_1, DECAY_2, RELEASE};
use top_aica::filter::{
    FRACTION_BITS, LowPass, MAX_SAMPLE, MIN_SAMPLE, SAMPLE_SHIFT, coefficients, is_bypassed,
};
use top_aica::mixer::{Voice, execute_keys, mix};
use top_aica::slot::{SLOTS, SlotRegs};
use top_aica::{SOUND_RAM_LEN, Side};
use top_state::{Pod, Put, StateError};

const EXECUTE: u16 = 1 << 15;
const KEY_ON: u16 = 1 << 14;
const LOOP: u16 = 1 << 9;
const ATTENUATION_OFF: u16 = 1 << 6;
const FILTER_OFF: u16 = 1 << 5;

struct VecPut(Vec<u8>);

impl Put for VecPut {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn active_slot_base() -> SlotRegs {
    let mut slot = SlotRegs::cleared();
    slot.raw[0] = KEY_ON | LOOP;
    slot.raw[3] = 8;
    // Instant attack; decays held.
    slot.raw[4] = 31;
    slot.raw[5] = (0xF << 10) | (31 << 5) | 31;
    // Full direct send, centre pan.
    slot.raw[9] = 0xF << 8;
    slot
}

/// Verifies `single-source (Flycast)` coefficient formulas across exponent,
/// mantissa and all resonance breakpoints (`Q = 0..=31`).
#[test]
fn coefficients_match_exponent_mantissa_and_resonance_breakpoints() {
    assert_eq!(coefficients(0x0000, 4), (0, 16_384));
    assert_eq!(coefficients(0x01FF, 4), (0, 32_736));
    assert_eq!(coefficients(0x0200, 4), (0, 32_768));
    // Truncation toward zero on odd mantissa at e = 0, Q = 21 (-49/64):
    // base = 513 * 32 = 16_416; (16_416 * -49) / 64 = -12_568; d = 3_848.
    assert_eq!(coefficients(0x0001, 21), (0, 3_848));
    // Mid-range cutoff (e = 8, m = 512): base = 4_194_304.
    assert_eq!(coefficients(0x1000, 0), (16_128, 6_291_456));
    assert_eq!(coefficients(0x1000, 4), (16_128, 4_194_304));
    assert_eq!(coefficients(0x1000, 12), (16_128, 2_097_152));
    assert_eq!(coefficients(0x1000, 20), (16_128, 1_048_576));
    assert_eq!(coefficients(0x1000, 31), (16_128, 327_680));
    // Maximum cutoff (e = 15, m = 1023).
    assert_eq!(coefficients(0x1FFF, 0), (1_064_312_832, 1_609_039_872));
    assert_eq!(coefficients(0x1FFF, 4), (1_064_312_832, 1_072_693_248));
    assert_eq!(coefficients(0x1FFF, 31), (1_064_312_832, 83_804_160));
    // Damping decreases strictly as Q rises from 0 to 31.
    let mut prev_d = i64::MAX;
    for q in 0..32_u16 {
        let (_, d) = coefficients(0x1000, q);
        assert!(d > 0 && d < prev_d, "Q={q}: d={d}, prev={prev_d}");
        prev_d = d;
    }
}

/// Verifies `single-source (Flycast)` DC sign inversion and cancellation
/// against a bypassed slot in the mixer.
#[test]
fn active_filter_inverts_dc_and_cancels_bypassed_slot() {
    let mut lp = LowPass::RESET;
    let x = 0x1000_i32 << SAMPLE_SHIFT;
    let mut out = 0;
    for _ in 0..128 {
        out = lp.step(x, 0x1C00, 4);
    }
    assert_eq!(out, -x);

    // Slot 0 bypassed, slot 1 active at high cutoff (Q = 4, FLV0..=4 = 0x1C00).
    let mut slots = [SlotRegs::cleared(); SLOTS];
    let mut bypassed = active_slot_base();
    bypassed.raw[10] = FILTER_OFF;
    let mut filtered = active_slot_base();
    filtered.raw[10] = 4;
    filtered.raw[11..16].fill(0x1C00);
    slots[0] = bypassed;
    slots[1] = filtered;

    let sample: i16 = 0x1000;
    let memory = sample.to_le_bytes().repeat(64);
    let mut voices = [Voice::SILENT; SLOTS];
    execute_keys(&mut voices, &slots, &memory);
    let mut settled = [0; 2];
    for _ in 0..160 {
        settled = mix(&mut voices, &slots, &memory, false).direct;
    }
    assert_eq!(settled, [0, 0]);
}

/// Verifies `single-source (Flycast)` low-pass attenuation of Nyquist relative
/// to DC.
#[test]
fn low_pass_attenuates_nyquist_relative_to_dc() {
    let mut dc = LowPass::RESET;
    let mut nyquist = LowPass::RESET;
    let level = 0x2000_i32 << SAMPLE_SHIFT;
    let mut dc_out = 0;
    let mut nyq_out = 0;
    for step in 0..512_u32 {
        dc_out = dc.step(level, 0x1000, 4);
        let alt = if step % 2 == 0 { level } else { -level };
        nyq_out = nyquist.step(alt, 0x1000, 4);
    }
    assert_eq!((dc_out, nyq_out), (-110_327, -186));
    assert!(dc_out.abs() > nyq_out.abs() * 500);
}

/// Verifies `single-source (Flycast)` resonance boost on an impulse response.
#[test]
fn higher_resonance_raises_impulse_peak_and_ringing() {
    let impulse = |q: u16| -> (Vec<i32>, i32) {
        let mut lp = LowPass::RESET;
        let samples: Vec<i32> = (0..512)
            .map(|i| lp.step(if i == 0 { 0x4000 << SAMPLE_SHIFT } else { 0 }, 0x1400, q))
            .collect();
        let peak = samples.iter().copied().map(i32::abs).max().unwrap_or(0);
        (samples, peak)
    };
    let (s0, p0) = impulse(0);
    let (s4, p4) = impulse(4);
    let (s31, p31) = impulse(31);
    assert_eq!(&s0[..6], &[-63, -125, -186, -245, -303, -359]);
    assert_eq!(&s4[..6], &[-63, -126, -187, -247, -306, -364]);
    assert_eq!(&s31[..6], &[-63, -126, -189, -252, -315, -378]);
    assert_eq!((p0, p4, p31), (1_801, 2_235, 3_856));
    assert!(p0 < p4 && p4 < p31, "peaks: {p0}, {p4}, {p31}");
    // High Q rings significantly longer past the first half-cycle (256..512).
    let tail_energy = |samples: &[i32]| -> i64 {
        samples[256..]
            .iter()
            .map(|&v| i64::from(v) * i64::from(v))
            .sum()
    };
    assert!(tail_energy(&s31) > tail_energy(&s4) * 50);
}

/// Verifies `single-source (Flycast)` fractional carry propagation and
/// incoming carry drop at exponent zero (`cutoff < 0x0200`).
#[test]
fn carry_propagates_and_drops_at_exponent_zero() {
    let mut lp = LowPass::RESET;
    assert_eq!(lp.step(16, 0x1000, 4), -1);
    assert_eq!(lp.y1(), -1);
    assert_eq!(lp.y2(), 0);
    assert_eq!(lp.carry(), (1_u32 << FRACTION_BITS) - 258_048);

    // Next step at e >= 1 consumes the non-zero carry.
    let mut with_carry = lp;
    assert_eq!(with_carry.step(16, 0x1000, 4), -1);
    assert_eq!(with_carry.carry(), 3_694_336);

    // Stepping into exponent 0 drops the incoming carry before computing output.
    let mut dropped = lp;
    assert_eq!(dropped.step(16, 0x01FF, 4), -2);
    assert_eq!(dropped.carry(), 32_736);

    // At reset and e = 0, coefficient A is zero so output remains silent.
    let mut closed = LowPass::RESET;
    for _ in 0..8 {
        assert_eq!(closed.step(0x4000 << SAMPLE_SHIFT, 0x01FF, 4), 0);
    }
    assert_eq!(closed.carry(), 0);
}

/// Verifies `single-source (Flycast)` signed 20-bit clamping on resonant
/// overdrive.
#[test]
fn output_clamps_to_signed_twenty_bits() {
    let mut lp = LowPass::RESET;
    let mut hit_min = false;
    let mut hit_max = false;
    for i in 0..256_u32 {
        let drive = if (i / 12) % 2 == 0 {
            0x7FFF << SAMPLE_SHIFT
        } else {
            -0x8000 << SAMPLE_SHIFT
        };
        let out = lp.step(drive, 0x1C00, 31);
        assert!((MIN_SAMPLE..=MAX_SAMPLE).contains(&out));
        hit_min |= out == MIN_SAMPLE;
        hit_max |= out == MAX_SAMPLE;
    }
    assert!(hit_min && hit_max, "expected both 20-bit saturation bounds");
}

/// Verifies both bypass conditions (`filter_off` bit 5 and `Q = 4` with
/// `FLV0..=4 >= 0x1FF8`) preserve sign and scale and freeze cutoff motion.
#[test]
fn bypass_modes_preserve_signal_and_freeze_cutoff_envelope() {
    // Bit 5 bypasses regardless of Q and levels.
    let mut bit5 = active_slot_base();
    bit5.raw[10] = FILTER_OFF;
    bit5.raw[11] = 0x0100;
    bit5.raw[12] = 0x1800;
    bit5.raw[16] = 31 << 8;
    assert!(is_bypassed(&bit5));

    // Documented pass-through: Q = 4 and all five levels >= 0x1FF8.
    let mut passthrough = active_slot_base();
    passthrough.raw[10] = 4;
    passthrough.raw[11..16].fill(0x1FF8);
    passthrough.raw[12] = 0x1FFF;
    passthrough.raw[16] = 31 << 8;
    assert!(is_bypassed(&passthrough));

    // Lowering any single level below 0x1FF8 or changing Q activates the filter.
    for index in 11..16 {
        let mut active = passthrough;
        active.raw[index] = 0x1FF7;
        assert!(!is_bypassed(&active), "level index {index}");
    }
    for q in [3_u16, 5] {
        let mut active = passthrough;
        active.raw[10] = q;
        assert!(!is_bypassed(&active), "Q={q}");
    }

    // Run both bypass cases through the mixer: signal stays positive and
    // cutoff envelope stays frozen at FLV0.
    let sample: i16 = 0x2000;
    let memory = sample.to_le_bytes().repeat(64);
    for slot in [bit5, passthrough] {
        let mut slots = [SlotRegs::cleared(); SLOTS];
        slots[0] = slot;
        let mut voices = [Voice::SILENT; SLOTS];
        execute_keys(&mut voices, &slots, &memory);
        let initial_cutoff = voices[0].filter.level();
        let mut direct = [0; 2];
        for _ in 0..8 {
            direct = mix(&mut voices, &slots, &memory, false).direct;
        }
        assert_eq!(direct, [i32::from(sample); 2]);
        assert_eq!(voices[0].filter.level(), initial_cutoff);
        assert_eq!(voices[0].low_pass, LowPass::RESET);
    }
}

/// Verifies `single-source (Flycast)` register `28` bit 6 attenuation bypass:
/// ignores total level, amplitude envelope and amplitude LFO while preserving
/// direct send, pan and DSP send.
#[test]
fn attenuation_bypass_ignores_envelope_total_level_and_lfo_but_keeps_sends_and_pan() {
    let mut slots = [SlotRegs::cleared(); SLOTS];
    let mut slot = active_slot_base();
    // Slow amplitude attack (rate 0 -> holds at max attenuation 0x3FF),
    // maximum total level (0xFF), full-depth square LFO on amplitude,
    // plus attenuation bypass and filter bypass.
    slot.raw[4] = 0;
    slot.raw[7] = (31 << 10) | (1 << 3) | 7;
    slot.raw[8] = 0xF2; // Full DSP send to input 2.
    slot.raw[9] = (0xF << 8) | 0x0F; // Full direct send, left muted (pan 0x0F).
    slot.raw[10] = (0xFF << 8) | ATTENUATION_OFF | FILTER_OFF;
    slots[0] = slot;

    let sample: i16 = 0x2000;
    let memory = sample.to_le_bytes().repeat(64);
    let mut voices = [Voice::SILENT; SLOTS];
    execute_keys(&mut voices, &slots, &memory);
    let out = mix(&mut voices, &slots, &memory, false);
    // Left is still muted by pan; right and DSP input 2 get full unattenuated scale.
    assert_eq!(out.direct, [0, i32::from(sample)]);
    assert_eq!(out.inputs[2], i32::from(sample) << SAMPLE_SHIFT);

    // Clearing bit 6 silences the slot immediately via TL + amplitude envelope.
    slots[0].raw[10] &= !ATTENUATION_OFF;
    let muted = mix(&mut voices, &slots, &memory, false);
    assert_eq!(muted.direct, [0, 0]);
    assert_eq!(muted.inputs[2], 0);

    // Isolate LFO attenuation bypass: zero TL and settled amplitude envelope
    // (0 attenuation), square amplitude LFO at max rate/depth stepped past
    // phase 128 where it contributes ~24 dB of attenuation.
    let mut lfo_slot = active_slot_base();
    lfo_slot.raw[7] = (31 << 10) | (1 << 3) | 7;
    lfo_slot.raw[8] = 0xF2;
    lfo_slot.raw[9] = 0xF << 8;
    lfo_slot.raw[10] = ATTENUATION_OFF | FILTER_OFF;
    slots[0] = lfo_slot;
    voices[0] = Voice::SILENT;
    execute_keys(&mut voices, &slots, &memory);
    for _ in 0..130 {
        mix(&mut voices, &slots, &memory, false);
    }
    assert!(voices[0].lfo.attenuation(&slots[0]) > 0);
    let bypassed = mix(&mut voices, &slots, &memory, false);
    assert_eq!(bypassed.direct, [i32::from(sample); 2]);
    assert_eq!(bypassed.inputs[2], i32::from(sample) << SAMPLE_SHIFT);

    slots[0].raw[10] &= !ATTENUATION_OFF;
    let modulated = mix(&mut voices, &slots, &memory, false);
    assert!(
        modulated.direct[0] < i32::from(sample) / 8,
        "expected ~24 dB LFO attenuation when bit 6 is clear, got {}",
        modulated.direct[0]
    );
}

/// Verifies that the 4 extra sub-sample bits of the 20-bit filtered output
/// reach the DSP input bus at unity gain (`single-source (Flycast)`).
#[test]
fn twenty_bit_filter_precision_reaches_dsp_input() {
    let mut slots = [SlotRegs::cleared(); SLOTS];
    let mut slot = active_slot_base();
    slot.raw[8] = 0xF0; // Full DSP send to input 0.
    slot.raw[9] = 0xF << 8; // Full direct send.
    slot.raw[10] = ATTENUATION_OFF | 4; // Unity gain, active filter Q = 4.
    slot.raw[11..16].fill(0x1400);
    slots[0] = slot;

    let sample: i16 = 0x0100;
    let memory = sample.to_le_bytes().repeat(64);
    let mut voices = [Voice::SILENT; SLOTS];
    execute_keys(&mut voices, &slots, &memory);
    let mut direct_seen = Vec::new();
    let mut dsp_seen = Vec::new();
    for _ in 0..4 {
        let out = mix(&mut voices, &slots, &memory, false);
        direct_seen.push(out.direct[0]);
        dsp_seen.push(out.inputs[0]);
    }
    assert_eq!(direct_seen, [-1, -1, -1, -1]);
    assert_eq!(dsp_seen, [-1, -3, -6, -10]);
}

/// End-to-end `Chip` test driving the filter envelope through slot registers,
/// verifying monitor read-back (`280C` bit 14), audible cutoff sweep, release
/// sweep on key-off and history reset on re-key.
#[test]
fn filter_envelope_sweeps_cutoff_and_releases_on_key_off() {
    let mut chip = Chip::RESET;
    // Alternating +0x4000 / -0x4000 waveform (Nyquist tone at octave 0).
    let mut memory = vec![0_u8; SOUND_RAM_LEN as usize];
    for (i, chunk) in memory[..128].chunks_exact_mut(2).enumerate() {
        let sample: i16 = if i % 2 == 0 { 0x4000 } else { -0x4000 };
        chunk.copy_from_slice(&sample.to_le_bytes());
    }
    for (offset, value) in [
        (MASTER, 0x000F),
        (0x0008, 0),
        (0x000C, 32),
        (0x0010, 31),
        // Hold amplitude during note, slow release so release filter sweep is audible.
        (0x0014, (0xF << 10) | (0x1F << 5) | 0x0C),
        (0x0024, 0x0F00),
        (0x0028, 4),              // Active filter, Q = 4.
        (0x002C, 0x0400),         // FLV0: very low cutoff.
        (0x0030, 0x1F00),         // FLV1: wide open.
        (0x0034, 0x1000),         // FLV2: mid cutoff.
        (0x0038, 0x1200),         // FLV3: sustain cutoff.
        (0x003C, 0x0100),         // FLV4: closed on release.
        (0x0040, (31 << 8) | 31), // Fast filter attack & decay 1.
        (0x0044, (31 << 8) | 31), // Fast filter decay 2 & release.
        (0x0000, EXECUTE | KEY_ON | LOOP),
        (MONITOR_SELECT, 0x4000), // Monitor slot 0 filter envelope.
    ] {
        chip.write(Side::Main, offset, value, &memory);
    }

    let monitor = |chip: &mut Chip| -> (u8, u16) {
        let raw = chip.read(Side::Main, MONITOR_ENVELOPE);
        (((raw >> 13) & 3).to_le_bytes()[0], raw & 0x1FFF)
    };
    assert_eq!(monitor(&mut chip), (ATTACK, 0x0400));

    // Early samples at low cutoff heavily attenuate the Nyquist tone.
    let early_peak = (0..16)
        .map(|_| chip.sample([0; 2], &mut memory[..])[0].abs())
        .max()
        .unwrap_or(0);
    assert!(early_peak < 32, "early_peak={early_peak}");

    // Advance until filter reaches DECAY_1 (passed FLV1 = 0x1F00); signal opens up.
    let mut open_peak = 0;
    for _ in 0..800 {
        let out = chip.sample([0; 2], &mut memory[..])[0].abs();
        open_peak = open_peak.max(out);
        if monitor(&mut chip).0 == DECAY_1 {
            break;
        }
    }
    assert_eq!(monitor(&mut chip).0, DECAY_1);
    assert!(open_peak > 4_000, "open_peak={open_peak}");

    // Advance into DECAY_2 sustain at FLV3 = 0x1200.
    for _ in 0..1_200 {
        chip.sample([0; 2], &mut memory[..]);
    }
    assert_eq!(monitor(&mut chip), (DECAY_2, 0x1200));

    // Key off triggers filter release toward FLV4 = 0x0100.
    chip.write(Side::Main, 0x0000, EXECUTE | LOOP, &memory);
    assert_eq!(monitor(&mut chip).0, RELEASE);
    for _ in 0..800 {
        chip.sample([0; 2], &mut memory[..]);
    }
    assert_eq!(monitor(&mut chip), (RELEASE, 0x0100));
    assert_ne!(chip.voices()[0].low_pass, LowPass::RESET);

    // Let amplitude finish releasing, then re-key: filter history must reset cleanly.
    chip.write(Side::Main, 0x0014, (0xF << 10) | (31 << 5) | 31, &memory);
    for _ in 0..256 {
        chip.sample([0; 2], &mut memory[..]);
    }
    assert!(!chip.voices()[0].play.active());
    assert_eq!(chip.voices()[0].low_pass, LowPass::RESET);

    // Re-keying starts cleanly from FLV0 with cleared filter history.
    chip.write(Side::Main, 0x0000, EXECUTE | KEY_ON | LOOP, &memory);
    assert_eq!(monitor(&mut chip), (ATTACK, 0x0400));
    assert_eq!(chip.voices()[0].low_pass, LowPass::RESET);
}

/// Verifies `LowPass` `Pod` round-trip and range validation for `y1`, `y2` and
/// `carry`.
#[test]
fn low_pass_pod_round_trips_and_rejects_out_of_range() {
    let mut lp = LowPass::RESET;
    for i in 0..16 {
        lp.step(
            if i % 2 == 0 {
                0x3000 << SAMPLE_SHIFT
            } else {
                -0x1000 << SAMPLE_SHIFT
            },
            0x1400,
            20,
        );
    }
    assert_ne!(lp.y1(), 0);
    assert_ne!(lp.y2(), 0);
    assert_ne!(lp.carry(), 0);

    // Positional codec round-trip.
    let mut wire = VecPut(Vec::new());
    lp.put(&mut wire);
    let mut decoded = LowPass::RESET;
    let mut slice = wire.0.as_slice();
    assert_eq!(decoded.get(&mut slice), Ok(()));
    assert!(slice.is_empty());
    assert_eq!(decoded, lp);

    // Out-of-range y1, y2, carry are rejected by Positional decode.
    for (offset, bad) in [
        (0_usize, (MAX_SAMPLE + 1).to_be_bytes()),
        (0, (MIN_SAMPLE - 1).to_be_bytes()),
        (4, (MAX_SAMPLE + 1).to_be_bytes()),
        (8, (1_u32 << FRACTION_BITS).to_be_bytes()),
    ] {
        let mut tampered = wire.0.clone();
        tampered[offset..offset + 4].copy_from_slice(&bad);
        let mut out = LowPass::RESET;
        let mut s = tampered.as_slice();
        assert_eq!(out.get(&mut s), Err(StateError::InvalidScalar));
    }

    // File codec round-trip and rejection of out-of-range carry.
    let mut file_bytes = VecPut(Vec::new());
    lp.put_file(&mut file_bytes);
    let mut file_decoded = LowPass::RESET;
    let mut slice = file_bytes.0.as_slice();
    assert_eq!(file_decoded.get_file(&mut slice), Ok(()));
    assert!(slice.is_empty());
    assert_eq!(file_decoded, lp);

    let carry_offset = file_bytes.0.len() - 4;
    file_bytes.0[carry_offset..].copy_from_slice(&(1_u32 << FRACTION_BITS).to_be_bytes());
    let mut bad_file = LowPass::RESET;
    let mut slice = file_bytes.0.as_slice();
    assert_eq!(
        bad_file.get_file(&mut slice),
        Err(StateError::InvalidScalar)
    );
}
