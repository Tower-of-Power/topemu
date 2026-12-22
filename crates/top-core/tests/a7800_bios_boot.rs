// SPDX-License-Identifier: MPL-2.0
//! Stock BIOS witnesses for ADR-0038 and board quirks 14–21.
//! Firmware and cartridge fixtures are supplied by path outside the repo.

use std::{env, fs, num::NonZeroU64, ops::ControlFlow, path::PathBuf};

use top_6502::{AccessKind, Direction};
use top_cart::a7800::{self as media, BoardChoice, Region};
use top_core::{
    System,
    a7800::{A7800, BiosRole, BoardEvent, BusMaster, Config, FrameEnd, PowerOnError},
};
use top_time::Time;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const NTSC_BIOS: &str = "TOP_A7800_BIOS";
const PAL_BIOS: &str = "TOP_A7800_PAL_BIOS";
const SIGNED: &str = "TOP_A7800_SIGNED_ROM";
const INVALID: &str = "TOP_A7800_INVALID_ROM";
const RETAIL: &str = "TOP_A7800_RETAIL_ROM";
const NTSC_LIMIT: u64 = 8;
const PAL_LIMIT: u64 = 1;

fn media_file(var: &str) -> Option<Vec<u8>> {
    let Some(path) = env::var_os(var).map(PathBuf::from) else {
        eprintln!("skipped: set {var} to the external image path");
        return None;
    };
    Some(fs::read(&path).unwrap_or_else(|error| panic!("{var} ({}): {error}", path.display())))
}

fn config(region: Region) -> Config {
    let mut config = Config::default();
    config.cartridge.region = region;
    config
}

fn boot(config: Config, payload: &[u8], bios: &[u8]) -> System<A7800> {
    System::a7800_power_on(config, payload, &[bios], INSTANCE)
        .unwrap_or_else(|error| panic!("{error}"))
}

fn status(system: &System<A7800>) -> String {
    let maria = system.a7800_maria();
    format!(
        "PC=${:04X}, INPTCTRL=${:02X}, frames={}, MARIA beam={:?}, MSTAT=${:02X}, DMA={:?}, zone={:?}, WSYNC={}",
        system.a7800_registers().pc,
        system.a7800_inptctrl(),
        system.a7800_boundary().map_or(0, |frame| frame.sequence),
        maria.beam(),
        maria.read_register(8),
        maria.dma_bus(),
        maria.zone(),
        maria.wsync_wait(),
    )
}

fn peek(system: &System<A7800>, address: u16) -> u8 {
    system.a7800_peek(BusMaster::Sally, address)
}

fn advance_frames(
    system: &mut System<A7800>,
    seconds: u64,
    mut observe: impl FnMut(BoardEvent),
    mut reached: impl FnMut(&System<A7800>) -> bool,
) -> bool {
    let deadline = seconds * system.a7800_timebase().ticks_per_second();
    while system.cut().edge < deadline {
        let Some(next) = system.a7800_next_frame_cut() else {
            return false;
        };
        let target = Time::a7800(next.edge.min(deadline));
        system
            .a7800_run_observed(target, None, &mut |event| {
                observe(event);
                ControlFlow::Continue(())
            })
            .unwrap_or_else(|error| {
                panic!("stopped before boot witness: {error:?}; {}", status(system))
            });
        if reached(system) {
            return true;
        }
    }
    false
}

fn mailbox_reached(system: &System<A7800>) -> bool {
    // testroms/a7800/mailbox.s locks into 7800 mode and writes its entry marker.
    system.a7800_inptctrl() == 0x07
        && (0x1800..)
            .zip(*b"TOPS\x01")
            .all(|(address, byte)| peek(system, address) == byte)
}

#[test]
fn missing_and_wrong_bios_are_typed() {
    for (region, role, length) in [
        (Region::Ntsc, BiosRole::Ntsc, 4096),
        (Region::Pal, BiosRole::Pal, 16384),
    ] {
        let config = config(region);
        for (candidates, expected) in [
            ([].as_slice(), PowerOnError::BiosMissing(role)),
            ([&[0][..]].as_slice(), PowerOnError::BiosWrong(role)),
            (
                [vec![0; length].as_slice()].as_slice(),
                PowerOnError::BiosWrong(role),
            ),
        ] {
            let result = System::a7800_power_on(config, &[], candidates, INSTANCE);
            assert!(
                matches!(result, Err(error) if error == expected),
                "expected {expected}"
            );
        }
    }
}

#[test]
fn duplicate_stock_bios_is_ambiguous() {
    let Some(bios) = media_file(NTSC_BIOS) else {
        return;
    };
    let result = System::a7800_power_on(config(Region::Ntsc), &[], &[&bios, &bios], INSTANCE);
    assert!(matches!(
        result,
        Err(PowerOnError::BiosAmbiguous(BiosRole::Ntsc))
    ));
}

#[test]
fn ntsc_logo_and_signed_mailbox() {
    let (Some(bios), Some(cart)) = (media_file(NTSC_BIOS), media_file(SIGNED)) else {
        return;
    };
    let mut system = boot(config(Region::Ntsc), &cart, &bios);
    let mut dma_seen = false;
    let mut logo = false;
    let mut first_dot = None;
    let entered = advance_frames(
        &mut system,
        NTSC_LIMIT,
        |event| match event {
            BoardEvent::DmaRead { .. } => dma_seen = true,
            BoardEvent::MariaDot {
                sample,
                selected: true,
                ..
            } if dma_seen && !sample.code.blank && !sample.code.border => {
                // The BIOS draws a pattern with DMA. Require horizontal detail
                // in the active picture, together with the cartridge's mailbox.
                let line = sample.start_dot - u64::from(sample.beam.dot);
                if let Some((previous_line, first_colour)) = first_dot
                    && previous_line == line
                {
                    logo |= first_colour != sample.code.dac;
                } else {
                    first_dot = Some((line, sample.code.dac));
                }
            }
            _ => {}
        },
        mailbox_reached,
    );
    assert!(
        entered && logo,
        "NTSC boot witness missing (mailbox={entered}, logo={logo}); {}",
        status(&system)
    );
}

#[test]
fn ntsc_retail_reset_fetch_with_cartridge_mapped() {
    let (Some(bios), Some(cart)) = (media_file(NTSC_BIOS), media_file(RETAIL)) else {
        return;
    };
    let resolved = media::resolve(&cart, BoardChoice::Auto)
        .expect("supply a recognized NTSC retail cartridge or an A78 image with its board header");
    assert_eq!(
        resolved.board().region,
        Region::Ntsc,
        "retail witness requires NTSC"
    );
    assert_eq!(
        resolved.conflicts,
        media::Conflicts::default(),
        "retail board header and catalogue must agree"
    );
    let payload = resolved.image.payload;
    let mut system = boot(
        Config {
            cartridge: *resolved.board(),
            ..Config::default()
        },
        payload,
        &bios,
    );
    let expected_byte = |address| {
        let offset = system
            .a7800_cartridge()
            .rom_offset(BusMaster::Sally, address)
            .unwrap();
        payload[offset]
    };
    let reset = u16::from_le_bytes([expected_byte(0xfffc), expected_byte(0xfffd)]);
    let opcode = expected_byte(reset);
    let fetched = std::cell::Cell::new(false);
    let entered = advance_frames(
        &mut system,
        NTSC_LIMIT,
        |event| {
            if let BoardEvent::CpuStrobe { proposal, data, .. } = event
                && proposal.kind == AccessKind::Opcode
                && proposal.logical_address == reset
                && data == opcode
            {
                fetched.set(true);
            }
        },
        |system| {
            let reset_fetched = fetched.replace(false);
            // Both the unlocked BIOS hand-off and the game's own lock qualify.
            reset_fetched && system.a7800_inptctrl() & 0x0e == 0x06
        },
    );
    assert!(
        entered,
        "retail reset opcode at ${reset:04X} was not witnessed with 7800 cartridge mapping; {}",
        status(&system)
    );
}

#[test]
fn ntsc_invalid_signature_locks_2600_and_keeps_riot_ram() {
    let (Some(bios), Some(cart)) = (media_file(NTSC_BIOS), media_file(INVALID)) else {
        return;
    };
    let mut system = boot(config(Region::Ntsc), &cart, &bios);
    let mut fallback = None;
    let mut riot_writes = [None; 128];
    let mut logo_dma = false;
    let mut last = vec![];
    let mut inpt = vec![];
    let deadline = NTSC_LIMIT * system.a7800_timebase().ticks_per_second();
    struct HandOff;
    impl top_core::av::FrameSink for HandOff {
        fn wants_pixels(&self) -> bool {
            false
        }
        fn span(&mut self, _: top_core::av::Span, _: &[top_core::av::PixelCode]) {}
        fn a7800_stop_after_frame(&self) -> bool {
            true
        }
    }
    while system.cut().edge < deadline && fallback.is_none() {
        system
            .a7800_run_observed(Time::a7800(deadline), Some(&mut HandOff), &mut |event| {
                match event {
                    BoardEvent::CpuStrobe { at, proposal, .. } => {
                        if let Direction::Write(b) = proposal.direction {
                            if proposal.logical_address & 0x1280 == 0x80 && !matches!(proposal.logical_address, 0x0480..=0x04ff) {
                                last.push((at, proposal.logical_address, b, inpt.last().copied()));
                            }
                            if proposal.logical_address == 8 || proposal.logical_address == 1 { inpt.push(b) }
                        }
                        match (proposal.logical_address, proposal.direction) {
                            (0x0008, Direction::Write(0xfd)) => fallback = Some(at),
                            (
                                address @ (0x0480..=0x04ff | 0x0580..=0x05ff),
                                Direction::Write(byte),
                            ) => {
                                riot_writes[usize::from(address & 0x7f)] = Some(byte);
                            }
                            _ => {}
                        }
                    }
                    BoardEvent::DmaRead { .. } => logo_dma = true,
                    _ => {}
                }
                ControlFlow::Continue(())
            })
            .unwrap();
    }
    eprintln!("DBG {:x?} {inpt:x?} at {edge:?}", &last[last.len().saturating_sub(12)..], edge = fallback);
    let edge =
        fallback.unwrap_or_else(|| panic!("missing BIOS fallback write; {}", status(&system)));
    assert!(
        logo_dma,
        "cartridge fell back before logo DMA; {}",
        status(&system)
    );
    assert_eq!(system.cut(), Time::a7800(edge + 1), "{}", status(&system));
    // The fallback write's high nibble is ignored (board quirks 8 and 20).
    assert_eq!(system.a7800_inptctrl(), 0x0d);
    assert!(system.a7800_next_frame_cut().is_some());
    let frame = system.a7800_boundary().unwrap();
    assert_eq!(frame.reason, FrameEnd::Atari2600HandOff);
    assert!(frame.tia_selected);
    assert!(
        riot_writes.iter().any(Option::is_some),
        "BIOS did not stage the fallback routine in RIOT RAM"
    );
    for (offset, expected) in (0u16..).zip(riot_writes) {
        if let Some(byte) = expected {
            assert_eq!(
                peek(&system, 0x0080 + offset),
                byte,
                "RIOT RAM offset {offset:02X}"
            );
        }
    }
}

#[test]
fn pal_accepts_the_unsigned_mailbox_cartridge() {
    // PAL classifies by footer alone, so the bad-signature fixture can boot.
    let (Some(bios), Some(cart)) = (media_file(PAL_BIOS), media_file(INVALID)) else {
        return;
    };
    let mut system = boot(config(Region::Pal), &cart, &bios);
    assert!(
        advance_frames(&mut system, PAL_LIMIT, |_| {}, mailbox_reached),
        "PAL classification did not reach the mailbox; {}",
        status(&system)
    );
}

#[test]
fn pal_builtin_with_blank_cartridge_bus() {
    let Some(bios) = media_file(PAL_BIOS) else {
        return;
    };
    // Match the observed blank-cartridge case in board quirk 19. True
    // empty-slot behaviour on hardware is tracked separately in U-1827.
    let mut system = boot(config(Region::Pal), &[0xff; 0x4000], &bios);
    assert!(
        advance_frames(
            &mut system,
            PAL_LIMIT,
            |_| {},
            |system| { system.a7800_inptctrl() == 0x03 && system.a7800_registers().pc >= 0xc000 }
        ),
        "PAL BIOS did not lock into its built-in ROM; {}",
        status(&system)
    );
}

#[test]
fn high_score_rom_uses_exact_firmware_and_reopens_a_profile_image() {
    use top_cart::a7800::Expansion;
    use top_core::a7800::HscMedia;

    let (Some(bios), Some(rom)) = (media_file(NTSC_BIOS), media_file("TOP_A7800_HSC_ROM")) else {
        return;
    };
    let mut config = config(Region::Ntsc);
    config.cartridge.expansion = Expansion::HighScore;
    assert!(matches!(
        System::a7800_power_on(config, &[0; 0x8000], &[&bios], INSTANCE),
        Err(PowerOnError::HscRomMissing)
    ));
    let mut wrong = rom.clone();
    wrong[0] ^= 1;
    let boot = |payload: &[u8], rom: &[u8], sram: Option<&[u8]>| {
        System::a7800_power_on_with_hsc(
            config,
            payload,
            &[&bios],
            INSTANCE,
            None,
            HscMedia {
                rom: Some(rom),
                sram,
            },
        )
    };
    assert!(matches!(
        boot(&[0; 0x8000], &wrong, None),
        Err(PowerOnError::HscRomWrong)
    ));
    assert!(matches!(
        boot(&[0; 0x8000], &rom, Some(&[0; 4])),
        Err(PowerOnError::HscSramSize(4))
    ));
    let mut bytes = boot(&[0; 0x8000], &rom, None)
        .unwrap()
        .a7800_hsc_sram()
        .unwrap()
        .to_vec();
    assert_eq!(bytes, [0xff; 2048]);
    bytes[10] = 0x42;
    let next = boot(&[1; 0x8000], &rom, Some(&bytes)).unwrap();
    assert_eq!(next.a7800_hsc_sram(), Some(bytes.as_slice()));
}

#[test]
fn ntsc_bios_runs_an_unsigned_2600_cartridge() {
    let Some(bios) = media_file(NTSC_BIOS) else {
        return;
    };
    let mut cart = [0; 4096];
    cart[..9].copy_from_slice(&[
        0xa9, 0x4d, 0x85, 0x8f, // Write a marker through the 13-bit RIOT map.
        0xa9, 0x36, 0x85, 9,    // Change the TIA backdrop.
        0x02, // Jam after the boot witness.
    ]);
    cart[4092..4094].copy_from_slice(&[0, 0xf0]);
    let mut system = System::<A7800>::a7800_power_on_2600_cart(
        config(Region::Ntsc),
        top_cart::A2600Scheme::Rom4K,
        &cart,
        &[&bios],
        INSTANCE,
        None,
    )
    .unwrap();
    assert!(advance_frames(
        &mut system,
        NTSC_LIMIT,
        |_| {},
        |machine| { machine.a7800_inptctrl() == 0x0d && peek(machine, 0x008f) == 0x4d }
    ));
    assert_eq!(system.a7800_inptctrl(), 0x0d, "{}", status(&system));
    assert_eq!(peek(&system, 0x008f), 0x4d);
    let limit = system.a7800_next_frame_cut().unwrap();
    system.a7800_run_until(limit).unwrap();
    assert_eq!(
        system.a7800_boundary().unwrap().reason,
        FrameEnd::TiaWrapLimit
    );
}
