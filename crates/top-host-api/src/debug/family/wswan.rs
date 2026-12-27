// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Bandai `WonderSwan`, `WonderSwan` Color and
//! `SwanCrystal` family.
//!
//! All snapshot views are pure reads at the current cut and never advance
//! time, touch sound catch-up, clear serial receive flags or disturb RTC or
//! flash state.

use alloc::boxed::Box;

use crate::{AddressSpace, DebugError, Probe, SourceId};

/// Processor source identifier of the NEC V30MZ.
pub const WSWAN_CPU: SourceId = SourceId(0);

/// 20-bit physical address bus (`0x00000..=0xFFFFF`).
pub const WSWAN_BUS: AddressSpace = AddressSpace(0);
/// Internal RAM (16 KiB on ASWAN, 64 KiB on SPHINX and SPHINX2).
pub const WSWAN_RAM: AddressSpace = AddressSpace(1);
/// Cartridge battery-backed save RAM, when fitted.
pub const WSWAN_SAVE: AddressSpace = AddressSpace(2);
/// Cartridge ROM or development flash image.
pub const WSWAN_ROM: AddressSpace = AddressSpace(3);
/// Console internal serial EEPROM (128 B on ASWAN, 2 KiB on colour models).
pub const WSWAN_EEPROM: AddressSpace = AddressSpace(4);
/// Cartridge serial EEPROM, when fitted.
pub const WSWAN_CART_EEPROM: AddressSpace = AddressSpace(5);
/// Side-effect-free I/O port space (`0x00..=0xFF`).
pub const WSWAN_PORTS: AddressSpace = AddressSpace(6);

/// Width of one tile in dots.
pub const WSWAN_TILE_WIDTH: usize = 8;
/// Height of one tile in dots.
pub const WSWAN_TILE_HEIGHT: usize = 8;
/// Pixels in one decoded 8x8 tile.
pub const WSWAN_TILE_PIXELS: usize = WSWAN_TILE_WIDTH * WSWAN_TILE_HEIGHT;
/// Tiles addressable in monochrome mode.
pub const WSWAN_TILES_MONO: usize = 512;
/// Tiles addressable in colour modes (two banks of 512).
pub const WSWAN_TILES_COLOUR: usize = 1024;
/// Screen map dimension in cells (32 by 32).
pub const WSWAN_MAP_CELLS: usize = 32;
/// Entries in the hardware sprite table.
pub const WSWAN_SPRITES: usize = 128;
/// Hardware palette slots (0..15).
pub const WSWAN_PALETTES: usize = 16;
/// Number of low I/O ports captured in a snapshot (`0x00..=0xFF`).
pub const WSWAN_PORT_COUNT: usize = 256;
/// Samples per sound channel wave table.
pub const WSWAN_WAVE_STEPS: usize = 32;

/// Compute a 20-bit physical V30MZ address from `segment:offset`.
#[must_use]
pub const fn wswan_physical_address(segment: u16, offset: u16) -> u32 {
    (((segment as u32) << 4) + offset as u32) & 0x000F_FFFF
}

/// System chip model of the console.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WswanModel {
    /// ASWAN monochrome console (`WonderSwan`).
    #[default]
    Aswan,
    /// SPHINX colour console (`WonderSwan` Color).
    Sphinx,
    /// SPHINX2 colour console (`SwanCrystal`).
    Sphinx2,
}

/// Active display video mode selected by port `0x60`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WswanVideoMode {
    /// Shade table and monochrome palette ports, 2-bit planar tiles.
    #[default]
    Mono,
    /// Palette RAM, 2-bit planar tiles.
    Colour2,
    /// Palette RAM, 4-bit planar tiles.
    Colour4Planar,
    /// Palette RAM, 4-bit packed tiles.
    Colour4Packed,
}

impl WswanVideoMode {
    /// Whether the mode reads colours from colour palette RAM.
    #[must_use]
    pub const fn is_colour(self) -> bool {
        !matches!(self, Self::Mono)
    }

    /// Colour depth in bits per pixel (`2` or `4`).
    #[must_use]
    pub const fn bits_per_pixel(self) -> u8 {
        match self {
            Self::Mono | Self::Colour2 => 2,
            Self::Colour4Planar | Self::Colour4Packed => 4,
        }
    }

    /// Number of tiles addressable in this video mode (`512` or `1024`).
    #[must_use]
    pub const fn tile_count(self) -> u16 {
        if self.is_colour() { 1024 } else { 512 }
    }
}

/// Cartridge mapper chip fitted in the slot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WswanMapperKind {
    #[default]
    Bandai2001,
    Bandai2003,
    Karnak,
}

/// NEC V30MZ processor state and beam clock position at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanCpuView {
    pub ax: u16,
    pub cx: u16,
    pub dx: u16,
    pub bx: u16,
    pub sp: u16,
    pub bp: u16,
    pub si: u16,
    pub di: u16,
    pub es: u16,
    pub cs: u16,
    pub ss: u16,
    pub ds: u16,
    pub ip: u16,
    pub flags: u16,
    /// 20-bit physical address of `CS:IP`.
    pub physical_pc: u32,
    pub halted: bool,
    pub defer_interrupt: bool,
    pub nmi_pending: bool,
    /// Non-zero while paused between iterations of a repeated string instruction.
    pub repeat_length: u16,
    /// Processor clocks elapsed since power-on.
    pub clock: u64,
    /// Current display scanline (`0..=last_line`).
    pub line: u8,
    /// Processor clocks elapsed inside the current scanline (`0..256`).
    pub line_clock: u32,
}

impl WswanCpuView {
    /// Segmented program counter `(CS, IP)`.
    #[must_use]
    pub const fn cs_ip(&self) -> (u16, u16) {
        (self.cs, self.ip)
    }
}

/// Interrupt controller registers (`0xB0`, `0xB2`, `0xB4`) and level lines.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanIrqView {
    /// Vector base written to port `0xB0` (bits 7..3).
    pub vector_base: u8,
    /// Highest pending interrupt vector, or `None` when no source is pending.
    pub active_vector: Option<u8>,
    /// Interrupt enable mask (port `0xB2`).
    pub enable: u8,
    /// Latched pending interrupts (port `0xB4`).
    pub pending: u8,
    /// Asserted level-triggered lines (bit 0 serial send, bit 2 cartridge,
    /// bit 3 serial receive).
    pub levels: u8,
}

/// Horizontal and vertical blank timers (`0xA2`, `0xA4..=0xAB`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanTimerView {
    /// Port `0xA2`.
    pub control: u8,
    pub hblank_reload: u16,
    pub hblank_counter: u16,
    pub hblank_stalled: bool,
    pub vblank_reload: u16,
    pub vblank_counter: u16,
    pub vblank_stalled: bool,
}

impl WswanTimerView {
    /// Port `0xA2` bit 0: horizontal timer write-back enabled.
    #[must_use]
    pub const fn hblank_enabled(&self) -> bool {
        self.control & 0x01 != 0
    }

    /// Port `0xA2` bit 1: horizontal timer auto-reload.
    #[must_use]
    pub const fn hblank_repeat(&self) -> bool {
        self.control & 0x02 != 0
    }

    /// Port `0xA2` bit 2: vertical timer write-back enabled.
    #[must_use]
    pub const fn vblank_enabled(&self) -> bool {
        self.control & 0x04 != 0
    }

    /// Port `0xA2` bit 3: vertical timer auto-reload.
    #[must_use]
    pub const fn vblank_repeat(&self) -> bool {
        self.control & 0x08 != 0
    }
}

/// General DMA (`0x40..=0x48`) and Sound DMA (`0x4A..=0x52`) state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanDmaView {
    pub general_source: u32,
    pub general_destination: u16,
    pub general_length: u16,
    pub general_control: u8,
    pub general_active: bool,
    pub general_moving: bool,
    pub sound_source: u32,
    pub sound_source_shadow: u32,
    pub sound_length: u32,
    pub sound_length_shadow: u32,
    pub sound_control: u8,
    pub sound_timer: u8,
}

/// Serial UART port (`0xB1`, `0xB3`) read without clearing receive status.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanSerialView {
    pub control: u8,
    pub status: u8,
    pub send_buffer: u8,
    pub send_clocks: u16,
    pub receive_buffer: u8,
    pub send_irq: bool,
    pub receive_irq: bool,
}

/// Serial 93LCx6 EEPROM port state (internal `0xBA..=0xBE` or cartridge `0xC4..=0xC8`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanEepromView {
    pub size_bytes: u32,
    pub read_data: u16,
    pub write_data: u16,
    pub command: u16,
    pub status: u8,
    pub write_enabled: bool,
    pub protected: bool,
}

/// KARNAK cartridge timer and ADPCM decoder snapshot (ports `0xD6`, `0xD8`, `0xD9`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanKarnakView {
    pub enabled: bool,
    pub period: u8,
    pub timer_counter: u16,
    pub accumulator: u16,
    pub step_index: u8,
    pub low_nibble: bool,
    pub input_latch: u8,
    pub sample_output: u8,
    pub timer_irq: bool,
}

/// Cartridge mapper banks, GPIO pins, save media, RTC, KARNAK and flash status.
#[allow(clippy::struct_excessive_bools)] // Independent cartridge hardware status flags.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanCartridgeView {
    pub mapper: WswanMapperKind,
    pub linear_bank: u8,
    pub ram_bank: u16,
    pub rom0_bank: u16,
    pub rom1_bank: u16,
    pub pin_direction: u8,
    pub pin_level: u8,
    pub rom_in_save_window: bool,
    pub save_ram_bytes: u32,
    pub eeprom: Option<WswanEepromView>,
    pub has_rtc: bool,
    pub rtc_status: u8,
    pub rtc_data: u8,
    pub rtc_busy: bool,
    pub rtc_irq: bool,
    pub karnak: Option<WswanKarnakView>,
    pub has_flash: bool,
    pub flash_protected: u16,
    pub flash_busy: bool,
    pub flash_fast: bool,
}

/// Complete register and I/O port snapshot at the current cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WswanSystemView {
    pub model: WswanModel,
    pub colour_mode: bool,
    pub video_mode: WswanVideoMode,
    pub boot_locked: bool,
    /// Port `0xA0`.
    pub system_control: u8,
    /// Port `0x60` (colour models).
    pub system_control2: u8,
    /// Port `0x62` (colour models).
    pub system_control3: u8,
    /// Port `0xA3`.
    pub system_test: u8,
    /// Port `0xB7`.
    pub nmi_control: u8,
    /// Key matrix group select bits written to port `0xB5`.
    pub key_select: u8,
    /// Port `0xB5` as read without mutating the interrupt edge latch.
    pub key_read: u8,
    /// Raw 12-bit held button mask.
    pub held_keys: u16,
    /// Port `0x1A` including volume and output icon segments.
    pub icon_status: u8,
    /// Port `0x14`.
    pub lcd_control: u8,
    /// Port `0x15`.
    pub lcd_icons: u8,
    pub cpu: WswanCpuView,
    pub irq: WswanIrqView,
    pub timers: WswanTimerView,
    pub dma: WswanDmaView,
    pub serial: WswanSerialView,
    pub internal_eeprom: WswanEepromView,
    pub cartridge: WswanCartridgeView,
    /// Full side-effect-free snapshot of I/O ports `0x00..=0xFF`.
    pub ports: [u8; WSWAN_PORT_COUNT],
}

impl WswanSystemView {
    /// Side-effect-free value of port `index` (`0x00..=0xFF`).
    #[must_use]
    pub fn port(&self, index: u8) -> u8 {
        self.ports[usize::from(index)]
    }
}

/// One of the four wave sound channels (`0..4`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanSoundChannelView {
    pub enabled: bool,
    /// 11-bit frequency register value.
    pub frequency: u16,
    pub volume_left: u8,
    pub volume_right: u8,
    /// Raw volume byte (also the 8-bit sample in channel 2 voice mode).
    pub raw_volume: u8,
    pub timer: u16,
    pub step: u8,
    /// Current `[left, right]` channel mixer output.
    pub output: [u16; 2],
    /// 32 decoded 4-bit samples (`0..=15`) from internal RAM at `wave_base`.
    pub wave: [u8; WSWAN_WAVE_STEPS],
}

/// Sound unit snapshot: four wave channels, sweep, noise, Hyper Voice and mixer.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WswanSoundView {
    pub channels: [WswanSoundChannelView; 4],
    /// Port `0x90`.
    pub channel_control: u8,
    /// Port `0x91` as read (bit 7 indicates headphones present).
    pub output_control: u8,
    /// Port `0x94`.
    pub voice_volume: u8,
    /// Port `0x8F` (units of 64 bytes in internal RAM).
    pub wave_base: u8,
    pub sweep_step: i8,
    pub sweep_time: u8,
    pub sweep_clock: u16,
    pub sweep_timer: u8,
    pub noise_control: u8,
    pub noise_register: u16,
    /// Feedback tap bit selected by `noise_control` bits `2..=0`.
    pub noise_tap: u8,
    pub test: u8,
    pub speaker_volume: u8,
    pub main_volume: u8,
    pub headphones: bool,
    pub hyper_voice_control: u16,
    pub hyper_voice_left: i16,
    pub hyper_voice_right: i16,
    pub hyper_voice_samples: [u8; 2],
    pub hyper_voice_side: u8,
    pub hyper_voice_timer: u8,
    pub window_clock: u32,
    /// `[left, right]` channel output sums before final output scaling.
    pub side_sum: [u16; 2],
}

/// Palette debugger view for monochrome and colour video modes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WswanPalettesView {
    pub video_mode: WswanVideoMode,
    pub colour_mode: bool,
    /// Port `0x01`.
    pub back_colour: u8,
    /// Resolved 12-bit `0x0RGB` backdrop colour in the active video mode.
    pub backdrop_rgb12: u16,
    /// Raw shade table ports `0x1C..=0x1F`.
    pub shade_table: [u8; 4],
    /// Decoded 4-bit panel shades (`0` lightest .. `15` darkest) for entries `0..8`.
    pub shades: [u8; 8],
    /// Sixteen raw monochrome palette words from ports `0x20..=0x3F`.
    pub mono_palettes: [u16; WSWAN_PALETTES],
    /// Sixteen 16-entry colour palettes from palette RAM `0xFE00..=0xFFFF`
    /// (`0x0RGB` words, masked to 12 bits).
    pub colour_ram: [[u16; 16]; WSWAN_PALETTES],
    /// Mode-resolved 12-bit `0x0RGB` colours per palette (`0..4` in 2-bit
    /// modes, `0..16` in 4-bit modes).
    pub resolved: [[u16; 16]; WSWAN_PALETTES],
}

impl WswanPalettesView {
    /// Whether pixel `index` in `palette` is transparent in the active mode.
    #[must_use]
    pub const fn is_transparent(&self, palette: u8, index: u8) -> bool {
        if index != 0 {
            return false;
        }
        match self.video_mode {
            WswanVideoMode::Mono | WswanVideoMode::Colour2 => palette & 0x04 != 0,
            WswanVideoMode::Colour4Planar | WswanVideoMode::Colour4Packed => true,
        }
    }

    /// Resolved 12-bit `0x0RGB` colour for `(palette, index)`, or `None` if
    /// out of range.
    #[must_use]
    pub fn colour_rgb12(&self, palette: u8, index: u8) -> Option<u16> {
        self.resolved
            .get(usize::from(palette))?
            .get(usize::from(index))
            .copied()
    }
}

/// Decoded tile pattern sheet for the active video mode.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WswanTilesView {
    pub video_mode: WswanVideoMode,
    /// `2` in mono/colour-2bpp modes, `4` in 4bpp planar/packed modes.
    pub bits_per_pixel: u8,
    /// `512` in mono mode, `1024` in colour modes.
    pub tile_count: u16,
    /// Starting address of tile 0 in internal RAM (`0x2000` or `0x4000`).
    pub base_address: u16,
    /// Decoded pixel colour indices (`tile_count * 64` bytes, row-major 8x8
    /// per tile).
    pub pixels: Box<[u8]>,
}

impl WswanTilesView {
    /// Borrow the 64 row-major colour indices of tile `index`.
    #[must_use]
    pub fn tile(&self, index: u16) -> Option<&[u8]> {
        let start = usize::from(index).checked_mul(WSWAN_TILE_PIXELS)?;
        let end = start.checked_add(WSWAN_TILE_PIXELS)?;
        self.pixels.get(start..end)
    }

    /// Colour index at `(x, y)` inside `tile`, or `None` when out of bounds.
    #[must_use]
    pub fn pixel(&self, tile: u16, x: u8, y: u8) -> Option<u8> {
        if usize::from(x) >= WSWAN_TILE_WIDTH || usize::from(y) >= WSWAN_TILE_HEIGHT {
            return None;
        }
        let tile_pixels = self.tile(tile)?;
        tile_pixels
            .get(usize::from(y) * WSWAN_TILE_WIDTH + usize::from(x))
            .copied()
    }
}

/// Display window rectangle (Screen 2 window `0x08..=0x0B` or sprite window `0x0C..=0x0F`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanWindowView {
    pub enabled: bool,
    /// For Screen 2: draw outside the window instead of inside (`0x00` bit 4).
    /// Unused for the sprite window (each sprite chooses inside/outside).
    pub outside: bool,
    pub left: u8,
    pub top: u8,
    pub right: u8,
    pub bottom: u8,
}

impl WswanWindowView {
    /// Whether `(x, y)` lies inside the inclusive rectangle.
    #[must_use]
    pub const fn contains(&self, x: u8, y: u8) -> bool {
        self.left <= x && x <= self.right && self.top <= y && y <= self.bottom
    }
}

/// One decoded cell of a 32x32 screen tile map.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanMapCellView {
    pub raw: u16,
    /// Tile index (`0..511` in mono mode, `0..1023` in colour modes).
    pub tile: u16,
    /// Palette index (`0..15`).
    pub palette: u8,
    pub horizontal_flip: bool,
    pub vertical_flip: bool,
}

/// One 32x32 background screen layer (Screen 1 or Screen 2).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WswanScreenView {
    pub enabled: bool,
    pub map_address: u16,
    pub scroll_x: u8,
    pub scroll_y: u8,
    /// 1024 decoded cells (`32 * 32`, row-major).
    pub cells: Box<[WswanMapCellView]>,
}

impl WswanScreenView {
    /// Cell at `(cell_x, cell_y)` in `0..32`.
    #[must_use]
    pub fn cell(&self, cell_x: u8, cell_y: u8) -> Option<WswanMapCellView> {
        if usize::from(cell_x) >= WSWAN_MAP_CELLS || usize::from(cell_y) >= WSWAN_MAP_CELLS {
            return None;
        }
        self.cells
            .get(usize::from(cell_y) * WSWAN_MAP_CELLS + usize::from(cell_x))
            .copied()
    }
}

/// Both background screens and Screen 2 window state at the current cut.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WswanMapsView {
    pub video_mode: WswanVideoMode,
    pub colour_mode: bool,
    /// Port `0x00`.
    pub display_control: u8,
    /// Port `0x07`.
    pub screen_base: u8,
    pub screen2_window: WswanWindowView,
    /// `[Screen 1, Screen 2]`.
    pub screens: [WswanScreenView; 2],
}

/// One decoded 4-byte sprite table entry.
#[allow(clippy::struct_excessive_bools)] // Independent sprite attribute bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WswanSpriteEntryView {
    /// Scan-order slot index (`0..128`), starting from the first sprite.
    pub index: u8,
    pub raw_attributes: u16,
    /// Tile index (`0..511`; sprites always use bank 0).
    pub tile: u16,
    /// Palette index (`8..15`).
    pub palette: u8,
    pub x: u8,
    pub y: u8,
    pub outside_window: bool,
    /// True when the sprite draws in front of Screen 2.
    pub priority: bool,
    pub horizontal_flip: bool,
    pub vertical_flip: bool,
    /// True when this slot falls within the active sprite count.
    pub active: bool,
}

/// Sprite debugger view: live RAM table and line-144 latched hardware copy.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WswanSpritesView {
    pub video_mode: WswanVideoMode,
    pub colour_mode: bool,
    /// Port `0x00` bit 2.
    pub enabled: bool,
    /// Base address of the sprite table in internal RAM (from port `0x04`).
    pub table_address: u16,
    /// First sprite index (port `0x05`, 7 bits).
    pub first: u8,
    /// Live sprite count register (port `0x06`).
    pub count: u8,
    /// Sprite count latched at the start of line 144.
    pub latched_count: u8,
    /// Sprite table words copied so far during line 144 (`0..=256`).
    pub copied_words: u16,
    pub window: WswanWindowView,
    /// 128 entries read directly from internal RAM starting at `first`
    /// (wrapping inside the 512-byte table), matching the hardware scan order.
    pub live: Box<[WswanSpriteEntryView]>,
    /// 128 entries read from the line-144 latched copy used by the renderer.
    pub latched: Box<[WswanSpriteEntryView]>,
}

/// Debugger methods of the `WonderSwan` family.
pub trait WswanProbeExt: Probe {
    /// Complete CPU, system chip, interrupt, timer, DMA, serial, EEPROM,
    /// cartridge and I/O port snapshot at the current cut, read without side
    /// effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no board to inspect.
    fn wswan_system(&self) -> Result<WswanSystemView, DebugError>;

    /// Sound generator channels, decoded wave tables, sweep, noise, Hyper
    /// Voice and mixer state, read directly from the sound unit without
    /// running pending catch-up clocks.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no sound unit to inspect.
    fn wswan_sound(&self) -> Result<WswanSoundView, DebugError>;

    /// Shade table, monochrome palettes, colour palette RAM and resolved
    /// 12-bit `0x0RGB` palette entries from the live display registers and
    /// video mode.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no display unit to inspect.
    fn wswan_palettes(&self) -> Result<WswanPalettesView, DebugError>;

    /// Decoded 8x8 tile patterns for the live video mode (`512` tiles in
    /// monochrome mode, `1024` tiles in colour modes).
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no display unit to inspect.
    fn wswan_tiles(&self) -> Result<WswanTilesView, DebugError>;

    /// Screen 1 and Screen 2 tile maps, scroll offsets and Screen 2 window
    /// state from the live display registers and internal RAM.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no display unit to inspect.
    fn wswan_maps(&self) -> Result<WswanMapsView, DebugError>;

    /// Live RAM sprite table and line-144 latched copy, together with sprite
    /// window and table selection registers.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no display unit to inspect.
    fn wswan_sprites(&self) -> Result<WswanSpritesView, DebugError>;

    /// Plug or unplug the headphones at the current cut.
    ///
    /// # Errors
    /// Returns `Refused` when the machine cannot accept the change.
    fn set_wswan_headphones(&mut self, plugged: bool) -> Result<(), DebugError>;

    /// Press the console's volume button at the current cut.
    ///
    /// # Errors
    /// Returns `Refused` when the machine cannot accept the change.
    fn wswan_press_sound_button(&mut self) -> Result<(), DebugError>;
}

/// Debugger commands of the `WonderSwan` family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WswanCommand {
    /// Plug or unplug the headphones (updates audio output routing and port
    /// `0x91` bit 7).
    SetHeadphones(bool),
    /// Press the console's volume button.
    PressSoundButton,
}

impl WswanCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {
            Self::SetHeadphones(_) | Self::PressSoundButton => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn WswanProbeExt) -> Result<(), DebugError> {
        match self {
            Self::SetHeadphones(plugged) => probe.set_wswan_headphones(plugged),
            Self::PressSoundButton => probe.wswan_press_sound_button(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn physical_address_wraps_at_twenty_bits() {
        assert_eq!(wswan_physical_address(0xF000, 0x0000), 0xF_0000);
        assert_eq!(wswan_physical_address(0xFFFF, 0x0000), 0xF_FFF0);
        assert_eq!(wswan_physical_address(0xFFFF, 0x0010), 0x0_0000);
        assert_eq!(wswan_physical_address(0xFFFF, 0x0025), 0x0_0015);
    }

    #[test]
    fn video_mode_and_palette_transparency_helpers_match_hardware_rules() {
        assert!(!WswanVideoMode::Mono.is_colour());
        assert_eq!(WswanVideoMode::Mono.bits_per_pixel(), 2);
        assert_eq!(WswanVideoMode::Mono.tile_count(), 512);
        assert!(WswanVideoMode::Colour2.is_colour());
        assert_eq!(WswanVideoMode::Colour2.bits_per_pixel(), 2);
        assert_eq!(WswanVideoMode::Colour2.tile_count(), 1024);
        assert_eq!(WswanVideoMode::Colour4Planar.bits_per_pixel(), 4);
        assert_eq!(WswanVideoMode::Colour4Packed.bits_per_pixel(), 4);

        let mut palettes = WswanPalettesView {
            video_mode: WswanVideoMode::Mono,
            ..WswanPalettesView::default()
        };
        assert!(!palettes.is_transparent(0, 0));
        assert!(palettes.is_transparent(4, 0));
        assert!(!palettes.is_transparent(8, 0));
        assert!(palettes.is_transparent(12, 0));
        assert!(!palettes.is_transparent(4, 1));

        palettes.video_mode = WswanVideoMode::Colour4Packed;
        assert!(palettes.is_transparent(0, 0));
        assert!(palettes.is_transparent(8, 0));
        assert!(!palettes.is_transparent(0, 1));
    }

    #[test]
    fn tile_screen_and_window_helpers_handle_bounds_cleanly() {
        let mut pixels = vec![0u8; 2 * WSWAN_TILE_PIXELS];
        pixels[WSWAN_TILE_PIXELS + 2 * WSWAN_TILE_WIDTH + 5] = 11;
        let tiles = WswanTilesView {
            video_mode: WswanVideoMode::Colour4Planar,
            bits_per_pixel: 4,
            tile_count: 2,
            base_address: 0x4000,
            pixels: pixels.into_boxed_slice(),
        };
        assert_eq!(tiles.pixel(1, 5, 2), Some(11));
        assert_eq!(tiles.pixel(1, 8, 0), None);
        assert_eq!(tiles.pixel(1, 0, 8), None);
        assert_eq!(tiles.pixel(2, 0, 0), None);

        let mut cells = vec![WswanMapCellView::default(); WSWAN_MAP_CELLS * WSWAN_MAP_CELLS];
        cells[3 * WSWAN_MAP_CELLS + 7].tile = 42;
        let screen = WswanScreenView {
            enabled: true,
            map_address: 0x1000,
            scroll_x: 4,
            scroll_y: 8,
            cells: cells.into_boxed_slice(),
        };
        assert_eq!(screen.cell(7, 3).map(|cell| cell.tile), Some(42));
        assert_eq!(screen.cell(32, 0), None);

        let window = WswanWindowView {
            enabled: true,
            outside: false,
            left: 10,
            top: 20,
            right: 30,
            bottom: 40,
        };
        assert!(window.contains(10, 20));
        assert!(window.contains(30, 40));
        assert!(!window.contains(9, 20));
        assert!(!window.contains(31, 40));

        assert!(!WswanCommand::SetHeadphones(true).requires_pause());
        assert!(!WswanCommand::PressSoundButton.requires_pause());
    }
}
