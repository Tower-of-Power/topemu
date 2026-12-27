// SPDX-License-Identifier: MPL-2.0
//! SCSP-14. Complete savestate serialization, strict ADR-0003 §2.2 validation,
//! no-mutation error refusal, and warm vs cold reset semantics (rule 19, U-4871).

use alloc::vec;
use core::num::NonZeroU64;

use top_state::{
    Form, HashCache, MachineIdentity, Scratch, Slot, StateError, Stateful, Synced, decode, encode,
    file, hash, load, save, size_bound,
};

use super::*;

const IDENTITY: MachineIdentity<'static> = MachineIdentity {
    fingerprint: *b"TOPEMU-SCSP14-ID",
    behaviour_epoch: 10,
    tables: 0x5341_5350_0000_0008,
    continuations: &[],
    host_event_capacity: 0,
};

fn synced(chip: Scsp, instance: u64) -> Synced<Scsp> {
    Synced::new(chip, NonZeroU64::new(instance).unwrap(), &IDENTITY).unwrap()
}

fn state_hash(machine: &mut Synced<Scsp>) -> u64 {
    let mut scratch = Scratch::new(ScspState::power_on());
    let mut cache = HashCache::new(machine, &mut scratch);
    hash(machine, &mut cache, &mut scratch).unwrap()
}

/// Build an SCSP with every subsystem simultaneously active: PCM8/PCM16 slots,
/// forward/reverse/alternating/one-shot loops, active envelopes, LFO dividers,
/// FM sound stack, DSP memories + cross-pass delay transfer, timers + pending
/// reload, DMA staged + completed, MIDI mid-shifter + queued, interrupts,
/// monitor, CD external audio and pending KYONEX.
fn populate_active_chip() -> Scsp {
    let mut chip = Scsp::new(Config);

    // Populate multiple sound RAM pages (0, 1, 2 and the final page).
    for sample in 0..256_u16 {
        let word = i16::try_from(i32::from(sample) * 100 - 12_000).unwrap();
        assert!(chip.write_sound_ram(0x0100 + 2 * u32::from(sample), &word.to_be_bytes()));
        assert!(chip.write_sound_ram(0x1000 + u32::from(sample), &[sample.to_le_bytes()[0]]));
    }
    assert!(chip.write_sound_ram(0x2000, &[0x12, 0x34, 0x56, 0x78]));
    assert!(chip.write_sound_ram(0x7_F000, &[0xDE, 0xAD, 0xBE, 0xEF]));

    // Slot 0: 16-bit forward loop, active envelope + KRS, LFO pitch & amp,
    // direct + effect send to MIXS[0].
    chip.write(0x02, 0x0100);
    chip.write(0x04, 4);
    chip.write(0x06, 40);
    chip.write(0x08, 0x8C56); // D2R=17, D1R=17, AR=22
    chip.write(0x0A, 0x088A); // KRS=2, DL=4, RR=10
    chip.write(0x0C, 0x0010); // TL=16
    chip.write(0x10, 0x0180); // OCT=0, FNS=384
    chip.write(0x12, 0x72EB); // LFOF=28, triangle pitch+amp
    chip.write(0x14, 0x0007); // ISEL=0, IMXL=7
    chip.write(0x16, 0xE4E2); // direct + EFREG[0] send
    chip.write(0x00, 0x0820); // KYONB, forward loop, PCM16

    // Slot 1: 8-bit reverse loop, FM carrier reading Slot 0 from SOUS.
    let s1 = SLOT_STRIDE;
    chip.write(s1 + 0x02, 0x1000);
    chip.write(s1 + 0x04, 2);
    chip.write(s1 + 0x06, 32);
    chip.write(s1 + 0x08, 0x541A); // D2R=10, D1R=16, AR=26
    chip.write(s1 + 0x0A, 0x3C68); // KRS=15, DL=3, RR=8
    chip.write(s1 + 0x0C, 0x0008);
    chip.write(s1 + 0x0E, 0x903F); // MDL=9, MDXSL=0, MDYSL=63
    chip.write(s1 + 0x10, 0x0080); // OCT=0, FNS=128
    chip.write(s1 + 0x12, 0x6995); // LFOF=26, square/saw
    chip.write(s1 + 0x14, 0x000D); // ISEL=1, IMXL=5
    chip.write(s1 + 0x16, 0xCFDF);
    chip.write(s1 + 0x00, 0x0850); // KYONB, reverse loop, PCM8

    // Slot 2: 16-bit alternating loop with self-feedback.
    let s2 = 2 * SLOT_STRIDE;
    chip.write(s2 + 0x02, 0x0100);
    chip.write(s2 + 0x04, 2);
    chip.write(s2 + 0x06, 12);
    chip.write(s2 + 0x08, 0x001F); // fast attack
    chip.write(s2 + 0x0A, 0x000F);
    chip.write(s2 + 0x0C, 0x0100); // SDIR
    chip.write(s2 + 0x0E, 0x7800); // MDL=7, self-feedback
    chip.write(s2 + 0x16, 0xC100);
    chip.write(s2 + 0x00, 0x0860); // KYONB, alternating

    // Slot 3: one-shot that will be released before the cut.
    let s3 = 3 * SLOT_STRIDE;
    chip.write(s3 + 0x02, 0x0100);
    chip.write(s3 + 0x06, 200);
    chip.write(s3 + 0x08, 0x001F);
    chip.write(s3 + 0x0A, 0x3C08); // slow release
    chip.write(s3 + 0x16, 0xB000);
    chip.write(s3 + 0x00, 0x1800); // KYONEX + KYONB

    // Slots 16 & 17: external CD audio routing.
    chip.write(16 * SLOT_STRIDE + 0x16, 0x00FF);
    chip.write(17 * SLOT_STRIDE + 0x16, 0x00EF);

    // DSP: ring config, COEF, MADRS, MPRO with MAC, TEMP, EFREG, FRCL/ADRL/YRL,
    // and step 127 issuing both a read and write across the sample boundary.
    chip.write(reg::COMMON, 0x030F); // MEM4MB, DAC18B, MVOL=15
    chip.write(reg::RING, 0x0082); // RBL=1 (16K), RBP=2
    chip.write(reg::COEF, 0x6000); // +0.75
    chip.write(reg::COEF + 2, 0xC000); // -0.5
    chip.write(reg::MADRS, 0x0040);
    chip.write(reg::MADRS + 2, 0x1000); // byte 0x2000

    let mpro = |chip: &mut Scsp, step: u32, words: [u16; 4]| {
        for (i, word) in words.into_iter().enumerate() {
            chip.write(reg::MPRO + 8 * step + 2 * u32::try_from(i).unwrap(), word);
        }
    };
    // Step 0: load MIXS[0] * COEF[0], latch YRL, write previous acc to EFREG[0].
    mpro(&mut chip, 0, [0x0080, 0xA800, 0x100A, 0x0000]);
    // Step 1: accumulate EX0 * COEF[1], write TEMP[1], latch FRCL+ADRL, IWT MEMS[0].
    mpro(&mut chip, 1, [0x0081, 0xAC20, 0x00F1, 0x0200]);
    // Step 127: issue simultaneous delay read + write (table mode) carrying into next pass.
    mpro(&mut chip, 127, [0x0100, 0x8000, 0xE001, 0x0104]);

    // Timers A, B, C with distinct prescalers.
    chip.write(reg::TIMER_A, 0x00F0); // prescale 1
    chip.write(reg::TIMER_B, 0x02E0); // prescale 4
    chip.write(reg::TIMER_C, 0x04D0); // prescale 16

    // Interrupt enables, levels, manual + external sources.
    chip.write(reg::SCILV0, 0x00C5);
    chip.write(reg::SCILV1, 0x0062);
    chip.write(reg::SCILV2, 0x00A1);
    chip.write(reg::SCIEB, 0x07F7);
    chip.write(reg::MCIEB, 0x0250);
    chip.write(reg::SCIPD, interrupt::MANUAL);
    chip.write(reg::MCIPD, interrupt::MANUAL);
    chip.external_interrupt(interrupt::EXTERNAL1);

    // Slot monitor selects slot 1.
    chip.write(reg::MONITOR, 1 << 11);

    // Run one DMA RAM->register copy (sets DMA_END on both sides), then run samples.
    chip.write(reg::DMEAL, 0x2000);
    chip.write(reg::DMEAH, 0x0604); // SOUS word 2
    chip.write(reg::DGATE, 0x1004); // 2 words RAM -> SOUS

    // Queue 2 MIDI bytes so the shifter is busy and 1 byte remains in FIFO.
    chip.write(reg::MIDI_OUT, 0x90);
    chip.write(reg::MIDI_OUT, 0x3C);

    for step in 0..10_i16 {
        let pair = [step * 300 - 1000, 2000 - step * 250];
        chip.run_sample_with_input(pair);
        if step == 5 {
            // Release slot 3 while keeping slots 0..2 keyed on.
            chip.write(s3 + 0x00, 0x1000);
        }
    }

    // Write a pending timer reload for Timer B (next prescale clock is at time=12)
    // and latch a pending KYONEX for slot 4, plus stage a register->RAM DMA.
    chip.write_lanes(reg::TIMER_B + 1, 0x00AA, 0x00FF);
    let s4 = 4 * SLOT_STRIDE;
    chip.write(s4 + 0x02, 0x0100);
    chip.write(s4 + 0x06, 20);
    chip.write(s4 + 0x0C, 0x0100);
    chip.write(s4 + 0x16, 0xE000);
    chip.write(s4 + 0x00, 0x1820); // leaves key_execute = true
    chip.write(reg::DMEAL, 0x3000);
    chip.write(reg::DMEAH, 0x0EC0); // EFREG[0..2]
    chip.write(reg::DGATE, 0x2004); // staged DDIR=1, DTLG=4, DEXE=0

    chip
}

#[test]
fn scsp_v7_and_v8_layouts_are_locked() {
    file::assert_locked_layout(Scsp::CHUNK, 7, file::layout::<ScspState>());
    file::assert_locked_layout(Scsp::CHUNK, Scsp::VERSION, file::layout::<ScspState>());
}

#[test]
fn mid_voice_dsp_dma_midi_timer_save_restore_matches_exactly_across_slot_and_positional() {
    let chip = populate_active_chip();
    let s = chip.state();
    // Confirm every subsystem is genuinely mid-operation at the cut.
    assert!(s.playback[0].playing && s.playback[0].in_loop);
    assert!(s.playback[1].playing && s.playback[1].in_loop && s.playback[1].backward);
    assert!(s.playback[2].playing && s.playback[2].in_loop);
    assert!(s.playback[3].playing && s.playback[3].stage == stage::RELEASE);
    assert!(s.key_execute);
    assert_ne!(s.dsp.counter, 0);
    assert!(s.dsp.read_linear.is_some() && s.dsp.write_word.is_some());
    assert_eq!(s.reload[1], 0x01AA);
    assert_eq!(chip.read(reg::MIDI_IN), Some(0x0100)); // mid-flight, neither empty nor full
    assert_eq!(s.exts, [1700, -250]);
    assert!(chip.sound_interrupt() > 0);
    assert!(chip.main_interrupt());
    Scsp::validate(s, chip.config()).unwrap();

    let mut live = synced(chip, 1);
    let mut slot = Slot::new(&live, ScspState::power_on());
    save(&mut live, &mut slot).unwrap();

    let mut scratch = Scratch::new(ScspState::power_on());
    let mut encoded = vec![0; size_bound(&live)];
    encode(&live, Form::Positional, &mut encoded, &mut scratch).unwrap();

    let mut from_slot = synced(Scsp::new(Config), 2);
    load(&mut from_slot, &mut slot).unwrap();

    let mut from_pos = synced(Scsp::new(Config), 3);
    decode(&mut from_pos, Form::Positional, &encoded, &mut scratch).unwrap();

    let cut_hash = state_hash(&mut live);
    assert_eq!(state_hash(&mut from_slot), cut_hash);
    assert_eq!(state_hash(&mut from_pos), cut_hash);
    assert_eq!(from_slot.sys.state(), live.sys.state());
    assert_eq!(from_pos.sys.state(), live.sys.state());
    assert_eq!(from_slot.sys.sound_ram(), live.sys.sound_ram());
    assert_eq!(from_pos.sys.sound_ram(), live.sys.sound_ram());

    // Continue running all three across 64 samples, firing the staged DMA,
    // draining MIDI, rolling over timers, and toggling DAC width.
    for step in 0..64_i16 {
        let external = [step * 173 - 4000, 3500 - step * 111];
        if step == 12 {
            for instance in [&mut live, &mut from_slot, &mut from_pos] {
                instance.sys.write_lanes(reg::DGATE, 0x3000, 0xFF00);
            }
        }
        if step == 24 {
            for instance in [&mut live, &mut from_slot, &mut from_pos] {
                instance.sys.write(reg::MIDI_OUT, 0x7F);
                instance.sys.write_lanes(reg::COMMON, 0x0200, 0xFF00);
            }
        }
        let expected = live.sys.run_sample_with_input(external);
        assert_eq!(
            from_slot.sys.run_sample_with_input(external),
            expected,
            "slot mismatch at sample {step}"
        );
        assert_eq!(
            from_pos.sys.run_sample_with_input(external),
            expected,
            "positional mismatch at sample {step}"
        );
    }

    let final_hash = state_hash(&mut live);
    assert_eq!(state_hash(&mut from_slot), final_hash);
    assert_eq!(state_hash(&mut from_pos), final_hash);
    assert_eq!(from_slot.sys.state(), live.sys.state());
    assert_eq!(from_pos.sys.state(), live.sys.state());
    assert_eq!(from_slot.sys.sound_ram(), live.sys.sound_ram());
    assert_eq!(from_pos.sys.sound_ram(), live.sys.sound_ram());
    assert_eq!(from_slot.sys.sound_interrupt(), live.sys.sound_interrupt());
    assert_eq!(from_pos.sys.main_interrupt(), live.sys.main_interrupt());
    assert_eq!(
        from_slot.sys.read(reg::MONITOR),
        live.sys.read(reg::MONITOR)
    );
    assert_eq!(from_pos.sys.read(reg::MIDI_IN), live.sys.read(reg::MIDI_IN));
}

#[test]
fn validation_rejects_every_unreachable_scsp_scalar_and_cross_field_state() {
    let base = *populate_active_chip().state();
    Scsp::validate(&base, &Config).unwrap();

    let reject = |label: &str, mutate: fn(&mut ScspState)| {
        let mut bad = base;
        mutate(&mut bad);
        assert_eq!(
            Scsp::validate(&bad, &Config),
            Err(StateError::InvalidScalar),
            "{label} should be rejected"
        );
    };

    // Slot KYONEX strobe must never be stored.
    reject("slot 0 KYONEX", |s| s.slots[0].words[0] |= KYONEX);
    reject("slot 31 KYONEX", |s| s.slots[31].words[0] |= KYONEX);

    // COEF stores only bits 15..3.
    reject("coef[0] bit 0", |s| s.coef[0] |= 1);
    reject("coef[31] bit 1", |s| s.coef[31] |= 2);
    reject("coef[63] bit 2", |s| s.coef[63] |= 4);

    // Interrupt pending registers cannot hold bits above 10 or MIDI_IN;
    // write-only acknowledge strobes SCIRE/MCIRE are never stored.
    reject("SCIPD bit 11", |s| *s.common_mut(reg::SCIPD) |= 0x0800);
    reject("SCIPD bit 15", |s| *s.common_mut(reg::SCIPD) |= 0x8000);
    reject("MCIPD bit 11", |s| *s.common_mut(reg::MCIPD) |= 0x0800);
    reject("MCIPD bit 15", |s| *s.common_mut(reg::MCIPD) |= 0x8000);
    reject("SCIPD MIDI_IN", |s| {
        *s.common_mut(reg::SCIPD) |= interrupt::MIDI_IN;
    });
    reject("MCIPD MIDI_IN", |s| {
        *s.common_mut(reg::MCIPD) |= interrupt::MIDI_IN;
    });
    reject("SCIRE nonzero", |s| *s.common_mut(reg::SCIRE) = 1);
    reject("MCIRE nonzero", |s| *s.common_mut(reg::MCIRE) = 0x0040);

    // Timer reload must be 0 or 0x100..=0x1FF.
    reject("reload[0] without wait bit", |s| s.reload[0] = 0x0001);
    reject("reload[1] low byte without wait bit", |s| {
        s.reload[1] = 0x00FF;
    });
    reject("reload[2] above bit 8", |s| s.reload[2] = 0x0200);
    for valid_reload in [0_u16, 0x0100, 0x01FF] {
        let mut ok = base;
        ok.reload[0] = valid_reload;
        Scsp::validate(&ok, &Config).unwrap();
    }

    // Slot playback bounds and cross-field loop invariant.
    reject("slot stage > RELEASE", |s| s.playback[0].stage = 4);
    reject("slot level > LEVEL_MAX", |s| {
        s.playback[1].level = LEVEL_MAX + 1;
    });
    reject("slot phase >= 2^14", |s| s.playback[2].phase = 1 << 14);
    reject("slot backward without in_loop", |s| {
        s.playback[5].in_loop = false;
        s.playback[5].backward = true;
    });

    // Noise LFSR must be nonzero and fit 17 bits.
    reject("noise zero lockup", |s| s.noise = 0);
    reject("noise bit 17", |s| s.noise = 1 << 17);

    // LFO divider bounds.
    reject("lfo remaining zero", |s| s.lfo[0].remaining = 0);
    reject("lfo remaining > 1020", |s| s.lfo[31].remaining = 1021);

    // DMA reserved bits and DEXE strobe.
    reject("DMEAL bit 0", |s| *s.common_mut(reg::DMEAL) |= 1);
    reject("DMEAH bit 0", |s| *s.common_mut(reg::DMEAH) |= 1);
    reject("DGATE bit 0", |s| *s.common_mut(reg::DGATE) |= 1);
    reject("DGATE DEXE strobe", |s| *s.common_mut(reg::DGATE) |= 0x1000);
    reject("DGATE bit 15", |s| *s.common_mut(reg::DGATE) |= 0x8000);

    // MIDI port bounds and cross-field empty/interrupt check.
    reject("MIDI_IN nonzero", |s| *s.common_mut(reg::MIDI_IN) = 1);
    reject("MIDI_OUT phase 45", |s| {
        *s.common_mut(reg::MIDI_OUT) = 45 << 8;
    });
    reject("MIDI_OUT bits 50", |s| *s.common_mut(reg::MIDI_OUT) = 50);
    reject("MIDI_OUT IRQ with queued frame on SCIPD", |s| {
        *s.common_mut(reg::MIDI_OUT) = 10;
        *s.common_mut(reg::SCIPD) |= interrupt::MIDI_OUT;
    });
    reject("MIDI_OUT IRQ with queued frame on MCIPD", |s| {
        *s.common_mut(reg::MIDI_OUT) = 10;
        *s.common_mut(reg::MCIPD) |= interrupt::MIDI_OUT;
    });

    // DSP pipeline & work memory width invariants.
    reject("dsp accumulator > s26", |s| s.dsp.accumulator = 1 << 25);
    reject("dsp input > s24", |s| s.dsp.input = 0x80_0000);
    reject("dsp saved_y < -2^23", |s| s.dsp.saved_y = -0x80_0001);
    reject("dsp fraction > s13", |s| s.dsp.fraction = 4096);
    reject("dsp address < -2048", |s| s.dsp.address = -2049);
    reject("dsp read_value > s24", |s| s.dsp.read_value = 0x80_0000);
    reject("dsp ram_word with idle port", |s| {
        s.dsp.read_linear = None;
        s.dsp.write_word = None;
        s.dsp.ram_word = 1;
    });
    reject("dsp ram_word > 19 bits", |s| s.dsp.ram_word = 0x8_0000);
    reject("temp > s24", |s| s.temp[0] = 0x80_0000);
    reject("mems < -2^23", |s| s.mems[0] = -0x80_0001);
    reject("mixs > s20", |s| s.mixs[0] = 0x8_0000);
}

#[test]
fn refused_positional_decode_leaves_target_state_and_sound_ram_untouched() {
    let source = synced(populate_active_chip(), 1);
    let mut scratch = Scratch::new(ScspState::power_on());
    let mut encoded = vec![0; size_bound(&source)];
    encode(&source, Form::Positional, &mut encoded, &mut scratch).unwrap();

    // Prepare a target with completely distinct registers and sound RAM.
    let mut target_chip = Scsp::new(Config);
    assert!(target_chip.write_sound_ram(0, &[0xA5, 0x5A, 0x33, 0xCC]));
    assert!(target_chip.write_sound_ram(0x7_FFFC, &[0x11, 0x22, 0x33, 0x44]));
    target_chip.write(reg::COMMON, 7);
    target_chip.write(reg::COEF, 0x4000);
    target_chip.write(reg::TIMER_C, 0x0199);
    target_chip.run_sample_with_input([-77, 88]);
    let mut target = synced(target_chip, 2);

    let before_state = *target.sys.state();
    let before_ram = target.sys.sound_ram().to_vec();
    let before_hash = state_hash(&mut target);

    // 1. Corrupt slot 0 word 0 (immediately after the 47-byte positional header)
    //    to set the KYONEX strobe bit (0x1000).
    let scalar_start = encoded.len() - SOUND_RAM_BYTES - ScspState::WIRE_LEN;
    let mut bad_scalar = encoded.clone();
    bad_scalar[scalar_start] |= 0x10;
    assert_eq!(
        decode(&mut target, Form::Positional, &bad_scalar, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(target.sys.state(), &before_state);
    assert_eq!(target.sys.sound_ram(), before_ram.as_slice());
    assert_eq!(state_hash(&mut target), before_hash);

    // 2. Truncated buffer.
    assert_eq!(
        decode(
            &mut target,
            Form::Positional,
            &encoded[..encoded.len() - 1],
            &mut scratch
        ),
        Err(StateError::Truncated)
    );
    assert_eq!(target.sys.state(), &before_state);
    assert_eq!(target.sys.sound_ram(), before_ram.as_slice());
    assert_eq!(state_hash(&mut target), before_hash);

    // 3. Corrupted envelope magic.
    let mut bad_magic = encoded;
    bad_magic[0] ^= 0xFF;
    assert_eq!(
        decode(&mut target, Form::Positional, &bad_magic, &mut scratch),
        Err(StateError::Envelope)
    );
    assert_eq!(target.sys.state(), &before_state);
    assert_eq!(target.sys.sound_ram(), before_ram.as_slice());
    assert_eq!(state_hash(&mut target), before_hash);
}

#[test]
fn warm_reset_clears_all_chip_state_and_retains_sound_ram() {
    let mut chip = populate_active_chip();
    let expected_ram = chip.sound_ram().to_vec();
    assert_ne!(chip.state(), &ScspState::power_on());

    chip.reset();

    assert_eq!(chip.state(), &ScspState::power_on());
    Scsp::validate(chip.state(), chip.config()).unwrap();
    assert_eq!(chip.sound_interrupt(), 0);
    assert!(!chip.main_interrupt());
    assert_eq!(chip.read(reg::MIDI_IN), Some(0x0900));
    assert_eq!(chip.read(reg::SCIPD), Some(0));
    assert_eq!(chip.read(reg::MCIPD), Some(0));
    assert_eq!(chip.read(reg::DGATE), Some(0));
    assert_eq!(chip.read(reg::MONITOR), Some(0));
    assert_eq!(chip.read(reg::EXTS), Some(0));
    assert_eq!(chip.read(reg::EXTS + 2), Some(0));
    assert_eq!(chip.sound_ram(), expected_ram.as_slice());

    // Retained sound RAM is immediately playable after warm reset.
    chip.write(reg::COMMON, 15);
    chip.write(0x02, 0x2000);
    chip.write(0x06, 2);
    chip.write(0x0C, 0x0100);
    chip.write(0x16, 0xE000);
    chip.write(0x00, 0x1820);
    assert_eq!(chip.run_sample(), DacSample::Bits16([0x1234, 0x1234]));
    assert_eq!(chip.run_sample(), DacSample::Bits16([0x5678, 0x5678]));
}

#[test]
fn cold_reset_clears_chip_state_and_stamps_every_sound_ram_page() {
    let mut live = synced(populate_active_chip(), 1);
    let mut scratch = Scratch::new(ScspState::power_on());
    let mut cache = HashCache::new(&live, &mut scratch);
    let mut before_slot = Slot::new(&live, ScspState::power_on());
    save(&mut live, &mut before_slot).unwrap();
    let before_hash = hash(&mut live, &mut cache, &mut scratch).unwrap();
    let before_ram = live.sys.sound_ram().to_vec();

    live.sys.cold_reset();

    assert_eq!(live.sys.state(), &ScspState::power_on());
    assert!(live.sys.sound_ram().iter().all(|&byte| byte == 0));

    // Incremental hash through the existing cache must equal a fresh power-on
    // chip, proving MemBlock::fill stamped every cleared page.
    let reset_hash = hash(&mut live, &mut cache, &mut scratch).unwrap();
    let mut fresh = synced(Scsp::new(Config), 2);
    assert_eq!(reset_hash, state_hash(&mut fresh));
    assert_ne!(reset_hash, before_hash);

    // Restoring the pre-reset slot must bring back all modified sound RAM pages.
    load(&mut live, &mut before_slot).unwrap();
    assert_eq!(live.sys.sound_ram(), before_ram.as_slice());
    assert_eq!(
        hash(&mut live, &mut cache, &mut scratch).unwrap(),
        before_hash
    );
}
