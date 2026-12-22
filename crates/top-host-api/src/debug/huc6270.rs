// SPDX-License-Identifier: MPL-2.0
//! Passive viewer data shared by boards that attach a `HuC6270`.

use alloc::vec::Vec;

#[derive(Clone, Debug)]
pub struct DebugRgba {
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<[u8; 4]>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Huc6270Page {
    #[default]
    Tiles,
    Bat,
    Sprite,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Huc6270Request {
    pub page: Huc6270Page,
    pub tile_page: u8,
    pub palette: u8,
    pub sprite: u8,
}

#[derive(Clone, Debug)]
pub struct Huc6270View {
    pub request: Huc6270Request,
    pub line: u16,
    pub clock: u16,
    pub selected: u8,
    pub status: u16,
    pub data: u16,
    pub irq: bool,
    pub registers: Vec<u16>,
    pub tile_pages: u8,
    pub bat_size: [u16; 2],
    pub sprite_words: Option<[u16; 4]>,
    pub image: DebugRgba,
}
