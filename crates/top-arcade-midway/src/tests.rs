// SPDX-License-Identifier: MPL-2.0
//! Synthetic programs and bus vectors only. Board pin and address
//! expectations are single-source per the crate header.

use super::*;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_m6809::M6809Bus;
use top_state::{
    Form, MachineIdentity, ScalarState, Scratch, Slot, Stateful, Synced, file, hash_slot, load,
    save,
};
use top_time::Time;
use top_tms34010::{DPYCTL_ENV, DPYCTL_SRE, INT_DI, INT_X1, Tms34010Bus};

const DMA: u32 = 0x01a8_0000;
const CMOS: u32 = 0x0140_0000;
const ARM: u32 = 0x0148_0000;
const IO: u32 = 0x0180_0000;
const CONTROL: u32 = 0x01b0_0000;
const PIC: u32 = 0x0160_0000;
const STATUS: u32 = IO + 64;

fn program(stores: &[(u32, u16)]) -> Arc<[u8]> {
    let mut image = vec![0; 0x10_0000];
    let mut words = stores
        .iter()
        .flat_map(|&(address, value)| {
            let [a, b, c, d] = address.to_le_bytes();
            [
                0x09c0,
                value,
                0x0580,
                u16::from_le_bytes([a, b]),
                u16::from_le_bytes([c, d]),
            ]
        })
        .chain([0xc0ff]); // MOVI, absolute MOVE, then loop forever
    for (dst, op) in image.chunks_mut(2).zip(&mut words) {
        dst.copy_from_slice(&op.to_le_bytes());
    }
    image[0xf_fffc..].copy_from_slice(&0xff80_0000u32.to_le_bytes());
    image.into()
}
fn regions() -> Regions {
    Regions {
        program: program(&[]),
        graphics: vec![0; 64].into(),
        sound: dsp_program(),
    }
}

fn dsp_program() -> Arc<[u8]> {
    // Clear waits. Set a two-word ring, replicate the command in both
    // positions and start SPORT1 from the first. Echo on the reply port.
    let mut ops = vec![0x40_0000u32, 0x93_ffe0, 0x37_8000, 0x34_0014, 0x34_0028];
    for (addr, v) in [(0x3fef, 2), (0x3ff1, 9), (0x3ff2, 0x400f), (0x3fff, 0x800)] {
        ops.extend([0x40_0000 | (v << 4), 0x90_0000 | (addr << 4)]);
    }
    ops.extend([
        0x83_4000, 0x93_4000, 0x93_8000, 0x93_8010, 0x60_0000, 0x0d_0cb0, 0x02_8000,
    ]);
    ops.resize(24, 0);
    let mut rom = vec![0xff; 192];
    for (dst, op) in rom.chunks_mut(8).zip(ops) {
        let [_, a, b, c] = op.to_be_bytes();
        [dst[0], dst[2], dst[4], dst[6]] = [a, b, c, 2];
    }
    rom.into()
}
fn firmware() -> Vec<u8> {
    let mut bytes = vec![0; 4105];
    // TRISB output, RC6 output. Wait for strobe, publish A XOR 0x50
    // and raise RC6 until the falling edge.
    let code = [
        0xc00u16, 6, 0xcbf, 7, 0x4c7, 0x7e7, 0xa05, 0x205, 0xf50, 0x026, 0x5c7, 0x6e7, 0xa0b, 0xa04,
    ];
    for (dst, op) in bytes.chunks_mut(2).zip(code) {
        dst.copy_from_slice(&op.to_le_bytes());
    }
    bytes[4094..4096].copy_from_slice(&0xa00u16.to_le_bytes());
    bytes
}
fn wolf() -> WolfUnitBoard {
    WolfUnitBoard::new(regions(), &firmware()).unwrap()
}

fn williams() -> (Regions, Arc<[u8]>) {
    let mut sound = vec![0; 0x5_0000];
    let mut code = vec![
        0xb6, 0x30, 0x00, // read command
        0xb7, 0x28, 0x00, // DAC
        0xb7, 0x3c, 0x00, // talkback
        0xb7, 0xfb, 0x9c, // overlay RAM
    ];
    for (port, data) in [
        (0x2400u16, 0x20),
        (0x2401, 0x47),
        (0x2400, 0x80),
        (0x2401, 31),
        (0x2400, 8),
        (0x2401, 8),
        (0x2c00, 0x81),
        (0x2c00, 0x10),
    ] {
        let [hi, lo] = port.to_be_bytes();
        code.extend([0x86, data, 0xb7, hi, lo]);
    }
    code.extend([0x20, 0xfe]);
    sound[0x4_c000..0x4_c000 + code.len()].copy_from_slice(&code);
    sound[0x4_fffe..].copy_from_slice(&[0xc0, 0]);
    let mut samples = vec![0; 0x10_0000];
    samples[0x4_0008..0x4_000e].copy_from_slice(&[0, 1, 0, 0, 1, 31]);
    samples[0x4_0100..0x4_0120].fill(0x77);
    let rom = Regions {
        program: program(&[]),
        sound: sound.into(),
        graphics: vec![0xe4, 1, 2, 3].into(),
    };
    (rom, samples.into())
}
fn y_board() -> YUnitBoard {
    let (rom, samples) = williams();
    YUnitBoard::new(
        rom,
        samples,
        core::array::from_fn(|i| 0x9000 + u16::from(i.to_le_bytes()[0])),
    )
}
fn run<const M: u8>(b: &mut Board<M>, at: u64) {
    b.run_until(at, |_| {});
}
fn dma<const M: u8>(b: &mut Board<M>, writes: &[(u32, u16)]) {
    for &(reg, value) in writes {
        b.write(DMA + reg * 16, value);
    }
}
fn pixel<const M: u8>(b: &Board<M>, x: usize, y: usize) -> u16 {
    word(b.hw.video.vram.bytes(), (y * 512 + x) * 2)
}

fn display(model: u8) -> Vec<(u32, u16)> {
    vec![
        (
            IoReg::Htotal.bit_address(),
            if model == WOLF { 505 } else { 252 },
        ),
        (IoReg::Vtotal.bit_address(), 288),
        (IoReg::Veblnk.bit_address(), 20),
        (IoReg::Vsblnk.bit_address(), 274),
        (IoReg::Dpyint.bit_address(), 274),
        (IoReg::Dpyctl.bit_address(), DPYCTL_ENV | DPYCTL_SRE | 16),
    ]
}

#[test]
fn reset_vector_executes_dma_and_display_program() {
    for model in [Y, T, WOLF] {
        let ctrl = if model == Y { 0x01f0_0000 } else { CONTROL };
        let palette = if model == WOLF { 0x0188_0000 } else { IO };
        let mut stores = display(model);
        stores.extend([
            (ctrl, if model == WOLF { 0x800 } else { 32 }),
            (palette + 0x50, 0xfc1f),
            (DMA + 96, 400),
            (DMA + 112, 254),
            (DMA + 144, 5),
            (DMA + if model == Y { 0 } else { 16 }, 0x800c),
            (0x0100_0000, 0x6401),
        ]);
        let rom = Regions {
            program: program(&stores),
            ..regions()
        };
        match model {
            Y => check_screen(YUnitBoard::new(rom, Arc::from([]), [0; 23])),
            T => check_screen(TUnitBoard::new(rom)),
            _ => check_screen(WolfUnitBoard::new(rom, &firmware()).unwrap()),
        }
    }
}
fn check_screen<const M: u8>(mut b: Board<M>) {
    let mut count = 0;
    b.run_until(FRAME_TICKS, |_| count += 1);
    assert_eq!(count, FRAME_TICKS / AUDIO_PERIOD);
    assert_eq!(b.read(0x0100_0000), 0x6401);
    assert_eq!(
        b.cpu().io_reg(IoReg::Intpend) & (INT_X1 | INT_DI),
        INT_X1 | INT_DI
    );
    assert_eq!(b.framebuffer().len(), 400 * 254 * 2);
    assert!(b.framebuffer().chunks_exact(2).all(|p| p == [31, 124]));
    assert_eq!(pixel(&b, 399, 253), if M == Y { 0 } else { 5 });
}

#[test]
fn y_planar_rom_palette_lanes_stride_and_irq_deadline() {
    let (mut rom, samples) = williams();
    let mut gfx = vec![0; 0x40_0001];
    gfx[0] = 0xe4;
    gfx[0x20_0000] = 0x10;
    gfx[0x40_0000] = 0x80;
    gfx[1] = 0x1b;
    rom.graphics = gfx.into();
    let mut b = YUnitBoard::new(rom, samples, [0; 23]);
    assert_eq!(b.read(0x0200_0000), 0x0100);
    assert_eq!(b.read(0x0200_0010), 0x2306);
    b.write(0x01f0_0000, 0x30);
    dma(&mut b, &[(8, 0x1122)]);
    b.write(0, 0x99aa);
    b.write_byte(8, 0xbb);
    assert_eq!([pixel(&b, 0, 0), pixel(&b, 1, 0)], [0x22aa, 0x11bb]);
    dma(
        &mut b,
        &[(6, 4), (7, 2), (2, 24), (1, 8), (5, 1), (0, 0x8032)],
    );
    run(&mut b, 394);
    assert_ne!(b.read(0x01a0_0000) & 0x8000, 0);
    assert_eq!(pixel(&b, 0, 1), 0x2223);
    assert_eq!(pixel(&b, 1, 1), 0x2206);
    assert_eq!(pixel(&b, 2, 1), 0x2201);
    assert_eq!(pixel(&b, 3, 1), 0);
    run(&mut b, 395);
    assert_eq!(pixel(&b, 0, 0), 0x22aa);
    assert_eq!(pixel(&b, 3, 0), 0x2203);
    assert_ne!(b.cpu().io_reg(IoReg::Intpend) & INT_X1, 0);
    b.write(DMA, 0);
    assert_eq!(b.cpu().io_reg(IoReg::Intpend) & INT_X1, 0);
}

#[test]
fn dma2_dda_flips_banked_clip_and_byte_command() {
    let mut rom = regions();
    rom.graphics = vec![1, 2, 3, 4, 5, 6, 7, 8].into();
    let mut b = TUnitBoard::new(rom);
    dma(
        &mut b,
        &[
            (4, 9),
            (5, 5),
            (6, 4),
            (7, 2),
            (8, 0xa500),
            (10, 128),
            (11, 128),
            (12, 4),
            (13, 8),
            (15, 32),
            (12, 3),
            (13, 4),
            (14, 0xa55a),
        ],
    );
    b.write_byte(DMA + 16, 0x33);
    b.write_byte(DMA + 24, 0x80);
    assert_eq!(b.read(DMA), 0x8033);
    assert_eq!(b.read(DMA + 224), 0xa55a);
    run(&mut b, 1575);
    assert_eq!(b.read(DMA), 0x8033);
    run(&mut b, 1576);
    assert_eq!(b.read(DMA), 0x33);
    assert_eq!(pixel(&b, 9, 4), 0);
    assert_eq!(pixel(&b, 8, 4), 0x2501);
    assert_eq!(pixel(&b, 4, 4), 0x2503);
    assert_eq!(pixel(&b, 5, 3), 0x2507);
    assert_eq!(pixel(&b, 3, 3), 0);
    assert_eq!(pixel(&b, 5, 2), 0);
    assert_eq!(pixel(&b, 5, 5), 0);
    b.write(DMA + 240, 0);
    assert_eq!(b.read(DMA + 192), 4);
}

#[test]
fn dma2_packed_rows_skip_decimation_and_unaligned_sources() {
    for depth in 1..=8u16 {
        let mut data = vec![0u8; 32];
        let mut bit = 3;
        let mut push = |v: u16, n: u16| {
            for i in 0..n {
                data[bit / 8] |= u8::from(v & (1 << i) != 0) << (bit & 7);
                bit += 1;
            }
        };
        for values in [[1, 0, 3], [0, 2, 1], [0, 1, 5]] {
            push(0x11, 8);
            for v in values {
                push(v, depth);
            }
        }
        let mut b = TUnitBoard::new(Regions {
            graphics: data.into(),
            ..regions()
        });
        dma(
            &mut b,
            &[
                (2, 3),
                (6, 6),
                (7, 3),
                (8, 0x1200),
                (9, 0x55),
                (11, 512),
                (1, 0x8186 | ((depth & 7) << 12)),
            ],
        );
        run(&mut b, 600);
        assert_eq!(pixel(&b, 1, 0), 0);
        assert_eq!(pixel(&b, 2, 0), 0x1201);
        assert_eq!(pixel(&b, 3, 0), 0x1255);
        assert_eq!(pixel(&b, 2, 1), 0x1255);
        assert_eq!(pixel(&b, 3, 1), 0x1201);
        assert_eq!(pixel(&b, 4, 1), 0x1200 | (5 & ((1 << depth) - 1)));
        assert_eq!(pixel(&b, 5, 1), 0);
    }
}

#[test]
fn pal_ports_cmos_and_cabinet_pinout() {
    let mut b = y_board();
    for page in 0..4 {
        b.write(0x01f0_0000, page << 6);
        b.write(0x01c0_0060, 0);
        b.write(CMOS, page + 10);
        b.write(0x01c0_0060, 512);
        b.write(CMOS, 0xffff);
    }
    for page in 0..4 {
        b.write(0x01f0_0000, page << 6);
        assert_eq!(b.read(CMOS), page + 10);
    }
    for nibble in [13, 12, 9, 0, 8, 0] {
        b.write(0x01c0_0060, nibble << 8);
    }
    assert_eq!(b.read(0x01c0_0060), 0x9001);
    let mut t = TUnitBoard::new(regions());
    t.write(0x00f2_0c60, 0xa55a);
    assert_eq!(t.read(0x01a1_90e0), 0xa55a);
    assert_eq!(t.read(0x01a1_91c0), 0x52ad);
    assert_eq!(t.read(0x01de_f920), 2);
    t.write(CMOS, 1);
    assert_eq!(t.read(CMOS), 0);
    t.write(ARM, 0);
    t.write(CMOS, 2);
    t.write(CMOS, 3);
    assert_eq!(t.read(CMOS), 2);
    let (rom, samples) = williams();
    let mut early = TUnitBoard::adpcm(rom, samples, core::array::from_fn(|i| i.to_le_bytes()[0]));
    early.write(CONTROL, 54 << 9);
    assert_eq!(early.read(CONTROL), 54 << 9);
    assert_eq!(early.read(CONTROL), 55 << 9);
    assert_eq!(early.read(CONTROL), 0);
    let mut w = wolf();
    w.set_inputs(Inputs {
        ports: [0xff8f, 0xff88, 0xfffb],
        dips: 0x5aa5,
    });
    assert_eq!(
        [
            w.read(IO),
            w.read(IO + 16),
            w.read(IO + 32),
            w.read(IO + 48)
        ],
        [0xff8f, 0xff88, 0x5aa5, 0xfffb]
    );
    w.write(ARM, 0);
    w.write(CMOS + 0x5_fff0, 0xf00d);
    w.reset();
    assert_eq!(w.read(CMOS + 0x5_fff0), 0xf00d);
    assert_eq!(w.cmos().len(), 49152);
}

#[test]
fn wolf_pic_strobe_and_reset() {
    assert!(WolfUnitBoard::new(regions(), &[]).is_err());
    let mut w = wolf();
    w.write(IO + 16, 0);
    w.write(PIC, 0x1d);
    run(&mut w, 24_000);
    assert_eq!(w.read(STATUS) & 4096, 0);
    w.write(IO + 16, 32);
    run(&mut w, 48_000);
    assert_eq!(w.read(PIC), 0x5d);
    assert_eq!(w.read(STATUS) & 4096, 4096);
    w.write(PIC, 0);
    run(&mut w, 60_000);
    assert_eq!(w.read(STATUS) & 4096, 0);
    w.write(PIC, 0x12);
    run(&mut w, 84_000);
    assert_eq!(w.read(PIC), 0x52);
}

#[test]
fn command_drives_6809_dac_fm_oki_and_irq_hold() {
    let mut b = y_board();
    b.write(0x01e0_0000, 0x01c0);
    run(&mut b, 10_000);
    assert_eq!(b.read(0x01c0_0010) & 0x4000, 0);
    let mut pcm = Vec::new();
    b.run_until(500_000, |sample| pcm.push(sample));
    assert_ne!(b.read(0x01c0_0010) & 0x4000, 0);
    assert_eq!(b.hw.sound.reply(), 0xc0);
    let Sound::Williams(w) = &mut b.hw.sound else {
        panic!()
    };
    assert_eq!(w.bus.read(0xfb9c), 0xc0);
    assert_eq!(w.bus.fm.registers()[0x20], 0x47);
    assert_eq!(w.bus.oki.status(), 0xf1);
    // Right has only DAC + OKI, left adds FM.
    assert!(pcm.iter().any(|v| v[0] != v[1]));
    assert!(pcm[8][1] > pcm[4][1]);
    b.write(0x01e0_0000, 0);
    assert_eq!(b.hw.sound.level(), [0; 2]);
}

fn dcs<const M: u8>(mut b: Board<M>) {
    let (port, status, empty) = if M == T {
        (0x01d0_1030, 0x01d0_0000, 0x80)
    } else {
        (0x0168_0000, STATUS, 0x800)
    };
    b.write(port, 0x017a);
    assert_eq!(b.read(status) & empty, 0);
    let mut samples = Vec::new();
    b.run_with_pcm(180_000, |_| {}, |v| samples.push(v));
    assert_eq!(b.read(status) & empty, empty);
    assert_eq!(b.read(port), 0x7a);
    assert_eq!(samples, [0x7a; 4]);
    let Sound::Dcs(d) = &mut b.hw.sound else {
        panic!()
    };
    d.bus.0.write_pm(0x800, 0x0044_5566);
    d.bus.0.write_dm(0, 0xabcd);
    assert_eq!(
        d.bus.0.read_pm(0x800),
        if M == T { 0x00ab_cd66 } else { 0x0044_5566 }
    );
    if M == T {
        b.write(port, 0);
    } else {
        b.write(IO + 16, 0x30);
    }
    assert_eq!(b.hw.sound.level(), [0; 2]);
}
#[test]
fn dcs_2k_and_8k_command_to_native_pcm() {
    dcs(TUnitBoard::new(regions()));
    dcs(wolf());
}

#[test]
fn watchdog_kick_defers_reset_and_preserves_battery() {
    let mut w = wolf().with_watchdog(NonZeroU64::new(7000).unwrap());
    w.write(CONTROL, 0x800);
    w.write(ARM, 0);
    w.write(CMOS, 0x789a);
    run(&mut w, 6000);
    w.write(IO + 48, 0);
    run(&mut w, 13000);
    assert_eq!(w.read(CONTROL), 0x800);
    run(&mut w, 13001);
    assert_eq!(w.read(CONTROL), 0);
    assert_eq!(w.read(CMOS), 0x789a);
    assert_eq!(w.cpu().registers().pc, 0xff80_0000);
}

#[test]
fn shift_row_preserves_both_lanes_and_banks() {
    let mut t = TUnitBoard::new(regions());
    t.write(CONTROL, 32);
    t.write(DMA + 128, 0x3412);
    t.write(0, 0x7654);
    t.write(0xff0, 0x9876);
    t.hw.to_shiftreg(0);
    t.hw.from_shiftreg(4096, 0);
    assert_eq!(t.read(4096), 0x7654);
    assert_eq!(t.read(4096 + 0xff0), 0x9876);
    t.write(CONTROL, 0);
    assert_eq!(t.read(4096), 0x3412);
    t.write_byte(4104, 0x11);
    assert_eq!(t.read(4096), 0x1112);
}

fn synced<const M: u8>(board: Board<M>) -> Synced<Board<M>> {
    Synced::new(
        board,
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn prepare_checkpoint<const M: u8>(b: &mut Board<M>, cut: u64) -> u32 {
    if M == Y {
        b.write(0x01f0_0000, 16);
    }
    b.write(if M == WOLF { 0x0188_0110 } else { IO + 0x110 }, 0x6432);
    let palette = if M == WOLF {
        0x018f_fff0
    } else if M == Y {
        0x0181_fff0
    } else {
        0x0187_fff0
    };
    b.write(palette, 0x7654);
    b.write(if M == Y { 0x01c0_0060 } else { ARM }, 0);
    b.write(CMOS, 0x4455);
    b.write(0x0100_0000, 0x9876);
    match M {
        Y => b.write(0x01e0_0000, 0x01c0),
        T => b.write(0x01d0_1030, 0x015a),
        _ => {
            b.write(PIC, 0x1e);
            b.write(0x0168_0000, 0x5a);
        }
    }
    dma(
        b,
        &[(6, 400), (7, 200), (9, 17), (u32::from(M != Y), 0x800c)],
    );
    run(b, cut);
    assert_eq!(pixel(b, 0, 0), 17);
    assert_ne!(b.read(DMA) & 0x8000, 0);
    palette
}

fn restore<const M: u8>(mut b: Board<M>, cut: u64) {
    let palette = prepare_checkpoint(&mut b, cut);
    let mut m = synced(b);
    m.set_cut(Time::arcade(cut));
    let mut checkpoint = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut checkpoint).unwrap();
    let mut scratch = Scratch::new(m.sys.scalars());
    let mut positional = vec![0; top_state::size_bound(&m)];
    top_state::encode(&m, Form::Positional, &mut positional, &mut scratch).unwrap();
    let mut expected = None;
    for pass in 0..3 {
        if pass != 0 {
            m.sys.reset();
            m.sys.write(palette, 0);
            m.sys
                .blocks_mut(|block| assert!(block.fill(0, block.len(), 0)));
            if pass == 1 {
                load(&mut m, &mut checkpoint).unwrap();
            } else {
                top_state::decode(&mut m, Form::Positional, &positional, &mut scratch).unwrap();
            }
        }
        assert_eq!(m.sys.tick(), cut);
        assert_eq!(m.sys.read(palette), 0x7654);
        assert_eq!(m.sys.read(CMOS), 0x4455);
        assert_eq!(m.sys.read(0x0100_0000), 0x9876);
        let mut audio = Vec::new();
        if pass != 0 {
            m.sys.run_until(128_901, |v| audio.push(v));
        }
        m.sys.run_until(FRAME_TICKS, |v| audio.push(v));
        m.set_cut(Time::arcade(FRAME_TICKS));
        assert_eq!(pixel(&m.sys, 399, 199), 17);
        assert_eq!(word(m.sys.framebuffer(), 0), 0x6432);
        assert!(audio.iter().any(|&v| v != [0; 2]));
        if M == WOLF {
            assert_eq!(m.sys.read(PIC), 0x5e);
        }
        let mut end = Slot::new(&m, m.sys.scalars());
        save(&mut m, &mut end).unwrap();
        let actual = (
            hash_slot(&end).unwrap().root,
            audio,
            m.sys.framebuffer().to_vec(),
        );
        if let Some(first) = &expected {
            assert_eq!(first, &actual);
        } else {
            expected = Some(actual);
        }
    }
}

#[test]
fn y_state_mid_command_hold_and_dma() {
    let (mut rom, samples) = williams();
    rom.program = program(&display(Y));
    restore(YUnitBoard::new(rom, samples, [0; 23]), 10_001);
}
#[test]
fn t_state_mid_sport_and_dma() {
    let rom = Regions {
        program: program(&display(T)),
        ..regions()
    };
    restore(TUnitBoard::new(rom), 32_333);
}
#[test]
fn wolf_state_mid_pic_sport_and_dma() {
    let rom = Regions {
        program: program(&display(WOLF)),
        ..regions()
    };
    restore(WolfUnitBoard::new(rom, &firmware()).unwrap(), 21_601);
}

#[test]
fn y_four_and_eight_bit_source_wiring() {
    for (mode, source, expected) in [
        (YGraphics::Planar4, vec![0xe4], 0x0100),
        (YGraphics::Lanes8, vec![0xab], 0x00ab),
        (YGraphics::Unpacked8, vec![0x4b, 0x7d], 0x7d4b),
    ] {
        let mut b = YUnitBoard::with_graphics(
            Regions {
                graphics: source.into(),
                ..regions()
            },
            Arc::from([]),
            [0; 23],
            mode,
        );
        if matches!(mode, YGraphics::Planar4) {
            assert_eq!(b.read(0x0200_0000), 0x1100);
        }
        b.write(0x01f0_0000, 32);
        dma(&mut b, &[(6, 2), (7, 1), (0, 0x8003)]);
        run(&mut b, 100);
        assert_eq!(b.read(0), expected);
    }
}

#[test]
fn dma2_lr_skip_and_destination_wrap() {
    let mut b = wolf();
    dma(
        &mut b,
        &[
            (0, 0x0102),
            (4, 1022),
            (5, 511),
            (6, 5),
            (7, 2),
            (9, 77),
            (1, 0x804c),
        ],
    );
    run(&mut b, 493);
    for row in [511, 0] {
        assert_eq!(pixel(&b, 0, row), 77);
        assert_eq!(pixel(&b, 1, row), 77);
        assert_eq!(pixel(&b, 2, row), 0);
    }
}

#[test]
fn restore_mid_gsp_pixel_transfer() {
    use top_tms34010::{ST_PB, b_reg};
    let mut rom = regions();
    let mut image = program(&[(IoReg::Psize.bit_address(), 16)]).to_vec();
    image[10..14].copy_from_slice(&[0, 15, 255, 192]); // PIXBLT L,L and loop
    rom.program = image.into();
    let mut t = TUnitBoard::new(rom);
    t.write(CONTROL, 32);
    for i in 0..32u16 {
        t.write(16 * u32::from(i), 0x4100 + i);
    }
    t.cpu.set_b(b_reg::DADDR, 4096);
    t.cpu.set_b(b_reg::DYDX, 0x0001_0020);
    let mut m = synced(t);
    for _ in 0..100 {
        let next = m.sys.hw.clock.gsp + 1;
        run(&mut m.sys, next);
        if m.sys.cpu.registers().st & ST_PB != 0 {
            break;
        }
    }
    assert_ne!(m.sys.cpu.registers().st & ST_PB, 0);
    assert_eq!(m.sys.read(4096), 0x4100);
    assert_eq!(m.sys.read(4096 + 31 * 16), 0);
    m.set_cut(Time::arcade(m.sys.tick()));
    let mut slot = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut slot).unwrap();
    m.sys.reset();
    load(&mut m, &mut slot).unwrap();
    run(&mut m.sys, 200_000);
    assert_eq!(m.sys.read(4096 + 31 * 16), 0x411f);
}

#[test]
fn state_rejects_different_pic_and_inconsistent_cut() {
    let mut w = wolf();
    run(&mut w, 4001);
    let mut image = firmware();
    image[4104] = 1;
    let other = WolfUnitBoard::new(regions(), &image).unwrap();
    assert_eq!(
        WolfUnitBoard::validate(&w.scalars(), other.config()),
        Err(top_state::StateError::Identity)
    );
    assert_eq!(
        WolfUnitBoard::validate_cut(&w.scalars(), w.config(), Time::arcade(4000)),
        Err(top_state::StateError::InvalidScalar)
    );
}

#[test]
fn banked_graphics_and_program_mirror() {
    let mut data = vec![0; 0x80_0002];
    data[..2].copy_from_slice(&[11, 22]);
    data[0x80_0000..].copy_from_slice(&[33, 44]);
    let mut b = TUnitBoard::new(Regions {
        graphics: data.into(),
        ..regions()
    });
    assert_eq!(b.read(0x1fff_fff0), 0xff80);
    assert_eq!(b.read(0x0200_0000), 0x160b);
    b.write(0x01f0_0000, 128);
    assert_eq!(b.read(0x0200_0000), 0x2c21);
    let mut w = WolfUnitBoard::new(
        Regions {
            graphics: b.hw.video.gfx,
            ..regions()
        },
        &firmware(),
    )
    .unwrap();
    w.write(CONTROL, 256);
    assert_eq!(w.read(0x0200_0000), 0x2c21);
}

#[test]
fn y_uses_full_palette_ram_and_alternating_erase_rows() {
    let (mut rom, samples) = williams();
    rom.program = program(&display(Y));
    let mut b = YUnitBoard::new(rom, samples, [0; 23]);
    for i in 0..8192u16 {
        b.write(IO + 16 * u32::from(i), i ^ 0x4210);
    }
    b.write(0x01f0_0000, 32);
    b.write(DMA + 128, 0xcaca);
    b.write(0, 0x3535);
    b.write(4096, 0x3535);
    b.write(510 * 4096, 0x1212);
    b.write(511 * 4096, 0x2323);
    run(&mut b, 23 * LINE_TICKS);
    assert_eq!(word(b.framebuffer(), 0), 0xaf5 ^ 0x4210);
    assert_eq!(b.read(0), 0x1212);
    assert_eq!(b.read(4096), 0x2323);
    let mut m = synced(b);
    m.set_cut(Time::arcade(m.sys.tick()));
    let mut slot = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut slot).unwrap();
    assert!(m.sys.hw.video.palette.fill(0, 16384, 0));
    load(&mut m, &mut slot).unwrap();
    for i in 0..8192u16 {
        assert_eq!(m.sys.read(IO + 16 * u32::from(i)), i ^ 0x4210);
    }
}

#[test]
fn williams_bank_boundaries_and_host_strobes() {
    let (mut rom, samples) = williams();
    let mut data = rom.sound.to_vec();
    for bank in 0..8u8 {
        data[0x1_0000 + usize::from(bank) * 0x8000] = bank + 1;
    }
    rom.sound = data.into();
    let mut b = TUnitBoard::adpcm(rom, samples, [0; 56]);
    b.write(0x01d0_1030, 0x0312);
    assert_eq!(b.read(0x01d0_0000), 1);
    b.write(0x01d0_1030, 0x0134);
    assert_eq!(b.read(0x01d0_0000), 0);
    run(&mut b, 30_000);
    assert_eq!(b.read(0x01d0_0000), 1);
    assert_eq!(b.read(0x01d0_1020), 0x34);
    let Sound::Williams(w) = &mut b.hw.sound else {
        panic!()
    };
    for bank in 0..8 {
        w.bus.write(0x23ff, bank);
        assert_eq!(w.bus.read(0x4000), bank + 1);
        assert_eq!(w.bus.read(0xfffe), 0xc0);
    }
}

// Check the actual board and chip layouts emitted for each cabinet.
struct Sections(Vec<[u8; 4]>);

struct Wire(Vec<u8>);
impl top_state::Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

impl file::Visitor for Sections {
    fn section<S: ScalarState>(
        &mut self,
        path: [u8; 4],
        schema: &file::Schema<S>,
        state: &mut S,
    ) -> Result<(), file::Error> {
        assert_eq!(path, [u8::try_from(self.0.len() + 1).unwrap(), 0, 0, 0]);
        file::assert_locked_layout(schema.tag, schema.version, file::layout::<S>());
        self.0.push(schema.tag);
        let mut wire = Wire(Vec::new());
        state.write_file_scalars(&mut wire);
        assert_eq!(wire.0.len(), state.file_len());
        let mut input = &wire.0[..];
        state.read_file_scalars(&mut input)?;
        assert!(input.is_empty());
        Ok(())
    }
    fn reading(&self) -> bool {
        false
    }
    fn migrated(&mut self) {
        panic!()
    }
}

fn sections<const M: u8>(board: &Board<M>) -> Vec<[u8; 4]> {
    let mut visitor = Sections(Vec::new());
    let mut snapshot = board.scalars();
    snapshot.visit_file(&mut visitor).unwrap();
    Board::<M>::validate(&snapshot, board.config()).unwrap();
    visitor.0
}

#[test]
fn active_board_and_chip_sections_follow_the_arcade_plan() {
    assert_eq!(
        sections(&y_board()),
        [
            *b"AMYB", *b"AMYV", *b"T340", *b"AMSA", *b"M689", *b"YM21", *b"M629"
        ]
    );
    let (rom, samples) = williams();
    assert_eq!(
        sections(&TUnitBoard::adpcm(rom, samples, [0; 56])),
        [
            *b"AMTB", *b"AMTV", *b"T340", *b"AMSA", *b"M689", *b"YM21", *b"M629"
        ]
    );
    assert_eq!(
        sections(&TUnitBoard::new(regions())),
        [*b"AMTB", *b"AMTV", *b"T340", *b"DCS0", *b"AD21"]
    );
    assert_eq!(
        sections(&wolf()),
        [*b"AMWB", *b"AMTV", *b"T340", *b"DCS0", *b"AD21", *b"P16C"]
    );
}

#[test]
fn dma_interrupt_grows_checkpoint_and_reti_resumes_pixel_transfer() {
    use top_tms34010::{ST_IE, ST_PB, ST_RESET, b_reg};
    let mut image = program(&[
        (IoReg::Psize.bit_address(), 16),
        (IoReg::Intenb.bit_address(), INT_X1),
    ])
    .to_vec();
    // EINT, PIXBLT L,L and loop. INT1 vectors to a RETI in program ROM.
    image[20..26].copy_from_slice(&[0x60, 0x0d, 0, 0x0f, 0xff, 0xc0]);
    image[0x100..0x102].copy_from_slice(&0x0940u16.to_le_bytes());
    image[0xf_fff8..0xf_fffc].copy_from_slice(&0xff80_0800u32.to_le_bytes());
    let mut b = TUnitBoard::new(Regions {
        program: image.into(),
        ..regions()
    });
    b.write(CONTROL, 32);
    b.cpu.set_a(15, 0x0101_0000);
    b.cpu.set_b(b_reg::DADDR, 4096);
    b.cpu.set_b(b_reg::DYDX, 0x0001_0020);
    b.write(31 * 16, 0x7ffc);
    let mut m = synced(b);
    for _ in 0..20 {
        let at = m.sys.hw.clock.gsp + 1;
        run(&mut m.sys, at);
        if m.sys.cpu.registers().st & ST_PB != 0 {
            break;
        }
    }
    assert_eq!(m.sys.cpu.registers().st & (ST_IE | ST_PB), ST_IE | ST_PB);
    let initial = top_state::size_bound(&m);
    dma(&mut m.sys, &[(6, 1), (7, 1), (1, 0x8000)]);
    let at = m.sys.hw.clock.gsp + 1;
    run(&mut m.sys, at);
    assert_eq!(m.sys.cpu.registers().pc, 0xff80_0800);
    assert_eq!(m.sys.cpu.registers().st, ST_RESET);
    assert_eq!(m.sys.cpu.gfx_stack_len(), 1);
    assert_eq!(sections(&m.sys)[2], *b"T340");
    m.set_cut(Time::arcade(at));
    let mut bytes = vec![0; top_state::size_bound(&m)];
    assert!(bytes.len() > initial);
    let mut scratch = Scratch::new(m.sys.scalars());
    top_state::encode(&m, Form::Positional, &mut bytes, &mut scratch).unwrap();
    m.sys.reset();
    assert_eq!(top_state::size_bound(&m), initial);
    top_state::decode(&mut m, Form::Positional, &bytes, &mut scratch).unwrap();
    assert_eq!(m.sys.cpu.gfx_stack_len(), 1);
    m.sys.write(DMA + 16, 0);
    run(&mut m.sys, 200_000);
    assert_eq!(m.sys.cpu.gfx_stack_len(), 0);
    assert_eq!(m.sys.read(4096 + 31 * 16), 0x7ffc);
    assert_eq!(top_state::size_bound(&m), initial);
}

#[test]
fn truncated_cpu_section_leaves_board_scalars_unchanged() {
    let mut b = wolf();
    let mut original = b.scalars();
    run(&mut b, 41_999);
    let mut wire = Wire(Vec::new());
    b.scalars().write_scalars(&mut wire);
    wire.0.pop();
    assert!(original.read_scalars(&mut &wire.0[..]).is_err());
    assert_eq!(original.tick(), 0);
    wire.0.clear();
    b.scalars().write_file_scalars(&mut wire);
    wire.0.pop();
    assert!(original.read_file_scalars(&mut &wire.0[..]).is_err());
    assert_eq!(original.tick(), 0);
}
