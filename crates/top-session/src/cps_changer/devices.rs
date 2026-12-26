// SPDX-License-Identifier: MPL-2.0
//! Two independent six-action pads. Numbered actions avoid assuming the
//! physical contact permutation while U-5602 is open.
use top_core::cps_changer::Pad;
use top_host_api::controls::{ControlKind, ControlSpec, DeviceControls, Hint};

const fn key(name: &'static str, label: &'static str, bit: u8, id: u8) -> ControlSpec {
    ControlSpec {
        key: name,
        label,
        kind: ControlKind::Action {
            bit,
            latching: false,
        },
        hint: Hint::Pad(id),
    }
}

pub static PAD: DeviceControls = DeviceControls {
    key: "cps-changer-pad",
    controls: &[
        key("right", "Right", 0, 7),
        key("left", "Left", 1, 6),
        key("down", "Down", 2, 5),
        key("up", "Up", 3, 4),
        key("b1", "Button 1", 4, 0),
        key("b2", "Button 2", 5, 8),
        key("b3", "Button 3", 6, 1),
        key("b4", "Button 4", 7, 9),
        key("b5", "Button 5", 8, 10),
        key("b6", "Button 6", 9, 11),
        key("start", "Start", 10, 3),
        key("select", "Select", 11, 2),
    ],
    motors: &[],
};
pub(super) fn pad(buttons: u16) -> Pad {
    let mut bits = 0;
    for c in PAD.controls {
        if let (Hint::Pad(id), ControlKind::Action { bit, .. }) = (c.hint, c.kind)
            && buttons & (1 << id) != 0
        {
            bits |= 1 << bit;
        }
    }
    decode(bits)
}
pub(super) fn decode(bits: u32) -> Pad {
    Pad {
        directions: bits.to_le_bytes()[0] & 15,
        actions: (bits >> 4).to_le_bytes()[0] & 63,
        start: bits & 1024 != 0,
        select: bits & 2048 != 0,
    }
}
pub(super) fn encode(pad: Pad) -> u32 {
    u32::from(pad.directions)
        | u32::from(pad.actions) << 4
        | u32::from(pad.start) << 10
        | u32::from(pad.select) << 11
}
