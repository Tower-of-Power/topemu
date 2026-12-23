// SPDX-License-Identifier: MPL-2.0
//! ADR-0004 §10: no panic is reachable from guest data. Random memory,
//! acknowledge bytes, line changes, waits, `Granted`/`Pending` retries and
//! bounds drive the core with overflow checks on (`cargo test`). Every return
//! is a stop point: its File image (ADR-0003 §6.2) must load into another
//! instance as the same state.
use std::num::{NonZeroU32, NonZeroU64};

use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, MasterId,
    Received, SampleAt, Stop, Timing,
};
use top_state::{
    MachineIdentity, Pod, Put, Scratch, Stateful, Synced,
    file::{self, Compatibility, CpuFile, Directory, Identity, MediaPolicy, PowerOn},
};
use top_time::{DomainId, PalScClock};
use top_z80::{Registers, Silicon, Z80, Z80Config, Z80Inputs, Z80State};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64: deterministic and dependency-free.
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn byte(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// One master, flat 64 KiB, random waits and random two-call cycles.
struct FuzzBus {
    ram: Vec<u8>,
    rng: Rng,
    period: u64,
    free: u64,
    until: u64,
    granted: Option<(u32, Cycle)>,
    reset_count: u64,
    reset_decided: u64,
}

impl FuzzBus {
    fn resolve(&mut self, req: &CycleReq) -> Cycle {
        let base = match req.kind {
            CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite => 4,
            CycleKind::Iack => 6,
            _ => 3,
        };
        let grant = req.request.edge.max(self.free);
        let end = grant + (base + u64::from(req.extra_clocks) + self.rng.below(3)) * self.period;
        self.free = end;
        let addr =
            usize::from(req.addr.to_le_bytes()[0]) | usize::from(req.addr.to_le_bytes()[1]) << 8;
        let data = match req.kind {
            CycleKind::Write => {
                self.ram[addr] = req.data.to_le_bytes()[0];
                req.data
            }
            CycleKind::IoWrite => req.data,
            CycleKind::IoRead | CycleKind::Iack => u32::from(self.rng.byte()),
            _ => u32::from(self.ram[addr]),
        };
        Cycle {
            grant,
            sample: SampleAt::At(end - self.period),
            effect: if matches!(req.kind, CycleKind::Fetch | CycleKind::Iack) {
                end - 2 * self.period
            } else {
                end
            },
            end,
            data,
            status: CycleStatus::Ok,
        }
    }
}

const fn timing(cycle: Cycle) -> Timing {
    Timing {
        grant: cycle.grant,
        sample: cycle.sample,
        effect: Some(cycle.effect),
        end: Some(cycle.end),
    }
}

impl Bus for FuzzBus {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if let Some((seq, cycle)) = self.granted {
            assert_eq!(seq, req.seq, "a new request while a cycle is outstanding");
            return Access::Granted(timing(cycle));
        }
        if req.request.edge.max(self.free) >= self.until || self.rng.below(5) == 0 {
            return Access::Posted;
        }
        let cycle = self.resolve(req);
        if !timing(cycle).result_first() || cycle.effect >= self.until || self.rng.below(4) == 0 {
            self.granted = Some((req.seq, cycle));
            return Access::Granted(timing(cycle));
        }
        Access::Done(cycle)
    }

    fn finish(&mut self, _master: MasterId, seq: u32) -> Finish {
        let (granted, cycle) = self.granted.expect("finish without a grant");
        assert_eq!(granted, seq, "finish with another retry token");
        if cycle.effect >= self.until {
            return Finish::Pending;
        }
        if self.rng.below(3) == 0 {
            return Finish::Pending;
        }
        self.granted = None;
        Finish::Done(Cycle {
            sample: if timing(cycle).result_first() {
                cycle.sample
            } else {
                SampleAt::None
            },
            ..cycle
        })
    }

    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        self.reset_decided = self.reset_count;
        self.granted = None;
        at.max(self.free)
    }

    fn granted(&self, _master: u8, seq: u32) -> bool {
        self.granted.is_some_and(|(token, _)| token == seq)
    }

    fn dismiss(&mut self, _master: u8, _at: u64) {
        self.reset_decided = self.reset_count;
    }
    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
}

fn toggle(line: &mut Received, ids: &mut u64, now: u64) {
    *ids += 1;
    *line = Received {
        level: u8::from(line.level == 0),
        since: now,
        edge_id: *ids,
    };
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

const FILE_ID: Identity<'static> = Identity {
    major: 0,
    release: 1,
    power: PowerOn {
        seed: file::DEFAULT_SEED,
        profile: file::FillProfile::Seeded,
    },
    fields: &[],
    manifest: &[],
};

/// The table indices leave as a form-local address and come back as
/// indices. A stop point the adapter cannot name, or one that returns
/// changed, fails the test.
struct FileRig {
    src: Synced<Z80>,
    dst: Synced<Z80>,
    scratch: Scratch<Z80>,
    directory: Directory,
    bytes: Vec<u8>,
}

impl FileRig {
    fn new(cfg: Z80Config, registers: Registers) -> Self {
        let identity = MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 0,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        };
        let synced = |instance| {
            Synced::new(
                Z80::new(cfg, registers, 0),
                NonZeroU64::new(instance).expect("nonzero"),
                &identity,
            )
            .expect("a CPU without blocks")
        };
        let (src, dst) = (synced(1), synced(2));
        let mut scratch = Scratch::new(*src.sys.state());
        let bytes = vec![
            0;
            file::buffer_requirements(&src, &FILE_ID, &mut scratch)
                .expect("bound")
                .0
        ];
        Self {
            src,
            dst,
            scratch,
            directory: Directory::new(2),
            bytes,
        }
    }

    fn round_trip(&mut self, saved: &Z80State) -> Result<(), file::Error> {
        self.src.sys.load_scalars(saved);
        let used = file::encode(&self.src, &FILE_ID, &mut self.bytes, &mut self.scratch)?;
        let report = file::decode(
            &mut self.dst,
            &FILE_ID,
            &self.bytes[..used],
            &mut self.scratch,
            &mut self.directory,
            MediaPolicy::Require,
        )?;
        assert_eq!(report.compatibility, Compatibility::Exact);
        let (mut before, mut after) = (Bytes(Vec::new()), Bytes(Vec::new()));
        let mut canonical = *saved;
        self.src.sys.save_scalars(&mut canonical);
        canonical.put(&mut before);
        self.dst.sys.state().put(&mut after);
        assert_eq!(before.0, after.0, "the File form changed a stop point");
        Ok(())
    }
}

#[test]
fn random_guest_data_and_inputs_never_panic() {
    let silicons = [Silicon::Nmos, Silicon::Cmos, Silicon::NecNmos];
    for seed in 1..=48_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let ram = (0..0x1_0000).map(|_| rng.byte()).collect();
        let mut bus = FuzzBus {
            ram,
            rng: Rng(rng.next() | 1),
            period: 1,
            free: 0,
            until: 0,
            granted: None,
            reset_count: 0,
            reset_decided: 0,
        };
        let pick = usize::from(rng.byte()) % silicons.len();
        let short_period = NonZeroU32::new(1 + u32::from(rng.byte() % 3)).expect("nonzero");
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: if seed % 4 == 0 {
                PalScClock::CPU_PSG_PERIOD
            } else {
                short_period
            },
            silicon: silicons[pick],
            private_ram_halt: rng.below(2) == 0,
        };
        bus.period = u64::from(cfg.period.get());
        let registers = Registers {
            sp: u16::from_le_bytes([rng.byte(), rng.byte()]),
            im: rng.byte() % 3,
            iff1: true,
            iff2: true,
            ..Registers::power_on()
        };
        let mut cpu = Z80::new(cfg, registers, 0);
        let mut file_rig = FileRig::new(cfg, registers);
        let mut inputs = Z80Inputs::default();
        let mut ids = [0_u64; 4];
        for call in 0..4_000 {
            let now = cpu.now();
            if rng.below(8) == 0 {
                match rng.below(16) {
                    0..=4 => toggle(&mut inputs.busreq, &mut ids[0], now),
                    5..=10 => toggle(&mut inputs.int, &mut ids[1], now),
                    11..=14 => toggle(&mut inputs.nmi, &mut ids[2], now),
                    _ => {
                        inputs.reset.level ^= 1;
                        if inputs.reset.level != 0 {
                            inputs.reset.edge_id += 1;
                            inputs.reset.since = now;
                            inputs.reset.released = None;
                        } else {
                            inputs.reset.released = Some(now);
                        }
                    }
                }
            }
            bus.reset_count = inputs.reset.edge_id;
            let scale = if cfg.period == PalScClock::CPU_PSG_PERIOD {
                bus.period
            } else {
                1
            };
            let until = now + 1 + rng.below(16) * scale;
            bus.until = until;
            let steps = 1 + u32::from(rng.byte() % 4);
            if cpu.run(&mut bus, &inputs, Limit { until, steps }) == Stop::Dormant {
                cpu.skip_to(until);
            }
            assert!(cpu.now() >= now, "seed {seed}: time went backwards");
            // One stop point in eight, at a phase that differs per seed: the
            // File path dominates the cost of the call.
            if (call + seed) % 8 == 0 {
                if let Err(error) = file_rig.round_trip(cpu.state()) {
                    panic!("seed {seed}, call {call}: no File image of a stop point: {error:?}");
                }
            }
        }
        assert!(cpu.now() > 0, "seed {seed}: the core never advanced");
    }
}

/// Where the CPU chunk sits in an image: header, identity chunk, CPU chunk.
fn cpu_chunk(image: &[u8]) -> std::ops::Range<usize> {
    let len = |at: usize| {
        31 + u32::from_be_bytes(image[at + 19..at + 23].try_into().expect("length")) as usize
    };
    let at = 22 + len(22);
    at..at + len(at)
}

/// Applies `change` to the CPU chunk's payload and seals the chunk again, so
/// the reader's checks past the checksum are the ones that answer.
fn edited(image: &[u8], change: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut bad = image.to_vec();
    let chunk = &mut bad[cpu_chunk(image)];
    let end = chunk.len() - 8;
    change(&mut chunk[23..end]);
    let sum = top_state::xxh64(0, &chunk[..end]);
    chunk[end..].copy_from_slice(&sum.to_be_bytes());
    bad
}

thread_local! {
    static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static CAUGHT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Runs `f` and returns the message of its panic. Only that panic is kept
/// off the test output: every other one keeps the default report.
fn caught<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if QUIET.get() {
                CAUGHT.set(info.to_string());
            } else {
                default(info);
            }
        }));
    });
    QUIET.set(true);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    QUIET.set(false);
    result.map_err(|_| CAUGHT.take())
}

impl FileRig {
    /// The File image of a stop point.
    fn image(&mut self, saved: &Z80State) -> Vec<u8> {
        self.src.sys.load_scalars(saved);
        let used = file::encode(&self.src, &FILE_ID, &mut self.bytes, &mut self.scratch)
            .expect("a stop point has a File image");
        self.bytes[..used].to_vec()
    }

    /// Loads an edited image into the second machine. A refusal must leave
    /// that machine as it was; an accepted image must be the one encoding
    /// of the state it produced, which is returned.
    fn load(&mut self, bad: &[u8]) -> Result<Z80State, file::Error> {
        let mut before = Bytes(Vec::new());
        self.dst.sys.state().put(&mut before);
        let (dst, scratch, directory) = (&mut self.dst, &mut self.scratch, &mut self.directory);
        let result =
            caught(|| file::decode(dst, &FILE_ID, bad, scratch, directory, MediaPolicy::Require))
                .unwrap_or_else(|panic| panic!("decode panicked: {panic}"));
        let state = *self.dst.sys.state();
        if let Err(error) = result {
            let mut after = Bytes(Vec::new());
            state.put(&mut after);
            assert_eq!(before.0, after.0, "a refused File changed the machine");
            return Err(error);
        }
        let mut again = vec![0; self.bytes.len()];
        let used = file::encode(&self.dst, &FILE_ID, &mut again, &mut self.scratch)
            .expect("an accepted state has a File image");
        assert_eq!(again[..used], *bad, "an accepted File is not canonical");
        Ok(state)
    }
}

impl FileRig {
    /// A continuation written for another digest, or by a later revision, is
    /// refused by the name of the CPU and of the form (ADR-0003 §6.2).
    fn refuses_other_keys(&mut self, good: &[u8], has_form: bool) {
        // The address is the payload's last 60 bytes: six fields, each
        // behind a 7-byte header. Form at 7, digest at 16, revision at 31.
        let chunk = cpu_chunk(good);
        let key = chunk.len() - 31 - 60;
        let at = chunk.start + 23 + key + 7;
        let form = u16::from_be_bytes(good[at..at + 2].try_into().expect("form"));
        let cpu = file::Key {
            tag: Z80::CHUNK,
            path: [0; 4],
            kind: 1,
        };
        let segment = good[at + 35];
        if has_form {
            assert_ne!(segment, u8::MAX);
            // A sentinel is never another spelling of a real step, including
            // when the step's raw table index happens to be zero.
            let alternate = edited(good, |p| p[key + 42] = u8::MAX);
            assert_eq!(
                self.load(&alternate).err(),
                Some(file::Error::Continuation(cpu, form))
            );
        } else {
            assert_eq!(segment, u8::MAX);
            assert_eq!(form, 0);
            assert_eq!(&good[at + 9..at + 17], &[0; 8]); // digest
            assert_eq!(&good[at + 24..at + 28], &[0; 4]); // behaviour revision
            assert_eq!(&good[at + 43..at + 45], &[0; 2]); // step
            assert_eq!(good[at + 52], 0); // position
        }
        let other_digest = edited(good, |p| p[key + 23] ^= 1);
        assert_eq!(
            self.load(&other_digest).err(),
            Some(file::Error::Continuation(cpu, form))
        );
        let later_revision = edited(good, |p| p[key + 34] += 1);
        assert_eq!(
            self.load(&later_revision).err(),
            if has_form {
                Some(file::Error::Newer)
            } else {
                Some(file::Error::Continuation(cpu, form))
            }
        );
    }
}

/// Runs a core from a state an edited File produced. The record that state
/// expects is gone, so an assertion of this harness about it is not the
/// core's; a panic inside the core is, and is returned.
fn runs(mut cpu: Z80, mut bus: FuzzBus, inputs: &Z80Inputs) -> Result<(), String> {
    let outcome = caught(|| {
        for _ in 0..40 {
            let until = cpu.now() + 1 + bus.rng.below(16);
            bus.until = until;
            if cpu.run(&mut bus, inputs, Limit { until, steps: 4 }) == Stop::Dormant {
                cpu.skip_to(until);
            }
        }
    });
    match outcome {
        Err(panic) if panic.contains("tests/fuzz.rs") => Ok(()),
        other => other,
    }
}

/// ADR-0003 §13 tests 10 and 11 on images of real stop points. A File whose
/// CPU chunk was edited and resealed is refused with the machine untouched,
/// or it is a state the core accepts, writes back byte for byte and runs. A
/// continuation written for another digest or a later revision is refused
/// by the name of the CPU and the form.
#[test]
fn edited_file_images_are_refused_or_run() {
    let (mut refused, mut accepted, mut ran) = (0_u64, 0_u64, 0_u64);
    for seed in 1..=4_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let ram: Vec<u8> = (0..0x1_0000).map(|_| rng.byte()).collect();
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::new(1 + u32::from(rng.byte() % 3)).expect("nonzero"),
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        let new_bus = |ram: Vec<u8>, rng: u64| FuzzBus {
            ram,
            rng: Rng(rng | 1),
            period: u64::from(cfg.period.get()),
            free: 0,
            until: 0,
            granted: None,
            reset_count: 0,
            reset_decided: 0,
        };
        let mut bus = new_bus(ram.clone(), rng.next());
        let registers = Registers {
            sp: u16::from_le_bytes([rng.byte(), rng.byte()]),
            im: rng.byte() % 3,
            iff1: true,
            iff2: true,
            ..Registers::power_on()
        };
        let mut cpu = Z80::new(cfg, registers, 0);
        let mut rig = FileRig::new(cfg, registers);
        let mut inputs = Z80Inputs::default();
        let mut ids = [0_u64; 2];
        for _ in 0..400 {
            let now = cpu.now();
            match rng.below(64) {
                0 => toggle(&mut inputs.int, &mut ids[0], now),
                1 => toggle(&mut inputs.nmi, &mut ids[1], now),
                _ => {}
            }
            let until = now + 1 + rng.below(16);
            bus.until = until;
            let steps = 1 + u32::from(rng.byte() % 4);
            if cpu.run(&mut bus, &inputs, Limit { until, steps }) == Stop::Dormant {
                cpu.skip_to(until);
            }
            let good = rig.image(cpu.state());

            rig.refuses_other_keys(&good, cpu.state().has_continuation());

            for _ in 0..12 {
                let bad = edited(&good, |p| {
                    for _ in 0..=rng.below(3) {
                        let at = usize::try_from(rng.below(p.len() as u64)).expect("offset");
                        p[at] ^= 1 << rng.below(8);
                    }
                });
                let Ok(loaded) = rig.load(&bad) else {
                    refused += 1;
                    continue;
                };
                accepted += 1;
                let mut probe = Z80::new(cfg, registers, 0);
                probe.load_scalars(&loaded);
                let outcome = runs(probe, new_bus(ram.clone(), rng.next()), &inputs);
                if let Err(panic) = outcome {
                    panic!("seed {seed}: the core panicked from an accepted File: {panic}");
                }
                ran += 1;
            }
        }
    }
    assert!(
        refused > 5_000 && accepted > 500 && ran > 250,
        "{refused} {accepted} {ran}"
    );
}

/// File version 3 did not record where an instruction started. The fixture is
/// a version 3 CPU chunk framed independently of this crate's encoder: a Z80
/// at $8001, past the DD prefix it fetched from $8000. The migrated state must
/// say that the start is unknown, and the next instruction must be located.
#[test]
fn a_version_3_chunk_has_no_location_until_the_instruction_ends() {
    let hex: String = include_str!("fixtures/cpu-v3.hex").lines().collect();
    let chunk: Vec<u8> = hex
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).expect("hex"), 16).expect("hex"))
        .collect();
    let cfg = Z80Config {
        master: 0,
        domain: DomainId::Md,
        period: NonZeroU32::MIN,
        silicon: Silicon::Nmos,
        private_ram_halt: false,
    };
    let mut rig = FileRig::new(cfg, Registers::power_on());
    let mut image = rig.image(Z80::new(cfg, Registers::power_on(), 0).state());
    let current = cpu_chunk(&image);
    assert_eq!(chunk[9..11], [0, 3]);
    assert_eq!(chunk[..9], image[current.start..current.start + 9]);
    drop(image.splice(current, chunk));
    let report = file::decode(
        &mut rig.dst,
        &FILE_ID,
        &image,
        &mut rig.scratch,
        &mut rig.directory,
        MediaPolicy::Require,
    )
    .expect("a version 3 chunk migrates");
    assert_eq!(report.compatibility, Compatibility::Migrated);

    let mut cpu = Z80::new(cfg, Registers::power_on(), 0);
    cpu.load_scalars(rig.dst.sys.state());
    assert_eq!(cpu.state().regs.pc, 0x8001);
    assert_eq!(cpu.debug_location(false), None);
    assert_eq!(cpu.debug_location(true), None);

    // LD IX,$1234 behind its prefix, then NOPs.
    let mut ram = vec![0; 0x1_0000];
    ram[0x8000..0x8004].copy_from_slice(&[0xdd, 0x21, 0x34, 0x12]);
    let mut bus = FuzzBus {
        ram,
        rng: Rng(1),
        period: 1,
        free: 0,
        until: 0,
        granted: None,
        reset_count: 0,
        reset_decided: 0,
    };
    let inputs = Z80Inputs::default();
    for _ in 0..200 {
        let until = cpu.now() + 1;
        bus.until = until;
        cpu.run(&mut bus, &inputs, Limit { until, steps: 1 });
        if let Some(pc) = cpu.debug_location(false) {
            assert_eq!((pc, cpu.state().regs.ix), (0x8004, 0x1234));
            return;
        }
        assert_eq!(cpu.state().regs.ix, 0);
    }
    panic!("the prefixed instruction never ended");
}
