// SPDX-License-Identifier: MPL-2.0
//! Channel F cartridge images: the raw dump and the `.chf` container.
//!
//! # Used in
//!
//! Cartridges of the Fairchild Channel F and its licensed versions. The
//! boards themselves live in `top-channelf`; this module only says which
//! board an image asks for and what its memories hold.
//!
//! # Raw image
//!
//! The bytes of the cartridge from address `0800` up, with nothing else.
//! It carries no board information. A raw image is taken as the standard
//! board, except at exactly 256 KiB, which only the homebrew
//! multi-cartridge has. The cartridges with extra RAM need the caller to
//! name the board.
//!
//! # `.chf` container
//!
//! All numbers are little-endian \[1].
//!
//! ```text
//! Header
//! 00  16  signature "CHANNEL F", padded with spaces
//! 10   4  header length, a multiple of 16; the first packet starts there
//! 14   2  format version, major in the high byte
//! 16   2  hardware type
//! 18   8  reserved
//! 20   1  length of the name
//! 21   n  name, UTF-8
//!
//! Packet
//! 00   4  signature "CHIP"
//! 04   4  packet length: header, data and padding to a multiple of 16
//! 08   2  chip type: 0 ROM, 1 RAM, 2 light, 3 non-volatile RAM
//! 0A   2  bank
//! 0C   2  first address
//! 0E   2  size in bytes
//! 10   n  data; absent for RAM
//!
//! Hardware type
//! 0  standard            3  ROM and RAM with a 3853
//! 1  RAM at ports 24/25  4  as 3, with a light
//! 2  RAM at ports 20/21  5  flash cartridge
//! ```
//!
//! # Choices and gaps
//!
//! - The two example dumps in the document disagree with its text: one
//!   declares a name shorter than the text it shows, the other holds an
//!   extra byte before the name. The text is followed. A name that is not
//!   valid UTF-8 or runs past the header is dropped, not an error.
//! - A light packet has data like a ROM in the table of chip types. The data
//!   is kept in [`Chip::data`] and not placed in the ROM image.
//! - Hardware type 5 and banks other than 0 are read but
//!   [`Container::image`] refuses them: the document gives no bank latch.
//! - Bytes between ROM packets read as `FF`.
//!
//! # References
//!
//! 1. The Channel F Cartridge Image Format, version 1.0, at commit
//!    `e04c7e70338515ca25e942e5114c02dc2616e858`.
//!    <https://github.com/ZX-80/Videocart-Image-Format>

use alloc::vec::Vec;

/// Address of the first cartridge byte.
pub const ROM_BASE: u16 = 0x0800;
/// The largest ROM that fits from `0800` to `FFFF`.
pub const MAX_ROM: usize = 0xf800;
/// Length of a raw multi-cartridge image.
pub const MULTI_LEN: usize = 0x4_0000;

const SIGNATURE: &[u8; 16] = b"CHANNEL F       ";
const PACKET_SIGNATURE: &[u8; 4] = b"CHIP";
/// The fixed part of the header, up to and including the name length.
const HEADER_FIXED: usize = 0x21;
const PACKET_HEADER: usize = 0x10;
/// Headers and packets start on multiples of this.
const ALIGNMENT: usize = 0x10;
const SUPPORTED_MAJOR: u8 = 1;
const ROM_FILL: u8 = 0xff;

/// The board an image asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Hardware {
    /// ROM only.
    Standard,
    /// ROM and a 1-bit RAM at ports `24` and `25`.
    RamAt24,
    /// ROM and a 1-bit RAM at ports `20` and `21`.
    RamAt20,
    /// A 3853 with ROM and RAM.
    RomRam,
    /// A 3853 with ROM, RAM and a light.
    RomRamLight,
    /// A flash cartridge: any memory and any port.
    Flash,
}

/// What one packet describes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ChipKind {
    Rom,
    Ram,
    Light,
    NonVolatileRam,
}

/// One chip packet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chip<'a> {
    pub kind: ChipKind,
    pub bank: u16,
    pub address: u16,
    pub size: u16,
    /// The packet's contents; empty for RAM.
    pub data: &'a [u8],
}

/// A parsed `.chf` file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Container<'a> {
    pub hardware: Hardware,
    pub name: Option<&'a str>,
    pub chips: Vec<Chip<'a>>,
}

/// A cartridge ready for a board.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Image {
    pub board: Board,
    /// The bytes from `0800` on.
    pub rom: Vec<u8>,
}

/// The board of an [`Image`], with the memory it carries.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Board {
    /// ROM only.
    Standard,
    /// ROM and a 1-bit RAM at ports `24` and `25`.
    RamAt24,
    /// ROM and a 1-bit RAM at ports `20` and `21`.
    RamAt20,
    /// A 3853 with ROM and RAM.
    RomRam {
        ram_base: u16,
        ram_len: u16,
        /// The board has the light.
        light: bool,
    },
    /// The homebrew multi-cartridge.
    Multi,
}

/// Why an image was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ImageError {
    /// The file has no cartridge bytes.
    Empty,
    /// The ROM does not fit between `0800` and `FFFF`.
    TooLong,
    /// The container ends inside its header or a packet.
    Truncated,
    /// The header length is not possible.
    HeaderLength,
    /// The major format version is not known.
    Version(u8),
    /// The hardware type is not in the document.
    HardwareType(u16),
    /// Bytes where a packet should start are not one.
    PacketSignature,
    /// A packet's length does not hold its contents.
    PacketLength,
    /// The chip type is not in the document.
    ChipType(u16),
    /// A chip starts below `0800` or ends beyond `FFFF`.
    Address,
    /// Two ROM packets cover the same address.
    Overlap,
    /// The packets do not match what the hardware type needs.
    MissingRam,
    /// The image is well formed but asks for a board that does not exist
    /// here.
    Unsupported,
}

impl core::fmt::Display for ImageError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => f.write_str("the image holds no cartridge ROM"),
            Self::TooLong => f.write_str("the ROM does not fit in the cartridge address space"),
            Self::Truncated => f.write_str("the container is truncated"),
            Self::HeaderLength => f.write_str("the container header length is invalid"),
            Self::Version(major) => write!(f, "unknown container version {major}"),
            Self::HardwareType(value) => write!(f, "unknown hardware type {value}"),
            Self::PacketSignature => f.write_str("a chip packet has no signature"),
            Self::PacketLength => f.write_str("a chip packet length is invalid"),
            Self::ChipType(value) => write!(f, "unknown chip type {value}"),
            Self::Address => f.write_str("a chip is outside the cartridge address space"),
            Self::Overlap => f.write_str("two ROM packets overlap"),
            Self::MissingRam => f.write_str("the board needs exactly one RAM packet"),
            Self::Unsupported => f.write_str("the cartridge board is not supported"),
        }
    }
}

impl core::error::Error for ImageError {}

fn array<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], ImageError> {
    bytes
        .get(offset..)
        .and_then(<[u8]>::first_chunk)
        .copied()
        .ok_or(ImageError::Truncated)
}

fn word(bytes: &[u8], offset: usize) -> Result<u16, ImageError> {
    array(bytes, offset).map(u16::from_le_bytes)
}

fn length(bytes: &[u8], offset: usize) -> Result<usize, ImageError> {
    let value = u32::from_le_bytes(array(bytes, offset)?);
    // A length that does not fit cannot be inside the file either.
    usize::try_from(value).map_err(|_| ImageError::Truncated)
}

/// The file starts with the container's signature.
#[must_use]
pub fn is_container(file: &[u8]) -> bool {
    file.starts_with(SIGNATURE)
}

/// Reads an image of either format and chooses its board.
///
/// # Errors
///
/// A malformed container, or a ROM no board can hold.
pub fn load(file: &[u8]) -> Result<Image, ImageError> {
    if is_container(file) {
        return Container::parse(file)?.image();
    }
    let board = match file.len() {
        0 => return Err(ImageError::Empty),
        MULTI_LEN => Board::Multi,
        1..=MAX_ROM => Board::Standard,
        _ => return Err(ImageError::TooLong),
    };
    Ok(Image {
        board,
        rom: file.to_vec(),
    })
}

impl<'a> Container<'a> {
    /// Reads the header and every packet.
    ///
    /// # Errors
    ///
    /// Any departure from the layout in the module header.
    pub fn parse(file: &'a [u8]) -> Result<Self, ImageError> {
        if !is_container(file) {
            return Err(ImageError::Truncated);
        }
        let header_len = length(file, 0x10)?;
        let [_, major] = array(file, 0x14)?;
        if major != SUPPORTED_MAJOR {
            return Err(ImageError::Version(major));
        }
        let hardware = match word(file, 0x16)? {
            0 => Hardware::Standard,
            1 => Hardware::RamAt24,
            2 => Hardware::RamAt20,
            3 => Hardware::RomRam,
            4 => Hardware::RomRamLight,
            5 => Hardware::Flash,
            other => return Err(ImageError::HardwareType(other)),
        };
        if header_len < HEADER_FIXED || header_len % ALIGNMENT != 0 {
            return Err(ImageError::HeaderLength);
        }
        let (header, mut rest) = file
            .split_at_checked(header_len)
            .ok_or(ImageError::Truncated)?;
        let (fixed, name) = header.split_at(HEADER_FIXED);
        let name = name
            .get(..usize::from(fixed[HEADER_FIXED - 1]))
            .and_then(|name| core::str::from_utf8(name).ok())
            .filter(|name| !name.is_empty());

        let mut chips = Vec::new();
        while !rest.is_empty() {
            let (chip, after) = parse_chip(rest)?;
            chips.push(chip);
            rest = after;
        }
        Ok(Self {
            hardware,
            name,
            chips,
        })
    }

    /// Lays the ROM packets out from `0800` and chooses the board.
    ///
    /// # Errors
    ///
    /// No ROM, overlapping or banked ROM, a RAM board without one RAM
    /// packet, or a board that is not supported.
    pub fn image(&self) -> Result<Image, ImageError> {
        if self.chips.iter().any(|chip| chip.bank != 0) {
            return Err(ImageError::Unsupported);
        }
        let board = match self.hardware {
            Hardware::Standard => Board::Standard,
            Hardware::RamAt24 => Board::RamAt24,
            Hardware::RamAt20 => Board::RamAt20,
            Hardware::RomRam => self.ram_board(false)?,
            Hardware::RomRamLight => self.ram_board(true)?,
            Hardware::Flash => return Err(ImageError::Unsupported),
        };
        Ok(Image {
            board,
            rom: self.rom()?,
        })
    }

    fn ram_board(&self, light: bool) -> Result<Board, ImageError> {
        let mut memories = self
            .chips
            .iter()
            .filter(|chip| matches!(chip.kind, ChipKind::Ram | ChipKind::NonVolatileRam));
        match (memories.next(), memories.next()) {
            // The boards have no battery, so contents to start from cannot
            // be honoured.
            (Some(chip), None) if chip.kind == ChipKind::Ram => Ok(Board::RomRam {
                ram_base: chip.address,
                ram_len: chip.size,
                light,
            }),
            (Some(_), None) => Err(ImageError::Unsupported),
            _ => Err(ImageError::MissingRam),
        }
    }

    fn rom(&self) -> Result<Vec<u8>, ImageError> {
        let mut parts: Vec<(usize, &[u8])> = self
            .chips
            .iter()
            .filter(|chip| chip.kind == ChipKind::Rom && !chip.data.is_empty())
            .map(|chip| (usize::from(chip.address - ROM_BASE), chip.data))
            .collect();
        parts.sort_unstable_by_key(|&(start, _)| start);
        let mut rom = Vec::new();
        for (start, data) in parts {
            if start < rom.len() {
                return Err(ImageError::Overlap);
            }
            rom.resize(start, ROM_FILL);
            rom.extend_from_slice(data);
        }
        if rom.is_empty() {
            return Err(ImageError::Empty);
        }
        Ok(rom)
    }
}

/// Splits the first packet off `bytes`.
fn parse_chip(bytes: &[u8]) -> Result<(Chip<'_>, &[u8]), ImageError> {
    if !bytes.starts_with(PACKET_SIGNATURE) {
        return Err(ImageError::PacketSignature);
    }
    let packet_len = length(bytes, 4)?;
    let kind = match word(bytes, 8)? {
        0 => ChipKind::Rom,
        1 => ChipKind::Ram,
        2 => ChipKind::Light,
        3 => ChipKind::NonVolatileRam,
        other => return Err(ImageError::ChipType(other)),
    };
    let bank = word(bytes, 0x0a)?;
    let address = word(bytes, 0x0c)?;
    let size = word(bytes, 0x0e)?;
    if address < ROM_BASE || usize::from(address) + usize::from(size) > 0x1_0000 {
        return Err(ImageError::Address);
    }
    let data_len = if kind == ChipKind::Ram {
        0
    } else {
        usize::from(size)
    };
    if packet_len < PACKET_HEADER + data_len || packet_len % ALIGNMENT != 0 {
        return Err(ImageError::PacketLength);
    }
    let (packet, rest) = bytes
        .split_at_checked(packet_len)
        .ok_or(ImageError::Truncated)?;
    let chip = Chip {
        kind,
        bank,
        address,
        size,
        data: &packet[PACKET_HEADER..PACKET_HEADER + data_len],
    };
    Ok((chip, rest))
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn header(hardware: u16, name: &str) -> Vec<u8> {
        let mut file = SIGNATURE.to_vec();
        let len = (HEADER_FIXED + name.len()).next_multiple_of(ALIGNMENT);
        file.extend(u32::try_from(len).unwrap().to_le_bytes());
        file.extend([0, 1]);
        file.extend(hardware.to_le_bytes());
        file.extend([0; 8]);
        file.push(u8::try_from(name.len()).unwrap());
        file.extend(name.as_bytes());
        file.resize(len, 0);
        file
    }

    fn packet(kind: u16, address: u16, size: u16, data: &[u8]) -> Vec<u8> {
        let mut packet = PACKET_SIGNATURE.to_vec();
        let len = (PACKET_HEADER + data.len()).next_multiple_of(ALIGNMENT);
        packet.extend(u32::try_from(len).unwrap().to_le_bytes());
        packet.extend(kind.to_le_bytes());
        packet.extend([0, 0]);
        packet.extend(address.to_le_bytes());
        packet.extend(size.to_le_bytes());
        packet.extend(data);
        packet.resize(len, 0);
        packet
    }

    /// A ROM and RAM cartridge with the ROM in two packets, out of order.
    fn sample() -> Vec<u8> {
        let mut file = header(3, "Sample");
        file.extend(packet(0, 0x0804, 2, &[5, 6]));
        file.extend(packet(1, 0x2800, 0x0800, &[]));
        file.extend(packet(0, 0x0800, 3, &[0x55, 2, 3]));
        file
    }

    #[test]
    fn a_raw_image_is_chosen_by_length() {
        assert_eq!(load(&[]), Err(ImageError::Empty));
        for (len, board) in [
            (1, Board::Standard),
            (MAX_ROM, Board::Standard),
            (MULTI_LEN, Board::Multi),
        ] {
            let file = vec![0x55; len];
            let image = load(&file).unwrap();
            assert_eq!((image.board, image.rom), (board, file));
        }
        for len in [MAX_ROM + 1, MULTI_LEN - 1, MULTI_LEN + 1] {
            assert_eq!(load(&vec![0; len]), Err(ImageError::TooLong));
        }
    }

    #[test]
    fn a_container_gives_name_board_and_rom() {
        let file = sample();
        let container = Container::parse(&file).unwrap();
        assert_eq!(container.name, Some("Sample"));
        assert_eq!(container.hardware, Hardware::RomRam);
        assert_eq!(container.chips.len(), 3);
        assert_eq!(
            load(&file),
            Ok(Image {
                board: Board::RomRam {
                    ram_base: 0x2800,
                    ram_len: 0x0800,
                    light: false,
                },
                rom: vec![0x55, 2, 3, 0xff, 5, 6],
            })
        );
    }

    #[test]
    fn each_hardware_type_chooses_its_board() {
        let ram = Board::RomRam {
            ram_base: 0x2800,
            ram_len: 0x0400,
            light: true,
        };
        for (value, expected) in [
            (0, Ok(Board::Standard)),
            (1, Ok(Board::RamAt24)),
            (2, Ok(Board::RamAt20)),
            (3, Err(ImageError::MissingRam)),
            (5, Err(ImageError::Unsupported)),
            (6, Err(ImageError::HardwareType(6))),
        ] {
            let mut file = header(value, "");
            file.extend(packet(0, 0x0800, 1, &[0x55]));
            assert_eq!(load(&file).map(|image| image.board), expected);
        }
        let mut file = header(4, "");
        file.extend(packet(0, 0x0800, 1, &[0x55]));
        file.extend(packet(1, 0x2800, 0x0400, &[]));
        file.extend(packet(2, 0x3800, 1, &[0]));
        assert_eq!(load(&file).map(|image| image.board), Ok(ram));
    }

    #[test]
    fn malformed_containers_are_refused() {
        let with = |offset: usize, bytes: &[u8]| {
            let mut file = sample();
            file[offset..offset + bytes.len()].copy_from_slice(bytes);
            load(&file)
        };
        // The first packet starts at 30.
        for (offset, bytes, error) in [
            (0x10, &[0x31_u8][..], ImageError::HeaderLength),
            (0x10, &[0x20], ImageError::HeaderLength),
            (0x10, &[0xf0, 0xff, 0xff, 0xff], ImageError::Truncated),
            (0x15, &[2], ImageError::Version(2)),
            (0x30, b"X", ImageError::PacketSignature),
            (0x34, &[0x10], ImageError::PacketLength),
            (0x34, &[0x21], ImageError::PacketLength),
            (0x34, &[0xf0, 0xff], ImageError::Truncated),
            (0x38, &[4], ImageError::ChipType(4)),
            (0x3a, &[1], ImageError::Unsupported),
            (0x3c, &[0xff, 0x07], ImageError::Address),
            (0x3c, &[0xff, 0xff], ImageError::Address),
            (0x3c, &[0x02, 0x08], ImageError::Overlap),
        ] {
            assert_eq!(with(offset, bytes), Err(error), "{offset:02X}");
        }
        assert_eq!(load(&header(0, "")), Err(ImageError::Empty));
    }

    #[test]
    fn every_truncation_is_an_error_or_a_shorter_cartridge() {
        let file = sample();
        for len in SIGNATURE.len()..file.len() {
            // Cuts between packets leave a well-formed file, but this board
            // then lacks its RAM or part of its ROM.
            let whole_packets = matches!(len, 0x30 | 0x50 | 0x60);
            let parsed = Container::parse(&file[..len]);
            assert_eq!(parsed.is_ok(), whole_packets, "{len:02X}");
        }
    }

    #[test]
    fn a_bad_name_does_not_stop_the_cartridge() {
        for (offset, byte) in [(0x20, 0xff), (0x21, 0xff)] {
            let mut file = sample();
            file[offset] = byte;
            assert_eq!(Container::parse(&file).unwrap().name, None);
        }
    }
}
