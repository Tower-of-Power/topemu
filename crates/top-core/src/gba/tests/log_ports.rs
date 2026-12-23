// SPDX-License-Identifier: MPL-2.0
//! Board wiring of the developer log ports (#621).

use super::super::gba_log_ports_extensions;
use super::*;

const PORTS: u32 = 0x00ff_0000;
const BUFFER: u32 = PORTS | 0xf600;
const FLAGS: u32 = PORTS | 0xf700;
const ENABLE: u32 = PORTS | 0xf780;

#[derive(Default)]
struct Lines(Vec<(Option<u8>, Vec<u8>)>);

impl FrameSink for Lines {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn debug_log(&mut self, _: u64, level: Option<u8>, text: &[u8]) {
        self.0.push((level, text.into()));
    }
}

/// A cartridge that starts with the string `hi`.
fn system(ports: bool) -> System<Gba> {
    let (boot, bios) = super::super::resolve_gba_firmware(
        super::super::GbaFirmwareSource::Open,
        super::super::GbaEntry::Intro,
        None,
    )
    .unwrap();
    let rom = [0x68, 0x69, 0, 0].into();
    let mut config = fixture_config(rom, boot, bios);
    if ports {
        config.identity.extensions_sha256 = gba_log_ports_extensions();
    }
    let mut system = System::new_gba(config).unwrap();
    setup(&mut system, |m| m.bios.fill(0));
    system
}

fn write(system: &mut System<Gba>, offset: u32, size: Size, value: u32) {
    setup(system, |m| m.seed_firmware_io(offset, size, value));
}

fn step(system: &mut System<Gba>, lines: &mut Lines) {
    let next = GbaCut::new(system.gba_cut().edge() + reference(1));
    system.run_to(next, lines).unwrap();
}

fn enable_reply(system: &System<Gba>) -> u32 {
    system
        .debug_peek(system.gba_cut(), 0x04ff_f780, Size::Word)
        .unwrap()
}

#[test]
fn only_an_identity_with_the_ports_answers_them() {
    let mut without = system(false);
    write(&mut without, ENABLE, Size::Word, 0xc0de);
    write(&mut without, FLAGS, Size::Word, 0x103);
    let mut lines = Lines::default();
    step(&mut without, &mut lines);
    assert_ne!(enable_reply(&without), 0x1dea);
    assert!(lines.0.is_empty());

    let mut with = system(true);
    assert_ne!(with.gba_fingerprint(), without.gba_fingerprint());
    write(&mut with, ENABLE, Size::Word, 0xc0de);
    assert_eq!(enable_reply(&with), 0x1dea);
}

#[test]
fn a_pointer_write_reads_guest_memory_and_states_keep_the_buffer() {
    let mut system = system(true);
    write(&mut system, ENABLE, Size::Word, 0xc0de);
    write(
        &mut system,
        BUFFER,
        Size::Word,
        u32::from(u16::from_le_bytes(*b"ok")),
    );
    write(&mut system, PORTS | 0xfa18, Size::Long, 0x0800_0000);
    let mut lines = Lines::default();
    step(&mut system, &mut lines);
    assert_eq!(lines.0, [(None, b"hi".to_vec())]);

    let mut slot = system.gba_slot();
    system.save_gba_slot(&mut slot).unwrap();
    let mut scratch = system.gba_state_scratch();
    let mut positional = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut positional, &mut scratch)
        .unwrap();
    for form in 0..2 {
        write(
            &mut system,
            BUFFER,
            Size::Word,
            u32::from(u16::from_le_bytes(*b"no")),
        );
        if form == 0 {
            system.load_gba_slot(&mut slot).unwrap();
        } else {
            system
                .load_gba_positional(&positional, &mut scratch)
                .unwrap();
        }
        let mut lines = Lines::default();
        write(&mut system, FLAGS, Size::Word, 0x102);
        step(&mut system, &mut lines);
        assert_eq!(lines.0, [(Some(2), b"ok".to_vec())]);
    }
}
