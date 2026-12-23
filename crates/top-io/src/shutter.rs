// SPDX-License-Identifier: MPL-2.0
//! Liquid-crystal shutter glasses, such as the `SegaScope` and Famicom 3D System.
//! Each console owns the latch that selects the open eye.

use top_state::pod_enum;

/// Eye whose shutter is open.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum ShutterEye {
    #[default]
    Right,
    Left,
}

pod_enum!(ShutterEye: u8 { Right = 0, Left = 1 });
