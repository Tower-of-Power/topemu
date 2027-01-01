// SPDX-License-Identifier: MPL-2.0
//! CP System III cartridge, SIMM sockets and CD identities. Each 2 MiB
//! byte lane stays in its own region. A child changing installation medium
//! shares a search location with its parent and supplies its entire recipe.
//!
//! # Security cartridge
//! Each title has one pair of key words, shared by all its regions and
//! revisions. The pair is a property of the cartridge, like the hash of its
//! boot flash, so it stands beside the set. The function that uses it is in
//! `top-arcade-cps3/src/cartridge.rs`. No ROM bytes are stored here.
//!
//! # References
//! - docs/research/cps3/README.md:180–225 (single-source).
//! - MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:896–902 (keys), 2127 (cartridge FRAM),
//!   2774–2780,2823–2829,3335–3424,3699–3771 (names and hashes),
//!   4353–4445 (which sets share a key), 2424–2574 (chips in each socket).
//! - `observed`: the boot flash of each set below gives the same reset pair
//!   with its key.

use super::{ChdEntry, ChdKind, LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};

/// What the security cartridge of a title does to its program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Security {
    pub key: [u32; 2],
    /// The program SIMMs hold enciphered instructions and plain operands.
    pub plain_operands: bool,
}

/// One cartridge with its SIMM sockets.
#[derive(Debug)]
pub struct CartridgeSet {
    pub security: Security,
    /// The cartridge has the FRAM of the early boards.
    pub fram: bool,
    /// Flash chips in each SIMM socket. A set with a disc starts with them
    /// blank, and the others give the bytes of every one.
    pub simms: [u8; 6],
    pub set: RomSetDef,
}

/// `sfiii3` and its variants (MAME `cps3.cpp:900`).
const THIRD_STRIKE: Security = Security {
    key: [0xa554_32b4, 0x0c12_9981],
    plain_operands: false,
};

/// `jojoba` and its variants (MAME `cps3.cpp:901`).
const BIZARRE_ADVENTURE: Security = Security {
    key: [0x2332_3ee3, 0x0302_1972],
    plain_operands: false,
};

/// Every cartridge of this catalogue.
pub const CARTRIDGES: &[&CartridgeSet] = &[&SFIII3, &SFIII3N, &JOJOBA, &JOJOBAR1];

/// High byte is the physical slot, low byte its zero-based flash position.
#[must_use]
pub const fn simm(slot: u8, chip: u8) -> RegionId {
    RegionId::Other(u16::from_be_bytes([slot, chip]))
}

const fn part(region: RegionId, name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    RomEntry {
        name,
        region,
        offset: 0,
        length: match region {
            RegionId::MainCpu => 0x8_0000,
            _ => 0x20_0000,
        },
        sha1: sha1(hash),
        crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }
}

const fn regions<const N: usize>(parts: &[RomEntry; N]) -> [RomRegion; N] {
    let mut sockets = [RomRegion {
        id: RegionId::MainCpu,
        length: 0,
        erased: 0xff,
    }; N];
    let mut i = 0;
    while i < N {
        sockets[i].id = parts[i].region;
        sockets[i].length = parts[i].length;
        i += 1;
    }
    sockets
}

#[rustfmt::skip]
const SFIII3_PARTS: [RomEntry; 1] = [
    part(RegionId::MainCpu, "sfiii3_euro.29f400.u2", 0x30bb_f293, b"f094c2eeaf4f6709060197aca371a4532346bf78"),
];

pub const SFIII3: CartridgeSet = CartridgeSet {
    security: THIRD_STRIKE,
    fram: false,
    simms: [4, 4, 8, 8, 8, 8],
    set: RomSetDef {
        regions: &regions(&SFIII3_PARTS),
        entries: &SFIII3_PARTS,
        disks: &[ChdEntry {
            region: RegionId::Disk,
            name: "cap-33s-2",
            sha1: sha1(b"5a090956fc6d68e496ac42854199059898f2fe16"),
            kind: ChdKind::CdRom,
            flags: RomFlags::NONE,
            writable: false,
        }],
        ..RomSetDef::empty("sfiii3")
    },
};

#[rustfmt::skip]
const SFIII3N_PARTS: [RomEntry; 41] = [
    part(RegionId::MainCpu, "sfiii3_japan_nocd.29f400.u2", 0x1edc_6366, b"60b4b9adeb030a33059d74fdf03873029e465b52"),
    part(simm(1, 0), "sfiii3-simm1.0", 0x11df_d3cd, b"dba1f77c46e80317e3279298411154dfb6db2309"),
    part(simm(1, 1), "sfiii3-simm1.1", 0xc505_85e6, b"a289237957ea1c7f58b1c65e24c54ceb34cb1712"),
    part(simm(1, 2), "sfiii3-simm1.2", 0x8e01_1d9b, b"e0861bcd3c4f865474d7ce47aa9eeec7b3d28da6"),
    part(simm(1, 3), "sfiii3-simm1.3", 0xdca8_d92f, b"7cd241641c943df446e2c75b88b5cf2d2ebf7b2e"),
    part(simm(2, 0), "sfiii3-simm2.0", 0x06eb_969e, b"d89f6a6585b76692d57d337f0f8186398fb056da"),
    part(simm(2, 1), "sfiii3-simm2.1", 0xe703_9f82, b"8e81e66b5a4f45ae14b070a491bde47a6a74499f"),
    part(simm(2, 2), "sfiii3-simm2.2", 0x645c_96f7, b"06d5a54874d4bf100b776131ec9060da209ad037"),
    part(simm(2, 3), "sfiii3-simm2.3", 0x610e_fab1, b"bbc21ed6ff6220ff6017a3f02ebd9a341fbc9040"),
    part(simm(3, 0), "sfiii3-simm3.0", 0x7baa_1f79, b"3f409df28c24dd7221966b5340d59898ea756b6f"),
    part(simm(3, 1), "sfiii3-simm3.1", 0x234b_f8fe, b"2191781ae4d726cab28de97f27efa4a13f3bdd69"),
    part(simm(3, 2), "sfiii3-simm3.2", 0xd9eb_c308, b"af6a0dca77e5181c9f20533a06760a782c5fd51d"),
    part(simm(3, 3), "sfiii3-simm3.3", 0x293c_ba77, b"294604cacdc24261aec4d39e489de91c41fa1758"),
    part(simm(3, 4), "sfiii3-simm3.4", 0x6055_e747, b"3813852c5a4a5355ef739ca8f0913bbd390b984b"),
    part(simm(3, 5), "sfiii3-simm3.5", 0x499a_a6fc, b"5b9b6eab3e99ff3e1d7c1f50b9d8bc6a81f3f8a9"),
    part(simm(3, 6), "sfiii3-simm3.6", 0x6c13_879e, b"de189b0b8f42bc7dd89983e62bc2ecb4237b3277"),
    part(simm(3, 7), "sfiii3-simm3.7", 0xcf4f_8ede, b"e0fb68fcb0e445f824c62fa828d6e1dcd7e3683a"),
    part(simm(4, 0), "sfiii3-simm4.0", 0x091f_d5ba, b"3327ad7c2623c119bf728af717ea2ce3b74673a9"),
    part(simm(4, 1), "sfiii3-simm4.1", 0x0bca_8917, b"b7b284e2f16f46d46bcfaae779b232c5b980924f"),
    part(simm(4, 2), "sfiii3-simm4.2", 0xa0fd_578b, b"100c9db9f00ecd88d518076f5a0822e6ac3695b3"),
    part(simm(4, 3), "sfiii3-simm4.3", 0x4bf8_c699, b"2c0b4288b5ebc5e54d9e782dfc39eb8c78fd4c21"),
    part(simm(4, 4), "sfiii3-simm4.4", 0x137b_8785, b"56a579520a8ce2abbf36be57777f024e80474eee"),
    part(simm(4, 5), "sfiii3-simm4.5", 0x4fb7_0671, b"9aba83c18cfc099a5ce18793119bff0c2b9c777f"),
    part(simm(4, 6), "sfiii3-simm4.6", 0x8323_74a4, b"c84629e32fbf47cb7b5b4ee7555bfc2ac9b3857f"),
    part(simm(4, 7), "sfiii3-simm4.7", 0x1c88_576d, b"0f039944d0c2305999ed5dbd351c3eb87812dc3b"),
    part(simm(5, 0), "sfiii3-simm5.0", 0xc67d_9190, b"d265475244099d0ec153059986f3445c7bd910a3"),
    part(simm(5, 1), "sfiii3-simm5.1", 0x6cb7_9868, b"c94237f30e05bfcb2e23945530c812d9e4c73416"),
    part(simm(5, 2), "sfiii3-simm5.2", 0xdf69_930e, b"c76b7c559a1d5558138afbc796249efa2f49f6a8"),
    part(simm(5, 3), "sfiii3-simm5.3", 0x3337_54e0, b"4c18a569c26524a492ecd6f4c8b3c8e803a077d3"),
    part(simm(5, 4), "sfiii3-simm5.4", 0x78f6_d417, b"a69577cc5399fcf0a24548661168f27f3e7e8e40"),
    part(simm(5, 5), "sfiii3-simm5.5", 0x8cca_d9b1, b"f8bda399f87be2497b7ac39e9661f9863bf4f873"),
    part(simm(5, 6), "sfiii3-simm5.6", 0x85de_59e5, b"748b5c91f15777b85d8c1d35b685cd90d3185ec6"),
    part(simm(5, 7), "sfiii3-simm5.7", 0xee7e_29b3, b"63dc30c6904ca2f58d229249bee5eef51fafa158"),
    part(simm(6, 0), "sfiii3-simm6.0", 0x8da6_9042, b"fd3d08295342635b2136e48d543c9350d287bb22"),
    part(simm(6, 1), "sfiii3-simm6.1", 0x1c8c_7ac4, b"ac9f8353a4c356ef98aa7c226baba00b01f5a80f"),
    part(simm(6, 2), "sfiii3-simm6.2", 0xa671_341d, b"636f4c04962bc1e1ddb29d2e01244b00389b234f"),
    part(simm(6, 3), "sfiii3-simm6.3", 0x1a99_0249, b"2acc639e2c0c53bf24096b8620eab090bc25d03b"),
    part(simm(6, 4), "sfiii3-simm6.4", 0x20cb_39ac, b"7d13a0fea1ef719dd2ff77dfb547d53c6023cc9e"),
    part(simm(6, 5), "sfiii3-simm6.5", 0x5f84_4b2f, b"564e4934f89ed3b92a4c4874519f8f00f3b48696"),
    part(simm(6, 6), "sfiii3-simm6.6", 0x450e_8d28, b"885db658132aa27926df617ec2d2a1f38abdbb60"),
    part(simm(6, 7), "sfiii3-simm6.7", 0xcc5f_4187, b"248ddace21ed4736a56e92f77cc6ad219d7fef0b"),
];

pub const SFIII3N: CartridgeSet = CartridgeSet {
    security: THIRD_STRIKE,
    fram: false,
    simms: [4, 4, 8, 8, 8, 8],
    set: RomSetDef {
        regions: &regions(&SFIII3N_PARTS),
        entries: &SFIII3N_PARTS,
        archive_parent: Some("sfiii3"),
        ..RomSetDef::empty("sfiii3n")
    },
};

#[rustfmt::skip]
const JOJOBA_PARTS: [RomEntry; 33] = [
    part(RegionId::MainCpu, "jojoba_euro_nocd.29f400.u2", 0x1ee2_d679, b"9e129b454a376606b3f7e8aec64de425cf9c635c"),
    part(simm(1, 0), "jojoba-simm1.0", 0xb3cc_516d, b"cac67a5bf9d01af226be377e2b1b8ed4ea7fd164"),
    part(simm(1, 1), "jojoba-simm1.1", 0xdab4_bdc7, b"47283071de152a0b2b96d3f3fc22537677c35d3f"),
    part(simm(1, 2), "jojoba-simm1.2", 0xa6a4_bf48, b"1684663252894538de4855eee336ffc031142ba9"),
    part(simm(1, 3), "jojoba-simm1.3", 0x7312_29ee, b"2171ffa115752b0dcc1695f4a5d0557237a73db8"),
    part(simm(2, 0), "jojoba-simm2.0", 0x535f_2eba, b"167bec0dccfc2f91cb10cb1e2631ee619b3eb9fe"),
    part(simm(2, 1), "jojoba-simm2.1", 0x01dd_3a01, b"08c462219796baa3ec28d78d038a18187cd838bb"),
    part(simm(2, 2), "jojoba-simm2.2", 0x6143_2672, b"d0416a75d395926041f90a3d34edb96a080acfd6"),
    part(simm(2, 3), "jojoba-simm2.3", 0xacdc_9aca, b"89f77ddd6286709182a676fd9bd6c333a3b16271"),
    part(simm(3, 0), "jojoba-simm3.0", 0x4d16_e111, b"f198007375be65e89856d64ee2b3857a18b4eab8"),
    part(simm(3, 1), "jojoba-simm3.1", 0x9b34_06d3, b"54e90cd334d13e2c74305c6b87ebce1365ef3d59"),
    part(simm(3, 2), "jojoba-simm3.2", 0xf241_4997, b"fb89d5784250538ad17fd527267b513afb6eca20"),
    part(simm(3, 3), "jojoba-simm3.3", 0x954b_9c7d, b"0d64d97167d4e669d7e4f3a388f9d5ec1e18ed42"),
    part(simm(3, 4), "jojoba-simm3.4", 0x625a_dc1d, b"533d62759ecece10c711d99bfca403e5cba279b5"),
    part(simm(3, 5), "jojoba-simm3.5", 0x20a7_0bb4, b"3bd8376304ffc974fb8031eac8bebff27969538c"),
    part(simm(3, 6), "jojoba-simm3.6", 0xa10e_c5af, b"9b403260e8fbdacaa5369ab79fc05855cc6a6bdb"),
    part(simm(3, 7), "jojoba-simm3.7", 0x0bd0_de7a, b"1debecda5f282f2a1dd17e887e522a4d00c5dc9d"),
    part(simm(4, 0), "jojoba-simm4.0", 0x6ea1_4adc, b"696b2ec66f3c197817a60f507a1b4c78db37f488"),
    part(simm(4, 1), "jojoba-simm4.1", 0x8f4c_42fb, b"363d769b0b066ce139125426d2da6dfa15d1eb28"),
    part(simm(4, 2), "jojoba-simm4.2", 0xef05_86d1, b"8fcc350da20e3e59fa76fa14e10f2c47233ba9dc"),
    part(simm(4, 3), "jojoba-simm4.3", 0x93cc_c470, b"5d267679e61c0fb592ad5f696d3c06ec1746d0b3"),
    part(simm(4, 4), "jojoba-simm4.4", 0x3d9e_c7d2, b"665b867bab928be183c2006527e55f9b8ec4a271"),
    part(simm(4, 5), "jojoba-simm4.5", 0x03e6_6850, b"8478662dc9db20d9a186d315a883bd1cbb5e5000"),
    part(simm(4, 6), "jojoba-simm4.6", 0x0160_6ac3, b"ccc74edeca6abdd86fc1cf42ececa1ea393b3261"),
    part(simm(4, 7), "jojoba-simm4.7", 0x3639_2b87, b"e62080c8461775c1e180400dfb44414679fd0fc1"),
    part(simm(5, 0), "jojoba-simm5.0", 0x2ef8_c60c, b"dea87a73a11b8edd27c3c9c5ab2af295cb5508f9"),
    part(simm(5, 1), "jojoba-simm5.1", 0xcf7d_7ca6, b"b347707b1e5bc71d28b282273f893592e5f9e333"),
    part(simm(5, 2), "jojoba-simm5.2", 0xb781_5bfa, b"0b5a3a2ffe1b3c0ca765dcedc297e78e5928302b"),
    part(simm(5, 3), "jojoba-simm5.3", 0x9bfe_c049, b"62cc9a1920047863205544b77344ee18f310f084"),
    part(simm(5, 4), "jojoba-simm5.4", 0xd167_536b, b"e2637d3486f168ce44e0a00413d38960cb86db4c"),
    part(simm(5, 5), "jojoba-simm5.5", 0x55e7_a042, b"c18bda61fa005d9174a27b7b7d324004262a4525"),
    part(simm(5, 6), "jojoba-simm5.6", 0x4fb3_2906, b"3a5965b3197517932c8aa4c07a6ea6a190a338d7"),
    part(simm(5, 7), "jojoba-simm5.7", 0x8c8b_e520, b"c461f3f76a83592b36b29afb316679a7c8972404"),
];

pub const JOJOBA: CartridgeSet = CartridgeSet {
    security: BIZARRE_ADVENTURE,
    fram: false,
    simms: [4, 4, 8, 8, 8, 0],
    set: RomSetDef {
        regions: &regions(&JOJOBA_PARTS),
        entries: &JOJOBA_PARTS,
        ..RomSetDef::empty("jojoba")
    },
};

#[rustfmt::skip]
const JOJOBAR1_PARTS: [RomEntry; 1] = [
    part(RegionId::MainCpu, "jojoba_euro.29f400.u2", 0x63cc_8800, b"f0c7e6abb205a16dab7a114e017b193521071a4b"),
];

pub const JOJOBAR1: CartridgeSet = CartridgeSet {
    security: BIZARRE_ADVENTURE,
    fram: false,
    simms: [4, 4, 8, 8, 8, 0],
    set: RomSetDef {
        regions: &regions(&JOJOBAR1_PARTS),
        entries: &JOJOBAR1_PARTS,
        archive_parent: Some("jojoba"),
        disks: &[ChdEntry {
            region: RegionId::Disk,
            name: "cap-jjm-1",
            sha1: sha1(b"8628d3fa555fbd5f4121082e925c1834b76c5e65"),
            kind: ChdKind::CdRom,
            flags: RomFlags::NONE,
            writable: false,
        }],
        ..RomSetDef::empty("jojobar1")
    },
};

#[test]
fn a_set_without_a_disc_fills_every_chip_of_its_sockets() {
    for cart in CARTRIDGES {
        let filled = cart.set.disks.is_empty();
        for (slot, &chips) in (1..).zip(&cart.simms) {
            for chip in 0..8 {
                let region = cart.set.regions.iter().any(|r| r.id == simm(slot, chip));
                assert_eq!(
                    region,
                    filled && chip < chips,
                    "{} {slot}.{chip}",
                    cart.set.set_name
                );
            }
        }
    }
}
