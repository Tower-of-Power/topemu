// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{FrameSink, PixelCode, Span, pcfx::PcfxSample};
use top_time::Time;
use top_v810::{Space, Width};

use crate::{
    Play, RunOutcome, System,
    pcfx::{
        Pcfx, PcfxBios, PcfxHostEvent, PcfxProfile, PcfxVdc, PcfxVdcSpace, board::PCFX_BIOS_SIZE,
    },
};

use super::{LINE, Q};

fn boot() -> System<Pcfx> {
    let bios = PcfxBios::synthetic(vec![0; PCFX_BIOS_SIZE].into_boxed_slice()).unwrap();
    System::pcfx_power_on(PcfxProfile::console(&bios, false), bios, NonZeroU64::MIN).unwrap()
}

fn write(core: &mut System<Pcfx>, at: u64, space: Space, address: u32, width: Width, data: u32) {
    core.submit_pcfx(
        Time::pcfx(at),
        PcfxHostEvent::Write {
            space,
            address,
            width,
            data,
        },
    )
    .unwrap();
}

fn io(core: &mut System<Pcfx>, at: u64, address: u32, data: u16) {
    write(core, at, Space::Io, address, Width::Half, u32::from(data));
}

fn register(core: &mut System<Pcfx>, at: u64, port: u32, ar: u16, data: u16) {
    io(core, at, port, ar);
    io(core, at, port + 4, data);
}

fn palette(core: &mut System<Pcfx>, at: u64, address: u16, word: u16) {
    register(core, at, 0x300, 1, address);
    register(core, at, 0x300, 2, word);
}

fn run(core: &mut System<Pcfx>, at: u64, sink: &mut impl FrameSink) {
    let target = Time::pcfx(at);
    assert_eq!(
        core.run_pcfx_with_output(&mut Play, target, sink),
        RunOutcome::Reached(target)
    );
}

fn start(raster: u16) -> u64 {
    294 * Q + u64::from(raster - 1) * LINE
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Picture(Vec<(u16, u64, usize, PixelCode)>);

impl FrameSink for Picture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        assert_eq!(span.start, start(span.raster));
        self.0
            .push((span.raster, span.period, codes.len(), codes[0]));
    }
}

impl Picture {
    fn yuv(&self, raster: u16) -> Option<PcfxSample> {
        let line = self.0.iter().find(|line| line.0 == raster)?;
        PcfxSample::decode(line.3)
    }
}

fn setup_rainbow(core: &mut System<Pcfx>) {
    // Palette-2 RLE (three runs of 256 pixels) followed by a JPEG null run
    // of 16 macroblocks. The two bytes at each KRAM address travel low first.
    let stream = [
        0xff, 0xf0, 0, 11, 0x20, 0xff, 0, 0x20, 0xff, 0, 0x20, 0xff, 0, 0, 0, 0, 0xff, 0xf8, 0, 5,
        0xf7, 0xee, 0xf0, 0, 0, 0,
    ];
    let kram = core.machine.sys.bus.king.kram_mut();
    for (i, pair) in stream.chunks_exact(2).enumerate() {
        assert!(kram.set16w(0x1000 + i, u16::from_le_bytes([pair[0], pair[1]])));
    }
    // Two words for each of the 32 lines of the 16-pixel KING bitmap.
    for i in 0..64 {
        assert!(kram.set16w(i, 0x5555));
    }
    let mut set = |address, word| {
        let beat = top_v810::Beat {
            space: Space::Io,
            address,
            width: Width::Half,
            write: Some(u32::from(word)),
            ..top_v810::Beat::default()
        };
        assert!(core.machine.sys.bus.access(beat, 0).is_some());
    };
    let reg = |set: &mut dyn FnMut(u32, u16), port, index, word| {
        set(port, index);
        set(port + 4, word);
    };
    for (index, word) in [
        (0x10, 1),
        (0x12, 4),
        (0x2c, 0x45),
        (0x13, 0),
        (0x14, 0),
        (0x40, 1),
        (0x41, 0x1000),
        (0x42, 6),
        (0x43, 2),
    ] {
        reg(&mut set, 0x600, index, word);
    }
    for _ in 1..16 {
        reg(&mut set, 0x600, 0x14, 0x100);
    }
    reg(&mut set, 0x600, 0x15, 1);
    set(0x204, 1);
    set(0x208, 0xf0);
    for (index, word) in [
        (0, 0x4400),
        (8, 0x0300),
        (9, 1),
        (10, 0x7070),
        (11, 0x8080),
        (12, 0x8080),
    ] {
        reg(&mut set, 0x300, index, word);
    }
    for (index, word) in [(0, 0x1088), (1, 0x3088), (2, 0x6088)] {
        reg(&mut set, 0x300, 1, index);
        reg(&mut set, 0x300, 2, word);
    }
}

#[test]
fn rainbow_kram_strips_reach_the_mixer_with_line_latched_palette_priority_and_key() {
    let mut core = boot();
    setup_rainbow(&mut core);
    palette(&mut core, start(22), 2, 0x7888);
    register(&mut core, start(23), 0x300, 9, 5);
    register(&mut core, start(37), 0x300, 8, 0x0700);
    register(&mut core, start(38), 0x300, 10, 0x7171);
    register(&mut core, start(39), 0x300, 0, 0x4408);

    let mut blanking = Picture::default();
    run(&mut core, start(22), &mut blanking);
    assert!(blanking.0.is_empty());
    assert_eq!(core.pcfx_encoder().status & 0x8000, 0);

    // Cut in the active display, with a fetched KING row, promoted Rainbow
    // strip, sampled palette and part of the VDC dot line in flight.
    run(&mut core, start(22) + 243 * Q + 1, &mut ());
    assert!(core.pcfx_encoder().vdc_dots > 0);
    assert!(core.pcfx_encoder().status & 0x8000 != 0);
    assert_eq!(core.pcfx_rainbow_height(), 16);
    assert_eq!(
        core.pcfx_peek_rainbow_line(2).unwrap()[0],
        top_huc6271::Pixel::Palette(2)
    );
    assert_eq!(core.pcfx_peek_palette(2), Some(0x7888));
    let mut slot = core.slot();
    let mut positional = vec![0; core.pcfx_positional_len()];
    let mut scratch = core.state_scratch();
    let mut file_tools = core.pcfx_file_tools().unwrap();
    let mut file = vec![0; file_tools.bound];
    core.save(&mut slot).unwrap();
    core.pcfx_encode(&mut positional, &mut scratch).unwrap();
    let len = core.pcfx_save_file(&mut file, &mut file_tools).unwrap();

    let render = |core: &mut System<Pcfx>| {
        let mut picture = Picture::default();
        run(core, start(40) + 1024 * Q + 1, &mut picture);
        assert_eq!(core.pcfx_encoder().status & 0x8000, 0);
        picture
    };
    let expected = render(&mut core);
    for (raster, y) in [
        (22, 0x60),
        (23, 0x78),
        (24, 0x30),
        (38, 0x30),
        (39, 0x70),
        (40, 0x70),
    ] {
        assert_eq!(
            expected.yuv(raster),
            Some(PcfxSample::Yuv([y, 128, 128])),
            "raster {raster}"
        );
    }
    assert_eq!(expected.0.first().unwrap().0, 22);
    assert_eq!(expected.0.first().unwrap().1, 4 * Q);
    assert_eq!(expected.0.last().unwrap().1, Q);
    assert_eq!(expected.0.last().unwrap().2, 1024);
    assert_eq!(core.pcfx_rainbow_height(), 32);

    core.load(&mut slot).unwrap();
    assert_eq!(render(&mut core), expected);
    core.pcfx_decode(&positional, &mut scratch).unwrap();
    assert_eq!(render(&mut core), expected);
    core.pcfx_load_file(&file[..len], &mut file_tools).unwrap();
    assert_eq!(render(&mut core), expected);
}

#[test]
fn vdc_ports_wait_on_their_own_dma_and_expose_separate_physical_spaces() {
    let mut core = boot();
    for (port, aperture, data, at) in [
        (0x400, 0xb400_0000, 0xabcd_1234, 0),
        (0x500, 0xb800_0000, 0x6789_ef01, 96 * Q),
    ] {
        register(&mut core, at, port, 0, 0xfffe);
        write(&mut core, at, Space::Io, port + 1, Width::Byte, 2);
        // The second half of a native store must wait for the first VRAM
        // write, while preserving the original pair and write address.
        write(&mut core, at, Space::Memory, aperture, Width::Word, data);
        let dma = at + 64 * Q;
        for (reg, value) in [(0x0f, 2), (0x10, 0xffff), (0x11, 4), (0x12, 0)] {
            register(&mut core, dma, port, reg, value);
        }
    }

    run(&mut core, 95 * Q, &mut ());
    assert_eq!(core.pcfx_peek(Space::Io, 0x401, Width::Byte), 0x10);
    assert_eq!(core.pcfx_peek(Space::Io, 0xe00, Width::Half) & 0x0a, 8);
    run(&mut core, 192 * Q, &mut ());
    assert_eq!(core.pcfx_peek(Space::Io, 0xe00, Width::Half) & 0x0a, 0x0a);
    for (chip, lo, hi) in [(PcfxVdc::A, 0x1234, 0xabcd), (PcfxVdc::B, 0xef01, 0x6789)] {
        let vram = |word| core.pcfx_peek_vdc(chip, PcfxVdcSpace::Vram, word);
        assert_eq!(vram(0xfffe), Some(lo));
        assert_eq!(vram(0xffff), Some(hi));
        assert_eq!(vram(4), Some(hi));
        assert_eq!(vram(0x1_0000), None);
        assert_eq!(core.pcfx_peek_vdc(chip, PcfxVdcSpace::Satb, 255), Some(0));
        assert_eq!(core.pcfx_peek_vdc(chip, PcfxVdcSpace::Satb, 256), None);
    }
}

#[test]
fn interlaced_field_cut_samples_the_new_parity_at_wrap() {
    use top_bus::av::Parity;

    let mut core = boot();
    register(&mut core, 0, 0x300, 0, 2);
    let initial = core.pcfx_field();
    assert_eq!(
        core.run_pcfx_field(&mut Play, initial, &mut ()),
        RunOutcome::Reached(initial.target)
    );
    assert_eq!(
        core.pcfx_field_info(initial).unwrap().parity,
        Parity::Progressive
    );
    for (lines, parity) in [(262, Parity::Odd), (263, Parity::Even)] {
        let field = core.pcfx_field();
        assert_eq!(field.target.edge - field.start.edge, lines * LINE);
        assert_eq!(
            core.run_pcfx_field(&mut Play, field, &mut ()),
            RunOutcome::Reached(field.target)
        );
        let info = core.pcfx_field_info(field).unwrap();
        assert!(info.complete);
        assert_eq!(info.parity, parity);
    }
}

#[test]
fn upper_vdc_pen_wins_and_transparent_upper_pen_reveals_lower_vdc() {
    use top_bus::av::{FieldWriter, SourceId, SourceLine, SourceSpan};
    use top_huc6270::Vdc;

    let mut core = boot();
    for (chip, pattern, port) in [(0, 0x00ff, 0x400), (1, 0xf000, 0x500)] {
        let mut words = vec![0x0100; 0x1_0000];
        words[0x1000..0x1008].fill(pattern);
        words[0x1008..0x1010].fill(0);
        core.machine.sys.bus.vdc[chip]
            .restore_block(Vdc::VRAM_BLOCK, &words)
            .unwrap();
        register(&mut core, 0, port, 5, 0x80);
        // HDS = 24 dots, putting HDW at encoder display clock zero.
        register(&mut core, 0, port, 0x0a, 0x0200);
    }
    register(&mut core, 0, 0x300, 0, 0x0100);
    palette(&mut core, 0, 1, 0x2888);
    palette(&mut core, 0, 2, 0x5888);

    // The first external VSYNC latches both VDCs out of burst mode.
    let first = core.pcfx_field();
    core.run_pcfx_field(&mut Play, first, &mut ());
    let field = core.pcfx_field();
    let mut lines = vec![SourceLine::default(); 240];
    let mut spans = vec![SourceSpan::default(); 240];
    let mut codes = vec![PixelCode(0); 240 * 256];
    let mut sink = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    assert_eq!(
        core.run_pcfx_field(&mut Play, field, &mut sink),
        RunOutcome::Reached(field.target)
    );
    let packet = sink.finish_source(core.pcfx_field_info(field).unwrap(), SourceId::PcfxMixer, 0);
    assert_eq!(packet.lines[0].raster, 22);
    assert_eq!(
        PcfxSample::decode(packet.codes[1]),
        Some(PcfxSample::Yuv([0x58, 128, 128]))
    );
    assert_eq!(
        PcfxSample::decode(packet.codes[5]),
        Some(PcfxSample::Yuv([0x28, 128, 128]))
    );
}

#[test]
fn fxga_dots_take_the_lower_encoder_palette_path() {
    let bios = PcfxBios::synthetic(vec![0; PCFX_BIOS_SIZE].into_boxed_slice()).unwrap();
    let mut core =
        System::pcfx_power_on(PcfxProfile::fxga(&bios, false), bios, NonZeroU64::MIN).unwrap();
    assert_eq!(core.machine.sys.bus.king.register_latch(0x61), 1);
    let aurora = &mut core.machine.sys.bus.fxga.as_mut().unwrap().aurora;
    let [_, front, ..] = aurora.memory_mut();
    let len = front.len();
    assert!(front.fill(0, len, 1)); // 0x0101 in the 12-bit indexed mode.
    io(&mut core, 0, 0x0050_0028, 0x8000); // SEL.
    io(&mut core, 0, 0x0050_002c, 0);
    for word in [0x9302, 0x0600, 0xbeef, 0x9502, 0x0001, 0xbeef] {
        io(&mut core, 0, 0x0050_0000, word);
    }
    register(&mut core, 0, 0x300, 0, 0x0300);
    register(&mut core, 0, 0x300, 4, 0x0100); // Sprite palette base 2.
    palette(&mut core, 0, 3, 0x7888);
    let mut picture = Picture::default();
    run(&mut core, start(22) + 1024 * Q + 1, &mut picture);
    assert_eq!(picture.yuv(22), Some(PcfxSample::Yuv([0x78, 0x80, 0x80])));
    for (reg, value) in [
        (0x0d, 0x2888),
        (0x0e, 0x4004),
        (0x0f, 1),
        (0x10, 0x444),
        (0x11, 0x444),
    ] {
        register(&mut core, start(23) - Q, 0x300, reg, value);
    }
    run(&mut core, start(23) + 1024 * Q + 1, &mut picture);
    assert_eq!(picture.yuv(23), Some(PcfxSample::Yuv([0x50, 0x80, 0x80])));

    io(&mut core, start(24), 0x0050_0028, 0);
    run(&mut core, start(24) + 1024 * Q + 1, &mut picture);
    assert_eq!(picture.yuv(24), Some(PcfxSample::Yuv([0x28, 0x80, 0x80])));
}

#[test]
fn sixteen_wide_sprites_fit_after_a_full_width_line() {
    use top_huc6270::Vdc;

    let mut core = boot();
    let vdc = &mut core.machine.sys.bus.vdc[0];
    let mut words = vec![0; 0x1_0000];
    words[0x1000..0x1010].fill(0xffff); // Pattern 0x40, plane 0.
    // Sixteen sprites side by side on the first lines, covering 256 dots.
    let table = 0x7f00;
    for (index, sprite) in words[table..table + 64].chunks_exact_mut(4).enumerate() {
        let x = u16::try_from(index * 16).unwrap() + 32;
        sprite.copy_from_slice(&[64, x, 0x80, 0x80]);
    }
    vdc.restore_block(Vdc::VRAM_BLOCK, &words).unwrap();
    for (index, word) in [
        (0x0a, 0x0202),
        (0x0b, 0x041f),
        (0x0c, 0x1102),
        (0x0d, 239),
        (0x0e, 2),
        (0x0f, 0x10),
        (0x13, 0x7f00),
        (0x05, 0xc0),
    ] {
        register(&mut core, 0, 0x400, index, word);
    }
    register(&mut core, 0, 0x300, 0, 0x0200);
    register(&mut core, 0, 0x300, 4, 0);
    register(&mut core, 0, 0x300, 8, 0x0010);
    palette(&mut core, 0, 1, 0x7888);
    for _ in 0..3 {
        let field = core.pcfx_field();
        core.run_pcfx_field(&mut Play, field, &mut ());
    }
    // The wrap is on the raster step at clock 1072 of a line. Read the last
    // dot of a line that is well inside the sprites.
    let line = core.machine.sys.bus.video.wrap + 24 * LINE - 1072 * Q;
    run(&mut core, line + LINE + 1024 * Q, &mut ());
    let dots = core.pcfx_encoder().vdc_dots;
    assert_eq!(dots, 256);
    for dot in 0..256 {
        let (lower, _) = core.machine.sys.bus.encoder.peek_vdc_dot(dot).unwrap();
        assert_eq!(lower.bits() & 0x10f, 0x101, "dot {dot}");
    }
}

fn read_status(core: &mut System<Pcfx>) {
    let beat = top_v810::Beat {
        space: Space::Io,
        address: 0x400,
        width: Width::Half,
        ..top_v810::Beat::default()
    };
    assert!(core.machine.sys.bus.access(beat, 0).is_some());
}

#[test]
fn standard_240_line_timing_ends_its_display_before_the_next_vsync() {
    let mut core = boot();
    for (index, word) in [
        (0x0a, 0x0202),
        (0x0b, 0x041f),
        (0x0c, 0x1102),
        (0x0d, 239),
        (0x0e, 2),
        (0x05, 0x88),
    ] {
        register(&mut core, 0, 0x400, index, word);
    }
    run(&mut core, start(1), &mut ());
    let mut wrap = core.machine.sys.bus.video.wrap;
    // Three VSW lines and nineteen VDS lines put relative line 0 on raster 22,
    // the first active line, in long and short fields.
    // The first field starts mid-sync, so its vertical blank does not count.
    run(&mut core, wrap + 20 * LINE, &mut ());
    read_status(&mut core);
    for _ in 0..3 {
        run(&mut core, wrap + 21 * LINE + 600 * Q, &mut ());
        let before = core.pcfx_vdc(PcfxVdc::A).beam();
        assert_eq!((before.line, before.vertical_display), (21, false));
        run(&mut core, wrap + 22 * LINE + 600 * Q, &mut ());
        let first = core.pcfx_vdc(PcfxVdc::A).beam();
        assert_eq!((first.line, first.vertical_display), (22, true));
        assert_eq!(first.relative_line, 0);
        assert!(!core.pcfx_vdc(PcfxVdc::A).irq());
        wrap = core.machine.sys.bus.video.wrap;
        run(&mut core, wrap + LINE, &mut ());
        let vdc = core.pcfx_vdc(PcfxVdc::A);
        assert!(!vdc.beam().vertical_display);
        assert!(vdc.irq(), "vertical blank is latched once the display ends");
        read_status(&mut core);
        assert!(!core.pcfx_vdc(PcfxVdc::A).irq());
    }
}
