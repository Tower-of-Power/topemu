// SPDX-License-Identifier: MPL-2.0
//! Authored primary ISO 9660 volume for the NGCD loader and family probes.
extern crate alloc;

use alloc::{vec, vec::Vec};

pub const BLOCK: usize = 2048;
pub const PVD: usize = 16;
pub const ROOT: usize = 20;
pub const IPL: usize = 21;
pub const PRG: usize = 22;
pub const SPR: usize = 23;
pub const FIX: usize = 24;
pub const PCM: usize = 25;
pub const Z80: usize = 26;
pub const BLOCKS: usize = 30;

const RECORDS: &[u8] =
    b"MAIN.PRG,0,0\r\nTILES.SPR,2,0\r\nFONT.FIX,0,0\r\nVOICE.PCM,1,0\r\nSOUND.Z80,0,0\r\n\x1a";

pub fn boot_volume() -> Vec<[u8; BLOCK]> {
    let mut sectors = vec![[0; BLOCK]; BLOCKS];
    let pvd = &mut sectors[PVD];
    pvd[..7].copy_from_slice(b"\x01CD001\x01");
    pvd[8..72].fill(b' ');
    pvd[40..48].copy_from_slice(b"TOP BOOT");
    dual32(&mut pvd[80..88], u32::try_from(BLOCKS).unwrap());
    pvd[120..132].copy_from_slice(&[1, 0, 0, 1, 1, 0, 0, 1, 0, 8, 8, 0]);
    dual32(&mut pvd[132..140], 10);
    pvd[140..144].copy_from_slice(&18_u32.to_le_bytes());
    pvd[148..152].copy_from_slice(&19_u32.to_be_bytes());
    record(&mut pvd[156..190], &[0], ROOT, BLOCK, 2);
    pvd[190..813].fill(b' ');
    for (offset, name) in [
        (702, b"CPY.TXT;1"),
        (739, b"ABS.TXT;1"),
        (776, b"BIB.TXT;1"),
    ] {
        pvd[offset..offset + name.len()].copy_from_slice(name);
    }
    pvd[881] = 1;
    sectors[17][..7].copy_from_slice(b"\xffCD001\x01");
    sectors[18][..10].copy_from_slice(&[1, 0, u8::try_from(ROOT).unwrap(), 0, 0, 0, 1, 0, 0, 0]);
    sectors[19][..10].copy_from_slice(&[1, 0, 0, 0, 0, u8::try_from(ROOT).unwrap(), 0, 1, 0, 0]);
    let root = &mut sectors[ROOT];
    let mut offset = record(root, &[0], ROOT, BLOCK, 2);
    offset += record(&mut root[offset..], &[1], ROOT, BLOCK, 2);
    for (name, sector, len) in [
        (b"ABS.TXT;1".as_slice(), 27, 4),
        (b"BIB.TXT;1", 28, 4),
        (b"CPY.TXT;1", 29, 4),
        (b"FONT.FIX;1", FIX, BLOCK),
        (b"IPL.TXT;1", IPL, RECORDS.len()),
        (b"MAIN.PRG;1", PRG, BLOCK),
        (b"SOUND.Z80;1", Z80, BLOCK),
        (b"TILES.SPR;1", SPR, BLOCK),
        (b"VOICE.PCM;1", PCM, BLOCK),
    ] {
        offset += record(&mut root[offset..], name, sector, len, 0);
    }
    sectors[IPL][..RECORDS.len()].copy_from_slice(RECORDS);
    for (sector, seed) in [
        (PRG, 0x12u8),
        (SPR, 0x34),
        (FIX, 0x56),
        (PCM, 0x78),
        (Z80, 0x9a),
    ] {
        for (i, byte) in sectors[sector].iter_mut().enumerate() {
            *byte = seed.wrapping_add(i.to_le_bytes()[0]);
        }
    }
    // RAM vectors, then an authored USER entry that writes a witness and loops.
    sectors[PRG][..8].copy_from_slice(&[0x00, 0x0e, 0xd0, 0, 0, 0, 1, 0x22]);
    sectors[PRG][0x122..0x12c]
        .copy_from_slice(&[0x33, 0xfc, 0x12, 0x34, 0, 0, 0x30, 0, 0x60, 0xfe]);
    sectors[Z80][..3].copy_from_slice(&[0xc3, 0, 0]); // JP $0000
    for sector in &mut sectors[27..] {
        sector[..4].copy_from_slice(b"TOP\n");
    }
    sectors
}

fn dual32(out: &mut [u8], value: u32) {
    out[..4].copy_from_slice(&value.to_le_bytes());
    out[4..8].copy_from_slice(&value.to_be_bytes());
}

fn record(out: &mut [u8], name: &[u8], sector: usize, bytes: usize, flags: u8) -> usize {
    let len = (33 + name.len()).next_multiple_of(2);
    out[0] = u8::try_from(len).unwrap();
    dual32(&mut out[2..10], u32::try_from(sector).unwrap());
    dual32(&mut out[10..18], u32::try_from(bytes).unwrap());
    out[18..25].copy_from_slice(&[126, 12, 11, 0, 0, 0, 0]);
    out[25] = flags;
    out[28..32].copy_from_slice(&[1, 0, 0, 1]);
    out[32] = u8::try_from(name.len()).unwrap();
    out[33..33 + name.len()].copy_from_slice(name);
    len
}
