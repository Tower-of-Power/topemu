// SPDX-License-Identifier: MPL-2.0

pub fn cartridge() -> Vec<u8> {
    let mut cart = vec![0; 0x200];
    cart[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    cart[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
    cart[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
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
        (0xa1_5184, 223),
        (0xa1_5186, 0),
        (0xa1_5188, 0x100),
        (0x84_0200, 0x0101),
        (0xa1_5200, 0x001f),
        (0xa1_5202, 0x83e0),
        (0xa1_518a, 1),
        (0xa1_5180, 0x81),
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
    // Repeat cart reads, per-lane mailboxes, IRQ wake and PWM writes.
    let loop_at = writer.len();
    writer.extend([0x4279, 0x00a1, 0x5102]); // clear CMD before the next rising edge
    writer.extend([0x4e71; 16]);
    writer.extend([
        0x3039, 0x0088, 0x0100, // MOVE.W cart,D0
        0x13c0, 0x00a1, 0x5129, // MOVE.B D0,slave lane
        0x33fc, 2, 0x00a1, 0x5102, // command IRQ wakes the sleeping slave
        0x33c0, 0x00a1, 0x5134,
    ]); // varying PWM width
    let displacement = i16::try_from(
        (isize::try_from(loop_at).unwrap() - isize::try_from(writer.len()).unwrap()) * 2 - 2,
    )
    .unwrap();
    writer.extend([0x6000, u16::from_be_bytes(displacement.to_be_bytes())]);
    for (i, w) in writer.into_iter().enumerate() {
        for op in [0x33fc, w, 0xff, u16::try_from(i * 2).unwrap()] {
            cart.extend(op.to_be_bytes());
        }
    }
    for op in [0x4ef9_u16, 0xff, 0] {
        cart.extend(op.to_be_bytes());
    }
    cart
}

// A tiny relocator for our hand-encoded SH-2 fixture. Each literal is linked
// against the documented PC+4 aligned address; no external binary input.
fn code(words: &[u16], literals: &[(usize, u32)]) -> Vec<u8> {
    let mut out: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
    while out.len() % 4 != 0 {
        out.extend(0x0009_u16.to_be_bytes());
    }
    for &(instruction, value) in literals {
        let pc = instruction * 2;
        out[pc + 1] = u8::try_from((out.len() - ((pc + 4) & !3)) / 4).unwrap();
        out.extend(value.to_be_bytes());
    }
    out
}

pub fn firmware() -> top_session::S32xFirmware {
    firmware_with(|slave| {
        code(
            &[
                0xd100,
                0xd200,
                0xe000, // COMM and uncached SDRAM pointers
                0x7001,
                0x7001,
                0x7001,
                0x7001, // cached computation
                0x6322,
                0x7301,
                0x2232,                              // uncached SDRAM exchange
                0x2101,                              // word in this CPU's COMM register
                0x8011,                              // low byte lane of the same word
                if slave { 0x001b } else { 0x0009 }, // sleep until MD command IRQ
                0xaff1,
                0x0009, // repeat at first ADD
            ],
            &[
                (0, if slave { 0x2000_4024 } else { 0x2000_4020 }),
                (1, 0x2600_3000),
            ],
        )
    })
}

/// Run one aligned cache line on both CPUs. The command handler uses R0/R1.
/// Give each CPU a private cache-through longword for the exit workload.
pub fn quiet_firmware(body: [u16; 8]) -> top_session::S32xFirmware {
    firmware_with(|slave| {
        let mut words = vec![0xd200, 0xe303, 0xe405, 0xe507]; // R2 = pointer, R3..R5 = 3, 5, 7
        words.resize(8, 0x0009);
        words.extend(body);
        code(
            &words,
            &[(0, if slave { 0x2600_3010 } else { 0x2600_3000 })],
        )
    })
}

fn firmware_with(program: impl Fn(bool) -> Vec<u8>) -> top_session::S32xFirmware {
    let chips = [false, true].map(|slave| {
        let payload = program(slave);
        let entry = if slave { 0x0600_2000 } else { 0x0600_1000 };
        let mut boot = vec![0, 0, 0, 8, 6, 3, if slave { 0xe0 } else { 0xf0 }, 0];
        let body = code(
            &[
                0xd100,
                0xd200,
                0xd300, // ROM source, SDRAM destination, cached entry
                0xe400 | u16::try_from(payload.len() / 4).unwrap(),
                0x6016,
                0x2202,
                0x7204,
                0x4410,
                0x8bfa, // copy longwords
                0xd100,
                0xe001,
                0x2100, // enable cache
                0xd100,
                0xe002,
                0x2101, // enable CMD IRQ
                0xe000,
                0x400e, // SR.I=0
                0x432b,
                0x0009, // JMP cached payload
            ],
            &[
                (0, 0x300),
                (1, entry),
                (2, entry),
                (9, 0xffff_fe92),
                (12, 0x2000_4000),
            ],
        );
        boot.extend(body);
        boot.resize(0x110, 0);
        boot.extend(0x0000_0280_u32.to_be_bytes()); // external IRQ vector 68
        boot.resize(0x280, 0);
        boot.extend(code(
            &[0xd100, 0xe000, 0x2101, 0x002b, 0x0009],
            &[(0, 0x2000_401a)],
        ));
        boot.resize(0x300, 0);
        boot.extend(payload);
        boot.resize(if slave { 1024 } else { 2048 }, 0);
        boot
    });
    let mut overlay = Box::new([0; 256]);
    overlay[0x70..0x74].copy_from_slice(&[0, 0xff, 0, 0]);
    top_session::S32xFirmware {
        overlay,
        master: chips[0].clone().into_boxed_slice().try_into().unwrap(),
        slave: chips[1].clone().into_boxed_slice().try_into().unwrap(),
    }
}
