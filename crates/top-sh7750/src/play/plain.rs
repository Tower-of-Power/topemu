// SPDX-License-Identifier: MPL-2.0
//! Memory instructions that use plain memory only.
//!
//! # Model replaced and guards (`docs/process/FAST-PATHS.md`)
//!
//! Most loads and stores of a program go to RAM through an address that needs
//! no translation. Nothing on the chip or on the board can see such an access,
//! except a cached block that was made from the written word. This module runs
//! those instructions without the record of side effects, the copies of the
//! exception registers and the access clock that
//! `Sh7750::execute_memory_play_fast` needs for all the others.
//!
//! It is a **Proved** fast path. The instructions are those of
//! [`execute_memory`], with a bus that knows plain memory and nothing else. Any
//! other access ends the instruction with a miss, and then the caller runs it
//! from the start on the full path:
//!
//! - an address of P4, which has the registers, the arrays and the store queues;
//! - an address that the MMU translates, or that is RAM of the operand cache;
//! - an address that [`FastMemoryBus`] does not answer directly: a device, video
//!   memory, a write to ROM;
//! - an address error. The full path raises it.
//!
//! A miss leaves nothing behind. An instruction writes its registers after its
//! last access (quirk 1 of [`crate::mem`]), a write is the last access of every
//! instruction that has one, and a direct read has no side effect.
//!
//! [`FastMemoryConfig::plain_memory`](crate::play::FastMemoryConfig::plain_memory)
//! is the switch.
//!
//! # References
//!
//! - `crates/top-sh7750/src/mem.rs` (`execute_memory`)
//! - `crates/top-sh7750/src/chip.rs` (`InsideFast`)

use crate::bus::{Bus, CacheOp, Fault};
use crate::cache::Cache;
use crate::chip::Sh7750;
use crate::decode::Op;
use crate::exception::Exception;
use crate::mem::execute_memory;
use crate::peripherals::{EXTERNAL_MASK, is_store_queue};
use crate::play::fast_mem::FastMemoryBus;

/// What an instruction did in plain memory.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct PlainAccess {
    /// Reads, as [`FastMemoryStats::fast_reads`](crate::play::FastMemoryStats)
    /// counts them.
    pub reads: u64,
    /// The 29-bit address and the length of its write.
    pub stored: Option<(u32, u32)>,
}

/// Runs the memory instruction `word` at `pc` if all its accesses go to plain
/// memory. `None` leaves the chip and the memory as they were.
#[inline]
pub(super) fn execute_plain<E: FastMemoryBus + ?Sized>(
    chip: &mut Sh7750,
    external: &mut E,
    op: Op,
    word: u16,
    pc: u32,
) -> Option<PlainAccess> {
    let mut bus = PlainBus {
        external,
        cache: &chip.on_chip.cache,
        mapped: chip.on_chip.mmu.on(),
        done: PlainAccess::default(),
    };
    let result = execute_memory(&mut chip.cpu.regs, &mut bus, op, word, pc);
    let done = bus.done;
    if result == Ok(true) {
        return Some(done);
    }
    debug_assert_eq!(done.stored, None, "a write is the last access");
    None
}

struct PlainBus<'a, E: ?Sized> {
    external: &'a mut E,
    cache: &'a Cache,
    /// Whether the MMU translates P0 and P3.
    mapped: bool,
    done: PlainAccess,
}

/// The end of an instruction that is not for this path. Its exception is not
/// raised.
const fn miss(address: u32) -> Fault {
    Fault {
        exception: Exception::DataAddressErrorRead,
        address,
    }
}

impl<E: ?Sized> PlainBus<'_, E> {
    /// The 29-bit address behind `address`.
    #[inline]
    fn place(&self, address: u32) -> Result<u32, Fault> {
        let direct = match address >> 29 {
            4 | 5 => true,
            7 => false,
            _ => !self.mapped && self.cache.ram_offset(address).is_none(),
        };
        if direct {
            Ok(address & EXTERNAL_MASK)
        } else {
            Err(miss(address))
        }
    }

    #[inline]
    fn loaded<T>(&mut self, address: u32, value: Option<T>) -> Result<T, Fault> {
        self.done.reads += 1;
        value.ok_or(miss(address))
    }

    #[inline]
    fn stored(&mut self, phys: u32, len: u32, written: bool) -> Result<(), Fault> {
        if !written {
            return Err(miss(phys));
        }
        self.done.stored = Some((phys, len));
        Ok(())
    }
}

impl<E: FastMemoryBus + ?Sized> Bus for PlainBus<'_, E> {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        Err(miss(address))
    }

    #[inline]
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        let phys = self.place(address)?;
        let value = self.external.fast_read8(phys);
        self.loaded(address, value)
    }

    #[inline]
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        let phys = self.place(address)?;
        let value = self.external.fast_read16(phys);
        self.loaded(address, value)
    }

    #[inline]
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        let phys = self.place(address)?;
        let value = self.external.fast_read32(phys);
        self.loaded(address, value)
    }

    #[inline]
    fn read64(&mut self, address: u32) -> Result<u64, Fault> {
        let phys = self.place(address)?;
        let value = self.external.fast_read64(phys);
        self.loaded(address, value)
    }

    #[inline]
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        let phys = self.place(address)?;
        let written = self.external.fast_write8(phys, value);
        self.stored(phys, 1, written)
    }

    #[inline]
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        let phys = self.place(address)?;
        let written = self.external.fast_write16(phys, value);
        self.stored(phys, 2, written)
    }

    #[inline]
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        let phys = self.place(address)?;
        let written = self.external.fast_write32(phys, value);
        self.stored(phys, 4, written)
    }

    #[inline]
    fn write64(&mut self, address: u32, value: u64) -> Result<(), Fault> {
        let phys = self.place(address)?;
        let written = self.external.fast_write64(phys, value);
        self.stored(phys, 8, written)
    }

    /// Outside the store queues, `PREF` does nothing that the model shows.
    #[inline]
    fn prefetch(&mut self, address: u32) -> Result<(), Fault> {
        if is_store_queue(address) {
            return Err(miss(address));
        }
        Ok(())
    }

    fn cache_block(&mut self, _op: CacheOp, address: u32) -> Result<(), Fault> {
        Err(miss(address))
    }

    /// `LDTLB` is not an instruction of [`execute_memory`], so this never runs.
    fn load_tlb(&mut self) {}
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::execute_plain;
    use crate::chip::{BURST, External, Sh7750};
    use crate::decode::{decode, flag, lookup};
    use crate::peripherals::ccn::{CCR, CCR_OCE, CCR_ORA, MMUCR, MMUCR_AT};
    use crate::play::fast_mem::{FastBusBridge, FastMemoryConfig, FastRamMap};
    use crate::regs::{fpscr, sr};

    const RAM: u32 = 0x0C00_0000;
    const RAM_LEN: usize = 0x4000;
    const ROM_LEN: usize = 0x1000;
    const PC: u32 = 0x8C00_0100;

    /// A device that keeps every access to it.
    #[derive(Clone, Default, Eq, PartialEq)]
    struct Devices(Vec<(u32, u32)>);

    impl External for Devices {
        fn read8(&mut self, address: u32) -> u8 {
            self.0.push((address, 1));
            0x11
        }
        fn read16(&mut self, address: u32) -> u16 {
            self.0.push((address, 2));
            0x2222
        }
        fn read32(&mut self, address: u32) -> u32 {
            self.0.push((address, 4));
            0x3333_3333
        }
        fn read_burst(&mut self, address: u32) -> [u8; BURST] {
            self.0.push((address, 32));
            [0; BURST]
        }
        fn write8(&mut self, address: u32, _value: u8) {
            self.0.push((address, 0x101));
        }
        fn write16(&mut self, address: u32, _value: u16) {
            self.0.push((address, 0x102));
        }
        fn write32(&mut self, address: u32, _value: u32) {
            self.0.push((address, 0x104));
        }
        fn write_burst(&mut self, address: u32, _data: &[u8; BURST]) {
            self.0.push((address, 0x120));
        }
    }

    #[derive(Clone, Eq, PartialEq)]
    struct Memory {
        rom: Vec<u8>,
        ram: Vec<u8>,
        devices: Devices,
    }

    impl Memory {
        fn bridge(&mut self) -> FastBusBridge<'_, Devices> {
            let mut map = FastRamMap::new();
            map.map_rom_slice(0, ROM_LEN as u32, &self.rom, true)
                .unwrap();
            map.map_ram_slice(RAM, RAM + 2 * RAM_LEN as u32, &mut self.ram, true)
                .unwrap();
            FastBusBridge::new(map, &mut self.devices)
        }
    }

    /// Runs every memory instruction with the registers of `chip`, on this path
    /// and on the full one. Returns how many this path took.
    fn compare(chip: &Sh7750) -> u32 {
        let bytes = |len: usize| (0..len).map(|at| (at * 37 + at / 251) as u8).collect();
        let start = Memory {
            rom: bytes(ROM_LEN),
            ram: bytes(RAM_LEN),
            devices: Devices::default(),
        };
        let (mut short, mut full) = (start.clone(), start.clone());
        let mut taken = 0;
        for word in 0..=u16::MAX {
            let Some(entry) = lookup(word).filter(|entry| entry.flags & flag::MEMORY != 0) else {
                continue;
            };
            let op = entry.op;
            let mut got = *chip;
            let Some(done) = execute_plain(&mut got, &mut short.bridge(), op, word, PC) else {
                assert!(got == *chip, "{word:#06x} changed the chip");
                assert!(short == start, "{word:#06x} changed memory");
                continue;
            };
            taken += 1;
            let mut want = *chip;
            let (result, effects, counts) = want.execute_memory_play_fast(
                &mut full.bridge(),
                op,
                word,
                PC,
                FastMemoryConfig::new(),
                1,
            );
            assert_eq!(result, Ok(true), "{word:#06x}");
            assert!(got == want, "{word:#06x}: another chip");
            assert!(short == full, "{word:#06x}: other memory");
            assert!(full.devices.0.is_empty(), "{word:#06x}: a device");
            let writes = u64::from(done.stored.is_some());
            assert_eq!(effects.ext_writes, [done.stored, None], "{word:#06x}");
            assert_eq!(effects.ext_accesses[0], done.stored.map(|at| at.0));
            assert_eq!((effects.p4_access, effects.tlb), (None, None));
            assert_eq!(
                (counts.fast_reads, counts.fast_writes),
                (done.reads, writes)
            );
            assert_eq!(counts.slow_fallbacks + counts.sq_slow_bursts, 0);
            assert_eq!(counts.sq_fast_ram_bursts, 0);
            if let Some((phys, len)) = done.stored {
                let at = (phys - RAM) as usize % RAM_LEN;
                let range = at..at + len as usize;
                short.ram[range.clone()].copy_from_slice(&start.ram[range.clone()]);
                full.ram[range.clone()].copy_from_slice(&start.ram[range]);
            }
        }
        taken
    }

    /// A chip with the registers from R1 up at `base`, 64 bytes apart. R0 is an
    /// index, and as an address it is in ROM.
    fn chip(base: u32) -> Sh7750 {
        let mut chip = Sh7750::power_on(0, 0);
        let regs = &mut chip.cpu.regs;
        regs.pc = PC;
        for (n, r) in regs.r.iter_mut().enumerate() {
            *r = base + 0x40 * n as u32;
        }
        regs.r[0] = 0x80;
        regs.gbr = base;
        for (n, fr) in regs.fr.iter_mut().enumerate() {
            *fr = 0x3F80_0000 + n as u32;
        }
        chip
    }

    #[test]
    fn plain_memory_gives_the_result_of_the_full_path() {
        // RAM through P0, P1, P2 and P3, and its mirror.
        for base in [RAM, 0x8C00_2000, 0xAC00_2000, 0xCC00_2000, RAM + 0x6000] {
            for size in [0, fpscr::SZ] {
                let mut chip = chip(base);
                chip.cpu.regs.fpscr |= size;
                let taken = compare(&chip);
                assert!(taken > 10_000, "{base:#x}: only {taken}");
            }
        }
        // User mode may use P0 alone.
        let mut user = chip(RAM);
        user.cpu.regs.sr &= !sr::MD;
        assert!(compare(&user) > 10_000);
        user = chip(0x8C00_2000);
        user.cpu.regs.sr &= !sr::MD;
        let constants = compare(&user);
        assert!(constants < 10_000, "{constants}");
    }

    #[test]
    fn other_places_are_left_to_the_full_path() {
        // The 8,192 loads of a constant next to the code, and little else.
        const REST: u32 = 9_000;
        let all = compare(&chip(0x8C00_2000));

        // A device, a register of the chip and a store queue.
        for base in [0xA05F_6800, 0xFF00_0000, 0xE000_0000] {
            let taken = compare(&chip(base));
            assert!(taken < REST, "{base:#x}: {taken}");
        }
        // Words and longwords at an odd address are errors, and bytes are not.
        let odd = compare(&chip(0x8C00_2001));
        assert!(odd > REST && odd < all, "{odd} of {all}");
        // ROM can be read and not written.
        let rom = compare(&chip(0xA000_0000));
        assert!(rom > REST && rom < all, "{rom} of {all}");

        // The same addresses with the MMU on, or as RAM of the operand cache.
        let mut mapped = chip(RAM);
        assert_eq!(mapped.on_chip.mmu.write(MMUCR, MMUCR_AT), Ok(true));
        assert!(compare(&mapped) < REST);
        let mut inside = chip(0x7C00_0000);
        assert!(inside.on_chip.cache.write(CCR, CCR_OCE | CCR_ORA));
        assert!(compare(&inside) < REST);
    }

    #[test]
    fn a_miss_after_a_read_leaves_the_first_read_out() {
        // TAS.B @R1 in ROM reads, then may not write. MAC.L @R1+,@R2+ reads RAM
        // at R2, then a device. PREF @R1 would send a store queue.
        let mut memory = Memory {
            rom: vec![0x5A; ROM_LEN],
            ram: vec![0xA5; RAM_LEN],
            devices: Devices::default(),
        };
        for (word, first, second) in [
            (0x411B, 0xA000_0000, 0),
            (0x021F, 0xA05F_6800, 0x8C00_0000),
            (0x0183, 0xE000_0000, 0),
        ] {
            let mut chip = chip(0);
            chip.cpu.regs.r[1] = first;
            chip.cpu.regs.r[2] = second;
            let before = chip;
            let op = decode(word);
            assert_eq!(
                execute_plain(&mut chip, &mut memory.bridge(), op, word, PC),
                None
            );
            assert_eq!(chip, before);
            assert!(memory.devices.0.is_empty());
        }
    }
}
