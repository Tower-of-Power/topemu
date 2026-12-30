// SPDX-License-Identifier: MPL-2.0
use std::{hint::black_box, num::NonZeroU64, time::Instant};

use top_core::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_core::{
    Board, Composition, Exec, Inspect, Md, MdCpuOnly, MdWithDormantMaster, Observer, Play,
    RunOutcome, Silent, System, TableKind, Time,
};

mod debug_hit;
mod frontend;
mod run_ahead;
mod session;

#[path = "../../../crates/top-core/tests/support/mod.rs"]
mod support;
#[path = "../../../crates/top-core/tests/support/svp.rs"]
mod svp;
#[path = "../../../crates/top-core/tests/support/zex.rs"]
mod zex;

use support::{emit, header, machine, sound_boot};

const NTSC_HZ: u64 = 3 * 53_693_175;
const WARMUP: u64 = 1;

fn cartridge_file(name: &str) -> Option<&'static str> {
    match name {
        "full" | "full-chunked" | "full-whole" | "full-refill" | "full-fresh" | "full-sinks"
        | "full-field-sinks" | "full-session" | "h40-resolver" => Some("full-machine.bin"),
        "ordinary" => Some("ordinary.bin"),
        "game" | "game-chunked" | "game-whole" | "game-sinks" | "game-field-sinks"
        | "game-session" => Some("game.bin"),
        "dma" => Some("dma.bin"),
        "game-h32" | "h32-resolver" => Some("game-h32.bin"),
        "game-pal" => Some("game-pal.bin"),
        _ => None,
    }
}

fn board(name: &str) -> Board {
    Board {
        pal: name == "game-pal",
        ..Board::EARLY_NTSC
    }
}

fn ticks_per_second(name: &str) -> u64 {
    if board(name).pal {
        3 * 53_203_424
    } else {
        NTSC_HZ
    }
}

fn workload(name: &str) -> (Vec<u8>, u32) {
    if let Some(file) = cartridge_file(name) {
        let dir = std::path::PathBuf::from(
            std::env::var_os("TOP_MD_TESTROM_DIR")
                .expect("assemble the workload in testroms and set TOP_MD_TESTROM_DIR"),
        );
        return (
            std::fs::read(dir.join(file)).expect("read the assembled cartridge"),
            3,
        );
    }
    let mut rom = header();
    match name {
        "idle" => {
            emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
            (rom, 100_000)
        }
        "main" | "both" | "both-three" => {
            if name != "main" {
                // LD HL,$1000 / INC (HL) / JR back to INC.
                sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
            }
            // ADDQ.W #1,$FF0000 / BRA.S loop.
            emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
            (rom, 3)
        }
        "zexall" => (zex::zex_rom("zexall", 0..1).0, 3),
        _ => panic!(
            "usage: md-bench [idle|main|both|both-three|zexall|full|full-sinks|ordinary|game|game-sinks|dma|game-h32|game-pal] | md-bench hold WORKLOAD SECONDS"
        ),
    }
}

trait Output<C: Composition> {
    fn run<X: Exec>(
        md: &mut System<C>,
        exec: &mut X,
        target: Time,
        recovery: &mut top_core::Slot<C::Machine>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: top_core::Rewind;
}

struct Headless;

impl<C: Composition> Output<C> for Headless {
    fn run<X: Exec>(
        md: &mut System<C>,
        exec: &mut X,
        target: Time,
        recovery: &mut top_core::Slot<C::Machine>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: top_core::Rewind,
    {
        md.run_until(exec, target, recovery)
    }
}

struct WithSinks;
struct NullSink;

impl FrameSink for NullSink {
    fn span(&mut self, _: Span, codes: &[PixelCode]) {
        black_box(codes);
    }
}

impl AudioSink for NullSink {
    fn push(&mut self, batch: PcmBatch<'_>) {
        black_box(batch.frames);
    }
}

impl Output<Md> for WithSinks {
    fn run<X: Exec>(
        md: &mut System<Md>,
        exec: &mut X,
        target: Time,
        recovery: &mut top_core::Slot<top_core::MdMachine>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: top_core::Rewind,
    {
        let (mut video, mut audio) = (NullSink, NullSink);
        while md.cut().edge < target.edge {
            let field = md
                .predict_field()
                .expect("predict the next benchmark field");
            let cut = Time::md(field.end.min(target.edge));
            let outcome = md.run_with_sinks(exec, cut, recovery, &mut video, &mut audio);
            if !matches!(outcome, RunOutcome::Reached(reached) if reached == cut) {
                return outcome;
            }
        }
        RunOutcome::Reached(target)
    }
}

/// `md-bench hold WORKLOAD SECONDS`: warm up one emulated second, print
/// `READY <pid>`, wait for a line on stdin, run SECONDS emulated seconds
/// under `Play` on the main thread, print `DONE`, and wait for another
/// line. `tools/md-profile.py` counts and samples the thread in between.
fn hold(name: &str, seconds: u64) {
    if name.starts_with("svp-") {
        return hold_run::<_, Headless>(name, seconds, svp::machine(name, 1));
    }
    let (rom, _) = workload(name);
    if let Some(mode) = std::env::var_os("TOP_MD_FIXED_DEBUG") {
        hold_fixed(
            name,
            seconds,
            &rom,
            mode.to_str().expect("UTF-8 benchmark mode"),
        );
    } else if ["-chunked", "-whole", "-refill", "-fresh"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
    {
        session::hold_runtime_cost(machine(board(name), &rom, 1), seconds, name);
    } else if matches!(name, "h40-resolver" | "h32-resolver") {
        session::hold_resolver(
            machine(board(name), &rom, 1),
            seconds,
            name == "h40-resolver",
        );
    } else if matches!(
        name,
        "full-field-sinks" | "full-session" | "game-field-sinks" | "game-session"
    ) {
        session::hold(
            machine(board(name), &rom, 1),
            seconds,
            name.ends_with("-session"),
        );
    } else if matches!(name, "full-sinks" | "game-sinks") {
        hold_run::<_, WithSinks>(name, seconds, machine(board(name), &rom, 1));
    } else if name == "both-three" {
        hold_run::<_, Headless>(
            name,
            seconds,
            MdWithDormantMaster::machine(&rom, NonZeroU64::MIN),
        );
    } else if cartridge_file(name).is_some() {
        hold_run::<_, Headless>(name, seconds, machine(board(name), &rom, 1));
    } else {
        hold_run::<_, Headless>(name, seconds, MdCpuOnly::machine(&rom, NonZeroU64::MIN));
    }
}

// Two live RAM subscriptions outside the authored full workload's data accesses.
fn hold_access_miss(name: &str, seconds: u64, rom: &[u8], kind: top_host_api::AccessKind) {
    use top_host_api::{AccessPhase, AccessSpace, Probe, Rule, RuleAction, RuleSelector};
    let mut session = top_session::DebugSession::new(machine(board(name), rom, 1));
    for (source, space, address, lanes) in [
        (top_session::M68K, top_session::M68K_SPACE, 0xff_8000, 3),
        (top_session::Z80, top_session::Z80_SPACE, 0x1800, 1),
    ] {
        session
            .set_rule(Rule {
                source,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(space),
                    addresses: address..=address,
                    kind,
                    phase: AccessPhase::Post,
                    lanes,
                    value: None,
                    status: None,
                    action: RuleAction::Stop,
                },
            })
            .unwrap();
    }
    fixed_protocol(seconds, |end| {
        while session.cut().edge < end {
            session.bench_debug_interval(Time::md((session.cut().edge + 896_040).min(end)));
        }
    });
}

// ADR-0013 r2. Each mode uses the same fixed cuts, slots and output sinks.
fn hold_fixed(name: &str, seconds: u64, rom: &[u8], mode: &str) {
    use top_core::{Apply, Event, Flow, ProbeEvent, RuleMatch};
    use top_probe::{MdRules, Mux as MdDebug};

    struct Mux;
    impl Observer for Mux {
        type Reason = Vec<RuleMatch<()>>;
        const ENABLED: bool = true;
        const BUS_STREAMS: bool = false;

        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
            if matches!(event, ProbeEvent::Insn { master: 0, at, .. } if *at == u64::MAX) {
                Flow::Stop(vec![RuleMatch {
                    rule_id: 1,
                    reason: (),
                }])
            } else {
                Flow::Continue
            }
        }
    }
    impl top_core::Rewind for Mux {
        type Mark = ();

        fn mark(&mut self) {}
        fn rewind(&mut self, (): &()) {}
    }

    if mode == "read-miss" {
        hold_access_miss(name, seconds, rom, top_host_api::AccessKind::Read);
    } else if mode == "write-miss" {
        hold_access_miss(name, seconds, rom, top_host_api::AccessKind::Write);
    } else if matches!(mode, "conditional-pc" | "conditional-event") {
        use top_host_api::{ANY_EVENT_SOURCE, Probe, Rule, RuleOptions, RuleSelector, RuleTrigger};
        let mut session = top_session::DebugSession::new(machine(board(name), rom, 1));
        let (source, trigger, predicate) = if mode == "conditional-pc" {
            (
                top_session::M68K,
                RuleTrigger::Pc(0xff_fffe),
                "m68k.D0 == 1",
            )
        } else {
            (
                ANY_EVENT_SOURCE,
                RuleTrigger::Event {
                    kind: top_core::observe::KIND_LINE_START,
                    claim: None,
                },
                "line == 600",
            )
        };
        session
            .set_rule(Rule {
                source,
                selector: RuleSelector::Conditional {
                    trigger,
                    options: RuleOptions {
                        condition: Some(predicate.into()),
                        ..Default::default()
                    },
                },
            })
            .unwrap();
        fixed_protocol(seconds, |end| {
            while session.cut().edge < end {
                session.bench_debug_interval(Time::md((session.cut().edge + 896_040).min(end)));
            }
        });
    } else if mode.starts_with("shipping-") {
        let mut exec = Inspect::trace(MdDebug::default(), TableKind::Fast);
        assert!(exec.break_on_pc(1, top_core::MasterSlot::M68000, u32::MAX));
        run_fixed(
            name,
            seconds,
            rom,
            mode.strip_prefix("shipping-").unwrap(),
            exec,
        );
    } else {
        run_fixed(
            name,
            seconds,
            rom,
            mode,
            Inspect::trace(Mux, TableKind::Fast),
        );
    }
}

fn run_fixed<O, R>(name: &str, seconds: u64, rom: &[u8], mode: &str, mut exec: Inspect<O>)
where
    O: Observer<Reason = Vec<top_core::RuleMatch<R>>> + top_core::Rewind,
    R: std::fmt::Debug + PartialEq,
{
    assert_eq!(name, "full");
    let mut md = machine(board(name), rom, 1);
    exec.stopping = mode == "armed";
    let mut recovery = md.slot();
    let mut at_ceiling = md.slot();
    let (mut video, mut audio) = (NullSink, NullSink);
    let mut run = |md: &mut System<Md>, end: u64| {
        while md.cut().edge < end {
            let target = Time::md((md.cut().edge + 896_040).min(end));
            match mode {
                "play" => assert_eq!(
                    md.run_with_sinks(&mut Play, target, &mut recovery, &mut video, &mut audio),
                    RunOutcome::Reached(target)
                ),
                "trace" => assert_eq!(
                    md.run_with_sinks(&mut exec, target, &mut recovery, &mut video, &mut audio),
                    RunOutcome::Reached(target)
                ),
                "armed" => assert_eq!(
                    md.run_stoppable(
                        &mut exec,
                        target,
                        &mut recovery,
                        &mut at_ceiling,
                        &mut video,
                        &mut audio
                    ),
                    RunOutcome::Reached(target)
                ),
                _ => panic!("TOP_MD_FIXED_DEBUG expects play, trace or armed"),
            }
        }
    };
    fixed_protocol(seconds, |end| run(&mut md, end));
}

fn fixed_protocol(seconds: u64, mut run: impl FnMut(u64)) {
    use std::io::{BufRead, Write};
    let wait = || {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).unwrap();
    };
    run(NTSC_HZ);
    println!("READY {}", std::process::id());
    std::io::stdout().flush().unwrap();
    wait();
    run(NTSC_HZ * (1 + seconds));
    println!("DONE");
    std::io::stdout().flush().unwrap();
    wait();
}

fn hold_run<C: Composition, O: Output<C>>(name: &str, seconds: u64, mut md: System<C>) {
    use std::io::{BufRead, Write};
    // The SVP fixtures keep the NTSC field geometry fixed. Count whole
    // fields so md-profile can report instructions per field directly.
    let ticks = if name.starts_with("svp-") {
        60 * 3 * 3420 * 262
    } else {
        ticks_per_second(name)
    };
    let cuts = |s| Time::md(ticks * s);
    let mut recovery = md.slot();
    assert_eq!(
        O::run(&mut md, &mut Play, cuts(WARMUP), &mut recovery),
        RunOutcome::Reached(cuts(WARMUP))
    );
    let wait = || {
        let mut line = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .expect("read stdin");
    };
    println!("READY {}", std::process::id());
    std::io::stdout().flush().expect("flush stdout");
    wait();
    let end = cuts(WARMUP + seconds);
    assert_eq!(
        black_box(O::run(&mut md, &mut Play, end, &mut recovery)),
        RunOutcome::Reached(end)
    );
    println!("DONE");
    std::io::stdout().flush().expect("flush stdout");
    wait();
}

fn benchmark(name: &str) {
    if name.starts_with("svp-") {
        return measure::<_, Headless>(name, 3, |id| svp::machine(name, id));
    }
    let (rom, seconds) = workload(name);
    if matches!(name, "full-sinks" | "game-sinks") {
        measure::<_, WithSinks>(name, seconds, |id| machine(board(name), &rom, id));
    } else if name == "both-three" {
        measure::<_, Headless>(name, seconds, |id| {
            MdWithDormantMaster::machine(&rom, NonZeroU64::new(id).unwrap())
        });
    } else if cartridge_file(name).is_some() {
        measure::<_, Headless>(name, seconds, |id| machine(board(name), &rom, id));
    } else {
        measure::<_, Headless>(name, seconds, |id| {
            MdCpuOnly::machine(&rom, NonZeroU64::new(id).unwrap())
        });
    }
}

fn measure<C: Composition, O: Output<C>>(
    name: &str,
    seconds: u32,
    power_on: impl Fn(u64) -> System<C>,
) {
    let cuts = |s| Time::md(ticks_per_second(name) * s);
    let end = WARMUP + u64::from(seconds);
    let mut runs = [0; 9];
    for nanos in &mut runs {
        let mut md = power_on(1);
        let mut recovery = md.slot();
        assert_eq!(
            O::run(&mut md, &mut Play, cuts(WARMUP), &mut recovery),
            RunOutcome::Reached(cuts(WARMUP))
        );
        let start = Instant::now();
        if name == "idle" {
            for s in WARMUP + 1..=end {
                black_box(O::run(&mut md, &mut Play, cuts(s), &mut recovery));
            }
        } else {
            assert_eq!(
                black_box(O::run(&mut md, &mut Play, cuts(end), &mut recovery)),
                RunOutcome::Reached(cuts(end))
            );
        }
        *nanos = start.elapsed().as_nanos();
    }
    runs.sort_unstable();
    let median_ns = runs[4];
    let median = std::time::Duration::from_nanos(u64::try_from(median_ns).unwrap());
    let mut inspect = Inspect::trace(Silent, TableKind::Fast);
    let mut md = power_on(2);
    let mut recovery = md.slot();
    O::run(&mut md, &mut Play, cuts(WARMUP), &mut recovery);
    if name == "idle" {
        for s in WARMUP + 1..=end {
            assert_eq!(
                O::run(&mut md, &mut inspect, cuts(s), &mut recovery),
                RunOutcome::Reached(cuts(s))
            );
        }
    } else {
        assert_eq!(
            O::run(&mut md, &mut inspect, cuts(end), &mut recovery),
            RunOutcome::Reached(cuts(end))
        );
    }
    println!(
        "MD early {}, ascending rank, Fast table {:016x}, {}-{}, {}",
        if board(name).pal { "PAL" } else { "NTSC" },
        C::table(TableKind::Fast).fingerprint(),
        std::env::consts::ARCH,
        std::env::consts::OS,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    println!(
        "{name}: median {median_ns} ns / {seconds} emulated s ({:.9} host s per emulated s)",
        median.as_secs_f64() / f64::from(seconds)
    );
    println!("  68000: {:?}", inspect.counters.masters[0]);
    println!("  Z80:   {:?}", inspect.counters.masters[1]);
    if name == "both-three" || cartridge_file(name).is_some() {
        println!("  third:  {:?}", inspect.counters.masters[2]);
    }
    println!("  main:  {:?}", inspect.counters.buses[0]);
    println!("  sound: {:?}", inspect.counters.buses[1]);
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("debug-hit") {
        debug_hit::measure();
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [mode, name, depth, fields] = args.as_slice()
        && mode == "run-ahead"
    {
        let (rom, _) = workload(name);
        run_ahead::measure(
            machine(board(name), &rom, 1),
            depth.parse().expect("nonnegative run-ahead depth"),
            fields.parse().expect("positive field count"),
        );
        return;
    }
    if let [mode, name, entry, placement, fields] = args.as_slice()
        && mode == "frontend"
    {
        frontend::run(
            name,
            entry,
            placement,
            fields.parse().expect("positive field count"),
        );
        return;
    }
    if let [mode, name] = args.as_slice()
        && mode == "rewind"
    {
        let (rom, _) = workload(name);
        session::measure_rewind(machine(board(name), &rom, 1));
        return;
    }
    if let [mode, name, seconds] = args.as_slice()
        && mode == "hold"
    {
        hold(
            name,
            seconds
                .parse()
                .expect("usage: md-bench hold WORKLOAD SECONDS"),
        );
        return;
    }
    if let Some(name) = std::env::args().nth(1) {
        benchmark(&name);
    } else {
        for name in ["idle", "main", "both", "both-three", "zexall"] {
            benchmark(name);
        }
    }
}
