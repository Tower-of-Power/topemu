// SPDX-License-Identifier: MPL-2.0
//! Synthetic bus tests. Board population and firmware revision expectations
//! are single-source comparisons as documented in the NIC and ATA specs.

use super::*;
use crate::{dimm::net::Input, io::BUS_PERIOD};
use alloc::{vec, vec::Vec};

const FPGA: &[u8] = &[0x35; 32];
const BANK: u32 = 0x0400_0010;
const CONFIG: u32 = 0x1800_2000;
const PORT: u32 = 0x1600_0810;
const GAME: u32 = 0x1700_0000;
const ATA: u32 = 0x1500_01c0;
const STATUS: u32 = ATA + 0x1c;
const ALT: u32 = 0x1500_03c8;
const RAM: u32 = 0x1000_0000;
const PCI: u32 = 0x7800_0000;
const RX: u32 = RAM + 0x100;
const TX: u32 = RAM + 0x200;
const FIRST: u32 = RAM + 0x400;
const SECOND: u32 = RAM + 0x500;

fn diagnostic() -> Arc<[u8]> {
    // Each synthetic packet contains a destination displacement and a word.
    // MOV.L @R1,R0 / MOV.L @(4,R1),R2 / MOV.L R2,@(R0,R3).
    // The duplicate stores to the same offset. Then signal EXT3 and reset.
    let code: [u16; 17] = [
        0xd30f, 0xd110, 0x6012, 0x5211, 0x0326, 0xd10f, 0x6012, 0x5211, 0x0326, 0xd10e, 0x6012,
        0x5211, 0x0326, 0xd10d, 0xe201, 0x2121, 0x1121,
    ];
    let mut flash = vec![0; 1 << 21];
    for (out, word) in flash.chunks_exact_mut(2).zip(code) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    let pool = [GAME, FIRST + 16, SECOND + 16, FIRST + 16, 0x1400_0024];
    for (out, word) in flash[64..].chunks_exact_mut(4).zip(pool) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    flash.into()
}

fn recipe(boot: Boot, firmware: Firmware, flash: &[u8]) -> OptionProfile {
    OptionProfile {
        density: Density::MiB256,
        cpu_mode: 0,
        cpu_version: 0,
        boot,
        firmware,
        flash_sha256: Sha256::digest(flash).into(),
        fpga_sha256: Sha256::digest(FPGA).into(),
    }
}

fn card(fill: u8) -> Image {
    let mut identify = [0; 512];
    identify[99] = 0x02;
    identify[120] = 2;
    identify[54] = 0x53;
    Image::new(vec![fill; 1024].into(), &identify).unwrap()
}

fn board(events: Option<Vec<(u64, Input)>>, image: Option<Image>) -> NetDimm {
    let flash = diagnostic();
    let (boot, firmware) = if image.is_some() {
        (Boot::CompactFlash, Firmware::V401)
    } else {
        (Boot::Network, Firmware::V301)
    };
    let peer = events.map(|script| OfflinePeer::new(script).unwrap());
    let mut board =
        NetDimm::mount(recipe(boot, firmware, &flash), flash, FPGA, peer, image).unwrap();
    put(&mut board, BANK, 4, 0x10c1_c000);
    put(&mut board, BANK + 12, 4, 2);
    board
}

fn put(board: &mut NetDimm, addr: u32, width: usize, value: u32) {
    board.local_access(addr, width, Some(value)).unwrap();
}

fn get(board: &mut NetDimm, addr: u32, width: usize) -> u32 {
    board.local_access(addr, width, None).unwrap()
}

fn same(board: &NetDimm, cut: &OptionCheckpoint) {
    assert_eq!(board.state.bridge, cut.bridge);
    assert_eq!(board.state.nic, cut.nic);
    assert_eq!(board.state.ata, cut.ata);
    assert_eq!(board.state.now, cut.now);
    assert_eq!(board.cpu(), cut.cpu.as_ref());
}

#[test]
fn single_source_network_and_cf_population_gates() {
    let flash = diagnostic();
    let network = recipe(Boot::Network, Firmware::V301, &flash);
    for firmware in [Firmware::V102, Firmware::V203, Firmware::V206] {
        let old = OptionProfile {
            firmware,
            ..network
        };
        assert_eq!(
            NetDimm::mount(
                old,
                flash.clone(),
                FPGA,
                Some(OfflinePeer::new(vec![]).unwrap()),
                None
            )
            .err(),
            Some(MountError::NetworkBootUnsupported)
        );
    }
    assert!(Firmware::V303.network_boot() && Firmware::V401.network_boot());
    assert_eq!(
        NetDimm::mount(network, flash.clone(), FPGA, None, None).err(),
        Some(MountError::MissingPeer)
    );

    let cf = recipe(Boot::CompactFlash, Firmware::V401, &flash);
    let mount = |profile, bytes, option: &[u8]| {
        NetDimm::mount(profile, bytes, option, None, Some(card(0))).err()
    };
    assert_eq!(
        mount(cf, Arc::from([]), FPGA),
        Some(MountError::MissingFirmware)
    );
    assert_eq!(
        mount(cf, vec![1; 1 << 21].into(), FPGA),
        Some(MountError::WrongFirmware)
    );
    assert_eq!(
        mount(cf, flash.clone(), &[]),
        Some(MountError::MissingOptionFirmware)
    );
    assert_eq!(
        mount(cf, flash.clone(), &[0x36; 32]),
        Some(MountError::WrongOptionFirmware)
    );
    assert_eq!(
        mount(
            OptionProfile {
                firmware: Firmware::V303,
                ..cf
            },
            flash.clone(),
            FPGA
        ),
        Some(MountError::WrongOptionFirmware)
    );
    assert_eq!(
        NetDimm::mount(cf, flash.clone(), FPGA, None, None).err(),
        Some(MountError::MissingCard)
    );
    assert_eq!(mount(cf, flash, FPGA), None);
}

fn packet(offset: u32, value: u32) -> Input {
    let mut bytes = vec![0; 60];
    bytes[..6].fill(0xff);
    bytes[6] = 0x02;
    bytes[12..14].copy_from_slice(&0x88b5u16.to_be_bytes());
    bytes[16..20].copy_from_slice(&offset.to_le_bytes());
    bytes[20..24].copy_from_slice(&value.to_le_bytes());
    Input::Frame(bytes.into())
}

fn rings(board: &mut NetDimm) {
    assert_eq!(get(board, CONFIG, 4), 0x2000_1022);
    put(board, CONFIG + 0x14, 4, 0xc100_081f);
    assert_eq!(get(board, CONFIG + 0x14, 4), 0xc100_0800);
    assert_eq!(board.local_access(PORT, 2, None), Err(Error::InvalidPort));
    put(board, CONFIG + 4, 2, 6);
    assert_eq!(get(board, PORT, 2), 4);
    put(board, PORT + 2, 2, 20);
    put(board, PORT + 6, 2, 2);
    put(board, PORT + 2, 2, 2);
    put(board, PORT, 2, PCI >> 16);
    put(board, PORT + 2, 2, 0);
    put(board, RAM, 4, 0x1010_0000);
    put(board, RAM + 20, 4, PCI + 0x100);
    put(board, RAM + 24, 4, PCI + 0x200);
    for (slot, buffer) in [(RX, PCI + 0x400), (RX + 16, PCI + 0x500)] {
        put(board, slot, 4, buffer);
        put(board, slot + 4, 4, 0x8000_ffc0);
    }
    put(board, TX, 4, PCI + 0x600);
    put(board, TX + 4, 4, 0x8300_ffc4);
    put(board, RAM + 0x600, 4, 0xaabb_ccdd);
    put(board, PORT, 2, 0x41);
    assert!(board.nic().unwrap().interrupt());
    put(board, PORT, 2, 0x0142);
    assert!(!board.nic().unwrap().interrupt());
}

fn run(board: &mut NetDimm, count: usize) {
    for _ in 0..count {
        let event = (0..8).find_map(|_| board.local_part().unwrap());
        assert_eq!(event, Some(Event::Executed));
        board.local_clocks(board.cpu().cpu.clocks(), 1, 0, 0);
    }
}

#[test]
fn replay_loss_delay_and_duplicate_through_firmware_across_warm_reset() {
    let first = packet(0, 0x4433_2211);
    let mut board = board(
        Some(vec![
            (3, first.clone()),
            (4, Input::Lost),
            (8, first),
            (90, packet(4, 0x8877_6655)),
        ]),
        None,
    );
    rings(&mut board);
    assert_eq!(board.local_access(STATUS, 1, None), Err(Error::InvalidPort));
    board.advance_media(3).unwrap();
    assert_eq!(board.next_media_edge(), Some(0));
    assert_eq!(get(&mut board, RX + 4, 4), 0x8000_ffc0);
    board.advance_media(5).unwrap();
    assert_eq!(get(&mut board, RX + 4, 4), 0x0300_ffc0);
    assert_eq!(get(&mut board, RX + 8, 4), 64);
    assert_eq!(get(&mut board, RX + 20, 4), 0x8000_ffc0);
    assert_eq!(get(&mut board, GAME, 4), 0);
    run(&mut board, 5);
    assert_eq!(get(&mut board, GAME, 4), 0x4433_2211);
    put(&mut board, RX + 4, 4, 0x8000_ffc0);
    put(&mut board, PORT, 2, 0x0440);
    assert!(!board.nic().unwrap().interrupt());
    let pending = board.save_state();
    let finish = |board: &mut NetDimm| {
        board.advance_media(1).unwrap();
        assert_eq!(get(board, SECOND + 20, 4), 0x4433_2211);
        run(board, 4);
        board.host_reset();
        board.advance_media(81).unwrap();
        assert_eq!(get(board, RX + 4, 4), 0x8000_ffc0);
        assert_eq!(get(board, GAME + 4, 4), 0);
        board.advance_media(1).unwrap();
        run(board, 8);
        assert_eq!(get(board, GAME, 4), 0x4433_2211);
        assert_eq!(get(board, GAME + 4, 4), 0x8877_6655);
        assert!(board.host_irq() && board.host_reset_pending());
        assert_eq!(board.mailbox(0x4c, None), Ok(1));
        board.host_reset();
        assert!(!board.host_reset_pending());
        assert_eq!(get(board, GAME + 4, 4), 0x8877_6655);
    };
    finish(&mut board);
    let expected = board.save_state();
    board.load_state(&pending).unwrap();
    finish(&mut board);
    same(&board, &expected);
}

#[test]
fn abort_at_grant_retry_and_resume_tx_after_link_loss() {
    let mut board = board(
        Some(vec![
            (BUS_PERIOD, Input::Link(false)),
            (BUS_PERIOD + 2, Input::Link(true)),
        ]),
        None,
    );
    rings(&mut board);
    put(&mut board, PORT, 2, 0x48);
    board.advance_media(BUS_PERIOD).unwrap();
    let cut = board.save_state();
    put(&mut board, PORT, 2, 4);
    board.advance_media(1).unwrap();
    assert_eq!(get(&mut board, TX + 4, 4), 0x8300_ffc4);
    assert_eq!(board.nic().unwrap().transmitted(), 0);
    board.load_state(&cut).unwrap();
    board.advance_media(1).unwrap();
    assert!(!board.nic().unwrap().link_up());
    assert_eq!(get(&mut board, TX + 4, 4), 0x4300_ffc4);
    assert_eq!(board.nic().unwrap().transmitted(), 0);
    put(&mut board, PORT, 2, 4);
    put(&mut board, TX + 4, 4, 0x8300_ffc4);
    put(&mut board, PORT, 2, 0x4b);
    board.advance_media(3).unwrap();
    let retry = board.save_state();
    board.host_reset();
    board.advance_media(BUS_PERIOD * 2).unwrap();
    let expected = board.save_state();
    assert_eq!(board.nic().unwrap().transmitted(), 1);
    assert_eq!(
        &board.nic().unwrap().last_tx()[..4],
        &[0xdd, 0xcc, 0xbb, 0xaa]
    );
    assert_eq!(get(&mut board, TX + 4, 4), 0x0300_ffc4);
    board.load_state(&retry).unwrap();
    for ticks in [BUS_PERIOD - 3, 1, BUS_PERIOD + 2] {
        board.advance_media(ticks).unwrap();
    }
    same(&board, &expected);
}

#[test]
fn starvation_bad_dma_and_overflow_do_not_overwrite_ram() {
    let mut board = board(Some((0..5).map(|i| (i, packet(0, 0x55))).collect()), None);
    rings(&mut board);
    board.advance_media(3).unwrap();
    assert_ne!(get(&mut board, PORT, 2) & 0x1000, 0);
    put(&mut board, RX + 4, 4, 0x8000_fff0);
    put(&mut board, FIRST + 16, 4, 0xfeed_beef);
    board.advance_media(1).unwrap();
    assert_eq!(get(&mut board, FIRST + 16, 4), 0xfeed_beef);
    assert_eq!(get(&mut board, RX + 4, 4), 0x5200_fff0);
    put(&mut board, RX + 16, 4, 0x783f_fff0);
    put(&mut board, RX + 20, 4, 0x8000_ffc0);
    board.advance_media(1).unwrap();
    assert_eq!(get(&mut board, PORT, 2) & 0x0804, 0x0804);
    assert_eq!(get(&mut board, RX + 20, 4), 0x8000_ffc0);
    let live = board.save_state();
    assert_eq!(board.advance_media(u64::MAX), Err(Error::TickOverflow));
    same(&board, &live);
    put(&mut board, RAM + 20, 4, 0xffff_fff0);
    assert_eq!(board.local_access(PORT, 2, Some(1)), Err(Error::Descriptor));
}

fn command(board: &mut NetDimm, lba: u32, count: u32, opcode: u32) {
    put(board, ATA + 0x18, 1, 0xe0);
    put(board, ATA + 0x0c, 1, lba);
    put(board, ATA + 8, 1, count);
    put(board, STATUS, 1, opcode);
}

#[test]
fn cf_identify_and_ata_errors_are_independent_of_gd_and_network() {
    let mut board = board(None, Some(card(0x24)));
    assert!(board.nic().is_none());
    assert_eq!(board.local_access(CONFIG, 4, None), Err(Error::InvalidPort));
    put(&mut board, STATUS, 1, 0xa0);
    assert_eq!(get(&mut board, STATUS, 1), 0x41);
    assert_eq!(get(&mut board, ATA + 4, 1), 4);
    put(&mut board, STATUS, 1, 0xec);
    assert_eq!(get(&mut board, ALT, 1), 0x48);
    assert!(board.state.ata.as_ref().unwrap().interrupt());
    assert_eq!(get(&mut board, STATUS, 1), 0x48);
    assert!(!board.state.ata.as_ref().unwrap().interrupt());
    let words: Vec<_> = (0..256).map(|_| get(&mut board, ATA, 2)).collect();
    assert_eq!(words[27], 0x53);
    assert_eq!(words[60], 2);
    assert_eq!(get(&mut board, STATUS, 1), 0x40);
    for (lba, count) in [(0, 0), (1, 2), (2, 1)] {
        command(&mut board, lba, count, 0x20);
        assert_eq!(get(&mut board, ATA + 4, 1), 0x10);
        assert_eq!(board.local_access(ATA, 2, None), Err(Error::InvalidPort));
    }
    command(&mut board, 1, 1, 0x20);
    assert_eq!(get(&mut board, ATA, 2), 0x2424);
    assert_eq!(board.local_access(STATUS, 1, Some(0x30)), Err(Error::Busy));
}

#[test]
fn cf_partial_writes_are_private_and_completed_sectors_survive_reset() {
    let mut board = board(None, Some(card(0x12)));
    command(&mut board, 0, 2, 0x30);
    for word in 0..127 {
        put(&mut board, ATA, 2, word);
    }
    let partial = board.save_state();
    let finish = |board: &mut NetDimm| {
        for word in 127..256 {
            put(board, ATA, 2, word);
        }
        assert_eq!(get(board, ATA + 8, 1), 1);
        assert_eq!(get(board, ATA + 12, 1), 1);
        put(board, ATA, 2, 0xabcd);
        put(board, ALT, 1, 4);
        assert_eq!(get(board, ALT, 1), 0x80);
        put(board, ALT, 1, 0);
        command(board, 0, 2, 0x20);
        for word in 0..256 {
            assert_eq!(get(board, ATA, 2), word);
        }
        assert_eq!(get(board, ATA, 2), 0x1212);
    };
    finish(&mut board);
    let read = board.save_state();
    board.load_state(&partial).unwrap();
    put(&mut board, ALT, 1, 4);
    put(&mut board, ALT, 1, 0);
    command(&mut board, 0, 1, 0x20);
    assert_eq!(get(&mut board, ATA, 2), 0x1212);
    board.load_state(&partial).unwrap();
    finish(&mut board);
    same(&board, &read);
    for _ in 1..256 {
        assert_eq!(get(&mut board, ATA, 2), 0x1212);
    }
    assert_eq!(get(&mut board, STATUS, 1), 0x40);
    board.load_state(&read).unwrap();
    assert_eq!(get(&mut board, ATA, 2), 0x1212);
}

#[test]
fn combined_restore_checks_every_attachment_before_mutating_either_device() {
    let make = |tick, fill| board(Some(vec![(tick, packet(0, 42))]), Some(card(fill)));
    let mut source = make(9, 0);
    rings(&mut source);
    command(&mut source, 1, 1, 0x30);
    put(&mut source, ATA, 2, 0x1234);
    put(&mut source, PORT, 2, 0x48);
    source.advance_media(10).unwrap();
    let cut = source.save_state();
    let reject = |target: &mut NetDimm, bad: &OptionCheckpoint| {
        target.mailbox(0x44, Some(0x4567)).unwrap();
        let live = target.save_state();
        assert_eq!(target.load_state(bad), Err(StateError::InvalidScalar));
        same(target, &live);
    };
    reject(&mut make(10, 0), &cut);
    reject(&mut make(9, 1), &cut);
    let mut bad = cut.clone();
    bad.now = 9;
    reject(&mut make(9, 0), &bad);
    let mut bad = cut.clone();
    bad.profile.firmware = Firmware::V301;
    reject(&mut make(9, 0), &bad);
    let mut target = make(9, 0);
    target.load_state(&cut).unwrap();
    same(&target, &cut);
    for board in [&mut source, &mut target] {
        board.advance_media(BUS_PERIOD).unwrap();
        for word in 1..256 {
            put(board, ATA, 2, word);
        }
        command(board, 1, 1, 0x20);
        assert_eq!(get(board, ATA, 2), 0x1234);
    }
    same(&target, &source.save_state());
}

#[test]
fn tx_walks_both_slots_wraps_and_stops_at_host_ownership() {
    let mut board = board(Some(vec![]), None);
    rings(&mut board);
    put(&mut board, TX + 16, 4, PCI + 0x700);
    put(&mut board, TX + 20, 4, 0x8300_ffc4);
    put(&mut board, RAM + 0x700, 4, 0x1122_3344);
    put(&mut board, PORT, 2, 0x48);
    board.advance_media(2 * BUS_PERIOD).unwrap();
    assert_eq!(board.nic().unwrap().transmitted(), 1);
    assert_eq!(get(&mut board, TX + 20, 4), 0x8300_ffc4);
    assert_ne!(get(&mut board, PORT, 2) & 0x0200, 0);
    put(&mut board, PORT, 2, 0x0240);
    assert!(!board.nic().unwrap().interrupt());
    let pending = board.save_state();
    board.advance_media(BUS_PERIOD + 1).unwrap();
    assert_eq!(board.nic().unwrap().transmitted(), 2);
    assert_eq!(
        &board.nic().unwrap().last_tx()[..4],
        &[0x44, 0x33, 0x22, 0x11]
    );
    assert_eq!(board.next_media_edge(), None);
    let stopped = board.save_state();
    board.load_state(&pending).unwrap();
    put(&mut board, TX + 4, 4, 0x8300_ffc4);
    board.advance_media(BUS_PERIOD + 1).unwrap();
    assert_eq!(board.nic().unwrap().transmitted(), 3);
    board.load_state(&stopped).unwrap();
    put(&mut board, TX, 4, 0x1000_0000);
    put(&mut board, TX + 4, 4, 0x8300_ffc4);
    put(&mut board, PORT, 2, 0x48);
    board.advance_media(BUS_PERIOD + 1).unwrap();
    assert_eq!(board.nic().unwrap().transmitted(), 2);
    assert_eq!(get(&mut board, PORT, 2) & 0x0804, 0x0804);
}
