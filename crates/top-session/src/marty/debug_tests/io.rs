// SPDX-License-Identifier: MPL-2.0
//! DBG5 through the session. Only the guest programs the board.

use alloc::vec::Vec;
use top_host_api::{
    MARTY_MAIN_RAM, MARTY_PORTS, MartyBreakpointKind, MartyFloppyMedium, MartyIoView,
    MartyProbeExt, Probe, RunOutcome, StateContext,
};
use top_time::MartyTimebase as Grid;

use super::{MartySession, boot_program, boot_with_floppy, out, run_once};

fn pics(code: &mut Vec<u8>) {
    // Edge-triggered, cascaded at IR7, manual end of interrupt.
    for (port, base, wiring) in [(0, 0x40, 0x80), (0x10, 0x48, 7)] {
        out(code, port, 0x11);
        for value in [base, wiring, 1, 0] {
            out(code, port + 2, value);
        }
    }
}

fn read_into_ram(code: &mut Vec<u8>, port: u16, index: u8) {
    let [low, high] = port.to_le_bytes();
    // MOV DX, port / IN AL, DX / MOV [0100h + index], AL
    code.extend([0xba, low, high, 0xec, 0xa2, index, 1]);
}

fn reads<const N: usize>(session: &MartySession) -> [u8; N] {
    let mut bytes = [0; N];
    session.peek(MARTY_MAIN_RAM, 0x100, &mut bytes).unwrap();
    bytes
}

fn at_write(session: &mut MartySession, port: u16) -> MartyIoView {
    let id = session
        .marty_add_port_watch(port, MartyBreakpointKind::Write)
        .unwrap();
    let RunOutcome::Stopped(stop) = run_once(session) else {
        panic!("missing OUT to {port:04x}");
    };
    let view = session.marty_io().unwrap();
    assert_eq!(view.board_tick, stop.stops[0].at.edge);
    assert_eq!(session.cut().edge, view.board_tick + 1);
    session.marty_remove_breakpoint(id).unwrap();
    view
}

#[test]
fn marty_dbg5_power_on_has_empty_buffers_and_quiet_lines() {
    let mut session = boot_program(&[]);
    let before = session.state_hash().unwrap();
    let probe: &dyn Probe = &session;
    let io = probe.marty_ext().unwrap().marty_io().unwrap();
    assert_eq!(io.board_tick, 0);
    assert_eq!((io.cd.status, io.cd.enables, io.cd.place), (1, 0, 150));
    assert!(io.cd.answers.is_empty() && io.cd.parameters.is_empty());
    assert_eq!(io.cd.pending_command, None);
    assert_eq!(io.cd.next_event, None);
    assert!(io.cd.sector.is_none() && io.cd.audio.is_none());
    assert_eq!(io.cd.subcode, [0; 2]);
    let floppy = io.floppy.unwrap();
    assert_eq!(floppy.drive.medium, MartyFloppyMedium::Empty);
    assert_eq!(floppy.drive.rpm, None);
    assert!(!floppy.drive.selected && !floppy.drq && !floppy.intrq);
    assert_eq!((io.timers.free_run, io.timers.control), (0, 2));
    assert_eq!(io.timers.interval_status, 0x80);
    assert_eq!(io.timers.interval, None);
    for counter in io.timers.channels {
        assert_eq!(
            (counter.control, counter.count, counter.next_byte),
            (0, 0, 0xff)
        );
        assert!(counter.output);
    }
    assert_eq!((io.dma.mask, io.dma.selection, io.dma.status), (15, 1, 0));
    assert_eq!((io.dma.next_channel, io.dma.next_unit), (None, None));
    for pic in [io.master, io.slave] {
        assert!(!pic.initialized);
        assert_eq!((pic.levels, pic.irr, pic.isr), (0, 0, 0));
        assert_eq!((pic.request, pic.poll, pic.acknowledge), (None, None, None));
    }
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn marty_dbg5_cd_command_and_cascade_poll_resume_once_from_an_open_step() {
    let mut code = Vec::new();
    pics(&mut code);
    out(&mut code, 0x04c0, 2);
    for byte in 1..=7 {
        out(&mut code, 0x04c4, byte);
    }
    out(&mut code, 0x04c2, 0xe0); // Drive state with answer and interrupt.
    out(&mut code, 0x04c4, 8);
    // IN AL, DX / TEST AL, 2 / JZ back to IN until an answer arrives.
    code.extend([0xba, 0xc0, 4, 0xec, 0xa8, 2, 0x74, 0xfb]);
    out(&mut code, 0, 0x0c);
    out(&mut code, 0x10, 0x0c);
    out(&mut code, 0x28, 1);
    for (i, port) in (0..).zip([0, 0x10, 0x04c2]) {
        read_into_ram(&mut code, port, i);
    }
    out(&mut code, 0x28, 0);
    for i in 3..6 {
        read_into_ram(&mut code, 0x04c2, i);
    }
    out(&mut code, 0x04c0, 0x82);
    let mut session = boot_program(&code);
    let pending = at_write(&mut session, 0x04c2).cd;
    assert_eq!(pending.pending_command, Some(0xe0));
    assert_eq!(pending.parameters, [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(pending.answer_at, None);
    let busy = at_write(&mut session, 0x04c4);
    assert_eq!(busy.cd.pending_command, None);
    assert!(busy.cd.parameters.is_empty());
    assert_eq!((busy.cd.active_command, busy.cd.status), (0xe0, 0));
    assert_eq!(busy.cd.active_parameters, [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(
        busy.cd.answer_at,
        Some(busy.board_tick + 1500 * Grid::MICROSECOND)
    );
    assert_eq!(busy.cd.next_event, busy.cd.answer_at);

    let waiting = at_write(&mut session, 0x28);
    assert!(waiting.nmi_masked && waiting.cd.irq);
    assert_eq!((waiting.cd.status, waiting.cd.enables), (0x83, 2));
    assert_eq!(waiting.cd.answers, [0, 9, 0, 0]);
    assert_eq!(
        (waiting.master.vector_base, waiting.slave.vector_base),
        (0x40, 0x48)
    );
    assert_eq!(
        (waiting.master.request, waiting.slave.request),
        (Some(7), Some(1))
    );
    assert_eq!(
        (waiting.master.poll, waiting.slave.poll),
        (Some(0xbf), Some(0xb9))
    );
    assert_eq!((waiting.master.irr, waiting.slave.irr), (0x80, 2));
    let saved = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(session.marty_io().unwrap(), waiting);
    let after = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(saved.len(), after.len());
    assert_eq!(saved.iter().zip(&after).position(|(a, b)| a != b), None);
    let partial = at_write(&mut session, 0x28);
    assert_eq!(partial.cd.answers, [9, 0, 0]);
    assert_eq!((partial.master.poll, partial.slave.poll), (None, None));
    assert_eq!((partial.master.isr, partial.slave.isr), (0x80, 2));
    assert_eq!((partial.slave.levels, partial.slave.irr), (2, 0));
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert_eq!(reads(&session), [0xbf, 0xb9, 0, 9, 0, 0]);
    let done = session.marty_io().unwrap();
    assert!(!done.cd.irq && done.cd.answers.is_empty());
    assert_eq!(done.cd.status, 1);
    let hash = session.state_hash().unwrap();
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(session.marty_io().unwrap(), waiting);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert_eq!(session.marty_io().unwrap(), done);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn marty_dbg5_floppy_step_moves_the_head_independently_of_the_track_register() {
    let mut code = Vec::new();
    out(&mut code, 0x020e, 1);
    out(&mut code, 0x020c, 4);
    out(&mut code, 0x0208, 0x16); // Motor, side 1, MFM, IRQ gated off.
    out(&mut code, 0x0202, 9);
    out(&mut code, 0x0204, 5);
    out(&mut code, 0x0206, 0xa7);
    out(&mut code, 0x0200, 0x48); // Step in with head load, without track update.
    out(&mut code, 0x0200, 0x60); // Ignored while busy.
    let mut session = boot_with_floppy(&code, Some(7));
    let start = at_write(&mut session, 0x0200);
    let f = start.floppy.unwrap();
    assert_eq!((f.command, f.track, f.sector, f.data), (0x48, 9, 5, 0xa7));
    assert_eq!(f.status & 1, 1);
    assert!(!f.intrq && !f.drq);
    assert!(f.next_event.is_some_and(|at| at > start.board_tick));
    assert_eq!(f.drive.medium, MartyFloppyMedium::HighDensity);
    assert!(f.drive.selected && f.drive.protected);
    assert_eq!(
        (f.drive.control, f.drive.select, f.drive.exchange),
        (0x16, 4, 1)
    );
    assert_eq!((f.drive.cylinder, f.drive.side, f.drive.status), (0, 1, 1));
    assert_eq!(f.drive.rpm, Some(360));
    assert_eq!(
        f.drive.head_at,
        Some(start.board_tick + 55_000 * Grid::MICROSECOND)
    );
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let later = session.marty_io().unwrap();
    let stopped = later.floppy.unwrap();
    assert_eq!((stopped.command, stopped.status & 1), (0x48, 0));
    assert_eq!((stopped.drive.cylinder, stopped.track), (1, 9));
    assert_eq!(stopped.drive.status, 0); // Stepped but still spinning up.
    assert!(stopped.intrq && !stopped.irq);
    assert_eq!(later.master.levels & 0x40, 0);
}

#[test]
fn marty_dbg5_floppy_irq_survives_masking_and_peeks_until_the_guest_reads_status() {
    let mut code = Vec::new();
    pics(&mut code);
    out(&mut code, 2, 0x40);
    out(&mut code, 0x020c, 1);
    out(&mut code, 0x0200, 0x80); // Read sector with no disk.
    out(&mut code, 0x0208, 1);
    read_into_ram(&mut code, 0x0200, 0);
    let mut session = boot_program(&code);
    let masked = at_write(&mut session, 0x0200);
    let floppy = masked.floppy.unwrap();
    assert!(floppy.intrq && !floppy.irq);
    let enabled = at_write(&mut session, 0x0208);
    let floppy = enabled.floppy.unwrap();
    assert!(floppy.intrq && floppy.irq);
    assert_eq!(enabled.master.imr, 0x40);
    assert_eq!((enabled.master.levels, enabled.master.irr), (0x40, 0x40));
    assert_eq!(enabled.master.request, None);
    let mut byte = [0];
    session.peek(MARTY_PORTS, 0x0200, &mut byte).unwrap();
    assert_eq!(byte, [0x80]);
    assert_eq!(session.marty_io().unwrap(), enabled);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert_eq!(reads(&session), byte);
    let after = session.marty_io().unwrap();
    let floppy = after.floppy.unwrap();
    assert!(!floppy.intrq && !floppy.irq);
    assert_eq!(after.master.levels, 0);
}

#[test]
fn marty_dbg5_timer_latch_and_word_sequences_are_independent_of_live_counts() {
    let mut code = Vec::new();
    out(&mut code, 0x46, 0x3c); // Counter 0, mode 2 alias, low then high.
    out(&mut code, 0x40, 0x21);
    out(&mut code, 0x40, 0x43);
    out(&mut code, 0x56, 0x71); // Counter 4, mode 0, packed decimal.
    out(&mut code, 0x52, 0);
    out(&mut code, 0x52, 0);
    for _ in 0..16 {
        code.extend([0xe6, 0x6c]); // OUT to the one-microsecond wait port.
    }
    out(&mut code, 0x46, 0); // Latch counter 0.
    read_into_ram(&mut code, 0x40, 0);
    out(&mut code, 0x40, 0xab);
    read_into_ram(&mut code, 0xff98, 1); // Buzzer switch.
    out(&mut code, 0x60, 4);
    read_into_ram(&mut code, 0x40, 2);
    out(&mut code, 0x40, 0x56);
    out(&mut code, 0xff98, 0);
    let mut session = boot_program(&code);
    let io = at_write(&mut session, 0x60);
    let t = io.timers;
    assert_eq!(u64::from(t.free_run), io.board_tick / Grid::MICROSECOND);
    assert_eq!(t.control, 0x12);
    assert!(t.buzzer_switch);
    let first = t.channels[0];
    assert_eq!(first.control, 0x34);
    assert_eq!((first.reload, first.active_reload), (0x4321, 0x4321));
    let latch = first.latch.unwrap();
    assert!(first.count < u32::from(latch));
    assert!(first.read_high && first.output);
    assert_eq!(first.low_byte, Some(0xab));
    assert_eq!(first.next_byte, latch.to_le_bytes()[1]);
    let serial = t.channels[4];
    assert_eq!((serial.control, serial.reload), (0x31, 10_000));
    assert!(serial.count > 0 && serial.count < 10_000);
    assert_eq!(session.marty_io().unwrap(), io);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let [low, _, high] = reads(&session);
    assert_eq!(u16::from_le_bytes([low, high]), latch);
    let after = session.marty_io().unwrap().timers;
    let first = after.channels[0];
    assert_eq!((first.latch, first.low_byte), (None, None));
    assert!(!first.read_high && !after.buzzer_switch);
    assert_eq!((first.reload, first.active_reload), (0x56ab, 0x4321));
}

#[test]
fn marty_dbg5_interval_overrun_and_irq_zero_clear_only_on_the_guest_read() {
    let mut code = Vec::new();
    pics(&mut code);
    out(&mut code, 0x68, 0); // Zero period means 65536 microseconds.
    out(&mut code, 0x6a, 8);
    out(&mut code, 0x68, 0x80);
    out(&mut code, 0x68, 0);
    for _ in 0..32 {
        code.extend([0xe6, 0x6c]);
    }
    // Let the next interval run long enough to inspect the cleared request.
    out(&mut code, 0x6a, 0);
    for _ in 0..8 {
        code.extend([0xe6, 0x6c]);
    }
    out(&mut code, 0x28, 1);
    read_into_ram(&mut code, 0x68, 0);
    out(&mut code, 0x28, 0);
    out(&mut code, 0x68, 0x80);
    let mut session = boot_program(&code);
    let first = at_write(&mut session, 0x68);
    let changed = at_write(&mut session, 0x6a);
    assert_eq!(changed.timers.period, 8);
    assert_eq!(
        changed.timers.interval,
        Some((
            first.board_tick,
            first.board_tick + 65_536 * Grid::MICROSECOND
        ))
    );
    let pending = at_write(&mut session, 0x28);
    let (start, end) = pending.timers.interval.unwrap();
    assert_eq!(end - start, 65_536 * Grid::MICROSECOND);
    assert!((start..end).contains(&pending.board_tick));
    assert_eq!(pending.timers.interval_status, 0x60);
    assert_eq!(pending.master.request, Some(0));
    assert_eq!(session.marty_io().unwrap(), pending);
    let cleared = at_write(&mut session, 0x28);
    assert_eq!(reads(&session), [0x60]);
    assert_eq!(cleared.master.request, None);
    assert_eq!(cleared.timers.interval_status, 0);
    assert_eq!(cleared.timers.interval, pending.timers.interval);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let disabled = session.marty_io().unwrap();
    assert_eq!(disabled.timers.interval, None);
    assert_eq!(disabled.timers.interval_status, 0x80);
    assert_eq!(disabled.master.request, None);
}

#[test]
fn marty_dbg5_dma_preserves_the_base_window_and_terminal_count_during_inspection() {
    let mut code = Vec::new();
    out(&mut code, 0xa0, 2); // 16-bit bus.
    // Channel 1 uses the sprite mirror at 8108_0000h. All four words start odd.
    let addresses = [0x8000_1231_u32, 0x8108_1231, 0xc220_1231, 0xc030_1231];
    for (n, address) in (0..).zip(addresses) {
        out(&mut code, 0xa1, n);
        for (port, byte) in (0xa4..).zip(address.to_le_bytes()) {
            out(&mut code, port, byte);
        }
        out(&mut code, 0xaa, 1); // Word verify, count zero.
    }
    out(&mut code, 0xa1, 6); // Channel 2, base bank only.
    out(&mut code, 0xa2, 0xbc);
    out(&mut code, 0xa3, 0x9a);
    out(&mut code, 0xa4, 0x78);
    out(&mut code, 0xae, 4); // Software request bypasses the mask.
    out(&mut code, 0x28, 0);
    for (i, port) in (0..).zip([0xa1, 0xa2, 0xa4, 0xa7, 0xab, 0xab]) {
        read_into_ram(&mut code, port, i);
    }
    let mut session = boot_program(&code);
    let armed = at_write(&mut session, 0xae);
    let dma = armed.dma;
    assert!(dma.word_bus);
    assert_eq!(
        (dma.mask, dma.selection, dma.software_requests),
        (15, 0x14, 4)
    );
    assert_eq!(dma.next_channel, Some(2));
    assert!(dma.next_unit.is_some_and(|at| at > armed.board_tick));
    assert_eq!(
        dma.channels.map(|c| c.bus_address),
        [0xa0_1230, 0xc0_1230, 0xf8_1230, 0xd0_1230]
    );
    let selected = dma.channels[2];
    assert_eq!((selected.mode, selected.high), (1, 0xc2));
    assert_eq!(
        (selected.base_address, selected.current_address),
        (0x20_1278, 0x20_1231)
    );
    assert_eq!((selected.base_count, selected.current_count), (0x9abc, 0));
    let done = at_write(&mut session, 0x28).dma;
    assert_eq!(done.channels[2].current_address, 0x20_1232);
    assert_eq!(done.channels[2].current_count, 0xffff);
    assert_eq!((done.status, done.software_requests), (4, 0));
    assert_eq!((done.next_channel, done.next_unit), (None, None));
    assert_eq!(session.marty_io().unwrap().dma, done);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert_eq!(reads(&session), [0x14, 0xbc, 0x78, 0xc2, 4, 0]);
    assert_eq!(session.marty_io().unwrap().dma.status, 0);
}
