// SPDX-License-Identifier: MPL-2.0
//! Known LC8953/LC98000 programs and ADR-0016 bus cost revision 1 (U-0709).
use super::{
    Grid,
    board::{Controls, DECODER_RAM, DmaTarget, Memory, PROGRAM},
    later,
};
use alloc::{vec, vec::Vec};
use top_bus::{CycleReq, Event, HackId, Size};
use top_state::{MemBlock, pod_struct};

pub(super) const HYPOTHESIS: HackId = HackId::NgcdAtomicDma;
pub(super) const COST_REVISION: u8 = 1;
#[derive(Clone, Copy)]
pub(super) struct Dma {
    addresses: [u32; 2],
    fill: [u16; 2],
    count: u32,
    program: [u16; 9],
    busy: bool,
    pub(super) release: Option<u64>,
    pub(super) fired: bool,
    revision: u8,
}

pod_struct!(Dma {
    1 => addresses: [u32; 2], 2 => fill: [u16; 2], 3 => count: u32,
    4 => program: [u16; 9], 5 => busy: bool, 6 => release: Option<u64>,
    7 => fired: bool, 8 => revision: u8,
});

impl Dma {
    pub(super) const fn new() -> Self {
        Self {
            addresses: [0; 2],
            fill: [0; 2],
            count: 0,
            program: [0; 9],
            busy: false,
            release: None,
            fired: false,
            revision: COST_REVISION,
        }
    }

    pub(super) fn clear(&mut self) {
        // The clear strobe resets operands and busy. The loaded program,
        // decoder endpoint and hypothesis history are separate latches.
        self.addresses = [0; 2];
        self.fill = [0; 2];
        self.count = 0;
        self.busy = false;
    }

    pub(super) const fn status(self) -> u16 {
        if self.busy { 0x40 } else { 0 }
    }

    pub(super) fn write_operand(&mut self, slot: usize, value: u16) {
        match slot {
            0x64..=0x6a => set_half(&mut self.addresses[(slot - 0x64) / 4], slot, value),
            0x6c | 0x6e => self.fill[(slot - 0x6c) / 2] = value,
            0x70 | 0x72 => set_half(&mut self.count, slot, value),
            0x7e..=0x8e => self.program[(slot - 0x7e) / 2] = value,
            _ => unreachable!("DMA operand slot"),
        }
    }

    pub(super) fn is_start(req: &CycleReq) -> bool {
        req.kind.is_write()
            && req.addr & 0xf0_0000 == 0xf0_0000
            && matches!(
                (req.size, req.addr & 0x1ff),
                (Size::Byte, 0x61) | (Size::Word, 0x60)
            )
            && req.data & 0xff == 0x40
    }

    pub(super) fn valid(self) -> bool {
        self.revision == COST_REVISION
            && self.release.is_none_or(|at| {
                self.fired
                    && !self.busy
                    && (at == u64::MAX || at % u64::from(Grid::M68000.get()) == 0)
            })
    }

    pub(super) fn prepare(c: &Controls, palette_bank: bool) -> Start {
        let dma = &c.dma;
        if dma.count == 0 {
            return Start::Zero;
        }
        let Some(mode) = Mode::decode(dma.program[0]) else {
            return Start::Unsupported;
        };
        let [a1, a2] = dma.addresses;
        let address = if mode.uses_memory_source() {
            if DmaTarget::resolve(c, palette_bank, a1).is_none() {
                return Start::Unsupported;
            }
            a2
        } else {
            a1
        };
        let Some(target) = DmaTarget::resolve(c, palette_bank, address) else {
            return Start::Unsupported;
        };
        let mut count = dma.count;
        if mode.uses_decoder() {
            if !c.decoder.transfer.armed {
                return Start::Unarmed;
            }
            let limit = u32::from(c.decoder.transfer.dbc).div_ceil(2);
            if limit != 0 {
                count = count.min(limit);
            }
        }
        Start::Transfer(Transfer {
            mode,
            target,
            address,
            count,
        })
    }

    pub(super) fn rejection(self, at: u64) -> Event {
        Event::NgcdDmaRejected {
            at,
            addresses: self.addresses,
            fill: self.fill,
            count: self.count,
            program: self.program,
        }
    }
}

fn set_half(register: &mut u32, slot: usize, value: u16) {
    let shift = if slot & 2 == 0 { 16 } else { 0 };
    *register = (*register & !(0xffff << shift)) | (u32::from(value) << shift);
}

#[derive(Clone, Copy)]
enum Mode {
    Fill,
    Copy,
    Expand,
    DecoderCopy,
    DecoderExpand,
    AddressWords,
    AddressBytes,
}

impl Mode {
    const fn decode(first: u16) -> Option<Self> {
        Some(match first {
            0xffcd | 0xffdd => Self::Fill,
            0xfe3d | 0xfe6d => Self::Copy,
            0xe2dd | 0xf2dd => Self::Expand,
            0xffc5 | 0xff89 => Self::DecoderCopy,
            0xfc2d => Self::DecoderExpand,
            0xfef5 => Self::AddressWords,
            0xcffd => Self::AddressBytes,
            _ => return None,
        })
    }

    const fn uses_memory_source(self) -> bool {
        matches!(self, Self::Copy | Self::Expand)
    }

    const fn uses_decoder(self) -> bool {
        matches!(self, Self::DecoderCopy | Self::DecoderExpand)
    }

    const fn stores(self) -> usize {
        match self {
            Self::Fill | Self::Copy | Self::DecoderCopy => 1,
            Self::Expand | Self::DecoderExpand | Self::AddressWords => 2,
            Self::AddressBytes => 4,
        }
    }

    const fn clocks(self) -> u64 {
        match self {
            Self::Fill => 4,
            Self::Copy | Self::AddressWords => 8,
            Self::Expand | Self::DecoderCopy => 12,
            Self::DecoderExpand | Self::AddressBytes => 16,
        }
    }
}

pub(super) enum Start {
    Zero,
    Unsupported,
    Unarmed,
    Transfer(Transfer),
}

pub(super) struct Transfer {
    mode: Mode,
    target: DmaTarget,
    address: u32,
    count: u32,
}

impl Transfer {
    pub(super) fn commit(self, memory: &mut Memory, c: &mut Controls, cycle_end: u64) {
        let dma = &mut c.dma;
        let mut target = self.target;
        let mut address = self.address;
        let mut source = dma.addresses[0] as usize;
        let mut dac = c.decoder.transfer.dac;
        let mut count = self.count as usize;
        let stores = self.mode.stores();
        if self.mode.uses_memory_source() && target.block == Some(PROGRAM) {
            let period = target.capacity(); // Program source and destination have equal extents.
            if count >= 2 * period {
                repeat_program_period(
                    &mut memory.ram[PROGRAM],
                    source,
                    target.offset / 2,
                    stores,
                    count / period,
                );
                count %= period;
            }
        } else {
            // These inputs cannot see prior destination writes. Every store
            // earlier than the final destination lap is overwritten.
            let keep = count.min(target.capacity().div_ceil(stores));
            let skip = count - keep;
            count = keep;
            target.skip(skip.wrapping_mul(stores));
            address = address.wrapping_add(
                u32::try_from(skip)
                    .unwrap()
                    .wrapping_mul(2 * u32::try_from(stores).unwrap()),
            );
            source = source.wrapping_add(skip.wrapping_mul(2));
            dac = dac.wrapping_add(u16::try_from((skip & 0x7fff) * 2).unwrap());
        }
        let mut store = |m: &mut Memory, value| target.store(m, value);

        for _ in 0..count {
            match self.mode {
                Mode::Fill => store(memory, dma.fill[0]),
                Mode::Copy | Mode::Expand => {
                    let bytes = memory.ram[PROGRAM].bytes();
                    let index = source & (bytes.len() - 2);
                    let word = u16::from_be_bytes([bytes[index], bytes[index + 1]]);
                    source = source.wrapping_add(2);
                    if matches!(self.mode, Mode::Expand) {
                        store(memory, word.swap_bytes());
                    }
                    store(memory, word);
                }
                Mode::DecoderCopy | Mode::DecoderExpand => {
                    let [hi, lo] = c.decoder.word(&memory.ram[DECODER_RAM], dac);
                    dac = dac.wrapping_add(2);
                    if matches!(self.mode, Mode::DecoderExpand) {
                        store(memory, u16::from(hi));
                    }
                    store(memory, u16::from_be_bytes([hi, lo]));
                }
                Mode::AddressWords => {
                    let [high_hi, high_lo, low_hi, low_lo] = address.to_be_bytes();
                    store(memory, u16::from_be_bytes([high_hi, high_lo]));
                    store(memory, u16::from_be_bytes([low_hi, low_lo]));
                    address = address.wrapping_add(4);
                }
                Mode::AddressBytes => {
                    let [high_hi, high_lo, low_hi, low_lo] = address.to_be_bytes();
                    for word in [
                        [0, high_hi],
                        [high_hi, high_lo],
                        [high_lo, low_hi],
                        [low_hi, low_lo],
                    ] {
                        store(memory, u16::from_be_bytes(word));
                    }
                    address = address.wrapping_add(8);
                }
            }
        }
        if self.mode.uses_decoder() {
            c.decoder.end_transfer();
        }
        dma.busy = false;
        dma.fired = true;
        // A 32-bit count times at most 16 clocks times the 68000 period
        // fits in u64. An unrepresentable release is never reached.
        let charge = u64::from(self.count) * self.mode.clocks() * u64::from(Grid::M68000.get());
        dma.release = Some(later(cycle_end, charge));
    }
}

/// A full source lap repeats the same source/destination walk. Track the
/// original source word and byte-swap parity of every resulting word,
/// including reads of earlier writes, then apply powers of that mapping.
fn repeat_program_period(
    program: &mut MemBlock,
    source: usize,
    dest: usize,
    stores: usize,
    mut laps: usize,
) {
    let words = program.len() / 2;
    let mask = words - 1;
    // A lap maps one entry per physical word, with the low bit carrying
    // byte-swap parity. Two u32 maps and one byte image cap scratch
    // at 10 MiB on the 2 MiB program RAM, regardless of the count.
    let mut map: Vec<u32> = (0..u32::try_from(words).unwrap()).map(|i| i * 2).collect();
    for i in 0..words {
        let value = map[(source / 2 + i) & mask];
        let dest = dest + i * stores;
        if stores == 2 {
            map[dest & mask] = value ^ 1;
        }
        map[(dest + stores - 1) & mask] = value;
    }

    let mut buffer = vec![0; program.len()];
    let mut squared = vec![0; words];
    loop {
        if laps & 1 != 0 {
            for (dst, &entry) in buffer.chunks_exact_mut(2).zip(&map) {
                let offset = (entry & !1) as usize;
                let swap = (entry & 1) as usize;
                dst[0] = program.bytes()[offset + swap];
                dst[1] = program.bytes()[offset + (swap ^ 1)];
            }
            assert!(program.write(0, &buffer));
        }
        laps >>= 1;
        if laps == 0 {
            break;
        }
        for (next, &entry) in squared.iter_mut().zip(&map) {
            *next = map[entry as usize / 2] ^ (entry & 1);
        }
        core::mem::swap(&mut squared, &mut map);
    }
}

impl Start {
    pub(super) fn commit(self, memory: &mut Memory, c: &mut Controls, at: u64) -> Option<Event> {
        c.dma.busy = true;
        match self {
            Self::Zero => None,
            Self::Unsupported => {
                c.dma.busy = false;
                Some(c.dma.rejection(at))
            }
            Self::Unarmed => {
                c.dma.busy = false;
                None
            }
            Self::Transfer(transfer) => {
                transfer.commit(memory, c, at);
                Some(Event::HardwareHypothesis { id: HYPOTHESIS, at })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_state::{MemClass, MemId};

    #[test]
    fn composed_program_laps_match_forward_copy_and_expansion() {
        let start = [
            0x1234_u16, 0x2345, 0x3456, 0x4567, 0x5678, 0x6789, 0x789a, 0x89ab,
        ];
        let count = start.len();
        for stores in [1, 2] {
            for source in 0..count {
                for dest in 0..count {
                    for laps in [2, 3, 5, 17] {
                        let mut reference = start;
                        for i in 0..count * laps {
                            let word = reference[(source + i) % count];
                            if stores == 2 {
                                reference[(dest + i * stores) % count] = word.swap_bytes();
                            }
                            reference[(dest + i * stores + stores - 1) % count] = word;
                        }
                        let mut memory = MemBlock::new(
                            MemId {
                                path: *b"TEST",
                                key: 1,
                            },
                            MemClass::Volatile,
                            count * 2,
                        );
                        for (i, word) in start.into_iter().enumerate() {
                            assert!(memory.set16w(i, word));
                        }
                        repeat_program_period(&mut memory, source * 2, dest, stores, laps);
                        assert_eq!(
                            memory.bytes(),
                            reference.map(u16::to_be_bytes).as_flattened()
                        );
                    }
                }
            }
        }
    }
}
