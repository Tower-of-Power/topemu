// SPDX-License-Identifier: MPL-2.0
//! The memories of the board as a debugger sees them, without any effect on
//! the devices.

use alloc::vec;
use top_psx_spu::Spu;
use top_state::MemBlock;

use crate::{
    Access as Reach, CommonBoard, Endpoint, Region, beam::dot_divider, decode as region,
    endpoint::Window, translate,
};

/// A memory of the board. The sizes are those of a console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Space {
    /// Main RAM, 2 MiB.
    Ram,
    /// The 1 KiB inside the processor package.
    Scratchpad,
    /// The firmware ROM, 512 KiB.
    Firmware,
    /// Memory of the graphics chip, 1 MiB, low byte first.
    Video,
    /// Memory of the sound chip, 512 KiB, low byte first.
    Sound,
}

/// The memory behind an address of the processor, and the offset in it. The
/// size that the program gave the RAM window plays no part.
#[must_use]
pub const fn storage(address: u32) -> Option<(Space, u32)> {
    let Reach::Bus { physical, .. } = translate(address) else {
        return None;
    };
    match region(physical) {
        Region::Ram(offset) => Some((Space::Ram, offset)),
        Region::Scratchpad(offset) => Some((Space::Scratchpad, offset)),
        Region::Firmware(offset) => Some((Space::Firmware, offset)),
        _ => None,
    }
}

impl<E: Endpoint> CommonBoard<E> {
    /// Read-only sound registers and decoder state.
    #[must_use]
    pub const fn spu(&self) -> &Spu {
        &self.spu
    }

    /// The contents of a memory.
    #[must_use]
    pub fn memory(&self, space: Space) -> &[u8] {
        match space {
            Space::Ram => self.ram(),
            Space::Scratchpad => self.scratchpad(),
            Space::Firmware => self.firmware(),
            Space::Video => self.video_memory.block().bytes(),
            Space::Sound => self.sound_memory.block().bytes(),
        }
    }

    /// The same, to change it. `None` for the program ROM.
    pub fn memory_mut(&mut self, space: Space) -> Option<&mut MemBlock> {
        match space {
            Space::Ram => Some(&mut self.ram),
            Space::Scratchpad => Some(&mut self.scratchpad),
            Space::Firmware => None,
            Space::Video => Some(self.video_memory.block_mut()),
            Space::Sound => Some(self.sound_memory.block_mut()),
        }
    }

    /// The picture that the display registers select at this moment, for a
    /// host that has no finished field yet. Each line comes with its number in
    /// the field. `odd` chooses the field of an interlaced picture of 480
    /// lines.
    pub fn still(&self, odd: bool, mut line: impl FnMut(u16, &[[u8; 3]])) {
        let display = self.gpu.display();
        if display.off {
            return;
        }
        let first = (display.vertical & 0x3ff) as u16;
        let last = (display.vertical >> 10 & 0x3ff) as u16;
        let (_, dots) = display.range(dot_divider(display.mode) as u32);
        let mut colours = vec![[0; 3]; dots as usize];
        for raster in first..last {
            let row = display.memory_line(&self.video_memory, raster - first, odd);
            display.colours(&self.video_memory, row, &mut colours, |colour| colour);
            line(raster, &colours);
        }
    }

    /// The byte at an address of the processor. `None` where a read would
    /// reach nothing, or a device that has no byte to show. RAM and the program
    /// ROM are where a console has them.
    #[must_use]
    pub fn peek(&self, address: u32) -> Option<u8> {
        if let Some((space, offset)) = storage(address) {
            return self.memory(space).get(offset as usize).copied();
        }
        let Reach::Bus { physical, .. } = translate(address) else {
            return None;
        };
        let (window, offset) = Window::of(region(physical))?;
        self.endpoint.peek(window, offset)
    }
}
