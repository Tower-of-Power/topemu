// SPDX-License-Identifier: MPL-2.0
//! ADR-0004 §10: no panic is reachable from guest data. Random memory, IACK
//! vectors, bus errors, IPL and RESET changes, waits, `Posted`/`Granted`/open
//! waits and `Pending` retries drive the core with overflow checks on
//! (`cargo test`). Every return is a stop point: its state must pass
//! `validate` and survive the scalar codec, and the run continues from the
//! decoded copy.
#![allow(clippy::cast_possible_truncation)]
use std::num::NonZeroU64;

use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, InputKind, Limit, Master,
    MasterId, ProbeEvent, Received, SampleAt, Size, Stop, Timing,
};
use top_m68000::{Config, Cpu, Inputs, M68000, Registers, Scc68070};
use top_state::{
    MachineIdentity, Pod, Put, Scratch, StateError, Synced,
    file::{self, Compatibility, CpuFile, Directory, FileMachine, Identity, MediaPolicy, PowerOn},
};
use top_time::{ClockDef, DomainId, Ratio};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64: deterministic and dependency-free.
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn word(&mut self) -> u32 {
        u32::from(self.next().to_le_bytes()[0]) << 8 | u32::from(self.next().to_le_bytes()[0])
    }
}

/// One outstanding record. `open` counts the calls that still see no end;
/// `scheduled` is set once the core has been told the effect.
#[derive(Clone, Copy)]
struct Record {
    seq: u32,
    cycle: Cycle,
    open: u8,
    scheduled: bool,
}

/// One master, 64 KiB mirrored through the 24-bit space. All times are on
/// the CPU's clock grid, as a real composition would report them.
struct FuzzBus {
    ram: Vec<u8>,
    rng: Rng,
    period: u64,
    free: u64,
    until: u64,
    record: Option<Record>,
    /// Instructions, address errors, interrupts, halts and resets seen.
    events: [u64; 5],
    halted: bool,
    reset_count: u64,
    reset_decided: u64,
}

impl FuzzBus {
    fn resolve(&mut self, req: &CycleReq) -> Cycle {
        let p = self.period;
        let grant = req.request.edge.max(self.free);
        let waits = if self.rng.below(4) == 0 {
            self.rng.below(6)
        } else {
            0
        };
        let end = grant + (4 + waits) * p;
        self.free = end;
        let at = (req.addr & 0xffff) as usize;
        let next = (at + 1) & 0xffff;
        let [_, _, upper, lower] = req.data.to_be_bytes();
        let mut status = if self.rng.below(48) == 0 {
            CycleStatus::BusError
        } else {
            CycleStatus::Ok
        };
        let data = match req.kind {
            CycleKind::Iack => {
                if self.rng.below(4) == 0 {
                    status = CycleStatus::BusError;
                }
                if self.rng.below(2) == 0 {
                    24 + ((req.addr >> 1) & 7)
                } else {
                    self.rng.word() & 0xff
                }
            }
            // The vector table is ROM, as in a Mega Drive cartridge.
            _ if req.kind.is_write() && at < 0x400 => req.data,
            _ if req.kind.is_write() => {
                if req.size == Size::Byte {
                    self.ram[at] = lower;
                } else {
                    self.ram[at] = upper;
                    self.ram[next] = lower;
                }
                req.data
            }
            _ if req.size == Size::Byte => u32::from(self.ram[at]),
            _ => u32::from(u16::from_be_bytes([self.ram[at], self.ram[next]])),
        };
        let sample = match self.rng.below(3) {
            0 => SampleAt::None,
            _ => SampleAt::At(grant + (1 + self.rng.below(3 + waits)) * p),
        };
        Cycle {
            grant,
            sample,
            effect: end - p,
            end,
            data,
            status,
        }
    }
}

impl Bus for FuzzBus {
    const OBSERVED: bool = true;

    fn probe(&mut self, event: &ProbeEvent) {
        let slot = match event {
            ProbeEvent::Insn { .. } => 0,
            ProbeEvent::AddressError { .. } => 1,
            ProbeEvent::Accept {
                kind: InputKind::Interrupt,
                ..
            } => 2,
            ProbeEvent::Accept {
                kind: InputKind::Halted,
                ..
            } => 3,
            ProbeEvent::Accept {
                kind: InputKind::Reset,
                ..
            } => 4,
            _ => return,
        };
        self.events[slot] += 1;
        self.halted = (self.halted || slot == 3) && slot != 4;
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        if let Some(record) = &mut self.record {
            assert_eq!(
                record.seq, req.seq,
                "a new request while a cycle is outstanding"
            );
            let cycle = record.cycle;
            if record.open > 0 {
                record.open -= 1;
                let sample = match cycle.sample {
                    SampleAt::At(edge) if edge > cycle.grant => SampleAt::Open,
                    other => other,
                };
                return Access::Granted(Timing {
                    grant: cycle.grant,
                    sample,
                    effect: None,
                    end: None,
                });
            }
            record.scheduled = true;
            return Access::Granted(Timing {
                grant: cycle.grant,
                sample: cycle.sample,
                effect: Some(cycle.effect),
                end: Some(cycle.end),
            });
        }
        if req.kind == CycleKind::Pin {
            let grant = req.request.edge;
            let end = grant + u64::from(req.extra_clocks) * self.period;
            let cycle = Cycle {
                grant,
                effect: end,
                end,
                sample: SampleAt::None,
                data: req.data,
                status: CycleStatus::Ok,
            };
            if end < self.until {
                return Access::Done(cycle);
            }
            self.record = Some(Record {
                seq: req.seq,
                cycle,
                open: 0,
                scheduled: true,
            });
            return Access::Granted(Timing {
                grant,
                effect: Some(end),
                end: Some(end),
                sample: SampleAt::None,
            });
        }
        if req.request.edge.max(self.free) >= self.until || self.rng.below(6) == 0 {
            return Access::Posted;
        }
        let cycle = self.resolve(req);
        let sample_first = matches!(cycle.sample, SampleAt::At(edge) if edge < cycle.effect);
        if !sample_first && cycle.effect < self.until && self.rng.below(3) != 0 {
            return Access::Done(cycle);
        }
        let open = if self.rng.below(3) == 0 {
            1 + (self.rng.below(3) as u8)
        } else {
            0
        };
        self.record = Some(Record {
            seq: req.seq,
            cycle,
            open,
            scheduled: false,
        });
        self.cycle(req)
    }

    fn finish(&mut self, _master: MasterId, seq: u32) -> Finish {
        let record = self.record.expect("finish without a grant");
        assert_eq!(record.seq, seq, "finish with another retry token");
        assert_eq!(record.open, 0, "finish before the record has an end");
        if record.cycle.effect >= self.until {
            return Finish::Pending;
        }
        if self.rng.below(3) == 0 {
            return Finish::Pending;
        }
        self.record = None;
        let cycle = record.cycle;
        Finish::Done(Cycle {
            sample: if matches!(cycle.sample, SampleAt::At(edge) if edge < cycle.effect) {
                SampleAt::None
            } else {
                cycle.sample
            },
            ..cycle
        })
    }

    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        self.reset_decided = self.reset_count;
        if self.record.take().is_some_and(|record| !record.scheduled) {
            self.free = at;
        }
        at.max(self.free)
    }

    fn granted(&self, _master: u8, seq: u32) -> bool {
        self.record.is_some_and(|record| record.seq == seq)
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

/// What the tests below need of a processor of the family.
trait Core: Master<Inputs = Inputs> + FileMachine<Config = Config, Scalars: CpuFile> {
    /// At a prefilled boundary, or at the start of the reset sequence.
    fn start(cfg: Config, regs: Registers, reset: bool) -> Self;
    fn seed(regs: Registers) -> Self::Scalars;
}

macro_rules! core {
    ($cpu:ty) => {
        impl Core for $cpu {
            fn start(cfg: Config, regs: Registers, reset: bool) -> Self {
                if reset {
                    Self::power_on(cfg, regs, 0)
                } else {
                    Self::from_registers(cfg, regs, 0)
                }
            }
            fn seed(regs: Registers) -> Self::Scalars {
                Self::scalar_seed(regs, 0).into()
            }
        }
    };
}
core!(M68000);
core!(Cpu<Scc68070>);

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Save, validate, encode, decode and restore: the core continues from the
/// decoded copy, so a state the codec or `validate` rejects fails the test.
fn round_trip<M: Core>(cpu: &mut M, seed: &M::Scalars) -> Result<(), StateError> {
    let mut saved = *seed;
    cpu.save_scalars(&mut saved);
    M::validate(&saved, cpu.config())?;
    let mut bytes = Bytes(Vec::new());
    saved.put(&mut bytes);
    let mut decoded = *seed;
    let mut src = bytes.0.as_slice();
    decoded.get(&mut src)?;
    if !src.is_empty() {
        return Err(StateError::InvalidScalar);
    }
    let mut again = Bytes(Vec::new());
    decoded.put(&mut again);
    assert_eq!(bytes.0, again.0, "the codec is not canonical");
    cpu.load_scalars(&decoded);
    Ok(())
}

/// The File form of the same stop point (ADR-0003 §6.2): the table indices
/// leave as a form-local address and come back as indices. A stop point the
/// adapter cannot name, or one that returns changed, fails the test.
struct FileRig<M: Core> {
    src: Synced<M>,
    dst: Synced<M>,
    scratch: Scratch<M>,
    directory: Directory,
    bytes: Vec<u8>,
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

impl<M: Core> FileRig<M> {
    fn new(cfg: Config, regs: Registers) -> Self {
        let identity = MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 0,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        };
        let synced = |instance| {
            Synced::new(
                M::start(cfg, regs, false),
                NonZeroU64::new(instance).expect("nonzero"),
                &identity,
            )
            .expect("a CPU without blocks")
        };
        let (src, dst) = (synced(1), synced(2));
        let mut scratch = Scratch::new(M::seed(regs));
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

    fn round_trip(&mut self, saved: &M::Scalars) -> Result<(), file::Error> {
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
        let mut loaded = *saved;
        self.dst.sys.save_scalars(&mut loaded);
        let (mut before, mut after) = (Bytes(Vec::new()), Bytes(Vec::new()));
        saved.put(&mut before);
        loaded.put(&mut after);
        assert_eq!(before.0, after.0, "the File form changed a stop point");
        Ok(())
    }
}

fn change_ipl(line: &mut Received, rng: &mut Rng, now: u64) {
    let level = rng.below(8) as u8;
    if level != line.level {
        line.edge_id += u64::from(level == 7);
        line.level = level;
        line.since = now;
    }
}

/// RESET more often while the core is halted, so a run keeps executing.
fn change_inputs(inputs: &mut Inputs, rng: &mut Rng, bus: &mut FuzzBus, now: u64) {
    let toggle_reset = if inputs.reset.level == 0 {
        rng.below(if bus.halted { 8 } else { 400 }) == 0
    } else {
        rng.below(2) == 0
    };
    if toggle_reset {
        inputs.reset.level ^= 1;
        if inputs.reset.level == 0 {
            inputs.reset.released = Some(now);
        } else {
            inputs.reset.edge_id += 1;
            inputs.reset.since = now;
            inputs.reset.released = None;
        }
    } else if rng.below(16) == 0 {
        change_ipl(&mut inputs.ipl, rng, now);
    }
    bus.reset_count = inputs.reset.edge_id;
}

#[test]
fn random_guest_data_and_inputs_never_panic() {
    random_guest::<M68000>(4_000);
}

#[test]
fn random_guest_data_and_inputs_never_panic_on_the_scc68070() {
    // Its address errors take longer, so fewer instructions fit in a call.
    random_guest::<Cpu<Scc68070>>(5_000);
}

fn random_guest<M: Core>(calls: u64) {
    let mut totals = [0_u64; 5];
    for seed in 1..=32_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut ram: Vec<u8> = (0..0x1_0000).map(|_| rng.next().to_le_bytes()[0]).collect();
        // Even stack and handler vectors, so most runs execute instead of
        // double-faulting at once. Everything else stays random.
        for low in (3..0x400).step_by(4) {
            ram[low] &= !1;
        }
        let period = 1 + rng.below(3);
        let mut bus = FuzzBus {
            ram,
            rng: Rng(rng.next() | 1),
            period,
            free: 0,
            until: 0,
            record: None,
            reset_count: 0,
            reset_decided: 0,
            events: [0; 5],
            halted: false,
        };
        let cfg = Config {
            master: 0,
            clock: ClockDef {
                domain: DomainId::Md,
                period: NonZeroU64::new(period).expect("nonzero"),
                phase: 0,
                cost: Ratio::IDENTITY,
            },
        };
        let regs = Registers {
            d: [rng.word(); 8],
            a: [rng.word(); 7],
            usp: rng.word() & !1,
            ssp: rng.word() & !1,
            sr: rng.word() as u16,
            au: rng.word() & !1,
            ird: rng.word() as u16,
            irc: rng.word() as u16,
        };
        let mut cpu = M::start(cfg, regs, rng.below(2) != 0);
        let codec_seed = M::seed(regs);
        let mut file_rig = FileRig::<M>::new(cfg, regs);
        let mut inputs = Inputs::default();
        let mut last = cpu.now();
        for call in 0..calls {
            let now = cpu.now();
            change_inputs(&mut inputs, &mut rng, &mut bus, now);
            let until = now + 1 + rng.below(64);
            bus.until = until;
            let steps = 1 + rng.below(16) as u32;
            if cpu.run(&mut bus, &inputs, Limit { until, steps }) == Stop::Dormant {
                cpu.skip_to(until);
            }
            assert!(
                cpu.now() >= last,
                "seed {seed}, call {call}: time went backwards"
            );
            last = cpu.now();
            if let Err(error) = round_trip(&mut cpu, &codec_seed) {
                panic!("seed {seed}, call {call}: a saved state does not restore: {error:?}");
            }
            // One stop point in eight, at a phase that differs per seed: the
            // File path costs about ten times the rest of the call.
            if (call + seed) % 8 == 0 {
                let mut saved = codec_seed;
                cpu.save_scalars(&mut saved);
                if let Err(error) = file_rig.round_trip(&saved) {
                    panic!("seed {seed}, call {call}: no File image of a stop point: {error:?}");
                }
            }
        }
        assert!(cpu.now() > 0, "seed {seed}: the core never advanced");
        for (total, seen) in totals.iter_mut().zip(bus.events) {
            *total += seen;
        }
    }
    // Instructions, address errors, interrupts, halts and resets all ran.
    assert!(
        totals[0] > 10_000 && totals[1..].iter().all(|&n| n > 100),
        "{totals:?}"
    );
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

impl<M: Core> FileRig<M> {
    /// The File image of a stop point.
    fn image(&mut self, saved: &M::Scalars) -> Vec<u8> {
        self.src.sys.load_scalars(saved);
        let used = file::encode(&self.src, &FILE_ID, &mut self.bytes, &mut self.scratch)
            .expect("a stop point has a File image");
        self.bytes[..used].to_vec()
    }

    /// Loads an edited image into the second machine. A refusal must leave
    /// that machine as it was; an accepted image must be the one encoding
    /// of the state it produced, which is returned.
    fn load(&mut self, bad: &[u8], seed: &M::Scalars) -> Result<M::Scalars, file::Error> {
        let mut state = *seed;
        self.dst.sys.save_scalars(&mut state);
        let mut before = Bytes(Vec::new());
        state.put(&mut before);
        let (dst, scratch, directory) = (&mut self.dst, &mut self.scratch, &mut self.directory);
        let result =
            caught(|| file::decode(dst, &FILE_ID, bad, scratch, directory, MediaPolicy::Require))
                .unwrap_or_else(|panic| panic!("decode panicked: {panic}"));
        self.dst.sys.save_scalars(&mut state);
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

impl<M: Core> FileRig<M> {
    /// A continuation written for another digest, or by a later revision, is
    /// refused by the name of the CPU and of the form (ADR-0003 §6.2).
    fn refuses_other_keys(&mut self, good: &[u8], seed: &M::Scalars, has_form: bool) {
        // The address is the payload's last 60 bytes: six fields, each
        // behind a 7-byte header. Form at 7, digest at 16, revision at 31.
        let chunk = cpu_chunk(good);
        let key = chunk.len() - 31 - 60;
        let at = chunk.start + 23 + key + 7;
        let form = u16::from_be_bytes(good[at..at + 2].try_into().expect("form"));
        let cpu = file::Key {
            tag: M::CHUNK,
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
                self.load(&alternate, seed).err(),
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
            self.load(&other_digest, seed).err(),
            Some(file::Error::Continuation(cpu, form))
        );
        let later_revision = edited(good, |p| p[key + 34] += 1);
        assert_eq!(
            self.load(&later_revision, seed).err(),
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
fn runs<M: Core>(mut cpu: M, mut bus: FuzzBus) -> Result<(), String> {
    let inputs = Inputs::default();
    let outcome = caught(|| {
        for _ in 0..40 {
            let until = cpu.now() + 1 + bus.rng.below(64);
            bus.until = until;
            if cpu.run(&mut bus, &inputs, Limit { until, steps: 8 }) == Stop::Dormant {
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
    edited_images::<M68000>();
}

#[test]
fn edited_file_images_are_refused_or_run_on_the_scc68070() {
    edited_images::<Cpu<Scc68070>>();
}

fn edited_images<M: Core>() {
    let (mut refused, mut accepted, mut ran) = (0_u64, 0_u64, 0_u64);
    for seed in 1..=3_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut ram: Vec<u8> = (0..0x1_0000).map(|_| rng.next().to_le_bytes()[0]).collect();
        for low in (3..0x400).step_by(4) {
            ram[low] &= !1;
        }
        let period = 1 + rng.below(3);
        let new_bus = |ram: Vec<u8>, rng: u64| FuzzBus {
            ram,
            rng: Rng(rng | 1),
            period,
            free: 0,
            until: 0,
            record: None,
            reset_count: 0,
            reset_decided: 0,
            events: [0; 5],
            halted: false,
        };
        let mut bus = new_bus(ram.clone(), rng.next());
        let cfg = Config {
            master: 0,
            clock: ClockDef {
                domain: DomainId::Md,
                period: NonZeroU64::new(period).expect("nonzero"),
                phase: 0,
                cost: Ratio::IDENTITY,
            },
        };
        let regs = Registers {
            d: [rng.word(); 8],
            a: [rng.word(); 7],
            usp: rng.word() & !1,
            ssp: rng.word() & !1,
            sr: rng.word() as u16,
            au: rng.word() & !1,
            ird: rng.word() as u16,
            irc: rng.word() as u16,
        };
        let mut cpu = M::start(cfg, regs, false);
        let seed_scalars = M::seed(regs);
        let mut rig = FileRig::<M>::new(cfg, regs);
        let mut inputs = Inputs::default();
        for _ in 0..400 {
            let now = cpu.now();
            change_inputs(&mut inputs, &mut rng, &mut bus, now);
            let until = now + 1 + rng.below(64);
            bus.until = until;
            let steps = 1 + rng.below(16) as u32;
            if cpu.run(&mut bus, &inputs, Limit { until, steps }) == Stop::Dormant {
                cpu.skip_to(until);
            }
            let mut saved = seed_scalars;
            cpu.save_scalars(&mut saved);
            let good = rig.image(&saved);

            rig.refuses_other_keys(&good, &seed_scalars, saved.has_continuation());

            for _ in 0..12 {
                let bad = edited(&good, |p| {
                    for _ in 0..=rng.below(3) {
                        let at = rng.below(p.len() as u64) as usize;
                        p[at] ^= 1 << rng.below(8);
                    }
                });
                let Ok(loaded) = rig.load(&bad, &seed_scalars) else {
                    refused += 1;
                    continue;
                };
                accepted += 1;
                let mut probe = M::start(cfg, regs, false);
                probe.load_scalars(&loaded);
                let outcome = runs(probe, new_bus(ram.clone(), rng.next()));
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
