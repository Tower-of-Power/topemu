// SPDX-License-Identifier: MPL-2.0
//! Mode 5 inspection decode, from crates/top-vdp/src/lib.rs (not the raster pipeline).
use top_host_api::VdpDebug;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Name {
    pub word: u16,
    pub tile: usize,
    pub palette: usize,
    pub priority: bool,
    pub flip_x: bool,
    pub flip_y: bool,
}
impl Name {
    pub const fn decode(word: u16) -> Self {
        Self {
            word,
            tile: (word & 2047) as usize,
            palette: ((word >> 13) & 3) as usize,
            priority: word & 0x8000 != 0,
            flip_x: word & 0x800 != 0,
            flip_y: word & 0x1000 != 0,
        }
    }
}

/// The measured 15-tap Mode 5 ladder in crates/top-vdp/src/lib.rs, Video DAC output levels.
pub fn rgb(word: u16, gain: usize) -> [u8; 3] {
    const LEVEL: [u8; 15] = [
        0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172, 187, 206, 228, 255,
    ];
    [1, 5, 9].map(|shift| {
        let c = usize::from((word >> shift) & 7);
        LEVEL[match gain {
            1 => c,
            2 => c + 7,
            _ => c * 2,
        }]
    })
}

pub fn channels(word: u16) -> [u8; 3] {
    [1, 5, 9].map(|shift| ((word >> shift) & 7).to_le_bytes()[0])
}
pub fn encode(channels: [u8; 3]) -> u16 {
    u16::from(channels[0] & 7) << 1
        | u16::from(channels[1] & 7) << 5
        | u16::from(channels[2] & 7) << 9
}

pub fn be_word(bytes: &[u8], address: usize) -> u16 {
    bytes
        .get(address..address + 2)
        .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}
pub fn wide(v: VdpDebug<'_>) -> bool {
    v.registers[1] & 0x84 == 0x84
}
pub fn height(v: VdpDebug<'_>) -> usize {
    if v.registers[12] & 6 == 6 { 16 } else { 8 }
}
pub fn h40(v: VdpDebug<'_>) -> bool {
    v.registers[12] & 1 != 0
}
pub fn screen(v: VdpDebug<'_>) -> [usize; 2] {
    [
        if h40(v) { 320 } else { 256 },
        (if v.registers[1] & 8 != 0 { 240 } else { 224 }) * height(v) / 8,
    ]
}
/// Physical byte selected by a logical fetch on the fitted Model 1 RAM.
pub fn physical_address(v: VdpDebug<'_>, address: usize) -> usize {
    if wide(v) && v.vram.len() == 65536 {
        let a = address;
        (((a & 2) >> 1) ^ 1) | ((a & 0x400) >> 9) | (a & 0x3fc) | ((a & 0x1f800) >> 1)
    } else {
        address % v.vram.len().max(1)
    }
}
/// Word fetch in the physical Model 1 RAM, including its 128K-mode alias.
pub fn word(v: VdpDebug<'_>, address: usize) -> u16 {
    if wide(v) && v.vram.len() == 65536 {
        return u16::from_le_bytes([v.vram[physical_address(v, address)]; 2]);
    }
    if v.vram.is_empty() {
        return 0;
    }
    u16::from_le_bytes([
        v.vram[address % v.vram.len()],
        v.vram[(address + 1) % v.vram.len()],
    ])
}
pub fn dimensions(v: VdpDebug<'_>, plane: usize) -> Option<[usize; 2]> {
    if plane == 2 {
        return Some([if h40(v) { 64 } else { 32 }, 32]);
    }
    Some(match v.registers[16] & 0x33 {
        0 => [32, 32],
        1 => [64, 32],
        3 => [128, 32],
        0x10 => [32, 64],
        0x11 => [64, 64],
        0x30 => [32, 128],
        _ => return None,
    })
}
pub fn base(v: VdpDebug<'_>, table: usize) -> usize {
    let r = v.registers;
    let bank = if wide(v) { usize::MAX } else { 65535 };
    (match table {
        0 => usize::from(r[2] & 0x78) << 10,
        1 => usize::from(r[4] & 15) << 13,
        2 => usize::from(r[3] & if h40(v) { 0x7c } else { 0x7e }) << 10,
        3 => usize::from(r[5] & if h40(v) { 0xfe } else { 0xff }) << 9,
        _ => usize::from(r[13] & 0x7f) << 10,
    }) & bank
}
pub fn pattern_bank(v: VdpDebug<'_>, plane: usize) -> usize {
    if !wide(v) {
        return 0;
    }
    let upper = match plane {
        1 => v.registers[14] & 0x11 == 0x11,
        3 => v.registers[6] & 32 != 0,
        _ => v.registers[14] & 1 != 0,
    };
    usize::from(upper) << 16
}
pub fn name(v: VdpDebug<'_>, plane: usize, cell: usize) -> Name {
    Name::decode(word(v, base(v, plane) + cell * 2))
}
/// Match the core's u16 wrapping multiply before selecting pattern A16.
pub fn pattern_address(view: VdpDebug<'_>, tile: usize, bank: usize) -> usize {
    ((tile * height(view) * 4) & 0xffff) | bank
}
pub fn tile_pixel(view: VdpDebug<'_>, name: Name, bank: usize, x: usize, y: usize) -> u8 {
    let tile_height = height(view);
    let x = if name.flip_x { 7 - x % 8 } else { x % 8 };
    let y = if name.flip_y {
        tile_height - 1 - y % tile_height
    } else {
        y % tile_height
    };
    let address = pattern_address(view, name.tile, bank) + y * 4;
    let bits = u32::from(word(view, address)) << 16 | u32::from(word(view, address + 2));
    ((bits >> ((7 - x) * 4)) & 15).to_le_bytes()[0]
}

#[derive(Clone, Copy, Debug)]
pub struct Sprite {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub link: usize,
    pub name: Name,
}
pub fn sprite(v: VdpDebug<'_>, index: usize) -> Sprite {
    let c = v.sat_cache[index];
    Sprite {
        x: usize::from(word(v, base(v, 3) + index * 8 + 6) & 511),
        y: usize::from(u16::from_le_bytes([c[0], c[1]]) & if height(v) == 16 { 1023 } else { 511 }),
        width: usize::from((c[3] >> 2) & 3) + 1,
        height: usize::from(c[3] & 3) + 1,
        link: usize::from(c[2] & 127),
        name: Name::decode(word(v, base(v, 3) + index * 8 + 4)),
    }
}
/// Linked entries first; unreachable entries follow in numeric order. Cycles terminate.
pub fn sprite_order(v: VdpDebug<'_>) -> ([usize; 80], usize, usize) {
    let count = if h40(v) { 80 } else { 64 };
    let mut order = [0; 80];
    let mut seen = [false; 80];
    let mut next = 0;
    let mut len = 0;
    while next < count && !seen[next] {
        order[len] = next;
        seen[next] = true;
        len += 1;
        next = sprite(v, next).link;
        if next == 0 {
            break;
        }
    }
    let chain = len;
    for (i, seen) in seen[..count].iter().enumerate() {
        if !seen {
            order[len] = i;
            len += 1;
        }
    }
    (order, chain, count)
}
pub fn sprite_pixel(view: VdpDebug<'_>, sprite: Sprite, x: usize, y: usize) -> u8 {
    let tile_height = height(view);
    let col = if sprite.name.flip_x {
        sprite.width - 1 - x / 8
    } else {
        x / 8
    };
    let row = if sprite.name.flip_y {
        sprite.height - 1 - y / tile_height
    } else {
        y / tile_height
    };
    let name = Name {
        tile: (sprite.name.tile + col * sprite.height + row) & 2047,
        ..sprite.name
    };
    tile_pixel(view, name, pattern_bank(view, 3), x % 8, y % tile_height)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn palette_uses_measured_normal_shadow_and_highlight() {
        assert_eq!(rgb(0xeee, 0), [255; 3]);
        assert_eq!(rgb(0xeee, 1), [130; 3]);
        assert_eq!(rgb(0, 2), [130; 3]);
        assert_eq!(rgb(0x24, 0), [87, 52, 0]);
    }
    #[test]
    fn names_decode_all_attributes() {
        let n = Name::decode(0xfb45);
        assert_eq!(
            (n.tile, n.palette, n.priority, n.flip_x, n.flip_y),
            (0x345, 3, true, true, true)
        );
    }
    #[test]
    fn tiles_flip_both_axes_and_sprites_follow_links_without_looping() {
        let mut ram = vec![0; 65536];
        let mut sat = [[0; 4]; 80];
        ram[0..4].copy_from_slice(&[0x34, 0x12, 0x78, 0x56]);
        ram[28..32].copy_from_slice(&[0xba, 0x98, 0xfe, 0xdc]);
        sat[0][2] = 7;
        sat[7][2] = 3;
        sat[3][2] = 7;
        let v = VdpDebug {
            vram: &ram,
            cram: &[],
            vsram: &[],
            registers: [0; 24],
            sat_cache: &sat,
            raster: [0; 2],
            sprite_line: 0,
            sprite_selected: &[],
            sprite_masked: false,
            sprite_flags: 0,
        };
        assert_eq!(tile_pixel(v, Name::decode(0), 0, 0, 0), 1);
        assert_eq!(tile_pixel(v, Name::decode(0x800), 0, 0, 0), 8);
        assert_eq!(tile_pixel(v, Name::decode(0x1000), 0, 0, 0), 9);
        assert_eq!(tile_pixel(v, Name::decode(0x1800), 0, 0, 0), 14);
        let (order, chain, count) = sprite_order(v);
        assert_eq!((&order[..5], chain, count), (&[0, 7, 3, 1, 2][..], 3, 64));
    }
    #[test]
    fn name_tables_and_column_major_sprite_patterns_use_live_attributes_and_cached_geometry() {
        let mut ram = vec![0; 65536];
        let mut sat = [[0; 4]; 80];
        for tile in 1_u8..=4 {
            ram[usize::from(tile) * 32..usize::from(tile + 1) * 32].fill(tile * 0x11);
        }
        ram[0x8000..0x8002].copy_from_slice(&0xd812_u16.to_le_bytes());
        ram[0xd004..0xd006].copy_from_slice(&1_u16.to_le_bytes());
        ram[0xd006..0xd008].copy_from_slice(&144_u16.to_le_bytes());
        sat[0] = [130, 0, 1, 5]; // Cached 2x2; live geometry intentionally stays zero.
        let mut registers = [0; 24];
        registers[1] = 4;
        registers[2] = 0x20;
        registers[5] = 0x68;
        let v = VdpDebug {
            vram: &ram,
            cram: &[],
            vsram: &[],
            registers,
            sat_cache: &sat,
            raster: [0; 2],
            sprite_line: 0,
            sprite_selected: &[],
            sprite_masked: false,
            sprite_flags: 0,
        };
        let n = name(v, 0, 0);
        assert_eq!(
            (n.tile, n.palette, n.priority, n.flip_x, n.flip_y),
            (0x12, 2, true, true, true)
        );
        let sprite = sprite(v, 0);
        assert_eq!(
            (sprite.x, sprite.y, sprite.width, sprite.height, sprite.link),
            (144, 130, 2, 2, 1)
        );
        for (x, y, color) in [(0, 0, 1), (8, 0, 3), (0, 8, 2), (8, 8, 4)] {
            assert_eq!(sprite_pixel(v, sprite, x, y), color);
        }
        for (bits, color) in [(0x800, 3), (0x1000, 2), (0x1800, 4)] {
            let flipped = Sprite {
                name: Name::decode(bits | 1),
                ..sprite
            };
            assert_eq!(sprite_pixel(v, flipped, 0, 0), color);
        }
        assert_eq!(dimensions(v, 0), Some([32, 32]));
        let mut wide = v;
        wide.registers[1] = 0x84;
        assert_eq!(physical_address(wide, 0), 1);
        assert_eq!(physical_address(wide, 0x10000), 0x8001);
        let mut invalid = v;
        invalid.registers[16] = 2;
        assert_eq!(dimensions(invalid, 0), None);
    }
    #[test]
    fn double_interlace_pattern_offsets_wrap_before_the_bank_like_the_core() {
        let mut ram = vec![0x11; 65536];
        ram[32768..].fill(0x22);
        let sat = [[0; 4]; 80];
        let mut registers = [0; 24];
        registers[1] = 0x84;
        registers[12] = 6;
        let view = VdpDebug {
            vram: &ram,
            cram: &[],
            vsram: &[],
            registers,
            sat_cache: &sat,
            raster: [0; 2],
            sprite_line: 0,
            sprite_selected: &[],
            sprite_masked: false,
            sprite_flags: 0,
        };
        for tile in [0_u16, 1023, 1024, 2047] {
            for bank in [0, 65536] {
                // top-vdp::Ports::pattern uses u16::wrapping_mul(size), then ORs A16.
                let expected = usize::from(tile.wrapping_mul(64)) | bank;
                assert_eq!(pattern_address(view, usize::from(tile), bank), expected);
                assert_eq!(
                    tile_pixel(view, Name::decode(tile), bank, 0, 0),
                    if bank == 0 { 1 } else { 2 }
                );
            }
        }
    }
}

#[cfg(test)]
mod colour_tests {
    use super::*;
    #[test]
    fn all_512_colours_round_trip() {
        for r in 0..8 {
            for g in 0..8 {
                for b in 0..8 {
                    let rgb = [r, g, b];
                    let word = encode(rgb);
                    assert_eq!(word & !0xeee, 0);
                    assert_eq!(channels(word), rgb);
                    assert_eq!(encode(channels(word)), word);
                }
            }
        }
    }
}
