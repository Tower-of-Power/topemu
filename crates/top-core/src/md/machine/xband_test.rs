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

#[test]
fn mounted_media_lists_every_composition_in_stable_order() {
    use sha2::{Digest as _, Sha256};

    fn medium(role: MdMediumRole, bytes: &[u8]) -> MdMedium {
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

    fn build_lock_on(
        base: &[u8],
        patch: Option<&[u8]>,
        top: Option<&[u8]>,
        tmss: &[u8],
    ) -> System<Md> {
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

    let linear = top_cart::Board::linear(cartridge_ticks_per_ms(false));
    let svp_board = top_cart::Board {
        mapper: top_cart::Mapper::Svp,
        ..linear
    };
    let rom_a = alloc::vec![0x11; 0x400];
    let rom_b = alloc::vec![0x22; 0x400];
    let tmss_a = alloc::vec![0x33; 2048];
    let tmss_b = alloc::vec![0x44; 2048];
    let irom_a = alloc::vec![0x55; top_svp::IROM_BYTES];
    let irom_b = alloc::vec![0x66; top_svp::IROM_BYTES];

    // Single cartridge, with and without TMSS and SVP firmware.
    let single = build_single(Board::EARLY_NTSC, linear, &rom_a, &[], &[]);
    assert_eq!(
        single.mounted_media(),
        alloc::vec![medium(MdMediumRole::Cartridge, &rom_a)]
    );
    assert_eq!(
        single.content_hash(),
        <[u8; 32]>::from(Sha256::digest(&rom_a))
    );

    let svp = build_single(tmss_board(), svp_board, &rom_a, &tmss_a, &irom_a);
    let svp_media = svp.mounted_media();
    assert_eq!(
        svp_media,
        alloc::vec![
            medium(MdMediumRole::Cartridge, &rom_a),
            medium(MdMediumRole::Tmss, &tmss_a),
            medium(MdMediumRole::Svp, &irom_a),
        ]
    );
    let svp_changed_rom = build_single(tmss_board(), svp_board, &rom_b, &tmss_a, &irom_a);
    let svp_changed_tmss = build_single(tmss_board(), svp_board, &rom_a, &tmss_b, &irom_a);
    let svp_changed_irom = build_single(tmss_board(), svp_board, &rom_a, &tmss_a, &irom_b);
    assert_ne!(svp_changed_rom.mounted_media()[0], svp_media[0]);
    assert_eq!(svp_changed_rom.mounted_media()[1..], svp_media[1..]);
    assert_eq!(svp_changed_tmss.mounted_media()[0], svp_media[0]);
    assert_ne!(svp_changed_tmss.mounted_media()[1], svp_media[1]);
    assert_eq!(svp_changed_tmss.mounted_media()[2], svp_media[2]);
    assert_eq!(svp_changed_irom.mounted_media()[..2], svp_media[..2]);
    assert_ne!(svp_changed_irom.mounted_media()[2], svp_media[2]);

    // XBAND with game cartridge and TMSS: fitted cartridge precedes TMSS.
    let xband = build_xband(&rom_a, &rom_b, &tmss_a);
    let xband_media = xband.mounted_media();
    assert_eq!(
        xband_media,
        alloc::vec![
            medium(MdMediumRole::Cartridge, &rom_a),
            medium(MdMediumRole::FittedCartridge, &rom_b),
            medium(MdMediumRole::Tmss, &tmss_a),
        ]
    );
    // `content_hash()` keeps its legacy pair digest.
    let expected_xband_hash: [u8; 32] = Sha256::new()
        .chain_update(b"MD/XBAND pair")
        .chain_update(Sha256::digest(&rom_a))
        .chain_update(Sha256::digest(&rom_b))
        .finalize()
        .into();
    assert_eq!(xband.content_hash(), expected_xband_hash);
    let xband_modem = build_xband(&rom_b, &rom_b, &tmss_a).mounted_media();
    let xband_game = build_xband(&rom_a, &rom_a, &tmss_a).mounted_media();
    let xband_tmss = build_xband(&rom_a, &rom_b, &tmss_b).mounted_media();
    assert_ne!(xband_modem[0], xband_media[0]);
    assert_eq!(xband_modem[1..], xband_media[1..]);
    assert_eq!(xband_game[0], xband_media[0]);
    assert_ne!(xband_game[1], xband_media[1]);
    assert_eq!(xband_game[2], xband_media[2]);
    assert_eq!(xband_tmss[..2], xband_media[..2]);
    assert_ne!(xband_tmss[2], xband_media[2]);

    // Lock-on pair (base + optional patch, top cartridge, TMSS).
    let base_a = alloc::vec![0x71; 0x20_0000];
    let patch_a = alloc::vec![0x72; 0x4_0000];
    let mut unit_a = base_a.clone();
    unit_a.extend_from_slice(&patch_a);
    let lock_on = build_lock_on(&base_a, Some(&patch_a), Some(&rom_a), &tmss_a);
    let lock_on_media = lock_on.mounted_media();
    assert_eq!(
        lock_on_media,
        alloc::vec![
            medium(MdMediumRole::Cartridge, &unit_a),
            medium(MdMediumRole::FittedCartridge, &rom_a),
            medium(MdMediumRole::Tmss, &tmss_a),
        ]
    );
    let expected_lock_on_hash: [u8; 32] = Sha256::new()
        .chain_update(b"MD/lock-on pair")
        .chain_update(Sha256::digest(&unit_a))
        .chain_update(Sha256::digest(&rom_a))
        .finalize()
        .into();
    assert_eq!(lock_on.content_hash(), expected_lock_on_hash);
    let lock_on_no_patch = build_lock_on(&base_a, None, Some(&rom_a), &tmss_a).mounted_media();
    let lock_on_top = build_lock_on(&base_a, Some(&patch_a), Some(&rom_b), &tmss_a).mounted_media();
    let lock_on_tmss =
        build_lock_on(&base_a, Some(&patch_a), Some(&rom_a), &tmss_b).mounted_media();
    assert_ne!(lock_on_no_patch[0], lock_on_media[0]);
    assert_eq!(lock_on_no_patch[1..], lock_on_media[1..]);
    assert_eq!(lock_on_top[0], lock_on_media[0]);
    assert_ne!(lock_on_top[1], lock_on_media[1]);
    assert_eq!(lock_on_top[2], lock_on_media[2]);
    assert_eq!(lock_on_tmss[..2], lock_on_media[..2]);
    assert_ne!(lock_on_tmss[2], lock_on_media[2]);
    assert_eq!(
        build_lock_on(&base_a, None, None, &tmss_a).mounted_media(),
        alloc::vec![
            medium(MdMediumRole::Cartridge, &base_a),
            medium(MdMediumRole::Tmss, &tmss_a),
        ]
    );

    // Power Base Converter: SMS cartridge and Sega Card.
    let sms_pcb = top_cart::sms::Board::sega(
        top_cart::sms::SegaWiring::Pages3,
        Some(top_cart::sms::SramSize::KiB8),
    );
    let pbc_cart = System::load_pbc(
        pbc::PbcHost::Md1,
        false,
        false,
        pbc::PbcMedia::cartridge(rom_a.clone().into_boxed_slice(), sms_pcb),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let pbc_cart_other = System::load_pbc(
        pbc::PbcHost::Md1,
        false,
        false,
        pbc::PbcMedia::cartridge(rom_b.clone().into_boxed_slice(), sms_pcb),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(
        pbc_cart.mounted_media(),
        alloc::vec![medium(MdMediumRole::Cartridge, &rom_a)]
    );
    assert_ne!(pbc_cart_other.mounted_media(), pbc_cart.mounted_media());
    let pbc_card = System::load_pbc(
        pbc::PbcHost::Md1,
        false,
        false,
        pbc::PbcMedia::card(rom_a.clone().into_boxed_slice()),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(
        pbc_card.mounted_media(),
        alloc::vec![medium(MdMediumRole::Card, &rom_a)]
    );
}
