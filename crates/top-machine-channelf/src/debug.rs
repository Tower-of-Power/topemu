// SPDX-License-Identifier: MPL-2.0
//! Passive reads and cycle stops for the Channel F (ADR-0049 §5).
//!
//! A closing ROMC 00 both retires the previous instruction and latches
//! the next opcode. Identify the driver *before* commit. The earliest
//! published cut that includes its effects is one Φ after the event.
//! The observer has no place in the saved machine.

use top_bus::av::FrameSink;
use top_channelf::slot::Cartridge;
use top_core::{Composition, Slot, System};
use top_f8::{Cycle, PsuPins, ROM_LEN};
use top_time::Time;

use crate::{ChannelF, Machine, output::Batches, run::owner};

pub use top_channelf::{ports::PORT0_CONTROLLER_DISABLE, video::WriteLatches};
pub use top_f8::{AddressRegisters, Instruction, Op, Romc, decode};

/// A PSU's number is its mask page, including the two firmware pages.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Driver {
    Cpu,
    Psu(u8),
    Smi,
    Undriven,
    Conflict,
}

/// Bus ownership and the effective pre-increment PC0. When a cycle
/// has no memory driver, only a unanimous address is meaningful.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Source {
    pub driver: Driver,
    pub pc0: Option<u16>,
}

#[derive(Default)]
struct Selection {
    common: Option<u16>,
    answer: Option<Source>,
}

impl Selection {
    fn drive(&mut self, driver: Driver, pc0: Option<u16>) {
        self.answer = Some(if self.answer.is_some() {
            Source {
                driver: Driver::Conflict,
                pc0: None,
            }
        } else {
            Source { driver, pc0 }
        });
    }

    fn result(self) -> Source {
        match self.answer {
            Some(Source {
                driver: Driver::Conflict,
                ..
            }) => Source {
                driver: Driver::Conflict,
                pc0: self.common,
            },
            Some(source) => source,
            None => Source {
                driver: Driver::Undriven,
                pc0: self.common,
            },
        }
    }
}

/// One completed cycle. The machine passed to the observer is at the
/// following cut, so a write's new value can be read directly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusCycle {
    pub at: Time,
    pub end_phi: u64,
    pub cycle: Cycle,
    pub source: Source,
    pub data: u8,
    pub scratch_write: Option<u8>,
    pub port_write: Option<(u8, u8)>,
}

impl Machine {
    /// Address registers in physical order, including every cartridge chip.
    pub fn address_devices(&self) -> impl Iterator<Item = (Driver, AddressRegisters)> + '_ {
        let chips = self
            .slot
            .chips()
            .into_iter()
            .flat_map(|set| set.devices().map(|(psu, _)| psu));
        self.board
            .firmware()
            .iter()
            .chain(chips)
            .map(|psu| (Driver::Psu(psu.mask().page), psu.state().address))
            .chain(
                self.slot
                    .smi()
                    .map(|board| (Driver::Smi, board.smi().state().address)),
            )
    }

    /// The byte mapped at an address now. Use the actual padded chip image,
    /// active bank and RAM decode. Holes have the board's undriven value.
    #[must_use]
    pub fn debug_byte(&self, address: u16) -> u8 {
        let offset = usize::from(address) % ROM_LEN;
        if let Some(rom) = self.firmware().chips.get(usize::from(address) / ROM_LEN) {
            return rom[offset];
        }
        if let Some(set) = self.slot.chips() {
            for (psu, rom) in set.devices() {
                if psu.selects(address) {
                    return rom[offset];
                }
            }
        }
        self.slot
            .smi()
            .and_then(|smi| smi.read(address))
            .unwrap_or(0xff)
    }

    #[must_use]
    pub fn instruction(&self, address: u16) -> Instruction {
        Instruction {
            address,
            bytes: [0, 1, 2].map(|i| self.debug_byte(address.wrapping_add(i))),
        }
    }

    /// Recover a fetch after ordinary play or a load. An outstanding branch
    /// still has its displacement on the bus. A call saves the return PC in
    /// PC1. After an absolute jump or return overwrites PC0 there need not be
    /// enough evidence, so leave the location unknown until the next fetch.
    #[must_use]
    pub fn current_fetch(&self) -> Option<Source> {
        let cpu = self.board.cpu();
        let op = decode(cpu.opcode()?);
        let mut saved = false;
        let mut distance = 1_u16;
        for romc in cpu.completed_romc() {
            match romc {
                Romc::FetchOperand => distance += 1,
                Romc::BranchRelative => {
                    let delta = i8::from_ne_bytes([self.board.state().bus]);
                    distance = distance.wrapping_add_signed(i16::from(delta));
                }
                Romc::SaveNextAddress | Romc::CallLow => {
                    saved = true;
                    distance = u16::from(op.length());
                }
                Romc::ReturnAddress | Romc::FetchPc0Low | Romc::LoadPc0High | Romc::LoadPc0Low
                    if !saved =>
                {
                    return None;
                }
                _ => {}
            }
        }
        Some(self.select(Romc::FetchOpcode, |r| {
            let pc = if saved { r.pc1 } else { r.pc0 };
            pc.wrapping_sub(distance)
        }))
    }

    fn select(&self, romc: Romc, counter: impl Fn(AddressRegisters) -> u16) -> Source {
        let first = counter(self.board.firmware()[0].state().address);
        let mut selection = Selection {
            common: Some(first),
            answer: None,
        };
        let mut device = |driver, pc: u16, drives| {
            if pc != first {
                selection.common = None;
            }
            if drives {
                selection.drive(driver, Some(pc));
            }
        };
        // Input pins affect the byte returned by a port, never selection.
        // Data itself always comes from the actual settled bus.
        let mut priority = true;
        let firmware = self
            .board
            .firmware()
            .iter()
            .zip(self.firmware().chips.iter().map(AsRef::as_ref));
        let cart = self
            .slot
            .chips()
            .into_iter()
            .flat_map(top_channelf::slot::PsuSet::devices);
        for (psu, rom) in firmware.chain(cart) {
            let page = psu.mask().page;
            let pc = counter(psu.state().address);
            let drives = if romc == Romc::FetchOpcode {
                psu.selects(pc)
            } else {
                let pins = PsuPins {
                    priority_in: page >= 2 && priority,
                    ..PsuPins::default()
                };
                psu.drive(romc, rom, pins).is_some()
            };
            device(Driver::Psu(page), pc, drives);
            if page >= 2 {
                priority = psu.priority_out(priority);
            }
        }
        if let Some(board) = self.slot.smi() {
            let pc = counter(board.smi().state().address);
            let drives = if romc == Romc::FetchOpcode {
                board.read(pc).is_some()
            } else {
                board.drive(romc).is_some()
            };
            device(Driver::Smi, pc, drives);
        }
        selection.result()
    }

    /// What will finish at the end of the pending cycle.
    fn pending_cycle(&self) -> BusCycle {
        let cpu = self.board.cpu();
        let state = self.board.state();
        let cycle = cpu.request();
        let end_phi = state.phi - u64::from(state.cycle_phi) + u64::from(cycle.length.phi());
        let mut source = self.select(cycle.romc, |r| r.pc0);
        if cycle.drive.is_some() {
            source.driver = if source.driver == Driver::Undriven {
                Driver::Cpu
            } else {
                Driver::Conflict
            };
        }
        let port_write = match (cycle.romc, cpu.opcode().map(decode)) {
            (Romc::PortWrite, _) => Some((state.bus, cpu.registers().a)),
            (Romc::Idle, Some(Op::Outs(port @ 0..=1))) => Some((port, cpu.registers().a)),
            _ => None,
        };
        BusCycle {
            at: Time {
                domain: ChannelF::reference_domain(self),
                edge: end_phi * u64::from(self.timing().ticks_per_phi),
            },
            end_phi,
            cycle,
            source,
            data: 0,
            scratch_write: cpu.scratch_write(),
            port_write,
        }
    }
}

/// Run the ordinary board and mixer up to a field cut or the first cycle
/// for which the callback returns true. A single kernel pass covers the
/// entire interval. No pending effect needs replay on resume.
///
/// # Errors
/// Refuses invalid cuts, provisional machines and incompatible recovery slots.
pub fn run(
    system: &mut System<ChannelF>,
    target: Time,
    recovery: &Slot<Machine>,
    sink: &mut impl FrameSink,
    mut stop: impl FnMut(&Machine, BusCycle) -> bool,
) -> Result<(), top_state::StateError> {
    system.state().canonical()?;
    recovery.check(system.state())?;
    if ChannelF::normalize_target(system.machine(), target) != Some(target)
        || target.edge < system.cut().edge
    {
        return Err(top_state::StateError::InvalidScalar);
    }
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let machine = pass.machine_mut();
    let period = u64::from(machine.timing().ticks_per_phi);
    let mut batches = Batches::new(sink);
    while machine.now() < target.edge {
        let mut event = machine.pending_cycle();
        if event.at.edge >= target.edge {
            machine.run_until(target.edge, &mut batches);
            break;
        }
        machine.run_until(event.at.edge + period, &mut batches);
        event.data = machine.board.state().bus;
        if stop(machine, event) {
            break;
        }
    }
    batches.finish();
    let cut = Time {
        edge: machine.now(),
        ..target
    };
    pass.commit(cut);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Firmware, Image, Model};
    use alloc::vec;
    use top_cart::channelf::Board;

    const TICKS_PER_PHI: u64 = crate::Timing::FIRST_NTSC.ticks_per_phi as u64;

    #[test]
    fn channelf_fetch_uses_the_answering_device_even_when_pc0_copies_diverge() {
        for (board, expected) in [
            (Board::Standard, Driver::Psu(2)),
            (Board::Multi, Driver::Smi),
        ] {
            let image = Image {
                board,
                rom: vec![0x73, 0x2b],
            };
            let mut machine =
                Machine::power_on(Model::FirstNtsc, Firmware::authored(&[]), Some(image)).unwrap();
            // The first two cycles are reset. The next is an opcode fetch.
            machine.run_until(11 * TICKS_PER_PHI, &mut ());
            let [first, second] = machine.board.firmware_mut();
            first.state_mut().address.pc0 = 0x0400;
            second.state_mut().address.pc0 = 0x0001;
            if let Some(set) = machine.slot.chips_mut() {
                set.chip_mut(0).unwrap().state_mut().address.pc0 = 0x0800;
            } else {
                machine
                    .slot
                    .smi_mut()
                    .unwrap()
                    .smi_mut()
                    .state_mut()
                    .address
                    .pc0 = 0x0800;
            }
            let cycle = machine.pending_cycle();
            assert_eq!(cycle.cycle.romc, Romc::FetchOpcode);
            assert_eq!(
                cycle.source,
                Source {
                    driver: expected,
                    pc0: Some(0x0800)
                }
            );
            machine.run_until(15 * TICKS_PER_PHI, &mut ());
            assert_eq!(machine.board.cpu().opcode(), Some(0x73));
            assert_eq!(machine.current_fetch(), Some(cycle.source));
            // A second answering page cannot supply a unique address.
            machine.board.firmware_mut()[0].state_mut().address.pc0 = 0x0020;
            assert_eq!(
                machine.pending_cycle().source,
                Source {
                    driver: Driver::Conflict,
                    pc0: None
                }
            );
        }
    }

    #[test]
    fn channelf_attach_recovers_taken_branches_and_saved_call_addresses() {
        for (program, cut, next) in [
            ([0x90, 0x7f, 0], 25, 0x80),     // BR +127
            ([0x90, 0xfe, 0], 25, 0xffff),   // BR -2 wraps
            ([0x28, 0x04, 0x20], 37, 0x420), // PI 0420
        ] {
            let mut machine =
                Machine::power_on(Model::FirstNtsc, Firmware::authored(&program), None).unwrap();
            machine.run_until(cut * TICKS_PER_PHI, &mut ());
            assert_eq!(machine.board.firmware()[0].state().address.pc0, next);
            assert_eq!(
                machine.current_fetch(),
                Some(Source {
                    driver: Driver::Psu(0),
                    pc0: Some(0),
                })
            );
        }
    }

    #[test]
    fn channelf_disassembly_observes_live_smi_banks_and_ram() {
        let mut rom = vec![0x2b; 0x4000];
        rom[0x2000..0x2003].copy_from_slice(&[0x29, 0x28, 0x00]);
        let image = Image {
            board: Board::Multi,
            rom,
        };
        let mut machine =
            Machine::power_on(Model::FirstNtsc, Firmware::authored(&[]), Some(image)).unwrap();
        assert_eq!(machine.instruction(0x800).op(), Op::Nop);
        machine.slot.smi_mut().unwrap().latches_mut().bank = 1;
        assert_eq!(machine.instruction(0x800).bytes, [0x29, 0x28, 0x00]);
        assert!(machine.slot.ram_mut().unwrap().set(0, 0x1f));
        assert_eq!(machine.instruction(0x2800).op(), Op::Inc);
        assert_eq!(machine.debug_byte(0x3000), 0xff);
    }
}
