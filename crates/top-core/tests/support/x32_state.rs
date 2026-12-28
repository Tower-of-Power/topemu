// SPDX-License-Identifier: MPL-2.0
use super::*;
use alloc::{format, string::String};
use top_state::file::{self, FileMachine, Schema, Visitor};

#[test]
fn file_schema_is_locked() {
    struct Layouts;
    impl Visitor for Layouts {
        fn reading(&self) -> bool {
            false
        }
        fn migrated(&mut self) {}
        fn instance<T: top_state::Pod>(
            &mut self,
            _: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            top_state::file::assert_locked_layout(schema.tag, schema.version, file::layout::<T>());
            Ok(())
        }
    }
    let sys = pwm_live::writers(1, true);
    let mut scalars = S32x::scalar_seed(&sys.machine.sys);
    S32xMachine::<false>::visit(&mut scalars, &mut Layouts).unwrap();
    let peer = racing_peer_board::<true>(1);
    let mut newer = S32xPeer::<false>::scalar_seed(&peer.machine.sys);
    S32xMachine::<false, true, true>::visit(&mut newer, &mut Layouts).unwrap();
    let old = interrupt_machine_profile::<false>(2, [irq_writer(&[]), irq_writer(&[])], false);
    let mut legacy = S32xProfile::<false, false>::scalar_seed(&old.machine.sys);
    S32xMachine::<false, false>::visit(&mut legacy, &mut Layouts).unwrap();
}

pub(super) fn file_image<const GRID: bool, const PEER: bool>(
    sys: &System<S32xProfile<false, GRID, PEER>>,
) -> Vec<u8> {
    let mut tools = sys.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let n = sys.save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(n);
    bytes
}

#[test]
fn peer_files_bind_the_profile_and_resume_both_clocks() {
    let mut a = racing_peer_board::<true>(1);
    run(&mut a, &mut Play, 353);
    let bytes = file_image(&a);
    let mut b = racing_peer_board::<true>(2);
    let mut old = racing_peer_board::<false>(3);
    let mut tools = b.file_tools(0).unwrap();
    let mut old_tools = old.file_tools(0).unwrap();
    let before = hash(&mut old);
    assert!(old.load_file(&bytes, &mut old_tools).is_err());
    assert_eq!(hash(&mut old), before);
    assert!(b.load_file(&file_image(&old), &mut tools).is_err());
    b.load_file(&bytes, &mut tools).unwrap();
    assert_eq!(
        a.inspect_32x().sh_private_clocks,
        b.inspect_32x().sh_private_clocks
    );
    run(&mut a, &mut Play, 2421);
    run(&mut b, &mut Play, 2421);
    assert_eq!(hash(&mut a), hash(&mut b));
}

#[test]
fn peer_state_rejects_impossible_turns_and_fill_owners() {
    type Machine = S32xMachine<false, true, true>;
    let mut system = racing_peer_board::<true>(1);
    run(&mut system, &mut Play, 139);
    let config = system.machine.sys.config();
    let seed = S32xPeer::<false>::scalar_seed(&system.machine.sys);
    for invalid in 0..5 {
        let mut data = seed;
        match invalid {
            0 => data.turns.clocks[0] = 138,
            1 => data.turns.remaining[1] = 11,
            2 => data.turns.catch_up = Some(9999),
            3 => data.turns.tas_owner = Some(0),
            _ => {
                data.turns.fills[0] = Some(peer::Fill {
                    base: 0,
                    data: [0; 4],
                    ready: 200,
                });
            }
        }
        assert_eq!(
            Machine::validate(&data, config),
            Err(StateError::InvalidScalar)
        );
    }
    run(&mut system, &mut Play, 349);
    let mut data = S32xPeer::<false>::scalar_seed(&system.machine.sys);
    data.turns.clocks[0] = 351;
    assert_eq!(
        Machine::validate(&data, system.machine.sys.config()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn file_loads_into_another_machine() {
    let mut source = pwm_live::writers(1, true);
    run(&mut source, &mut Play, 19_333);
    let bytes = file_image(&source);
    let mut dest = pwm_live::writers(2, true);
    let mut tools = dest.file_tools(0).unwrap();
    let report = dest.load_file(&bytes, &mut tools).unwrap();
    assert_eq!(report.compatibility, file::Compatibility::Exact);
    assert!(!report.tainted);
    assert_eq!(hash(&mut source), hash(&mut dest));
    let mut lhs = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut rhs = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut source, &mut lhs, 80_003);
    run(&mut dest, &mut rhs, 80_003);
    assert_eq!(lhs.obs, rhs.obs);
    assert_eq!(hash(&mut source), hash(&mut dest));
}

// A real MD writer drives CMD, PWM and DREQ0 while the master SH clears
// local IRQs and the slave DMAC consumes the numbered FIFO words.
fn overlap(id: u64) -> System<S32x> {
    overlap_variant(id, false, false)
}
fn overlap_variant(id: u64, different_boot: bool, corrected: bool) -> System<S32x> {
    let mut writer = Vec::new();
    for (addr, value) in [
        (0xc0_0004, 0x8104),
        (0xc0_0004, 0x8c81),
        (0xa1_5102, 3),
        (0xa1_5180, 2),
        (0xa1_5132, 101),
        (0xa1_5134, 30),
        (0xa1_5136, 60),
        (0xa1_5130, 5),
        (0xa1_5110, 8),
        (0xa1_5106, 4),
    ] {
        store(&mut writer, addr, value, true);
    }
    for n in 1..=8 {
        store(&mut writer, 0xa1_5112, 0x5100 + n, true);
    }
    store(&mut writer, 0xa1_510e, 0x2468, true);
    emit(&mut writer, &[0x743c, 0x51ca, 0xfffe]);
    store(&mut writer, 0xa1_5102, 3, true);
    store(&mut writer, 0xa1_5106, 1, true);
    store(&mut writer, 0xa1_30f1, 1, false);
    for i in 0..8 {
        emit(&mut writer, &[0x33f9, 0xa1, 0x5120 + 2 * i, 0x20, 2 * i]);
    }
    emit(&mut writer, &[0x4e72, 0x2700]);
    let mut overlay = vec![0; 256];
    overlay[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0xff, 0x10, 0]);
    let mut cart = vec![0; 512];
    cart[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x00\x0f");
    let mut receiver = dreq0::receiver(false);
    if different_boot {
        *receiver.last_mut().unwrap() ^= 1;
    }
    System::build_serial_wiring(
        Board::EARLY_NTSC,
        cart.into(),
        Box::default(),
        NonZeroU64::new(id).unwrap(),
        Some(BootFixture {
            overlay: overlay.into(),
            writer: writer.into(),
            boot: [
                irq_writer(&[
                    (0, 0x4000, 15),
                    (30, 0x4004, 0),
                    (150, 0x401a, 0),
                    (20, 0x401c, 0),
                    (20, 0x4018, 0),
                    (20, 0x4016, 0),
                ]),
                receiver.into(),
            ],
            vectors: Default::default(),
            payload: Default::default(),
        }),
        corrected,
    )
    .unwrap()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Record {
    Event(u8, Event),
    Apply(u16, Apply),
    Reserve(u16, Reservation),
    Probe(ProbeEvent),
}
#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct Events(Vec<Record>);
impl Observer for Events {
    const ENABLED: bool = true;
    type Reason = Infallible;
    fn event(&mut self, master: u8, event: &Event) {
        // The source retains sticky first-use history across Slot rewinds.
        // Compare timed hardware hazards separately from those notifications.
        let event = match *event {
            Event::VideoObservation {
                dma_source_hazard: false,
                copy_cd4_clear: false,
                ..
            } => return,
            Event::VideoObservation {
                dma_source_hazard,
                copy_cd4_clear,
                at,
                ..
            } => Event::VideoObservation {
                hacks: 0,
                dma_source_hazard,
                copy_cd4_clear,
                at,
            },
            event => event,
        };
        self.0.push(Record::Event(master, event));
    }
    fn apply(&mut self, resource: u16, event: &Apply) {
        self.0.push(Record::Apply(resource, *event));
    }
    fn reserve(&mut self, resource: u16, event: &Reservation) {
        self.0.push(Record::Reserve(resource, *event));
    }
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Infallible> {
        self.0.push(Record::Probe(*event));
        Flow::Continue
    }
}
impl crate::Rewind for Events {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.0.len()
    }
    fn rewind(&mut self, n: &usize) {
        self.0.truncate(*n);
    }
}
#[derive(Default, Debug, PartialEq, Eq)]
struct Dots(Vec<(u64, u16, u64, u32)>);
impl top_bus::av::FrameSink for Dots {
    fn span(&mut self, span: top_bus::av::Span, codes: &[top_bus::av::PixelCode]) {
        self.0.extend(codes.iter().enumerate().map(|(i, c)| {
            (
                span.start + i as u64 * span.period,
                span.raster,
                span.period,
                c.0,
            )
        }));
    }
}
#[derive(Default, Debug, PartialEq, Eq)]
struct Pcm(Vec<(u64, [i16; 2])>);
impl top_bus::av::AudioSink for Pcm {
    fn push(&mut self, pcm: top_bus::av::PcmBatch<'_>) {
        self.0.extend(
            pcm.frames
                .iter()
                .enumerate()
                .map(|(i, f)| (pcm.first + i as u64, *f)),
        );
    }
}
#[derive(Default, Debug, PartialEq, Eq)]
struct Output {
    composite: Dots,
    md: Dots,
    mars: Dots,
    pcm: Pcm,
}
fn record(sys: &mut System<S32x>, end: u64) -> (Events, Output) {
    let mut exec = Inspect::trace(Events::default(), TableKind::Exact);
    exec.steps = NonZeroU32::MIN;
    let mut out = Output::default();
    let (result, missing) = sys.run_serial_video(
        &mut exec,
        Time::md(end),
        &mut sys.slot(),
        &mut out.composite,
        &mut out.pcm,
        Some((&mut out.md, &mut out.mars)),
    );
    assert_eq!(result, RunOutcome::Reached(Time::md(end)));
    assert_eq!(missing, None);
    (exec.obs, out)
}
fn sram(sys: &System<S32x>) -> Vec<u8> {
    let mut out = Vec::new();
    sys.machine.sys.blocks(|b| {
        if b.id().path == *b"CART" && b.id().key == 2 {
            out.extend(b.bytes());
        }
    });
    out
}

fn compare(expected: &(Events, Output), actual: &(Events, Output), form: &str, cut: u64) {
    fn same<T: PartialEq + core::fmt::Debug>(lhs: &[T], rhs: &[T], label: &str) {
        if let Some(i) = lhs.iter().zip(rhs).position(|(a, b)| a != b) {
            panic!(
                "{label} first difference {i}: expected {:?}, actual {:?}",
                lhs[i], rhs[i]
            );
        }
        assert_eq!(lhs.len(), rhs.len(), "{label} length");
    }
    let label = format!("{form} at {cut}");
    same(&expected.0.0, &actual.0.0, &label);
    for (name, lhs, rhs) in [
        ("composite", &expected.1.composite.0, &actual.1.composite.0),
        ("MD", &expected.1.md.0, &actual.1.md.0),
        ("MARS", &expected.1.mars.0, &actual.1.mars.0),
    ] {
        same(lhs, rhs, &format!("{label} {name}"));
    }
    same(&expected.1.pcm.0, &actual.1.pcm.0, &format!("{label} PCM"));
}

fn sweep(make: fn(u64) -> System<S32x>, cuts: &[u64], end: u64) {
    let mut source = make(1);
    for &cut in cuts {
        run(&mut source, &mut Play, cut);
        let at_hash = hash(&mut source);
        let file = file_image(&source);
        let (mut scratch, _) = source.hash_tools();
        let mut positional = vec![0; source.positional_len()];
        source.encode(&mut positional, &mut scratch).unwrap();
        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        let expected = record(&mut source, end);
        let end_hash = hash(&mut source);
        let durable = sram(&source);
        for form in ["File", "Positional", "Slot"] {
            if form == "Slot" {
                source.load(&mut slot).unwrap();
                assert_eq!(hash(&mut source), at_hash);
                compare(&expected, &record(&mut source, end), form, cut);
                assert_eq!(hash(&mut source), end_hash);
                assert_eq!(sram(&source), durable);
            } else {
                let mut dest = make(2);
                run(&mut dest, &mut Play, cut + 37);
                if form == "File" {
                    let mut tools = dest.file_tools(0).unwrap();
                    dest.load_file(&file, &mut tools)
                        .unwrap_or_else(|e| panic!("File at {cut}: {e:?}"));
                } else {
                    let (mut scratch, _) = dest.hash_tools();
                    dest.decode(&positional, &mut scratch)
                        .unwrap_or_else(|e| panic!("Positional at {cut}: {e:?}"));
                }
                assert_eq!(dest.cut(), Time::md(cut));
                assert_eq!(hash(&mut dest), at_hash, "{form} import at {cut}");
                compare(&expected, &record(&mut dest, end), form, cut);
                assert_eq!(hash(&mut dest), end_hash);
                assert_eq!(sram(&dest), durable);
            }
        }
        source.load(&mut slot).unwrap();
    }
}

#[test]
fn all_forms_sweep_real_producer_edges_and_confirm_sram() {
    let mut oracle = overlap(9);
    let mut trace = Inspect::trace(
        Trace {
            all_grants: true,
            ..Trace::default()
        },
        TableKind::Exact,
    );
    run(&mut oracle, &mut trace, 75_003);
    assert!(!trace.obs.pulses.is_empty());
    assert_eq!(
        sram(&oracle),
        (1_u16..=8)
            .flat_map(|n| (0x5100 + n).to_be_bytes())
            .collect::<Vec<_>>()
    );
    let mut edges = Vec::new();
    for (_, e) in &trace.obs.cycles {
        if let Event::Cycle {
            addr,
            grant,
            effect,
            ..
        } = *e
        {
            if matches!(
                addr & !0x2000_0000,
                0x401a | 0x401c | 0x4016 | 0x4018 | 0x4012 | 0xa1_5102 | 0xa1_5112
            ) {
                edges.extend([grant, effect]);
            }
        }
    }
    edges.extend(trace.obs.pulses.iter().take(3).map(|p| p.0));
    edges.extend([0, 1, 6840, 6841, 13_680, 13_681]);
    let mut cuts: Vec<_> = edges
        .into_iter()
        .flat_map(|t| [t.saturating_sub(1), t, t + 1])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    sweep(overlap, &cuts, 75_003);
}

fn rv_wait(id: u64) -> System<S32x> {
    let mut sys = live_cart_machine(id, &[0x3039, 0x0088, 0x0100, 0x60fe]);
    sys.machine.sys.md.start_writer(0xff_1000, 0xff_fff0, 147);
    sys
}
#[test]
fn all_forms_sweep_the_open_rv_wait_and_ready_receipts() {
    sweep(rv_wait, &(310..=470).collect::<Vec<_>>(), 600);
}

#[test]
fn invalid_files_and_positional_images_leave_the_live_cut_unchanged() {
    let mut source = overlap(1);
    run(&mut source, &mut Play, 7_000);
    let bytes = file_image(&source);
    let mut dest = overlap(2);
    run(&mut dest, &mut Play, 10_001);
    let before = hash(&mut dest);
    let cut = dest.cut();
    let mut tools = dest.file_tools(0).unwrap();
    for corrupt in [0, bytes.len() / 2, bytes.len() - 1] {
        let mut damaged = bytes.clone();
        damaged[corrupt] ^= 0x80;
        assert!(dest.load_file(&damaged, &mut tools).is_err());
        assert_eq!(dest.cut(), cut);
        assert_eq!(hash(&mut dest), before);
    }
    // The writer recomputes framing/checksums: these are semantic refusals.
    source.machine.sys.slot.link.irq_edges[0] = Some(source.cut().edge - 1);
    let invalid = file_image(&source);
    assert_eq!(
        dest.load_file(&invalid, &mut tools),
        Err(file::Error::Scalar(StateError::InvalidScalar))
    );
    assert_eq!(hash(&mut dest), before);
    let (mut scratch, _) = source.hash_tools();
    let mut invalid = vec![0; source.positional_len()];
    source.encode(&mut invalid, &mut scratch).unwrap();
    let (mut scratch, _) = dest.hash_tools();
    assert_eq!(
        dest.decode(&invalid, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(hash(&mut dest), before);
    assert_eq!(dest.cut(), cut);
}

#[test]
fn actual_firmware_and_board_profiles_bind_both_portable_forms() {
    let mut source = overlap(1);
    run(&mut source, &mut Play, 5_000);
    let bytes = file_image(&source);
    // A receiving instance with a different actual boot image is incompatible,
    // even though its boot lengths and the checked-in fixture manifest agree.
    let mut other = overlap_variant(2, true, false);
    let before = hash(&mut other);
    let mut tools = other.file_tools(0).unwrap();
    assert!(matches!(
        other.load_file(&bytes, &mut tools),
        Err(file::Error::Manifest(_))
    ));
    assert_eq!(hash(&mut other), before);
    let mut profile = overlap_variant(3, false, true);
    let mut tools = profile.file_tools(0).unwrap();
    assert_eq!(
        profile.load_file(&bytes, &mut tools),
        Err(file::Error::Identity("32X fixture/SCI/watchdog profile"))
    );
    let (mut scratch, _) = source.hash_tools();
    let mut bytes = vec![0; source.positional_len()];
    source.encode(&mut bytes, &mut scratch).unwrap();
    let (mut scratch, _) = other.hash_tools();
    assert_eq!(
        other.decode(&bytes, &mut scratch),
        Err(StateError::Identity)
    );
    assert_eq!(hash(&mut other), before);
}

fn signature(sys: &mut System<S32x>, records: &(Events, Output)) -> String {
    format!(
        "state={:?}\nevents={:016x}\noutput={:016x}\nsram={:016x}\n",
        hash(sys),
        top_state::xxh64(0, format!("{:?}", records.0).as_bytes()),
        top_state::xxh64(0, format!("{:?}", records.1).as_bytes()),
        top_state::xxh64(0, &sram(sys))
    )
}

/// The same protocol as the MD reference 107 tripwire, using an independently built
/// unit-test executable (or a launcher) named by `TOP_REPLAY_RUNNER`.
#[test]
#[ignore = "invoked by portable_replay_in_another_process with a saved image"]
fn portable_replay_child() {
    use std::{env, fs, path::PathBuf};
    let dir = PathBuf::from(env::var_os("TOP_X32_REPLAY_DIR").unwrap());
    let recipe = fs::read_to_string(dir.join("recipe.txt")).unwrap();
    let mut fields = recipe.lines();
    assert_eq!(fields.next(), Some("top-32x-replay-v1"));
    let cut: u64 = fields.next().unwrap().parse().unwrap();
    let end: u64 = fields.next().unwrap().parse().unwrap();
    let mut sys = overlap(2);
    run(&mut sys, &mut Play, cut);
    assert_eq!(format!("{:?}", hash(&mut sys)), fields.next().unwrap());
    let mut tools = sys.file_tools(0).unwrap();
    sys.load_file(&fs::read(dir.join("cut.tops")).unwrap(), &mut tools)
        .unwrap();
    assert_eq!(sys.cut(), Time::md(cut));
    let actual = record(&mut sys, end);
    assert_eq!(
        signature(&mut sys, &actual),
        fs::read_to_string(dir.join("expected.txt")).unwrap()
    );
}

#[test]
fn portable_replay_in_another_process() {
    use std::{env, fs, path::PathBuf, process::Command};
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let export = env::var_os("TOP_X32_REPLAY_EXPORT").map(PathBuf::from);
    let dir = export
        .clone()
        .unwrap_or_else(|| env::temp_dir().join(format!("top-32x-replay-{}", std::process::id())));
    fs::create_dir(&dir).unwrap();
    let _cleanup = export.is_none().then(|| Temp(dir.clone()));
    let cut = 7_001;
    let end = 75_003;
    let mut sys = overlap(1);
    run(&mut sys, &mut Play, cut);
    let at = hash(&mut sys);
    fs::write(dir.join("cut.tops"), file_image(&sys)).unwrap();
    fs::write(
        dir.join("recipe.txt"),
        format!("top-32x-replay-v1\n{cut}\n{end}\n{at:?}\n"),
    )
    .unwrap();
    let expected = record(&mut sys, end);
    fs::write(dir.join("expected.txt"), signature(&mut sys, &expected)).unwrap();
    let runner =
        env::var_os("TOP_REPLAY_RUNNER").map_or_else(|| env::current_exe().unwrap(), PathBuf::from);
    let output = Command::new(runner)
        .args([
            "--exact",
            "x32::tests::state::portable_replay_child",
            "--ignored",
            "--nocapture",
        ])
        .env("TOP_X32_REPLAY_DIR", &dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "replay child failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn pwm_long_status(id: u64) -> System<S32x> {
    let mut code = vec![0, 0, 0, 8, 6, 3, 0xf0, 0];
    let mut pool = Vec::new();
    let load = |code: &mut Vec<u8>, pool: &mut Vec<_>, reg: u16, value: u32| {
        pool.push((code.len(), value));
        emit(code, &[0xd000 | reg << 8]);
    };
    for (addr, value) in [(0x4032, 26), (0x4034, 9), (0x4036, 10), (0x4030, 0x105)] {
        load(&mut code, &mut pool, 1, addr);
        load(&mut code, &mut pool, 0, value);
        emit(&mut code, &[0x2101]);
    }
    load(&mut code, &mut pool, 1, 0x4034);
    emit(&mut code, &[0x6012, 0x6012, 0x6012]); // Both status words via real MOV.L reads.
    load(&mut code, &mut pool, 1, 0x4030);
    emit(&mut code, &[0xe000, 0x2101, 0x001b, 9]);
    if code.len() & 3 != 0 {
        emit(&mut code, &[9]);
    }
    for (pc, literal) in pool {
        code[pc + 1] = u8::try_from((code.len() - ((pc + 4) & !3)) / 4).unwrap();
        code.extend(literal.to_be_bytes());
    }
    let mut md = Vec::new();
    store(&mut md, 0xc0_0004, 0x8104, true);
    store(&mut md, 0xc0_0004, 0x8c81, true);
    emit(&mut md, &[0x4e72, 0x2700]);
    interrupt_machine_md(id, [code.into(), irq_writer(&[])], false, md)
}

#[test]
fn all_forms_preserve_pwm_long_status_halves_and_stopped_timer() {
    let mut oracle = pwm_long_status(1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut oracle, &mut trace, 6_003);
    let reads: Vec<_> = trace
        .obs
        .cycles
        .iter()
        .filter_map(|(_, e)| match *e {
            Event::Cycle {
                addr: 0x4034,
                kind: CycleKind::Read,
                grant,
                effect,
                data,
                ..
            } => Some((grant, effect, data)),
            _ => None,
        })
        .collect();
    assert_eq!(reads.len(), 3);
    assert_eq!(reads.last().unwrap().2, 0x4000_4000);
    let stopped = trace
        .obs
        .cycles
        .iter()
        .find_map(|(_, e)| match *e {
            Event::Cycle {
                addr: 0x4030,
                kind: CycleKind::Write,
                data: 0,
                effect,
                ..
            } => Some(effect),
            _ => None,
        })
        .unwrap();
    assert!(!trace.obs.pulses.is_empty());
    assert!(trace.obs.pulses.iter().all(|p| p.0 < stopped));
    let mut cuts: Vec<_> = reads
        .iter()
        .flat_map(|&(g, e, _)| [g + 1, g + 20, g + 21, g + 22, e, e + 1])
        .chain([stopped, stopped + 1])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    sweep(pwm_long_status, &cuts, 6_003);
}

#[test]
fn file_preserves_session_metadata_and_both_sci_profiles() {
    fn profile<const LINK: bool>() {
        let mut source = machine_profile::<LINK>(false, 1);
        source.machine.sys.slot.harness.fixture_endpoints = false;
        run(&mut source, &mut Play, 1_003);
        let mut tools = source.file_tools(0).unwrap();
        let mut bytes = vec![0; tools.size_bound()];
        let n = source.save_file(&mut bytes, &mut tools).unwrap();
        let mut dest = machine_profile::<LINK>(false, 2);
        dest.machine.sys.slot.harness.fixture_endpoints = false;
        let mut tools = dest.file_tools(0).unwrap();
        dest.load_file(&bytes[..n], &mut tools).unwrap();
        assert_eq!(hash(&mut source), hash(&mut dest));
    }
    let source = overlap(1);
    let session = file::SessionChunk {
        key: file::Key {
            tag: *b"TST ",
            path: *b"HOST",
            kind: 128,
        },
        version: 1,
        layout: 1,
        payload: b"session-owned marker",
    };
    let mut tools = source.file_tools(1).unwrap();
    let mut bytes = vec![0; tools.size_bound() + session.encoded_len().unwrap()];
    let n = source
        .save_file_with_session(&mut bytes, &mut tools, &[session])
        .unwrap();
    let mut dest = overlap(2);
    let mut tools = dest.file_tools(1).unwrap();
    let (_, metadata) = dest
        .load_file_with_session(&bytes[..n], &mut tools)
        .unwrap();
    assert_eq!(metadata.collect::<Vec<_>>(), vec![session]);
    profile::<false>();
    profile::<true>();
}

// STATE-FILE-FORMAT §1/§2: fixed envelope and framed chunk fields.
const FILE_HEADER: usize = 22;
const CHUNK_TAG: core::ops::Range<usize> = 0..4;
const CHUNK_PATH: core::ops::Range<usize> = 4..8;
const CHUNK_VERSION: core::ops::Range<usize> = 9..11;
const CHUNK_LENGTH: core::ops::Range<usize> = 19..23;
const CHUNK_HEADER: usize = 23;
const CHUNK_CHECKSUM: usize = 8;
struct FileChunk {
    start: usize,
    payload_end: usize,
    end: usize,
}
fn file_chunk(bytes: &[u8], tag: [u8; 4], path: [u8; 4]) -> FileChunk {
    let mut start = FILE_HEADER;
    loop {
        let header = &bytes[start..start + CHUNK_HEADER];
        let len = u32::from_be_bytes(header[CHUNK_LENGTH].try_into().unwrap()) as usize;
        let payload_end = start + CHUNK_HEADER + len;
        let end = payload_end + CHUNK_CHECKSUM;
        if header[CHUNK_TAG] == tag && header[CHUNK_PATH] == path {
            return FileChunk {
                start,
                payload_end,
                end,
            };
        }
        assert_ne!(&header[CHUNK_TAG], b"END ", "missing test chunk");
        start = end;
    }
}

#[test]
fn damaged_32x_specific_chunks_refuse_transactionally() {
    let source = overlap(1);
    let original = file_image(&source);
    let mut dest = overlap(2);
    run(&mut dest, &mut Play, 1_003);
    let before = hash(&mut dest);
    let mut tools = dest.file_tools(0).unwrap();
    for (tag, path) in [(*b"SERX", *b"X32 "), (*b"XBUS", *b"XBUS")] {
        let frame = file_chunk(&original, tag, path);
        let mut newer = original.clone();
        newer[frame.start + CHUNK_VERSION.start..frame.start + CHUNK_VERSION.end]
            .copy_from_slice(&u16::MAX.to_be_bytes());
        let sum = top_state::xxh64(0, &newer[frame.start..frame.payload_end]);
        newer[frame.payload_end..frame.end].copy_from_slice(&sum.to_be_bytes());
        assert_eq!(dest.load_file(&newer, &mut tools), Err(file::Error::Newer));
        assert_eq!(
            dest.load_file(&original[..frame.payload_end - 1], &mut tools),
            Err(file::Error::Malformed)
        );
        assert_eq!(dest.cut(), Time::md(1_003));
        assert_eq!(hash(&mut dest), before);
    }
}

#[derive(Clone, Default)]
struct Breaks {
    end: bool,
    accept: bool,
    sites: Vec<ProbeEvent>,
    master: u8,
    seen: Vec<ProbeEvent>,
}
impl Observer for Breaks {
    const RULE_EVENTS: bool = true;
    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    const ENABLED: bool = true;
    type Reason = Vec<crate::RuleMatch<()>>;
    fn probe(&mut self, p: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.seen.push(*p);
        if (self.sites.contains(p)
            || (self.accept
                && matches!(*p, ProbeEvent::Accept {master, kind: top_bus::InputKind::Interrupt, ..} if master == self.master))
            || (!self.end && matches!(*p, ProbeEvent::Insn {master, ..} if master == self.master))
            || (self.end
                && matches!(*p, ProbeEvent::InsnEnd {master,..} | ProbeEvent::HandlerEntry {master,..} if master == self.master)))
            && !resumed
        {
            Flow::Stop(vec![
                crate::RuleMatch {
                    rule_id: 1,
                    reason: (),
                },
                crate::RuleMatch {
                    rule_id: 2,
                    reason: (),
                },
            ])
        } else {
            Flow::Continue
        }
    }
}
impl crate::Rewind for Breaks {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.seen.len()
    }
    fn rewind(&mut self, mark: &usize) {
        self.seen.truncate(*mark);
    }
}
#[test]
fn debugger_reads_sh_sdram_mirrors() {
    let mut sys = machine(false, 1);
    let samples = [(0, 0x31), (0x1000, 0x72), (0x3_ffff, 0xa5)];
    sys.machine.sys.slot.island.pair.blocks_mut(|block| {
        if block.id().path == *b"X32 " && block.id().key == 1 {
            for (offset, byte) in samples {
                assert!(block.write(offset as usize, &[byte]));
            }
        }
    });
    for master in [3, 4] {
        for (offset, byte) in samples {
            for mirror in [0x0604_0000, 0x2604_0000, 0x07fc_0000] {
                assert_eq!(sys.debug_sh_byte(master, mirror + offset), Some(byte));
            }
        }
        assert_eq!(sys.debug_sh_byte(master, 0x0800_0000), None);
    }
}

#[test]
fn debugger_stops_before_each_cpu_and_resumes_coincident_rules() {
    for master in [0, 1, 3, 4] {
        let make = |id| {
            if master == 1 {
                live_cart_machine(id, &z80_bank_writer(0x110, &[0, 0x18, 0xfd]))
            } else {
                overlap(id)
            }
        };
        let mut sys = make(1);
        let mut exec = Inspect::trace(
            Breaks {
                master,
                ..Breaks::default()
            },
            TableKind::Exact,
        );
        exec.stopping = true;
        let end = 100_003;
        let RunOutcome::Stopped { cut, stops } = sys.run_stoppable(
            &mut exec,
            Time::md(end),
            &mut sys.slot(),
            &mut sys.slot(),
            &mut (),
            &mut (),
        ) else {
            panic!("missing stop on {master}")
        };
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].rule_id, 1);
        assert_eq!(stops[1].rule_id, 2);
        let mut oracle = make(2);
        run(&mut oracle, &mut Play, cut.edge);
        assert_eq!(
            hash(&mut sys),
            hash(&mut oracle),
            "master {master} cut {cut:?}"
        );
        let before = hash(&mut sys);
        let view = sys.inspect_32x();
        assert_eq!(view.cut, cut);
        let _ = sys.debug_memory(top_state::MemId {
            path: *b"X32 ",
            key: 1,
        });
        assert_eq!(hash(&mut sys), before);
        exec.resume.replace(&stops);
        let outcome = sys.run_stoppable(
            &mut exec,
            Time::md(end),
            &mut sys.slot(),
            &mut sys.slot(),
            &mut (),
            &mut (),
        );
        if let RunOutcome::Stopped { cut: next, .. } = outcome {
            assert!(next.edge > cut.edge, "resume repeated on {master}");
        } else {
            panic!("missing next hit on {master}")
        }
    }
}

#[test]
fn debugger_retains_av_prefix_and_replays_earliest_post_probe() {
    #[derive(Clone, Default)]
    struct Watch {
        seen: Vec<ProbeEvent>,
    }
    impl Observer for Watch {
        const ENABLED: bool = true;
        type Reason = Vec<crate::RuleMatch<()>>;
        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, p: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
            self.seen.push(*p);
            if matches!(
                *p,
                ProbeEvent::After {
                    master: 0,
                    kind: CycleKind::Write,
                    addr: 0xa1_5130,
                    ..
                }
            ) {
                Flow::Stop(vec![crate::RuleMatch {
                    rule_id: 10,
                    reason: (),
                }])
            } else {
                Flow::Continue
            }
        }
    }
    impl crate::Rewind for Watch {
        type Mark = usize;
        fn mark(&mut self) -> usize {
            self.seen.len()
        }
        fn rewind(&mut self, to: &usize) {
            self.seen.truncate(*to);
        }
    }
    let mut sys = overlap(1);
    let mut exec = Inspect::trace(Watch::default(), TableKind::Fast);
    exec.stopping = true;
    let mut joined = Output::default();
    let RunOutcome::Stopped { cut, stops } = sys.run_stoppable(
        &mut exec,
        Time::md(75_003),
        &mut sys.slot(),
        &mut sys.slot(),
        &mut joined.composite,
        &mut joined.pcm,
    ) else {
        panic!("missing PWM watch")
    };
    assert!(stops[0].activity.is_some());
    let mut oracle = overlap(2);
    run(&mut oracle, &mut Play, cut.edge);
    assert_eq!(hash(&mut sys), hash(&mut oracle));
    assert!(exec.obs.seen.iter().all(|p| match *p {
        ProbeEvent::After { at, .. }
        | ProbeEvent::AfterWithStatus { at, .. }
        | ProbeEvent::Before { at, .. }
        | ProbeEvent::Insn { at, .. } => at < cut.edge,
        _ => true,
    }));
    assert_eq!(
        sys.run_serial_with_sinks(
            &mut Play,
            Time::md(75_003),
            &mut sys.slot(),
            &mut joined.composite,
            &mut joined.pcm
        ),
        RunOutcome::Reached(Time::md(75_003))
    );
    let (_, expected) = record(&mut overlap(3), 75_003);
    assert_eq!(joined.composite, expected.composite);
    assert_eq!(joined.pcm, expected.pcm);
}

/// HACK-0027 refuses an Exact run. The debugger's one-edge pass is not one, so
/// a stop reports the same CPU activity with the option on.
#[test]
fn debugger_same_edge_activity_survives_fast_cartridge_rom() {
    struct CommWrite;
    impl Observer for CommWrite {
        const ENABLED: bool = true;
        type Reason = Vec<crate::RuleMatch<()>>;
        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, p: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
            if !resumed
                && let ProbeEvent::After {
                    master: 0,
                    kind: CycleKind::Write,
                    addr: 0xa1_5128,
                    ..
                }
                | ProbeEvent::AfterWithStatus {
                    master: 0,
                    kind: CycleKind::Write,
                    addr: 0xa1_5128,
                    ..
                } = *p
            {
                return Flow::Stop(vec![crate::RuleMatch {
                    rule_id: 1,
                    reason: (),
                }]);
            }
            Flow::Continue
        }
    }
    impl crate::Rewind for CommWrite {
        type Mark = ();
        fn mark(&mut self) {}
        fn rewind(&mut self, (): &()) {}
    }
    let stop = |fast| {
        let mut sys = cold_start_probe(
            MdOptions {
                video_hacks: Some(MdOptions::DEFAULT_HACKS.with(HackId::X32FastCartridgeRom, fast)),
                ..MdOptions::default()
            },
            false,
        );
        assert_eq!(sys.machine.sys.slot.island.pair.fast_cartridge_rom, fast);
        let mut exec = Inspect::trace(CommWrite, TableKind::Fast);
        exec.stopping = true;
        let RunOutcome::Stopped { cut, stops } = sys.run_stoppable(
            &mut exec,
            Time::md(60_000),
            &mut sys.slot(),
            &mut sys.slot(),
            &mut (),
            &mut (),
        ) else {
            panic!("missing COMM write")
        };
        // A global Exact run of the same machine stays refused.
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        let next = Time::md(cut.edge + 1);
        let refused = matches!(
            sys.run_until(&mut exact, next, &mut sys.slot()),
            RunOutcome::DeviceStopped { .. }
        );
        assert_eq!(refused, fast);
        (cut, stops)
    };
    let standard = stop(false);
    let activity = standard.1[0].activity.as_ref().unwrap();
    assert!(activity.access.is_some(), "the stopping write");
    // No SH-2 reads the cartridge here, so the option changes no timing.
    assert_eq!(stop(true), standard);
}

#[test]
fn debugger_collects_coincident_sites_and_waives_only_that_occurrence() {
    let (events, _) = record(&mut overlap(1), 5_003);
    let mut at = alloc::collections::BTreeMap::<u64, Vec<ProbeEvent>>::new();
    for event in events.0 {
        if let Record::Probe(
            probe @ (ProbeEvent::Insn { at: edge, .. } | ProbeEvent::Before { at: edge, .. }),
        ) = event
        {
            at.entry(edge).or_default().push(probe);
        }
    }
    let sites = at
        .into_values()
        .find(|sites| {
            sites.iter().any(|p| matches!(p, ProbeEvent::Insn { .. }))
                && sites.iter().any(|p| matches!(p, ProbeEvent::Before { .. }))
        })
        .unwrap();
    let mut sys = overlap(2);
    let mut exec = Inspect::trace(
        Breaks {
            master: 255,
            sites,
            ..Breaks::default()
        },
        TableKind::Exact,
    );
    exec.stopping = true;
    let RunOutcome::Stopped { cut, stops } = sys.run_stoppable(
        &mut exec,
        Time::md(5_003),
        &mut sys.slot(),
        &mut sys.slot(),
        &mut (),
        &mut (),
    ) else {
        panic!("missing tie")
    };
    assert!(stops.len() >= 4);
    let mut oracle = overlap(3);
    run(&mut oracle, &mut Play, cut.edge);
    assert_eq!(hash(&mut sys), hash(&mut oracle));
    exec.resume.replace(&stops);
    assert_eq!(
        sys.run_stoppable(
            &mut exec,
            Time::md(5_003),
            &mut sys.slot(),
            &mut sys.slot(),
            &mut (),
            &mut ()
        ),
        RunOutcome::Reached(Time::md(5_003))
    );
    run(&mut oracle, &mut Play, 5_003);
    assert_eq!(hash(&mut sys), hash(&mut oracle));
}

#[test]
fn peer_steps_visit_each_retirement_without_splitting_private_turns() {
    let mut trace = Inspect::trace(Events::default(), TableKind::Exact);
    run(&mut racing_peer_board::<true>(1), &mut trace, 350);
    for master in [3, 4] {
        let mut stepped = racing_peer_board::<true>(2);
        let mut plain = racing_peer_board::<true>(3);
        let mut exec = Inspect::trace(
            Breaks {
                master,
                end: true,
                ..Breaks::default()
            },
            TableKind::Exact,
        );
        exec.stopping = true;
        let (mut recovery, mut ceiling) = (stepped.slot(), stepped.slot());
        let mut count = 0;
        for record in &trace.obs.0 {
            let Record::Probe(ProbeEvent::InsnEnd { master: cpu, at }) = *record else {
                continue;
            };
            if cpu != master || at >= 350 {
                continue;
            }
            let RunOutcome::Stopped { cut, stops } = stepped.run_stoppable(
                &mut exec,
                Time::md(350),
                &mut recovery,
                &mut ceiling,
                &mut (),
                &mut (),
            ) else {
                panic!("missed SH {master} retirement at {at}");
            };
            assert_eq!(stops.len(), 2, "one hit per matching rule");
            assert!(stops.iter().all(|hit| hit.at == Time::md(at)));
            exec.resume.replace(&stops);
            run(&mut plain, &mut Play, cut.edge);
            assert_eq!(hash(&mut stepped), hash(&mut plain), "SH {master} at {at}");
            count += 1;
        }
        assert!(count >= 4);
    }
}

// ADR-0013: enter Play before attaching the debugger. VRES wakes both
// sleeping SHs. Their stacks are in SDRAM and the vector takes two ROM words.
fn sleeping_play_board() -> System<S32x> {
    fn boot<const N: usize>() -> Box<[u8; N]> {
        let mut rom = Box::new([0; N]);
        rom[..8].copy_from_slice(&[0, 0, 0, 8, 6, 3, 0xf0, 0]);
        rom[8..10].copy_from_slice(&0x001b_u16.to_be_bytes()); // SLEEP
        rom[71 * 4..72 * 4].copy_from_slice(&0x40_u32.to_be_bytes());
        rom[0x40..0x44].copy_from_slice(&[0x70, 1, 0, 0x1b]); // ADD #1,R0 / SLEEP
        rom
    }
    let mut system = System::<S32x>::load_cartridge(
        Board::EARLY_NTSC,
        Image::from_raw(vec![0; 512].into()),
        Box::default(),
        MdOptions::default(),
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master: boot(),
            slave: boot(),
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut writer = Vec::new();
    store(&mut writer, 0x00a1_5100, 3, true);
    emit(&mut writer, &[0x60fe, 0x4e71]);
    system
        .machine
        .sys
        .md
        .seed_writer(&[0, 0xff, 0xff, 0xfc, 0, 0xff, 0x10, 0], &writer);
    run(&mut system, &mut Play, 4_000);
    assert!(system.machine.sys.slot.island.cooperative.active);
    assert_eq!(system.inspect_32x().sh.map(|s| s.regs.pc), [8; 2]);
    system
}

#[test]
fn play_step_tracks_interrupt_acceptance_across_a_vector_cut() {
    for master in [3, 4] {
        let mut sys = sleeping_play_board();
        let mut exec = Inspect::trace(
            Breaks {
                master,
                end: true,
                ..Breaks::default()
            },
            TableKind::Exact,
        );
        exec.stopping = true;
        let (mut recovery, mut ceiling) = (sys.slot(), sys.slot());
        let mut step = |sys: &mut System<S32x>, exec: &mut Inspect<Breaks>, edge| {
            sys.run_stoppable(
                exec,
                Time::md(edge),
                &mut recovery,
                &mut ceiling,
                &mut (),
                &mut (),
            )
        };
        assert_eq!(
            step(&mut sys, &mut exec, 4_200),
            RunOutcome::Reached(Time::md(4_200))
        );
        let mut oracle = sleeping_play_board();
        run(&mut oracle, &mut Play, 4_200);
        for board in [&mut sys, &mut oracle] {
            board
                .machine
                .sys
                .slot
                .link
                .map
                .irq
                .raise(map::Encoder::VRES);
        }
        // A regular acceptance breakpoint interrupts the pending step.
        exec.obs.accept = true;
        let RunOutcome::Stopped { cut: split, stops } = step(&mut sys, &mut exec, 5_000) else {
            panic!("missing interrupt acceptance")
        };
        let accepted = stops[0].at.edge;
        assert_eq!(split, Time::md(accepted + 1));
        assert!(stops.iter().all(|hit| {
            !hit.pending && hit.activity.as_ref().is_some_and(|a| a.interrupt_accepted)
        }));
        assert!(
            stops
                .iter()
                .all(|hit| matches!(hit.site, crate::StopSite::Probe(ProbeEvent::Accept { .. })))
        );
        exec.resume.replace(&stops);
        exec.obs.accept = false;
        let RunOutcome::Stopped { cut, stops } = step(&mut sys, &mut exec, 5_000) else {
            panic!("missing handler entry")
        };
        assert_eq!(
            cut,
            Time::md(accepted + 2 * u64::from(top_time::SH2_TICKS) + 1)
        );
        assert_eq!(stops.len(), 2);
        for hit in &stops {
            assert_eq!(hit.at, Time::md(cut.edge - 1));
            assert!(!hit.pending);
            let vector = hit.activity.as_ref().unwrap().access.unwrap();
            assert_eq!((vector.address, vector.pending), (71 * 4, false));
        }
        assert!(stops.iter().all(|hit| hit.site
            == crate::StopSite::HandlerEntry {
                master,
                pc: 0x40,
                accepted_at: Some(Time::md(accepted)),
            }));
        let chip = usize::from(master - 3);
        let regs = sys.inspect_32x().sh[chip].regs;
        assert_eq!((regs.pc, regs.r[0]), (0x40, 0));
        run(&mut oracle, &mut Play, cut.edge);
        assert_eq!(hash(&mut sys), hash(&mut oracle));
        exec.resume.replace(&stops);
        let RunOutcome::Stopped { cut: next, stops } = step(&mut sys, &mut exec, 5_000) else {
            panic!("missing first handler instruction")
        };
        assert!(next.edge > cut.edge);
        assert!(stops.iter().all(|hit| {
            hit.at == Time::md(next.edge - 1)
                && !hit.pending
                && matches!(hit.site, crate::StopSite::Probe(ProbeEvent::InsnEnd { .. }))
        }));
        assert_eq!(sys.inspect_32x().sh[chip].regs.r[0], 1);
    }
}

#[test]
fn play_vector_cut_preserves_entry_but_user_load_clears_acceptance_history() {
    let mut live = sleeping_play_board();
    run(&mut live, &mut Play, 4_200);
    live.machine.sys.slot.link.map.irq.raise(map::Encoder::VRES);
    // One issue opportunity and less than two ROM word times.
    run(&mut live, &mut Play, 4_208);
    let mut loaded = sleeping_play_board();
    let mut tools = loaded.file_tools(0).unwrap();
    loaded.load_file(&file_image(&live), &mut tools).unwrap();
    for (sys, uninterrupted) in [(&mut live, true), (&mut loaded, false)] {
        let mut exec = Inspect::trace(
            Breaks {
                master: 3,
                end: true,
                ..Breaks::default()
            },
            TableKind::Exact,
        );
        exec.stopping = true;
        let RunOutcome::Stopped { cut, stops } = sys.run_stoppable(
            &mut exec,
            Time::md(5_000),
            &mut sys.slot(),
            &mut sys.slot(),
            &mut (),
            &mut (),
        ) else {
            panic!("missing handler after attaching in the vector read")
        };
        let vector = cut.edge - 1;
        let accepted = vector - 2 * u64::from(top_time::SH2_TICKS);
        assert!((4_200..4_208).contains(&accepted));
        assert_eq!(stops.len(), 2);
        for hit in stops {
            assert_eq!(hit.at, Time::md(vector));
            assert!(!hit.pending);
            assert_eq!(
                hit.site,
                crate::StopSite::HandlerEntry {
                    master: 3,
                    pc: 0x40,
                    accepted_at: uninterrupted.then_some(Time::md(accepted)),
                }
            );
        }
    }
    assert_eq!(hash(&mut live), hash(&mut loaded));
}

#[test]
fn debugger_sh_retirement_steps_match_exclusive_play_cuts() {
    for master in [3, 4] {
        let mut sys = overlap(1);
        let mut exec = Inspect::trace(
            Breaks {
                master,
                end: true,
                ..Breaks::default()
            },
            TableKind::Exact,
        );
        exec.stopping = true;
        let mut prior = 0;
        for _ in 0..4 {
            let RunOutcome::Stopped { cut, stops } = sys.run_stoppable(
                &mut exec,
                Time::md(5_003),
                &mut sys.slot(),
                &mut sys.slot(),
                &mut (),
                &mut (),
            ) else {
                panic!("missing SH retirement")
            };
            assert!(cut.edge > prior);
            let mut oracle = overlap(2);
            run(&mut oracle, &mut Play, cut.edge);
            assert_eq!(hash(&mut sys), hash(&mut oracle));
            exec.resume.replace(&stops);
            prior = cut.edge;
        }
    }
}

#[test]
fn debugger_retirement_stops_survive_no_hit_scans_on_all_cpus() {
    type Reports = Vec<(Time, Vec<crate::StopRequest<()>>)>;
    fn trace(master: u8, short: bool) -> (Reports, crate::StateHash) {
        let mut sys = if master == 1 {
            live_cart_machine(1, &z80_bank_writer(0x110, &[0, 0x18, 0xfd]))
        } else {
            overlap(1)
        };
        // The MD first loads/releases the Z80 in the banked fixture.
        let start = if master == 1 { 100_000 } else { 0 };
        if start != 0 {
            run(&mut sys, &mut Play, start);
        }
        let end = start + 3_003;
        let mut exec = Inspect::trace(
            Breaks {
                master,
                end: true,
                ..Breaks::default()
            },
            TableKind::Exact,
        );
        exec.stopping = true;
        let mut stops_seen = Vec::new();
        let (mut recovery, mut ceiling) = (sys.slot(), sys.slot());
        while sys.cut().edge < end {
            let target = if short { sys.cut().edge + 1 } else { end };
            match sys.run_stoppable(
                &mut exec,
                Time::md(target),
                &mut recovery,
                &mut ceiling,
                &mut (),
                &mut (),
            ) {
                RunOutcome::Stopped { cut, stops } => {
                    exec.resume.replace(&stops);
                    stops_seen.push((cut, stops));
                }
                RunOutcome::Reached(_) => (),
                other => panic!("master {master}: {other:?}"),
            }
        }
        assert!(!stops_seen.is_empty(), "inactive fixture for {master}");
        (stops_seen, hash(&mut sys))
    }
    for master in [0, 1, 3, 4] {
        let long = trace(master, false);
        let short = trace(master, true);
        if master == 3 {
            assert_eq!(long.0.len(), 123, "reviewer's overlap fixture");
        }
        assert_eq!(
            long, short,
            "retirement stop stream/hash for master {master}"
        );
    }
}

#[test]
fn file_v13_pwm_pin_history_migrates_to_a_zeroed_level_stream() {
    let mut source = pwm_live::writers_profile::<false>(1, true);
    run(&mut source, &mut Play, 19_333);
    let mut bytes = file_image(&source);
    let scalars = S32xProfile::<false, false>::scalar_seed(&source.machine.sys);
    let old = super::super::file::previous_board(&scalars);
    let mut offset = 22;
    loop {
        let length =
            u32::from_be_bytes(bytes[offset + 19..offset + 23].try_into().unwrap()) as usize;
        if &bytes[offset..offset + 4] == b"SERX" {
            let mut chunk = bytes[offset..offset + 23].to_vec();
            chunk[9..11].copy_from_slice(&13u16.to_be_bytes());
            chunk[11..19].copy_from_slice(&0xd4dd_972a_6e09_ce39u64.to_be_bytes());
            chunk[19..23].copy_from_slice(&u32::try_from(old.len()).unwrap().to_be_bytes());
            chunk.extend(old);
            chunk.extend(top_state::xxh64(0, &chunk).to_be_bytes());
            bytes.splice(offset..offset + 23 + length + 8, chunk);
            break;
        }
        offset += 23 + length + 8;
    }
    let before = source.inspect_32x();
    let mut dest = pwm_live::writers_profile::<false>(2, true);
    let mut tools = dest.file_tools(0).unwrap();
    let report = dest.load_file(&bytes, &mut tools).unwrap();
    assert_ne!(report.compatibility, file::Compatibility::Exact);
    let after = dest.inspect_32x();
    assert_eq!(before.cut, after.cut);
    assert_eq!(before.pwm.control, after.pwm.control);
    assert_eq!(before.pwm.held, after.pwm.held);
    assert_eq!(before.pwm.queue, after.pwm.queue);
    assert_eq!(before.pwm.next, after.pwm.next);
    run(&mut dest, &mut Play, 80_003);
}

#[test]
fn banked_file_replay_keeps_the_two_bus_ends_separate() {
    let writer = live_cart_z80_writer();
    let mut oracle = live_cart_machine(1, &writer);
    let mut trace = Inspect::trace(
        Trace {
            all_grants: true,
            ..Trace::default()
        },
        TableKind::Exact,
    );
    run(&mut oracle, &mut trace, 80_000);
    let (seq, grant, effect, end) = trace
        .obs
        .bank_cycles
        .iter()
        .find_map(|e| match e {
            Event::Cycle {
                seq,
                grant,
                effect,
                end,
                ..
            } => Some((*seq, *grant, *effect, *end)),
            _ => None,
        })
        .unwrap();
    let main_end = trace
        .obs
        .main_holds
        .iter()
        .find(|r| r.master == 1 && r.seq == seq)
        .unwrap()
        .end
        .unwrap()
        .edge;
    assert!(effect <= main_end && main_end < end);
    for cut in [grant + 1, grant + 2, effect + 1, main_end + 1, end] {
        let mut source = live_cart_machine(2, &writer);
        let mut dest = live_cart_machine(3, &writer);
        run(&mut source, &mut Play, grant);
        let before = source.machine.sys.md.seed();
        run(&mut source, &mut Play, cut);
        let bytes = file_image(&source);
        let mut tools = dest.file_tools(0).unwrap();
        dest.load_file(&bytes, &mut tools).unwrap();
        assert_eq!(hash(&mut source), hash(&mut dest), "cut {cut}");
        if cut == grant + 2 {
            let good = source.machine.sys.md.seed();
            source
                .machine
                .sys
                .md
                .load_scalars(&good.with_pregrant_reservation(&before));
            let corrupt = file_image(&source);
            assert!(dest.load_file(&corrupt, &mut tools).is_err());
            source.machine.sys.md.load_scalars(&good);
        }
        run(&mut source, &mut Play, 80_000);
        run(&mut dest, &mut Play, 80_000);
        assert_eq!(hash(&mut source), hash(&mut dest));
        assert_eq!(hash(&mut oracle), hash(&mut dest));
    }
}

#[test]
fn cartridge_file_binds_sh7604_revisions_even_without_an_active_transfer() {
    let source = sleeping_play_board();
    let mut bytes = file_image(&source);
    let frame = file_chunk(&bytes, *b"IDEN", [0; 4]);
    let start = frame.start + CHUNK_HEADER;
    let name = b"32X SH7604 revisions";
    let offset = bytes[start..frame.payload_end]
        .windows(name.len())
        .position(|w| w == name)
        .unwrap()
        + start
        + name.len()
        + 4;
    let sh = top_sh7604::CONTINUATION_REVISIONS.map(u16::to_be_bytes);
    assert_eq!(&bytes[offset..offset + 8], sh.as_flattened());
    bytes[offset + 1] ^= 1;
    let checksum = top_state::xxh64(0, &bytes[frame.start..frame.payload_end]);
    bytes[frame.payload_end..frame.end].copy_from_slice(&checksum.to_be_bytes());
    let mut dest = sleeping_play_board();
    run(&mut dest, &mut Play, 4_351);
    let before = hash(&mut dest);
    let mut tools = dest.file_tools(0).unwrap();
    assert_eq!(
        dest.load_file(&bytes, &mut tools),
        Err(file::Error::Identity("32X SH7604 revisions"))
    );
    assert_eq!(hash(&mut dest), before);
}

#[test]
fn b1_receiver_identity_is_refused_before_mutating_the_live_machine() {
    let source = overlap(1);
    let mut bytes = file_image(&source);
    let frame = file_chunk(&bytes, *b"IDEN", [0; 4]);
    let start = frame.start + CHUNK_HEADER;
    bytes[6..10].copy_from_slice(&20_u32.to_be_bytes());
    bytes[start..start + 4].copy_from_slice(&20_u32.to_be_bytes());
    let needle = b"SH-input/B/3;origin=0;Q=350";
    let offset = bytes[start..frame.payload_end]
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap()
        + start;
    bytes[offset + 11] = b'1';
    let checksum = top_state::xxh64(0, &bytes[frame.start..frame.payload_end]);
    bytes[frame.payload_end..frame.end].copy_from_slice(&checksum.to_be_bytes());
    let mut dest = overlap(2);
    run(&mut dest, &mut Play, 351);
    let before = hash(&mut dest);
    let mut tools = dest.file_tools(0).unwrap();
    assert_eq!(
        dest.load_file(&bytes, &mut tools),
        Err(file::Error::Identity("32X CPU input receiver"))
    );
    assert_eq!(hash(&mut dest), before);
}

#[test]
fn cooperative_state_rejects_serial_work_but_keeps_submitted_irq() {
    let mut system = cold_start_probe(MdOptions::default(), false);
    run(&mut system, &mut Play, 60_000);
    system.submit_irq(S32xIrq::Pwm, Time::md(61_000)).unwrap();
    let config = system.machine.sys.config();
    let seed = S32x::scalar_seed(&system.machine.sys);
    assert!(seed.cooperative.active);
    S32xMachine::<false>::validate(&seed, config).unwrap();
    for invalid in 0..4 {
        let mut data = seed;
        match invalid {
            0 => data.comm_cycle = top_bus::Transaction::posted(CycleReq::default()),
            1 => data.pair_comm_cycle = top_bus::Transaction::posted(CycleReq::default()),
            2 => data.receiver.fifo_cause = Some(input::Cause::default()),
            _ => data.irq_edges[0] = Some(59_999),
        }
        assert_eq!(
            S32xMachine::<false>::validate(&data, config),
            Err(StateError::InvalidScalar)
        );
    }
}

#[test]
fn cooperative_file_resumes_a_pending_sh_word() {
    let mut a = cold_start_probe(MdOptions::default(), false);
    let mut b = cold_start_probe(MdOptions::default(), false);
    let mut slot = a.slot();
    let mut found = false;
    for cut in (1..60_000).step_by(7) {
        assert!(matches!(
            a.run_until(&mut Play, Time::md(cut), &mut slot),
            RunOutcome::Reached(_)
        ));
        if a.machine
            .sys
            .slot
            .island
            .cooperative
            .turns
            .cpu
            .iter()
            .any(top_sh7604::PlayState::split_word)
        {
            found = true;
            break;
        }
    }
    assert!(found, "fixture should be in a split boot read");
    let bytes = file_image(&a);
    let mut tools = b.file_tools(0).unwrap();
    b.load_file(&bytes, &mut tools).unwrap();
    assert_eq!(hash(&mut a), hash(&mut b));
    run(&mut a, &mut Play, 60_000);
    run(&mut b, &mut Play, 60_000);
    assert_eq!(hash(&mut a), hash(&mut b));
    assert_eq!(
        b.inspect_32x().sh.map(|s| [s.regs.r[2], s.regs.r[3]]),
        [[0x1357, 0x2468]; 2]
    );
}
