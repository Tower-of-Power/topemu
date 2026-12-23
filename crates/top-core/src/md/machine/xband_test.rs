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
