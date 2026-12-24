// SPDX-License-Identifier: MPL-2.0
//! A flat test board: 64 KiB of writable memory behind one set of address
//! registers with DC1, 256 plain ports and a log of the machine cycles.

use top_f8::{AddressRegisters, Bus, BusUse, Cycle, CycleLength, F3850, Inputs};

pub struct Board {
    pub memory: Vec<u8>,
    pub address: AddressRegisters,
    pub ports: [u8; 256],
    /// What the outside asserts on the CPU's own two ports.
    pub pins: [u8; 2],
    pub int_req: bool,
    pub vector: u16,
    pub log: Vec<Cycle>,
    port: u8,
    latches: [u8; 2],
}

impl Board {
    pub fn new(program: &[u8]) -> Self {
        let mut memory = vec![0; 0x1_0000];
        memory[..program.len()].copy_from_slice(program);
        Self {
            memory,
            address: AddressRegisters::new(true),
            ports: [0; 256],
            pins: [0; 2],
            int_req: false,
            vector: 0,
            log: Vec::new(),
            port: 0,
            latches: [0; 2],
        }
    }
}

impl Bus for Board {
    fn cycle(&mut self, cycle: Cycle) -> u8 {
        self.log.push(cycle);
        let device = match self.address.bus_use(cycle.romc) {
            BusUse::MemoryRead(address) => Some(self.memory[usize::from(address)]),
            BusUse::Register { value, .. } => Some(value),
            BusUse::VectorLow => Some(self.vector.to_be_bytes()[1]),
            BusUse::VectorHigh => Some(self.vector.to_be_bytes()[0]),
            BusUse::PortRead => Some(self.ports[usize::from(self.port)]),
            BusUse::None | BusUse::MemoryWrite(_) | BusUse::PortWrite => None,
        };
        assert!(
            device.is_none() || cycle.drive.is_none(),
            "the CPU and a device both drive in {cycle:?}"
        );
        let data = device.or(cycle.drive).unwrap_or(0xff);
        match self.address.bus_use(cycle.romc) {
            BusUse::MemoryWrite(address) => self.memory[usize::from(address)] = data,
            BusUse::PortWrite => self.ports[usize::from(self.port)] = data,
            _ => {}
        }
        self.address.commit(cycle.romc, data);
        self.port = data;
        data
    }

    fn inputs(&mut self) -> Inputs {
        Inputs {
            int_req: self.int_req,
            port_pins: [
                self.pins[0] | self.latches[0],
                self.pins[1] | self.latches[1],
            ],
        }
    }
}

pub struct Rig {
    pub cpu: F3850,
    pub board: Board,
}

impl Rig {
    /// A CPU that has run its reset sequence and fetched the byte at 0000.
    /// `prepare` sets registers before the fetch, because a branch takes its
    /// test when it is fetched.
    pub fn start(program: &[u8], prepare: impl FnOnce(&mut F3850)) -> Self {
        let mut rig = Self {
            cpu: F3850::new(),
            board: Board::new(program),
        };
        prepare(&mut rig.cpu);
        rig.instruction();
        rig.board.log.clear();
        rig
    }

    /// Runs one machine cycle; true when it closed an instruction.
    pub fn cycle(&mut self) -> bool {
        self.board.latches = [self.cpu.port_latch(0), self.cpu.port_latch(1)];
        self.cpu.step_cycle(&mut self.board).1
    }

    /// Runs to the end of the current instruction or sequence.
    pub fn instruction(&mut self) {
        for _ in 0..16 {
            if self.cycle() {
                return;
            }
        }
        panic!("the sequence does not close");
    }

    pub fn instructions(&mut self, count: usize) {
        for _ in 0..count {
            self.instruction();
        }
    }

    /// The address of the instruction in progress.
    pub fn at(&self) -> u16 {
        self.board.address.pc0.wrapping_sub(1)
    }

    /// The logged cycles in the notation of the tables: `L03 S00`.
    pub fn cycles(&self) -> String {
        let steps: Vec<String> = self
            .board
            .log
            .iter()
            .map(|cycle| {
                let length = match cycle.length {
                    CycleLength::Short => 'S',
                    CycleLength::Long => 'L',
                };
                format!("{length}{:02X}", cycle.romc.bits())
            })
            .collect();
        steps.join(" ")
    }

    pub fn clocks(&self) -> u32 {
        self.board
            .log
            .iter()
            .map(|cycle| u32::from(cycle.length.phi()))
            .sum()
    }
}
