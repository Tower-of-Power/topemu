// SPDX-License-Identifier: MPL-2.0
//! System 32 socket inventories. Only byte addresses enter the loader.
//!
//! 1. Unconnected address lines repeat a socket within its span. Preserve
//!    each lane on reload, including the odd program bytes.
//! 2. Sprites have eight independent byte lanes. Do not reverse words on
//!    a little-endian host. Tiles interleave in a different socket order.
//! 3. The four-coin clone replaces two complete chains. The driving
//!    cabinet's factory image and auxiliary ROM are separate identities.
//!
//! Single-source, docs/research/system32/inventory.tsv (line per socket),
//! README.md:602-613 and plan.md:147-164. MAME contributors, mame0280,
//! ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//! src/mame/sega/segas32.cpp:4089-4114,4525-4558,4901-4929,4943-4971.
//! Only declarative media facts. U-5720 covers retained storage.

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef};
use RegionId::{AudioCpu, Graphics, MainCpu, NvramDefault};

pub const SPRITES: RegionId = RegionId::Other(1);
pub const AUXILIARY: RegionId = RegionId::Other(2);

const fn region(id: RegionId, length: usize) -> RomRegion {
    RomRegion {
        id,
        length,
        erased: 0xff,
    }
}

const fn hex(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => panic!("invalid socket digest"),
    }
}

const fn socket(
    region: RegionId,
    offset: usize,
    length: usize,
    stride: u8,
    name: &'static str,
    crc32: u32,
    digest: &[u8; 40],
) -> RomEntry {
    let mut sha1 = [0; 20];
    let mut i = 0;
    while i < 20 {
        sha1[i] = hex(digest[2 * i]) << 4 | hex(digest[2 * i + 1]);
        i += 1;
    }
    RomEntry {
        name,
        region,
        offset,
        length,
        sha1,
        crc32,
        op: match stride {
            1 => LoadOp::Raw,
            2 | 4 | 8 => LoadOp::Group {
                width: 1,
                skip: stride - 1,
            },
            _ => panic!("invalid socket stride"),
        },
        flags: RomFlags::NONE,
    }
}

const fn expand<const N: usize>(sockets: &[(RomEntry, usize)]) -> [RomEntry; N] {
    let mut entries = [sockets[0].0; N];
    let mut index = 0;
    let mut slot = 0;
    while slot < sockets.len() {
        let (entry, copies) = sockets[slot];
        let stride = match entry.op {
            LoadOp::Raw => 1,
            LoadOp::Group { skip, .. } => skip as usize + 1,
            _ => panic!("invalid socket"),
        };
        entries[index] = entry;
        index += 1;
        let mut copy = 1;
        while copy < copies {
            entries[index] = RomEntry {
                offset: entry.offset + copy * entry.length * stride,
                op: LoadOp::Reload,
                ..entry
            };
            index += 1;
            copy += 1;
        }
        slot += 1;
    }
    assert!(index == N);
    entries
}

#[rustfmt::skip]
pub const RADM: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x20_0000),
        region(AudioCpu, 0x40_0000),
        region(Graphics, 0x20_0000),
        region(SPRITES, 0x80_0000),
        region(AUXILIARY, 0x8000),
        region(NvramDefault, 0x0080),
    ],
    entries: &expand::<38>(&[
        (socket(MainCpu, 0x0000, 0x2_0000, 1, "epr-13693.ic21", 0x3f09_a211, b"e0e011d7069745e9bf0395bc1375d0f8b9c46dab"), 8),
        (socket(MainCpu, 0x10_0000, 0x8_0000, 2, "epr-13525.ic37", 0x62ad_83a0, b"b537176ebca15d91db04d5d7ab36aa967d41288e"), 1),
        (socket(MainCpu, 0x10_0001, 0x8_0000, 2, "epr-13526.ic38", 0x59ea_372a, b"e7a5d59586652c59c23e07e0a99ecc740fb6144d"), 1),
        (socket(AudioCpu, 0x0000, 0x2_0000, 1, "epr-13527.ic9", 0xa2e3_fbbe, b"2787bbef696ab3f2b7855ac991867837d3de54cd"), 8),
        (socket(AudioCpu, 0x10_0000, 0x8_0000, 1, "epr-13523.ic14", 0xd556_3697, b"eb3fd3dbfea383ac1bb5d2e1552723994cb4693d"), 2),
        (socket(AudioCpu, 0x20_0000, 0x8_0000, 1, "epr-13699.ic20", 0x33fd_2913, b"60b664559b4989446b1c7d875432e53a36fe27df"), 2),
        (socket(AudioCpu, 0x30_0000, 0x8_0000, 1, "epr-13523.ic22", 0xd556_3697, b"eb3fd3dbfea383ac1bb5d2e1552723994cb4693d"), 2),
        (socket(Graphics, 0x0000, 0x8_0000, 4, "mpr-13519.ic3", 0xbedc_9534, b"7b3f7a47b6c0ca6707dc3c1167f3564d43adb32f"), 1),
        (socket(Graphics, 0x0002, 0x8_0000, 4, "mpr-13520.ic7", 0x3532_e91a, b"669c8d27b4b48e1ab9d6d30b0994f5a4e5169118"), 1),
        (socket(Graphics, 0x0001, 0x8_0000, 4, "mpr-13521.ic12", 0xe9bc_a903, b"18a73c830b9755262a1c525e3ad5ae084117b64d"), 1),
        (socket(Graphics, 0x0003, 0x8_0000, 4, "mpr-13522.ic18", 0x25e0_4648, b"617e794e8f7aa2a435bac917b8968699fe88dafb"), 1),
        (socket(SPRITES, 0x0000, 0x10_0000, 8, "mpr-13511.ic1", 0xf8f1_5b11, b"da6c2b8c3a94c4c263583f046823eaea818aff7c"), 1),
        (socket(SPRITES, 0x0001, 0x10_0000, 8, "mpr-13512.ic5", 0xd0be_34a6, b"b42a63e30f0f7a94de8a825ca93cf8efdb7a7648"), 1),
        (socket(SPRITES, 0x0002, 0x10_0000, 8, "mpr-13513.ic10", 0xfeef_1982, b"bdf906317079a12c48ef4fca5bef0d437e9bf050"), 1),
        (socket(SPRITES, 0x0003, 0x10_0000, 8, "mpr-13514.ic16", 0xd0f9_ebd1, b"510ebd3d7a52bcab2debea61591770d1dff172a1"), 1),
        (socket(SPRITES, 0x0004, 0x10_0000, 8, "mpr-13515.ic2", 0x77bf_2387, b"7215dde5618e238edbe16b3007ede790785fe25f"), 1),
        (socket(SPRITES, 0x0005, 0x10_0000, 8, "mpr-13516.ic6", 0x8c4b_c62d, b"3206f623ec0b7558413d063404103b183f26b488"), 1),
        (socket(SPRITES, 0x0006, 0x10_0000, 8, "mpr-13517.ic11", 0x1d7d_84a7, b"954cfccfc7250a5bead2eeba42e655d5ac82955f"), 1),
        (socket(SPRITES, 0x0007, 0x10_0000, 8, "mpr-13518.ic17", 0x9ea4_b15d, b"7dcfd6d42bb945beca8344cf92e7bd53903a824b"), 1),
        (socket(AUXILIARY, 0x0000, 0x8000, 1, "epr-13686.bin", 0x317a_2857, b"e0788dc7a7d214d9c4d26b24e44c1a0dc9ae477c"), 1),
        (socket(NvramDefault, 0x0000, 0x0080, 1, "eeprom-radm.ic76", 0xb173_7c06, b"29448a6effeb53322a93158feb9a62bc6ad31f21"), 1),
    ]),
    ..RomSetDef::empty("radm")
};

#[rustfmt::skip]
pub const SPIDMAN: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x20_0000),
        region(AudioCpu, 0x40_0000),
        region(Graphics, 0x40_0000),
        region(SPRITES, 0x80_0000),
    ],
    entries: &expand::<38>(&[
        (socket(MainCpu, 0x0000, 0x2_0000, 1, "epr-14307.ic13", 0xd900_219c, b"d59654db1fc0ec4d5f8cda9000ab4bd3bb36cdfc"), 4),
        (socket(MainCpu, 0x8_0000, 0x2_0000, 1, "epr-14306.ic7", 0x6437_9dc6, b"7efc7175351186c54f141161a395e63b1cc7e7a5"), 4),
        (socket(MainCpu, 0x10_0000, 0x2_0000, 2, "epr-14281.ic14", 0x8a74_6c42, b"fa3729ec3aa4b3c59322408146ce2cfbf5a11b98"), 4),
        (socket(MainCpu, 0x10_0001, 0x2_0000, 2, "epr-14280.ic6", 0x3c81_48f7, b"072b7982bb95e7a9ab77844b59020146c262488d"), 4),
        (socket(AudioCpu, 0x0000, 0x4_0000, 1, "epr-14285.ic35", 0x25ae_fad6, b"10153f4e773a0f55378f869eb1d85156e85f893f"), 4),
        (socket(AudioCpu, 0x10_0000, 0x8_0000, 1, "mpr-14284.ic31", 0x7605_42d4, b"dcac73869c02fefd328bd6bdbcbdb3b68b0647da"), 2),
        (socket(AudioCpu, 0x20_0000, 0x8_0000, 1, "mpr-14283.ic26", 0xc863_a91c, b"afdc76bbb9b207cfcb47d437248a757d03212f4e"), 2),
        (socket(AudioCpu, 0x30_0000, 0x8_0000, 1, "mpr-14282.ic22", 0xea20_979e, b"9b70ef055da8c7c56da54b7edef2379678e7c50f"), 2),
        (socket(Graphics, 0x0000, 0x10_0000, 4, "mpr-14291-s.ic38", 0x490f_95a1, b"f220788670b76164ac414ed9b16a422f719be267"), 1),
        (socket(Graphics, 0x0002, 0x10_0000, 4, "mpr-14290-s.ic34", 0xa144_162d, b"d43f12dd9f690cdfcebb6c7b515ff7dc7dcaa377"), 1),
        (socket(Graphics, 0x0001, 0x10_0000, 4, "mpr-14289-s.ic29", 0x3857_0582, b"a9d810a02a1f5a6849c79d65fbebff21a4b82b59"), 1),
        (socket(Graphics, 0x0003, 0x10_0000, 4, "mpr-14288-s.ic25", 0x3188_b636, b"bc0adeeca5040caa563ee1e0eded9c323ca23446"), 1),
        (socket(SPRITES, 0x0000, 0x10_0000, 8, "mpr-14299-h.ic36", 0xce59_231b, b"bcb1f11b74935694d0617ec8df66db2cc57b6219"), 1),
        (socket(SPRITES, 0x0001, 0x10_0000, 8, "mpr-14298-h.ic32", 0x2745_c84c, b"5a0528c921cba7a1047d3a2ece79925103d719a1"), 1),
        (socket(SPRITES, 0x0002, 0x10_0000, 8, "mpr-14297-h.ic27", 0x29cb_9450, b"7dc38d23a2f0cee2f4edde05c1a6f0dc83f331db"), 1),
        (socket(SPRITES, 0x0003, 0x10_0000, 8, "mpr-14296-h.ic23", 0x9d8c_bd31, b"55a9f9ec9029157da033e69664b58e694a28db47"), 1),
        (socket(SPRITES, 0x0004, 0x10_0000, 8, "mpr-14295-h.ic37", 0x2959_1f50, b"1ac4ceaf74892e30f210ad77024eb441c5e4a959"), 1),
        (socket(SPRITES, 0x0005, 0x10_0000, 8, "mpr-14294-h.ic33", 0xfa86_b794, b"7b6907e5734fbf2fba7bcc213a8551fec5e9f3d5"), 1),
        (socket(SPRITES, 0x0006, 0x10_0000, 8, "mpr-14293-s.ic28", 0x5289_9269, b"ff809ff88701109e0ca79e785a61402d97335cec"), 1),
        (socket(SPRITES, 0x0007, 0x10_0000, 8, "mpr-14292-s.ic24", 0x41f7_1443, b"351d40d6159cb5b792519bce5d16490965800cfb"), 1),
    ]),
    ..RomSetDef::empty("spidman")
};

#[rustfmt::skip]
pub const SPIDMANU: RomSetDef = RomSetDef {
    parent: Some("spidman"),
    regions: SPIDMAN.regions,
    entries: &expand::<8>(&[
        (socket(MainCpu, 0x0000, 0x2_0000, 1, "epr-14303a.ic13", 0x7f1b_d28f, b"cff57e66d09682baf44aace99d698ad305f6a3d5"), 4),
        (socket(MainCpu, 0x8_0000, 0x2_0000, 1, "epr-14302a.ic7", 0xd954_c40a, b"436c81779274861de79dc6ce2c0fcc65bfd52098"), 4),
    ]),
    ..RomSetDef::empty("spidmanu")
};

#[rustfmt::skip]
pub const HOLO: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x20_0000),
        region(AudioCpu, 0x40_0000),
        region(Graphics, 0x0100),
        region(SPRITES, 0x80_0000),
    ],
    entries: &expand::<35>(&[
        (socket(MainCpu, 0x0000, 0x2_0000, 1, "epr-14977a", 0xe0d7_e288, b"3126041ba73f21fac0207bf5c63230c61180f564"), 4),
        (socket(MainCpu, 0x8_0000, 0x2_0000, 1, "epr-14976a", 0xe56f_13be, b"3d9e7add8feaa35c4c2e8bda84ae251087bd5e40"), 4),
        (socket(MainCpu, 0x10_0000, 0x2_0000, 2, "epr-15011", 0xb9f5_9f59, b"f8c91fa877cf53153bec3d7850eab38227cc18ba"), 4),
        (socket(MainCpu, 0x10_0001, 0x2_0000, 2, "epr-15010", 0x0c09_c57b, b"028a9fe1c625be218ba90906308d25d69d4de4c4"), 4),
        (socket(AudioCpu, 0x0000, 0x2_0000, 1, "epr-14965", 0x3a91_8cfe, b"f43ecbc9e774873e868bc921321541b308ea1a3c"), 8),
        (socket(AudioCpu, 0x10_0000, 0x10_0000, 1, "mpr-14964", 0x7ff5_81d5, b"ab81bd70937319e4edc8924bdb493d5ef1ec096a"), 1),
        (socket(AudioCpu, 0x20_0000, 0x10_0000, 1, "mpr-14963", 0x0974_a60e, b"87d770edcee9c9e8f37d36ab28c5aa5d685ea849"), 1),
        (socket(AudioCpu, 0x30_0000, 0x10_0000, 1, "mpr-14962", 0x6b2e_694e, b"7874bdfd534231c7756e0e0d9fc7a3d5bdba74d3"), 1),
        (socket(SPRITES, 0x0000, 0x10_0000, 8, "mpr-14973", 0xb3c3_ff6b, b"94e8dbfae37a5b122ee3d471aad1f758e4a39b9e"), 1),
        (socket(SPRITES, 0x0001, 0x10_0000, 8, "mpr-14972", 0x0c16_1374, b"413ab45deb687ecdbdc06ae98aa32ad8a0d80e0c"), 1),
        (socket(SPRITES, 0x0002, 0x10_0000, 8, "mpr-14971", 0xdfcf_6fdf, b"417291b54010be20dd6738a70d372b580615a8bb"), 1),
        (socket(SPRITES, 0x0003, 0x10_0000, 8, "mpr-14970", 0xcae3_a745, b"b6cc1f4abb460cda4714967e880928dc727ecf0a"), 1),
        (socket(SPRITES, 0x0004, 0x10_0000, 8, "mpr-14969", 0xc06b_7c15, b"8b97a899e6eacf798b9f55af8df95e12ccacadec"), 1),
        (socket(SPRITES, 0x0005, 0x10_0000, 8, "mpr-14968", 0xf413_894a, b"d65f57b1e55199e901c7c2f701589c46eeab739a"), 1),
        (socket(SPRITES, 0x0006, 0x10_0000, 8, "mpr-14967", 0x5377_fce0, b"baf8f82ab851b24202938fc7213d72324b9b92c0"), 1),
        (socket(SPRITES, 0x0007, 0x10_0000, 8, "mpr-14966", 0xdffb_a2e9, b"b97e47e78abb8302bc2c87681643382203bd76eb"), 1),
    ]),
    ..RomSetDef::empty("holo")
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DriverRegistry, RomError, assemble_regions};
    use alloc::vec;

    const SETS: DriverRegistry = DriverRegistry {
        games: &[],
        auxiliary: &[SPIDMAN],
    };

    #[test]
    fn system32_lanes_reloads_clone_and_empty_tile_socket() {
        for (set, count, first) in [
            (&RADM, 21, "epr-13693.ic21"),
            (&SPIDMAN, 20, "epr-14307.ic13"),
            (&SPIDMANU, 20, "epr-14303a.ic13"),
            (&HOLO, 16, "epr-14977a"),
        ] {
            let layout = SETS.resolve(set).unwrap();
            assert_eq!(layout.loads().len(), count);
            assert!(matches!(
                assemble_regions(&layout, &[][..]),
                Err(RomError::Missing(_))
            ));
            for r in set.regions {
                let mut bytes = vec![0xff; r.length];
                let mut total = 0;
                for (n, load) in layout.loads().iter().enumerate() {
                    let head = load.entry;
                    if head.region != r.id {
                        continue;
                    }
                    if r.id == MainCpu && head.offset == 0 {
                        assert_eq!(head.name, first);
                    }
                    let signature = load.signature.unwrap();
                    assert_eq!(signature.length, head.length);
                    assert_ne!(signature.crc32, 0);
                    assert_ne!(signature.sha1, [0; 20]);
                    let stride = match r.id {
                        MainCpu if head.offset >= 0x10_0000 => 2,
                        Graphics => 4,
                        SPRITES => 8,
                        _ => 1,
                    };
                    let marker = u8::try_from(n).unwrap();
                    let mut data = vec![marker; signature.length];
                    data[signature.length - 1] = marker | 128;
                    for (i, entry) in core::iter::once(head).chain(load.tail).enumerate() {
                        let lo = head.offset + i * head.length * stride;
                        let hi = lo + (head.length - 1) * stride;
                        assert_eq!(entry.offset, lo);
                        if i > 0 {
                            assert_eq!(entry.op, LoadOp::Reload);
                        }
                        super::super::scatter(&data, &mut bytes, entry, head.op).unwrap();
                        assert_eq!((bytes[lo], bytes[hi]), (marker, marker | 128));
                        total += data.len();
                    }
                }
                if r.id == Graphics && set.set_name == "holo" {
                    assert_eq!((total, r.erased, r.length), (0, 0xff, 256));
                } else {
                    assert_eq!(total, r.length);
                    assert!(!bytes.contains(&0xff));
                }
            }
        }
        let clone = SETS.resolve(&SPIDMANU).unwrap();
        assert_eq!(clone.sets.len(), 2);
        let parent = SETS.resolve(&SPIDMAN).unwrap();
        assert_eq!(
            parent
                .loads()
                .iter()
                .filter(|p| { clone.loads().iter().any(|c| c.signature == p.signature) })
                .count(),
            18
        );
    }
}
