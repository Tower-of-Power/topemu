// SPDX-License-Identifier: MPL-2.0
//! DBG3 through the family probe. Only the guest programs the video devices.

use alloc::vec::Vec;
use top_host_api::{
    DebugError, MARTY_MAIN_RAM, MARTY_PORTS, MartyBreakpointKind, MartyFieldTiming,
    MartyPixelFormat, MartyProbeExt, MartyWindow, Probe, RunOutcome, StateContext,
};
use top_time::MartyTimebase as Grid;

use super::{boot_program, run_once};

fn out(code: &mut Vec<u8>, port: u16, value: u8) {
    let [low, high] = port.to_le_bytes();
    code.extend([0xba, low, high, 0xb0, value, 0xee]); // MOV DX, port / MOV AL, value / OUT DX, AL
}

fn register(code: &mut Vec<u8>, port: u16, index: u8, value: u8) {
    out(code, port, index);
    out(code, port + 2, value);
}

fn crtc(code: &mut Vec<u8>, index: u8, value: u16) {
    let [low, high] = value.to_le_bytes();
    register(code, 0x0440, index, low);
    out(code, 0x0443, high);
}

#[test]
fn marty_dbg3_sync_runs_without_the_crtc_and_the_single_layer_is_opaque() {
    // Fixed syncs are single-source (FMT), output modes single-source (Geartowns).
    let mut code = Vec::new();
    register(&mut code, 0x0448, 0, 0x0a);
    register(&mut code, 0x0448, 1, 1);
    out(&mut code, 0xfda0, 0xff);
    let mut session = boot_program(&code);
    let probe: &dyn Probe = &session;
    let reset = probe.marty_ext().unwrap().marty_video().unwrap();
    assert_eq!(reset.board_tick, 0);
    assert_eq!((reset.field, reset.field_clock), (0, 0));
    assert_eq!((reset.sync_status, reset.fr_status), (1, 6));
    assert_eq!((reset.timing, reset.position), (None, None));
    assert_eq!(reset.crtc, [0; 32]);
    assert_eq!(reset.write_mask, [0xff; 4]);
    assert_eq!(reset.plane_mask, 15);
    assert_eq!(reset.sprites.transfer, None);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let video = session.marty_video().unwrap();
    assert_eq!(video.board_tick, Grid::FIELD - 1);
    assert_eq!((video.field, video.field_clock), (0, 409_499));
    assert_eq!((video.sync_status, video.fr_status), (2, 0));
    assert!(!video.started);
    assert_eq!(video.position, None);
    assert_eq!(video.front_layer, None);
    assert_eq!(video.layers[0].format, Some(MartyPixelFormat::Indexed8));
    assert!(video.layers[0].enabled);
    assert_eq!(video.layers[0].window, None);
    assert_eq!(video.layers[1].format, None);
    assert!(!video.layers[1].enabled);
}

#[test]
fn marty_dbg3_high_rate_counters_start_late_and_continue_after_blanking() {
    // At 31 kHz the counters start 22 TV lines into the field. Clearing
    // CR0.START blanks output while timing continues (single-source Geartowns).
    let mut code = Vec::new();
    crtc(&mut code, 4, 799);
    crtc(&mut code, 8, 1049);
    crtc(&mut code, 0x1d, 2);
    crtc(&mut code, 0x1c, 0x8000);
    out(&mut code, 0x0448, 0);
    crtc(&mut code, 0x1c, 0);
    let mut session = boot_program(&code);
    session
        .marty_add_port_watch(0x0448, MartyBreakpointKind::Write)
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    let early = session.marty_video().unwrap();
    assert!(early.board_tick < 22 * Grid::LINE);
    assert!(early.started && early.interlaced);
    assert_eq!(early.timing.unwrap().clocks_per_line, 800);
    assert_eq!(early.position, None);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let blank = session.marty_video().unwrap();
    assert!(!blank.started);
    assert_eq!(blank.timing, early.timing);
    assert!(blank.position.is_some());
}

#[test]
fn marty_dbg3_programmed_and_latched_layer_state_follow_different_boundaries() {
    // Timing, origin latches and window clipping are single-source (Geartowns).
    let mut code = Vec::new();
    for (index, value) in [
        (0, 16),
        (4, 1558),
        (8, 524),
        (9, 8),
        (10, 1600),
        (14, 525),
        (0x11, 0x1234),
        (0x12, 24),
        (0x13, 9),
        (0x14, 40),
        (0x15, 0x5678),
        (0x16, 20),
        (0x17, 7),
        (0x18, 80),
        (0x1b, 0xf032),
        (0x1d, 1),
        (0x1e, 0xffab),
        (0x1c, 0x8010),
        // The layer opened at half line zero. These writes wait for the next field.
        (4, 1599),
        (0x11, 0xbeef),
        (0x12, 32),
    ] {
        crtc(&mut code, index, value);
    }
    out(&mut code, 0x0440, 0x1e);
    register(&mut code, 0x0448, 0, 0x1d);
    register(&mut code, 0x0448, 1, 1);
    out(&mut code, 0xfda0, 4);
    out(&mut code, 0xff82, 0x35);
    register(&mut code, 0x0458, 0, 0x12);
    register(&mut code, 0x0458, 3, 0x34);
    out(&mut code, 0x045b, 0x56);
    let mut session = boot_program(&code);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let video = session.marty_video().unwrap();
    assert!(video.started && video.interlaced);
    assert_eq!(video.crtc_index, 0x1e);
    assert_eq!(video.crtc[0x1e], 0xffab);
    assert_eq!(video.fr_status, 0x50);
    let mut fr = [0; 2];
    session.peek(MARTY_PORTS, 0x0442, &mut fr).unwrap();
    assert_eq!(fr, [0xab, video.fr_status]);
    let position = video.position.unwrap();
    assert_eq!((position.half_line, position.clock), (524, 779));
    assert_eq!(video.crtc[4], 1599);
    assert_eq!(
        video.timing,
        Some(MartyFieldTiming {
            clocks_per_line: 1560,
            dot_clock: 1,
            odd: true,
        })
    );
    assert_eq!(video.output_index, 1);
    assert_eq!(video.output, [0x1d, 1, 0, 0]);
    assert_eq!(video.layer_enable, 4);
    assert_eq!(video.front_layer, Some(1));
    assert_eq!(video.plane_mask, 0x0d);
    assert_eq!(video.mask_index, 3);
    assert_eq!(video.write_mask, [0x12, 0xff, 0x34, 0x56]);
    let [a, b] = video.layers;
    assert_eq!(a.format, Some(MartyPixelFormat::Indexed4));
    assert_eq!(b.format, Some(MartyPixelFormat::Direct16));
    assert!(a.enabled && !b.enabled);
    assert!(a.second_half && !b.second_half);
    assert_eq!(
        a.window,
        Some(MartyWindow {
            left: 16,
            right: 1560,
            top: 0,
            bottom: 525,
        })
    );
    assert_eq!(b.window, None);
    assert_eq!((a.start_address, a.fetch_clock), (0x1234, 24));
    assert_eq!((b.start_address, b.fetch_clock), (0x5678, 20));
    assert_eq!((a.field_offset, a.line_offset, a.zoom), (9, 40, [3, 4]));
    assert_eq!((b.field_offset, b.line_offset, b.zoom), (7, 80, [1, 16]));
    assert!(a.carry && !b.carry);
    assert_eq!((video.crtc[0x11], video.crtc[0x12]), (0xbeef, 32));
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let next = session.marty_video().unwrap();
    assert_eq!(next.field, 1);
    assert_eq!(next.timing.unwrap().clocks_per_line, 1600);
    let layer = next.layers[0];
    assert_eq!((layer.start_address, layer.fetch_clock), (0xbeef, 32));
}

#[test]
fn marty_dbg3_palette_inspection_at_a_watchpoint_preserves_the_guest_read() {
    let mut code = Vec::new();
    for (selector, index, blue, red, green) in [
        (0, 0x1f, 0x3e, 0x1c, 0x2d),
        (2, 0x0f, 0xcb, 0xae, 0xbd),
        (3, 0xff, 0x56, 0x12, 0x34),
    ] {
        register(&mut code, 0x0448, 1, selector << 4);
        out(&mut code, 0xfd90, index);
        out(&mut code, 0xfd92, blue);
        out(&mut code, 0xfd94, red);
        out(&mut code, 0xfd96, green);
    }
    out(&mut code, 0xfd9f, 0xf5);
    // Read the flag twice and store the results in main RAM.
    code.extend([0xba, 0x4c, 0x04, 0xec, 0xa2, 0, 1, 0xec, 0xa2, 1, 1]);
    let mut session = boot_program(&code);
    session
        .marty_add_port_watch(0xfd9f, MartyBreakpointKind::Write)
        .unwrap();
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected digital palette watchpoint");
    };
    let before = session.save_bytes(StateContext::File).unwrap();
    let probe = session.marty_ext().unwrap();
    let video = probe.marty_video().unwrap();
    assert_eq!(video.board_tick, stop.stops[0].at.edge);
    assert_eq!(video.status, 0x80);
    let palettes = probe.marty_palettes().unwrap();
    assert_eq!((palettes.selector, palettes.index), (3, 255));
    assert_eq!(palettes.layers[0][15], 0x0011_2233);
    assert_eq!(palettes.layers[1][15], 0x00aa_bbcc);
    assert_eq!(palettes.whole[255], 0x0012_3456);
    assert_eq!(palettes.digital, [0, 0, 0, 0, 0, 0, 0, 5]);
    assert!(palettes.digital_written);
    assert_eq!(probe.marty_palettes().unwrap(), palettes);
    assert_eq!(probe.marty_video().unwrap(), video);
    let after = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(before.len(), after.len());
    assert_eq!(before.iter().zip(&after).position(|(a, b)| a != b), None);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let mut flags = [0; 2];
    session.peek(MARTY_MAIN_RAM, 0x100, &mut flags).unwrap();
    assert_eq!(flags, [0x80, 0]);
    assert!(!session.marty_palettes().unwrap().digital_written);
}

#[test]
fn marty_dbg3_sprite_entries_use_wrapped_offsets_and_reject_bad_indices() {
    // The FM-R text window at C8000h writes the sprite index. Register 6
    // readback is single-source (FMT for bit 4, Geartowns for bit 0).
    let mut code = Vec::new();
    code.extend([0xb8, 0x00, 0xc8, 0x8e, 0xd8]); // DS = C800h
    for (address, value) in [
        (0_u16, 0x0205_u16),
        (0x1ff8, 0x01ff),
        (0x1ffa, 0x0102),
        (0x1ffc, 0xe523),
        (0x1ffe, 0xeabc),
    ] {
        code.extend([0xc7, 0x06]); // MOV WORD PTR [disp16], imm16
        code.extend(address.to_le_bytes());
        code.extend(value.to_le_bytes());
    }
    for (index, value) in [(0, 0xff), (1, 3), (2, 3), (4, 1), (5, 1), (6, 0x88)] {
        register(&mut code, 0x0450, index, value);
    }
    let mut session = boot_program(&code);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let hash = session.state_hash().unwrap();
    let ext = session.marty_ext().unwrap();
    let video = ext.marty_video().unwrap();
    assert!(video.layers[1].second_half);
    let engine = video.sprites;
    assert!(!engine.enabled());
    assert_eq!(engine.first(), 1023);
    assert_eq!(engine.offsets(), [3, 257]);
    // A caller can also construct a snapshot with reserved bits set.
    let mut raw = engine;
    raw.registers[3] = 0xfe;
    raw.registers[5] = 0xff;
    assert_eq!(raw.offsets(), engine.offsets());
    assert_eq!((engine.index, engine.registers[6]), (6, 0x11));
    let first = ext.marty_sprite(0).unwrap();
    assert_eq!((first.x, first.y), (5, 0));
    assert!(!first.uses_offsets());
    assert_eq!(first.colour_table(), None);
    let last = ext.marty_sprite(1023).unwrap();
    assert_eq!((last.index, last.x, last.y), (1023, 2, 3));
    assert!(last.uses_offsets() && last.hidden() && last.semi_transparent());
    assert_eq!(last.pattern(), 0x123);
    assert_eq!(last.colour_table(), Some(0xabc));
    assert_eq!(last.transform(), [true, true, false]);
    assert_eq!(last.size(), [8, 16]);
    for index in [1024, u16::MAX] {
        assert_eq!(ext.marty_sprite(index), Err(DebugError::InvalidTarget));
    }
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn marty_dbg3_a_long_transfer_survives_inspection_and_restore() {
    // The first field can process 242 entries after clearing (single-source FMT).
    let mut code = Vec::new();
    register(&mut code, 0x0450, 0, 7);
    register(&mut code, 0x0450, 1, 0x80);
    let mut session = boot_program(&code);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let idle = session.marty_video().unwrap();
    assert!(idle.sprites.enabled() && idle.layers[1].second_half);
    assert_eq!(idle.sprites.transfer, None);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let video = session.marty_video().unwrap();
    assert_eq!(video.status, 3);
    assert!(video.sprites.work_half && !video.layers[1].second_half);
    let transfer = video.sprites.transfer.unwrap();
    assert_eq!(transfer.first, 7);
    assert_eq!((transfer.elapsed, transfer.held), (Grid::FIELD - 1, 0));
    let entry = transfer.entry.unwrap();
    assert_eq!(entry.index, 7 + 242);
    assert_eq!(session.marty_sprite(entry.index), Ok(entry));
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    let later = session.marty_video().unwrap();
    assert_ne!(later, video);
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(session.marty_video().unwrap(), video);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert_eq!(session.marty_video().unwrap(), later);
}
