// SPDX-License-Identifier: MPL-2.0
//! A CPU-bound NTSC field, with no external media. The VI keeps time with
//! the picture off. Boot, warm-up and the final machine hash are outside
//! the measurement. Run with `cargo run --release -p top-bench --bin n64-field`.

use std::num::NonZeroU64;

use top_core::{
    Play, RunOutcome, Slot, System,
    n64::{Boot, Cic, CivilTime, FastPaths, Launch, Machine, N64, N64Ext, SaveKind, Standard},
};
use top_runtime::performance::{self, Stage};

const ENTRY: u64 = 0xffff_ffff_8000_1000;
const LOOP: [u32; 16] = [
    0x8c43_0000, // LW r3, 0(r2)
    0x2463_0001, // ADDIU r3, r3, 1
    0xac43_0000, // SW r3, 0(r2)
    0x8c44_0004, // LW r4, 4(r2)
    0x0086_2826, // XOR r5, r4, r6
    0x0005_28c0, // SLL r5, r5, 3
    0x00a3_2821, // ADDU r5, r5, r3
    0x38a5_5a5a, // XORI r5, r5, 0x5a5a
    0x00a3_0019, // MULTU r5, r3
    0x0000_3812, // MFLO r7
    0x0007_3a42, // SRL r7, r7, 9
    0x00a7_2825, // OR r5, r5, r7
    0xac45_0004, // SW r5, 4(r2)
    0x400a_4800, // MFC0 r10, Count
    0x0401_fff1, // BGEZ r0, back to the first load
    0x24c6_0001, // ADDIU r6, r6, 1 in the delay slot
];

fn start(paths: FastPaths) -> System<N64> {
    let mut code = Vec::new();
    let mut store = |address: u32, value: u32| {
        let address = 0xa000_0000 | address;
        code.extend([
            0x3c08_0000 | value >> 16,    // LUI t0, high
            0x3508_0000 | value & 0xffff, // ORI t0, t0, low
            0x3c09_0000 | address >> 16,
            0x3529_0000 | address & 0xffff,
            0xad28_0000, // SW t0, 0(t1)
        ]);
    };
    // Initialise both RDRAM modules as in the N64 session tests.
    store(0x0470_0008, 0);
    store(0x0470_000c, 0x14);
    store(0x0430_0000, 0x10f);
    store(0x03f8_0008, 0x1808_2838);
    store(0x03f8_0004, 0x8000_0000);
    for index in 0..2 {
        store(0x03f0_8004, index << 27);
        store(0x03f0_000c + (index << 11), 0xc600_0000);
    }
    for (address, word) in (0x1000..).step_by(4).zip(LOOP) {
        store(address, word);
    }
    store(0x2000, 0);
    store(0x2004, 1);
    code.extend([
        0x3c02_8000, // LUI r2, 0x8000
        0x3449_1000, // ORI t1, r2, 0x1000
        0x3442_2000, // ORI r2, r2, 0x2000
        0x0120_0008, // JR t1
        0x3406_0000, // ORI r6, r0, 0
    ]);
    let mut cartridge = vec![0; 0x1000].into_boxed_slice();
    cartridge[..4].copy_from_slice(&0x8037_1240_u32.to_be_bytes());
    for (bytes, word) in cartridge[0x40..].chunks_exact_mut(4).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let launch = Launch {
        standard: Standard::Ntsc,
        expansion_pak: false,
        boot: Boot::Direct,
        cartridge,
        chip: Some(Cic::Nus6102),
        save: SaveKind::None,
        clock: false,
        clock_start: CivilTime::Y2000,
        clock_away: None,
    };
    N64::power_on_with_paths(launch, [1; 4], paths, NonZeroU64::MIN).unwrap()
}

fn fields(system: &mut System<N64>, recovery: &mut Slot<Machine>, count: u32) {
    for _ in 0..count {
        let target = system.n64_field_candidate().unwrap();
        assert_eq!(
            system.run_until(&mut Play, target, recovery),
            RunOutcome::Reached(target)
        );
        assert!(system.n64_field_ends());
        assert_eq!(system.machine().stop(), None);
    }
}

fn digest(system: &mut System<N64>) -> u64 {
    let r = &system.machine().cpu().registers;
    assert!((ENTRY..ENTRY + 64).contains(&r.pc));
    // The memory counter leads the delay-slot counter by one after ADDIU.
    assert_eq!(r.get(3), r.get(6) + u64::from(r.pc >= ENTRY + 8));
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn main() {
    const FIELDS: u32 = 12;
    let mut system = start(FastPaths::default());
    let mut recovery = system.slot();
    fields(&mut system, &mut recovery, 2);
    let before = system.machine().cpu().registers.get(6);
    let stage = Stage::Scheduler;
    let ((), sample) = performance::measure(true, stage, |_| {
        fields(&mut system, &mut recovery, FIELDS);
    });
    let iterations = system.machine().cpu().registers.get(6) - before;
    assert!(iterations > 60_000 * u64::from(FIELDS));
    let state = digest(&mut system);
    let instructions = sample
        .instructions
        .map(|n| n[stage as usize] / u64::from(FIELDS));
    let ms = sample.wall[stage as usize].as_secs_f64() * 1000.0 / f64::from(FIELDS);
    println!(
        "n64-field fields={FIELDS} iterations={iterations} state={state:016x} instructions/field={instructions:?} ms/field={ms:.6}"
    );
}

#[test]
fn cached_loop_matches_with_turns_and_decoded_blocks() {
    let run = |paths| {
        let mut system = start(paths);
        let mut recovery = system.slot();
        fields(&mut system, &mut recovery, 1);
        assert!(system.machine().cpu().registers.get(6) > 60_000);
        digest(&mut system)
    };
    let reference = run(FastPaths::default());
    let grouped = run(FastPaths {
        processor_turns: true,
        decoded_blocks: true,
        ..FastPaths::default()
    });
    assert_eq!(reference, grouped);
}
