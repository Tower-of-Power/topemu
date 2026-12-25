// SPDX-License-Identifier: MPL-2.0
//! The names and formats of the save files that players have (ADR-0070 §3.2,
//! step 1).
//!
//! A name or a byte that changes here loses somebody's progress, so an expected
//! value in this file is never edited: a new form gets a new row. The bytes are
//! put together by hand from the documented layout, and not by the code under
//! test. The file handling (locks, generations, lengths) is pinned in
//! `src/io_worker/pins.rs`, the Famicom disk file in `src/nes/fds_tests.rs`, and
//! the paths that a start uses in `apps/top-app/src/launch/save_tests.rs`.
use std::{fmt::Write as _, path::Path};

use sha2::{Digest, Sha256};
use top_core::{
    ngcd::{Board, Profile, Region},
    pcfx::PcfxSaveStore,
    tdo::TdoProfile,
};
use top_runtime::{CdUnit, PceBase, PceRegion, PceSaveStore};
use top_session::{LynxSaveStore, LynxSeat, PcbCapacity, PcbSlot};

const DIGEST: [u8; 32] = [0xab; 32];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        write!(out, "{byte:02x}").unwrap();
        out
    })
}

#[test]
fn the_memories_of_a_console_keep_their_file_names() {
    let ngcd = |board, region| top_runtime::ngcd_card_filename(Profile { board, region });
    let pce =
        |base, region, unit| top_runtime::pce_save_filename(base, region, unit, PceSaveStore::Bram);
    let shared =
        |store| top_runtime::pce_save_filename(PceBase::PcEngine, PceRegion::Japan, None, store);
    let (jp, us) = (PceRegion::Japan, PceRegion::UnitedStates);
    let names = [
        (
            top_session::CdRegion::Japan.bram_filename().to_owned(),
            "mega-cd-japan.brm",
        ),
        (
            top_session::CdRegion::Usa.bram_filename().to_owned(),
            "mega-cd-usa.brm",
        ),
        (
            top_session::CdRegion::Europe.bram_filename().to_owned(),
            "mega-cd-europe.brm",
        ),
        (ngcd(Board::Front, Region::Japan), "ngcd-front-jp.srm"),
        (ngcd(Board::EarlyTop, Region::Usa), "ngcd-early-top-us.srm"),
        (ngcd(Board::LateTop, Region::Europe), "ngcd-late-top-eu.srm"),
        (ngcd(Board::Cdz, Region::Japan), "ngcd-cdz-jp.srm"),
        (
            pce(PceBase::PcEngine, jp, None),
            "pce-bram-pce-tennokoe2-jp.srm",
        ),
        (
            pce(PceBase::PcEngine, jp, Some(CdUnit::Ifu30)),
            "pce-bram-pce-ifu30-jp.srm",
        ),
        (
            pce(PceBase::TurboGrafx16, us, Some(CdUnit::TurboGrafxCd)),
            "pce-bram-tg16-tg-cd-us.srm",
        ),
        (
            pce(PceBase::SuperGrafx, jp, Some(CdUnit::SuperCd)),
            "pce-bram-sgx-super-cd-jp.srm",
        ),
        (
            pce(PceBase::PcEngine, us, Some(CdUnit::Duo)),
            "pce-bram-pce-duo-us.srm",
        ),
        (shared(PceSaveStore::TennokoeBank), "pce-tennokoe-bank.srm"),
        (shared(PceSaveStore::MemoryBase), "pce-memory-base-128.srm"),
        (
            top_session::pce::pce_ld_bram_filename(jp),
            "pce-bram-laseractive-nec-jp.srm",
        ),
        (
            top_session::pce::pce_ld_bram_filename(us),
            "pce-bram-laseractive-nec-us.srm",
        ),
        (
            top_session::pcfx_backup_filename(PcfxSaveStore::Internal).to_owned(),
            "pcfx-internal.bkp",
        ),
        (
            top_session::pcfx_backup_filename(PcfxSaveStore::FxBmp).to_owned(),
            "pcfx-fxbmp.bkp",
        ),
    ];
    for (found, expected) in names {
        assert_eq!(found, expected);
    }
    for (profile, model) in [
        (TdoProfile::Fz1Usa, "fz1-usa"),
        (TdoProfile::Fz1Japan, "fz1-japan"),
        (TdoProfile::Fz1Europe, "fz1-europe"),
        (TdoProfile::Fz10UsaEarly, "fz10-usa-early"),
        (TdoProfile::Fz10EuropeAnvil, "fz10-europe-anvil"),
        (TdoProfile::Fz10JapanAnvil, "fz10-japan-anvil"),
        (TdoProfile::GoldStarGdo101mUsa, "gdo101m-usa"),
        (TdoProfile::SanyoTryJapan, "sanyo-try-japan"),
    ] {
        assert_eq!(
            top_session::tdo_nvram_filename(profile),
            format!("tdo-{model}.nvram")
        );
    }
    assert_eq!(
        top_runtime::ngp_store::ngp_store_dir(Path::new("Saves")),
        Path::new("Saves/ngp-saves")
    );
}

#[test]
fn the_memories_of_a_cartridge_keep_their_file_names() {
    use top_cart::gba::{FlashId, SaveHardware};
    use top_session::gba::saves::GbaSaveKey;

    let digest = hex(&DIGEST);
    let gba = |hardware| GbaSaveKey {
        media_sha256: DIGEST,
        hardware,
        seat: top_core::gba::SeatId(1),
    };
    for (hardware, chip) in [
        (SaveHardware::Sram32K, "sram32k"),
        (SaveHardware::Flash64K(FlashId::SST_512K), "flash64k-bfd4"),
        (
            SaveHardware::Flash128K(FlashId {
                manufacturer: 0xc2,
                device: 0x09,
            }),
            "flash128k-c209",
        ),
        (SaveHardware::Eeprom512B, "eeprom512"),
        (SaveHardware::Eeprom8K, "eeprom8k"),
    ] {
        assert_eq!(
            gba(hardware).filename(),
            Some(format!("gba-{digest}-s1-{chip}.sav"))
        );
        assert_eq!(gba(hardware).rtc_filename(), format!("gba-{digest}-s1.rtc"));
    }
    assert_eq!(gba(SaveHardware::None).filename(), None);

    let snes = top_session::SnesSaveKey {
        normalized_prg_sha256: DIGEST,
        sram_bytes: 8192,
        mapper_family: 2,
    };
    assert_eq!(snes.filename(), format!("snes-{digest}-m2-8192b.srm"));

    assert_eq!(
        top_session::a7800::battery_filename(DIGEST),
        format!("a7800-{digest}.ram")
    );
    for (seat, suffix) in [(LynxSeat::A, ""), (LynxSeat::B, "-link-2")] {
        for (store, extension) in [
            (LynxSaveStore::Eeprom, "e2p"),
            (LynxSaveStore::Nvram, "nvram"),
        ] {
            assert_eq!(
                top_session::lynx_link_save_filename(DIGEST, seat, store),
                format!("lynx-{digest}{suffix}.{extension}")
            );
        }
    }
}

#[test]
fn the_memories_a_player_plugs_in_keep_their_file_names() {
    use top_cart::a7800::Region as Atari;
    use top_core::a7800::A7800TimingProfile;
    use top_session::{
        a7800,
        gb_pair::{Adapter, mobile_save_filename},
    };

    assert_eq!(a7800::hsc_filename(Atari::Ntsc), "a7800-hsc-ntsc.ram");
    assert_eq!(a7800::hsc_filename(Atari::Pal), "a7800-hsc-pal.ram");
    assert_eq!(
        a7800::eeprom_filename(A7800TimingProfile::Ntsc),
        "a7800-ntsc-savekey.eeprom"
    );
    assert_eq!(
        a7800::eeprom_filename(A7800TimingProfile::Pal),
        "a7800-pal-savekey.eeprom"
    );
    for (adapter, colour) in [
        (Adapter::Blue, "blue"),
        (Adapter::Yellow, "yellow"),
        (Adapter::Green, "green"),
        (Adapter::Red, "red"),
    ] {
        assert_eq!(
            mobile_save_filename(adapter),
            format!("mobile-adapter-gb-{colour}.sav")
        );
    }
    let slot = PcbSlot::FIRST;
    for (capacity, mib) in [
        (PcbCapacity::Mib4, 4),
        (PcbCapacity::Mib8, 8),
        (PcbCapacity::Mib16, 16),
    ] {
        assert_eq!(
            top_runtime::x32cd::pcb_slot_path(Path::new("Saves"), capacity, slot),
            Path::new("Saves").join(format!("RAM Cart {mib} MB-1.ram"))
        );
    }
}

/// These files are the memory of the part and nothing else.
#[test]
fn a_raw_file_has_the_length_of_its_memory() {
    for (length, expected) in [
        (top_session::CD_BRAM_LEN, 0x2000),
        (top_core::ngcd::CARD_LEN, 0x2000),
        (top_core::tdo::NVRAM_LEN, 0x8000),
        (top_session::A2600_EEPROM_LEN, 0x8000),
        (PcfxSaveStore::Internal.capacity(), 0x8000),
        (PcfxSaveStore::FxBmp.capacity(), 0x2_0000),
        (PceSaveStore::Bram.byte_len(), 0x800),
        (PceSaveStore::TennokoeBank.byte_len(), 0x2000),
        (PceSaveStore::MemoryBase.byte_len(), 0x2_0000),
        (top_session::gb_pair::MEMORY_BYTES, 0x100),
    ] {
        assert_eq!(length, expected);
    }
}

/// A clock cartridge appends its registers and a Unix time to the memory.
#[test]
fn the_clock_footers_of_the_game_boy_read_back() {
    use top_cart::gb::{
        decode_huc3_rtc, decode_mbc3_rtc, decode_tama5_rtc, encode_huc3_rtc, encode_mbc3_rtc,
        encode_tama5_rtc,
    };
    const SAVED: u64 = 1_700_000_000;

    // Ten registers in little endian words, then the time.
    let mut mbc3 = Vec::new();
    for register in [1_u32, 2, 3, 4, 1, 5, 6, 7, 8, 0] {
        mbc3.extend_from_slice(&register.to_le_bytes());
    }
    mbc3.extend_from_slice(&SAVED.to_le_bytes());
    let read = decode_mbc3_rtc(&mbc3, Some(SAVED + 60));
    assert_eq!(
        (read.anchor, read.elapsed_seconds, read.warning),
        (Some(SAVED + 60), 60, None)
    );
    assert_eq!(
        encode_mbc3_rtc([1, 2, 3, 4, 1], [5, 6, 7, 8, 0], SAVED),
        mbc3[..]
    );

    // Registers of four bits, two in a byte, the lower one first.
    let mut huc3 = vec![0x21; 128];
    huc3.extend_from_slice(&SAVED.to_le_bytes());
    let registers: [u8; 256] = std::array::from_fn(|i| if i % 2 == 0 { 1 } else { 2 });
    let read = decode_huc3_rtc(&huc3, Some(SAVED + 60));
    assert_eq!((read.registers, read.elapsed_seconds), (registers, 60));
    assert_eq!(encode_huc3_rtc(&registers, SAVED), huc3[..]);

    let mut tama5 = vec![0x98; 32];
    tama5.extend_from_slice(&SAVED.to_le_bytes());
    let registers: [u8; 64] = std::array::from_fn(|i| if i % 2 == 0 { 8 } else { 9 });
    let read = decode_tama5_rtc(&tama5, Some(SAVED + 60), [0; 64]);
    assert_eq!((read.registers, read.elapsed_seconds), (registers, 60));
    assert_eq!(encode_tama5_rtc(&registers, SAVED), tama5[..]);
}

#[test]
fn the_tagged_eeprom_of_the_game_boy_reads_back() {
    use top_session::gb::{GbEepromOrder, gb_eeprom_decode, gb_eeprom_encode};

    let memory: Vec<u8> = (0..=255).collect();
    let mut file = b"GBEE\x01\x00".to_vec();
    file.extend_from_slice(&memory);
    assert_eq!(
        gb_eeprom_decode(&file, GbEepromOrder::Little).unwrap(),
        memory
    );
    assert_eq!(
        gb_eeprom_encode(&memory, GbEepromOrder::Little).unwrap(),
        file
    );
}

#[test]
fn the_clock_file_of_the_game_boy_advance_reads_back() {
    use top_session::gba::saves::RtcTrailer;

    let mut file = [0; 16];
    file[..8].copy_from_slice(&[0x24, 0x12, 0x25, 3, 0x10, 0x30, 0x59, 0x40]);
    file[8..].copy_from_slice(&1_700_000_000_u64.to_le_bytes());
    let clock = RtcTrailer::decode(file);
    assert_eq!(clock.calendar, [0x24, 0x12, 0x25, 3, 0x10, 0x30, 0x59]);
    assert_eq!((clock.control, clock.unix_seconds), (0x40, 1_700_000_000));
    assert_eq!(clock.encode(), file);
}

#[test]
fn the_clock_files_of_the_super_nintendo_read_back() {
    use top_core::snes::RtcPersistRecord;
    use top_host_api::clock::{ClockChoice, HostInstant};
    use top_runtime::snes::{RtcBootPolicy, RtcChipKind, start_rtc};

    for (chip, tag) in [(RtcChipKind::EpsonRtc4513, 0), (RtcChipKind::SharpSrtc, 1)] {
        let mut nibbles = [0; 16];
        nibbles[..4].copy_from_slice(&[1, 2, 3, 4]);
        let mut file = b"TOPSNRTC\x01".to_vec();
        file.push(tag);
        file.extend_from_slice(&nibbles);
        file.extend_from_slice(&0x1234_u16.to_be_bytes());
        file.extend_from_slice(&1_700_000_000_u64.to_be_bytes());
        let now = ClockChoice::Host(HostInstant {
            utc: 1_700_000_060,
            offset_seconds: 0,
        });
        let start = start_rtc(chip, Some(&file), now).unwrap();
        let expected = RtcBootPolicy::ExplicitSeed {
            record: RtcPersistRecord {
                version: 1,
                chip,
                nibbles,
                subsecond_ticks: 0x1234,
            },
            offline_elapsed_secs: 60,
        };
        assert_eq!(start.boot, expected);
    }
}

/// The envelope that Neo Geo and Neo Geo Pocket share.
fn sealed(magic: [u8; 4], body: &[u8], generation: u64) -> Vec<u8> {
    let mut file = magic.to_vec();
    file.extend_from_slice(&1_u16.to_be_bytes());
    file.extend_from_slice(body);
    file.extend_from_slice(&generation.to_be_bytes());
    let hash = Sha256::digest(&file);
    file.extend_from_slice(&hash);
    file
}

fn part(bytes: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(bytes.len()).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(bytes);
    out
}

#[test]
fn a_neo_geo_pocket_store_reads_back() {
    use top_core::ngp::persist::{MemFiles, ProfileBody, Store};

    let key = [7; 32];
    let mut body = vec![1];
    body.extend_from_slice(&1_700_000_000_u64.to_be_bytes());
    body.extend_from_slice(&part(&[0x11; 0x3000]));
    body.extend_from_slice(&part(&[0x22; 0x1000]));
    // Control, seven calendar bytes, four of the alarm, selection, line, phase.
    body.extend_from_slice(&[1, 0x24, 6, 0x15, 0x10, 0x29, 0x59, 3]);
    body.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 77]);
    let profile = sealed(*b"NPRF", &body, 5);
    let flash = sealed(*b"NPFD", b"opaque", 5);

    let mut index = 6_u64.to_be_bytes().to_vec();
    index.extend_from_slice(&1_u32.to_be_bytes());
    index.extend_from_slice(&5_u64.to_be_bytes());
    index.push(1);
    index.extend_from_slice(&Sha256::digest(&profile));
    index.push(1);
    index.extend_from_slice(&key);
    index.extend_from_slice(&Sha256::digest(&flash));

    let mut files = MemFiles::default();
    files.files.extend([
        (
            "profile-01-0000000000000005.nprf".to_owned(),
            profile.clone(),
        ),
        (
            format!("flash-{}-0000000000000005.npfd", hex(&key)),
            flash.clone(),
        ),
        ("ngp-saves.manifest".to_owned(), sealed(*b"NPMF", &index, 6)),
    ]);
    let loaded = Store::new(files).load(1, Some(key)).unwrap();
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert_eq!((loaded.expected.profile, loaded.expected.cart), (5, 5));
    assert_eq!(loaded.cart, Some(flash));
    let (read, generation) = ProfileBody::open(&loaded.profile.unwrap()).unwrap();
    assert_eq!((read.model, read.anchor, generation), (1, 1_700_000_000, 5));
    assert_eq!(
        (read.work[0], read.shared[0], read.rtc.phase),
        (0x11, 0x22, 77)
    );
    assert_eq!(read.seal(5), profile);
}

#[test]
fn a_neo_geo_store_reads_back() {
    use top_session::neogeo_persist::{
        CabinetBody, CabinetId, CardBody, CardId, CartRamBody, CartRamKey, MemFiles, Store,
    };

    let (cabinet_id, card_id, key) = ([1; 16], [2; 16], [3; 32]);
    let rtc = top_session::NeoGeoUpd4990a::inert().to_battery_bytes(0);
    let mut body = cabinet_id.to_vec();
    body.extend_from_slice(&[4; 32]);
    body.extend_from_slice(&1_700_000_000_u64.to_be_bytes());
    body.extend_from_slice(&rtc);
    body.extend_from_slice(&part(&vec![0x33; 0x1_0000]));
    let cabinet = sealed(*b"NPCB", &body, 9);

    let mut body = card_id.to_vec();
    body.push(1);
    body.extend_from_slice(&part(&[0x44; 0x800]));
    let card = sealed(*b"NPMD", &body, 9);

    let mut body = key.to_vec();
    body.extend_from_slice(&part(&[0x55; 0x2000]));
    let ram = sealed(*b"NPBR", &body, 9);

    let mut index = 10_u64.to_be_bytes().to_vec();
    index.extend_from_slice(&1_u32.to_be_bytes());
    index.extend_from_slice(&9_u64.to_be_bytes());
    for (id, member) in [(cabinet_id, &cabinet), (card_id, &card)] {
        index.push(1);
        index.extend_from_slice(&id);
        index.extend_from_slice(&Sha256::digest(member));
    }
    index.extend_from_slice(&1_u32.to_be_bytes());
    index.extend_from_slice(&key);
    index.extend_from_slice(&Sha256::digest(&ram));

    let id = "0000000000000009";
    let mut files = MemFiles::default();
    files.files.extend([
        (
            format!("cabinet-{}-{id}.npcb", hex(&cabinet_id)),
            cabinet.clone(),
        ),
        (format!("card-{}-{id}.npmd", hex(&card_id)), card.clone()),
        (format!("cartram-{}-{id}.npbr", hex(&key)), ram.clone()),
        (
            "neogeo-saves.manifest".to_owned(),
            sealed(*b"NPGM", &index, 10),
        ),
    ]);
    let loaded = Store::new(files)
        .load(
            Some(CabinetId(cabinet_id)),
            Some(CardId(card_id)),
            &[CartRamKey(key)],
        )
        .unwrap();
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);

    let (read, generation) = CabinetBody::open(&loaded.cabinet.unwrap()).unwrap();
    assert_eq!((read.anchor, read.rtc, generation), (1_700_000_000, rtc, 9));
    assert_eq!(read.seal(9), cabinet);
    let (read, _) = CardBody::open(&loaded.card.unwrap()).unwrap();
    assert!(read.write_protected);
    assert_eq!(read.seal(9), card);
    let (read, _) = CartRamBody::open(&loaded.cart_rams[&CartRamKey(key)]).unwrap();
    assert_eq!(read.seal(9), ram);
}
