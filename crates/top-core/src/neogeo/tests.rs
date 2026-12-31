// SPDX-License-Identifier: MPL-2.0
//! Synthetic cartridge, firmware and programs (no ROM, BIOS or dump).
//!
//! The BIOS counts its entries at `$100004`, switches the vectors to the
//! cartridge and jumps to its program. The cartridge program lowers the
//! interrupt mask, posts a Z80 command, then counts at `$100000` and kicks
//! the watchdog. Its interrupt handler counts at `$100002`, acknowledges every
//! request and returns. The Z80 enables NMIs and halts. Its NMI handler
//! forwards the command to the reply latch.

extern crate std;

use super::*;
use crate::{Inspect, Play, RuleMatch};
use alloc::vec;
use top_bus::{Apply, Flow, Observer, Reservation};

// Executed once per boot: the cartridge's MOVEQ after the mask change.
const ONCE_PC: u32 = 0x104;
const Z80_OUT_PC: u32 = 2;

fn words(out: &mut [u8], at: usize, code: &[u16]) {
    for (i, word) in code.iter().enumerate() {
        out[at + 2 * i..at + 2 * i + 2].copy_from_slice(&word.to_be_bytes());
    }
}

fn z80_program() -> Vec<u8> {
    let mut m = vec![0; 0x1_0000];
    // LD A,0; OUT (08),A (NMI enable); HALT; JR -3
    m[..7].copy_from_slice(&[0x3e, 0x00, 0xd3, 0x08, 0x76, 0x18, 0xfd]);
    // NMI handler: IN A,(00); OUT (0C),A; RETN
    m[0x66..0x6c].copy_from_slice(&[0xdb, 0x00, 0xd3, 0x0c, 0xed, 0x45]);
    m
}

/// Edit the machine behind its bus. The cut and the debug epoch stay put.
pub(super) fn tamper<T>(
    system: &mut System<NeoGeo>,
    op: impl FnOnce(&mut NeoGeoMachine) -> T,
) -> T {
    system.access(&owner::KEY).with_auxiliary(op)
}

pub(super) fn firmware(board: Board) -> Firmware {
    firmware_z80(board, &z80_program())
}

fn firmware_z80(board: Board, z80: &[u8]) -> Firmware {
    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    words(
        &mut bios,
        0x100,
        &[
            0x5279, 0x0010, 0x0004, // ADDQ.W #1,$100004.l
            0x13fc, 0x0000, 0x003a, 0x0013, // MOVE.B #0,$3A0013.l (cartridge vectors)
            0x4ef9, 0x0000, 0x0100, // JMP $000100.l
        ],
    );
    let (sm1, sfix) = if board.has_system_pair() {
        (
            Some(z80.to_vec().into_boxed_slice()),
            Some(vec![0; 0x2_0000].into_boxed_slice()),
        )
    } else {
        (None, None)
    };
    Firmware::new(
        board,
        bios.into_boxed_slice(),
        sm1,
        sfix,
        vec![0; 0x1_0000].into_boxed_slice(),
    )
    .unwrap()
}

fn cartridge(kick: bool) -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    for vector in [0x64, 0x68, 0x6c] {
        p[vector..vector + 4].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    }
    let nop = 0x4e71;
    words(&mut p, 0x100, &[0x46fc, 0x2000, 0x7000]); // MOVE #$2000,SR; MOVEQ #0,D0
    words(&mut p, 0x106, &[nop; 25]);
    words(&mut p, 0x138, &[0x13fc, 0x005a, 0x0032, 0x0000]); // MOVE.B #$5A,$320000.l
    words(
        &mut p,
        0x140,
        &[
            0x5240, // ADDQ.W #1,D0
            0x33c0, 0x0010, 0x0000, // MOVE.W D0,$100000.l
        ],
    );
    if kick {
        words(&mut p, 0x148, &[0x13c0, 0x0030, 0x0001]); // MOVE.B D0,$300001.l
    } else {
        words(&mut p, 0x148, &[nop; 3]);
    }
    words(&mut p, 0x14e, &[0x60f0]); // BRA.S to ADDQ
    words(
        &mut p,
        0x200,
        &[
            0x5279, 0x0010, 0x0002, // ADDQ.W #1,$100002.l
            0x33fc, 0x0007, 0x003c, 0x000c, // MOVE.W #7,$3C000C.l
            0x4e73, // RTE
        ],
    );
    Cartridge {
        p: p.into_boxed_slice(),
        m1: z80_program().into_boxed_slice(),
        ..Cartridge::default()
    }
}

pub(super) fn boot(board: Board) -> System<NeoGeo> {
    boot_with(board, true)
}

pub(super) fn boot_with(board: Board, kick: bool) -> System<NeoGeo> {
    System::neogeo_boot(
        board,
        firmware(board),
        Some(cartridge(kick)),
        NonZeroU64::MIN,
    )
    .unwrap()
}

pub(super) fn at(board: Board, edge: u64) -> Time {
    Time {
        domain: board.domain(),
        edge,
    }
}

pub(super) fn run(sys: &mut System<NeoGeo>, edge: u64) {
    let board = sys.neogeo_board();
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut Play, at(board, edge), &mut slot),
        RunOutcome::Reached(at(board, edge))
    );
}

fn hash(sys: &mut System<NeoGeo>) -> crate::StateHash {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache).unwrap()
}

fn work_word(sys: &System<NeoGeo>, address: usize) -> u16 {
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    u16::from_be_bytes([work[address], work[address + 1]])
}

pub(super) const BOARDS: [Board; 2] = [Board::Mvs, Board::Aes];

#[derive(Default)]
struct Trace {
    cycles: Option<Vec<top_bus::observe::EvidenceRecord>>,
    effects: Vec<Apply>,
    grants: Vec<Reservation>,
    stop: Option<(u8, u32)>,
}

impl Observer for Trace {
    const ENABLED: bool = true;
    const PHYSICAL_EVIDENCE: bool = true;
    fn wants_physical_evidence(&self) -> bool {
        self.cycles.is_some()
    }
    fn record_evidence(&mut self, row: &top_bus::observe::EvidenceRecord) {
        self.cycles.as_mut().unwrap().push(*row);
    }
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, event: &Apply) {
        self.effects.push(*event);
    }
    fn reserve(&mut self, _: u16, grant: &Reservation) {
        self.grants.push(*grant);
    }
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn { master, pc, .. } = *event
            && self.stop == Some((master, pc))
            && !resumed
        {
            return Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }]);
        }
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = (usize, usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (
            self.effects.len(),
            self.grants.len(),
            self.cycles.as_ref().map_or(0, Vec::len),
        )
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.effects.truncate(mark.0);
        self.grants.truncate(mark.1);
        if let Some(rows) = &mut self.cycles {
            rows.truncate(mark.2);
        }
    }
}

pub(super) fn observe_cycles(
    sys: &mut System<NeoGeo>,
    edge: u64,
) -> Vec<top_bus::observe::EvidenceRecord> {
    let end = at(sys.neogeo_board(), edge);
    let mut slot = sys.slot();
    let mut inspect = Inspect::trace(
        Trace {
            cycles: Some(Vec::new()),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    assert_eq!(
        sys.run_until(&mut inspect, end, &mut slot),
        RunOutcome::Reached(end)
    );
    inspect.obs.cycles.unwrap()
}

#[test]
fn the_synthetic_cartridge_boots_and_runs_on_both_boards() {
    for board in BOARDS {
        let mut sys = boot(board);
        assert_eq!(sys.cut(), at(board, 0));
        assert_eq!(sys.behaviour_epoch(), BEHAVIOUR_EPOCH);
        run(&mut sys, 4 * board.grid().field());
        let regs = sys.machine().controls.regs;
        assert!(
            regs.latch.cartridge_vectors(),
            "{board:?}: BIOS switched the vectors"
        );
        assert_eq!(work_word(&sys, 4), 1, "{board:?}: the BIOS ran once");
        assert!(
            work_word(&sys, 0) > 100,
            "{board:?}: the cartridge loop counts"
        );
        // The BIOS keeps its image at $C00000 while the cartridge owns the vectors.
        assert_eq!(sys.neogeo_debug_main_byte(0xc0_0005), Some(0xc0));
        assert_eq!(sys.neogeo_debug_main_byte(0x6e), Some(0x02));
        assert_eq!(
            sys.neogeo_debug_main_byte(0x10_0001),
            Some(work_word(&sys, 0).to_be_bytes()[1])
        );
    }
}

#[test]
fn the_power_on_request_and_vblank_reach_the_handler_and_acknowledge() {
    for board in BOARDS {
        let mut sys = boot(board);
        run(&mut sys, 4 * board.grid().field());
        assert!(
            work_word(&sys, 2) >= 2,
            "{board:?}: level 3 once, then a VBlank per field"
        );
        // Every request that fired was acknowledged by the handler's write.
        let level = sys.machine().controls.regs.irq.level();
        assert!(
            level <= 1,
            "{board:?}: only a fresh VBlank can be pending, got {level}"
        );
    }
}

#[test]
fn a_command_reaches_the_z80_nmi_and_returns_through_the_reply_latch() {
    for board in BOARDS {
        let mut sys = boot(board);
        run(&mut sys, board.grid().field());
        let link = sys.machine().controls.regs.link;
        assert_eq!(link.reply_byte(), 0x5a, "{board:?}");
        assert!(!link.pending(), "{board:?}: the Z80 read port 00");
        // The 68000 reads the reply back at $320000.
        assert_eq!(sys.neogeo_debug_main_byte(0x32_0000), Some(0x5a));
    }
}

#[test]
fn a_game_that_never_kicks_is_reset_by_the_watchdog_and_keeps_its_ram() {
    for board in BOARDS {
        let mut kicking = boot_with(board, true);
        let mut starving = boot_with(board, false);
        let end = 10 * board.grid().field();
        run(&mut kicking, end);
        run(&mut starving, end);
        assert_eq!(work_word(&kicking, 4), 1, "{board:?}: kicked, never reset");
        assert!(
            work_word(&starving, 4) >= 2,
            "{board:?}: the BIOS ran again after the expiry"
        );
        // Work RAM kept its contents and the power-on request was not raised again.
        assert!(work_word(&starving, 0) > 0);
    }
}

#[test]
fn foreign_grids_are_rejected_in_both_orders_at_run_input_and_state() {
    let all = [
        DomainId::Md,
        DomainId::Cd,
        DomainId::Drive,
        DomainId::Ngcd,
        DomainId::Ngp,
        DomainId::NgMvs,
        DomainId::NgAes,
        DomainId::Jag,
    ];
    for board in BOARDS {
        let mut sys = boot(board);
        let mut slot = sys.slot();
        // The same numeric edge on the right grid is accepted.
        assert!(
            sys.submit_neogeo(at(board, 1_000), Input::Test(true))
                .is_ok()
        );
        for domain in all.into_iter().filter(|d| *d != board.domain()) {
            let foreign = Time {
                domain,
                edge: 1_000,
            };
            assert_eq!(
                sys.run_until(&mut Play, foreign, &mut slot),
                RunOutcome::InvalidTarget,
                "{board:?} run to {domain:?}"
            );
            assert_eq!(
                sys.submit_neogeo(foreign, Input::Reset),
                Err(SubmitError::Invalid),
                "{board:?} input at {domain:?}"
            );
            assert_eq!(
                NeoGeo::reference_bounds(sys.machine(), foreign, at(board, 5)),
                None
            );
            assert_eq!(
                NeoGeo::reference_bounds(sys.machine(), at(board, 0), foreign),
                None
            );
        }
    }
    // A state of one board never loads into the other.
    let mut aes = boot(Board::Aes);
    let mut mvs = boot(Board::Mvs);
    let mut scratch = aes.state_scratch();
    let mut image = vec![0; aes.neogeo_positional_size()];
    aes.save_neogeo_positional(&mut image, &mut scratch)
        .unwrap();
    assert!(mvs.load_neogeo_positional(&image, &mut scratch).is_err());
    let mut image = vec![0; mvs.neogeo_positional_size()];
    mvs.save_neogeo_positional(&mut image, &mut scratch)
        .unwrap();
    assert!(aes.load_neogeo_positional(&image, &mut scratch).is_err());
}

#[test]
fn queued_host_inputs_apply_at_their_tick_and_a_past_time_is_refused() {
    for board in BOARDS {
        let mut sys = boot(board);
        let grid = board.grid();
        sys.submit_neogeo(
            at(board, grid.field()),
            Input::Pad {
                port: 0,
                pressed: 0x11,
            },
        )
        .unwrap();
        sys.submit_neogeo(at(board, grid.field()), Input::StartSelect(0b0101))
            .unwrap();
        assert_eq!(
            sys.submit_neogeo(
                at(board, 0),
                Input::Pad {
                    port: 2,
                    pressed: 0
                }
            ),
            Err(SubmitError::Invalid)
        );
        run(&mut sys, grid.field());
        assert_eq!(sys.neogeo_debug_main_byte(0x30_0000), Some(0xff));
        run(&mut sys, grid.field() + 1);
        assert_eq!(sys.neogeo_debug_main_byte(0x30_0000), Some(!0x11));
        assert_eq!(sys.machine().controls.regs.status_b() & 0x0f, 0b1010);
        assert_eq!(
            sys.submit_neogeo(at(board, 5), Input::Reset),
            Err(SubmitError::Past)
        );
    }
}

#[test]
fn the_held_controls_count_what_waits_in_the_queue() {
    let board = Board::Mvs;
    let mut sys =
        boot_controller_program(BoardVariant::Mv1, ControllerKind::Mahjong, 0xff, &[0x60fe])
            .unwrap();
    let field = board.grid().field();
    let room = sys.neogeo_host_room();
    let pad = |pressed| Input::Pad { port: 0, pressed };
    for (edge, input) in [
        (0, pad(1)),
        (0, Input::Dips(0xbf)),
        (field, pad(2)),
        (field, Input::CardInserted(true)),
        (field, Input::MahjongRow { row: 1, pressed: 3 }),
    ] {
        sys.submit_neogeo(at(board, edge), input).unwrap();
    }
    assert_eq!(sys.neogeo_host_room(), room - 5);

    let (now, _) = sys.neogeo_held_controls(0);
    assert_eq!((now.pads[0], now.dips), (1, 0xbf));
    let (later, others) = sys.neogeo_held_controls(field);
    assert_eq!((later.pads[0], later.dips), (2, 0xbf));
    assert_eq!(others.mahjong_row(1), 3);

    // The guest finds the same ones when it gets there.
    run(&mut sys, field + 1);
    assert_eq!(sys.neogeo_host_room(), room);
    assert_eq!(sys.neogeo_held_controls(field + 1), (later, others));
    assert_eq!(sys.machine().controls.regs.inputs, later);
    assert!(sys.neogeo_card().inserted());
}

#[test]
fn a_machine_boots_again_from_its_own_wiring() {
    let system = |cartridges, wiring: Wiring, cabinet: &CabinetBoot| {
        let firmware = firmware(wiring.board);
        let card = CardBoot::default();
        System::neogeo_boot_wired(
            wiring,
            firmware,
            cartridges,
            cabinet,
            &card,
            &[],
            NonZeroU64::MIN,
        )
    };
    for board in BOARDS {
        let plain = boot(board);
        let slots = vec![Some(cartridge(true))];
        let again = system(slots, plain.neogeo_wiring(), &CabinetBoot::default()).unwrap();
        assert_eq!(again.neogeo_state_identity(), plain.neogeo_state_identity());
        assert_eq!(again.neogeo_cartridge_at(0), Some(&cartridge(true)));
        assert_eq!(again.neogeo_cartridge_at(1), None);
        assert_eq!(again.neogeo_firmware().bios(), firmware(board).bios());
    }

    let variant = BoardVariant::Mv2F;
    let cabinet = CabinetBoot::for_variant(variant);
    let slots = [None, Some(cartridge(true))];
    let two = System::neogeo_boot_slots(
        variant,
        firmware(Board::Mvs),
        &slots,
        &cabinet,
        &CardBoot::default(),
        &[],
        NonZeroU64::MIN,
    )
    .unwrap();
    let wiring = two.neogeo_wiring();
    let again = system(slots.to_vec(), wiring, &cabinet).unwrap();
    assert_eq!(again.neogeo_state_identity(), two.neogeo_state_identity());

    let refused = |wiring, slots: usize, cabinet| system(vec![None; slots], wiring, cabinet).err();
    let aes = Wiring {
        board: Board::Aes,
        ..wiring
    };
    assert_eq!(refused(aes, 1, &cabinet), Some(BootError::VariantMismatch));
    let pal = Wiring {
        tv: TvStandard::Pal,
        ..wiring
    };
    assert_eq!(refused(pal, 1, &cabinet), Some(BootError::VariantMismatch));
    let bare = Wiring {
        variant: None,
        ..pal
    };
    assert_eq!(refused(bare, 1, &cabinet), Some(BootError::VariantMismatch));
    assert_eq!(refused(wiring, 3, &cabinet), Some(BootError::SlotCount));
    let maze = Wiring {
        controller: ControllerKind::IrrMaze,
        ..wiring
    };
    assert_eq!(refused(maze, 1, &cabinet), Some(BootError::Controller));
}

fn stop_at(board: Board, stop: (u8, u32)) -> (System<NeoGeo>, Inspect<Trace>, RunOutcome<()>) {
    let mut sys = boot(board);
    let (mut recovery, mut endpoint) = (sys.slot(), sys.slot());
    let mut inspect = Inspect::trace(
        Trace {
            stop: Some(stop),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    let outcome = sys.run_neogeo_stoppable(
        &mut inspect,
        at(board, 8 * board.grid().field()),
        &mut recovery,
        &mut endpoint,
    );
    (sys, inspect, outcome)
}

#[test]
fn a_breakpoint_splits_restores_and_reaches_the_same_digest_on_both_cpus() {
    for board in BOARDS {
        for stop in [(MAIN, ONCE_PC), (SOUND, Z80_OUT_PC)] {
            let (mut sys, mut inspect, outcome) = stop_at(board, stop);
            let RunOutcome::Stopped { cut, stops } = outcome else {
                panic!("{board:?} {stop:?}: expected a stop, got {outcome:?}")
            };
            assert_eq!(cut.domain, board.domain());
            assert_eq!(stops[0].at, at(board, cut.edge - 1), "{board:?} {stop:?}");
            // The retained machine is the machine a plain run reaches at the cut.
            let mut straight = boot(board);
            run(&mut straight, cut.edge);
            assert_eq!(hash(&mut sys), hash(&mut straight), "{board:?} {stop:?}");

            // Split here, restore into a fresh machine and run both on.
            let mut scratch = sys.state_scratch();
            let mut image = vec![0; sys.neogeo_positional_size()];
            sys.save_neogeo_positional(&mut image, &mut scratch)
                .unwrap();
            let end = cut.edge + 3 * board.grid().field();
            inspect.resume.replace(&stops);
            let (mut recovery, mut endpoint) = (sys.slot(), sys.slot());
            assert_eq!(
                sys.run_neogeo_stoppable(
                    &mut inspect,
                    at(board, end),
                    &mut recovery,
                    &mut endpoint
                ),
                RunOutcome::Reached(at(board, end)),
                "{board:?} {stop:?}"
            );
            let mut fresh = boot(board);
            fresh.load_neogeo_positional(&image, &mut scratch).unwrap();
            assert_eq!(fresh.cut(), cut);
            run(&mut fresh, end);
            assert_eq!(hash(&mut fresh), hash(&mut sys), "{board:?} {stop:?}");
        }
    }
}

#[test]
fn a_file_round_trip_resumes_to_the_same_digest() {
    for board in BOARDS {
        let mut sys = boot(board);
        run(&mut sys, 2 * board.grid().field());
        let mut scratch = sys.state_scratch();
        let (size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = sys.save_neogeo_file(&mut file, &mut scratch).unwrap();
        file.truncate(len);
        let end = 3 * board.grid().field();
        run(&mut sys, end);
        let mut fresh = boot(board);
        fresh
            .load_neogeo_file(
                &file,
                &mut scratch,
                &mut top_state::file::Directory::new(64),
            )
            .unwrap();
        assert_eq!(fresh.cut(), at(board, 2 * board.grid().field()));
        run(&mut fresh, end);
        assert_eq!(hash(&mut fresh), hash(&mut sys), "{board:?}");
    }
}

#[test]
fn batched_play_matches_the_single_step_schedule_around_device_edges() {
    for board in BOARDS {
        let grid = board.grid();
        let mut cuts = vec![
            grid.output_pair() - 1,
            grid.output_pair(),
            grid.output_pair() + 1,
            grid.field() - 1,
            grid.field(),
            grid.field() + 1,
        ];
        let cpu = u64::from(grid.m68000().get());
        for edge in [2, 3, 5, 8, 13, 21] {
            cuts.push(edge * cpu);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut play = boot(board);
        let mut stepped = boot(board);
        for cut in cuts {
            run(&mut play, cut);
            let mut slot = stepped.slot();
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            assert_eq!(
                stepped.run_until(&mut trace, at(board, cut), &mut slot),
                RunOutcome::Reached(at(board, cut)),
                "{board:?} {cut}"
            );
            assert_eq!(hash(&mut play), hash(&mut stepped), "{board:?} {cut}");
        }
    }
}

/// Instruction count of the single-step schedule over one field. The batched
/// window retires the same instructions; time `batched_play_one_field` and
/// divide this count by each wall-clock duration.
#[test]
#[ignore = "gate measurement: print the single-step instruction count"]
fn instruction_count_single_step_one_field() {
    for board in BOARDS {
        let mut sys = boot(board);
        let end = board.grid().field();
        let mut inspect = Inspect::trace(crate::Silent, TableKind::Exact);
        let mut slot = sys.slot();
        assert_eq!(
            sys.run_until(&mut inspect, at(board, end), &mut slot),
            RunOutcome::Reached(at(board, end))
        );
        let steps = inspect.counters.masters[usize::from(MAIN)].steps
            + inspect.counters.masters[usize::from(SOUND)].steps;
        std::eprintln!(
            "single-step {board:?} steps={steps} ticks={end} hz={}",
            board.grid().ticks_per_second()
        );
    }
}

/// The batched Play window over the same field as the single-step count.
#[test]
#[ignore = "gate measurement: time this against the single-step count"]
fn batched_play_one_field() {
    for board in BOARDS {
        let mut sys = boot(board);
        run(&mut sys, board.grid().field());
        std::eprintln!(
            "batched {board:?} ticks={} hz={}",
            board.grid().field(),
            board.grid().ticks_per_second()
        );
    }
}

#[test]
fn play_and_an_observed_run_reach_the_same_digest() {
    for board in BOARDS {
        let end = 2 * board.grid().field() + 777;
        let mut played = boot(board);
        run(&mut played, end);
        let mut observed = boot(board);
        let mut slot = observed.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        assert_eq!(
            observed.run_until(&mut trace, at(board, end), &mut slot),
            RunOutcome::Reached(at(board, end))
        );
        assert!(!trace.obs.effects.is_empty());
        assert_eq!(hash(&mut played), hash(&mut observed), "{board:?}");
    }
}

#[test]
fn the_audio_pairs_follow_the_board_grid() {
    struct Pcm(u64);
    impl top_bus::av::AudioSink for Pcm {
        fn push(&mut self, batch: top_bus::av::PcmBatch<'_>) {
            self.0 += batch.frames.len() as u64;
        }
    }
    for board in BOARDS {
        let mut sys = boot(board);
        let mut slot = sys.slot();
        let mut pcm = Pcm(0);
        let end = 2 * board.grid().field();
        assert_eq!(
            sys.run_neogeo_with_audio(&mut Play, at(board, end), &mut slot, &mut pcm),
            RunOutcome::Reached(at(board, end))
        );
        assert_eq!(pcm.0, end.div_ceil(board.grid().output_pair()), "{board:?}");
    }
}

#[test]
fn the_bios_vectors_are_visible_until_the_latch_switches_them() {
    for board in BOARDS {
        let mut sys = boot(board);
        // The BIOS stack pointer and entry, under the overlay; the cartridge's
        // level-3 vector is hidden.
        assert_eq!(sys.neogeo_debug_main_byte(1), Some(0x10));
        assert_eq!(sys.neogeo_debug_main_byte(5), Some(0xc0));
        assert_eq!(sys.neogeo_debug_main_byte(0x6e), Some(0x00));
        run(&mut sys, board.grid().field());
        assert_eq!(sys.neogeo_debug_main_byte(1), Some(0x00));
        assert_eq!(sys.neogeo_debug_main_byte(0x6e), Some(0x02));
    }
}

/// A Z80 program that plays one ADPCM-B block through the YM2610 ports: the
/// manual's order (mask, start and end blocks, Delta-N `$8000`, level `$FF`,
/// both channels), then the start write, then a spin.
fn adpcm_b_program() -> Vec<u8> {
    let mut m = vec![0; 0x1_0000];
    let mut code = Vec::new();
    for (register, data) in [
        (0x1c, 0x00),
        (0x12, 0x00),
        (0x13, 0x00),
        (0x14, 0x00),
        (0x15, 0x00),
        (0x19, 0x00),
        (0x1a, 0x80),
        (0x1b, 0xff),
        (0x11, 0xc0),
        (0x10, 0x80),
    ] {
        // LD A,register; OUT (04),A; LD A,data; OUT (05),A
        code.extend_from_slice(&[0x3e, register, 0xd3, 0x04, 0x3e, data, 0xd3, 0x05]);
    }
    code.extend_from_slice(&[0x18, 0xfe]); // JR to itself
    m[..code.len()].copy_from_slice(&code);
    m
}

/// The lowest and highest frame the board mixes in two fields, and whether
/// every frame has equal channels.
fn adpcm_b_extremes(va: u8, vb: Option<u8>) -> (i16, i16, bool) {
    struct Extremes(i16, i16, bool);
    impl top_bus::av::AudioSink for Extremes {
        fn push(&mut self, batch: top_bus::av::PcmBatch<'_>) {
            for [left, right] in batch.frames {
                self.0 = self.0.min(*left).min(*right);
                self.1 = self.1.max(*left).max(*right);
                self.2 &= left == right;
            }
        }
    }
    let board = Board::Aes;
    let cartridge = Cartridge {
        m1: adpcm_b_program().into_boxed_slice(),
        va: vec![va; 256].into_boxed_slice(),
        vb: vb.map(|byte| vec![byte; 256].into_boxed_slice()),
        ..cartridge(true)
    };
    let mut sys =
        System::neogeo_boot(board, firmware(board), Some(cartridge), NonZeroU64::MIN).unwrap();
    let mut slot = sys.slot();
    let mut out = Extremes(0, 0, true);
    let end = 2 * board.grid().field();
    assert_eq!(
        sys.run_neogeo_with_audio(&mut Play, at(board, end), &mut slot, &mut out),
        RunOutcome::Reached(at(board, end))
    );
    (out.0, out.1, out.2)
}

/// I-NG-OPNB2: the Z80 reaches the ADPCM-B registers through the YM2610 ports,
/// the voice reads the B bus, and the frames carry it. A separate V-B region
/// plays its own bytes (positive `7` nibbles), a cartridge without one plays
/// the V-A bytes at the same addresses (negative `F` nibbles), and with neither
/// block present the board is silent.
#[test]
fn adpcm_b_plays_the_routed_bus_through_the_board_mix() {
    let (low, high, equal) = adpcm_b_extremes(0xff, Some(0x77));
    assert!(high > 10_000 && low >= 0 && equal, "{low} {high} {equal}");
    let (low, high, equal) = adpcm_b_extremes(0xff, None);
    assert!(low < -10_000 && high <= 0 && equal, "{low} {high} {equal}");
    // A bus that reads zero everywhere keeps the voice almost silent: the zero
    // nibble adds 15 at step 127 and the block is 511 nibbles, below 8,000.
    let (low, high, _) = adpcm_b_extremes(0x00, Some(0x00));
    assert!(low >= 0 && high < 8_000, "{low} {high}");
}

/// 512 KiB of S in which every tile of bank `n` holds nibble `n + 1`, and a C
/// image whose tile 1 has plane byte 0 of the left half's first row set.
fn banked_cartridge() -> Cartridge {
    let mut s = vec![0u8; 0x8_0000];
    for (bank, chunk) in s.chunks_exact_mut(0x2_0000).enumerate() {
        chunk.fill(0x11 * (u8::try_from(bank).unwrap() + 1));
    }
    let mut c = vec![0u8; 4 * 128];
    c[128 + 0x40] = 1;
    Cartridge {
        s: s.into_boxed_slice(),
        c: c.into_boxed_slice(),
        fix_bank: FixBank::PerTile,
        ..cartridge(false)
    }
}

#[test]
fn the_viewer_reads_the_fix_source_the_latch_selects() {
    let mut sys = System::neogeo_boot(
        Board::Mvs,
        firmware(Board::Mvs),
        Some(banked_cartridge()),
        NonZeroU64::MIN,
    )
    .unwrap();
    // The reset latch selects the board SFIX, which is never banked.
    assert_eq!(
        sys.neogeo_debug_fix_source(),
        (NeoGeoFixSource::Board, FixBank::None)
    );
    assert_eq!(sys.neogeo_debug_fix_tile(5, 3), [[0; 8]; 8]);
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::BoardFix).len(),
        0x2_0000
    );
    // A write to $3A001B selects the cartridge S ROM and its recipe type.
    tamper(&mut sys, |m| m.controls.regs.latch.write(0x3a_001b));
    assert_eq!(
        sys.neogeo_debug_fix_source(),
        (NeoGeoFixSource::Cartridge, FixBank::PerTile)
    );
    assert_eq!(sys.neogeo_debug_fix_bank(0, 2), 3, "no markers: bank 3");
    assert_eq!(sys.neogeo_debug_fix_tile(5, 3), [[4; 8]; 8]);
    assert_eq!(sys.neogeo_debug_fix_tile(5, 0), [[1; 8]; 8]);
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::CartridgeFix)
            .len(),
        0x8_0000
    );
    // C tile 1: left half, row 0, plane 0 bit 0 is pen 1 at pixel 0.
    let tile = sys.neogeo_debug_sprite_tile(1);
    assert_eq!((tile[0][0], tile[0][1], tile[1][0]), (1, 0, 0));
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::Sprites).len(),
        512
    );
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::Vram).len(),
        0x8800 * 2
    );
}

#[test]
fn an_aes_always_shows_the_cartridge_fix_source() {
    let sys = System::neogeo_boot(
        Board::Aes,
        firmware(Board::Aes),
        Some(banked_cartridge()),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(
        sys.neogeo_debug_fix_source(),
        (NeoGeoFixSource::Cartridge, FixBank::PerTile)
    );
    assert!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::BoardFix)
            .is_empty()
    );
}

#[test]
fn the_fix_bank_type_is_part_of_the_configuration_identity() {
    let identity = |banking| {
        System::neogeo_boot(
            Board::Mvs,
            firmware(Board::Mvs),
            Some(Cartridge {
                fix_bank: banking,
                ..banked_cartridge()
            }),
            NonZeroU64::MIN,
        )
        .unwrap()
        .neogeo_state_identity()
        .0
    };
    assert_ne!(identity(FixBank::None), identity(FixBank::PerTile));
    assert_ne!(identity(FixBank::PerLine), identity(FixBank::PerTile));
    assert_eq!(identity(FixBank::PerLine), identity(FixBank::PerLine));
}

// I-NG-MVS1: the cabinet devices. Programs are built word by word; every device
// is driven by the 68000 over the real bus, with no ROM, BIOS or dump.

/// A synthetic cartridge program: `code` at `$100`, then a spin loop. It never
/// lowers the interrupt mask and never kicks the watchdog, so a test runs it
/// for less than the watchdog period (eight fields).
fn program_cartridge(code: &[u16], z80: &[u8]) -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    for vector in [0x64, 0x68, 0x6c] {
        p[vector..vector + 4].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    }
    words(&mut p, 0x100, code);
    words(&mut p, 0x100 + 2 * code.len(), &[0x60fe]);
    Cartridge {
        p: p.into_boxed_slice(),
        m1: z80.to_vec().into_boxed_slice(),
        ..Cartridge::default()
    }
}

fn boot_program(
    board: Board,
    cabinet: &CabinetBoot,
    code: &[u16],
) -> Result<System<NeoGeo>, BootError> {
    let z80 = z80_program();
    System::neogeo_boot_cabinet(
        board,
        firmware_z80(board, &z80),
        Some(program_cartridge(code, &z80)),
        cabinet,
        NonZeroU64::MIN,
    )
}

fn halves(address: u32) -> [u16; 2] {
    [
        u16::try_from(address >> 16).unwrap(),
        u16::try_from(address & 0xffff).unwrap(),
    ]
}

/// A 68000 program under construction.
#[derive(Default)]
struct Code(Vec<u16>);

impl Code {
    /// `MOVE.B #byte,address.l`
    fn write_byte(&mut self, address: u32, byte: u8) {
        let [hi, lo] = halves(address);
        self.0.extend([0x13fc, u16::from(byte), hi, lo]);
    }

    /// `MOVE.W #word,address.l`
    fn write_word(&mut self, address: u32, word: u16) {
        let [hi, lo] = halves(address);
        self.0.extend([0x33fc, word, hi, lo]);
    }

    /// `MOVE.B source.l,destination.l`
    fn copy_byte(&mut self, source: u32, destination: u32) {
        let [shi, slo] = halves(source);
        let [dhi, dlo] = halves(destination);
        self.0.extend([0x13f9, shi, slo, dhi, dlo]);
    }

    /// `MOVE.W source.l,destination.l`
    fn copy_word(&mut self, source: u32, destination: u32) {
        let [shi, slo] = halves(source);
        let [dhi, dlo] = halves(destination);
        self.0.extend([0x33f9, shi, slo, dhi, dlo]);
    }

    fn rtc(&mut self, byte: u8) {
        self.write_byte(rtc::RTC_WRITE_PORT, byte);
    }

    fn rtc_clock(&mut self, data: bool) {
        let data = u8::from(data);
        self.rtc(data);
        self.rtc(data | rtc::RTC_CLK);
        self.rtc(data);
    }

    fn rtc_strobe(&mut self) {
        self.rtc(rtc::RTC_STB);
        self.rtc(0);
    }

    fn rtc_command(&mut self, code: u8) {
        for bit in 0..rtc::COMMAND_BITS {
            self.rtc_clock(code >> bit & 1 != 0);
        }
        self.rtc_strobe();
    }

    /// The BIOS write sequence: shift mode, 48 record bits, command 2.
    fn rtc_set_time(&mut self, calendar: Calendar) {
        self.rtc_command(rtc::CMD_REGISTER_SHIFT);
        let record = calendar.to_record();
        for bit in 0..rtc::SHIFT_REGISTER_BITS {
            self.rtc_clock(record >> bit & 1 != 0);
        }
        self.rtc_command_bits_without_strobe(rtc::CMD_TIME_SET);
        self.rtc_strobe();
    }

    fn rtc_command_bits_without_strobe(&mut self, code: u8) {
        for bit in 0..rtc::COMMAND_BITS {
            self.rtc_clock(code >> bit & 1 != 0);
        }
    }

    /// The BIOS read sequence, storing each sampled `320001` byte at
    /// `$100100 + bit`.
    fn rtc_read_time(&mut self) {
        self.rtc_command(rtc::CMD_TIME_READ);
        self.rtc_command(rtc::CMD_REGISTER_SHIFT);
        for bit in 0..rtc::SHIFT_REGISTER_BITS {
            self.copy_byte(rtc::RTC_READ_PORT, 0x10_0100 + bit);
            self.rtc_clock(false);
        }
    }
}

fn a_time() -> Calendar {
    Calendar {
        year: 26,
        month: 12,
        weekday: 5,
        day: 18,
        hour: 9,
        minute: 30,
        second: 15,
    }
}

/// The record a program sampled from DATA OUT, from the work RAM bytes.
fn sampled_record(sys: &System<NeoGeo>) -> u64 {
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    (0..rtc::SHIFT_REGISTER_BITS as usize).fold(0, |record, bit| {
        record | u64::from(work[0x100 + bit] >> 7) << bit
    })
}

/// Only the read sequence: it shows the seed's time.
fn rtc_read_program() -> Vec<u16> {
    let mut code = Code::default();
    code.rtc_read_time();
    code.0
}

fn rtc_program() -> Vec<u16> {
    let mut code = Code::default();
    code.rtc_set_time(a_time());
    code.rtc_read_time();
    code.0
}

fn seeded() -> CabinetBoot {
    CabinetBoot {
        rtc: Upd4990a::start(
            Calendar {
                year: 26,
                month: 1,
                weekday: 4,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            },
            12_345,
        ),
        ..CabinetBoot::default()
    }
}

#[test]
fn the_68000_sets_and_reads_the_calendar_over_the_serial_port() {
    let mut sys = boot_program(Board::Mvs, &seeded(), &rtc_program()).unwrap();
    run(&mut sys, Board::Mvs.grid().field());
    assert_eq!(sampled_record(&sys), a_time().to_record());
    let chip = sys.neogeo_rtc().unwrap();
    assert_eq!(chip.calendar(), a_time());
    assert_eq!(chip.mode(), rtc::Mode::Shift);
    // The read released the hold; the divider then counts from the release.
    assert!(!chip.held());
}

#[test]
fn the_calendar_pins_reach_the_68000_on_bits_6_and_7_of_the_coin_byte() {
    let mut code = Code::default();
    code.copy_byte(rtc::RTC_READ_PORT, 0x10_0400);
    code.rtc_command(rtc::CMD_REGISTER_HOLD);
    code.copy_byte(rtc::RTC_READ_PORT, 0x10_0401);
    let mut sys = boot_program(Board::Mvs, &CabinetBoot::default(), &code.0).unwrap();
    run(&mut sys, Board::Mvs.grid().field());
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    // Before any command TP is low. A hold selects the 64 Hz pulse, high first.
    assert_eq!(work[0x400] & rtc::RTC_TP, 0);
    assert_eq!(work[0x401] & rtc::RTC_TP, rtc::RTC_TP);
    // The 1 Hz output is in its first half either way.
    assert_eq!(work[0x401] & rtc::RTC_DATA_OUT, rtc::RTC_DATA_OUT);
    // The coin and service bits are idle high.
    assert_eq!(work[0x401] & 0x3f, 0x3f);
}

#[test]
fn a_save_in_the_middle_of_an_rtc_serial_transfer_restores_to_the_same_future() {
    let board = Board::Mvs;
    let boot = || boot_program(board, &seeded(), &rtc_program()).unwrap();
    let mut sys = boot();
    let end = board.grid().field();
    // Step until the chip is shifting a record in: shift mode, some bits clocked.
    let mut cut = 0;
    loop {
        cut += 4_000;
        assert!(cut < end, "the transfer never started");
        run(&mut sys, cut);
        let chip = sys.neogeo_rtc().unwrap();
        if chip.mode() == rtc::Mode::Shift && chip.shift_register() != 0 && !chip.held() {
            break;
        }
    }
    let mut scratch = sys.state_scratch();
    let mut image = vec![0; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut image, &mut scratch)
        .unwrap();
    let (size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = sys.save_neogeo_file(&mut file, &mut scratch).unwrap();
    file.truncate(len);
    run(&mut sys, end);
    assert_eq!(sampled_record(&sys), a_time().to_record());

    let mut positional = boot();
    positional
        .load_neogeo_positional(&image, &mut scratch)
        .unwrap();
    assert_eq!(positional.cut(), at(board, cut));
    run(&mut positional, end);
    assert_eq!(hash(&mut positional), hash(&mut sys));
    assert_eq!(positional.neogeo_rtc(), sys.neogeo_rtc());

    let mut from_file = boot();
    from_file
        .load_neogeo_file(
            &file,
            &mut scratch,
            &mut top_state::file::Directory::new(64),
        )
        .unwrap();
    run(&mut from_file, end);
    assert_eq!(hash(&mut from_file), hash(&mut sys));
    assert_eq!(sampled_record(&from_file), a_time().to_record());
}

/// The recorded file is of the code before `NGRT` v2, from a kept cabinet: its
/// identity has the byte 2 and its calendar chunk is v1. Do not write it again.
#[test]
fn a_state_of_a_kept_cabinet_from_before_the_date_write_count_continues() {
    let field = Board::Mvs.grid().field();
    let boot = || boot_program(Board::Mvs, &seeded(), &rtc_read_program()).unwrap();
    let mut old = boot();
    let mut scratch = old.state_scratch();
    old.load_neogeo_file(
        include_bytes!("../../tests/fixtures/neogeo-mvs-kept-cabinet-epoch-9.topstate"),
        &mut scratch,
        &mut top_state::file::Directory::new(64),
    )
    .unwrap();
    assert_eq!(old.cut(), at(Board::Mvs, field / 2));
    let mut straight = boot();
    run(&mut straight, field / 2);
    assert_eq!(hash(&mut old), hash(&mut straight));
    run(&mut old, field * 2);
    run(&mut straight, field * 2);
    assert_eq!(hash(&mut old), hash(&mut straight));
    assert_eq!(sampled_record(&old), seeded().rtc.calendar().to_record());
}

#[test]
fn an_rtc_replay_from_a_sealed_seed_is_bit_identical_and_the_seed_matters() {
    let board = Board::Mvs;
    let end = board.grid().field() * 2;
    let play = |boot: &CabinetBoot| {
        let mut sys = boot_program(board, boot, &rtc_read_program()).unwrap();
        run(&mut sys, end);
        sys
    };
    let (mut a, mut b) = (play(&seeded()), play(&seeded()));
    assert_eq!(hash(&mut a), hash(&mut b));
    assert_eq!(a.neogeo_rtc(), b.neogeo_rtc());
    assert_eq!(a.neogeo_cabinet_seal(), b.neogeo_cabinet_seal());
    // The seal carries what a movie header needs.
    let seal = a.neogeo_cabinet_seal().unwrap();
    assert_eq!(seal.rtc, seeded().rtc);
    assert_eq!(sampled_record(&a), seeded().rtc.calendar().to_record());
    // A different divider phase is a different start and a different state.
    let other = CabinetBoot {
        rtc: Upd4990a::start(Calendar::MIN, 12_345),
        ..seeded()
    };
    let mut c = play(&other);
    assert_ne!(hash(&mut a), hash(&mut c));
    // An observed run of the same seed reaches the same digest as a played one.
    let mut observed = boot_program(board, &seeded(), &rtc_read_program()).unwrap();
    let mut slot = observed.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    assert_eq!(
        observed.run_until(&mut trace, at(board, end), &mut slot),
        RunOutcome::Reached(at(board, end))
    );
    assert_eq!(hash(&mut observed), hash(&mut a));
}

#[test]
fn the_backup_ram_is_write_protected_by_q6_mirrored_and_kept_across_a_reset() {
    let board = Board::Mvs;
    let mut code = Code::default();
    code.copy_byte(0xd0_0010, 0x10_0200); // reads the old byte
    code.write_byte(0xd0_0010, 0xa5); // protected: ignored
    code.copy_byte(0xd0_0010, 0x10_0201);
    code.write_byte(0x3a_001d, 0); // Q6 set: writable
    code.write_byte(0xd0_0010, 0xa5);
    code.copy_byte(0xd0_0010, 0x10_0202);
    code.write_word(0xd0_0012, 0x1234); // both lanes
    code.copy_byte(0xd1_0012, 0x10_0203); // through the 64 KiB mirror
    code.copy_byte(0xd0_0040, 0x10_0204); // the initial image
    let mut image = vec![0; 0x1_0000];
    image[0x40] = 0x77;
    let cabinet = CabinetBoot {
        backup: Some(image.clone().into_boxed_slice()),
        ..CabinetBoot::default()
    };
    let mut sys = boot_program(board, &cabinet, &code.0).unwrap();
    assert_eq!(sys.neogeo_backup().unwrap()[0x40], 0x77);
    run(&mut sys, board.grid().field());
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    assert_eq!(work[0x200], 0, "a fresh image reads zero");
    assert_eq!(work[0x201], 0, "Q6 clear: the write was ignored");
    assert_eq!(work[0x202], 0xa5);
    assert_eq!(work[0x203], 0x12);
    assert_eq!(work[0x204], 0x77);
    let backup = sys.neogeo_backup().unwrap();
    assert_eq!(
        (backup[0x10], backup[0x12], backup[0x13]),
        (0xa5, 0x12, 0x34)
    );
    assert_eq!(sys.neogeo_debug_main_byte(0xd0_0010), Some(0xa5));
    assert_eq!(sys.neogeo_debug_main_byte(0xdf_0010), Some(0xa5));
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::Backup),
        sys.neogeo_backup().unwrap()
    );
    let seal = sys.neogeo_cabinet_seal().unwrap();
    assert_eq!(seal.backup_sha256, digest(&image));

    // A host reset runs the program again: it reads the byte the first run kept.
    sys.submit_neogeo(at(board, board.grid().field() + 1_000), Input::Reset)
        .unwrap();
    run(&mut sys, 2 * board.grid().field());
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    assert_eq!(work[0x200], 0xa5, "the backup RAM survived the reset");
}

#[test]
fn the_backup_ram_exists_on_the_mvs_only_and_the_boot_inputs_must_fit() {
    let aes = boot(Board::Aes);
    assert_eq!(aes.neogeo_backup(), None);
    assert_eq!(aes.neogeo_cabinet_seal(), None);
    assert_eq!(aes.neogeo_rtc(), None);
    assert_eq!(
        aes.neogeo_debug_memory(NeoGeoDebugMemory::Backup),
        &[] as &[u8]
    );
    assert_eq!(aes.neogeo_debug_main_byte(0xd0_0000), None);
    let wrong_size = CabinetBoot {
        backup: Some(vec![0; 0x8000].into_boxed_slice()),
        ..CabinetBoot::default()
    };
    assert!(matches!(
        boot_program(Board::Mvs, &wrong_size, &[]),
        Err(BootError::Cabinet)
    ));
    let image = CabinetBoot {
        backup: Some(vec![0; 0x1_0000].into_boxed_slice()),
        ..CabinetBoot::default()
    };
    assert!(matches!(
        boot_program(Board::Aes, &image, &[]),
        Err(BootError::Cabinet)
    ));
    let mut midway = Upd4990a::inert();
    midway.write(0, 77);
    let not_a_start = CabinetBoot {
        rtc: midway,
        ..CabinetBoot::default()
    };
    assert!(matches!(
        boot_program(Board::Mvs, &not_a_start, &[]),
        Err(BootError::Cabinet)
    ));
}

#[test]
fn coin_counters_count_pulses_and_lockouts_follow_their_addresses() {
    let board = Board::Mvs;
    let mut code = Code::default();
    for write in [0x38_00e1, 0x38_0061, 0x38_00e1, 0x38_00e3, 0x38_0065] {
        code.write_byte(write, 0xff);
    }
    let mut sys = boot_program(board, &CabinetBoot::default(), &code.0).unwrap();
    assert!(
        sys.neogeo_cabinet().unwrap().locked_out(0),
        "locked at power-on"
    );
    run(&mut sys, board.grid().field());
    let cabinet = sys.neogeo_cabinet().unwrap();
    assert_eq!((cabinet.count(0), cabinet.count(1)), (2, 1));
    assert!(cabinet.coil(0) && cabinet.coil(1));
    assert!(!cabinet.locked_out(0), "released by 380065");
    assert!(cabinet.locked_out(1));
    // A word write to the output range acts on nothing (SYS quirk 20).
    let mut word = Code::default();
    word.write_word(0x38_00e0, 0xffff);
    let mut sys = boot_program(board, &CabinetBoot::default(), &word.0).unwrap();
    run(&mut sys, board.grid().field());
    assert_eq!(sys.neogeo_cabinet().unwrap().count(0), 0);
    // The AES has no outputs.
    assert_eq!(boot(Board::Aes).neogeo_cabinet(), None);
}

#[test]
fn coins_service_test_and_the_live_dips_are_levels_on_the_bus() {
    let board = Board::Mvs;
    let cabinet = CabinetBoot {
        fit: Fit::JAMMA,
        dips: 0xbf,
        ..CabinetBoot::default()
    };
    let mut sys = boot_program(board, &cabinet, &[]).unwrap();
    assert_eq!(sys.neogeo_debug_main_byte(0x30_0001), Some(0xbf));
    assert_eq!(
        sys.neogeo_debug_main_byte(0x30_0081).map(|b| b >> 7),
        Some(1)
    );
    let grid = board.grid();
    let tick = grid.field();
    sys.submit_neogeo(at(board, tick), Input::Coins(0b1111))
        .unwrap();
    sys.submit_neogeo(at(board, tick), Input::Service(true))
        .unwrap();
    sys.submit_neogeo(at(board, tick), Input::Test(true))
        .unwrap();
    sys.submit_neogeo(at(board, tick), Input::Dips(0x3f))
        .unwrap();
    // Free play and freeze are live; a boot-class switch is not.
    assert_eq!(
        sys.submit_neogeo(at(board, tick), Input::Dips(0xbe)),
        Err(SubmitError::Invalid)
    );
    run(&mut sys, tick + 1);
    // Coins 1 and 2 and service are active; JAMMA wires no coins 3 and 4.
    assert_eq!(
        sys.neogeo_debug_main_byte(0x32_0001).map(|b| b & 0x1f),
        Some(0x18)
    );
    assert_eq!(
        sys.neogeo_debug_main_byte(0x30_0081).map(|b| b >> 7),
        Some(0)
    );
    assert_eq!(sys.neogeo_debug_main_byte(0x30_0001), Some(0x3f));
    // The same inputs on an MVS-edge board show all four coins.
    let mut edge = boot_program(board, &CabinetBoot::default(), &[]).unwrap();
    edge.submit_neogeo(at(board, tick), Input::Coins(0b1111))
        .unwrap();
    run(&mut edge, tick + 1);
    assert_eq!(
        edge.neogeo_debug_main_byte(0x32_0001).map(|b| b & 0x1f),
        Some(0x04)
    );
    // The AES has no DIPs.
    let mut aes = boot(Board::Aes);
    assert_eq!(
        aes.submit_neogeo(at(Board::Aes, 5), Input::Dips(0xff)),
        Err(SubmitError::Invalid)
    );
}

#[test]
fn a_boot_class_dip_and_the_cabinet_wiring_are_identity_and_the_seed_is_not() {
    let identity = |cabinet: &CabinetBoot| {
        boot_program(Board::Mvs, cabinet, &[])
            .unwrap()
            .neogeo_state_identity()
            .0
    };
    let base = CabinetBoot::default();
    let live = CabinetBoot {
        dips: 0x3f,
        ..CabinetBoot::default()
    };
    let boot_class = CabinetBoot {
        dips: 0xfe,
        ..CabinetBoot::default()
    };
    let wiring = CabinetBoot {
        fit: Fit::JAMMA_NO_LOCKOUT,
        ..CabinetBoot::default()
    };
    assert_eq!(
        identity(&base),
        identity(&live),
        "live DIPs are not identity"
    );
    assert_ne!(identity(&base), identity(&boot_class));
    assert_ne!(identity(&base), identity(&wiring));
    let reseeded = CabinetBoot {
        rtc: Upd4990a::start(Calendar::MIN, 99),
        backup: Some(vec![1; 0x1_0000].into_boxed_slice()),
        ..CabinetBoot::default()
    };
    assert_eq!(
        identity(&base),
        identity(&reseeded),
        "the seed and the initial backup are boot inputs"
    );
}

/// The synthetic Z80 of the self-test handshake: announce ready, enable NMIs and
/// answer every command with its complement.
fn handshake_z80() -> Vec<u8> {
    let mut m = vec![0; 0x1_0000];
    // LD A,1; OUT (0C),A; LD A,0; OUT (08),A; HALT; JR -3
    m[..11].copy_from_slice(&[
        0x3e, 0x01, 0xd3, 0x0c, 0x3e, 0x00, 0xd3, 0x08, 0x76, 0x18, 0xfd,
    ]);
    // NMI: IN A,(00); CPL; OUT (0C),A; RETN
    m[0x66..0x6d].copy_from_slice(&[0xdb, 0x00, 0x2f, 0xd3, 0x0c, 0xed, 0x45]);
    m
}

#[test]
fn the_z80_self_test_handshake_completes_on_both_boards() {
    // The 68000 waits for the Z80's ready byte, sends a command, waits for its
    // complement and keeps it.
    let mut code: Vec<u16> = vec![
        0x1039, 0x0032, 0x0000, // MOVE.B $320000.l,D0
        0x0c00, 0x0001, // CMPI.B #1,D0
        0x66f4, // BNE.S back
    ];
    code.extend([0x13fc, 0x0003, 0x0032, 0x0000]); // MOVE.B #3,$320000.l
    code.extend([
        0x1039, 0x0032, 0x0000, 0x0c00, 0x00fc, 0x66f4, // wait for the reply $FC
        0x13c0, 0x0010, 0x0300, // MOVE.B D0,$100300.l
    ]);
    for board in BOARDS {
        let z80 = handshake_z80();
        let mut sys = System::neogeo_boot(
            board,
            firmware_z80(board, &z80),
            Some(program_cartridge(&code, &z80)),
            NonZeroU64::MIN,
        )
        .unwrap();
        run(&mut sys, 2 * board.grid().field());
        let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
        assert_eq!(work[0x300], 0xfc, "{board:?}: the Z80 answered the command");
        assert!(!sys.machine().controls.regs.link.pending(), "{board:?}");
    }
}

// I-NG-PROT1: PRO-CT0, KOF98 header overlay, and Metal Slug X serial protection.
// Every test drives the fitted device over the real 68000 bus with synthetic
// code and checks mid-sequence reset, Positional save/restore, and the debugger
// banks/protection panel model.

fn protection_firmware_entry(board: Board, entry: u32) -> Firmware {
    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let [ehi, elo] = halves(entry);
    words(
        &mut bios,
        0x100,
        &[
            0x5279, 0x0010, 0x0004, // ADDQ.W #1,$100004.l
            0x13fc, 0x0000, 0x003a, 0x0013, // MOVE.B #0,$3A0013.l (cartridge vectors)
            0x4ef9, ehi, elo, // JMP entry.l
        ],
    );
    let (sm1, sfix) = if board.has_system_pair() {
        (
            Some(z80_program().into_boxed_slice()),
            Some(vec![0; 0x2_0000].into_boxed_slice()),
        )
    } else {
        (None, None)
    };
    Firmware::new(
        board,
        bios.into_boxed_slice(),
        sm1,
        sfix,
        vec![0; 0x1_0000].into_boxed_slice(),
    )
    .unwrap()
}

fn protection_cartridge(
    p_len: usize,
    entry: usize,
    code: &[u16],
    protection: ProtectionKind,
    mslugx_workram_hack: MslugxWorkRamHack,
) -> Cartridge {
    let mut p = vec![0; p_len];
    for vector in [0x64, 0x68, 0x6c] {
        p[vector..vector + 4].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    }
    words(&mut p, entry, code);
    words(&mut p, entry + 2 * code.len(), &[0x60fe]);
    Cartridge {
        p: p.into_boxed_slice(),
        m1: z80_program().into_boxed_slice(),
        protection,
        mslugx_workram_hack,
        ..Cartridge::default()
    }
}

#[test]
fn pro_ct0_answers_challenges_over_the_bus_and_survives_restore() {
    let board = Board::Mvs;
    let mut code = Code::default();
    // Challenge 1: $256782 / $1234 -> $F0, $5A, $36, $01 with H=0 shifts.
    code.write_word(0x25_6782, 0x1234);
    code.copy_word(0x20_0000, 0x10_0200); // $00F0
    code.copy_word(0x23_6004, 0x10_0202); // EVEN=1 nibble swap -> $000F
    code.write_byte(0x25_5551, 0x00); // shift H=0
    code.copy_word(0x20_0000, 0x10_0204); // $005A
    code.write_byte(0x25_5551, 0x00); // shift H=0
    code.copy_word(0x20_0000, 0x10_0206); // $0036
    code.write_byte(0x25_5551, 0x00); // shift H=0
    code.copy_word(0x20_0000, 0x10_0208); // $0001
    // Challenge 2: $233332 / $3333 -> $00, $00, $FF, $FF with H=1 shifts.
    code.write_word(0x23_3332, 0x3333);
    code.copy_word(0x23_6008, 0x10_0210); // $0000
    code.write_byte(0x23_6009, 0x00); // shift H=1
    code.copy_word(0x23_6008, 0x10_0212); // $0000
    code.write_byte(0x23_6009, 0x00); // shift H=1
    code.copy_word(0x23_6008, 0x10_0214); // $00FF
    code.write_byte(0x23_6009, 0x00); // shift H=1
    code.copy_word(0x23_6008, 0x10_0216); // $00FF

    let make = || {
        let cart = protection_cartridge(
            0x10_0000,
            0x100,
            &code.0,
            ProtectionKind::ProCt0,
            MslugxWorkRamHack::Enabled,
        );
        System::neogeo_boot(board, firmware(board), Some(cart), NonZeroU64::MIN).unwrap()
    };

    let mut sys = make();
    let end = board.grid().field();
    let mut cut = 0;
    loop {
        cut += 1_000;
        assert!(cut < end, "PRO-CT0 sequence never reached midpoint");
        run(&mut sys, cut);
        if work_word(&sys, 0x204) == 0x005a && work_word(&sys, 0x206) == 0 {
            break;
        }
    }
    let mid_view = sys.neogeo_debug_banks_protection();
    assert!(matches!(
        mid_view.protection,
        NeoGeoProtectionView::ProCt0 { shift_register, .. } if shift_register != 0
    ));

    let mut scratch = sys.state_scratch();
    let mut image = vec![0; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut image, &mut scratch)
        .unwrap();
    run(&mut sys, end);
    assert_eq!(work_word(&sys, 0x200), 0x00f0);
    assert_eq!(work_word(&sys, 0x202), 0x000f);
    assert_eq!(work_word(&sys, 0x204), 0x005a);
    assert_eq!(work_word(&sys, 0x206), 0x0036);
    assert_eq!(work_word(&sys, 0x208), 0x0001);
    assert_eq!(work_word(&sys, 0x210), 0x0000);
    assert_eq!(work_word(&sys, 0x212), 0x0000);
    assert_eq!(work_word(&sys, 0x214), 0x00ff);
    assert_eq!(work_word(&sys, 0x216), 0x00ff);

    let mut restored = make();
    restored
        .load_neogeo_positional(&image, &mut scratch)
        .unwrap();
    assert_eq!(restored.neogeo_debug_banks_protection(), mid_view);
    run(&mut restored, end);
    assert_eq!(hash(&mut restored), hash(&mut sys));
}

#[test]
fn pro_ct0_shift_register_survives_soft_reset() {
    let board = Board::Mvs;
    let mut probe_code = Code::default();
    probe_code.copy_word(0x20_0000, 0x10_0220); // observe pre-reset value
    // Byte write with LOAD=1 duplicates $55 across both data lanes -> $5555.
    probe_code.write_byte(0x25_5552, 0x55); // load $FF00_FF00 (first byte $FF)
    let cart = protection_cartridge(
        0x10_0000,
        0x100,
        &probe_code.0,
        ProtectionKind::ProCt0,
        MslugxWorkRamHack::Enabled,
    );
    let mut reset_sys =
        System::neogeo_boot(board, firmware(board), Some(cart), NonZeroU64::MIN).unwrap();
    let end = board.grid().field();
    run(&mut reset_sys, end);
    assert_eq!(work_word(&reset_sys, 0x220), 0x0000, "zero at power-on");
    reset_sys
        .submit_neogeo(at(board, end + 1_000), Input::Reset)
        .unwrap();
    run(&mut reset_sys, 2 * end);
    assert_eq!(
        work_word(&reset_sys, 0x220),
        0x00ff,
        "PRO-CT0 shift register survives soft reset (U-2435)"
    );
}

fn kof98_overlay_machine(board: Board) -> System<NeoGeo> {
    let mut code = Code::default();
    code.copy_word(0x00_0100, 0x10_0200);
    code.copy_word(0x00_0102, 0x10_0202);
    // Byte write and unrecognized word writes are ignored (quirk 37).
    code.write_byte(0x20_aaaa, 0x90);
    code.write_word(0x20_aaaa, 0x00aa);
    code.copy_word(0x00_0100, 0x10_0204);
    // Select Challenge ($0090) -> $00C2, $00FD.
    code.write_word(0x20_aaaa, 0x0090);
    code.copy_word(0x00_0100, 0x10_0206);
    code.copy_word(0x00_0102, 0x10_0208);
    // Select Header ($00F0) -> "NEO-" ($4E45, $4F2D).
    code.write_word(0x20_aaaa, 0x00f0);
    code.copy_word(0x00_0100, 0x10_020a);
    code.copy_word(0x00_0102, 0x10_020c);
    // Plain bank latch at $2FFFF0 remains active (quirk 38).
    code.write_word(0x2f_fff0, 0x0001);
    code.copy_byte(0x20_0000, 0x10_020e);

    let mut cart = protection_cartridge(
        0x30_0000,
        0x300,
        &code.0,
        ProtectionKind::Kof98Overlay,
        MslugxWorkRamHack::Enabled,
    );
    cart.p[0x100..0x104].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
    cart.p[0x10_0000] = 0xaa;
    cart.p[0x20_0000] = 0xbb;
    System::neogeo_boot(
        board,
        protection_firmware_entry(board, 0x300),
        Some(cart),
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn kof98_overlay_switches_header_over_the_bus_and_keeps_plain_banking() {
    let board = Board::Aes;
    let mut sys = kof98_overlay_machine(board);
    let end = board.grid().field();
    let mut cut = 0;
    loop {
        cut += 200_000;
        assert!(cut < end, "KOF98 overlay never entered Challenge state");
        run(&mut sys, cut);
        if sys.neogeo_debug_banks_protection().protection
            == (NeoGeoProtectionView::Kof98Overlay {
                state: Kof98OverlayState::Challenge,
            })
        {
            break;
        }
    }
    assert_eq!(sys.neogeo_debug_main_byte(0x00_0100), Some(0x00));
    assert_eq!(sys.neogeo_debug_main_byte(0x00_0101), Some(0xc2));

    let mut scratch = sys.state_scratch();
    let mut image = vec![0; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut image, &mut scratch)
        .unwrap();
    run(&mut sys, end);

    assert_eq!(work_word(&sys, 0x200), 0x1234);
    assert_eq!(work_word(&sys, 0x202), 0x5678);
    assert_eq!(work_word(&sys, 0x204), 0x1234);
    assert_eq!(work_word(&sys, 0x206), 0x00c2);
    assert_eq!(work_word(&sys, 0x208), 0x00fd);
    assert_eq!(work_word(&sys, 0x20a), 0x4e45);
    assert_eq!(work_word(&sys, 0x20c), 0x4f2d);
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::Work)[0x20e],
        0xbb
    );
    let end_view = sys.neogeo_debug_banks_protection();
    assert_eq!(end_view.p_bank, 1);
    assert_eq!(end_view.p_bank_base, 0x20_0000);
    assert_eq!(
        end_view.protection,
        NeoGeoProtectionView::Kof98Overlay {
            state: Kof98OverlayState::Header,
        }
    );

    let mut restored = kof98_overlay_machine(board);
    restored
        .load_neogeo_positional(&image, &mut scratch)
        .unwrap();
    run(&mut restored, end);
    assert_eq!(hash(&mut restored), hash(&mut sys));

    // Soft reset keeps the Header overlay active (U-2434).
    sys.submit_neogeo(at(board, end + 100_000), Input::Reset)
        .unwrap();
    run(&mut sys, 2 * end);
    assert_eq!(work_word(&sys, 0x200), 0x4e45);
    assert_eq!(work_word(&sys, 0x202), 0x4f2d);
}

fn mslugx_serial_machine(board: Board, hack: MslugxWorkRamHack) -> System<NeoGeo> {
    let mut code = Code::default();
    code.write_word(0x2f_ffe2, 0x0001);
    code.copy_word(0x2f_ffe8, 0x10_0200); // bit 0 -> 1
    code.copy_word(0x2f_ffe8, 0x10_0202); // bit 1 -> 0
    code.copy_word(0x2f_ffe8, 0x10_0204); // bit 2 -> 1
    code.copy_word(0x2f_ffe8, 0x10_0206); // bit 3 -> 1
    code.write_word(0x10_02f0, 0x0001); // midpoint sentinel
    code.copy_word(0x2f_ffe0, 0x10_0208); // bit 4 -> 0 (full-range decode, quirk 46)
    code.copy_word(0x2f_ffe0, 0x10_020a); // bit 5 -> 0
    code.copy_word(0x2f_ffe0, 0x10_020c); // bit 6 -> 1
    code.copy_word(0x2f_ffe0, 0x10_020e); // bit 7 -> 0
    // Build command $0FFF and test HACK-0028 reading work RAM $10F00A.
    code.write_word(0x2f_ffe0, 0x0000);
    code.write_word(0x2f_ffe2, 0x0f0f);
    code.write_word(0x2f_ffe4, 0x00f0);
    code.write_word(0x10_f00a, 0x0003); // s = 3 -> index 2 (bit 5 of 0b1011_0010 = 1)
    code.copy_word(0x2f_ffe8, 0x10_0210);
    // Plain bank latch at $2FFFF0 remains active (quirk 48).
    code.write_word(0x2f_fff0, 0x0001);
    code.copy_byte(0x20_0000, 0x10_0212);

    let mut cart = protection_cartridge(
        0x30_0000,
        0x100,
        &code.0,
        ProtectionKind::MslugxSerial,
        hack,
    );
    cart.p[MslugxSerial::STREAM_BASE] = 0b1011_0010;
    cart.p[0x10_0000] = 0xaa;
    cart.p[0x20_0000] = 0xbb;
    System::neogeo_boot(board, firmware(board), Some(cart), NonZeroU64::MIN).unwrap()
}

#[test]
fn mslugx_serial_streams_bits_gates_hack_0028_and_survives_restore() {
    let board = Board::Mvs;
    let mut sys = mslugx_serial_machine(board, MslugxWorkRamHack::Enabled);
    let end = board.grid().field();
    let mut cut = 0;
    loop {
        cut += 1_000;
        assert!(cut < end, "MslugxSerial sequence never reached midpoint");
        run(&mut sys, cut);
        if work_word(&sys, 0x2f0) == 1 && work_word(&sys, 0x20c) == 0 {
            break;
        }
    }
    let before_peek = sys.neogeo_debug_banks_protection();
    assert!(matches!(
        before_peek.protection,
        NeoGeoProtectionView::MslugxSerial {
            command: 0x0001,
            counter,
            ..
        } if (4..8).contains(&counter)
    ));
    assert_eq!(sys.neogeo_debug_main_byte(0x2f_ffe8), None);
    assert_eq!(sys.neogeo_debug_banks_protection(), before_peek);

    let mut scratch = sys.state_scratch();
    let mut image = vec![0; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut image, &mut scratch)
        .unwrap();
    run(&mut sys, end);

    let bits: Vec<u16> = (0..8).map(|i| work_word(&sys, 0x200 + 2 * i)).collect();
    assert_eq!(bits, vec![1, 0, 1, 1, 0, 0, 1, 0]);
    assert_eq!(work_word(&sys, 0x210), 1);
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::Work)[0x212],
        0xbb
    );
    assert_eq!(
        sys.neogeo_debug_banks_protection().protection,
        NeoGeoProtectionView::MslugxSerial {
            command: 0x0fff,
            counter: 8,
            workram_hack_enabled: true,
            workram_hack_fired: true,
        }
    );

    let mut restored = mslugx_serial_machine(board, MslugxWorkRamHack::Enabled);
    restored
        .load_neogeo_positional(&image, &mut scratch)
        .unwrap();
    run(&mut restored, end);
    assert_eq!(hash(&mut restored), hash(&mut sys));

    let mut strict = mslugx_serial_machine(board, MslugxWorkRamHack::Disabled);
    run(&mut strict, end);
    assert_eq!(work_word(&strict, 0x210), 0);
    assert_eq!(
        strict.neogeo_debug_banks_protection().protection,
        NeoGeoProtectionView::MslugxSerial {
            command: 0x0fff,
            counter: 8,
            workram_hack_enabled: false,
            workram_hack_fired: false,
        }
    );
    assert_ne!(
        sys.neogeo_state_identity().0,
        strict.neogeo_state_identity().0,
        "HACK-0028 policy is part of machine identity"
    );
}

#[test]
fn mslugx_serial_state_survives_soft_reset() {
    let board = Board::Mvs;
    let mut reset_code = Code::default();
    reset_code.write_word(0x2f_ffe2, 0x0001);
    reset_code.copy_word(0x2f_ffe8, 0x10_0220); // advances counter by 1 on each boot
    let mut cart = protection_cartridge(
        0x20_0000,
        0x100,
        &reset_code.0,
        ProtectionKind::MslugxSerial,
        MslugxWorkRamHack::Enabled,
    );
    cart.p[MslugxSerial::STREAM_BASE] = 0b1000_0000; // bit 0 = 1, bit 1 = 0
    let mut reset_sys =
        System::neogeo_boot(board, firmware(board), Some(cart), NonZeroU64::MIN).unwrap();
    let end = board.grid().field();
    run(&mut reset_sys, end);
    assert_eq!(work_word(&reset_sys, 0x220), 1);
    reset_sys
        .submit_neogeo(at(board, end + 1_000), Input::Reset)
        .unwrap();
    run(&mut reset_sys, 2 * end);
    assert_eq!(
        work_word(&reset_sys, 0x220),
        0,
        "counter continued from 1 across soft reset (U-2436)"
    );
}

#[test]
fn sma_id_rng_banks_plain_latch_reset_and_restore_over_the_bus() {
    let board = Board::Mvs;
    let mut code = Code::default();
    // ID register word and byte reads ($2FE446 / $2FE447 -> $9A37, $9A, $37).
    code.copy_word(0x2f_e446, 0x10_0200);
    code.copy_byte(0x2f_e446, 0x10_0202);
    code.copy_byte(0x2f_e447, 0x10_0203);
    // RNG word reads from reset seed $2345 -> $2345, then $468A; byte reads advance once each.
    code.copy_word(0x2f_fff8, 0x10_0204);
    code.copy_word(0x2f_fffa, 0x10_0206);
    code.copy_byte(0x2f_fff8, 0x10_0208); // high byte of $8D14 -> new $1A29
    code.copy_byte(0x2f_fffb, 0x10_0209); // low byte of $1A29 -> new $3452
    // Byte write to kof99 bank register ($2FFFF0) is ignored (quirk 26).
    code.write_byte(0x2f_fff1, 0xff);
    code.copy_byte(0x20_0000, 0x10_020a); // still bank 0 ($100000 marker = 0x10)
    // Word write selecting kof99 bank index 1 (bit 14 -> $200000 marker = 0x20).
    code.write_word(0x2f_fff0, 1 << 14);
    code.copy_byte(0x20_0000, 0x10_020b);
    // Plain latch write at $2FFFF4 selects plain bank 2 ($300000 marker = 0x30, quirk 28).
    code.write_word(0x2f_fff4, 0x0002);
    code.copy_byte(0x20_0000, 0x10_020c);
    // Word write to SMA bank register clears plain-latch override and picks index 32 ($698000 marker = 0x69).
    code.write_word(0x2f_fff0, 1 << 5);
    code.copy_byte(0x20_0000, 0x10_020d);

    let make = || {
        let mut cart = protection_cartridge(
            0x90_0000,
            0x100,
            &code.0,
            ProtectionKind::SmaKof99,
            MslugxWorkRamHack::Enabled,
        );
        let p = &mut cart.p;
        p[0x10_0000] = 0x10;
        p[0x20_0000] = 0x20;
        p[0x30_0000] = 0x30;
        p[0x69_8000] = 0x69;
        System::neogeo_boot(board, firmware(board), Some(cart), NonZeroU64::MIN).unwrap()
    };

    let mut sys = make();
    // Side-effect-free peeks: ID returns $9A/$37, RNG returns None.
    assert_eq!(sys.neogeo_debug_main_byte(0x2f_e446), Some(0x9a));
    assert_eq!(sys.neogeo_debug_main_byte(0x2f_e447), Some(0x37));
    assert_eq!(sys.neogeo_debug_main_byte(0x2f_fff8), None);
    assert_eq!(sys.neogeo_debug_main_byte(0x2f_fffa), None);

    let end = board.grid().field();
    let mut cut = 0;
    loop {
        cut += 1_000;
        assert!(cut < end, "SMA sequence never reached midpoint");
        run(&mut sys, cut);
        if work_word(&sys, 0x204) == 0x2345 && work_word(&sys, 0x206) == 0 {
            break;
        }
    }
    let mid_view = sys.neogeo_debug_banks_protection();
    // Or-pattern: the cut can fall before ($468A) or after ($8D14) the second
    // RNG read instruction fetches from $2FFFFA before storing to $100206.
    assert!(matches!(
        mid_view.protection,
        NeoGeoProtectionView::Sma {
            variant: SmaVariant::Kof99,
            rng: 0x468a | 0x8d14,
            bank_index: 0,
            bank_base: 0x10_0000,
            plain_latch_active: false,
        }
    ));

    let mut scratch = sys.state_scratch();
    let mut image = vec![0; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut image, &mut scratch)
        .unwrap();
    run(&mut sys, end);
    assert_eq!(work_word(&sys, 0x200), 0x9a37);
    assert_eq!(work_word(&sys, 0x202), 0x9a37);
    assert_eq!(work_word(&sys, 0x204), 0x2345);
    assert_eq!(work_word(&sys, 0x206), 0x468a);
    assert_eq!(work_word(&sys, 0x208), 0x8d29);
    assert_eq!(work_word(&sys, 0x20a), 0x1020);
    assert_eq!(work_word(&sys, 0x20c), 0x3069);

    let mut restored = make();
    restored
        .load_neogeo_positional(&image, &mut scratch)
        .unwrap();
    assert_eq!(restored.neogeo_debug_banks_protection(), mid_view);
    run(&mut restored, end);
    assert_eq!(hash(&mut restored), hash(&mut sys));

    // Soft reset restores RNG to $2345, bank index to 0, and clears plain latch (quirk 27).
    restored
        .submit_neogeo(at(board, end + 1_000), Input::Reset)
        .unwrap();
    run(&mut restored, 2 * end);
    assert_eq!(work_word(&restored, 0x204), 0x2345);
    assert_eq!(work_word(&restored, 0x20a), 0x1020);
    assert_eq!(work_word(&restored, 0x20c), 0x3069);
}

#[test]
fn sma_garou_rng_at_2ffff0_and_mslug3_no_rng() {
    let board = Board::Mvs;
    // Garou: read at $2FFFF0 returns RNG ($2345) and never changes the bank (quirk 29).
    let mut garou_code = Code::default();
    garou_code.write_word(0x2f_ffc0, 1 << 5); // garou index 1 -> $200000 marker
    garou_code.copy_word(0x2f_fff0, 0x10_0200); // RNG read at $2FFFF0
    garou_code.copy_byte(0x20_0000, 0x10_0202); // bank still index 1 ($200000)
    let mut garou_cart = protection_cartridge(
        0x90_0000,
        0x100,
        &garou_code.0,
        ProtectionKind::SmaGarou,
        MslugxWorkRamHack::Enabled,
    );
    garou_cart.p[0x20_0000] = 0x22;
    let mut garou_sys =
        System::neogeo_boot(board, firmware(board), Some(garou_cart), NonZeroU64::MIN).unwrap();
    run(&mut garou_sys, board.grid().field());
    assert_eq!(work_word(&garou_sys, 0x200), 0x2345);
    assert_eq!(work_word(&garou_sys, 0x202) >> 8, 0x22);

    // Metal Slug 3: no RNG addresses, so reads at $2FFFF8/$2FFFFA return banked P ROM.
    let mut ms3_code = Code::default();
    ms3_code.copy_word(0x2f_fff8, 0x10_0200);
    let mut ms3_cart = protection_cartridge(
        0x90_0000,
        0x100,
        &ms3_code.0,
        ProtectionKind::SmaMslug3,
        MslugxWorkRamHack::Enabled,
    );
    ms3_cart.p[0x1f_fff8..0x1f_fffa].copy_from_slice(&0xcafe_u16.to_be_bytes());
    let mut ms3_sys =
        System::neogeo_boot(board, firmware(board), Some(ms3_cart), NonZeroU64::MIN).unwrap();
    assert_eq!(ms3_sys.neogeo_debug_main_byte(0x2f_fff8), Some(0xca));
    run(&mut ms3_sys, board.grid().field());
    assert_eq!(work_word(&ms3_sys, 0x200), 0xcafe);
}

#[test]
fn protection_device_choice_is_part_of_configuration_identity() {
    let id = |protection| {
        let cart = Cartridge {
            p: vec![0; 0x10_0000].into_boxed_slice(),
            m1: z80_program().into_boxed_slice(),
            protection,
            ..Cartridge::default()
        };
        System::neogeo_boot(
            Board::Mvs,
            firmware(Board::Mvs),
            Some(cart),
            NonZeroU64::MIN,
        )
        .unwrap()
        .neogeo_state_identity()
        .0
    };
    let all = [
        id(ProtectionKind::None),
        id(ProtectionKind::ProCt0),
        id(ProtectionKind::Kof98Overlay),
        id(ProtectionKind::MslugxSerial),
        id(ProtectionKind::Pvc),
        id(ProtectionKind::SmaKof99),
        id(ProtectionKind::SmaGarou),
        id(ProtectionKind::SmaGarouh),
        id(ProtectionKind::SmaMslug3),
        id(ProtectionKind::SmaMslug3a),
        id(ProtectionKind::SmaKof2000),
    ];
    for i in 0..all.len() {
        for j in (i + 1)..all.len() {
            assert_ne!(all[i], all[j], "identity collision at ({i}, {j})");
        }
    }
}

#[test]
fn pvc_ram_colour_conversion_banking_and_restore_mid_operation() {
    let board = Board::Mvs;
    let mut code = Code::default();
    // Unpack Neo Geo palette word $FABC -> G=$17, B=$19, dark=1, R=$15.
    code.write_word(0x2f_ffe0, 0xfabc);
    code.copy_word(0x2f_ffe2, 0x10_0200); // $1719
    code.copy_word(0x2f_ffe4, 0x10_0202); // $0115
    // Copy unpacked fields to pack inputs (with ignored high bits) and trigger pack.
    code.write_byte(0x2f_ffe8, 0x17 | 0xe0);
    code.write_byte(0x2f_ffe9, 0x19 | 0xe0);
    code.write_byte(0x2f_ffea, 0x01 | 0xfe);
    code.write_byte(0x2f_ffeb, 0x15 | 0xe0);
    code.copy_word(0x2f_ffec, 0x10_0204); // $FABC
    // Trigger on $2FFFF0 (clearing bit 0), then write $8200 to $2FFFF2 (reading
    // pre-modification hi=$82 -> bank_base=$920000 out of bounds, then clearing bit 7).
    code.write_byte(0x2f_fff0, 0x01);
    code.write_word(0x2f_fff2, 0x8200);
    code.copy_byte(0x2f_fff0, 0x10_0206); // $00 (bit 0 cleared)
    code.copy_byte(0x2f_fff1, 0x10_0207); // $A0
    code.copy_byte(0x2f_fff2, 0x10_0208); // $02 (bit 7 cleared)
    code.copy_byte(0x20_0000, 0x10_0209); // out of bounds ($920000 >= 2 MiB) -> $00
    // Re-trigger via $2FFFFF using masked RAM values ($02, $00, $00 -> $120000).
    code.write_byte(0x2f_ffff, 0x00);
    code.copy_word(0x20_0000, 0x10_020a); // $BEEF from P[$120000]

    let make = || {
        let mut cart = protection_cartridge(
            0x20_0000,
            0x100,
            &code.0,
            ProtectionKind::Pvc,
            MslugxWorkRamHack::Enabled,
        );
        cart.p[0x12_0000..0x12_0002].copy_from_slice(&[0xbe, 0xef]);
        System::neogeo_boot(board, firmware(board), Some(cart), NonZeroU64::MIN).unwrap()
    };

    let mut sys = make();
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::PvcRam).len(),
        PvcDevice::RAM_BYTES
    );
    assert_eq!(
        boot(Board::Aes)
            .neogeo_debug_memory(NeoGeoDebugMemory::PvcRam)
            .len(),
        0
    );

    let end = board.grid().field();
    let mut cut = 0;
    loop {
        cut += 1_000;
        assert!(cut < end, "PVC sequence never reached midpoint");
        run(&mut sys, cut);
        if work_word(&sys, 0x204) == 0xfabc && work_word(&sys, 0x20a) == 0 {
            break;
        }
    }
    let mid_view = sys.neogeo_debug_banks_protection();
    assert!(matches!(
        mid_view.protection,
        NeoGeoProtectionView::Pvc {
            pack_output: 0xfabc,
            ..
        }
    ));

    let mut scratch = sys.state_scratch();
    let mut image = vec![0; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut image, &mut scratch)
        .unwrap();
    run(&mut sys, end);
    assert_eq!(work_word(&sys, 0x200), 0x1719);
    assert_eq!(work_word(&sys, 0x202), 0x0115);
    assert_eq!(work_word(&sys, 0x204), 0xfabc);
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    assert_eq!(&work[0x206..0x20a], &[0x00, 0xa0, 0x02, 0x00]);
    assert_eq!(work_word(&sys, 0x20a), 0xbeef);
    let final_view = sys.neogeo_debug_banks_protection();
    assert_eq!(final_view.p_bank_base, 0x12_0000);
    assert!(matches!(
        final_view.protection,
        NeoGeoProtectionView::Pvc {
            bank_base: 0x12_0000,
            bank_regs: [0x00, 0xa0, 0x02, 0x00],
            ..
        }
    ));

    let mut restored = make();
    restored
        .load_neogeo_positional(&image, &mut scratch)
        .unwrap();
    run(&mut restored, end);
    assert_eq!(hash(&mut restored), hash(&mut sys));
    assert_eq!(work_word(&restored, 0x20a), 0xbeef);
    assert_eq!(
        restored.neogeo_debug_memory(NeoGeoDebugMemory::PvcRam),
        sys.neogeo_debug_memory(NeoGeoDebugMemory::PvcRam)
    );
}

// I-NG-CARD1: the 2 KiB JEIDA memory card on both AES and MVS.

fn boot_program_with_card(
    board: Board,
    cabinet: &CabinetBoot,
    card: &CardBoot,
    code: &[u16],
) -> Result<System<NeoGeo>, BootError> {
    let z80 = z80_program();
    System::neogeo_boot_with(
        board,
        firmware_z80(board, &z80),
        Some(program_cartridge(code, &z80)),
        cabinet,
        card,
        NonZeroU64::MIN,
    )
}

#[test]
fn card_unlock_byte_lanes_and_register_select() {
    let mut code = Code::default();
    // Power-on: Q4=0 (attribute/register space -> FFFF), Q2=0 Q3=0 (locked).
    code.copy_word(0x80_0020, 0x10_0200);
    code.write_word(0x80_0000, 0x1234); // locked: ignored
    // Release lock 2 (Q3=1) while Q4 is still 0: writes still land (quirk 5, U-2458).
    code.write_byte(0x3a_0017, 0);
    code.write_word(0x80_0000, 0x1234); // word write -> stores low byte $34
    code.write_byte(0x80_0002, 0x56); // even-byte write -> /UDS asserted, stores $56
    code.write_byte(0x80_0003, 0x78); // odd-byte write -> ignored (U-2457)
    // Engage lock 1 (Q2=1), then clear Q2 (lock 1 released) and clear Q3 (lock 2 engaged): writes blocked.
    code.write_byte(0x3a_0015, 0);
    code.write_word(0x80_0004, 0x00aa);
    code.write_byte(0x3a_0005, 0);
    code.write_byte(0x3a_0007, 0);
    code.write_word(0x80_0004, 0x00bb);
    // Select normal space (Q4=1): word reads return FF00 | card byte; byte reads FF.
    code.write_byte(0x3a_0019, 0);
    code.copy_word(0x80_0000, 0x10_0202);
    code.copy_word(0x80_0002, 0x10_0204);
    code.copy_word(0x80_0004, 0x10_0206);
    code.copy_word(0x80_0020, 0x10_0208);
    code.copy_byte(0x80_0000, 0x10_020e);
    code.copy_byte(0x80_0001, 0x10_020f);

    let mut initial = vec![0u8; board::MEMCARD_BYTES];
    initial[0x10] = 0x7a;
    for board in BOARDS {
        let boot = CardBoot {
            inserted: true,
            write_protected: false,
            image: Some(initial.clone().into_boxed_slice()),
        };
        let mut sys =
            boot_program_with_card(board, &CabinetBoot::default(), &boot, &code.0).unwrap();
        run(&mut sys, board.grid().field());
        assert_eq!(work_word(&sys, 0x200), 0xffff, "{board:?}: Q4=0 reads FFFF");
        assert_eq!(
            work_word(&sys, 0x202),
            0xff34,
            "{board:?}: word write low lane"
        );
        assert_eq!(
            work_word(&sys, 0x204),
            0xff56,
            "{board:?}: even-byte write, odd ignored"
        );
        assert_eq!(
            work_word(&sys, 0x206),
            0xff00,
            "{board:?}: locked writes ignored"
        );
        assert_eq!(
            work_word(&sys, 0x208),
            0xff7a,
            "{board:?}: initial card byte"
        );
        let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
        assert_eq!(work[0x20e], 0xff, "{board:?}: even-byte read returns FF");
        assert_eq!(work[0x20f], 0xff, "{board:?}: odd-byte read returns FF");
        assert_eq!(
            &sys.neogeo_card_bytes()[..3],
            &[0x34, 0x56, 0x00],
            "{board:?}"
        );
        assert_eq!(
            sys.neogeo_debug_memory(NeoGeoDebugMemory::Card),
            sys.neogeo_card_bytes()
        );
        assert_eq!(sys.neogeo_debug_main_byte(0x80_0000), Some(0xff));
        assert_eq!(sys.neogeo_debug_main_byte(0x80_0001), Some(0xff));
    }
}

#[test]
fn card_mirror_bank_register_and_reset_survival() {
    let mut code = Code::default();
    code.write_byte(0x3a_0017, 0); // Q3=1 unlock
    code.write_byte(0x3a_0019, 0); // Q4=1 normal
    code.write_word(0x80_0000, 0x0034);
    code.copy_word(0x80_1000, 0x10_020a); // first 4 KiB mirror
    code.copy_word(0xbf_fffe, 0x10_020c); // last word of 4 MiB window -> byte 0x7ff
    // Card bank register 380011: odd-byte write latches 3 bits; word write ignored;
    // 2 KiB card ignores the upper address bits (quirk 6, U-2458).
    code.write_byte(card::CARD_BANK_PORT, 0xfd);
    code.write_word(0x38_0010, 0x0002);
    code.copy_word(0x80_0000, 0x10_0210);

    let mut initial = vec![0u8; board::MEMCARD_BYTES];
    initial[0x7ff] = 0xc3;
    for board in BOARDS {
        let boot = CardBoot {
            inserted: true,
            write_protected: false,
            image: Some(initial.clone().into_boxed_slice()),
        };
        let mut sys =
            boot_program_with_card(board, &CabinetBoot::default(), &boot, &code.0).unwrap();
        let field = board.grid().field();
        run(&mut sys, field);
        assert_eq!(work_word(&sys, 0x20a), 0xff34, "{board:?}: 4 KiB mirror");
        assert_eq!(work_word(&sys, 0x20c), 0xffc3, "{board:?}: top mirror");
        assert_eq!(
            work_word(&sys, 0x210),
            0xff34,
            "{board:?}: bank keeps 2 KiB image"
        );
        assert_eq!(sys.neogeo_card().bank(), 5, "{board:?}");

        // A warm reset clears the 380011 bank latch and keeps card presence and bytes.
        let reset_at = field + 1_000;
        sys.submit_neogeo(at(board, reset_at), Input::Reset)
            .unwrap();
        run(&mut sys, reset_at + 1);
        assert_eq!(sys.neogeo_card().bank(), 0, "{board:?}: reset clears bank");
        assert!(sys.neogeo_card().inserted(), "{board:?}: reset keeps card");
        assert_eq!(
            sys.neogeo_card_bytes()[0],
            0x34,
            "{board:?}: reset keeps bytes"
        );
        assert_eq!(sys.neogeo_card_bytes()[0x7ff], 0xc3, "{board:?}");
    }
}

/// Covers status B detect/write-protect bits and runtime eject/reinsert
/// without a reset (`single-source (FBNeo)` write-protect bit, U-2460).
#[test]
fn card_status_b_and_eject_reinsert_preserve_bytes() {
    let mut loop_code = Code::default();
    loop_code.write_byte(0x3a_0017, 0); // Q3=1 unlock
    loop_code.write_byte(0x3a_0019, 0); // Q4=1 normal
    loop_code.write_word(0x80_0000, 0x0033);
    loop_code.copy_word(0x80_0000, 0x10_0200); // 5 words (10 bytes)
    loop_code.0.push(0x60f4); // BRA.S -12 back to copy_word

    for board in BOARDS {
        let mut sys =
            boot_program_with_card(board, &CabinetBoot::default(), &CardBoot::default(), &[])
                .unwrap();
        let status_card = |sys: &System<NeoGeo>| {
            sys.neogeo_debug_main_byte(card::CARD_STATUS_PORT).unwrap() & card::CARD_STATUS_ABSENT
        };
        assert_eq!(status_card(&sys), card::CARD_STATUS_ABSENT, "{board:?}");
        sys.submit_neogeo(at(board, 100), Input::CardWriteProtect(true))
            .unwrap();
        run(&mut sys, 101);
        assert_eq!(status_card(&sys), card::CARD_STATUS_ABSENT, "{board:?}");
        sys.submit_neogeo(at(board, 200), Input::CardInserted(true))
            .unwrap();
        run(&mut sys, 201);
        assert_eq!(status_card(&sys), card::CARD_WRITE_PROTECT, "{board:?}");
        sys.submit_neogeo(at(board, 300), Input::CardWriteProtect(false))
            .unwrap();
        run(&mut sys, 301);
        assert_eq!(status_card(&sys), 0, "{board:?}");
        sys.submit_neogeo(at(board, 400), Input::CardInserted(false))
            .unwrap();
        run(&mut sys, 401);
        assert_eq!(status_card(&sys), card::CARD_STATUS_ABSENT, "{board:?}");

        let inserted = CardBoot {
            inserted: true,
            write_protected: false,
            image: None,
        };
        let mut s = boot_program_with_card(board, &CabinetBoot::default(), &inserted, &loop_code.0)
            .unwrap();
        let field = board.grid().field();
        run(&mut s, field);
        assert_eq!(work_word(&s, 0x200), 0xff33, "{board:?}: inserted");
        s.submit_neogeo(at(board, field), Input::CardInserted(false))
            .unwrap();
        run(&mut s, 2 * field);
        assert_eq!(work_word(&s, 0x200), 0xffff, "{board:?}: ejected");
        assert_eq!(s.neogeo_card_bytes()[0], 0x33, "{board:?}: bytes kept");
        s.submit_neogeo(at(board, 2 * field), Input::CardInserted(true))
            .unwrap();
        run(&mut s, 3 * field);
        assert_eq!(work_word(&s, 0x200), 0xff33, "{board:?}: reinserted");
    }
}

/// Covers the ADR-0021 `t-1` / `t` / `t+1` tie boundaries for card eject and
/// write-protect blocking (`single-source (FBNeo)`, U-2460) on both boards.
#[test]
fn card_insert_eject_and_write_protect_tie_boundaries() {
    let mut initial = vec![0u8; board::MEMCARD_BYTES];
    initial[0] = 0x5a;
    let mut read_code = Code::default();
    read_code.write_byte(0x3a_0019, 0); // Q4=1 normal space
    read_code.copy_word(0x80_0000, 0x10_0200);
    let mut write_code = Code::default();
    write_code.write_byte(0x3a_0017, 0); // Q3=1 unlock
    write_code.write_word(0x80_0000, 0x00a5);

    for board in BOARDS {
        let end = board.grid().field();
        let inserted = CardBoot {
            inserted: true,
            write_protected: false,
            image: Some(initial.clone().into_boxed_slice()),
        };
        let (_, t_read) = card_cycle_span(board, &inserted, &read_code.0, top_bus::Class::Sample);
        for (edge, expected) in [(t_read - 1, 0xffff), (t_read, 0xffff), (t_read + 1, 0xff5a)] {
            let mut s =
                boot_program_with_card(board, &CabinetBoot::default(), &inserted, &read_code.0)
                    .unwrap();
            s.submit_neogeo(at(board, edge), Input::CardInserted(false))
                .unwrap();
            run(&mut s, end);
            assert_eq!(work_word(&s, 0x200), expected, "{board:?}: eject at {edge}");
            assert!(!s.neogeo_card().inserted());
            assert_eq!(s.neogeo_card_bytes()[0], 0x5a);
        }

        let blank = CardBoot {
            inserted: true,
            write_protected: false,
            image: None,
        };
        let (_, t_write) = card_cycle_span(board, &blank, &write_code.0, top_bus::Class::Change);
        for event in [Input::CardWriteProtect(true), Input::CardInserted(false)] {
            for (edge, expected) in [(t_write - 1, 0x00), (t_write, 0x00), (t_write + 1, 0xa5)] {
                let mut s =
                    boot_program_with_card(board, &CabinetBoot::default(), &blank, &write_code.0)
                        .unwrap();
                s.submit_neogeo(at(board, edge), event).unwrap();
                run(&mut s, end);
                assert_eq!(
                    s.neogeo_card_bytes()[0],
                    expected,
                    "{board:?}: {event:?} at {edge} vs write at {t_write}"
                );
            }
        }
    }
}

fn card_cycle_span(
    board: Board,
    card: &CardBoot,
    code: &[u16],
    class: top_bus::Class,
) -> (u64, u64) {
    let end = board.grid().field();
    let mut sys = boot_program_with_card(board, &CabinetBoot::default(), card, code).unwrap();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    assert_eq!(
        sys.run_until(&mut trace, at(board, end), &mut sys.slot()),
        RunOutcome::Reached(at(board, end))
    );
    let apply = trace
        .obs
        .effects
        .iter()
        .find(|e| e.addr == 0x80_0000 && e.class == class)
        .expect("card effect");
    let grant = trace
        .obs
        .grants
        .iter()
        .find(|g| g.master == MAIN && g.end == Some(apply.at))
        .expect("card grant");
    (grant.grant.edge, apply.at.edge)
}

#[test]
fn card_accesses_carry_two_extra_wait_cycles_and_answer_ok() {
    let mut code = Code::default();
    code.write_byte(0x3a_0017, 0); // Q3=1 unlock
    code.write_byte(0x3a_0019, 0); // Q4=1 normal
    code.write_word(0x80_0000, 0x005a);
    code.copy_word(0x80_0000, 0x10_0200);

    for board in BOARDS {
        let m68k = u64::from(board.grid().m68000().get());
        let end = board.grid().field();
        for inserted in [true, false] {
            let boot = CardBoot {
                inserted,
                write_protected: false,
                image: None,
            };
            let mut sys =
                boot_program_with_card(board, &CabinetBoot::default(), &boot, &code.0).unwrap();
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            assert_eq!(
                sys.run_until(&mut trace, at(board, end), &mut sys.slot()),
                RunOutcome::Reached(at(board, end))
            );
            let cycle_ticks = |addr: u32, class: top_bus::Class| {
                let apply = trace
                    .obs
                    .effects
                    .iter()
                    .find(|e| e.addr == addr && e.class == class)
                    .expect("bus effect");
                assert_eq!(apply.status, top_bus::CycleStatus::Ok);
                let grant = trace
                    .obs
                    .grants
                    .iter()
                    .find(|g| g.master == MAIN && g.end == Some(apply.at))
                    .expect("matching reservation");
                apply.at.edge - grant.grant.edge
            };
            assert_eq!(
                cycle_ticks(0x80_0000, top_bus::Class::Change),
                6 * m68k,
                "{board:?} inserted={inserted}: card write = 4 + 2 wait cycles"
            );
            assert_eq!(
                cycle_ticks(0x80_0000, top_bus::Class::Sample),
                6 * m68k,
                "{board:?} inserted={inserted}: card read = 4 + 2 wait cycles"
            );
            assert_eq!(
                cycle_ticks(0x10_0200, top_bus::Class::Change),
                4 * m68k,
                "{board:?} inserted={inserted}: work RAM write = 4 cycles"
            );
        }
    }
}

fn card_rw_program() -> Vec<u16> {
    let mut code = Code::default();
    code.write_byte(0x3a_0017, 0); // Q3=1 unlock
    code.write_byte(0x3a_0019, 0); // Q4=1 normal
    code.write_word(0x80_0000, 0x00a5);
    code.copy_word(0x80_0000, 0x10_0200);
    code.0
}

#[test]
fn restore_with_a_card_operation_in_flight_reproduces_the_same_future() {
    let code = card_rw_program();
    let inserted = CardBoot {
        inserted: true,
        write_protected: false,
        image: None,
    };

    for board in BOARDS {
        let m68k = u64::from(board.grid().m68000().get());
        let end = board.grid().field();
        let build = |card: &CardBoot| {
            boot_program_with_card(board, &CabinetBoot::default(), card, &code).unwrap()
        };
        let (write_grant, write_effect) =
            card_cycle_span(board, &inserted, &code, top_bus::Class::Change);
        let (read_grant, read_effect) =
            card_cycle_span(board, &inserted, &code, top_bus::Class::Sample);
        assert_eq!(write_effect - write_grant, 6 * m68k);
        assert_eq!(read_effect - read_grant, 6 * m68k);

        for (label, cut, expected_effect, is_write) in [
            ("write", write_grant + 3 * m68k, write_effect, true),
            ("read", read_grant + 3 * m68k, read_effect, false),
        ] {
            let mut sys = build(&inserted);
            run(&mut sys, cut);
            let record = sys.machine().controls.records[0];
            assert_eq!(
                record.phase(),
                top_bus::RecordPhase::Granted,
                "{board:?} {label}"
            );
            assert_eq!(record.req().addr, 0x80_0000, "{board:?} {label}");
            assert_eq!(record.charged(), 6, "{board:?} {label}");
            assert_eq!(
                record.pending_effect(),
                Some(expected_effect),
                "{board:?} {label}"
            );
            if is_write {
                assert_eq!(sys.neogeo_card_bytes()[0], 0, "write still in flight");
            } else {
                assert_eq!(work_word(&sys, 0x200), 0, "read still in flight");
            }

            let mut scratch = sys.state_scratch();
            let mut image = vec![0; sys.neogeo_positional_size()];
            sys.save_neogeo_positional(&mut image, &mut scratch)
                .unwrap();
            let (size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
            let mut file = vec![0; size];
            let len = sys.save_neogeo_file(&mut file, &mut scratch).unwrap();
            file.truncate(len);

            run(&mut sys, end);
            assert_eq!(sys.neogeo_card_bytes()[0], 0xa5, "{board:?} {label}");
            assert_eq!(work_word(&sys, 0x200), 0xffa5, "{board:?} {label}");

            let mut positional = build(&CardBoot::default());
            positional
                .load_neogeo_positional(&image, &mut scratch)
                .unwrap();
            assert_eq!(positional.cut(), at(board, cut));
            assert!(positional.neogeo_card().inserted());
            run(&mut positional, end);
            assert_eq!(
                hash(&mut positional),
                hash(&mut sys),
                "{board:?} {label} pos"
            );

            let mut from_file = build(&CardBoot::default());
            from_file
                .load_neogeo_file(
                    &file,
                    &mut scratch,
                    &mut top_state::file::Directory::new(64),
                )
                .unwrap();
            assert_eq!(from_file.cut(), at(board, cut));
            run(&mut from_file, end);
            assert_eq!(
                hash(&mut from_file),
                hash(&mut sys),
                "{board:?} {label} file"
            );
        }
    }
}

#[test]
fn restore_mid_card_write_with_queued_write_protect_reproduces_block() {
    let code = card_rw_program();
    let inserted = CardBoot {
        inserted: true,
        write_protected: false,
        image: None,
    };

    for board in BOARDS {
        let m68k = u64::from(board.grid().m68000().get());
        let end = board.grid().field();
        let build = |card: &CardBoot| {
            boot_program_with_card(board, &CabinetBoot::default(), card, &code).unwrap()
        };
        let (write_grant, write_effect) =
            card_cycle_span(board, &inserted, &code, top_bus::Class::Change);
        let cut = write_grant + 3 * m68k;

        let mut sys = build(&inserted);
        sys.submit_neogeo(at(board, write_effect), Input::CardWriteProtect(true))
            .unwrap();
        run(&mut sys, cut);
        let mut scratch = sys.state_scratch();
        let (size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = sys.save_neogeo_file(&mut file, &mut scratch).unwrap();
        run(&mut sys, end);
        assert_eq!(sys.neogeo_card_bytes()[0], 0, "{board:?}: WP blocked write");
        assert_eq!(work_word(&sys, 0x200), 0xff00, "{board:?}");

        let mut restored = build(&CardBoot::default());
        restored
            .load_neogeo_file(
                &file[..len],
                &mut scratch,
                &mut top_state::file::Directory::new(64),
            )
            .unwrap();
        run(&mut restored, end);
        assert_eq!(hash(&mut restored), hash(&mut sys), "{board:?}");
        assert_eq!(restored.neogeo_card_bytes()[0], 0);
        assert!(restored.neogeo_card().write_protected());
    }
}

#[test]
fn card_boot_validation_seal_and_foreign_grid_rejection() {
    for board in BOARDS {
        let foreign = match board {
            Board::Mvs => Board::Aes,
            Board::Aes => Board::Mvs,
        };
        for bad_len in [1024, 4096] {
            let bad = CardBoot {
                inserted: true,
                write_protected: false,
                image: Some(vec![0; bad_len].into_boxed_slice()),
            };
            assert!(
                matches!(
                    boot_program_with_card(board, &CabinetBoot::default(), &bad, &[]),
                    Err(BootError::Card)
                ),
                "{board:?} len={bad_len}"
            );
        }

        let mut default_sys =
            boot_program_with_card(board, &CabinetBoot::default(), &CardBoot::default(), &[])
                .unwrap();
        assert_eq!(
            default_sys.neogeo_card_seal(),
            CardSeal {
                inserted: false,
                write_protected: false,
                image_sha256: digest(&[0; board::MEMCARD_BYTES]),
            }
        );

        let image = vec![0x3c; board::MEMCARD_BYTES];
        let custom = CardBoot {
            inserted: true,
            write_protected: true,
            image: Some(image.clone().into_boxed_slice()),
        };
        let custom_sys =
            boot_program_with_card(board, &CabinetBoot::default(), &custom, &[]).unwrap();
        assert_eq!(
            custom_sys.neogeo_card_seal(),
            CardSeal {
                inserted: true,
                write_protected: true,
                image_sha256: digest(&image),
            }
        );
        assert_eq!(
            default_sys.neogeo_state_identity().0,
            custom_sys.neogeo_state_identity().0,
            "{board:?}: card boot inputs are not machine identity"
        );

        // Foreign grid rejected at card input submission.
        for input in [Input::CardInserted(true), Input::CardWriteProtect(true)] {
            assert_eq!(
                default_sys.submit_neogeo(at(foreign, 1_000), input),
                Err(SubmitError::Invalid),
                "{board:?} {input:?}"
            );
        }
    }
}

// I-NG-LINK1 (#1063): cartridge multi-play link window no-partner stub.
// Contract: `single-source (FBNeo)` (S-NG-MVS quirks 26 and 28, U-2428).

fn firmware_entry(board: Board, entry: u32, z80: &[u8]) -> Firmware {
    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let [hi, lo] = halves(entry);
    words(
        &mut bios,
        0x100,
        &[
            0x5279, 0x0010, 0x0004, // ADDQ.W #1,$100004.l
            0x13fc, 0x0000, 0x003a, 0x0013, // MOVE.B #0,$3A0013.l (cartridge vectors)
            0x4ef9, hi, lo, // JMP entry.l
        ],
    );
    let (sm1, sfix) = if board.has_system_pair() {
        (
            Some(z80.to_vec().into_boxed_slice()),
            Some(vec![0; 0x2_0000].into_boxed_slice()),
        )
    } else {
        (None, None)
    };
    Firmware::new(
        board,
        bios.into_boxed_slice(),
        sm1,
        sfix,
        vec![0; 0x1_0000].into_boxed_slice(),
    )
    .unwrap()
}

/// A synthetic 2 MiB P cartridge with optional `"NEO-GEO"` + NGH header at
/// `$100..$10A`, program at `$200`, and sentinel bank-0 bytes `[0xA5, 0x5A,
/// 0x12, 0x34]` at P offset `$100000` (`$200000..$200003` in the 68000 map).
fn link_cartridge(ngh: Option<u16>, code: &[u16], z80: &[u8]) -> Cartridge {
    let mut p = vec![0; 0x20_0000];
    if let Some(ngh) = ngh {
        p[0x100..0x107].copy_from_slice(b"NEO-GEO");
        p[0x108..0x10a].copy_from_slice(&ngh.to_be_bytes());
    }
    words(&mut p, 0x200, code);
    words(&mut p, 0x200 + 2 * code.len(), &[0x60fe]);
    p[0x10_0000..0x10_0004].copy_from_slice(&[0xa5, 0x5a, 0x12, 0x34]);
    let link = LinkProfile::from_program(&p);
    Cartridge {
        p: p.into_boxed_slice(),
        m1: z80.to_vec().into_boxed_slice(),
        link,
        ..Cartridge::default()
    }
}

fn link_poll_program() -> Vec<u16> {
    let mut code = Code::default();
    code.copy_byte(mvs::LINK_STATUS_PORT, 0x10_0500);
    code.copy_byte(mvs::LINK_DATA_PORT, 0x10_0501);
    code.write_byte(mvs::LINK_DATA_PORT, 0x20);
    code.write_byte(mvs::LINK_STATUS_PORT, 0xff);
    code.write_word(mvs::LINK_STATUS_PORT, 0x1234);
    code.copy_byte(mvs::LINK_STATUS_PORT, 0x10_0502);
    code.copy_byte(mvs::LINK_DATA_PORT, 0x10_0503);
    code.copy_word(mvs::LINK_STATUS_PORT, 0x10_0504);
    code.copy_word(0x20_0002, 0x10_0506);
    code.copy_byte(mvs::LINK_STATUS_PORT, 0x10_0508);
    code.copy_byte(mvs::DIP_PORT, 0x10_0509);
    code.0
}

/// Contract: `single-source (FBNeo)` (S-NG-MVS quirks 26 and 28, U-2428).
///
/// Exercises all three linkable NGH numbers (`0x0006`, `0x0019`, `0x0038`) on
/// AES and on MVS with `DIP_LINK_ENABLE` both on (`0`) and off (`1`), as
/// amended by R-NG-LINK (#1064 / quirk 28), and verifies Play-vs-Observed
/// parity across the batched Play window.
#[test]
fn link_window_stub_answers_linkable_cartridges_on_both_boards_single_source_fbneo() {
    let z80 = z80_program();
    let code = link_poll_program();
    let cases = [
        // AES has no DIPs (reading $300001 is open bus).
        (Board::Aes, CabinetBoot::default(), None),
        // MVS with DIP_LINK_ENABLE (bit 5) off (1): stub still answers (quirk 28).
        (Board::Mvs, CabinetBoot::default(), Some(0xffu8)),
        // MVS with DIP_LINK_ENABLE (bit 5) on (0): stub answers and DIP reads 0xdf.
        (
            Board::Mvs,
            CabinetBoot {
                dips: !mvs::DIP_LINK_ENABLE,
                ..CabinetBoot::default()
            },
            Some(!mvs::DIP_LINK_ENABLE),
        ),
    ];
    for ngh in top_cart::neogeo::LINKABLE_NGH {
        for (board, cabinet, expected_dip) in &cases {
            let boot_case = || {
                System::neogeo_boot_cabinet(
                    *board,
                    firmware_entry(*board, 0x200, &z80),
                    Some(link_cartridge(Some(ngh), &code, &z80)),
                    cabinet,
                    NonZeroU64::MIN,
                )
                .unwrap()
            };
            let mut sys = boot_case();
            assert_eq!(sys.neogeo_cart_link(), Some(CartLink::power_on()));
            // Debugger peek at power-on reads 0 without flipping bit 3.
            assert_eq!(sys.neogeo_debug_main_byte(mvs::LINK_STATUS_PORT), Some(0));
            assert_eq!(sys.neogeo_debug_main_byte(mvs::LINK_STATUS_PORT), Some(0));
            assert_eq!(sys.neogeo_debug_main_byte(mvs::LINK_DATA_PORT), Some(0));
            assert_eq!(sys.neogeo_debug_main_byte(0x20_0002), Some(0x12));

            let end = board.grid().field();
            run(&mut sys, end);
            let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
            assert_eq!(
                &work[0x500..0x509],
                &[
                    mvs::LINK_STATUS_FLIP_BIT, // 1st read of 200000 -> 0x08
                    0x00,                      // read of 200001 -> 0x00
                    0x00,                      // 2nd read of 200000 after ignored writes -> 0x00
                    0x00,                      // read of 200001 -> 0x00
                    mvs::LINK_STATUS_FLIP_BIT, // word read high byte (3rd read of 200000) -> 0x08
                    0x00,                      // word read low byte (200001) -> 0x00
                    0x12,                      // plain banked P at 200002
                    0x34,                      // plain banked P at 200003
                    0x00,                      // 4th read of 200000 -> 0x00
                ],
                "{board:?} NGH {ngh:#06x} dips {expected_dip:?}"
            );
            if let Some(dip) = expected_dip {
                assert_eq!(work[0x509], *dip, "{board:?} NGH {ngh:#06x}");
            }
            assert_eq!(sys.neogeo_cart_link().unwrap().status(), 0);
            // Repeated debugger peeks never alter status.
            assert_eq!(sys.neogeo_debug_main_byte(mvs::LINK_STATUS_PORT), Some(0));
            assert_eq!(sys.neogeo_cart_link().unwrap().status(), 0);

            // Batched Play and Observed runs agree on every link-window access.
            let mut observed = boot_case();
            let mut slot = observed.slot();
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            assert_eq!(
                observed.run_until(&mut trace, at(*board, end), &mut slot),
                RunOutcome::Reached(at(*board, end))
            );
            assert_eq!(hash(&mut observed), hash(&mut sys), "{board:?} {ngh:#06x}");
        }
    }
}

#[test]
fn link_window_is_absent_for_non_linkable_cartridges() {
    let z80 = z80_program();
    let code = link_poll_program();
    for ngh in [None, Some(0x0001u16), Some(0x0242)] {
        for board in BOARDS {
            let mut sys = System::neogeo_boot(
                board,
                firmware_entry(board, 0x200, &z80),
                Some(link_cartridge(ngh, &code, &z80)),
                NonZeroU64::MIN,
            )
            .unwrap();
            assert_eq!(sys.neogeo_cart_link(), None);
            assert_eq!(
                sys.neogeo_debug_main_byte(mvs::LINK_STATUS_PORT),
                Some(0xa5)
            );
            assert_eq!(sys.neogeo_debug_main_byte(mvs::LINK_DATA_PORT), Some(0x5a));
            run(&mut sys, board.grid().field());
            let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
            assert_eq!(
                &work[0x500..0x509],
                &[0xa5, 0x5a, 0xa5, 0x5a, 0xa5, 0x5a, 0x12, 0x34, 0xa5],
                "{board:?} {ngh:?}: plain banked P bytes"
            );
        }
    }
}

/// Contract: `single-source (FBNeo)` (S-NG-MVS quirk 26, U-2428).
///
/// Splits a linkable cartridge run right after the first `$200000` read (while
/// bit 3 is latched high), round-trips both Positional and File states, and
/// confirms the resumed poll sequence continues with `0x00` then `0x08` to an
/// identical final state hash.
#[test]
fn link_window_savestate_round_trip_in_the_middle_of_a_poll_sequence() {
    let z80 = z80_program();
    let mut code = Code::default();
    code.write_word(0x10_0500, 0xffff);
    code.write_word(0x10_0502, 0xffff);
    code.copy_byte(mvs::LINK_STATUS_PORT, 0x10_0500);
    code.copy_byte(mvs::LINK_DATA_PORT, 0x10_0501);
    let mid_pc = 0x200 + 2 * u32::try_from(code.0.len()).unwrap();
    code.write_byte(mvs::LINK_DATA_PORT, 0x20);
    code.copy_byte(mvs::LINK_STATUS_PORT, 0x10_0502);
    code.copy_byte(mvs::LINK_STATUS_PORT, 0x10_0503);

    for board in BOARDS {
        verify_mid_poll_round_trip(board, &code.0, &z80, mid_pc);
    }
}

fn verify_mid_poll_round_trip(board: Board, code: &[u16], z80: &[u8], mid_pc: u32) {
    let make = || {
        System::neogeo_boot(
            board,
            firmware_entry(board, 0x200, z80),
            Some(link_cartridge(Some(0x0006), code, z80)),
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut sys = make();
    let (mut recovery, mut endpoint) = (sys.slot(), sys.slot());
    let mut inspect = Inspect::trace(
        Trace {
            stop: Some((MAIN, mid_pc)),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    let outcome = sys.run_neogeo_stoppable(
        &mut inspect,
        at(board, board.grid().field()),
        &mut recovery,
        &mut endpoint,
    );
    let RunOutcome::Stopped { cut, stops } = outcome else {
        panic!("{board:?}: expected mid-poll stop, got {outcome:?}");
    };
    assert_eq!(
        sys.neogeo_cart_link().unwrap().status(),
        mvs::LINK_STATUS_FLIP_BIT
    );
    assert_eq!(
        &sys.neogeo_debug_memory(NeoGeoDebugMemory::Work)[0x500..0x504],
        &[mvs::LINK_STATUS_FLIP_BIT, 0x00, 0xff, 0xff],
        "{board:?}: poll 1 done, polls 2 and 3 still pending"
    );
    assert_eq!(
        sys.neogeo_debug_main_byte(mvs::LINK_STATUS_PORT),
        Some(mvs::LINK_STATUS_FLIP_BIT)
    );

    let mut scratch = sys.state_scratch();
    let mut pos_bytes = vec![0; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut pos_bytes, &mut scratch)
        .unwrap();
    let (size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file_bytes = vec![0; size];
    let len = sys.save_neogeo_file(&mut file_bytes, &mut scratch).unwrap();
    file_bytes.truncate(len);

    let end = cut.edge + board.grid().field();
    inspect.resume.replace(&stops);
    let (mut recovery, mut endpoint) = (sys.slot(), sys.slot());
    assert_eq!(
        sys.run_neogeo_stoppable(&mut inspect, at(board, end), &mut recovery, &mut endpoint),
        RunOutcome::Reached(at(board, end)),
        "{board:?}"
    );
    let expected = [
        mvs::LINK_STATUS_FLIP_BIT,
        0x00,
        0x00,
        mvs::LINK_STATUS_FLIP_BIT,
    ];
    assert_eq!(
        &sys.neogeo_debug_memory(NeoGeoDebugMemory::Work)[0x500..0x504],
        &expected,
        "{board:?}"
    );
    let expected_hash = hash(&mut sys);

    let mut from_pos = make();
    from_pos
        .load_neogeo_positional(&pos_bytes, &mut scratch)
        .unwrap();
    let mut from_file = make();
    from_file
        .load_neogeo_file(
            &file_bytes,
            &mut scratch,
            &mut top_state::file::Directory::new(64),
        )
        .unwrap();
    for restored in [&mut from_pos, &mut from_file] {
        assert_eq!(restored.cut(), cut);
        assert_eq!(
            restored.neogeo_cart_link().unwrap().status(),
            mvs::LINK_STATUS_FLIP_BIT
        );
        run(restored, end);
        assert_eq!(
            &restored.neogeo_debug_memory(NeoGeoDebugMemory::Work)[0x500..0x504],
            &expected
        );
        assert_eq!(hash(restored), expected_hash, "{board:?}");
    }
}

#[test]
fn link_profile_enters_identity_and_reset_clears_the_stub_status() {
    let z80 = z80_program();
    let mut code = Code::default();
    code.copy_byte(mvs::LINK_STATUS_PORT, 0x10_0500);

    // Same P bytes with different LinkProfile have distinct identities.
    let base = link_cartridge(Some(0x0006), &code.0, &z80);
    let plain = Cartridge {
        link: LinkProfile::None,
        ..base.clone()
    };
    let mut linkable_sys = System::neogeo_boot(
        Board::Mvs,
        firmware_entry(Board::Mvs, 0x200, &z80),
        Some(base),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut plain_sys = System::neogeo_boot(
        Board::Mvs,
        firmware_entry(Board::Mvs, 0x200, &z80),
        Some(plain),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_ne!(
        linkable_sys.neogeo_state_identity().0,
        plain_sys.neogeo_state_identity().0
    );

    // A state from a linkable cartridge is rejected by a non-linkable one.
    let field = Board::Mvs.grid().field();
    run(&mut linkable_sys, field);
    assert_eq!(
        linkable_sys.neogeo_cart_link().unwrap().status(),
        mvs::LINK_STATUS_FLIP_BIT
    );
    let mut scratch = linkable_sys.state_scratch();
    let mut pos = vec![0; linkable_sys.neogeo_positional_size()];
    linkable_sys
        .save_neogeo_positional(&mut pos, &mut scratch)
        .unwrap();
    assert!(
        plain_sys
            .load_neogeo_positional(&pos, &mut scratch)
            .is_err()
    );

    // A host reset restores status to 0, so the first read after reset returns 0x08 again.
    linkable_sys
        .submit_neogeo(at(Board::Mvs, field + 1_000), Input::Reset)
        .unwrap();
    run(&mut linkable_sys, 2 * field);
    assert_eq!(
        work_word(&linkable_sys, 4),
        2,
        "the BIOS ran again after reset"
    );
    assert_eq!(
        linkable_sys.neogeo_debug_memory(NeoGeoDebugMemory::Work)[0x500],
        mvs::LINK_STATUS_FLIP_BIT
    );
    assert_eq!(
        linkable_sys.neogeo_cart_link().unwrap().status(),
        mvs::LINK_STATUS_FLIP_BIT
    );
}

#[test]
fn debug_system_snapshot_is_side_effect_free_and_writes_debug_dips() {
    let mut cart = cartridge(true);
    let mut p = cart.p.to_vec();
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    p[inspect::DEBUG_DIP_PTR_OFFSET..inspect::DEBUG_DIP_PTR_OFFSET + 4]
        .copy_from_slice(&0x0010_fd80u32.to_be_bytes());
    cart.p = p.into_boxed_slice();
    cart.link = LinkProfile::Linkable;

    let mut sys = System::neogeo_boot(
        Board::Mvs,
        firmware(Board::Mvs),
        Some(cart),
        NonZeroU64::MIN,
    )
    .unwrap();
    let before_rtc = sys.neogeo_rtc();
    let before_link = sys.neogeo_cart_link().map(CartLink::status);
    let before_epoch = sys.neogeo_debug_epoch();

    let snap = sys.neogeo_debug_system();
    assert_eq!(snap.board, Board::Mvs);
    assert_eq!(snap.active_slot, 0);
    assert_eq!(snap.slot_count, 1);
    assert_eq!(snap.debug_dip_ptr, Some(0x0010_fd80));
    assert_eq!(snap.debug_dips, Some([0x00, 0x00]));
    assert!(snap.cabinet.is_some());
    assert!(snap.rtc.is_some());
    assert!(snap.backup_view.is_some());
    assert_eq!(sys.neogeo_rtc(), before_rtc);
    assert_eq!(sys.neogeo_cart_link().map(CartLink::status), before_link);

    // Writing Debug DIPs updates work RAM at $00010E pointer and bumps debug_epoch.
    assert_eq!(
        sys.neogeo_debug_write_debug_dips([0x12, 0x34]),
        Ok(0x0010_fd80)
    );
    assert_eq!(sys.neogeo_debug_epoch(), before_epoch.wrapping_add(1));
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    assert_eq!([work[0xfd80], work[0xfd81]], [0x12, 0x34]);
    assert_eq!(sys.neogeo_debug_system().debug_dips, Some([0x12, 0x34]));

    // AES has no cabinet, RTC or backup RAM, and a cartridge without a valid
    // $00010E pointer refuses Debug DIP writes cleanly.
    let mut aes_sys = boot(Board::Aes);
    let aes_snap = aes_sys.neogeo_debug_system();
    assert_eq!(aes_snap.board, Board::Aes);
    assert!(aes_snap.cabinet.is_none());
    assert!(aes_snap.rtc.is_none());
    assert!(aes_snap.backup_view.is_none());
    assert_eq!(aes_snap.debug_dip_ptr, None);
    assert_eq!(
        aes_sys.neogeo_debug_write_debug_dips([0xaa, 0x55]),
        Err(crate::DebugWriteMemoryError::Unavailable)
    );
}

// I-NG-CARTRAM (#923): BrezzaSoft 8 KiB battery RAM and V-Liner input ports
// (S-NG-PROT R6, quirks 49–52, U-2437).

fn brezza_cartridge(
    p_len: usize,
    fill_upper: u8,
    code: &[u16],
    cart_ram: CartRamProfile,
) -> Cartridge {
    let mut p = vec![fill_upper; p_len];
    p[..0x1000].fill(0);
    for vector in [0x64, 0x68, 0x6c] {
        p[vector..vector + 4].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    }
    words(&mut p, 0x100, code);
    words(&mut p, 0x100 + 2 * code.len(), &[0x60fe]);
    // Sentinel bytes in fixed P window to verify MAME's mirror for <=1 MiB P.
    if p_len > 0x2002 {
        p[0x2000] = 0x5a;
        p[0x2001] = 0xa5;
    }
    Cartridge {
        p: p.into_boxed_slice(),
        m1: z80_program().into_boxed_slice(),
        cart_ram,
        ..Cartridge::default()
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One cart fixture covers RAM access, reset and state restoration.
fn jockeygp_cart_ram_8k_rw_unclaimed_reads_reset_and_state_round_trip() {
    let board = Board::Mvs;
    let mut code = Code::default();
    // Byte and word writes across the 8 KiB window ($200000..=$201FFF).
    code.copy_byte(0x20_0000, 0x10_0200); // read initial boot byte
    code.write_byte(0x20_0001, 0x3c);
    code.write_word(0x20_0002, 0x1234);
    code.write_word(0x20_1ffe, 0xcafe);
    // Read back both RAM and unclaimed banked window ($202000 -> $FF fill).
    code.copy_byte(0x20_0001, 0x10_0201);
    code.copy_word(0x20_0002, 0x10_0202);
    code.copy_word(0x20_1ffe, 0x10_0204);
    code.copy_word(0x20_2000, 0x10_0206);
    code.copy_word(0x28_0000, 0x10_0208); // no V-Liner I/O on Jockey GP
    code.copy_word(0x2c_0000, 0x10_020a);
    // Writes outside $200000..=$201FFF are ignored (except plain latch).
    code.write_word(0x20_2000, 0x0000);
    code.copy_word(0x20_2000, 0x10_020c);

    let mut initial = vec![0u8; CART_RAM_8K_BYTES];
    initial[0] = 0x7e;
    let boot_ram = CartRamBoot {
        image: Some(initial.clone().into_boxed_slice()),
    };
    let make = |ram_boot: &CartRamBoot| {
        let cart = brezza_cartridge(0x20_0000, 0xff, &code.0, CartRamProfile::Ram8K);
        System::neogeo_boot_with_cart_ram(
            board,
            firmware(board),
            Some(cart),
            &CabinetBoot::default(),
            &CardBoot::default(),
            ram_boot,
            NonZeroU64::MIN,
        )
        .unwrap()
    };

    let mut sys = make(&boot_ram);
    assert_eq!(sys.neogeo_cart_ram_profile(), CartRamProfile::Ram8K);
    assert_eq!(sys.neogeo_vliner_io(), None);
    assert_eq!(
        sys.neogeo_cart_ram_seal(),
        Some(CartRamSeal {
            image_sha256: digest(&initial),
        })
    );
    assert_eq!(sys.neogeo_cart_ram().unwrap()[0], 0x7e);

    // Initial RAM bytes are boot inputs, not compatibility identity.
    let zero_sys = make(&CartRamBoot::default());
    assert_eq!(
        sys.neogeo_state_identity().0,
        zero_sys.neogeo_state_identity().0
    );

    let end = board.grid().field();
    run(&mut sys, end);
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    assert_eq!(work[0x200], 0x7e);
    assert_eq!(work[0x201], 0x3c);
    assert_eq!(work_word(&sys, 0x202), 0x1234);
    assert_eq!(work_word(&sys, 0x204), 0xcafe);
    assert_eq!(work_word(&sys, 0x206), 0xffff, "MAME contract: $FF fill");
    assert_eq!(work_word(&sys, 0x208), 0xffff);
    assert_eq!(work_word(&sys, 0x20a), 0xffff);
    assert_eq!(work_word(&sys, 0x20c), 0xffff);

    let ram = sys.neogeo_cart_ram().unwrap();
    assert_eq!(sys.neogeo_debug_memory(NeoGeoDebugMemory::CartRam), ram);
    assert_eq!(&ram[..4], &[0x7e, 0x3c, 0x12, 0x34]);
    assert_eq!(&ram[0x1ffe..0x2000], &[0xca, 0xfe]);
    assert_eq!(
        sys.neogeo_debug_banks_protection().protection,
        NeoGeoProtectionView::CartRam8K {
            bytes: CART_RAM_8K_BYTES,
            nonzero_bytes: 6,
        }
    );

    // Play vs Observed parity.
    let mut observed = make(&boot_ram);
    let mut slot = observed.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    assert_eq!(
        observed.run_until(&mut trace, at(board, end), &mut slot),
        RunOutcome::Reached(at(board, end))
    );
    assert_eq!(hash(&mut observed), hash(&mut sys));

    // Positional and File savestates preserve durable cartridge RAM block.
    let mut scratch = sys.state_scratch();
    let mut pos = vec![0; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut pos, &mut scratch).unwrap();
    let (size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = sys.save_neogeo_file(&mut file, &mut scratch).unwrap();

    let mut from_pos = make(&CartRamBoot::default());
    from_pos.load_neogeo_positional(&pos, &mut scratch).unwrap();
    assert_eq!(from_pos.neogeo_cart_ram(), sys.neogeo_cart_ram());

    let mut from_file = make(&CartRamBoot::default());
    from_file
        .load_neogeo_file(
            &file[..len],
            &mut scratch,
            &mut top_state::file::Directory::new(64),
        )
        .unwrap();
    assert_eq!(from_file.neogeo_cart_ram(), sys.neogeo_cart_ram());

    // Soft reset preserves battery cartridge RAM contents (quirk 49).
    sys.submit_neogeo(at(board, end + 1_000), Input::Reset)
        .unwrap();
    run(&mut sys, 2 * end);
    let after_reset = sys.neogeo_cart_ram().unwrap();
    assert_eq!(&after_reset[..4], &[0x7e, 0x3c, 0x12, 0x34]);
    assert_eq!(&after_reset[0x1ffe..0x2000], &[0xca, 0xfe]);
}

#[test]
fn vliner_ram_and_ports_follow_mame_contract_and_survive_reset_and_restore() {
    let board = Board::Mvs;
    let mut code = Code::default();
    code.write_word(0x20_0000, 0xabcd);
    code.copy_word(0x20_0000, 0x10_0200);
    // Unclaimed $202000 mirrors fixed P window for <=1 MiB P (MAME contract, U-2437).
    code.copy_word(0x20_2000, 0x10_0202);
    // V-Liner ports $280000 and $2C0000 (word and byte reads).
    code.copy_word(cart_ram::VLINER_PANEL_ADDR, 0x10_0204);
    code.copy_word(cart_ram::VLINER_AUX_ADDR, 0x10_0206);
    code.copy_byte(0x28_0001, 0x10_0208);
    code.copy_byte(0x2c_0001, 0x10_0209);
    // Writes to input ports are ignored.
    code.write_word(cart_ram::VLINER_PANEL_ADDR, 0x0000);
    code.write_word(cart_ram::VLINER_AUX_ADDR, 0xffff);
    code.copy_word(cart_ram::VLINER_PANEL_ADDR, 0x10_020a);
    code.copy_word(cart_ram::VLINER_AUX_ADDR, 0x10_020c);

    let make = || {
        let cart = brezza_cartridge(0x10_0000, 0x00, &code.0, CartRamProfile::Ram8KVlinerIo);
        System::neogeo_boot(board, firmware(board), Some(cart), NonZeroU64::MIN).unwrap()
    };

    let mut sys = make();
    assert_eq!(sys.neogeo_cart_ram_profile(), CartRamProfile::Ram8KVlinerIo);
    assert_eq!(sys.neogeo_vliner_io(), Some(VlinerIo::power_on()));
    let end = board.grid().field();
    run(&mut sys, end);

    assert_eq!(work_word(&sys, 0x200), 0xabcd);
    assert_eq!(work_word(&sys, 0x202), 0x5aa5, "fixed P mirror on 1 MiB P");
    assert_eq!(work_word(&sys, 0x204), 0xffff, "idle panel");
    assert_eq!(work_word(&sys, 0x206), 0x0003, "idle aux (MAME contract)");
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::Work)[0x208],
        0xff
    );
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::Work)[0x209],
        0x03
    );
    assert_eq!(work_word(&sys, 0x20a), 0xffff);
    assert_eq!(work_word(&sys, 0x20c), 0x0003);

    // Submit timestamped V-Liner panel press (coin 1 + operator menu).
    let pressed = cart_ram::VLINER_COIN1 | cart_ram::VLINER_OPERATOR;
    sys.submit_neogeo(at(board, end + 1_000), Input::VlinerPanel(pressed))
        .unwrap();
    // Foreign grid rejected.
    assert_eq!(
        sys.submit_neogeo(at(Board::Aes, end + 1_000), Input::VlinerPanel(0)),
        Err(SubmitError::Invalid)
    );
    // Soft reset preserves both RAM and live panel levels.
    sys.submit_neogeo(at(board, end + 2_000), Input::Reset)
        .unwrap();
    run(&mut sys, 2 * end);
    let expected_panel = 0xff00 | u16::from(!pressed);
    assert_eq!(work_word(&sys, 0x204), expected_panel);
    assert_eq!(
        sys.neogeo_debug_banks_protection().protection,
        NeoGeoProtectionView::VlinerIo {
            cart_ram_bytes: CART_RAM_8K_BYTES,
            nonzero_bytes: 2,
            panel: expected_panel,
            aux: cart_ram::VLINER_AUX_IDLE,
        }
    );

    // Savestate round-trip preserves panel level and RAM.
    let mut scratch = sys.state_scratch();
    let (size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = sys.save_neogeo_file(&mut file, &mut scratch).unwrap();
    let mut restored = make();
    restored
        .load_neogeo_file(
            &file[..len],
            &mut scratch,
            &mut top_state::file::Directory::new(64),
        )
        .unwrap();
    assert_eq!(restored.neogeo_vliner_io(), sys.neogeo_vliner_io());
    assert_eq!(restored.neogeo_cart_ram(), sys.neogeo_cart_ram());
}

#[test]
fn cart_ram_profile_enters_identity_and_rejects_bad_boot_inputs() {
    let make = |cart_ram, boot: &CartRamBoot| {
        let cart = Cartridge {
            p: vec![0; 0x10_0000].into_boxed_slice(),
            m1: z80_program().into_boxed_slice(),
            cart_ram,
            ..Cartridge::default()
        };
        System::neogeo_boot_with_cart_ram(
            Board::Mvs,
            firmware(Board::Mvs),
            Some(cart),
            &CabinetBoot::default(),
            &CardBoot::default(),
            boot,
            NonZeroU64::MIN,
        )
    };
    let none = make(CartRamProfile::None, &CartRamBoot::default())
        .unwrap()
        .neogeo_state_identity()
        .0;
    let ram = make(CartRamProfile::Ram8K, &CartRamBoot::default())
        .unwrap()
        .neogeo_state_identity()
        .0;
    let vliner = make(CartRamProfile::Ram8KVlinerIo, &CartRamBoot::default())
        .unwrap()
        .neogeo_state_identity()
        .0;
    assert_ne!(none, ram);
    assert_ne!(none, vliner);
    assert_ne!(ram, vliner);

    // Non-empty boot image rejected on plain cartridge and wrong size rejected on 8K.
    assert_eq!(
        make(
            CartRamProfile::None,
            &CartRamBoot {
                image: Some(vec![0; CART_RAM_8K_BYTES].into_boxed_slice()),
            },
        )
        .err(),
        Some(BootError::CartRam)
    );
    assert_eq!(
        make(
            CartRamProfile::Ram8K,
            &CartRamBoot {
                image: Some(vec![0; 64].into_boxed_slice()),
            },
        )
        .err(),
        Some(BootError::CartRam)
    );
    let mut plain = make(CartRamProfile::None, &CartRamBoot::default()).unwrap();
    assert_eq!(
        plain.submit_neogeo(at(Board::Mvs, 1_000), Input::VlinerPanel(1)),
        Err(SubmitError::Invalid)
    );
}

// I-NG-VARIANTS (#929): composition-level synthetic witnesses.

fn boot_variant_program(
    variant: BoardVariant,
    card: &CardBoot,
    code: &[u16],
) -> Result<System<NeoGeo>, BootError> {
    let z80 = z80_program();
    let board = variant.board();
    System::neogeo_boot_variant(
        variant,
        firmware_z80(board, &z80),
        Some(program_cartridge(code, &z80)),
        &CabinetBoot::for_variant(variant),
        card,
        NonZeroU64::MIN,
    )
}

#[test]
fn variant_without_card_slot_reads_open_bus_and_rejects_card_insert() {
    let mut code = Code::default();
    // Write to the card bank register ($380011) and read a word from the card window.
    code.write_byte(card::CARD_BANK_PORT, 0x05);
    code.copy_word(card::CARD_WINDOW_BASE, 0x10_0000);

    for cardless in [
        BoardVariant::Mv1F,
        BoardVariant::Mv1Fz,
        BoardVariant::Mv1A,
        BoardVariant::Mv1Ax,
        BoardVariant::Mv1B,
        BoardVariant::Mv1C,
    ] {
        // Inserting a card at boot is rejected on cardless variants.
        let inserted = CardBoot {
            inserted: true,
            write_protected: false,
            image: None,
        };
        assert_eq!(
            boot_variant_program(cardless, &inserted, &code.0).err(),
            Some(BootError::Card),
            "{cardless}"
        );

        let mut sys = boot_variant_program(cardless, &CardBoot::default(), &code.0).unwrap();
        assert_eq!(sys.neogeo_variant(), Some(cardless));
        // Runtime card insertion is rejected with Invalid.
        assert_eq!(
            sys.submit_neogeo(at(cardless.board(), 100), Input::CardInserted(true)),
            Err(SubmitError::Invalid),
            "{cardless}"
        );
        // Debugger peek reports open bus (None) on cardless variants (card quirk 8, U-2401).
        assert_eq!(
            sys.neogeo_debug_main_byte(card::CARD_WINDOW_BASE),
            None,
            "{cardless}"
        );
        // Status B keeps card detect + WP bits absent (0x70).
        assert_eq!(
            sys.neogeo_debug_main_byte(card::CARD_STATUS_PORT).unwrap() & card::CARD_STATUS_ABSENT,
            card::CARD_STATUS_ABSENT,
            "{cardless}"
        );
        run(&mut sys, cardless.board().grid().field());
        // Bank write to $380011 was ignored and word read did not return CARD_OPEN_WORD (0xffff).
        assert_eq!(sys.neogeo_card().bank(), 0, "{cardless}");
        assert_ne!(work_word(&sys, 0), card::CARD_OPEN_WORD, "{cardless}");
    }

    // Contrast: MV-1 fits a card header, answers the window, and latches $380011.
    let mut mv1 = boot_variant_program(BoardVariant::Mv1, &CardBoot::default(), &code.0).unwrap();
    assert_eq!(
        mv1.neogeo_debug_main_byte(card::CARD_WINDOW_BASE),
        Some(card::CARD_OPEN_BYTE)
    );
    run(&mut mv1, Board::Mvs.grid().field());
    assert_eq!(mv1.neogeo_card().bank(), 5);
    assert_eq!(work_word(&mv1, 0), card::CARD_OPEN_WORD);
}

#[test]
fn variant_lockouts_sense_bits_and_identity_are_distinct() {
    let mut code = Code::default();
    // Try to engage lockout 1 ($3800E5) and read $300081 / $320001.
    code.write_byte(mvs::COIN_LOCKOUT_1_OFF | mvs::COIN_OUTPUT_ON_BIT, 0);
    code.copy_byte(mvs::TEST_PORT, 0x10_0000);
    code.copy_byte(mvs::COIN_PORT, 0x10_0001);

    let mut mv1 = boot_variant_program(BoardVariant::Mv1, &CardBoot::default(), &code.0).unwrap();
    let mut mv1a = boot_variant_program(BoardVariant::Mv1A, &CardBoot::default(), &code.0).unwrap();
    run(&mut mv1, Board::Mvs.grid().field());
    run(&mut mv1a, Board::Mvs.grid().field());

    // MV-1 fits lockouts; MV-1A drops them.
    assert!(mv1.neogeo_cabinet().unwrap().locked_out(0));
    assert!(!mv1a.neogeo_cabinet().unwrap().locked_out(0));

    // Single-slot variants clear $300081 bit 6 and $320001 bit 5 (S-NG-SYS quirk 9, U-2408).
    let work = mv1.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    assert_eq!(work[0] & 0x40, 0);
    assert_eq!(work[1] & 0x20, 0);
    // JAMMA single-slot boards read coins 3 and 4 open (bits 3 and 4 high).
    assert_eq!(
        work[1] & (mvs::COIN_3 | mvs::COIN_4),
        mvs::COIN_3 | mvs::COIN_4
    );

    // Every available variant has a unique identity fingerprint and refuses cross-load.
    let available = [
        BoardVariant::Mv1,
        BoardVariant::Mv1F,
        BoardVariant::Mv1Fz,
        BoardVariant::Mv1A,
        BoardVariant::Mv1Ax,
        BoardVariant::Mv1B,
        BoardVariant::Mv1C,
    ];
    let ids: Vec<[u8; 16]> = available
        .iter()
        .map(|&v| {
            boot_variant_program(v, &CardBoot::default(), &[])
                .unwrap()
                .neogeo_state_identity()
                .0
        })
        .collect();
    for (i, id) in ids.iter().enumerate() {
        for other in &ids[i + 1..] {
            assert_ne!(id, other);
        }
    }
    let mut scratch = mv1.state_scratch();
    let (size, _) = mv1.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = mv1.save_neogeo_file(&mut file, &mut scratch).unwrap();
    let mut other = boot_variant_program(BoardVariant::Mv1F, &CardBoot::default(), &[]).unwrap();
    assert!(
        other
            .load_neogeo_file(
                &file[..len],
                &mut scratch,
                &mut top_state::file::Directory::new(64),
            )
            .is_err()
    );
}

#[test]
fn unavailable_variants_fail_boot_with_clear_message_and_fit_mismatch_is_rejected() {
    for variant in [BoardVariant::Mv1T, BoardVariant::Mv1Ach] {
        let err = boot_variant_program(variant, &CardBoot::default(), &[])
            .err()
            .expect("unavailable variant must fail boot");
        assert_eq!(err, BootError::VariantUnavailable(variant));
        let msg = std::format!("{err}");
        assert!(msg.contains(variant.name()), "{msg}");
        assert!(msg.contains("U-2440"), "{msg}");
    }

    // Supplying Fit::MVS_EDGE (CabinetBoot::default) for MV-1A (Fit::JAMMA_NO_LOCKOUT) fails.
    let z80 = z80_program();
    let err = System::neogeo_boot_variant(
        BoardVariant::Mv1A,
        firmware_z80(Board::Mvs, &z80),
        None,
        &CabinetBoot::default(),
        &CardBoot::default(),
        NonZeroU64::MIN,
    )
    .err()
    .expect("mismatched fit must fail boot");
    assert_eq!(err, BootError::VariantMismatch);
}

#[test]
fn early_lspc_a0_aes_and_mv1_boot_cleanly_with_distinct_identities() {
    let aes_std = boot_variant_program(BoardVariant::Aes, &CardBoot::default(), &[]).unwrap();
    let aes_early =
        boot_variant_program(BoardVariant::AesEarly, &CardBoot::default(), &[]).unwrap();
    let unvarianted = boot(Board::Aes);
    assert_eq!(aes_early.neogeo_board(), Board::Aes);
    assert_eq!(aes_early.neogeo_variant(), Some(BoardVariant::AesEarly));
    assert_ne!(
        aes_std.neogeo_state_identity().0,
        aes_early.neogeo_state_identity().0
    );
    assert_ne!(
        unvarianted.neogeo_state_identity().0,
        aes_early.neogeo_state_identity().0
    );
    assert_eq!(unvarianted.neogeo_variant(), None);
}

// I-NG-SLOTS1 (#927): multi-slot MVS composition and state tests.

fn bios_with_code(code: &[u16], sm1_marker: u8) -> Firmware {
    let mut bios = vec![0u8; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    words(&mut bios, 0x100, code);
    // Infinite self-loop after the test sequence so the BIOS stays in ROM.
    let end = 0x100 + code.len() * 2;
    words(&mut bios, end, &[0x60fe]);
    let mut sm1 = vec![0u8; 0x2_0000];
    sm1[0x0002] = sm1_marker;
    let sfix = vec![0u8; 0x2_0000];
    Firmware::new(
        Board::Mvs,
        bios.into_boxed_slice(),
        Some(sm1.into_boxed_slice()),
        Some(sfix.into_boxed_slice()),
        vec![0u8; 0x1_0000].into_boxed_slice(),
    )
    .unwrap()
}

fn slot_cart(tag: u8, m1_marker: u8, s_marker: u8, va_marker: u8, c_marker: u8) -> Cartridge {
    let mut p = vec![0u8; 0x30_0000];
    p[..0x80].fill(tag);
    p[0x80..0x10_0000].fill(tag.wrapping_add(0x10));
    p[0x10_0000..0x20_0000].fill(tag.wrapping_add(0x20));
    p[0x20_0000..0x30_0000].fill(tag.wrapping_add(0x30));
    let mut m1 = vec![0u8; 0x1_0000];
    m1[0x0002] = m1_marker;
    let s = vec![s_marker; 0x2_0000];
    let va = vec![va_marker; 0x100];
    let c = vec![c_marker; 0x100];
    Cartridge {
        p: p.into_boxed_slice(),
        s: s.into_boxed_slice(),
        m1: m1.into_boxed_slice(),
        va: va.into_boxed_slice(),
        vb: None,
        c: c.into_boxed_slice(),
        ..Cartridge::default()
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One guest program checks switching, displays and per-cart state.
fn multislot_guest_driven_switch_and_displays_and_per_cart_state() {
    let mut code = Code::default();
    // Enable cartridge vectors (Q1 = 1) and cartridge source (Q5 = 1).
    code.write_byte(0x3a_0013, 0);
    code.write_byte(0x3a_001b, 0);
    // Select P bank 1 on slot 0.
    code.write_word(0x2f_fff0, 1);
    // Read slot 0 vector ($000004), fixed ($000100), banked ($200100) into $100000..
    code.copy_byte(0x00_0004, 0x10_0000);
    code.copy_byte(0x00_0100, 0x10_0001);
    code.copy_byte(0x20_0100, 0x10_0002);
    // Latch LED display 1 = 0x24, LED display 2 = 0x53, EL marquee = 1.
    code.write_byte(slots::DISPLAY_DATA_PORT, !0x24);
    code.write_byte(slots::DISPLAY_STROBE_PORT, slots::STROBE_LED_1);
    code.write_byte(slots::DISPLAY_STROBE_PORT, 0);
    code.write_byte(slots::DISPLAY_DATA_PORT, !0x53);
    code.write_byte(slots::DISPLAY_STROBE_PORT, slots::STROBE_LED_2);
    code.write_byte(slots::DISPLAY_STROBE_PORT, 0);
    code.write_byte(slots::DISPLAY_DATA_PORT, !0x01);
    code.write_byte(slots::DISPLAY_STROBE_PORT, slots::STROBE_EL_MARQUEE);
    code.write_byte(slots::DISPLAY_STROBE_PORT, 0);
    // Read 4-slot sense bits ($300081 bit 6 = 1, $320001 bit 5 = 0) and status B ($380000).
    code.copy_byte(mvs::TEST_PORT, 0x10_0006);
    code.copy_byte(mvs::COIN_PORT, 0x10_0007);
    code.copy_byte(0x38_0000, 0x10_0008);
    // Switch to slot 1 via $380021 (also try out-of-range slot 4, which must be ignored).
    code.write_byte(slots::SLOT_SELECT_PORT, 1);
    code.write_byte(slots::SLOT_SELECT_PORT, 4);
    // Read slot 1 vector ($000004), fixed ($000100), banked ($200100) — bank must have reset to 0.
    code.copy_byte(0x00_0004, 0x10_0003);
    code.copy_byte(0x00_0100, 0x10_0004);
    code.copy_byte(0x20_0100, 0x10_0005);

    let carts = [
        Some(slot_cart(0x01, 0xa1, 0xb1, 0xc1, 0xd1)),
        Some(slot_cart(0x02, 0xa2, 0xb2, 0xc2, 0xd2)),
        None,
        None,
    ];
    let mut sys = System::neogeo_boot_slots(
        BoardVariant::Mv4F,
        bios_with_code(&code.0, 0xee),
        &carts,
        &CabinetBoot::for_variant(BoardVariant::Mv4F),
        &CardBoot::default(),
        &[],
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(sys.neogeo_slot_count(), 4);
    assert_eq!(sys.neogeo_active_slot(), 0);
    // Submit coin 3/4 and next-game button before running so status bytes reflect them.
    sys.submit_neogeo(at(Board::Mvs, 0), Input::Coins(0b1100))
        .unwrap();
    sys.submit_neogeo(
        at(Board::Mvs, 0),
        Input::StartSelect(slots::NEXT_GAME_BUTTON),
    )
    .unwrap();
    run(&mut sys, Board::Mvs.grid().field());

    assert_eq!(sys.neogeo_active_slot(), 1);
    assert!(sys.neogeo_z80_m1_override());
    let work = sys.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    // Slot 0: vector 0x01, fixed 0x11, bank 1 = 0x31.
    assert_eq!(&work[0..3], &[0x01, 0x11, 0x31]);
    // Slot 1: vector 0x02, fixed 0x12, bank reset to 0 = 0x22.
    assert_eq!(&work[3..6], &[0x02, 0x12, 0x22]);
    // MV-4F sense bits: $300081 bit 6 set, $320001 bit 5 clear, coins 3 and 4 low.
    assert_eq!(work[6] & 0x40, 0x40);
    assert_eq!(work[7] & 0x20, 0);
    assert_eq!(work[7] & (mvs::COIN_3 | mvs::COIN_4), 0);
    // Next-game button active low on status B bit 1.
    assert_eq!(work[8] & slots::NEXT_GAME_BUTTON, 0);
    // C, S, M1 and V sources now come from slot 1.
    assert_eq!(sys.machine().z80_peek(0x0002), 0xa2);
    assert_eq!(
        sys.neogeo_debug_memory(NeoGeoDebugMemory::CartridgeFix)[0],
        0xb2
    );
    assert_eq!(sys.neogeo_debug_pcm_regions().0[0], 0xc2);
    assert_eq!(sys.neogeo_debug_memory(NeoGeoDebugMemory::Sprites)[0], 0xd2);
    // LED displays and EL marquee latched.
    let displays = sys.neogeo_slot_displays();
    assert_eq!(displays.led1(), 0x24);
    assert_eq!(displays.led2(), 0x53);
    assert_eq!(displays.marquee_lamp(4), Some(1));
    // Snapshot exposes live active slot and slot count.
    let snap = sys.neogeo_debug_system();
    assert_eq!(snap.active_slot, 1);
    assert_eq!(snap.slot_count, 4);
    // Per-cartridge state: slot 0 kept P bank 1 when switching to slot 1, while
    // slot 1 reset to bank 0 (S-NG-MVS slots quirk 3).
    assert_eq!(sys.machine().controls.slots[0].pwin.bank(), 1);
    assert_eq!(sys.machine().controls.slots[1].pwin.bank(), 0);
    // Switching away and back preserves a linkable cartridge's device state.
    let mut link0 = slot_cart(0x01, 0xa1, 0xb1, 0xc1, 0xd1);
    link0.link = LinkProfile::Linkable;
    let link_carts = [
        Some(link0),
        Some(slot_cart(0x02, 0xa2, 0xb2, 0xc2, 0xd2)),
        None,
        None,
    ];
    let mut link_sys = System::neogeo_boot_slots(
        BoardVariant::Mv4F,
        bios_with_code(&[], 0xee),
        &link_carts,
        &CabinetBoot::for_variant(BoardVariant::Mv4F),
        &CardBoot::default(),
        &[],
        NonZeroU64::MIN,
    )
    .unwrap();
    let initial_status = link_sys.machine().controls.slots[0].cart_link.status();
    let _ = tamper(&mut link_sys, |m| {
        m.controls.slots[0].cart_link.read(0x20_0000)
    });
    let flipped_status = link_sys.machine().controls.slots[0].cart_link.status();
    assert_ne!(initial_status, flipped_status);
    for target in [1u32, 0] {
        let req = top_bus::CycleReq {
            master: MAIN,
            seq: 1,
            kind: top_bus::CycleKind::Write,
            addr: slots::SLOT_SELECT_PORT,
            size: top_bus::Size::Byte,
            data: target,
            request: at(Board::Mvs, 0),
            fc: 5,
            refresh: None,
            extra_clocks: 0,
        };
        tamper(&mut link_sys, |m| m.main_bus(&req, 0));
    }
    assert_eq!(
        link_sys.machine().controls.slots[0].cart_link.status(),
        flipped_status
    );
    // Passing more cartridges than slots is rejected.
    let too_many: Vec<Option<Cartridge>> = (0..5).map(|_| None).collect();
    assert_eq!(
        System::neogeo_boot_slots(
            BoardVariant::Mv4F,
            bios_with_code(&[], 0xee),
            &too_many,
            &CabinetBoot::for_variant(BoardVariant::Mv4F),
            &CardBoot::default(),
            &[],
            NonZeroU64::MIN,
        )
        .err(),
        Some(BootError::SlotCount)
    );
    // All six multi-slot board variants are now available and boot cleanly.
    for (variant, sense_81, sense_01) in [
        (BoardVariant::Mv2B, false, false),
        (BoardVariant::Mv2F, false, false),
        (BoardVariant::Mv4, true, false),
        (BoardVariant::Mv4F, true, false),
        (BoardVariant::Mv6, true, true),
        (BoardVariant::Mv6F, true, true),
    ] {
        let s = System::neogeo_boot_slots(
            variant,
            bios_with_code(&[], 0xee),
            &[],
            &CabinetBoot::for_variant(variant),
            &CardBoot::default(),
            &[],
            NonZeroU64::MIN,
        )
        .unwrap();
        assert_eq!(s.neogeo_slot_count(), variant.spec().slots);
        assert_eq!(variant.slot_sense_300081(), sense_81);
        assert_eq!(variant.slot_sense_320001(), sense_01);
        // Empty slot reads open bus (all ones) for P and M1; C, S and V are absent.
        assert_eq!(s.neogeo_debug_main_byte(0x00_0100), Some(map::OPEN_BUS));
        assert_eq!(s.machine().z80_peek(0x8000), map::OPEN_BUS);
        assert!(s.neogeo_debug_memory(NeoGeoDebugMemory::Sprites).is_empty());
        assert!(
            s.neogeo_debug_memory(NeoGeoDebugMemory::CartridgeFix)
                .is_empty()
        );
        assert!(s.neogeo_debug_pcm_regions().0.is_empty());
    }
}

#[test]
fn multislot_restore_mid_switch_preserves_mixed_state() {
    let mut code = Code::default();
    // Keep Q5 = 0 (board SFIX/SM1), then switch to slot 1 via $380021.
    // Between this write and the BIOS's next Q5 write, quirk 4 puts the machine
    // in a mixed state: active_slot = 1, Q5 = 0 (fix = board), z80_m1_override = true (Z80 = cart 1).
    code.write_byte(0x3a_000b, 0);
    code.write_byte(slots::SLOT_SELECT_PORT, 1);

    let carts = [
        Some(slot_cart(0x01, 0xa1, 0xb1, 0xc1, 0xd1)),
        Some(slot_cart(0x02, 0xa2, 0xb2, 0xc2, 0xd2)),
        None,
        None,
    ];
    let make = || {
        System::neogeo_boot_slots(
            BoardVariant::Mv4F,
            bios_with_code(&code.0, 0xee),
            &carts,
            &CabinetBoot::for_variant(BoardVariant::Mv4F),
            &CardBoot::default(),
            &[],
            NonZeroU64::MIN,
        )
        .unwrap()
    };

    let mut sys = make();
    let mid = Board::Mvs.grid().field();
    run(&mut sys, mid);
    // Verify the mixed state at the cut right after the switch, before any Q5 write.
    assert_eq!(sys.neogeo_active_slot(), 1);
    assert!(sys.neogeo_z80_m1_override());
    assert_eq!(sys.neogeo_debug_fix_source().0, NeoGeoFixSource::Board);
    assert_eq!(sys.machine().z80_peek(0x0002), 0xa2);

    // Save both Positional and File states in the middle of the switch sequence.
    let mut scratch = sys.state_scratch();
    let mut pos = vec![0u8; sys.neogeo_positional_size()];
    sys.save_neogeo_positional(&mut pos, &mut scratch).unwrap();
    let (file_size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0u8; file_size];
    let file_len = sys.save_neogeo_file(&mut file, &mut scratch).unwrap();

    // Restore into two fresh machines and confirm the exact mixed state survives.
    let mut from_pos = make();
    from_pos.load_neogeo_positional(&pos, &mut scratch).unwrap();
    assert_eq!(from_pos.neogeo_active_slot(), 1);
    assert!(from_pos.neogeo_z80_m1_override());
    assert_eq!(from_pos.neogeo_debug_fix_source().0, NeoGeoFixSource::Board);
    assert_eq!(from_pos.machine().z80_peek(0x0002), 0xa2);

    let mut from_file = make();
    from_file
        .load_neogeo_file(
            &file[..file_len],
            &mut scratch,
            &mut top_state::file::Directory::new(64),
        )
        .unwrap();
    assert_eq!(from_file.neogeo_active_slot(), 1);
    assert!(from_file.neogeo_z80_m1_override());
    assert_eq!(
        from_file.neogeo_debug_fix_source().0,
        NeoGeoFixSource::Board
    );
    assert_eq!(from_file.machine().z80_peek(0x0002), 0xa2);

    // Writing Q5 later clears the override so both fix and Z80 follow Q5 again.
    let q5_clear = top_bus::CycleReq {
        master: MAIN,
        seq: 1,
        kind: top_bus::CycleKind::Write,
        addr: 0x3a_000b,
        size: top_bus::Size::Byte,
        data: 0,
        request: at(Board::Mvs, mid),
        fc: 5,
        refresh: None,
        extra_clocks: 0,
    };
    tamper(&mut from_file, |m| m.main_bus(&q5_clear, mid));
    assert!(!from_file.neogeo_z80_m1_override());
    assert_eq!(from_file.machine().z80_peek(0x0002), 0xee);
}

// I-NG-PAD2 (#931): hardware mux/readback tests executed through the 68000 bus.

fn boot_controller_program(
    variant: BoardVariant,
    controller: ControllerKind,
    dips: u8,
    code: &[u16],
) -> Result<System<NeoGeo>, BootError> {
    let z80 = z80_program();
    let board = variant.board();
    let cabinet = if board == Board::Mvs {
        CabinetBoot {
            fit: variant.fit(),
            dips,
            ..CabinetBoot::default()
        }
    } else {
        CabinetBoot::default()
    };
    System::neogeo_boot_variant_with_controller(
        variant,
        controller,
        firmware_z80(board, &z80),
        Some(program_cartridge(code, &z80)),
        &cabinet,
        &CardBoot::default(),
        NonZeroU64::MIN,
    )
}

fn work_byte(sys: &System<NeoGeo>, offset: usize) -> u8 {
    sys.neogeo_debug_memory(NeoGeoDebugMemory::Work)[offset]
}

fn emit_select(out: &mut Vec<u16>, sel: u8) {
    // MOVE.B #sel, $00380001.l
    out.extend_from_slice(&[0x13fc, u16::from(sel), 0x0038, 0x0001]);
}

fn emit_read_to_work(out: &mut Vec<u16>, addr: u32, work_offset: u16) {
    // MOVE.B addr.l, ($00100000 + work_offset).l
    let [b0, b1, b2, b3] = addr.to_be_bytes();
    let (ahi, alo) = (u16::from_be_bytes([b0, b1]), u16::from_be_bytes([b2, b3]));
    out.extend_from_slice(&[0x13f9, ahi, alo, 0x0010, work_offset]);
}

#[test]
fn special_controller_boot_compatibility_identity_and_input_gating() {
    // AES rejects all arcade special peripherals.
    for kind in [
        ControllerKind::Mahjong,
        ControllerKind::IrrMaze,
        ControllerKind::Kizuna4p,
        ControllerKind::PopBounceDial,
    ] {
        assert_eq!(
            boot_controller_program(BoardVariant::Aes, kind, 0xff, &[0x60fe]).err(),
            Some(BootError::Controller),
            "{kind:?} must fail on AES"
        );
    }
    // Mahjong requires a board with 15-pin mahjong ports (MV-1FZ has none).
    assert_eq!(
        boot_controller_program(
            BoardVariant::Mv1Fz,
            ControllerKind::Mahjong,
            0xff,
            &[0x60fe]
        )
        .err(),
        Some(BootError::Controller)
    );
    // Irritating Maze and kizuna4p require the MV-1B/MV-1C 8-pin header.
    for kind in [ControllerKind::IrrMaze, ControllerKind::Kizuna4p] {
        assert_eq!(
            boot_controller_program(BoardVariant::Mv1, kind, 0xff, &[0x60fe]).err(),
            Some(BootError::Controller),
            "{kind:?} must fail on MV-1 without 8-pin header"
        );
    }
    // Distinct controller kinds produce distinct machine identities.
    let std_id = boot_controller_program(BoardVariant::Mv1B, ControllerKind::Standard, 0xff, &[])
        .unwrap()
        .neogeo_state_identity()
        .0;
    let irr_id = boot_controller_program(BoardVariant::Mv1B, ControllerKind::IrrMaze, 0xff, &[])
        .unwrap()
        .neogeo_state_identity()
        .0;
    let kiz_id = boot_controller_program(BoardVariant::Mv1B, ControllerKind::Kizuna4p, 0xff, &[])
        .unwrap()
        .neogeo_state_identity()
        .0;
    assert_ne!(std_id, irr_id);
    assert_ne!(std_id, kiz_id);
    assert_ne!(irr_id, kiz_id);

    // Mismatched host events are rejected before queuing.
    let mut std_sys =
        boot_controller_program(BoardVariant::Mv1, ControllerKind::Standard, 0xff, &[0x60fe])
            .unwrap();
    let t = at(Board::Mvs, 1_000);
    for input in [
        Input::MahjongRow { row: 0, pressed: 1 },
        Input::TrackballDelta { axis: 0, delta: 1 },
        Input::TrackballButtons(1),
        Input::Pad {
            port: 2,
            pressed: 1,
        },
        Input::ExtraStarts(1),
        Input::DialDelta { port: 0, delta: 1 },
    ] {
        assert_eq!(
            std_sys.submit_neogeo(t, input),
            Err(SubmitError::Invalid),
            "{input:?}"
        );
    }
}

#[test]
fn mahjong_bus_mux_scans_selected_rows_and_reports_dip3() {
    let mut code = Vec::new();
    emit_read_to_work(&mut code, 0x30_0001, 0x00); // DIP byte (bit 2 = 0)
    emit_select(&mut code, 0x00);
    emit_read_to_work(&mut code, 0x30_0000, 0x01); // no row selected -> 0xff
    emit_select(&mut code, 0x01);
    emit_read_to_work(&mut code, 0x30_0000, 0x02); // row 0
    emit_select(&mut code, 0x02);
    emit_read_to_work(&mut code, 0x30_0000, 0x03); // row 1
    emit_select(&mut code, 0x04);
    emit_read_to_work(&mut code, 0x30_0000, 0x04); // row 2
    emit_select(&mut code, 0x07);
    emit_read_to_work(&mut code, 0x30_0000, 0x05); // all 3 rows ANDed with edge P1
    code.extend_from_slice(&[0x13c0, 0x0030, 0x0001, 0x60fe]); // kick watchdog; BRA.S self

    let dips = !mvs::DIP_MAHJONG;
    let mut sys =
        boot_controller_program(BoardVariant::Mv1, ControllerKind::Mahjong, dips, &code).unwrap();
    let t = at(Board::Mvs, 0);
    sys.submit_neogeo(
        t,
        Input::MahjongRow {
            row: 0,
            pressed: 0b000_0001,
        },
    )
    .unwrap(); // A
    sys.submit_neogeo(
        t,
        Input::MahjongRow {
            row: 1,
            pressed: 0b000_0010,
        },
    )
    .unwrap(); // I
    sys.submit_neogeo(
        t,
        Input::MahjongRow {
            row: 2,
            pressed: 0b001_0000,
        },
    )
    .unwrap(); // REACH
    sys.submit_neogeo(
        t,
        Input::Pad {
            port: 0,
            pressed: 0x08,
        },
    )
    .unwrap(); // edge P1 Right
    run(&mut sys, Board::Mvs.grid().field());

    assert_eq!(work_byte(&sys, 0x00), dips);
    assert_eq!(work_byte(&sys, 0x01), !0x08);
    assert_eq!(work_byte(&sys, 0x02), !(0x08 | 0b000_0001));
    assert_eq!(work_byte(&sys, 0x03), !(0x08 | 0b000_0010));
    assert_eq!(work_byte(&sys, 0x04), !(0x08 | 0b001_0000));
    assert_eq!(work_byte(&sys, 0x05), !(0x08 | 0b001_0011));
}

#[test]
fn irrmaze_bus_mux_reads_xy_buttons_start_and_latches_serial_outputs() {
    let pattern: u16 = 0xa53c;
    let mut code = Vec::new();
    emit_select(&mut code, 0x00);
    emit_read_to_work(&mut code, 0x30_0000, 0x00); // X
    emit_select(&mut code, 0x01);
    emit_read_to_work(&mut code, 0x30_0000, 0x01); // Y
    emit_read_to_work(&mut code, 0x34_0000, 0x02); // buttons b4..b7
    emit_read_to_work(&mut code, 0x38_0000, 0x03); // status B (P1 start only)
    for bit_index in (0..16).rev() {
        let data = if (pattern >> bit_index) & 1 != 0 {
            peripherals::SELECT_BIT1
        } else {
            0
        };
        emit_select(&mut code, data);
        emit_select(&mut code, data | peripherals::SELECT_BIT2);
    }
    emit_select(&mut code, peripherals::SELECT_BIT1);
    emit_select(
        &mut code,
        peripherals::SELECT_BIT1 | peripherals::SELECT_BIT3,
    );
    code.extend_from_slice(&[0x13c0, 0x0030, 0x0001, 0x60fe]);

    let mut sys =
        boot_controller_program(BoardVariant::Mv1B, ControllerKind::IrrMaze, 0xff, &code).unwrap();
    let t = at(Board::Mvs, 0);
    sys.submit_neogeo(t, Input::TrackballDelta { axis: 0, delta: 12 })
        .unwrap(); // X = -12 = 244
    sys.submit_neogeo(t, Input::TrackballDelta { axis: 1, delta: -7 })
        .unwrap(); // Y = +7
    sys.submit_neogeo(t, Input::TrackballButtons(0b0101))
        .unwrap(); // P1 A, P2 A
    sys.submit_neogeo(t, Input::StartSelect(0x0f)).unwrap();
    run(&mut sys, Board::Mvs.grid().field());

    assert_eq!(work_byte(&sys, 0x00), 244);
    assert_eq!(work_byte(&sys, 0x01), 7);
    assert_eq!(work_byte(&sys, 0x02), 0x0f | !(0b0101u8 << 4));
    assert_eq!(work_byte(&sys, 0x03) & 0x0f, 0x0e);
    assert_eq!(sys.neogeo_irrmaze_outputs(), Some(pattern));
}

#[test]
fn kizuna4p_bus_mux_selects_pairs_starts_and_presence_test() {
    let mut code = Vec::new();
    emit_select(&mut code, 0x00);
    emit_read_to_work(&mut code, 0x30_0000, 0x00); // P1
    emit_read_to_work(&mut code, 0x34_0000, 0x01); // P2
    emit_read_to_work(&mut code, 0x38_0000, 0x02); // P1/P2 starts, sel=1
    emit_select(&mut code, 0x01);
    emit_read_to_work(&mut code, 0x30_0000, 0x03); // P3
    emit_read_to_work(&mut code, 0x34_0000, 0x04); // P4
    emit_read_to_work(&mut code, 0x38_0000, 0x05); // P3/P4 starts, sel=1
    emit_select(&mut code, 0x04);
    emit_read_to_work(&mut code, 0x30_0000, 0x06); // P1 with button A forced
    emit_read_to_work(&mut code, 0x34_0000, 0x07); // P2 with button A forced
    emit_select(&mut code, 0x05);
    emit_read_to_work(&mut code, 0x30_0000, 0x08); // P3 with button B forced
    emit_read_to_work(&mut code, 0x34_0000, 0x09); // P4 with button B forced
    code.extend_from_slice(&[0x13c0, 0x0030, 0x0001, 0x60fe]);

    let dips = !mvs::DIP_CABINET;
    let mut sys =
        boot_controller_program(BoardVariant::Mv1C, ControllerKind::Kizuna4p, dips, &code).unwrap();
    let t = at(Board::Mvs, 0);
    sys.submit_neogeo(
        t,
        Input::Pad {
            port: 0,
            pressed: 0x01,
        },
    )
    .unwrap();
    sys.submit_neogeo(
        t,
        Input::Pad {
            port: 1,
            pressed: 0x02,
        },
    )
    .unwrap();
    sys.submit_neogeo(
        t,
        Input::Pad {
            port: 2,
            pressed: 0x04,
        },
    )
    .unwrap();
    sys.submit_neogeo(
        t,
        Input::Pad {
            port: 3,
            pressed: 0x08,
        },
    )
    .unwrap();
    sys.submit_neogeo(t, Input::StartSelect(0x0f)).unwrap();
    sys.submit_neogeo(t, Input::ExtraStarts(0x02)).unwrap(); // P4 start only
    run(&mut sys, Board::Mvs.grid().field());

    assert_eq!(work_byte(&sys, 0x00), !0x01);
    assert_eq!(work_byte(&sys, 0x01), !0x02);
    assert_eq!(work_byte(&sys, 0x02) & 0x0f, 0b1010);
    assert_eq!(work_byte(&sys, 0x03), !0x04);
    assert_eq!(work_byte(&sys, 0x04), !0x08);
    assert_eq!(work_byte(&sys, 0x05) & 0x0f, 0b1011);
    assert_eq!(work_byte(&sys, 0x06), (!0x01) & !peripherals::BUTTON_A);
    assert_eq!(work_byte(&sys, 0x07), (!0x02) & !peripherals::BUTTON_A);
    assert_eq!(work_byte(&sys, 0x08), (!0x04) & !peripherals::BUTTON_B);
    assert_eq!(work_byte(&sys, 0x09), (!0x08) & !peripherals::BUTTON_B);
}

#[test]
fn pop_n_bounce_dial_bus_mux_switches_dial_and_joystick_with_mirrored_button1() {
    let mut code = Vec::new();
    emit_select(&mut code, 0x00);
    emit_read_to_work(&mut code, 0x30_0000, 0x00); // dial 1
    emit_read_to_work(&mut code, 0x34_0000, 0x01); // dial 2
    emit_select(&mut code, 0x01);
    emit_read_to_work(&mut code, 0x30_0000, 0x02); // joy 1 (btn 1 pressed -> bits 4 & 7 low)
    emit_read_to_work(&mut code, 0x34_0000, 0x03); // joy 2 (btn 1 released -> bits 4 & 7 high)
    code.extend_from_slice(&[0x13c0, 0x0030, 0x0001, 0x60fe]);

    let mut sys = boot_controller_program(
        BoardVariant::Mv1,
        ControllerKind::PopBounceDial,
        0xff,
        &code,
    )
    .unwrap();
    let t = at(Board::Mvs, 0);
    sys.submit_neogeo(t, Input::DialDelta { port: 0, delta: 42 })
        .unwrap();
    sys.submit_neogeo(t, Input::DialDelta { port: 1, delta: -9 })
        .unwrap();
    sys.submit_neogeo(
        t,
        Input::Pad {
            port: 0,
            pressed: peripherals::BUTTON_A,
        },
    )
    .unwrap();
    sys.submit_neogeo(
        t,
        Input::Pad {
            port: 1,
            pressed: 0x01 | peripherals::BUTTON_D,
        },
    )
    .unwrap();
    run(&mut sys, Board::Mvs.grid().field());

    assert_eq!(work_byte(&sys, 0x00), 42);
    assert_eq!(work_byte(&sys, 0x01), 247);
    assert_eq!(
        work_byte(&sys, 0x02),
        !(peripherals::BUTTON_A | peripherals::BUTTON_D)
    );
    assert_eq!(work_byte(&sys, 0x03), !0x01);
}

fn raster_counter_cartridge() -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    // Synthetic 68000 program: poll $3C0006 across one full field starting at V=$0100,
    // recording min V ($100000), max V ($100002), line count ($100004),
    // OR of bit 3 PAL flag ($100006), and done flag = 1 ($100008).
    let code = [
        0x46fc, 0x2700, 0x4279, 0x0010, 0x0008, 0x3039, 0x003c, 0x0006, 0xee48, 0x0c40, 0x0100,
        0x66f2, 0x323c, 0x01ff, 0x7400, 0x7601, 0x7800, 0x7a00, 0x3c3c, 0x0100, 0x3039, 0x003c,
        0x0006, 0x3e00, 0x0247, 0x0008, 0x8847, 0xee48, 0xb046, 0x67ec, 0x0c40, 0x0100, 0x6604,
        0x4a45, 0x661a, 0x5243, 0x3c00, 0xb041, 0x6402, 0x3200, 0xb042, 0x6302, 0x3400, 0x0c40,
        0x0100, 0x64cc, 0x7a01, 0x60c8, 0x33c1, 0x0010, 0x0000, 0x33c2, 0x0010, 0x0002, 0x33c3,
        0x0010, 0x0004, 0x33c4, 0x0010, 0x0006, 0x33fc, 0x0001, 0x0010, 0x0008, 0x60fe,
    ];
    words(&mut p, 0x100, &code);
    Cartridge {
        p: p.into_boxed_slice(),
        m1: z80_program().into_boxed_slice(),
        ..Cartridge::default()
    }
}

#[test]
fn pal_and_ntsc_synthetic_program_reads_raster_counter_and_counts_lines() {
    for (
        variant,
        tv,
        expected_min,
        expected_lines,
        expected_pal_bit,
        expected_height,
        expected_rate,
    ) in [
        (
            BoardVariant::Aes,
            TvStandard::Ntsc,
            0x0f8_u16,
            264_u16,
            0_u16,
            224,
            (8_055_943, 135_168),
        ),
        (
            BoardVariant::AesPal,
            TvStandard::Pal,
            0x0c8_u16,
            312_u16,
            0x0008_u16,
            256,
            (8_055_943, 159_744),
        ),
    ] {
        let mut sys = System::neogeo_boot_variant(
            variant,
            firmware(Board::Aes),
            Some(raster_counter_cartridge()),
            &CabinetBoot::default(),
            &CardBoot::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        assert_eq!(sys.neogeo_variant(), Some(variant));
        assert_eq!(sys.neogeo_tv_standard(), tv);
        assert_eq!(sys.neogeo_field_rate(), expected_rate);
        assert_eq!(sys.neogeo_video().height(), expected_height);

        // Run three fields so polling always catches V=$0100 and completes a full wrap.
        let field = sys.neogeo_field_ticks();
        assert_eq!(field, u64::from(expected_lines) * 384 * 4 * 16_000);
        run(&mut sys, 3 * field);
        assert_eq!(work_word(&sys, 0x08), 1, "{tv:?} loop finished");
        assert_eq!(work_word(&sys, 0x00), expected_min, "{tv:?} min V");
        assert_eq!(work_word(&sys, 0x02), 0x01ff, "{tv:?} max V");
        assert_eq!(work_word(&sys, 0x04), expected_lines, "{tv:?} lines");
        assert_eq!(work_word(&sys, 0x06), expected_pal_bit, "{tv:?} PAL bit");
    }

    // MVS has no PAL board row.
    let err = System::neogeo_boot_with_tv(
        Board::Mvs,
        TvStandard::Pal,
        firmware(Board::Mvs),
        None,
        &CabinetBoot::default(),
        &CardBoot::default(),
        NonZeroU64::MIN,
    )
    .err()
    .expect("PAL MVS must be rejected");
    assert_eq!(err, BootError::VariantMismatch);

    // NTSC and PAL AES identities differ so savestates cannot cross-load.
    let ntsc = System::neogeo_boot_with_tv(
        Board::Aes,
        TvStandard::Ntsc,
        firmware(Board::Aes),
        None,
        &CabinetBoot::default(),
        &CardBoot::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let pal = System::neogeo_boot_with_tv(
        Board::Aes,
        TvStandard::Pal,
        firmware(Board::Aes),
        None,
        &CabinetBoot::default(),
        &CardBoot::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_ne!(
        ntsc.neogeo_state_identity().0,
        pal.neogeo_state_identity().0
    );
}

#[test]
fn aes_variants_latch_vblank_and_reload_the_timer_at_the_field_cut() {
    // Keep interrupts masked. Wait for active display (V = $120) so that
    // setting MODE bit 6 cannot trigger an immediate VBlank reload.
    let program = [
        0x46fc, 0x2700, // MOVE #$2700,SR
        0x3039, 0x003c, 0x0006, // MOVE.W $3C0006.l,D0
        0x0240, 0xff80, // ANDI.W #$FF80,D0
        0x0c40, 0x9000, // CMPI.W #($120 << 7),D0
        0x66f0, // BNE.S to the mode read
        0x33fc, 1, 0x003c, 0x000e, // Enable TIMERSTOP
        0x33fc, 0, 0x003c, 0x0008, // Timer high
        0x33fc, 3072, 0x003c, 0x000a, // Eight lines of dots
        0x33fc, 0x50, 0x003c, 0x0006, // Reload on blank, raster IRQ enabled
        0x33fc, 7, 0x003c, 0x000c, // Acknowledge all requests
    ];
    let master = 16_000_u64;
    let dot = 4 * master;
    let line = 384 * dot;
    for (variant, lines, blank_line, pause) in [
        (BoardVariant::Aes, 264, 1, 0),
        (BoardVariant::AesPal, 312, 0, 48),
    ] {
        let mut sys = boot_variant_program(variant, &CardBoot::default(), &program).unwrap();
        let field = lines * line;
        let blank = field + blank_line * line + 58 * master;
        let reload = field + 1_146 * master;
        // The dot counter starts on the dot containing label 1146.
        let expiry = field + (8 + pause) * line + 286 * dot;
        run(&mut sys, field);
        assert!(sys.machine().memory.video.timer_stop());
        assert_eq!(sys.machine().controls.regs.irq.flops(), 0);
        for edge in [blank.min(reload), blank.max(reload)] {
            run(&mut sys, edge);
            if edge == blank {
                assert_eq!(sys.machine().controls.regs.irq.flops(), 0);
            } else {
                assert_ne!(sys.machine().memory.video.timer_deadline(), expiry);
            }
            run(&mut sys, edge + 1);
            if edge == blank {
                assert_eq!(sys.machine().controls.regs.irq.flops(), irq::VBLANK);
            } else {
                assert_eq!(sys.machine().memory.video.timer_deadline(), expiry);
            }
        }
        run(&mut sys, expiry);
        assert_eq!(sys.machine().controls.regs.irq.level(), 1);
        run(&mut sys, expiry + 1);
        assert_eq!(
            sys.machine().controls.regs.irq.flops(),
            irq::VBLANK | irq::RASTER
        );
        assert_eq!(sys.machine().controls.regs.irq.level(), 2);
    }
}

#[test]
fn pal_timer_stop_register_survives_file_round_trip() {
    let mut p = vec![0; 0x10_0000];
    // Write $3C000E = 1 (enable PAL timer stop), then spin.
    words(
        &mut p,
        0x100,
        &[
            0x46fc, 0x2700, // MOVE #$2700,SR
            0x33fc, 0x0001, 0x003c, 0x000e, // MOVE.W #1,$3C000E.l
            0x60fe, // BRA.S .
        ],
    );
    let cart = Cartridge {
        p: p.into_boxed_slice(),
        m1: z80_program().into_boxed_slice(),
        ..Cartridge::default()
    };
    let boot = |variant| {
        System::neogeo_boot_slots(
            variant,
            firmware(Board::Aes),
            &[Some(cart.clone())],
            &CabinetBoot::default(),
            &CardBoot::default(),
            &[],
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut sys = boot(BoardVariant::AesPal);
    let field = sys.neogeo_field_ticks();
    assert_eq!(field, 7_667_712_000);
    run(&mut sys, field);
    assert!(tamper(&mut sys, |m| m.memory.video.timer_stop()));

    let mut scratch = sys.state_scratch();
    let (size, _) = sys.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = sys.save_neogeo_file(&mut file, &mut scratch).unwrap();

    let mut restored = boot(BoardVariant::AesPal);
    assert!(!tamper(&mut restored, |m| m.memory.video.timer_stop()));
    restored
        .load_neogeo_file(
            &file[..len],
            &mut scratch,
            &mut top_state::file::Directory::new(64),
        )
        .unwrap();
    assert!(tamper(&mut restored, |m| m.memory.video.timer_stop()));
    assert_eq!(hash(&mut restored), hash(&mut sys));
    run(&mut sys, 2 * field);
    run(&mut restored, 2 * field);
    assert_eq!(hash(&mut restored), hash(&mut sys));

    let mut ntsc = boot(BoardVariant::Aes);
    let before = hash(&mut ntsc);
    assert!(
        ntsc.load_neogeo_file(
            &file[..len],
            &mut scratch,
            &mut top_state::file::Directory::new(64),
        )
        .is_err()
    );
    assert_eq!(hash(&mut ntsc), before);
}

struct BusTrace {
    enabled: bool,
    events: Vec<top_bus::NeoBusEvent>,
}

impl BusTrace {
    const fn new(enabled: bool) -> Self {
        Self {
            enabled,
            events: Vec::new(),
        }
    }
}

impl Observer for BusTrace {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;
    const NEO_BUS_TELEMETRY: bool = true;

    fn wants_neo_bus(&self) -> bool {
        self.enabled
    }

    fn neo_bus(&mut self, event: top_bus::NeoBusEvent) {
        self.events.push(event);
    }

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for BusTrace {
    type Mark = usize;

    fn mark(&mut self) -> Self::Mark {
        self.events.len()
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.events.truncate(*mark);
    }
}

fn telemetry_z80() -> Vec<u8> {
    let mut m = vec![0; 0x1_0000];
    // LD A,0; OUT (08),A (enable NMI); HALT; JR -3
    m[..7].copy_from_slice(&[0x3e, 0x00, 0xd3, 0x08, 0x76, 0x18, 0xfd]);
    // NMI: IN A,(00); OUT (0C),A; OUT (04),A; OUT (05),A; OUT (18),A; RETN
    m[0x66..0x72].copy_from_slice(&[
        0xdb, 0x00, 0xd3, 0x0c, 0xd3, 0x04, 0xd3, 0x05, 0xd3, 0x18, 0xed, 0x45,
    ]);
    m
}

fn telemetry_cartridge() -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    for vector in [0x64, 0x68, 0x6c] {
        p[vector..vector + 4].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    }
    words(
        &mut p,
        0x100,
        &[
            0x46fc, 0x2000, // MOVE #$2000,SR (allows cold-boot IRQ3)
            0x33fc, 0x1234, 0x003c, 0x0000, // MOVE.W #$1234,$3C0000.l (VRAMADDR)
            0x33fc, 0x5678, 0x003c, 0x0002, // MOVE.W #$5678,$3C0002.l (VRAMRW)
            0x33fc, 0x1234, 0x0040, 0x0000, // MOVE.W #$1234,$400000.l (palette word)
            0x13fc, 0x00ab, 0x0040, 0x0002, // MOVE.B #$AB,$400002.l (palette high lane)
            0x13fc, 0x00cd, 0x0040, 0x0003, // MOVE.B #$CD,$400003.l (palette low lane)
            0x13fc, 0x005a, 0x0032, 0x0000, // MOVE.B #$5A,$320000.l (sound command)
            0x13fc, 0x0001, 0x0030, 0x0001, // MOVE.B #1,$300001.l (byte watchdog kick)
            0x33fc, 0x0000, 0x0030, 0x0000, // MOVE.W #0,$300000.l (word watchdog kick)
            0x33fc, 0x0030, 0x003c, 0x0006, // MOVE.W #$0030,$3C0006.l (IRQ2 enable + reload)
            0x33fc, 0x0000, 0x003c, 0x0008, // MOVE.W #0,$3C0008.l (timer high)
            0x33fc, 0x0200, 0x003c, 0x000a, // MOVE.W #$0200,$3C000A.l (timer low: 512 dots)
            0x1239, 0x0032, 0x0000, // MOVE.B $320000.l,D1 (reply byte read)
            0x3439, 0x0032, 0x0000, // MOVE.W $320000.l,D2 (reply word read)
            0x60f2, // BRA.S $015C
        ],
    );
    words(
        &mut p,
        0x200,
        &[
            0x5279, 0x0010, 0x0002, // ADDQ.W #1,$100002.l
            0x33fc, 0x0007, 0x003c, 0x000c, // MOVE.W #7,$3C000C.l (ack all IRQs)
            0x4e73, // RTE
        ],
    );
    Cartridge {
        p: p.into_boxed_slice(),
        m1: telemetry_z80().into_boxed_slice(),
        ..Cartridge::default()
    }
}

fn assert_irq_and_video_events(events: &[top_bus::NeoBusEvent]) {
    use top_bus::{NeoBusEvent, neo_irq};

    let has = |pred: &dyn Fn(&NeoBusEvent) -> bool| events.iter().any(pred);
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::Ipl { level: 3, sources, at: 0 } if sources & neo_irq::POWER_ON != 0
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::IrqAccept {
            level: 3,
            vector: Some(27),
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::Ipl { level: 1, sources, .. } if sources & neo_irq::VBLANK != 0
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::IrqAccept {
            level: 1,
            vector: Some(25),
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::Ipl { level: 2, sources, .. } if sources & neo_irq::TIMER != 0
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::IrqAccept {
            level: 2,
            vector: Some(26),
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::Ipl {
            level: 0,
            sources: 0,
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::LspcWrite {
            port: 0,
            value: 0x1234,
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::LspcWrite {
            port: 2,
            value: 0x5678,
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::LspcWrite {
            port: 12,
            value: 7,
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::PaletteWrite {
            offset: 0,
            value: 0x1234,
            lanes: 0b11,
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::PaletteWrite {
            offset: 2,
            value: 0xab00,
            lanes: 0b10,
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::PaletteWrite {
            offset: 3,
            value: 0x00cd,
            lanes: 0b01,
            ..
        }
    )));
}

fn assert_mailbox_watchdog_and_reset_events(
    board: Board,
    events: &[top_bus::NeoBusEvent],
    reset_at: u64,
) {
    use top_bus::NeoBusEvent;

    let has = |pred: &dyn Fn(&NeoBusEvent) -> bool| events.iter().any(pred);
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::CommandPost {
            value: 0x5a,
            nmi: true,
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::CommandRead { value: 0x5a, .. }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::ReplyPost { value: 0x5a, .. }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::ReplyRead { value: 0x5a, .. }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::NmiGate { enabled: true, .. }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::NmiGate { enabled: false, .. }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::YmWrite {
            port: 0,
            value: 0x5a,
            ..
        }
    )));
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::YmWrite {
            port: 1,
            value: 0x5a,
            ..
        }
    )));
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, NeoBusEvent::WatchdogKick { .. }))
            .count(),
        2,
        "{board:?}: byte and word watchdog kicks"
    );
    assert!(has(&|e| matches!(
        e,
        NeoBusEvent::Reset {
            cause: NeoResetCause::Host,
            at,
        } if *at == reset_at
    )));
    // Cartridge boards have no DMA hold, sound-bus request or CD decoder.
    assert!(!has(&|e| matches!(
        e,
        NeoBusEvent::Wait { .. }
            | NeoBusEvent::SoundBus { .. }
            | NeoBusEvent::Dma { .. }
            | NeoBusEvent::CdSector { .. }
            | NeoBusEvent::CdDma { .. }
            | NeoBusEvent::CdSectorBuffered { .. }
    )));
}

#[test]
fn cartridge_bus_telemetry_reports_all_classes_without_perturbing_execution() {
    let z80 = telemetry_z80();
    let cart = telemetry_cartridge();
    for board in BOARDS {
        let field = board.grid().field();
        let reset_at = field;
        let end = at(board, field + 1_000);
        let make = || {
            let mut sys = System::neogeo_boot(
                board,
                firmware_z80(board, &z80),
                Some(cart.clone()),
                NonZeroU64::MIN,
            )
            .unwrap();
            sys.submit_neogeo(at(board, reset_at), Input::Reset)
                .unwrap();
            sys
        };

        let mut plain = make();
        let mut plain_slot = plain.slot();
        assert_eq!(
            plain.run_until(&mut Play, end, &mut plain_slot),
            RunOutcome::Reached(end)
        );
        let expected_hash = hash(&mut plain);

        let mut disabled = make();
        let mut disabled_slot = disabled.slot();
        let mut disabled_inspect = Inspect::trace(BusTrace::new(false), TableKind::Exact);
        assert_eq!(
            disabled.run_until(&mut disabled_inspect, end, &mut disabled_slot),
            RunOutcome::Reached(end)
        );
        assert!(disabled_inspect.obs.events.is_empty());
        assert_eq!(hash(&mut disabled), expected_hash);

        let mut active = make();
        let mut active_slot = active.slot();
        let mut active_inspect = Inspect::trace(BusTrace::new(true), TableKind::Exact);
        assert_eq!(
            active.run_until(&mut active_inspect, end, &mut active_slot),
            RunOutcome::Reached(end)
        );
        assert_eq!(hash(&mut active), expected_hash);

        let events = &active_inspect.obs.events;
        assert!(
            events.windows(2).all(|w| w[0].at() <= w[1].at()),
            "{board:?}: events must be timestamp-monotonic"
        );
        assert_irq_and_video_events(events);
        assert_mailbox_watchdog_and_reset_events(board, events, reset_at);
    }
}

#[test]
fn cartridge_watchdog_expiry_emits_reset_event() {
    use top_bus::NeoBusEvent;

    let mut sys = boot_with(Board::Mvs, false);
    let due = sys.machine().controls.regs.watchdog.due();
    run(&mut sys, due - 10_000);
    let mut slot = sys.slot();
    let mut inspect = Inspect::trace(BusTrace::new(true), TableKind::Exact);
    let end = at(Board::Mvs, due + 10_000);
    assert_eq!(
        sys.run_until(&mut inspect, end, &mut slot),
        RunOutcome::Reached(end)
    );
    assert!(inspect.obs.events.iter().any(|e| matches!(
        e,
        NeoBusEvent::Reset {
            cause: NeoResetCause::Watchdog,
            at,
        } if *at == due
    )));
}
