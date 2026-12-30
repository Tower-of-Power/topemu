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

#[test]
fn board_roots_require_complete_mapped_instructions_and_a_real_header() {
    use super::analysis::roots;
    let mut image = [0; 0x204];
    image[..8].copy_from_slice(&[0, 0, 2, 0, 0, 0, 2, 0]);
    image[0x100..0x107].copy_from_slice(b"NEO-GEO");
    image[0x114..0x118].copy_from_slice(&[0, 0, 2, 0]);
    for (slot, target) in [
        (0x122, 0x200_u32),
        (0x128, 0x201),
        (0x12e, 0x204),
        (0x134, 0x202),
    ] {
        image[slot..slot + 2].copy_from_slice(&[0x4e, 0xf9]);
        image[slot + 2..slot + 6].copy_from_slice(&target.to_be_bytes());
    }
    image[0x182..0x186].copy_from_slice(&[0, 0, 2, 0]);
    image[0x200..].copy_from_slice(&[0x4e, 0x75, 0x4e, 0xf9]); // RTS and incomplete JMP
    let lookup = |pc: u32| image.get(pc as usize..);
    let entries = roots(Aes, M68k, lookup);
    assert_eq!(
        entries
            .iter()
            .map(|r| r.source)
            .collect::<alloc::vec::Vec<_>>(),
        [4, 0x122, 0x182]
    );
    assert!(roots(Cd, M68k, lookup).is_empty());
    assert!(roots(Mvs, M68k, |pc| if pc == 0x200 { None } else { lookup(pc) }).is_empty());
    image[0x100] = 0;
    assert_eq!(roots(Aes, M68k, |pc| image.get(pc as usize..)).len(), 1);
    let sound = [0x76; 0x66];
    let entries = roots(Aes, Z80, |pc| sound.get(pc as usize..));
    assert_eq!(entries.len(), 8);
    assert_eq!(entries[7].pc, 0x38);
    assert!(roots(Cd, Z80, |pc| sound.get(pc as usize..)).is_empty());
}

#[test]
fn analysis_distinguishes_register_lanes_directions_and_non_accesses() {
    use super::analysis::{accesses, decoded};
    use crate::flow::Width::{Byte, Long, Word};
    let read = accesses(Mvs, M68k, 0x30_0000, Word, false, None);
    assert_eq!(read[0].register, "REG_P1CNT");
    assert_eq!(read[1].register, "REG_DIPSW");
    for board in [Aes, Cd] {
        assert!(accesses(board, M68k, 0x30_0001, Byte, false, None).is_empty());
        assert_eq!(
            accesses(board, M68k, 0x30_0000, Word, true, Some(0))[0].register,
            "WATCHDOG"
        );
    }
    let long = accesses(Aes, M68k, 0x3c_0000, Long, true, Some(0x7000_0123));
    assert_eq!(
        (long[0].register, long[0].value),
        ("REG_VRAMADDR", Some(0x7000))
    );
    assert_eq!(
        (long[1].register, long[1].value),
        ("REG_VRAMRW", Some(0x123))
    );
    let rmw = decoded(Aes, M68k, 0, &[0x52, 0x79, 0, 0x3c, 0, 4]);
    assert_eq!(rmw.len(), 2);
    assert!(rmw.iter().all(|a| a.register == "REG_VRAMMOD"));
    assert!(!rmw[0].write && rmw[1].write);
    assert!(decoded(Mvs, M68k, 0, &[0x41, 0xf9, 0, 0x32, 0, 0]).is_empty()); // LEA
    assert!(decoded(Mvs, M68k, 0, &[0x13, 0xfc, 0, 1, 0, 0x32]).is_empty());
    assert_eq!(
        decoded(Aes, M68k, 0, &[0x33, 0xfc, 0x37, 0x99, 0, 0x32, 0, 0])[0].value,
        Some(0x37)
    );
    for low in 8..=11 {
        assert!(decoded(Cd, Z80, 0, &[0xdb, low]).is_empty());
        assert!(!decoded(Mvs, Z80, 0, &[0xdb, low])[0].write);
        assert_eq!(decoded(Cd, Z80, 0, &[0xd3, low])[0].register, "NMI_ENABLE");
    }
    assert!(decoded(Aes, Z80, 0, &[0x3a, 8, 0]).is_empty());
    assert!(decoded(Aes, Z80, 0, &[0xed, 0x78]).is_empty());
}

#[test]
fn cd_word_aliases_do_not_enable_even_byte_strobes() {
    use super::analysis::{accesses, decoded};
    use crate::flow::Width::{Byte, Word};
    for (address, register) in [
        (0xff_000e, "NGCD_IRQ_STATUS_ACK"),
        (0xff_0060, "NGCD_DMA_CONTROL"),
        (0xff_0100, "NGCD_DECODER_SELECT"),
        (0xff_0102, "NGCD_DECODER_DATA"),
    ] {
        assert!(accesses(Cd, M68k, address, Byte, true, Some(1)).is_empty());
        for (at, width) in [(address, Word), (address + 1, Byte)] {
            let hits = accesses(Cd, M68k, at, width, true, Some(1));
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].register, register);
            assert_eq!(hits[0].address, at);
        }
    }
    assert!(decoded(Cd, M68k, 0, &[0x13, 0xfc, 0, 1, 0, 0xff, 1, 0]).is_empty());
    assert!(accesses(Cd, M68k, 0xff_0065, Byte, true, None).is_empty());
    assert_eq!(
        accesses(Cd, M68k, 0xff_0064, Word, true, None)[0].register,
        "NGCD_DMA_A1"
    );
}

#[test]
fn cd_readback_requires_a_readable_slot_and_lane() {
    use super::analysis::accesses;
    use crate::flow::Width::{Byte, Word};
    for address in [0xff_0064, 0xf0_0264, 0xff_007e, 0xff_0100, 0xff_0182] {
        assert!(accesses(Cd, M68k, address, Word, false, None).is_empty());
        assert!(!accesses(Cd, M68k, address, Word, true, None).is_empty());
    }
    for address in [
        0xff_0004, 0xff_0060, 0xff_0102, 0xff_011c, 0xff_0160, 0xff_0188,
    ] {
        assert!(accesses(Cd, M68k, address, Byte, false, None).is_empty());
        assert_eq!(accesses(Cd, M68k, address, Word, false, None).len(), 1);
    }
    assert_eq!(
        accesses(Cd, M68k, 0xff_0061, Byte, false, None)[0].register,
        "NGCD_DMA_CONTROL"
    );
}

#[test]
fn movem_expands_only_selected_registers_at_the_element_stride() {
    use super::analysis::decoded;
    let transfer = |op, mode, mask| decoded(Aes, M68k, 0, &[op, mode, 0, mask, 0, 0x3c, 0, 2]);
    assert!(transfer(0x48, 0xb9, 0).is_empty());
    let stores = transfer(0x48, 0xb9, 0x81);
    assert_eq!(stores.len(), 2);
    assert!(stores.iter().all(|a| a.write && a.value.is_none()));
    assert_eq!(stores[0].register, "REG_VRAMRW");
    assert_eq!(stores[1].register, "REG_VRAMMOD");
    let loads = transfer(0x4c, 0xf9, 3);
    assert_eq!(loads.len(), 4);
    for (access, address) in loads
        .iter()
        .zip([0x3c_0002, 0x3c_0004, 0x3c_0006, 0x3c_0008])
    {
        assert!(!access.write);
        assert_eq!(access.address, address);
    }
}
