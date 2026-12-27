// SPDX-License-Identifier: MPL-2.0
//! One colour clock of the machine, in the order of ADR-0057 §4 (crate note 1).

use top_aga::alice::Decision;
use top_aga::beam::refresh_register;
use top_aga::blit::ChipRam;
use top_aga::regs::Reg;
use top_aga::slot::Owner;
use top_cd32::CHIP_RAM_BYTES;
use top_cd32::ram;
use top_m68020::bus::Port;
use top_paula::disk::{DiskWord, NO_DRIVE_DATA};
use top_state::MemBlock;

use crate::machine::{CIA_A, CIA_B, COUNT_LINES, E_CLOCK, Machine};
use crate::video::Capture;

/// The fire pin of port 2, which is Alice's light-pen pin too (crate note 11).
const PEN_PIN: u8 = 0x80;

/// Processor clocks in a step.
const CPU_CLOCKS: u8 = 4;

/// Chip RAM as the Blitter uses it.
pub(crate) struct Ram<'a>(pub &'a mut MemBlock);

impl ChipRam for Ram<'_> {
    fn read(&mut self, address: u32) -> u16 {
        ram::read_word(self.0.bytes(), address)
    }

    fn write(&mut self, address: u32, value: u16) {
        write_ram(self.0, address & !1, &value.to_be_bytes());
    }
}

/// Writes bytes that do not cross a long word.
pub(crate) fn write_ram(block: &mut MemBlock, address: u32, bytes: &[u8]) {
    let at = address as usize & (CHIP_RAM_BYTES - 1);
    let written = block.write(at, bytes);
    debug_assert!(written, "the bytes are inside one long word");
}

/// Runs one colour clock and returns who had its slot.
#[cfg(test)]
pub(crate) fn step(machine: &mut Machine) -> Owner {
    step_with_output(machine, None).0
}

/// Runs one colour clock and returns both the slot owner and the eight
/// super-high-resolution `0x00RR_GGBB` pixels Lisa produced during it.
#[cfg(test)]
pub(crate) fn step_with_pixels(machine: &mut Machine) -> (Owner, [u32; 8]) {
    step_with_output(machine, None)
}

pub(crate) fn step_with_output(
    machine: &mut Machine,
    output: Option<&mut Capture<'_>>,
) -> (Owner, [u32; 8]) {
    // 1. Beam.
    let edge = machine.alice.begin(machine.board.fire & PEN_PIN != 0);

    // 2. Timed devices.
    devices(machine, edge.line);

    // 3. Slot owner.
    let decision = machine.alice.decide();

    // 4. Transfer. The Copper also takes its internal steps here.
    let before = machine.interrupt_level();
    let answer = transfer(machine, decision);
    let memory = machine.ram.bytes();
    let write = machine
        .alice
        .copper(decision.copper, |address| ram::read_word(memory, address));
    if let Some((reg, value)) = write {
        machine.write_register(reg, value);
    }
    let delayed = matches!(decision.owner, Owner::Processor | Owner::Copper)
        && machine.interrupt_level() != before;

    // 5. Chips.
    let finished = machine
        .alice
        .blitter
        .clock(decision.blitter, &mut Ram(&mut machine.ram));
    machine.paula.run(1);
    let pixels = if let Some(output) = output {
        let dots = core::array::from_fn(|_| machine.lisa.step_dot());
        output.slot(machine.board.next, edge, &machine.alice, dots);
        dots.map(|dot| dot.rgb)
    } else {
        machine.lisa.step_slot()
    };

    // 6. Interrupts.
    let requests = machine.alice.interrupts(decision, finished);
    machine.paula.request(requests);
    let [ports, exter] = [CIA_A, CIA_B].map(|index| machine.cias[index].interrupt());
    machine.paula.sample_pins(ports, exter);

    // 7. Processor.
    let level = machine.interrupt_level();
    processor(machine, if delayed { before } else { level }, level);
    if machine.alice.access.ends(decision.owner) {
        let (data, port) = answer;
        machine.cpu.complete_waiting_transfer(data, port);
        machine.follow(CPU_CLOCKS);
    }

    let board = &mut machine.board;
    board.e_phase = (board.e_phase + 1) % E_CLOCK;
    board.next += machine.params.time().colour_clock();
    (decision.owner, pixels)
}

/// Item 2: adapters, save chip, and what a line ends.
fn devices(machine: &mut Machine, line: bool) {
    if machine.board.e_phase == 0 {
        for cia in &mut machine.cias {
            cia.clock();
        }
    }
    if line {
        machine.cias[CIA_B].tod_edge();
        let audio = machine.paula.take_audio_requests();
        let disk = machine.paula.disk_slots_wanted();
        machine
            .alice
            .dma
            .latch_line(audio.words, audio.restarts, disk);
    }
    machine.adapter_step();

    let save = &mut machine.save_chip;
    if save.left > 0 {
        save.left -= 1;
        if save.left == 0 {
            let done = machine.save.update(0, top_akiko::EEPROM_BYTES, |bytes| {
                if let Some(memory) = bytes.first_chunk_mut() {
                    save.chip.finish_write(memory);
                }
            });
            debug_assert!(done, "the range is the whole block");
        }
    }
    if line {
        machine.akiko.count += 1;
        if machine.akiko.count == COUNT_LINES {
            machine.akiko.count = 0;
            machine.cias[CIA_A].tod_edge();
        }
        for port in &mut machine.ports {
            port.line();
        }
        machine.connect();
        machine.paula.pot.line();
    }
}

/// Item 4 for every owner but the Copper and the Blitter. Returns what the
/// processor gets, when it is the owner.
fn transfer(machine: &mut Machine, decision: Decision) -> (u32, Port) {
    match decision.owner {
        Owner::Plane(plane) => {
            let (address, mode) = machine.alice.plane(plane, decision.modulo);
            let memory = machine.ram.bytes();
            let data = mode.read(address, |at| ram::read_long(memory, at));
            machine.lisa.plane_data(plane, data);
        }
        Owner::Sprite(sprite, second) => {
            let (address, reg, mode) = machine.alice.sprite(sprite, second);
            let memory = machine.ram.bytes();
            let data = mode.read(address, |at| ram::read_long(memory, at));
            if reg.offset() & 4 == 0 {
                // Position and control take the first word of any fetch width.
                let [high, low, ..] = data.to_be_bytes();
                machine.write_register(reg, u16::from_be_bytes([high, low]));
            } else {
                machine.lisa.sprite_data(sprite, second, data);
            }
        }
        Owner::Audio(channel) => {
            if let Some((address, reg)) = machine.alice.dma.fetch_audio(channel) {
                let word = ram::read_word(machine.ram.bytes(), address);
                machine.write_register(reg, word);
            }
        }
        Owner::Disk => disk_word(machine, decision.slot),
        Owner::Processor => return machine.slot_access(),
        Owner::Refresh => {
            if let Some(strobe) = refresh_register(
                decision.slot,
                &machine.alice.counter,
                machine.alice.totals(),
            ) {
                machine.lisa.write(strobe, 0);
            }
        }
        Owner::Free | Owner::Copper | Owner::CopperLost | Owner::Blitter => {}
    }
    (0, Port::Long)
}

/// A stopped transfer can lose its word after Alice sampled the request.
fn disk_word(machine: &mut Machine, slot: top_aga::beam::Slot) {
    let Some(word) = machine.paula.take_disk_word() else {
        return;
    };
    let Some(address) = machine.alice.dma.disk_address(slot) else {
        return;
    };
    match word {
        DiskWord::ToMemory => write_ram(&mut machine.ram, address, &NO_DRIVE_DATA.to_be_bytes()),
        DiskWord::FromMemory => {
            // The controller clocks the word out to an empty connector.
            let _discarded = ram::read_word(machine.ram.bytes(), address);
        }
    }
}

/// Item 7. A write can change IPL between the second and third clocks
/// (crate note 13). No half-step state survives a cut.
fn processor(machine: &mut Machine, first: u8, last: u8) {
    let mut clock = 0;
    loop {
        machine.follow(clock);
        if clock == CPU_CLOCKS {
            break;
        }
        // The processor does not stop where a transfer begins to wait.
        let (end, level) = if first != last && clock < CPU_CLOCKS / 2 {
            (CPU_CLOCKS / 2, first)
        } else {
            (CPU_CLOCKS, last)
        };
        let left = end - clock;
        let limit = match machine.cpu.bus.transfer {
            Some(transfer) if !transfer.waiting => transfer.clocks_left.clamp(1, left),
            _ => left,
        };
        let run = machine.cpu.run_with_ipl(limit.into(), level);
        let clocks = u8::try_from(run.clocks).unwrap_or(limit).min(limit);
        // A processor that neither runs nor opens a transfer waits.
        let idle = clocks == 0 && machine.cpu.bus.transfer.is_none();
        clock += clocks + u8::from(idle);
    }
}

impl Machine {
    /// A register write by the Copper, the processor or DMA. All three chips
    /// are on the bus.
    pub(crate) fn write_register(&mut self, reg: Reg, value: u16) {
        self.alice.write(reg, value);
        self.lisa.write(reg, value);
        self.write_paula(reg, value);
    }
}

#[cfg(test)]
#[path = "slot_tests.rs"]
mod tests;
