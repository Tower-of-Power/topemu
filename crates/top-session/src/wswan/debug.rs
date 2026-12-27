// SPDX-License-Identifier: MPL-2.0
//! `WonderSwan` debugger probe and family extension implementation.
//!
//! Every view and memory peek reads machine storage and latches directly
//! without advancing time, running sound catch-up, clearing serial receive
//! flags, or disturbing cartridge RTC or flash state.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use top_core::wswan::{
    Board, Machine, Model, WswanExt,
    debug::{
        cart::Mapper,
        disasm, keys, map,
        regs::{self, Seg, gpr},
        sound, timing, video,
    },
};
use top_host_api::{
    AddressSpace, BeamPosition, DebugCpu, DebugError, LastWriter, ListingLine, Location, Probe,
    Register, RegisterFlag, Rule, RuleId, SourceId, StepUnit, Time, WSWAN_BUS, WSWAN_CART_EEPROM,
    WSWAN_CPU, WSWAN_EEPROM, WSWAN_MAP_CELLS, WSWAN_PALETTES, WSWAN_PORT_COUNT, WSWAN_PORTS,
    WSWAN_RAM, WSWAN_ROM, WSWAN_SAVE, WSWAN_SPRITES, WSWAN_TILE_PIXELS, WswanCartridgeView,
    WswanCpuView, WswanDmaView, WswanEepromView, WswanIrqView, WswanKarnakView, WswanMapCellView,
    WswanMapperKind, WswanMapsView, WswanModel, WswanPalettesView, WswanProbeExt, WswanScreenView,
    WswanSerialView, WswanSoundChannelView, WswanSoundView, WswanSpriteEntryView, WswanSpritesView,
    WswanSystemView, WswanTilesView, WswanTimerView, WswanVideoMode, WswanWindowView,
    wswan_physical_address,
};

use super::WswanSession;

const BUS_BYTES: u64 = 0x10_0000;

const CPUS: &[DebugCpu] = &[DebugCpu {
    source: WSWAN_CPU,
    name: "V30MZ",
    address_digits: 5,
    space: WSWAN_BUS,
    ram_start: 0,
}];

const SOURCES: &[(SourceId, &str)] = &[(WSWAN_CPU, "V30MZ")];

const SPACES: &[(AddressSpace, &str)] = &[
    (WSWAN_BUS, "Processor bus"),
    (WSWAN_RAM, "Internal RAM"),
    (WSWAN_SAVE, "Cartridge save RAM"),
    (WSWAN_ROM, "Cartridge ROM"),
    (WSWAN_EEPROM, "Console EEPROM"),
    (WSWAN_CART_EEPROM, "Cartridge EEPROM"),
    (WSWAN_PORTS, "I/O ports"),
];

const V30MZ_FLAGS: &[RegisterFlag] = &[
    RegisterFlag {
        name: "MD",
        bit: 15,
    },
    RegisterFlag {
        name: "OF",
        bit: 11,
    },
    RegisterFlag {
        name: "DF",
        bit: 10,
    },
    RegisterFlag { name: "IF", bit: 9 },
    RegisterFlag { name: "TF", bit: 8 },
    RegisterFlag { name: "SF", bit: 7 },
    RegisterFlag { name: "ZF", bit: 6 },
    RegisterFlag { name: "AF", bit: 4 },
    RegisterFlag { name: "PF", bit: 2 },
    RegisterFlag { name: "CF", bit: 0 },
];

const fn check_cpu(master: SourceId) -> Result<(), DebugError> {
    if master.0 == WSWAN_CPU.0 {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

const fn map_model(model: Model) -> WswanModel {
    match model {
        Model::Aswan => WswanModel::Aswan,
        Model::Sphinx => WswanModel::Sphinx,
        Model::Sphinx2 => WswanModel::Sphinx2,
    }
}

const fn map_video_mode(mode: video::VideoMode) -> WswanVideoMode {
    match mode {
        video::VideoMode::Mono => WswanVideoMode::Mono,
        video::VideoMode::Colour2 => WswanVideoMode::Colour2,
        video::VideoMode::Colour4Planar => WswanVideoMode::Colour4Planar,
        video::VideoMode::Colour4Packed => WswanVideoMode::Colour4Packed,
    }
}

const fn map_mapper(mapper: Mapper) -> WswanMapperKind {
    match mapper {
        Mapper::Bandai2001 => WswanMapperKind::Bandai2001,
        Mapper::Bandai2003 => WswanMapperKind::Bandai2003,
        Mapper::Karnak => WswanMapperKind::Karnak,
    }
}

fn cpu_view(machine: &Machine) -> WswanCpuView {
    let cpu = &machine.cpu;
    let r = &cpu.regs;
    let cs = r.seg(Seg::Cs);
    WswanCpuView {
        ax: r.gpr[gpr::AX],
        cx: r.gpr[gpr::CX],
        dx: r.gpr[gpr::DX],
        bx: r.gpr[gpr::BX],
        sp: r.gpr[gpr::SP],
        bp: r.gpr[gpr::BP],
        si: r.gpr[gpr::SI],
        di: r.gpr[gpr::DI],
        es: r.seg(Seg::Es),
        cs,
        ss: r.seg(Seg::Ss),
        ds: r.seg(Seg::Ds),
        ip: r.ip,
        flags: r.flags,
        physical_pc: wswan_physical_address(cs, r.ip),
        halted: cpu.halted,
        defer_interrupt: cpu.defer,
        nmi_pending: cpu.nmi,
        repeat_length: cpu.repeat_length,
        clock: machine.board.clock(),
        line: machine.board.line,
        line_clock: machine.board.line_clock,
    }
}

fn eeprom_view(
    size_bytes: usize,
    port: top_core::wswan::debug::eeprom::Port,
    internal: bool,
) -> WswanEepromView {
    WswanEepromView {
        size_bytes: u32::try_from(size_bytes).unwrap_or(u32::MAX),
        read_data: port.read_data(),
        write_data: port.write_data_latch(),
        command: port.command(),
        status: port.status(internal),
        write_enabled: port.write_enabled(),
        protected: port.protected(),
    }
}

fn cartridge_view(board: &Board) -> WswanCartridgeView {
    let cart = &board.cartridge;
    let banks = cart.banks();
    let eeprom = cart
        .eeprom
        .as_ref()
        .map(|(_, chip)| eeprom_view(chip.memory.len(), *chip.port(), false));
    let flash = cart.flash_state();
    let karnak = cart.karnak().map(|k| WswanKarnakView {
        enabled: k.enabled(),
        period: k.period(),
        timer_counter: k.timer_counter(),
        accumulator: k.accumulator(),
        step_index: k.step_index(),
        low_nibble: k.low_nibble(),
        input_latch: k.input_latch(),
        sample_output: k.sample_output(),
        timer_irq: k.interrupt(),
    });
    WswanCartridgeView {
        mapper: map_mapper(cart.mapper),
        linear_bank: banks.linear,
        ram_bank: banks.ram,
        rom0_bank: banks.rom0,
        rom1_bank: banks.rom1,
        pin_direction: cart.pin_direction(),
        pin_level: cart.pin_level(),
        rom_in_save_window: cart.rom_in_save_window(),
        save_ram_bytes: u32::try_from(cart.save.len()).unwrap_or(u32::MAX),
        eeprom,
        has_rtc: cart.rtc.clock.is_some(),
        rtc_status: cart.rtc.peek_status(),
        rtc_data: cart.rtc.peek_data(),
        rtc_busy: cart.rtc.busy(),
        rtc_irq: cart.rtc.clock.is_some() && cart.interrupt(),
        karnak,
        has_flash: flash.is_some(),
        flash_protected: flash.map_or(0, |f| f.protected),
        flash_busy: flash.is_some_and(|f| f.is_programming() || f.is_erasing()),
        flash_fast: flash.is_some_and(|f| f.is_fast()),
    }
}

fn system_view(machine: &Machine) -> WswanSystemView {
    let board = &machine.board;
    let mut ports = [0u8; WSWAN_PORT_COUNT];
    for (index, slot) in ports.iter_mut().enumerate() {
        let port_number = u16::try_from(index).unwrap_or(0);
        *slot = board.peek_port(port_number);
    }
    let gdma = board.general_dma();
    let sdma = board.sound_dma;
    WswanSystemView {
        model: map_model(board.model),
        colour_mode: board.colour_mode(),
        video_mode: map_video_mode(board.video_mode()),
        boot_locked: board.system.boot_locked(),
        system_control: board.system.0,
        system_control2: board.system2.0,
        system_control3: ports[usize::from(map::port::SYSTEM_CONTROL_3)],
        system_test: ports[usize::from(map::port::SYSTEM_TEST)],
        nmi_control: ports[usize::from(map::port::NMI_CONTROL)],
        key_select: board.key_select,
        key_read: keys::read(board.key_select, board.held),
        held_keys: board.held.bits(),
        icon_status: board.icon_status(),
        lcd_control: ports[usize::from(map::port::LCD_CONTROL)],
        lcd_icons: ports[usize::from(map::port::LCD_ICONS)],
        cpu: cpu_view(machine),
        irq: WswanIrqView {
            vector_base: board.irq.base(),
            active_vector: board.irq.pending_vector(),
            enable: board.irq.enable(),
            pending: board.irq.pending(),
            levels: board.irq.levels(),
        },
        timers: WswanTimerView {
            control: board.timer_control.0,
            hblank_reload: board.hblank_timer.reload(),
            hblank_counter: board.hblank_timer.counter(),
            hblank_stalled: board.hblank_timer.stalled(),
            vblank_reload: board.vblank_timer.reload(),
            vblank_counter: board.vblank_timer.counter(),
            vblank_stalled: board.vblank_timer.stalled(),
        },
        dma: WswanDmaView {
            general_source: gdma.source,
            general_destination: gdma.destination,
            general_length: gdma.length,
            general_control: gdma.control,
            general_active: board.transferring(),
            general_moving: board.general_dma_moving(),
            sound_source: sdma.source,
            sound_source_shadow: sdma.source_shadow,
            sound_length: sdma.length,
            sound_length_shadow: sdma.length_shadow,
            sound_control: sdma.control,
            sound_timer: sdma.timer,
        },
        serial: WswanSerialView {
            control: board.serial.control(),
            status: board.serial.status().0,
            send_buffer: board.serial.send_buffer(),
            send_clocks: board.serial.send_clocks(),
            receive_buffer: board.serial.receive_buffer(),
            send_irq: board.serial.send_line(),
            receive_irq: board.serial.receive_line(),
        },
        internal_eeprom: eeprom_view(board.eeprom.memory.len(), *board.eeprom.port(), true),
        cartridge: cartridge_view(board),
        ports,
    }
}

fn sound_view(board: &Board) -> WswanSoundView {
    let unit = &board.sound;
    let regs = unit.registers();
    let ram = board.ram_bytes();
    let control = sound::ChannelControl(regs.channel_control);
    let timers = unit.channel_timers();
    let steps = unit.channel_steps();
    let outputs = unit.channel_outputs();

    let channels = core::array::from_fn(|index| {
        let ch = u8::try_from(index).unwrap_or(0);
        let wave_start = usize::from(sound::wave_address(regs.wave_base, ch));
        let mut raw_wave = [0u8; 16];
        for (offset, byte) in raw_wave.iter_mut().enumerate() {
            *byte = ram[(wave_start + offset) & 0xFFFF];
        }
        let wave = core::array::from_fn(|step| {
            sound::wave_sample(raw_wave, u8::try_from(step).unwrap_or(0))
        });
        let raw_volume = regs.volume[index];
        WswanSoundChannelView {
            enabled: control.enabled(ch),
            frequency: regs.frequency[index],
            volume_left: raw_volume >> 4,
            volume_right: raw_volume & 0x0F,
            raw_volume,
            timer: timers[index],
            step: steps[index],
            output: outputs[index],
            wave,
        }
    });

    let noise_tap =
        sound::NOISE_TAPS[usize::from(sound::NoiseControl(regs.noise_control).tap_mode())];
    WswanSoundView {
        channels,
        channel_control: regs.channel_control,
        output_control: unit.read(map::port::SOUND_OUTPUT_CONTROL),
        voice_volume: regs.voice_volume,
        wave_base: regs.wave_base,
        sweep_step: regs.sweep_step,
        sweep_time: regs.sweep_time,
        sweep_clock: unit.sweep_clock(),
        sweep_timer: unit.sweep_timer(),
        noise_control: regs.noise_control,
        noise_register: regs.noise,
        noise_tap,
        test: regs.test,
        speaker_volume: regs.speaker_volume,
        main_volume: unit.main_volume(),
        headphones: unit.headphones,
        hyper_voice_control: regs.hyper_voice_control,
        hyper_voice_left: regs.hyper_voice_left,
        hyper_voice_right: regs.hyper_voice_right,
        hyper_voice_samples: unit.hyper_voice_samples(),
        hyper_voice_side: unit.hyper_voice_side(),
        hyper_voice_timer: unit.hyper_voice_timer(),
        window_clock: unit.window_clock(),
        side_sum: [unit.side_sum(0), unit.side_sum(1)],
    }
}

fn palettes_view(board: &Board) -> WswanPalettesView {
    let regs = board.video_registers();
    let mode = board.video_mode();
    let ram = board.ram_bytes();

    let shades = core::array::from_fn(|entry| {
        video::shade(regs.shade_table, u8::try_from(entry).unwrap_or(0))
    });
    let mut colour_ram = [[0u16; 16]; WSWAN_PALETTES];
    let mut resolved = [[0u16; 16]; WSWAN_PALETTES];

    for palette in 0..WSWAN_PALETTES {
        let pal = u8::try_from(palette).unwrap_or(0);
        for index in 0..16usize {
            let idx = u8::try_from(index).unwrap_or(0);
            let at = usize::from(video::colour_palette_address(pal, idx));
            let word = u16::from_le_bytes([ram[at], ram[(at + 1) & 0xFFFF]]) & 0x0FFF;
            colour_ram[palette][index] = word;
            resolved[palette][index] = match mode {
                video::VideoMode::Mono if index < 4 => {
                    let entry = video::mono_palette_entry(regs.mono_palettes[palette], idx);
                    video::grey(video::shade(regs.shade_table, entry))
                }
                video::VideoMode::Colour2 if index < 4 => word,
                video::VideoMode::Colour4Planar | video::VideoMode::Colour4Packed => word,
                video::VideoMode::Mono | video::VideoMode::Colour2 => 0,
            };
        }
    }

    WswanPalettesView {
        video_mode: map_video_mode(mode),
        colour_mode: board.colour_mode(),
        back_colour: regs.back_colour,
        backdrop_rgb12: video::dot_colour(&regs, mode, ram, None),
        shade_table: regs.shade_table,
        shades,
        mono_palettes: regs.mono_palettes,
        colour_ram,
        resolved,
    }
}

fn tiles_view(board: &Board) -> WswanTilesView {
    let mode = board.video_mode();
    let mapped_mode = map_video_mode(mode);
    let format = mode.tile_format();
    let tile_count = mapped_mode.tile_count();
    let ram = board.ram_bytes();
    let mut pixels = Vec::with_capacity(usize::from(tile_count) * WSWAN_TILE_PIXELS);
    for tile in 0..tile_count {
        pixels.extend_from_slice(&video::decode_tile(ram, format, tile));
    }
    let base_address = match format {
        video::TileFormat::Planar2 => 0x2000,
        video::TileFormat::Planar4 | video::TileFormat::Packed4 => 0x4000,
    };
    WswanTilesView {
        video_mode: mapped_mode,
        bits_per_pixel: mapped_mode.bits_per_pixel(),
        tile_count,
        base_address,
        pixels: pixels.into_boxed_slice(),
    }
}

fn decode_screen(
    ram: &[u8; video::line::RAM_BYTES],
    colour_mode: bool,
    enabled: bool,
    map_address: u16,
    scroll_x: u8,
    scroll_y: u8,
) -> WswanScreenView {
    let mut cells = Vec::with_capacity(WSWAN_MAP_CELLS * WSWAN_MAP_CELLS);
    for cell_y in 0..32u8 {
        for cell_x in 0..32u8 {
            let at = video::cell_address(map_address, cell_x, cell_y);
            let raw =
                u16::from_le_bytes([ram[usize::from(at)], ram[usize::from(at.wrapping_add(1))]]);
            let cell = video::ScreenCell(raw);
            cells.push(WswanMapCellView {
                raw,
                tile: cell.tile(colour_mode),
                palette: cell.palette(),
                horizontal_flip: cell.horizontal_flip(),
                vertical_flip: cell.vertical_flip(),
            });
        }
    }
    WswanScreenView {
        enabled,
        map_address,
        scroll_x,
        scroll_y,
        cells: cells.into_boxed_slice(),
    }
}

fn maps_view(board: &Board) -> WswanMapsView {
    let regs = board.video_registers();
    let mode = board.video_mode();
    let colour_mode = board.colour_mode();
    let control = video::DisplayControl(regs.control);
    let ram = board.ram_bytes();
    let screen1 = decode_screen(
        ram,
        colour_mode,
        control.screen1(),
        regs.screen1_map(colour_mode),
        regs.scroll[0],
        regs.scroll[1],
    );
    let screen2 = decode_screen(
        ram,
        colour_mode,
        control.screen2(),
        regs.screen2_map(colour_mode),
        regs.scroll[2],
        regs.scroll[3],
    );
    WswanMapsView {
        video_mode: map_video_mode(mode),
        colour_mode,
        display_control: regs.control,
        screen_base: regs.screen_base,
        screen2_window: WswanWindowView {
            enabled: control.screen2_window(),
            outside: control.screen2_window_outside(),
            left: regs.screen2_window[0],
            top: regs.screen2_window[1],
            right: regs.screen2_window[2],
            bottom: regs.screen2_window[3],
        },
        screens: [screen1, screen2],
    }
}

fn decode_sprite_entry(bytes: [u8; 4], index: u8, active: bool) -> WswanSpriteEntryView {
    let entry = video::SpriteEntry::from_bytes(bytes);
    WswanSpriteEntryView {
        index,
        raw_attributes: entry.attributes,
        tile: entry.tile(),
        palette: entry.palette(),
        x: entry.x,
        y: entry.y,
        outside_window: entry.outside_window(),
        priority: entry.priority(),
        horizontal_flip: entry.horizontal_flip(),
        vertical_flip: entry.vertical_flip(),
        active,
    }
}

fn sprites_view(board: &Board) -> WswanSpritesView {
    let regs = board.video_registers();
    let mode = board.video_mode();
    let colour_mode = board.colour_mode();
    let control = video::DisplayControl(regs.control);
    let ram = board.ram_bytes();
    let table_address = regs.sprite_table(colour_mode);
    let first = regs.sprite_first & 0x7F;
    let count = regs.sprite_count;
    let latched_count = board.beam.sprite_count();
    let copied_words = u16::try_from(board.beam.copied_sprite_words()).unwrap_or(256);

    let base = usize::from(table_address);
    let first_offset = usize::from(first) * 4;
    let mut live = Vec::with_capacity(WSWAN_SPRITES);
    let mut latched = Vec::with_capacity(WSWAN_SPRITES);
    let latched_bytes = board.beam.sprites();

    for slot in 0..WSWAN_SPRITES {
        let index = u8::try_from(slot).unwrap_or(0);
        let live_at = (first_offset + slot * 4) & 0x1FF;
        let live_raw = [
            ram[(base + live_at) & 0xFFFF],
            ram[(base + ((live_at + 1) & 0x1FF)) & 0xFFFF],
            ram[(base + ((live_at + 2) & 0x1FF)) & 0xFFFF],
            ram[(base + ((live_at + 3) & 0x1FF)) & 0xFFFF],
        ];
        live.push(decode_sprite_entry(
            live_raw,
            index,
            slot < usize::from(count),
        ));

        let latched_at = slot * 4;
        let latched_raw = [
            latched_bytes[latched_at],
            latched_bytes[latched_at + 1],
            latched_bytes[latched_at + 2],
            latched_bytes[latched_at + 3],
        ];
        latched.push(decode_sprite_entry(
            latched_raw,
            index,
            slot < usize::from(latched_count),
        ));
    }

    WswanSpritesView {
        video_mode: map_video_mode(mode),
        colour_mode,
        enabled: control.sprites(),
        table_address,
        first,
        count,
        latched_count,
        copied_words,
        window: WswanWindowView {
            enabled: control.sprite_window(),
            outside: false,
            left: regs.sprite_window[0],
            top: regs.sprite_window[1],
            right: regs.sprite_window[2],
            bottom: regs.sprite_window[3],
        },
        live: live.into_boxed_slice(),
        latched: latched.into_boxed_slice(),
    }
}

fn check_range(address: u64, len: usize, total: u64) -> Result<usize, DebugError> {
    let count = u64::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
    let end = address
        .checked_add(count)
        .ok_or(DebugError::InvalidTarget)?;
    if end > total {
        return Err(DebugError::InvalidTarget);
    }
    usize::try_from(address).map_err(|_| DebugError::InvalidTarget)
}

fn copy_slice(bytes: &[u8], address: u64, out: &mut [u8]) -> Result<(), DebugError> {
    let start = check_range(address, out.len(), bytes.len() as u64)?;
    let end = start + out.len();
    out.copy_from_slice(&bytes[start..end]);
    Ok(())
}

impl WswanProbeExt for WswanSession {
    fn wswan_system(&self) -> Result<WswanSystemView, DebugError> {
        Ok(system_view(self.system.machine()))
    }

    fn wswan_sound(&self) -> Result<WswanSoundView, DebugError> {
        Ok(sound_view(&self.system.machine().board))
    }

    fn wswan_palettes(&self) -> Result<WswanPalettesView, DebugError> {
        Ok(palettes_view(&self.system.machine().board))
    }

    fn wswan_tiles(&self) -> Result<WswanTilesView, DebugError> {
        Ok(tiles_view(&self.system.machine().board))
    }

    fn wswan_maps(&self) -> Result<WswanMapsView, DebugError> {
        Ok(maps_view(&self.system.machine().board))
    }

    fn wswan_sprites(&self) -> Result<WswanSpritesView, DebugError> {
        Ok(sprites_view(&self.system.machine().board))
    }

    fn set_wswan_headphones(&mut self, plugged: bool) -> Result<(), DebugError> {
        self.system
            .wswan_set_headphones(plugged)
            .map_err(|_| DebugError::Refused)
    }

    fn wswan_press_sound_button(&mut self) -> Result<(), DebugError> {
        self.system
            .wswan_sound_button()
            .map_err(|_| DebugError::Refused)
    }
}

impl Probe for WswanSession {
    fn wswan_ext(&self) -> Option<&dyn WswanProbeExt> {
        Some(self)
    }

    fn wswan_ext_mut(&mut self) -> Option<&mut dyn WswanProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        SPACES
    }

    fn io_space(&self, master: SourceId) -> Option<AddressSpace> {
        (master.0 == WSWAN_CPU.0).then_some(WSWAN_PORTS)
    }

    fn io_address_mask(&self, _master: SourceId) -> u64 {
        0xFF
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        let board = &self.system.machine().board;
        match space {
            WSWAN_BUS => Some(BUS_BYTES),
            WSWAN_RAM => Some(u64::from(board.model.ram_bytes())),
            WSWAN_SAVE => {
                (!board.cartridge.save.is_empty()).then_some(board.cartridge.save.len() as u64)
            }
            WSWAN_ROM => Some(board.cartridge.rom().len() as u64),
            WSWAN_EEPROM => Some(board.eeprom.memory.len() as u64),
            WSWAN_CART_EEPROM => board
                .cartridge
                .eeprom
                .as_ref()
                .map(|(_, chip)| chip.memory.len() as u64),
            WSWAN_PORTS => Some(WSWAN_PORT_COUNT as u64),
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        [WSWAN_RAM, WSWAN_SAVE, WSWAN_EEPROM, WSWAN_CART_EEPROM]
            .into_iter()
            .filter(|&space| self.memory_len(space).is_some())
            .collect()
    }

    fn beam(&self) -> Option<BeamPosition> {
        let board = &self.system.machine().board;
        let frame_clocks = u64::from(timing::CLOCKS_PER_LINE) * u64::from(timing::LINES_PER_FRAME);
        Some(BeamPosition {
            frame: board.clock() / frame_clocks,
            line: u16::from(board.line),
            clock: u16::try_from(board.line_clock).unwrap_or(0),
            held: board.transferring(),
        })
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        check_cpu(master)?;
        let machine = self.system.machine();
        let cs = machine.cpu.regs.seg(Seg::Cs);
        let ip = machine.cpu.regs.ip;
        let board = &machine.board;
        let insn = disasm::decode(ip, |offset| {
            board.peek_memory(regs::Registers::physical(cs, offset))
        });
        let mut bytes = Vec::with_capacity(usize::from(insn.len));
        for index in 0..u16::from(insn.len) {
            bytes.push(board.peek_memory(regs::Registers::physical(cs, ip.wrapping_add(index))));
        }
        Ok(Location {
            pc: regs::Registers::physical(cs, ip),
            bytes,
            complete: true,
            label: None,
        })
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        check_cpu(master)?;
        if u64::from(pc) >= BUS_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let machine = self.system.machine();
        let board = &machine.board;
        let cs_base = u32::from(machine.cpu.regs.seg(Seg::Cs)) << 4;
        let mut cursor = pc;
        let mut out = Vec::with_capacity(rows.min(1024));
        for _ in 0..rows {
            let base = cursor;
            let rel = base.wrapping_sub(cs_base) & map::ADDRESS_MASK;
            let ip =
                u16::try_from(rel).unwrap_or_else(|_| u16::try_from(base & 0xFFFF).unwrap_or(0));
            let insn = disasm::decode(ip, |offset| {
                let delta = u32::from(offset.wrapping_sub(ip));
                board.peek_memory((base.wrapping_add(delta)) & map::ADDRESS_MASK)
            });
            let mut bytes = Vec::with_capacity(usize::from(insn.len));
            for index in 0..u32::from(insn.len) {
                bytes.push(board.peek_memory((base.wrapping_add(index)) & map::ADDRESS_MASK));
            }
            out.push(ListingLine {
                pc: base,
                bytes,
                label: None,
                text: insn.to_string(),
                target: None,
            });
            cursor = (base.wrapping_add(u32::from(insn.len))) & map::ADDRESS_MASK;
        }
        Ok(out)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        check_cpu(master).ok()?;
        if bytes.is_empty() {
            return None;
        }
        let ip = u16::try_from(pc & 0xFFFF).unwrap_or(0);
        let insn = disasm::decode(ip, |offset| {
            let delta = usize::from(offset.wrapping_sub(ip));
            bytes.get(delta).copied().unwrap_or(0)
        });
        (usize::from(insn.len) <= bytes.len()).then(|| format!("{insn}"))
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        check_cpu(master)?;
        let r = &self.system.machine().cpu.regs;
        let cs = r.seg(Seg::Cs);
        let reg16 = |name: &'static str, value: u16| Register {
            name,
            value: u64::from(value),
            bits: 16,
        };
        Ok(alloc::vec![
            reg16("CS", cs),
            reg16("IP", r.ip),
            Register {
                name: "PC",
                value: u64::from(wswan_physical_address(cs, r.ip)),
                bits: 20,
            },
            reg16("FLAGS", r.flags),
            reg16("AX", r.gpr[gpr::AX]),
            reg16("CX", r.gpr[gpr::CX]),
            reg16("DX", r.gpr[gpr::DX]),
            reg16("BX", r.gpr[gpr::BX]),
            reg16("SP", r.gpr[gpr::SP]),
            reg16("BP", r.gpr[gpr::BP]),
            reg16("SI", r.gpr[gpr::SI]),
            reg16("DI", r.gpr[gpr::DI]),
            reg16("ES", r.seg(Seg::Es)),
            reg16("SS", r.seg(Seg::Ss)),
            reg16("DS", r.seg(Seg::Ds)),
        ])
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        if master.0 == WSWAN_CPU.0 && register == "FLAGS" {
            V30MZ_FLAGS
        } else {
            &[]
        }
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let board = &self.system.machine().board;
        match space {
            WSWAN_BUS => {
                let start = check_range(address, out.len(), BUS_BYTES)?;
                for (offset, byte) in out.iter_mut().enumerate() {
                    let addr =
                        u32::try_from(start + offset).map_err(|_| DebugError::InvalidTarget)?;
                    *byte = board.peek_memory(addr);
                }
                Ok(())
            }
            WSWAN_RAM => {
                let limit = usize::try_from(board.model.ram_bytes())
                    .map_err(|_| DebugError::InvalidTarget)?;
                copy_slice(&board.ram.bytes()[..limit], address, out)
            }
            WSWAN_SAVE => {
                if board.cartridge.save.is_empty() {
                    return Err(DebugError::Unavailable);
                }
                copy_slice(board.cartridge.save.bytes(), address, out)
            }
            WSWAN_ROM => copy_slice(board.cartridge.rom(), address, out),
            WSWAN_EEPROM => copy_slice(board.eeprom.memory.bytes(), address, out),
            WSWAN_CART_EEPROM => {
                let (_, chip) = board
                    .cartridge
                    .eeprom
                    .as_ref()
                    .ok_or(DebugError::Unavailable)?;
                copy_slice(chip.memory.bytes(), address, out)
            }
            WSWAN_PORTS => {
                let start = check_range(address, out.len(), WSWAN_PORT_COUNT as u64)?;
                for (offset, byte) in out.iter_mut().enumerate() {
                    let port_number =
                        u16::try_from(start + offset).map_err(|_| DebugError::InvalidTarget)?;
                    *byte = board.peek_port(port_number);
                }
                Ok(())
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        // The command can reach this cut before a frame sees the request.
        // Once paused, the next frame step must be free to run.
        let _ = self.pause.take_debug_pause();
        let _ = self.pause.take_field_pause();
        Ok(self.cut())
    }

    fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
        Err(DebugError::UnknownRule)
    }

    fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
