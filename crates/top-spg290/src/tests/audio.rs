// SPDX-License-Identifier: MPL-2.0
//! Deterministic SPG290A SPU chip tests: impulse, ramp, interpolation, loops,
//! stop/restart gating, IMA ADPCM and `ADPCM36` predictor vectors, 16-deep FIFO,
//! audio DMA half/wrap IRQ timing, stereo panning/order, saturation and resets.
//!
//! Confidence tags (per `docs/process/CLEAN-ROOM.md` and `top_spg290::audio` Q7):
//! - IMA ADPCM low-nibble-first order and `0xFFFF` end code: `single-source` (MAME/Flick).
//! - `ADPCM36` block header, 6-bit first-order predictor and loop rules: `single-source` (MAME/Flick).
//! - Unsigned 16-bit audio DMA sample encoding (`^ 0x8000`): `single-source` (Flick/`HyperScanEmu`).
//! - 27 MHz `PhaseSoft` clock basis: official Register Guide p. 129 and Flick (diverges from
//!   `HyperScanEmu` 54 MHz, tracked under Q7).

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use top_ima_adpcm::Decoder as ImaDecoder;

use super::{CLOCK, IRQ, Reset, Spg290, write};
use crate::audio::{CHANNELS, SPU, SPU_FRAME_DIVIDER};
use crate::video::MIU;

const ATTR_WADDR: u32 = 0x00;
const ATTR_MODE: u32 = 0x04;
const ATTR_LOOP: u32 = 0x08;
const ATTR_PAN: u32 = 0x0c;
const ATTR_ENV0: u32 = 0x10;
const ATTR_ENV_DATA: u32 = 0x14;
const ATTR_ENV1: u32 = 0x18;
const ATTR_ENV_ADDR_HI: u32 = 0x1c;
const ATTR_ENV_ADDR_LO: u32 = 0x20;
const ATTR_WDD0: u32 = 0x24;
const ATTR_ENV_LOOP: u32 = 0x28;
const ATTR_WDD: u32 = 0x2c;
const ATTR_ADPCM_SEL: u32 = 0x34;

const PHASE_RATE: u32 = 0x0800;
const PHASE_ACC: u32 = 0x0804;
const PHASE_TARGET: u32 = 0x0808;
const PHASE_CTRL: u32 = 0x080c;

const CH_EN_LO: u32 = 0x1000;
const MAIN_VOL: u32 = 0x1004;
const CH_FIQ_EN_LO: u32 = 0x1008;
const CH_FIQ_STS_LO: u32 = 0x100c;
const BEAT_BASE: u32 = 0x1010;
const BEAT_CTRL: u32 = 0x1014;
const ENV_RAMP_DOWN_LO: u32 = 0x1028;
const CH_STOP_LO: u32 = 0x102c;
const CH_ZC_LO: u32 = 0x1030;
const CTRL_FLAGS: u32 = 0x1034;
const CH_STS_LO: u32 = 0x103c;
const WAVE_IN_L: u32 = 0x1040;
const WAVE_IN_R: u32 = 0x1044;
const WAVE_OUT_L: u32 = 0x1048;
const WAVE_OUT_R: u32 = 0x104c;
const CH_ENV_MODE_LO: u32 = 0x1054;
const CH_TONE_REL_LO: u32 = 0x1058;
const CH_ENV_IRQ_LO: u32 = 0x105c;
const CH_PITCH_BEND_LO: u32 = 0x1060;
const PHASE_SOFT: u32 = 0x1064;
const BANK_ADDR: u32 = 0x107c;
const SOFT_BASE_LO: u32 = 0x1080;
const SOFT_BASE_HI: u32 = 0x1084;
const SOFT_CTRL: u32 = 0x1088;
const CH_EN_HI: u32 = 0x1400;
const CH_STOP_HI: u32 = 0x142c;
const CH_STS_HI: u32 = 0x143c;
const DAC_MODE_CTRL1: u32 = 0x1474;

fn ch_attr(ch: u32, reg: u32) -> u32 {
    SPU + ch * 0x40 + reg
}

fn ch_phase(ch: u32, reg: u32) -> u32 {
    SPU + ch * 0x40 + reg
}

fn pump_spu(soc: &mut Spg290, ram: &[u8]) {
    while let Some(req) = soc.spu_request() {
        let off = req.address as usize;
        let word = ram
            .get(off..off + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        soc.spu_reply(req, word);
    }
}

fn clock_27m(soc: &mut Spg290, ram: &[u8], count: u32) {
    for _ in 0..count {
        pump_spu(soc, ram);
        soc.audio.clock_27m();
        pump_spu(soc, ram);
    }
}

fn step_frames(soc: &mut Spg290, ram: &[u8], frames: u32) {
    clock_27m(soc, ram, frames * SPU_FRAME_DIVIDER);
}

fn write_u16s(ram: &mut [u8], byte_offset: usize, words: &[u16]) {
    for (i, word) in words.iter().enumerate() {
        let pos = byte_offset + i * 2;
        ram[pos..pos + 2].copy_from_slice(&word.to_le_bytes());
    }
}

fn signed_to_u16(sample: i16) -> u16 {
    u16::from_le_bytes(sample.to_le_bytes()) ^ 0x8000
}

#[test]
fn pcm16_impulse_and_stop_restart_gating() {
    let mut soc = Spg290::default();
    let mut ram = [0_u8; 64];
    // Word 0: +16000 impulse, Word 1: -8000, Word 2: 0xFFFF end code.
    write_u16s(
        &mut ram,
        0,
        &[signed_to_u16(16_000), signed_to_u16(-8_000), 0xffff],
    );

    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, SPU + CTRL_FLAGS, 0x02c0); // NoInt=1, VolSel=11 (1/1)
    write(&mut soc, ch_attr(0, ATTR_WADDR), 0);
    write(&mut soc, ch_attr(0, ATTR_MODE), 0x5000); // 16-bit PCM, auto-end
    write(&mut soc, ch_attr(0, ATTR_PAN), 127); // Pan=0 (hard left), Vol=127
    write(&mut soc, ch_attr(0, ATTR_ENV_DATA), 127); // EDD=127
    write(&mut soc, ch_phase(0, PHASE_RATE), 0x4_0000); // 1 sample per 2 frames
    write(&mut soc, ch_phase(0, PHASE_ACC), 0x4_0000); // step on first frame
    write(&mut soc, SPU + CH_FIQ_EN_LO, 1);
    write(&mut soc, SPU + CH_EN_LO, 1);

    assert_eq!(soc.read(SPU + CH_STS_LO), Some(1));
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(0));

    // Frame 1: impulse +16000 on left, 0 on right, FIQ raised on vector 63.
    step_frames(&mut soc, &ram, 1);
    assert_eq!(soc.audio_output(), [16_000, 0]);
    assert_eq!(soc.read(SPU + WAVE_OUT_L), Some(16_000));
    assert_eq!(soc.read(SPU + WAVE_OUT_R), Some(0));
    assert_eq!(soc.read(SPU + CH_FIQ_STS_LO), Some(1));
    assert_eq!(soc.vector(), 63);
    write(&mut soc, SPU + CH_FIQ_STS_LO, 1);
    assert_eq!(soc.vector(), 0);

    // Frame 3: second sample -8000 on left.
    step_frames(&mut soc, &ram, 2);
    assert_eq!(soc.audio_output(), [-8_000, 0]);

    // Frame 5: 0xFFFF end code stops channel, clears ChEn/ChSts, sets ChStopSts.
    step_frames(&mut soc, &ram, 2);
    assert_eq!(soc.audio_output(), [0, 0]);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_EN_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(1));

    // Re-enabling while ChStopSts is still set is refused.
    write(&mut soc, SPU + CH_EN_LO, 1);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_EN_LO), Some(0));

    // Clear ChStopSts (W1C), preload WDD=0x8000, restart cleanly from word 0.
    write(&mut soc, SPU + CH_STOP_LO, 1);
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(0));
    write(&mut soc, ch_attr(0, ATTR_WDD), 0x8000);
    write(&mut soc, ch_phase(0, PHASE_ACC), 0x4_0000);
    write(&mut soc, SPU + CH_EN_LO, 1);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(1));
    step_frames(&mut soc, &ram, 1);
    assert_eq!(soc.audio_output(), [16_000, 0]);

    // Manual disable (ChEn=0) also latches ChStopSts.
    write(&mut soc, SPU + CH_EN_LO, 0);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(1));
    assert_eq!(soc.audio_output(), [0, 0]);
}

#[test]
fn pcm_ramp_interpolation_and_pcm8_auto_repeat_with_tone_release() {
    let mut soc = Spg290::default();
    let mut ram = [0_u8; 64];
    // 8-bit PCM bytes: [0x90 (+4096), 0xA0 (+8192), 0xB0 (+12288), 0xFF (end),
    //                   0xC0 (+16384), 0xFF (release end)]
    // Packed two bytes per little-endian word.
    ram[0] = 0x90;
    ram[1] = 0xa0;
    ram[2] = 0xb0;
    ram[3] = 0xff;
    ram[4] = 0xc0;
    ram[5] = 0xff;

    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, SPU + CTRL_FLAGS, 0x00c0); // NoInt=0 (interpolate!), VolSel=11
    write(&mut soc, ch_attr(0, ATTR_WADDR), 0);
    write(&mut soc, ch_attr(0, ATTR_LOOP), 1); // LoopAddr = word 1 (byte 2 = 0xB0)
    write(&mut soc, ch_attr(0, ATTR_MODE), 0x2000); // 8-bit PCM, auto-repeat (10)
    write(&mut soc, ch_attr(0, ATTR_PAN), 0x7f7f); // Hard right
    write(&mut soc, ch_attr(0, ATTR_ENV_DATA), 127);
    write(&mut soc, ch_attr(0, ATTR_WDD0), 0x8000);
    write(&mut soc, ch_attr(0, ATTR_WDD), 0x8000);
    // Phase = 0x8000 (< 0x10000 -> interpolation active; 16 frames per sample).
    write(&mut soc, ch_phase(0, PHASE_RATE), 0x0_8000);
    write(&mut soc, ch_phase(0, PHASE_ACC), 0x7_8000); // Step on frame 1
    write(&mut soc, SPU + CH_EN_LO, 1);

    // Frame 1: decodes byte 0 (0x90 -> +4096), prev=0, PhaseAcc=0 -> interpolated 0.
    step_frames(&mut soc, &ram, 1);
    assert_eq!(soc.audio_output(), [0, 0]);
    // Frame 9 (8 frames later, PhaseAcc = 0x4_0000 = 0.5): halfway between 0 and 4096 = 2048.
    step_frames(&mut soc, &ram, 8);
    assert_eq!(soc.audio_output(), [0, 2048]);
    // Turn NoInt=1: jumps directly to current WDD (+4096).
    write(&mut soc, SPU + CTRL_FLAGS, 0x02c0);
    assert_eq!(soc.audio_output(), [0, 4096]);

    // Step through 0xA0 (+8192), 0xB0 (+12288), then 0xFF loops back to word 1 (0xB0).
    step_frames(&mut soc, &ram, 8);
    assert_eq!(soc.audio_output(), [0, 8192]);
    step_frames(&mut soc, &ram, 16);
    assert_eq!(soc.audio_output(), [0, 12_288]);
    step_frames(&mut soc, &ram, 16);
    assert_eq!(soc.audio_output(), [0, 12_288]); // Looped cleanly at 0xFF -> word 1!
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(1));

    // Arm ToneRelease: next 0xFF advances into release byte 0xC0 (+16384), then stops on final 0xFF.
    write(&mut soc, SPU + CH_TONE_REL_LO, 1);
    step_frames(&mut soc, &ram, 16);
    assert_eq!(soc.audio_output(), [0, 16_384]);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(1));
    step_frames(&mut soc, &ram, 16);
    assert_eq!(soc.audio_output(), [0, 0]);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_TONE_REL_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(1));
}

/// `single-source` (MAME/Flick, Q7): IMA ADPCM low-nibble-first order, `0xFFFF`
/// end code, `ADPCM36` 6-bit first-order predictor, and `ToneMode` 01/10/11 transitions.
#[test]
fn ima_adpcm_and_adpcm36_predictor_vectors_and_loops() {
    // 1. Standard 4-bit IMA ADPCM low-nibble-first vector verified against top-ima-adpcm.
    let nibbles: [u8; 8] = [0x7, 0x5, 0x2, 0x9, 0xf, 0x0, 0x3, 0xc];
    let word0 = u16::from(nibbles[0])
        | (u16::from(nibbles[1]) << 4)
        | (u16::from(nibbles[2]) << 8)
        | (u16::from(nibbles[3]) << 12);
    let word1 = u16::from(nibbles[4])
        | (u16::from(nibbles[5]) << 4)
        | (u16::from(nibbles[6]) << 8)
        | (u16::from(nibbles[7]) << 12);
    let mut expected_ima = ImaDecoder::default();
    let expected: Vec<i16> = nibbles.iter().map(|&n| expected_ima.decode(n)).collect();

    let mut ram = [0_u8; 128];
    // Attack: 2 IMA words + 0xFFFF end code. Loop (word 3): 16-bit PCM +1234, +5678, 0xFFFF.
    write_u16s(
        &mut ram,
        0,
        &[
            word0,
            word1,
            0xffff,
            signed_to_u16(1_234),
            signed_to_u16(5_678),
            0xffff,
        ],
    );

    let mut soc = Spg290::default();
    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, SPU + CTRL_FLAGS, 0x02c0);
    write(&mut soc, ch_attr(0, ATTR_WADDR), 0);
    write(&mut soc, ch_attr(0, ATTR_LOOP), 3);
    // ADPCM=1, 16M=1, ToneMode=10 (auto-repeat: standard ADPCM transitions to PCM on 0xFFFF)
    write(&mut soc, ch_attr(0, ATTR_MODE), 0xe000);
    write(&mut soc, ch_attr(0, ATTR_PAN), 127);
    write(&mut soc, ch_attr(0, ATTR_ENV_DATA), 127);
    write(&mut soc, ch_phase(0, PHASE_RATE), 0x4_0000);
    write(&mut soc, ch_phase(0, PHASE_ACC), 0x4_0000);
    write(&mut soc, SPU + CH_EN_LO, 1);

    for (idx, &want) in expected.iter().enumerate() {
        step_frames(&mut soc, &ram, if idx == 0 { 1 } else { 2 });
        assert_eq!(soc.audio_output()[0], want, "IMA nibble {idx}");
    }
    // Next sample hits 0xFFFF -> clears ADPCM bit and loops to word 3 in 16-bit PCM.
    step_frames(&mut soc, &ram, 2);
    assert_eq!(soc.audio_output()[0], 1_234);
    assert_eq!(soc.read(ch_attr(0, ATTR_MODE)).unwrap() & 0x8000, 0);
    step_frames(&mut soc, &ram, 2);
    assert_eq!(soc.audio_output()[0], 5_678);

    // 2. IMA ADPCM one-shot (ToneMode=01) stops cleanly on 0xFFFF and clears ADPCM bit.
    write(&mut soc, SPU + CH_EN_LO, 0);
    write(&mut soc, SPU + CH_STOP_LO, 1);
    write(&mut soc, ch_attr(0, ATTR_WADDR), 1); // 1 IMA word + 0xFFFF at word 2
    write(&mut soc, ch_attr(0, ATTR_MODE), 0xd000); // ADPCM=1, 16M=1, ToneMode=01
    write(&mut soc, ch_phase(0, PHASE_ACC), 0x4_0000);
    write(&mut soc, SPU + CH_EN_LO, 1);
    step_frames(&mut soc, &ram, 1 + 3 * 2); // consume 4 nibbles
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(1));
    step_frames(&mut soc, &ram, 2); // hit 0xFFFF
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(1));
    assert_eq!(soc.read(ch_attr(0, ATTR_MODE)).unwrap() & 0x8000, 0);
}

/// `single-source` (MAME/Flick, Q7): independent hardcoded `ADPCM36` vectors,
/// second-pass `ToneMode = 10` loop, `ToneMode = 11` transition to PCM, and
/// immediate stop when `LoopAddr` points directly at an end code.
#[test]
fn adpcm36_vectors_loop_modes_and_end_code_at_loop_start() {
    let mut ram = [0_u8; 128];
    // Header 0x0104 (shift=4, f0=+16) + data word 0x0e12 (nibbles 2, 1, -2, 0) + 0xFFFF.
    // Independent analytical vector: [512, 258, -511, -2] on both pass 1 and pass 2.
    let expected: [i16; 4] = [512, 258, -511, -2];
    write_u16s(
        &mut ram,
        32,
        &[0x0104, 0x0e12, 0xffff, signed_to_u16(3_333), 0xffff],
    );

    let mut soc = Spg290::default();
    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, SPU + CTRL_FLAGS, 0x02c0);
    write(&mut soc, ch_attr(1, ATTR_WADDR), 16);
    write(&mut soc, ch_attr(1, ATTR_LOOP), 16);
    write(&mut soc, ch_attr(1, ATTR_MODE), 0xe000); // ADPCM=1, 16M=1, ToneMode=10 (ADPCM36->ADPCM36)
    write(&mut soc, ch_attr(1, ATTR_ADPCM_SEL), 0x8000);
    write(&mut soc, ch_attr(1, ATTR_PAN), 0x7f7f); // Hard right
    write(&mut soc, ch_attr(1, ATTR_ENV_DATA), 127);
    write(&mut soc, ch_phase(1, PHASE_RATE), 0x4_0000);
    write(&mut soc, ch_phase(1, PHASE_ACC), 0x4_0000);
    write(&mut soc, SPU + CH_EN_LO, 0x0002);

    // Pass 1 and Pass 2 after looping back to header 0x0104.
    for pass in 0..2 {
        for (idx, &want) in expected.iter().enumerate() {
            step_frames(&mut soc, &ram, if pass == 0 && idx == 0 { 1 } else { 2 });
            assert_eq!(soc.audio_output()[1], want, "pass {pass} nibble {idx}");
        }
        assert_eq!(soc.read(ch_attr(1, ATTR_MODE)).unwrap() & 0x8000, 0x8000);
    }

    // ToneMode=11: ADPCM36 attack ends at 0xFFFF, clears ADPCM bit, loops to PCM word 19 (+3333).
    write(&mut soc, SPU + CH_EN_LO, 0);
    write(&mut soc, SPU + CH_STOP_LO, 0x0002);
    write(&mut soc, ch_attr(1, ATTR_WADDR), 16);
    write(&mut soc, ch_attr(1, ATTR_LOOP), 19);
    write(&mut soc, ch_attr(1, ATTR_MODE), 0xf000); // ADPCM=1, 16M=1, ToneMode=11 (ADPCM36->PCM)
    write(&mut soc, ch_phase(1, PHASE_ACC), 0x4_0000);
    write(&mut soc, SPU + CH_EN_LO, 0x0002);
    step_frames(&mut soc, &ram, 1 + 3 * 2); // 4 ADPCM36 nibbles
    step_frames(&mut soc, &ram, 2); // 0xFFFF -> switches to PCM at word 19
    assert_eq!(soc.read(ch_attr(1, ATTR_MODE)).unwrap() & 0x8000, 0);
    assert_eq!(soc.audio_output()[1], 3_333);

    // Loop target pointing directly at 0xFFFF stops cleanly without looping forever.
    write(&mut soc, SPU + CH_EN_LO, 0);
    write(&mut soc, SPU + CH_STOP_LO, 0x0002);
    write(&mut soc, ch_attr(1, ATTR_WADDR), 18); // word 18 == 0xFFFF
    write(&mut soc, ch_attr(1, ATTR_LOOP), 18);
    write(&mut soc, ch_attr(1, ATTR_MODE), 0x6000); // 16-bit PCM auto-repeat
    write(&mut soc, ch_phase(1, PHASE_ACC), 0x4_0000);
    write(&mut soc, SPU + CH_EN_LO, 0x0002);
    step_frames(&mut soc, &ram, 1);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(0x0002));
}

/// `single-source` (Flick/`HyperScanEmu`, Q7): unsigned 16-bit audio DMA encoding
/// and 27 MHz `PhaseSoft` timing (official Register Guide p. 129; diverges from 54 MHz in `[6]`).
#[test]
fn audio_dma_half_and_wrap_irq_timing_stereo_order_and_mixer_sel() {
    let mut soc = Spg290::default();
    // 1 KiB stereo ring: 256 stereo frames (128 frames per half).
    let mut ram = vec![0_u8; 2048];
    for frame in 0..256_usize {
        let left = signed_to_u16(i16::try_from(frame * 40 + 100).unwrap());
        let right = signed_to_u16(-i16::try_from(frame * 40 + 200).unwrap());
        write_u16s(&mut ram, frame * 4, &[left, right]);
    }

    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, SPU + SOFT_BASE_LO, 0);
    write(&mut soc, SPU + SOFT_BASE_HI, 0);
    write(&mut soc, SPU + PHASE_SOFT, 9); // 10 clocks of 27 MHz per stereo frame
    write(&mut soc, SPU + SOFT_CTRL, 0x4004); // SoftIrqEn=1, Stereo=1, 1 KiB
    write(&mut soc, SPU + CTRL_FLAGS, 0x10cb); // SoftCh=1, VolSel=11, Init=1, MixerSel=LR

    // First frame arrives after exactly PhaseSoft + 1 = 10 clocks of 27 MHz.
    clock_27m(&mut soc, &ram, 9);
    assert_eq!(soc.audio_output(), [0, 0]);
    clock_27m(&mut soc, &ram, 1);
    assert_eq!(soc.audio_output(), [100, -200]);

    // Verify MixerSel independently gates Left (bit 1) and Right (bit 0).
    write(&mut soc, SPU + CTRL_FLAGS, 0x10c2); // Left only
    assert_eq!(soc.audio_output(), [100, 0]);
    write(&mut soc, SPU + CTRL_FLAGS, 0x10c1); // Right only
    assert_eq!(soc.audio_output(), [0, -200]);
    write(&mut soc, SPU + CTRL_FLAGS, 0x10c3); // Both L+R
    assert_eq!(soc.audio_output(), [100, -200]);

    // Advance to 1 clock before half-buffer boundary (128 * 10 = 1280 clocks total).
    clock_27m(&mut soc, &ram, 127 * 10 - 1);
    assert_eq!(soc.read(SPU + SOFT_CTRL).unwrap() & 0x8000, 0);
    assert_eq!(soc.vector(), 0);

    // Exact half-buffer edge: frame 127 consumed, SoftIrqSts latched -> vector 63!
    clock_27m(&mut soc, &ram, 1);
    assert_eq!(soc.audio_output(), [127 * 40 + 100, -(127 * 40 + 200)]);
    assert_eq!(soc.read(SPU + SOFT_CTRL).unwrap() & 0x8000, 0x8000);
    assert_eq!(soc.vector(), 63);
    // W1C acknowledgement clears IRQ without disturbing streaming.
    write(&mut soc, SPU + SOFT_CTRL, 0xc004);
    assert_eq!(soc.vector(), 0);

    // Refill first half (frames 0..128) with a distinct marker while half 1 plays!
    write_u16s(
        &mut ram,
        0,
        &[signed_to_u16(22_222), signed_to_u16(-11_111)],
    );

    // Advance to 1 clock before wrap boundary (128 * 10 = 1280 more clocks).
    clock_27m(&mut soc, &ram, 128 * 10 - 1);
    assert_eq!(soc.vector(), 0);
    clock_27m(&mut soc, &ram, 1);
    assert_eq!(soc.audio_output(), [255 * 40 + 100, -(255 * 40 + 200)]);
    assert_eq!(soc.read(SPU + SOFT_CTRL).unwrap() & 0x8000, 0x8000);
    assert_eq!(soc.vector(), 63);
    write(&mut soc, SPU + SOFT_CTRL, 0xc004);
    assert_eq!(soc.vector(), 0);

    // Next frame after wrap reads the newly refilled frame 0!
    clock_27m(&mut soc, &ram, 10);
    assert_eq!(soc.audio_output(), [22_222, -11_111]);
}

#[test]
fn manual_fifo_overflow_threshold_irq_and_miu_fallback_base() {
    let mut soc = Spg290::default();
    let ram = [0_u8; 64];
    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, SPU + PHASE_SOFT, 3); // 4 clocks per sample
    write(&mut soc, SPU + SOFT_CTRL, 0x4000); // SoftIrqEn=1
    write(&mut soc, SPU + CTRL_FLAGS, 0x10cb); // SoftCh=1, Init=1, MixerSel=LR
    write(&mut soc, SPU + WAVE_IN_R, 2); // Low-water threshold = 2

    // Push 16 samples: fills FIFO exactly without FOF.
    for i in 1_u32..=16 {
        write(&mut soc, SPU + WAVE_IN_L, i * 100);
    }
    assert_eq!(soc.read(SPU + CTRL_FLAGS).unwrap() & 0x20, 0);

    // 17th push overflows and latches sticky FOF flag (bit 5).
    write(&mut soc, SPU + WAVE_IN_L, 9999);
    assert_eq!(soc.read(SPU + CTRL_FLAGS).unwrap() & 0x20, 0x20);
    write(&mut soc, SPU + CTRL_FLAGS, 0x10e3); // W1C FOF
    assert_eq!(soc.read(SPU + CTRL_FLAGS).unwrap() & 0x20, 0);

    // Drain 14 entries (2 left == threshold -> no IRQ yet).
    clock_27m(&mut soc, &ram, 14 * 4);
    assert_eq!(soc.audio_output(), [1400, 1400]);
    assert_eq!(soc.vector(), 0);

    // 15th pop leaves 1 < threshold 2 -> asserts SoftIrqSts (vector 63).
    clock_27m(&mut soc, &ram, 4);
    assert_eq!(soc.audio_output(), [1500, 1500]);
    assert_eq!(soc.vector(), 63);

    // Verify MIU + 0x54 acts as ring base when SoftChBaseL/H was not written.
    let mut dma_ram = vec![0_u8; 2048];
    write_u16s(&mut dma_ram, 0x100, &[signed_to_u16(7_777)]);
    let mut soc2 = Spg290::default();
    write(&mut soc2, SPU + MAIN_VOL, 127);
    write(&mut soc2, MIU + 0x54, 0x1ff); // Low 8 bits masked to 0x100
    assert_eq!(soc2.read(MIU + 0x54), Some(0x100));
    write(&mut soc2, SPU + PHASE_SOFT, 3);
    write(&mut soc2, SPU + CTRL_FLAGS, 0x10cb);
    clock_27m(&mut soc2, &dma_ram, 4);
    assert_eq!(soc2.audio_output(), [7_777, 7_777]);
}

#[test]
fn twenty_four_voice_mix_volsel_saturation_beat_and_envelope_irqs() {
    let mut soc = Spg290::default();
    let mut ram = [0_u8; 64];
    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, SPU + CTRL_FLAGS, 0x0200); // NoInt=1, VolSel=00 (1/24)

    // Enable all 24 channels in S/W mode at max positive amplitude (+32767) on left.
    for ch in 0..u32::try_from(CHANNELS).unwrap() {
        write(&mut soc, ch_attr(ch, ATTR_MODE), 0x4000); // S/W mode
        write(&mut soc, ch_attr(ch, ATTR_PAN), 127); // Hard left, Vol=127
        write(&mut soc, ch_attr(ch, ATTR_ENV_DATA), 127);
        write(&mut soc, ch_attr(ch, ATTR_WDD), 0xffff); // +32767
    }
    write(&mut soc, SPU + CH_EN_LO, 0xffff);
    write(&mut soc, SPU + CH_EN_HI, 0x00ff);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0xffff));
    assert_eq!(soc.read(SPU + CH_STS_HI), Some(0x00ff));

    // VolSel=00 (1/24): 24 channels at full scale hit exactly +32767 with NO saturation!
    assert_eq!(soc.audio_output(), [i16::MAX, 0]);
    assert_eq!(soc.read(SPU + CTRL_FLAGS).unwrap() & 0x8000, 0);

    // VolSel=11 (1/1): saturates positive rail and latches sticky Saturate bit 15.
    write(&mut soc, SPU + CTRL_FLAGS, 0x02c0);
    assert_eq!(soc.audio_output(), [i16::MAX, 0]);
    assert_eq!(soc.read(SPU + CTRL_FLAGS).unwrap() & 0x8000, 0x8000);

    // Negative rail saturation via direct WaveInR (-32768) + hard-right voice (-32768).
    write(&mut soc, SPU + CH_EN_LO, 0);
    write(&mut soc, SPU + CH_EN_HI, 0);
    write(&mut soc, SPU + CH_STOP_LO, 0xffff);
    write(&mut soc, SPU + CH_STOP_HI, 0x00ff);
    write(&mut soc, SPU + CTRL_FLAGS, 0x82c0); // W1C Saturate
    assert_eq!(soc.read(SPU + CTRL_FLAGS).unwrap() & 0x8000, 0);
    write(&mut soc, ch_attr(0, ATTR_PAN), 0x7f7f); // Hard right
    write(&mut soc, ch_attr(0, ATTR_WDD), 0x0000); // -32768
    write(&mut soc, SPU + WAVE_IN_R, 0x8000); // -32768 signed
    write(&mut soc, SPU + CH_EN_LO, 1);
    assert_eq!(soc.audio_output(), [0, i16::MIN]);
    assert_eq!(soc.read(SPU + CTRL_FLAGS).unwrap() & 0x8000, 0x8000);

    // DacModeCtrl1 bit 1 mutes output; clearing restores.
    write(&mut soc, SPU + DAC_MODE_CTRL1, 2);
    assert_eq!(soc.audio_output(), [0, 0]);
    write(&mut soc, SPU + DAC_MODE_CTRL1, 0);
    assert_eq!(soc.audio_output(), [0, i16::MIN]);

    // Beat IRQ (source 1, vector 62): BeatBaseCnt=2, BeatCnt=2 => 2*2*4 = 16 frames.
    write(&mut soc, SPU + BEAT_BASE, 2);
    write(&mut soc, SPU + BEAT_CTRL, 0x8002); // BIE=1, BeatCnt=2
    step_frames(&mut soc, &ram, 15);
    assert_eq!(soc.vector(), 0);
    step_frames(&mut soc, &ram, 1);
    assert_eq!(soc.vector(), 62);
    assert_eq!(soc.read(IRQ), Some(2));
    write(&mut soc, SPU + BEAT_CTRL, 0x4000); // Clear BIE/BIS
    assert_eq!(soc.vector(), 0);

    // Auto-envelope IRQ (source 2, vector 61) + ramp-down stop.
    write_u16s(&mut ram, 0, &[0x7f01, 0x0000]); // Next Env0/Env1 at Eaddr=0
    write(&mut soc, SPU + CH_ZC_LO, 0); // Disable zero-cross wait on ch0
    write(&mut soc, SPU + CH_ENV_MODE_LO, 1); // Auto envelope on ch0
    write(&mut soc, ch_attr(0, ATTR_ENV0), 0x640a); // Target=100, positive, inc=10
    write(&mut soc, ch_attr(0, ATTR_ENV_DATA), 90); // EnvCnt=0, EDD=90
    write(&mut soc, ch_attr(0, ATTR_ENV1), 0); // EnvLoad=0
    write(&mut soc, ch_attr(0, ATTR_ENV_ADDR_HI), (2 << 7) | 0x40); // Fire at Eaoffset=2, IrqEn=1
    write(&mut soc, ch_attr(0, ATTR_ENV_ADDR_LO), 0);
    write(&mut soc, ch_attr(0, ATTR_ENV_LOOP), 0); // Eaoffset=0
    // EnvClk=0 -> 16 frames per envelope tick; fetches next env pair -> Eaoffset=2 -> IRQ!
    step_frames(&mut soc, &ram, 16);
    assert_eq!(soc.read(SPU + CH_ENV_IRQ_LO), Some(1));
    assert_eq!(soc.vector(), 61);
    write(&mut soc, SPU + CH_ENV_IRQ_LO, 1);
    assert_eq!(soc.vector(), 0);

    // Pitch bend increases phase toward TargetPhase every 8*4 = 32 frames.
    write(&mut soc, ch_phase(0, PHASE_RATE), 0x1_0000);
    write(&mut soc, ch_phase(0, PHASE_TARGET), 0x1_0100);
    write(&mut soc, ch_phase(0, PHASE_CTRL), 0x0080); // step=0 (32 frames), up, offset=0x80
    write(&mut soc, SPU + CH_PITCH_BEND_LO, 1);
    step_frames(&mut soc, &ram, 32);
    assert_eq!(soc.read(ch_phase(0, PHASE_RATE)), Some(0x1_0080));
    step_frames(&mut soc, &ram, 64);
    assert_eq!(soc.read(ch_phase(0, PHASE_RATE)), Some(0x1_0100));

    // Fast ramp-down stops ch0 cleanly once EDD reaches 0.
    write(&mut soc, ch_attr(0, ATTR_ENV_LOOP), 127 << 9); // RampDownOffset=127
    write(&mut soc, ch_phase(0, PHASE_CTRL), 0); // RampDownClk=0 -> 13*16 = 208 frames
    write(&mut soc, SPU + ENV_RAMP_DOWN_LO, 1);
    step_frames(&mut soc, &ram, 208);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(1));
}

/// `single-source` (Flick/`HyperScanEmu`, Q7): mono 2 KiB ring, 2-byte aligned base,
/// DMA bus fault halting fetches without re-enabling CPU FIFO mode, and stale grant checks.
#[test]
fn mono_2k_dma_ring_unaligned_base_fault_and_stale_grant_invalidation() {
    let mut soc = Spg290::default();
    // 2 KiB mono ring at 2-byte aligned offset 0x0002: 1024 samples (512 per half).
    let mut ram = vec![0_u8; 4096];
    for sample in 0..1024_usize {
        let val = i16::try_from((sample % 256) * 20 + 50).unwrap();
        write_u16s(&mut ram, 2 + sample * 2, &[signed_to_u16(val)]);
    }

    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, SPU + SOFT_BASE_LO, 0x0002);
    write(&mut soc, SPU + SOFT_BASE_HI, 0x0000);
    write(&mut soc, SPU + PHASE_SOFT, 1); // 2 clocks of 27 MHz per mono sample
    write(&mut soc, SPU + SOFT_CTRL, 0x4001); // SoftIrqEn=1, Mono, 2 KiB
    write(&mut soc, SPU + CTRL_FLAGS, 0x10cb);

    let first_req = soc.spu_request().unwrap();
    assert_eq!(first_req.address, 0); // 4-byte aligned read covering offset 2
    assert!(soc.spu_owns(first_req));

    // Rewriting SoftChBase invalidates the previous held request token.
    write(&mut soc, SPU + SOFT_BASE_LO, 0x0002);
    assert!(!soc.spu_owns(first_req));

    // First mono sample arrives after 2 clocks and drives both L and R equally.
    clock_27m(&mut soc, &ram, 2);
    assert_eq!(soc.audio_output(), [50, 50]);

    // Exact half-buffer IRQ at 512 mono samples (512 * 2 = 1024 clocks total).
    clock_27m(&mut soc, &ram, 511 * 2 - 1);
    assert_eq!(soc.vector(), 0);
    clock_27m(&mut soc, &ram, 1);
    assert_eq!(soc.vector(), 63);
    write(&mut soc, SPU + SOFT_CTRL, 0xc001);

    // Exact wrap IRQ at 1024 mono samples (512 * 2 more clocks).
    clock_27m(&mut soc, &ram, 512 * 2 - 1);
    assert_eq!(soc.vector(), 0);
    clock_27m(&mut soc, &ram, 1);
    assert_eq!(soc.vector(), 63);

    // Bus fault on audio DMA halts further DMA requests and half/wrap IRQs without
    // silently re-enabling CPU FIFO mode.
    write(&mut soc, SPU + SOFT_CTRL, 0xc001); // Clear prior wrap IRQ
    write(&mut soc, SPU + SOFT_BASE_LO, 0x0000);
    let held_before_fault = soc.audio_output();
    let fault_req = soc.spu_request().unwrap();
    soc.spu_reply(fault_req, None);
    assert_eq!(soc.spu_request(), None);
    // Writing WaveInL while DMA is faulted must not push into the FIFO or alter output,
    // and clocking past a full half-buffer must not raise further DMA IRQs.
    write(&mut soc, SPU + WAVE_IN_L, 1234);
    clock_27m(&mut soc, &ram, 512 * 2);
    assert_eq!(soc.audio_output(), held_before_fault);
    assert_eq!(soc.vector(), 0);
}

#[test]
fn interior_pan_volsel_steps_sub_unity_main_vol_and_dac_disable() {
    let mut soc = Spg290::default();
    write(&mut soc, SPU + CTRL_FLAGS, 0x0040); // NoInt=0, VolSel=01 (1/8)
    write(&mut soc, SPU + MAIN_VOL, 127);
    write(&mut soc, ch_attr(0, ATTR_MODE), 0x4000); // S/W mode
    // Pan=32 (<64): PanL=127*Vol, PanR=64*Vol. Vol=127, EDD=127, WDD=+16000.
    write(&mut soc, ch_attr(0, ATTR_PAN), 0x207f);
    write(&mut soc, ch_attr(0, ATTR_ENV_DATA), 127);
    write(&mut soc, ch_attr(0, ATTR_WDD0), 0x8000);
    write(
        &mut soc,
        ch_attr(0, ATTR_WDD),
        u32::from(signed_to_u16(16_000)),
    );
    // Phase >= 0x10000 disables interpolation even when NoInt=0.
    write(&mut soc, ch_phase(0, PHASE_RATE), 0x1_0000);
    write(&mut soc, ch_phase(0, PHASE_ACC), 0x4_0000);
    write(&mut soc, SPU + CH_EN_LO, 1);

    // VolSel=01 divides by 8: left = 16000/8 = 2000; right = (16000*64/127)/8 = 1007.
    assert_eq!(soc.audio_output(), [2_000, 1_007]);

    // VolSel=10 divides by 2: left = 8000; right = 4031.
    write(&mut soc, SPU + CTRL_FLAGS, 0x0080);
    assert_eq!(soc.audio_output(), [8_000, 4_031]);

    // Sub-unity MainVol=64 scales by 64/127: left = 8000*64/127 = 4031.
    write(&mut soc, SPU + MAIN_VOL, 64);
    assert_eq!(soc.audio_output()[0], 4_031);

    // DacModeCtrl1 bit 0 disables SPU clocking and hides SDRAM requests.
    write(&mut soc, SPU + BANK_ADDR, 1);
    assert_eq!(soc.read(SPU + BANK_ADDR), Some(1));
    write(&mut soc, SPU + DAC_MODE_CTRL1, 1);
    assert_eq!(soc.spu_request(), None);
}

#[test]
fn spu_clock_gate_reset_and_read_only_protection() {
    let mut soc = Spg290::default();
    write(&mut soc, SPU + MAIN_VOL, 100);
    write(&mut soc, ch_attr(0, ATTR_MODE), 0x5000);
    write(&mut soc, SPU + CH_EN_LO, 1);
    let held = soc.spu_request().unwrap();
    assert!(soc.spu_owns(held));

    // Pause SPU clock (bit 0 = 0, bit 1 = 1): hides request, preserves ownership.
    write(&mut soc, CLOCK + 0x3c, 2);
    assert_eq!(soc.spu_request(), None);
    assert!(soc.spu_owns(held));
    assert_eq!(soc.read(SPU + MAIN_VOL), Some(100));

    // Resume clock: exact same request reappears.
    write(&mut soc, CLOCK + 0x3c, 3);
    assert_eq!(soc.spu_request(), Some(held));

    // Assert SPU reset (bit 1 = 0): cancels ownership, resets registers, rejects writes.
    // Re-enabling the same voice after reset gets a fresh sequence token (no token reuse).
    write(&mut soc, CLOCK + 0x3c, 0);
    assert!(!soc.spu_owns(held));
    assert_eq!(soc.spu_request(), None);
    assert_eq!(soc.read(SPU + MAIN_VOL), Some(0));
    assert!(!soc.write(SPU + MAIN_VOL, 50, u32::MAX));

    write(&mut soc, CLOCK + 0x3c, 3);
    write(&mut soc, ch_attr(0, ATTR_MODE), 0x5000);
    write(&mut soc, SPU + CH_EN_LO, 1);
    let post_reset = soc.spu_request().unwrap();
    assert_ne!(post_reset, held);
    assert!(!soc.spu_owns(held));
    assert!(soc.spu_owns(post_reset));
    soc.spu_reply(post_reset, None);
    assert_eq!(soc.read(SPU + CH_STS_LO), Some(0));
    assert_eq!(soc.read(SPU + CH_STOP_LO), Some(1));
    assert!(!soc.write(SPU + CH_STS_LO, 1, u32::MAX));
    assert!(!soc.write(SPU + WAVE_OUT_L, 1, u32::MAX));

    // System reset restores default SPU state.
    write(&mut soc, SPU + MAIN_VOL, 88);
    write(&mut soc, CLOCK, 0x47);
    assert_eq!(soc.tick().reset, Reset::System);
    assert_eq!(soc, Spg290::default());
}
