// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Nintendo Virtual Boy.
//!
//! The memory view shows the video chip's memory as bytes. These views have
//! what the chips and board units make of them: the VIP worlds, objects,
//! palettes, registers and frame buffers; the VSU channels, sweep/modulation,
//! noise and tables; and the board timer, game pad, link port, wait control
//! and interrupt lines.

use alloc::boxed::Box;

use crate::{DebugError, Probe};

/// Width of a frame buffer in pixels.
pub const VB_FRAME_BUFFER_WIDTH: usize = 384;
/// Height of a frame buffer in pixels.
pub const VB_FRAME_BUFFER_HEIGHT: usize = 224;
/// Bytes of one frame-buffer column: 256 rows, of which 224 are shown.
const COLUMN_BYTES: usize = 64;

/// What a world shows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VbWorldMode {
    #[default]
    Normal,
    /// A background with a horizontal offset for each row and eye.
    HBias,
    /// A background through parameters for each row.
    Affine,
    /// A group of objects.
    Objects,
}

/// One of the 32 layers. Pairs are for the left and the right eye.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbWorldView {
    /// Whether the eye gets this world (`LON` and `RON`).
    pub eyes: [bool; 2],
    /// This world and those with lower numbers are not drawn.
    pub end: bool,
    pub mode: VbWorldMode,
    /// Left edge on the display.
    pub x: [i32; 2],
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Left edge in the background.
    pub source_x: [i32; 2],
    pub source_y: i32,
    /// First background map, 0 to 15.
    pub map: u8,
    /// Maps side by side and one below the other.
    pub maps: [u8; 2],
    /// Halfword index of the row parameters, for the modes that have them.
    pub parameters: Option<u16>,
    /// Halfword index of the cell drawn outside the background, when it does
    /// not repeat.
    pub overplane: Option<u16>,
    /// The object group this world draws, when it is drawn.
    pub group: Option<u8>,
}

impl VbWorldView {
    /// Whether the chip draws the world, if no higher world ends the list.
    #[must_use]
    pub const fn on(&self) -> bool {
        !self.end && (self.eyes[0] || self.eyes[1])
    }
}

/// One object. Pairs are for the left and the right eye.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbObjectView {
    pub number: u16,
    /// Whether the eye gets this object (`JLON` and `JRON`).
    pub eyes: [bool; 2],
    /// Left edge on the display.
    pub x: [i32; 2],
    pub y: i32,
    /// Number of the object palette.
    pub palette: u8,
    /// Mirrored horizontally and vertically.
    pub flips: [bool; 2],
    /// Character number, 0 to 2047.
    pub character: u16,
}

/// The video chip at a cut.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct VbVideoView {
    /// By number. The chip draws from 31 down to 0.
    pub worlds: [VbWorldView; 32],
    /// The objects that at least one eye gets, by number.
    pub objects: Box<[VbObjectView]>,
    /// First and last object of each group, in drawing order. The numbers go
    /// down, through 0 to 1,023 if needed.
    pub groups: [[u16; 2]; 4],
    /// The registers that can be read, by name, as a read would give them.
    pub registers: Box<[(&'static str, u16)]>,
    /// Background palettes. Bits 2 and 3 are the level of character pixel 1,
    /// the next pairs those of 2 and 3. Pixel 0 is transparent.
    pub background_palettes: [u8; 4],
    /// Object palettes, in the same format.
    pub object_palettes: [u8; 4],
    /// Level that `BKCOL` has for a pixel that nothing covers, 0 to 3. The chip
    /// uses a new value after the first block of its next picture.
    pub backdrop: u8,
    /// Number of the frame buffer that both eyes see now, 0 or 1. The chip
    /// draws into the other one.
    pub shown: u8,
    /// By eye and number, as the chip stores them.
    pub frame_buffers: [[Box<[u8]>; 2]; 2],
}

impl VbVideoView {
    /// The level of a stored pixel, 0 to 3. A place outside the buffer is 0.
    #[must_use]
    pub fn level(&self, right: bool, buffer: u8, x: usize, y: usize) -> u8 {
        if y >= VB_FRAME_BUFFER_HEIGHT {
            return 0;
        }
        let bytes = &self.frame_buffers[usize::from(right)][usize::from(buffer & 1)];
        let byte = bytes.get(x * COLUMN_BYTES + y / 4);
        byte.map_or(0, |byte| (byte >> (y % 4 * 2)) & 3)
    }
}

/// Channels of the Virtual Sound Unit (VSU).
pub const VB_SOUND_CHANNELS: usize = 6;
/// Wave tables in the VSU.
pub const VB_WAVE_TABLES: usize = 5;
/// Entries in each VSU wave table and in the modulation table.
pub const VB_TABLE_STEPS: usize = 32;

/// One of the six VSU channels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbSoundChannelView {
    /// `SxINT`: bit 7 enable, bit 5 auto stop, bits 4..0 interval.
    pub control: u8,
    /// `SxLRV`: bits 7..4 left level, bits 3..0 right level.
    pub level: u8,
    /// `SxFQH:SxFQL` as last written, 11 bits.
    pub written_frequency: u16,
    /// Current 11-bit frequency (may differ from written on channel 5).
    pub frequency: u16,
    /// `SxEV0`: bits 7..4 initial level, bit 3 grow, bits 2..0 step interval.
    pub envelope0: u8,
    /// `SxEV1`: bit 0 envelope enable, bit 1 repeat, bits 6..4 sweep/mod or noise tap.
    pub envelope1: u8,
    /// `SxRAM` bits 2..0: wave table index (0..4) or disabled (5..7).
    pub wave: u8,
    /// Current envelope level, 0..15.
    pub envelope: u8,
    /// Current wave step, 0..31.
    pub step: u8,
    /// Chip clocks (5 MHz) until the next wave step or noise shift.
    pub divider: u32,
    /// Chip clocks elapsed since the auto-stop interval started.
    pub interval_clocks: u32,
    /// Chip clocks elapsed into the current envelope step.
    pub envelope_clocks: u32,
    /// Current 6-bit sample fed to the mixer, 0..63.
    pub sample: u8,
    /// Current channel output per side (sample times amplitude).
    pub outputs: [u16; 2],
}

impl VbSoundChannelView {
    /// `SxINT` bit 7: channel enabled.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.control & 0x80 != 0
    }

    /// `SxINT` bit 5: stop when the interval expires.
    #[must_use]
    pub const fn auto_stop(&self) -> bool {
        self.control & 0x20 != 0
    }

    /// `SxINT` bits 4..0: auto-stop interval value.
    #[must_use]
    pub const fn interval(&self) -> u8 {
        self.control & 0x1f
    }

    /// Left and right levels from `SxLRV`, 0..15 each.
    #[must_use]
    pub const fn levels(&self) -> [u8; 2] {
        [self.level >> 4, self.level & 0x0f]
    }

    /// `SxEV0` bits 7..4: initial envelope level.
    #[must_use]
    pub const fn envelope_initial(&self) -> u8 {
        self.envelope0 >> 4
    }

    /// `SxEV0` bit 3: envelope grows when set, decays when clear.
    #[must_use]
    pub const fn envelope_grows(&self) -> bool {
        self.envelope0 & 0x08 != 0
    }

    /// `SxEV0` bits 2..0: envelope step interval.
    #[must_use]
    pub const fn envelope_step(&self) -> u8 {
        self.envelope0 & 0x07
    }

    /// `SxEV1` bit 0: envelope stepping enabled.
    #[must_use]
    pub const fn envelope_enabled(&self) -> bool {
        self.envelope1 & 0x01 != 0
    }

    /// `SxEV1` bit 1: envelope reloads initial level after reaching its limit.
    #[must_use]
    pub const fn envelope_repeats(&self) -> bool {
        self.envelope1 & 0x02 != 0
    }

    /// `SxEV1` bits 6..4: sweep/modulation control on channel 5 or noise tap on channel 6.
    #[must_use]
    pub const fn function(&self) -> u8 {
        (self.envelope1 >> 4) & 0x07
    }
}

/// Sweep and modulation state of VSU channel 5 (`S5SWP` and its counters).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbSweepView {
    /// `S5SWP` bit 7: slow unit (7.68 ms) when set, fast unit (0.96 ms) when clear.
    pub slow_clock: bool,
    /// `S5SWP` bits 6..4: interval in clock units (0 disables updates).
    pub interval: u8,
    /// `S5SWP` bit 3: sweep raises frequency when set, lowers when clear.
    pub rise: bool,
    /// `S5SWP` bits 2..0: sweep right-shift count.
    pub shift: u8,
    /// Next entry of the modulation table, 0..32 (32 when stopped at the end).
    pub position: u8,
    /// Length of the active frequency frame in 5 MHz clocks, 0 when idle.
    pub frame: u32,
    /// 5 MHz clocks elapsed in the active frequency frame.
    pub clocks: u32,
    /// Frequency queued to take effect at the end of the active frame.
    pub next: u16,
}

/// The VSU sound chip at a cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VbSoundView {
    pub channels: [VbSoundChannelView; VB_SOUND_CHANNELS],
    pub sweep: VbSweepView,
    /// Five 32-step wave tables, 6-bit samples (0..63).
    pub waves: [[u8; VB_TABLE_STEPS]; VB_WAVE_TABLES],
    /// 32-step signed modulation deltas for channel 5.
    pub modulation: [i8; VB_TABLE_STEPS],
    /// 15-bit noise shift register.
    pub noise: u16,
    /// Feedback tap bit selected by `S6EV1` bits 6..4.
    pub noise_tap: u8,
    /// 5 MHz clocks into the current native output sample, 0..120.
    pub sample_phase: u8,
    /// Current 10-bit converter input, left and right (0..685).
    pub output: [u16; 2],
}

impl Default for VbSoundView {
    fn default() -> Self {
        Self {
            channels: [VbSoundChannelView::default(); VB_SOUND_CHANNELS],
            sweep: VbSweepView::default(),
            waves: [[0; VB_TABLE_STEPS]; VB_WAVE_TABLES],
            modulation: [0; VB_TABLE_STEPS],
            noise: 0,
            noise_tap: 14,
            sample_phase: 0,
            output: [0; 2],
        }
    }
}

/// The board hardware timer at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbTimerView {
    /// Current 16-bit counter (`THR:TLR` as read).
    pub counter: u16,
    /// 16-bit reload value last written to `TLR`/`THR`.
    pub reload: u16,
    /// `TCR` as a processor read returns it.
    pub control: u8,
    /// 20 µs sub-tick counter (0..5) driving the 100 µs slow rate.
    pub tick: u8,
    /// Processor clocks remaining until the next 20 µs tick (1..400).
    pub clocks_to_tick: u16,
    /// Whether the timer interrupt line (level 1) is asserted.
    pub interrupt: bool,
}

impl VbTimerView {
    /// `TCR` bit 0 (`T-Enb`).
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.control & 0x01 != 0
    }

    /// `TCR` bit 1 (`Z-Stat`).
    #[must_use]
    pub const fn zero_status(&self) -> bool {
        self.control & 0x02 != 0
    }

    /// `TCR` bit 3 (`Tim-Z-Int`).
    #[must_use]
    pub const fn zero_interrupt(&self) -> bool {
        self.control & 0x08 != 0
    }

    /// `TCR` bit 4 (`T-Clk-Sel`): true for 20 µs, false for 100 µs.
    #[must_use]
    pub const fn fast(&self) -> bool {
        self.control & 0x10 != 0
    }
}

/// The board game pad port at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbPadView {
    /// Current button word held on the controller (including signature and low battery).
    pub held: u16,
    /// `SDHR:SDLR` latched registers.
    pub data: u16,
    /// `SCR` as a processor read returns it.
    pub control: u8,
    /// Processor clocks remaining in a running hardware read, if any.
    pub clocks_to_end: Option<u16>,
    /// Word latched for a software read.
    pub latched: u16,
    /// Bits shifted since the software latch (0..16).
    pub shifted: u8,
    /// Whether the pad interrupt line (level 0) is asserted.
    pub interrupt: bool,
    /// Whether the debugger low-battery switch (bit 0 of the pad word) is active.
    pub low_battery: bool,
}

impl VbPadView {
    /// `SCR` bit 0 (`S-Abt/Dis`).
    #[must_use]
    pub const fn abort(&self) -> bool {
        self.control & 0x01 != 0
    }

    /// `SCR` bit 1 (`Si-Stat`): hardware read in progress.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.control & 0x02 != 0
    }

    /// `SCR` bit 4 (`Soft-Ck`).
    #[must_use]
    pub const fn soft_clock(&self) -> bool {
        self.control & 0x10 != 0
    }

    /// `SCR` bit 5 (`Para/Si`).
    #[must_use]
    pub const fn soft_select(&self) -> bool {
        self.control & 0x20 != 0
    }

    /// `SCR` bit 7 (`K-Int-Inh`).
    #[must_use]
    pub const fn interrupt_inhibit(&self) -> bool {
        self.control & 0x80 != 0
    }
}

/// The board link port (unconnected) at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbLinkView {
    /// `CCR` as read.
    pub control: u8,
    /// `CCSR` as read.
    pub auxiliary: u8,
    /// `CDTR` byte to send.
    pub transmit: u8,
    /// `CDRR` byte received.
    pub receive: u8,
    /// Whether an exchange is currently running.
    pub busy: bool,
    /// Processor clocks left in an internal-clock exchange, if any.
    pub clocks_to_end: Option<u16>,
    /// Whether the exchange-complete interrupt is asserted.
    pub exchange_interrupt: bool,
    /// Whether the auxiliary-signal interrupt is asserted.
    pub signal_interrupt: bool,
}

impl VbLinkView {
    /// `CCR` bit 4 (`C-Clk-Sel`): true for external clock, false for internal.
    #[must_use]
    pub const fn external_clock(&self) -> bool {
        self.control & 0x10 != 0
    }

    /// `CCR` bit 7 (`C-Int-Inh`).
    #[must_use]
    pub const fn interrupt_inhibit(&self) -> bool {
        self.control & 0x80 != 0
    }

    /// `CCSR` bit 7 (`CC-Int-Inh`).
    #[must_use]
    pub const fn signal_interrupt_inhibit(&self) -> bool {
        self.auxiliary & 0x80 != 0
    }
}

/// The board timer, game pad, link port, wait control and interrupt lines at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbHardwareView {
    pub timer: VbTimerView,
    pub pad: VbPadView,
    pub link: VbLinkView,
    /// `WCR` as read (bit 0 ROM1W, bit 1 EXP1W).
    pub wait_control: u8,
    /// Active interrupt request lines for levels 0..4: Pad, Timer, Pak, Link, VIP.
    pub interrupts: [bool; 5],
}

impl VbHardwareView {
    /// Wait states selected for cartridge ROM (`WCR` bit 0: 1 when set, 2 when clear).
    #[must_use]
    pub const fn rom_waits(&self) -> u8 {
        if self.wait_control & 1 != 0 { 1 } else { 2 }
    }

    /// Wait states selected for cartridge expansion (`WCR` bit 1: 1 when set, 2 when clear).
    #[must_use]
    pub const fn expansion_waits(&self) -> u8 {
        if self.wait_control & 2 != 0 { 1 } else { 2 }
    }
}

/// Debugger methods of the Virtual Boy.
pub trait VbProbeExt: Probe {
    /// The video chip, read without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no chip to show.
    fn vb_video(&self) -> Result<VbVideoView, DebugError>;

    /// The sound chip (VSU), read without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no chip to show.
    fn vb_sound(&self) -> Result<VbSoundView, DebugError>;

    /// The board timer, game pad port, link port, wait control and interrupt
    /// request lines, read without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no board to show.
    fn vb_hardware(&self) -> Result<VbHardwareView, DebugError>;

    /// Set or clear the low-battery bit of the controller word (plan D12).
    ///
    /// # Errors
    /// Returns `Refused` when the machine cannot accept the change.
    fn set_vb_low_battery(&mut self, low: bool) -> Result<(), DebugError>;
}

/// Debugger commands of the Virtual Boy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VbCommand {
    /// Toggle the low-battery flag reported in `SDLR` bit 0.
    SetLowBattery(bool),
}

impl VbCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {
            Self::SetLowBattery(_) => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn VbProbeExt) -> Result<(), DebugError> {
        match self {
            Self::SetLowBattery(low) => probe.set_vb_low_battery(low),
        }
    }
}
