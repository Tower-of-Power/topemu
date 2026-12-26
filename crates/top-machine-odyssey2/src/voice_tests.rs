// SPDX-License-Identifier: MPL-2.0
//! The Voice in the slot, with speech data and programs of our own.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::System;
use top_i8244::CHARACTER_ROM_LEN;

use crate::{
    Board, CARTRIDGE_SPEECH_LEN, Cartridge, CartridgePort, CharacterRom, Machine, Model, Odyssey2,
    Sink, VoiceModule,
    run_tests::{banks, busy_firmware, characters, check_cut, hash, run_to},
    voice::sample_due,
};

/// Output of converter level zero.
const CENTRE: i16 = 8_192;

/// A module whose phrases 0 and 5 play one loud period of a tone.
fn module() -> VoiceModule {
    let mut internal = Box::new([0; 0x800]);
    // Phrase n starts at byte 2n. Opcode 7 loads the amplitude and the
    // period, and a zero ends the phrase.
    for at in [0x00, 0x0a] {
        internal[at..at + 3].copy_from_slice(&[0x71, 0x3f, 0x3f]);
    }
    VoiceModule {
        internal,
        rom: Box::new([0; 0x4000]),
    }
}

#[derive(Default)]
struct Sound(Vec<i16>);

impl Sink for Sound {
    fn half_dot(&mut self, _: u64, _: u16, _: u16, _: Option<u8>) {}

    fn frame(&mut self, _: u64, frame: [i16; 2]) {
        self.0.push(frame[0]);
    }
}

#[test]
fn samples_keep_the_rate_of_their_own_crystal() {
    for (model, first, eleventh) in [
        // 945,000,000 / 44 / 10,000 = 2147.7; 3546.895; 3562.4.
        (Model::Odyssey2, 2_148, 23_625),
        (Model::VideopacG7000, 3_547, 39_016),
        (Model::PhilipsC52, 3_563, 39_187),
    ] {
        let characters = CharacterRom([0; CHARACTER_ROM_LEN]);
        let grid = Machine::new(model, Box::new([0; 1024]), characters, None).timebase();
        assert_eq!(sample_due(grid, 0), first);
        assert_eq!(sample_due(grid, first), first);
        let mut due = first;
        for _ in 1..11 {
            due = sample_due(grid, due + 1);
        }
        assert_eq!(due, eleventh);
        // From any tick between two samples the next is the same.
        let after = sample_due(grid, due + 1);
        assert!((due + 1..=after).all(|tick| sample_due(grid, tick) == after));
        // The last of 10,000 samples comes one second after power-on.
        let last = (1..10_000).fold(first, |due, _| sample_due(grid, due + 1));
        let (rate, parts) = grid.rate();
        assert_eq!(last, rate.div_ceil(parts));
    }
}

#[test]
fn a_program_hears_that_the_phrase_was_taken() {
    let mut firmware = Box::new([0; 1024]);
    let program: &[u8] = &[
        0x23, 0xaf, 0x39, // RAM selected
        0x23, 0x20, 0xb8, 0x85, 0x90, // $03: phrase 5
        0xbd, 0x00, // $08: MOV R5,#0
        0x1d, 0x36, 0x0a, // $0A: INC R5; JT0 $0A
        0x04, 0x0d, // $0D: stop
    ];
    firmware[..program.len()].copy_from_slice(program);
    let run = |port: CartridgePort| {
        let mut machine = Machine::new(Model::Odyssey2, firmware.clone(), characters(), port);
        let mut sound = Sound::default();
        machine.run_until(6_000_000, &mut sound);
        (machine, sound.0)
    };

    let (machine, sound) = run(CartridgePort {
        voice: Some(module()),
        cartridge: None,
    });
    // The strobe ends in cycle 9 and the first sample is at tick 2148, in
    // cycle 35. A turn of the loop is three cycles.
    let turns = machine.cpu().registers().ram[5];
    assert!((8..=9).contains(&turns), "{turns}");
    assert!(machine.speech().unwrap().standby());
    assert!(sound.iter().any(|&level| level > CENTRE + 1_000));
    assert_eq!(sound[1], CENTRE);
    assert_eq!(sound.last(), Some(&CENTRE));

    // Without the module T0 is low and nothing is added.
    let (machine, sound) = run(CartridgePort::default());
    assert_eq!(machine.cpu().registers().ram[5], 1);
    assert!(machine.speech().is_none());
    assert!(sound.iter().all(|&level| level == 0));
}

/// Single-source wiring (board note 11). The 8048 enters the high bank at
/// $400 and switches banks in the middle of the program. Only the speech
/// processor can reach the cartridge's second ROM.
fn talking_cartridge() -> Cartridge {
    let mut dump = vec![0; 0x1000];
    let high = [
        0x23, 0xb7, 0x39, // $400: select video, keep bank 1
        0x23, 0xff, 0xb8, 0xa7, 0x90, // fill the three shift bytes
        0x18, 0x90, 0x18, 0x90, // INC R0 and MOVX twice
        0x18, 0x23, 0xaf, 0x90, // $40C: sound on, volume 15
        0x23, 0xae, 0x39, // $410: select RAM and bank 0
    ];
    let low = [
        0xbc, 0x6a, // $413: bank marker in R4
        0xba, 0x00, 0xea, 0x17, // wait for the sound output to rise
        0xb8, 0x87, 0x23, 0x20, 0x90, // $419: request phrase 7
        0x26, 0x21, 0x1d, // $41E: count a pending command in R5
        0x36, 0x21, 0x1e, // $421: wait for T0 low, then increment R6
        0x84, 0x24, // $424: stop
    ];
    dump[0x800..0x800 + high.len()].copy_from_slice(&high);
    dump[high.len()..high.len() + low.len()].copy_from_slice(&low);
    let mut speech = vec![0; CARTRIDGE_SPEECH_LEN];
    // Load amplitude and period for one pitch period, then halt.
    speech[..3].copy_from_slice(&[0x71, 0xff, 0x0f]);
    Cartridge::from_dump(dump)
        .unwrap()
        .with_speech(speech)
        .unwrap()
}

#[test]
fn brazilian_cartridge_runs_through_the_voice_and_mixes_both_chips() {
    let mut voice = module();
    // SETPAGE and JMP: phrase 7 at $100E goes to $4000, then to $8000.
    voice.internal[14..17].copy_from_slice(&[0x02, 0xe0, 0]);
    voice.rom[..3].copy_from_slice(&[0x01, 0xe0, 0]);
    let run = |voice| {
        let port = CartridgePort {
            voice,
            cartridge: Some(talking_cartridge()),
        };
        let mut firmware = Box::new([0; 1024]);
        firmware[..2].copy_from_slice(&[0x84, 0x00]); // JMP $400
        let mut machine = Machine::new(Model::OdysseyBrazil, firmware, characters(), port);
        let mut sound = Sound::default();
        machine.run_until(machine.timebase().field(), &mut sound);
        assert_eq!(machine.cartridge_bank(), 0);
        assert_eq!(machine.cpu().registers().pc & !1, 0x424);
        (machine, sound.0)
    };

    let (bare, chip) = run(None);
    assert_eq!(bare.cpu().registers().ram[4..7], [0x6a, 0, 1]);
    assert!(bare.voice_board().is_none() && !bare.t0());
    assert_eq!(chip.iter().max(), Some(&15_360));

    let (fitted, mix) = run(Some(voice));
    assert_eq!(fitted.cpu().registers().ram[4..7], [0x6a, 1, 1]);
    assert!(fitted.speech().unwrap().standby());
    // Two opcodes, six amplitude bits and eight period bits.
    let position = fitted.voice_board().unwrap().position();
    assert_eq!((position.address, position.bit), (0x8003, 6));
    assert_eq!(mix.len(), chip.len());
    assert!(mix.iter().any(|&value| value > 15_360 + CENTRE + 1_000));
    assert_eq!(mix.last(), Some(&(15_360 + CENTRE)));
}

fn power_on(model: Model) -> System<Odyssey2> {
    let port = CartridgePort {
        voice: Some(module()),
        cartridge: Some(banks()),
    };
    Odyssey2::power_on(model, busy_firmware(), characters(), port, NonZeroU64::MIN).unwrap()
}

#[test]
fn a_data_read_does_not_reach_a_cartridge_in_the_module() {
    let mut firmware = Box::new([0; 1024]);
    // MOVX A,@R0; MOV R5,A; stop.
    firmware[..4].copy_from_slice(&[0x80, 0xad, 0x04, 0x02]);
    for (voice, data) in [(None, 0x5a), (Some(module()), 0xff)] {
        let port = CartridgePort {
            voice,
            cartridge: Some(Cartridge::new(Board::DataReadable, vec![0x5a; 0x1000]).unwrap()),
        };
        let mut machine = Machine::new(Model::Odyssey2, firmware.clone(), characters(), port);
        machine.run_until(600, &mut Sound::default());
        assert_eq!(machine.cpu().registers().ram[5], data);
    }
}

#[test]
fn a_cartridge_in_the_module_keeps_its_bank_latch() {
    let mut system = power_on(Model::Odyssey2);
    let field = system.machine().timebase().field();
    run_to(&mut system, field);
    // The program counts at RAM 5 and writes every count to the latch.
    assert_ne!(system.machine().external_ram().read(5), Some(0));
    assert_eq!(system.machine().console.bank_latch, 0);
    // Program reads do get through: the subroutine leaves its bank in R4.
    let machine = system.machine();
    assert_eq!(machine.cpu().registers().ram[4], machine.cartridge_bank());
}

#[test]
fn a_phrase_restores_identically_at_eighty_cuts() {
    for model in [Model::Odyssey2, Model::VideopacG7000] {
        let mut whole = power_on(model);
        let cycle = whole.machine().timebase().machine_cycle();
        // The program sends its count, whose bit 5 lets the processor run.
        let start = 40 * 60 * cycle;
        let end = start + 400 * cycle;
        run_to(&mut whole, start);
        assert!(!whole.machine().speech().unwrap().standby());
        run_to(&mut whole, end);
        let expected = hash(&mut whole);
        for step in 0..80 {
            check_cut(|| power_on(model), start + step * cycle, end, expected);
        }
    }
}

/// Synthetic firmware that requests phrase 7 from The Voice and halts.
fn phrase7_firmware() -> Box<crate::Firmware> {
    let mut firmware = Box::new([0; 1024]);
    let program: &[u8] = &[
        0x23, 0xaf, 0x39, // $00: RAM selected
        0x23, 0x20, 0xb8, 0x87, 0x90, // $03: phrase 7
        0x04, 0x08, // $08: stop
    ];
    firmware[..program.len()].copy_from_slice(program);
    firmware
}

/// A module whose phrase 7 jumps into the cartridge's speech ROM at `$8034`.
fn module_jumping_to_cartridge() -> VoiceModule {
    let page = |page: u8| (page << 4).reverse_bits();
    let mut internal = Box::new([0; 0x800]);
    internal[0x0e..0x11].copy_from_slice(&[page(8), 0xe0, 0x34_u8.reverse_bits()]);
    VoiceModule {
        internal,
        rom: Box::new([0; 0x4000]),
    }
}

/// A 4 KiB cartridge carrying an optional 16 KiB speech ROM.
fn speech_cartridge(speech: Option<[u8; 3]>) -> Cartridge {
    let cartridge = Cartridge::new(Board::Standard, vec![0; 0x1000]).unwrap();
    match speech {
        Some(bytes) => {
            let mut rom = vec![0; CARTRIDGE_SPEECH_LEN];
            rom[0x34..0x37].copy_from_slice(&bytes);
            cartridge.with_speech(rom).unwrap()
        }
        None => cartridge,
    }
}

#[test]
fn a_cartridge_speech_rom_drives_the_voice_and_restores_across_cuts() {
    let run = |speech: Option<[u8; 3]>| {
        let port = CartridgePort {
            voice: Some(module_jumping_to_cartridge()),
            cartridge: Some(speech_cartridge(speech)),
        };
        let mut machine = Machine::new(Model::Odyssey2, phrase7_firmware(), characters(), port);
        let mut sound = Sound::default();
        machine.run_until(6_000_000, &mut sound);
        sound.0
    };

    let loud = run(Some([0x71, 0x3f, 0x00]));
    let silent = run(Some([0x00, 0x00, 0x00]));
    let absent = run(None);
    assert!(loud.iter().any(|&level| level > CENTRE + 1_000));
    assert_eq!((silent[0], absent[0]), (0, 0));
    assert!(silent[1..].iter().all(|&level| level == CENTRE));
    assert!(absent[1..].iter().all(|&level| level == CENTRE));

    let boot = || {
        let port = CartridgePort {
            voice: Some(module_jumping_to_cartridge()),
            cartridge: Some(speech_cartridge(Some([0x71, 0x3f, 0x00]))),
        };
        Odyssey2::power_on(
            Model::Odyssey2,
            phrase7_firmware(),
            characters(),
            port,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut whole = boot();
    let cycle = whole.machine().timebase().machine_cycle();
    let start = 40 * cycle;
    let end = start + 120 * cycle;
    run_to(&mut whole, start);
    assert!(!whole.machine().speech().unwrap().standby());
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    for step in (0..80).step_by(4) {
        check_cut(boot, start + step * cycle, end, expected);
    }
}
