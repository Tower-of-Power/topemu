// SPDX-License-Identifier: MPL-2.0
//! Passive views of the board's units and physical console SRAM edits for the
//! host session.

use super::{A7800, BusMaster, System};
use top_pokey::AudioOutput;
use top_ym2151::Ym2151;

impl System<A7800> {
    #[must_use]
    pub fn a7800_sram(&self) -> &[u8] {
        self.machine.sys.bus.ram.bytes()
    }

    /// Edit physical console SRAM by offset without dispatching a bus cycle.
    pub fn a7800_edit_sram(&mut self, offset: usize, value: u8) -> bool {
        self.machine.sys.bus.ram.set(offset, value)
    }

    /// Inspect the held TIA contribution before board mixing.
    #[must_use]
    pub const fn a7800_tia_audio_level(&self) -> u16 {
        self.machine.sys.mixer.tia_level
    }

    /// Passive per-chip inspection in POKEY 1, POKEY 2 order.
    #[must_use]
    pub fn a7800_pokey_debug(&self) -> [Option<top_pokey::DebugView>; 2] {
        self.machine.sys.bus.sound.debug_views()
    }

    /// Inspect the per-channel DAC codes and pin level in POKEY 1, POKEY 2 order.
    #[must_use]
    pub fn a7800_cartridge_pokey_audio(&self) -> [Option<AudioOutput>; 2] {
        self.machine.sys.bus.sound.audio()
    }

    /// Inspect one physical 8 KiB XM RAM page, independent of window decode.
    #[must_use]
    pub fn a7800_xm_ram_page(&self, page: u8) -> Option<&[u8]> {
        self.machine.sys.bus.xm.as_ref()?.ram_page(page)
    }

    /// Inspect both XM RAM page selectors in low-window, high-window order.
    #[must_use]
    pub fn a7800_xm_ram_pages(&self, master: BusMaster) -> Option<[u8; 2]> {
        Some(self.machine.sys.bus.xm.as_ref()?.ram_pages(master))
    }

    /// Inspect the installed XM's YM2151 without performing a bus access.
    #[must_use]
    pub fn a7800_xm_ym2151(&self) -> Option<&Ym2151> {
        self.machine.sys.bus.xm.as_ref().map(|xm| xm.ym2151())
    }

    /// Inspect the held YM2151 stereo frame, before the board sums its lanes.
    #[must_use]
    pub fn a7800_xm_ym2151_audio(&self) -> Option<[i16; 2]> {
        self.machine.sys.bus.xm.as_ref().map(|xm| xm.ym2151_audio())
    }

    /// Inspect the fitted XM POKEY and its fixed input clock in millihertz.
    #[must_use]
    pub fn a7800_xm_pokey_debug(&self) -> Option<(top_pokey::DebugView, u64)> {
        self.machine.sys.bus.xm.as_ref()?.pokey_debug()
    }

    /// Inspect the XM POKEY's channel and pin levels.
    #[must_use]
    pub fn a7800_xm_pokey_audio(&self) -> Option<AudioOutput> {
        self.machine.sys.bus.xm.as_ref().map(|xm| xm.pokey_audio())
    }
}

#[cfg(feature = "native-bench")]
impl System<A7800> {
    /// Authored BIOS and cartridge for the compatibility hand-off, WSYNC,
    /// qualified VSYNC falls and RIOT input reads.
    ///
    /// # Errors
    /// Refuses invalid fixture state setup.
    pub fn a7800_compatibility_fixture(
        instance: core::num::NonZeroU64,
    ) -> Result<Self, super::PowerOnError> {
        use top_cart::{A2600Scheme, a7800::Controller};

        let mut bios = [0xea; 4096];
        // Write the hand-off routine into RIOT RAM and execute it there, so
        // losing the BIOS overlay leaves the rest of the instruction stream.
        let mut offset = 0;
        for (address, code) in (0x80_u8..).zip([0xa9, 0xfd, 0x85, 8, 0x6c, 0xfc, 0xff]) {
            bios[offset..offset + 4].copy_from_slice(&[0xa9, code, 0x85, address]);
            offset += 4;
        }
        bios[offset..offset + 3].copy_from_slice(&[0x4c, 0x80, 0]);
        bios[4092..4094].copy_from_slice(&[0, 0xf0]);

        let mut cart = [0xea; 4096];
        let program = [
            0xa9, 0x34, 0x85, 9, // COLUBK.
            0xa9, 2, 0x85, 0, // Raise VSYNC.
            0xa2, 3, 0x85, 2, 0xca, 0xd0, 0xfb, // Three WSYNCs.
            0xa9, 0, 0x85, 0, // Qualified fall.
            0xad, 0x82, 2, 0x85, 0x8f, // Save SWCHB in RIOT RAM.
            0x4c, 4, 0xf1,
        ];
        cart[0x100..0x100 + program.len()].copy_from_slice(&program);
        cart[4092..4094].copy_from_slice(&[0, 0xf1]);

        let mut config = super::Config::default();
        config.cartridge.controllers = [Controller::Joystick, Controller::LightGun];
        Self::assemble(
            config,
            &cart,
            super::board::Bios::synthetic(&bios),
            instance,
            None,
            None,
            None,
            Some(A2600Scheme::Rom4K),
        )
    }

    /// A closed, project-authored fixture for the benchmark and session tests.
    /// Both the cartridge and boot program use project-authored data.
    ///
    /// # Errors
    /// Refuses invalid fixture state setup.
    pub fn a7800_dma_fixture(
        config: super::Config,
        instance: core::num::NonZeroU64,
    ) -> Result<Self, super::PowerOnError> {
        use top_cart::a7800::{Expansion, Mapper, Region, Window};

        let mut rom = alloc::vec![0; 0x20000];
        let last = rom.len() - 0x4000;
        // Repeat 16-line zones. Every row reads one 31-byte object from the
        // selected bank at $8000 and the list itself from the fixed bank.
        for zone in rom[last..last + 60].chunks_exact_mut(3) {
            zone.copy_from_slice(&[15, 0xc1, 0]);
        }
        rom[last + 0x100..last + 0x106].copy_from_slice(&[0, 1, 0x80, 8, 0, 0]);
        rom[0x4000..0x5000].fill(0x55);
        let mut bios =
            alloc::vec![0xea; if config.cartridge.region == Region::Pal { 0x4000 } else { 0x1000 }];
        let base = bios.len() - 0x1000;
        let mut program = alloc::vec![
            0xa9, 2, 0x85, 8, 0xa9, 7, 0x85,
            8, // Enable and lock MARIA, then select the cartridge.
            0xa9, 1, 0x8d, 0, 0x80, // Select cartridge bank 1.
            0xa9, 0xc0, 0x85, 0x2c, 0xa9, 0, 0x85, 0x30, // DLL at $C000.
            0xa9, 0x40, 0x85, 0x3c, 0xa9, 0x3f, 0x85, 0x21, // DMA and palette.
            0xa9, 4, 0x85, 0x15, 0xa9, 2, 0x85, 0x17, 0xa9, 8, 0x85, 0x19, 0x4c, 0x29,
            0xf0, // Idle loop over the next raster.
        ];
        let hsc = if config.cartridge.expansion == Expansion::None {
            None
        } else {
            program.truncate(0x29);
            // Write one score byte, then stay in the relocated idle loop.
            program.extend_from_slice(&[0xa9, 0x42, 0x8d, 0, 0x10, 0x4c, 0x2e, 0xf0]);
            Some(super::expansion::HighScore::with_sram(super::HscMedia {
                rom: Some(&[0xea; 4096]),
                sram: None,
            })?)
        };
        // Boot from the synthetic overlay, then drop its decode via the
        // second latch write. The same fixture code continues from the fixed
        // cart bank at its next CPU address.
        bios[base..base + program.len()].copy_from_slice(&program);
        rom[last + 0x3000..last + 0x3000 + program.len()].copy_from_slice(&program);
        let vector = bios.len() - 4;
        bios[vector..vector + 2].copy_from_slice(&0xf000_u16.to_le_bytes());
        rom[last + 0x3ffa..last + 0x4000].copy_from_slice(&[0x29, 0xf0, 0, 0xf0, 0x29, 0xf0]);

        let mut config = config;
        config.cartridge.mapper = Mapper::SuperGame;
        if !matches!(config.cartridge.window, Window::Ram(_)) {
            config.cartridge.window = Window::Unclaimed;
        }
        Self::assemble(
            config,
            &rom,
            super::board::Bios::synthetic(&bios),
            instance,
            None,
            hsc,
            None,
            None,
        )
    }
}
