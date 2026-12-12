// SPDX-License-Identifier: MPL-2.0
//! Authored cartridge for the 32X PEN / Z80 bank handoff regression.
use super::{Image, S32xFirmware, emit, store, z80_bank_writer};
use alloc::{boxed::Box, vec, vec::Vec};

pub(super) fn cartridge() -> (Image, S32xFirmware) {
    // Execute from work RAM across the adapter switch. Wait for the master
    // SH to signal readiness in COMM0, then select packed-pixel mode.
    let mut md = Vec::new();
    store(&mut md, 0xa1_5100, 3, true);
    emit(&mut md, &[0x4a79, 0xa1, 0x5120, 0x67f8]); // TST.W / BEQ
    for (addr, value) in [(0xc0_0004, 0x8104), (0xc0_0004, 0x8c81), (0xa1_5180, 1)] {
        store(&mut md, addr, value, true);
    }
    // LD A,($8100) / JR back. Bank $110 maps this byte to $880100.
    let mut writer = z80_bank_writer(0x110, &[0x3a, 0, 0x81, 0x18, 0xfb]);
    writer.pop(); // Replace the terminal branch with repeated palette writes.
    emit(&mut md, &writer);
    store(&mut md, 0xa1_5204, 0x1234, true);
    emit(&mut md, &[0x60f6]);

    let mut cart = vec![0; 0x200];
    cart[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    cart[0x100] = 0x5a;
    for (i, pair) in md.chunks_exact(2).enumerate() {
        let offset = u16::try_from(i * 2).unwrap();
        emit(
            &mut cart,
            &[0x33fc, u16::from_be_bytes([pair[0], pair[1]]), 0xff, offset],
        );
    }
    emit(&mut cart, &[0x4ef9, 0xff, 0]);

    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    let vectors = [0, 0, 0, 8, 6, 3, 0xf0, 0];
    master[..8].copy_from_slice(&vectors);
    slave[..8].copy_from_slice(&vectors);
    // MOV.L pointer,R1 / MOV #1,R0 / MOV.W R0,@R1 / SLEEP / COMM0
    master[8..20].copy_from_slice(&[0xd1, 1, 0xe0, 1, 0x21, 1, 0, 0x1b, 0x20, 0, 0x40, 0x20]);
    slave[8..10].copy_from_slice(&[0, 0x1b]);
    (
        Image::from_raw(cart.into()),
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master,
            slave,
        },
    )
}
