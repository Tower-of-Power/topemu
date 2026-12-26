// SPDX-License-Identifier: MPL-2.0
//! The video chip for the debugger's panel, from its register file.

use top_core::odyssey2::video::{Registers, colour, control, sound, sprite};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, DebugError, Odyssey2BankView, Odyssey2CharacterView,
    Odyssey2ProbeExt, Odyssey2ProcessorView, Odyssey2SoundView, Odyssey2SpriteView,
    Odyssey2VideoLogView, Odyssey2VideoSwitches, Odyssey2VideoView, Odyssey2VoiceView, Rule,
    RuleAction, RuleSelector,
};

use super::{
    Odyssey2Session,
    debug::{CARTRIDGE, CPU},
    processor_view,
};
use crate::video::ODYSSEY2_RGBI;

const BRIGHT: u8 = 8;
/// Address of the status register.
const STATUS: u8 = 0xa1;

/// The colour of an index with red, green, blue and bright in bits 0 to 3.
fn rgb(index: u8) -> [u8; 3] {
    let [_, red, green, blue] = ODYSSEY2_RGBI.tables[0].rgb[usize::from(index & 15)].to_be_bytes();
    [red, green, blue]
}

/// The colour register has blue in the low bit and red in the high one.
const fn index(low_blue: u8) -> u8 {
    (low_blue & 1) << 2 | low_blue & 2 | (low_blue >> 2) & 1
}

/// The character in the four registers at `entry`, at the position in the two
/// at `place`.
fn character(file: &[u8; 256], entry: usize, place: usize) -> Odyssey2CharacterView {
    let attributes = file[entry + 3];
    let colour = (attributes & sprite::CHARACTER_COLOUR_MASK) >> sprite::CHARACTER_COLOUR_SHIFT;
    Odyssey2CharacterView {
        y: file[place],
        x: file[place + 1],
        pointer: u16::from_le_bytes([file[entry + 2], attributes & sprite::CHARACTER_POINTER_HIGH]),
        rgb: rgb(BRIGHT | colour),
    }
}

/// `status` is what a read of the status register would give now.
fn view(registers: &Registers, status: u8) -> Odyssey2VideoView {
    let file = &registers.file;
    let on = |bit| registers.control & bit != 0;
    let sounds = |bit| registers.sound_control & bit != 0;
    let bright = if registers.colour & colour::GRID_BRIGHT != 0 {
        BRIGHT
    } else {
        0
    };
    Odyssey2VideoView {
        sprites: core::array::from_fn(|number| {
            let entry = 4 * number;
            let attributes = file[entry + 2];
            Odyssey2SpriteView {
                y: file[entry],
                x: file[entry + 1],
                rgb: rgb(BRIGHT | (attributes & sprite::COLOUR_MASK) >> sprite::COLOUR_SHIFT),
                double_size: attributes & sprite::DOUBLE != 0,
                shifted: attributes & sprite::HALF_SHIFT != 0,
                even_shifted: attributes & sprite::EVEN_SHIFT != 0,
                shape: core::array::from_fn(|row| file[0x80 + 8 * number + row]),
            }
        }),
        characters: core::array::from_fn(|number| {
            let entry = 0x10 + 4 * number;
            character(file, entry, entry)
        }),
        quads: core::array::from_fn(|quad| {
            let place = 0x40 + 16 * quad;
            core::array::from_fn(|number| character(file, place + 4 * number, place))
        }),
        horizontal: core::array::from_fn(|column| {
            u16::from_le_bytes([file[0xc0 + column], file[0xd0 + column] & 1])
        }),
        vertical: core::array::from_fn(|line| file[0xe0 + line]),
        switches: Odyssey2VideoSwitches {
            objects: on(control::FOREGROUND),
            grid: on(control::GRID),
            grid_dots: on(control::DOT_GRID),
            grid_fill: on(control::GRID_FILL),
        },
        background: rgb(index(
            (registers.colour & colour::BACKGROUND_MASK) >> colour::BACKGROUND_SHIFT,
        )),
        grid: rgb(bright | index(registers.colour & colour::GRID_MASK)),
        control: registers.control,
        status,
        collision_mask: registers.collision_mask,
        collisions: registers.collision,
        interrupt: registers.interrupt,
        sound: Odyssey2SoundView {
            enabled: sounds(sound::ENABLE),
            noise: sounds(sound::NOISE),
            fast: sounds(sound::FAST),
            volume: registers.sound_control & sound::VOLUME_MASK,
            shift: registers.sound_shift,
        },
    }
}

impl Odyssey2ProbeExt for Odyssey2Session {
    fn odyssey2_video(&self) -> Result<Odyssey2VideoView, DebugError> {
        let chip = self.system.machine().video();
        Ok(view(chip.registers(), chip.peek(STATUS)))
    }

    fn odyssey2_video_log(&self) -> Option<Odyssey2VideoLogView> {
        let log = self.debugger.log()?;
        Some(log.view(self.system.machine(), self.system.cut()))
    }

    fn set_odyssey2_video_log(&mut self, on: bool) -> Result<(), DebugError> {
        self.debugger.set_log(on, &self.system);
        Ok(())
    }

    fn odyssey2_processor(&self) -> Result<Odyssey2ProcessorView, DebugError> {
        let machine = self.system.machine();
        let registers = machine.cpu().registers();
        Ok(Odyssey2ProcessorView {
            external_request: machine.video().registers().interrupt,
            port2_pins: machine.port2_pins(),
            voice: machine.voice_board().map(|board| Odyssey2VoiceView {
                reset: board.held(),
                t0: machine.t0(),
                address: board.position().address,
                bit: board.position().bit,
            }),
            cartridge: machine.cartridge().map(|(board, image)| Odyssey2BankView {
                bank: machine.cartridge_bank(),
                banks: (image.len() / board.bank_len()).to_le_bytes()[0],
                next: machine
                    .cartridge_offset(registers.pc)
                    .and_then(|offset| u32::try_from(offset).ok()),
            }),
            ..processor_view::view(registers)
        })
    }

    fn odyssey2_bank_rule(&self) -> Result<Rule, DebugError> {
        let machine = self.system.machine();
        let offset = machine
            .cartridge_offset(machine.cpu().registers().pc)
            .and_then(|offset| u64::try_from(offset).ok())
            .ok_or(DebugError::Unavailable)?;
        Ok(Rule {
            source: CPU,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(CARTRIDGE),
                addresses: offset..=offset,
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::odyssey2::video::Model;

    #[test]
    fn the_view_unpacks_the_register_file() {
        let mut registers = Registers::power_on(Model::I8244);
        registers.file[4..7].copy_from_slice(&[0x20, 0x30, 0x0d]); // red, double, shifted
        registers.file[0x88] = 0x81;
        registers.file[0x1c..0x20].copy_from_slice(&[0x40, 0x50, 0x12, 0x05]); // green, high
        registers.file[0x50..0x52].copy_from_slice(&[0x60, 0x70]);
        registers.file[0x5e..0x60].copy_from_slice(&[0x34, 0x08]); // blue
        registers.file[0xc2] = 0x80;
        registers.file[0xd2] = 0x01;
        registers.file[0xe9] = 0x42;
        registers.control = control::GRID | control::GRID_FILL;
        registers.colour = 0x04 | 0x08; // red grid, blue background
        registers.sound_control = sound::ENABLE | sound::FAST | 5;
        let view = view(&registers, 0x0a);

        let sprite = view.sprites[1];
        assert_eq!([sprite.y, sprite.x, sprite.shape[0]], [0x20, 0x30, 0x81]);
        assert_eq!(sprite.rgb, rgb(9));
        assert!(sprite.double_size && sprite.shifted && !sprite.even_shifted);
        let character = view.characters[3];
        assert_eq!([character.y, character.x], [0x40, 0x50]);
        assert_eq!((character.pointer, character.rgb), (0x112, rgb(10)));
        let last = view.quads[1][3];
        assert_eq!([last.y, last.x], [0x60, 0x70]);
        assert_eq!((last.pointer, last.rgb), (0x034, rgb(12)));
        assert_eq!([view.horizontal[2], view.vertical[9].into()], [0x180, 0x42]);
        assert!(view.switches.grid && view.switches.grid_fill && !view.switches.objects);
        assert_eq!([view.grid, view.background], [rgb(1), rgb(4)]);
        assert!(view.sound.enabled && view.sound.fast && !view.sound.noise);
        assert_eq!([view.sound.volume, view.status], [5, 0x0a]);
    }
}
