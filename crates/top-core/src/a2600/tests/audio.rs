// SPDX-License-Identifier: MPL-2.0
//! Board audio: PCM against an independent per-clock model, splits,
//! restores, ties against the audio clock and the PCM edges, RSYNC and Power.
use super::*;
use std::{env, fs, path::PathBuf};
use top_bus::av::{AudioSink, AvSink, PcmBatch};

const HZ: u64 = 161_079_525;
const AUDV0: u8 = 0x19;

/// Frames in index order, as a host sink receives them.
#[derive(Default)]
struct Pcm {
    next: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.next, "frames are contiguous");
        self.next += batch.frames.len() as u64;
        self.frames.extend_from_slice(batch.frames);
    }
}

/// `testroms/a2600/audio.s`, assembled by hand. The ignored ca65 test
/// checks it against the assembled image.
fn kernel() -> Vec<u8> {
    let mut code = vec![
        0xa9, 0x04, 0x85, 0x15, 0xa9, 0x08, 0x85, 0x16, 0xa9, 0x01, 0x85, 0x18, 0xa9, 0x0f, 0x85,
        0x19, 0xa2, 0x00, 0xa0, 0x00, 0x85, 0x02,
    ];
    code.extend([0x85, 0x02, 0xe8, 0x86, 0x17, 0x86, 0x1a]);
    code.extend([0xea; 22]);
    code.extend([0x84, 0x19, 0x98, 0x49, 0x0f, 0xa8, 0x4c, 0x16, 0xf0]);
    code
}

fn run_av(m: &mut System<A2600>, to: u64, pcm: &mut Pcm) {
    let result = m.run_frame_av(
        &mut Play,
        Time::md(to),
        &mut FrameWorkspace {
            recovery: &mut m.slot(),
            equality: &mut m.slot(),
        },
        &mut (),
        pcm,
    );
    assert_eq!(result.outcome, RunOutcome::Reached(Time::md(to)));
    // Every frame before the cut is out. The next one is due at or after it.
    assert!(top_audio::grid_tick(pcm.next, HZ) >= to, "at {to}");
    assert!(pcm.next == 0 || top_audio::grid_tick(pcm.next - 1, HZ) < to);
}

/// Each audio-register write the CPU commits, as (first affected tick,
/// register, data), from an observed run.
fn writes(rom: &[u8], until: u64) -> Vec<(u64, u8, u8)> {
    let mut m = boot(Config::default(), rom);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut m, &mut trace, until);
    trace
        .obs
        .cycles
        .iter()
        .filter_map(|event| match *event {
            Event::Cycle {
                target: 0,
                kind: CycleKind::Write,
                addr,
                data,
                effect,
                ..
            } if (0x15..=0x1a).contains(&(addr & 0x3f)) => {
                Some((effect + 1, (addr & 0x3f) as u8, u8::try_from(data).unwrap()))
            }
            _ => None,
        })
        .collect()
}

// An independent model of the specification's audio section: one colour
// clock at a time with explicit bit arrays, then the grid mean by direct
// summation over the held levels.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools, reason = "held hardware signals")]
struct Chan {
    c: u8,
    f: u8,
    v: u8,
    q: [bool; 4],
    n: [bool; 5],
    div: u8,
    enable: bool,
    gate: bool,
    n0: bool,
    nin: bool,
    sum: u32,
}

fn n_value(n: [bool; 5]) -> u8 {
    (0..5).map(|i| u8::from(n[i]) << i).sum()
}

impl Chan {
    fn new() -> Self {
        Self {
            c: 0,
            f: 0,
            v: 0,
            q: [false, true, false, true], // $A
            n: [false; 5],
            div: 0,
            enable: false,
            gate: true,
            n0: false,
            nin: false,
            sum: 0,
        }
    }

    fn divider(&mut self) {
        if self.enable {
            self.gate = match self.c & 3 {
                0 | 1 => true,
                2 => matches!(n_value(self.n), 2 | 3),
                _ => self.n[0],
            };
            self.n0 = self.n[0];
            let n_zero = self.n.iter().all(|&b| !b);
            let q_zero = self.q.iter().all(|&b| !b);
            self.nin = if self.c & 3 != 0 {
                n_zero || (self.n[0] != self.n[2])
            } else {
                self.c == 0 || (n_zero && q_zero) || (self.q[0] != self.n[0])
            };
        }
        let equal = self.div == self.f;
        self.enable = equal;
        self.div = if equal || self.div == 31 {
            0
        } else {
            self.div + 1
        };
    }

    fn output(&mut self) {
        if !self.enable {
            return;
        }
        if self.gate {
            let q = self.q;
            let bit = match self.c {
                0 => true,
                1..=3 => q.iter().all(|&b| !b) || q[0] != q[1],
                4..=7 => !q[3],
                8..=11 => self.n0,
                // Q1 is set on this side, so Q3 Q2 Q1 = 101 reduces to Q3 and not Q2.
                _ => !q[1] || (q[3] && !q[2]),
            };
            self.q = [q[1], q[2], q[3], bit];
        }
        let n = self.n;
        self.n = [n[1], n[2], n[3], n[4], self.nin];
    }
}

/// Level changes (closure clock start tick, level), from clock zero.
fn model_levels(writes: &[(u64, u8, u8)], clocks: u64) -> Vec<(u64, u64)> {
    let mut ch = [Chan::new(); 2];
    let mut count = 0_u32;
    let mut changes = Vec::new();
    for cc in 0..clocks {
        let tick = cc * 45;
        for &(t, register, data) in writes.iter().filter(|w| w.0 == tick) {
            let c = &mut ch[usize::from((register - 0x15) & 1)];
            match (register - 0x15) >> 1 {
                0 => c.c = data & 15,
                1 => c.f = data & 31,
                _ => c.v = data & 15,
            }
            assert_eq!(t, tick);
        }
        for c in &mut ch {
            c.sum += u32::from(c.q[0]) * u32::from(c.v);
        }
        count += 1;
        let phase = cc % 228;
        if phase == 9 || phase == 81 {
            for c in &mut ch {
                c.divider();
            }
        }
        if phase == 37 || phase == 149 {
            let v: u64 = ch.iter().map(|c| u64::from(c.sum / count)).sum();
            changes.push((tick, 65_534 * v / (30 + v)));
            for c in &mut ch {
                c.sum = 0;
            }
            count = 0;
            for c in &mut ch {
                c.output();
            }
        }
    }
    changes
}

fn model_pcm(writes: &[(u64, u8, u8)], until: u64) -> Vec<[i16; 2]> {
    let changes = model_levels(writes, until.div_ceil(45));
    let level_at = |tick: u64| {
        changes
            .iter()
            .rev()
            .find(|c| c.0 <= tick)
            .map_or(0, |c| c.1)
    };
    let edge = |i: u64| u64::try_from(u128::from(i) * u128::from(HZ) / 48_000).unwrap();
    let mut frames = vec![[0; 2]];
    for i in 1.. {
        if edge(i) >= until {
            break;
        }
        let area: u64 = (edge(i - 1)..edge(i)).map(level_at).sum();
        let mean = i16::try_from(area / (edge(i) - edge(i - 1))).unwrap();
        frames.push([mean; 2]);
    }
    frames
}

fn digest(frames: &[[i16; 2]]) -> u64 {
    top_bus::av::audio_digest(0, frames).unwrap()
}

#[test]
fn a2600_audio_pcm_matches_the_per_clock_model() {
    let rom = program(&kernel());
    let until = 80 * LINE_TICKS + 12_345;
    let expected = model_pcm(&writes(&rom, until), until);
    assert!(expected.len() > 200);
    assert!(expected.iter().any(|f| f[0] != 0));
    let mut m = boot(Config::default(), &rom);
    let mut pcm = Pcm::default();
    run_av(&mut m, until, &mut pcm);
    assert_eq!(pcm.frames, expected);
    // The indexed PCM of this image is pinned. A change is a behaviour
    // change and needs a stated reason.
    assert_eq!(digest(&pcm.frames), 0xa499_8ca8_6a0c_a421, "AUD1");
}

fn cuts_around(ticks: &[u64]) -> Vec<u64> {
    let mut cuts: Vec<u64> = ticks.iter().flat_map(|&t| [t - 1, t, t + 1]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    cuts
}

#[test]
fn a2600_audio_split_and_restored_runs_are_sample_exact() {
    let rom = program(&kernel());
    let until = 30 * LINE_TICKS + 777;
    let mut straight = boot(Config::default(), &rom);
    let mut whole = Pcm::default();
    run_av(&mut straight, until, &mut whole);
    let expected_state = positional(&straight);
    // Colour clock starts of the closures (CC 37 and 149), the first PCM
    // edges, a CPU cycle and a line.
    let edge = |i: u64| top_audio::grid_tick(i, HZ);
    let cuts = cuts_around(&[
        37 * 45,
        149 * 45,
        228 * 45 + 37 * 45,
        edge(1),
        edge(2),
        edge(7),
        CPU_TICKS,
        LINE_TICKS,
        3 * LINE_TICKS + 149 * 45,
    ]);
    for &cut in &cuts {
        let mut m = boot(Config::default(), &rom);
        let mut pcm = Pcm::default();
        run_av(&mut m, cut, &mut pcm);
        let head = pcm.next;
        // Restore the cut on a fresh machine through both formats.
        let mut from_pos = boot(Config::default(), &rom);
        from_pos
            .a2600_decode(&positional(&m), &mut from_pos.state_scratch())
            .unwrap();
        let mut from_file = boot(Config::default(), &rom);
        from_file
            .a2600_load_file(&file(&m), &mut from_file.a2600_file_tools().unwrap())
            .unwrap();
        run_av(&mut m, until, &mut pcm);
        assert_eq!(pcm.frames, whole.frames, "split at {cut}");
        assert_eq!(positional(&m), expected_state, "state after {cut}");
        for restored in [&mut from_pos, &mut from_file] {
            let mut tail = Pcm {
                next: head,
                frames: Vec::new(),
            };
            run_av(restored, until, &mut tail);
            assert_eq!(
                tail.frames,
                whole.frames[usize::try_from(head).unwrap()..],
                "restored at {cut}"
            );
            assert_eq!(positional(restored), expected_state, "restored at {cut}");
        }
    }
}

#[test]
fn a2600_audio_catch_up_matches_the_one_clock_reference() {
    let rom = program(&kernel());
    let edge = |i: u64| top_audio::grid_tick(i, HZ);
    let mut cuts = cuts_around(&[
        37 * 45,
        149 * 45,
        edge(1),
        edge(3),
        CPU_TICKS,
        LINE_TICKS,
        2 * LINE_TICKS + 37 * 45,
    ]);
    cuts.push(12 * LINE_TICKS + 5);
    let mut machines = [boot(Config::default(), &rom), boot(Config::default(), &rom)];
    let mut traces =
        core::array::from_fn::<_, 2, _>(|_| Inspect::trace(Trace::default(), TableKind::Exact));
    let mut pcm = [Pcm::default(), Pcm::default()];
    let mut from = 0;
    for &to in &cuts {
        for i in 0..2 {
            let mut exec = Execution::new_reference(&mut traces[i], Time::md(to), &TABLE);
            let mut access = machines[i].access(&owner::KEY);
            let mut pass = access.begin_pass();
            let m = pass.machine_mut();
            let mut sink = AvSink {
                video: &mut (),
                audio: &mut pcm[i],
            };
            if i == 0 {
                m.render(&mut exec, from, false, &mut sink);
            } else {
                m.reference(&mut exec, from, false, &mut sink);
            }
            assert_eq!(exec.stop_at(), to);
            pass.commit(Time::md(to));
        }
        assert_eq!(pcm[0].frames, pcm[1].frames, "PCM at {to}");
        assert_eq!(
            positional(&machines[0]),
            positional(&machines[1]),
            "state at {to}"
        );
        from = to;
    }
    assert!(pcm[0].frames.len() > 30);
}

/// Writes AUDV0=0 to a settled-high channel at colour clock `clock` of
/// line 1 (`clock` is 147 or 150) and returns the channel's stem at the
/// closure of clock 149, before and after that closure runs.
fn volume_write_stems(clock: u32) -> ([u8; 2], [u8; 2]) {
    // LDA #15, STA AUDV0, LDX #0, STA WSYNC. Line 1 then starts with the
    // NOPs. STX writes on its third cycle, so n NOPs put the effect at
    // CC 6n + 9. A BIT zp ahead of it moves that to 6n + 18.
    let mut code = vec![0xa9, 15, 0x85, AUDV0, 0xa2, 0, 0x85, 2];
    match clock {
        147 => code.extend([0xea; 23]),
        150 => {
            code.extend([0xea; 22]);
            code.extend([0x24, 0x80]);
        }
        _ => unreachable!(),
    }
    code.extend([0x86, AUDV0, 0x4c, 0, 0xf0]);
    // The jump goes back to the start, which is harmless after the write.
    let rom = program(&code);
    let w = writes(&rom, 2 * LINE_TICKS);
    assert!(
        w.contains(&(228 * 45 + u64::from(clock) * 45, AUDV0, 0)),
        "{w:?}"
    );
    let mut m = boot(Config::default(), &rom);
    let closure = (228 + 149) * 45;
    play(&mut m, closure);
    let before = m.a2600_audio().stems;
    play(&mut m, closure + 1);
    (before, m.a2600_audio().stems)
}

#[test]
fn a2600_audio_volume_write_ties_the_closure_clock() {
    // Mode 0 reaches Q=$F at the output phase of CC 37 on line 1, so the
    // channel is at full volume over the whole interval CC 38..=149. The
    // interval ending at CC 37 was silent.
    let (before, after) = volume_write_stems(147);
    assert_eq!(before, [0, 0]);
    // 109 clocks at 15, then 147..=149 at zero: floor(1635 / 112).
    assert_eq!(after, [14, 0]);
    let (before, after) = volume_write_stems(150);
    assert_eq!(before, [0, 0]);
    // A write at CC 150 belongs to the next interval.
    assert_eq!(after, [15, 0]);
}

#[test]
fn a2600_audio_phase_ignores_rsync_and_wsync() {
    // WSYNC, then RSYNC on the first cycle of each line.
    let rom = program(&[0x85, 2, 0x85, 3, 0x4c, 0, 0xf0]);
    let mut m = boot(Config::default(), &rom);
    let mut diverged = false;
    for cut in [
        1,
        44,
        45,
        46,
        5000,
        LINE_TICKS + 3,
        20 * LINE_TICKS + 133,
        40 * LINE_TICKS,
    ] {
        play(&mut m, cut);
        let phase = u64::from(m.a2600_audio().phase);
        assert_eq!(phase, cut.div_ceil(45) % 228, "at {cut}");
        diverged |= u64::from(m.a2600_timing().h()) != phase;
    }
    assert!(diverged, "RSYNC moved the horizontal counter");
}

#[test]
fn a2600_audio_power_cycle_restarts_the_channels_but_not_the_grid() {
    let rom = program(&kernel());
    let power = 20 * LINE_TICKS + 4 * CPU_TICKS + 3;
    let mut m = boot(Config::default(), &rom);
    m.a2600_submit_input(Time::md(power), Input::PowerOn)
        .unwrap();
    let mut pcm = Pcm::default();
    run_av(&mut m, power - 1, &mut pcm);
    let before = m.a2600_audio();
    assert_ne!(before.level, 0);
    run_av(&mut m, power + 3400, &mut pcm);
    let after = m.a2600_audio();
    assert!(after.next_frame > before.next_frame);
    // The channels are silent from the restart until the ROM programs them.
    assert_eq!(after.stems, [0, 0]);
    assert_eq!(after.level, 0);
    assert_eq!(pcm.next, after.next_frame);
}

fn assembled() -> Vec<u8> {
    let root = PathBuf::from(env::var_os("TOP_A2600_TESTROMS").unwrap());
    fs::read(root.join("audio.a26")).unwrap()
}

#[test]
#[ignore = "assemble testroms/a2600 and set TOP_A2600_TESTROMS"]
fn a2600_ca65_audio() {
    let image = assembled();
    assert_eq!(image.len(), 4096);
    let code = kernel();
    assert_eq!(image[..code.len()], code[..]);
    let until = 80 * LINE_TICKS + 12_345;
    let mut m = boot(Config::default(), &image);
    let mut pcm = Pcm::default();
    run_av(&mut m, until, &mut pcm);
    assert_eq!(digest(&pcm.frames), 0xa499_8ca8_6a0c_a421, "AUD1");
}
