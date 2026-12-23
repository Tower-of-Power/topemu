// SPDX-License-Identifier: MPL-2.0
use super::{Board, FileMachine, MdMachine, RecordPhase, StateError, Stateful, Time};
use crate::md::tests::support;
use crate::{Play, RunOutcome};
use alloc::vec;
use top_bus::Transaction;

#[test]
fn cpu_records_at_generated_cuts() {
    // Use the writer's own states as the positive corpus, including the
    // reset sequence, before sampling the two independent CPU loops.
    let mut rom = support::header();
    support::sound_boot(&mut rom, &[0x21, 0, 0x10, 0x34, 0x18, 0xfd]);
    support::emit(&mut rom, &[0x5279, 0x00ff, 0, 0x60f8]);
    let open = |id| support::machine(Board::EARLY_NTSC, &rom, id);
    let mut source = open(1);
    let mut dest = open(2);
    let mut tools = dest.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let mut seed = 1_u64;
    let mut edge = 0;
    let mut checked = [0; 2];
    for _ in 0..192 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        edge += 1 + (seed >> 48) % 550;
        let cut = Time::md(edge);
        assert_eq!(
            source.run_until(&mut Play, cut, &mut source.slot()),
            RunOutcome::Reached(cut)
        );
        let machine = &source.machine.sys;
        let original = machine.seed();
        for (i, count) in checked.iter_mut().enumerate() {
            let mut off_grid = original;
            off_grid.island.board.reset[i].tap_edge += 1;
            assert_eq!(
                MdMachine::validate_image(&off_grid, machine.config(), cut),
                Err(StateError::InvalidScalar)
            );
            let tx = original.island.board.transactions[i];
            if tx.phase() == RecordPhase::Idle || tx.is_abandoned() {
                continue;
            }
            let mut req = *tx.req();
            match seed >> 62 {
                0 => req.seq = req.seq.wrapping_add(1),
                1 => req.addr ^= 1,
                2 => req.fc ^= 1,
                _ => req.data ^= 1,
            }
            // Keep the transaction internally well formed. Only its
            // agreement with the CPU distinguishes this request.
            let mut changed = original;
            let mut other = Transaction::posted(req);
            if tx.phase() == RecordPhase::Granted {
                assert!(other.grant(tx.target(), tx.timing(), tx.charged()));
            } else if tx.phase() == RecordPhase::Effected {
                continue;
            }
            changed.island.board.transactions[i] = other;
            assert_eq!(
                MdMachine::validate_image(&changed, machine.config(), cut),
                Err(StateError::InvalidScalar),
                "master {i} at {edge}"
            );
            *count += 1;
        }
        // Change an independent register in the positive corpus. The writer
        // recomputes all checksums and the consumer must advance through
        // further transactions after loading the resulting image.
        let mut sound = original.island.sound;
        sound.regs.bc_alt ^= u16::from_be_bytes(seed.to_be_bytes()[..2].try_into().unwrap());
        source.machine.sys.island.sound.load_scalars(&sound);
        // A receiving edge that falls off the CPU clock grid is a File
        // refusal, including when the checksums come from the normal writer.
        // The destination may already be running a different cut.
        let receiver = usize::from(seed & 1 != 0);
        source.machine.sys.island.board.state.reset[receiver].tap_edge += 1;
        let n = source.save_file(&mut bytes, &mut tools).unwrap();
        source.machine.sys.island.board.state.reset[receiver] =
            original.island.board.reset[receiver];
        let before = dest.cut();
        let (mut scratch, mut cache) = dest.hash_tools();
        let hash = dest.state_hash(&mut scratch, &mut cache).unwrap();
        assert_eq!(
            dest.load_file(&bytes[..n], &mut tools),
            Err(super::Error::Scalar(StateError::InvalidScalar))
        );
        assert_eq!(dest.cut(), before);
        assert_eq!(dest.state_hash(&mut scratch, &mut cache).unwrap(), hash);
        let n = source.save_file(&mut bytes, &mut tools).unwrap();
        dest.load_file(&bytes[..n], &mut tools).unwrap();
        let end = Time::md(edge + 500);
        assert_eq!(
            dest.run_until(&mut Play, end, &mut dest.slot()),
            RunOutcome::Reached(end)
        );
    }
    assert!(checked.iter().all(|count| *count > 10), "{checked:?}");
}

#[test]
fn md_file_rejects_a_68000_grant_without_its_initial_receipt() {
    check_undelivered_grant(0, 5628);
}

#[test]
fn md_file_rejects_a_z80_grant_without_its_initial_receipt() {
    check_undelivered_grant(1, 5445);
}

fn check_undelivered_grant(master: usize, grant: u64) {
    let mut rom = support::header();
    support::sound_boot(&mut rom, &[0x3a, 0, 0x80, 0x18, 0xfb]);
    support::emit(&mut rom, &[0x5279, 0x00ff, 0, 0x60f8]);
    let mut source = support::machine(Board::EARLY_NTSC, &rom, 1);
    let mut dest = support::machine(Board::EARLY_NTSC, &rom, 2);
    let mut slot = source.slot();
    let mut tools = dest.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    // Find an actual ungranted-to-granted transition. Exact mode keeps
    // the receipt visible; ordinary Play can retire it in the start call.
    let mut found = None;
    let mut exact = crate::Inspect::trace(crate::Silent, crate::TableKind::Exact);
    for edge in 1..=grant + 10_000 {
        let cut = Time::md(edge);
        assert_eq!(
            source.run_until(&mut exact, cut, &mut slot),
            RunOutcome::Reached(cut)
        );
        let posted = source.machine.sys.seed();
        if matches!(
            posted.island.board.transactions[master].phase(),
            RecordPhase::Granted | RecordPhase::Effected
        ) {
            continue;
        }
        let next = Time::md(edge + 1);
        assert_eq!(
            source.run_until(&mut exact, next, &mut slot),
            RunOutcome::Reached(next)
        );
        if source.machine.sys.seed().island.board.transactions[master].phase()
            == RecordPhase::Granted
        {
            found = Some((edge, posted));
            break;
        }
    }
    let (grant, posted) = found.expect("a contended request becomes granted");
    let n = source.save_file(&mut bytes, &mut tools).unwrap();
    dest.load_file(&bytes[..n], &mut tools).unwrap();

    let granted = source.machine.sys.seed();
    let tx = granted.island.board.transactions[master];
    assert_eq!(tx.phase(), RecordPhase::Granted);
    assert_eq!(tx.timing().grant, grant);
    if posted.island.board.transactions[master].phase() == RecordPhase::Posted {
        assert_eq!(tx.req(), posted.island.board.transactions[master].req());
    }
    let n = source.save_file(&mut bytes, &mut tools).unwrap();
    dest.load_file(&bytes[..n], &mut tools).unwrap();

    let sys = &mut source.machine.sys;
    if master == 0 {
        sys.island.main.load_scalars(&posted.island.main);
    } else {
        sys.island.sound.load_scalars(&posted.island.sound);
    }
    let n = source.save_file(&mut bytes, &mut tools).unwrap();
    assert_eq!(
        dest.load_file(&bytes[..n], &mut tools),
        Err(super::Error::Scalar(StateError::InvalidScalar))
    );
}

/// A pending EEPROM page of the main cartridge is a change edge of the slot,
/// so no cut lies after its deadline. The cartridge state is built by hand:
/// one byte latched by a stand-alone parallel EEPROM board, placed in the
/// image of a machine that ran past the deadline.
#[test]
fn md_file_refuses_an_overdue_main_cartridge_eeprom_deadline() {
    use top_bus::{CycleKind, CycleReq, Size};
    use top_cart::{
        Board as Pcb, CartScalars, Cartridge, Image, Lane, ParallelKind, ParallelSave, Save,
        SaveGate,
    };
    let pcb = Pcb {
        save: Save::Parallel(ParallelSave {
            kind: ParallelKind::ParallelEeprom,
            start: 0x20_0001,
            end: 0x20_0fff,
            bytes: 2048,
            lane: Lane::Odd,
            retained: true,
            gate: SaveGate::Always,
            other_lane_rom: true,
        }),
        ..Pcb::linear(53_693)
    };
    let image = Image::from_raw(vec![0; 0x40_0000].into());
    let mut cart = Cartridge::new(image, pcb, *b"eepr").unwrap();
    let load = CycleReq {
        addr: 0x20_0001,
        kind: CycleKind::Write,
        size: Size::Byte,
        data: 0x5a,
        ..CycleReq::default()
    };
    cart.apply(&load, Time::md(0));
    let mut pending = CartScalars::power_on();
    cart.save_scalars(&mut pending);
    let deadline = pending
        .eeprom_deadline()
        .expect("the byte starts a page write");

    let mut rom = support::header();
    support::emit(&mut rom, &[0x60fe]);
    let mut source = support::machine(Board::EARLY_NTSC, &rom, 1);
    let mut config = source.machine.sys.config().clone();
    let super::super::MediaConfig::Native { cart: board, .. } = &mut config.media else {
        panic!("a cartridge machine");
    };
    *board = *cart.config();
    // The edge at the cut has not run yet; one edge later it is overdue.
    for (edge, expected) in [
        (deadline, Ok(())),
        (deadline + 1, Err(StateError::InvalidScalar)),
    ] {
        let cut = Time::md(edge);
        assert_eq!(
            source.run_until(&mut Play, cut, &mut source.slot()),
            RunOutcome::Reached(cut)
        );
        let idle = source.machine.sys.seed();
        assert_eq!(MdMachine::validate_image(&idle, &config, cut), Ok(()));
        let mut forged = idle;
        forged.cart = pending;
        assert_eq!(
            MdMachine::validate_image(&forged, &config, cut),
            expected,
            "cut {edge}, deadline {deadline}"
        );
    }
}

/// A machine left inside a scheduler pass has no state to publish. Each
/// session entry says so by name, and nothing reaches the caller's sink.
#[test]
fn a_provisional_machine_refuses_the_session_state_entries() {
    use crate::{Cursor, DeltaSink, MdMemoryRegion, MdScalars, PAGE, RamImportError};
    use top_state::{MemClass, MemId};

    struct Count(usize);
    impl DeltaSink<MdMachine> for Count {
        fn scalars(&mut self, _: &MdScalars) {
            self.0 += 1;
        }
        fn page(&mut self, _: MemId, _: MemClass, _: usize, _: &[u8]) {
            self.0 += 1;
        }
    }

    let mut rom = support::header();
    support::emit(&mut rom, &[0x60fe]);
    let mut md = support::machine(Board::EARLY_NTSC, &rom, 1);
    let mut scratch = md.state_scratch();
    let mut image = vec![0; md.positional_len()];
    let mut sink = Count(0);
    let cursor = Cursor::default();
    assert!(md.delta(&cursor, &mut sink, &mut scratch).is_ok());
    assert_ne!(core::mem::take(&mut sink.0), 0);

    md.machine.begin_provisional();
    assert_eq!(
        md.delta(&cursor, &mut sink, &mut scratch).err(),
        Some(StateError::Provisional)
    );
    assert_eq!(sink.0, 0);
    assert_eq!(
        md.encode(&mut image, &mut scratch),
        Err(StateError::Provisional)
    );
    let mut page = md.work_ram()[..PAGE].to_vec();
    let before = page.clone();
    page[0] ^= 0xff;
    assert_eq!(
        md.import_ram(MdMemoryRegion::WorkRam, 0, &page),
        Err(RamImportError::Provisional)
    );
    assert_eq!(&md.work_ram()[..PAGE], before);
}
