// SPDX-License-Identifier: MPL-2.0

use super::{
    BoardConfig, Controller, Expansion, Irq, Mapper, Pokey, Ram, RamDecode, Region, Window,
};

pub(super) const HEADER_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Malformed {
    ShortHeader,
    DeclaredLength,
    MapperConflict,
    WindowConflict,
    IrqWithoutDevice,
    RomGeometry,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unsupported {
    Version(u8),
    Hardware(RawHardware),
}

/// Keep active encodings available for diagnostics, including unsupported ones.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RawHardware {
    pub mapper: u16,
    pub options: u8,
    pub audio: u16,
    pub irq: u16,
    pub controllers: [u8; 2],
    pub expansion: u8,
    pub version: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    bytes: [u8; HEADER_BYTES],
}

/// A bounded image envelope. For raw images, the complete input is the payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Image<'a> {
    pub header: Option<Header>,
    pub payload: &'a [u8],
    pub trailing_bytes: usize,
}

pub(super) fn has_magic(bytes: &[u8]) -> bool {
    bytes.get(1..10) == Some(b"ATARI7800")
}

impl<'a> Image<'a> {
    /// Strip an A78 envelope, retaining the declared payload and trailer size.
    ///
    /// # Errors
    /// Returns malformed recognized envelopes.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Malformed> {
        if !has_magic(bytes) {
            return Ok(Self {
                header: None,
                payload: bytes,
                trailing_bytes: 0,
            });
        }
        let &raw = bytes.first_chunk().ok_or(Malformed::ShortHeader)?;
        let payload = declared_payload(bytes).ok_or(Malformed::DeclaredLength)?;
        Ok(Self {
            header: Some(Header { bytes: raw }),
            payload,
            trailing_bytes: bytes.len() - HEADER_BYTES - payload.len(),
        })
    }

    /// Decode and validate the board described by the envelope, if present.
    ///
    /// # Errors
    /// Returns malformed metadata or an unsupported version or hardware encoding.
    pub fn header_board(self) -> Result<Option<BoardConfig>, super::HeaderError> {
        self.header
            .map(|header| {
                let config = header.decode()?;
                config.validate(self.payload.len())?;
                Ok(config)
            })
            .transpose()
    }
}

/// Also works on a prefix that contains the entire declared payload.
pub(super) fn declared_payload(bytes: &[u8]) -> Option<&[u8]> {
    let count = u32::from_be_bytes(*bytes.get(0x31..0x35)?.first_chunk()?);
    if count == 0 {
        return None;
    }
    bytes
        .get(HEADER_BYTES..)?
        .get(..usize::try_from(count).ok()?)
}

impl Header {
    #[must_use]
    pub const fn version(self) -> u8 {
        self.bytes[0]
    }

    #[must_use]
    pub const fn tv_flags(self) -> u8 {
        self.bytes[0x39]
    }

    #[must_use]
    pub const fn save_flags(self) -> u8 {
        self.bytes[0x3a]
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; HEADER_BYTES] {
        &self.bytes
    }

    pub(super) fn decode(self) -> Result<BoardConfig, super::HeaderError> {
        use super::HeaderError::Unsupported as Unhandled;

        let version = self.version();
        let word = |at| u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]]);
        let controllers = [self.bytes[0x37], self.bytes[0x38]];
        let expansion = self.bytes[0x3f];
        let raw = match version {
            1..=3 => RawHardware {
                mapper: word(0x35),
                options: 0,
                audio: word(0x35),
                irq: if version == 3 {
                    u16::from(self.bytes[0x3e])
                } else {
                    0
                },
                controllers,
                expansion,
                version,
            },
            4 => RawHardware {
                mapper: u16::from(self.bytes[0x40]),
                options: self.bytes[0x41],
                audio: word(0x42),
                irq: word(0x44),
                controllers,
                expansion,
                version,
            },
            _ => return Err(Unhandled(Unsupported::Version(version))),
        };
        let unsupported = || Unhandled(Unsupported::Hardware(raw));
        let mut board = if version == 4 {
            raw.v4()?
        } else {
            raw.legacy()?
        };
        board.controllers = [
            controller(controllers[0]).ok_or_else(unsupported)?,
            controller(controllers[1]).ok_or_else(unsupported)?,
        ];
        board.region = if self.tv_flags() & 1 == 0 {
            Region::Ntsc
        } else {
            Region::Pal
        };
        if expansion & 1 != 0 || (version < 4 && board.ym2151) {
            board.expansion = Expansion::Xm;
        } else if self.save_flags() & 1 != 0 {
            board.expansion = Expansion::HighScore;
        }
        Ok(board)
    }
}

fn controller(code: u8) -> Option<Controller> {
    const CONTROLLERS: [Controller; 13] = [
        Controller::None,
        Controller::ProLine,
        Controller::LightGun,
        Controller::Paddles,
        Controller::Trackball,
        Controller::Joystick,
        Controller::Driving,
        Controller::Keypad,
        Controller::StMouse,
        Controller::AmigaMouse,
        Controller::AtariVox,
        Controller::Snes2Atari,
        Controller::Mega7800,
    ];
    CONTROLLERS.get(usize::from(code)).copied()
}

fn window_option(option: u8) -> Option<Window> {
    Some(match option {
        0 => Window::Unclaimed,
        1 => Window::Ram(Ram::new(16_384, RamDecode::Full)),
        2 => Window::Ram(Ram::new(8192, RamDecode::MirrorA8)),
        3 => Window::Ram(Ram::new(32_768, RamDecode::MasterSelected)),
        4 => Window::ExRom,
        5 => Window::ExFix,
        6 => Window::Ram(Ram::new(32_768, RamDecode::LatchSelected)),
        _ => return None,
    })
}

fn default_window(mapper: Mapper) -> Window {
    if mapper == Mapper::Souper {
        Window::Ram(Ram::new(32_768, RamDecode::SouperPaged))
    } else {
        Window::Unclaimed
    }
}

impl RawHardware {
    fn v4(self) -> Result<BoardConfig, super::HeaderError> {
        let unsupported = || super::HeaderError::Unsupported(Unsupported::Hardware(self));
        let mapper = match self.mapper {
            0 => Mapper::Linear,
            1 => Mapper::SuperGame,
            2 => Mapper::Activision,
            3 => Mapper::Absolute,
            4 => Mapper::Souper,
            _ => return Err(unsupported()),
        };
        let option = self.options & 0x7f;
        let bankset = self.options & 0x80 != 0;
        let window = match mapper {
            Mapper::Linear if option <= 3 => window_option(option),
            Mapper::SuperGame => window_option(option),
            _ if self.options == 0 => Some(default_window(mapper)),
            _ => None,
        }
        .ok_or_else(unsupported)?;
        let pokey = match self.audio & 7 {
            0 => Pokey::None,
            1 => Pokey::At0440,
            2 => Pokey::At0450,
            3 => Pokey::Dual0440And0450,
            4 => Pokey::At0800,
            5 => Pokey::At4000,
            _ => return Err(unsupported()),
        };
        if self.audio & 0x30 != 0 {
            return Err(unsupported());
        }
        Ok(BoardConfig {
            mapper,
            window,
            bankset,
            pokey,
            ym2151: self.audio & 8 != 0,
            irq: Irq {
                pokey_1: self.irq & 1 != 0,
                pokey_2: self.irq & 2 != 0,
                ym2151: self.irq & 4 != 0,
            },
            ..BoardConfig::default()
        })
    }

    fn legacy(self) -> Result<BoardConfig, Malformed> {
        let bit = |index: u32| self.mapper & (1_u16 << index) != 0;
        let mapper = match self.mapper & 0x1302 {
            0 => Mapper::Linear,
            2 => Mapper::SuperGame,
            0x100 => Mapper::Activision,
            0x200 => Mapper::Absolute,
            0x1000 => Mapper::Souper,
            _ => return Err(Malformed::MapperConflict),
        };
        let window = legacy_window(self.mapper, mapper)?;
        let pokey = match self.audio & 0x8441 {
            0 => Pokey::None,
            1 => Pokey::At4000,
            0x40 => Pokey::At0450,
            0x400 => Pokey::At0440,
            0x440 => Pokey::Dual0440And0450,
            0x8000 => Pokey::At0800,
            _ => return Err(Malformed::WindowConflict),
        };
        // IRQ bits are address-specific in the legacy format.
        let allowed_irq = (self.audio & 1)
            | (self.audio >> 5 & 2)
            | (self.audio >> 8 & 4)
            | (self.audio >> 8 & 8)
            | (self.audio >> 11 & 16);
        if self.irq & 0x1f & !allowed_irq != 0 {
            return Err(Malformed::IrqWithoutDevice);
        }
        Ok(BoardConfig {
            mapper,
            window,
            bankset: bit(13),
            pokey,
            ym2151: bit(11),
            irq: Irq {
                pokey_1: self.irq & 0x13 != 0,
                pokey_2: self.irq & 4 != 0,
                ym2151: self.irq & 8 != 0,
            },
            ..BoardConfig::default()
        })
    }
}

fn legacy_window(hardware: u16, mapper: Mapper) -> Result<Window, Malformed> {
    // The full RAM flag may redundantly accompany a more specific RAM decoder.
    let specific = hardware & 0x40b8;
    let option = match specific {
        0 if hardware & 4 != 0 => 1,
        0 if mapper == Mapper::SuperGame && hardware & 1 == 0 => 5,
        0 => return Ok(default_window(mapper)),
        0x80 => 2,
        0x4000 => 3,
        8 if hardware & 4 == 0 => 4,
        16 if hardware & 4 == 0 => 5,
        32 => 6,
        _ => return Err(Malformed::WindowConflict),
    };
    window_option(option).ok_or(Malformed::WindowConflict)
}
