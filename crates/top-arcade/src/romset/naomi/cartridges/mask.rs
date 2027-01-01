// SPDX-License-Identifier: MPL-2.0
//! Games on the mask ROM board with a `315-5881` and the standard controls.
//!
//! The files of every set were compared with these sizes and hashes
//! (`observed`). The rest is `single-source`, from the catalogue that the parent
//! module names as \[1]. The line of each ROM list and title is at its set.
//!
//! # Known unknowns
//!
//! - The PCB number of each cartridge. The sockets and the address map are those
//!   of the `171-7919A`.
//! - U-5847: the serial memory image is a generic one.

use super::{
    CartridgeSet, CipherChip, SERIAL, cart_m2_region, cart_serial_region, data, program,
    program_2m, repeated,
};
use crate::{
    GameDef,
    romset::{RomEntry, RomSetDef, naomi::DRIVER},
};

/// Toy Fighter (\[1] `:5851`, `:11693`). `840-0011`.
#[rustfmt::skip]
pub const TOYFIGHT: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-0257-COM", key: 0x2802_ca85 }),
    game: GameDef {
        title: "Toy Fighter",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(10), cart_serial_region()],
            entries: &[
                program("epr-22035.ic22", 0xdbc7_6493, b"a9772bdb62610a39adf2b9f397781bcddda3e635"),
                data("mpr-22025.ic1", 1, 0x3023_7202, b"e229a7671b3a34b26a461716bd7b437da100e1c8"),
                data("mpr-22026.ic2", 2, 0xf28e_71ff, b"019425fcf234beca2b586de5235cf9f171563533"),
                data("mpr-22027.ic3", 3, 0x1a84_632d, b"f3880f21399c6713c48c710c06d0344a0a28f026"),
                data("mpr-22028.ic4", 4, 0x2b34_ccba, b"76c39ea19c3be1d9a9ce9e67035be7543b71ff26"),
                data("mpr-22029.ic5", 5, 0x8162_953a, b"15c9e10080a5f2e70c31b9b89a256050a1aed4e9"),
                data("mpr-22030.ic6", 6, 0x5bf5_fed6, b"6c8eedb177aa49aee9a8b090f2e5f96644416c6c"),
                data("mpr-22031.ic7", 7, 0xee7c_40cc, b"b9d92ef5bae0e932ec8769a30ebd841a263d3e2a"),
                data("mpr-22032.ic8", 8, 0x3c48_c9ba, b"00be199b23040f8e81db2ec489ba98cbf615652c"),
                data("mpr-22033.ic9", 9, 0x5fe5_586e, b"3ff41ae1f81469597684faadd88e62b5e0634352"),
                data("mpr-22034.ic10", 10, 0x3aa5_ce5e, b"f00a906235e4522d6fc2ac771324114346875314"),
                SERIAL,
            ],
            ..RomSetDef::empty("toyfight")
        },
    },
};

/// Virtua Tennis / Power Smash (\[1] `:7267`, `:11696`). `840-0015`.
#[rustfmt::skip]
pub const VTENNIS: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-0263-COM", key: 0x2803_eb15 }),
    game: GameDef {
        title: "Virtua Tennis / Power Smash",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(11), cart_serial_region()],
            entries: &[
                program("epr-22927.ic22", 0x8978_1723, b"cf644aa66abcec6964d77485a0292f11ba80dd0d"),
                data("mpr-22916.ic1", 1, 0x9038_73e5, b"09af791bc02cca0e2dc72187679830ed9f4fc772"),
                data("mpr-22917.ic2", 2, 0x5f02_0fa6, b"bd2519be8c88ff34cf2fd2b17271d2b41b64ce9f"),
                data("mpr-22918.ic3", 3, 0x3c3b_f533, b"db43ca9332e76b968b9b388b4824b768f82b9859"),
                data("mpr-22919.ic4", 4, 0x3d8d_d003, b"91f494b06b9977215ab726a2499b5855d4d49e81"),
                data("mpr-22920.ic5", 5, 0xefd7_81d4, b"ced5a8dc8ff7677b3cac2a4fae04670c46cc96af"),
                data("mpr-22921.ic6", 6, 0x79e7_5be1, b"82318613c947907e01bbe50569b05ef24789d7c9"),
                data("mpr-22922.ic7", 7, 0x44bd_3883, b"5c595d903d8865bf8bf3aafb1f527bff232718ed"),
                data("mpr-22923.ic8", 8, 0x9ebd_f0f8, b"f1b688bda387fc00c70cb6a0c374c6c13926c138"),
                data("mpr-22924.ic9", 9, 0xecde_9d57, b"1fbe7fdf66a56f4f1765baf113dff95142bfd114"),
                data("mpr-22925.ic10", 10, 0x8105_7e42, b"d41137ae28c64dbdb50150db8cf25851bc0709c4"),
                data("mpr-22926.ic11", 11, 0x57ee_c89d, b"dd8f9a9155e51ee5260f559449fb0ea245077952"),
                SERIAL,
            ],
            ..RomSetDef::empty("vtennis")
        },
    },
};

const SGTETRIS_PROGRAM: RomEntry = program_2m(
    "epr-22909.ic22",
    0x486b_2fdf,
    b"da54fec42b7ac16f73b2b9f166b9b2ab45426fd7",
);

/// Sega Tetris (\[1] `:6269`, `:11699`). `840-0018`.
#[rustfmt::skip]
pub const SGTETRIS: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-0268-COM", key: 0x2808_ae51 }),
    game: GameDef {
        title: "Sega Tetris",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(6), cart_serial_region()],
            entries: &[
                SGTETRIS_PROGRAM,
                repeated(SGTETRIS_PROGRAM),
                data("mpr-22910.ic1", 1, 0x7968_b67e, b"4a83c22a30b3a3ce7d7167f703a11b78d3f6cea6"),
                data("mpr-22911.ic2", 2, 0x4014_aa6a, b"86a9bd852c9fff70c0b902b7014c136a1d82e9a4"),
                data("mpr-22912.ic3", 3, 0x6766_7a56, b"89f3cab6c5db2f6ecac4e6a0dee085fa39cb5cbb"),
                data("mpr-22913.ic4", 4, 0x1fbd_c41a, b"eb8b9577b7677b9e9aec05ae950dee516ae15bf5"),
                data("mpr-22914.ic5", 5, 0x7784_4b60, b"65d71febb8a160d00778ac7b53e082253cad9834"),
                data("mpr-22915.ic6", 6, 0xe481_48ac, b"c1273353eeaf9bb6b185f133281d7d04271bc895"),
                SERIAL,
            ],
            ..RomSetDef::empty("sgtetris")
        },
    },
};

/// Samba De Amigo (Rev B) (\[1] `:6666`, `:11702`). `840-0020`.
#[rustfmt::skip]
pub const SAMBA: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-0270-COM", key: 0x280a_8b5d }),
    game: GameDef {
        title: "Samba De Amigo (Rev B)",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(16), cart_serial_region()],
            entries: &[
                program("epr-22966b.ic22", 0x8931_16b8, b"35cb4f40690ff21af5ab7cc5adbc53228d6fb0b3"),
                data("mpr-22950.ic1", 1, 0x16de_e15c, b"b46849e492756ff406bf8956303472255fcf55a5"),
                data("mpr-22951.ic2", 2, 0xf509_496f, b"41281576f7d58c8ede9c0a89bfd46a98d5b97033"),
                data("mpr-22952.ic3", 3, 0xfb9b_3ef0, b"e9d44b673c273e97445a12186496a0594e291542"),
                data("mpr-22953.ic4", 4, 0x0720_7ce0, b"b802bb4e78f3737a4e333f819b9a4e0249037288"),
                data("mpr-22954.ic5", 5, 0xc8e7_97d1, b"fadbd1e24882787634229003245293ce79ba2617"),
                data("mpr-22955.ic6", 6, 0x064e_f007, b"8325f9aa537ce329e71dce2b588a3d4fc176c37b"),
                data("mpr-22956.ic7", 7, 0xfe8f_2964, b"3a33162f797cd93b7dbb313b531215e340719110"),
                data("mpr-22957.ic8", 8, 0x7484_2c01, b"b02884925270edb66831ab502a0aa2f9430adc9f"),
                data("mpr-22958.ic9", 9, 0xb1ea_d447, b"06b848eb7f592763768050a1ae82b4cac9499684"),
                data("mpr-22959.ic10", 10, 0xd32d_7983, b"86a9e5eae4598b6998f0ea578d6152e66c1a0df1"),
                data("mpr-22960.ic11", 11, 0x6c3b_228e, b"782c0fda106222be75b1973586c8bf78fd2186e7"),
                data("mpr-22961.ic12s", 12, 0xd6d2_6a8d, b"7d416f8ac9fbbeb9bfe217ccc8eccf1644511110"),
                data("mpr-22962.ic13s", 13, 0xc2f4_1101, b"0bf87cbffb7d6a5ab32543cef56c9759f475419a"),
                data("mpr-22963.ic14s", 14, 0xa53e_9919, b"d81eb79bc706f85ebfbc56a9b2889ae62d629e8e"),
                data("mpr-22964.ic15s", 15, 0xf581_d5a3, b"8cf769f5b0a48951246bb60e9cf58232bcee7bc8"),
                data("mpr-22965.ic16s", 16, 0x8f7b_fa8a, b"19f137b1552978d232785c4408805b71835585c6"),
                SERIAL,
            ],
            ..RomSetDef::empty("samba")
        },
    },
};

/// Cyber Troopers Virtual-On: Oratorio Tangram M.S.B.S. ver 5.66 2000 Edition (\[1] `:8334`, `:11716`). `840-0028`.
#[rustfmt::skip]
pub const VONOT: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-0279-COM", key: 0x2801_0715 }),
    game: GameDef {
        title: "Cyber Troopers Virtual-On: Oratorio Tangram M.S.B.S. ver 5.66 2000 Edition",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(13), cart_serial_region()],
            entries: &[
                program("epr-23198.ic22", 0x9852_eda2, b"71ded8cbdf567afeff30bd593071ce3b7d84a260"),
                data("mpr-23182.ic1", 1, 0xc4fc_1d45, b"cfeff71ac1cccf274f00731fe1ffc182fb85f7a6"),
                data("mpr-23183.ic2", 2, 0xb17f_9924, b"a9aa9f10b76964042b337b25430acff072aaa7c7"),
                data("mpr-23184.ic3", 3, 0x575f_73e8, b"fe6ffeab120ad788bd692b33eca1cf22db881ac3"),
                data("mpr-23185.ic4", 4, 0x0004_ef34, b"926de996549421a5835f3c8c0895a07978519215"),
                data("mpr-23186.ic5", 5, 0x554e_ea29, b"c82c24270dee0dd7309b117e1632827ca314615d"),
                data("mpr-23187.ic6", 6, 0xb74a_e1c5, b"003fadbaa03cf43757b686f316d1104d26ae9ce8"),
                data("mpr-23188.ic7", 7, 0x9f2a_88af, b"b1caf9cbf026ee6d0f12ab66cddf120e7ba9884c"),
                data("mpr-23189.ic8", 8, 0x8301_4196, b"cc4801534e0f0e649fc3f368af4bd3ac01288732"),
                data("mpr-23190.ic9", 9, 0x2fde_8ecf, b"6da95fb04f141f2c45564460c49834bb945fb1af"),
                data("mpr-23191.ic10", 10, 0x92f0_45e5, b"70f741e55a47682725c7d6dcdd0e60982187fc87"),
                data("mpr-23192.ic11", 11, 0x9e70_8834, b"2f454688ea5b8b041bbfffaa12047afad01d020f"),
                data("mpr-23193.ic12s", 12, 0xc86a_5b9b, b"4b8dda85003289e1464e12c3abf449bb8df20e3a"),
                data("mpr-23194.ic13s", 13, 0x5ade_a0bd, b"f8614ba83d5f61556c3db1a1796a02ed2c51ce2a"),
                SERIAL,
            ],
            ..RomSetDef::empty("vonot")
        },
    },
};

/// Slashout (\[1] `:6316`, `:11727`). `840-0041`.
#[rustfmt::skip]
pub const SLASHO: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-0286-COM", key: 0x281a_66ca }),
    game: GameDef {
        title: "Slashout",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(17), cart_serial_region()],
            entries: &[
                program("epr-23341.ic22", 0x477f_a123, b"d2474766dcd0b0e5fe317a858534829eb1c26789"),
                data("mpr-23324.ic1", 1, 0x8624_493a, b"4fe940a889619f2a75c45e15efb2b8ed9020bc55"),
                data("mpr-23325.ic2", 2, 0xf952_d0d4, b"4b5403b98bf977c1e3a045619e1eddb4e4ab69c7"),
                data("mpr-23326.ic3", 3, 0x6c5c_e16e, b"110b5d536557ab6610a7c32db2e6e46901da9579"),
                data("mpr-23327.ic4", 4, 0x1b3d_02a0, b"3e02a0cb3d945e5d6cea03236d6571d45a7afd51"),
                data("mpr-23328.ic5", 5, 0x5005_3662, b"3ced87ee533fd7a32d64c41f1fcbde9c648ab188"),
                data("mpr-23329.ic6", 6, 0x9614_8e80, b"c0f30556395edb9a7558006e89d6adc2f6bdc048"),
                data("mpr-23330.ic7", 7, 0x15f2_f9a1, b"9cea71b6f6466ccd840218f5dcb09ea7525208d8"),
                data("mpr-23331.ic8", 8, 0xa084_ab51, b"1f5c863012004bbeefc82b172a92011a175428a6"),
                data("mpr-23332.ic9", 9, 0x5053_9e17, b"38ec16a868c892e177fbb45be563e1b649956550"),
                data("mpr-23333.ic10", 10, 0x2989_1831, b"f318bca11ac5eb24b32d5b910a596280221a44ab"),
                data("mpr-23334.ic11", 11, 0xc1ad_0614, b"e38ff316da889eb029d0a9348f6b2284f3a36f29"),
                data("mpr-23335.ic12s", 12, 0xfaeb_25ed, b"623f3f78c94ba44e77491c18a6521a19b1101a67"),
                data("mpr-23336.ic13s", 13, 0x6358_9d0f, b"53770cc1268892e8cdb76b6edf2fb39e8b605554"),
                data("mpr-23337.ic14s", 14, 0x2bc4_6263, b"38ec579768ac37ed3ad21911b1970241906af8ea"),
                data("mpr-23338.ic15s", 15, 0x323e_4db2, b"c5484589c1613110faef6cf8b8f4def8867a8226"),
                data("mpr-23339.ic16s", 16, 0xfd8c_2736, b"34ae1a4e35b4aac6666719fb4fc0959bd64ff3d6"),
                data("mpr-23340.ic17s", 17, 0x0016_04f8, b"615ec027d383d44d4aadb1175be6320e4139d7d1"),
                SERIAL,
            ],
            ..RomSetDef::empty("slasho")
        },
    },
};

/// Cosmic Smash (Rev A) (\[1] `:4004`, `:11731`). `840-0044`.
#[rustfmt::skip]
pub const CSMASH: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-0289-COM", key: 0x2810_3347 }),
    game: GameDef {
        title: "Cosmic Smash (Rev A)",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(8), cart_serial_region()],
            entries: &[
                program("epr-23428a.ic22", 0xd628_dbce, b"91ec1296ead572a64c37f8ac2c1a96742f19d50b"),
                data("mpr-23420.ic1", 1, 0x9d59_91f2, b"c75871db314b01935d1daaacf1a762e73e5fd411"),
                data("mpr-23421.ic2", 2, 0x6c35_1db3, b"cdd601321a38fc34152517abdc473b73a4c6f630"),
                data("mpr-23422.ic3", 3, 0xa1d4_bd29, b"6c446fd1819f55412351f15cf57b769c0c56c1db"),
                data("mpr-23423.ic4", 4, 0x08cb_f373, b"0d9a593f5cc5d632d85d7253c135eef2e8e01598"),
                data("mpr-23424.ic5", 5, 0xf440_4000, b"e49d941e47e63bb7f3fddc3c3d2c1653611914ee"),
                data("mpr-23425.ic6", 6, 0x47f5_1da2, b"af5ecd460114caed3a00157ffd3a2df0fbf348c0"),
                data("mpr-23426.ic7", 7, 0x7f91_b13f, b"2d534f77291ebfedc011bf0e803a1b9243fb477f"),
                data("mpr-23427.ic8", 8, 0x5851_d525, b"1cb1073542d75a3bcc0d363ed31d49bcaf1fd494"),
                SERIAL,
            ],
            ..RomSetDef::empty("csmash")
        },
    },
};

/// Spawn: In the Demon's Hand (Rev B) (\[1] `:6905`, `:11839`). `841-0005`.
#[rustfmt::skip]
pub const SPAWN: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-5051-COM", key: 0x0007_8d01 }),
    game: GameDef {
        title: "Spawn: In the Demon's Hand (Rev B)",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(10), cart_serial_region()],
            entries: &[
                program("epr-22977b.ic22", 0x814f_f5d1, b"5a0a9e55878927f98750000eb7d9391cbecfe21d"),
                data("mpr-22967.ic1", 1, 0x78c7_d914, b"0a000e396f9a83c2c777cfb61212a82ec17417ba"),
                data("mpr-22968.ic2", 2, 0x8c4a_e1bb, b"a91934a01d306c8fd8f987b3013f33aec028de70"),
                data("mpr-22969.ic3", 3, 0x2928_627c, b"146844edd22b0caf00b40f7635c8753d5758e958"),
                data("mpr-22970.ic4", 4, 0x12e2_7ffd, b"d09096cd1ff9218cd849bfe05b34ec4d642e1663"),
                data("mpr-22971.ic5", 5, 0x993d_2bce, b"f04e484704dbddbbff0f36ac5a019fbdde56d402"),
                data("mpr-22972.ic6", 6, 0xe0f7_5067, b"741ebef9e7ae6e5207f1819c3eea80491b934c63"),
                data("mpr-22973.ic7", 7, 0x6984_98ca, b"b3691409cbf644b8acea01abaebf7b2dea4dd4f7"),
                data("mpr-22974.ic8", 8, 0x2098_3c51, b"f7321abf8bf5f2a7329c98174e5cf9b1ebf596b2"),
                data("mpr-22975.ic9", 9, 0x0d3c_70d1, b"22920bc5fd1dda760b5cb17482e9181be899bc08"),
                data("mpr-22976.ic10", 10, 0x092d_8063, b"14fafd3f4c4f2b37172453d1c815fb9b8f4814f4"),
                SERIAL,
            ],
            ..RomSetDef::empty("spawn")
        },
    },
};

/// Puyo Puyo Da! (Japan) (\[1] `:8217`, `:11840`). `841-0006`.
#[rustfmt::skip]
pub const PUYODA: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-5052-COM", key: 0x000a_cd40 }),
    game: GameDef {
        title: "Puyo Puyo Da! (Japan)",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(20), cart_serial_region()],
            entries: &[
                program("epr-22206.ic22", 0x3882_dd01, b"9c287b531d0adfd9ecb10d5bf71a7b0f17454c21"),
                data("mpr-22186.ic1", 1, 0x30b1_a1d6, b"73914c53a030b496e854b4c1fa454153bb025217"),
                data("mpr-22187.ic2", 2, 0x0eae_60e5, b"c695c07000310089aa79b525fbe36015c5526165"),
                data("mpr-22188.ic3", 3, 0x2e65_1f16, b"b4ef7a90ade379cb3f7d4c64faedb25032465c25"),
                data("mpr-22189.ic4", 4, 0x69ec_44fc, b"052e5e14ce433cddfae4a8b9b7c179c6266e9c1c"),
                data("mpr-22190.ic5", 5, 0xd86b_ef21, b"8c822438cf81023d83985d6800e7e3884f5c6a55"),
                data("mpr-22191.ic6", 6, 0xb523_64cd, b"cc1ca522e6d0085a9bdf286e88aacb2041669daf"),
                data("mpr-22192.ic7", 7, 0x08f0_9148, b"c6a248199823f281cb9a9ac8080ebcae331d7e6f"),
                data("mpr-22193.ic8", 8, 0xbe5f_58a8, b"0d9f61182878540596909b2559158e03ffbd75c8"),
                data("mpr-22194.ic9", 9, 0x2d03_70fd, b"f52587d6c2c06e2d872375f4ab0f0a9e11e932c3"),
                data("mpr-22195.ic10", 10, 0xccc8_bb28, b"d4769c9c8e4c1cdda53f8cb08b57f77c58d27c6f"),
                data("mpr-22196.ic11", 11, 0xd65a_a87b, b"97f519a9c5b6bc6fc08e856d8c09fb69fad2bb04"),
                data("mpr-22197.ic12s", 12, 0x2c79_608e, b"01a09398c4f18e9368fddaca6b0ba520b07ca962"),
                data("mpr-22198.ic13s", 13, 0xb537_3909, b"6ff02c52a41da3d61e3f45b70fbcfddd4315fdfb"),
                data("mpr-22199.ic14s", 14, 0x4ba3_4fd9, b"b681efb05df4f38349e96f98f38442db9db1f83a"),
                data("mpr-22200.ic15s", 15, 0xeb3d_4a5e, b"747bea94d224d1753e3dea27319d16fbca706459"),
                data("mpr-22201.ic16s", 16, 0xdce1_9598, b"0081fbb74731f0b639a742fd4e2f5685ffe6887a"),
                data("mpr-22202.ic17s", 17, 0xf3ac_92a6, b"6583a3f3d1659d00dcffc98c6d3391f1aac03338"),
                data("mpr-22203.ic18s", 18, 0x881d_6316, b"c7a26404759afac346c63e39b35bf408f1a897a6"),
                data("mpr-22204.ic19s", 19, 0x2c5e_5140, b"7887fc19459dc85ca78256e0c50c762eea001e51"),
                data("mpr-22205.ic20s", 20, 0x7d52_3ae5, b"7495082b7e83b6ee8f47660baba4c604d8ba2ff1"),
                SERIAL,
            ],
            ..RomSetDef::empty("puyoda")
        },
    },
};

/// Power Stone 2 (\[1] `:6489`, `:11843`). `841-0008`.
#[rustfmt::skip]
pub const PSTONE2: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-5054-COM", key: 0x000b_8dc0 }),
    game: GameDef {
        title: "Power Stone 2",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(9), cart_serial_region()],
            entries: &[
                program("epr-23127.ic22", 0x1857_61d6, b"8c91b594dd59313d249c9da7b39dee21d3c9082e"),
                data("mpr-23118.ic1", 1, 0xc69f_3c3c, b"e96ad24473197f8581f5e4398244b9b76957bfdd"),
                data("mpr-23119.ic2", 2, 0xa80d_444d, b"a7d2a5831412134a26ba37bf83e5ce38eb9f3928"),
                data("mpr-23120.ic3", 3, 0xc285_dd64, b"e64507caedb9f312ab291b41b8d7fe8922eb434e"),
                data("mpr-23121.ic4", 4, 0x1f3f_6505, b"da5eb3b9b5c85f5f0b4afe0c0ee8d034108300a2"),
                data("mpr-23122.ic5", 5, 0x5e40_3a12, b"e71c15e63c30e60b6db1fcd2841f66490f31579a"),
                data("mpr-23123.ic6", 6, 0x4b71_078b, b"f3ed39402f585ae5cf6f8987bf6be6c6d46eafa1"),
                data("mpr-23124.ic7", 7, 0x508c_0207, b"e50d97a17cdd6771fbc63a254a4d638e7daa8f57"),
                data("mpr-23125.ic8", 8, 0xb993_8bbc, b"d55d7adecb5a5a4a276a5a17c12808085d980fd9"),
                data("mpr-23126.ic9", 9, 0xfbb0_325b, b"21b965519d7508d84344641d43e8af2c3ca29ba4"),
                SERIAL,
            ],
            ..RomSetDef::empty("pstone2")
        },
    },
};

/// Cannon Spike / Gun Spike (\[1] `:3877`, `:11848`). `841-0012`.
#[rustfmt::skip]
pub const CSPIKE: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-5060-COM", key: 0x000e_2010 }),
    game: GameDef {
        title: "Cannon Spike / Gun Spike",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(12), cart_serial_region()],
            entries: &[
                program("epr-23210.ic22", 0xa15c_54b5, b"5c7872244d3d648e4c04751f120d0e9d47239921"),
                data("mpr-23198.ic1", 1, 0xce8d_3edf, b"1df5bb4eb440c221b8f1e5f019b02accc235fc28"),
                data("mpr-23199.ic2", 2, 0x0979_392a, b"7dc433da6f3e47a721a2e86720a65d9752248e92"),
                data("mpr-23200.ic3", 3, 0xe4b2_db33, b"063bc3789f68be5fcefeeec9e1c8268feb84b7eb"),
                data("mpr-23201.ic4", 4, 0xc55c_a0fa, b"e6fde606b9ed4fd195da304a7b57e8b7797e368f"),
                data("mpr-23202.ic5", 5, 0x983b_b21c, b"a30f9b09370cceadf11defc85b5acd3e578477e0"),
                data("mpr-23203.ic6", 6, 0xf61b_8d96, b"a3522963b1e13b809818ffe5a209dd4ce087ec38"),
                data("mpr-23204.ic7", 7, 0x0359_3ecd, b"5ef3ccbfb7b1cc85ad352b13d70eefcad2b209f6"),
                data("mpr-23205.ic8", 8, 0xe8c9_349b, b"310f02c5dad84e84362f0f674afa405f7d72f8ce"),
                data("mpr-23206.ic9", 9, 0x8089_d80f, b"821f5f24616920bf0ed4c86597c27f6a3c39b8e6"),
                data("mpr-23207.ic10", 10, 0x39f6_92a1, b"14bc86b48a995378b4dd3609d38b90cddf2d7483"),
                data("mpr-23208.ic11", 11, 0xb949_4f4b, b"2f35b25edf5210a82d4b67e639eeae11440d065a"),
                data("mpr-23209.ic12s", 12, 0x5601_88c0, b"77f14c9a031c6e5414ffa854d20c40115361d715"),
                SERIAL,
            ],
            ..RomSetDef::empty("cspike")
        },
    },
};

/// Guilty Gear X (\[1] `:5590`, `:11849`). `841-0013`.
#[rustfmt::skip]
pub const GGX: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-5063-COM", key: 0x0007_6110 }),
    game: GameDef {
        title: "Guilty Gear X",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(14), cart_serial_region()],
            entries: &[
                program("epr-23356.ic22", 0xed2d_289f, b"d4f73c6cd25f320616e21f1ff0cdc0a566185dcb"),
                data("mpr-23342.ic1", 1, 0x4fd8_9557, b"3a687393d38e890acb0d1b0edc3ea585773c0222"),
                data("mpr-23343.ic2", 2, 0x2e44_17b6, b"0f87fa92f01116b0acfae5f1b5a148c1a12a487f"),
                data("mpr-23344.ic3", 3, 0x968e_ea3b, b"a3bb7233b9a950f00b4dcd7bb055dbdba2b29860"),
                data("mpr-23345.ic4", 4, 0x30ef_e1ec, b"be28243ab84acb41229d42056ba051a839e7af65"),
                data("mpr-23346.ic5", 5, 0xb34d_9461, b"44bd132189c5487fef559883300993393f9f29c6"),
                data("mpr-23347.ic6", 6, 0x5a25_4cd1, b"5ca00400c9e7f6c2565b1ff2d2552a90faadf6dd"),
                data("mpr-23348.ic7", 7, 0xaff4_3142, b"c23bbfceb47885164250ca4800a52b9e9e9e80bc"),
                data("mpr-23349.ic8", 8, 0xe838_71c7, b"49a8140f38d896e8645fbc838f22af561bd2aa7d"),
                data("mpr-23350.ic9", 9, 0x4237_010b, b"e757dff4c353416f99eaf3cb1945b94d2768fc4f"),
                data("mpr-23351.ic10", 10, 0xb096_f712, b"f8e2322ba83224029cd4b91cf4d51a9376923b45"),
                data("mpr-23352.ic11", 11, 0x1a01_ab38, b"c161d5f0d60849f4e2b51ac00ca877e1c5624bff"),
                data("mpr-23353.ic12s", 12, 0xdaa0_ca24, b"afce14e213e79add7fded838e71bb4447425906a"),
                data("mpr-23354.ic13s", 13, 0xcea1_27f7, b"11f12472ebfc93eb72b764c780e30afd4812dbe9"),
                data("mpr-23355.ic14s", 14, 0xe809_685f, b"dc052b4eb4fdcfdc22c4807316ce34ee7a0d58a6"),
                SERIAL,
            ],
            ..RomSetDef::empty("ggx")
        },
    },
};

/// Heavy Metal: Geomatrix (Rev B) (\[1] `:5639`, `:11865`). `HMG016007`.
#[rustfmt::skip]
pub const HMGEO: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-5071-COM", key: 0x0003_8510 }),
    game: GameDef {
        title: "Heavy Metal: Geomatrix (Rev B)",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(11), cart_serial_region()],
            entries: &[
                program("epr-23716a.ic22", 0xc5cb_0d3b, b"20de8f5ee183e996ccde77b10564a302939662db"),
                data("mpr-23705.ic1", 1, 0x2549_b57d, b"02c04c8ccb0de680171d06700ca9a40208286894"),
                data("mpr-23706.ic2", 2, 0x9f21_865c, b"a1f5aec34097cf2b86110110f586ba8b3cf28bd1"),
                data("mpr-23707.ic3", 3, 0xba2f_42cd, b"e924f8ef58cc81b7303d8fb3baf0e384c6387e7f"),
                data("mpr-23708.ic4", 4, 0x19c4_e61b, b"a4619df98818d33bdaa3e6429c14d1aeec316e6a"),
                data("mpr-23709.ic5", 5, 0x6764_30b3, b"5fa40c45afe97b0f09e575e3c01d44aa9259961d"),
                data("mpr-23710.ic6", 6, 0x5d32_dba3, b"5bb5796a682cc6ee68458403c69343bf753ece7a"),
                data("mpr-23711.ic7", 7, 0x650d_f507, b"dff192b3bd4f39627779e2ba86d9dd13536221dd"),
                data("mpr-23712.ic8", 8, 0x154f_10ce, b"67f6ff297f77632efe1965a81ed9f5c7dfa7a6b3"),
                data("mpr-23713.ic9", 9, 0x2969_bac7, b"5f1cf6ac726c2fe183d66e4022962e44592f9ccd"),
                data("mpr-23714.ic10", 10, 0xda46_2c44, b"ca450b6c07f939f96eba7b44c45b4e38abd598aa"),
                data("mpr-23715.ic11", 11, 0xc750_abbd, b"2a5bedc2b21cd3f991c7145ccfd8c7a9e7f647ae"),
                SERIAL,
            ],
            ..RomSetDef::empty("hmgeo")
        },
    },
};
