// SPDX-License-Identifier: MPL-2.0
use super::*;

const LINE: u64 = 342 * 30;
const FIELD: u64 = 262 * LINE;

fn advance_before(vdp: &mut Vdp, tick: u64) {
    while vdp.next_deadline() < tick {
        vdp.advance_dot();
    }
}

fn command(vdp: &mut Vdp, low: u8, high: u8) {
    vdp.write_control(low);
    vdp.write_control(high);
}

fn service(vdp: &mut Vdp) {
    advance_before(vdp, vdp.next_deadline() + 32 * 30);
}

#[test]
fn irq_check_advances_after_each_coincident_dot() {
    let mut vdp = Vdp::new();
    for dot in 0..342 {
        let at = dot * DOT_TICKS;
        // The board processes the dot before giving the CPU its bound.
        vdp.advance_dot();
        let next = vdp.next_irq_check();
        assert!(next > at);
        let expected = match dot {
            0..=315 => 316,
            316 | 317 => dot + 1,
            _ => 342 + 316,
        };
        assert_eq!(next, expected * DOT_TICKS);
    }
}

// Runs cut at uneven bounds, with port writes between them, must leave the
// same samples, /INT edges, H latch, memories and scalars as single dots.
#[test]
fn dot_runs_match_single_dots() {
    fn digest(vdp: &Vdp) -> u64 {
        let mut hash = top_state::Xxh64::new(0);
        top_state::Pod::put(&vdp.scalars(), &mut hash);
        hash.finish()
    }
    for (revision, pal, r0, r1) in [
        (Revision::Sms1, false, 0x36, 0xe0),
        (Revision::Sms2, false, 0x36, 0xe3),
        (Revision::Sms2, true, 0x16, 0xf2),
        (Revision::GameGear3155377, false, 0x14, 0x61),
        (Revision::Sms2, false, 0x02, 0xe2),
        (Revision::Sms2, false, 0x00, 0xe0),
    ] {
        let config = Config::new(revision, pal);
        let build = || {
            let mut vdp = Vdp::with_config(config);
            let mut seed = 0x1234_5678_u32;
            for address in 0..0x4000 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let _ = vdp.vram.set(address, seed.to_le_bytes()[3]);
            }
            for (index, value) in [(0, r0), (1, r1), (8, 0x23), (9, 0x11), (10, 7)] {
                register(&mut vdp, index, value);
            }
            vdp
        };
        let (mut runs, mut dots) = (build(), build());
        let (mut run_samples, mut dot_samples) = (alloc::vec![], alloc::vec![]);
        let (mut run_edges, mut dot_edges) = (alloc::vec![], alloc::vec![]);
        let lights = |sample: &VideoSample| sample.line % 50 == 3 && sample.x == 77;
        let (mut end, mut step) = (0_u64, 0_u64);
        while end < 2 * FIELD {
            step += 1;
            end += 45 * (step % 11 + 1);
            while let Some(at) = runs.advance_dots_with_video(end, |sample| {
                run_samples.push(sample);
                lights(&sample)
            }) {
                run_edges.push((at, runs.irq_asserted()));
            }
            while dots.next_deadline() < end {
                let (at, old) = (dots.next_deadline(), dots.irq_asserted());
                let mut latch = false;
                dots.advance_dot_with_video(|sample| {
                    latch = lights(&sample);
                    dot_samples.push(sample);
                });
                if latch {
                    dots.latch_h_counter();
                }
                if dots.irq_asserted() != old {
                    dot_edges.push((at, dots.irq_asserted()));
                }
            }
            for vdp in [&mut runs, &mut dots] {
                match step % 997 {
                    5 => vdp.write_data(step.to_le_bytes()[0]),
                    300 => _ = vdp.read_status(),
                    600 => register(vdp, 8, step.to_le_bytes()[0]),
                    900 => command(vdp, step.to_le_bytes()[0], 0xc0),
                    _ => {}
                }
            }
        }
        assert!(
            run_samples == dot_samples,
            "{revision:?}, R0 {r0:02x}, R1 {r1:02x}"
        );
        assert!(!run_edges.is_empty());
        assert_eq!(run_edges, dot_edges);
        assert_eq!(digest(&runs), digest(&dots));
        assert_eq!(runs.vram(), dots.vram());
        assert_eq!(runs.cram(), dots.cram());
    }
}

const NATIVE_REVISIONS: [Revision; 3] = [Revision::Sms1, Revision::Sms2, Revision::GameGear3155377];

fn mode4_for_cpu_service(config: Config, display: bool) -> Vdp {
    let mut vdp = Vdp::with_config(config);
    register(&mut vdp, 0, 0x04);
    register(&mut vdp, 1, if display { 0x40 } else { 0 });
    register(&mut vdp, 2, 0x0e); // Name table at $3800.
    vdp
}

// U-0400, provisional absolute slot rotation and blanking grants.
#[test]
fn mode4_cpu_service_uses_active_and_blanking_slot_timelines() {
    const SLOTS: [u16; 19] = [
        5, 37, 69, 101, 133, 165, 197, 229, 259, 261, 263, 265, 291, 293, 295, 297, 299, 325, 327,
    ];
    for (revision, display, line) in NATIVE_REVISIONS.into_iter().flat_map(|revision| {
        [false, true]
            .into_iter()
            .flat_map(move |display| [0, 191, 192, 260, 261].map(|line| (revision, display, line)))
    }) {
        let mut vdp = mode4_for_cpu_service(Config::new(revision, false), display);
        advance_before(&mut vdp, line * LINE);
        command(&mut vdp, 0, 0x40); // Code 01, first VRAM address zero.
        for dot in 0..342 {
            assert_eq!(vdp.next_deadline(), line * LINE + u64::from(dot) * 30);
            vdp.advance_dot();
            if dot != 0 {
                let serviced = if display && (line < 192 || line == 261) {
                    SLOTS.contains(&dot)
                } else {
                    dot % 2 == 1
                };
                assert_eq!(
                    vdp.vram()[usize::from(dot - 1)],
                    if serviced { 0x5a } else { 0 },
                    "{revision:?}, display {display}, line {line}, dot {dot}",
                );
            }
            // Strobe after the dot. It can replace an older pending byte, but
            // this dot may only service the one issued on the previous dot.
            vdp.write_data(0x5a);
            assert_eq!(vdp.vram()[usize::from(dot)], 0);
        }
    }
}

const NAME_TABLE: usize = 0x3800;
// The native scheduler uses 45 ticks per Z80 T-state. Repeated OUTI strobes
// are 16 T-states apart and repeating OTIR iterations take 21 T-states.
const OUTI_PERIOD: u64 = 16 * 45;
const OTIR_PERIOD: u64 = 21 * 45;

fn write_upload_byte(vdp: &mut Vdp, tick: u64, byte: u8) {
    advance_before(vdp, tick + 1); // The dot wins a tie with the CPU strobe.
    vdp.write_data(byte);
}

#[test]
fn mode4_name_table_upload_at_block_output_speed() {
    for revision in NATIVE_REVISIONS {
        for period in [OUTI_PERIOD, OTIR_PERIOD] {
            for (line, display, expected) in [
                (0, false, [1, 2, 3, 4]),  // Forced blank.
                (192, true, [1, 2, 3, 4]), // VBlank with display enabled.
                (0, true, [0, 2, 3, 4]),   // Active display.
                (261, true, [0, 2, 3, 4]), // Pre-active line.
            ] {
                let mut vdp = mode4_for_cpu_service(Config::new(revision, false), display);
                command(&mut vdp, 0, 0x78); // VRAM write to $3800.
                for i in 0..4u8 {
                    // Strobe on slot 37, then replace the first active-line
                    // request before slot 69. The remaining bytes each get a slot.
                    write_upload_byte(&mut vdp, at(0, line, 37) + u64::from(i) * period, i + 1);
                }
                advance_before(&mut vdp, at(0, line, 134));
                assert_eq!(
                    vdp.vram()[NAME_TABLE..NAME_TABLE + 4],
                    expected,
                    "{revision:?}, display {display}, line {line}, period {period}",
                );
            }
        }
    }
}

#[test]
fn mode4_upload_crosses_into_the_pre_active_line_after_restore() {
    extern crate std;
    use core::num::NonZeroU64;
    use top_state::{Form, MachineIdentity, Scratch, Synced, decode, encode, size_bound};

    let id = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 2,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let first = at(0, 260, 317);
    let boundary = at(0, 261, 0);
    for revision in NATIVE_REVISIONS {
        let config = Config::new(revision, false);
        let mut original =
            Synced::new(mode4_for_cpu_service(config, true), NonZeroU64::MIN, &id).unwrap();
        command(&mut original.sys, 0, 0x78);
        write_upload_byte(&mut original.sys, first, 1);
        advance_before(&mut original.sys, at(0, 260, 320));
        assert_eq!(original.sys.vram()[NAME_TABLE], 1); // Blanking slot 319.
        write_upload_byte(&mut original.sys, first + OUTI_PERIOD, 2); // Last dot of VBlank.
        assert_eq!(original.sys.next_deadline(), boundary);
        assert_eq!(original.sys.vram()[NAME_TABLE + 1], 0);

        let mut wire = std::vec![0; size_bound(&original)];
        let mut scratch = Scratch::new(original.sys.scalars());
        encode(&original, Form::Positional, &mut wire, &mut scratch).unwrap();
        let mut restored = Synced::new(Vdp::with_config(config), NonZeroU64::MIN, &id).unwrap();
        decode(&mut restored, Form::Positional, &wire, &mut scratch).unwrap();

        for vdp in [&mut original.sys, &mut restored.sys] {
            assert_eq!(vdp.next_deadline(), boundary);
            advance_before(vdp, at(0, 261, 5));
            assert_eq!(vdp.vram()[NAME_TABLE + 1], 0); // Slots 1 and 3 are restricted.
            vdp.advance_dot();
            assert_eq!(vdp.vram()[NAME_TABLE + 1], 2); // First pre-active CPU slot.
            write_upload_byte(vdp, first + 2 * OUTI_PERIOD, 3);
            write_upload_byte(vdp, first + 3 * OUTI_PERIOD, 4);
            advance_before(vdp, at(0, 261, 70));
            assert_eq!(vdp.vram()[NAME_TABLE..NAME_TABLE + 4], [1, 2, 3, 4]);
        }
    }
}

#[test]
fn byte_command_abort_cram_mask_and_register_address_share_the_counter() {
    let mut vdp = Vdp::new();
    command(&mut vdp, 0x21, 0xc0);
    vdp.write_data(0xe5);
    vdp.write_control(0x79); // Low byte changes live address without altering the pending write.
    assert_eq!(vdp.read_h_counter(), 0);
    assert_eq!(vdp.read_v_counter(), 0);
    assert!(vdp.second_command_byte());
    service(&mut vdp);
    assert_eq!(vdp.cram()[1], 0x25);
    assert_eq!(vdp.read_data(), 0xe5); // Full byte echo, even in CRAM mode.
    assert!(!vdp.second_command_byte());
    service(&mut vdp);

    command(&mut vdp, 0x3c, 0xb8); // Register 8, but high address $38.
    assert_eq!(vdp.registers()[8], 0x3c);
    vdp.write_control(0x90);
    let status = vdp.read_status(); // First-byte address change survives abort.
    assert_eq!(status, 0x1f);
    vdp.write_data(0x77); // Code 10 writes VRAM.
    service(&mut vdp);
    assert_eq!(vdp.vram()[0x3890], 0x77);

    command(&mut vdp, 0x53, 0xbf); // RF ignored, high address $3F.
    vdp.write_data(0x6a);
    service(&mut vdp);
    assert_eq!(vdp.vram()[0x3f53], 0x6a);
    assert_eq!(vdp.registers()[8], 0x3c);
}

#[test]
fn status_peek_preserves_sprite_flags_pending_irqs_and_command_phase() {
    let mut vdp = Vdp::new();
    vdp.flag_overflow(46);
    vdp.flag_collision();
    vdp.flag_overflow(17);
    vdp.write_control(0x33);

    advance_before(&mut vdp, FIELD);
    assert_eq!(vdp.peek_status(), 0xee);
    assert_eq!(vdp.peek_status(), 0xee);
    assert!(vdp.second_command_byte());
    assert!(vdp.irq_asserted());
    assert_eq!(vdp.read_status(), 0xee);
    assert_eq!(vdp.read_status(), 0x1f);
    assert!(!vdp.second_command_byte());
    assert!(!vdp.irq_asserted());
}

// U-0401: mode-defined early pin edge and later readable frame flag.
#[test]
fn frame_pin_and_status_have_separate_sms2_dot_edges() {
    let mut vdp = Vdp::new();
    vram(&mut vdp, 0x3f00, &[0xd0]);
    let pin = 192 * LINE + 316 * 30;
    advance_before(&mut vdp, pin);
    assert!(!vdp.irq_asserted());
    vdp.advance_dot();
    assert!(vdp.irq_asserted());
    assert_eq!(vdp.peek_status(), 0x1f);

    let flag = 192 * LINE + 320 * 30;
    advance_before(&mut vdp, flag);
    assert_eq!(vdp.peek_status(), 0x1f);
    vdp.advance_dot();
    assert_eq!(vdp.read_status(), 0x9f);
    assert!(!vdp.irq_asserted());

    advance_before(&mut vdp, FIELD + pin + 1);
    assert!(vdp.irq_asserted());
    assert_eq!(vdp.read_status(), 0x1f);
    advance_before(&mut vdp, FIELD + flag + 1);
    assert_eq!(vdp.peek_status(), 0x1f); // Acknowledged before D7 became readable.
}

// Single-source SMS window (U-0401), including line 192 and excluding 193.
#[test]
fn sms2_line_counter_includes_the_first_post_active_line() {
    for (reload, line, fires) in [(0xbf, 191, true), (0xc0, 192, true), (0xc1, 193, false)] {
        let mut vdp = Vdp::new();
        vram(&mut vdp, 0x3f00, &[0xd0]);
        command(&mut vdp, 0x80, 0x81); // Disable frame IRQ.
        command(&mut vdp, reload, 0x8a);
        advance_before(&mut vdp, FIELD);
        assert_eq!(vdp.read_status(), 0x9f);

        let at = FIELD + line * LINE + 317 * 30;
        advance_before(&mut vdp, at);
        assert!(!vdp.irq_asserted(), "before line {line}");
        vdp.advance_dot();
        assert_eq!(vdp.irq_asserted(), fires, "on line {line}");
        let status = if line == 193 { 0x9f } else { 0x1f };
        assert_eq!(vdp.peek_status(), status);
        // Disabling/re-enabling preserves the pending line source.
        command(&mut vdp, 0x26, 0x80);
        assert!(!vdp.irq_asserted());
        command(&mut vdp, 0x36, 0x80);
        assert_eq!(vdp.irq_asserted(), fires);
        assert_eq!(vdp.read_status(), status);
        assert!(!vdp.irq_asserted());
    }
}

#[test]
fn live_v_counter_jumps_and_wraps_for_each_ntsc_height() {
    for (r1, line, from, to, last) in [
        (0xa0, 218, 0xda, 0xd5, 0xff),
        (0xb0, 234, 0xea, 0xe5, 0xff),
        (0xa8, 255, 0xff, 0x00, 0x05), // U-0402 provisional 262-line period.
    ] {
        let mut vdp = Vdp::new();
        command(&mut vdp, r1, 0x81);
        let edge = line * LINE + 318 * 30;
        advance_before(&mut vdp, edge);
        assert_eq!(vdp.read_v_counter(), from);
        vdp.advance_dot();
        assert_eq!(vdp.read_v_counter(), to);

        advance_before(&mut vdp, 261 * LINE + 318 * 30);
        assert_eq!(vdp.read_v_counter(), last);
        vdp.advance_dot();
        assert_eq!(vdp.read_v_counter(), 0);
    }
}

// U-0401, provisional mapping from the official GG diagram to SMS2.
#[test]
fn th_captures_the_h_jump_and_source_x_phase() {
    let mut vdp = Vdp::new();
    for (dot, h, x) in [
        (0, 0, None),
        (15, 7, None),
        (16, 8, Some(0)),
        (64, 0x20, Some(48)),
        (223, 0x6f, Some(207)),
        (271, 0x87, Some(255)),
        (272, 0x88, None),
        (295, 0x93, None),
        (296, 0xe9, None),
        (341, 0xff, None),
        (342, 0, None),
    ] {
        advance_before(&mut vdp, u64::from(dot) * 30 + 1);
        vdp.latch_h_counter();
        assert_eq!(vdp.read_h_counter(), h);
        assert_eq!(source_x(dot % 342), x);
    }
}

fn register(vdp: &mut Vdp, index: u8, value: u8) {
    command(vdp, value, 0x80 | index);
}

fn write_bytes(vdp: &mut Vdp, code: u8, address: u16, bytes: &[u8]) {
    let [low, high] = address.to_le_bytes();
    command(vdp, low, high | (code << 6));
    for &byte in bytes {
        vdp.write_data(byte);
        service(vdp);
    }
}

fn vram(vdp: &mut Vdp, address: u16, bytes: &[u8]) {
    write_bytes(vdp, 1, address, bytes);
}

fn tile(vdp: &mut Vdp, pattern: u16, row: u16, planes: [u8; 4]) {
    vram(vdp, pattern * 32 + row * 4, &planes);
}

fn name(vdp: &mut Vdp, base: u16, row: u16, column: u16, entry: u16) {
    vram(vdp, base + (row * 32 + column) * 2, &entry.to_le_bytes());
}

fn setup_mode4(vdp: &mut Vdp) {
    register(vdp, 0, 0x04);
    register(vdp, 1, 0x40);
    register(vdp, 2, 0x0e);
    register(vdp, 5, 0x7e);
    register(vdp, 6, 0);
    vram(vdp, 0x3f00, &[0xd0]);
}

fn scene() -> Vdp {
    let mut vdp = Vdp::new();
    setup_mode4(&mut vdp);
    write_bytes(
        &mut vdp,
        3,
        0,
        &core::array::from_fn::<_, 32, _>(|i| 0x10 + u8::try_from(i).unwrap()),
    );
    vdp
}

// U-0405: ordinary GG aperture is official, the 224-line origin is a demo choice.
#[test]
fn gg_lcd_aperture_has_four_edges_inside_the_uncropped_rgb444_raster() {
    let mut vdp = Vdp::with_revision(Revision::GameGear3155377);
    setup_mode4(&mut vdp);
    write_bytes(&mut vdp, 3, 0, &[0xa3, 0xf7]);
    let aperture = vdp.lcd_aperture().unwrap();
    let mut frame = VideoFrame::new(1);
    capture_until(&mut vdp, &mut frame, at(2, 0, 0));
    for (x, y, inside) in [
        (0, 0, false),
        (48, 23, false),
        (48, 24, true),
        (47, 24, false),
        (207, 24, true),
        (208, 24, false),
        (48, 167, true),
        (207, 167, true),
        (207, 168, false),
        (255, 191, false),
    ] {
        assert_eq!(
            frame.row(y).unwrap()[usize::from(x)],
            Some(VideoSignal::ActiveRgb444(0x7a3)),
            "source ({x}, {y})"
        );
        assert_eq!(
            (aperture.x..aperture.x + aperture.width).contains(&x)
                && (aperture.y..aperture.y + aperture.height).contains(&y),
            inside,
            "LCD ({x}, {y})"
        );
    }

    register(&mut vdp, 0, 0x06);
    register(&mut vdp, 1, 0x50);
    assert_eq!(
        vdp.lcd_aperture(),
        Some(VideoAperture { y: 40, ..aperture })
    );
    register(&mut vdp, 1, 0x48);
    assert_eq!(vdp.lcd_aperture(), None);
}

#[test]
fn gg_off_window_sprites_fill_slots_before_x_is_fetched() {
    let mut vdp = Vdp::with_revision(Revision::GameGear3155377);
    setup_mode4(&mut vdp);
    write_bytes(&mut vdp, 3, 0, &[0x21, 0x03]);
    write_bytes(&mut vdp, 3, 34, &[0x65, 0x04]);
    tile(&mut vdp, 1, 0, [0xff, 0, 0, 0]);
    // The first eight Y matches are outside the LCD on both sides, and
    // two collide at X=8. Sprite 8 would be visible at X=128.
    sprites(
        &mut vdp,
        23,
        &[
            (8, 1),
            (8, 1),
            (16, 1),
            (24, 1),
            (32, 1),
            (216, 1),
            (224, 1),
            (232, 1),
            (128, 1),
        ],
    );
    vdp.read_status(); // Discard flags from partially initialized SAT data.
    advance_before(&mut vdp, FIELD);
    assert_eq!(vdp.read_status(), 0xe8);

    let collision = at(1, 24, 16 + 8);
    advance_before(&mut vdp, collision);
    assert_eq!(vdp.peek_status(), 0x48);
    assert_eq!(sample(&mut vdp, 1, 24, 8), VideoSignal::ActiveRgb444(0x465));
    assert_eq!(vdp.peek_status(), 0x68);
    assert_eq!(
        sample(&mut vdp, 1, 24, 128),
        VideoSignal::ActiveRgb444(0x321)
    );
    assert_eq!(
        sample(&mut vdp, 1, 24, 216),
        VideoSignal::ActiveRgb444(0x465)
    );

    // D7 persists without acknowledgment. Further active-line evaluation
    // still selects the sprites, but cannot latch a new overflow.
    advance_before(&mut vdp, at(1, 32, 0));
    assert_eq!(vdp.read_status(), 0x68);
    advance_before(&mut vdp, at(2, 24, 16 + 8));
    assert_eq!(vdp.peek_status(), 0x90);
    assert_eq!(sample(&mut vdp, 2, 24, 8), VideoSignal::ActiveRgb444(0x465));
    assert_eq!(vdp.read_status(), 0xb0);
    assert_eq!(vdp.peek_status(), 0x10);
}

// Pin the U-0406 demo policy: the left mask affects the picture, while
// disabling display also suppresses the GG collision flag.
#[test]
fn gg_collision_uses_source_pixels_when_left_column_is_masked() {
    for display in [false, true] {
        let mut vdp = Vdp::with_revision(Revision::GameGear3155377);
        setup_mode4(&mut vdp);
        register(&mut vdp, 0, 0x24);
        register(&mut vdp, 1, if display { 0x40 } else { 0 });
        tile(&mut vdp, 1, 0, [0xff, 0, 0, 0]);
        sprites(&mut vdp, 23, &[(0, 1), (0, 1)]);
        advance_before(&mut vdp, at(1, 24, 16));
        vdp.read_status();
        vdp.advance_dot();
        assert_eq!(vdp.peek_status() & 0x20 != 0, display);
    }
}

// U-0401: GG clocks H=$F4 on the pre-active line and active lines only.
#[test]
fn gg_line_counter_clocks_line_511_and_skips_first_post_active_line() {
    for (reload, line, fires) in [(0x0b, 10, true), (0xc0, 191, true), (0xc1, 192, false)] {
        let mut vdp = Vdp::with_revision(Revision::GameGear3155377);
        register(&mut vdp, 0, 0x10);
        let cold = at(0, 1, 318);
        advance_before(&mut vdp, cold);
        assert!(!vdp.irq_asserted());
        vdp.advance_dot();
        assert!(vdp.irq_asserted(), "cold RA=$01 underflow");
        assert_eq!(vdp.read_status(), 0x10);

        register(&mut vdp, 10, reload);
        advance_before(&mut vdp, FIELD);
        assert_eq!(vdp.read_status(), 0x90);
        let edge = at(1, line, 318);
        advance_before(&mut vdp, edge);
        assert!(!vdp.irq_asserted(), "before line {line}");
        vdp.advance_dot();
        assert_eq!(vdp.irq_asserted(), fires, "on line {line}");
        assert_eq!(vdp.read_status(), if line >= 191 { 0x90 } else { 0x10 });
        assert!(!vdp.irq_asserted());
        if reload == 0x0b {
            register(&mut vdp, 10, 0);
            for line in [22, 23, 24, 25, 118, 119] {
                let edge = at(1, line, 318);
                advance_before(&mut vdp, edge);
                assert!(!vdp.irq_asserted());
                vdp.advance_dot();
                assert!(vdp.irq_asserted());
                assert_eq!(vdp.read_status(), 0x10);
                if line == 24 {
                    register(&mut vdp, 10, 0x5c);
                } else if line == 25 {
                    register(&mut vdp, 10, 0);
                }
            }
        }
    }

    let mut vdp = Vdp::with_revision(Revision::GameGear3155377);
    register(&mut vdp, 1, 0x20);
    advance_before(&mut vdp, at(0, 191, 318));
    assert_eq!(vdp.read_v_counter(), 0xbf);
    assert_eq!(vdp.peek_status(), 0x10);
    assert!(!vdp.irq_asserted());
    vdp.advance_dot();
    assert_eq!(vdp.read_v_counter(), 0xc0);
    assert!(vdp.irq_asserted());
    assert_eq!(vdp.read_status(), 0x90);
    assert!(!vdp.irq_asserted());
}

const fn at(field: u64, line: u64, dot: u64) -> u64 {
    field * FIELD + line * LINE + dot * 30
}

fn sample(vdp: &mut Vdp, field: u64, line: u64, x: u64) -> VideoSignal {
    let tick = at(field, line, 16 + x);
    advance_before(vdp, tick);
    assert_eq!(vdp.next_deadline(), tick);
    let mut signal = None;
    vdp.advance_dot_with_video(|sample| {
        assert_eq!(
            (sample.tick, u64::from(sample.line), u64::from(sample.x)),
            (tick, line, x)
        );
        signal = Some(sample.signal);
    });
    signal.unwrap()
}

// prior discussion item 2. Code 00 increments at issue; code 11 data reads still refill from VRAM.
#[test]
fn read_command_then_write_and_cram_mode_read_share_vram_address() {
    let mut vdp = Vdp::new();
    vram(&mut vdp, 0x0123, &[0x21, 0x43]);
    command(&mut vdp, 0x23, 0x01);
    service(&mut vdp);
    vdp.write_data(0x65);
    service(&mut vdp);
    assert_eq!(&vdp.vram()[0x0123..0x0125], &[0x21, 0x65]);
    command(&mut vdp, 0x23, 0xc1);
    assert_eq!(vdp.read_data(), 0x65, "echo before refill");
    service(&mut vdp);
    assert_eq!(vdp.read_data(), 0x21, "refill in CRAM mode comes from VRAM");
    service(&mut vdp);
    assert_eq!(
        vdp.read_data(),
        0x65,
        "the next refill used the incremented address"
    );
}

#[test]
fn legacy_mode_bits_do_not_select_an_extended_counter_sequence() {
    for r1 in [0x90, 0x88] {
        let mut vdp = Vdp::new();
        register(&mut vdp, 0, 0x02);
        register(&mut vdp, 1, r1);
        advance_before(&mut vdp, at(0, 218, 319));
        assert_eq!(vdp.read_v_counter(), 0xd5);
    }
}

// Single-source SMS eligibility window (U-0401), prior discussion item 7.
#[test]
fn sms2_line_counter_worked_reload_examples() {
    for (reload, edges) in [(1, [1, 3, 4]), (0x0b, [11, 23, 24])] {
        let mut vdp = scene();
        register(&mut vdp, 0, 0x14);
        register(&mut vdp, 10, reload);
        advance_before(&mut vdp, FIELD);
        vdp.read_status();
        for line in 0..=edges[2] {
            advance_before(&mut vdp, at(1, line, 317));
            assert!(!vdp.irq_asserted(), "before line {line}");
            vdp.advance_dot();
            assert_eq!(vdp.irq_asserted(), edges.contains(&line), "on line {line}");
            if edges.contains(&line) {
                assert_eq!(vdp.read_status(), 0x1f);
                if line == edges[0] {
                    register(&mut vdp, 10, 0);
                }
            }
        }
    }
}

#[test]
fn mode4_frame_has_flipped_tiles_and_vertical_overscan() {
    let mut vdp = scene();
    register(&mut vdp, 7, 5);
    name(&mut vdp, 0x3800, 0, 0, 0x0f01); // Tile $101, X and Y flip, second palette.
    name(&mut vdp, 0x3800, 23, 31, 0x0002);
    tile(&mut vdp, 0x101, 7, [0x80, 0x01, 0x80, 0x80]);
    tile(&mut vdp, 2, 7, [0, 0, 0x01, 0]);
    advance_before(&mut vdp, FIELD);
    let mut frame = VideoFrame::new(1);
    let mut samples = 0;
    while vdp.next_deadline() < 2 * FIELD {
        vdp.advance_dot_with_video(|pixel| {
            let at = usize::from(pixel.line) * 256 + usize::from(pixel.x);
            assert_eq!(at, samples);
            frame.record(pixel);
            samples += 1;
        });
    }
    assert_eq!(samples, 262 * 256);
    assert_eq!(
        &frame.row(0).unwrap()[..9],
        &[0x22, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x2d, 0x10]
            .map(|rgb| Some(VideoSignal::Active(rgb)))
    );
    assert_eq!(
        frame.row(191).unwrap()[255],
        Some(VideoSignal::Active(0x14))
    );
    for (line, signal) in [
        (192, VideoSignal::Border(0x25)),
        (215, VideoSignal::Border(0x25)),
        (216, VideoSignal::Blank),
        (218, VideoSignal::Blank),
        (219, VideoSignal::Sync),
        (221, VideoSignal::Sync),
        (222, VideoSignal::Blank),
        (234, VideoSignal::Blank),
        (235, VideoSignal::Border(0x25)),
        (261, VideoSignal::Border(0x25)),
    ] {
        assert!(
            frame
                .row(line)
                .unwrap()
                .iter()
                .all(|&pixel| pixel == Some(signal))
        );
    }
}

// U-0401, provisional SMS2 R8 latch position is the line IRQ dot.
#[test]
fn horizontal_scroll_write_around_the_irq_and_latch_dot() {
    for offset in [-1, 0, 1] {
        let mut vdp = scene();
        register(&mut vdp, 0, 0x14);
        register(&mut vdp, 10, 0);
        name(&mut vdp, 0x3800, 0, 0, 1);
        name(&mut vdp, 0x3800, 0, 31, 2);
        for row in [1, 2] {
            tile(&mut vdp, 1, row, [0xff, 0, 0, 0]);
            tile(&mut vdp, 2, row, [0, 0xff, 0, 0]);
        }
        advance_before(&mut vdp, FIELD);
        vdp.read_status();
        let latch = at(1, 0, 317);
        advance_before(&mut vdp, latch);
        assert!(!vdp.irq_asserted());
        if offset < 0 {
            register(&mut vdp, 8, 8);
        }
        vdp.advance_dot();
        assert!(vdp.irq_asserted());
        assert_eq!(vdp.read_status(), 0x1f);
        assert!(!vdp.irq_asserted());
        if offset >= 0 {
            if offset == 1 {
                advance_before(&mut vdp, at(1, 0, 318) + 1);
            }
            register(&mut vdp, 8, 8);
        }
        assert_eq!(
            sample(&mut vdp, 1, 1, 0),
            VideoSignal::Active(if offset < 0 { 0x12 } else { 0x11 })
        );
        assert_eq!(sample(&mut vdp, 1, 2, 0), VideoSignal::Active(0x12));
    }
}

// U-0407, single-source seam selector and the rendered-column scroll lock.
#[test]
fn scroll_locks_fine_seam_and_frame_latched_vertical_scroll() {
    let mut vdp = scene();
    register(&mut vdp, 0, 0xc4);
    register(&mut vdp, 8, 11); // Coarse shift one column, fine shift three pixels.
    register(&mut vdp, 9, 8);
    name(&mut vdp, 0x3800, 1, 0, 1);
    name(&mut vdp, 0x3800, 2, 0, 1);
    name(&mut vdp, 0x3800, 3, 31, 2);
    name(&mut vdp, 0x3800, 3, 22, 2);
    name(&mut vdp, 0x3800, 2, 23, 3);
    for row in [0, 7] {
        tile(&mut vdp, 1, row, [0xff, 0, 0, 0]);
        tile(&mut vdp, 2, row, [0, 0xff, 0, 0]);
        tile(&mut vdp, 3, row, [0xff, 0xff, 0, 0]);
    }
    tile(&mut vdp, 0x100, 7, [0, 0x08, 0, 0]);

    assert_eq!(sample(&mut vdp, 1, 0, 0), VideoSignal::Active(0x11));
    register(&mut vdp, 1, 0);
    register(&mut vdp, 9, 0); // Active-period writes cannot change the latched Y even in forced blank.
    register(&mut vdp, 1, 0x40);
    assert_eq!(sample(&mut vdp, 1, 15, 0), VideoSignal::Active(0x11));
    assert_eq!(sample(&mut vdp, 1, 16, 0), VideoSignal::Active(0x20));
    assert_eq!(sample(&mut vdp, 1, 16, 2), VideoSignal::Active(0x20));
    assert_eq!(sample(&mut vdp, 1, 16, 3), VideoSignal::Active(0x12));
    assert_eq!(sample(&mut vdp, 1, 16, 194), VideoSignal::Active(0x12));
    assert_eq!(sample(&mut vdp, 1, 16, 195), VideoSignal::Active(0x13));
    register(&mut vdp, 0, 0xe4);
    register(&mut vdp, 7, 3);
    assert_eq!(sample(&mut vdp, 1, 17, 7), VideoSignal::Active(0x23));
    assert_eq!(sample(&mut vdp, 1, 17, 8), VideoSignal::Active(0x10));
    assert_eq!(sample(&mut vdp, 2, 0, 0), VideoSignal::Active(0x23));
    register(&mut vdp, 0, 0xc4);
    assert_eq!(sample(&mut vdp, 2, 1, 8), VideoSignal::Active(0x10));
}

// U-0400, provisional internal name-fetch phase and SMS2 service-before-pixel tie.
#[test]
fn name_fetch_and_cram_service_take_effect_at_different_dots() {
    let mut vdp = scene();
    for column in [2, 3, 4, 5] {
        name(&mut vdp, 0x3800, 0, column, 1);
        name(&mut vdp, 0x3000, 0, column, 2);
    }
    tile(&mut vdp, 1, 0, [0xff, 0, 0, 0]);
    tile(&mut vdp, 2, 0, [0, 0xff, 0, 0]);
    advance_before(&mut vdp, at(1, 0, 35) + 1); // Column four already has its name.
    register(&mut vdp, 2, 0x0c);
    command(&mut vdp, 1, 0xc0);
    vdp.write_data(0x3b);
    assert_eq!(sample(&mut vdp, 1, 0, 20), VideoSignal::Active(0x11));
    assert_eq!(sample(&mut vdp, 1, 0, 21), VideoSignal::Active(0x3b));
    assert_eq!(sample(&mut vdp, 1, 0, 32), VideoSignal::Active(0x3b));
    assert_eq!(sample(&mut vdp, 1, 0, 40), VideoSignal::Active(0x12));
}

fn sprites(vdp: &mut Vdp, y: u8, entries: &[(u8, u8)]) {
    // All entries occupy the same vertical range.
    let mut sat = [y; 64];
    let end = if let Some(terminator) = sat.get_mut(entries.len()) {
        *terminator = 0xd0;
        entries.len() + 1
    } else {
        sat.len()
    };
    vram(vdp, 0x3f00, &sat[..end]);
    for (index, &(x, pattern)) in entries.iter().enumerate() {
        vram(
            vdp,
            0x3f80 + 2 * u16::try_from(index).unwrap(),
            &[x, pattern],
        );
    }
}

// Single-source SMS2 overflow phase and four-dot collision lead (U-0401/U-0406).
#[test]
fn ninth_sprite_overflows_and_two_opaque_winners_collide_behind_priority() {
    let mut vdp = scene();
    let mut entries = [(0, 0); 9];
    entries[0] = (131, 2);
    entries[1] = (131, 3);
    entries[7] = (160, 3);
    entries[8] = (128, 3);
    sprites(&mut vdp, 0, &entries);
    name(&mut vdp, 0x3800, 0, 16, 0x1001);
    tile(&mut vdp, 1, 1, [0x10, 0, 0, 0]);
    tile(&mut vdp, 2, 0, [0xff, 0, 0, 0]);
    tile(&mut vdp, 3, 0, [0, 0xff, 0, 0]);
    advance_before(&mut vdp, FIELD);
    vdp.read_status();

    let overflow = at(1, 0, 320);
    advance_before(&mut vdp, overflow);
    assert_eq!(vdp.peek_status(), 0x1f);
    vdp.advance_dot();
    assert_eq!(vdp.peek_status(), 0x48);
    assert!(!vdp.irq_asserted());

    let collision = at(1, 1, 143); // X=$83 at d=147, status at H=$47 second dot.
    advance_before(&mut vdp, collision);
    assert_eq!(vdp.peek_status(), 0x48);
    vdp.advance_dot();
    vdp.latch_h_counter();
    assert_eq!(vdp.read_h_counter(), 0x47);
    assert_eq!(vdp.read_status(), 0x68);
    assert_eq!(vdp.peek_status(), 0x1f);
    // The ninth sprite cannot display at X=128. On this same dot, the
    // subsequent overlap ahead at X=132 can latch D5 again.
    assert_eq!(sample(&mut vdp, 1, 1, 128), VideoSignal::Active(0x10));
    assert_eq!(vdp.peek_status(), 0x3f);
    assert!(!vdp.irq_asserted());
    assert_eq!(sample(&mut vdp, 1, 1, 131), VideoSignal::Active(0x11));
    assert_eq!(sample(&mut vdp, 1, 1, 132), VideoSignal::Active(0x21));
    assert_eq!(sample(&mut vdp, 1, 1, 160), VideoSignal::Active(0x22));

    // Let SAT indices 32–39 match with transparent patterns. Index 40 has
    // the only opaque pattern and cannot draw or contribute to collision.
    let mut vdp = scene();
    vram(&mut vdp, 0x3f00, &[0x80; 32]);
    vram(&mut vdp, 0x3f20, &[0; 9]);
    vram(&mut vdp, 0x3f29, &[0xd0]);
    vram(&mut vdp, 0x3fd0, &[128, 2]);
    tile(&mut vdp, 2, 0, [0xff, 0, 0, 0]);
    advance_before(&mut vdp, FIELD);
    vdp.read_status();
    assert_eq!(sample(&mut vdp, 1, 1, 128), VideoSignal::Active(0x10));
    assert_eq!(vdp.read_status(), 0x48); // Overflow index 40 modulo 32.
}

#[test]
fn boot_line_zero_starts_with_no_prepared_sprites() {
    let mut vdp = Vdp::new();
    register(&mut vdp, 0, 4);
    register(&mut vdp, 1, 0x40);
    register(&mut vdp, 2, 0x0e);
    register(&mut vdp, 5, 0x7e);
    register(&mut vdp, 6, 0);
    // Seed VRAM and CRAM before the first dot so line 0 has a visible test
    // sprite if preparation incorrectly runs at boot.
    for (address, value) in [
        (0x3f00, 0xff),
        (0x3f01, 0xff),
        (0x3f02, 0xd0),
        (0x3f80, 10),
        (0x3f81, 2),
        (0x3f82, 10),
        (0x3f83, 2),
        (2 * 32, 0x80),
    ] {
        assert!(vdp.vram.set(address, value));
    }
    assert!(vdp.cram.set(17, 0x21));
    assert_eq!(sample(&mut vdp, 0, 0, 10), VideoSignal::Active(0));
    assert_eq!(vdp.peek_status(), 0x1f);
    vdp.read_status();
    assert_eq!(sample(&mut vdp, 1, 0, 10), VideoSignal::Active(0x21));
    assert_eq!(vdp.peek_status() & COLLISION, COLLISION);
}

// U-0400, provisional absolute slot rotation on SMS2.
#[test]
fn vram_commit_on_line_260_only_reaches_later_sat_fetches() {
    for (index, commit_dot, visible) in [(0, 327, true), (0, 329, false), (2, 329, true)] {
        let mut vdp = scene();
        vram(&mut vdp, 0x3f00, &[0x80; 3]);
        vram(&mut vdp, 0x3f03, &[0xd0]);
        vram(&mut vdp, 0x3f80 + 2 * u16::from(index), &[10, 2]);
        tile(&mut vdp, 2, 0, [0xff, 0, 0, 0]);

        let commit = at(0, 260, commit_dot);
        advance_before(&mut vdp, commit - 15);
        command(&mut vdp, index, 0x7f);
        vdp.write_data(0xff);
        advance_before(&mut vdp, commit);
        let address = 0x3f00 + usize::from(index);
        assert_eq!(vdp.vram()[address], 0x80);
        assert_eq!(vdp.advance_dot(), Some(u16::try_from(commit_dot).unwrap()));
        assert_eq!(vdp.vram()[address], 0xff);

        // Slot 31 (d329) samples Y entries 0/1 for active line 0.
        // Slot 32 (d331) can see a write to entry 2 committed at slot 31.
        assert_eq!(
            sample(&mut vdp, 1, 0, 10),
            VideoSignal::Active(if visible { 0x21 } else { 0x10 }),
            "SAT index {index}, commit dot {commit_dot}",
        );
        assert_eq!(sample(&mut vdp, 2, 0, 10), VideoSignal::Active(0x21));
    }
}

// U-0400, provisional absolute slot rotation on SMS2.
#[test]
fn sat_y_writes_only_change_pairs_with_a_future_indexed_slot() {
    for (index, strobe, selected) in [
        (0, 0, false),
        (1, 0, false),
        (14, 0, true),
        (15, 0, true),
        (16, 13, false),
        (17, 13, false),
        (22, 13, true),
        (23, 13, true),
        (62, 197, true),
        (63, 197, true),
        (62, 253, false),
        (63, 253, false),
    ] {
        let mut vdp = scene();
        vram(&mut vdp, 0x3f00, &[0x80; 64]);
        vram(&mut vdp, 0x3f80 + 2 * u16::from(index), &[10, 2]);
        tile(&mut vdp, 2, 0, [0xff, 0, 0, 0]);
        // Select for line 12. Entries 14/15 are sampled at d=1, so a strobe
        // after d=0 has to be in the preceding line's final service slot.
        if (14..=15).contains(&index) {
            advance_before(&mut vdp, at(1, 10, 327));
        } else {
            advance_before(&mut vdp, at(1, 11, strobe) + 1);
        }
        command(&mut vdp, index, 0x7f);
        vdp.write_data(11);
        assert_eq!(
            sample(&mut vdp, 1, 12, 10),
            VideoSignal::Active(if selected { 0x21 } else { 0x10 }),
            "SAT index {index}, strobe {strobe}",
        );
        assert_eq!(vdp.vram()[0x3f00 + usize::from(index)], 11);
    }
}

// U-0400, slot zero fetches X and the pattern index after the Y evaluation.
#[test]
fn sprite_x_and_pattern_writes_straddle_the_slot_zero_fetch() {
    for (address, value, x, colour) in [(0x80, 20, 20, 0x21), (0x81, 3, 10, 0x22)] {
        for late in [false, true] {
            let mut vdp = scene();
            sprites(&mut vdp, 0xff, &[(10, 2)]);
            for row in [0, 1] {
                tile(&mut vdp, 2, row, [0x80, 0, 0, 0]);
                tile(&mut vdp, 3, row, [0, 0x80, 0, 0]);
            }
            // Y is already sampled, and the final Y pair ran at d253.
            // Strobe at d258 to commit at d259 or at d268 to commit at d291.
            advance_before(&mut vdp, at(0, 261, if late { 268 } else { 258 }));
            command(&mut vdp, address, 0x7f);
            vdp.write_data(value);
            let (line_zero_x, line_zero_colour) = if late { (10, 0x21) } else { (x, colour) };
            assert_eq!(
                sample(&mut vdp, 1, 0, line_zero_x),
                VideoSignal::Active(line_zero_colour)
            );
            assert_eq!(sample(&mut vdp, 1, 1, x), VideoSignal::Active(colour));
        }
    }
}

#[test]
fn vram_commit_on_sprite_slot_zero_only_reaches_later_sprite_fetches() {
    for (address, collision) in [(0x80, true), (0x82, false)] {
        let mut vdp = scene();
        sprites(&mut vdp, 0xfe, &[(10, 2), (10, 2)]);
        tile(&mut vdp, 2, 0, [0x80, 0, 0, 0]);
        // U-0400: the unrestricted border lets the CPU commit on sprite slot zero.
        let commit = at(0, 260, 267);
        advance_before(&mut vdp, commit - 15);
        command(&mut vdp, address, 0x7f);
        vdp.write_data(20);
        advance_before(&mut vdp, commit);
        assert_eq!(vdp.advance_dot(), Some(267));
        assert_eq!(vdp.vram()[0x3f00 + usize::from(address)], 20);
        vdp.read_status();

        // Border line 261 checks overlap even though it emits backdrop colour.
        // Sprite 0 fetches X at d267 and sprite 1 fetches it at d273.
        advance_before(&mut vdp, at(0, 261, 22) + 1);
        assert_eq!(vdp.peek_status() & COLLISION != 0, collision);
    }
}

#[test]
fn returning_to_mode4_cannot_raise_overflow_from_a_skipped_scan() {
    for (leave, reenter) in [
        (at(1, 0, 267) + 1, at(1, 1, 290)),
        (at(1, 0, 317) - 1, at(1, 1, 2)),
    ] {
        let mut vdp = scene();
        sprites(&mut vdp, 0, &[(10, 0); 9]);
        // Select an unsupported mixed mode across the line latch. A valid
        // legacy SAT could independently generate a fifth-sprite flag.
        register(&mut vdp, 1, 0x48);
        advance_before(&mut vdp, leave);
        vdp.read_status();
        register(&mut vdp, 0, 2);
        advance_before(&mut vdp, reenter);
        register(&mut vdp, 0, 4);
        advance_before(&mut vdp, at(1, 1, 320) + 1);
        assert_eq!(vdp.peek_status(), 0x1f);
        assert_eq!(sample(&mut vdp, 1, 2, 0), VideoSignal::Active(0x10));
    }
}

// SMS2 full zoom is single-source. Verify signed clipping, the tall even/odd
// tile pair and the high sprite pattern bank independently of the background.
#[test]
fn tall_zoomed_sprites_shift_left_and_clip_without_wrapping() {
    let mut vdp = scene();
    register(&mut vdp, 0, 0x0c);
    register(&mut vdp, 1, 0x43);
    register(&mut vdp, 6, 4);
    sprites(&mut vdp, 0xff, &[(4, 3), (255, 3)]);
    tile(&mut vdp, 0x102, 0, [0x28, 0, 0, 0]);
    tile(&mut vdp, 0x103, 0, [0, 0x20, 0, 0]);
    for (x, colour) in [
        (0, 0x21),
        (1, 0x21),
        (2, 0x10),
        (4, 0x21),
        (8, 0x10),
        (255, 0x21),
    ] {
        assert_eq!(
            sample(&mut vdp, 1, 0, x),
            VideoSignal::Active(colour),
            "x={x}"
        );
    }
    assert_eq!(sample(&mut vdp, 1, 1, 0), VideoSignal::Active(0x21));
    assert_eq!(sample(&mut vdp, 1, 2, 0), VideoSignal::Active(0x10));
    assert_eq!(sample(&mut vdp, 1, 16, 0), VideoSignal::Active(0x22));
}

// U-0406, single-source status differences between mask, forced blank and border.
#[test]
fn masked_and_disabled_picture_suppress_collision_but_border_can_collide() {
    for (r0, r1, y, line, overflow, collision) in [
        (0x24, 0x40, 0, 1, true, false),
        (0x04, 0x00, 0, 1, true, false),
        (0x04, 0x40, 191, 192, false, true),
        (0x04, 0x40, 0xfd, 260, false, true),
        (0x04, 0x40, 0, 1, true, true),
    ] {
        let mut vdp = scene();
        register(&mut vdp, 0, r0);
        register(&mut vdp, 1, r1);
        sprites(&mut vdp, y, &[(0, 1); 9]);
        tile(&mut vdp, 1, 0, [0xff, 0, 0, 0]);
        advance_before(&mut vdp, FIELD);
        vdp.read_status();
        if line == 260 {
            advance_before(&mut vdp, at(1, 250, 0));
            vdp.read_status(); // Y=$FD also matched active lines after the wrap.
        }
        advance_before(&mut vdp, at(1, line, 25));
        assert_eq!(
            vdp.peek_status() & OVERFLOW != 0,
            overflow,
            "line {line}, R0={r0:#04x}"
        );
        assert_eq!(
            vdp.peek_status() & COLLISION != 0,
            collision,
            "line {line}, R0={r0:#04x}"
        );
    }
}

#[test]
fn extended_height_uses_extended_map_and_d0_is_an_ordinary_sprite_y() {
    let mut vdp = scene();
    register(&mut vdp, 0, 0x06);
    register(&mut vdp, 1, 0x50);
    name(&mut vdp, 0x3700, 26, 0, 1);
    tile(&mut vdp, 1, 1, [0xff, 0, 0, 0]);
    tile(&mut vdp, 2, 0, [0, 0xff, 0, 0]);
    vram(&mut vdp, 0x3f00, &[0xd0]);
    vram(&mut vdp, 0x3f01, &[0x80; 63]);
    vram(&mut vdp, 0x3f80, &[8, 2]);
    assert_eq!(sample(&mut vdp, 1, 209, 0), VideoSignal::Active(0x11));
    assert_eq!(sample(&mut vdp, 1, 209, 8), VideoSignal::Active(0x22));
    assert_eq!(sample(&mut vdp, 1, 224, 8), VideoSignal::Border(0x20));
}

// U-0401: use the pre-active line's V advance for SMS2 R9. The spec fixes
// the line but leaves the dot placement open.
#[test]
fn vertical_scroll_samples_the_pre_active_line_at_v_advance() {
    for late in [false, true] {
        let mut vdp = scene();
        name(&mut vdp, 0x3800, 0, 0, 1);
        name(&mut vdp, 0x3800, 1, 0, 2);
        tile(&mut vdp, 1, 0, [0xff, 0, 0, 0]);
        tile(&mut vdp, 2, 0, [0, 0xff, 0, 0]);
        advance_before(&mut vdp, at(0, 261, 318) + u64::from(late));
        register(&mut vdp, 9, 8);
        assert_eq!(
            sample(&mut vdp, 1, 0, 0),
            VideoSignal::Active(if late { 0x11 } else { 0x12 })
        );
    }
}

fn capture_until(vdp: &mut Vdp, frame: &mut VideoFrame, cut: u64) {
    while vdp.next_deadline() < cut {
        vdp.advance_dot_with_video(|sample| frame.record(sample));
    }
}

fn replay_scene() -> Vdp {
    let mut vdp = scene();
    register(&mut vdp, 0, 0x14);
    register(&mut vdp, 10, 0);
    register(&mut vdp, 9, 8);
    let mut entries = [(16, 0); 9];
    entries[..2].copy_from_slice(&[(16, 2), (16, 3)]);
    sprites(&mut vdp, 0, &entries);
    name(&mut vdp, 0x3800, 1, 2, 1);
    name(&mut vdp, 0x3800, 1, 31, 1);
    tile(&mut vdp, 1, 0, [0xff, 0, 0, 0]);
    tile(&mut vdp, 1, 1, [0, 0xff, 0, 0]);
    tile(&mut vdp, 2, 0, [0x80, 0, 0, 0]);
    tile(&mut vdp, 3, 0, [0, 0x80, 0, 0]);
    advance_before(&mut vdp, at(0, 261, 317));
    vdp.read_status();
    vdp
}

fn replay_picture(vdp: &mut Vdp, frame: &mut VideoFrame, cut: u64) {
    let write_dot = at(1, 0, 35);
    if vdp.next_deadline() <= write_dot && write_dot < cut {
        capture_until(vdp, frame, write_dot + 1);
        register(vdp, 8, 8);
        command(vdp, 1, 0xc0);
        vdp.write_data(0x3b);
    }
    capture_until(vdp, frame, cut);
}

#[test]
fn pixel_and_irq_suffix_resumes_across_picture_edges() {
    extern crate std;
    use core::num::NonZeroU64;
    use top_state::{
        Form, MachineIdentity, Scratch, Slot, Synced, decode, encode, load, save, size_bound,
    };

    let id = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 2,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let end = at(1, 1, 272);
    let mut expected = VideoFrame::new(1);
    let mut reference = replay_scene();
    replay_picture(&mut reference, &mut expected, end);
    assert!(reference.irq_asserted());
    assert_eq!(reference.peek_status(), 0x68);
    assert_eq!(
        expected.row(0).unwrap()[20..22],
        [
            Some(VideoSignal::Active(0x11)),
            Some(VideoSignal::Active(0x3b)),
        ]
    );
    assert_eq!(
        expected.row(1).unwrap()[16],
        Some(VideoSignal::Active(0x21))
    );
    assert_eq!(expected.row(1).unwrap()[0], Some(VideoSignal::Active(0x12)));

    let service = at(1, 0, 37);
    let edges = [
        at(0, 261, 318), // R9 latch
        service,         // Palette commit with a partial SAT scan and tile fetch.
        at(1, 0, 317),   // R8 latch and line IRQ
        at(1, 0, 320),   // Overflow
        at(1, 1, 28),    // Collision at source X=16
    ];
    for cut in edges
        .into_iter()
        .flat_map(|edge| [edge - 1, edge, edge + 1])
    {
        let mut vdp = Synced::new(replay_scene(), NonZeroU64::MIN, &id).unwrap();
        let mut prefix = VideoFrame::new(1);
        replay_picture(&mut vdp.sys, &mut prefix, cut);
        assert_eq!(vdp.sys.cram()[1], if cut > service { 0x3b } else { 0x11 });
        let irq = vdp.sys.irq_asserted();
        let status = vdp.sys.peek_status();
        let mut slot = Slot::new(&vdp, vdp.sys.scalars());
        save(&mut vdp, &mut slot).unwrap();
        let mut wire = std::vec![0; size_bound(&vdp)];
        let mut scratch = Scratch::new(vdp.sys.scalars());
        encode(&vdp, Form::Positional, &mut wire, &mut scratch).unwrap();

        // The sink owner retains the prefix when restoring an in-process Slot.
        let mut discarded = VideoFrame::new(1);
        replay_picture(&mut vdp.sys, &mut discarded, end);
        load(&mut vdp, &mut slot).unwrap();
        assert_eq!(
            (vdp.sys.irq_asserted(), vdp.sys.peek_status()),
            (irq, status)
        );
        replay_picture(&mut vdp.sys, &mut prefix, end);
        assert_eq!(vdp.sys.peek_status(), 0x68);
        assert!(vdp.sys.irq_asserted());

        // A fresh machine emits only the suffix starting at the cut.
        let mut fresh = Synced::new(Vdp::new(), NonZeroU64::new(2).unwrap(), &id).unwrap();
        decode(&mut fresh, Form::Positional, &wire, &mut scratch).unwrap();
        assert_eq!(
            (fresh.sys.irq_asserted(), fresh.sys.peek_status()),
            (irq, status)
        );
        let mut suffix = VideoFrame::new(1);
        replay_picture(&mut fresh.sys, &mut suffix, end);
        assert_eq!(fresh.sys.peek_status(), 0x68);
        assert!(fresh.sys.irq_asserted());
        for line in 0..=1 {
            assert_eq!(prefix.row(line), expected.row(line), "Slot cut {cut}");
            for (x, pixel) in expected.row(line).unwrap().iter().enumerate() {
                let tick = at(1, u64::from(line), 16 + u64::try_from(x).unwrap());
                assert_eq!(
                    suffix.row(line).unwrap()[x],
                    if tick < cut { None } else { *pixel },
                    "Positional cut {cut}, line {line}, x {x}",
                );
            }
        }
    }
}

// U-0401: use the official 192-line counter window on the 315-5124.
#[test]
fn sms1_keeps_192_line_timing_and_reloads_on_the_first_border_line() {
    let mut sms1 = Vdp::with_revision(Revision::Sms1);
    register(&mut sms1, 0, 0x16);
    register(&mut sms1, 1, 0x50);
    assert_eq!(sms1.height(), 192);
    advance_before(&mut sms1, 218 * LINE);
    assert_eq!(sms1.read_v_counter(), 218);
    advance_before(&mut sms1, 220 * LINE);
    assert_eq!(sms1.read_v_counter(), 214);

    for revision in [Revision::Sms1, Revision::Sms2] {
        let mut vdp = Vdp::with_revision(revision);
        register(&mut vdp, 0, 0x14);
        register(&mut vdp, 1, 0x40);
        register(&mut vdp, 10, 192);
        advance_before(&mut vdp, FIELD);
        vdp.read_status();
        advance_before(&mut vdp, FIELD + 193 * LINE);
        assert_eq!(vdp.irq_asserted(), revision == Revision::Sms2);
    }
}

// U-0410: the project occupancy rule leaves two selected sprites narrow.
#[test]
fn sms1_occupancy_zoom_keeps_vertical_repeat_without_two_sprite_collision() {
    for revision in [Revision::Sms1, Revision::Sms2] {
        let mut vdp = Vdp::with_revision(revision);
        register(&mut vdp, 0, 4);
        register(&mut vdp, 1, 0x41);
        sprites(&mut vdp, 0xff, &[(0, 2), (15, 2)]);
        tile(&mut vdp, 2, 0, [0xff, 0, 0, 0]);
        advance_before(&mut vdp, at(1, 0, 320));
        assert_eq!(
            vdp.peek_status() & COLLISION != 0,
            revision == Revision::Sms2
        );
        // Line one still draws the first pattern row on both chips.
        command(&mut vdp, 0x11, 0xc0);
        vdp.write_data(0x3f);
        assert_eq!(sample(&mut vdp, 1, 1, 0), VideoSignal::Active(0x3f));
    }
}

fn legacy_scene(revision: Revision, r0: u8, r1: u8) -> Vdp {
    let mut vdp = Vdp::with_revision(revision);
    register(&mut vdp, 0, r0);
    register(&mut vdp, 1, r1);
    register(&mut vdp, 2, 0x0f); // Name table at $3C00, including R2 bit 0.
    register(&mut vdp, 3, 0x20); // Graphics I colours at $0800.
    register(&mut vdp, 4, 0);
    register(&mut vdp, 5, 0x7d); // Legacy SAT at $3E80.
    register(&mut vdp, 6, 3); // Sprite patterns at $1800.
    register(&mut vdp, 7, 0xe6);
    vram(&mut vdp, 0x3e80, &[0xd0]);
    vdp
}

// SMS VDP spec, legacy graphics and fixed palette.
#[test]
fn legacy_graphics_i_uses_one_byte_names_and_shared_colours_on_both_sms_revisions() {
    for revision in [Revision::Sms1, Revision::Sms2] {
        let mut vdp = legacy_scene(revision, 0xe0, 0);
        vram(&mut vdp, 0x3c00, &[8, 15, 16]);
        vram(&mut vdp, 8 * 8, &[0x80]);
        vram(&mut vdp, 15 * 8, &[0x80]);
        vram(&mut vdp, 16 * 8, &[0x80]);
        vram(&mut vdp, 0x0801, &[0x20, 0x34]);
        write_bytes(&mut vdp, 3, 0x12, &[0x3f]);
        register(&mut vdp, 8, 12);
        register(&mut vdp, 9, 20);
        register(&mut vdp, 1, 0x40);
        for (x, code) in [(0, 0x08), (1, 0x01), (8, 0x08), (16, 0x0c), (17, 0x10)] {
            assert_eq!(sample(&mut vdp, 1, 0, x), VideoSignal::Active(code));
        }
    }
}

// Single-source Sega decode and GG palette routing (U-0404).
#[test]
fn legacy_gg_text_uses_six_bit_cells_and_the_programmable_upper_palette() {
    let mut vdp = legacy_scene(Revision::GameGear3155377, 0, 0x10);
    vram(&mut vdp, 0x3c28, &[1]); // Row 1 begins at name 40.
    vram(&mut vdp, 0x3c4f, &[2]);
    vram(&mut vdp, 8, &[0x07]); // Only the leftmost six bits are visible.
    vram(&mut vdp, 16, &[0x04]);
    vram(&mut vdp, 0x3e80, &[7, 8, 0, 15, 0xd0]);
    vram(&mut vdp, 0x1800, &[0xff]);
    write_bytes(&mut vdp, 3, 2 * 6, &[0xff, 0x0f]); // Lower bank is ignored.
    write_bytes(&mut vdp, 3, 2 * (16 + 6), &[0x32, 0x01]);
    write_bytes(&mut vdp, 3, 2 * (16 + 14), &[0xa9, 0x08]);
    register(&mut vdp, 1, 0x50);
    for (x, rgb) in [
        (7, 0x132),
        (8, 0x132),
        (13, 0x8a9),
        (14, 0x132),
        (246, 0x132),
        (247, 0x8a9),
        (248, 0x132),
    ] {
        assert_eq!(sample(&mut vdp, 1, 8, x), VideoSignal::ActiveRgb444(rgb));
    }
    assert_eq!(vdp.peek_status() & 0x60, 0);
}

#[test]
fn legacy_graphics_ii_selects_independent_pattern_and_colour_pages() {
    for (r3, r4, second, third) in [(0x7f, 7, 0x10, 0x30), (0x1f, 4, 0x08, 0x08)] {
        let mut vdp = legacy_scene(Revision::Sms2, 2, 0);
        register(&mut vdp, 3, r3);
        register(&mut vdp, 4, r4);
        for row in [0_u16, 8, 16] {
            vram(&mut vdp, 0x3c00 + 32 * row, &[2]);
        }
        for (page, colours) in [(0, 0x23), (0x800, 0x43), (0x1000, 0x53)] {
            vram(
                &mut vdp,
                0x2000 + page + 16,
                &[0, if page == 0x800 { 0x40 } else { 0x80 }],
            );
            vram(&mut vdp, page + 17, &[colours]);
        }
        register(&mut vdp, 1, 0x40);
        assert_eq!(sample(&mut vdp, 1, 1, 0), VideoSignal::Active(0x08));
        if r4 == 7 {
            assert_eq!(sample(&mut vdp, 1, 65, 0), VideoSignal::Active(0x0c));
        }
        assert_eq!(
            sample(&mut vdp, 1, 65, u64::from(r4 == 7)),
            VideoSignal::Active(second)
        );
        assert_eq!(sample(&mut vdp, 1, 129, 0), VideoSignal::Active(third));
    }
}

#[test]
fn legacy_multicolor_uses_the_screen_row_to_select_four_dot_blocks() {
    let mut vdp = legacy_scene(Revision::Sms1, 0, 0x08);
    for row in 0..5 {
        vram(&mut vdp, 0x3c00 + 32 * row, &[2]);
    }
    vram(
        &mut vdp,
        16,
        &[0x20, 0x43, 0x53, 0x63, 0x73, 0x83, 0x93, 0xa3],
    );
    register(&mut vdp, 1, 0x48);
    for (y, x, code) in [
        (0, 3, 0x08),
        (0, 4, 0x01),
        (3, 3, 0x08),
        (4, 0, 0x10),
        (8, 0, 0x30),
        (31, 0, 0x05),
        (32, 0, 0x08),
    ] {
        assert_eq!(sample(&mut vdp, 1, y, x), VideoSignal::Active(code));
    }
}

// U-0406: fifth SAT index, transparent-pattern overlap, and clear on status.
// U-0401: use the SMS status dot and four-dot collision lead provisionally.
#[test]
fn legacy_sprite_overflow_collision_and_magnified_quadrants() {
    let mut vdp = legacy_scene(Revision::Sms2, 8, 3);
    vram(
        &mut vdp,
        0x3e80,
        &[
            9, 44, 3, 0x82, // X=4 after both early shifts. 16x16, zoomed.
            9, 12, 0, 0, // Same X and bits, transparent colour.
            100, 0, 0, 2, // Skipped by the line scan.
            9, 68, 0, 3, 9, 100, 0, 4, 9, 132, 0, 5, // Fifth match, excluded from drawing.
            0xd0,
        ],
    );
    for offset in [0, 8, 17, 25] {
        vram(&mut vdp, 0x1800 + offset, &[0x80]);
    }
    register(&mut vdp, 1, 0x43);
    advance_before(&mut vdp, FIELD);
    vdp.read_status();

    let overflow = at(1, 9, 320);
    advance_before(&mut vdp, overflow);
    assert_eq!(vdp.peek_status(), 0x1f);
    vdp.advance_dot();
    assert_eq!(vdp.read_status(), 0x45);
    assert_eq!(vdp.peek_status(), 0x1f);

    let collision = at(1, 10, 16);
    advance_before(&mut vdp, collision);
    assert_eq!(vdp.peek_status(), 0x1f);
    vdp.advance_dot();
    assert_eq!(vdp.read_status(), 0x3f);
    assert_eq!(sample(&mut vdp, 1, 10, 4), VideoSignal::Active(0x08));
    assert_eq!(vdp.peek_status(), 0x3f); // Second magnified dot relatches.
    assert_eq!(sample(&mut vdp, 1, 10, 5), VideoSignal::Active(0x08));
    assert_eq!(sample(&mut vdp, 1, 10, 20), VideoSignal::Active(0x01));
    assert_eq!(sample(&mut vdp, 1, 10, 60), VideoSignal::Active(0x0c));
    assert_eq!(sample(&mut vdp, 1, 10, 124), VideoSignal::Active(0x01));
    assert_eq!(sample(&mut vdp, 1, 12, 20), VideoSignal::Active(0x08));
    assert_eq!(sample(&mut vdp, 1, 26, 4), VideoSignal::Active(0x08));
    assert_eq!(sample(&mut vdp, 1, 28, 20), VideoSignal::Active(0x08));
}

// U-0406: on GG the legacy fifth sprite sets overflow at the line event
// and overlapping pattern bits set collision on the source pixel.
#[test]
fn legacy_gg_sprites_use_source_pixel_collision_and_upper_cram() {
    let mut vdp = legacy_scene(Revision::GameGear3155377, 0, 0);
    vram(
        &mut vdp,
        0x3e80,
        &[
            9, 48, 0, 2, 9, 48, 0, 0, 9, 56, 0, 3, 9, 64, 0, 4, 9, 72, 0, 5, 0xd0,
        ],
    );
    vram(&mut vdp, 0x1800, &[0x80]);
    write_bytes(&mut vdp, 3, 2 * (16 + 2), &[0x32, 0x01]);
    write_bytes(&mut vdp, 3, 2 * (16 + 6), &[0xa9, 0x08]);
    register(&mut vdp, 1, 0x40);
    advance_before(&mut vdp, FIELD);
    vdp.read_status();

    advance_before(&mut vdp, at(1, 9, 318));
    assert_eq!(vdp.peek_status(), 0x10);
    vdp.advance_dot();
    assert_eq!(vdp.read_status(), 0x44);

    advance_before(
        &mut vdp,
        at(1, 10, u64::from(super::render::FIRST_X_DOT + 48)),
    );
    assert_eq!(vdp.peek_status(), 0x10);
    assert_eq!(
        sample(&mut vdp, 1, 10, 48),
        VideoSignal::ActiveRgb444(0x132)
    );
    assert_eq!(vdp.read_status(), 0x30);
    assert_eq!(
        sample(&mut vdp, 1, 10, 72),
        VideoSignal::ActiveRgb444(0x8a9)
    );
}

// U-0401: mode bits share the per-chip line event provisionally. The
// outgoing line has already latched when a coincident CPU strobe executes.
#[test]
fn legacy_switches_with_mode4_at_the_line_latch() {
    for (late, first_legacy) in [(false, 31), (true, 32)] {
        let mut vdp = scene();
        register(&mut vdp, 7, 0x26);
        advance_before(&mut vdp, at(1, 30, 317) + u64::from(late));
        register(&mut vdp, 0, 0);
        if late {
            assert_eq!(sample(&mut vdp, 1, 31, 0), VideoSignal::Active(0x10));
        }
        assert_eq!(
            sample(&mut vdp, 1, first_legacy, 0),
            VideoSignal::Active(0x01)
        );
        register(&mut vdp, 0, 4);
        assert_eq!(
            sample(&mut vdp, 1, first_legacy, 1),
            VideoSignal::Active(0x01)
        );
        assert_eq!(
            sample(&mut vdp, 1, first_legacy + 1, 0),
            VideoSignal::Active(0x10)
        );
    }
}

#[test]
fn mixed_legacy_mode_selection_is_blank() {
    let mut vdp = legacy_scene(Revision::Sms2, 2, 0x50);
    assert_eq!(sample(&mut vdp, 1, 0, 0), VideoSignal::Blank);
}

#[test]
fn legacy_file_migration_uses_the_locked_v1_layout() {
    assert_eq!(
        top_state::file::layout::<ScalarsV1>(),
        0x3d36_7660_2fe8_492c
    );
}

// VDP spec § raster counters, switched SMS2 and Bock's SMS1/SMS2 runs.
#[test]
fn pal_v_counter_reads_every_line_and_wraps_at_the_v_advance_dot() {
    for (revision, mode, ranges) in [
        (Revision::Sms1, 0x10, &[0x00..=0xf2, 0xba..=0xff][..]),
        (Revision::Sms1, 0x08, &[0x00..=0xf2, 0xba..=0xff][..]),
        (Revision::Sms2, 0x00, &[0x00..=0xf2, 0xba..=0xff][..]),
        (Revision::Sms2, 0x10, &[0x00..=0xff, 0..=2, 0xca..=0xff]),
        (Revision::Sms2, 0x08, &[0x00..=0xff, 0..=0x0a, 0xd2..=0xff]),
    ] {
        let mut vdp = Vdp::with_config(Config::new(revision, true));
        register(&mut vdp, 0, 0x06);
        register(&mut vdp, 1, mode);
        let expected = ranges.iter().cloned().flatten();
        assert_eq!(expected.clone().count(), 313);
        for (line, value) in (0u64..).zip(expected) {
            advance_before(&mut vdp, line * LINE + 1);
            assert_eq!(
                vdp.read_v_counter(),
                value,
                "{revision:?}, mode {mode}, line {line}"
            );
        }

        let wrap = 312 * LINE + 318 * 30;
        advance_before(&mut vdp, wrap);
        assert_eq!(vdp.read_v_counter(), 0xff);
        vdp.advance_dot();
        assert_eq!(vdp.read_v_counter(), 0);
        advance_before(&mut vdp, 3_211_380 + LINE + 1);
        assert_eq!(vdp.read_v_counter(), 1);
    }
}

// Single-source Mode 4 IRQ window and project-selected dot phases (U-0401).
#[test]
fn pal_frame_and_line_irq_follow_each_active_height() {
    const PAL_FIELD: u64 = 3_211_380;
    for (revision, mode, height) in [
        (Revision::Sms1, 0x08, 192),
        (Revision::Sms2, 0x00, 192),
        (Revision::Sms2, 0x10, 224),
        (Revision::Sms2, 0x08, 240),
    ] {
        let vdp = |r0, r1: u8| {
            let mut vdp = Vdp::with_config(Config::new(revision, true));
            register(&mut vdp, 0, r0);
            register(&mut vdp, 1, r1 | mode);
            assert_eq!(vdp.height(), height);
            vdp
        };

        let mut frame = vdp(0x06, 0x20);
        for field in 0..2 {
            let at = field * PAL_FIELD + u64::from(height) * LINE;
            advance_before(&mut frame, at + 316 * 30);
            assert!(!frame.irq_asserted());
            frame.advance_dot();
            assert!(frame.irq_asserted());
            advance_before(&mut frame, at + 320 * 30);
            assert_eq!(frame.peek_status() & FRAME, 0);
            frame.advance_dot();
            assert_eq!(frame.read_status() & FRAME, FRAME);
        }

        let last = height - u16::from(revision == Revision::Sms1);
        for (line, fires) in [(last, true), (last + 1, false)] {
            let mut irq = vdp(0x16, 0);
            register(&mut irq, 10, u8::try_from(line).unwrap());
            advance_before(&mut irq, PAL_FIELD);
            irq.read_status();
            let at = PAL_FIELD + u64::from(line) * LINE + 317 * 30;
            advance_before(&mut irq, at);
            assert!(!irq.irq_asserted());
            irq.advance_dot();
            assert_eq!(irq.irq_asserted(), fires);
        }
    }
}

#[test]
fn pal_240_renders_active_border_blanking_and_sync_through_field_wrap() {
    let config = Config::new(Revision::Sms2, true);
    let mut vdp = Vdp::with_config(config);
    register(&mut vdp, 0, 0x06);
    register(&mut vdp, 1, 0x08);
    let mut field = VideoFrame::with_config(1, config);
    capture_until(&mut vdp, &mut field, 2 * 3_211_380);

    for (line, signal) in [
        (0, VideoSignal::Active(0)),
        (239, VideoSignal::Active(0)),
        (240, VideoSignal::Border(0)),
        (263, VideoSignal::Border(0)),
        (264, VideoSignal::Blank),
        (267, VideoSignal::Sync),
        (270, VideoSignal::Blank),
        (283, VideoSignal::Border(0)),
        (312, VideoSignal::Border(0)),
    ] {
        assert_eq!(field.row(line).unwrap()[0], Some(signal), "line {line}");
    }
    assert!(field.row(313).is_none());
}

mod sega_legacy_golden;
