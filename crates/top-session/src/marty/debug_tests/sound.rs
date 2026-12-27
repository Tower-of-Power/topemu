// SPDX-License-Identifier: MPL-2.0
//! DBG4 through the family probe. Only the guest programs the sound devices.

use alloc::vec::Vec;
use top_host_api::{
    DebugError, MARTY_BUS, MARTY_MAIN_RAM, MARTY_PORTS, MARTY_WAVE_RAM, MartyBreakpointKind,
    MartyProbeExt, MartyVolumeView, Probe, RunOutcome, StateContext,
};
use top_time::MartyTimebase as Grid;

use super::{boot_program, out, run_once, tables};

fn wait(code: &mut Vec<u8>, micros: usize) {
    // Each OUT to the wait port takes at least one microsecond.
    for _ in 0..micros {
        code.extend([0xe6, 0x6c]);
    }
}

fn fm(code: &mut Vec<u8>, address: u16, value: u8) {
    let port = if address < 0x100 { 0x04d8 } else { 0x04dc };
    out(code, port, address.to_le_bytes()[0]);
    wait(code, 2);
    out(code, port + 2, value);
    wait(code, 32);
}

fn wave_segment(code: &mut Vec<u8>) {
    // A writable 4 KiB segment at F80000h, above the real-mode address range.
    tables::load_table(code, 0x1000, 15, 0x16);
    tables::entry(code, 0x1008, 0x0fff, 0x92f8);
    tables::protected(code, 0);
    code.extend([0xb8, 8, 0, 0x8e, 0xc0]); // MOV AX, 8 / MOV ES, AX
}

fn store_wave(code: &mut Vec<u8>, offset: u16, value: u8) {
    let [low, high] = offset.to_le_bytes();
    code.extend([0x26, 0xc6, 0x06, low, high, value]); // MOV BYTE PTR ES:[disp16], imm8
}

#[test]
fn marty_dbg4_power_on_exposes_silent_chips_and_the_whole_wave_space() {
    let session = boot_program(&[]);
    let probe: &dyn Probe = &session;
    let sound = probe.marty_ext().unwrap().marty_sound().unwrap();
    assert_eq!(sound.board_tick, 0);
    assert_eq!((sound.fm_status, sound.fm_latched_status), (0, 0));
    assert_eq!(sound.fm.next_slot, 0);
    assert!(!sound.fm.busy && !sound.fm.irq);
    for channel in sound.fm.channels {
        assert_eq!(channel.pan, [true, true]);
        for op in channel.operators {
            assert!(!op.key && !op.manual_key);
            assert_eq!(op.envelope_level, 1023);
        }
    }
    assert!(!sound.pcm.running);
    assert_eq!((sound.pcm.selected_channel, sound.pcm.wave_bank), (0, 0));
    assert_eq!(
        (sound.pcm.interrupt_mask, sound.pcm.interrupt_flags),
        (0, 0)
    );
    for channel in sound.pcm.channels {
        assert!(!channel.enabled);
        assert_eq!((channel.cursor, channel.wave_byte), (0, 0xff));
    }
    assert_eq!(sound.irq_cause, 0);
    assert_eq!((sound.source_gates, sound.output_control), (0, 0));
    assert_eq!(sound.converter_sample, None);
    assert_eq!(
        sound.volumes,
        [MartyVolumeView {
            selected_channel: 0,
            codes: [63; 4],
            switches: [4; 4],
            gains: [32768; 4],
        }; 2]
    );
    assert_eq!(probe.memory_len(MARTY_WAVE_RAM), Some(65536));
    let mut wave = alloc::vec![0; 65536];
    probe.peek(MARTY_WAVE_RAM, 0, &mut wave).unwrap();
    assert!(wave.iter().all(|&b| b == 0xff));
    for address in [0xffff, 0x1_0000, u64::MAX] {
        let mut bytes = [0x55; 2];
        assert_eq!(
            probe.peek(MARTY_WAVE_RAM, address, &mut bytes),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(bytes, [0x55; 2]);
    }
}

#[test]
fn marty_dbg4_fm_writes_commit_on_chip_slots_across_both_banks() {
    // Busy follows the data strobe and lasts about 24 µs (single-source FMT).
    let mut code = Vec::new();
    out(&mut code, 0x04d8, 0x22);
    wait(&mut code, 2);
    out(&mut code, 0x04da, 0xfd);
    wait(&mut code, 3);
    out(&mut code, 0x04d5, 2);
    wait(&mut code, 32);
    for (address, value) in [
        (0x40, 0x91),
        (0x44, 0x33),
        (0x48, 0x22),
        (0x4c, 0x44),
        (0x28, 0x50),
        (0x2a, 0x10),
        (0x2b, 0x80),
        (0x1a6, 0x2b),
        (0x1a2, 0x42),
        (0x1b2, 0x2e),
        (0x1b6, 0xa3),
    ] {
        fm(&mut code, address, value);
    }
    let mut session = boot_program(&code);
    let id = session
        .marty_add_port_watch(0x04da, MartyBreakpointKind::Write)
        .unwrap();
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected FM data watchpoint");
    };
    let first = session.marty_sound().unwrap();
    assert_eq!(first.board_tick, stop.stops[0].at.edge);
    assert_eq!((first.fm_address, first.fm_lfo), (0x22, 0));
    assert!(!first.fm.busy);
    session.marty_remove_breakpoint(id).unwrap();
    session
        .marty_add_port_watch(0x04d5, MartyBreakpointKind::Write)
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    let busy = session.marty_sound().unwrap();
    assert!(busy.fm.busy);
    assert_eq!((busy.fm_status, busy.fm_latched_status), (0x80, 0));
    assert_eq!(busy.fm_lfo, 13);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let sound = session.marty_sound().unwrap();
    assert_eq!(sound.board_tick, Grid::FIELD - 1);
    assert!(!sound.fm.busy);
    assert_eq!((sound.fm_address, sound.fm_lfo), (0x1b6, 13));
    let operators = sound.fm.channels[0].operators;
    assert_eq!(
        operators.map(|op| op.registers[1]),
        [0x11, 0x22, 0x33, 0x44]
    );
    assert_eq!(
        operators.map(|op| op.manual_key),
        [true, false, true, false]
    );
    assert_eq!(operators.map(|op| op.key), [true, false, true, false]);
    let sixth = sound.fm.channels[5];
    assert_eq!((sixth.pitch.block, sixth.pitch.f_number), (5, 0x342));
    assert_eq!((sixth.algorithm, sixth.feedback), (6, 5));
    assert_eq!(sixth.pan, [true, false]);
    assert_eq!((sixth.am_sensitivity, sixth.pm_sensitivity), (2, 3));
    assert!(sound.fm.dac.enabled);
    assert_eq!(sound.fm.dac.sample, -224);
}

#[test]
fn marty_dbg4_pcm_keeps_channel_enables_and_selectors_across_a_global_stop() {
    // Immediate rewind on stop and FFh register readback are single-source.
    let mut code = Vec::new();
    for n in 0..8 {
        out(&mut code, 0x04f7, 0x40 | n);
        let values = [0x90 + n, 0xf0 | n, n, 8, n, 0x81, 0xf0 + n];
        for (port, value) in (0x04f0..).zip(values) {
            out(&mut code, port, value);
        }
    }
    out(&mut code, 0x04ea, 0x24);
    out(&mut code, 0x04f8, 0x5a);
    out(&mut code, 0x04f7, 0x8e);
    wait(&mut code, 100);
    out(&mut code, 0x04d5, 0);
    out(&mut code, 0x04f7, 0x43);
    let mut session = boot_program(&code);
    session
        .marty_add_port_watch(0x04d5, MartyBreakpointKind::Write)
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    let running = session.marty_sound().unwrap().pcm;
    assert!(running.running);
    assert_eq!((running.selected_channel, running.wave_bank), (7, 14));
    assert_eq!((running.interrupt_mask, running.interrupt_flags), (0x24, 0));
    let mut readback = [0; 9];
    session.peek(MARTY_PORTS, 0x04f0, &mut readback).unwrap();
    assert_eq!(readback, [0xff; 9]);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let stopped = session.marty_sound().unwrap().pcm;
    assert!(!stopped.running);
    assert_eq!((stopped.selected_channel, stopped.wave_bank), (3, 14));
    for (n, voice) in (0_u8..).zip(running.channels) {
        let enabled = 0x5a & (1 << n) == 0;
        assert_eq!(voice.enabled, enabled);
        assert_eq!(voice.envelope, 0x90 + n);
        assert_eq!(voice.pan, [n, 15]);
        assert_eq!(voice.step, 0x800 + u16::from(n));
        assert_eq!(voice.loop_address, 0x8100 + u16::from(n));
        assert_eq!(voice.start_page, 0xf0 + n);
        let start = u32::from(voice.start_page) << 19;
        let held = stopped.channels[usize::from(n)];
        assert_eq!(held.enabled, enabled);
        assert_eq!(held.cursor, start);
        // A marker at the loop address keeps each enabled voice there.
        let at = if enabled {
            u32::from(voice.loop_address) << 11
        } else {
            start
        };
        assert_eq!((voice.cursor, voice.wave_byte), (at, 0xff));
    }
}

#[test]
fn marty_dbg4_wave_bytes_span_banks_even_when_the_cpu_window_is_hidden() {
    // Reads while the chip runs are single-source (Geartowns).
    let mut code = Vec::new();
    wave_segment(&mut code);
    store_wave(&mut code, 0, 0x11);
    store_wave(&mut code, 0xfff, 0x22);
    out(&mut code, 0x04f7, 1);
    store_wave(&mut code, 0, 0x33);
    out(&mut code, 0x04f7, 15);
    store_wave(&mut code, 0xfff, 0x44);
    out(&mut code, 0x04f8, 0xff);
    out(&mut code, 0x04f7, 0xc7);
    store_wave(&mut code, 0xffe, 0x55);
    let mut session = boot_program(&code);
    session
        .marty_add_port_watch(0x04f8, MartyBreakpointKind::Write)
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    let mut bytes = [0; 2];
    session.peek(MARTY_BUS, 0xf8_0ffe, &mut bytes).unwrap();
    assert_eq!(bytes, [0xff, 0x44]);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let before = session.state_hash().unwrap();
    let pcm = session.marty_sound().unwrap().pcm;
    assert!(pcm.running);
    assert_eq!((pcm.wave_bank, pcm.selected_channel), (15, 7));
    assert_eq!(pcm.channels[0].wave_byte, 0x11);
    session.peek(MARTY_BUS, 0xf8_0ffe, &mut bytes).unwrap();
    assert_eq!(bytes, [0xff; 2]);
    session.peek(MARTY_WAVE_RAM, 0xfff, &mut bytes).unwrap();
    assert_eq!(bytes, [0x22, 0x33]);
    session.peek(MARTY_WAVE_RAM, 0xfffe, &mut bytes).unwrap();
    assert_eq!(bytes, [0x55, 0x44]);
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn marty_dbg4_fractional_playback_resumes_at_the_saved_cursor() {
    let mut code = Vec::new();
    wave_segment(&mut code);
    store_wave(&mut code, 0, 0xfe);
    out(&mut code, 0x04f0, 0xff);
    out(&mut code, 0x04f1, 0x0f);
    out(&mut code, 0x04f2, 1); // 1/2048 byte per sample
    out(&mut code, 0x04f8, 0xfe);
    out(&mut code, 0x04f7, 0xc0);
    let mut session = boot_program(&code);
    session
        .marty_add_port_watch(0x04f7, MartyBreakpointKind::Write)
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    let start = session.marty_sound().unwrap();
    assert_eq!(start.pcm.channels[0].cursor, 0);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let first = session.marty_sound().unwrap();
    let frames = first.board_tick / Grid::PCM_SAMPLE - start.board_tick / Grid::PCM_SAMPLE;
    assert!(frames > 0 && frames < 2048);
    assert_eq!(u64::from(first.pcm.channels[0].cursor), frames);
    assert_eq!(first.pcm.channels[0].wave_byte, 0xfe);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let second = session.marty_sound().unwrap();
    assert!(second.pcm.channels[0].cursor > first.pcm.channels[0].cursor);
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(session.marty_sound().unwrap(), first);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert_eq!(session.marty_sound().unwrap(), second);
}

#[test]
fn marty_dbg4_inspection_preserves_both_irq_sources_and_the_guest_status_reads() {
    // FM port latching and PCM mask readback are single-source (FMT).
    let mut code = Vec::new();
    fm(&mut code, 0x24, 0xff);
    fm(&mut code, 0x25, 3);
    fm(&mut code, 0x27, 5); // Timer A overflows every sample.
    // Repeated loop marker at FFFFh leaves block 15, setting flag 7.
    out(&mut code, 0x04f4, 0xff);
    out(&mut code, 0x04f5, 0xff);
    out(&mut code, 0x04ea, 0x80);
    out(&mut code, 0x04f8, 0xfe);
    out(&mut code, 0x04f7, 0xc0);
    wait(&mut code, 150);
    out(&mut code, 0x04ea, 0); // Keep the flag, prevent it from rising again.
    out(&mut code, 0x04ec, 0);
    let ports = [0xda, 0xd8, 0xde, 0xe9, 0xeb, 0xeb, 0xe9, 0xe7];
    for (offset, low) in (0..).zip(ports) {
        // MOV DX, port / IN AL, DX / MOV [0100h + offset], AL
        code.extend([0xba, low, 4, 0xec, 0xa2, offset, 1]);
    }
    let mut session = boot_program(&code);
    session
        .marty_add_port_watch(0x04ec, MartyBreakpointKind::Write)
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    let saved = session.save_bytes(StateContext::File).unwrap();
    let ext = session.marty_ext().unwrap();
    let sound = ext.marty_sound().unwrap();
    assert_eq!(sound.irq_cause, 9);
    assert!(sound.fm.irq && sound.fm.timer_a.running && sound.fm.timer_a.overflow);
    assert_eq!(sound.fm.timer_a.preload, 1023);
    assert_eq!((sound.fm_status, sound.fm_latched_status), (1, 0));
    assert_eq!(sound.pcm.channels[0].cursor, 0xffff << 11);
    assert_eq!(
        (sound.pcm.interrupt_mask, sound.pcm.interrupt_flags),
        (0, 0x80)
    );
    assert_eq!(sound.converter_sample, Some(0x80));
    assert_eq!(ext.marty_sound().unwrap(), sound);
    let after = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(saved.len(), after.len());
    assert_eq!(saved.iter().zip(&after).position(|(a, b)| a != b), None);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let mut reads = [0; 8];
    session.peek(MARTY_MAIN_RAM, 0x100, &mut reads).unwrap();
    assert_eq!(reads, [0, 1, 1, 9, 0x80, 0, 1, 0x80]);
    let later = session.marty_sound().unwrap();
    assert_eq!((later.irq_cause, later.pcm.interrupt_flags), (1, 0));
    assert_eq!(later.fm_latched_status, 1);
}

#[test]
fn marty_dbg4_volume_gains_include_unselected_channels_and_switch_priority() {
    // Unused bits in the port readback are single-source (FMT).
    let mut code = Vec::new();
    out(&mut code, 0x04d5, 0xfe);
    out(&mut code, 0x04ec, 0xc1);
    out(&mut code, 0x04e1, 0x06);
    out(&mut code, 0x04e0, 0xc0);
    for (control, data) in [(0x04, 51), (0x01, 63), (0x1e, 12), (0x0f, 1)] {
        out(&mut code, 0x04e3, control);
        out(&mut code, 0x04e2, data);
    }
    let mut session = boot_program(&code);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let sound = session.marty_sound().unwrap();
    assert_eq!((sound.source_gates, sound.output_control), (2, 0xc1));
    let [line, cd] = sound.volumes;
    assert_eq!(line.selected_channel, 2);
    assert_eq!(line.codes, [63, 63, 0, 63]);
    assert_eq!(line.gains, [32768, 32768, 872, 32768]);
    assert_eq!(cd.selected_channel, 3);
    assert_eq!(cd.codes, [51, 63, 12, 1]);
    assert_eq!(cd.switches, [4, 0, 0x1c, 0x0c]);
    assert_eq!(cd.gains, [16423, 0, 823, 32768]);
    let mut ports = [0; 4];
    session.peek(MARTY_PORTS, 0x04e0, &mut ports).unwrap();
    assert_eq!(ports, [0xc0, 0xe6, 0xc1, 0xef]);
}
