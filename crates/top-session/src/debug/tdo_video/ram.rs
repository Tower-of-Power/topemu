// SPDX-License-Identifier: MPL-2.0
//! Shared passive memory readers and integer fixed-point helpers for 3DO video viewers.

pub(super) const DRAM_END: u32 = 0x0020_0000;
pub(super) const VRAM_BASE: u32 = 0x0020_0000;
pub(super) const VRAM_END: u32 = 0x0030_0000;
pub(super) const CEL_ADDR_MASK: u32 = 0x00FF_FFFC;
pub(super) const CEL_HALFWORD_MASK: u32 = 0x00FF_FFFE;

/// Decodes one 8-bit MADAM `REGCTL0` width byte into a pixel stride
/// (`crates/top-madam/src/lib.rs:91`).
pub(super) const fn decode_regctl0_width(code: u8) -> u16 {
    const WEIGHTS: [u16; 8] = [32, 512, 256, 1024, 64, 128, 256, 1024];
    let mut width = 0u16;
    let mut bit = 0usize;
    while bit < 8 {
        if ((code >> bit) & 1) != 0 {
            width = width.saturating_add(WEIGHTS[bit]);
        }
        bit += 1;
    }
    width
}

/// Expands one 5-bit color channel (`0..=31`) to 8-bit RGB via MSB replication.
pub(super) const fn expand_5_to_8(value: u8) -> u8 {
    let channel = value & 0x1F;
    (channel << 3) | (channel >> 2)
}

/// Expands a 16-bit 3DO RGB555(+P) pixel to RGB888 via MSB replication.
pub(super) fn rgb555_to_rgb888(word: u16) -> [u8; 3] {
    let r5 = ((word >> 10) & 0x1F).to_le_bytes()[0];
    let g5 = ((word >> 5) & 0x1F).to_le_bytes()[0];
    let b5 = (word & 0x1F).to_le_bytes()[0];
    [expand_5_to_8(r5), expand_5_to_8(g5), expand_5_to_8(b5)]
}

/// Converts raw big-endian `u32` register bits into signed `i32`.
pub(super) fn bits_to_i32(bits: u32) -> i32 {
    i32::from_be_bytes(bits.to_be_bytes())
}

/// Extracts the low 16 bits of a 32-bit word without truncation lints.
pub(super) fn low_u16(word: u32) -> u16 {
    let [lo, hi, ..] = word.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

/// Extracts the low 8 bits of a 32-bit word without truncation lints.
pub(super) fn low_u8(word: u32) -> u8 {
    word.to_le_bytes()[0]
}

/// Packs two Q16.16 `(x, y)` coordinates into MADAM's integer/fraction word pair
/// (`crates/top-madam/src/lib.rs:76`).
pub(super) const fn pack_q16_pair(x_bits: u32, y_bits: u32) -> (u32, u32) {
    let int_word = (x_bits & 0xFFFF_0000) | (y_bits >> 16);
    let frac_word = ((x_bits & 0x0000_FFFF) << 16) | (y_bits & 0x0000_FFFF);
    (int_word, frac_word)
}

/// Unpacks MADAM's integer/fraction word pair into signed Q16.16 `(x, y)`.
pub(super) fn unpack_q16_pair(int_word: u32, frac_word: u32) -> (i32, i32) {
    let x_bits = (int_word & 0xFFFF_0000) | (frac_word >> 16);
    let y_bits = ((int_word & 0x0000_FFFF) << 16) | (frac_word & 0x0000_FFFF);
    (bits_to_i32(x_bits), bits_to_i32(y_bits))
}

/// Resolves a physical DRAM or VRAM address to its backing slice and byte offset.
pub(super) fn ram_slice<'a>(
    addr: u32,
    dram: &'a [u8],
    vram: &'a [u8],
) -> Option<(&'a [u8], usize)> {
    if addr < DRAM_END {
        Some((dram, usize::try_from(addr).ok()?))
    } else if addr < VRAM_END {
        Some((vram, usize::try_from(addr - VRAM_BASE).ok()?))
    } else {
        None
    }
}

/// Passive big-endian 32-bit word read from DRAM or VRAM.
pub(super) fn read_ram_word(addr: u32, dram: &[u8], vram: &[u8]) -> Option<u32> {
    let aligned = addr & CEL_ADDR_MASK;
    let (slice, offset) = ram_slice(aligned, dram, vram)?;
    let bytes = slice.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Passive big-endian 16-bit halfword read from DRAM or VRAM.
pub(super) fn read_ram_halfword(addr: u32, dram: &[u8], vram: &[u8]) -> Option<u16> {
    let aligned = addr & CEL_HALFWORD_MASK;
    let (slice, offset) = ram_slice(aligned, dram, vram)?;
    let bytes = slice.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

/// Passive byte read from DRAM or VRAM.
pub(super) fn read_ram_byte(addr: u32, dram: &[u8], vram: &[u8]) -> Option<u8> {
    let masked = addr & 0x00FF_FFFF;
    let (slice, offset) = ram_slice(masked, dram, vram)?;
    slice.get(offset).copied()
}

/// Passive MSB-first bitfield read (1..=16 bits) from DRAM or VRAM.
pub(super) fn read_ram_bits(
    base: u32,
    bit_offset: u32,
    width: u8,
    dram: &[u8],
    vram: &[u8],
) -> Option<u16> {
    if width == 0 || width > 16 {
        return None;
    }
    let byte_off = bit_offset >> 3;
    let bit_in_byte = bit_offset & 7;
    let width_u32 = u32::from(width);
    let needed = (bit_in_byte + width_u32).div_ceil(8);
    let mut acc = 0u32;
    for idx in 0..needed {
        let byte = read_ram_byte(base.wrapping_add(byte_off).wrapping_add(idx), dram, vram)?;
        acc = (acc << 8) | u32::from(byte);
    }
    let shift = needed * 8 - bit_in_byte - width_u32;
    let mask = (1u32 << width_u32) - 1;
    Some(low_u16((acc >> shift) & mask))
}

/// Passive MSB-first bitfield read from an unpacked `LRFORM` row pair
/// (`crates/top-madam/src/lib.rs:365`, `U-1029`).
pub(super) fn read_ram_bits_lrform(
    pair_base: u32,
    lane_off: u32,
    bit_offset: u32,
    width: u8,
    dram: &[u8],
    vram: &[u8],
) -> Option<u16> {
    if width == 0 || width > 16 {
        return None;
    }
    let byte_off = bit_offset >> 3;
    let bit_in_byte = bit_offset & 7;
    let width_u32 = u32::from(width);
    let needed = (bit_in_byte + width_u32).div_ceil(8);
    let mut acc = 0u32;
    for idx in 0..needed {
        let stream_byte = byte_off.wrapping_add(idx);
        let word_idx = stream_byte >> 1;
        let byte_in_half = stream_byte & 1;
        let phys = pair_base
            .wrapping_add(word_idx.wrapping_mul(4))
            .wrapping_add(lane_off)
            .wrapping_add(byte_in_half);
        let byte = read_ram_byte(phys, dram, vram)?;
        acc = (acc << 8) | u32::from(byte);
    }
    let shift = needed * 8 - bit_in_byte - width_u32;
    let mask = (1u32 << width_u32) - 1;
    Some(low_u16((acc >> shift) & mask))
}
