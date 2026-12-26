// SPDX-License-Identifier: MPL-2.0
//! Tests of the board tables. Each names the document its values come from.

use top_smpc::port::{PINS, Peripheral, Ports, Unplugged};
use top_smpc::{Area, Command, Config, Effect, Inputs, Smpc, reg};

use crate::controller::{
    ControlPad, MOUSE, PAD_3D, PORT_DIRECT, PORT_EMPTY, Pad3d, control_pad_report, mouse_button,
    mouse_report, switch,
};
use crate::map::{BOOT_ROM_BYTES, Bus, Region, decode};
use crate::profile::{BOOT_ROMS, FirmwareError, FirmwareGroup, Model, Profile};
use crate::system_area::{BYTES, HARDWARE_ID, SystemArea};
use crate::timing::{ClockMode, SAMPLE_HZ, SCSP_HZ, Standard, SystemClock};

/// Hardware Saturn Overview Manual, memory map.
#[test]
fn each_device_decodes_at_its_window() {
    let table = [
        (0x0000_0000, Region::BootRom(0), Some(Bus::Cpu)),
        (0x0010_001F, Region::Smpc(0x1F), Some(Bus::Cpu)),
        (0x0018_0001, Region::BackupRam(1), Some(Bus::Cpu)),
        (0x0019_FFFF, Region::BackupRam(0xFFFF), Some(Bus::Cpu)),
        (0x002F_FFFC, Region::WorkRamLow(0xF_FFFC), Some(Bus::Cpu)),
        (0x0100_0000, Region::Minit, Some(Bus::Cpu)),
        (0x0180_0000, Region::Sinit, Some(Bus::Cpu)),
        (0x0200_0000, Region::AbusCs0(0), Some(Bus::ABus)),
        (0x04FF_FFFF, Region::AbusCs1(0xFF_FFFF), Some(Bus::ABus)),
        (0x0589_0008, Region::CdBlock(0x9_0008), Some(Bus::ABus)),
        (0x05A7_FFFE, Region::SoundRam(0x7_FFFE), Some(Bus::BBus)),
        (0x05B0_0400, Region::ScspRegisters(0x400), Some(Bus::BBus)),
        (0x05C0_0020, Region::Vdp1Vram(0x20), Some(Bus::BBus)),
        (0x05C8_0000, Region::Vdp1FrameBuffer(0), Some(Bus::BBus)),
        (0x05D0_0016, Region::Vdp1Registers(0x16), Some(Bus::BBus)),
        (0x05E0_0000, Region::Vdp2Vram(0), Some(Bus::BBus)),
        (0x05F0_0FFE, Region::Vdp2ColourRam(0xFFE), Some(Bus::BBus)),
        (0x05F8_0004, Region::Vdp2Registers(4), Some(Bus::BBus)),
        (0x05FE_00A0, Region::ScuRegisters(0xA0), Some(Bus::Scu)),
        (0x0600_0000, Region::WorkRamHigh(0), Some(Bus::Cpu)),
        (0x0610_0004, Region::WorkRamHigh(4), Some(Bus::Cpu)),
    ];
    for (address, region, bus) in table {
        assert_eq!(decode(address), region, "address {address:08X}");
        assert_eq!(region.bus(), bus);
        // The cache-through mirror reaches the same device.
        assert_eq!(decode(address | 0x2000_0000), region);
    }
}

/// The rounded values of the Overview Manual, in units of 100 Hz.
#[test]
fn system_clocks_round_to_the_published_values() {
    let table = [
        (Standard::Ntsc, ClockMode::Dots320, 268_741),
        (Standard::Ntsc, ClockMode::Dots352, 286_364),
        (Standard::Pal, ClockMode::Dots320, 266_875),
        (Standard::Pal, ClockMode::Dots352, 284_375),
    ];
    for (standard, mode, expected) in table {
        let hertz = SystemClock { standard, mode }.frequency();
        let unit = hertz.denominator * 100;
        assert_eq!((hertz.numerator + unit / 2) / unit, expected);
    }
}

/// A clock change keeps the line rate.
#[test]
fn both_clocks_of_a_standard_give_the_same_line_rate() {
    for standard in [Standard::Ntsc, Standard::Pal] {
        let rate = |mode| {
            let clock = SystemClock { standard, mode };
            let hertz = clock.frequency();
            (
                hertz.numerator,
                hertz.denominator * u64::from(clock.clocks_per_line()),
            )
        };
        let (a, b) = rate(ClockMode::Dots320);
        let (c, d) = rate(ClockMode::Dots352);
        assert_eq!(a * d, c * b);
    }
    assert_eq!(SCSP_HZ, 512 * SAMPLE_HZ);
}

/// Technical bulletin 11, area symbol list; SMPC manual, area codes.
#[test]
fn profiles_give_the_area_symbol_and_the_standard() {
    use FirmwareGroup::{Japan, Overseas};
    use Standard::{Ntsc, Pal};

    let table = [
        (Area::Japan, 1, b'J', Ntsc, Japan),
        (Area::AsiaNtsc, 2, b'T', Ntsc, Japan),
        (Area::NorthAmerica, 4, b'U', Ntsc, Overseas),
        (Area::CentralSouthAmericaNtsc, 5, b'B', Ntsc, Overseas),
        (Area::Korea, 6, b'K', Ntsc, Overseas),
        (Area::AsiaPal, 10, b'A', Pal, Overseas),
        (Area::EuropePal, 12, b'E', Pal, Overseas),
        (Area::CentralSouthAmericaPal, 13, b'L', Pal, Overseas),
    ];
    for (area, code, symbol, standard, group) in table {
        let model = Model::Sega(area);
        let profile = model.profile();
        assert_eq!(profile.area as u8, code);
        assert_eq!(profile.area_symbol(), symbol);
        assert_eq!(profile.standard(), standard);
        assert_eq!(model.firmware(), group);
    }
}

#[test]
fn licensed_models_require_their_own_firmware() {
    for (model, area, group) in [
        (Model::Victor, Area::Japan, FirmwareGroup::VSaturn),
        (Model::Hitachi, Area::Japan, FirmwareGroup::HiSaturn),
        (Model::Samsung, Area::Korea, FirmwareGroup::Samsung),
    ] {
        assert_eq!(model.profile(), Profile { area });
        assert_eq!(model.profile().standard(), Standard::Ntsc);
        assert_eq!(model.firmware(), group);
        assert_ne!(Model::Sega(area).firmware(), group);
    }
}

#[test]
fn every_boot_rom_matches_the_census_and_only_its_group() {
    let census = include_str!("../../../docs/research/saturn/README.md");
    let rows = census.lines().filter(|line| line.contains("| 524288 |"));
    assert_eq!(rows.clone().count(), BOOT_ROMS.len());
    for (index, rom) in BOOT_ROMS.iter().enumerate() {
        let row = alloc::format!(
            "| {} | {} | {BOOT_ROM_BYTES} | `{}` |",
            rom.group,
            rom.version,
            rom.sha1
        );
        assert!(rows.clone().any(|line| line == row), "{row}");
        assert_eq!(rom.sha1.len(), 40);
        assert!(rom.sha1.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(
            BOOT_ROMS[..index]
                .iter()
                .all(|other| other.sha1 != rom.sha1)
        );
        for group in [
            FirmwareGroup::Japan,
            FirmwareGroup::Overseas,
            FirmwareGroup::VSaturn,
            FirmwareGroup::HiSaturn,
            FirmwareGroup::Samsung,
        ] {
            let expected = if group == rom.group {
                Ok(rom)
            } else {
                Err(FirmwareError::WrongGroup {
                    expected: group,
                    found: rom.group,
                })
            };
            assert_eq!(group.select(rom.sha1), expected);
            assert_eq!(group.select(&rom.sha1.to_ascii_uppercase()), expected);
        }
    }
}

#[test]
fn missing_wrong_size_and_unknown_boot_roms_are_distinct() {
    use alloc::string::ToString;

    let group = FirmwareGroup::Japan;
    let len = BOOT_ROM_BYTES as usize;
    let blank = alloc::vec![0; len + 1];
    assert_eq!(group.verify(None), Err(FirmwareError::Missing(group)));
    for size in [0, len - 1, len + 1] {
        assert_eq!(
            group.verify(Some(&blank[..size])),
            Err(FirmwareError::Size(size))
        );
    }
    assert_eq!(
        group.verify(Some(&blank[..len])),
        Err(FirmwareError::Unknown(group))
    );
    assert_eq!(
        FirmwareError::Missing(FirmwareGroup::Samsung).to_string(),
        "missing Saturn boot ROM for Samsung"
    );
    assert_eq!(
        FirmwareGroup::Samsung
            .verify(Some(&blank[..len]))
            .unwrap_err()
            .to_string(),
        "no verified Saturn boot ROM is catalogued for Samsung"
    );
    assert_eq!(
        FirmwareError::Unknown(group).to_string(),
        "unknown Saturn boot ROM SHA-1, expected Japan"
    );
    assert_eq!(
        group
            .select("faa8ea183a6d7bbe5d4e03bb1332519800d3fbc3")
            .unwrap_err()
            .to_string(),
        "Saturn boot ROM is for Overseas, expected Japan"
    );
}

/// Technical bulletin 11, figure 2, with invented field values.
#[test]
fn the_system_area_is_read_field_by_field() {
    let mut block = [b' '; BYTES];
    block[..16].copy_from_slice(HARDWARE_ID);
    block[0x20..0x30].copy_from_slice(b"TEST-0001 V1.000");
    block[0x30..0x40].copy_from_slice(b"19941122CD-1/1  ");
    block[0x40..0x43].copy_from_slice(b"JTU");
    block[0x50] = b'J';
    block[0x60..0x64].copy_from_slice(b"DEMO");
    block[0xD0..].fill(0);
    block[0xE0..0xE4].copy_from_slice(&0x1000_u32.to_be_bytes());
    block[0xF0..0xF4].copy_from_slice(&0x0601_0000_u32.to_be_bytes());
    let area = SystemArea::parse(&block);
    assert!(area.is_some_and(|area| {
        &area.product == b"TEST-0001 "
            && &area.version == b"V1.000"
            && &area.release_date == b"19941122"
            && &area.device == b"CD-1/1  "
            && area.accepts(b'T')
            && !area.accepts(b'E')
            && area.peripherals[0] == b'J'
            && area.title.starts_with(b"DEMO ")
            && area.initial_program_bytes == 0x1000
            && area.first_read_address == 0x0601_0000
            && area.master_stack == 0
    }));
    block[5] = b'X';
    assert_eq!(SystemArea::parse(&block), None);
}

/// SMPC manual, peripheral data chapter.
#[test]
fn pad_reports_read_zero_for_a_pressed_switch() {
    assert_eq!(control_pad_report(0), [0x02, 0xFF, 0xFF]);
    assert_eq!(
        control_pad_report(switch::START | switch::RIGHT | switch::L),
        [0x02, 0x77, 0xF7]
    );
    let pad = Pad3d {
        pressed: switch::A,
        x: 0x80,
        y: 0,
        right_trigger: 0xFF,
        left_trigger: 1,
    };
    assert_eq!(pad.report(), [0x16, 0xFB, 0xFF, 0x80, 0, 0xFF, 1]);
    assert_eq!(PAD_3D, 0x16);
    assert_eq!((PORT_DIRECT, PORT_EMPTY), (0xF1, 0xF0));
}

/// Technical bulletin 44, tables 1.1 and 1.2.
#[test]
fn mouse_reports_follow_the_movement_table() {
    assert_eq!(MOUSE, 0xE3);
    let x = |delta| {
        let report = mouse_report(0, delta, 0);
        (report[1], report[2])
    };
    assert_eq!(x(0), (0x00, 0x00));
    assert_eq!(x(255), (0x00, 0xFF));
    assert_eq!(x(-1), (0x10, 0xFF));
    assert_eq!(x(-255), (0x10, 0x01));
    assert_eq!(x(-256), (0x10, 0x00));
    assert_eq!(x(256).0, 0x40);
    assert_eq!(x(-257).0, 0x50);
    let report = mouse_report(mouse_button::START | mouse_button::LEFT, 0, -300);
    assert_eq!((report[0], report[1]), (0xE3, 0xA9));
}

/// Read both ports with INTBACK and return the first output registers.
fn read_ports(smpc: &mut Smpc, ports: &mut impl Ports) -> [u8; 8] {
    for (offset, value) in [
        (reg::IREG0, 0),
        (reg::IREG0 + 2, 0x0A),
        (reg::IREG0 + 4, 0xF0),
        (reg::SF, 1),
        (reg::COMREG, Command::Intback as u8),
    ] {
        smpc.write(offset, value, ports);
    }
    let effect = smpc.advance(20_000, Inputs::default(), ports);
    assert_eq!(effect, Effect::SystemManagerInterrupt);
    core::array::from_fn(|at| smpc.state().oreg[at])
}

fn smpc() -> Smpc {
    Smpc::new(Config {
        area: Area::Japan,
        durations: [100; 16],
    })
}

/// The report of the SMPC manual through the pins of the port.
#[test]
fn every_switch_of_the_control_pad_reaches_its_bit() {
    let mut smpc = smpc();
    for bit in 0..16 {
        let pressed = 1 << bit;
        let mut pad = ControlPad::default();
        pad.set_pressed(pressed);
        let [id, first, second] = control_pad_report(pressed);
        let read = read_ports(&mut smpc, &mut (&mut pad, &mut Unplugged));
        assert_eq!(read[..5], [PORT_DIRECT, id, first, second, PORT_EMPTY]);
        let read = read_ports(&mut smpc, &mut (&mut Unplugged, &mut pad));
        assert_eq!(read[..5], [PORT_EMPTY, PORT_DIRECT, id, first, second]);
    }
}

#[test]
fn opposite_directions_open_each_other() {
    let mut pad = ControlPad::default();
    pad.set_pressed(switch::LEFT | switch::RIGHT | switch::UP | switch::A);
    assert_eq!(pad.pressed(), switch::UP | switch::A);
    pad.set_pressed(switch::ALL);
    let rest = switch::ALL & !(switch::LEFT | switch::RIGHT | switch::UP | switch::DOWN);
    assert_eq!(pad.pressed(), rest);
    // The SMPC still knows the pad.
    let read = read_ports(&mut smpc(), &mut (&mut pad, &mut Unplugged));
    assert_eq!(read[..4], [PORT_DIRECT, 0x02, 0xF0, 0x07]);
}

#[test]
fn a_control_pad_comes_and_goes_at_run_time() {
    let mut smpc = smpc();
    let mut pad = ControlPad::default();
    let read = read_ports(&mut smpc, &mut (&mut Unplugged, &mut Unplugged));
    assert_eq!(read[..2], [PORT_EMPTY; 2]);
    let read = read_ports(&mut smpc, &mut (&mut pad, &mut Unplugged));
    assert_eq!(read[..5], [PORT_DIRECT, 0x02, 0xFF, 0xFF, PORT_EMPTY]);
    smpc.refresh_ports(&mut (&mut Unplugged, &mut Unplugged));
    assert_eq!(smpc.read(reg::PDR1), Some(PINS));
    let read = read_ports(&mut smpc, &mut (&mut Unplugged, &mut Unplugged));
    assert_eq!(read[..2], [PORT_EMPTY; 2]);
    // A pad that is not selected shows L and its fixed bits.
    pad.set_pressed(switch::L);
    assert_eq!(pad.pins(PINS, 0), 0x14);
}
