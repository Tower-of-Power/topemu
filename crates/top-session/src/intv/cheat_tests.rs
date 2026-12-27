// SPDX-License-Identifier: MPL-2.0
//! Intellivision `MemoryMap`, `AchievementMemory`, field-entry RAM cheats and
//! `IntegrityGate` enforcement tests (I5).

use alloc::vec;
use core::num::NonZeroU64;

use top_cheats::{Kind, Patch, Patches, Support, System as CheatSystem, decode};
use top_core::intv::{
    Cartridge, ECS_RAM_BYTES, ECS_ROM_WORDS, GRAM_BYTES, JlpConfig, JlpMode, MapDescription,
    SCRATCH_SIZE, SYSTEM_SIZE,
};
use top_host_api::{
    AchievementMemory, EnhancementClass, ExecutionPhase, IntegrityClaim, MemoryDescriptor,
    StateContext,
};

use super::*;
use crate::intv::{IntvBoot, Units};

fn codes<const N: usize>(list: [&str; N]) -> Patches {
    Patches::from_patches(list.map(|code| decode(CheatSystem::Intv, Kind::Ram, code).unwrap()))
}

fn run_with_phase(session: &mut IntvSession, phase: ExecutionPhase) -> (Option<StopReason>, usize) {
    let mut sound = Sound(0);
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let stop = match session.run_frame(control, &mut out) {
        RunOutcome::FrameDone => None,
        RunOutcome::Stopped(stop) => Some(stop),
    };
    (stop, sound.0)
}

fn ecs_jlp_session(ecs: bool, jlp: bool) -> IntvSession {
    let mut map = MapDescription::default();
    if jlp {
        map.features.jlp = JlpConfig {
            mode: JlpMode::AlwaysOn,
            flash_sectors: 0,
        };
    }
    let cartridge = jlp.then(|| Cartridge::new(map, vec![].into()).unwrap());
    let mut executive = vec![0; 4096];
    // $1000: B $1000 (tight idle loop).
    executive[..2].copy_from_slice(&[0x0220, 0x0001]);
    IntvSession::boot(
        IntvBoot {
            profile: BoardProfile {
                model: Model::MasterComponent,
                video: VideoStandard::Ntsc,
                voice: false,
                ecs,
            },
            firmware: Firmware {
                executive: executive.into(),
                grom: vec![0x5a; 2048].into(),
                extension: None,
                ecs_rom: ecs.then(|| vec![0; ECS_ROM_WORDS].into()),
            },
            units: Units {
                cartridge,
                speech_rom: None,
            },
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn intv_memory_map_exposes_board_and_optional_ecs_ram() {
    let mut session = ecs_jlp_session(true, true);
    session.edit_memory(SCRATCH_RAM, 0, &[0x42]).unwrap();
    session.edit_memory(SCRATCH_RAM, 0xef, &[0x99]).unwrap();
    session.edit_memory(SYSTEM_RAM, 0, &[0x12, 0x34]).unwrap();
    session
        .edit_memory(SYSTEM_RAM, (SYSTEM_SIZE as u64 - 1) * 2, &[0xab, 0xcd])
        .unwrap();
    session.edit_memory(GRAM, 0, &[0x7e]).unwrap();
    // ECS RAM ($4000) is byte offset $8000 in Bus $0000-$7FFF (low byte at $8001).
    session.edit_memory(BUS, 0x8001, &[0x55]).unwrap();

    let map = session.memory();
    assert_eq!(
        map.descriptors(),
        &[
            MemoryDescriptor {
                space: SCRATCH_RAM,
                start: 0x0100,
                len: SCRATCH_SIZE as u64,
                read_only: true,
                big_endian: false,
            },
            MemoryDescriptor {
                space: SYSTEM_RAM,
                start: 0x0200,
                len: (SYSTEM_SIZE * 2) as u64,
                read_only: true,
                big_endian: true,
            },
            MemoryDescriptor {
                space: GRAM,
                start: 0x3800,
                len: GRAM_BYTES as u64,
                read_only: true,
                big_endian: false,
            },
            MemoryDescriptor {
                space: BUS,
                start: 0x4000,
                len: ECS_RAM_BYTES as u64,
                read_only: true,
                big_endian: false,
            },
        ]
    );
    assert_eq!(map.view(0).unwrap().len(), SCRATCH_SIZE);
    assert_eq!(map.view(0).unwrap()[0], 0x42);
    assert_eq!(map.view(0).unwrap()[0xef], 0x99);
    assert_eq!(map.view(1).unwrap().len(), SYSTEM_SIZE * 2);
    assert_eq!(&map.view(1).unwrap()[..2], &[0x12, 0x34]);
    assert_eq!(&map.view(1).unwrap()[SYSTEM_SIZE * 2 - 2..], &[0xab, 0xcd]);
    assert_eq!(map.view(2).unwrap().len(), GRAM_BYTES);
    assert_eq!(map.view(2).unwrap()[0], 0x7e);
    assert_eq!(map.view(3).unwrap().len(), ECS_RAM_BYTES);
    assert_eq!(map.view(3).unwrap()[0], 0x55);
    assert!(map.view(4).is_none());
    assert!(map.view(usize::MAX).is_none());

    // Stock console without ECS omits region 3.
    let stock = super::session();
    assert_eq!(stock.memory().descriptors().len(), 3);
    assert!(stock.memory().view(3).is_none());
}

#[test]
fn intv_achievement_memory_reads_console_45_without_effects() {
    let mut session = ecs_jlp_session(true, true);
    session.edit_memory(SCRATCH_RAM, 0, &[0x42]).unwrap();
    session.edit_memory(SYSTEM_RAM, 0, &[0x12, 0x34]).unwrap();
    session
        .edit_memory(SYSTEM_RAM, (SYSTEM_SIZE as u64 - 1) * 2, &[0xab, 0xcd])
        .unwrap();
    session.edit_memory(GRAM, 0, &[0x7e]).unwrap();
    session.edit_memory(BUS, 0x8001, &[0x55]).unwrap();
    // JLP RAM ($8040) is byte offset $0080 in Bus $8000-$FFFF (word big-endian).
    session
        .edit_memory(AddressSpace(1), 0x0080, &[0xbe, 0xef])
        .unwrap();

    let rule = session
        .set_rule(watch(filter(0x0200, AccessKind::Read)))
        .unwrap();
    let hash = session.state_hash().unwrap();
    let history = session.system().history_stamp();
    let report = session.integrity();
    let rng_before = session.machine().board().peek(0x9ffe);

    // AchievementMemory: Console 45 (map-only), 128-byte zero padding + 4-byte LE words.
    assert_eq!(session.achievement_console(), None);
    assert_eq!(session.achievement_map_id(), Some(45));
    let mut out = [0xee; 4];
    assert_eq!(session.read_achievement_memory(0x0000, &mut out), 4);
    assert_eq!(out, [0, 0, 0, 0]);
    // Seam from padding ($007E..$007F) into STIC register $0000 ($0080..$0081).
    let stic0 = session.machine().board().peek(0x0000).to_le_bytes();
    assert_eq!(session.read_achievement_memory(0x007e, &mut out), 4);
    assert_eq!(out, [0, 0, stic0[0], stic0[1]]);
    // Scratch RAM $0100 -> 0x80 + 0x100 * 4 = 0x0480.
    assert_eq!(session.read_achievement_memory(0x0480, &mut out), 4);
    assert_eq!(out, [0x42, 0, 0, 0]);
    // System RAM $0200 -> 0x0880, $035F -> 0x0DFC.
    assert_eq!(session.read_achievement_memory(0x0880, &mut out), 4);
    assert_eq!(out, [0x34, 0x12, 0, 0]);
    assert_eq!(session.read_achievement_memory(0x0dfc, &mut out), 4);
    assert_eq!(out, [0xcd, 0xab, 0, 0]);
    // Unaligned cross-word read starting at byte 1 of $0200.
    let word_0201 = session.machine().board().peek(0x0201).to_le_bytes();
    assert_eq!(session.read_achievement_memory(0x0881, &mut out), 4);
    assert_eq!(out, [0x12, 0, 0, word_0201[0]]);
    // GROM $3000 -> 0xC080, GRAM $3800 -> 0xE080, ECS RAM $4000 -> 0x1_0080.
    assert_eq!(session.read_achievement_memory(0xc080, &mut out), 4);
    assert_eq!(out, [0x5a, 0, 0, 0]);
    assert_eq!(session.read_achievement_memory(0xe080, &mut out), 4);
    assert_eq!(out, [0x7e, 0, 0, 0]);
    assert_eq!(session.read_achievement_memory(0x1_0080, &mut out), 4);
    assert_eq!(out, [0x55, 0, 0, 0]);
    // JLP RAM $8040 -> 0x2_0180; JLP PRNG $9FFE -> 0x2_8078 (must not advance).
    assert_eq!(session.read_achievement_memory(0x2_0180, &mut out), 4);
    assert_eq!(out, [0xef, 0xbe, 0, 0]);
    assert_eq!(session.read_achievement_memory(0x2_8078, &mut out), 4);
    assert_eq!(session.machine().board().peek(0x9ffe), rng_before);
    // End of map ($04007E..$04007F) truncates cleanly without modifying trailing bytes.
    let mut tail = [0x99; 4];
    assert_eq!(session.read_achievement_memory(0x04_007e, &mut tail), 2);
    assert_eq!(tail, [0, 0, 0x99, 0x99]);
    assert_eq!(session.read_achievement_memory(0, &mut []), 0);
    for address in [0x04_0080, 0x05_0000, u32::MAX] {
        assert_eq!(session.read_achievement_memory(address, &mut tail), 0);
        assert_eq!(session.read_achievement_byte(address), None);
    }
    assert_eq!(tail, [0, 0, 0x99, 0x99]);

    // Zero side effects on debugger rules, integrity, cut, history or state hash.
    assert_eq!(session.rule_status(rule).unwrap().matches, 0);
    assert!(session.rule_hits().is_empty());
    assert_eq!(session.integrity(), report);
    assert_eq!(session.cut(), history.cut());
    assert!(history == session.system().history_stamp());
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn intv_cheats_apply_once_per_field_validate_mounted_ram_and_survive_state_load() {
    let mut session = session();
    let saved = session.save_bytes(StateContext::File).unwrap();
    let patches = codes(["0100:42", "0200:0005", "035f:1234", "035f:abcd"]);
    let support = session.set_cheats(patches.clone());
    assert!(support.ram && !support.rom);
    // Cheats are session state, not savestate state.
    assert_eq!(session.save_bytes(StateContext::File).unwrap(), saved);

    // Atomic refusal on bad codes: ROM, STIC, PSG, GRAM, unmounted ECS/cart RAM,
    // 16-bit write to 8-bit scratch RAM, or RomWord.
    for bad in [
        codes(["0100:11", "4000:22"]),   // ECS not attached
        codes(["0100:11", "8040:1234"]), // JLP not attached
        codes(["0100:11", "5000:99"]),   // No cartridge RAM
        Patches::from_patches([Patch::RamWord {
            address: 0x0100,
            value: 0x1234,
        }]),
        Patches::from_patches([Patch::RamByte {
            address: 0x3800,
            value: 0x11,
        }]),
        Patches::from_patches([Patch::RomWord {
            address: 0x5000,
            value: 1,
        }]),
    ] {
        assert_eq!(session.set_cheats(bad), Support::NONE);
        assert_eq!(session.cheats(), &patches);
    }

    // Cheats apply at field entry without triggering bus watchpoints; the first
    // stop is the guest breakpoint at $1022 and RAM + MemoryMap already reflect
    // the patched values.
    let watch_id = session
        .set_rule(watch(filter(0x035f, AccessKind::Write)))
        .unwrap();
    let bp = session.set_rule(breakpoint(0x1022)).unwrap();
    assert_eq!(stop(&mut session).stops[0].rule_id, bp);
    assert_eq!(session.rule_status(watch_id).unwrap().matches, 0);
    assert_eq!(session.read_achievement_byte(0x0480), Some(0x42));
    assert_eq!(session.read_achievement_byte(0x0dfc), Some(0xcd));
    assert_eq!(session.read_achievement_byte(0x0dfd), Some(0xab));
    assert_eq!(
        &session.memory().view(1).unwrap()[SYSTEM_SIZE * 2 - 2..],
        &[0xab, 0xcd]
    );
    session.clear_rule(watch_id).unwrap();
    session.clear_rule(bp).unwrap();

    // Debugger resume finishes the open field without reapplying cheats.
    session
        .edit_memory(SYSTEM_RAM, (SYSTEM_SIZE as u64 - 1) * 2, &[0x77, 0x88])
        .unwrap();
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.read_achievement_byte(0x0dfc), Some(0x88));
    assert_eq!(session.read_achievement_byte(0x0dfd), Some(0x77));

    // Next field entry reapplies the active cheats.
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.read_achievement_byte(0x0dfc), Some(0xcd));
    assert_eq!(session.read_achievement_byte(0x0dfd), Some(0xab));

    // Active cheats survive load_bytes and apply on speculative fields too.
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(session.read_achievement_byte(0x0dfc), Some(0));
    assert_eq!(session.cheats(), &patches);
    assert!(
        run_with_phase(&mut session, ExecutionPhase::Speculative)
            .0
            .is_none()
    );
    assert_eq!(session.read_achievement_byte(0x0480), Some(0x42));
    assert_eq!(session.read_achievement_byte(0x0dfc), Some(0xcd));
    assert_eq!(session.read_achievement_byte(0x0dfd), Some(0xab));

    // Clearing cheats stops reapplying them on subsequent fields.
    assert!(session.set_cheats(Patches::new()).ram);
    session
        .edit_memory(SYSTEM_RAM, (SYSTEM_SIZE as u64 - 1) * 2, &[0x22, 0x33])
        .unwrap();
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.read_achievement_byte(0x0dfc), Some(0x33));
    assert_eq!(session.read_achievement_byte(0x0dfd), Some(0x22));

    // ECS RAM accepts 8-bit cheats and refuses 16-bit word writes; JLP RAM accepts 16-bit.
    let mut expanded = ecs_jlp_session(true, true);
    assert_eq!(expanded.set_cheats(codes(["4040:1234"])), Support::NONE);
    assert!(expanded.set_cheats(codes(["4040:5a", "8040:beef"])).ram);
    assert!(run(&mut expanded).0.is_none());
    assert_eq!(expanded.memory().view(3).unwrap()[0x40], 0x5a);
    assert_eq!(expanded.read_achievement_byte(0x1_0180), Some(0x5a));
    assert_eq!(expanded.read_achievement_byte(0x2_0180), Some(0xef));
    assert_eq!(expanded.read_achievement_byte(0x2_0181), Some(0xbe));
}

#[test]
fn intv_cheats_and_integrity_claims_exclude_each_other_until_cold_boot() {
    let mut session = session();
    let saved = session.save_bytes(StateContext::File).unwrap();
    let poke = [RegisterPoke {
        master: CPU,
        name: "R1",
        value: 0x1234,
    }];
    let claims = [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ];
    for claim in claims {
        session.gate.enter(claim);
        assert!(session.integrity_mode());
        assert!(session.probe().is_none());
        assert_eq!(session.set_cheats(codes(["0100:ff"])), Support::NONE);
        assert_eq!(
            session.reset(ResetKind::PowerOn),
            Err(top_host_api::EventError::Refused)
        );
        assert_eq!(
            session.load_bytes(StateContext::File, &saved),
            Err(top_host_api::StateError::Refused)
        );
        assert_eq!(
            session.edit_memory(SCRATCH_RAM, 0, &[0x99]),
            Err(DebugError::Refused)
        );
        assert_eq!(session.poke_registers(&poke), Err(DebugError::Refused));
        assert_eq!(
            session.set_rule(breakpoint(0x1022)),
            Err(DebugError::Refused)
        );
        assert_eq!(
            session.step(StepUnit::Instruction { master: CPU }),
            Err(DebugError::Refused)
        );
        assert!(session.cheats().is_empty());
        assert_eq!(session.read_achievement_byte(0x0480), Some(0));
        assert_eq!(session.gate.active_claim(), Some(claim));
        session.gate.leave();
        assert!(!session.integrity_mode());
    }

    // Debugger memory and register edits taint the session until cold boot.
    session.edit_memory(SCRATCH_RAM, 0, &[0x11]).unwrap();
    assert_eq!(session.outside_writes(), 1);
    assert_eq!(
        session.integrity().enhancements,
        [EnhancementClass::MachineAltering]
    );
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.outside_writes(), 0);
    assert!(session.integrity().enhancements.is_empty());

    // Step past the power-on reset sequence so the CP1610 is at an instruction
    // boundary, then verify register pokes taint the session until cold boot.
    session.step(StepUnit::Instruction { master: CPU }).unwrap();
    stop(&mut session);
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

    // Active cheats re-taint across power cycle; clearing cheats requires a
    // clean cold boot (soft reset keeps taint).
    assert!(session.set_cheats(codes(["0100:ff"])).ram);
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
