// SPDX-License-Identifier: MPL-2.0
//! Media-free debugger tests for the `WonderSwan` family extension.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_host_api::{
    AddressSpace, AudioSink, CoreSession, DebugError, Effect, EffectSink, ExecutionPhase,
    FamilyCommand, FrameOutputs, PcmBatch, Probe, RunControl, RunOutcome, SourceId, StateContext,
    StateSource, VideoOut, WSWAN_BUS, WSWAN_CART_EEPROM, WSWAN_CPU, WSWAN_EEPROM, WSWAN_MAP_CELLS,
    WSWAN_PORTS, WSWAN_RAM, WSWAN_ROM, WSWAN_SAVE, WSWAN_SPRITES, WorkspaceCommand, WswanCommand,
    WswanMapperKind, WswanModel, WswanProbeExt, WswanVideoMode,
    clock::{CivilTime, ClockChoice},
};

use super::{Cartridge, Images, Model, WswanSession};

const FIXED_CLOCK: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);

/// Tiny V30MZ assembler for synthetic media-free test cartridges.
#[derive(Default)]
struct Program {
    bytes: Vec<u8>,
}

impl Program {
    fn out(&mut self, port: u8, value: u8) -> &mut Self {
        self.bytes.extend_from_slice(&[0xB0, value, 0xE6, port]);
        self
    }

    fn mov_ds_zero(&mut self) -> &mut Self {
        // XOR AX, AX ; MOV DS, AX
        self.bytes.extend_from_slice(&[0x31, 0xC0, 0x8E, 0xD8]);
        self
    }

    fn store_byte(&mut self, addr: u16, value: u8) -> &mut Self {
        let [lo, hi] = addr.to_le_bytes();
        self.bytes.extend_from_slice(&[0xC6, 0x06, lo, hi, value]);
        self
    }

    fn store_word(&mut self, addr: u16, value: u16) -> &mut Self {
        let [lo, hi] = addr.to_le_bytes();
        let [vlo, vhi] = value.to_le_bytes();
        self.bytes
            .extend_from_slice(&[0xC7, 0x06, lo, hi, vlo, vhi]);
        self
    }

    fn mov_ax(&mut self, value: u16) -> &mut Self {
        let [lo, hi] = value.to_le_bytes();
        self.bytes.extend_from_slice(&[0xB8, lo, hi]);
        self
    }

    fn mov_cx(&mut self, value: u16) -> &mut Self {
        let [lo, hi] = value.to_le_bytes();
        self.bytes.extend_from_slice(&[0xB9, lo, hi]);
        self
    }

    fn mov_dx(&mut self, value: u16) -> &mut Self {
        let [lo, hi] = value.to_le_bytes();
        self.bytes.extend_from_slice(&[0xBA, lo, hi]);
        self
    }

    fn mov_bx(&mut self, value: u16) -> &mut Self {
        let [lo, hi] = value.to_le_bytes();
        self.bytes.extend_from_slice(&[0xBB, lo, hi]);
        self
    }

    fn cli_hlt(&mut self) -> &mut Self {
        self.bytes.extend_from_slice(&[0xFA, 0xF4]);
        self
    }

    fn cartridge(&self, save: u8, rtc: bool) -> Cartridge {
        let mut rom = vec![0u8; 0x1_0000];
        rom[..self.bytes.len()].copy_from_slice(&self.bytes);
        let footer = &mut rom[0xFFF0..];
        footer[..5].copy_from_slice(&[0xEA, 0x00, 0x00, 0x00, 0xF0]); // JMP F000:0000
        footer[11] = save;
        footer[12] = 4;
        footer[13] = u8::from(rtc);
        Cartridge::from_rom(rom.into()).unwrap()
    }

    fn karnak_cartridge(&self, save: u8) -> Cartridge {
        let mut rom = vec![0u8; 0x1_0000];
        rom[..self.bytes.len()].copy_from_slice(&self.bytes);
        let footer = &mut rom[0xFFF0..];
        footer[..5].copy_from_slice(&[0xEA, 0x00, 0x00, 0x00, 0xF0]); // JMP F000:0000
        footer[11] = save;
        footer[12] = 4;
        footer[13] = 0;
        Cartridge::from_pcv2_rom(rom.into()).unwrap()
    }
}

fn boot_model(model: Model, cartridge: Cartridge) -> WswanSession {
    WswanSession::boot(
        model,
        cartridge,
        None,
        Images::default(),
        FIXED_CLOCK,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[derive(Default)]
struct CaptureSink {
    samples: Vec<[i16; 2]>,
}

impl AudioSink for CaptureSink {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.samples.extend_from_slice(batch.frames);
    }
}

struct NullEffects;

impl EffectSink for NullEffects {
    fn stage(&mut self, _: Effect) {}
}

fn run_one_frame(session: &mut WswanSession) -> (Vec<u8>, Vec<[i16; 2]>) {
    let mut audio = CaptureSink::default();
    let mut effects = NullEffects;
    let mut out = FrameOutputs {
        audio: &mut audio,
        effects: &mut effects,
        video: VideoOut::None,
    };
    let outcome = session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
    let VideoOut::Software(frame) = out.video else {
        panic!("expected software picture");
    };
    (frame.pixels.to_vec(), audio.samples)
}

fn exercise_all_views(session: &WswanSession) {
    let probe: &dyn Probe = session;
    let _ = probe.registers(WSWAN_CPU).unwrap();
    let _ = probe.location(WSWAN_CPU).unwrap();
    let _ = probe.listing(WSWAN_CPU, 0xF_0000, 4).unwrap();
    let _ = probe.beam().unwrap();
    let mut all_ports = [0u8; 256];
    probe.peek(WSWAN_PORTS, 0, &mut all_ports).unwrap();
    let mut ram_head = [0u8; 64];
    probe.peek(WSWAN_RAM, 0, &mut ram_head).unwrap();
    let mut bus_head = [0u8; 64];
    probe.peek(WSWAN_BUS, 0xF_0000, &mut bus_head).unwrap();
    let ext = probe.wswan_ext().unwrap();
    let _ = ext.wswan_system().unwrap();
    let _ = ext.wswan_sound().unwrap();
    let _ = ext.wswan_palettes().unwrap();
    let _ = ext.wswan_tiles().unwrap();
    let _ = ext.wswan_maps().unwrap();
    let _ = ext.wswan_sprites().unwrap();
}

fn audio_digest(samples: &[[i16; 2]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for pair in samples {
        hasher.update(pair[0].to_le_bytes());
        hasher.update(pair[1].to_le_bytes());
    }
    hasher.finalize().into()
}

fn assert_probe_registers_and_system(
    session: &WswanSession,
    expected_model: WswanModel,
    expected_ram: u64,
    expected_eeprom: u32,
) {
    let probe: &dyn Probe = session;
    assert_eq!(probe.cpus().len(), 1);
    assert_eq!(probe.cpus()[0].name, "V30MZ");
    assert_eq!(probe.cpus()[0].address_digits, 5);
    assert_eq!(probe.io_space(WSWAN_CPU), Some(WSWAN_PORTS));
    assert_eq!(probe.io_address_mask(WSWAN_CPU), 0xFF);
    assert_eq!(probe.memory_len(WSWAN_BUS), Some(0x10_0000));
    assert_eq!(probe.memory_len(WSWAN_RAM), Some(expected_ram));
    assert_eq!(
        probe.memory_len(WSWAN_EEPROM),
        Some(u64::from(expected_eeprom))
    );
    assert_eq!(probe.memory_len(WSWAN_SAVE), Some(32_768));
    assert_eq!(probe.memory_len(WSWAN_PORTS), Some(256));
    assert!(probe.editable_spaces().is_empty());

    let regs = probe.registers(WSWAN_CPU).unwrap();
    let find_reg = |name: &str| {
        regs.iter()
            .find(|r| r.name == name)
            .map(|r| (r.value, r.bits))
    };
    assert_eq!(find_reg("AX"), Some((0x1234, 16)));
    assert_eq!(find_reg("BX"), Some((0x5678, 16)));
    assert_eq!(find_reg("CX"), Some((0x9ABC, 16)));
    assert_eq!(find_reg("DX"), Some((0xDEF0, 16)));
    assert_eq!(find_reg("CS"), Some((0xF000, 16)));
    assert_eq!(
        probe.registers(SourceId(99)),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(probe.register_flags(WSWAN_CPU, "FLAGS").len(), 10);
    assert!(probe.register_flags(WSWAN_CPU, "AX").is_empty());

    let loc = probe.location(WSWAN_CPU).unwrap();
    assert!(loc.complete);
    assert!(!loc.bytes.is_empty());
    let rows = probe.listing(WSWAN_CPU, 0xF_0000, 3).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].pc, 0xF_0000);
    assert!(!rows[0].text.is_empty());
    assert!(probe.disassemble(WSWAN_CPU, 0, &[0x90]).is_some());
    assert!(probe.disassemble(WSWAN_CPU, 0, &[0xB8]).is_none());
    assert!(probe.beam().is_some());

    let sys = probe.wswan_ext().unwrap().wswan_system().unwrap();
    assert_eq!(sys.model, expected_model);
    assert!(!sys.colour_mode);
    assert_eq!(sys.video_mode, WswanVideoMode::Mono);
    assert_eq!(sys.cpu.ax, 0x1234);
    assert_eq!(sys.cpu.bx, 0x5678);
    assert_eq!(sys.cpu.cx, 0x9ABC);
    assert_eq!(sys.cpu.dx, 0xDEF0);
    assert!(sys.cpu.halted);
    assert_eq!(sys.irq.vector_base, 0x20);
    assert_eq!(sys.irq.enable, 0x04);
    assert_eq!(sys.irq.pending, 0x00);
    assert_eq!(sys.irq.levels & 0x01, 0x01);
    assert_eq!(sys.timers.control, 0x0F);
    assert_eq!(sys.timers.hblank_reload, 0x0134);
    assert_eq!(sys.timers.vblank_reload, 5);
    assert!(sys.timers.hblank_enabled());
    assert!(sys.timers.hblank_repeat());
    assert!(sys.timers.vblank_enabled());
    assert!(sys.timers.vblank_repeat());
    assert_eq!(sys.lcd_icons, 0x04);
    assert_eq!(sys.serial.control, 0xC0);
    assert!(sys.serial.send_irq);
    assert_eq!(sys.internal_eeprom.size_bytes, expected_eeprom);
    assert_eq!(sys.cartridge.mapper, WswanMapperKind::Bandai2003);
    assert!(sys.cartridge.has_rtc);
    assert_eq!(sys.cartridge.save_ram_bytes, 32_768);
    assert_eq!(sys.port(0x54), 0x90);
    assert_eq!(sys.port(0xB0) & 0xF8, 0x20);
    assert_eq!(sys.port(0xB2), 0x04);
}

#[test]
fn wswan_probe_registers_ports_disassembly_and_models() {
    let mut prog = Program::default();
    prog.out(0xB0, 0x20)
        .out(0xB2, 0x04)
        .out(0xA4, 0x34)
        .out(0xA5, 0x01)
        .out(0xA6, 0x05)
        .out(0xA7, 0x00)
        .out(0xA2, 0x0F)
        .out(0x15, 0x04)
        .out(0xB3, 0xC0)
        .mov_ax(0x1234)
        .mov_cx(0x9ABC)
        .mov_dx(0xDEF0)
        .mov_bx(0x5678)
        .cli_hlt();

    for (model, expected_model, expected_ram, expected_eeprom) in [
        (Model::Aswan, WswanModel::Aswan, 0x4000_u64, 128_u32),
        (Model::Sphinx, WswanModel::Sphinx, 0x1_0000_u64, 2048_u32),
        (Model::Sphinx2, WswanModel::Sphinx2, 0x1_0000_u64, 2048_u32),
    ] {
        let mut session = boot_model(model, prog.cartridge(0x02, true));
        assert!(session.caps().probe);
        assert!(session.probe().is_some());
        run_one_frame(&mut session);
        assert_probe_registers_and_system(&session, expected_model, expected_ram, expected_eeprom);
    }
}

#[test]
fn wswan_tile_and_palette_views_mono_and_colour2() {
    let mut mono_prog = Program::default();
    mono_prog
        .mov_ds_zero()
        .out(0x1C, 0x50)
        .out(0x1D, 0xFA)
        .out(0x20, 0x10)
        .out(0x21, 0x32)
        .out(0x01, 0x03)
        .store_byte(0x2010, 0xAA)
        .store_byte(0x2011, 0xCC)
        .cli_hlt();
    let mut mono = boot_model(Model::Aswan, mono_prog.cartridge(0, false));
    run_one_frame(&mut mono);

    let pal = mono.wswan_palettes().unwrap();
    assert_eq!(pal.video_mode, WswanVideoMode::Mono);
    assert!(!pal.colour_mode);
    assert_eq!(
        [pal.shades[0], pal.shades[1], pal.shades[2], pal.shades[3]],
        [0, 5, 10, 15]
    );
    assert_eq!(pal.backdrop_rgb12, 0x0000);
    assert_eq!(pal.colour_rgb12(0, 0), Some(0x0FFF));
    assert_eq!(pal.colour_rgb12(0, 1), Some(0x0AAA));
    assert_eq!(pal.colour_rgb12(0, 2), Some(0x0555));
    assert_eq!(pal.colour_rgb12(0, 3), Some(0x0000));
    assert!(!pal.is_transparent(0, 0));
    assert!(pal.is_transparent(4, 0));

    let tiles = mono.wswan_tiles().unwrap();
    assert_eq!(tiles.video_mode, WswanVideoMode::Mono);
    assert_eq!(tiles.bits_per_pixel, 2);
    assert_eq!(tiles.tile_count, 512);
    assert_eq!(tiles.base_address, 0x2000);
    assert_eq!(&tiles.tile(1).unwrap()[..8], &[3, 2, 1, 0, 3, 2, 1, 0]);
    assert!(tiles.tile(512).is_none());

    let mut col2_prog = Program::default();
    col2_prog
        .mov_ds_zero()
        .out(0x60, 0x80)
        .out(0x01, 0x21)
        .store_word(0xFE42, 0x0F84)
        .store_byte(0x4010, 0xF0)
        .store_byte(0x4011, 0x0F)
        .cli_hlt();
    let mut col2 = boot_model(Model::Sphinx, col2_prog.cartridge(0, false));
    run_one_frame(&mut col2);

    let pal2 = col2.wswan_palettes().unwrap();
    assert_eq!(pal2.video_mode, WswanVideoMode::Colour2);
    assert!(pal2.colour_mode);
    assert_eq!(pal2.colour_rgb12(2, 1), Some(0x0F84));
    assert_eq!(pal2.backdrop_rgb12, 0x0F84);
    assert!(!pal2.is_transparent(2, 0));
    assert!(pal2.is_transparent(6, 0));

    let tiles2 = col2.wswan_tiles().unwrap();
    assert_eq!(tiles2.tile_count, 1024);
    assert_eq!(tiles2.bits_per_pixel, 2);
    assert_eq!(tiles2.base_address, 0x2000);
    assert_eq!(&tiles2.tile(513).unwrap()[..8], &[1, 1, 1, 1, 2, 2, 2, 2]);
    assert_eq!(col2.wswan_system().unwrap().port(0x54), 0x00);
}

#[test]
fn wswan_tile_and_palette_views_4bpp_planar_and_packed() {
    let mut planar4_prog = Program::default();
    planar4_prog
        .mov_ds_zero()
        .out(0x60, 0xC0)
        .store_word(0xFE72, 0x03B7)
        .store_byte(0x4040, 0x80)
        .store_byte(0x4041, 0x40)
        .store_byte(0x4042, 0x20)
        .store_byte(0x4043, 0x10)
        .cli_hlt();
    let mut planar4 = boot_model(Model::Sphinx, planar4_prog.cartridge(0, false));
    run_one_frame(&mut planar4);

    let pal4 = planar4.wswan_palettes().unwrap();
    assert_eq!(pal4.video_mode, WswanVideoMode::Colour4Planar);
    assert_eq!(pal4.colour_rgb12(3, 9), Some(0x03B7));
    assert!(pal4.is_transparent(0, 0));

    let tiles4 = planar4.wswan_tiles().unwrap();
    assert_eq!(tiles4.bits_per_pixel, 4);
    assert_eq!(tiles4.tile_count, 1024);
    assert_eq!(tiles4.base_address, 0x4000);
    assert_eq!(&tiles4.tile(2).unwrap()[..8], &[1, 2, 4, 8, 0, 0, 0, 0]);

    let mut packed_prog = Program::default();
    packed_prog
        .mov_ds_zero()
        .out(0x60, 0xE0)
        .store_byte(0x4060, 0x12)
        .store_byte(0x4061, 0x34)
        .store_byte(0x4062, 0x56)
        .store_byte(0x4063, 0x78)
        .cli_hlt();
    let mut packed = boot_model(Model::Sphinx2, packed_prog.cartridge(0, false));
    run_one_frame(&mut packed);

    let tiles_packed = packed.wswan_tiles().unwrap();
    assert_eq!(tiles_packed.video_mode, WswanVideoMode::Colour4Packed);
    assert_eq!(tiles_packed.bits_per_pixel, 4);
    assert_eq!(tiles_packed.base_address, 0x4000);
    assert_eq!(
        &tiles_packed.tile(3).unwrap()[..8],
        &[1, 2, 3, 4, 5, 6, 7, 8]
    );
}

#[test]
fn wswan_map_view_decodes_screens_scroll_and_window() {
    let mut prog = Program::default();
    prog.mov_ds_zero()
        .out(0x60, 0x80)
        .out(0x00, 0x33)
        .out(0x07, 0x31)
        .out(0x08, 8)
        .out(0x09, 16)
        .out(0x0A, 120)
        .out(0x0B, 96)
        .out(0x10, 12)
        .out(0x11, 24)
        .out(0x12, 36)
        .out(0x13, 48)
        .store_word(0x0844, 0x0005 | (0x0007 << 9) | 0x2000 | 0x4000)
        .store_word(0x1886, 0x000A | (0x000C << 9) | 0x8000)
        .cli_hlt();

    let mut session = boot_model(Model::Sphinx, prog.cartridge(0, false));
    run_one_frame(&mut session);

    let maps = session.wswan_maps().unwrap();
    assert_eq!(maps.video_mode, WswanVideoMode::Colour2);
    assert!(maps.colour_mode);
    assert_eq!(maps.display_control, 0x33);
    assert_eq!(maps.screen_base, 0x31);
    assert!(maps.screen2_window.enabled);
    assert!(maps.screen2_window.outside);
    assert_eq!(
        (
            maps.screen2_window.left,
            maps.screen2_window.top,
            maps.screen2_window.right,
            maps.screen2_window.bottom
        ),
        (8, 16, 120, 96)
    );
    assert_eq!(
        maps.screens[0].cells.len(),
        WSWAN_MAP_CELLS * WSWAN_MAP_CELLS
    );
    assert!(maps.screens[0].enabled);
    assert_eq!(maps.screens[0].map_address, 0x0800);
    assert_eq!(
        (maps.screens[0].scroll_x, maps.screens[0].scroll_y),
        (12, 24)
    );
    let s1_cell = maps.screens[0].cell(2, 1).unwrap();
    assert_eq!((s1_cell.tile, s1_cell.palette), (517, 7));
    assert!(s1_cell.horizontal_flip && !s1_cell.vertical_flip);

    assert!(maps.screens[1].enabled);
    assert_eq!(maps.screens[1].map_address, 0x1800);
    assert_eq!(
        (maps.screens[1].scroll_x, maps.screens[1].scroll_y),
        (36, 48)
    );
    let s2_cell = maps.screens[1].cell(3, 2).unwrap();
    assert_eq!((s2_cell.tile, s2_cell.palette), (10, 12));
    assert!(!s2_cell.horizontal_flip && s2_cell.vertical_flip);
}

#[test]
fn wswan_sprite_view_decodes_live_and_latched_tables() {
    let mut prog = Program::default();
    prog.mov_ds_zero()
        .out(0x60, 0x80)
        .out(0x00, 0x0C)
        .out(0x0C, 4)
        .out(0x0D, 8)
        .out(0x0E, 200)
        .out(0x0F, 136)
        .out(0x04, 0x05)
        .out(0x05, 0x02)
        .out(0x06, 0x03)
        .store_word(0x0A08, 0x0155 | (0x0003 << 9) | 0xF000)
        .store_byte(0x0A0A, 40)
        .store_byte(0x0A0B, 80)
        .cli_hlt();

    let mut session = boot_model(Model::Sphinx, prog.cartridge(0, false));
    run_one_frame(&mut session);
    run_one_frame(&mut session);

    let sprites = session.wswan_sprites().unwrap();
    assert!(sprites.enabled);
    assert_eq!(sprites.table_address, 0x0A00);
    assert_eq!(
        (sprites.first, sprites.count, sprites.latched_count),
        (2, 3, 3)
    );
    assert_eq!(sprites.copied_words, 256);
    assert!(sprites.window.enabled);
    assert_eq!(
        (
            sprites.window.left,
            sprites.window.top,
            sprites.window.right,
            sprites.window.bottom
        ),
        (4, 8, 200, 136)
    );
    assert_eq!(sprites.live.len(), WSWAN_SPRITES);
    assert_eq!(sprites.latched.len(), WSWAN_SPRITES);
    for entry in [sprites.live[0], sprites.latched[0]] {
        assert_eq!(entry.index, 0);
        assert!(entry.active);
        assert_eq!((entry.tile, entry.palette), (0x0155, 11));
        assert_eq!((entry.x, entry.y), (80, 40));
        assert!(entry.outside_window && entry.priority);
        assert!(entry.horizontal_flip && entry.vertical_flip);
    }
    assert!(!sprites.live[3].active);
    assert!(!sprites.latched[3].active);
}

#[test]
fn wswan_sound_view_and_family_commands_work_through_workspace_command() {
    let mut prog = Program::default();
    prog.mov_ds_zero()
        .out(0x8F, 0x10)
        .store_byte(0x0400, 0xA3)
        .store_byte(0x0401, 0xF1)
        .out(0x80, 0x34)
        .out(0x81, 0x05)
        .out(0x88, 0xE7)
        .out(0x8C, 0xFE)
        .out(0x8D, 0x05)
        .out(0x8E, 0x12)
        .out(0x90, 0xCD)
        .out(0x91, 0x0B)
        .out(0x9E, 0x03)
        .cli_hlt();

    let mut session = boot_model(Model::Sphinx, prog.cartridge(0, false));
    run_one_frame(&mut session);

    let sound = session.wswan_sound().unwrap();
    assert!(sound.headphones);
    assert_eq!(sound.wave_base, 0x10);
    assert!(sound.channels[0].enabled);
    assert_eq!(sound.channels[0].frequency, 0x0534);
    assert_eq!(
        (
            sound.channels[0].volume_left,
            sound.channels[0].volume_right
        ),
        (14, 7)
    );
    assert_eq!(&sound.channels[0].wave[..4], &[3, 10, 1, 15]);
    assert_eq!((sound.sweep_step, sound.sweep_time), (-2, 5));
    assert_eq!(sound.noise_tap, 13);
    assert_eq!(sound.output_control & 0x80, 0x80);
    assert_eq!(sound.main_volume, 3);

    let unplug = WorkspaceCommand::Family(FamilyCommand::Wswan(WswanCommand::SetHeadphones(false)));
    assert!(!unplug.requires_pause());
    unplug.apply(&mut session).unwrap();
    let unplugged = session.wswan_sound().unwrap();
    assert!(!unplugged.headphones);
    assert_eq!(unplugged.output_control & 0x80, 0x00);

    let press = WorkspaceCommand::Family(FamilyCommand::Wswan(WswanCommand::PressSoundButton));
    assert!(!press.requires_pause());
    press.apply(&mut session).unwrap();
    assert_eq!(session.wswan_sound().unwrap().main_volume, 2);
    assert_eq!(session.wswan_system().unwrap().icon_status & 0x10, 0x10);

    let replug = WorkspaceCommand::Family(FamilyCommand::Wswan(WswanCommand::SetHeadphones(true)));
    replug.apply(&mut session).unwrap();
    assert!(session.wswan_sound().unwrap().headphones);
    assert_eq!(session.wswan_sound().unwrap().output_control & 0x80, 0x80);
}

#[test]
fn wswan_peek_covers_all_spaces_and_preserves_buffer_on_error() {
    let mut prog = Program::default();
    prog.mov_ds_zero().store_byte(0x0123, 0x5A).cli_hlt();
    let mut eep_session = boot_model(Model::Sphinx, prog.cartridge(0x10, false));
    run_one_frame(&mut eep_session);

    let probe: &dyn Probe = &eep_session;
    let mut byte = [0u8; 1];
    probe.peek(WSWAN_RAM, 0x0123, &mut byte).unwrap();
    assert_eq!(byte[0], 0x5A);
    probe.peek(WSWAN_BUS, 0x0123, &mut byte).unwrap();
    assert_eq!(byte[0], 0x5A);
    probe.peek(WSWAN_ROM, 0xFFF0, &mut byte).unwrap();
    assert_eq!(byte[0], 0xEA);
    let mut eep_head = [0u8; 4];
    probe.peek(WSWAN_EEPROM, 0x60, &mut eep_head).unwrap();
    assert_ne!(eep_head, [0; 4]);
    let mut cart_eep = [0u8; 4];
    probe.peek(WSWAN_CART_EEPROM, 0, &mut cart_eep).unwrap();
    let mut ports = [0u8; 4];
    probe.peek(WSWAN_PORTS, 0x14, &mut ports).unwrap();
    assert_eq!(
        ports[0],
        probe
            .wswan_ext()
            .unwrap()
            .wswan_system()
            .unwrap()
            .port(0x14)
    );

    let mut sentinel = [0xCC; 4];
    assert_eq!(
        probe.peek(WSWAN_SAVE, 0, &mut sentinel),
        Err(DebugError::Unavailable)
    );
    assert_eq!(sentinel, [0xCC; 4]);
    assert_eq!(
        probe.peek(WSWAN_PORTS, 254, &mut sentinel),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(sentinel, [0xCC; 4]);
    assert_eq!(
        probe.peek(AddressSpace(99), 0, &mut sentinel),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(sentinel, [0xCC; 4]);

    let ram_session = boot_model(Model::Sphinx, prog.cartridge(0x02, false));
    let mut save_probe = [0xDD; 2];
    ram_session.peek(WSWAN_SAVE, 0, &mut save_probe).unwrap();
    assert_eq!(save_probe, [0, 0]);
    let mut untouched = [0xEE; 2];
    assert_eq!(
        ram_session.peek(WSWAN_CART_EEPROM, 0, &mut untouched),
        Err(DebugError::Unavailable)
    );
    assert_eq!(untouched, [0xEE; 2]);
}

#[test]
fn wswan_debugger_inspection_is_deterministic_and_non_interfering() {
    let mut prog = Program::default();
    prog.mov_ds_zero()
        .out(0x60, 0xC0)
        .out(0x00, 0x07)
        .out(0x07, 0x21)
        .out(0x04, 0x05)
        .out(0x06, 0x02)
        .out(0x8F, 0x08)
        .out(0x80, 0x40)
        .out(0x81, 0x04)
        .out(0x88, 0xFF)
        .out(0x90, 0x01)
        .out(0x91, 0x08)
        .out(0xA4, 0x10)
        .out(0xA5, 0x00)
        .out(0xA2, 0x03)
        .out(0xB3, 0x80)
        .out(0xCA, 0x15)
        .store_word(0xFE02, 0x0F42)
        .store_byte(0x4020, 0xAA)
        .store_word(0x0800, 0x0001)
        .store_word(0x0A00, 0x0001)
        .store_byte(0x0A02, 16)
        .store_byte(0x0A03, 24)
        .cli_hlt();

    let mut plain = boot_model(Model::Sphinx, prog.cartridge(0x02, true));
    let mut inspected = boot_model(Model::Sphinx, prog.cartridge(0x02, true));

    exercise_all_views(&inspected);

    for _ in 0..3 {
        let (plain_video, plain_audio) = run_one_frame(&mut plain);
        let (inspected_video, inspected_audio) = run_one_frame(&mut inspected);

        exercise_all_views(&inspected);

        assert_eq!(
            Sha256::digest(&plain_video),
            Sha256::digest(&inspected_video)
        );
        assert_eq!(audio_digest(&plain_audio), audio_digest(&inspected_audio));
        assert_eq!(plain.state_hash().unwrap(), inspected.state_hash().unwrap());
        assert_eq!(
            plain.save_bytes(StateContext::File).unwrap(),
            inspected.save_bytes(StateContext::File).unwrap()
        );
    }

    let saved = inspected.save_bytes(StateContext::File).unwrap();
    let expected_sys = inspected.wswan_system().unwrap();
    let expected_sound = inspected.wswan_sound().unwrap();
    let expected_pal = inspected.wswan_palettes().unwrap();
    let expected_tiles = inspected.wswan_tiles().unwrap();
    let expected_maps = inspected.wswan_maps().unwrap();
    let expected_sprites = inspected.wswan_sprites().unwrap();

    let mut restored = boot_model(Model::Sphinx, prog.cartridge(0x02, true));
    restored
        .load_state(StateContext::File, StateSource::Bytes(&saved))
        .unwrap();
    assert_eq!(restored.wswan_system().unwrap(), expected_sys);
    assert_eq!(restored.wswan_sound().unwrap(), expected_sound);
    assert_eq!(restored.wswan_palettes().unwrap(), expected_pal);
    assert_eq!(restored.wswan_tiles().unwrap(), expected_tiles);
    assert_eq!(restored.wswan_maps().unwrap(), expected_maps);
    assert_eq!(restored.wswan_sprites().unwrap(), expected_sprites);
}

#[test]
fn wswan_debugger_exposes_karnak_state_without_side_effects() {
    let mut prog = Program::default();
    prog.out(0xD2, 0x21)
        .out(0xD3, 0x01)
        .out(0xD6, 0x85)
        .out(0xD8, 0x73)
        .cli_hlt();
    let cart = prog.karnak_cartridge(0x00);
    let mut session = boot_model(Model::Aswan, cart);
    let _ = run_one_frame(&mut session);

    let before_hash = session.state_hash().unwrap();
    let sys = session.wswan_system().unwrap();
    assert_eq!(sys.cartridge.mapper, WswanMapperKind::Karnak);
    assert_eq!(sys.cartridge.rom0_bank, 0x0121);
    assert!(!sys.cartridge.has_rtc);
    assert!(!sys.cartridge.rtc_irq);
    let karnak = sys.cartridge.karnak.expect("KARNAK view present");
    assert!(karnak.enabled);
    assert_eq!(karnak.period, 0x05);
    assert_eq!(karnak.input_latch, 0x73);
    assert_eq!(karnak.accumulator, 0x10A);
    assert_eq!(karnak.step_index, 3);
    assert!(karnak.low_nibble);
    assert_eq!(karnak.sample_output, 0x85);
    assert_eq!(sys.port(0xD6), 0x85);
    assert_eq!(sys.port(0xD8), 0x73);
    assert_eq!(sys.port(0xD9), 0x85);
    assert_eq!(sys.port(0xCA), 0x90);
    assert_eq!(session.state_hash().unwrap(), before_hash);
}
