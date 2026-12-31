// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{ArbiterId, Inspect, Play, Rewind, RuleMatch, RunOutcome};
use alloc::{format, vec, vec::Vec};
use sha2::{Digest, Sha256};
use top_bus::{Apply, Event, Flow, Observer, ProbeEvent, Reservation, SourceId};
use top_state::MemId;
use top_state::file::{Compatibility, Error as FileError};

use crate::sms::{FIELD_TICKS, GgRxErrorClear, HOST_CAPACITY, SmsExt, SmsStateExt, tests};
use top_vdp::sms::VideoSignal;

const WIRING: cart::Board = cart::Board::sega(cart::SegaWiring::Pages3, Some(cart::SramSize::KiB8));
const LABELS: [u8; 2] = [3, 5];

fn fixture(label: u8) -> Box<[u8]> {
    let mut rom = Vec::new();
    let out = |rom: &mut Vec<u8>, port, value| rom.extend([0x3e, value, 0xd3, port]);
    out(&mut rom, 0xbf, 0x04); // Mode 4
    out(&mut rom, 0xbf, 0x80);
    out(&mut rom, 0xbf, 0x40); // Display enable
    out(&mut rom, 0xbf, 0x81);
    out(&mut rom, 0xbf, 0x20); // Byte address of backdrop entry 16.
    out(&mut rom, 0xbf, 0xc0);
    out(&mut rom, 0xbe, label);
    out(&mut rom, 0xbe, 0x01);
    let channel = u8::from(label == 5);
    out(&mut rom, 0x06, 0x11 << channel); // Route one PSG channel to both ears.
    out(&mut rom, 0x7f, 0x80 | (channel << 5) | label);
    out(&mut rom, 0x7f, 0x01);
    out(&mut rom, 0x7f, 0x90 | (channel << 5));
    tests::write_mem(&mut rom, 0xfffc, 0x08);
    tests::write_mem(&mut rom, 0x8000, label);
    let repeat = u8::try_from(rom.len()).unwrap();
    rom.extend([0xdb, 0xdc, 0x32, 0x00, 0xc1]); // Poll pad into WRAM.
    rom.extend([0xdb, 0x00, 0x32, 0x01, 0xc1]); // Poll Start into WRAM.
    rom.extend([0xc3, repeat, 0]);
    rom.resize(0x8000, 0);
    rom.into_boxed_slice()
}

fn boot_pair() -> System<GgPair> {
    linked_pair(LABELS.map(fixture), [false; 2], GgLinkOptions::DEFAULT)
}

fn linked_pair(
    payloads: [Box<[u8]>; 2],
    enhanced: [bool; 2],
    options: GgLinkOptions,
) -> System<GgPair> {
    let mut enhanced = enhanced.into_iter();
    System::gg_pair_boot(
        payloads.map(|payload| GgPairBoard {
            payload,
            wiring: Some(WIRING),
            save: None,
            bios: None,
            enhanced_psg: enhanced.next().unwrap(),
        }),
        options,
        1.try_into().unwrap(),
    )
    .unwrap()
}

fn boot_single(label: u8, instance: u64) -> System<Sms> {
    System::sms_boot_cartridge(
        BOARD,
        fixture(label),
        Some(WIRING),
        None,
        instance.try_into().unwrap(),
    )
    .unwrap()
}

#[derive(Default)]
struct Descriptors {
    paths: Vec<[u8; 4]>,
    previous: Option<[u8; 4]>,
}
impl Put for Descriptors {
    fn put(&mut self, data: &[u8]) {
        if matches!(data, b"GGPR" | b"SMS ") {
            self.paths.push(self.previous.unwrap());
        }
        self.previous = data.try_into().ok();
    }
}

#[test]
fn pair_block_and_scalar_paths_follow_seats_in_both_views() {
    let mut pair = boot_pair();
    let mut mutable = Vec::new();
    pair.access(&KEY)
        .drive(|machine| machine.blocks_mut(|b| mutable.push(b.id())));
    let machine = pair.machine();
    let mut ids = Vec::new();
    machine.blocks(|b| ids.push(b.id()));
    let blocks = |path| [MemId { path, key: 1 }, MemId { path, key: 2 }];
    assert_eq!(ids, mutable);
    assert_eq!(
        ids,
        [
            blocks(*b"A\0\0\0"),
            blocks(*b"AVDP"),
            blocks(*b"B\0\0\0"),
            blocks(*b"BVDP")
        ]
        .concat()
    );

    let mut descriptors = Descriptors::default();
    GgPairMachine::describe_instances(&mut descriptors);
    let mut scalars = Vec::new();
    GgPairMachine::scalar_instances(&GgPair::scalar_seed(machine), |path, _, _| {
        scalars.push(path);
    });
    assert_eq!(scalars, [[0; 4], *b"A\0\0\0", *b"B\0\0\0"]);
    assert_eq!(scalars, descriptors.paths);

    let mut ids = Vec::new();
    boot_single(3, 2).machine().blocks(|b| ids.push(b.id()));
    assert_eq!(ids, [blocks([0; 4]), blocks(*b"SVDP")].concat());
}

fn start_capture(board: &mut SmsMachine) {
    board.video_output = Some(Vec::new());
    board.audio.output = Some(Vec::new());
}

fn copy_for_standalone_hash(source: &SmsMachine, mirror: &mut System<Sms>, at: Time) {
    let mut scalars = Sms::scalar_seed(source);
    source.save_scalars(&mut scalars);
    let mut access = mirror.access(&KEY);
    let mut pass = access.begin_pass();
    let target = pass.machine_mut();
    target.load_scalars(&scalars);
    let mut blocks = Vec::new();
    source.blocks(|b| blocks.push((b.id().key, b.bytes().to_vec())));
    let mut blocks = blocks.into_iter();
    target.blocks_mut(|block| {
        let (key, bytes) = blocks.next().unwrap();
        assert_eq!(key, block.id().key);
        assert!(block.write(0, &bytes));
    });
    assert!(blocks.next().is_none());
    pass.commit(at);
}

#[test]
fn each_seat_matches_standalone_through_split_cuts_and_common_reset() {
    let mut pair = boot_pair();
    assert_eq!(pair.gg_pair_session_identity().behaviour_epoch, 2);
    let mut singles = [boot_single(3, 2), boot_single(5, 3)];
    let mut mirrors = [boot_single(3, 4), boot_single(5, 5)];
    let mut pair_slot = pair.slot();
    let mut single_slots = singles.each_ref().map(System::slot);
    pair.access(&KEY)
        .with_auxiliary(|machine| machine.boards.iter_mut().for_each(start_capture));
    for single in &mut singles {
        single.access(&KEY).with_auxiliary(start_capture);
    }

    let mut split = 0;
    for target in [
        1,
        15,
        44,
        45,
        59,
        60,
        2_993,
        FIELD_TICKS,
        FIELD_TICKS + 41,
        FIELD_TICKS * 2 + 41,
    ] {
        if pair.cut() == Time::md(FIELD_TICKS) {
            pair.gg_submit_reset(pair.cut()).unwrap();
            assert_eq!(pair.gg_field_origin(), FIELD_TICKS);
            for single in &mut singles {
                single
                    .submit_input(single.cut(), SmsInput::WarmReset)
                    .unwrap();
            }
        }
        for (seat, single) in GgSeat::ALL.into_iter().zip(&mut singles) {
            let cut = pair.cut().edge;
            let mask = if seat == GgSeat::A { 0x12 } else { 0x24 };
            for (at, input) in [
                (cut, SmsInput::PadA(mask)),
                (cut, SmsInput::Start(true)),
                (cut + 1, SmsInput::PadA(mask >> 1)),
            ] {
                let at = Time::md(at);
                pair.gg_submit_input(seat, at, input).unwrap();
                single.submit_input(at, input).unwrap();
            }
        }
        assert_eq!(pair.cut().edge, split);
        while split < target {
            // Vary the extra cuts independently of the dot and CPU grids.
            split = (split + 1 + (split * 37 + 13) % 76_391).min(target);
            assert!(
                matches!(pair.run_until(&mut Play, Time::md(split), &mut pair_slot), RunOutcome::Reached(t) if t.edge == split)
            );
        }
        for (index, single) in singles.iter_mut().enumerate() {
            tests::run(single, &mut Play, target, &mut single_slots[index]);
            let board = &pair.machine().boards[index];
            assert_eq!(board.video_output, single.machine().video_output);
            assert_eq!(board.audio.output, single.machine().audio.output);
            let mirror = &mut mirrors[index];
            copy_for_standalone_hash(board, mirror, Time::md(target));
            assert_eq!(
                tests::hash(mirror),
                tests::hash(single),
                "seat {index} at {target}"
            );
        }
    }
    assert_eq!(pair.gg_field_origin(), FIELD_TICKS);
    let [a, b] = &pair.machine().boards;
    for (board, label) in [a, b].into_iter().zip(LABELS) {
        assert_eq!(board.cartridge.sram().unwrap().bytes()[0], label);
        assert!(
            board.video_output.as_ref().unwrap().iter().any(
                |sample| matches!(sample.signal, VideoSignal::ActiveRgb444(code) if code != 0)
            )
        );
        assert!(
            board
                .audio
                .output
                .as_ref()
                .unwrap()
                .iter()
                .any(|sample| *sample != [0; 2])
        );
    }
    assert_ne!(a.video_output, b.video_output);
    assert_ne!(a.audio.output, b.audio.output);
}

#[test]
fn a_seat_with_no_due_phase_does_not_settle_irq() {
    let mut pair = boot_pair();
    let mut slot = pair.slot();
    assert!(matches!(
        pair.run_until(&mut Play, Time::md(1), &mut slot),
        RunOutcome::Reached(_)
    ));
    let seat = &pair.machine().boards[1];
    assert!(seat.next_deadline().at > 1);
    assert!(!seat.vdp.sega().unwrap().irq_asserted());
    // A deliberately unsettled level makes any inadvertent call to the
    // inactive seat's IRQ settlement observable.
    pair.access(&KEY)
        .drive(|machine| machine.boards[1].bus.irq.level = 1);
    pair.gg_submit_input(GgSeat::A, Time::md(1), SmsInput::PadA(1))
        .unwrap();
    assert!(matches!(
        pair.run_until(&mut Play, Time::md(2), &mut slot),
        RunOutcome::Reached(_)
    ));
    assert_eq!(pair.machine().boards[1].bus.irq.level, 1);
    assert_eq!(
        pair.sms_input_slots_remaining(GgSeat::A),
        usize::from(HOST_CAPACITY)
    );
}

#[test]
fn pad_queues_and_reset_admission_are_independent() {
    let mut pair = boot_pair();
    let cut = pair.cut();
    seed_sram(&mut pair, LABELS);
    for _ in 0..HOST_CAPACITY {
        pair.gg_submit_input(GgSeat::A, cut, SmsInput::PadA(1))
            .unwrap();
    }
    assert_eq!(pair.sms_input_slots_remaining(GgSeat::A), 0);
    assert_eq!(
        pair.sms_input_slots_remaining(GgSeat::B),
        usize::from(HOST_CAPACITY)
    );
    assert_eq!(
        pair.gg_submit_input(GgSeat::A, cut, SmsInput::Start(true)),
        Err(SubmitError::Full)
    );
    assert_eq!(
        pair.gg_submit_reset(Time::md(cut.edge + 1)),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        pair.gg_submit_input(GgSeat::B, cut, SmsInput::WarmReset),
        Err(SubmitError::Invalid)
    );
    pair.gg_submit_reset(cut).unwrap();
    pair.gg_submit_input(GgSeat::B, cut, SmsInput::Start(true))
        .unwrap();
    let mut slot = pair.slot();
    assert!(matches!(
        pair.run_until(&mut Play, cut, &mut slot),
        RunOutcome::Reached(_)
    ));
    assert!(pair.machine().reset_pending);
    assert!(matches!(
        pair.run_until(&mut Play, Time::md(cut.edge + 1), &mut slot),
        RunOutcome::Reached(_)
    ));
    assert!(!pair.machine().reset_pending);
    for (board, label) in pair.machine().boards.iter().zip(LABELS) {
        assert_eq!(board.cartridge.sram().unwrap().bytes()[0], label);
    }
    assert_eq!(
        pair.sms_input_slots_remaining(GgSeat::A),
        usize::from(HOST_CAPACITY)
    );
    assert_eq!(
        pair.sms_input_slots_remaining(GgSeat::B),
        usize::from(HOST_CAPACITY)
    );
}

#[derive(Clone, Default)]
struct Trace {
    cycles: [usize; 2],
    reservations: [usize; 2],
    video: [usize; 2],
    probes: [usize; 2],
    cycle_order: Vec<(u64, u8)>,
    deliveries: Vec<(u16, Apply)>,
    nmi: Vec<(u8, Event)>,
    hypotheses: Vec<(u8, HackId, u64)>,
    handlers: Vec<(u8, u32, u64)>,
    breakpoint: Option<u32>,
}

impl Observer for Trace {
    type Reason = Vec<RuleMatch<Breakpoint>>;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        match *event {
            Event::Cycle { target, effect, .. } => {
                assert_eq!(target >> 8, u16::from(master));
                self.cycles[usize::from(master)] += 1;
                self.cycle_order.push((effect, master));
            }
            Event::Seen { .. } => self.nmi.push((master, *event)),
            Event::HardwareHypothesis { id, at } => self.hypotheses.push((master, id, at)),
            _ => (),
        }
    }

    fn apply(&mut self, resource: u16, apply: &Apply) {
        match apply.source {
            SourceId::Master(id) => assert_eq!(resource >> 8, u16::from(id)),
            SourceId::Device(id) => {
                assert_eq!(resource >> 8, id >> 8);
                if id & 0xff == bus::LINK_RESOURCE {
                    self.deliveries.push((resource, *apply));
                } else {
                    self.video[usize::from(id >> 8)] += 1;
                }
            }
            _ => {}
        }
    }

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        assert_eq!(resource, u16::from(reservation.master) << 8);
        self.reservations[usize::from(reservation.master)] += 1;
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        match *event {
            ProbeEvent::Insn { master, pc, .. } => {
                self.probes[usize::from(master)] += 1;
                if master == GgSeat::A as u8 && self.breakpoint == Some(pc) && !resumed {
                    return Flow::Stop(vec![RuleMatch {
                        rule_id: 1,
                        reason: Breakpoint,
                    }]);
                }
            }
            ProbeEvent::HandlerEntry { master, pc, at } => self.handlers.push((master, pc, at)),
            _ => (),
        }
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, mark: &Self) {
        self.clone_from(mark);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Breakpoint;

#[test]
fn both_tables_tag_execution_records_by_seat() {
    for table in [TableKind::Fast, TableKind::Exact] {
        assert!(GgPair::table(table).closed(2));
        let mut pair = boot_pair();
        let mut slot = pair.slot();
        let mut exec = Inspect::trace(Trace::default(), table);
        assert!(matches!(
            pair.run_until(&mut exec, Time::md(50_001), &mut slot),
            RunOutcome::Reached(_)
        ));
        let trace = exec.obs;
        let first_coincident = trace
            .cycle_order
            .windows(2)
            .find(|pair| pair[0].0 == pair[1].0)
            .unwrap();
        assert_eq!([first_coincident[0].1, first_coincident[1].1], [0, 1]);
        for (seat, bus) in [ArbiterId::GgSeatA, ArbiterId::GgSeatB]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                exec.counters.buses[bus as usize].grants,
                u64::try_from(trace.reservations[seat]).unwrap()
            );
        }
        assert_eq!(exec.counters.buses[ArbiterId::Sound as usize].grants, 0);
        for (kind, counts) in [
            ("cycles", trace.cycles),
            ("reservations", trace.reservations),
            ("video", trace.video),
            ("probes", trace.probes),
        ] {
            assert!(
                counts.into_iter().all(|count| count > 0),
                "{table:?} {kind} {counts:?}"
            );
        }
    }
}

#[test]
fn standalone_schema_state_and_files_match_pre_pair_bytes() {
    let expected = [
        (
            SmsBoard::Sms2ExportNtsc,
            0x4e1c_a695_ac26_794f,
            0x1c42_f033_d06a_061c,
            "95dc6988ad37558876b9ca4965a33fd2525b3bcba3c947409616586c90e22db6",
            "03b30e7dba02ee1f5837433f10398ab8e2c6345416811e3f95d0e661fb3955e7",
        ),
        (
            BOARD,
            0xed69_90e8_de4b_8712,
            0x1970_47a7_3a4e_0974,
            "8909907c9d95a248ee39908c71b0dc31d636331cfe78ee76d44700ad47c11e56",
            "195bd628d562836b62e4d2f7ab4b433fe66708960ef8265e22000d3b16ae729f",
        ),
    ];
    // Generated against origin/main at 3f12d4d0 before factoring the driver.
    for (board, schema, hash, positional, file) in expected {
        let program = [
            0x3e, 0x90, 0xd3, 0x7f, 0xdb, 0xdc, 0x32, 0x12, 0xc0, 0xc3, 0x04, 0,
        ];
        let mut current =
            System::sms_direct_boot(board, Box::new(program), 3.try_into().unwrap()).unwrap();
        // Recreate the epoch 15 envelope to keep the pre-pair byte witnesses.
        // PSG normalization changes the output, not the saved interval area.
        let legacy = |instance| {
            let machine = SmsMachine::power_on(
                board,
                Box::new(program),
                None,
                None,
                None,
                false,
                crate::sms::STANDALONE_PATHS,
            )
            .unwrap();
            let id = MachineIdentity {
                fingerprint: current.sms_session_identity().fingerprint,
                behaviour_epoch: 15,
                tables: crate::sms::TABLE.fingerprint(),
                continuations: &[z80_continuations()],
                host_event_capacity: HOST_CAPACITY,
            };
            System::<Sms>::from_synced(Synced::new(machine, instance, &id).unwrap())
        };
        let mut system = legacy(NonZeroU64::MIN);
        let mut slot = system.slot();
        system
            .submit_input(Time::md(399), SmsInput::PadA(0x10))
            .unwrap();
        tests::run(&mut system, &mut Play, 8_191, &mut slot);
        assert_eq!(system.sms_session_identity().schema, schema);
        assert_eq!(tests::hash(&mut system), hash);
        let mut pos = vec![0; system.sms_positional_len()];
        system
            .sms_encode(&mut pos, &mut system.state_scratch())
            .unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(&pos)), positional);
        let mut tools = system.sms_file_tools().unwrap();
        let mut bytes = vec![0; tools.size_bound()];
        let len = system.sms_save_file(&mut bytes, &mut tools).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(&bytes[..len])), file);
        let mut restored = legacy(2.try_into().unwrap());
        restored.sms_load_file(&bytes[..len], &mut tools).unwrap();
        assert_eq!(tests::hash(&mut restored), hash);
        let mut reencoded = vec![0; tools.size_bound()];
        let size = restored.sms_save_file(&mut reencoded, &mut tools).unwrap();
        assert_eq!(&reencoded[..size], &bytes[..len]);

        assert_eq!(current.sms_session_identity().behaviour_epoch, 22);
        assert_eq!(
            current.sms_decode(&pos, &mut current.state_scratch()),
            Err(StateError::Layout)
        );
        let report = current.sms_load_file(&bytes[..len], &mut tools).unwrap();
        assert_eq!(report.compatibility, Compatibility::Migrated);
        assert_eq!(tests::hash(&mut current), hash);
    }
}

fn rom(bytes: &[u8]) -> Box<[u8]> {
    let mut cart = vec![0; 0x8000];
    cart[..bytes.len()].copy_from_slice(bytes);
    cart[0x66..0x68].copy_from_slice(&[0xed, 0x45]); // RETN
    cart.into_boxed_slice()
}

fn uart_program(byte: u8, baud: u8) -> Box<[u8]> {
    rom(&[
        0x3e,
        0x38 | (baud << 6),
        0xd3,
        5, // RX, TX and serial NMI
        0x3e,
        byte,
        0xd3,
        3,
        0x00,
        0x00, // NOPs before polling. The replay fixture breaks at the second NOP.
        0xdb,
        5,
        0xe6,
        2,
        0x28,
        0xfa, // Poll RX ready
        0xdb,
        4,
        0x32,
        0x00,
        0xc1,
        0x76, // Consume, store, HALT
    ])
}

fn uart_pair(baud: u8, enhanced: [bool; 2]) -> System<GgPair> {
    linked_pair(
        [0x53, 0xa2].map(|byte| uart_program(byte, baud)),
        enhanced,
        GgLinkOptions::DEFAULT,
    )
}

fn pair_hash(pair: &mut System<GgPair>) -> top_state::StateHash {
    let (mut scratch, mut cache) = pair.hash_tools();
    pair.state_hash(&mut scratch, &mut cache).unwrap()
}

fn execute<X: Exec>(
    pair: &mut System<GgPair>,
    exec: &mut X,
    at: u64,
) -> RunOutcome<crate::run::Reason<X>>
where
    X::Obs: Rewind,
{
    let mut slot = pair.slot();
    pair.run_until(exec, Time::md(at), &mut slot)
}

#[test]
fn connected_cpu_strobes_exchange_bytes_and_link_edge_traces_ignore_seat_traversal() {
    for (selector, baud) in [4800, 2400, 1200, 300].into_iter().enumerate() {
        let selector = u8::try_from(selector).unwrap();
        let end = super::super::TICK_RATE * 12 / baud;
        let mut normal = uart_pair(selector, [false; 2]);
        let mut reversed = uart_pair(selector, [false; 2]);
        let mut forward_trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut reverse_trace = Inspect::trace(Trace::default(), TableKind::Exact);
        assert!(matches!(
            execute(&mut normal, &mut forward_trace, end),
            RunOutcome::Reached(_)
        ));
        let mut run = Execution::new_reference(&mut reverse_trace, Time::md(end), &TABLE);
        let mut access = reversed.access(&KEY);
        let mut pass = access.begin_pass();
        pass.machine_mut().advance::<_, true>(&mut run, 0).unwrap();
        pass.commit(Time::md(end));

        assert_eq!(pair_hash(&mut normal), pair_hash(&mut reversed));
        assert_eq!(forward_trace.obs.deliveries, reverse_trace.obs.deliveries);
        assert_eq!(forward_trace.obs.nmi, reverse_trace.obs.nmi);
        assert!(!forward_trace.obs.deliveries.is_empty());
        for (seat, byte) in GgSeat::ALL.into_iter().zip([0xa2, 0x53]) {
            assert_eq!(
                normal.machine().boards[seat as usize].wram.get(0x100),
                Some(byte)
            );
            assert_eq!(normal.gg_peek_link_port(seat, 4), Some(byte));
            assert_eq!(
                normal.gg_peek_link_port(seat, 5),
                Some(0x38 | (selector << 6))
            );
            assert!(normal.gg_link_hack_used(seat, HackId::GgLinkModel));
            assert!(
                forward_trace
                    .obs
                    .handlers
                    .iter()
                    .any(|&(master, pc, _)| master == seat as u8 && pc == 0x66)
            );
        }
    }
}

#[test]
fn connected_aliases_take_the_delivered_pins_and_preserve_local_controls() {
    let mut pair = linked_pair(
        [
            rom(&[0x3e, 0xbb, 0xd3, 1, 0xd3, 2, 0x76]), // A PC2 and PC6 low.
            rom(&[
                0x00, 0x00, 0x00, 0x00, 0x00, 0xdb, 0xdc, 0x32, 0x00, 0xc1, 0xdb, 0xdd, 0x32, 0x01,
                0xc1, 0xdb, 1, 0x32, 0x02, 0xc1, 0x76,
            ]),
        ],
        [false; 2],
        GgLinkOptions::DEFAULT,
    );
    pair.gg_submit_input(GgSeat::B, Time::md(0), SmsInput::PadA(1))
        .unwrap();
    assert!(matches!(
        execute(&mut pair, &mut Play, 6000),
        RunOutcome::Reached(_)
    ));
    let b = &pair.machine().boards[1].wram.bytes()[0x100..0x103];
    assert_eq!(b, [0xbe, 0x7f, 0x3e]);
    assert_eq!(pair.gg_peek_link_port(GgSeat::B, 0xc0), Some(b[0]));
    assert_eq!(pair.gg_peek_link_port(GgSeat::B, 0xc1), Some(b[1]));
}

#[test]
fn cpu_retirement_arms_pc6_at_the_instruction_boundary() {
    // OUT enables NMI at T18. The following NOP announces T22 at T21.
    let retirement = 22 * super::super::Z;
    for fall in retirement - 1..=retirement + 1 {
        let mut pair = linked_pair(
            [rom(&[0x3e, 0x7f, 0xd3, 2, 0x00, 0x76]), rom(&[0x76])],
            [false; 2],
            GgLinkOptions::DEFAULT,
        );
        assert!(matches!(
            execute(&mut pair, &mut Play, fall - 1),
            RunOutcome::Reached(_)
        ));
        // Feed the peer pins at an arbitrary tick to put the physical
        // delivery exactly on either side of the CPU's clock boundary.
        pair.access(&KEY).drive(|machine| {
            let cable = &mut machine.cable;
            cable.endpoints[1].write(1, 0x3f);
            cable.endpoints[1].write(2, 0xbf);
            cable.finish_tick(fall - 1, cable.levels(), [false; 2]);
        });
        assert!(matches!(
            execute(&mut pair, &mut Play, fall.max(retirement) + 1),
            RunOutcome::Reached(_)
        ));
        let line = pair.machine().cable.endpoints[0].nmi;
        assert_eq!(line.edge_id, u64::from(fall > retirement));
    }
}

#[test]
fn strict_cuts_leave_the_link_strobes_due_and_error_clear_is_not_a_hypothesis() {
    let bad_stop = || {
        [
            rom(&[0x3e, 0xef, 0xd3, 1, 0xd3, 2, 0x76]), // Hold B RX low.
            rom(&[
                0x3e, 0x28, 0xd3, 5, 0xdb, 5, 0xe6, 2, 0x28, 0xfa, 0xdb, 4, 0x76,
            ]),
        ]
    };
    let end = 400_000;
    let mut strict = linked_pair(bad_stop(), [false; 2], GgLinkOptions::STRICT);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    let RunOutcome::UnknownHardware { cut, evidence } = execute(&mut strict, &mut trace, end)
    else {
        panic!("strict link model must stop");
    };
    assert_eq!(evidence, "GG seats A and B require HACK-0015 (U-0444)");
    assert!(trace.obs.hypotheses.is_empty());
    assert_eq!(strict.gg_peek_link_port(GgSeat::A, 1), Some(0x7f));
    for board in &strict.machine().boards {
        assert_eq!(board.bus.transaction.pending_effect(), Some(cut.edge));
    }

    // The clear is `consensus` (system §5.3 rule 5). Retain is a comparison policy.
    for (policy, status) in [
        (GgRxErrorClear::Clear, 0x28),
        (GgRxErrorClear::Strict, 0x28),
        (GgRxErrorClear::Retain, 0x2c),
    ] {
        let options = GgLinkOptions {
            rx_error_clear: policy,
            ..GgLinkOptions::DEFAULT
        };
        let mut pair = linked_pair(bad_stop(), [false; 2], options);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        // Stop between the bad stop and the CPU read of $04.
        let mut cut = 300_000;
        while pair.gg_peek_link_port(GgSeat::B, 5) != Some(0x2e) {
            assert!(cut < end, "no framing error before the read");
            assert!(matches!(
                execute(&mut pair, &mut trace, cut),
                RunOutcome::Reached(_)
            ));
            cut += super::super::Z;
        }
        // Debugger peeks clear nothing.
        assert_eq!(pair.gg_peek_link_port(GgSeat::B, 4), Some(0));
        assert_eq!(pair.gg_peek_link_port(GgSeat::B, 5), Some(0x2e));
        assert_eq!(pair.machine().cable.endpoints[1].nmi.level, 1);

        assert!(matches!(
            execute(&mut pair, &mut trace, end),
            RunOutcome::Reached(_)
        ));
        assert_eq!(pair.gg_peek_link_port(GgSeat::B, 4), Some(0));
        assert_eq!(pair.gg_peek_link_port(GgSeat::B, 5), Some(status));
        assert_eq!(pair.machine().cable.endpoints[1].nmi.level, 0);
        assert!(
            trace
                .obs
                .hypotheses
                .iter()
                .all(|&(_, id, _)| id != HackId::GgRxErrorClear)
        );
        assert!(!pair.gg_link_hack_used(GgSeat::B, HackId::GgRxErrorClear));
    }
}

fn positional(pair: &System<GgPair>) -> Vec<u8> {
    let mut bytes = vec![0; pair.gg_pair_positional_len()];
    pair.gg_pair_encode(&mut bytes, &mut pair.state_scratch())
        .unwrap();
    bytes
}

fn file_image(pair: &System<GgPair>) -> Vec<u8> {
    let mut tools = pair.gg_pair_file_tools().unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let len = pair.gg_pair_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    bytes
}

fn sram(pair: &System<GgPair>) -> [Vec<u8>; 2] {
    pair.machine()
        .boards
        .each_ref()
        .map(|board| board.cartridge.sram().unwrap().bytes().to_vec())
}

fn seed_sram(pair: &mut System<GgPair>, values: [u8; 2]) {
    pair.access(&KEY).drive(|machine| {
        for (board, value) in machine.boards.iter_mut().zip(values) {
            assert!(board.cartridge.sram_mut().unwrap().set(0, value));
        }
    });
}

#[test]
fn pair_file_restores_pending_delivery_mid_bit_and_held_nmi() {
    // Both seats send, receive with NMI enabled, and hold the request by
    // leaving $04 unread. The RETN handler lets the CPU resume sampling.
    let boot = |instance| {
        System::gg_pair_boot(
            [0x53, 0xa2].map(|byte| GgPairBoard {
                payload: rom(&[0x3e, 0x38, 0xd3, 5, 0x3e, byte, 0xd3, 3, 0x76]),
                wiring: Some(WIRING),
                save: None,
                bios: None,
                enhanced_psg: byte == 0xa2,
            }),
            GgLinkOptions::DEFAULT,
            NonZeroU64::new(instance).unwrap(),
        )
        .unwrap()
    };
    let delivery = 36 * super::super::Z + super::super::GG_LINK_DELAY_MD_TICKS;
    let bit = super::super::TICK_RATE / 4800;
    let held = delivery + 11 * bit;
    let end = held + 1000;
    for cut in [delivery, delivery + bit / 2, held] {
        let mut source = boot(1);
        seed_sram(&mut source, [0x21, 0xc3]);
        assert!(matches!(
            execute(&mut source, &mut Play, cut),
            RunOutcome::Reached(_)
        ));
        let cable = &source.machine().cable;
        if cut == delivery {
            assert_eq!(cable.deadline(), cut);
            assert_eq!(cable.levels(), [0x7f; 2]);
        } else if cut < held {
            assert_eq!(cable.levels(), [0x4f; 2]);
            assert!(cable.deadline() > cut);
        } else {
            assert!(
                cable
                    .endpoints
                    .iter()
                    .all(|endpoint| endpoint.nmi.level == 1)
            );
            for board in &source.machine().boards {
                assert_eq!(board.cpu.state().sampled_inputs().1, 1);
            }
        }
        source
            .gg_submit_input(GgSeat::B, Time::md(end - 1), SmsInput::Start(true))
            .unwrap();
        let bytes = file_image(&source);
        let scalar_tags: Vec<_> = file_frames(&bytes)
            .filter(|&(_, _, kind, _)| kind == 1)
            .map(|(_, tag, _, _)| tag)
            .collect();
        assert_eq!(scalar_tags, [*b"GGPR"]);
        let mut restored = boot(2);
        let mut tools = restored.gg_pair_file_tools().unwrap();
        let report = restored.gg_pair_load_file(&bytes, &mut tools).unwrap();
        assert_eq!(report.compatibility, Compatibility::Exact);
        assert!(!report.tainted);
        assert_eq!(restored.cut(), source.cut());
        assert_eq!(positional(&restored), positional(&source));
        assert_eq!(sram(&restored), sram(&source));
        assert_eq!(pair_hash(&mut restored), pair_hash(&mut source));
        for pair in [&mut source, &mut restored] {
            assert!(matches!(
                execute(pair, &mut Play, end),
                RunOutcome::Reached(_)
            ));
        }
        assert_eq!(positional(&restored), positional(&source));

        source.gg_submit_reset(source.cut()).unwrap();
        restored
            .gg_pair_load_file(&file_image(&source), &mut tools)
            .unwrap();
        assert_eq!(restored.gg_field_origin(), end);
        assert!(matches!(
            execute(&mut restored, &mut Play, end + 1),
            RunOutcome::Reached(_)
        ));
        assert_eq!(restored.machine().cable, Cable::new(GgLinkOptions::DEFAULT));
        assert_eq!(sram(&restored), sram(&source));
    }
}

// File framing from STATE-FILE-FORMAT.md. Recheck the edited checksum so
// the decoder has to reject the identity or incomplete payload itself.
fn file_frames(bytes: &[u8]) -> impl Iterator<Item = (usize, [u8; 4], u8, usize)> + '_ {
    let mut at = 22;
    core::iter::from_fn(move || {
        let header = bytes.get(at..at + 23)?;
        let len = u32::from_be_bytes(header[19..].try_into().unwrap()) as usize;
        let frame = (at, header[..4].try_into().unwrap(), header[8], len);
        at += 23 + len + 8;
        Some(frame)
    })
}

fn replace_file_payload(bytes: &[u8], at: usize, len: usize, payload: &[u8]) -> Vec<u8> {
    let mut edited = bytes[..at + 19].to_vec();
    edited.extend(u32::try_from(payload.len()).unwrap().to_be_bytes());
    edited.extend(payload);
    edited.extend(top_state::xxh64(0, &edited[at..]).to_be_bytes());
    edited.extend(&bytes[at + 23 + len + 8..]);
    edited
}

fn live_pair_for_rejection() -> System<GgPair> {
    let mut live = boot_pair();
    assert!(matches!(
        execute(&mut live, &mut Play, 8000),
        RunOutcome::Reached(_)
    ));
    live.gg_submit_input(GgSeat::A, Time::md(8001), SmsInput::Start(true))
        .unwrap();
    seed_sram(&mut live, [0x9a, 0xbc]);
    live
}

#[test]
fn pair_rejects_swapped_and_changed_b_media_atomically() {
    let mut live = live_pair_for_rejection();
    let before = positional(&live);
    let before_sram = sram(&live);
    let mut tools = live.gg_pair_file_tools().unwrap();
    let mut scratch = live.state_scratch();

    let mut swapped = linked_pair([5, 3].map(fixture), [false; 2], GgLinkOptions::DEFAULT);
    let mut changed_b = linked_pair([3, 4].map(fixture), [false; 2], GgLinkOptions::DEFAULT);
    for (index, foreign) in [&mut swapped, &mut changed_b].into_iter().enumerate() {
        assert_ne!(foreign.gg_pair_content_hash(), live.gg_pair_content_hash());
        assert!(
            live.gg_pair_session_identity()
                .check(foreign.gg_pair_session_identity())
                .is_err()
        );
        assert_eq!(
            live.gg_pair_load_file(&file_image(foreign), &mut tools),
            Err(FileError::Manifest(index))
        );
        assert_eq!(positional(&live), before);
        assert_eq!(sram(&live), before_sram);
        assert_eq!(
            live.gg_pair_decode(&positional(foreign), &mut scratch),
            Err(StateError::Identity)
        );
        assert_eq!(positional(&live), before);
        assert_eq!(sram(&live), before_sram);
        let mut slot = foreign.slot();
        foreign.save(&mut slot).unwrap();
        assert_eq!(live.load(&mut slot), Err(StateError::Identity));
        assert_eq!(positional(&live), before);
        assert_eq!(sram(&live), before_sram);
    }
}

#[test]
fn pair_rejects_damaged_and_single_board_images_atomically() {
    let mut source = boot_pair();
    assert!(matches!(
        execute(&mut source, &mut Play, 6000),
        RunOutcome::Reached(_)
    ));
    let file = file_image(&source);
    let mut live = live_pair_for_rejection();
    let before = positional(&live);
    let before_sram = sram(&live);
    let before_epoch = live.debug_epoch();
    let mut tools = live.gg_pair_file_tools().unwrap();
    let mut scratch = live.state_scratch();
    let mut changed_epoch = file.clone();
    changed_epoch[6..10].copy_from_slice(&(BEHAVIOUR_EPOCH - 1).to_be_bytes());
    let (at, _, _, len) = file_frames(&file)
        .find(|&(_, tag, _, _)| tag == *b"GGPR")
        .unwrap();
    let truncated_b = replace_file_payload(&file, at, len, &file[at + 23..at + 23 + len - 1]);
    let (at, _, _, len) = file_frames(&file)
        .find(|&(at, tag, _, _)| tag == *b"MEM\x02" && file[at + 4..at + 8] == *b"B\0\0\0")
        .unwrap();
    let truncated_b_sram = replace_file_payload(&file, at, len, &file[at + 23..at + 23 + len - 1]);
    let mut single = boot_single(3, 2);
    let single_before = tests::hash(&mut single);
    let single_sram = single.sms_save_bytes().to_vec();
    let mut single_tools = single.sms_file_tools().unwrap();
    let mut single_file = vec![0; single_tools.size_bound()];
    let len = single
        .sms_save_file(&mut single_file, &mut single_tools)
        .unwrap();
    let payload = |tag, path, kind, error| {
        FileError::Payload(top_state::file::Key { tag, path, kind }, error)
    };
    for (damaged, error) in [
        (
            &changed_epoch[..],
            FileError::Identity("Game Gear pair behaviour epoch"),
        ),
        (
            &truncated_b,
            payload(*b"GGPR", [0; 4], 1, StateError::Truncated),
        ),
        (
            &truncated_b_sram,
            payload(*b"MEM\x02", *b"B\0\0\0", 2, StateError::Layout),
        ),
        (
            &single_file[..len],
            FileError::Identity("Game Gear pair behaviour epoch"),
        ),
    ] {
        assert_eq!(live.gg_pair_load_file(damaged, &mut tools), Err(error));
        assert_eq!(positional(&live), before);
        assert_eq!(sram(&live), before_sram);
    }
    assert_eq!(
        single.sms_load_file(&file, &mut single_tools),
        Err(FileError::Identity("configuration field count"))
    );
    assert_eq!(tests::hash(&mut single), single_before);
    assert_eq!(single.sms_save_bytes(), single_sram);

    let mut changed_epoch = positional(&source);
    changed_epoch[10..14].copy_from_slice(&(BEHAVIOUR_EPOCH - 1).to_be_bytes());
    let mut single_scratch = single.state_scratch();
    let mut single_positional = vec![0; single.sms_positional_len()];
    single
        .sms_encode(&mut single_positional, &mut single_scratch)
        .unwrap();
    let source_pos = positional(&source);
    for damaged in [
        &changed_epoch[..],
        &source_pos[..source_pos.len() - 1],
        &single_positional,
    ] {
        assert_eq!(
            live.gg_pair_decode(damaged, &mut scratch),
            Err(StateError::Layout)
        );
        assert_eq!(positional(&live), before);
        assert_eq!(sram(&live), before_sram);
    }
    assert_eq!(
        single.sms_decode(&source_pos, &mut single_scratch),
        Err(StateError::Layout)
    );
    assert_eq!(tests::hash(&mut single), single_before);
    assert_eq!(single.sms_save_bytes(), single_sram);
    assert_eq!(live.debug_epoch(), before_epoch);

    live.gg_pair_load_file(&file, &mut tools).unwrap();
    assert_eq!(positional(&live), source_pos);
}

#[test]
fn pair_positional_round_trip_keeps_pending_delivery_and_enhanced_psg() {
    let mut pair = uart_pair(0, [false, true]);
    let tx_start = 36 * super::super::Z;
    // At this exclusive cut the first link delivery is still pending.
    let cut = tx_start + super::super::GG_LINK_DELAY_MD_TICKS;
    assert!(matches!(
        execute(&mut pair, &mut Play, cut),
        RunOutcome::Reached(_)
    ));
    assert_eq!(pair.machine().cable.deadline(), cut);
    assert_eq!(pair.machine().cable.levels(), [0x7f; 2]);
    assert!(pair.machine().boards[1].audio.enhanced.is_some());
    let bytes = positional(&pair);
    let mut restored = uart_pair(0, [false, true]);
    let mut scratch = restored.state_scratch();
    restored.gg_pair_decode(&bytes, &mut scratch).unwrap();
    assert_eq!(restored.cut(), pair.cut());
    assert_eq!(positional(&restored), bytes);
    assert_eq!(pair_hash(&mut restored), pair_hash(&mut pair));
    let end = 400_000;
    assert!(matches!(
        execute(&mut pair, &mut Play, end),
        RunOutcome::Reached(_)
    ));
    assert!(matches!(
        execute(&mut restored, &mut Play, end),
        RunOutcome::Reached(_)
    ));
    assert_eq!(positional(&restored), positional(&pair));
}

#[test]
fn armed_pair_replays_an_a_breakpoint_at_a_shared_exclusive_cut() {
    use crate::run::{Pass, PassReport, Receipts, RunMark, flatten};

    fn pass(
        pair: &mut System<GgPair>,
        trace: &mut Inspect<Trace>,
        (from, target): (u64, u64),
        kind: Pass,
    ) -> PassReport<Vec<RuleMatch<Breakpoint>>> {
        let mut run = Execution::new_reference(trace, Time::md(target), &TABLE)
            .with_observer_matches(from, kind, &Receipts::new());
        pair.access(&KEY)
            .begin_pass()
            .machine_mut()
            .advance::<_, false>(&mut run, from)
            .unwrap();
        run.finish()
    }

    let mut pair = uart_pair(0, [false; 2]);
    let mut control = uart_pair(0, [false; 2]);
    let mut anchor = pair.slot();
    pair.save(&mut anchor).unwrap();
    let mut trace = Inspect::trace(
        Trace {
            breakpoint: Some(9),
            ..Trace::default()
        },
        TableKind::Fast,
    );
    trace.stopping = true;
    let entry = RunMark::take(&mut trace);
    let end = 400_000;
    let discovery = pass(&mut pair, &mut trace, (0, end), Pass::Armed);
    let cut = discovery.stop_at;
    assert!(cut < end);
    assert_eq!(discovery.through, Some(cut));
    let stops = flatten(discovery.hits, |_| None);
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].at, Time::md(cut));
    assert_eq!(stops[0].source, SourceId::Master(0));
    assert!(stops[0].pending);

    // Rewind both board continuations, the cable and the observer, then
    // retain only the work before the common cut (ADR-0013).
    entry.restore(&mut trace);
    pair.load(&mut anchor).unwrap();
    let retained = pass(&mut pair, &mut trace, (0, cut), Pass::Retain);
    assert!(retained.frontier_at_target);
    pair.access(&KEY).begin_pass().commit(Time::md(cut));
    assert!(matches!(
        execute(&mut control, &mut Play, cut),
        RunOutcome::Reached(_)
    ));
    assert_eq!(positional(&pair), positional(&control));
    assert!(trace.obs.cycle_order.iter().all(|&(at, _)| at < cut));

    let mut ceiling = pair.slot();
    pair.save(&mut ceiling).unwrap();
    let at_ceiling = RunMark::take(&mut trace);
    let before = trace.obs.probes;
    let instant = pass(&mut pair, &mut trace, (cut, cut + 1), Pass::Ties);
    assert_eq!(flatten(instant.hits, |_| None), stops);
    assert_eq!(trace.obs.probes, before.map(|count| count + 1));
    at_ceiling.restore(&mut trace);
    pair.load(&mut ceiling).unwrap();

    trace.resume.replace(&stops);
    let resumed = pass(&mut pair, &mut trace, (cut, end), Pass::Armed);
    assert!(resumed.hits.is_empty());
    pair.access(&KEY).begin_pass().commit(Time::md(end));
    assert!(matches!(
        execute(&mut control, &mut Play, end),
        RunOutcome::Reached(_)
    ));
    assert_eq!(positional(&pair), positional(&control));
}

#[test]
fn pair_image_rejects_cpu_nmi_sample_newer_than_its_endpoint() {
    use top_state::file::FileMachine;

    // Leave the serial request asserted and keep executing after RETN so
    // a cut can retain the CPU's sampled /NMI input.
    let mut pair = linked_pair(
        [0x53, 0xa2].map(|byte| rom(&[0x3e, 0x38, 0xd3, 5, 0x3e, byte, 0xd3, 3, 0xc3, 8, 0])),
        [false; 2],
        GgLinkOptions::DEFAULT,
    );
    let held = 36 * super::super::Z + 11 * super::super::TICK_RATE / 4800;
    let (cut, sampled) = (0..32)
        .find_map(|step| {
            let at = held + step * super::super::Z;
            let cut = Time::md(at);
            assert_eq!(execute(&mut pair, &mut Play, at), RunOutcome::Reached(cut));
            let cpu = &pair.machine().boards[1].cpu;
            let sampled = cpu.state().sampled_inputs().0[2];
            (sampled.edge_id > 0 && sampled.since > 0).then_some((cut, sampled))
        })
        .expect("an instruction sampled the held /NMI");
    let machine = pair.machine();
    let mut image = GgPair::scalar_seed(machine);
    machine.save_scalars(&mut image);
    assert_eq!(
        GgPairMachine::validate_image(&image, machine.config(), cut),
        Ok(())
    );

    image.pair.cable.endpoints[1].nmi.since = sampled.since - 1;
    assert_eq!(GgPairMachine::validate(&image, machine.config()), Ok(()));
    assert!(image.pair.cable.valid_at_cut(cut.edge));
    assert_eq!(
        GgPairMachine::validate_image(&image, machine.config(), cut),
        Err(StateError::InvalidScalar)
    );
}
