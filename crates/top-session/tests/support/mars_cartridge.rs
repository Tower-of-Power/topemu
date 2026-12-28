// SPDX-License-Identifier: MPL-2.0

pub fn cartridge() -> Vec<u8> {
    cartridge_with_priority(true)
}

pub fn cartridge_with_priority(priority: bool) -> Vec<u8> {
    // Run in work RAM across the ADEN switch. Seed two solid, contrasting
    // colours and a stripe of through pixels in each row of the packed bitmap.
    let mut writer = vec![0x13fc, 1, 0x00a1, 0x30f1];
    for (addr, value) in [
        (0x20_0000_u32, 0xcafe_u16),
        (0xa1_5100, 3),
        (0xc0_0004, 0x8104),
        (0xc0_0004, 0x8c81),
        (0xc0_0004, 0xc022),
        (0xc0_0004, 0),
        (0xc0_0000, 0x0e00),
        (0xc0_0004, 0x8711),
        // The stripe sits outside the line table. Write it before starting
        // the fill because the draw page is unavailable while fill is busy.
        (0x84_0200, 0x0101),
        (0xa1_5184, 223),
        (0xa1_5186, 0),
        (0xa1_5188, 0x100),
        (0xa1_5200, 0x001f),
        (0xa1_5202, 0x83e0),
        (0xa1_518a, 1),
        (0xa1_5180, if priority { 0x81 } else { 1 }),
        // Different left/right pulse widths leave an observable stereo mix.
        (0xa1_5134, 30),
        (0xa1_5136, 250),
        (0xa1_5132, 401),
        (0xa1_5130, 5),
    ] {
        let [a, b, c, d] = addr.to_be_bytes();
        writer.extend([
            0x33fc,
            value,
            u16::from_be_bytes([a, b]),
            u16::from_be_bytes([c, d]),
        ]);
    }
    writer.extend([0x4e72, 0x2700]);
    cartridge_with_writer(&writer)
}

pub fn cartridge_with_writer(writer: &[u16]) -> Vec<u8> {
    let mut cart = vec![0; 0x200];
    cart[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    cart[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
    cart[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
    for (i, &w) in writer.iter().enumerate() {
        for op in [0x33fc, w, 0xff, u16::try_from(i * 2).unwrap()] {
            cart.extend(op.to_be_bytes());
        }
    }
    for op in [0x4ef9_u16, 0xff, 0] {
        cart.extend(op.to_be_bytes());
    }
    cart
}

pub fn firmware() -> top_session::S32xFirmware {
    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    // Distinct immutable slots, reset vectors, then SLEEP and loop back on wake.
    let code = [0, 0, 0, 8, 6, 3, 0xf0, 0, 0, 0x1b, 0xaf, 0xfd, 0, 9];
    master[..code.len()].copy_from_slice(&code);
    slave[..code.len()].copy_from_slice(&code);
    let mut overlay = Box::new([0; 256]);
    overlay[0x70..0x74].copy_from_slice(&[0, 0xff, 0, 0]);
    top_session::S32xFirmware {
        overlay,
        master,
        slave,
    }
}
