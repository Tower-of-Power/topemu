// SPDX-License-Identifier: MPL-2.0
//! Memory watches and field-entry cheats on the debugger's synthetic loop.

use top_cheats::{Kind, Patch, Patches, Support, System as CheatSystem, decode};
use top_host_api::{AchievementMemory, EnhancementClass, IntegrityClaim, MemoryDescriptor};

use super::*;

fn codes<const N: usize>(list: [&str; N]) -> Patches {
    Patches::from_patches(list.map(|code| decode(CheatSystem::Psx, Kind::Ram, code).unwrap()))
}

#[test]
fn psx_watches_use_physical_addresses_and_achievements_read_flat_ram_without_effects() {
    let mut session = loop_session();
    session.edit_memory(BUS, 0x8060_0000, &[0x42]).unwrap();
    session.edit_memory(RAM, 0xffff, &[1, 2]).unwrap();
    session.edit_memory(RAM, 0x1f_fffe, &[3, 4]).unwrap();
    session.edit_memory(SCRATCHPAD, 0, &[5, 6]).unwrap();
    session.edit_memory(SCRATCHPAD, 0x3ff, &[7]).unwrap();
    let rule = session
        .set_rule(watch(bus_filter(0..=0x1f80_03ff, AccessKind::Read)))
        .unwrap();
    let hash = session.state_hash().unwrap();
    let history = session.system().history_stamp();
    let report = session.integrity();
    let map = session.memory();
    let region = |start, len| MemoryDescriptor {
        space: BUS,
        start,
        len,
        read_only: true,
        big_endian: false,
    };
    assert_eq!(
        map.descriptors(),
        &[region(0, 0x20_0000), region(0x1f80_0000, 0x400)]
    );
    assert_eq!(map.view(0).unwrap().len(), 0x20_0000);
    assert_eq!(map.view(1).unwrap().len(), 0x400);
    assert_eq!(map.view(0).unwrap()[0], 0x42);
    assert_eq!(map.view(1).unwrap()[0x3ff], 7);
    assert!(map.view(2).is_none());
    assert!(map.view(usize::MAX).is_none());

    assert_eq!(session.achievement_console(), None);
    assert_eq!(session.achievement_map_id(), Some(12));
    assert_eq!(session.read_achievement_byte(0), Some(0x42));
    let mut out = [0; 4];
    assert_eq!(session.read_achievement_memory(0xffff, &mut out[..2]), 2);
    assert_eq!(out[..2], [1, 2]);
    assert_eq!(session.read_achievement_memory(0x1f_fffe, &mut out), 4);
    assert_eq!(out, [3, 4, 5, 6]);
    assert_eq!(session.read_achievement_memory(0x20_03ff, &mut out), 1);
    assert_eq!(session.read_achievement_memory(0, &mut []), 0);
    for address in [0x20_0400, 0x1f80_0000, 0x8000_0000, 0xa000_0000, u32::MAX] {
        assert_eq!(session.read_achievement_memory(address, &mut out), 0);
        assert_eq!(session.read_achievement_byte(address), None);
    }
    assert_eq!(out, [7, 4, 5, 6]);
    assert_eq!(session.rule_status(rule).unwrap().matches, 0);
    assert!(session.rule_hits().is_empty());
    assert_eq!(session.integrity(), report);
    assert_eq!(session.cut(), history.cut());
    assert!(history == session.system().history_stamp());
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn psx_cheats_apply_once_per_field_and_survive_a_state_load() {
    let mut session = loop_session();
    let saved = session.save_bytes(StateContext::File).unwrap();
    let patches = codes(["001ffffe:1234", "1f8003fe:abcd", "1f8003ff:ef"]);
    let support = session.set_cheats(patches.clone());
    assert!(support.ram && !support.rom);
    assert_eq!(session.save_bytes(StateContext::File).unwrap(), saved);
    for bad in [
        codes(["0:99", "001fffff:ffff"]),
        codes(["0:99", "1f8003ff:ffff"]),
        codes(["0:99", "80200000:11"]),
        Patches::from_patches([Patch::RomWord {
            address: 0,
            value: 1,
        }]),
    ] {
        assert_eq!(session.set_cheats(bad), Support::NONE);
        assert_eq!(session.cheats(), &patches);
    }

    // A code does not issue a bus access. The first stop is the guest's
    // instruction, and the watched mirror already sees the word.
    let watch_id = session
        .set_rule(watch(bus_filter(
            0xa07f_fffe..=0xa07f_ffff,
            AccessKind::Write,
        )))
        .unwrap();
    let id = session.set_rule(breakpoint(CALL)).unwrap();
    assert_eq!(stop(&mut session).stops[0].rule_id, id);
    let mut word = [0; 2];
    session.peek(BUS, 0xa07f_fffe, &mut word).unwrap();
    assert_eq!(word, [0x34, 0x12]);
    assert_eq!(&session.memory().view(1).unwrap()[0x3fe..], &[0xcd, 0xef]);
    assert_eq!(session.rule_status(watch_id).unwrap().matches, 0);
    session.clear_rule(watch_id).unwrap();
    session.clear_rule(id).unwrap();
    session.edit_memory(RAM, 0x1f_fffe, &[0x77]).unwrap();
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.read_achievement_byte(0x1f_fffe), Some(0x77));
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.read_achievement_byte(0x1f_fffe), Some(0x34));

    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(session.read_achievement_byte(0x1f_fffe), Some(0));
    assert_eq!(session.cheats(), &patches);
    assert!(
        run_with_phase(&mut session, ExecutionPhase::Speculative)
            .0
            .is_none()
    );
    assert_eq!(session.read_achievement_byte(0x1f_fffe), Some(0x34));
    assert_eq!(session.read_achievement_byte(0x20_03ff), Some(0xef));
    assert!(session.set_cheats(Patches::new()).ram);
    session.edit_memory(RAM, 0x1f_fffe, &[0x88]).unwrap();
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.read_achievement_byte(0x1f_fffe), Some(0x88));
}

#[test]
fn psx_cheats_and_integrity_claims_exclude_each_other_until_cold_boot() {
    let mut session = loop_session();
    let saved = session.save_bytes(StateContext::File).unwrap();
    let poke = [RegisterPoke {
        master: CPU,
        name: "t2",
        value: 0x1234,
    }];
    let claims = [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ];
    for claim in claims {
        // Exercise dispatch with the shared gate held, without qualifying a
        // synthetic firmware image for any live service.
        session.gate.enter(claim);
        assert!(session.integrity_mode());
        assert!(session.probe().is_none());
        assert_eq!(session.set_cheats(codes(["0:ff"])), Support::NONE);
        assert_eq!(
            session.reset(ResetKind::PowerOn),
            Err(top_host_api::EventError::Refused)
        );
        assert_eq!(
            session.load_bytes(StateContext::File, &saved),
            Err(top_host_api::StateError::Refused)
        );
        assert_eq!(
            session.edit_memory(RAM, 0, &[0x99]),
            Err(DebugError::Refused)
        );
        assert_eq!(session.poke_registers(&poke), Err(DebugError::Refused));
        assert_eq!(
            session.load_psx_executable(&[], ""),
            Err(DebugError::Refused)
        );
        assert_eq!(session.set_rule(breakpoint(CALL)), Err(DebugError::Refused));
        assert!(session.cheats().is_empty());
        assert_eq!(session.read_achievement_byte(0), Some(0));
        assert_eq!(session.gate.active_claim(), Some(claim));
        session.gate.leave();
        assert!(!session.integrity_mode());
    }

    // Debugger memory and register edits taint the session until cold boot.
    session.edit_memory(RAM, 0, &[0x11]).unwrap();
    assert_eq!(session.outside_writes(), 1);
    assert_eq!(
        session.integrity().enhancements,
        [EnhancementClass::MachineAltering]
    );
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.outside_writes(), 0);
    assert!(session.integrity().enhancements.is_empty());

    session.poke_registers(&poke).unwrap();
    assert_eq!(session.outside_writes(), 1);
    assert_eq!(
        session.integrity().enhancements,
        [EnhancementClass::MachineAltering]
    );
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.outside_writes(), 0);

    // Loading a state records the load report and invalidates cold boot.
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert!(session.gate.is_tainted(0));
    session.reset(ResetKind::PowerOn).unwrap();
    assert!(!session.gate.is_tainted(0));

    assert!(session.set_cheats(codes(["0:ff"])).ram);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(
        session.integrity().enhancements,
        [EnhancementClass::MachineAltering]
    );
    for claim in claims {
        assert!(crate::execution::check_session(&mut session, claim).is_err());
    }
    assert!(session.set_cheats(Patches::new()).ram);
    session.reset(ResetKind::Soft).unwrap();
    for claim in claims {
        assert!(crate::execution::check_session(&mut session, claim).is_err());
    }
    session.reset(ResetKind::PowerOn).unwrap();
    assert!(session.integrity().enhancements.is_empty());
}
