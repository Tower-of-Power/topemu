// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_state::file::Error;

#[test]
fn xband_file_identity_binds_both_images_and_offline_policy() {
    fn build(modem: u8, game: u8, strict_video: bool) -> System<Md> {
        use top_cart::{Lane, Mapper, ParallelKind, ParallelSave, Save, SaveGate};
        let board = top_cart::Board {
            mapper: Mapper::Xband,
            save: Save::Parallel(ParallelSave {
                start: 0x20_0000,
                end: 0x20_ffff,
                bytes: 0x1_0000,
                lane: Lane::Both,
                kind: ParallelKind::Sram,
                gate: SaveGate::Always,
                retained: true,
                other_lane_rom: false,
            }),
            ..top_cart::Board::linear(cartridge_ticks_per_ms(false))
        };
        let (machine, identity) = MdMachine::build_configured(
            Board::EARLY_NTSC,
            Image::from_raw(alloc::vec![modem; 0x8_0000].into_boxed_slice()),
            Box::new([]),
            &[],
            MdOptions {
                cartridge_board: Some(board),
                strict_video,
                ..MdOptions::default()
            },
            false,
            Fitted::XbandGame(Image::from_raw(alloc::vec![game; 0x400].into_boxed_slice())),
        )
        .unwrap();
        System::sync_machine(machine, identity, NonZeroU64::MIN).unwrap()
    }

    let live = build(0xab, 0xcd, false);
    let mut tools = live.file_tools(0).unwrap();
    let mut file = alloc::vec![0; tools.size_bound()];
    let len = live.save_file(&mut file, &mut tools).unwrap();
    let hash = live.configuration_fingerprint();
    for (modem, game, strict, expected) in [
        (0x01, 0xcd, false, Error::Manifest(0)),
        (0xab, 0x02, false, Error::Manifest(1)),
        (0xab, 0xcd, true, Error::Identity("strict video")),
    ] {
        let mut other = build(modem, game, strict);
        assert_ne!(other.configuration_fingerprint(), hash);
        let mut tools = other.file_tools(0).unwrap();
        assert_eq!(other.load_file(&file[..len], &mut tools), Err(expected));
    }
    let mut same = build(0xab, 0xcd, false);
    let mut tools = same.file_tools(0).unwrap();
    same.load_file(&file[..len], &mut tools).unwrap();
}

fn medium(role: MdMediumRole, bytes: &[u8]) -> MdMedium {
    use sha2::{Digest as _, Sha256};
    MdMedium {
        role,
        sha256: Sha256::digest(bytes).into(),
        len: bytes.len() as u64,
    }
}

fn tmss_board() -> Board {
    Board {
        tmss: true,
        boot_tmss: true,
        ..Board::EARLY_NTSC
    }
}

fn xband_board() -> top_cart::Board {
    use top_cart::{Lane, Mapper, ParallelKind, ParallelSave, Save, SaveGate};
    top_cart::Board {
        mapper: Mapper::Xband,
        save: Save::Parallel(ParallelSave {
            start: 0x20_0000,
            end: 0x20_ffff,
            bytes: 0x1_0000,
            lane: Lane::Both,
            kind: ParallelKind::Sram,
            gate: SaveGate::Always,
            retained: true,
            other_lane_rom: false,
        }),
        ..top_cart::Board::linear(cartridge_ticks_per_ms(false))
    }
}

fn build_single(
    board: Board,
    cart_board: top_cart::Board,
    rom: &[u8],
    tmss: &[u8],
    irom: &[u8],
) -> System<Md> {
    let (machine, identity) = MdMachine::build_configured(
        board,
        Image::from_raw(rom.to_vec().into_boxed_slice()),
        tmss.to_vec().into_boxed_slice(),
        irom,
        MdOptions {
            cartridge_board: Some(cart_board),
            ..MdOptions::default()
        },
        false,
        Fitted::None,
    )
    .unwrap();
    System::sync_machine(machine, identity, NonZeroU64::MIN).unwrap()
}

fn build_xband(modem: &[u8], game: &[u8], tmss: &[u8]) -> System<Md> {
    let (machine, identity) = MdMachine::build_configured(
        tmss_board(),
        Image::from_raw(modem.to_vec().into_boxed_slice()),
        tmss.to_vec().into_boxed_slice(),
        &[],
        MdOptions {
            cartridge_board: Some(xband_board()),
            ..MdOptions::default()
        },
        false,
        Fitted::XbandGame(Image::from_raw(game.to_vec().into_boxed_slice())),
    )
    .unwrap();
    System::sync_machine(machine, identity, NonZeroU64::MIN).unwrap()
}

fn build_lock_on(base: &[u8], patch: Option<&[u8]>, top: Option<&[u8]>, tmss: &[u8]) -> System<Md> {
    let unit = top_cart::LockOnMedia::new(
        Image::from_raw(base.to_vec().into_boxed_slice()),
        patch.map(|bytes| Image::from_raw(bytes.to_vec().into_boxed_slice())),
    )
    .unwrap();
    System::load_lock_on(
        tmss_board(),
        unit,
        top.map(|bytes| Image::from_raw(bytes.to_vec().into_boxed_slice())),
        tmss.to_vec().into_boxed_slice(),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn mounted_media_single_and_svp_order() {
    use sha2::{Digest as _, Sha256};

    let linear = top_cart::Board::linear(cartridge_ticks_per_ms(false));
    let svp_board = top_cart::Board {
        mapper: top_cart::Mapper::Svp,
        ..linear
    };
    let rom_a = alloc::vec![0x11; 0x400];
    let rom_b = alloc::vec![0x22; 0x400];
    let tmss_a = alloc::vec![0x33; 2048];
    let tmss_b = alloc::vec![0x44; 2048];
    let dsp_a = alloc::vec![0x55; top_svp::IROM_BYTES];
    let dsp_b = alloc::vec![0x66; top_svp::IROM_BYTES];

    let single = build_single(Board::EARLY_NTSC, linear, &rom_a, &[], &[]);
    assert_eq!(
        single.mounted_media(),
        alloc::vec![medium(MdMediumRole::Cartridge, &rom_a)]
    );
    assert_eq!(
        single.content_hash(),
        <[u8; 32]>::from(Sha256::digest(&rom_a))
    );

    let svp = build_single(tmss_board(), svp_board, &rom_a, &tmss_a, &dsp_a);
    let media = svp.mounted_media();
    assert_eq!(
        media,
        alloc::vec![
            medium(MdMediumRole::Cartridge, &rom_a),
            medium(MdMediumRole::Tmss, &tmss_a),
            medium(MdMediumRole::Svp, &dsp_a),
        ]
    );
    let other_cart = build_single(tmss_board(), svp_board, &rom_b, &tmss_a, &dsp_a).mounted_media();
    let other_tmss = build_single(tmss_board(), svp_board, &rom_a, &tmss_b, &dsp_a).mounted_media();
    let other_dsp = build_single(tmss_board(), svp_board, &rom_a, &tmss_a, &dsp_b).mounted_media();
    assert_ne!(other_cart[0], media[0]);
    assert_eq!(other_cart[1..], media[1..]);
    assert_eq!(other_tmss[0], media[0]);
    assert_ne!(other_tmss[1], media[1]);
    assert_eq!(other_tmss[2], media[2]);
    assert_eq!(other_dsp[..2], media[..2]);
    assert_ne!(other_dsp[2], media[2]);
}

#[test]
fn mounted_media_xband_pair_order() {
    use sha2::{Digest as _, Sha256};

    let modem_a = alloc::vec![0x11; 0x400];
    let modem_b = alloc::vec![0x22; 0x400];
    let game_a = alloc::vec![0x23; 0x400];
    let game_b = alloc::vec![0x24; 0x400];
    let tmss_a = alloc::vec![0x33; 2048];
    let tmss_b = alloc::vec![0x44; 2048];

    // Fitted cartridge precedes TMSS in the canonical order.
    let pair = build_xband(&modem_a, &game_a, &tmss_a);
    let media = pair.mounted_media();
    assert_eq!(
        media,
        alloc::vec![
            medium(MdMediumRole::Cartridge, &modem_a),
            medium(MdMediumRole::FittedCartridge, &game_a),
            medium(MdMediumRole::Tmss, &tmss_a),
        ]
    );
    let expected_hash: [u8; 32] = Sha256::new()
        .chain_update(b"MD/XBAND pair")
        .chain_update(Sha256::digest(&modem_a))
        .chain_update(Sha256::digest(&game_a))
        .finalize()
        .into();
    assert_eq!(pair.content_hash(), expected_hash);

    let other_modem = build_xband(&modem_b, &game_a, &tmss_a).mounted_media();
    let other_game = build_xband(&modem_a, &game_b, &tmss_a).mounted_media();
    let other_tmss = build_xband(&modem_a, &game_a, &tmss_b).mounted_media();
    assert_ne!(other_modem[0], media[0]);
    assert_eq!(other_modem[1..], media[1..]);
    assert_eq!(other_game[0], media[0]);
    assert_ne!(other_game[1], media[1]);
    assert_eq!(other_game[2], media[2]);
    assert_eq!(other_tmss[..2], media[..2]);
    assert_ne!(other_tmss[2], media[2]);
}

#[test]
fn mounted_media_lock_on_order() {
    use sha2::{Digest as _, Sha256};

    let base = alloc::vec![0x71; 0x20_0000];
    let patch = alloc::vec![0x72; 0x4_0000];
    let mut combined = base.clone();
    combined.extend_from_slice(&patch);
    let top_a = alloc::vec![0x11; 0x400];
    let top_b = alloc::vec![0x22; 0x400];
    let tmss_a = alloc::vec![0x33; 2048];
    let tmss_b = alloc::vec![0x44; 2048];

    let pair = build_lock_on(&base, Some(&patch), Some(&top_a), &tmss_a);
    let media = pair.mounted_media();
    assert_eq!(
        media,
        alloc::vec![
            medium(MdMediumRole::Cartridge, &combined),
            medium(MdMediumRole::FittedCartridge, &top_a),
            medium(MdMediumRole::Tmss, &tmss_a),
        ]
    );
    let expected_hash: [u8; 32] = Sha256::new()
        .chain_update(b"MD/lock-on pair")
        .chain_update(Sha256::digest(&combined))
        .chain_update(Sha256::digest(&top_a))
        .finalize()
        .into();
    assert_eq!(pair.content_hash(), expected_hash);

    let without_patch = build_lock_on(&base, None, Some(&top_a), &tmss_a).mounted_media();
    let other_top = build_lock_on(&base, Some(&patch), Some(&top_b), &tmss_a).mounted_media();
    let other_tmss = build_lock_on(&base, Some(&patch), Some(&top_a), &tmss_b).mounted_media();
    assert_ne!(without_patch[0], media[0]);
    assert_eq!(without_patch[1..], media[1..]);
    assert_eq!(other_top[0], media[0]);
    assert_ne!(other_top[1], media[1]);
    assert_eq!(other_top[2], media[2]);
    assert_eq!(other_tmss[..2], media[..2]);
    assert_ne!(other_tmss[2], media[2]);
    assert_eq!(
        build_lock_on(&base, None, None, &tmss_a).mounted_media(),
        alloc::vec![
            medium(MdMediumRole::Cartridge, &base),
            medium(MdMediumRole::Tmss, &tmss_a),
        ]
    );
}

#[test]
fn mounted_media_converter_cartridge_and_card() {
    let rom_a = alloc::vec![0x11; 0x400];
    let rom_b = alloc::vec![0x22; 0x400];
    let sms_pcb = top_cart::sms::Board::sega(
        top_cart::sms::SegaWiring::Pages3,
        Some(top_cart::sms::SramSize::KiB8),
    );
    let sms_cartridge = System::load_pbc(
        pbc::PbcHost::Md1,
        false,
        false,
        pbc::PbcMedia::cartridge(rom_a.clone().into_boxed_slice(), sms_pcb),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let other_cartridge = System::load_pbc(
        pbc::PbcHost::Md1,
        false,
        false,
        pbc::PbcMedia::cartridge(rom_b.clone().into_boxed_slice(), sms_pcb),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(
        sms_cartridge.mounted_media(),
        alloc::vec![medium(MdMediumRole::Cartridge, &rom_a)]
    );
    assert_ne!(
        other_cartridge.mounted_media(),
        sms_cartridge.mounted_media()
    );

    let sega_card = System::load_pbc(
        pbc::PbcHost::Md1,
        false,
        false,
        pbc::PbcMedia::card(rom_a.clone().into_boxed_slice()),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let other_card = System::load_pbc(
        pbc::PbcHost::Md1,
        false,
        false,
        pbc::PbcMedia::card(rom_b.into_boxed_slice()),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(
        sega_card.mounted_media(),
        alloc::vec![medium(MdMediumRole::Card, &rom_a)]
    );
    assert_ne!(other_card.mounted_media(), sega_card.mounted_media());
}
