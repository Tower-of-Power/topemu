// SPDX-License-Identifier: MPL-2.0
//! Read-only hardware and processor types re-exported for the session debugger.

pub use top_v30mz::{Registers as CpuRegisters, Seg, disasm, regs};
pub use top_wswan::{
    cart, dma, eeprom, flash, irq, karnak, keys, map, model, rtc, serial, sound, system, timer,
    timing, video,
};

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec};

    use crate::{Cartridge, Machine, Mapper, Model, SaveType};
    use top_v30mz::Bus;
    use top_wswan::map::port;

    fn sample_machine(model: Model, mapper: Mapper, save: SaveType) -> Machine {
        let mut rom = vec![0u8; 0x1_0000];
        rom[0] = 0x90; // NOP
        rom[1] = 0xF4; // HLT
        rom[0xFFF0..0xFFF5].copy_from_slice(&[0xEA, 0x00, 0x00, 0x00, 0xF0]);
        let cartridge = Cartridge::new(Box::from(rom), mapper, save);
        Machine::new(model, cartridge, None)
    }

    #[test]
    fn peek_port_and_peek_memory_leave_scalars_and_latches_untouched() {
        let mut machine = sample_machine(
            Model::Sphinx,
            Mapper::Bandai2003,
            SaveType::Ram { bytes: 0x8000 },
        );
        machine
            .board
            .port_out(u16::from(port::SERIAL_CONTROL), 0x80, 0);
        machine.board.serial.receive(0x5C);
        machine
            .board
            .port_out(u16::from(port::CART_RTC_COMMAND), 0x15, 0);
        machine
            .board
            .port_out(u16::from(port::SYSTEM_CONTROL_2), 0x80, 0);
        machine.board.write(0x0000, 0x42, 0);
        machine.board.write(0x1_0000, 0x7E, 0);

        let before = machine.scalars();
        let before_ram: Box<[u8]> = Box::from(machine.board.ram.bytes());
        let before_save: Box<[u8]> = Box::from(machine.board.cartridge.save.bytes());

        // Read all 256 ports and representative physical addresses side-effect-free.
        let mut ports = [0u8; 256];
        for port_index in 0..=u8::MAX {
            ports[usize::from(port_index)] = machine.board.peek_port(u16::from(port_index));
        }
        assert_eq!(ports[usize::from(port::SERIAL_DATA)], 0x5C);
        assert_ne!(ports[usize::from(port::SERIAL_CONTROL)] & 0x01, 0);
        assert_eq!(ports[usize::from(port::CART_RTC_COMMAND)], 0x15);
        assert_eq!(machine.board.peek_memory(0x0000), 0x42);
        assert_eq!(machine.board.peek_memory(0x1_0000), 0x7E);
        assert_eq!(machine.board.peek_memory(0xF_0000), 0x90);
        // Unmapped port reads 0x00 in colour mode.
        assert_eq!(ports[0x54], 0x00);

        assert_eq!(machine.scalars(), before);
        assert_eq!(machine.board.ram.bytes(), &*before_ram);
        assert_eq!(machine.board.cartridge.save.bytes(), &*before_save);
    }

    #[test]
    fn peek_port_open_bus_differs_between_mono_and_colour_mode() {
        let mono = sample_machine(Model::Aswan, Mapper::Bandai2001, SaveType::None);
        assert_eq!(mono.board.peek_port(0x54), 0x90);
        assert_eq!(mono.board.peek_port(0xCA), 0x90);

        let mut colour = sample_machine(Model::Sphinx, Mapper::Bandai2001, SaveType::None);
        assert_eq!(colour.board.peek_port(0x54), 0x90);
        colour
            .board
            .port_out(u16::from(port::SYSTEM_CONTROL_2), 0x80, 0);
        assert_eq!(colour.board.peek_port(0x54), 0x00);
        assert_eq!(colour.board.peek_port(0xCA), 0x00);
    }

    #[test]
    fn peek_port_matches_port_in_on_quiescent_board() {
        for colour_mode in [false, true] {
            let mut machine = sample_machine(
                Model::Sphinx,
                Mapper::Bandai2003,
                SaveType::Ram { bytes: 0x8000 },
            );
            if colour_mode {
                machine
                    .board
                    .port_out(u16::from(port::SYSTEM_CONTROL_2), 0x80, 0);
            }
            for port_index in 0..=u8::MAX {
                let port_number = u16::from(port_index);
                let peeked = machine.board.peek_port(port_number);
                let read = machine.board.port_in(port_number, 0);
                assert_eq!(
                    peeked, read,
                    "port 0x{port_index:02X} diverged (colour={colour_mode})"
                );
            }
        }
    }

    #[test]
    fn peek_leaves_flash_and_pending_sound_catchup_untouched() {
        let mut rom = vec![0xFFu8; top_wswan::flash::BYTES];
        rom[0] = 0x5A;
        let mut cartridge = Cartridge::new(Box::from(rom), Mapper::Bandai2003, SaveType::None);
        assert!(cartridge.fit_flash(top_wswan::flash::DEVELOPMENT_PROTECTION));
        let mut machine = Machine::new(Model::Sphinx, cartridge, None);
        // Enable ROM/flash in save window and start a flash byte program.
        machine
            .board
            .port_out(u16::from(port::CART_FLASH_ENABLE), 1, 0);
        machine.board.port_out(u16::from(port::CART_BANK_RAM), 0, 0);
        machine.board.write(0x1_0AAA, 0xAA, 0);
        machine.board.write(0x1_0555, 0x55, 0);
        machine.board.write(0x1_0AAA, 0xA0, 0);
        machine.board.write(0x1_0000, 0x12, 0);
        // Advance 10 clocks so sound catch-up is pending without completing program.
        machine.board.advance(10);

        let before = machine.scalars();
        assert_eq!(machine.board.peek_memory(0x1_0000), 0x5A);
        let _ = machine.board.peek_port(u16::from(port::SOUND_NOISE_VALUE));
        let _ = machine.board.peek_port(u16::from(port::SOUND_OUTPUT_SUM));
        assert_eq!(machine.scalars(), before);
    }
}
