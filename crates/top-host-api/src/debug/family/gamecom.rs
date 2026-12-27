// SPDX-License-Identifier: MPL-2.0
//! Passive Tiger Game.com inspection. All values belong to one published cut.
//! Physical address spaces start at offset zero, even when the CPU cannot read
//! them (such as video RAM or internal ROM after an `MMU0` switch).

use crate::{AddressSpace, BeamPosition, DebugError, Probe, SourceId, Time};

pub const GAMECOM_CPU: SourceId = SourceId(0);
pub const GAMECOM_BUS: AddressSpace = AddressSpace(0);
pub const GAMECOM_RAM: AddressSpace = AddressSpace(1);
pub const GAMECOM_VRAM: AddressSpace = AddressSpace(2);
pub const GAMECOM_EXT_RAM: AddressSpace = AddressSpace(3);
pub const GAMECOM_INTERNAL_ROM: AddressSpace = AddressSpace(4);
pub const GAMECOM_SYSTEM_ROM: AddressSpace = AddressSpace(5);
pub const GAMECOM_SLOT1_ROM: AddressSpace = AddressSpace(6);
pub const GAMECOM_SLOT2_ROM: AddressSpace = AddressSpace(7);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamecomModel {
    Original,
    PocketPro,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamecomStandby {
    Running,
    Halted,
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomCpu {
    /// Live program counter (`1020h` after reset).
    pub pc: u16,
    /// Resolved stack pointer (`00:SPL` when `SYS[6]` is clear, `SPH:SPL` when set).
    pub sp: u16,
    pub sph: u8,
    pub spl: u8,
    /// Register pointer (`PS0[7:3]`) and interrupt level mask (`PS0[2:0]`).
    pub ps0: u8,
    /// Condition flags `C Z S V D H B` and master interrupt enable `I` (bit 0).
    pub ps1: u8,
    /// System control register (`SYS[6]` selects 16-bit SP; `SYS[2:0]` is `MCNF`).
    pub sys: u8,
    /// Base address of the active 16-byte register window (`PS0 & F8h`).
    pub register_window_base: u16,
    /// General registers `R0..R15` read passively from internal RAM at `RP * 8 + n`.
    pub registers: [u8; 16],
    pub standby: GamecomStandby,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamecomSystemClock {
    Main { divider: u8 },
    Sub,
    Reserved(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomClock {
    /// Last written `CKC` register (`001Ah`); takes effect on `STOP` when bit 7 is set.
    pub register: u8,
    /// Active `CKC` value currently governing the system clock.
    pub active: u8,
    pub system_clock: GamecomSystemClock,
    /// Main-oscillator periods per system-clock cycle.
    pub periods_per_cycle: u32,
    /// Whether the main oscillator runs outside `STOP`.
    pub main_runs: bool,
    /// Main-oscillator periods of warm-up remaining in `HALT`.
    pub warm_up_periods: u32,
    /// Half main-oscillator periods elapsed since the last sub-oscillator tick.
    pub sub_phase: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamecomInterruptSource {
    Dma,
    Timer0,
    External,
    Uart,
    Lcd,
    Timer1,
    Clock,
    Port,
    Watchdog,
    IllegalInstruction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomInterrupts {
    /// Master interrupt enable (`PS1` bit 0).
    pub ime: bool,
    /// Interrupt level mask (`PS0` bits 2..0).
    pub level_mask: u8,
    /// Maskable vector positions admitted by `level_mask`.
    pub recognised_levels: u8,
    /// Enable registers `IE0` (`0010h`) and `IE1` (`0011h`).
    pub ie: [u8; 2],
    /// Request registers `IR0`/`IF0` (`0012h`) and `IR1`/`IF1` (`0013h`).
    pub ir: [u8; 2],
    /// True when any source is both enabled and requested (wakes `HALT`/`STOP`).
    pub pending: bool,
    /// Highest-priority maskable source that would be accepted now, if any.
    pub accepted: Option<GamecomInterruptSource>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomTimer {
    /// Control register (`TM0C` / `TM1C`).
    pub control: u8,
    pub running: bool,
    /// Prescaler period in main-oscillator periods.
    pub prescale: u32,
    /// Written match limit (`TM0D` / `TM1D` write latch).
    pub limit: u8,
    /// Live counter (`TM0D` / `TM1D` readback).
    pub count: u8,
    /// Main-oscillator periods since the last count step.
    pub phase: u32,
    /// Main-oscillator periods until the next match, or `None` when stopped.
    pub until_match: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomClockTimer {
    /// `CLKT` (`0054h`) readback (bit 7 run, bit 6 minutes, bits 5..0 seconds).
    pub register: u8,
    pub running: bool,
    pub minutes: bool,
    /// Current seconds counter (`0..=59`).
    pub seconds: u8,
    /// Sub-oscillator periods since the last second.
    pub phase: u32,
    /// Sub-oscillator periods until the next request, or `None` when stopped.
    pub until_request: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomWatchdog {
    /// `WDTC` (`005Fh`) readback.
    pub control: u8,
    /// `WDT` (`005Eh`) live count.
    pub count: u8,
    pub running: bool,
    /// True when overflow takes the watchdog interrupt instead of resetting.
    pub interrupt_mode: bool,
    /// Main-oscillator prescaler phase.
    pub main_phase: u32,
    /// Sub-oscillator prescaler phase.
    pub sub_phase: u32,
    /// Whether an overflow awaits acknowledgement by the board.
    pub expired: bool,
    /// Main-oscillator periods until overflow when driven by the main clock.
    pub until_main: Option<u32>,
    /// Sub-oscillator periods until overflow when driven by the sub clock.
    pub until_sub: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomTimers {
    pub timer0: GamecomTimer,
    pub timer1: GamecomTimer,
    pub clock_timer: GamecomClockTimer,
    pub watchdog: GamecomWatchdog,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomUart {
    /// `URTC` (`002Eh`) format and enable register.
    pub control: u8,
    /// `URTS` (`002Dh`) status register, peeked without clearing error flags.
    pub status: u8,
    /// Last byte written to `URTT` (`002Bh`).
    pub transmit_latch: u8,
    /// Last received byte in `URTR` (`002Ch`), peeked without clearing `RECEIVE_FULL`.
    pub received: u8,
    /// Level of the dedicated `TxDB` output pin (high is idle).
    pub tx_pin: bool,
    /// Level of the dedicated `RxDB` input pin (high is idle).
    pub rx_pin: bool,
    /// Whether a frame is in flight or starting in either direction.
    pub busy: bool,
    /// Bits remaining to shift out (zero when idle).
    pub send_bits_left: u8,
    /// Timer 0 matches left in the current transmitted bit.
    pub send_wait_matches: u8,
    /// Bits remaining to sample (zero when idle).
    pub receive_bits_left: u8,
    /// Timer 0 matches until the next receive sample.
    pub receive_wait_matches: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomDma {
    /// `DMC` (`0034h`): start, directions, mode and overwrite.
    pub control: u8,
    /// Transfer mode (`DMC[2:1]`): 0 VRAM->VRAM, 1 ROM->VRAM, 2 extended RAM->VRAM, 3 VRAM->extended RAM.
    pub mode: u8,
    /// `DMX1`, `DMY1` (`0035h..0036h`).
    pub source: [u8; 2],
    /// `DMDX`, `DMDY` (`0037h..0038h`), width and height minus one.
    pub size: [u8; 2],
    /// `DMX2`, `DMY2` (`0039h..003Ah`).
    pub destination: [u8; 2],
    /// `DMPL` (`003Bh`) two-bit palette remap.
    pub palette: u8,
    /// `DMBR` (`003Ch`) 16 KiB external ROM bank (`0..=127`).
    pub bank: u8,
    /// `DMVP` (`003Dh`) source (bit 0) and destination (bit 1) VRAM pages.
    pub pages: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamecomMmuTarget {
    /// Internal 4 KiB mask ROM (`1000h..1FFFh` before the first `MMU0` write).
    InternalRom,
    /// External 256 KiB system ROM at the given base byte offset.
    SystemRom { offset: u32 },
    /// Selected cartridge slot at the given external-bus base byte offset (`>= 40000h`).
    Cartridge { slot: u8, offset: u32 },
    /// External address `>= 40000h` with no cartridge selected or mounted (reads `FFh`).
    OpenExternal { offset: u32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomMmuWindow {
    /// Raw bank register value (`MMU0..MMU4`).
    pub bank: u8,
    /// Start address in the CPU 16-bit space.
    pub cpu_start: u16,
    /// End address (inclusive) in the CPU 16-bit space.
    pub cpu_end: u16,
    /// Resolved backing target for reads through this window.
    pub target: GamecomMmuTarget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomMmu {
    /// Raw `MMU0..MMU4` register values (`0024h..0028h`).
    pub registers: [u8; 5],
    /// True after the first write to `MMU0` replaces internal ROM at `1000h..1FFFh`.
    pub external_boot: bool,
    /// True when the next opcode fetch in `1000h..1FFFh` still prefetches internal ROM.
    pub boot_prefetch: bool,
    /// Resolved mappings for `MMU0` (`1000h..1FFFh`) and `MMU1..MMU4` (`2000h..9FFFh`).
    pub windows: [GamecomMmuWindow; 5],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomPorts {
    /// Port output latches `P0..P3` (`0014h..0017h`).
    pub latches: [u8; 4],
    /// Port control registers `P0C..P3C` (`0020h..0023h`).
    pub control: [u8; 4],
    /// Pin levels driven by the MCU (`port_level(0..4)`).
    pub levels: [u8; 4],
    /// Resolved CPU register readbacks for `P0..P3`, including active-low key/touch returns.
    pub data: [u8; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomLcd {
    /// `LCC` (`0030h`): display on, page, grey scale, clock and normal black.
    pub control: u8,
    /// `LCH` (`0031h`): wide line (bit 5) and horizontal timing (bits 4..0).
    pub horizontal: u8,
    /// `LCV` (`0032h`) live readback, including vertical blank in bit 7.
    pub vertical: u8,
    pub display_on: bool,
    /// Active VRAM page index (`0` = `A000h`, `1` = `C000h`).
    pub page: u8,
    /// Byte offset in VRAM (`0` or `0x2000`).
    pub page_offset: u16,
    pub normally_black: bool,
    /// Two-bit pixel values mapped to panel grey levels (`0` lightest ..= `4` darkest).
    pub levels: [u8; 4],
    /// Bytes per line in VRAM (`40` or `50`).
    pub line_len: u32,
    /// Active picture lines (`100`, `160` or `200`).
    pub active_lines: u32,
    /// Vertical blank lines (`0..=15`).
    pub blank_lines: u32,
    /// Main-oscillator periods per line.
    pub line_ticks: u32,
    /// Current line/column index (`0..active_lines + blank_lines`).
    pub line: u32,
    /// Main-oscillator periods elapsed inside the current line.
    pub phase: u32,
    /// True while `line >= active_lines`.
    pub vblank: bool,
    /// Main-oscillator periods until vertical blank begins, or `None` with zero blank lines.
    pub until_blank: Option<u32>,
    /// Current beam position reported by [`Probe::beam`]. `frame` counts nominal
    /// session field intervals at `machine_tick`; `line` and `clock` are the live
    /// LCD controller line and phase, which run on the guest's programmed timing.
    pub beam: BeamPosition,
    /// Presentation `0RGB` palette indexed by panel grey level (`0..=4`).
    pub rgb: [u32; 5],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomWaveChannel {
    pub running: bool,
    /// Current sample index (`0..=31`).
    pub position: u8,
    /// Current signed four-bit sample value (`-8..=7`).
    pub sample: i8,
    /// Main-oscillator periods until the next sample reload.
    pub wait: u32,
    /// Register-file level (`SG0L` / `SG1L` bits 4..0).
    pub level: u8,
    /// Latched level active in the mixer (`0..=31`).
    pub latched_level: u8,
    /// Twelve-bit time constant (`SG0TH:SG0TL` / `SG1TH:SG1TL`).
    pub time_constant: u16,
    /// Sixteen-byte waveform table (`0060h..006Fh` or `0070h..007Fh`).
    pub wave: [u8; 16],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomSound {
    /// `SGC` (`0040h`) in the register file.
    pub control: u8,
    /// Latched `SGC` currently active in the mixer.
    pub latched_control: u8,
    pub waves: [GamecomWaveChannel; 2],
    /// Noise channel level register `SG2L` (`004Ah`).
    pub noise_level: u8,
    /// Noise channel twelve-bit time constant `SG2TH:SG2TL` (`004Ch..004Dh`).
    pub noise_time_constant: u16,
    /// `SGDA` (`004Eh`) in the register file.
    pub dac: u8,
    /// Latched `SGDA` heard when direct mode is active.
    pub latched_dac: u8,
    /// Current mixed output level (`0..=max_level`).
    pub output: u16,
    /// Maximum mixed output level (`510`).
    pub max_level: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomCartridgeHeader {
    pub entry: u16,
    pub icon_bank: u8,
    pub icon_x: u8,
    pub icon_y: u8,
    pub title: [u8; 9],
    pub id: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomCartridgeSlot {
    /// Raw ROM length in bytes before mirroring.
    pub rom_len: u32,
    /// Parsed `TigerDMGC` header at cartridge address `40000h`, when present.
    pub header: Option<GamecomCartridgeHeader>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomCartridges {
    pub model: GamecomModel,
    /// Physical slot count (`2` on Original, `1` on Pocket Pro).
    pub slot_count: u8,
    /// Raw `P3[7:6]` slot-select bits (`01` = slot 0, `10` = slot 1).
    pub select_bits: u8,
    /// Currently selected physical slot index (`0` or `1`), if valid for the model.
    pub selected_slot: Option<u8>,
    /// Whether the selected slot currently holds a mounted cartridge.
    pub active_cartridge: bool,
    /// Mounted cartridge metadata per slot (`[slot1, slot2]`).
    pub slots: [Option<GamecomCartridgeSlot>; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GamecomInput {
    /// Held key bitmask (bits 0..11 in Up, Down, Left, Right, A, B, C, D, Menu, Sound, Pause, Power order).
    pub keys: u16,
    pub pointer_x: u16,
    pub pointer_y: u16,
    pub pointer_offscreen: bool,
    pub pointer_buttons: u8,
    pub stylus_down: bool,
    /// Active `(column, row)` touch zone (`0..13`, `0..10`), or `None` when not touching inside the panel.
    pub touch_zone: Option<(u16, u16)>,
    /// Raw `P2:P1` pin levels driving the key and touch matrix.
    pub select_levels: u16,
    /// Active-low ten-bit sense return lines (`P1[1:0]:P0[7:0]`).
    pub sense_lines: u16,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GamecomView {
    /// Published session cut.
    pub at: Time,
    /// Step boundary tick where the machine sits (`>= at.edge` when an instruction crossed the cut).
    pub machine_tick: u64,
    pub ticks_per_second: u64,
    pub cpu: GamecomCpu,
    pub clock: GamecomClock,
    pub interrupts: GamecomInterrupts,
    pub timers: GamecomTimers,
    pub uart: GamecomUart,
    pub dma: GamecomDma,
    pub mmu: GamecomMmu,
    pub ports: GamecomPorts,
    pub lcd: GamecomLcd,
    pub sound: GamecomSound,
    pub cartridges: GamecomCartridges,
    pub input: GamecomInput,
}

pub trait GamecomProbeExt: Probe {
    fn gamecom_view(&self) -> GamecomView;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GamecomCommand {}

impl GamecomCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// # Errors
    /// No mutating commands are defined.
    pub fn apply(self, _: &mut dyn GamecomProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
