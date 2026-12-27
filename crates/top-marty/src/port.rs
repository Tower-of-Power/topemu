// SPDX-License-Identifier: MPL-2.0
//! I/O map \[1, section 5]: which device answers at each byte port.

use crate::Model;

/// Only the optional RAM card responds here, and only on reads (quirk 97).
/// The fixed board leaves it open, including for write timing.
pub const RAM_SIZE: u16 = 0x05e8;

/// Owner of a port on the fixed board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    /// Interrupt controller for lines 0-7.
    PicMaster,
    /// Interrupt controller for lines 8-15.
    PicSlave,
    /// Reset cause, software reset, vector protection and power off.
    Reset,
    /// Capability bits and non-maskable interrupt mask, `0024h`, `0025h`,
    /// `0028h` and `05EDh`.
    Capability,
    /// Free-running microsecond counter.
    FreeRunCounter,
    /// Machine identification.
    MachineId,
    /// Serial identification ROM.
    SerialId,
    /// Timer channels 0-2.
    TimerLow,
    /// Timer channels 3-5.
    TimerHigh,
    /// Timer interrupt control and buzzer gate.
    TimerControl,
    /// Second interval timer of the console.
    IntervalTimer,
    /// One-microsecond wait.
    Wait,
    /// Clock chip.
    Rtc,
    /// DMA controller.
    Dma,
    /// Floppy controller and drive control.
    Floppy,
    /// Resolution status, `0400h`.
    Resolution,
    /// Memory map switches and the backup memory protection.
    Mapping,
    /// Display controller, output control, status and write mask.
    Video,
    /// Sprite registers.
    Sprite,
    /// Console latches without a known function (U-4713).
    Latch,
    /// IC card slot.
    IcCard,
    /// CD controller.
    Cd,
    /// Pad ports.
    Pad,
    /// Sound: FM, PCM, volumes, gates and converter.
    Sound,
    /// Expansion interrupt mask and status.
    Expansion,
    /// Text memory flag and vertical interrupt clear.
    VideoInterrupt,
    /// Keyboard controller.
    Keyboard,
    /// Battery-backed settings memory, on even ports.
    SettingsRam,
    /// Palettes, layer enable, sync status and output control readback.
    Palette,
    /// FM-R video, kanji font and buzzer registers: the same ones as in memory
    /// at `CFF80h`.
    TextRegisters,
    /// Nothing answers. Reads give ones.
    Open,
}

/// Fixed owner of a byte port. A port inside a device's block that the device does
/// not decode is still the device's: it answers with ones itself.
#[must_use]
pub const fn decode(port: u16) -> Device {
    decode_for(Model::Console, port)
}

/// Byte-port ownership including the car unit's open drive bus (quirk 98).
#[must_use]
pub const fn decode_for(model: Model, port: u16) -> Device {
    match port {
        0x0000 | 0x0002 => Device::PicMaster,
        0x0010 | 0x0012 => Device::PicSlave,
        0x0020 | 0x0022 => Device::Reset,
        0x0024 | 0x0025 | 0x0028 | 0x05ed => Device::Capability,
        0x0026 | 0x0027 => Device::FreeRunCounter,
        0x0030 | 0x0031 => Device::MachineId,
        0x0032 => Device::SerialId,
        0x0040 | 0x0042 | 0x0044 | 0x0046 => Device::TimerLow,
        0x0050 | 0x0052 | 0x0054 | 0x0056 => Device::TimerHigh,
        0x0060 => Device::TimerControl,
        0x0068 | 0x006a | 0x006b => Device::IntervalTimer,
        0x006c => Device::Wait,
        0x0070 | 0x0080 => Device::Rtc,
        0x00a0..=0x00af => Device::Dma,
        0x0200..=0x020e if model.has_floppy() => Device::Floppy,
        0x0400 => Device::Resolution,
        0x0404 | 0x0480 | 0x0484 | 0x0486 => Device::Mapping,
        0x0440 | 0x0442 | 0x0443 | 0x0448 | 0x044a | 0x044c | 0x0458..=0x045b => Device::Video,
        0x0450 | 0x0452 => Device::Sprite,
        0x0487 | 0x0488 | 0x0494 | 0x0496 => Device::Latch,
        0x048a | 0x0490 | 0x0491 => Device::IcCard,
        0x04c0..=0x04cd => Device::Cd,
        0x04d0 | 0x04d2 | 0x04d6 => Device::Pad,
        0x04d5
        | 0x04d8
        | 0x04da
        | 0x04dc
        | 0x04de
        | 0x04e0..=0x04e3
        | 0x04e7..=0x04ec
        | 0x04f0..=0x04f8 => Device::Sound,
        0x05c0 | 0x05c2 => Device::Expansion,
        0x05c8 | 0x05ca => Device::VideoInterrupt,
        0x0600 | 0x0602 | 0x0604 => Device::Keyboard,
        0x3000..=0x3fff if port & 1 == 0 => Device::SettingsRam,
        0xfd90..=0xfda0 | 0xfda2 | 0xfda4 => Device::Palette,
        0xff80..=0xffff => Device::TextRegisters,
        _ => Device::Open,
    }
}

/// Offset from `CFF80h` of a port that [`decode`] gives to the FM-R registers.
#[must_use]
pub const fn text_register(port: u16) -> u16 {
    port & 0x7f
}

/// Offset in the settings memory of a port that [`decode`] gives to it. The
/// 2048 even ports show the first 2 KiB, one byte each.
#[must_use]
pub const fn settings_offset(port: u16) -> u16 {
    (port & 0x0fff) >> 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_ports_are_even() {
        assert_eq!(decode(0x3000), Device::SettingsRam);
        assert_eq!(decode(0x3001), Device::Open);
        assert_eq!(settings_offset(0x3ffe), 0x07ff);
    }

    #[test]
    fn absent_devices_are_open() {
        // SCSI and the memory wait registers of the computers.
        for port in [0x0c30, 0x0c32, 0x05e2, 0x05e8] {
            assert_eq!(decode(port), Device::Open);
        }
        // The serial port of the computers (quirk 88).
        for port in 0x0a00..=0x0a0b {
            assert_eq!(decode(port), Device::Open);
        }
    }

    #[test]
    fn text_registers_have_ports() {
        for (port, offset) in [(0xff81, 1), (0xff94, 0x14), (0xff98, 0x18)] {
            assert_eq!(decode(port), Device::TextRegisters);
            assert_eq!(text_register(port), offset);
        }
    }

    #[test]
    fn neighbours_go_to_their_own_devices() {
        assert_eq!(decode(0x0486), Device::Mapping);
        assert_eq!(decode(0x0487), Device::Latch);
        assert_eq!(decode(0x04d5), Device::Sound);
        assert_eq!(decode(0x04d6), Device::Pad);
        assert_eq!(decode(0x04d8), Device::Sound);
    }
}
