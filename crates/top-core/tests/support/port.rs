// SPDX-License-Identifier: MPL-2.0
extern crate std;
use super::*;
use crate::{Board, Inspect, Play, RunOutcome, Silent, TableKind};
use core::cell::Cell;

use super::super::tests::support;

std::thread_local!(static HITS: Cell<[u64; 7]> = const { Cell::new([0; 7]) });

pub(super) fn hit(target: Target, direct: bool) {
    let i = match target {
        Target::Cartridge => 0,
        Target::WorkRam => 1,
        Target::SoundRam => 2,
        Target::Open if !direct => 6,
        _ => panic!("unexpected local storage {target:?}"),
    } + usize::from(direct) * 3;
    let mut hits = HITS.get();
    hits[i] += 1;
    HITS.set(hits);
}

#[test]
fn both_cpus_use_local_decode_and_direct_storage() {
    let mut rom = support::header();
    support::sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    support::emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    compare_local_paths(|id| support::machine(Board::EARLY_NTSC, &rom, id));
    compare_local_paths(|id| {
        crate::md::benchmark::MdCpuOnly::machine(&rom, core::num::NonZeroU64::new(id).unwrap())
    });
}

fn compare_local_paths<C: crate::Composition>(make: impl Fn(u64) -> crate::System<C>) {
    let mut play = make(1);
    let mut exact = make(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    let (mut scratch, mut cache) = play.hash_tools();
    HITS.set([0; 7]);
    for edge in [1, 21, 84, 85, 1000, 4231, 9000, 25003, 60000] {
        let cut = Time::md(edge);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            exact.state_hash(&mut scratch, &mut cache).unwrap(),
            "{} at {edge}",
            core::any::type_name::<C>()
        );
    }
    let hits = HITS.get();
    assert!(
        hits.iter().all(|&n| n > 0),
        "decode ROM/work/sound, direct ROM/work/sound, fallback: {hits:?}"
    );
}

fn svp_rom_machine() -> crate::System<crate::Md> {
    let mut rom = support::header();
    support::write(&mut rom, 0xff_0000, 0x1111, true);
    support::emit(&mut rom, &[0x60fe]);
    rom.resize(0x800, 0);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    crate::System::load_image(
        Board::EARLY_NTSC,
        &rom,
        crate::cartridge::Format::Raw,
        alloc::boxed::Box::new([]),
        &[0; 2048],
        crate::MdOptions::default(),
        core::num::NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn svp_rom_lookahead_requires_a_supported_host_beat() {
    let mut md = svp_rom_machine();
    let board = &md.machine.sys.island.board;
    let responses = DeviceResponses::<_, 3, false>(&mut md.machine.sys.chips);
    // Exercise classification of an already latched route independently
    // of the checks at grant, even for beats a 68000 would never issue.
    for (master, kind, size, addr, eligible) in [
        (MAIN, CycleKind::Fetch, Size::Word, 0x102, true),
        (MAIN, CycleKind::Read, Size::Byte, 0x102, true),
        (MAIN, CycleKind::Read, Size::Byte, 0x103, true),
        (MAIN, CycleKind::Read, Size::Word, 0x103, false),
        (MAIN, CycleKind::Read, Size::Long, 0x102, false),
        (MAIN, CycleKind::RmwRead, Size::Byte, 0x102, false),
        (MAIN, CycleKind::Read, Size::Word, 0xa1_5004, false),
        (SOUND, CycleKind::Read, Size::Byte, 0x102, false),
        (DMA, CycleKind::Read, Size::Word, 0x102, false),
    ] {
        let req = CycleReq {
            master,
            kind,
            size,
            addr,
            ..CycleReq::default()
        };
        let route = Route {
            target: Target::Svp,
            address: addr,
            buses: Resource::Main.bit(),
        };
        let entry = effect_entry::<Play, 3>(board, &responses, route, &req);
        assert_eq!(
            entry.object == Some(Object::Cartridge),
            eligible && !cfg!(feature = "md-play-reference"),
            "{req:?}"
        );
        let stepped = effect_entry::<Inspect<Silent>, 3>(board, &responses, route, &req);
        assert_eq!(stepped.object, None, "{req:?}");
    }
}

#[test]
fn svp_rom_grant_rechecks_storage_when_a_patch_changes_at_a_cut() {
    let mut md = svp_rom_machine();
    // Stop just after the grant of the immediate word. Its physical
    // reservation and latched route must survive a change of sampler.
    let mut slot = md.slot();
    let at = (1..2000)
        .step_by(7)
        .find(|&at| {
            let cut = Time::md(at);
            assert_eq!(
                md.run_until(&mut Play, cut, &mut slot),
                RunOutcome::Reached(cut)
            );
            let record = &md.machine.sys.island.board.state.transactions[0];
            record.phase() == RecordPhase::Granted && record.req().addr == 0x102
        })
        .expect("immediate fetch");
    let board = &md.machine.sys.island.board;
    assert_eq!(board.state.route(0).target, Target::Svp);
    let effect = board.state.transactions[0].pending_effect().unwrap();
    assert!(board.state.svp_buses[0].holds_through(MAIN, effect));
    let class = board.grant_classes[0].unwrap();
    assert_eq!(class.covered, !cfg!(feature = "md-play-reference"));
    assert_eq!(class.entry.object == Some(Object::Cartridge), class.covered);
    let patches = top_cheats::Patches::from_patches([top_cheats::Patch::RomWord {
        address: 0x102,
        value: 0xbeef,
    }]);
    assert!(md.set_cheats(&patches).rom);
    assert!(at < effect);
    let cut = Time::md(effect);
    assert_eq!(
        md.run_until(&mut Play, cut, &mut slot),
        RunOutcome::Reached(cut)
    );
    let board = &md.machine.sys.island.board;
    assert!(!board.grant_classes[0].unwrap().covered);
    assert!(board.state.svp_buses[0].holds_through(MAIN, effect));
    let end = Time::md(10_000);
    assert_eq!(
        md.run_until(&mut Play, end, &mut slot),
        RunOutcome::Reached(end)
    );
    assert_eq!(&md.work_ram()[..2], &[0xbe, 0xef]);
}

#[test]
fn decode_is_addressed_again_after_map_changes() {
    use super::super::decode::{MASTERS, Map};
    use top_bus::Size;
    let decode = LocalDecode {
        aperture: None,
        enabled: true,
        svp_rom: false,
        rom_before: 0x20_0000,
        rom_after: 0x20_0004,
        rom_end: 0x40_0000,
    };
    for (bank, sound_accessible, internal_boot, unlocked) in [
        (0, false, true, false),
        (0x1c0, true, false, true),
        (0x180, false, false, false),
        (0, false, true, false),
    ] {
        let map = Map {
            bank,
            sound_accessible,
            internal_boot,
            unlocked,
            tmss: true,
        };
        if unlocked {
            for addr in 0xc0_0018..=0xc0_001b {
                let read = CycleReq {
                    master: MAIN,
                    addr,
                    ..CycleReq::default()
                };
                assert_eq!(map.route(&read, MASTERS).target, Target::Float);
            }
        }
        for master in [MAIN, SOUND, 2] {
            for addr in [
                0, 0x3ffe, 0x3fff, 0x4000, 0x6000, 0x7f00, 0x8000, 0xffff, 0x1f_ffff, 0x20_0000,
                0x20_0003, 0x20_0004, 0x3f_ffff, 0x40_0000, 0xa0_0000, 0xa1_1000, 0xa1_1100,
                0xa1_1200, 0xa1_30f1, 0xa1_4000, 0xa1_4101, 0xc0_0000, 0xdf_ffff, 0xe0_0000,
                0xff_ffff, 0x1e0_0001,
            ] {
                for kind in [
                    CycleKind::Read,
                    CycleKind::Write,
                    CycleKind::Fetch,
                    CycleKind::RmwRead,
                    CycleKind::RmwWrite,
                    CycleKind::Iack,
                    CycleKind::Pin,
                    CycleKind::IoRead,
                    CycleKind::IoWrite,
                ] {
                    for size in [Size::Byte, Size::Word] {
                        let req = CycleReq {
                            master,
                            addr,
                            kind,
                            size,
                            ..CycleReq::default()
                        };
                        let reference = map.route(&req, MASTERS);
                        let eligible = match (master, reference.target) {
                            (MAIN, Target::WorkRam) => true,
                            (MAIN, Target::Cartridge) => {
                                !kind.is_write()
                                    && !(0x20_0000..=0x20_0003).contains(&reference.address)
                            }
                            (SOUND, Target::SoundRam) => addr <= 0x3fff,
                            _ => false,
                        };
                        assert_eq!(
                            decode.route(&req, internal_boot),
                            eligible.then_some(reference),
                            "{req:?}"
                        );
                        assert_eq!(LocalDecode::default().route(&req, internal_boot), None);
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "assemble the sustained DMA cartridge with make game-workloads"]
fn play_matches_exact_with_active_dma() {
    let dir = std::path::PathBuf::from(std::env::var_os("TOP_MD_TESTROM_DIR").unwrap());
    let rom = std::fs::read(dir.join("dma.bin")).unwrap();
    let mut md = support::machine(Board::EARLY_NTSC, &rom, 1);
    let mut exact = support::machine(Board::EARLY_NTSC, &rom, 2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    let (mut scratch, mut cache) = md.hash_tools();
    for edge in [2_300_000, 3_580_031, 5_980_033] {
        let cut = Time::md(edge);
        assert_eq!(
            md.run_until(&mut Play, cut, &mut md.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            md.state_hash(&mut scratch, &mut cache).unwrap(),
            exact.state_hash(&mut scratch, &mut cache).unwrap()
        );
    }
}

#[test]
fn boot_select_is_live_after_reset_and_load() {
    // Both images execute the selector write. The next fetch and the read
    // of $900 distinguish boot ROM from cartridge on each side of the edge.
    let mut cart = support::header();
    support::emit(&mut cart, &[0x3039, 0, 0x900]);
    support::write(&mut cart, 0xa1_4101, 1, false);
    support::emit(&mut cart, &[0x3239, 0, 0x900, 0x4e72, 0x2700, 0x4e71]);
    let mut firmware = cart.clone();
    firmware.resize(0x800, 0);
    cart.resize(0x900, 0);
    support::emit(&mut cart, &[0xbeef]);
    let make = |id| {
        let board = Board {
            tmss: true,
            boot_tmss: true,
            version: 1,
            ..Board::EARLY_NTSC
        };
        let mut md = crate::System::power_on(
            board,
            cart.clone().into(),
            firmware.clone().into(),
            core::num::NonZeroU64::new(id).unwrap(),
        )
        .unwrap();
        md.submit_reset(Time::md(8001), true).unwrap();
        md.submit_reset(Time::md(8401), false).unwrap();
        md
    };
    let mut play = make(1);
    let mut exact = make(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    HITS.set([0; 7]);
    let mut boot = play.slot();
    let (mut scratch, mut cache) = play.hash_tools();
    for edge in [1, 7999, 8002, 8402, 12000] {
        let cut = Time::md(edge);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            exact.state_hash(&mut scratch, &mut cache).unwrap(),
            "cut {edge}"
        );
        if edge == 1 {
            play.save(&mut boot).unwrap();
        }
    }
    let final_hash = exact.state_hash(&mut scratch, &mut cache).unwrap();
    play.load(&mut boot).unwrap();
    play.run_until(&mut Play, Time::md(12000), &mut play.slot());
    assert_eq!(
        play.state_hash(&mut scratch, &mut cache).unwrap(),
        final_hash
    );
    assert_eq!(play.main_registers().d[1] & 0xffff, 0xbeef);
    assert!(
        HITS.get()[0] > 0,
        "external selection never reached the ROM descriptor"
    );
}

/// Drive the port at the exact cut, including requests that a conforming
/// CPU would already have stopped issuing. Refusal is a port obligation.
#[test]
fn same_entry_checks_bound_horizon_and_witness_again() {
    use crate::{
        Composition, Md, System,
        md::{MdMachine, MdScalars},
    };
    struct PortFixture;
    impl Composition for PortFixture {
        type Machine = MdMachine;
        const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;
        fn table(kind: TableKind) -> &'static ResourceTable {
            Md::table(kind)
        }
        fn scalar_seed(m: &MdMachine) -> MdScalars {
            Md::scalar_seed(m)
        }
        fn run<X: Exec>(m: &mut MdMachine, exec: &mut Execution<'_, X>, _: u64) {
            let sources = [(0, false), (NEVER, false), (NEVER, false)];
            let decode = m.chips.local_decode(false);
            let mut effect_deadline = NEVER;
            let mut port = Port::<_, _, 3, 0> {
                board: &mut m.island.board,
                exec,
                extension: DeviceResponses::<_, 3, false>(&mut m.chips),
                i: 0,
                bound: 420,
                horizon: 420,
                foreign: 0,
                device_deadline: &mut None,
                effect_deadline: &mut effect_deadline,
                at: 0,
                grant: false,
                sources: &sources,
                active: 1,
                decode,
                clock: super::super::MAIN_CLOCK,
                refusal: None,
                floor_audit: &mut FloorAudit::new(),
            };
            let mut req = CycleReq {
                addr: 0xe0_0000,
                size: top_bus::Size::Word,
                ..CycleReq::default()
            };
            let route = decode.route(&req, false).unwrap();
            let Access::Done(first) = port.cycle(&req) else {
                panic!("first work RAM read");
            };
            assert!(port.can_look_ahead(route, &req, first.effect, true));
            port.horizon = first.effect;
            assert!(!port.can_look_ahead(route, &req, first.effect, true));
            port.horizon = 420;
            port.board.state.reservations[0] = Arbiter::reserved_for_test(SOUND, first.end + M);
            assert!(!port.can_look_ahead(route, &req, first.effect, true));
            req.seq += 1;
            req.request = Time::md(first.end + M);
            port.bound = req.request.edge;
            assert_eq!(port.cycle(&req), Access::Posted);
            assert_eq!(
                port.board.state.transactions[0].phase(),
                RecordPhase::Posted
            );
        }
    }
    let base = support::machine(Board::EARLY_NTSC, &support::header(), 1);
    let mut fixture = System::<PortFixture>::new(base.machine);
    fixture.run_until(&mut Play, Time::md(420), &mut fixture.slot());
}

#[test]
fn banked_z80_reads_follow_the_written_bank() {
    // Read through bank two, shift in zero, then repeat the same CPU read.
    let mut rom = support::header();
    support::sound_boot(
        &mut rom,
        &[
            0x3a, 0x00, 0x80, // LD A,($8000)
            0x32, 0x00, 0x10, // LD ($1000),A
            0xaf, 0x32, 0x00, 0x60, // XOR A / LD ($6000),A
            0x3a, 0x00, 0x80, 0x32, 0x01, 0x10, 0x76,
        ],
    );
    support::emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    rom.resize(0x10002, 0);
    rom[0x8000] = 0xa5;
    rom[0x10000] = 0x5a;
    let make = |id| {
        let mut md = support::machine(Board::EARLY_NTSC, &rom, id);
        md.machine.sys.island.board.state.seed_bank(2);
        md
    };
    let mut play = make(1);
    let mut exact = make(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    let (mut scratch, mut cache) = play.hash_tools();
    for edge in [8000, 16101, 40000] {
        let cut = Time::md(edge);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            exact.state_hash(&mut scratch, &mut cache).unwrap()
        );
    }
    assert_eq!(&play.sound_ram()[0x1000..0x1002], &[0x5a, 0xa5]);
}

#[test]
fn cpu_only_fixture_requires_rom_backing() {
    let req = CycleReq {
        master: MAIN,
        kind: CycleKind::Fetch,
        addr: 0x100,
        ..CycleReq::default()
    };
    assert!(().local_decode(false).route(&req, false).is_none());
}

#[test]
fn sound_reset_and_tmss_relock_change_the_next_decode() {
    // Keep BUSREQ asserted. Only the sound reset level changes between
    // the two reads. Then access the same VDP status mirror across relock.
    let mut rom = support::header();
    support::write(&mut rom, 0xa1_1100, 0x100, true);
    support::write(&mut rom, 0xa1_1200, 0x100, true);
    support::emit(&mut rom, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
    support::write(&mut rom, 0xa0_0006, 0x5a, false);
    support::emit(&mut rom, &[0x1039, 0x00a0, 6]); // MOVE.B to D0
    support::write(&mut rom, 0xa1_1200, 0, true);
    support::emit(&mut rom, &[0x1239, 0x00a0, 6]); // MOVE.B to D1
    support::write(&mut rom, 0xa1_1000, 0x100, true);
    support::write(&mut rom, 0xa1_4000, 0x5345, true);
    support::write(&mut rom, 0xa1_4002, 0x4741, true);
    support::emit(&mut rom, &[0x3439, 0x00c0, 4, 0x7601]); // status to D2, mark in D3
    support::write(&mut rom, 0xa1_4000, 0, true);
    support::emit(&mut rom, &[0x3439, 0x00c0, 4, 0x7602, 0x60fe]);
    let board = Board {
        tmss: true,
        version: 1,
        ..Board::EARLY_NTSC
    };
    let mut play = support::machine(board, &rom, 1);
    let mut exact = support::machine(board, &rom, 2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    let (mut scratch, mut cache) = play.hash_tools();
    for edge in [4111, 8181, 16_777, 45_000] {
        let cut = Time::md(edge);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            exact.state_hash(&mut scratch, &mut cache).unwrap()
        );
    }
    assert_eq!(play.main_registers().d[0] & 0xff, 0x5a);
    assert_eq!(
        play.main_registers().d[3],
        1,
        "relocked VDP must leave the CPU waiting"
    );
}

#[test]
fn certified_rom_has_linear_backing_on_every_board() {
    // Direct completion samples a certified beat as linear ROM. The general
    // path makes it storage only where `linear_rom` answers, so certification
    // must stay inside that set on mapper, save, serial and J-Cart boards.
    use super::super::chips::Chips;
    use top_bus::Size;
    use top_cart::{
        Board as Pcb, Cartridge, Eeprom, Image, Lane, Mapper, ParallelKind, ParallelSave, Part,
        Save, SaveGate, Wiring,
    };
    let sram = |start, end, lane| {
        Save::Parallel(ParallelSave {
            start,
            end,
            lane,
            bytes: 0x8000,
            gate: SaveGate::Standard {
                protect_wired: false,
            },
            kind: ParallelKind::Sram,
            retained: true,
            other_lane_rom: lane != Lane::Both,
        })
    };
    let serial = Save::Eeprom(Eeprom {
        part: Part::X24c01,
        wiring: Wiring::Sega,
        straps: 0,
        page_ticks: 1,
    });
    let saves = [
        Save::None,
        sram(0x20_0001, 0x20_3fff, Lane::Odd),
        sram(0x20_0000, 0x20_fffe, Lane::Even),
        sram(0x3f_c000, 0x3f_ffff, Lane::Both),
        serial,
    ];
    let edges = [
        0x1f_ffff, 0x20_0000, 0x20_0001, 0x20_3fff, 0x20_4000, 0x20_fffe, 0x20_ffff, 0x21_0000,
        0x3f_bfff, 0x3f_c000, 0x3f_ffff,
    ];
    let mut certified = 0_u32;
    for mapper in [Mapper::Linear, Mapper::Ssf, Mapper::Svp] {
        for save in saves {
            for jcart in [false, true] {
                let pcb = Pcb {
                    mapper,
                    save,
                    jcart,
                    ..Pcb::linear(53_693)
                };
                let image = Image::from_raw(std::vec![0; 0x40_0000].into());
                let cart = Cartridge::new(image, pcb, *b"port").unwrap();
                let chips = Chips::new(
                    Board::EARLY_NTSC,
                    crate::md::pbc::Media::Native(cart),
                    None,
                    crate::MdOptions::default(),
                    false,
                );
                let decode = chips.local_decode(false);
                for addr in (0..0x40_0000).step_by(0x3ff).chain(edges) {
                    let req = CycleReq {
                        master: MAIN,
                        addr,
                        kind: CycleKind::Read,
                        size: Size::Byte,
                        ..CycleReq::default()
                    };
                    if decode.route(&req, false).is_some() {
                        certified += 1;
                        assert!(
                            chips.slot.cart.native().unwrap().linear_rom(addr).is_some(),
                            "{mapper:?} {save:?} J-Cart {jcart} at {addr:#x}"
                        );
                    }
                }
            }
        }
    }
    assert!(certified > 0);
}
