// SPDX-License-Identifier: MPL-2.0
//! ADR 0015 I-SG0. Each script runs unchanged on SMS1, SMS2 and GG.

use alloc::{format, string::String, vec, vec::Vec};
use core::{fmt::Write as _, num::NonZeroU64};
use top_state::{HashCache, MachineIdentity, Put, Scratch, Synced, Xxh64, file, hash};

use super::*;

const START: u64 = at(1, 0, 0);
const CUT: u64 = at(1, 72, 57);
const END: u64 = at(2, 6, 0);

struct Case {
    name: &'static str,
    r0: u8,
    r1: u8,
    r3: u8,
    r4: u8,
}

const CASES: [Case; 4] = [
    Case {
        name: "graphics-i",
        r0: 0,
        r1: 0,
        r3: 0x20,
        r4: 0,
    },
    Case {
        name: "text",
        r0: 0,
        r1: 0x10,
        r3: 0x20,
        r4: 0,
    },
    Case {
        name: "graphics-ii",
        r0: 2,
        r1: 0,
        r3: 0xef,
        r4: 2,
    },
    Case {
        name: "multicolor",
        r0: 0,
        r1: 8,
        r3: 0x20,
        r4: 0,
    },
];

fn identity() -> file::Identity<'static> {
    file::Identity {
        major: 1,
        release: 0,
        power: file::PowerOn::default(),
        fields: &[],
        manifest: &[],
    }
}

impl file::FileMachine for Vdp {
    fn visit<V: file::Visitor>(state: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        state.visit_file(visitor)
    }
}

fn machine(revision: Revision) -> Synced<Vdp> {
    Synced::new(
        Vdp::with_revision(revision),
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [match revision {
                Revision::Sms1 => 1,
                Revision::Sms2 => 2,
                Revision::GameGear3155377 => 3,
            }; 16],
            behaviour_epoch: 2,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn upload(vdp: &mut Vdp, case: &Case) {
    // Program through the same CPU ports and fixed dot gaps on every revision.
    for (index, value) in [0x04, 0, 15, case.r3, case.r4, 0x77, 3, 0xe6, 0, 0, 0xff]
        .into_iter()
        .enumerate()
    {
        register(vdp, u8::try_from(index).unwrap(), value);
    }
    let names = core::array::from_fn::<_, 960, _>(|i| 8 + u8::try_from((i + i / 32) % 8).unwrap());
    vram(vdp, 0x3c00, &names);
    for page in 0..3u16 {
        let patterns = core::array::from_fn::<_, 64, _>(|i| {
            (0xa5u8 ^ u8::try_from(i).unwrap().wrapping_mul(19)).rotate_left(u32::from(page))
        });
        let colours = core::array::from_fn::<_, 64, _>(|i| {
            (0x2du8 + u8::try_from(page).unwrap() * 17)
                .wrapping_add(u8::try_from(i).unwrap().wrapping_mul(13))
        });
        vram(vdp, page * 0x800 + 64, &patterns);
        vram(vdp, 0x2000 + page * 0x800 + 64, &colours);
    }
    vram(vdp, 0x0801, &[0x2a]);
    vram(vdp, 0x3800, &[1, 0].repeat(64));
    vram(vdp, 0x0020, &[0xa5, 0x5a, 0x3c, 0xc3].repeat(8));
    vram(vdp, 0x3b00, &[0xd0]);
    // Transparent early-clock overlap off the left edge, visible overlap,
    // a fifth matching row, then a terminator. All four 16x16 quadrants differ.
    vram(
        vdp,
        0x3b80,
        &[
            7, 24, 3, 0x80, 7, 24, 1, 0x8e, 7, 80, 2, 0x04, 7, 81, 0, 0x0b, 7, 81, 0, 0x0f, 0xd0,
            0, 0, 0,
        ],
    );
    vram(vdp, 0x1800, &[0xf7, 0x81, 0xc3, 0xff].repeat(8));
    let palette = core::array::from_fn::<_, 64, _>(|i| u8::try_from((i * 13 + 7) % 64).unwrap());
    write_bytes(vdp, 3, 0, &palette);

    register(vdp, 0, 0x14);
    register(vdp, 1, 0x60);
    assert!(vdp.next_deadline() < START);
    advance_before(vdp, START);
    vdp.read_status();
}

fn signal_bytes(signal: Option<VideoSignal>) -> [u8; 3] {
    let (tag, code) = match signal {
        None => (0, 0),
        Some(VideoSignal::Active(code)) => (1, u16::from(code)),
        Some(VideoSignal::Border(code)) => (2, u16::from(code)),
        Some(VideoSignal::ActiveRgb444(code)) => (3, code),
        Some(VideoSignal::BorderRgb444(code)) => (4, code),
        Some(VideoSignal::Blank) => (5, 0),
        Some(VideoSignal::Sync) => (6, 0),
        Some(VideoSignal::ActiveTi(..) | VideoSignal::BorderTi(..)) => {
            panic!("Sega fixture emitted a discrete TI index")
        }
    };
    let [low, high] = code.to_le_bytes();
    [tag, low, high]
}

struct Capture {
    samples: Xxh64,
    frames: [VideoFrame; 2],
    trace: String,
    status: Option<(u8, bool)>,
}

impl Capture {
    fn new(config: Config) -> Self {
        Self {
            samples: Xxh64::new(0),
            frames: [1, 2].map(|field| VideoFrame::with_config(field, config)),
            trace: String::new(),
            status: None,
        }
    }

    fn observe(&mut self, vdp: &Vdp, tick: u64) {
        let status = (vdp.peek_status(), vdp.irq_asserted());
        if self.status != Some(status) {
            writeln!(
                self.trace,
                "{tick} status {:02x} irq {}",
                status.0,
                u8::from(status.1)
            )
            .unwrap();
            self.status = Some(status);
        }
    }

    fn advance_to(&mut self, vdp: &mut Vdp, cut: u64) {
        while vdp.next_deadline() < cut {
            let tick = vdp.next_deadline();
            vdp.advance_dot_with_video(|sample| {
                self.samples.put(&sample.tick.to_le_bytes());
                self.samples.put(&sample.line.to_le_bytes());
                self.samples.put(&sample.x.to_le_bytes());
                self.samples.put(&signal_bytes(Some(sample.signal)));
                let field = usize::try_from(sample.tick / FIELD - 1).unwrap();
                self.frames[field].record(sample);
            });
            self.observe(vdp, tick);
        }
    }

    fn read_ports(&mut self, vdp: &mut Vdp, tick: u64) {
        vdp.latch_h_counter();
        let [status, cleared, data, v, h] = [
            vdp.read_status(),
            vdp.read_status(),
            vdp.read_data(),
            vdp.read_v_counter(),
            vdp.read_h_counter(),
        ];
        writeln!(
            self.trace,
            "{tick} ports {status:02x} {cleared:02x} {data:02x} {v:02x} {h:02x}"
        )
        .unwrap();
        self.observe(vdp, tick);
    }

    fn finish(self, schema: u64, state: u64) -> String {
        let mut result = format!(
            "schema {schema:016x}\nstate {state:016x}\nsamples {:016x}\n",
            self.samples.finish()
        );
        for (index, frame) in self.frames.iter().enumerate() {
            let mut capture = Xxh64::new(0);
            for line in 0..LINES_PER_FIELD {
                for &signal in frame.row(line).unwrap() {
                    capture.put(&signal_bytes(signal));
                }
            }
            writeln!(result, "capture {} {:016x}", index + 1, capture.finish()).unwrap();
        }
        result.push_str(&self.trace);
        result
    }
}

fn prefix(vdp: &mut Vdp, case: &Case, capture: &mut Capture) {
    // Dot 317 has run on all revisions before these writes. GG still has
    // dot 318 pending, so the two line-latch phases see different inputs.
    capture.advance_to(vdp, at(1, 1, 317) + 1);
    register(vdp, 1, 0x63 | case.r1);
    register(vdp, 0, 0x18 | case.r0);
    for (line, dot) in [(2, 0), (7, 320), (8, 24), (10, 102)] {
        let tick = at(1, line, dot);
        capture.advance_to(vdp, tick + 1);
        capture.read_ports(vdp, tick);
    }
    capture.advance_to(vdp, CUT);
    command(vdp, 0x40, 0);
}

fn suffix(vdp: &mut Vdp, capture: &mut Capture) {
    capture.advance_to(vdp, CUT + 1);
    capture.read_ports(vdp, CUT);
    capture.advance_to(vdp, CUT + 4 * DOT_TICKS);
    capture.read_ports(vdp, CUT + 3 * DOT_TICKS);

    for (line, dot) in [(191, 318), (192, 320), (219, 35)] {
        let tick = at(1, line, dot);
        capture.advance_to(vdp, tick + 1);
        capture.read_ports(vdp, tick);
    }
    // Both revisions have latched before the return to Mode 4.
    capture.advance_to(vdp, at(2, 3, 318) + 1);
    register(vdp, 1, 0x60);
    register(vdp, 0, 0x14);
    capture.advance_to(vdp, END);
}

fn image(machine: &Synced<Vdp>) -> Vec<u8> {
    let mut scratch = Scratch::new(machine.sys.scalars());
    let mut bytes = vec![
        0;
        file::buffer_requirements(machine, &identity(), &mut scratch)
            .unwrap()
            .0
    ];
    let len = file::encode(machine, &identity(), &mut bytes, &mut scratch).unwrap();
    bytes.truncate(len);
    bytes
}

// Embed frozen baselines rather than writing expectations during a test run.
macro_rules! goldens {
    ($chip:literal) => {
        [
            golden!($chip, "graphics-i"),
            golden!($chip, "text"),
            golden!($chip, "graphics-ii"),
            golden!($chip, "multicolor"),
        ]
    };
}

macro_rules! golden {
    ($chip:literal, $mode:literal) => {{
        const DATA: &[u8] = include_bytes!(concat!(
            "../fixtures/sega_legacy/",
            $chip,
            "-",
            $mode,
            ".state"
        ));
        const TRACE: &str = include_str!(concat!(
            "../fixtures/sega_legacy/",
            $chip,
            "-",
            $mode,
            ".txt"
        ));
        (DATA, TRACE)
    }};
}

#[test]
fn sega_legacy_matches_pre_extraction_bytes() {
    for (revision, goldens) in [
        (Revision::Sms1, goldens!("sms1")),
        (Revision::Sms2, goldens!("sms2")),
        (Revision::GameGear3155377, goldens!("gg")),
    ] {
        for (case, (original, expected)) in CASES.iter().zip(goldens) {
            for restore in [false, true] {
                let context = format!("{revision:?} {}, restore {restore}", case.name);
                let mut live = machine(revision);
                upload(&mut live.sys, case);
                let mut capture = Capture::new(live.sys.config);
                prefix(&mut live.sys, case, &mut capture);
                live.set_cut(top_time::Time::md(CUT));

                if restore {
                    live = machine(revision);
                    let mut scratch = Scratch::new(live.sys.scalars());
                    let report = file::decode(
                        &mut live,
                        &identity(),
                        original,
                        &mut scratch,
                        &mut file::Directory::new(8),
                        file::MediaPolicy::Require,
                    )
                    .unwrap();
                    assert_eq!(
                        report.compatibility,
                        file::Compatibility::Exact,
                        "{context}"
                    );
                    assert_eq!(live.cut(), top_time::Time::md(CUT), "{context}");
                }
                let actual = image(&live);
                assert!(actual == original, "{context}: File image bytes differ");
                let mut scratch = Scratch::new(live.sys.scalars());
                let mut cache = HashCache::new(&live, &mut scratch);
                let state = hash(&mut live, &mut cache, &mut scratch).unwrap();
                let schema = live.schema_digest();
                suffix(&mut live.sys, &mut capture);
                assert_eq!(capture.finish(schema, state), expected, "{context}");
            }
        }
    }
}
