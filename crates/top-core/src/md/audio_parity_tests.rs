// SPDX-License-Identifier: MPL-2.0
use super::{MdOutput, ticks_per_second};
use crate::md::{
    Board, MAIN, MdMachine, MdOptions,
    decode::{MASTERS, Map},
    scheduler::Devices,
};
use alloc::{boxed::Box, vec, vec::Vec};
use top_audio::{MdAudioMix, grid_tick};
use top_bus::{CycleKind, CycleReq, Size};
use top_cart::Image;
use top_sound_rig::{EventLog, MdWrite, Opn2Part, SoundRig, TimedWrite};
use top_time::Time;

const FRAMES: u64 = 160;

fn fixture(hz: u64) -> EventLog {
    let mut events = Vec::new();
    let mut push = |tick, write| {
        events.push(TimedWrite {
            tick,
            seq: events.len() as u64,
            write,
        });
    };
    let edge = |index| grid_tick(index, hz);

    for (tick, value) in [
        (0, 0x85), // Tone 0 period low nibble
        (0, 0x03), // and high bits, in strobe order at a tie
        (0, 0xc1), // Tone 2 period 1, muted but driving noise
        (0, 0x00),
        (edge(1), 0x92),     // Tone 0 attenuation
        (edge(2) - 1, 0xe7), // White noise clocked by tone 2
        (edge(2), 0xf3),     // Noise attenuation
        (edge(70), 0x98),    // Change tone attenuation on a later grid edge
        (edge(70), 0xe4),    // Switch to fixed-rate noise at the same tick
    ] {
        push(tick, MdWrite::PsgWrite { value });
    }

    let mut ym = |tick, part, reg, value| {
        push(tick, MdWrite::Opn2Address { part, reg });
        push(tick + 252, MdWrite::Opn2Data { part, value });
    };
    ym(edge(3), Opn2Part::B, 0xb6, 0x80); // DAC/FM6 pan left
    ym(edge(4), Opn2Part::A, 0x2b, 0x80); // DAC enable
    ym(edge(5) - 252, Opn2Part::A, 0x2a, 0xe0); // Data strobe on the grid
    ym(edge(13), Opn2Part::A, 0x2a, 0x20);
    ym(edge(21), Opn2Part::A, 0x2a, 0xb0);
    ym(edge(29), Opn2Part::A, 0x2b, 0); // DAC disable

    // FM channel 3 (zero-based), four carriers panned right.
    let mut tick = edge(32);
    for (reg, value) in [
        (0x30, 0x01),
        (0x34, 0x02),
        (0x38, 0x03),
        (0x3c, 0x04),
        (0x40, 0x18),
        (0x44, 0x18),
        (0x48, 0x18),
        (0x4c, 0x18),
        (0x50, 0x1f),
        (0x54, 0x1f),
        (0x58, 0x1f),
        (0x5c, 0x1f),
        (0xb0, 0x07),
        (0xb4, 0x40),
        (0xa4, 0x22),
        (0xa0, 0x69),
    ] {
        ym(tick, Opn2Part::B, reg, value);
        tick += 2016;
    }
    ym(tick, Opn2Part::A, 0x28, 0xf4);

    // Include a strobe on the exclusive end of the fixture.
    push(edge(FRAMES), MdWrite::PsgWrite { value: 0x9f });
    events.reverse();
    EventLog::new(events).unwrap()
}

fn core_frames(log: &EventLog, pal: bool, mix: MdAudioMix, end: u64) -> MdOutput {
    let (mut md, _) = MdMachine::build(
        Board {
            pal,
            ..Board::EARLY_NTSC
        },
        Image::from_raw(vec![0; 0x200].into_boxed_slice()),
        Box::default(),
        &[],
        MdOptions::default(),
    )
    .unwrap();
    // Inject decoded bus effects at the specified edges. The cartridge is
    // empty and no guest code runs.
    let map = Map {
        bank: 0,
        sound_accessible: true,
        tmss: false,
        internal_boot: false,
        unlocked: true,
    };
    let chips = &mut md.chips;
    chips.console.mix = mix;
    chips.av.output = Some(MdOutput::default());
    let mut cut = 641;
    for event in log.window(0..end) {
        while cut <= event.tick {
            chips.sound_to((), cut);
            cut += 641;
        }
        let (addr, value) = match event.write {
            MdWrite::Opn2Address {
                part: Opn2Part::A,
                reg,
            } => (0xa0_4000, reg),
            MdWrite::Opn2Address {
                part: Opn2Part::B,
                reg,
            } => (0xa0_4002, reg),
            MdWrite::Opn2Data { part, value } => (
                if part == Opn2Part::A {
                    0xa0_4001
                } else {
                    0xa0_4003
                },
                value,
            ),
            MdWrite::PsgWrite { value } => (0xc0_0011, value),
            MdWrite::Pcm(_) | MdWrite::Pwm { .. } => panic!("unexpected expansion write"),
        };
        let req = CycleReq {
            master: MAIN,
            kind: CycleKind::Write,
            size: Size::Byte,
            data: u32::from(value),
            addr,
            request: Time::md(event.tick),
            ..CycleReq::default()
        };
        chips.apply((), map.route(&req, MASTERS), &req, event.tick);
    }
    chips.sound_to((), end);
    chips.av.output.take().unwrap()
}

fn check_parity(log: &EventLog, pal: bool, mix: MdAudioMix) -> Vec<[i16; 2]> {
    let hz = ticks_per_second(pal);
    let end = grid_tick(FRAMES, hz);
    let core = core_frames(log, pal, mix, end);
    assert_eq!(core.first, 0);
    assert_eq!(core.audio.len() as u64, FRAMES);

    let mut rig = SoundRig::new(log, pal);
    rig.set_mix(mix);
    let mut whole = Vec::new();
    rig.render_until(end, |index, pcm| {
        assert_eq!(index, whole.len() as u64);
        whole.push(pcm);
    });

    let mut rig = SoundRig::new(log, pal);
    rig.set_mix(mix);
    let mut fragments = Vec::new();
    for frame in 0..=FRAMES {
        rig.render_until(grid_tick(frame, hz), |index, pcm| {
            assert_eq!(index, fragments.len() as u64);
            fragments.push(pcm);
        });
        assert_eq!(fragments.len() as u64, frame);
    }

    assert_eq!(core.audio, whole);
    assert_eq!(core.audio, fragments);

    let mut rig = SoundRig::new(log, pal);
    rig.set_mix(mix);
    let mut frames = 0;
    for cut in (641..end).step_by(641).chain(core::iter::once(end)) {
        rig.render_until(cut, |index, pcm| {
            assert_eq!(index, frames as u64);
            assert_eq!(pcm, core.audio[frames]);
            frames += 1;
        });
    }
    assert_eq!(frames, core.audio.len());
    core.audio
}

#[test]
fn sound_rig_matches_md_bus_effects_at_both_video_clocks() {
    let mixes = [
        MdAudioMix::VA3,
        MdAudioMix {
            fm_enabled: 0x3f,
            ..MdAudioMix::VA3
        },
        MdAudioMix {
            psg_enabled: 0x07,
            ..MdAudioMix::VA3
        },
    ];
    // Little-endian PCM hashes from the original MD feed for the default mix,
    // DAC muted, and noise muted. This also pins the behavior of the shared code.
    for (pal, expected) in [
        (
            false,
            [
                0x641b_6f31_d019_5d53,
                0x2a98_121b_4b33_9f13,
                0xd5ce_e213_fd4c_57a9,
            ],
        ),
        (
            true,
            [
                0x273d_5de6_a7ee_6767,
                0x4c3f_4e4e_6fdc_327b,
                0x768e_9376_e588_e468,
            ],
        ),
    ] {
        let log = fixture(ticks_per_second(pal));
        let actual = mixes.map(|mix| {
            let frames = check_parity(&log, pal, mix);
            assert!(frames[60..].iter().any(|[left, right]| left != right));
            let bytes: Vec<_> = frames
                .into_iter()
                .flatten()
                .flat_map(i16::to_le_bytes)
                .collect();
            top_state::xxh64(0, &bytes)
        });
        assert_eq!(actual, expected, "PAL={pal}");
    }
}
