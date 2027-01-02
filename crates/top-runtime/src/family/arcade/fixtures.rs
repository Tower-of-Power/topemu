// SPDX-License-Identifier: MPL-2.0
//! Cabinets with synthetic chips, for the tests of this family and for those
//! of the movie driver.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use top_content::arcade::{CPS3_MARKER, MARKER};
use top_core::{
    CdMedia, CdSector, CdTrack,
    arcade::{
        GameDef, LoadOp, LoadedRegions, REGISTRY, RegionId, RomEntry, RomFlags, RomRegion,
        RomSetDef, Signature, assemble_regions,
        drivers::psikyo_sh2::{DIAGNOSTIC as PSIKYO, HOTDEBUT_DRIVER, MJGTASTE_DRIVER},
        romset::{
            atomiswave as aw_sets,
            cps3::CARTRIDGES,
            naomi::{
                self as naomi_sets, DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES,
                DIAGNOSTIC_MIE_BYTES,
            },
            psikyo_sh2::diagnostic_program,
        },
    },
};
use top_host_api::{ExecutionProfile, SaveId};
use top_session::arcade::CPS3_SIMMS;
use top_workbench::BenchMovie;

use super::{Console, Start, descriptor, replay};
use crate::{attachment::image_medium, save_media::SaveMedia};

impl Start {
    pub(crate) fn in_profile(&self, profile: ExecutionProfile) -> Self {
        Self {
            profile,
            ..self.clone()
        }
    }

    /// The session of [`super::FamilyStart::replay`], without its thread.
    pub(crate) fn rebuild(&self, movie: &BenchMovie, saves: Option<&Path>) -> io::Result<Console> {
        replay::rebuild(self, movie, saves)
    }

    /// The file of a memory that belongs to the set.
    pub(crate) fn file(&self, folder: &Path, id: SaveId) -> PathBuf {
        folder.join(self.files(id).unwrap().memory.unwrap())
    }

    /// Put a CPS-3 disc set into `folder` as installed. The game is one
    /// flash cell of `value`.
    pub(crate) fn install(&self, folder: &Path, value: u8) {
        let set = self.game.set.set_name;
        let cart = CARTRIDGES.iter().find(|cart| cart.set.set_name == set);
        let chips: usize = cart.unwrap().simms.iter().copied().map(usize::from).sum();
        self.keep(folder, CPS3_SIMMS, |body| {
            // The identity of the base, a bit for each cell of 64 bytes, then
            // the XOR of each changed cell.
            assert_eq!(body.len(), 8);
            body.push(1);
            body.resize(8 + chips * (2 << 20) / 64 / 8, 0);
            body.extend([value; 64]);
        });
    }

    /// Put a changed first image of a memory into `folder`.
    pub(crate) fn keep(&self, folder: &Path, id: SaveId, change: impl FnOnce(&mut Vec<u8>)) {
        let mut console = self.boot(Some(folder.to_path_buf().into())).unwrap();
        let mut body = console.session.saves().image(id).unwrap().to_vec();
        change(&mut body);
        console.session.saves().confirm(id, &body);
        let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
        media.commit(Duration::ZERO, &mut console).unwrap();
        media.close(&mut console).unwrap();
    }
}

fn assembled(set: &'static RomSetDef, members: &[(&str, &[u8])]) -> LoadedRegions {
    assemble_regions(&REGISTRY.resolve(set).unwrap(), members).unwrap()
}

/// A set with `chips`, each at the start of its region.
fn synthetic(
    name: &'static str,
    chips: &[(RomRegion, &[u8])],
) -> (&'static RomSetDef, LoadedRegions) {
    let names = ["chip.0", "chip.1", "chip.2", "chip.3"];
    let chips = || names.into_iter().zip(chips);
    let entries: Vec<_> = chips()
        .filter(|(_, (_, bytes))| !bytes.is_empty())
        .map(|(name, (region, bytes))| {
            let sig = Signature::of(bytes);
            RomEntry {
                name,
                region: region.id,
                offset: 0,
                length: bytes.len(),
                sha1: sig.sha1,
                crc32: sig.crc32,
                op: LoadOp::Raw,
                flags: RomFlags::NONE,
            }
        })
        .collect();
    let regions: Vec<_> = chips().map(|(_, (region, _))| *region).collect();
    let set: &'static RomSetDef = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        entries: Box::leak(entries.into_boxed_slice()),
        ..RomSetDef::empty(name)
    }));
    let members: Vec<_> = chips().map(|(name, (_, bytes))| (name, *bytes)).collect();
    (set, assembled(set, &members))
}

fn with_regions(
    game: &'static GameDef,
    regions: LoadedRegions,
    dips: Vec<u8>,
    content: &[u8],
) -> Start {
    Start {
        game,
        regions: Arc::new(regions),
        dips,
        view: None,
        digest: image_medium("cartridge", content).digest,
        profile: ExecutionProfile::Exact,
        disc: None,
    }
}

/// The board that the project wrote.
pub(crate) fn test_board() -> Start {
    let game = REGISTRY.game("test_board").unwrap();
    with_regions(game, assembled(game.set, &[]), vec![0], MARKER)
}

/// The CPS-3 program that the project wrote. It writes one flash cell.
pub(crate) fn cps3_diagnostic() -> Start {
    let game = super::game(CPS3_MARKER).unwrap();
    with_regions(game, assembled(game.set, &[]), vec![], CPS3_MARKER)
}

/// A CPS-3 set with empty chips and a blank disc.
pub(crate) fn cps3_disc() -> Start {
    let game = REGISTRY.game("jojobar1").unwrap();
    let blank = Box::leak(Box::new(RomSetDef {
        regions: game.set.regions,
        ..RomSetDef::empty("synthetic")
    }));
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let sector = CdSector {
        raw: [0; 2352],
        subcode: [0; 96],
    };
    let disc = CdMedia::new(Box::new([track]), 160)
        .unwrap()
        .with_sectors(vec![sector; 160].into())
        .unwrap();
    Start {
        disc: Some(Box::new(disc)),
        ..with_regions(game, assembled(blank, &[]), vec![], descriptor(game))
    }
}

/// The Psikyo SH-2 program that the project wrote.
pub(crate) fn psikyo() -> Start {
    let program = diagnostic_program();
    let regions = assembled(PSIKYO.set, &[("program", program.as_slice())]);
    with_regions(&PSIKYO, regions, vec![1], descriptor(&PSIKYO))
}

/// The same program in the cabinet of G-Taste with a Mahjong panel.
pub(crate) fn mahjong() -> Start {
    static G_TASTE: GameDef = GameDef {
        title: "Mahjong panel",
        driver: &MJGTASTE_DRIVER,
        set: &RomSetDef {
            set_name: "mjgtaste",
            ..*PSIKYO.set
        },
    };
    let program = diagnostic_program();
    let regions = assembled(G_TASTE.set, &[("program", program.as_slice())]);
    with_regions(&G_TASTE, regions, vec![0], descriptor(&G_TASTE))
}

/// The same program in the cabinet of Hot Debut with two screens, of which
/// the host shows `view`.
pub(crate) fn two_screens(view: &str) -> Start {
    static HOT_DEBUT: GameDef = GameDef {
        title: "Two screens",
        driver: &HOTDEBUT_DRIVER,
        set: &RomSetDef {
            set_name: "hotdebut",
            ..*PSIKYO.set
        },
    };
    let program = diagnostic_program();
    let regions = assembled(HOT_DEBUT.set, &[("program", program.as_slice())]);
    Start {
        view: Some(view.into()),
        ..with_regions(&HOT_DEBUT, regions, vec![], descriptor(&HOT_DEBUT))
    }
}

/// A NAOMI whose firmware is no program.
pub(crate) fn naomi() -> Start {
    let game = REGISTRY.game("naomi_diag").unwrap();
    let members = [
        ("naomi_diag.ic27", DIAGNOSTIC_BIOS_BYTES),
        ("naomi_diag.mie", DIAGNOSTIC_MIE_BYTES),
        ("naomi_diag.cart", DIAGNOSTIC_CART_BYTES),
    ];
    with_regions(
        game,
        assembled(game.set, &members),
        vec![1],
        descriptor(game),
    )
}

/// The same NAOMI with an empty M2 cartridge and this image of its serial memory.
pub(crate) fn naomi_cartridge(serial: &[u8]) -> Start {
    let chips = [
        (naomi_sets::boot_eprom_region(), DIAGNOSTIC_BIOS_BYTES),
        (
            naomi_sets::mie_program_region(naomi_sets::MIE_PROGRAM_BYTES),
            DIAGNOSTIC_MIE_BYTES,
        ),
        (naomi_sets::cart_m2_region(0), &[][..]),
        (naomi_sets::cart_serial_region(), serial),
    ];
    let (set, regions) = synthetic("naomi_diag_serial", &chips);
    let game: &'static GameDef = Box::leak(Box::new(GameDef {
        set,
        ..*REGISTRY.game("naomi_diag").unwrap()
    }));
    with_regions(game, regions, vec![1], descriptor(game))
}

/// A System 32 set with empty chips.
pub(crate) fn synthetic_system32(name: &str) -> Start {
    let game = REGISTRY.game(name).unwrap();
    let mut sockets = game.set.regions.to_vec();
    for socket in &mut sockets {
        socket.erased = if socket.id == RegionId::NvramDefault {
            0x37
        } else {
            0
        };
    }
    let empty = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(sockets.into_boxed_slice()),
        ..RomSetDef::empty("synthetic")
    }));
    with_regions(game, assembled(empty, &[]), vec![13], descriptor(game))
}

/// An Atomiswave start with authored firmware, which programs `value` at
/// 1C123h of its boot flash and then counts in the battery SRAM.
pub(crate) fn atomiswave(value: u8) -> (Start, Vec<u8>) {
    atomiswave_with(value, None)
}

/// That start with a cartridge of `program` in the slot.
pub(crate) fn atomiswave_with(value: u8, program: Option<&[u8]>) -> (Start, Vec<u8>) {
    // Copy the 13 longs from 1Ch to main memory and jump there, because a
    // busy flash answers with its status. Write AA to 555h, 55 to 2AAh, A0
    // to 555h and the value to 1C123h of the flash. Then: mov.l r0,@r1;
    // add #1,r0; bra; nop, with r1 on the SRAM.
    #[rustfmt::skip]
    let mut code: Vec<u8> = [
        0xC706_u16, 0xD105, 0xE20D, 0x6306, 0x2132, 0x7104, 0x4210, 0x8BFA, 0xD101, 0x412B, 0x0009,
        0x0009, 0x0000, 0xAC00, 0xD108, 0xD209, 0xD309, 0xE4AA, 0x2140, 0xE455, 0x2240, 0xE4A0,
        0x2140, 0xE45A, 0x2340, 0xD106, 0xE000, 0x2102, 0x7001, 0xAFFC, 0x0009, 0x0009, 0x0555,
        0xA000, 0x02AA, 0xA000, 0xC123, 0xA001, 0x0000, 0xA020,
    ]
    .iter()
    .flat_map(|word| word.to_le_bytes())
    .collect();
    // The immediate of mov #5A,r4.
    assert_eq!(code[46..48], [0x5A, 0xE4]);
    code[46] = value;
    let mut chips = vec![(aw_sets::ic23_region(), code.as_slice())];
    if let Some(program) = program {
        let region = aw_sets::cart_program_region(program.len(), 0xff);
        chips.push((region, program));
    }
    let (_, regions) = synthetic("aw_diag_counter", &chips);
    let game = REGISTRY.game("aw_diag").unwrap();
    let start = with_regions(game, regions, vec![0], descriptor(game));
    (start, code)
}
