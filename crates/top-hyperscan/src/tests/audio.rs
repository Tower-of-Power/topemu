// SPDX-License-Identifier: MPL-2.0
//! Synthetic board-level SPU tests: SDRAM voice & audio DMA bus arbitration,
//! S+core 7 vector-63 half/wrap IRQ wakeup, stereo channel order, saturation,
//! analytical box-mean resampling, and cut-invariant 48 kHz resampling across
//! arbitrary partitions.
//!
//! Confidence tags (per `docs/process/CLEAN-ROOM.md` and `top_spg290::audio` Q7):
//! - IMA ADPCM low-nibble-first decoding and `0xFFFF` end code: `single-source` (MAME/Flick).
//! - Unsigned 16-bit audio DMA encoding (`^ 0x8000`): `single-source` (Flick/`HyperScanEmu`).
//! - 27 MHz `PhaseSoft` clock basis: official Register Guide p. 129 and Flick (diverges from
//!   `HyperScanEmu` 54 MHz, tracked under Q7).

use super::alloc::vec;
use super::alloc::vec::Vec;
use super::{Beat, HyperScan, Master, Memory, Reply, emit, store};
use crate::AUDIO_PERIOD;
use top_score7::{Boundary, Cause, RESET};
use top_spg290::CLOCK;
use top_spg290::audio::SPU;
use top_spg290::video::TV;

const REFERENCE: u64 = 4_704;

fn write(board: &mut HyperScan, address: u32, data: u32) {
    assert!(board.soc.write(address, data, u32::MAX));
}

fn signed_to_u16(sample: i16) -> u16 {
    u16::from_le_bytes(sample.to_le_bytes()) ^ 0x8000
}

fn write_u16s(ram: &mut [u8], byte_offset: usize, words: &[u16]) {
    for (i, word) in words.iter().enumerate() {
        let pos = byte_offset + i * 2;
        ram[pos..pos + 2].copy_from_slice(&word.to_le_bytes());
    }
}

fn setup_mixed_scene() -> (HyperScan, Vec<u8>, [u8; 4]) {
    let mut image = [0_u8; 4];
    emit(&mut image, 0, 0x0c00_00c4); // sleep
    let mut ram = vec![0_u8; 4096];

    // 1 KiB stereo audio DMA ring at 0x0000: alternating L/R ramp in unsigned 16-bit PCM.
    for frame in 0..256_usize {
        let left = signed_to_u16(i16::try_from((frame % 64) * 100 + 8_000).unwrap());
        let right = signed_to_u16(-i16::try_from((frame % 64) * 150 + 3_000).unwrap());
        write_u16s(&mut ram, frame * 4, &[left, right]);
    }

    // 4-bit IMA ADPCM voice at byte offset 0x0400 (word address 0x0200), auto-repeat loop
    // into 16-bit PCM at word address 0x0204.
    write_u16s(
        &mut ram,
        0x0400,
        &[
            0x9257,
            0xc30f,
            0xffff,
            0x0000,
            signed_to_u16(2_000),
            signed_to_u16(1_000),
            0xffff,
        ],
    );

    let mut board = HyperScan::default();
    write(&mut board, SPU + 0x1004, 127); // MainVol = 127
    write(&mut board, SPU + 0x1080, 0x0000); // SoftChBaseL = 0
    write(&mut board, SPU + 0x1084, 0x0000); // SoftChBaseH = 0
    write(&mut board, SPU + 0x1064, 611); // 27 MHz / 612 = 44,117.65 Hz
    write(&mut board, SPU + 0x1088, 0x4004); // SoftIrqEn=1, Stereo=1, 1 KiB
    write(&mut board, SPU + 0x1034, 0x12cb); // SoftCh=1, NoInt=1, VolSel=11, Init=1, MixerSel=LR

    // Voice 0: IMA ADPCM panned hard left, loop to PCM at word 0x0204.
    write(&mut board, SPU, 0x0200);
    write(&mut board, SPU + 0x0008, 0x0204);
    write(&mut board, SPU + 0x0004, 0xe000); // ADPCM=1, 16M=1, auto-repeat
    write(&mut board, SPU + 0x000c, 64); // Pan=0 (hard left), Vol=64
    write(&mut board, SPU + 0x0014, 64); // EDD=64
    write(&mut board, SPU + 0x0800, 0x1_4000); // ~21,972 Hz sample rate
    write(&mut board, SPU + 0x0804, 0x7_0000);
    write(&mut board, SPU + 0x1000, 1);

    (board, ram, image)
}

#[derive(Debug, PartialEq, Eq)]
struct SceneRun {
    board: HyperScan,
    ram: Vec<u8>,
    audio: Vec<(u64, [i16; 2])>,
    spu_beats: Vec<Beat>,
}

fn run_scene(cuts: &[u64], total_ticks: u64, by_tick: bool) -> SceneRun {
    let (mut board, mut ram, image) = setup_mixed_scene();
    let mut audio = Vec::new();
    let mut spu_beats = Vec::new();
    let mut remaining_total = total_ticks;

    for &slice in cuts.iter().cycle() {
        let mut slice_budget = slice.min(remaining_total);
        while slice_budget != 0 {
            let mut memory = Memory {
                ram: &mut ram,
                parallel: &image,
                internal: &[],
            };
            let (spent, event) = if by_tick {
                (1, board.tick(&mut memory))
            } else {
                board.advance(&mut memory, slice_budget)
            };
            slice_budget -= spent;
            remaining_total -= spent;
            if let Some(sample) = event.audio {
                audio.push(sample);
            }
            if let Some(beat) = event.beat {
                if beat.master == Master::Spu {
                    assert_ne!(beat.reply, Reply::Error);
                    spu_beats.push(beat);
                }
            }
            if remaining_total == 0 {
                return SceneRun {
                    board,
                    ram,
                    audio,
                    spu_beats,
                };
            }
        }
        // Checkpoint and restore full board + RAM state at every cut boundary.
        let snapshot = (board.clone(), ram.clone());
        (board, ram) = snapshot;
    }
    unreachable!()
}

/// `single-source` (MAME/Flick/`HyperScanEmu`, Q7): exercises live unsigned
/// stereo DMA + IMA ADPCM voice over the board arbiter and 48 kHz box resampler.
#[test]
fn cut_invariant_48khz_resampling_matches_across_arbitrary_partitions() {
    // Span 6 canonical 48 kHz stereo pairs (15,876,000 ticks) with live DMA + IMA voice.
    let total = 6 * AUDIO_PERIOD;
    let whole = run_scene(&[total], total, false);
    let irregular = run_scene(
        &[
            1,
            17,
            4_703,
            4_704,
            4_705,
            13_337,
            AUDIO_PERIOD - 1,
            1,
            AUDIO_PERIOD + 11,
            99_991,
        ],
        total,
        false,
    );
    assert_eq!(whole, irregular);

    // Also verify single-tick execution matches partitioned advance() across the first
    // 48 kHz boundary (2,646,000) and the first 44.1 kHz DMA tick (2,878,848).
    let short_total = 3_000_000;
    let by_tick = run_scene(&[short_total], short_total, true);
    let partitioned = run_scene(
        &[1_176, 1, 4_703, 70_003, AUDIO_PERIOD - 5, 19],
        short_total,
        false,
    );
    assert_eq!(by_tick, partitioned);

    // Confirm stereo samples are indexed sequentially, with Voice 0 driving hard left
    // on interval 0 before the first stereo DMA frame arrives at tick 2,878,848.
    let samples = &whole.audio;
    assert_eq!(samples.len(), 6);
    assert_eq!(samples[0].0, 0);
    assert!(
        samples[0].1[0] > 0,
        "left voice should sound on interval 0: {:?}",
        samples[0]
    );
    assert_eq!(
        samples[0].1[1], 0,
        "right channel silent before first DMA frame"
    );
    for (i, &(index, pair)) in samples.iter().enumerate().skip(1) {
        assert_eq!(index, u64::try_from(i).unwrap());
        assert_ne!(pair[0], pair[1]);
        assert!(pair[0] > 0, "left channel should be positive: {pair:?}");
        assert!(pair[1] < 0, "right channel should be negative: {pair:?}");
    }
    assert!(
        !whole.spu_beats.is_empty(),
        "SPU SDRAM beats must have retired"
    );
}

/// `single-source` (Flick/`HyperScanEmu`, Q7): unsigned stereo DMA at 27 MHz
/// `PhaseSoft` basis wakes sleeping S+core 7 on vector 63 at the exact half-buffer edge.
#[test]
fn audio_dma_half_buffer_irq_wakes_score7_at_vector_63() {
    let mut image = [0_u8; 16];
    emit(&mut image, 0, 0x027c_0002); // ldi r7, 1
    emit(&mut image, 4, 0x0c70_0000); // mtcr r7, cr0 (enable interrupts)
    emit(&mut image, 8, 0x0c00_00c4); // sleep

    // 1 KiB stereo ring: 128 frames per half, PhaseSoft=9 => 1280 * 27 MHz clocks.
    let mut ram = vec![0_u8; 1024];
    for frame in 0..256_usize {
        write_u16s(
            &mut ram,
            frame * 4,
            &[signed_to_u16(10_000), signed_to_u16(-10_000)],
        );
    }

    let mut board = HyperScan::default();
    write(&mut board, SPU + 0x1004, 127);
    write(&mut board, SPU + 0x1080, 0);
    write(&mut board, SPU + 0x1084, 0);
    write(&mut board, SPU + 0x1064, 9);
    write(&mut board, SPU + 0x1088, 0x4004); // SoftIrqEn=1, Stereo=1, 1 KiB
    write(&mut board, SPU + 0x1034, 0x10cb);

    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };

    let half_ticks = 128 * 10 * REFERENCE;
    let mut remaining = half_ticks - 1;
    while remaining > 0 {
        let (spent, event) = board.advance(&mut memory, remaining);
        remaining -= spent;
        assert!(
            !matches!(event.boundary, Some(Boundary::Exception { .. })),
            "unexpected early exception: {event:?}"
        );
    }
    assert_eq!(board.soc.pending(), 0);
    assert_eq!(board.cpu().registers().pc, RESET + 12);

    // Exact half-buffer clock raises SPU FIQ (vector 63) and wakes sleeping Score7.
    let mut woke = false;
    for _ in 0..4_704 {
        let event = board.tick(&mut memory);
        if matches!(
            event.boundary,
            Some(Boundary::Exception {
                cause: Cause::Interrupt,
                ..
            })
        ) {
            woke = true;
            break;
        }
    }
    assert!(woke, "Score7 did not wake on SPU half-buffer FIQ");
    assert_eq!(board.cpu().registers().pc, RESET + 0x200 + 63 * 4);
    assert_eq!(board.cpu().registers().cr[5], RESET + 12);
}

#[test]
fn spu_reset_cancels_held_bus_grant_and_resampler_tracks_saturation() {
    let mut image = [0_u8; 4];
    emit(&mut image, 0, 0x0c00_00c4); // sleep
    let mut ram = vec![0_u8; 64];
    write_u16s(&mut ram, 0, &[0xffff, 0x0000]);

    let mut board = HyperScan::default();
    board.set_waits(4);
    write(&mut board, SPU + 0x0004, 0x5000); // 16-bit PCM auto-end
    write(&mut board, SPU + 0x1000, 1);

    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };
    for _ in 0..32 {
        let _ = board.advance(&mut memory, u64::MAX);
        if board.arbiter.held.is_some_and(|g| g.master == Master::Spu) {
            break;
        }
    }
    assert_eq!(board.arbiter.held.unwrap().master, Master::Spu);

    // Reset SPU while its SDRAM grant is held: cancels grant cleanly.
    write(&mut board, CLOCK + 0x3c, 0);
    let mut dma_retired = false;
    assert!(board.queue_dma(store(16, 0x1234_5678, u32::MAX)));
    for _ in 0..64 {
        if let Some(beat) = board.advance(&mut memory, u64::MAX).1.beat {
            assert_ne!(beat.master, Master::Spu);
            if beat.master == Master::Dma {
                dma_retired = true;
                break;
            }
        }
    }
    assert!(dma_retired);
    assert_eq!(&memory.ram[16..20], &[0x78, 0x56, 0x34, 0x12]);

    // Release SPU reset and drive opposing rail saturation (+32767 L, -32768 R)
    // across a full 48 kHz canonical interval to verify box mean and clamping.
    write(&mut board, CLOCK + 0x3c, 3);
    write(&mut board, SPU + 0x1004, 127);
    write(&mut board, SPU + 0x1034, 0x02c0); // SoftCh=0, NoInt=1, VolSel=11
    write(&mut board, SPU + 0x0004, 0x4000); // ch0 S/W mode
    write(&mut board, SPU + 0x000c, 127); // hard left
    write(&mut board, SPU + 0x0014, 127);
    write(&mut board, SPU + 0x002c, 0xffff); // +32767
    write(&mut board, SPU + 0x1040, 0x7fff); // WaveInL = +32767 -> saturates L
    write(&mut board, SPU + 0x0044, 0x4000); // ch1 S/W mode
    write(&mut board, SPU + 0x004c, 0x7f7f); // hard right
    write(&mut board, SPU + 0x0054, 127);
    write(&mut board, SPU + 0x006c, 0x0000); // -32768
    write(&mut board, SPU + 0x1044, 0x8000); // WaveInR = -32768 -> saturates R
    write(&mut board, SPU + 0x1000, 3);
    assert_eq!(board.soc.read(SPU + 0x1034).unwrap() & 0x8000, 0x8000);

    let mut samples = Vec::new();
    while samples.len() < 2 {
        let (_, event) = board.advance(&mut memory, u64::MAX);
        if let Some(pair) = event.audio {
            samples.push(pair);
        }
    }
    // Second full 48 kHz interval is completely saturated on both rails.
    assert_eq!(samples[1].1, [i16::MAX, i16::MIN]);
}

#[test]
fn analytical_box_resampler_mean_at_half_interval() {
    let mut image = [0_u8; 4];
    emit(&mut image, 0, 0x0c00_00c4); // sleep
    let mut ram = vec![0_u8; 64];
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };

    // 0 for the first half of AUDIO_PERIOD, then [+2000, -1000] for the second half
    // -> exact integer box mean [+1000, -500].
    let mut board = HyperScan::default();
    write(&mut board, SPU + 0x1004, 127);
    let half = AUDIO_PERIOD / 2;
    let mut remaining = half;
    while remaining > 0 {
        let (spent, event) = board.advance(&mut memory, remaining);
        remaining -= spent;
        assert_eq!(event.audio, None);
    }
    write(&mut board, SPU + 0x1040, 2_000);
    write(
        &mut board,
        SPU + 0x1044,
        u32::from(u16::from_le_bytes((-1_000_i16).to_le_bytes())),
    );
    let mut emitted = None;
    let mut rest = AUDIO_PERIOD - half;
    while rest > 0 {
        let (spent, event) = board.advance(&mut memory, rest);
        rest -= spent;
        if let Some(pair) = event.audio {
            emitted = Some(pair);
        }
    }
    assert_eq!(emitted, Some((0, [1_000, -500])));
}

#[test]
fn tv_beats_spu_on_tie_clock_pause_stalls_grant_and_oob_bank_faults() {
    let mut image = [0_u8; 4];
    emit(&mut image, 0, 0x0c00_00c4); // sleep
    let mut ram = vec![0_u8; 64];
    let mut memory = Memory {
        ram: &mut ram,
        parallel: &image,
        internal: &[],
    };

    // 1. Clock pause stalls held SPU grant without cancelling; resume retires it cleanly.
    let mut board = HyperScan::default();
    board.set_waits(3);
    write(&mut board, SPU + 0x0004, 0x5000); // 16-bit PCM auto-end at addr 0
    write(&mut board, SPU + 0x1000, 1);
    for _ in 0..32 {
        let _ = board.advance(&mut memory, u64::MAX);
        if board.arbiter.held.is_some_and(|g| g.master == Master::Spu) {
            break;
        }
    }
    assert_eq!(board.arbiter.held.unwrap().master, Master::Spu);
    write(&mut board, CLOCK + 0x3c, 2); // Pause SPU clock
    for _ in 0..16 {
        let event = board.advance(&mut memory, u64::MAX).1;
        assert!(event.beat.is_none_or(|b| b.master != Master::Spu));
    }
    assert_eq!(board.arbiter.held.unwrap().master, Master::Spu);
    write(&mut board, CLOCK + 0x3c, 3); // Resume SPU clock
    let mut retired = false;
    for _ in 0..32 {
        if let Some(beat) = board.advance(&mut memory, u64::MAX).1.beat {
            if beat.master == Master::Spu {
                assert_eq!(beat.reply, Reply::Ready(0));
                retired = true;
                break;
            }
        }
    }
    assert!(retired);

    // 2. TV wins a fresh tie against SPU at line 0 lookahead (clock 428), and an
    //    out-of-range SPU bank (>= 16 MiB) faults cleanly and stops the voice.
    let mut board2 = HyperScan::default();
    write(&mut board2, CLOCK + 4, 3); // 27 MHz CPU so TV and AHB align cleanly
    write(&mut board2, TV, 0x1100); // QVGA
    let mut remaining = 427 * REFERENCE;
    while remaining > 0 {
        let (spent, _) = board2.advance(&mut memory, remaining);
        remaining -= spent;
    }
    assert_eq!(board2.soc.tv_request(), None);
    assert!(board2.arbiter.held.is_none());
    write(&mut board2, SPU + 0x107c, 2); // BankAddr=2 => byte address 0x0100_0000 (>= 16 MiB)
    write(&mut board2, SPU + 0x0004, 0x5000);
    write(&mut board2, SPU + 0x1000, 1);
    let mut first_master = None;
    let mut spu_fault = false;
    for _ in 0..64 {
        if let Some(beat) = board2.advance(&mut memory, u64::MAX).1.beat {
            if beat.master == Master::Tv || beat.master == Master::Spu {
                first_master.get_or_insert(beat.master);
                if beat.master == Master::Spu && beat.reply == Reply::Error {
                    spu_fault = true;
                    break;
                }
            }
        }
    }
    assert_eq!(first_master, Some(Master::Tv));
    assert!(spu_fault);
    assert_eq!(board2.soc.read(SPU + 0x103c), Some(0));
}
