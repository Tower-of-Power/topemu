// SPDX-License-Identifier: MPL-2.0
//! Synthetic XEGS programs exercise the physical slot through SALLY and ANTIC.

use core::num::NonZeroU64;

use top_cart::a8::{Scheme, resolve};
use top_core::{Play, RunOutcome, System};
use top_machine_a8::{A8, A8Ext, Config, Machine, MissingGameRom, RomImages};
use top_state::{
    Pod, Slot, StateError, StateHash, Stateful,
    file::{self, FileMachine, FillProfile, Schema, Visitor},
};
use top_time::Time;

const END: u64 = 160_001;

fn config() -> Config {
    let mut config = Config::default();
    config.power.profile = FillProfile::Zeros;
    config
}

fn firmware(program: &[u8]) -> RomImages {
    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + program.len()].copy_from_slice(program);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    RomImages {
        os: Some(os.into()),
        ..RomImages::default()
    }
}

fn payload(scheme: Scheme) -> Vec<u8> {
    (0..scheme.geometry().bytes)
        .map(|offset| 0x40 | (offset / 0x2000).to_le_bytes()[0])
        .collect()
}

fn boot(program: &[u8], scheme: Scheme) -> System<A8> {
    let bytes = payload(scheme);
    let cart = resolve(&bytes, Some(scheme.cart_type()), &[]).unwrap();
    A8::power_on_with_cartridge(config(), firmware(program), &cart, NonZeroU64::MIN).unwrap()
}

fn run(machine: &mut System<A8>, recovery: &mut Slot<Machine>, tick: u64) {
    let target = Time::md(tick);
    assert!(matches!(
        machine.run_a8_with_output(&mut Play, target, recovery, &mut ()),
        RunOutcome::Reached(cut) if cut == target
    ));
}

fn peek(machine: &System<A8>, address: u16) -> u8 {
    machine.machine().peek(machine.cut().edge, address).value
}

fn state_hash(machine: &mut System<A8>) -> StateHash {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn read_strobes_continue_identically_across_cuts_and_restore() {
    let program = [
        0xad, 0x00, 0xa0, 0x85, 0x80, // Save cold bank byte at $80.
        0xad, 0x03, 0xd5, // Switch to bank 3 by reading $D503.
        0xad, 0x00, 0xa0, 0x85, 0x81, // Save bank 3 byte at $81.
        0xad, 0x05, 0xd5, // Switch to bank 5 by reading $D505.
        0xad, 0x00, 0xa0, 0x85, 0x82, // Save bank 5 byte at $82.
        0x4c, 0x15, 0xd8, // Loop at $D815.
    ];
    let mut straight = boot(&program, Scheme::Williams64);
    let mut split = boot(&program, Scheme::Williams64);
    let mut whole = straight.slot();
    let mut recovery = split.slot();
    let mut before = split.slot();
    let mut after = split.slot();
    assert_eq!(peek(&split, 0xd503), 0xff);
    assert_eq!(peek(&split, 0xa000), 0x40);
    assert_eq!(peek(&split, 0xd013), 1); // TRIG3 follows RD5.

    run(&mut straight, &mut whole, END);
    let tick = (1..=4_000)
        .step_by(45)
        .find(|&tick| {
            split.save(&mut before).unwrap();
            run(&mut split, &mut recovery, tick);
            peek(&split, 0xa000) == 0x43
        })
        .expect("SALLY read changes the cartridge bank");
    split.save(&mut after).unwrap();
    assert_eq!(peek(&split, 0x80), 0x40);

    run(&mut split, &mut recovery, END);
    assert_eq!(state_hash(&mut split), state_hash(&mut straight));
    assert_eq!(
        [0x80, 0x81, 0x82].map(|address| peek(&split, address)),
        [0x40, 0x43, 0x45]
    );

    split.load(&mut after).unwrap();
    assert_eq!(peek(&split, 0xa000), 0x43);
    run(&mut split, &mut recovery, END);
    assert_eq!(state_hash(&mut split), state_hash(&mut straight));

    split.load(&mut before).unwrap();
    assert_eq!(peek(&split, 0xa000), 0x40);
    run(&mut split, &mut recovery, tick);
    assert_eq!(peek(&split, 0xa000), 0x43);
    run(&mut split, &mut recovery, END);
    assert_eq!(state_hash(&mut split), state_hash(&mut straight));
}

#[test]
fn antic_fetches_cartridge_bytes_and_strobes_cctl() {
    // ANTIC fetches a mode $0F row from a supplied LMS address, then waits for
    // vertical blank. SALLY never touches the cartridge or its control page.
    for address in [0xa000_u16, 0xd501] {
        let [lo, hi] = address.to_le_bytes();
        let mut program = Vec::new();
        for (reg, byte) in [
            (0x3000_u16, 0x4f),
            (0x3001, lo),
            (0x3002, hi),
            (0x3003, 0x41),
            (0x3004, 0x03),
            (0x3005, 0x30),
            (0xd402, 0x00),
            (0xd403, 0x30),
            (0xd400, 0x22),
        ] {
            let [lo, hi] = reg.to_le_bytes();
            program.extend([0xa9, byte, 0x8d, lo, hi]);
        }
        let [lo, hi] = (0xd800 + u16::try_from(program.len()).unwrap()).to_le_bytes();
        program.extend([0x4c, lo, hi]);
        let mut machine = boot(&program, Scheme::Williams64);
        let mut recovery = machine.slot();

        run(&mut machine, &mut recovery, END);
        let expected = if address == 0xa000 { 0x40 } else { 0xff };
        assert_eq!(machine.machine().line_buffer()[0], expected);
        if address == 0xd501 {
            // The final byte of a 40-byte row came from $D528 (A3 set).
            assert_eq!(peek(&machine, 0xd013), 0);
        }
    }
}

#[test]
fn missing_builtin_game_is_reported_and_leaves_trig3_to_the_cartridge() {
    let program = [
        0xad, 0x13, 0xd0, 0x85, 0x80, // Copy TRIG3 to $80.
        0xad, 0x00, 0xa0, 0x85, 0x81, // Copy $A000 to $81.
        0x4c, 0x0a, 0xd8, // Loop at $D80A.
    ];
    let mut game = firmware(&program);
    game.game = Some(vec![0; 0x2000].into());
    let fitted = A8::power_on(config(), game, NonZeroU64::MIN).unwrap();
    assert_eq!(fitted.machine().warning(), None);

    let empty = A8::power_on(config(), firmware(&program), NonZeroU64::MIN).unwrap();
    // RAM powers on as zeros, the cartridge as $40.
    for (mut machine, guest) in [
        (empty, [0, 0]),
        (boot(&program, Scheme::Standard8), [1, 0x40]),
    ] {
        assert_eq!(machine.machine().warning(), Some(MissingGameRom));
        let mut recovery = machine.slot();
        run(&mut machine, &mut recovery, 10_000);
        assert_eq!([peek(&machine, 0x80), peek(&machine, 0x81)], guest);
    }
}

#[test]
fn power_cycle_retains_cartridge_identity_and_restores_cold_bank() {
    let program = [
        0xad, 0x03, 0xd5, // Switch to bank 3 by reading $D503.
        0x4c, 0x03, 0xd8, // Loop at $D803.
    ];
    let mut machine = boot(&program, Scheme::Williams64);
    let mut recovery = machine.slot();
    let fingerprint = machine.machine().identity().fingerprint;
    let instance = machine.state().instance();
    assert_eq!(peek(&machine, 0xa000), 0x40);

    run(&mut machine, &mut recovery, 4_000);
    assert_eq!(peek(&machine, 0xa000), 0x43);

    machine.a8_power_cycle().unwrap();
    assert_eq!(machine.cut(), Time::md(0));
    assert_ne!(machine.state().instance(), instance);
    assert_eq!(machine.machine().identity().fingerprint, fingerprint);
    assert_eq!(peek(&machine, 0xd013), 1);
    assert_eq!(peek(&machine, 0xa000), 0x40);
}

#[test]
fn incompatible_cart_identity_is_refused_without_loading() {
    let program = [0x4c, 0x00, 0xd8];
    let mut xegs = boot(&program, Scheme::Xegs32);
    let mut checkpoint = xegs.slot();
    xegs.save(&mut checkpoint).unwrap();

    let mut other_scheme = boot(&program, Scheme::Db32);
    assert_eq!(
        other_scheme.load(&mut checkpoint),
        Err(StateError::Identity)
    );
    let bytes = vec![0; 0x8000];
    let cart = resolve(&bytes, Some(12), &[]).unwrap();
    let mut other_bytes =
        A8::power_on_with_cartridge(config(), firmware(&program), &cart, NonZeroU64::MIN).unwrap();
    assert_eq!(other_bytes.load(&mut checkpoint), Err(StateError::Identity));
    assert_eq!(peek(&other_bytes, 0xa000), 0);
}

#[test]
fn hostile_mapper_scalars_and_inconsistent_claims_are_refused() {
    struct ReplaceMapper([u8; 5]);

    impl Visitor for ReplaceMapper {
        fn instance<T: Pod>(
            &mut self,
            _: [u8; 4],
            schema: &Schema<T>,
            scalar: &mut T,
        ) -> Result<(), file::Error> {
            if schema.tag == *b"A8MP" {
                scalar.get(&mut self.0.as_slice())?;
            }
            Ok(())
        }

        fn reading(&self) -> bool {
            true
        }

        fn migrated(&mut self) {}
    }

    let machine = boot(&[0x4c, 0x00, 0xd8], Scheme::Williams64);
    for bytes in [
        [0, 0, 0, 8, 0x7f], // Out-of-range bank.
        [0, 0, 0, 8, 0x80], // Disabled mapper disagrees with published RD5.
        [0, 0, 0, 9, 0],    // A valid latch on the wrong board.
    ] {
        let mut scalars = machine.machine().scalars();
        Machine::visit(&mut scalars, &mut ReplaceMapper(bytes)).unwrap();
        assert_eq!(
            Machine::validate_cut(&scalars, machine.machine().config(), Time::md(0)),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(peek(&machine, 0xa000), 0x40);
    }
}
