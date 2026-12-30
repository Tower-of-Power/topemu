// SPDX-License-Identifier: MPL-2.0
//! Authored electrical and packet fixtures, single-source comparisons.
//! None of these fixtures establishes the production reset circuit.
use crate::{
    Board, Config, Fault, PicWiring, Zeus1,
    input::{
        BLOCK, COIN1, Cabinet, HIGH_KICK, HIGH_PUNCH, LOW_KICK, LOW_PUNCH, RIGHT, RUN, SERVICE,
        SLAM, START, TEST, UP,
    },
};
use alloc::{sync::Arc, vec, vec::Vec};
use top_adsp21xx::Cycle;
use top_state::StateError;
use top_tms320c3x::Boundary;

const IO: u32 = 0x99_0000;
const PAGE: u32 = 0x80_0000;
const SCREEN: u32 = 0x22_fcff;
const SOLID: u32 = 0xc_0000;

fn audio_rom(words: &[u32]) -> Arc<[u8]> {
    let count = words.len().max(1).div_ceil(8);
    let mut image = vec![0xff; count * 64];
    for slot in image.chunks_exact_mut(8) {
        slot[0] = 0;
        slot[2] = 0;
        slot[4] = 0;
    }
    for (slot, word) in image.chunks_exact_mut(8).zip(words) {
        let [_, hi, mid, lo] = word.to_be_bytes();
        [slot[0], slot[2], slot[4]] = [hi, mid, lo];
    }
    image[6] = u8::try_from(count - 1).unwrap();
    image.into()
}

fn fixture(config: Config, pm: &[u32], pic: &[u16]) -> Board {
    let rom = [
        0x0860_0123_u32,
        0x0c80_0000,
        0x1520_0010,
        0x60a0_0003,
        0x0c80_0000,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect::<Vec<_>>();
    let mut board = Board::new(config, rom.into(), audio_rom(pm), Arc::from([]), pic).unwrap();
    write(&mut board, 0, 0xa0_0000);
    board
}

fn write(board: &mut Board, address: u32, value: u32) {
    assert!(board.bus_mut().write(address, value, u32::MAX));
}

fn reg(video: &mut Zeus1, offset: u16, value: u32) {
    assert!(video.write(offset, value, u32::MAX));
}

fn wide(video: &mut Zeus1) {
    reg(video, 0x81, SCREEN >> 16);
    reg(video, 0x80, SCREEN);
    assert_eq!(video.read(0x80), SCREEN);
}

fn enqueue(video: &mut Zeus1, words: &[u32]) {
    for &word in words {
        reg(video, 0xe0, word);
    }
}

fn drain(video: &mut Zeus1) {
    for _ in 0..200_000 {
        assert_eq!(video.fault(), Fault::None);
        if !video.busy() {
            return;
        }
        let _ = video.clock();
    }
    panic!("unfinished packet {:?}", video.packet());
}

fn send(video: &mut Zeus1, words: &[u32]) {
    enqueue(video, words);
    drain(video);
}

fn pair(video: &mut Zeus1, address: u32, words: [u32; 2], control: u32) {
    reg(video, 0xb6, control | 0x0200_0000);
    reg(video, 0xb4, address);
    reg(video, 0xb0, words[0]);
    reg(video, 0xb2, words[1]);
}

#[test]
fn external_vector_to_rom_and_ram_store() {
    let mut board = fixture(Config::default(), &[], &[]);
    assert_eq!(board.bus().peek(0xa0_0000), 0x0860_0123);
    write(&mut board, 0xa0_0000, 0);
    assert_eq!(board.bus().peek(0xff_ffff), u32::MAX);
    let mut first = None;
    for _ in 0..512 {
        if let Some(Boundary::Instruction { pc, .. }) = board.clock().cpu {
            first.get_or_insert(pc);
        }
        if board.bus().peek(16) == 0x123 {
            break;
        }
    }
    assert_eq!(first, Some(0xa0_0000));
    assert_eq!(board.bus().peek(16), 0x123);
    write(&mut board, 0x41_ffff, 0x1122_3344);
    assert!(board.bus_mut().write(0x41_ffff, 0xaa00_bb00, 0xff00_ff00));
    assert_eq!(board.bus().peek(0x41_ffff), 0xaa22_bb44);
    assert_eq!(board.bus().peek(0x42_0000), u32::MAX);
}

#[test]
fn on_chip_loader_uses_its_own_vector() {
    let mut board = Board::new(
        Config::default(),
        Arc::from([]),
        audio_rom(&[]),
        Arc::from([1, 0x0860_0035, 0x0c80_0000, 0x0c80_0000, 0x0c80_0000]),
        &[],
    )
    .unwrap();
    for _ in 0..32 {
        if let Some(Boundary::Instruction { pc, .. }) = board.clock().cpu {
            assert_eq!(pc, 1);
            assert_eq!(board.cpu().registers().low[0], 0x35);
            return;
        }
    }
    panic!("loader did not issue");
}

#[test]
fn staging_trigger_masks_and_raw_column_carry() {
    let mut video = Zeus1::default();
    reg(&mut video, 0xe1, 0x1700);
    assert_eq!(video.occupancy(), 0);
    reg(&mut video, 0xe0, 0x2345);
    drain(&mut video);
    assert_eq!(video.read(0), 0x2345);
    wide(&mut video);
    pair(&mut video, 0x1ff, [0x1234_5678, 0x4321_8765], 0x80f2_0000);
    assert_eq!(video.read(0xb4), 0x200);
    for lane in 0..4 {
        let select = 0x8000_0000 | (1 << (lane + 20));
        pair(&mut video, 0x1ff, [0; 2], select);
        reg(&mut video, 0xb6, 0x8001_0000);
        reg(&mut video, 0xb4, 0x1ff);
        let packed = u64::from(video.read(0xb0)) | (u64::from(video.read(0xb2)) << 32);
        assert_eq!(packed, 0x4321_8765_1234_5678 & !(0xffff_u64 << (lane * 16)));
        pair(&mut video, 0x1ff, [0x1234_5678, 0x4321_8765], select);
    }
    reg(&mut video, 0xb6, 0x80f0_0000);
    reg(&mut video, 0xb4, 0);
    reg(&mut video, 0xb2, 0x3333_4444);
    assert_eq!(video.pixel(0, 0, 0), [0, 0]);
    reg(&mut video, 0xb0, 0x1111_2222);
    assert_eq!(video.pixel(0, 0, 0), [0x2222, 0x4444]);
    assert_eq!(video.pixel(0, 1, 0), [0x1111, 0x3333]);
}

#[test]
fn scanout_base_switch_between_adjacent_dots_and_independent_sync() {
    let mut board = fixture(Config::default(), &[], &[]);
    let video = &mut board.bus.video;
    wide(video);
    pair(video, 0, [0x0002_0001, 0], 0x80f0_0000);
    pair(video, PAGE, [0x0004_0003, 0], 0x80f0_0000);
    reg(video, 0xc6, 4 << 16);
    reg(video, 0xc8, 2 << 16);
    reg(video, 0xca, 3 << 16);
    assert_eq!(video.extent(), [2, 1]);
    let mut visible = Vec::new();
    let mut pulse = Vec::new();
    for tick in 1..=90 {
        let out = board.clock();
        let video = &mut board.bus.video;
        if let Some(dot) = out.dot {
            if let Some(value) = dot.colour {
                visible.push(value);
                reg(video, 0xcc, PAGE);
            }
            if dot.y == 1 {
                assert_ne!(video.read(0xf4) & 0x800, 0);
            }
        }
        if video.interrupts() & 1 != 0 {
            pulse.push(tick);
        }
    }
    assert_eq!(visible, [1, 4]);
    assert_eq!(pulse, [58, 59]);
}

fn coord(x: i16, y: i16) -> u32 {
    u32::from(u16::from_le_bytes(x.to_le_bytes()))
        | (u32::from(u16::from_le_bytes(y.to_le_bytes())) << 16)
}

fn fill(video: &mut Zeus1, colour: u16) {
    // All four corners and the draw trigger travel through the FIFO.
    send(
        video,
        &[
            0x1700_0000 | u32::from(colour),
            0x1808_0000,
            coord(190, 118),
            0x180a_0000,
            coord(210, 118),
            0x180c_0000,
            coord(210, 138),
            0x180e_0000,
            coord(190, 138),
            0x1760_0001,
        ],
    );
}

fn transform(video: &mut Zeus1) {
    send(
        video,
        &[0x1c00_0000, 0x4000, 0x4000, 0x4000_0000, 0, 0, 0, 0],
    );
}

fn quad(depth: u16, control: u32) -> [u32; 10] {
    let z = u32::from(depth) * 4;
    [
        0x25ff_0000,
        coord(-4, -4),
        z,
        coord(4, -4),
        z,
        coord(4, 4),
        z,
        coord(-4, 4),
        z,
        control,
    ]
}

#[test]
fn fifo_solid_depth_equal_inhibit_and_weighted_overlap() {
    let mut video = Zeus1::default();
    wide(&mut video);
    reg(&mut video, 0x84, 0x80);
    fill(&mut video, 0x1f);
    assert_eq!(video.pixel(PAGE, 210, 138), [0x1f, 0x7fff]);
    assert_eq!(video.pixel(PAGE, 211, 138), [0, 0]);
    assert_eq!(video.pixel(0, 200, 128), [0, 0]);
    transform(&mut video);
    reg(&mut video, 4, 0x200);
    reg(&mut video, 0, 0x7c00);
    send(&mut video, &quad(64, SOLID));
    assert_eq!(video.pixel(PAGE, 200, 128), [0x7c00, 64]);
    reg(&mut video, 0, 0x3e0);
    send(&mut video, &quad(65, SOLID));
    assert_eq!(video.pixel(PAGE, 200, 128), [0x7c00, 64]);
    reg(&mut video, 0x4e, 0x4080);
    reg(&mut video, 0x5c, 0xc9b7_8800);
    send(&mut video, &quad(64, SOLID));
    assert_eq!(video.pixel(PAGE, 200, 128), [0x3de0, 64]);
    reg(&mut video, 4, 0);
    reg(&mut video, 0x4e, 0xff);
    reg(&mut video, 0x5c, 0x40b6_8800);
    send(&mut video, &quad(63, SOLID));
    assert_eq!(video.pixel(PAGE, 200, 128), [0x3fe0, 64]);
}

#[test]
fn texture_palette_key_and_triangle() {
    let mut video = Zeus1::default();
    wide(&mut video);
    fill(&mut video, 0);
    transform(&mut video);
    reg(&mut video, 4, 0x200);
    reg(&mut video, 6, 1);
    pair(&mut video, 8, [0x7c00_001f, 0x03e0], 0xf0_0000);
    send(&mut video, &[0xc040, 8]);
    let mut triangle = quad(64, 0x0101_0000);
    triangle[7] = triangle[5];
    send(&mut video, &triangle);
    assert_eq!(video.pixel(0, 203, 126), [0, 0x7fff]);
    pair(&mut video, 0, [0x21, 0], 0xf0_0000);
    send(&mut video, &triangle);
    assert_eq!(video.pixel(0, 203, 126), [0x7c00, 64]);
    assert_eq!(video.pixel(0, 196, 131), [0, 0x7fff]);
    let wave = &video.wave;
    assert_eq!(wave.sample(0x1_0000, 8, 0, [128, 0]), Some([127, 127, 0]));
    assert_eq!(
        wave.sample(0x1_0000, 8, 0x1_0000, [384, 0]),
        Some([0, 255, 0])
    );
    assert_eq!(wave.sample(0x1_0000, 8, 0x1_0000, [385, 0]), None);
}

#[test]
fn chained_model_and_exhausted_record() {
    let mut video = Zeus1::default();
    wide(&mut video);
    pair(&mut video, 1, [0x0c00_8000, 0x0100_0003], 0xf0_0000);
    pair(&mut video, 3, [0x1900_0000, 0x3234_7890], 0xf0_0000);
    pair(&mut video, 4, [0x0800_0000, 0], 0xf0_0000);
    send(&mut video, &[0x6700_0000, 1, 0]);
    assert_eq!(video.read(0), 0x3234_7890);
    assert_eq!(video.list_position(), (5, 0));
    pair(&mut video, 5, [0x25ff_0000, SOLID], 0xf0_0000);
    enqueue(&mut video, &[0x8000, 5, 0x1300_0000]);
    for _ in 0..4 {
        let _ = video.clock();
    }
    assert_eq!(video.fault(), Fault::TruncatedModel);
    assert_eq!(video.packet(), [0x25ff_0000, SOLID]);
}

#[test]
fn producer_stalls_once_and_empty_is_separate_from_raster_completion() {
    let mut video = Zeus1::default();
    wide(&mut video);
    reg(&mut video, 0x80, SCREEN | 0x0200_0000);
    assert_eq!(video.interrupts(), 4);
    enqueue(&mut video, &[0; 16]);
    assert!(!video.write(0xe0, 0x1700_00ab, u32::MAX));
    let _ = video.clock();
    reg(&mut video, 0xe0, 0x1700_00ab);
    drain(&mut video);
    assert_eq!(video.read(0), 0xab);
    reg(&mut video, 0xe0, 0x1808_0000);
    let _ = video.clock();
    assert_eq!(video.interrupts(), 0);
    enqueue(
        &mut video,
        &[
            0,
            0x180a_0000,
            8,
            0x180c_0000,
            coord(8, 8),
            0x180e_0000,
            coord(0, 8),
            0x1760_0001,
        ],
    );
    for _ in 0..8 {
        let _ = video.clock();
    }
    assert!(video.busy());
    assert_eq!(video.interrupts(), 4);
    drain(&mut video);
    assert_eq!(video.pixel(0, 8, 8), [0xab, 0x7fff]);
}

#[test]
fn cabinet_enable_extra_harness_and_retained_arm() {
    let mut board = fixture(
        Config {
            io_enabled: false,
            watchdog_ticks: 10,
            ..Config::default()
        },
        &[],
        &[],
    );
    *board.bus_mut().cabinet() = Cabinet {
        players: [
            UP | HIGH_KICK | LOW_PUNCH | RUN | START,
            RIGHT | HIGH_PUNCH | BLOCK | LOW_KICK | START,
        ],
        dips: [0x12, 0x34],
        system: COIN1 | TEST | SERVICE | SLAM,
    };
    assert_eq!(board.bus().peek(IO), 0x2001);
    write(&mut board, IO, 0xe2);
    assert_eq!(board.bus().peek(IO), 0xedcb);
    assert_eq!(board.bus().peek(IO + 1), 0xff82);
    assert_eq!(board.bus().peek(IO + 2), 0xc7be);
    assert_eq!(board.bus().peek(IO + 3), 0xffda);
    let at = 0x9f_7fff;
    write(&mut board, 0x9f_8000, 0);
    write(&mut board, at, 0x44);
    write(&mut board, 0x8d_0002, 1);
    write(&mut board, at, 0x55);
    assert_eq!(board.bus().peek(at), 0xffff_ff00);
    write(&mut board, 0x9f_8000, 1);
    write(&mut board, at, 0x66);
    write(&mut board, at, 0x77);
    for _ in 0..9 {
        assert!(!board.clock().watchdog);
    }
    write(&mut board, 0x9e_0000, 0);
    for _ in 0..9 {
        assert!(!board.clock().watchdog);
    }
    assert!(board.clock().watchdog);
    assert_eq!(board.bus().peek(0x8d_0003), 1);
    let mut next = fixture(Config::default(), &[], &[]);
    assert!(next.bus_mut().load_cmos(board.bus().cmos()));
    assert!(!next.bus_mut().load_cmos(&[0]));
    assert_eq!(next.bus().peek(at), 0xffff_ff66);
}

#[test]
fn pic_firmware_samples_request_and_drives_ready() {
    let mut pic = vec![0; 2048];
    // Reset jump, drive B, make RC1 output, wait for RC0, copy RA to
    // B, assert RC1 and sleep. No identity bytes or clock service.
    pic[2047] = 0xa00;
    pic[..11].copy_from_slice(&[
        0xc00, 0x006, 0xcfd, 0x007, 0x707, 0xa04, 0x205, 0x026, 0xc02, 0x027, 0x003,
    ]);
    let config = Config {
        pic: PicWiring::Diagnostic {
            oscillator_hz: 12_000_000,
        },
        ..Config::default()
    };
    let mut board = fixture(config, &[], &pic);
    write(&mut board, IO + 12, 0xb);
    for _ in 0..400 {
        board.clock();
    }
    assert_eq!(board.bus().peek(IO + 13), 0);
    write(&mut board, IO + 12, 0x1b);
    for _ in 0..400 {
        board.clock();
    }
    assert_eq!(board.bus().peek(IO + 13), 0x10b);
    assert!(board.bus().pic().state().sleeping);
}

#[test]
fn dsp_executes_command_reply_and_independent_acks() {
    // Read 0400 to AX0, post to 0401, ACK at 0400, then IDLE.
    let mut board = fixture(
        Config::default(),
        &[0x80_4000, 0x90_4010, 0x90_4000, 0x02_8000],
        &[],
    );
    assert_eq!(board.bus().peek(IO + 10), 0x88);
    write(&mut board, IO + 15, 0x41);
    write(&mut board, IO + 9, 0x4321);
    assert_eq!(board.bus().peek(IO + 10), 8);
    let mut trace = Vec::new();
    for _ in 0..400 {
        let out = board.clock();
        assert_eq!(out.audio, None);
        if let Some(Cycle::Instruction(pc)) = out.dsp {
            trace.push((pc, board.bus().peek(IO + 10)));
        }
    }
    assert_eq!(trace, [(0, 8), (1, 0x48), (2, 0xc8), (3, 0xc8)]);
    assert!(board.bus().io_irq());
    assert_eq!(board.bus().peek(IO + 11), 0x4321);
    assert_eq!(board.bus().peek(IO + 11), 0x4321);
    write(&mut board, IO + 11, 0);
    assert!(!board.bus().io_irq());
    assert_eq!(board.bus().peek(IO + 10), 0x88);
    write(&mut board, IO + 8, 0);
    write(&mut board, IO + 9, 1);
    assert_eq!(board.bus().peek(IO + 10), 0x88);
}

fn stereo() -> Board {
    // Internal SPORT1 clock, sixteen bits per word, divider 7.
    let mut program = Vec::new();
    for (address, value) in [(0x3ff1, 7), (0x3ff2, 0x400f), (0x3fff, 0x800)] {
        program.extend([0x40_0000 | (value << 4), 0x90_0000 | (address << 4)]);
    }
    for value in [0x8001, 0x1234] {
        program.extend([0x40_0000 | (value << 4), 0x0d_0cb0]);
    }
    program.push(0x02_8000);
    fixture(Config::default(), &program, &[])
}

#[test]
fn mid_word_and_partial_transform_restore_match_continuous_execution() {
    let mut board = stereo();
    for _ in 0..1500 {
        assert_eq!(board.clock().audio, None);
    }
    assert_eq!(board.bus.sound.first, Some(-32767));
    wide(&mut board.bus.video);
    enqueue(&mut board.bus.video, &[0x1c00_0000, 0x4000, 0x4000]);
    for _ in 0..5 {
        board.clock();
    }
    assert_eq!(board.bus().video().packet().len(), 3);
    let cut = board.checkpoint();
    let run = |machine: &mut Board| {
        enqueue(&mut machine.bus.video, &[0x4000_0000, 0, 0, 0, 0]);
        reg(&mut machine.bus.video, 4, 0xa00);
        reg(&mut machine.bus.video, 0, 0x1234);
        enqueue(&mut machine.bus.video, &quad(64, SOLID));
        (0..1000).map(|_| machine.clock()).collect::<Vec<_>>()
    };
    let trace = run(&mut board);
    let frames = trace
        .iter()
        .filter_map(|edge| edge.audio)
        .collect::<Vec<_>>();
    assert_eq!(frames, [[-32767, 0x1234]]);
    assert_eq!(board.bus().video().pixel(0, 200, 128), [0x1234, 64]);
    let final_state = board.checkpoint();
    let mut restored = stereo();
    restored.restore(&cut).unwrap();
    assert_eq!(trace, run(&mut restored));
    assert_eq!(final_state, restored.checkpoint());
}

#[test]
fn checkpoint_mid_raster_rejects_truncation_and_wrong_media_atomically() {
    let mut board = fixture(Config::default(), &[], &[]);
    let video = &mut board.bus.video;
    wide(video);
    reg(video, 0, 0x1234);
    reg(video, 0x0a, 31);
    reg(video, 0x0c, coord(31, 31));
    reg(video, 0x0e, coord(0, 31));
    reg(video, 0x60, 1);
    for _ in 0..50 {
        board.clock();
    }
    assert_eq!(board.bus().video().pixel(0, 0, 0), [0x1234, 0x7fff]);
    assert_eq!(board.bus().video().pixel(0, 31, 31), [0, 0]);
    let cut = board.checkpoint();
    let mut other = fixture(Config::default(), &[0x02_8000], &[]);
    assert_eq!(other.restore(&cut), Err(StateError::Identity));
    for _ in 0..1100 {
        board.clock();
    }
    assert_eq!(board.bus().video().pixel(0, 31, 31), [0x1234, 0x7fff]);
    let end = board.checkpoint();
    assert_eq!(
        board.restore(&cut[..cut.len() - 1]),
        Err(StateError::Layout)
    );
    assert_eq!(board.checkpoint(), end);
    board.restore(&cut).unwrap();
    for _ in 0..1100 {
        board.clock();
    }
    assert_eq!(board.checkpoint(), end);
}

#[test]
fn model_clips_a_near_vertex_and_latches_light_before_next_packet() {
    let mut video = Zeus1::default();
    wide(&mut video);
    transform(&mut video);
    reg(&mut video, 4, 0xa00);
    reg(&mut video, 0, 0x55aa);
    send(&mut video, &[0x2300_ffff, coord(1, -2)]);
    let direct = quad(64, SOLID);
    let mut record = [0; 14];
    record[0] = direct[0];
    record[1] = SOLID;
    record[2..10].copy_from_slice(&direct[1..9]);
    record[5] = 0; // second vertex behind the near plane
    record[10..].copy_from_slice(&[1, 2, 3, 4]);
    for (index, words) in record.chunks_exact(2).enumerate() {
        pair(
            &mut video,
            0x100 + u32::try_from(index).unwrap(),
            [words[0], words[1]],
            0xf0_0000,
        );
    }
    send(&mut video, &[0x6700_0000, 0x0600_0100, 0, 0x1700_001a]);
    assert_eq!(video.lighting(), ([1, -2, -1], [1, 2, 3, 4]));
    assert_eq!(video.read(0), 0x1a);
    assert_eq!(video.pixel(0, 198, 130), [0x55aa, 64]);
}

#[test]
fn textured_quad_interpolates_across_both_tile_shapes() {
    let mut video = Zeus1::default();
    wide(&mut video);
    transform(&mut video);
    reg(&mut video, 4, 0xa00);
    pair(&mut video, 16, [0x001f_0000, 0x03e0], 0xf0_0000);
    send(&mut video, &[0xc040, 16]);
    for (descriptor, tile_width) in [(0x21, 4), (0x22, 2), (1, 8), (2, 4)] {
        reg(&mut video, 6, descriptor);
        pair(&mut video, 0, [0x0101_0101; 2], 0xf0_0000);
        pair(&mut video, 1, [0x0202_0202; 2], 0xf0_0000);
        let mut sprite = quad(64, 0x0100_0000);
        // The quad is sixteen pixels wide, U goes from 0 to 16.
        sprite[4] |= 0x10_0000;
        sprite[6] |= 0x10_0000;
        send(&mut video, &sprite);
        assert_eq!(video.pixel(0, 192, 128), [0x1f, 64]);
        assert_eq!(video.pixel(0, 192 + tile_width, 128), [0x3e0, 64]);
    }
}

#[test]
fn unresolved_clear_keeps_its_packet_and_following_marker() {
    let mut video = Zeus1::default();
    wide(&mut video);
    enqueue(&mut video, &[0x2500_0000, 0, 0, 0, 0x1700_0007]);
    for _ in 0..16 {
        let _ = video.clock();
    }
    assert_eq!(video.fault(), Fault::ShortPrimitive);
    assert_eq!(video.packet(), [0x2500_0000, 0, 0, 0]);
    assert_eq!(video.occupancy(), 1);
    assert_eq!(video.read(0), 0);
}

#[test]
fn narrow_display_upper_half_is_inert_until_commit() {
    let mut video = Zeus1::default();
    wide(&mut video);
    pair(&mut video, 0, [0x0002_0001, 0], 0x80f0_0000);
    pair(&mut video, PAGE, [0x0004_0003, 0], 0x80f0_0000);
    reg(&mut video, 0xc6, 4 << 16);
    reg(&mut video, 0x80, 0);
    reg(&mut video, 0xcd, 0x80);
    let dot = |gpu: &mut Zeus1| (0..8).find_map(|_| gpu.clock()).unwrap().colour;
    assert_eq!(dot(&mut video), Some(1));
    reg(&mut video, 0xcc, 0);
    assert_eq!(dot(&mut video), Some(4));
}
