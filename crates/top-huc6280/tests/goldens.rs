// SPDX-License-Identifier: MPL-2.0
//! Replay the project-authored `HuCards` against the `pce-oracle-v1` captures.
//! The fixture bus supplies the captured VDC IRQ input and status value.

use std::{env, fmt::Write as _, fs, path::Path};

use top_huc6280::{
    Access, Bus, Cpu, Direction, Event, Lines, Phase, Read, Retirement, Speed, Target, Transfer,
    translate,
};

const ROM_SIZE: usize = 0x2000;
const RAM: u32 = 0x1f_0000;

struct Fixture {
    rom: Vec<u8>,
    ram: Vec<u8>,
    master: u32,
    cycles: u32,
    irq1_at: Option<u32>,
    irq1: bool,
    last_sample: u8,
}

impl Fixture {
    fn new(rom: Vec<u8>, irq1_at: Option<u32>) -> Self {
        assert_eq!(rom.len(), ROM_SIZE);
        Self {
            rom,
            ram: vec![0; ROM_SIZE],
            master: 0,
            cycles: 0,
            irq1_at,
            irq1: false,
            last_sample: 0,
        }
    }

    fn peek(&self, physical: u32) -> Read {
        match physical {
            0..=0x1fff => Read::Driven(self.rom[physical as usize]),
            RAM..=0x1f_1fff => Read::Driven(self.ram[(physical - RAM) as usize]),
            _ => Read::OpenBus(0xff),
        }
    }

    fn instruction(&self, cpu: &Cpu, trace: &mut String) {
        let regs = cpu.registers();
        let byte = match self.peek(translate(&regs.mpr, regs.pc)) {
            Read::Driven(byte) | Read::OpenBus(byte) => byte,
        };
        write!(
            trace,
            "I {} {} {:04X} {byte:02X} {:02X} {:02X} {:02X} {:02X} {:02X} ",
            self.master, self.cycles, regs.pc, regs.a, regs.x, regs.y, regs.s, regs.p
        )
        .unwrap();
        for bank in regs.mpr {
            write!(trace, "{bank:02X}").unwrap();
        }
        let speed = if cpu.speed() == Speed::High { 'H' } else { 'L' };
        writeln!(
            trace,
            " {speed} {:02X} {:02X}",
            cpu.io().raw_requests(self.lines()),
            cpu.io().irq_disable()
        )
        .unwrap();
    }

    /// Apply the recorder's address filters and mailbox stop condition.
    fn transfer(&mut self, cpu: &Cpu, transfer: Transfer, trace: &mut String) -> bool {
        let address = match transfer.access.target {
            Target::Mapped { logical, .. } => logical,
            Target::VdcPort(port) => u16::from(port),
        };
        let direction = transfer.access.direction;
        let bank = cpu.registers().mpr[0];
        let (kind, last) = match direction {
            Direction::Read => ('R', 0x21ff),
            Direction::Write(_) => ('W', 0x22ff),
        };
        if address <= last && (address >= 0x2000 || bank == 0xff) {
            writeln!(
                trace,
                "{kind} {} {} {address:04X} {:02X}",
                self.master, self.cycles, transfer.data
            )
            .unwrap();
        }
        if matches!(direction, Direction::Write(_)) {
            if address == 0x2300 {
                let pending = cpu.io().raw_requests(self.lines());
                if pending != self.last_sample {
                    self.last_sample = pending;
                    writeln!(trace, "S {} {} {pending:02X}", self.master, self.cycles).unwrap();
                }
            }
            if address == 0x2200 && transfer.data == 0x54 {
                trace.push_str("END");
                for value in &self.ram[0x200..0x205] {
                    write!(trace, " {value:02X}").unwrap();
                }
                trace.push('\n');
                return true;
            }
        }
        false
    }
}

impl Bus for Fixture {
    fn advance(&mut self, ticks: u32) {
        self.master += ticks;
        if self.irq1_at.is_some_and(|at| self.master >= at) {
            self.irq1_at = None;
            self.irq1 = true;
        }
    }

    fn lines(&self) -> Lines {
        Lines {
            irq1: self.irq1,
            ..Lines::default()
        }
    }

    fn read(&mut self, access: Access) -> Read {
        let Target::Mapped { physical, .. } = access.target else {
            panic!("unexpected direct read");
        };
        if physical == 0x1f_e000 {
            Read::Driven(u8::from(core::mem::take(&mut self.irq1)) << 5)
        } else {
            self.peek(physical)
        }
    }

    fn write(&mut self, access: Access) {
        if let (
            Target::Mapped {
                physical: physical @ RAM..=0x1f_1fff,
                ..
            },
            Direction::Write(data),
        ) = (access.target, access.direction)
        {
            self.ram[(physical - RAM) as usize] = data;
        }
    }

    fn fixed_wait(&self, access: Access, speed: Speed) -> u32 {
        access.video_wait(speed)
    }
}

fn replay(name: &str, rom: Vec<u8>, golden: &str, irq1_at: Option<u32>) {
    let mut bus = Fixture::new(rom, irq1_at);
    let mut cpu = Cpu::default();
    cpu.reset(&mut bus);
    let mut trace = String::new();
    let mut complete = false;
    for _ in 0..1_000_000 {
        if cpu.at_instruction_boundary() {
            bus.instruction(&cpu, &mut trace);
        }
        let phase = cpu.phase();
        let progress = cpu.step(&mut bus, u32::MAX);
        if matches!(phase, Phase::Nominal | Phase::WriteWait) && phase != cpu.phase() {
            bus.cycles += 1;
        }
        match progress.event {
            Event::Access(transfer) if bus.transfer(&cpu, transfer, &mut trace) => {
                complete = true;
                break;
            }
            Event::Retired(Retirement::Interrupt { .. }) => {
                let pc = cpu.registers().pc;
                let pending = cpu.io().raw_requests(bus.lines());
                writeln!(
                    trace,
                    "D {} {} {pc:04X} {pending:02X}",
                    bus.master, bus.cycles
                )
                .unwrap();
            }
            _ => {}
        }
    }
    assert!(complete, "{name}: mailbox publication missing");
    let mut actual_rows = trace.lines();
    for (i, expected) in golden
        .lines()
        .filter(|line| !line.starts_with('#'))
        .enumerate()
    {
        assert_eq!(
            actual_rows.next(),
            Some(expected),
            "{name}, trace row {}",
            i + 1
        );
    }
    assert_eq!(actual_rows.next(), None, "{name}: extra trace row");
}

#[test]
fn pce_oracle_goldens() {
    let Some(corpus) = env::var_os("TOP_CORPUS_DIR") else {
        eprintln!("skipping PCE goldens: TOP_CORPUS_DIR is unset");
        return;
    };
    let root = Path::new(&corpus).join("testroms/pce");
    if !root.exists() {
        eprintln!("skipping PCE goldens: {} is absent", root.display());
        return;
    }
    for (name, golden, irq1_at) in [
        (
            "mailbox",
            include_str!("../../../testroms/pce/goldens/mailbox.trace"),
            None,
        ),
        (
            "cpu-oracle",
            include_str!("../../../testroms/pce/goldens/cpu-oracle.trace"),
            None,
        ),
        // The capture first observes IRQ1 here while I is still set.
        // Its physical assertion edge is outside this CPU fixture's observables.
        (
            "irq-oracle",
            include_str!("../../../testroms/pce/goldens/irq-oracle.trace"),
            Some(595_059),
        ),
    ] {
        let path = root.join(format!("{name}.pce"));
        let rom = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        replay(name, rom, golden, irq1_at);
    }
}
