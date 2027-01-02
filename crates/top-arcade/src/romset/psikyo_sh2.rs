// SPDX-License-Identifier: MPL-2.0
//! Psikyo SH-2 cabinets. Socket facts only, single-source, MAME mame0289,
//! src/mame/psikyo/psikyosh.cpp, the definitions of the PS3-V1, PS5 and
//! PS5V2 sets, and src/mame/psikyo/psikyo4.cpp, those of the PS4 sets. See
//! docs/research/psikyo-sh2/README.md.
//!
//! The program sockets U17 and U18, U17 and U16 on PS5, U21 and U22 on
//! PS5V2, or U22 and U23 on PS4 supply the high and low halfword of each long and hold their bytes
//! swapped. Each pair of graphics sockets supplies alternate halfwords, with
//! their bytes swapped in Sol Divide alone. PS5V2 has sockets for 44 MiB of
//! graphics, and no game fills them all. The empty ones read 0 (U-6505). The
//! factory EEPROM image is part of the set where one is published.

use alloc::vec::Vec;

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};
use RegionId::{Graphics, MainCpu, NvramDefault, Samples};

const fn region(id: RegionId, length: usize, erased: u8) -> RomRegion {
    RomRegion { id, length, erased }
}

const fn socket(
    region: RegionId,
    offset: usize,
    length: usize,
    op: LoadOp,
    name: &'static str,
    crc32: u32,
    hash: &[u8; 40],
) -> RomEntry {
    RomEntry {
        region,
        offset,
        length,
        op,
        name,
        crc32,
        sha1: sha1(hash),
        flags: RomFlags::NONE,
    }
}

const PAIR: LoadOp = LoadOp::Group { width: 2, skip: 2 };

/// Strikers 1945 II on PS3-V1.
#[rustfmt::skip]
pub const S1945II: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x200_0000, 0xff),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "1_prog_h.u17", 0x4c0f_e85e, b"74f810a1c3e9d629c8b190f68d73ce07b11f77b7"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "2_prog_l.u18", 0x20a9_11b8, b"82ba7b93bd621fc45a4dc2722752077b59a0a233"),
        socket(Graphics, 0x000_0000, 0x40_0000, PAIR, "0l.u4", 0xbfac_f98d, b"19954f12881e6e95e808bd1f2c2f5a425786727f"),
        socket(Graphics, 0x000_0002, 0x40_0000, PAIR, "0h.u13", 0x1266_f67c, b"cf93423a827aa92aa54afbbecf8509d2590edc9b"),
        socket(Graphics, 0x080_0000, 0x40_0000, PAIR, "1l.u3", 0x2d33_32c9, b"f2e54100a48061bfd589e8765f59ca051176a38b"),
        socket(Graphics, 0x080_0002, 0x40_0000, PAIR, "1h.u12", 0x27b3_2c3e, b"17a80b3c919d8a282169c019ede8a22d2079c018"),
        socket(Graphics, 0x100_0000, 0x40_0000, PAIR, "2l.u2", 0x91ba_6d23, b"fd016a90204b2de43bb709971f7cd891f839de1a"),
        socket(Graphics, 0x100_0002, 0x40_0000, PAIR, "2h.u20", 0xfabf_4334, b"f8ec43e083b674700f532575f0d067bd49c5aaf7"),
        socket(Graphics, 0x180_0000, 0x40_0000, PAIR, "3l.u1", 0xa6c3_704e, b"cb9881e4235cc8e4bcca4c6ccbd8d8d8634e3624"),
        socket(Graphics, 0x180_0002, 0x40_0000, PAIR, "3h.u19", 0x4cd3_ca70, b"5b0a6ea4fe0e821cebe6e840596f648e24dded51"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "sound.u32", 0xba68_0ca7, b"b645896e297aad426784aa656bff738e1b33c2a2"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "eeprom-s1945ii.bin", 0x7ac3_8846, b"c5f4b05a94211f3c96b8c472adbe634f2e77d753"),
    ],
    ..RomSetDef::empty("s1945ii")
};

/// Sol Divide on PS3-V1. The sockets of the first 32 MiB of graphics are empty
/// and read 0, as in the comparison (U-6505). No factory EEPROM is published.
#[rustfmt::skip]
pub const SOLDIVID: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x380_0000, 0),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "1-prog_h.u17", 0xf467_d1c4, b"a011e6f310a54f09efa0bf4597783cd78c05ad6f"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "2-prog_l.u18", 0xcf17_9b04, b"343f00a81cffd44334a4db81b6b828b7cf73c1e8"),
        socket(Graphics, 0x200_0000, 0x40_0000, LoadOp::Word32Swap(0), "4l.u10", 0x9eb9_f269, b"4a4d90eefe62b5462f5ed5e062eea7b6b4900f85"),
        socket(Graphics, 0x200_0000, 0x40_0000, LoadOp::Word32Swap(2), "4h.u31", 0x7c76_cfe7, b"14e291e840a4afe3802fe1847615c5e806d7492a"),
        socket(Graphics, 0x280_0000, 0x40_0000, LoadOp::Word32Swap(0), "5l.u9", 0xc59c_6858, b"bd580b57e432ef42295060c5a84c8129d9b995f7"),
        socket(Graphics, 0x280_0000, 0x40_0000, LoadOp::Word32Swap(2), "5h.u30", 0x73bc_66d0, b"7988ce81ff43235a3b30ddd8fd9419530a07b6ba"),
        socket(Graphics, 0x300_0000, 0x40_0000, LoadOp::Word32Swap(0), "6l.u8", 0xf01b_816e, b"2a0d86c1c106eef539028aa9ebe49d13216a6b9c"),
        socket(Graphics, 0x300_0000, 0x40_0000, LoadOp::Word32Swap(2), "6h.u37", 0xfdd5_7361, b"f58d91acde1f4e6d4f0e8dcd1b23aa5092d89916"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "sound.u32", 0xe98f_8d45, b"7791c0f31d08f37c6ec65e7cecf8ef54ca73b1fd"),
    ],
    ..RomSetDef::empty("soldivid")
};

/// The Korean Sol Divide. Only its program differs.
#[rustfmt::skip]
pub const SOLDIVIDK: RomSetDef = RomSetDef {
    parent: Some("soldivid"),
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "8-prog_hk.u17", 0xa48e_3206, b"d560286972de2a0baa5369672a0190b7bd421843"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "9-prog_lk.u18", 0xb534_029d, b"a96ca55e6694c5537d489d40bc890c376bbce933"),
    ],
    ..RomSetDef::empty("soldividk")
};

/// Daraku Tenshi: The Fallen Angels. The second half of the program region is
/// U16, which the board decodes apart from the first.
#[rustfmt::skip]
pub const DARAKU: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x20_0000, 0xff),
        region(Graphics, 0x340_0000, 0xff),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "3_prog_h.u17", 0x7a9c_f601, b"8df464ce3fd02b30dd2ab77828594f4916375fd5"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "4_prog_l.u18", 0x660b_4609, b"ee6b5606fae41881c3e671ee642baae5c03331ca"),
        socket(MainCpu, 0x10_0000, 0x10_0000, LoadOp::Word16Swap, "prog.u16", 0x3742_e990, b"dd4b8777e57245151b3d520ed1bdab207530420b"),
        socket(Graphics, 0x000_0000, 0x40_0000, PAIR, "0l.u4", 0x565d_8427, b"090ce9213c530d29e488cfb89bb39fd7169985d5"),
        socket(Graphics, 0x000_0002, 0x40_0000, PAIR, "0h.u13", 0x9a60_2630, b"ab176490b36aec7ce30d1cf20b57c02c926c59d3"),
        socket(Graphics, 0x080_0000, 0x40_0000, PAIR, "1l.u3", 0xac5c_e8e1, b"7df6a04ea2530cc669581474e8b8ee6f59caae1b"),
        socket(Graphics, 0x080_0002, 0x40_0000, PAIR, "1h.u12", 0xb0a5_9f7b, b"8704705aa0977f11da8bcdafae6e2531190878d0"),
        socket(Graphics, 0x100_0000, 0x40_0000, PAIR, "2l.u2", 0x2daa_03b2, b"475badc60cbd26786242d685a3d7dbaf385862a8"),
        socket(Graphics, 0x100_0002, 0x40_0000, PAIR, "2h.u20", 0xe98e_185a, b"124d5fcf6cfb1faf70d665b687564bf6589d17c4"),
        socket(Graphics, 0x180_0000, 0x40_0000, PAIR, "3l.u1", 0x1d37_2aa1, b"e5965a1d8919409a314dfd56482a848d6ab9f5ac"),
        socket(Graphics, 0x180_0002, 0x40_0000, PAIR, "3h.u19", 0x597f_3f15, b"62bf74ed29732e6cc1979458745cdb53a8edddf3"),
        socket(Graphics, 0x200_0000, 0x40_0000, PAIR, "4l.u10", 0xe3d5_8cd8, b"9482d0b71f840d72b20029804cfc8dca207462de"),
        socket(Graphics, 0x200_0002, 0x40_0000, PAIR, "4h.u31", 0xaebc_9cd0, b"c20a1f9851ace74e00f1a0746e0c9e751ccec336"),
        socket(Graphics, 0x280_0000, 0x40_0000, PAIR, "5l.u9", 0xeab5_a50b, b"76ce96e89afc438bafb9f8caa86eb48fb7e4e154"),
        socket(Graphics, 0x280_0002, 0x40_0000, PAIR, "5h.u30", 0xf157_474f, b"89509f0772a40829070cea708c21438ff61d1019"),
        socket(Graphics, 0x300_0000, 0x20_0000, PAIR, "6l.u8", 0x9f00_8d1b, b"9607e09bde430eefe126569a6e251114bc8f754b"),
        socket(Graphics, 0x300_0002, 0x20_0000, PAIR, "6h.u37", 0xacd2_d0e3, b"dee96bdf3b8efde1298b73c5e7dd62abcdc101cf"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "sound.u32", 0xef2c_781d, b"1313f082f6dbe4da0efaf261226085eb7325667f"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "eeprom-daraku.bin", 0xa971_5297, b"fcd32b936e0d05bad4ba4969ddec24aae7768cea"),
    ],
    ..RomSetDef::empty("daraku")
};

/// Space Bomber, version B.
#[rustfmt::skip]
pub const SBOMBER: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x280_0000, 0xff),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "1-b_pr_h.u17", 0x1bbd_0345, b"c6ccb7c97cc9e9ea298c1883d1dd5563907a7255"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "1-b_pr_l.u18", 0x52d1_2225, b"0a31a5d557414e7bf51dc6f7fbdd417a20b78df1"),
        socket(Graphics, 0x000_0000, 0x40_0000, PAIR, "0l.u4", 0xb7e4_ac51, b"70e802b6235932116496a77ee0c78a256e85aff3"),
        socket(Graphics, 0x000_0002, 0x40_0000, PAIR, "0h.u13", 0x235e_6c27, b"c597d7b5bef4edac1474ad0024cfb33eb1257106"),
        socket(Graphics, 0x080_0000, 0x40_0000, PAIR, "1l.u3", 0x3c88_c48c, b"d1ce4ab60ba18449bbd96e29c310e060a0bb6de6"),
        socket(Graphics, 0x080_0002, 0x40_0000, PAIR, "1h.u12", 0x1562_6a6e, b"5493e92c9724982938591d758bee7d86cf96fd19"),
        socket(Graphics, 0x100_0000, 0x40_0000, PAIR, "2l.u2", 0x41e9_2f64, b"ea121c7cb35266ed0c21af4bb958fe5d73d84977"),
        socket(Graphics, 0x100_0002, 0x40_0000, PAIR, "2h.u20", 0x4ae6_2e84, b"adc1dab2f09aa4f5665d7bb7603a9b75c978031e"),
        socket(Graphics, 0x180_0000, 0x40_0000, PAIR, "3l.u1", 0x43ba_5f0f, b"b8f93ed055441fd06b68103c9fd62b6aa3f3da7d"),
        socket(Graphics, 0x180_0002, 0x40_0000, PAIR, "3h.u19", 0xff01_bb12, b"df6fab898356c02f34ee7a45fdcc265218f2f20e"),
        socket(Graphics, 0x200_0000, 0x40_0000, PAIR, "4l.u10", 0xe491_d593, b"12a7f6c282969be342b70443b8c802a399571245"),
        socket(Graphics, 0x200_0002, 0x40_0000, PAIR, "4h.u31", 0x7bdd_377a, b"e357c98f82b8ea3ae4fd8eae6c1ad2dfb500db9c"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "sound.u32", 0x85cb_ff69, b"34c7f4d337111de2064f84214294b6bdc37bf16c"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "eeprom-sbomber.bin", 0x7ac3_8846, b"c5f4b05a94211f3c96b8c472adbe634f2e77d753"),
    ],
    ..RomSetDef::empty("sbomber")
};

/// The first version of Space Bomber. Only its program differs.
#[rustfmt::skip]
pub const SBOMBERA: RomSetDef = RomSetDef {
    parent: Some("sbomber"),
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "1.u17", 0xc388_e847, b"cbf4f2e191894160bdf0290d72cf20c222aaf7a7"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "2.u18", 0x5781_9a26, b"d7a6fc957e39adf97762ab0a35b91aa17ec026e0"),
    ],
    ..RomSetDef::empty("sbombera")
};

/// Gunbird 2 on PS5. The last 512 KiB of the program region are U1, which the
/// board decodes apart from the rest.
#[rustfmt::skip]
pub const GUNBIRD2: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x18_0000, 0xff),
        region(Graphics, 0x380_0000, 0xff),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "1_prog_h.u17", 0x7328_d8bf, b"c640de1ab5b32400b2d77e0dc6e3ee0f78ab7803"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "2_prog_l.u16", 0x76f9_34f0, b"cf197796d66f15639a6b3d5311c18da33cefd06b"),
        socket(MainCpu, 0x10_0000, 0x8_0000, LoadOp::Word16Swap, "3_pdata.u1", 0xa5b6_97e6, b"947f124fa585c2cf77c6571af7559bd652897b89"),
        socket(Graphics, 0x000_0000, 0x80_0000, PAIR, "0l.u3", 0x5c82_6bc8, b"74fb6b242b4c5fe5365cfcc3029ed6da4cf3a621"),
        socket(Graphics, 0x000_0002, 0x80_0000, PAIR, "0h.u10", 0x3df0_cb6c, b"271d276fa0f63d84e458223316a9517865fc2255"),
        socket(Graphics, 0x100_0000, 0x80_0000, PAIR, "1l.u4", 0x1558_358d, b"e3b9c3da4e9b29ffa9568b57d14fe2b600aead68"),
        socket(Graphics, 0x100_0002, 0x80_0000, PAIR, "1h.u11", 0x4ee0_103b, b"29bbe0162dda39919fcd188ea4a6b7b5f20366ff"),
        socket(Graphics, 0x200_0000, 0x80_0000, PAIR, "2l.u5", 0xe1c7_a7b8, b"b5f6e5d53e21928197773df7dde0e7c83f4082af"),
        socket(Graphics, 0x200_0002, 0x80_0000, PAIR, "2h.u12", 0xbc8a_41df, b"90460b11eea778f17cf8be67430e2ab149680686"),
        socket(Graphics, 0x300_0000, 0x40_0000, PAIR, "3l.u6", 0x0229_d37f, b"f9d98d1d2dda2d552b2a46c76b4c7fc84b1aa4c6"),
        socket(Graphics, 0x300_0002, 0x40_0000, PAIR, "3h.u13", 0xf41b_bf2b, b"b705274e392541e2f513a4ae4bae543c03be0913"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "sound.u9", 0xf197_96ab, b"b978f0550ebd675e8ce9d9edcfcc3f6214e49e8b"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "eeprom-gunbird2.bin", 0x7ac3_8846, b"c5f4b05a94211f3c96b8c472adbe634f2e77d753"),
    ],
    ..RomSetDef::empty("gunbird2")
};

/// Gunbird 2, second set. Only its program and U1 differ.
#[rustfmt::skip]
pub const GUNBIRD2A: RomSetDef = RomSetDef {
    parent: Some("gunbird2"),
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "prog_h.u17", 0xcb0c_b826, b"8827e9ebfedbc63dbf41c6a5c994a691a6d63fdb"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "prog_l.u16", 0x974f_85ba, b"4e19b12bd5f268088317ea231bbe7f9d2d694b2b"),
        socket(MainCpu, 0x10_0000, 0x8_0000, LoadOp::Word16Swap, "pdata.u1", 0x2375_1839, b"4762685d1f6843e8e53eae6c014e66b98fa15eb7"),
    ],
    ..RomSetDef::empty("gunbird2a")
};

/// Strikers 1945 III on PS5.
#[rustfmt::skip]
pub const S1945III: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x18_0000, 0xff),
        region(Graphics, 0x380_0000, 0xff),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "1_progh.u17", 0x1b8a_5a18, b"718a176bd48e16f964fcb07c568b5227cfc0515f"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "2_progl.u16", 0x5d5d_385f, b"67b3bcabd71cf084bcea7a59939281a8d6257059"),
        socket(MainCpu, 0x10_0000, 0x8_0000, LoadOp::Word16Swap, "3_data.u1", 0x8ff5_f7d3, b"420a3d7f2d5ab6a56789d36b418431f12f5f73f5"),
        socket(Graphics, 0x000_0000, 0x80_0000, PAIR, "0l.u3", 0x70a0_d52c, b"c9d9534da59123b577dc22020273b94ccdeeb67d"),
        socket(Graphics, 0x000_0002, 0x80_0000, PAIR, "0h.u10", 0x4dcd_22b4, b"2df7a7d08df17d2a62d574fccc8ba40aaae21a13"),
        socket(Graphics, 0x100_0000, 0x80_0000, PAIR, "1l.u4", 0xde10_42ff, b"468f6dfd5c1f2084c573b6851e314ff2826dc350"),
        socket(Graphics, 0x100_0002, 0x80_0000, PAIR, "1h.u11", 0xb51a_4430, b"b51117591b0e351e922f9a6a7930e8b50237e54e"),
        socket(Graphics, 0x200_0000, 0x80_0000, PAIR, "2l.u5", 0x23b0_2dca, b"0249dceca02b312301a917d98fac481b6a0a9122"),
        socket(Graphics, 0x200_0002, 0x80_0000, PAIR, "2h.u12", 0x9933_ab04, b"710e6b20e111c1898666b4466554d039309883cc"),
        socket(Graphics, 0x300_0000, 0x40_0000, PAIR, "3l.u6", 0xf693_438c, b"d70e25a3f56aae6575c696d9b7b6d7a9d04f0104"),
        socket(Graphics, 0x300_0002, 0x40_0000, PAIR, "3h.u13", 0x2d0c_334f, b"74d94abb34484c7b79dbb989645f53124e53e3b7"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "sound.u9", 0xc537_4beb, b"d13e12cbd249246d953c45bb3bfa576a0ec75595"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "eeprom-s1945iii.bin", 0xb39f_3604, b"d7c66210598096fcafb20adac2f0b293755f4926"),
    ],
    ..RomSetDef::empty("s1945iii")
};

/// Dragon Blaze on PS5V2. The sockets of the first 4 MiB of graphics are empty.
/// The published EEPROM image has the bytes of its words swapped.
#[rustfmt::skip]
pub const DRAGNBLZ: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x2c0_0000, 0),
        region(Samples, 0x20_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "2prog_h.u21", 0xfc5e_ade8, b"e5d05543641e4a3900b0d42e0d5f75734683d635"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "1prog_l.u22", 0x95d6_fd02, b"2b2830e7fa66cbd13666191762bfddc40571caec"),
        socket(Graphics, 0x040_0000, 0x20_0000, PAIR, "1l.u4", 0xc2eb_565c, b"07e41b36cc03a87f28d091754fdb0d1a7316a532"),
        socket(Graphics, 0x040_0002, 0x20_0000, PAIR, "1h.u12", 0x23cb_46b7, b"005b7cc40eea103688a64a72c219c7535970dbfb"),
        socket(Graphics, 0x080_0000, 0x20_0000, PAIR, "2l.u5", 0xbc25_6aea, b"1f1d678e8a63513a95f296b8a07d2ea485d1e53f"),
        socket(Graphics, 0x080_0002, 0x20_0000, PAIR, "2h.u13", 0xb75f_59ec, b"a6cde94bc972e46e54c962fde49fc2174b312882"),
        socket(Graphics, 0x0c0_0000, 0x20_0000, PAIR, "3l.u6", 0x4284_f008, b"610b13304043411b3088fd4299b3cb0a4d8b0cc2"),
        socket(Graphics, 0x0c0_0002, 0x20_0000, PAIR, "3h.u14", 0xabe5_cbbf, b"c2fb1d8ea8772572c08b36496cf9fc5b91cf848b"),
        socket(Graphics, 0x100_0000, 0x20_0000, PAIR, "4l.u7", 0xc9fc_f2e5, b"7cecdf3406da11289b54aaf58d12883ddfdc5e6b"),
        socket(Graphics, 0x100_0002, 0x20_0000, PAIR, "4h.u15", 0x0ab0_a12a, b"1b29b6dc79e69edb56634517365d0ee8e6ea78ae"),
        socket(Graphics, 0x140_0000, 0x20_0000, PAIR, "5l.u8", 0x68d0_3ccf, b"d2bf6da5fa6e346b05872ed9616ffe51c3768f50"),
        socket(Graphics, 0x140_0002, 0x20_0000, PAIR, "5h.u16", 0x5450_fbca, b"7a804263549cea951782a67855e69cb8cb417e98"),
        socket(Graphics, 0x180_0000, 0x20_0000, PAIR, "6l.u1", 0x8b52_c90b, b"e1067ef252870787e46c62015e5778b4e641e68d"),
        socket(Graphics, 0x180_0002, 0x20_0000, PAIR, "6h.u2", 0x7362_f929, b"9ced06202e3f104d30377aeef489021d26e87f73"),
        socket(Graphics, 0x1c0_0000, 0x20_0000, PAIR, "7l.u19", 0xb4f4_d86e, b"2ad786c5626c98e6943ae05688a1b66307ceac84"),
        socket(Graphics, 0x1c0_0002, 0x20_0000, PAIR, "7h.u20", 0x44b7_b9cc, b"3f8122b62ea1183d9fb3aad32d0e47bd32244f87"),
        socket(Graphics, 0x200_0000, 0x20_0000, PAIR, "8l.u28", 0xcd07_9f89, b"49c46eb36bc0458428a7fad3fe622f5ed974073b"),
        socket(Graphics, 0x200_0002, 0x20_0000, PAIR, "8h.u29", 0x3edb_508a, b"72b07fb34a94cc127de02070604b1ff31f3d46c7"),
        socket(Graphics, 0x240_0000, 0x20_0000, PAIR, "9l.u41", 0x0b53_cd78, b"e2071d9fe6c7be4e289b491587ab431c164e59da"),
        socket(Graphics, 0x240_0002, 0x20_0000, PAIR, "9h.u42", 0xbc61_998a, b"75dbefe712104c64576196c27c25dbed59ae3923"),
        socket(Graphics, 0x280_0000, 0x20_0000, PAIR, "10l.u58", 0xa3f5_c7f8, b"d17478ca3e7ef46270f350ffa35d43acb05b1185"),
        socket(Graphics, 0x280_0002, 0x20_0000, PAIR, "10h.u59", 0x30e3_04c4, b"1d866276bfe7f7524306a880d225aaf11ac2e5dd"),
        socket(Samples, 0, 0x20_0000, LoadOp::Raw, "snd0.u52", 0x7fd1_b225, b"6aa61021ada51393bbb34fd1aea00b8feccc8197"),
        socket(NvramDefault, 0, 0x100, LoadOp::Word16Swap, "eeprom-dragnblz.u44", 0x46e8_5da9, b"673cf974fd23a20e6bfa7b2b234206d550011f54"),
    ],
    ..RomSetDef::empty("dragnblz")
};

/// Mahjong G-Taste on PS5V2. The known board still carries graphics of Dragon
/// Blaze in the sockets from 1400000 on. The game does not use them, so the
/// set leaves them empty.
#[rustfmt::skip]
pub const MJGTASTE: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x2c0_0000, 0),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "2.u21", 0x5f20_41dc, b"f3862ffdb8df0cf921ce1cb0236935731e7729a7"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "1.u22", 0xf5ff_7876, b"4c909db9c97f29fd79df6dacd29762688701b973"),
        socket(Graphics, 0x040_0000, 0x20_0000, PAIR, "1l.u4", 0x30da_42b1, b"8485f2c0e7769b50b95d962afe14fa7ae74cd887"),
        socket(Graphics, 0x040_0002, 0x20_0000, PAIR, "1h.u12", 0x629c_1d44, b"61909091328bb7b6d3e6e0bff91e14c9b4b86c2c"),
        socket(Graphics, 0x080_0000, 0x20_0000, PAIR, "2l.u5", 0x1f61_26ab, b"e9fc70ca42798c04a4d4e1ef1113a59477c77fdc"),
        socket(Graphics, 0x080_0002, 0x20_0000, PAIR, "2h.u13", 0xdba3_4e46, b"ae26ef5f90431274764aaa72ae179c4c7572d2ad"),
        socket(Graphics, 0x0c0_0000, 0x20_0000, PAIR, "3l.u6", 0x1023_e35e, b"47a6f6f205703e6ee86b6e77b386060f4b2d87df"),
        socket(Graphics, 0x0c0_0002, 0x20_0000, PAIR, "3h.u14", 0x8aeb_ec7f, b"f56ab20901688665438b1efd254d5796d43c6625"),
        socket(Graphics, 0x100_0000, 0x20_0000, PAIR, "4l.u7", 0x9acf_018b, b"9d1e34273a8cfb0ef481c9f31459960bb93b6431"),
        socket(Graphics, 0x100_0002, 0x20_0000, PAIR, "4h.u15", 0xf93e_154c, b"f783c6ddb3727eeface1df7c1d0bc3bb28bef047"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "snd0.u52", 0x0179_f018, b"16ae63e021230356777342ed902e02407a1a1b82"),
        socket(NvramDefault, 0, 0x100, LoadOp::Word16Swap, "eeprom-mjgtaste.u44", 0xd355_86f2, b"ce26a82d760f87dccfc15468ac3d24efc258648d"),
    ],
    ..RomSetDef::empty("mjgtaste")
};

/// Gunbarich on PS5V2. The known board still carries graphics of Dragon Blaze in
/// the sockets below 1800000 and above 2800000. The game does not use them, so
/// the set leaves them empty.
#[rustfmt::skip]
pub const GNBARICH: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x2c0_0000, 0),
        region(Samples, 0x20_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "2-prog_l.u21", 0xc136_cd9c, b"ab66c4f5196a66a97dbb5832336a203421cf40fa"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "1-prog_h.u22", 0x6588_fc96, b"3db29fcf17e8b2aee465319b557bd3e45bc966b2"),
        socket(Graphics, 0x180_0000, 0x20_0000, PAIR, "6l.u1", 0x0432_e1a8, b"632cb6534a19a92aa16d1dc8bb98c0c1fa17e428"),
        socket(Graphics, 0x180_0002, 0x20_0000, PAIR, "6h.u2", 0xf90f_a3ea, b"773861c6c559f2df88e395669f27c43bd4dd6eb6"),
        socket(Graphics, 0x1c0_0000, 0x20_0000, PAIR, "7l.u19", 0x36bf_9a58, b"b546425f17f4b0b1112f0a22f9f5c695f5d97fe9"),
        socket(Graphics, 0x1c0_0002, 0x20_0000, PAIR, "7h.u20", 0x4b3e_afd8, b"8d0a4516bab2a188a66291e805c3c265774a6b72"),
        socket(Graphics, 0x200_0000, 0x20_0000, PAIR, "8l.u28", 0x0267_54da, b"66072e7584dcfea614a1e37592bda65733c9ce11"),
        socket(Graphics, 0x200_0002, 0x20_0000, PAIR, "8h.u29", 0x8cd7_aaa0, b"83469c5407cba134ec1d22330623d8be8e0eabec"),
        socket(Graphics, 0x240_0000, 0x20_0000, PAIR, "9l.u41", 0x02c0_66fe, b"ecd5f36d9e55a341aff956bab4e7b0ae9e6cc15f"),
        socket(Graphics, 0x240_0002, 0x20_0000, PAIR, "9h.u42", 0x5433_385a, b"138d62409cfb9e1a4eb3ca378ab8f6df45d478c0"),
        socket(Samples, 0, 0x20_0000, LoadOp::Raw, "snd0.u52", 0x7b10_436b, b"c731fcce024e286a677ca10a91761c1ee06094a5"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "eeprom-gnbarich.bin", 0x0f5b_f42f, b"ad9d724327a2321f8ae256002d847213e6486b7b"),
    ],
    ..RomSetDef::empty("gnbarich")
};

/// Tetris The Absolute The Grand Master 2 on PS5V2. The sockets of the first
/// 12 MiB of graphics are empty.
#[rustfmt::skip]
pub const TGM2: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x2c0_0000, 0),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "2.u21", 0xb19f_6c31, b"c58346c575db71262aebc3993743cb031c41e4af"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "1.u22", 0xc521_bf24, b"0ee5b9f74b6b8bcc01b2270c53f30d99e877ed64"),
        socket(Graphics, 0x0c0_0000, 0x20_0000, PAIR, "81ts_3l.u6", 0xd77c_ff9c, b"93ee48c350110ebf9a80cca95c599c90a523147d"),
        socket(Graphics, 0x0c0_0002, 0x20_0000, PAIR, "82ts_3h.u14", 0xf012_b583, b"907e1c93cbfa6a0285f96c53f5ccb63e313053d7"),
        socket(Graphics, 0x100_0000, 0x20_0000, PAIR, "83ts_4l.u7", 0x078c_afc3, b"26e47c8f0aaa461e69e9f40ee61ce4b4cc480776"),
        socket(Graphics, 0x100_0002, 0x20_0000, PAIR, "84ts_4h.u15", 0x1f91_446b, b"81b43156c6a0f4e63dcc9e7c1e9dd54bcba38240"),
        socket(Graphics, 0x140_0000, 0x20_0000, PAIR, "85ts_5l.u8", 0x40fb_d259, b"6b8cbfc6232e04785fd232158b3f4d56fadb0c7d"),
        socket(Graphics, 0x140_0002, 0x20_0000, PAIR, "86ts_5h.u16", 0x186c_935f, b"0cab30c2ec4df3dc35b4c9de63d29bd0bc99afdb"),
        socket(Graphics, 0x180_0000, 0x20_0000, PAIR, "87ts_6l.u1", 0xc17d_c48a, b"4399bfc253fb1cd4ef1081d7350c73df3a0f7441"),
        socket(Graphics, 0x180_0002, 0x20_0000, PAIR, "88ts_6h.u2", 0xe4db_a5da, b"24db1e19f4df94ba3a22fba59e4fd065921db1c5"),
        socket(Graphics, 0x1c0_0000, 0x20_0000, PAIR, "89ts_7l.u19", 0xdab1_b2c5, b"114fd7717b97cdfd605ab7e2a354190c41ba4a82"),
        socket(Graphics, 0x1c0_0002, 0x20_0000, PAIR, "90ts_7h.u20", 0xaae6_96b3, b"9ac27365719c1700f647911dc324a0e2aacea172"),
        socket(Graphics, 0x200_0000, 0x20_0000, PAIR, "91ts_8l.u28", 0xe953_ace1, b"c6cdfd807a7a84b86378c3585aeb7c0cb066f8a1"),
        socket(Graphics, 0x200_0002, 0x20_0000, PAIR, "92ts_8h.u29", 0x9da3_b976, b"ce1e4eb93760749200ede45703412868ca29a5e7"),
        socket(Graphics, 0x240_0000, 0x20_0000, PAIR, "93ts_9l.u41", 0x2330_87fe, b"c4adb307ce11ef558fd23b299ce7f458de581446"),
        socket(Graphics, 0x240_0002, 0x20_0000, PAIR, "94ts_9h.u42", 0x9da8_31c7, b"42698697aa85df088745b2d37ec89b01adce700f"),
        socket(Graphics, 0x280_0000, 0x20_0000, PAIR, "95ts_10l.u58", 0x303a_5240, b"5816d1922e85bc27a2a13cdd183d9e67c7ddb2e1"),
        socket(Graphics, 0x280_0002, 0x20_0000, PAIR, "96ts_10h.u59", 0x2240_ebf6, b"b61f93a18dd9d94fb57d95745d4df2e41a0371ff"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "97ts_snd.u52", 0x9155_eca6, b"f0b4f68462d8a465c39815d3b7fd9818788132ae"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "tgm2.default.nv", 0x50e2_348c, b"d17d2739c97a1d93a95dcc9f11feb1f6f228729e"),
    ],
    ..RomSetDef::empty("tgm2")
};

/// Tetris The Absolute The Grand Master 2 Plus: another program and EEPROM.
#[rustfmt::skip]
pub const TGM2P: RomSetDef = RomSetDef {
    parent: Some("tgm2"),
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "2b.u21", 0x38bc_626c, b"783e8413b11f1fa08d331b09ef4ed63f62b87ead"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "1b.u22", 0x7599_fb19, b"3f7e81756470c173cc17a7e7dee91437571fd0c3"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "tgm2p.default.nv", 0xb232_8b40, b"e6cda4d6f4e91b9f78d2ca84a5eee6c3bd03fe02"),
    ],
    ..RomSetDef::empty("tgm2p")
};

/// Quiz de Idol! Hot Debut on PS4. No factory EEPROM is published.
#[rustfmt::skip]
pub const HOTDEBUT: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x180_0000, 0xff),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "2.u22", 0xc3b5_180b, b"615cc1fd99a1e4634b04bb92a3c41f914644e903"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "1.u23", 0x0b0d_0027, b"f62c487a725439af035d2904d453d3c2f7a5649b"),
        socket(Graphics, 0x000_0000, 0x40_0000, PAIR, "0l.u2", 0x15da_9983, b"a96dd048080b5bb5ce903b5f72b3c24e89e1bee3"),
        socket(Graphics, 0x000_0002, 0x40_0000, PAIR, "0h.u11", 0x76d7_b73f, b"0682d4155ad61cab958d55b85914c69120d7d6fc"),
        socket(Graphics, 0x080_0000, 0x40_0000, PAIR, "1l.u3", 0x76ea_3498, b"ab2fb4008cf1e2b48a81306386cdc463b3bb4783"),
        socket(Graphics, 0x080_0002, 0x40_0000, PAIR, "1h.u12", 0xa056_859f, b"5821cbb263059a32c5b599da666fb59929d6326a"),
        socket(Graphics, 0x100_0000, 0x40_0000, PAIR, "2l.u4", 0x9d2d_1bb1, b"33b41aa50be3040871b6dc6faee0bd99c5e46cd3"),
        socket(Graphics, 0x100_0002, 0x40_0000, PAIR, "2h.u13", 0xa775_3c4d, b"adb33de478064cc9255d1bb5c63acc5d8bfbb8eb"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "snd0.u10", 0xeef2_8aa7, b"d10d3f62a2e4c2a8e5fccece9c272f8ead50e5ed"),
    ],
    ..RomSetDef::empty("hotdebut")
};

/// A synthetic set for tests without media. Its only member is
/// [`diagnostic_program`]. The one tile has pen 1 on each dot.
pub const DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 128, 0x11),
        region(Samples, 4, 0),
        region(NvramDefault, 0x100, 0xa5),
    ],
    entries: &[socket(
        MainCpu,
        0,
        DIAGNOSTIC_LEN,
        LoadOp::Raw,
        "program",
        0x3aab_538a,
        b"5bdadc4609d97c4c621bb9a68dd9a16a01b414d7",
    )],
    ..RomSetDef::empty("psikyo_sh2_diag")
};

const DIAGNOSTIC_LEN: usize = 0x500;

/// Build the program of [`DIAGNOSTIC`].
///
/// It shows a square of 16 dots at the corner where the scan starts and
/// writes 5A to cell 5 of the EEPROM. After that it copies both longs of
/// the input port to the start of work RAM over and over. The first one is
/// also the colour of the square: red is player 1, green is player 2.
#[must_use]
pub fn diagnostic_program() -> Vec<u8> {
    const SERIAL: u32 = 0x0580_0004;
    let mut image = Vec::new();
    for long in [0x100_u32, 0x0610_0000, 0x100, 0x0610_0000] {
        image.extend(long.to_be_bytes());
    }
    image.resize(0x100, 0);
    let code: [u16; 31] = [
        // R8 to R11: table, input port, work RAM and colour of pen 1.
        0xd803, 0xd904, 0xda04, 0xdb05, 0xa00a, 9, 9, 9, // constants follow
        0, 0x200, 0x0580, 0, 0x0600, 0, 0x0304, 4, //
        // Store the longs of the table until an address is 0.
        0x6186, 0x2118, 0x8904, 0x6086, 0x2102, 0xaff9, 9, 9, //
        // Copy the port.
        0x6292, 0x2a22, 0x2b22, 0x5391, 0x1a31, 0xaff9, 9,
    ];
    image.extend(code.into_iter().flat_map(u16::to_be_bytes));
    image.resize(0x200, 0);

    let mut store = |address: u32, value: u32| {
        image.extend(address.to_be_bytes());
        image.extend(value.to_be_bytes());
    };
    for (address, value) in [
        // Widths and waits of the bus.
        (0xffff_ffe0, 0xa55a_0362),
        (0xffff_ffe4, 0xa55a_00d8),
        (0xffff_ffe8, 0xa55a_157f),
        (0xffff_ffec, 0xa55a_8458),
        // Object 0 at 0, 0 is the whole list and has its full size.
        (0x0300_0000, 0),
        (0x0300_0004, 0),
        (0x0300_0008, 0),
        (0x0300_3800, 0x4000_0000),
        (0x0305_0000, 0x0400_0400),
        (0x0305_ffe8, 0x0246_0007),
        (0x0305_fffc, 0x0800_0000),
    ] {
        store(address, value);
    }
    // Enable writes, then write the cell. Pins are select, clock and data.
    for (bits, count) in [(1 << 11 | 0x180, 12), (5 << 17 | 5 << 8 | 0x5a, 20)] {
        store(SERIAL, 0);
        for bit in (0..count).rev() {
            let pins: u32 = 0x80 | ((bits >> bit) & 1) << 5;
            store(SERIAL, pins << 24);
            store(SERIAL, (pins | 0x40) << 24);
        }
        store(SERIAL, 0x80 << 24);
        store(SERIAL, 0);
    }
    store(SERIAL, 0x80 << 24);
    image.resize(DIAGNOSTIC_LEN, 0);
    image
}
