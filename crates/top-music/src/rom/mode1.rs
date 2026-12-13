// SPDX-License-Identifier: MPL-2.0
//! Mega CD Mode 1 cart payload. The Sub CPU runs from uploaded PRG-RAM.

use top_sound_rig::{MdWrite, expansion::PcmWrite};

use super::{Error, ROM_LIMIT};
use crate::compiler::Compiled;

pub(super) const SHELL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mode1-shell.bin"));
const SUB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mode1-sub.bin"));
const CONFIG: usize = 0x1fe0;
const PRG_BANK_SIZE: usize = 0x2_0000;
const SUB_HEADER: usize = 0x100;
const _: () = assert!(SHELL.len() <= CONFIG);

pub(super) fn append(rom: &mut Vec<u8>, compiled: &Compiled) -> Result<(), Error> {
    let field_count = compiled.driver.ticks().len();
    let field_ticks = compiled.driver.profile.field_ticks();
    let mut fields = vec![Vec::new(); field_count];
    let mut wave = Vec::new();
    for event in compiled.events.as_slice() {
        match event.write {
            MdWrite::Pcm(PcmWrite::Wave { address, value }) => {
                let address = usize::from(address);
                if address >= wave.len() {
                    wave.resize(address + 1, 0x80);
                }
                wave[address] = value;
            }
            MdWrite::Pcm(PcmWrite::Register { reg, value }) => {
                let field = usize::try_from(event.tick / field_ticks).expect("compiled field");
                fields[field].extend([reg * 2, value]);
            }
            _ => (),
        }
    }

    let mut program = SUB.to_vec();
    let wave_at = program.len();
    program.extend(&wave);
    program.resize(program.len().next_multiple_of(2), 0);
    let stream_at = program.len();
    put(&mut program, SUB_HEADER, wave_at);
    put(&mut program, SUB_HEADER + 4, wave.len());
    put(&mut program, SUB_HEADER + 8, stream_at);

    let positions: Vec<_> = fields
        .iter()
        .scan(stream_at, |position, field| {
            let start = *position;
            *position += 6 + field.len();
            Some(start)
        })
        .collect();
    let mut end = stream_at;
    for (i, field) in fields.into_iter().enumerate() {
        end = program.len() + field.len() + 6;
        let next = positions.get(i + 1).copied().unwrap_or_else(|| {
            compiled
                .driver
                .loop_tick()
                .map_or(end, |loop_field| positions[loop_field])
        });
        let count = u16::try_from(field.len() / 2).expect("PCM register writes per field");
        program.extend(count.to_be_bytes());
        program.extend(field);
        program.extend(u32::try_from(next).expect("PRG address").to_be_bytes());
    }
    if compiled.driver.loop_tick().is_none() {
        debug_assert_eq!(end, program.len());
        program.extend([0xff; 2]);
    }
    if program.len() > PRG_BANK_SIZE {
        return Err(Error::Mode1Capacity {
            required: program.len(),
            available: PRG_BANK_SIZE,
        });
    }
    rom.resize(rom.len().next_multiple_of(2), 0);
    if rom.len() + program.len() > ROM_LIMIT {
        return Err(Error::CartridgeCapacity { tick: field_count });
    }
    let source = rom.len();
    put(rom, CONFIG, source);
    let count = u16::try_from(program.len() / 2 - 1).expect("one PRG bank of words");
    rom[CONFIG + 4..CONFIG + 6].copy_from_slice(&count.to_be_bytes());
    rom.extend(program);
    Ok(())
}

fn put(out: &mut [u8], at: usize, value: usize) {
    out[at..at + 4].copy_from_slice(&u32::try_from(value).expect("payload offset").to_be_bytes());
}
