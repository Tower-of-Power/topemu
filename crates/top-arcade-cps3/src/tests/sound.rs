// SPDX-License-Identifier: MPL-2.0
use super::*;

fn voice(p: &mut Program, n: u32, start: u16, end: u16, step: u16, gains: u32) {
    let a = PCM + n * 32;
    p.long(a + 4, (u32::from(start) << 16) | 0x40);
    p.word(a + 12, step);
    p.long(a + 20, (u32::from(end) << 16) | 0x40);
    p.long(a + 24, (u32::from(end) << 16) | 0x40);
    p.long(a + 28, gains);
}

fn pcm(b: &mut Board, ticks: u64) -> Vec<[i32; 2]> {
    let mut frames = Vec::new();
    b.advance(ticks, |_, e| {
        if let Event::Pcm(v) = e {
            frames.push(v);
        }
    });
    frames
}

#[test]
fn all_voices_hold_signed_samples_mix_and_saturate_at_the_dac() {
    let mut p = Program::new();
    for n in 0..16_u16 {
        voice(&mut p, u32::from(n), n, 16, 0, 0x7fff_8000);
    }
    p.word(PCM + 512, 65535);
    p.read(PCM + 512, 1, 0);
    let mut b = p.board(pair(&[128; 16]));
    let mut raw = Vec::new();
    let mut output = Vec::new();
    b.advance(175_000, |at, e| match e {
        Event::Pcm(value) => raw.push((at, value)),
        Event::Audio(value) => output.push(value),
        _ => (),
    });
    assert_eq!(raw.len(), 37);
    assert_eq!(output.len(), 47); // The sample at exactly 1 ms belongs to the next cut.
    assert_eq!(raw[0].0, 1152 * u64::from(GRID_HZ) / u64::from(CRYSTAL_HZ));
    assert_eq!(raw.last().unwrap().1, [-2048 * 32767, 2048 * 32768]);
    assert_eq!(output.last(), Some(&[i16::MIN, i16::MAX]));
    assert_eq!(result(&b, 0), u32::MAX);
    assert_eq!(
        trace(&mut b, 1),
        [(175_000, Event::Audio([i16::MIN, i16::MAX]))]
    );
}

#[test]
fn voice_steps_byte_order_exclusive_end_and_overshoot_survive_restore() {
    let mut p = Program::new();
    voice(&mut p, 0, 0, 4, 0x800, 0x0001_0000);
    voice(&mut p, 1, 0, 4, 0x2800, 0x0000_0001);
    p.word(PCM + 32 + 10, 1);
    p.word(PCM + 32 + 14, 1);
    p.word(PCM + 32 + 18, 0x40);
    p.word(PCM + 512, 3);
    p.word(PCM + 512, 3);
    let mut b = p.board(pair(&[2, 1, 0xfc, 3]));
    let mut first = pcm(&mut b, 10_000);
    assert_eq!(first, [[1, 1], [1, 3]]);
    b = replay(b, 4500);
    first.extend(pcm(&mut b, 33_000));
    // The replay consumed sample three. The second voice visits
    // 0,2,2,1,1,3,3,2,2,1 with its half-byte carry.
    assert_eq!(
        &first[2..9],
        &[[2, 2], [3, 2], [3, -4], [-4, -4], [-4, 3], [0, 3], [0, 2]]
    );
    assert_eq!(b.audio.read(513, 255), 3);
}

#[test]
fn holding_gate_does_not_restart_a_stopped_voice_but_a_new_edge_does() {
    let mut p = Program::new();
    voice(&mut p, 0, 0, 1, 0x1000, 0x0002_0000);
    p.word(PCM + 512, 1);
    p.pause(700);
    p.word(PCM + 512, 1);
    p.pause(700);
    p.word(PCM + 512, 0);
    p.word(PCM + 512, 1);
    let mut b = p.board(pair(&[0, 7]));
    let v = pcm(&mut b, 80_000);
    assert_eq!(v.iter().filter(|&&s| s == [14, 0]).count(), 2);
    assert_eq!(v.last(), Some(&[0, 0]));
}

#[test]
fn board_events_match_the_loop_that_visits_every_tick() {
    let mut p = Program::new();
    for n in 0..3_u16 {
        voice(
            &mut p,
            u32::from(n),
            0,
            8 + n,
            0x700 + 0x300 * n,
            0x7000_9000,
        );
        p.word(PCM + u32::from(n) * 32 + 10, 1);
        p.word(PCM + u32::from(n) * 32 + 18, 0x40);
    }
    p.word(PCM + 512, 7);
    p.long(PPU + 0xa0, 0x20_0000);
    p.word(PPU + 0xac, 600);
    p.word(PPU + 0xae, 2);
    let board = p.board(pair(&[2, 130, 0xfc, 3, 90, 200, 7, 1, 60, 255, 128]));
    let mut m = synced(board);
    let mut slot = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut slot).unwrap();
    // Past the first vertical blank and onto every alignment of the cut.
    for ticks in [2_750_000, 40_000, 40_001, 40_003, 40_006, 3645, 3646] {
        load(&mut m, &mut slot).unwrap();
        let mut expected = Vec::new();
        m.sys.video.begin();
        for _ in 0..ticks {
            m.sys.step(&mut |at, e| expected.push((at, e)));
        }
        m.sys.video.draw();
        let reference = digest(&m.sys);
        load(&mut m, &mut slot).unwrap();
        assert!(trace(&mut m.sys, ticks) == expected, "{ticks} ticks");
        assert_eq!(digest(&m.sys), reference, "{ticks} ticks");
    }
}
