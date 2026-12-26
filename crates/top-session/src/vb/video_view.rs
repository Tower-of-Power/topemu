// SPDX-License-Identifier: MPL-2.0
//! The video chip for the debugger's panel, from its memory and registers.

use alloc::boxed::Box;

use top_core::vb::debug::vip::{
    FRAME_BUFFER_BYTES, LEFT_FRAME_BUFFER, OBJECTS, REGISTERS, RIGHT_FRAME_BUFFER, Vip, WORLDS,
    World, WorldMode,
};
use top_host_api::{
    DebugError, VbHardwareView, VbObjectView, VbProbeExt, VbSoundView, VbVideoView, VbWorldMode,
    VbWorldView,
};

use super::{VbSession, hardware_view};

/// The registers a read gives a value for, as offsets from the first one.
const READABLE: [(&str, u32); 24] = [
    ("INTPND", 0x00),
    ("INTENB", 0x02),
    ("DPSTTS", 0x20),
    ("BRTA", 0x24),
    ("BRTB", 0x26),
    ("BRTC", 0x28),
    ("REST", 0x2a),
    ("FRMCYC", 0x2e),
    ("CTA", 0x30),
    ("XPSTTS", 0x40),
    ("VER", 0x44),
    ("SPT0", 0x48),
    ("SPT1", 0x4a),
    ("SPT2", 0x4c),
    ("SPT3", 0x4e),
    ("GPLT0", 0x60),
    ("GPLT1", 0x62),
    ("GPLT2", 0x64),
    ("GPLT3", 0x66),
    ("JPLT0", 0x68),
    ("JPLT1", 0x6a),
    ("JPLT2", 0x6c),
    ("JPLT3", 0x6e),
    ("BKCOL", 0x70),
];

const EYES: [bool; 2] = [false, true];

fn world(world: &World) -> VbWorldView {
    let mode = match world.mode() {
        WorldMode::Normal => VbWorldMode::Normal,
        WorldMode::HBias => VbWorldMode::HBias,
        WorldMode::Affine => VbWorldMode::Affine,
        WorldMode::Object => VbWorldMode::Objects,
    };
    let rows = matches!(mode, VbWorldMode::HBias | VbWorldMode::Affine);
    VbWorldView {
        eyes: [world.left(), world.right()],
        end: world.end(),
        mode,
        x: EYES.map(|right| world.display_x(right)),
        y: world.display_y(),
        width: world.width(),
        height: world.height(),
        source_x: EYES.map(|right| world.source_x(right)),
        source_y: world.source_y(),
        map: world.map_base(),
        maps: world.map_scale().map(|scale| 1 << scale),
        parameters: rows.then_some(world.0[World::PARAM_BASE]),
        overplane: world.overplane().then_some(world.0[World::OVERPLANE]),
        group: None,
    }
}

/// The worlds, with the group each drawn object world takes: the first one
/// draws group 3, and each next one the group below, from 0 back to 3.
fn worlds(chip: &Vip) -> [VbWorldView; 32] {
    let mut worlds = [VbWorldView::default(); WORLDS];
    for (number, view) in (0..).zip(&mut worlds) {
        *view = world(&chip.world(number));
    }
    let mut group = 3;
    let drawn = worlds.iter_mut().rev().take_while(|world| !world.end);
    for world in drawn.filter(|world| world.on() && world.mode == VbWorldMode::Objects) {
        world.group = Some(group);
        group = (group + 3) & 3;
    }
    worlds
}

fn objects(chip: &Vip) -> Box<[VbObjectView]> {
    (0..)
        .take(OBJECTS)
        .filter_map(|number| {
            let object = chip.object(number);
            let cell = object.cell();
            (object.left() || object.right()).then(|| VbObjectView {
                number,
                eyes: [object.left(), object.right()],
                x: EYES.map(|right| object.display_x(right)),
                y: object.display_y(),
                palette: cell.palette(),
                flips: [cell.flip_horizontal(), cell.flip_vertical()],
                character: cell.character(),
            })
        })
        .collect()
}

fn view(chip: &Vip) -> VbVideoView {
    let state = chip.state();
    let last = |group: usize| {
        let below = group.checked_sub(1);
        below.map_or(0, |below| (state.spt[below] + 1) & 0x3ff)
    };
    let buffer = |start: u32| -> Box<[u8]> {
        let bytes = chip.memory().bytes().iter();
        let start = start as usize;
        bytes
            .skip(start)
            .take(FRAME_BUFFER_BYTES as usize)
            .copied()
            .collect()
    };
    VbVideoView {
        worlds: worlds(chip),
        objects: objects(chip),
        groups: [0, 1, 2, 3].map(|group| [state.spt[group], last(group)]),
        registers: READABLE
            .map(|(name, offset)| (name, chip.read(REGISTERS + offset)))
            .into(),
        background_palettes: state.gplt,
        object_palettes: state.jplt,
        backdrop: state.bkcol,
        shown: state.shown,
        frame_buffers: [LEFT_FRAME_BUFFER, RIGHT_FRAME_BUFFER].map(|eye| eye.map(buffer)),
    }
}

impl VbProbeExt for VbSession {
    fn vb_video(&self) -> Result<VbVideoView, DebugError> {
        Ok(view(&self.machine().parts().vip))
    }

    fn vb_sound(&self) -> Result<VbSoundView, DebugError> {
        Ok(hardware_view::sound(&self.machine().parts().vsu))
    }

    fn vb_hardware(&self) -> Result<VbHardwareView, DebugError> {
        Ok(hardware_view::hardware(self.machine()))
    }

    fn set_vb_low_battery(&mut self, low: bool) -> Result<(), DebugError> {
        hardware_view::set_low_battery(self, low)
    }
}

#[cfg(test)]
mod tests {
    use top_core::vb::debug::vip::{Register, decode_register};
    use top_state::MemId;

    use super::*;

    /// Halfwords to consecutive addresses of the chip.
    fn fill(chip: &mut Vip, start: u32, values: &[u16]) {
        for (offset, &value) in (start..).step_by(2).zip(values) {
            chip.write(offset, value);
        }
    }

    #[test]
    fn the_view_unpacks_memory_and_registers() {
        let mut chip = Vip::new(MemId {
            path: [0; 4],
            key: 1,
        });
        // World 31: H-bias, both eyes, 2 by 4 maps from map 5, overplane.
        let mut attributes = [
            0xd685, 10, 0xfffe, 0xfff8, 100, 3, 7, 99, 49, 0x1234, 0x0567,
        ];
        fill(&mut chip, 0x3_dbe0, &attributes);
        // Objects for the left eye, for no eye, and for the right eye.
        attributes[0] = 0xb000;
        fill(&mut chip, 0x3_dbc0, &attributes);
        attributes[0] = 0x3000;
        fill(&mut chip, 0x3_dba0, &attributes);
        attributes[0] = 0x7000;
        fill(&mut chip, 0x3_db80, &attributes);
        // World 27 ends the list.
        attributes[0] = 0xf040;
        fill(&mut chip, 0x3_db60, &attributes);
        fill(&mut chip, 0x3_e018, &[20, 0x4001, 0x00f8, 0xb7ff]);
        // SPT0 to SPT3, GPLT1, JPLT3, BKCOL.
        fill(&mut chip, 0x5_f848, &[9, 1023, 30, 40]);
        fill(&mut chip, 0x5_f862, &[0xe4]);
        fill(&mut chip, 0x5_f86e, &[0x6c]);
        fill(&mut chip, 0x5_f870, &[2]);
        // Right frame buffer 1, column 2, rows 8 to 15.
        fill(&mut chip, 0x1_8082, &[0x4001]);
        let view = view(&chip);

        assert_eq!(
            view.worlds[31],
            VbWorldView {
                eyes: [true, true],
                end: false,
                mode: VbWorldMode::HBias,
                x: [12, 8],
                y: -8,
                width: 100,
                height: 50,
                source_x: [97, 103],
                source_y: 7,
                map: 5,
                maps: [2, 4],
                parameters: Some(0x1234),
                overplane: Some(0x0567),
                group: None,
            }
        );
        let groups = [30, 29, 28, 27].map(|number| view.worlds[number].group);
        assert_eq!(groups, [Some(3), None, Some(2), None]);
        assert!(view.worlds[27].end && !view.worlds[27].on());
        assert_eq!(view.worlds[30].parameters, None);
        assert_eq!(
            *view.objects,
            [VbObjectView {
                number: 3,
                eyes: [false, true],
                x: [19, 21],
                y: -8,
                palette: 2,
                flips: [true, true],
                character: 0x7ff,
            }]
        );
        assert_eq!(view.groups, [[9, 0], [1023, 10], [30, 0], [40, 31]]);
        assert_eq!(view.background_palettes, [0, 0xe4, 0, 0]);
        assert_eq!(view.object_palettes, [0, 0, 0, 0x6c]);
        assert_eq!([view.backdrop, view.shown], [2, 0]);
        let register = |name| view.registers.iter().find(|entry| entry.0 == name);
        assert_eq!(register("SPT3"), Some(&("SPT3", 40)));
        assert_eq!(register("GPLT1"), Some(&("GPLT1", 0xe4)));
        assert_eq!(register("BKCOL"), Some(&("BKCOL", 2)));
        let rows = [8, 9, 14, 15].map(|y| view.level(true, 1, 2, y));
        assert_eq!(rows, [1, 0, 0, 1]);
        assert_eq!(view.level(false, 1, 2, 8), 0);
        assert_eq!(view.level(true, 1, 384, 0), 0);
    }

    #[test]
    fn every_register_of_the_view_can_be_read() {
        for (name, offset) in READABLE {
            let register = decode_register(offset);
            assert!(register.is_some(), "{name}");
            assert!(!matches!(
                register,
                Some(Register::Intclr | Register::Dpctrl | Register::Xpctrl)
            ));
        }
    }
}
