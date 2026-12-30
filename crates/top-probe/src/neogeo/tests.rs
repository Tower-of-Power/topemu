// SPDX-License-Identifier: MPL-2.0
use super::{
    Bases,
    Board::{Aes, Cd, Mvs},
    Name, Site, m68k, port, references,
};
use crate::listing::Cpu::{M68k, Z80};

// Single-source software conventions (see names.rs). Do not label stubs
// or extensions inside the six-byte jump slots.
#[test]
fn firmware_calls_and_header_entries_are_board_specific() {
    for (address, label) in [
        (0xc0_0402, "BIOSF_ENTRY"),
        (0xc0_0438, "BIOSF_SYSTEM_INT1"),
        (0xc0_0444, "BIOSF_SYSTEM_RETURN"),
        (0xc0_044a, "BIOSF_SYSTEM_IO"),
        (0xc0_0450, "BIOSF_CREDIT_CHECK"),
        (0xc0_0456, "BIOSF_CREDIT_DOWN"),
        (0xc0_04c2, "BIOSF_FIX_CLEAR"),
        (0xc0_04c8, "BIOSF_LSP_1ST"),
        (0xc0_04ce, "BIOSF_MESS_OUT"),
        (0xc0_04d4, "BIOSF_CONTROLLER_SETUP"),
        (0x100, "NEO-GEO"),
        (0x108, "NGH_NUMBER"),
        (0x10e, "BACKUP_RAM_POINTER"),
        (0x112, "BACKUP_RAM_SIZE"),
        (0x114, "EYE_CATCHER"),
        (0x116, "SOFT_DIP_JP"),
        (0x11a, "SOFT_DIP_US"),
        (0x11e, "SOFT_DIP_EU"),
        (0x122, "USER"),
        (0x10_fd80, "BIOS_SYSTEM_MODE"),
        (0x10_fd96, "BIOS_P1CURRENT"),
        (0x10_ffff, "BIOS_RAM"),
    ] {
        for board in [Aes, Mvs, Cd] {
            assert_eq!(m68k(board, address, false), Some(label));
        }
    }
    for (address, label) in [
        (0xc0_043e, "BIOSF_SYSTEM_INT2"),
        (0x128, "PLAYER_START"),
        (0x12e, "DEMO_END"),
        (0x134, "COIN_SOUND"),
        (0x182, "SECURITY_POINTER"),
    ] {
        assert_eq!(m68k(Aes, address, false), Some(label));
        assert_eq!(m68k(Cd, address, false), None);
    }
    assert_eq!(m68k(Aes, 0xc0_045c, false), None);
    assert_eq!(m68k(Mvs, 0xc0_045c, false), Some("BIOSF_READ_CALENDAR"));
    assert_eq!(m68k(Mvs, 0xc0_045e, false), None);
    assert_eq!(m68k(Cd, 0xc0_0552, false), Some("BIOSF_LOADFILE"));
    assert_eq!(m68k(Cd, 0xc0_0564, false), Some("BIOSF_LOADFILEX"));
    assert_eq!(m68k(Mvs, 0xc0_0552, false), None);
    assert_eq!(m68k(Mvs, 0x10_fef8, false), Some("BIOS_4P_REQUESTED"));
    assert_eq!(m68k(Cd, 0x10_fef8, false), Some("BIOS_UPSRC"));
}

#[test]
fn ports_distinguish_bank_reads_from_nmi_writes() {
    for (low, name) in [
        (0, "NMI_ACK"),
        (4, "YM2610_A0"),
        (5, "YM2610_D0"),
        (6, "YM2610_A1"),
        (7, "YM2610_D1"),
        (8, "NMI_ENABLE"),
        (12, "SOUND_REPLY"),
        (0x18, "NMI_DISABLE"),
    ] {
        let refs = references(Aes, Z80, Some(0x100), &[0xd3, low], Bases::default());
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].site, Site::Port);
        assert_eq!(
            refs[0].resolve(|_| Some("RAM".into())),
            Some(Name::Builtin(name))
        );
    }
    for (low, name) in [
        (0, "SOUND_COMMAND"),
        (8, "BANK_F000"),
        (9, "BANK_E000"),
        (10, "BANK_C000"),
        (11, "BANK_8000"),
    ] {
        let refs = references(Mvs, Z80, None, &[0xdb, low], Bases::default());
        assert_eq!(refs[0].builtin, Some(name));
    }
    assert_eq!(port(Cd, 8, false), None);
    assert_eq!(port(Cd, 9, true), Some("NMI_ENABLE"));
    assert_eq!(port(Aes, 0x1f, true), None);
    // IN A,(C) and LD A,($0008) do not encode a known port.
    for bytes in [&[0xed, 0x78][..], &[0x3a, 8, 0]] {
        assert!(references(Mvs, Z80, None, bytes, Bases::default()).is_empty());
    }
}

#[test]
fn aes_open_bus_reads_still_allow_watchdog_writes() {
    for (address, name) in [(0x30_0001, "DIP_SWITCHES"), (0x30_0081, "TEST_STATUS")] {
        assert_eq!(m68k(Aes, address, false), None);
        assert_eq!(m68k(Mvs, address, false), Some(name));
        assert_eq!(m68k(Cd, address, false), Some(name));
    }
    assert_eq!(m68k(Aes, 0x30_0001, true), Some("WATCHDOG"));
}

#[test]
fn mmio_names_follow_direction_and_aperture_boundaries() {
    for (address, read, write) in [
        (0x30_0001, "DIP_SWITCHES", "WATCHDOG"),
        (0x32_0000, "SOUND_REPLY", "SOUND_COMMAND"),
        (0x3c_0000, "REG_VRAMRW", "REG_VRAMADDR"),
        (0x3c_000c, "REG_VRAMMOD", "REG_IRQACK"),
        (0x3c_000e, "REG_LSPCMODE", "REG_TIMERSTOP"),
    ] {
        assert_eq!(m68k(Mvs, address, false), Some(read));
        assert_eq!(m68k(Mvs, address, true), Some(write));
    }
    for (address, name) in [
        (0x2f_fff0, "P_BANK_SELECT"),
        (0x3a_0001, "SHADOW_OFF"),
        (0x3a_0013, "CART_VECTORS"),
        (0x3a_001f, "PALETTE_BANK_0"),
        (0x40_1fff, "PALETTE_RAM"),
        (0x80_0000, "MEMORY_CARD"),
    ] {
        assert_eq!(m68k(Mvs, address, true), Some(name));
    }
    assert_eq!(m68k(Cd, 0x2f_fff0, true), None);
    assert_eq!(m68k(Cd, 0x3a_0013, true), Some("RAM_VECTORS"));
    assert_eq!(m68k(Cd, 0xff_0105, true), Some("NGCD_UPLOAD_TARGET"));
    assert_eq!(m68k(Cd, 0xff_01ff, true), Some("NGCD_REGISTERS"));
    assert_eq!(m68k(Cd, 0xff_0200, true), None);
    assert_eq!(m68k(Aes, 0xff_0105, true), None);
}

#[test]
fn displacements_require_explicit_bases_and_preserve_name_origin() {
    let a5 = Bases {
        a5: Some(0x10_8000),
        a6: None,
    };
    let both = Bases {
        a6: Some(0x3c_0006),
        ..a5
    };
    // MOVE.W ($7DAE,A5),(-4,A6)
    let code = [0x3d, 0x6d, 0x7d, 0xae, 0xff, 0xfc];
    assert!(references(Aes, M68k, None, &code, Bases::default()).is_empty());
    assert_eq!(references(Aes, M68k, None, &code, a5).len(), 1);
    let refs = references(Aes, M68k, None, &code, both);
    assert_eq!(refs.len(), 2);
    assert_eq!((refs[0].base, refs[0].address), (Some(5), 0x10_fdae));
    assert_eq!(refs[0].builtin, Some("BIOS_USER_REQUEST"));
    assert_eq!((refs[1].base, refs[1].address), (Some(6), 0x3c_0002));
    assert_eq!(refs[1].resolve(|_| None), Some(Name::Builtin("REG_VRAMRW")));
    assert_eq!(
        refs[1].resolve(|_| Some("Video".into())),
        Some(Name::User("Video".into()))
    );
    let wrap = Bases {
        a5: Some(1),
        a6: None,
    };
    let refs = references(Aes, M68k, None, &[0x30, 0x2d, 0xff, 0xfe], wrap);
    assert_eq!(refs[0].address, 0xff_ffff);
    assert_eq!(refs[0].resolve(|_| None), Some(Name::Unnamed));
    assert_eq!(
        references(Aes, M68k, None, &[0x30, 0x2d, 0, 0], both)[0].address,
        0x10_8000
    );
    for bytes in [
        &[0x30, 0x15][..],            // (A5)
        &[0x30, 0x1d],                // (A5)+
        &[0x30, 0x35, 0, 0],          // (0,A5,D0.W)
        &[0x30, 0x2c, 0, 0],          // (0,A4)
        &[0x30, 0x2d, 0],             // missing extension byte
        &[0x20, 0x3c, 0, 0x3c, 0, 6], // immediate literal
    ] {
        assert!(references(Aes, M68k, None, bytes, both).is_empty());
    }
}

#[test]
fn physical_rows_keep_absolute_calls_but_have_no_logical_pc() {
    let bases = Bases::default();
    let code = [0x4e, 0xb9, 0, 0xc0, 4, 0xc2];
    let refs = references(Mvs, M68k, Some(0x122), &code, bases);
    assert_eq!(refs[0].builtin, Some("USER"));
    assert_eq!(refs[1].builtin, Some("BIOSF_FIX_CLEAR"));
    assert_eq!(references(Mvs, M68k, None, &code, bases), refs[1..]);
    let branch = [0x60, 0x04];
    assert!(references(Mvs, M68k, None, &branch, bases).is_empty());
    assert_eq!(
        references(Mvs, M68k, Some(0xc0_0432), &branch, bases)[1].builtin,
        Some("BIOSF_SYSTEM_INT1")
    );
}
