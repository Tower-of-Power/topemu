// SPDX-License-Identifier: MPL-2.0
//! Translate live Game.com board and SM8521 peripheral state at a published cut
//! without side effects.

use top_core::gamecom::{
    Board, Cartridge, EXTERNAL_ROM_LEN, MAX_LEVEL, Machine, Model, STYLUS_DOWN, TICKS_PER_SECOND,
    cpu::{Standby, flag, state},
    mcu::{
        clock::{self, SystemClock},
        file::{PORT_CONTROL, PORT_DATA},
        interrupt::{self, Source},
        lcd,
        timer::{self, CLOCK_MINUTES, CLOCK_RUN, TIMER_RUN, Timer},
        watchdog::{WATCHDOG_INTERRUPT, WATCHDOG_RUN},
    },
    sense, zone,
};
use top_host_api::{
    BeamPosition, GamecomCartridgeHeader, GamecomCartridgeSlot, GamecomCartridges, GamecomClock,
    GamecomClockTimer, GamecomCpu, GamecomDma, GamecomInput, GamecomInterruptSource,
    GamecomInterrupts, GamecomLcd, GamecomMmu, GamecomMmuTarget, GamecomMmuWindow, GamecomModel,
    GamecomPorts, GamecomProbeExt, GamecomSound, GamecomStandby, GamecomSystemClock, GamecomTimer,
    GamecomTimers, GamecomUart, GamecomView, GamecomWatchdog, GamecomWaveChannel,
};

use super::super::{GAMECOM_FIELD_TICKS, GamecomSession};

pub(super) fn beam(machine: &Machine) -> BeamPosition {
    let lcd = machine.board().memory.registers.lcd;
    BeamPosition {
        frame: machine.now().edge / GAMECOM_FIELD_TICKS,
        line: u16::try_from(lcd.line()).unwrap_or(u16::MAX),
        clock: u16::try_from(lcd.phase()).unwrap_or(u16::MAX),
        held: false,
    }
}

const fn interrupt_source(source: Source) -> GamecomInterruptSource {
    match source {
        Source::Dma => GamecomInterruptSource::Dma,
        Source::Timer0 => GamecomInterruptSource::Timer0,
        Source::External => GamecomInterruptSource::External,
        Source::Uart => GamecomInterruptSource::Uart,
        Source::Lcd => GamecomInterruptSource::Lcd,
        Source::Timer1 => GamecomInterruptSource::Timer1,
        Source::Clock => GamecomInterruptSource::Clock,
        Source::Port => GamecomInterruptSource::Port,
        Source::Watchdog => GamecomInterruptSource::Watchdog,
        Source::IllegalInstruction => GamecomInterruptSource::IllegalInstruction,
    }
}

fn cpu_view(board: &Board) -> GamecomCpu {
    let regs = board.cpu.registers();
    let base = usize::from(regs.ps0 & state::PS0_RP);
    let mut general = [0u8; 16];
    general.copy_from_slice(&board.memory.ram.bytes()[base..base + 16]);
    GamecomCpu {
        pc: regs.pc,
        sp: board.cpu.stack_pointer(),
        sph: regs.sph,
        spl: regs.spl,
        ps0: regs.ps0,
        ps1: regs.ps1,
        sys: regs.sys,
        register_window_base: u16::from(regs.ps0 & state::PS0_RP),
        registers: general,
        standby: match board.cpu.standby() {
            Standby::Running => GamecomStandby::Running,
            Standby::Halted => GamecomStandby::Halted,
            Standby::Stopped => GamecomStandby::Stopped,
        },
    }
}

fn clock_view(board: &Board) -> GamecomClock {
    let regs = &board.memory.registers;
    let clk = regs.clock;
    let active = clk.active();
    let system_clock = match clock::system_clock(active) {
        Some(SystemClock::Main { divider }) => GamecomSystemClock::Main { divider },
        Some(SystemClock::Sub) => GamecomSystemClock::Sub,
        None => GamecomSystemClock::Reserved((active & clock::SELECTOR) >> 3),
    };
    GamecomClock {
        register: clk.register,
        active,
        system_clock,
        periods_per_cycle: clk.ticks(),
        main_runs: clk.main_runs(),
        warm_up_periods: clk.warm_up,
        sub_phase: regs.sub_phase,
    }
}

fn interrupts_view(board: &Board) -> GamecomInterrupts {
    let cpu = board.cpu.registers();
    let ic = board.memory.registers.interrupts;
    GamecomInterrupts {
        ime: cpu.ps1 & flag::I != 0,
        level_mask: cpu.ps0 & state::PS0_IM,
        recognised_levels: interrupt::recognised_levels(cpu.ps0),
        ie: ic.enable,
        ir: ic.request,
        pending: ic.pending(),
        accepted: ic.accepted(cpu.ps0, cpu.ps1).map(interrupt_source),
    }
}

fn timer_view(timer: Timer) -> GamecomTimer {
    GamecomTimer {
        control: timer.control,
        running: timer.control & TIMER_RUN != 0,
        prescale: timer::prescale(timer.control),
        limit: timer.limit,
        count: timer.count,
        phase: timer.phase,
        until_match: timer.until_match(),
    }
}

fn timers_view(board: &Board) -> GamecomTimers {
    let regs = &board.memory.registers;
    let clkt = regs.clock_timer;
    let clkt_reg = clkt.read();
    let wdt = &regs.watchdog;
    let wdt_ctl = wdt.control();
    GamecomTimers {
        timer0: timer_view(regs.timers[0]),
        timer1: timer_view(regs.timers[1]),
        clock_timer: GamecomClockTimer {
            register: clkt_reg,
            running: clkt_reg & CLOCK_RUN != 0,
            minutes: clkt_reg & CLOCK_MINUTES != 0,
            seconds: clkt_reg & 0x3f,
            phase: clkt.phase(),
            until_request: clkt.until_request(),
        },
        watchdog: GamecomWatchdog {
            control: wdt_ctl,
            count: wdt.count(),
            running: wdt_ctl & WATCHDOG_RUN != 0,
            interrupt_mode: wdt_ctl & WATCHDOG_INTERRUPT != 0,
            main_phase: wdt.main_phase(),
            sub_phase: wdt.sub_phase(),
            expired: wdt.expired(),
            until_main: wdt.until_main(),
            until_sub: wdt.until_sub(),
        },
    }
}

const URTT_REG: usize = 0x2b;

fn uart_view(board: &Board) -> GamecomUart {
    let regs = &board.memory.registers;
    let uart = &regs.uart;
    GamecomUart {
        control: uart.control(),
        status: uart.status(),
        transmit_latch: regs.cells[URTT_REG],
        received: uart.received(),
        tx_pin: uart.transmit_pin(),
        rx_pin: uart.receive_pin,
        busy: uart.busy(),
        send_bits_left: uart.send_left(),
        send_wait_matches: uart.send_wait(),
        receive_bits_left: uart.receive_left(),
        receive_wait_matches: uart.receive_wait(),
    }
}

fn dma_view(board: &Board) -> GamecomDma {
    let dma = board.memory.registers.dma;
    GamecomDma {
        control: dma.control,
        mode: (dma.control >> 1) & 3,
        source: dma.source,
        size: dma.size,
        destination: dma.destination,
        palette: dma.palette,
        bank: dma.bank,
        pages: dma.pages,
    }
}

fn mmu_view(board: &Board) -> GamecomMmu {
    let memory = &board.memory;
    let mmu = memory.registers.mmu;
    let selected = memory
        .selected_slot()
        .filter(|&slot| memory.cartridge(usize::from(slot)).is_some());
    let bounds = [
        (0x1000u16, 0x1fffu16),
        (0x2000, 0x3fff),
        (0x4000, 0x5fff),
        (0x6000, 0x7fff),
        (0x8000, 0x9fff),
    ];
    let windows = core::array::from_fn(|index| {
        let (cpu_start, cpu_end) = bounds[index];
        let target = match mmu.external_address(cpu_start) {
            None => GamecomMmuTarget::InternalRom,
            Some(offset) => {
                let offset_u32 = u32::try_from(offset).unwrap_or(u32::MAX);
                if offset < EXTERNAL_ROM_LEN {
                    GamecomMmuTarget::SystemRom { offset: offset_u32 }
                } else if let Some(slot) = selected {
                    GamecomMmuTarget::Cartridge {
                        slot,
                        offset: offset_u32,
                    }
                } else {
                    GamecomMmuTarget::OpenExternal { offset: offset_u32 }
                }
            }
        };
        GamecomMmuWindow {
            bank: mmu.registers[index],
            cpu_start,
            cpu_end,
            target,
        }
    });
    GamecomMmu {
        registers: mmu.registers,
        external_boot: mmu.external_boot,
        boot_prefetch: mmu.boot_prefetch,
        windows,
    }
}

fn ports_view(board: &Board) -> GamecomPorts {
    let memory = &board.memory;
    let regs = &memory.registers;
    GamecomPorts {
        latches: core::array::from_fn(|port| regs.cells[PORT_DATA + port]),
        control: core::array::from_fn(|port| regs.cells[PORT_CONTROL + port]),
        levels: core::array::from_fn(|port| regs.port_level(port)),
        data: core::array::from_fn(|port| {
            memory.peek_register(0x0014 + u16::try_from(port).unwrap_or(0))
        }),
    }
}

fn lcd_view(session: &GamecomSession) -> GamecomLcd {
    let machine = session.system.machine();
    let ctrl = machine.board().memory.registers.lcd;
    GamecomLcd {
        control: ctrl.control,
        horizontal: ctrl.horizontal,
        vertical: ctrl.read_vertical(),
        display_on: ctrl.control & lcd::DISPLAY_ON != 0,
        page: u8::from(ctrl.control & lcd::SECOND_PAGE != 0),
        page_offset: u16::try_from(ctrl.page()).unwrap_or(0),
        normally_black: ctrl.control & lcd::NORMALLY_BLACK != 0,
        levels: ctrl.levels(),
        line_len: ctrl.line_len(),
        active_lines: ctrl.lines(),
        blank_lines: ctrl.blank_lines(),
        line_ticks: ctrl.line_ticks(),
        line: ctrl.line(),
        phase: ctrl.phase(),
        vblank: ctrl.line() >= ctrl.lines(),
        until_blank: ctrl.until_blank(),
        beam: beam(machine),
        rgb: session.video.palette().colours(),
    }
}

fn sound_view(board: &Board) -> GamecomSound {
    let regs = &board.memory.registers;
    let sound = &regs.sound;
    let cells = &regs.cells;
    let live_waves = sound.waves();
    let latched_levels = sound.levels();
    let waves = core::array::from_fn(|channel| {
        let tc = 0x46 + 2 * channel;
        let time_constant = u16::from_be_bytes([cells[tc], cells[tc + 1]]) & 0x0fff;
        let mut wave = [0u8; 16];
        let start = 0x60 + 0x10 * channel;
        wave.copy_from_slice(&cells[start..start + 16]);
        GamecomWaveChannel {
            running: live_waves[channel].running,
            position: live_waves[channel].position,
            sample: live_waves[channel].sample,
            wait: live_waves[channel].wait,
            level: cells[0x42 + 2 * channel] & 31,
            latched_level: latched_levels[channel],
            time_constant,
            wave,
        }
    });
    GamecomSound {
        control: cells[0x40],
        latched_control: sound.control(),
        waves,
        noise_level: cells[0x4a],
        noise_time_constant: u16::from_be_bytes([cells[0x4c], cells[0x4d]]) & 0x0fff,
        dac: cells[0x4e],
        latched_dac: sound.direct(),
        output: sound.output(),
        max_level: MAX_LEVEL,
    }
}

fn cartridge_slot(cartridge: Option<&Cartridge>) -> Option<GamecomCartridgeSlot> {
    let cartridge = cartridge?;
    Some(GamecomCartridgeSlot {
        rom_len: u32::try_from(cartridge.len()).unwrap_or(u32::MAX),
        header: cartridge.header().map(|header| GamecomCartridgeHeader {
            entry: header.entry,
            icon_bank: header.icon_bank,
            icon_x: header.icon_x,
            icon_y: header.icon_y,
            title: header.title,
            id: header.id,
        }),
    })
}

fn cartridges_view(board: &Board) -> GamecomCartridges {
    let memory = &board.memory;
    let model = match memory.model() {
        Model::Original => GamecomModel::Original,
        Model::PocketPro => GamecomModel::PocketPro,
    };
    GamecomCartridges {
        model,
        slot_count: memory.model().slots(),
        select_bits: memory.registers.port_level(3) >> 6,
        selected_slot: memory.selected_slot(),
        active_cartridge: memory.selected_cartridge().is_some(),
        slots: [
            cartridge_slot(memory.cartridge(0)),
            cartridge_slot(memory.cartridge(1)),
        ],
    }
}

fn input_view(board: &Board) -> GamecomInput {
    let memory = &board.memory;
    let inputs = memory.inputs;
    let select_levels = u16::from_le_bytes([
        memory.registers.port_level(1),
        memory.registers.port_level(2),
    ]);
    GamecomInput {
        keys: inputs.keys,
        pointer_x: inputs.pointer.x,
        pointer_y: inputs.pointer.y,
        pointer_offscreen: inputs.pointer.offscreen,
        pointer_buttons: inputs.pointer.buttons,
        stylus_down: inputs.pointer.buttons & STYLUS_DOWN != 0,
        touch_zone: zone(inputs.pointer).map(|z| (z.column, z.row)),
        select_levels,
        sense_lines: sense(select_levels, inputs),
    }
}

impl GamecomProbeExt for GamecomSession {
    fn gamecom_view(&self) -> GamecomView {
        let machine = self.system.machine();
        let board = machine.board();
        GamecomView {
            at: self.cut(),
            machine_tick: machine.now().edge,
            ticks_per_second: TICKS_PER_SECOND,
            cpu: cpu_view(board),
            clock: clock_view(board),
            interrupts: interrupts_view(board),
            timers: timers_view(board),
            uart: uart_view(board),
            dma: dma_view(board),
            mmu: mmu_view(board),
            ports: ports_view(board),
            lcd: lcd_view(self),
            sound: sound_view(board),
            cartridges: cartridges_view(board),
            input: input_view(board),
        }
    }
}
