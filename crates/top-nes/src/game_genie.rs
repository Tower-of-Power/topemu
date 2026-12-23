// SPDX-License-Identifier: MPL-2.0
//! Game Genie ROM read interception on the NES cartridge bus.

use top_cart::nes::board::CpuReadResult;

/// Intercept a cartridge CPU read on the NES Game Genie bus pass-through.
///
/// Active only on `/ROMSEL` (`$8000..=$FFFF`) when the cartridge drives the
/// data bus. FDS adapter RAM and open-bus reads pass straight through.
#[inline]
pub fn intercept_cpu_read(
    rom_start: u16,
    cheats: &top_cheats::Patches,
    addr: u16,
    read: CpuReadResult,
    open_bus: u8,
) -> u8 {
    let visible = read.resolve(open_bus);
    if cheats.rom_is_empty() || addr < rom_start || matches!(read, CpuReadResult::OpenBus) {
        return visible;
    }
    cheats.rom_byte(u32::from(addr), visible).unwrap_or(visible)
}
