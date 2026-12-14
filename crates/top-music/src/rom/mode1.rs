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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        RenderProfile,
        compiler::Compiled,
        driver::{DriverStream, Tick},
    };
    use top_sound_rig::{EventLog, TimedWrite, expansion::PcmWrite};

    #[test]
    fn program_and_sample_data_beyond_prg_bank_report_mode1_capacity() {
        // One register write per field over 20,000 fields needs at least
        // 20,000 * (6-byte packet header + 2-byte write) of field stream,
        // over the 128 KiB PRG bank before the Sub program itself.
        let fields = 20_000usize;
        let field_ticks = RenderProfile::Ntsc.field_ticks();
        let mut events = Vec::new();
        for i in 0..fields {
            events.push(TimedWrite {
                tick: i as u64 * field_ticks,
                seq: i as u64,
                write: MdWrite::Pcm(PcmWrite::Register {
                    reg: 8,
                    value: 0xff,
                }),
            });
        }
        let compiled = Compiled {
            events: EventLog::new(events).unwrap(),
            driver: DriverStream {
                profile: RenderProfile::Ntsc,
                dac: false,
                ticks: vec![Tick::Plain(Vec::new()); fields],
                loop_tick: None,
            },
            rows: Vec::new(),
        };
        let mut rom = vec![0; crate::rom::BANK];
        assert!(matches!(
            append(&mut rom, &compiled),
            Err(Error::Mode1Capacity {
                available: PRG_BANK_SIZE,
                ..
            })
        ));
    }

    #[test]
    fn wave_bytes_are_placed_at_their_absolute_addresses() {
        let events = EventLog::new(vec![
            TimedWrite {
                tick: 0,
                seq: 0,
                write: MdWrite::Pcm(PcmWrite::Wave {
                    address: 0x2000,
                    value: 0x34,
                }),
            },
            TimedWrite {
                tick: 0,
                seq: 1,
                write: MdWrite::Pcm(PcmWrite::Register {
                    reg: 8,
                    value: 0xfe,
                }),
            },
        ])
        .unwrap();
        let compiled = Compiled {
            events,
            driver: DriverStream {
                profile: RenderProfile::Ntsc,
                dac: false,
                ticks: vec![Tick::Plain(Vec::new())],
                loop_tick: None,
            },
            rows: Vec::new(),
        };
        let mut rom = vec![0; crate::rom::BANK];
        append(&mut rom, &compiled).unwrap();
        let source = u32::from_be_bytes(rom[CONFIG..CONFIG + 4].try_into().unwrap()) as usize;
        let program = &rom[source..];
        // The Sub header at 0x100 records the wave offset and length; the
        // byte at absolute address 0x2000 survives the 0x80 fill.
        let wave_at = u32::from_be_bytes(program[SUB_HEADER..SUB_HEADER + 4].try_into().unwrap());
        let wave_len =
            u32::from_be_bytes(program[SUB_HEADER + 4..SUB_HEADER + 8].try_into().unwrap());
        assert_eq!(wave_len, 0x2001);
        assert_eq!(program[wave_at as usize + 0x2000], 0x34);
        assert_eq!(program[wave_at as usize], 0x80);
    }
}
