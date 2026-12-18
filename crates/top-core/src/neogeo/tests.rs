// SPDX-License-Identifier: MPL-2.0
//! Synthetic cartridge, firmware and programs (no ROM, BIOS or dump).
//!
//! The BIOS counts its entries at `$100004`, switches the vectors to the
//! cartridge and jumps to its program. The cartridge program lowers the
//! interrupt mask, posts a Z80 command, then counts at `$100000` and kicks
//! the watchdog. Its interrupt handler counts at `$100002`, acknowledges every
//! request and returns. The Z80 enables NMIs and halts. Its NMI handler
//! forwards the command to the reply latch.

use super::*;
use crate::{Inspect, Play, RuleMatch};
use alloc::{vec, vec::Vec};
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

fn firmware(board: Board) -> Firmware {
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

fn boot(board: Board) -> System<NeoGeo> {
    boot_with(board, true)
}

fn boot_with(board: Board, kick: bool) -> System<NeoGeo> {
    System::neogeo_boot(
        board,
        firmware(board),
        Some(cartridge(kick)),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn at(board: Board, edge: u64) -> Time {
    Time {
        domain: board.domain(),
        edge,
    }
}

fn run(sys: &mut System<NeoGeo>, edge: u64) {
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

const BOARDS: [Board; 2] = [Board::Mvs, Board::Aes];

#[derive(Default)]
struct Trace {
    effects: Vec<Apply>,
    grants: Vec<Reservation>,
    stop: Option<(u8, u32)>,
}

impl Observer for Trace {
    const ENABLED: bool = true;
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
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.effects.len(), self.grants.len())
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.effects.truncate(mark.0);
        self.grants.truncate(mark.1);
    }
}

#[test]
fn the_synthetic_cartridge_boots_and_runs_on_both_boards() {
    for board in BOARDS {
        let mut sys = boot(board);
        assert_eq!(sys.cut(), at(board, 0));
        assert_eq!(sys.behaviour_epoch(), BEHAVIOUR_EPOCH);
        run(&mut sys, 4 * board.grid().field());
        let regs = sys.machine.sys.controls.regs;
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
        let level = sys.machine.sys.controls.regs.irq.level();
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
        let link = sys.machine.sys.controls.regs.link;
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
                NeoGeo::reference_bounds(&sys.machine.sys, foreign, at(board, 5)),
                None
            );
            assert_eq!(
                NeoGeo::reference_bounds(&sys.machine.sys, at(board, 0), foreign),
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
        assert_eq!(sys.machine.sys.controls.regs.status_b() & 0x0f, 0b1010);
        assert_eq!(
            sys.submit_neogeo(at(board, 5), Input::Reset),
            Err(SubmitError::Past)
        );
    }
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
    sys.machine.sys.controls.regs.latch.write(0x3a_001b);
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
