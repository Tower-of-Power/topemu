// SPDX-License-Identifier: MPL-2.0
//! Indexed-PCM fixture for the NGP board mixer (crates/top-audio/src/ngp.rs).
//!
//! Expected PCM comes from `Reference`, a small rational model written from
//! the spec and ADR-0019 step 6, not from the mixer's integer pipeline. The
//! source selection, DAC side and visit timing are `single-source (ares)`; a
//! green test means "agrees with the spec baseline".
#![allow(
    clippy::cast_possible_truncation,
    reason = "fixture codes are bounded or wrap on purpose"
)]
use top_audio::ngp::{Brackets, NgpMixer, PAIR_TICKS, Past, VISIT_TICKS, dac_q24, speaker_fold};
use top_psg::t6w28::{Port, T6w28};
use top_state::{Pod, Put, xxh64};

use Port::{Left, Right};

#[derive(Clone, Copy, Debug)]
enum Ev {
    Dac(Port, u8),
    /// Tone 0 attenuation code through the real latch byte.
    Atten(Port, u8),
    Source(u8),
}

type Frames = Vec<(u64, [i16; 2])>;

struct Rig {
    mixer: NgpMixer,
    psg: T6w28,
    frames: Frames,
}

impl Rig {
    fn new() -> Self {
        Self {
            mixer: NgpMixer::power_on(),
            psg: T6w28::power_on(),
            frames: Vec::new(),
        }
    }

    fn advance(&mut self, until: u64) {
        let frames = &mut self.frames;
        self.mixer
            .advance_to(&mut self.psg, until, |i, f| frames.push((i, f)))
            .unwrap();
        assert!(self.mixer.valid());
    }

    fn apply(&mut self, at: u64, ev: Ev) -> Result<(), Past> {
        let frames = &mut self.frames;
        let sink = |i, f| frames.push((i, f));
        match ev {
            Ev::Dac(port, code) => self.mixer.write_dac(&mut self.psg, at, port, code, sink),
            Ev::Atten(port, code) => {
                self.mixer
                    .write_psg(&mut self.psg, at, port, 0x90 | code, sink)
            }
            Ev::Source(byte) => self.mixer.write_source(&mut self.psg, at, byte, sink),
        }
    }

    fn psg_byte(&mut self, at: u64, port: Port, byte: u8) {
        let frames = &mut self.frames;
        self.mixer
            .write_psg(&mut self.psg, at, port, byte, |i, f| frames.push((i, f)))
            .unwrap();
    }

    fn pcm(&self) -> Vec<[i16; 2]> {
        self.frames.iter().map(|&(_, f)| f).collect()
    }
}

/// Tone 0 at period 63 (1.5 kHz in the baseline): left latch, then data.
fn program_tone0(rig: &mut Rig, at: u64) {
    rig.psg_byte(at, Left, 0x8f);
    rig.psg_byte(at, Left, 0x03);
}

/// Independent model. One entry per event, ordered by tick.
struct Reference<'a> {
    events: &'a [(u64, Ev)],
}

fn round_half_even(n: u128, d: u128) -> u128 {
    let (q, r) = (n / d, n % d);
    assert_ne!(r * 2, d, "fixture value sits on a rounding tie");
    if r * 2 > d { q + 1 } else { q }
}

impl Reference<'_> {
    /// Complete frames whose deadline lies before `frontier`.
    fn frames(&self, frontier: u64) -> Vec<[i16; 2]> {
        let mut out = vec![[0, 0]];
        let (mut psg, mut dac, mut atten, mut psg_visits) = (false, [0u8; 2], [15u8; 2], 0u64);
        let mut next = 0;
        let mut sums = [0u128; 2];
        let mut tick = VISIT_TICKS;
        while tick < frontier {
            while next < self.events.len() && self.events[next].0 < tick {
                match self.events[next].1 {
                    Ev::Dac(Left, c) => dac[0] = c,
                    Ev::Dac(Right, c) => dac[1] = c,
                    Ev::Atten(Left, c) => atten[0] = c,
                    Ev::Atten(Right, c) => atten[1] = c,
                    Ev::Source(0x55) => psg = true,
                    Ev::Source(0xaa) => psg = false,
                    Ev::Source(_) => {}
                }
                next += 1;
            }
            if psg {
                psg_visits += 1;
            }
            let gate = psg_visits != 0 && ((psg_visits - 1) / 64) % 2 == 0;
            for side in 0..2 {
                // Units of 1/1020 of full scale per visit.
                sums[side] += if psg {
                    if gate && atten[side] == 0 { 255 } else { 0 }
                } else {
                    4 * u128::from(dac[side])
                };
            }
            if tick % PAIR_TICKS == 0 {
                out.push(sums.map(|s| i16::try_from(round_half_even(s * 32_767, 4_080)).unwrap()));
                sums = [0; 2];
            }
            tick += VISIT_TICKS;
        }
        out
    }
}

fn run(events: &[(u64, Ev)], cuts: &[u64], end: u64) -> Rig {
    let mut rig = Rig::new();
    if end > 1 {
        program_tone0(&mut rig, 1);
    }
    let mut cuts = cuts.iter().copied().peekable();
    for &(at, ev) in events {
        while let Some(&cut) = cuts.peek() {
            if cut > at {
                break;
            }
            rig.advance(cut);
            cuts.next();
        }
        rig.apply(at, ev).unwrap();
    }
    rig.advance(end);
    rig
}

fn assert_indexed(rig: &Rig, frontier: u64) {
    let want = frontier.div_ceil(PAIR_TICKS);
    assert_eq!(rig.frames.len() as u64, want);
    for (n, &(index, _)) in rig.frames.iter().enumerate() {
        assert_eq!(index, n as u64, "indices are contiguous from zero");
    }
}

/// Round-half-up equals the mixer's ties-to-even here only because 255 is odd,
/// so a single code never lands on a tie. Do not "correct" this to ties-to-even.
fn dac_pcm(code: u8) -> i16 {
    i16::try_from((2 * u32::from(code) * 32_767 + 255) / 510).unwrap()
}

#[test]
fn silent_startup_and_exact_pair_count() {
    for end in [
        0, 1, 63, 64, 255, 256, 257, 511, 512, 1023, 1024, 1025, 9_999,
    ] {
        let rig = run(&[], &[], end);
        assert_indexed(&rig, end);
        assert!(rig.pcm().iter().all(|&f| f == [0, 0]), "end {end}");
        assert_eq!(rig.mixer.index(), end.div_ceil(PAIR_TICKS));
        assert_eq!(rig.mixer.frontier(), end);
    }
    let rig = Rig::new();
    assert!(!rig.mixer.psg_selected());
    assert_eq!(rig.mixer.dac(Left) + rig.mixer.dac(Right), 0);
    assert_eq!(rig.mixer.next_deadline(), 0);
}

#[test]
fn right_then_left_dac_steps_hold_until_the_next_write() {
    let events = [
        (300, Ev::Dac(Right, 200)),
        (800, Ev::Dac(Left, 37)),
        (1100, Ev::Dac(Left, 38)), // consecutive codes
        (1900, Ev::Dac(Right, 255)),
    ];
    let rig = run(&events, &[], 3_000);
    let want = Reference { events: &events }.frames(3_000);
    assert_eq!(rig.pcm(), want);
    // Spot checks against closed forms.
    assert_eq!(rig.frames[1].1, [0, 0]); // visits 64..256 precede the write at 300
    assert_eq!(rig.frames[2].1, [0, dac_pcm(200)]);
    assert_eq!(rig.frames[4].1, [dac_pcm(37), dac_pcm(200)]);
    assert_eq!(rig.frames[7].1, [dac_pcm(38), dac_pcm(200)]);
    assert_eq!(rig.frames[11].1, [dac_pcm(38), 32_767]);
}

#[test]
fn only_the_last_hold_inside_a_native_period_is_observed() {
    let both = [(70, Ev::Dac(Right, 50)), (100, Ev::Dac(Right, 200))];
    let last = [(100, Ev::Dac(Right, 200))];
    let a = run(&both, &[], 1_024);
    let b = run(&last, &[], 1_024);
    assert_eq!(a.pcm(), b.pcm());
    assert_eq!(a.pcm(), Reference { events: &both }.frames(1_024));
    // Visit 64 saw zero, visits 128..256 saw 200: three quarters of the code.
    let q = |codes: [u8; 4]| {
        let sum: u128 = codes.iter().map(|&c| u128::from(c) * 4).sum();
        i16::try_from(round_half_even(sum * 32_767, 4_080)).unwrap()
    };
    assert_eq!(a.frames[1].1[1], q([0, 200, 200, 200]));
}

/// Four visits summing to exactly half scale put the scaled mean on a tie:
/// 32767 / 2 = 16383.5 rounds to the even neighbour 16384. The reference model
/// refuses ties, so this case is checked directly.
#[test]
fn a_rounding_tie_goes_to_the_even_neighbour() {
    // Right hold 255 for visits 64 and 128, then 0 for visits 192 and 256.
    let events = [(1, Ev::Dac(Right, 255)), (130, Ev::Dac(Right, 0))];
    let rig = run(&events, &[], 300);
    assert_eq!(rig.frames[1].1, [0, 16_384]);
    // The mirrored order sums the same and ties the same way.
    let events = [(130, Ev::Dac(Right, 255))];
    let rig = run(&events, &[], 300);
    assert_eq!(rig.frames[1].1, [0, 16_384]);
}

#[test]
fn word_write_is_two_ordered_byte_beats() {
    // A word store at $A2: low byte to the right DAC, then high byte to the left.
    let events = [(500, Ev::Dac(Right, 0x5a)), (504, Ev::Dac(Left, 0xc3))];
    let rig = run(&events, &[], 1_300);
    assert_eq!(rig.pcm(), Reference { events: &events }.frames(1_300));
    assert_eq!(rig.frames[3].1, [dac_pcm(0xc3), dac_pcm(0x5a)]);
}

/// ADR-0019 tie table: a change at `t - 1` reaches the visit at `t`, a change at
/// `t` or `t + 1` waits for the next one. Here `t` is 1,024, the deadline of
/// pair 4.
#[test]
fn dac_write_around_a_shared_visit_and_deadline() {
    // At t - 1 the fourth visit of pair 4 changes: [0, 0, 0, 255].
    let rig = run(&[(1_023, Ev::Dac(Right, 255))], &[], 1_400);
    assert_eq!(rig.frames[4].1, [0, 8_192]);
    assert_eq!(rig.frames[5].1, [0, 32_767]);
    for at in [1_024, 1_025] {
        let rig = run(&[(at, Ev::Dac(Right, 255))], &[], 1_400);
        assert_eq!(rig.frames[4].1, [0, 0], "write at {at}");
        assert_eq!(rig.frames[5].1, [0, 32_767], "write at {at}");
    }
    for at in [1_023, 1_024, 1_025] {
        let events = [(at, Ev::Dac(Right, 255))];
        let rig = run(&events, &[], 1_400);
        assert_eq!(rig.pcm(), Reference { events: &events }.frames(1_400));
    }
}

#[test]
fn source_select_around_a_shared_visit_and_deadline() {
    // The right hold is full scale; PSG mode with right attenuation 15 is silent.
    let base = [(10, Ev::Dac(Right, 255))];
    for (at, pair_4, pair_5) in [
        (1_023, 24_575, 0), // fourth visit of pair 4 reads the PSG
        (1_024, 32_767, 0),
        (1_025, 32_767, 0),
    ] {
        let mut events = base.to_vec();
        events.push((at, Ev::Source(0x55)));
        let rig = run(&events, &[], 1_400);
        assert_eq!(rig.frames[4].1[1], pair_4, "select at {at}");
        assert_eq!(rig.frames[5].1[1], pair_5, "select at {at}");
        assert_eq!(rig.pcm(), Reference { events: &events }.frames(1_400));
    }
}

#[test]
fn psg_tone_swap_sides_and_return_to_dac_without_rewriting_holds() {
    let events = [
        (2, Ev::Dac(Left, 10)),
        (2, Ev::Dac(Right, 220)),
        (60, Ev::Source(0x55)),
        (62, Ev::Atten(Left, 0)), // unmute only the left side
        (3_000, Ev::Atten(Left, 15)),
        (3_000, Ev::Atten(Right, 0)), // swap sides
        (6_000, Ev::Source(0xaa)),    // back to the held DAC codes
        (7_600, Ev::Source(0x55)),    // and to the PSG again, mid-cycle
        (9_000, Ev::Source(0x12)),    // junk changes nothing
    ];
    let rig = run(&events, &[], 12_000);
    assert_eq!(rig.pcm(), Reference { events: &events }.frames(12_000));
    // The stable 1.5 kHz tone gives a square of exactly a quarter scale.
    let tone = rig.pcm();
    assert_eq!(tone[0], [0, 0]); // the DAC holds sit in the registers, PSG selected at 60
    assert_eq!(tone[1], [8_192, 0]); // first high half-cycle, left only
    assert_eq!(tone[17], [0, 0]); // low half-cycle (visits 65..128)
    assert_eq!(tone[15], [0, 8_192]); // still the first high half-cycle, now right after the swap
    assert!(tone[..12].iter().skip(1).all(|f| f[1] == 0));
    // After the swap at 3,000 only the right side sounds.
    assert!(tone[14..24].iter().all(|f| f[0] == 0));
    assert!(tone[14..24].iter().any(|f| f[1] == 8_192));
    // DAC again from 6,016 on: the held codes were never rewritten.
    for pair in &tone[25..29] {
        assert_eq!(*pair, [dac_pcm(10), dac_pcm(220)]);
    }
}

#[test]
fn dac_mode_freezes_the_psg_but_accepts_its_writes() {
    let mut rig = Rig::new();
    program_tone0(&mut rig, 1);
    rig.apply(2, Ev::Source(0x55)).unwrap();
    rig.advance(4_000);
    let frozen = rig.psg.countdowns();
    let phase = rig.psg.gates();
    rig.apply(4_000, Ev::Source(0xaa)).unwrap();
    // A write in DAC mode still reaches the chip registers.
    rig.psg_byte(4_100, Left, 0x82);
    rig.psg_byte(4_101, Left, 0x01);
    assert_eq!(rig.psg.tone_periods()[0], 0x012);
    rig.advance(9_000);
    assert_eq!(rig.psg.countdowns(), frozen);
    assert_eq!(rig.psg.gates(), phase);
    // Back in PSG mode the oscillators resume from the same phase.
    rig.apply(9_000, Ev::Source(0x55)).unwrap();
    rig.advance(9_100);
    assert_ne!(rig.psg.countdowns(), frozen);
}

#[test]
fn pseudo_random_schedule_matches_the_reference_model() {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |bound: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) % bound
    };
    for seed in 0..6 {
        let mut events = Vec::new();
        let mut tick = 70 + seed;
        let mut selected = false;
        while tick < 60_000 {
            let ev = match next(6) {
                0 | 1 => Ev::Dac(if next(2) == 0 { Left } else { Right }, next(256) as u8),
                2 | 3 => {
                    let port = if next(2) == 0 { Left } else { Right };
                    Ev::Atten(port, if next(2) == 0 { 0 } else { 15 })
                }
                4 => Ev::Source(if next(2) == 0 { 0x55 } else { 0xaa }),
                _ => Ev::Source(0x10 + next(40) as u8),
            };
            selected |= matches!(ev, Ev::Source(0x55));
            events.push((tick, ev));
            tick += [0, 0, 1, 2, 63, 64, 65, 127, 255, 256, 257, 700][next(12) as usize];
        }
        assert!(selected);
        let end = tick + 5_000;
        let want = Reference { events: &events }.frames(end);
        let whole = run(&events, &[], end);
        assert_eq!(whole.pcm(), want, "seed {seed}");
        assert_indexed(&whole, end);
        // Odd cuts, including ones inside an interval and on visit edges.
        let cuts: Vec<u64> = (0..120).map(|i| 3 + i * 497 + (i % 7) * 64).collect();
        let split = run(&events, &cuts, end);
        assert_eq!(split.pcm(), want, "seed {seed} split");
        assert_eq!(split.frames, whole.frames);
        assert_eq!(split.psg, whole.psg);
        assert_eq!(split.mixer, whole.mixer);
    }
}

struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn digest(frames: &Frames) -> u64 {
    let mut bytes = Vec::new();
    for (index, [l, r]) in frames {
        bytes.extend_from_slice(&index.to_be_bytes());
        bytes.extend_from_slice(&l.to_be_bytes());
        bytes.extend_from_slice(&r.to_be_bytes());
    }
    xxh64(0, &bytes)
}

fn restore(mixer: &NgpMixer, psg: &T6w28) -> (NgpMixer, T6w28) {
    let mut bytes = Bytes(Vec::new());
    mixer.put(&mut bytes);
    psg.state().put(&mut bytes);
    let mut slice = bytes.0.as_slice();
    let mut m = NgpMixer::power_on();
    m.get(&mut slice).unwrap();
    let mut scalars = *T6w28::power_on().state();
    scalars.get(&mut slice).unwrap();
    assert!(slice.is_empty());
    assert!(m.valid());
    let mut chip = T6w28::power_on();
    top_state::Stateful::load_scalars(&mut chip, &scalars);
    (m, chip)
}

#[test]
fn save_restore_inside_a_partial_interval_is_bit_identical() {
    let mut events = Vec::new();
    let mut tick = 80;
    for i in 0..300u64 {
        events.push((
            tick,
            match i % 5 {
                0 => Ev::Dac(Left, (i * 7) as u8),
                1 => Ev::Dac(Right, (i * 13) as u8),
                2 => Ev::Atten(Left, if i % 2 == 0 { 0 } else { 15 }),
                3 => Ev::Atten(Right, if i % 3 == 0 { 0 } else { 15 }),
                _ => Ev::Source(if i % 4 == 0 { 0xaa } else { 0x55 }),
            },
        ));
        tick += 37 + i % 91;
    }
    let end = tick + 2_000;
    let whole = run(&events, &[], end);
    for cut in [2u64, 63, 64, 65, 255, 256, 257, 4_100, 4_111, 9_000] {
        let split_at = events.partition_point(|&(at, _)| at < cut);
        let mut first = Rig::new();
        program_tone0(&mut first, 1);
        for &(at, ev) in &events[..split_at] {
            first.apply(at, ev).unwrap();
        }
        first.advance(cut);
        let (mixer, psg) = restore(&first.mixer, &first.psg);
        assert_eq!(mixer, first.mixer);
        let mut second = Rig {
            mixer,
            psg,
            frames: Vec::new(),
        };
        for &(at, ev) in &events[split_at..] {
            second.apply(at, ev).unwrap();
        }
        second.advance(end);
        let mut joined = first.frames;
        joined.extend(second.frames);
        assert_eq!(joined, whole.frames, "cut {cut}");
        assert_eq!(digest(&joined), digest(&whole.frames), "cut {cut}");
        assert_eq!(second.mixer, whole.mixer);
        assert_eq!(second.psg, whole.psg);
    }
}

#[test]
fn retroactive_writes_are_refused_and_change_nothing() {
    let mut rig = Rig::new();
    rig.advance(1_000);
    let before = (rig.mixer, rig.psg, rig.frames.len());
    assert_eq!(rig.apply(500, Ev::Dac(Left, 9)), Err(Past));
    assert_eq!(rig.apply(998, Ev::Source(0x55)), Err(Past));
    assert_eq!(
        rig.mixer.advance_to(&mut rig.psg, 999, |_, _| ()),
        Err(Past)
    );
    assert_eq!((rig.mixer, rig.psg, rig.frames.len()), before);
    // A write at the frontier tick itself is still in time.
    assert_eq!(rig.apply(999, Ev::Dac(Left, 9)), Ok(()));
}

#[test]
fn state_validity_rejects_unreachable_images() {
    let mut rig = Rig::new();
    rig.advance(700);
    assert!(rig.mixer.valid());
    assert_eq!(NgpMixer::CHUNK, *b"NPAM");
    assert_eq!(NgpMixer::PATH, *b"NPMX");
    assert_eq!(NgpMixer::VERSION, 1);
    let mut bytes = Bytes(Vec::new());
    rig.mixer.put(&mut bytes);
    // Layout: frontier 0..8, index 8..16, selector 16, holds 17..19,
    // partials 19..35, count 35.
    for (offset, patch) in [
        (35usize, &[4u8][..]),
        (35, &[0]),
        (15, &[9]),
        (7, &[0]),
        (19, &[0xff; 8]),
    ] {
        let mut tampered = bytes.0.clone();
        tampered[offset..offset + patch.len()].copy_from_slice(patch);
        let mut m = NgpMixer::power_on();
        let ok = m.get(&mut tampered.as_slice()).is_ok() && m.valid();
        assert!(!ok, "offset {offset} {patch:?} accepted");
    }
}

#[test]
fn dac_transfer_and_speaker_fold() {
    assert_eq!(dac_q24(0), 0);
    assert_eq!(dac_q24(255), 1 << 24);
    assert_eq!(dac_q24(1), 65_793); // 2^24 / 255 = 65793.003...
    for code in 0..=255u64 {
        // Nearest integer to code * 2^24 / 255: the error is at most half a step.
        let scaled = u64::from(dac_q24(code as u8)) * 255;
        assert!(scaled.abs_diff(code << 24) <= 127, "code {code}");
    }
    assert_eq!(speaker_fold([100, 101]), [100, 100]); // 100.5 ties to even
    assert_eq!(speaker_fold([101, 102]), [102, 102]); // 101.5 ties to even
    assert_eq!(speaker_fold([-5, -4]), [-4, -4]); // -4.5 ties to even
    assert_eq!(speaker_fold([-32_768, 32_767]), [0, 0]); // -0.5 ties to even
    assert_eq!(speaker_fold([32_767, 32_767]), [32_767, 32_767]);
    assert_eq!(speaker_fold([-32_768, -32_768]), [-32_768, -32_768]);
    assert_eq!(speaker_fold([7, 7]), [7, 7]);
}

/// Counts the brackets an advance opens, to prove they never move the output.
#[derive(Default)]
struct Counting {
    visits: u64,
    emits: u64,
}

impl Brackets for Counting {
    type Guard = ();
    fn visit(&mut self) {
        self.visits += 1;
    }
    fn emit(&mut self) {
        self.emits += 1;
    }
}

#[test]
fn brackets_see_every_visit_and_pair_and_change_nothing() {
    let until = 5 * PAIR_TICKS + 17;
    let mut plain = Rig::new();
    plain.advance(until);
    let mut bracketed = Rig::new();
    let mut counting = Counting::default();
    let frames = &mut bracketed.frames;
    bracketed
        .mixer
        .advance_to_with(
            &mut bracketed.psg,
            until,
            |i, f| frames.push((i, f)),
            &mut counting,
        )
        .unwrap();
    assert_eq!(bracketed.frames, plain.frames);
    assert_eq!(bracketed.mixer, plain.mixer);
    assert_eq!(counting.emits, bracketed.frames.len() as u64);
    // Four 192 kHz visits feed each pair, and the interval ends inside a pair.
    assert_eq!(counting.visits, (until - 1) / VISIT_TICKS);
}
