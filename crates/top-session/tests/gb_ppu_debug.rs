// SPDX-License-Identifier: MPL-2.0
//! Integration coverage for the read-only Game Boy PPU probe (#826).

use core::num::NonZeroU64;
use top_core::gb::{GbConfig, GbExt};
use top_host_api::{DebugError, Probe, Time};
use top_session::GbSession;

fn cartridge(cgb: bool, writes: &[(u16, u8)]) -> Box<[u8]> {
    // Generate a program that writes synthetic fixture data and then loops.
    let mut image = vec![0; 0x8000];
    image[0x0143] = if cgb { 0x80 } else { 0 };
    image[0x014d] = image[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    image[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    let mut pc = 0x0150;
    for &(address, value) in writes {
        let [lo, hi] = address.to_le_bytes();
        image[pc..pc + 5].copy_from_slice(&[0x3e, value, 0xea, lo, hi]); // LD A,n; LD (nn),A
        pc += 5;
    }
    image[pc..pc + 2].copy_from_slice(&[0x18, 0xfe]); // JR to self
    image.into_boxed_slice()
}

fn run_to(session: &mut GbSession, line: u16, dot: u16) {
    let rule = session.run_to_beam(line, dot).unwrap();
    let deadline = Time::gb(session.cut().edge + 2 * 280_896);
    let stop = session
        .debug_run_until(deadline)
        .unwrap()
        .expect("beam rule must stop execution");
    assert_eq!(stop.stops[0].rule_id, rule);
}

#[test]
fn cgb_snapshot_observes_physical_storage_and_hardware_oam_selection() {
    let mut writes = vec![
        (0xff40, 0),
        (0xff4f, 0),
        (0x8000, 0x80),
        (0x9800, 0x31),
        (0x9c00, 0x62),
        (0xff4f, 1),
        (0x8000, 0x01),
        (0x9800, 0xeb),
        (0x9c00, 0x25),
        (0xff68, 0x80),
        (0xff69, 0x1f),
        (0xff69, 0x80),
        (0xff6a, 0x80),
        (0xff6b, 0xe0),
        (0xff6b, 0x03),
        (0xff42, 250),
        (0xff43, 251),
        (0xff45, 1),
        (0xff4a, 5),
        (0xff4b, 9),
    ];
    for index in 0..11 {
        let addr = 0xfe00 + 4 * index;
        writes.extend([(addr, 17), (addr + 1, if index == 0 { 0 } else { 200 })]);
    }
    writes.extend([(0xfe02, 0x42), (0xfe03, 0x68), (0xff40, 0xf7)]);
    let rom = cartridge(true, &writes);
    let mut session = GbSession::boot(GbConfig::cgb_handover(), rom, NonZeroU64::MIN).unwrap();
    session.attach_debugger().unwrap();
    run_to(&mut session, 1, 100);

    let cut = session.cut();
    let hash = session.state_hash().unwrap();
    let view = session.gb_ppu_view().unwrap();
    assert_eq!(view.registers.line, 1);
    assert_eq!(view.registers.dot, 100);
    assert_eq!(view.registers.physical_mode, 3);
    assert_eq!(view.registers.stat, session.system().gb_peek(0xff41));
    assert_eq!(view.registers.ly, session.system().gb_peek(0xff44));
    assert_eq!(view.registers.lyc, 1);
    assert_eq!([view.registers.scx, view.registers.scy], [251, 250]);
    assert_eq!([view.registers.wx, view.registers.wy], [9, 5]);
    assert_eq!(view.vram.len(), 0x4000);
    for (offset, expected) in [
        (0, 0x80),
        (0x1800, 0x31),
        (0x1c00, 0x62),
        (0x2000, 0x01),
        (0x3800, 0xeb),
        (0x3c00, 0x25),
    ] {
        assert_eq!(view.vram[offset], expected);
    }
    let color = view.color.as_ref().unwrap();
    assert!(color.native);
    assert_eq!(color.vbk, 1);
    assert_eq!(&color.bg_ram[..2], &[0x1f, 0x80]);
    assert_eq!(&color.obj_ram[..2], &[0xe0, 0x03]);
    assert_eq!(view.oam[0].bytes, [17, 0, 0x42, 0x68]);
    for (index, sprite) in view.oam.iter().enumerate() {
        let expected = (index < 10).then_some([17, if index == 0 { 0 } else { 200 }]);
        assert_eq!(sprite.selected_yx, expected, "OAM slot {index}");
    }
    assert_eq!(session.gb_ppu_view().unwrap(), view);
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);

    run_to(&mut session, 144, 12);
    assert!(
        session
            .gb_ppu_view()
            .unwrap()
            .oam
            .iter()
            .all(|obj| obj.selected_yx.is_none())
    );
}

#[test]
fn dmg_snapshot_respects_debugger_admission_and_exposes_monochrome_registers() {
    let rom = cartridge(
        false,
        &[
            (0xff40, 0),
            (0xff47, 0xe4),
            (0xff48, 0x93),
            (0xff49, 0x4e),
            (0xff40, 0x91),
        ],
    );
    let mut session = GbSession::boot(GbConfig::dmg_handover(), rom, NonZeroU64::MIN).unwrap();
    assert!(session.gb_ppu_supported());
    assert_eq!(session.gb_ppu_view(), Err(DebugError::Refused));
    session.attach_debugger().unwrap();
    run_to(&mut session, 1, 100);
    let view = session.gb_ppu_view().unwrap();
    assert!(view.color.is_none());
    assert_eq!(view.vram.len(), 0x2000);
    let regs = view.registers;
    assert_eq!(
        [regs.lcdc, regs.bgp, regs.obp0, regs.obp1],
        [0x91, 0xe4, 0x93, 0x4e]
    );
    session.detach_debugger();
    assert_eq!(session.gb_ppu_view(), Err(DebugError::Refused));
}

#[test]
fn cgb_compatibility_exposes_color_hardware_with_dmg_rendering_mode() {
    let rom = cartridge(false, &[]);
    let mut session = GbSession::boot(GbConfig::cgb_handover(), rom, NonZeroU64::MIN).unwrap();
    session.attach_debugger().unwrap();
    let view = session.gb_ppu_view().unwrap();
    assert_eq!(view.vram.len(), 0x4000);
    let color = view.color.unwrap();
    assert!(!color.native);
    assert_eq!(color.vbk, 0);
}
