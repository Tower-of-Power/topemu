// SPDX-License-Identifier: MPL-2.0
//! Emulator-only paged PCB, 32xcd/ram-carts.md §§2–3 (single-source F).

use alloc::collections::BTreeSet;
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, MemClass, MemId, PAGE};

const PAGE_LEN: usize = 0x20_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcbCapacity {
    Mib4,
    Mib8,
    Mib16,
}

impl PcbCapacity {
    #[must_use]
    pub const fn mib(self) -> u8 {
        match self {
            Self::Mib4 => 4,
            Self::Mib8 => 8,
            Self::Mib16 => 16,
        }
    }

    #[must_use]
    pub const fn len_bytes(self) -> usize {
        self.mib() as usize * 1024 * 1024
    }

    const fn page_mask(self) -> u8 {
        self.mib() / 2 - 1
    }
}

/// Mounted configuration of the non-bootable 16MB-PCB-CD32X board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcbConfig {
    pub capacity: PcbCapacity,
    pub slot: PcbSlot,
    pub write_protected: bool,
}

impl PcbConfig {
    pub(super) const fn valid_pages(self, pages: [u8; 2]) -> bool {
        if matches!(self.capacity, PcbCapacity::Mib4) {
            pages[0] == 0 && pages[1] == 1
        } else {
            pages[0] <= self.capacity.page_mask() && pages[1] <= self.capacity.page_mask()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcbSlot(u8);

impl PcbSlot {
    pub const FIRST: Self = Self(1);

    #[must_use]
    pub const fn new(number: u8) -> Option<Self> {
        if number >= 1 && number <= 9 {
            Some(Self(number))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn number(self) -> u8 {
        self.0
    }
}

pub(crate) struct PcbRamCart {
    pub(crate) sram: MemBlock,
    pub(crate) pages: [u8; 2],
    config: PcbConfig,
    // Host persistence notice. Snapshot loads do not raise it.
    pub(crate) written_pages: BTreeSet<usize>,
}

impl PcbRamCart {
    pub(crate) const RESET_PAGES: [u8; 2] = [0, 1];

    pub(crate) fn new(config: PcbConfig, bytes: &[u8]) -> Self {
        let len = config.capacity.len_bytes();
        let mut sram = MemBlock::new(
            MemId {
                path: *b"xpcb",
                key: 1,
            },
            MemClass::Durable,
            len,
        );
        let prefix = len.min(bytes.len());
        assert!(sram.write(0, &bytes[..prefix]));
        assert!(sram.fill(prefix, len - prefix, 0xff));
        Self {
            sram,
            pages: Self::RESET_PAGES,
            config,
            written_pages: BTreeSet::new(),
        }
    }

    const fn index(&self, offset: u32) -> usize {
        let window = (offset as usize / PAGE_LEN) & 1;
        self.pages[window] as usize * PAGE_LEN + (offset as usize & (PAGE_LEN - 1))
    }

    pub(crate) fn read(&self, offset: u32, size: Size) -> u32 {
        (0..size as u32).fold(0, |data, byte| {
            (data << 8) | u32::from(self.sram.bytes()[self.index(offset + byte)])
        })
    }

    // The adapter and /TIME decoder have already admitted the write.
    pub(crate) fn write(&mut self, req: &CycleReq, address: u32, offset: Option<u32>) {
        let [_, _, high, low] = req.data.to_be_bytes();
        if let Some(offset) = offset {
            if self.config.write_protected {
                return;
            }
            let index = self.index(offset);
            let bytes: &[u8] = match req.size {
                Size::Byte => core::slice::from_ref(&low),
                Size::Word => &[high, low],
                Size::Long => unreachable!("Main drives a 16-bit bus"),
            };
            if &self.sram.bytes()[index..index + bytes.len()] != bytes {
                assert!(self.sram.write(index, bytes));
                self.written_pages.insert(index / PAGE);
            }
        } else if self.config.capacity != PcbCapacity::Mib4 && req.strobes().0 && address & 4 == 0 {
            self.pages[((address >> 1) & 1) as usize] =
                (if req.size == Size::Byte { low } else { high })
                    & self.config.capacity.page_mask();
        }
    }
}

impl crate::System<super::S32xCd> {
    /// Live PCB battery bytes.
    #[must_use]
    pub fn x32cd_pcb_battery(&self) -> Option<&[u8]> {
        let cart = self.machine.sys.md.pcb_ram_cart()?;
        Some(cart.sram.bytes())
    }

    /// Live Mega `EverDrive` PRO battery bytes.
    #[must_use]
    pub fn x32cd_pro_battery(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .md
            .pro()
            .map(crate::x32::pro::Cart::battery)
    }

    /// Drain dirty pages in the mounted PRO battery span.
    pub fn take_x32cd_pro_writes(&mut self) -> BTreeSet<usize> {
        self.machine
            .sys
            .md
            .pro_mut()
            .map(crate::x32::pro::Cart::take_written)
            .unwrap_or_default()
    }

    /// Drain physical 4 KiB pages written by the guest since the last drain.
    /// Snapshot restoration itself is never reported as a battery write.
    pub fn take_x32cd_pcb_writes(&mut self) -> BTreeSet<usize> {
        self.machine
            .sys
            .md
            .pcb_ram_cart_mut()
            .map(|cart| core::mem::take(&mut cart.written_pages))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use top_bus::CycleKind;
    use top_state::Stateful;

    fn config(capacity: PcbCapacity, write_protected: bool) -> PcbConfig {
        PcbConfig {
            capacity,
            slot: PcbSlot::FIRST,
            write_protected,
        }
    }

    fn write(cart: &mut PcbRamCart, addr: u32, size: Size, data: u32, offset: Option<u32>) {
        cart.write(
            &CycleReq {
                addr,
                size,
                kind: CycleKind::Write,
                data,
                ..CycleReq::default()
            },
            addr,
            offset,
        );
    }

    // Single-source F, 32xcd/ram-carts.md §§2–3.
    #[test]
    fn pcb_mirrors_page_selects_and_keeps_write_protection_off_the_latches() {
        for (capacity, pages) in [
            (PcbCapacity::Mib4, [0, 1]),
            (PcbCapacity::Mib8, [3, 2]),
            (PcbCapacity::Mib16, [7, 6]),
        ] {
            let mut cart = PcbRamCart::new(config(capacity, true), &[0xc9]);
            assert_eq!(cart.read(0, Size::Word), 0xc9ff);
            assert_eq!(cart.pages, [0, 1]);
            for page in 0..=capacity.page_mask() {
                let base = usize::from(page) * PAGE_LEN;
                assert!(cart.sram.set16(base, u16::from(page)));
                assert!(
                    cart.sram
                        .set16(base + PAGE_LEN - 2, 0x7f00 | u16::from(page))
                );
            }
            write(&mut cart, 0xa1_30f0, Size::Byte, 7, None);
            write(&mut cart, 0xa1_30f2, Size::Word, 0x0601, None);
            for ignored in [0xa1_30f1, 0xa1_30f3, 0xa1_30f4, 0xa1_30f6] {
                write(&mut cart, ignored, Size::Byte, 0, None);
            }
            assert_eq!(cart.pages, pages);
            for (window, page) in [0, 0x20_0000].into_iter().zip(pages) {
                for (offset, marker) in [(0, 0), (0x1f_fffe, 0x7f00)] {
                    let addr = window + offset;
                    let original = marker | u32::from(page);
                    assert_eq!(cart.read(addr, Size::Word), original);
                    write(&mut cart, addr, Size::Word, 0xaabb, Some(addr));
                    write(&mut cart, addr + 1, Size::Byte, 0xcc, Some(addr + 1));
                    assert_eq!(cart.read(addr, Size::Word), original);
                }
            }
            assert!(cart.written_pages.is_empty());
            write(&mut cart, 0xa1_3000, Size::Byte, 2, None);
            write(&mut cart, 0xa1_3002, Size::Word, 0x0207, None);
            if capacity != PcbCapacity::Mib4 {
                assert_eq!(cart.pages, [2, 2]);
                assert_eq!(cart.read(0, Size::Word), cart.read(0x20_0000, Size::Word));
            }
        }
        let mut cart = PcbRamCart::new(config(PcbCapacity::Mib4, false), &[0xab, 0xcd]);
        write(&mut cart, 0, Size::Byte, 0x12, Some(0));
        assert_eq!(cart.read(0, Size::Word), 0x12cd);
        write(&mut cart, 1, Size::Byte, 0x34, Some(1));
        assert_eq!(cart.read(0, Size::Word), 0x1234);
    }

    #[test]
    fn pcb_restores_sram_and_pages_in_all_three_state_formats() {
        use crate::x32cd::{
            Boot, Machine, Profile, S32xCd,
            tests::{build, power},
        };

        let build_pcb = |pcb| {
            let mut params = power(Boot::Disc, Profile::Play);
            params.pcb = Some((pcb, Box::default()));
            build(params).unwrap()
        };
        let pcb = config(PcbCapacity::Mib8, false);
        let mut system = build_pcb(pcb);
        let mut other = build_pcb(pcb);
        let cart = system.machine.sys.md.pcb_ram_cart_mut().unwrap();
        cart.pages = [3, 2];
        assert!(cart.sram.set16(0x20_0200, 0x42c9)); // outside both mapped windows
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let mut scratch = system.state_scratch();
        let mut positional = alloc::vec![0; system.x32cd_positional_len()];
        system.encode_x32cd(&mut positional, &mut scratch).unwrap();
        let mut tools = system.x32cd_file_tools(0).unwrap();
        let mut file = alloc::vec![0; tools.size_bound()];
        let len = system.save_x32cd_file(&mut file, &mut tools).unwrap();

        let check = |system: &crate::System<S32xCd>| {
            let cart = system.machine.sys.md.pcb_ram_cart().unwrap();
            assert_eq!(cart.pages, [3, 2]);
            assert_eq!(&cart.sram.bytes()[0x20_0200..0x20_0202], &[0x42, 0xc9]);
            assert!(cart.written_pages.is_empty());
        };
        other.load_x32cd_file(&file[..len], &mut tools).unwrap();
        check(&other);
        other.decode_x32cd(&positional, &mut scratch).unwrap();
        check(&other);
        let cart = system.machine.sys.md.pcb_ram_cart_mut().unwrap();
        cart.pages = [0, 1];
        assert!(cart.sram.set16(0x20_0200, 0));
        system.load(&mut slot).unwrap();
        check(&system);

        let machine = &system.machine.sys;
        let mut scalars = <S32xCd as crate::Composition>::scalar_seed(machine);
        scalars.pcb_pages = Some([3, 4]);
        assert_eq!(
            Machine::validate(&scalars, machine.config()),
            Err(top_state::StateError::InvalidScalar)
        );
        for different in [
            PcbConfig {
                slot: PcbSlot::new(2).unwrap(),
                ..pcb
            },
            PcbConfig {
                write_protected: true,
                ..pcb
            },
            PcbConfig {
                capacity: PcbCapacity::Mib4,
                ..pcb
            },
        ] {
            let mut incompatible = build_pcb(different);
            let mut tools = incompatible.x32cd_file_tools(0).unwrap();
            assert!(
                incompatible
                    .load_x32cd_file(&file[..len], &mut tools)
                    .is_err()
            );
            assert_eq!(
                incompatible.machine.sys.md.pcb_ram_cart().unwrap().pages,
                [0, 1]
            );
        }
    }
}
