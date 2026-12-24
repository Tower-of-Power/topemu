// SPDX-License-Identifier: MPL-2.0
//! The state the boot ROM leaves, for a start without one (plan decision D6).
//!
//! The boot ROM checks the cartridge, updates the console's EEPROM, shows its
//! animation, locks itself out and jumps to `FFFF:0000` \[1]. None of its code
//! is here: these are the values a program can see afterwards, and they give
//! what a cartridge needs to run, not a replacement for the firmware's menu
//! and animation.
//!
//! ## Behaviour
//!
//! 1. **Registers.** `AL` is port `0xA0`. `DS:SI` points behind the lock-out
//!    stub in the boot ROM and `ES:DI` behind its copy in RAM \[1].
//!    `single-source (WSdev)`; `DX` is `single-source (Mesen2)` \[3].
//! 2. **Footer.** Bits 2 and 3 of its byte 12 become the bus width and the
//!    wait state of port `0xA0`. The console's EEPROM is write-protected
//!    unless bit 7 of byte 9 is set \[2]. Bytes 6 to 8 are stored as the last
//!    cartridge, and again for a colour title on a colour console \[4].
//!    `single-source (WSdev)`.
//! 3. **Ports.** The colour consoles start with the slow save RAM and
//!    cartridge ports (`0x60` = `0x0A`), and the group
//!    of the buttons is selected in port `0xB5` \[1].
//!    `single-source (WSdev)`. The mono console starts with the shades and
//!    palettes of the animation, `single-source (Mesen2)` \[3].
//! 4. **Memory** is zero, and the palette RAM of a colour console `0xFF`
//!    \[1]. `single-source (WSdev)`. The stub at `0x0400` is not written,
//!    because no page gives its bytes.
//!
//! ## Known unknowns
//!
//! - U-4383: what the page leaves open: `DX`, the panel timing ports of the
//!   SwanCrystal, the stub, the line the program starts on, and the counters
//!   in the EEPROM.
//!
//! ## References
//!
//! 1. `WSdev` wiki, "Boot ROM", "Startup state",
//!    <https://ws.nesdev.org/wiki/Boot_ROM>
//! 2. `WSdev` wiki, "ROM header", <https://ws.nesdev.org/wiki/ROM_header>
//! 3. `ref: Mesen2@b9fa69dd:Core/WS/WsConsole.cpp:210-298`
//! 4. `WSdev` wiki, "Internal EEPROM",
//!    <https://ws.nesdev.org/wiki/Internal_EEPROM>

use top_v30mz::{Registers, Seg, regs::gpr};
use top_wswan::{
    cart::Footer,
    eeprom::{self, owner},
    map::port,
    model::Model,
    system::{SystemControl, SystemControl2},
    video::PALETTE_RAM,
};

use crate::Board;

/// Shade table and palettes of the mono console, by port.
const MONO_SHADES: [(usize, u8); 12] = [
    (0x1C, 0x20),
    (0x1D, 0x64),
    (0x1E, 0xA8),
    (0x1F, 0xFC),
    (0x21, 0x70),
    (0x23, 0x50),
    (0x25, 0x40),
    (0x27, 0x30),
    (0x29, 0x20),
    (0x2B, 0x10),
    (0x30, 0x30),
    (0x31, 0x75),
];

/// Applies the state to a board at power-on. An image without a footer
/// starts with the 16-bit bus and a protected EEPROM.
pub(crate) fn leave_board(board: &mut Board) {
    let footer = board.cartridge.footer();
    let colour = board.model.is_colour();

    let wide = footer.is_none_or(|footer| footer.rom_bus_16());
    let slow = footer.is_some_and(|footer| footer.rom_wait());
    let status = 0x81 | u8::from(colour) << 1;
    board.system = SystemControl(status | u8::from(wide) << 2 | u8::from(slow) << 3);

    board.ports[usize::from(port::LCD_CONTROL)] = 0x01;
    if colour {
        board.system2 = SystemControl2(0x0A);
    } else {
        for (index, value) in MONO_SHADES {
            board.ports[index] = value;
        }
    }
    board.key_select = 0x40;

    let protect = footer.is_none_or(|footer| !footer.leaves_eeprom_unprotected());
    leave_ram(board);
    board.eeprom.latches.port = eeprom::Port::after_boot(protect);
    if let Some(footer) = footer {
        let memory = &mut board.eeprom.memory;
        let stored = memory.update(0, memory.len(), |bytes| {
            remember_cartridge(board.model, footer, bytes);
        });
        debug_assert!(stored);
    }
}

/// The internal RAM, which was all zero.
pub(crate) fn leave_ram(board: &mut Board) {
    if board.model.is_colour() {
        let palettes = usize::from(PALETTE_RAM);
        let stored = board.ram.fill(palettes, board.ram.len() - palettes, 0xFF);
        debug_assert!(stored);
    }
}

fn remember_cartridge(model: Model, footer: Footer, memory: &mut [u8]) {
    let title = &footer.0[6..9];
    memory[owner::LAST_CARTRIDGE..][..3].copy_from_slice(title);
    if model.is_colour() && title[1] != 0 {
        memory[owner::LAST_COLOUR_CARTRIDGE..][..3].copy_from_slice(title);
    }
}

/// Processor registers at the first instruction of the cartridge.
pub(crate) fn leave_registers(board: &Board) -> Registers {
    let mut regs = Registers::RESET;
    regs.gpr[gpr::AX] = 0xFF00 | u16::from(board.system.0);
    regs.gpr[gpr::SP] = 0x2000;
    if board.model.is_colour() {
        regs.gpr[gpr::BX] = 0x0043;
        regs.gpr[gpr::DX] = 0x0001;
        regs.gpr[gpr::SI] = 0x0457;
        regs.gpr[gpr::DI] = 0x040B;
        regs.set_seg(Seg::Ds, 0xFE00);
        regs.flags = 0xF086;
    } else {
        regs.gpr[gpr::BX] = 0x0040;
        regs.gpr[gpr::DX] = 0x0005;
        regs.gpr[gpr::SI] = 0x023D;
        regs.gpr[gpr::DI] = 0x040D;
        regs.set_seg(Seg::Ds, 0xFF00);
        regs.flags = 0xF082;
    }
    regs
}
