// SPDX-License-Identifier: MPL-2.0
//! Binary v1 fixtures at `SingleStepTests/huc6280` revision
//! 4ce378e04e243437e6f74dfe76c3cb7c70e45bf1. No board I/O or waits.

use std::{env, fs, path::Path};

use top_huc6280::{
    Access, AccessKind, Bus, Cpu, Direction, Event, Mode, Read, Registers, Speed, Target, opcode,
};

struct VectorBus {
    ram: Vec<u8>,
}

impl Bus for VectorBus {
    fn advance(&mut self, _: u32) {}

    fn read(&mut self, access: Access) -> Read {
        let Target::Mapped { physical, .. } = access.target else {
            panic!("unexpected direct read");
        };
        Read::Driven(self.ram[physical as usize])
    }

    fn write(&mut self, access: Access) {
        if let (Target::Mapped { physical, .. }, Direction::Write(value)) =
            (access.target, access.direction)
        {
            self.ram[physical as usize] = value;
        }
    }

    fn decode_io(&self) -> bool {
        false
    }
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> &'a [u8] {
        let (bytes, left) = self.0.split_at(count);
        self.0 = left;
        bytes
    }

    fn array<const N: usize>(&mut self) -> [u8; N] {
        self.take(N).try_into().unwrap()
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }

    fn record(&mut self) -> Self {
        let size = self.u32() as usize;
        Self(self.take(size - 4))
    }
}

struct Image {
    regs: Registers,
    ram: Vec<(usize, u8)>,
}

impl Image {
    fn decode(source: &mut Cursor<'_>) -> Self {
        let mut state = source.record();
        let [accumulator, index_x, index_y, stack, status] = state.array();
        let pc = u16::from_le_bytes(state.array());
        let mpr = state.array();
        let count = state.u32();
        let ram = (0..count)
            .map(|_| (state.u32() as usize, state.array::<1>()[0]))
            .collect();
        assert!(state.0.is_empty());
        Self {
            regs: Registers {
                a: accumulator,
                x: index_x,
                y: index_y,
                s: stack,
                p: status & !0x10,
                pc,
                mpr,
            },
            ram,
        }
    }
}

fn pin_word(event: Event) -> Option<u32> {
    match event {
        Event::Internal => Some(0),
        Event::Access(transfer) => {
            let Target::Mapped { physical, .. } = transfer.access.target else {
                // In the corpus the dedicated VDC strobe occupies an idle slot.
                assert_eq!(transfer.access.kind, AccessKind::VdcStrobe);
                return Some(0);
            };
            let pins = match (transfer.access.direction, transfer.access.kind) {
                (Direction::Read, AccessKind::Dummy) => 5,
                (Direction::Read, _) => 1,
                (Direction::Write(_), _) => 2,
            };
            Some((u32::from(transfer.data) << 24) | (physical << 3) | pins)
        }
        _ => None,
    }
}

fn verify_case(bus: &mut VectorBus, mut case: Cursor<'_>, byte: u8) {
    let name = std::str::from_utf8(case.take(50)).unwrap().trim_end();
    assert_eq!(case.u32(), u32::from(byte), "{name}");
    let initial = Image::decode(&mut case);
    let expected = Image::decode(&mut case);
    let total = case.u32();
    let stored = case.u32();
    let cycles: Vec<u32> = (0..stored).map(|_| case.u32()).collect();
    assert!(case.0.is_empty(), "{name}");
    for &(address, value) in &initial.ram {
        bus.ram[address] = value;
    }
    let mut cpu = Cpu::from_registers(initial.regs, Speed::Low);
    let block = opcode(byte).mode == Mode::Blk;
    let truncated = total > stored;
    if truncated {
        assert!(block && stored == 500, "{name}");
        // Setup is fully captured. The missing RAM inputs make the tail
        // irreproducible, but its declared length must agree with the trace.
        let len = u16::from_le_bytes([cycles[10].to_le_bytes()[3], cycles[11].to_le_bytes()[3]]);
        let len = if len == 0 { 65_536 } else { u32::from(len) };
        assert_eq!(total, 17 + 6 * len, "{name}");
    }

    let mut observed = 0;
    for _ in 0..=total.min(stored) * 5 + 2 {
        let progress = cpu.step(bus, u32::MAX);
        if let Some(word) = pin_word(progress.event) {
            assert_eq!(Some(&word), cycles.get(observed), "{name} cycle {observed}");
            observed += 1;
            if truncated && observed == cycles.len() {
                break;
            }
        }
        if matches!(progress.event, Event::Retired(_)) {
            break;
        }
    }
    assert_eq!(observed, cycles.len(), "{name}");
    if !truncated {
        assert!(cpu.at_instruction_boundary(), "{name}: missing retirement");
        // MPR latch isn't serialized by this corpus. The independent
        // board-facing goldens exercise the held result after TAM and TMA.
        let mut regs = cpu.registers();
        let tma_zero = byte == 0x43 && cycles[1].to_le_bytes()[3] == 0;
        if tma_zero {
            regs.a = expected.regs.a;
        }
        // These vectors take Z from A AND the old byte. The hardware report
        // and the captured golden take it from the written result (U-1603).
        if matches!(byte, 0x04 | 0x0c | 0x14 | 0x1c) {
            let written = cycles[cycles.len() - 1].to_le_bytes()[3];
            assert_eq!(regs.p & 2 != 0, written == 0, "{name}: Z");
            regs.p = (regs.p & !2) | (expected.regs.p & 2);
        }
        assert_eq!(regs, expected.regs, "{name}");
        for &(address, value) in &expected.ram {
            assert_eq!(bus.ram[address], value, "{name} RAM ${address:06X}");
        }
    }

    // Only the recorded initial and write addresses were populated.
    for &(address, _) in &initial.ram {
        bus.ram[address] = 0;
    }
    for &word in &cycles {
        if word & 2 != 0 {
            bus.ram[((word >> 3) & 0x1f_ffff) as usize] = 0;
        }
    }
}

fn verify_file(root: &Path, bus: &mut VectorBus, byte: u8) {
    let path = root.join(format!("{byte:02x}.json.bin"));
    let file = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut cursor = Cursor(&file);
    let count = cursor.u32();
    assert_eq!(count, 2_500, "{}", path.display());
    for _ in 0..count {
        verify_case(bus, cursor.record(), byte);
    }
    assert!(cursor.0.is_empty(), "{}", path.display());
}

#[test]
fn pinned_ordered_bus_vectors() {
    let Some(corpus) = env::var_os("TOP_CORPUS_DIR") else {
        eprintln!("skipping HuC6280 vectors: TOP_CORPUS_DIR is unset");
        return;
    };
    let root = Path::new(&corpus).join("singlestep/huc6280/v1");
    if !root.exists() {
        eprintln!("skipping HuC6280 vectors: {} is absent", root.display());
        return;
    }
    let mut bus = VectorBus {
        ram: vec![0; 1 << 21],
    };
    for byte in 0..=255 {
        verify_file(&root, &mut bus, byte);
    }
}
