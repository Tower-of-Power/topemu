// SPDX-License-Identifier: MPL-2.0
//! CP System II B-board socket inventories.
//!
//! ## Overview and socket map
//! These audit the standard two-board stack only. The A-board supplies the
//! Z80, `QSound` device and EEPROM.
//! No Phoenix conversion, single PCB, link adapter or alternate sound board
//! (including the MCU and OKI on `gigaman2`) is interchangeable with it.
//! `gigaman2`, `mvscjsing` and the `ssf2tb` family are absent for that reason.
//!
//! ## Behaviour and quirks
//! 1. The 4 MiB main aperture accepts 512 KiB swapped sockets. Each graphics
//!    bank has four parallel words, or eight byte-wide SIMM lanes on the
//!    boards that take SIMMs. Bank bases and capacities below are in MiB and
//!    KiB respectively. Preserve holes and explicit zero fills. \[1,2]
//! 2. Split the first 128 KiB sound program around the 32 KiB bank window.
//!    A second socket adds eight banks. PCM members are word-swapped,
//!    except on `ssf2` and `mpangu` and for the two byte lanes of a SIMM
//!    pair (`choko`, `jyangoku`). Keep the full DSP member separate. \[1,3]
//! 3. The 20-byte member of each revision is the battery-backed
//!    configuration of its cipher (top-arcade-cps2/src/cipher.rs). The
//!    remaining 12 bytes of its staging area are padding. Missing media never selects another
//!    program bus. The US clone replaces the main program, Z80 chain and
//!    security member, retaining graphics and samples. \[1,2]
//! 4. The digital Phoenix revisions replace the main program sockets that
//!    hold instructions and require their own opaque member. Shared graphics and samples
//!    retain the parent layout regardless of archive packaging. \[2]
//! 5. The modules below hold the other revisions, by kind of game. The
//!    CP System II boards of Mega Man: The Power Battle have no parent on
//!    this hardware. Their members are in the archive of the CP System
//!    board of the same game. \[2]
//!
//! ## Known unknowns
//! U-5641 covers empty sockets. Use erased high bytes outside populated
//! spans unless the recipe specifies a fill. U-5660 covers sample wiring.
//!
//! ## References
//! - \[1] docs/research/cps2/README.md:40-59,465-505 (single-source).
//! - \[2] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps2.cpp:641-646,4900-4916, plus the per-set ranges
//!   below (single-source labels, capacities, offsets, CRC-32 and SHA-1).
//! - \[3] Same revision, src/devices/sound/qsound.cpp:60-65,120-125 and
//!   src/mame/capcom/cps2.cpp:8650-8665,9272-9282 (single-source).

use super::{
    AudioCpu, BANKS, BYTE, DEVICE, DEVICE_LEN, EMPTY, Graphics, LoadOp, MainCpu, RegionId,
    RomEntry, RomRegion, RomSetDef, Samples, WORD,
};
use crate::romset::sha1;

mod brawlers;
mod darkstalkers;
mod puzzles;
mod shooters;
mod street_fighter;
mod versus;
pub use brawlers::*;
pub use darkstalkers::*;
pub use puzzles::*;
pub use shooters::*;
pub use street_fighter::*;
pub use versus::*;

const MIB: usize = 1 << 20;

const fn regions(graphics: usize, samples: usize) -> [RomRegion; 5] {
    [
        RomRegion {
            id: MainCpu,
            length: 4 * MIB,
            erased: 0xff,
        },
        RomRegion {
            id: Graphics,
            length: graphics * MIB,
            erased: 0xff,
        },
        RomRegion {
            id: AudioCpu,
            length: 0x5_0000,
            erased: 0xff,
        },
        RomRegion {
            id: Samples,
            length: samples * MIB,
            erased: 0xff,
        },
        RomRegion {
            id: RegionId::Key,
            length: 0x20,
            erased: 0,
        },
    ]
}

const fn chip(socket: RomEntry, name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    RomEntry {
        name,
        crc32,
        sha1: sha1(hash),
        ..socket
    }
}

const DSP: RomEntry = RomEntry {
    region: DEVICE,
    length: DEVICE_LEN,
    ..EMPTY
};

pub const QSOUND: RomSetDef = RomSetDef {
    regions: &[RomRegion {
        id: DEVICE,
        length: DEVICE_LEN,
        erased: 0,
    }],
    entries: &[chip(
        DSP,
        "dl-1425.bin",
        0xd6cf_5ef5,
        b"555f50fe5cdf127619da7d854c03f4a244a0c501",
    )],
    ..RomSetDef::empty("qsound")
};

const SECURITY: RomEntry = RomEntry {
    region: RegionId::Key,
    length: 20,
    ..EMPTY
};
const PHOENIX: RomEntry = chip(
    SECURITY,
    "phoenix.key",
    0x2cf7_72b0,
    b"eff33c65a4f3862c231f9e4d6fefa7b34398dbf2",
);
const Z80: RomEntry = RomEntry {
    region: AudioCpu,
    length: 0x8000,
    ..EMPTY
};
const EXTRA: RomEntry = RomEntry {
    region: AudioCpu,
    offset: 0x2_8000,
    length: 0x2_0000,
    ..EMPTY
};
const ZERO_LOW: RomEntry = RomEntry {
    length: 8 * MIB,
    op: LoadOp::Fill(0),
    ..EMPTY
};

const fn program(slot: usize) -> RomEntry {
    RomEntry {
        region: MainCpu,
        offset: slot * 0x8_0000,
        length: 0x8_0000,
        op: LoadOp::Word16Swap,
        ..EMPTY
    }
}

const fn words(base_mib: usize, lane: usize, kib: usize) -> RomEntry {
    RomEntry {
        offset: base_mib * MIB + lane * 2,
        length: kib * 1024,
        ..WORD
    }
}

const fn simm(lane: usize) -> RomEntry {
    RomEntry {
        offset: lane,
        length: 2 * MIB,
        ..BYTE
    }
}

const fn raw_pcm(slot: usize) -> RomEntry {
    RomEntry {
        region: Samples,
        offset: slot * 0x8_0000,
        length: 0x8_0000,
        ..EMPTY
    }
}

const fn pcm(slot: usize, mib: usize) -> RomEntry {
    RomEntry {
        region: Samples,
        offset: slot * mib * MIB,
        length: mib * MIB,
        op: LoadOp::Word16Swap,
        ..EMPTY
    }
}

const fn half_pcm(slot: usize) -> RomEntry {
    RomEntry {
        op: LoadOp::Word16Swap,
        ..raw_pcm(slot)
    }
}

const fn flat_pcm(slot: usize) -> RomEntry {
    RomEntry {
        offset: slot * MIB,
        length: MIB,
        ..raw_pcm(0)
    }
}

/// One byte lane of a pair of sample SIMMs.
const fn simm_pcm(op: LoadOp) -> RomEntry {
    RomEntry {
        length: 2 * MIB,
        op,
        ..raw_pcm(0)
    }
}

// [2] cps2.cpp:8632-8666.
#[rustfmt::skip]
pub static SSF2: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(12, 4),
    entries: &[
        chip(program(0), "ssfe-03b", 0xaf65_4792, b"a8e84154a639c036413f1423aaf2312a5affa55a"),
        chip(program(1), "ssfe.04", 0xb082_aa67, b"ca26b4bb1947cb30eaf6b61f606b859d18da4c4c"),
        chip(program(2), "ssfe.05", 0x02b9_c137, b"ba624441e1b4bfb67c71f6a116fe43539eaa4a15"),
        chip(program(3), "ssfe-06b", 0x1c8e_44a8, b"8febd060cb782e09dc6216bcaee202ed84f35338"),
        chip(program(4), "ssfe.07", 0x2409_001d, b"f532ebb2efbb8f8ba311d10ff897490352c87f97"),
        chip(SECURITY, "ssf2.key", 0xe469_ccbb, b"43d49107e96a4a14f1f25931ad3ae6065958150e"),
        chip(Z80, "ssf-01a", 0x71fc_dfc9, b"c816f47ce10b8e85504638ada9117ec26ddaab77"),
        BANKS,
        chip(raw_pcm(0), "ssf.q01", 0xa6f9_da5c, b"6d19f83a01bd25b838d5c2871f7964529d926c98"),
        chip(raw_pcm(1), "ssf.q02", 0x8c66_ae26, b"32a82aee6ed4480e5a990f9af161734c7c0a1403"),
        chip(raw_pcm(2), "ssf.q03", 0x695c_c2ca, b"c2675f0233608b76de528d2a6ef19846d1348060"),
        chip(raw_pcm(3), "ssf.q04", 0x9d9e_be32, b"9b26329370041374f1a90b479a172d2bc2801c4d"),
        chip(raw_pcm(4), "ssf.q05", 0x4770_e7b7, b"0e764f0befb9227b0b36508d8ca8ec9be31bcb05"),
        chip(raw_pcm(5), "ssf.q06", 0x4e79_c951, b"1144781d7dc57ef8a6458d982f5c91548ff59e27"),
        chip(raw_pcm(6), "ssf.q07", 0xcdd1_4313, b"ebe767a9d4b51dba4282fa0a36a546a88620dd59"),
        chip(raw_pcm(7), "ssf.q08", 0x6f5a_088c, b"6c0b4690479647a99d76335f174be8455b4ff118"),
        chip(words(0, 0, 2048), "ssf.13m", 0xcf94_d275, b"bf2a6d98a656d1cb5734da7836686242d3211137"),
        chip(words(0, 1, 2048), "ssf.15m", 0x5eb7_03af, b"4b302dbb66e8a5c2ad92798699391e981bada427"),
        chip(words(0, 2, 2048), "ssf.17m", 0xffa6_0e0f, b"b21b1c749a8241440879bf8e7cb33968ccef97e5"),
        chip(words(0, 3, 2048), "ssf.19m", 0x34e8_25c5, b"4d320fc96d1ef0b9928a8ce801734245a4c097a5"),
        chip(words(8, 0, 1024), "ssf.14m", 0xb7cc_32e7, b"0f4d26af338dab5dce5b7b34d32ad0c573434ace"),
        chip(words(8, 1, 1024), "ssf.16m", 0x8376_ad18, b"f4456833fb396e6501f4174c0fe5fd63ea40a188"),
        chip(words(8, 2, 1024), "ssf.18m", 0xf5b1_b336, b"4b060501e56b9d61294748da5387cdae5280ec4d"),
        chip(words(8, 3, 1024), "ssf.20m", 0x459d_5c6b, b"32b11ba7a12004aff810d719bff7508204c7b7c0"),
    ],
    ..RomSetDef::empty("ssf2")
};

// [2] cps2.cpp:11958-11992,12865. The US sound socket differs from the World parent.
#[rustfmt::skip]
pub static SSF2UD: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfud.03a", 0xfad5_daf8, b"5bed5d5af8dffc54d3b3371274a3905f46384f79"),
        chip(program(1), "ssfud.04a", 0x0d31_af65, b"7e903e18cb899627fedd8ad92594b75b5d8ee8fd"),
        chip(program(2), "ssfud.05", 0x75c6_51ef, b"8c6f60d3cf10d802190438c403a719bc30ccbeaa"),
        chip(program(3), "ssfud.06", 0x85c3_ec00, b"29ab3eccc5f9c0dd6bd19eaa83c72e1a1d44b320"),
        chip(program(4), "ssfud.07", 0x247e_2504, b"b2f13524fe7f75e69d2d8f2dd212340d75030149"),
        PHOENIX,
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2ud")
};

// [2] cps2.cpp:8704-8738.
#[rustfmt::skip]
pub static SSF2U: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfu.03a", 0x72f2_9c33, b"c24769ca9568d4f6847979929b2a059e57dae6b3"),
        chip(program(1), "ssfu.04a", 0x935c_ea44, b"1360254debf179919def1485b5758f529c94f65a"),
        chip(program(2), "ssfu.05", 0xa0ac_b28a, b"55c0c0ea9b9e6ef8d7c12f888cf42b6418bbf82e"),
        chip(program(3), "ssfu.06", 0x4741_3dcf, b"1a94e38ee899e6356ad22bde4f85e99dd3b6a934"),
        chip(program(4), "ssfu.07", 0xe606_6077, b"889e2cad30b16bfaf0c54f3a38d04dd02deac6f9"),
        chip(SECURITY, "ssf2u.key", 0x2f4f_8e9d, b"93f7570846b76464b2ec7d37a1ee1148ef1ce76e"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2u")
};

// [2] cps2.cpp:9248-9283.
#[rustfmt::skip]
pub static SSF2T: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "sfxe.03c", 0x2fa1_f396, b"2aa58309811f34901554b84396556630a22ce9bc"),
        chip(program(1), "sfxe.04a", 0xd0bc_29c6, b"d9f89bcd79cba26db2100a00dd7bd8ee6ecb75f3"),
        chip(program(2), "sfxe.05", 0x6522_2964, b"025bb708dc5b6365cc7fe60fc3f242511ad8f384"),
        chip(program(3), "sfxe.06a", 0x8fe9_f531, b"b5d9ed498f730fdb968992bdec33605db1a007f4"),
        chip(program(4), "sfxe.07", 0x8a7d_0cb6, b"27ea0cea73a93c27257bf2a170d1deaf938cc311"),
        chip(program(5), "sfxe.08", 0x74c2_4062, b"f3eca09e0544c6aa46b0c4bead2246ab1e9a97d9"),
        chip(program(6), "sfx.09", 0x642f_ae3f, b"746df99b826b9837bba267104132161153c1daff"),
        chip(SECURITY, "ssf2t.key", 0x524d_608e, b"fcd2b9a1a640a0dee4a674dc9cfb3975466f7757"),
        chip(Z80, "sfx.01", 0xb47b_8835, b"c8b2d50fe3a329bd0592ea160d505155d873dab1"),
        BANKS,
        chip(EXTRA, "sfx.02", 0x0022_633f, b"cab3afc79da53e3887eb1ccd1f4d19790728e6cd"),
        chip(pcm(0, 2), "sfx.11m", 0x9bdb_d476, b"a8520f77f30b97aae36408e0c4ca1ebbde1808a5"),
        chip(pcm(1, 2), "sfx.12m", 0xa05e_3aab, b"d4eb9cae66c74e956569fea8b815156fbd420f83"),
        chip(words(0, 0, 2048), "sfx.13m", 0xcf94_d275, b"bf2a6d98a656d1cb5734da7836686242d3211137"),
        chip(words(0, 1, 2048), "sfx.15m", 0x5eb7_03af, b"4b302dbb66e8a5c2ad92798699391e981bada427"),
        chip(words(0, 2, 2048), "sfx.17m", 0xffa6_0e0f, b"b21b1c749a8241440879bf8e7cb33968ccef97e5"),
        chip(words(0, 3, 2048), "sfx.19m", 0x34e8_25c5, b"4d320fc96d1ef0b9928a8ce801734245a4c097a5"),
        chip(words(8, 0, 1024), "sfx.14m", 0xb7cc_32e7, b"0f4d26af338dab5dce5b7b34d32ad0c573434ace"),
        chip(words(8, 1, 1024), "sfx.16m", 0x8376_ad18, b"f4456833fb396e6501f4174c0fe5fd63ea40a188"),
        chip(words(8, 2, 1024), "sfx.18m", 0xf5b1_b336, b"4b060501e56b9d61294748da5387cdae5280ec4d"),
        chip(words(8, 3, 1024), "sfx.20m", 0x459d_5c6b, b"32b11ba7a12004aff810d719bff7508204c7b7c0"),
        chip(words(12, 0, 1024), "sfx.21m", 0xe328_54af, b"1a5e11e9caa2b96108d89ae660ef1f6bcb469a74"),
        chip(words(12, 1, 1024), "sfx.23m", 0x760f_2927, b"491e28e14ee06821fc9e709efa7b91313bc0c2db"),
        chip(words(12, 2, 1024), "sfx.25m", 0x1ee9_0208, b"83df1d9953560edddc2951ea426d29fb014e6a8a"),
        chip(words(12, 3, 1024), "sfx.27m", 0xf814_400f, b"ad6921af36d0bd5dfb89b1fb53c3ca3fd92d7204"),
    ],
    ..RomSetDef::empty("ssf2t")
};

// [2] cps2.cpp:7115-7140.
#[rustfmt::skip]
pub static SFA: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "sfze.03d", 0xebf2_054d, b"6e7b9e4202b86ab237ea5634c98b71b82d812ef2"),
        chip(program(1), "sfz.04b", 0x8b73_b0e5, b"5318761f615c21395366b5333e75eaaa73ef2073"),
        chip(program(2), "sfz.05a", 0x0810_544d, b"5f39bda3e7b16508eb58e5a2e0cc58c09cf428ce"),
        chip(program(3), "sfz.06", 0x806e_8f38, b"b6d6912aa8f2f590335d7ff9a8214648e7131ebb"),
        chip(SECURITY, "sfa.key", 0x7c09_5631, b"aa54369b385435991ae884801228427a0d07cfc7"),
        chip(Z80, "sfz.01", 0xffff_ec7d, b"75b4aef001b72a0f571b51b2b97803facc1832dd"),
        BANKS,
        chip(EXTRA, "sfz.02", 0x45f4_6a08, b"e32dbd27b52ab708278045b5a829376e55a4ca81"),
        chip(pcm(0, 2), "sfz.11m", 0xc4b0_93cd, b"256526bb693a0b72443f047e060304c9b739acd1"),
        chip(pcm(1, 2), "sfz.12m", 0x8bdb_c4b4, b"0e21c9a75a17a7e7dfd8bb51098c2b9dc4c933ec"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "sfz.14m", 0x90fe_fdb3, b"5eb28c8de57acfeaefebdd01509c7d9ba5244705"),
        chip(words(8, 1, 2048), "sfz.16m", 0x5354_c948, b"07588f1ba6addc04fef3274c971174aaf3e632ab"),
        chip(words(8, 2, 2048), "sfz.18m", 0x41a1_e790, b"ce25dad542308691dbe9606b26279bbd59ea4b81"),
        chip(words(8, 3, 2048), "sfz.20m", 0xa549_df98, b"f054e95df650a891ef56da8bfb31cb2c945a9aed"),
    ],
    ..RomSetDef::empty("sfa")
};

// [2] cps2.cpp:7493-7523.
#[rustfmt::skip]
pub static SFA2: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(20, 4),
    entries: &[
        chip(program(0), "sz2e.03", 0x1061_e6bb, b"f9b05e5cbcb1dc874de6874b01058defd6e4c407"),
        chip(program(1), "sz2e.04", 0x22d1_7b26, b"2d7a9cedae1bb2b7cfb80d2bfcf24cb7738df0bf"),
        chip(program(2), "sz2.05", 0x4b44_2a7c, b"a0d7d229cff8efb2a253ff06270258b0b4d2761e"),
        chip(program(3), "sz2.06", 0x5b1d_49c0, b"f0a0c894c9cbe2b18e7f59058665949ee0025732"),
        chip(program(4), "sz2.07", 0x8e18_4246, b"c51f6480cfa1dcec6c4713fd38c7a27338c3fa65"),
        chip(program(5), "sz2.08", 0x0fe8_585d, b"0cd5369a5aa90c98d8dc1ff3342cd4d990631cff"),
        chip(SECURITY, "sfa2.key", 0x1578_dcb0, b"a8bc83b341f9ea2bcc18861419bd574d159c6fcc"),
        chip(Z80, "sz2.01a", 0x1bc3_23cf, b"83fbd6e9b327700dc9f1c59700b7385bc3705749"),
        BANKS,
        chip(EXTRA, "sz2.02a", 0xba6a_5013, b"7814f3e56b69529b9860dd61c3b1e8d700244b03"),
        chip(pcm(0, 2), "sz2.11m", 0xaa47_a601, b"a4d1ee89c84a3b9db06469bb66e85293b5aa9ac9"),
        chip(pcm(1, 2), "sz2.12m", 0x2237_bc53, b"96d5693047e4cf1ed10a8ee1905cea267a278e92"),
        chip(words(0, 0, 4096), "sz2.13m", 0x4d1f_1f22, b"659fb4305bcf0cbbbbec97ede6e68a8323b13308"),
        chip(words(0, 1, 4096), "sz2.15m", 0x19ce_a680, b"4cb88963a0fbcef191c8419b6379387c01b4c81e"),
        chip(words(0, 2, 4096), "sz2.17m", 0xe01b_4588, b"c2936608fd75ff6cd5fa94c6d6d6f0c77c44a450"),
        chip(words(0, 3, 4096), "sz2.19m", 0x0fee_da64, b"f5b350601437bd94b70d97feb23d791df19da6b3"),
        chip(words(16, 0, 1024), "sz2.14m", 0x0560_c6aa, b"f2bed3a8efef18052b51a7f0f6a888a18db813a1"),
        chip(words(16, 1, 1024), "sz2.16m", 0xae94_0f87, b"39ee26333abbe302ba76dced0196a2e6b3b1d02a"),
        chip(words(16, 2, 1024), "sz2.18m", 0x4bc3_c8bc, b"6256963c515bf56f39b6e559afefd653ead56c54"),
        chip(words(16, 3, 1024), "sz2.20m", 0x39e6_74c0, b"8e771a2d8c2accad0463bccd21d7b23af0c895a1"),
    ],
    ..RomSetDef::empty("sfa2")
};

// [2] cps2.cpp:7973-8005.
#[rustfmt::skip]
pub static SFA3: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "sz3e.03c", 0x9762_b206, b"fc4561ca990dd11ed2c5203540102078b721db2f"),
        chip(program(1), "sz3e.04c", 0x5ad3_f721, b"fec11cc5f63593f0181eb28ae85ad916686793eb"),
        chip(program(2), "sz3.05c", 0x57fd_0a40, b"bc2d5f4d57117bbf58b1adb088e00424ef489e92"),
        chip(program(3), "sz3.06c", 0xf630_5f8b, b"3fd1ebdbad96103aca604e950b488e52460a71ec"),
        chip(program(4), "sz3.07c", 0x6eab_0f6f, b"f8d093dda65cf4e8a3000dc1b96355bb03dcb495"),
        chip(program(5), "sz3.08c", 0x910c_4a3b, b"dbd41280f9b16ad6a5b8f12092549970349395f1"),
        chip(program(6), "sz3.09c", 0xb29e_5199, b"c6c215eb5aa37f678a9cafcbd8620969fb5ca12f"),
        chip(program(7), "sz3.10b", 0xdeb2_ff52, b"0aa4722aad68a04164946c78bf05752f947b4322"),
        chip(SECURITY, "sfa3.key", 0x54fa_39c6, b"a0d2f8e697a7a4201762cb02842581840b2a7f78"),
        chip(Z80, "sz3.01", 0xde81_0084, b"fd0b969b732921ed8b40c16fbfa30ee09c7a7cbd"),
        BANKS,
        chip(EXTRA, "sz3.02", 0x7244_5dc4, b"14fca7596ac45ba655016eef5b6120f9f9671c23"),
        chip(pcm(0, 4), "sz3.11m", 0x1c89_eed1, b"649a0b0a3eb72e2e69e9fb1ac51a58b70daa39f3"),
        chip(pcm(1, 4), "sz3.12m", 0xf392_b13a, b"fa04ce0370144a49bd1d5acd873eef87b0dc9d15"),
        chip(words(0, 0, 4096), "sz3.13m", 0x0f7a_60d9, b"c69e0ee22537312909dacc86d2e4be319d54e426"),
        chip(words(0, 1, 4096), "sz3.15m", 0x8e93_3741, b"f4ac4bfe830dc7df9fe4f680e4e0c053e7cbd8fe"),
        chip(words(0, 2, 4096), "sz3.17m", 0xd6e9_8147, b"37f331fbb1284db446faecade6f484f58c0e1b2a"),
        chip(words(0, 3, 4096), "sz3.19m", 0xf31a_728a, b"f14136564648f006c1b74afda78349f260524b5f"),
        chip(words(16, 0, 4096), "sz3.14m", 0x5ff9_8297, b"9e0ce43380b776c7a03872bafd4856f6fa60bda7"),
        chip(words(16, 1, 4096), "sz3.16m", 0x52b5_bdee, b"7918204dc457f7a146d8fb8cf7242dfed3109fd8"),
        chip(words(16, 2, 4096), "sz3.18m", 0x4063_1ed5, b"c18c56822b90a71ca5fbdf3440eb2671011f3d8f"),
        chip(words(16, 3, 4096), "sz3.20m", 0x7634_09b4, b"af60a5116c1ca9050366a35ea29128921867f3cc"),
    ],
    ..RomSetDef::empty("sfa3")
};

// [2] cps2.cpp:9640-9672.
#[rustfmt::skip]
pub static VSAV: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "vm3e.03d", 0xf596_2a8c, b"e37d48b78186c7c097894d6c17faf7c9333f61eb"),
        chip(program(1), "vm3e.04d", 0x21b4_0ea2, b"6790fa3e618850f518cbd470f44434a71be6f29f"),
        chip(program(2), "vm3.05a", 0x4118_e00f, b"94ce8abc5ff547667f4c6022d84d0ed4cd062d7e"),
        chip(program(3), "vm3.06a", 0x2f4f_d3a9, b"48549ff0121312ea4a18d0fa167a32f905c14c9f"),
        chip(program(4), "vm3.07b", 0xcbda_91b8, b"31b20aa92422384b1d7a4706ad4c01ea2bd0e0d1"),
        chip(program(5), "vm3.08a", 0x6ca4_7259, b"485d8f3a132ccb3f7930cae74de8662d2d44e412"),
        chip(program(6), "vm3.09b", 0xf4a3_39e3, b"abd101a55f7d9ddb8aba04fe8d3f0f5d2006c925"),
        chip(program(7), "vm3.10b", 0xfffb_b5b8, b"38aecb820bd1cbd17287848c3ffb013e1d464ddf"),
        chip(SECURITY, "vsav.key", 0xa6e3_b164, b"79fff0e29f32e1ba21bdcc57d96f2c8e2997a2d1"),
        chip(Z80, "vm3.01", 0xf778_769b, b"788ce1ad8a322179f634df9e62a31ad776b96762"),
        BANKS,
        chip(EXTRA, "vm3.02", 0xcc09_faa1, b"2962ef0ceaf7e7279de3c421ea998763330eb43e"),
        chip(pcm(0, 4), "vm3.11m", 0xe80e_956e, b"74181fca4b764fb3c56ceef2cb4c6fd6c18ec4b6"),
        chip(pcm(1, 4), "vm3.12m", 0x9cd7_1557, b"7059db25698a0b286314c5961c618f6d2e6f24a1"),
        chip(words(0, 0, 4096), "vm3.13m", 0xfd8a_11eb, b"21b9773959e17976ff46b75a6a405042836b2c5f"),
        chip(words(0, 1, 4096), "vm3.15m", 0xdd1e_7d4e, b"30476e061cdebdb1838b83f4ebd5efae12b7dbfb"),
        chip(words(0, 2, 4096), "vm3.17m", 0x6b89_445e, b"2abd489839d143c46e25f4fc3db476b70607dc03"),
        chip(words(0, 3, 4096), "vm3.19m", 0x3830_fdc7, b"ebd3f559c254d349e256c9feb3477f1ed7518206"),
        chip(words(16, 0, 4096), "vm3.14m", 0xc1a2_8e6c, b"012803af33174c0602649d2a2d84f6ee79f54ad2"),
        chip(words(16, 1, 4096), "vm3.16m", 0x194a_7304, b"a19a9a6fb829953b054dc5c3b0dc017f60d37928"),
        chip(words(16, 2, 4096), "vm3.18m", 0xdf9a_9f47, b"ce29ff00cf4b6fdd9b3b1ed87823534f1d364eab"),
        chip(words(16, 3, 4096), "vm3.20m", 0xc22f_c3d9, b"df7538c05b03a4ad94d369f8083799979e6fac42"),
    ],
    ..RomSetDef::empty("vsav")
};

// [2] cps2.cpp:5658-5691.
#[rustfmt::skip]
pub static MVSC: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "mvce.03a", 0x824e_4a90, b"5c79c166d988d8a75d9941f4ee6fa4d6476e55e1"),
        chip(program(1), "mvce.04a", 0x436c_5a4e, b"82f4586e888f2550c53bfdc93a53791a595e05bd"),
        chip(program(2), "mvc.05a", 0x2d8c_8e86, b"b07d640a734c5d336054ed05195786224c9a6cd4"),
        chip(program(3), "mvc.06a", 0x8528_e1f5, b"cd065c05268ab581b05676da544baf6af642acac"),
        chip(program(4), "mvc.07", 0xc3ba_a32b, b"d35589847e0753e869ffcd7c3abed925bfdb0fa2"),
        chip(program(5), "mvc.08", 0xbc00_2fcd, b"0b6735a071a9274f7ab25c743271fc30411fe819"),
        chip(program(6), "mvc.09", 0xc67b_26df, b"6e9969246c57269d7ba0992a5cc319c8910bf8a9"),
        chip(program(7), "mvc.10", 0x0fdd_1e26, b"5fa684d823b4f4eec61ed9e9b8938af5272ae1ed"),
        chip(SECURITY, "mvsc.key", 0x7e10_1e09, b"9d725a7c6bbc20e46f749eaec4bab15b0195077a"),
        chip(Z80, "mvc.01", 0x4162_9e95, b"36925c05b5fdcbe43283a882d021e5360c947061"),
        BANKS,
        chip(EXTRA, "mvc.02", 0x963a_bf6b, b"6b784870e338701cefabbbe4669984b5c4e8a9a5"),
        chip(pcm(0, 4), "mvc.11m", 0x850f_e663, b"81e519d05a08855f242ea2e17ee0859b449db895"),
        chip(pcm(1, 4), "mvc.12m", 0x7ccb_1896, b"74caadf3282fcc6acffb1bbe3734106f81124121"),
        chip(words(0, 0, 4096), "mvc.13m", 0xfa5f_74bc, b"79a619248938a85ce4f7794a704647b9cf564fbc"),
        chip(words(0, 1, 4096), "mvc.15m", 0x7193_8a8f, b"6982f7203458c1c46a1c1c13c0d0f2a5e109d271"),
        chip(words(0, 2, 4096), "mvc.17m", 0x9274_1d07, b"ddfd70eab7c983ab452194b1860059f8ad694459"),
        chip(words(0, 3, 4096), "mvc.19m", 0xbcb7_2fc6, b"46ab98dcdf6f5d611646a22a7355939ef5b2bbe5"),
        chip(words(16, 0, 4096), "mvc.14m", 0x7f1d_f4e4, b"ede92b31c1fe87f91b4fe74ac211f2fb5f863bc2"),
        chip(words(16, 1, 4096), "mvc.16m", 0x90bd_3203, b"ed83208c486ea0f407b7e5d16a8cf242a6f73774"),
        chip(words(16, 2, 4096), "mvc.18m", 0x67aa_f727, b"e0e69104e31d2c41e18c0d24e9ab962406a7ca9a"),
        chip(words(16, 3, 4096), "mvc.20m", 0x8b0b_ade8, b"c5732361bb4bf284c4d12a82ac2c5750b1f9d441"),
    ],
    ..RomSetDef::empty("mvsc")
};

// [2] cps2.cpp:10354-10385.
#[rustfmt::skip]
pub static XMVSF: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 4),
    entries: &[
        chip(program(0), "xvse.03f", 0xdb06_413f, b"c6d8aa1e43fc541e5b4e938258f27ab9ee30ca33"),
        chip(program(1), "xvse.04f", 0xef01_5aef, b"d3504cb8c38f720b1f4528157266db60c8c6c075"),
        chip(program(2), "xvs.05a", 0x7db6_025d, b"2d74f48f83f45359bfaca28ab686625766af12ee"),
        chip(program(3), "xvs.06a", 0xe8e2_c75c, b"929408cb5d98e95cec75ea58e4701b0cbdbcd016"),
        chip(program(4), "xvs.07", 0x08f0_abed, b"ef16c376232dba63b0b9bc3aa0640f9001ccb68a"),
        chip(program(5), "xvs.08", 0x8192_9675, b"19cf7afbc1daaefec40195e40ba74970f3906a1c"),
        chip(program(6), "xvs.09", 0x9641_f36b, b"dcba3482d1ba37ccfb30d402793ee063c6621aed"),
        chip(SECURITY, "xmvsf.key", 0xd5c0_7311, b"1b401ffc241436c4869486c174774b67e3bf3df8"),
        chip(Z80, "xvs.01", 0x3999_e93a, b"fefcff8a9a5c83df7655a16187cf9ba3e7efbb25"),
        BANKS,
        chip(EXTRA, "xvs.02", 0x101b_dee9, b"75920e88bf46fcd33a7957777a1d799818ffb0d6"),
        chip(pcm(0, 2), "xvs.11m", 0x9cad_cdbc, b"64d3bd53b04daec84c9af4aa3ff010867b3d306d"),
        chip(pcm(1, 2), "xvs.12m", 0x7b11_e460, b"a581c84acaaf0ce056841c15a6f36889e88be68d"),
        chip(words(0, 0, 4096), "xvs.13m", 0xf668_4efd, b"c0a2f3a9e82ab8b084a500aec71ac633e947328c"),
        chip(words(0, 1, 4096), "xvs.15m", 0x2910_9221, b"898b8f678fd03c462ce0d8eb7fb3441ef601085b"),
        chip(words(0, 2, 4096), "xvs.17m", 0x92db_3474, b"7b6f4c8ebfdac167b25f35029068b6253c141fe6"),
        chip(words(0, 3, 4096), "xvs.19m", 0x3733_473c, b"6579da7145c95b3ad00844a5fc8c2e22c23365e2"),
        chip(words(16, 0, 4096), "xvs.14m", 0xbcac_2e41, b"838ff24f7e8543a787a55a5d592c9517ce3b8b93"),
        chip(words(16, 1, 4096), "xvs.16m", 0xea04_a272, b"cd7c79037b5b4a39bef5156433e984dc4dc2c081"),
        chip(words(16, 2, 4096), "xvs.18m", 0xb0de_f86a, b"da3a6705ea7050fc5c2c10d33400ed67be9f455d"),
        chip(words(16, 3, 4096), "xvs.20m", 0x4b40_ff9f, b"9a981d442132efff09a27408d74646ba357c7357"),
    ],
    ..RomSetDef::empty("xmvsf")
};

// [2] cps2.cpp:5002-5034.
#[rustfmt::skip]
pub static MSH: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 4),
    entries: &[
        chip(program(0), "mshe.03e", 0xbd95_1414, b"5585bdd1484dc18c7630d689f60d91c068aafc97"),
        chip(program(1), "mshe.04e", 0x19dd_42f2, b"48bd3e4d2d7e9e07275bd9c00530719deb100090"),
        chip(program(2), "msh.05", 0x6a09_1b9e, b"7fa54e69e1a1ca348cb08d892d55023e9a3ff4cb"),
        chip(program(3), "msh.06b", 0x803e_3fa4, b"0acdeda65002521bf24130cbf06f9faa1dcef9e5"),
        chip(program(4), "msh.07a", 0xc45f_8e27, b"4d28e0782c31ce56e728ac6ef5edd10437f00637"),
        chip(program(5), "msh.08a", 0x9ca6_f12c, b"26ad682667b983b805e1f577426e5fca8ee3c82b"),
        chip(program(6), "msh.09a", 0x82ec_27af, b"caf76268063ba91d28e8af684d60c2d71f29b9b9"),
        chip(program(7), "msh.10b", 0x8d93_1196, b"983e62efcdb4c8db6bce6acf4f86acb9447b565d"),
        chip(SECURITY, "msh.key", 0xb494_368e, b"8efc561cec2bcc17902d27ed4e27b7d2b9eccdbc"),
        chip(Z80, "msh.01", 0xc976_e6f9, b"281025e5aaf97c0aeddc8bd0f737d092daadad9e"),
        BANKS,
        chip(EXTRA, "msh.02", 0xce67_d0d9, b"324226597cc5a11603f04085fef7715a314ecc05"),
        chip(pcm(0, 2), "msh.11m", 0x37ac_6d30, b"ec67421fbf4a08a686e76792cb35e9cbf04d022d"),
        chip(pcm(1, 2), "msh.12m", 0xde09_2570, b"a03d0df901f6ea79685eaed67db65bee14ec29c6"),
        chip(words(0, 0, 4096), "msh.13m", 0x09d1_4566, b"c96463654043f22da5e844c6da17aa9273dc3439"),
        chip(words(0, 1, 4096), "msh.15m", 0xee96_2057, b"24e359accb5f71a5863d7bad4088719fa547f88c"),
        chip(words(0, 2, 4096), "msh.17m", 0x604e_ce14, b"880fb62b33ba4cceb38635e4ec056fac11a3c70f"),
        chip(words(0, 3, 4096), "msh.19m", 0x94a7_31e8, b"1e784a3412e7361e3001494e1daf840ef8c20449"),
        chip(words(16, 0, 4096), "msh.14m", 0x4197_973e, b"93aeea1a480b5f452c8a40ae3fff956796b859fa"),
        chip(words(16, 1, 4096), "msh.16m", 0x438d_a4a0, b"ca93b14c3a570f9dd582efbb3f0536a92e535042"),
        chip(words(16, 2, 4096), "msh.18m", 0x4db9_2d94, b"f1b25ccc0627139ad5b287a8f2ab3b4a2fb8b8e4"),
        chip(words(16, 3, 4096), "msh.20m", 0xa2b0_c6c0, b"71016c01c1a706b73cf5b9ac7e384a030c6cf08d"),
    ],
    ..RomSetDef::empty("msh")
};

// [2] cps2.cpp:4044-4076.
#[rustfmt::skip]
pub static DSTLK: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(20, 4),
    entries: &[
        chip(program(0), "vame.03a", 0x004c_9cff, b"9cab8ab734b29abf321b47e46271dab549bf46df"),
        chip(program(1), "vame.04a", 0xae41_3ff2, b"e9b85ac04d6d1a57368c70aa24e3ab8a8d67409f"),
        chip(program(2), "vame.05a", 0x6067_8756, b"5d10829ad7522b5de3b318dd8cbf1b506ba4c2d4"),
        chip(program(3), "vame.06a", 0x9128_70b3, b"9c7620c7e25d236050411ba94fbc5b3b501970a3"),
        chip(program(4), "vame.07a", 0xdaba_e3e8, b"126f8433491db36649f5e1908bbe45eb123048e4"),
        chip(program(5), "vame.08a", 0x2c6e_3077, b"d8042312ec546e3e807e3ef0a14af9b4f716e415"),
        chip(program(6), "vame.09a", 0xf16d_b74b, b"7b7e31916a61e7fb35ec20849c6d22d74e169ec0"),
        chip(program(7), "vame.10a", 0x701e_2147, b"c0a0603e01fbed67a600b83902091c1073e2ed27"),
        chip(SECURITY, "dstlk.key", 0xcfa4_6dec, b"ce57b3d53557f04ac53dac97d67374c288d85866"),
        chip(Z80, "vam.01", 0x64b6_85d5, b"6c180e7420db754eca5cad17a40f5a64f5c3bd15"),
        BANKS,
        chip(EXTRA, "vam.02", 0xcf7c_97c7, b"109a4b56ecd59be9c3f5869de99d40619bdaef21"),
        chip(pcm(0, 2), "vam.11m", 0x4a39_deb2, b"7e63e615869958db66a4e52a0272afee5a10e446"),
        chip(pcm(1, 2), "vam.12m", 0x1a3e_5c03, b"c5a556e125d6c3d68da745b4d56cd7a851f2a23d"),
        chip(words(0, 0, 4096), "vam.13m", 0xc51b_af99, b"2fb6642908e542e404391eb17392f8270e87bf48"),
        chip(words(0, 1, 4096), "vam.15m", 0x3ce8_3c77, b"93369b23c6d7d834297434691bb047ee3dd9539c"),
        chip(words(0, 2, 4096), "vam.17m", 0x4f24_08e0, b"cd49c6b3c7e6470c6058f98ccc5210b052bb13e2"),
        chip(words(0, 3, 4096), "vam.19m", 0x9ff6_0250, b"d69ba4dc6bd37d003245f0cf3211d6e2623005b8"),
        chip(words(16, 0, 1024), "vam.14m", 0xbd87_243c, b"87b33aeb72514e1228ffc27ec6dd534f14882760"),
        chip(words(16, 1, 1024), "vam.16m", 0xafec_855f, b"cd117833b8d475489b90ff44b57e2c5cb1af3af5"),
        chip(words(16, 2, 1024), "vam.18m", 0x3a03_3625, b"294238f30cba5cf4f8f1de951d54c2077bd95de9"),
        chip(words(16, 3, 1024), "vam.20m", 0x2bff_6a89, b"8f4e131e5ce0af48fb89f98026d9f0356c7c301f"),
    ],
    ..RomSetDef::empty("dstlk")
};

// [2] cps2.cpp:2579-2606.
#[rustfmt::skip]
pub static AVSP: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "avpe.03d", 0x7743_34a9, b"f60b0e39139ea40e0b0ba97ed01d4a757ed65e1a"),
        chip(program(1), "avpe.04d", 0x7fa8_3769, b"930f02e4d35686e80fbdd673380c4b2bd784a9e5"),
        chip(program(2), "avp.05d", 0xfbfb_5d7a, b"5549bc9d780753bc9c10fba82588e5c3d4a2acb2"),
        chip(program(3), "avp.06", 0x190b_817f, b"9bcfc0a015ffba9cdac25b6270939a9690de5da7"),
        chip(SECURITY, "avsp.key", 0xe69f_a35b, b"ed0ca61eefe9ba136539300b5bbbc85676abd490"),
        chip(Z80, "avp.01", 0x2d3b_4220, b"2b2d04d4282550fa9f6e1ad8528f20d1f2ac02eb"),
        BANKS,
        chip(pcm(0, 2), "avp.11m", 0x8349_9817, b"e65b0ebd61ddc748842a9d4d92404b5305307623"),
        chip(pcm(1, 2), "avp.12m", 0xf411_0d49, b"f27538776cc1ba8213f19f98728ed8c02508d3ac"),
        chip(words(0, 0, 2048), "avp.13m", 0x8f8b_5ae4, b"457ce959aa5db3a003de7dda2b3799b2f1ae279b"),
        chip(words(0, 1, 2048), "avp.15m", 0xb002_80df, b"bc1291a4a222d410bc99b6f1ed392067d9c3999e"),
        chip(words(0, 2, 2048), "avp.17m", 0x9440_3195, b"efaad001527a5eba8f626aea9037ac6ef9a2c295"),
        chip(words(0, 3, 2048), "avp.19m", 0xe198_1245, b"809ccb7f10262e227d5e9d9f710e06f0e751f550"),
        chip(words(8, 0, 1024), "avp.14m", 0x3993_3b1e, b"911754d8930e0df71a3d929e4bc80f9efb9ad1ff"),
        chip(words(8, 1, 1024), "avp.16m", 0x8541_2860, b"25595161500eae9c9b329ca37a4b306ab8b96430"),
        chip(words(8, 2, 1024), "avp.18m", 0x2e2b_eb06, b"0de6bdca37a4ac05568b23cb071c66f51f737c08"),
        chip(words(8, 3, 1024), "avp.20m", 0xe479_8d1a, b"7c90a9b98eba9b26992d3d02875b64431b941c24"),
    ],
    ..RomSetDef::empty("avsp")
};

// [2] cps2.cpp:3523-3555.
#[rustfmt::skip]
pub static DDSOM: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(24, 4),
    entries: &[
        chip(program(0), "dd2e.03e", 0x4493_61af, b"14af2b35e6f43f92c9e071f1dc85b18cf73ecb35"),
        chip(program(1), "dd2e.04e", 0x5b70_52b6, b"8a5f069f450da939d0f02518751cd9815d621d81"),
        chip(program(2), "dd2e.05e", 0x788d_5f60, b"b8b42c11530a34c2878fb119c0a388e33067b66d"),
        chip(program(3), "dd2e.06e", 0xe080_7e1e, b"4b978f5f647fff84d456eb14c9fd202d9a276997"),
        chip(program(4), "dd2e.07", 0xbb77_7a02, b"4b2c65a9129fc2262b35be1c10d06f60f5108981"),
        chip(program(5), "dd2e.08", 0x3097_0890, b"fd366a9323230f6997006ab4cc216f9a97865ebe"),
        chip(program(6), "dd2e.09", 0x99e2_194d, b"cbcecdf5beeac3eac6c2c3fa395710e1b8347531"),
        chip(program(7), "dd2e.10", 0xe198_805e, b"37ae9d88d98c59337b657cfa6feb56e4f9cae95f"),
        chip(SECURITY, "ddsom.key", 0x541e_425d, b"9239f9ad7c2ed0d7d062da2db92b07104b5bb9a7"),
        chip(Z80, "dd2.01", 0x99d6_57e5, b"1528dd6b07a0e79951a35c0457c8a9c9770e9c78"),
        BANKS,
        chip(EXTRA, "dd2.02", 0x117a_3824, b"14f3a12170b601c5466c93af9d2f24e0b386b4e4"),
        chip(pcm(0, 2), "dd2.11m", 0x98d0_c325, b"7406e8d943d77c468eb418c4113261f4ab973bbf"),
        chip(pcm(1, 2), "dd2.12m", 0x5ea2_e7fa, b"0e6a9fd007f637adcb2226c902394f07de45e803"),
        chip(words(0, 0, 4096), "dd2.13m", 0xa46b_4e6e, b"fb90f42868c581c481b4ceff9f692753fb186b30"),
        chip(words(0, 1, 4096), "dd2.15m", 0xd5fc_50fc, b"bc692f17b18bb47a724cd5152377cd5ccd6e184a"),
        chip(words(0, 2, 4096), "dd2.17m", 0x837c_0867, b"3d6db290a8f76299a23543f0ccf6a7905e1088ac"),
        chip(words(0, 3, 4096), "dd2.19m", 0xbb0e_c21c, b"e43ccc1cf63ccd2b504cc9fd701af849a7321914"),
        chip(words(16, 0, 2048), "dd2.14m", 0x6d82_4ce2, b"0ccfe6c8a944937718e28a1a373b5822c7b7001b"),
        chip(words(16, 1, 2048), "dd2.16m", 0x7968_2ae5, b"ee84f4791c29ce9e2bae06ba3ec47ff4d2cd7054"),
        chip(words(16, 2, 2048), "dd2.18m", 0xacdd_d149, b"7f50de9b2d1cc733594c642be1804190519caffa"),
        chip(words(16, 3, 2048), "dd2.20m", 0x117f_b0c0, b"15c01fa1a71b6469b0e1bde0ce5835c5ff9d938c"),
    ],
    ..RomSetDef::empty("ddsom")
};

// [2] cps2.cpp:3163-3191.
#[rustfmt::skip]
pub static DDTOD: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(12, 4),
    entries: &[
        chip(program(0), "dade.03c", 0x8e73_533d, b"6eece222e562dd0c453d8dec188c9553c46dfe3c"),
        chip(program(1), "dade.04c", 0x00c2_e82e, b"fad4dcdac8d6ef04b71e987936bf27e3d93809fc"),
        chip(program(2), "dade.05c", 0xea99_6008, b"9f41679531e971e62483415c07ef4ee7489ff779"),
        chip(program(3), "dad.06a", 0x6225_495a, b"a9a02abb072e3482ac92d7aed8ce9a5bcf636bc0"),
        chip(program(4), "dad.07a", 0xb348_0ec3, b"a66f8dba67101fd71c2af4f3c3d71e55778a9f2c"),
        chip(SECURITY, "ddtod.key", 0x41df_ca41, b"d5fb970d54dff0ab085778530bae32791cb0f38e"),
        chip(Z80, "dad.01", 0x3f5e_2424, b"4aa744576bc6752c43a90a27a816ebd90076b248"),
        BANKS,
        chip(pcm(0, 2), "dad.11m", 0x0c49_9b67, b"a8ebd8a1cd6dece8344b7cb0439d85843fb97616"),
        chip(pcm(1, 2), "dad.12m", 0x2f0b_5a4e, b"8d1ebbb811aa469b0f0d29d719d2b9af28fb63a2"),
        chip(words(0, 0, 2048), "dad.13m", 0xda3c_b7d6, b"d59bb53d5f32889eb6eb7f8b1c8781948c97283d"),
        chip(words(0, 1, 2048), "dad.15m", 0x92b6_3172, b"9bed7dbbb17729f2ad3d318396f5335c0bd39937"),
        chip(words(0, 2, 2048), "dad.17m", 0xb987_57f5, b"3eead22e097906bf0e1e151cd0a9c75abc5a32d4"),
        chip(words(0, 3, 2048), "dad.19m", 0x8121_ce46, b"40c4dc969318d38f0c6d5401c9c64371f51aa12c"),
        chip(words(8, 0, 1024), "dad.14m", 0x837e_6f3f, b"c060183474fba0e82d765b9f282b84838550dff6"),
        chip(words(8, 1, 1024), "dad.16m", 0xf091_6bdb, b"9354d258dd26cbbf12c78ecfc277c357cbdb360e"),
        chip(words(8, 2, 1024), "dad.18m", 0xcef3_93ef, b"830b33c86cc24776d17ad65fa89a3b16c40446a1"),
        chip(words(8, 3, 1024), "dad.20m", 0x8953_fe9e, b"f4795beb006335d13e3934aa9760e775eb0bb950"),
    ],
    ..RomSetDef::empty("ddtod")
};

// [2] cps2.cpp:6488-6515.
#[rustfmt::skip]
pub static PROGEAR: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 8),
    entries: &[
        chip(program(0), "pgau.03", 0x343a_783e, b"7ba8ae041b062767bf64328adf22ef100c38cdfd"),
        chip(program(1), "pgau.04", 0x1620_8d79, b"c477de7f31df44144a60d10dc4d933f3a7c20722"),
        chip(SECURITY, "progear.key", 0x4673_6b17, b"3fd0cc78fad80210a7cf8b1150cba1e6121998dd"),
        chip(Z80, "pga.01", 0xbdbf_a992, b"7c5496c1daaea6a7ab95c0b25625d325ec3427cc"),
        BANKS,
        chip(pcm(0, 2), "pga-simm.05a", 0xc0aa_c80c, b"91784d35d4f7e113529bb5be6081b67094b150ea"),
        chip(pcm(1, 2), "pga-simm.05b", 0x37a6_5d86, b"374d562a4648734f82aa2ddb6d258e870896dd45"),
        chip(pcm(2, 2), "pga-simm.06a", 0xd3f1_e934, b"5dcea28c873d0d472f5b94e07d97cd77ace2b252"),
        chip(pcm(3, 2), "pga-simm.06b", 0x8b39_489a, b"fd790efaf37dc2c4c16f657941044e3e2d3c2711"),
        chip(simm(0), "pga-simm.01c", 0x452f_98b0, b"a10e615c32098f6d25becd466da8faa967523a7b"),
        chip(simm(1), "pga-simm.01d", 0x9e67_2092, b"fce0b8b43a1c069262f4e3e81c1a04621e232c88"),
        chip(simm(2), "pga-simm.01a", 0xae9d_dafe, b"afbb26fed6cd0cb5c0099a10d35aeb453318c14d"),
        chip(simm(3), "pga-simm.01b", 0x94d7_2d94, b"df6a3fe49c008f73b160eb6f2a44dc371ff73cba"),
        chip(simm(4), "pga-simm.03c", 0x48a1_886d, b"ebf44b42d784924e08a832a7e5f66a887bab244b"),
        chip(simm(5), "pga-simm.03d", 0x172d_7e37, b"0eaedd24cd3fa87b6f35fbd63078d40c493c92d0"),
        chip(simm(6), "pga-simm.03a", 0x9ee3_3d98, b"85d1bd31940e35ac8c732165020881a2d65cd6b1"),
        chip(simm(7), "pga-simm.03b", 0x848d_ee32, b"c591288e86ad1624d0fe66563808af9fac786e64"),
    ],
    ..RomSetDef::empty("progear")
};

// [2] cps2.cpp:11877-11904,12904. All eight graphics SIMMs and four PCM SIMMs are shared.
#[rustfmt::skip]
pub static PROGEARUD: RomSetDef = RomSetDef {
    parent: Some("progear"),
    entries: &[
        chip(program(0), "pgau_d.03", 0xba22_b9c5, b"3bacef465ad137b7d618ad7dbe4a0f29b3422a31"),
        chip(program(1), "pgau_d.04", 0xdf39_27ef, b"2869f3f7c1ae76e9b3ce5c66eed277ee8484aeba"),
        PHOENIX,
    ],
    ..RomSetDef::empty("progearud")
};

// [2] cps2.cpp:1985-2013.
#[rustfmt::skip]
pub static NINETEEN_XX: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "19xe.03b", 0x9bf9_d9b1, b"df32f2e6b3ebafd892368430d786a58e3614ef80"),
        chip(program(1), "19xe.04b", 0x9aa4_6476, b"dd677b87620198c22738e9f54105998a761298de"),
        chip(program(2), "19xe.05b", 0xa04a_2c5e, b"aff5a324daa4641bfdef486824127010e4b803f7"),
        chip(program(3), "19xe.06b", 0xf0a8_1c33, b"8c44ce3fe5f7bafb3087fd5d1217697fb965886f"),
        chip(program(4), "19x.07", 0x61c0_296c, b"9e225beccffd14bb53a32f8c0f2aef7f331dae30"),
        chip(SECURITY, "19xx.key", 0x6f5d_6406, b"f5d9b871de743da952fca33f059b4481e3eb6b89"),
        chip(Z80, "19x.01", 0xef55_195e, b"813f465f2d392f6abeadbf661c54cf51171fa006"),
        BANKS,
        chip(pcm(0, 2), "19x.11m", 0xd38b_eef3, b"134e961b926a97cca5e45d3558efb98f6f278e08"),
        chip(pcm(1, 2), "19x.12m", 0xd47c_96e2, b"3c1b5563f8e7ee1c450b3592fcb319e928caec3c"),
        chip(words(0, 0, 512), "19x.13m", 0x427a_eb18, b"901029b5423e4bda85f592735036c06b7d426680"),
        chip(words(0, 1, 512), "19x.15m", 0x63bd_bf54, b"9beb64ef0a8c92490848599d5d979bf42532609d"),
        chip(words(0, 2, 512), "19x.17m", 0x2dfe_18b5, b"8a44364d9af6b9e1664b44b9235dc172182c9eb8"),
        chip(words(0, 3, 512), "19x.19m", 0xcbef_9579, b"172413f220b242411218c7865e04014ec6417537"),
        chip(words(8, 0, 2048), "19x.14m", 0xe916_967c, b"3f937022166149a80585f91388de521055ca88ca"),
        chip(words(8, 1, 2048), "19x.16m", 0x6e75_f3db, b"4e1c8466eaa612102d0807d2e8bf1004e97476ea"),
        chip(words(8, 2, 2048), "19x.18m", 0x2213_e798, b"b1a9d5547f3f6c3ab59e8b761d224793c6ca33cb"),
        chip(words(8, 3, 2048), "19x.20m", 0xab9d_5b96, b"52b755da401fde90c13181b02ab33e5e4b2aa1f7"),
    ],
    ..RomSetDef::empty("19xx")
};

// [2] cps2.cpp:1901-1927.
#[rustfmt::skip]
pub static NINETEEN_44: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(20, 8),
    entries: &[
        chip(program(0), "nffe.03", 0x7544_b926, b"903d9ab45e05a2ab9d7efa074a7ee4ff2006d30a"),
        chip(program(1), "nffe.04", 0xdba1_c66e, b"4764e77d4da5d19d9acded27df1e1bcba06b0fcf"),
        chip(program(2), "nffe.05", 0xd78d_31d3, b"060c3defc87b0cce186df545427bd18687770815"),
        chip(SECURITY, "1944.key", 0x5f22_140e, b"e962f50359ea80ba484fe2915f2f642d792764b8"),
        chip(Z80, "nff.01", 0xd2e4_4318, b"33e45f6fe9fed098a4c072b8c39406aef1a949b2"),
        BANKS,
        chip(pcm(0, 4), "nff.11m", 0x243e_4e05, b"83281f7290ac105a3f9a7507cbc11317d45ba706"),
        chip(pcm(1, 4), "nff.12m", 0x4fcf_1600, b"36f18c5d92b79433bdf7088b29a244708929d48e"),
        chip(words(0, 0, 4096), "nff.13m", 0xc9fc_a741, b"1781d4fc18b6d6f79b7b39d9bcace750fb61a5cf"),
        chip(words(0, 1, 4096), "nff.15m", 0xf809_d898, b"a0b6af49e1780678d808c317b875161cedddb314"),
        chip(words(0, 2, 4096), "nff.17m", 0x15ba_4507, b"bed6a82bf1dc1aa501d4c2d098115a15e18d446a"),
        chip(words(0, 3, 4096), "nff.19m", 0x3dd4_1b8c, b"676078baad789e25f6e5a79de29672587be7ff00"),
        chip(words(16, 0, 1024), "nff.14m", 0x3fe3_a54b, b"0a8e5cae141d24fd8b3cb11796c44728b0acd69e"),
        chip(words(16, 1, 1024), "nff.16m", 0x565c_d231, b"0aecd433fb4ca2de1aca9fbb1e314fb1f6979321"),
        chip(words(16, 2, 1024), "nff.18m", 0x63ca_5988, b"30137fa77573c84bcc24570bccb7dba61ddb413c"),
        chip(words(16, 3, 1024), "nff.20m", 0x21eb_8f3b, b"efa69f19a958047dd91a294c88857ed3133fcbef"),
    ],
    ..RomSetDef::empty("1944")
};

// [2] cps2.cpp:4490-4512.
#[rustfmt::skip]
pub static GIGAWING: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 8),
    entries: &[
        chip(program(0), "ggwu.03", 0xac72_5eb2, b"a4be9fe537cdb47b37478c8397f6effe8a536233"),
        chip(program(1), "ggwu.04", 0x392f_4118, b"3bb0bd9503ef60892d5abd8640af524cf71da848"),
        chip(program(2), "ggw.05", 0x3239_d642, b"2fe3984c46a72aedb30a28e3db5af2612bdf0045"),
        chip(SECURITY, "gigawing.key", 0x5076_c26b, b"81a0aa6768a1e94aed25503ad8b3814bb23c41b5"),
        chip(Z80, "ggw.01", 0x4c63_51d5, b"cef81fb7c4b8cb2ef1f8f3c27982aefbcbe38160"),
        BANKS,
        chip(pcm(0, 4), "ggw.11m", 0xe172_acf5, b"d7b0963d66165f3607d887741c5e7ab952bcf2ff"),
        chip(pcm(1, 4), "ggw.12m", 0x4bee_4e8f, b"c440b5a38359ec3b8002f39690b79bf78703f5d0"),
        chip(words(0, 0, 4096), "ggw.13m", 0x1055_30a4, b"3be06c032985ea6bd3805d73a407bf748385087b"),
        chip(words(0, 1, 4096), "ggw.15m", 0x9e77_4ab9, b"adea1e844f3d9ccd5ad116ff8277f16a96e68d76"),
        chip(words(0, 2, 4096), "ggw.17m", 0x466e_0ba4, b"9563455b95d36fafe508290659088b153539cfdf"),
        chip(words(0, 3, 4096), "ggw.19m", 0x840c_8dea, b"ea04afce17f00b45d3d2cd5140d0dd7ab4bccc00"),
    ],
    ..RomSetDef::empty("gigawing")
};

// [2] cps2.cpp:8506-8529.
#[rustfmt::skip]
pub static SPF2T: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(12, 4),
    entries: &[
        chip(program(0), "pzfe.03", 0x2af5_1954, b"51f8797918391e772cf3cc27074ed6ca419806bd"),
        chip(program(1), "pzf.04", 0xb806_49e2, b"5bfccd656aea7ff82e9a20bb5856f4ab99b5a007"),
        chip(SECURITY, "spf2t.key", 0x4c4d_c7e3, b"db4f257f6006b2f3cfa7cc70917228d639324513"),
        chip(Z80, "pzf.01", 0x600f_b2a3, b"1fab1c2a23bf6ad8309d29ddbbc29435a8aeea13"),
        BANKS,
        chip(EXTRA, "pzf.02", 0x4960_76e0, b"1ee4e135140afd0e8e03231e570cd77d140f6367"),
        chip(pcm(0, 2), "pzf.11m", 0x7844_2743, b"b61190bb586871de6d54af580e3e1d9cc0de0acb"),
        chip(pcm(1, 2), "pzf.12m", 0x399d_2c7b, b"e849dea97b8d16540415c0d9bbc4f9f4eb755ec4"),
        ZERO_LOW,
        chip(words(8, 0, 1024), "pzf.14m", 0x2d48_81cb, b"fd3baa183c25bed153b19c251980e2fb761600e2"),
        chip(words(8, 1, 1024), "pzf.16m", 0x4b0f_d1be, b"377aafdcdb7a866b1c8487670e3598d8197976e4"),
        chip(words(8, 2, 1024), "pzf.18m", 0xe43a_ac33, b"d041e0688c3807d3363861a7f216de43b34d846c"),
        chip(words(8, 3, 1024), "pzf.20m", 0x7f53_6ff1, b"905b9d62ef7bef47297c7f4a4dd697aed6df38a5"),
    ],
    ..RomSetDef::empty("spf2t")
};
