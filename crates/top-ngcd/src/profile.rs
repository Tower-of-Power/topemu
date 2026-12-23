// SPDX-License-Identifier: MPL-2.0
//! Board and region profiles and storage sizes for the Neo Geo CD.

pub const SYSTEM_ROM_LEN: usize = 512 * 1024;
pub const ZOOM_ROM_LEN: usize = 128 * 1024;
pub const CARD_LEN: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Board {
    Front,
    EarlyTop,
    LateTop,
    Cdz,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Region {
    #[default]
    Japan,
    Usa,
    Europe,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub board: Board,
    pub region: Region,
}
