// SPDX-License-Identifier: MPL-2.0
//! Entertainment Computer System (ECS) on the cartridge bus, with hand
//! controllers or one of the two [keyboards](keyboard) in the sockets.
//!
//! # Register and memory map
//!
//! The ECS sees the console's bus cycles and passes them on to the cartridge.
//! Its three 4K-word ROMs respond independently (consensus \[1]\[2]\[3]).
//!
//! | Word addresses | Width | Device |
//! | --- | --- | --- |
//! | $00F0..$00FF | 8 | AY-3-8917 in console register order, ports A/B at $FE/$FF |
//! | $2000..$2FFF | 10 | First ROM on page 1 |
//! | $4000..$47FF | 8 | 2 KiB RAM |
//! | $7000..$7FFF | 10 | Second ROM on page 0 |
//! | $E000..$EFFF | 10 | Third ROM on page 1 |
//!
//! # Behaviour and quirks
//!
//! 1. **Paging.** Reset selects page zero in all three windows, so only
//!    $7000 answers at first (consensus \[2]\[3]). Writing $xA5p to $xFFF
//!    selects p for window x, even while the ROM is absent. All four page
//!    bits count (single-source \[2], U-4316). When the page does not match,
//!    the cartridge may answer. It sees the select write too (ADR-0050 §3).
//! 2. **Widths.** ROM drives a decle and RAM and PSG a byte, zero extended
//!    like the console devices (project bus convention \[1], U-4302). A write
//!    to RAM may also strobe a STIC alias. Soft reset preserves RAM.
//! 3. **Sound.** The second chip runs at half the master crystal with the
//!    same address order as the console chip (consensus \[1]\[3]). Use the
//!    AY-3-8914 digital model for both (U-4303). Their six channels share
//!    equal weight in the mono mix before adding speech (U-4316).
//! 4. **Ports.** In controller mode each port reads a separate active-low
//!    controller as input and its own latch as output (consensus \[1]\[3]).
//!    The host orders them left then right, as on the console. The
//!    physical sides and high lines remain unmeasured.
//!
//! # Known unknowns
//!
//! U-4302 covers undriven bits, U-4303 the AY variants, U-4309 the cold RAM
//! fill and PSG reset, and [U-4316](../../../docs/unknowns/U-4316-intv-ecs.md)
//! the ECS page decoder, socket order and relative gain.
//!
//! # References
//!
//! - \[1] `docs/research/intv/hardware.md:276-306,316-330,347-349,421-429`
//!   and `crates/top-intv/src/lib.rs`, notes 2 and 6.
//! - \[2] Joe Zbiciak, jzIntv (lutris mirror d373ec28),
//!   `cfg/cfg.c:999-1019,1036-1051,1159-1170` and
//!   `mem/mem.c:171-205,221-228`.
//! - \[3] MAME (72764c31), `src/devices/bus/intv/ecs.cpp:62-64,101-116,129-150,200-230`
//!   and `src/devices/bus/intv_ctrl/ecs_ctrl.cpp:116-156`.

use top_state::Pod;

use crate::{cartridge::page_select, controller::Contacts};

pub mod keyboard;
pub use keyboard::EcsInput;

/// Words in one paged ROM.
pub const PAGE_WORDS: usize = 0x1000;
/// Word addresses in image order.
pub const BASES: [u16; 3] = [0x2000, 0x7000, 0xe000];
/// Total number of words in the three firmware images.
pub const ROM_WORDS: usize = PAGE_WORDS * BASES.len();
/// Bytes of volatile memory.
pub const RAM_BYTES: usize = 0x800;
/// Base address of the second sound chip.
pub const PSG_BASE: u16 = 0x00f0;

/// Address within the device that answers this read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Psg(u16),
    Ram(usize),
    Rom(usize),
}

/// ECS latches and the contacts in its two shared sockets.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Ecs {
    #[id(1)]
    pub pages: [u8; 3],
    #[id(2)]
    pub controllers: [Contacts; 2],
    #[id(3)]
    pub input: EcsInput,
    /// One bit per physical key, in matrix order.
    #[id(4)]
    pub keys: u64,
}

impl Ecs {
    pub const COLD: Self = Self {
        pages: [0; 3],
        controllers: [Contacts::RELEASED; 2],
        input: EcsInput::Controllers,
        keys: 0,
    };

    /// Only the page latches see the reset line.
    pub fn reset(&mut self) {
        self.pages = Self::COLD.pages;
    }

    /// Whether this state can be reached through page writes and contacts.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.pages.iter().all(|&page| page < 16)
            && self.keys & !self.input.key_mask() == 0
            && match self.input {
                EcsInput::Controllers => self.controllers.iter().all(Contacts::is_valid),
                _ => self.controllers == Self::COLD.controllers,
            }
    }

    /// Changing plugs releases every contact on the old device.
    pub fn connect(&mut self, input: EcsInput) {
        if self.input != input {
            self.controllers = Self::COLD.controllers;
            self.keys = 0;
            self.input = input;
        }
    }

    /// Memory or port visible now, or no driver on this unit.
    #[must_use]
    pub fn region(&self, address: u16) -> Option<Region> {
        match address {
            PSG_BASE..=0x00ff => Some(Region::Psg(address - PSG_BASE)),
            0x4000..=0x47ff => Some(Region::Ram(usize::from(address - 0x4000))),
            _ => {
                let index = window(address)?;
                let page = [1, 0, 1][index];
                (self.pages[index] == page).then_some(Region::Rom(
                    index * PAGE_WORDS + usize::from(address & 0x0fff),
                ))
            }
        }
    }

    /// Observe a bus write independently of which device would answer a read.
    pub fn select(&mut self, address: u16, data: u16) {
        if let Some(page) = page_select(address, data)
            && let Some(index) = window(address)
        {
            self.pages[index] = page;
        }
    }
}

fn window(address: u16) -> Option<usize> {
    BASES.iter().position(|&base| base == address & 0xf000)
}
