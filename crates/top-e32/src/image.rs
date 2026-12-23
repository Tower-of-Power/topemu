// SPDX-License-Identifier: MPL-2.0
//! The fixed header of an E32 image (crate header, "File map").
//!
//! Field positions are recalled, not read from a document (crate header, quirk 2; U-5320).

use core::ops::Range;

use crate::{ImageError, Section, position, u32_at};

/// Size of the header in bytes (crate header, quirk 1).
pub const HEADER_SIZE: usize = 0x7C;

/// The signature word: the bytes `E`, `P`, `O`, `C` in file order.
pub const SIGNATURE: u32 = u32::from_le_bytes(*b"EPOC");

/// First UID of an executable (recalled).
pub const UID1_EXECUTABLE: u32 = 0x1000_007A;
/// First UID of a DLL (recalled). A graphical application of this OS generation is a DLL.
pub const UID1_DLL: u32 = 0x1000_0079;
/// Second UID of an application DLL (recalled).
pub const UID2_APPLICATION: u32 = 0x1000_39CE;

/// File offsets of the header fields (crate header, "File map").
pub mod offset {
    pub const UID1: usize = 0x00;
    pub const UID2: usize = 0x04;
    pub const UID3: usize = 0x08;
    pub const UID_CHECKSUM: usize = 0x0C;
    pub const SIGNATURE: usize = 0x10;
    pub const CPU: usize = 0x14;
    pub const CODE_CHECKSUM: usize = 0x18;
    pub const DATA_CHECKSUM: usize = 0x1C;
    pub const TOOL_VERSION: usize = 0x20;
    pub const TIME_LOW: usize = 0x24;
    pub const TIME_HIGH: usize = 0x28;
    pub const FLAGS: usize = 0x2C;
    pub const CODE_SIZE: usize = 0x30;
    pub const DATA_SIZE: usize = 0x34;
    pub const HEAP_MIN: usize = 0x38;
    pub const HEAP_MAX: usize = 0x3C;
    pub const STACK_SIZE: usize = 0x40;
    pub const BSS_SIZE: usize = 0x44;
    pub const ENTRY_POINT: usize = 0x48;
    pub const CODE_BASE: usize = 0x4C;
    pub const DATA_BASE: usize = 0x50;
    pub const DLL_REF_COUNT: usize = 0x54;
    pub const EXPORT_DIR_OFFSET: usize = 0x58;
    pub const EXPORT_DIR_COUNT: usize = 0x5C;
    pub const TEXT_SIZE: usize = 0x60;
    pub const CODE_OFFSET: usize = 0x64;
    pub const DATA_OFFSET: usize = 0x68;
    pub const IMPORT_OFFSET: usize = 0x6C;
    pub const CODE_RELOC_OFFSET: usize = 0x70;
    pub const DATA_RELOC_OFFSET: usize = 0x74;
    pub const PRIORITY: usize = 0x78;
}

/// The processor an image was built for (crate header, quirk 1; the third value is recalled).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cpu {
    X86,
    Arm,
    MCore,
}

impl Cpu {
    /// Decode the CPU word; `None` for a value this note does not know.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0x1000 => Some(Self::X86),
            0x2000 => Some(Self::Arm),
            0x4000 => Some(Self::MCore),
            _ => None,
        }
    }
}

/// The flags word. Bit meanings are recalled (crate header, quirk 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Flags(pub u32);

impl Flags {
    /// Bit 0: the image is a DLL.
    pub const DLL: u32 = 1 << 0;
    /// Bit 1: the loader does not call the entry point of this image.
    pub const NO_ENTRY_CALLS: u32 = 1 << 1;
    /// Bit 2: an executable linked to run at a fixed address.
    pub const FIXED_ADDRESS: u32 = 1 << 2;

    #[must_use]
    pub const fn is_dll(self) -> bool {
        self.0 & Self::DLL != 0
    }

    #[must_use]
    pub const fn no_entry_calls(self) -> bool {
        self.0 & Self::NO_ENTRY_CALLS != 0
    }

    #[must_use]
    pub const fn fixed_address(self) -> bool {
        self.0 & Self::FIXED_ADDRESS != 0
    }

    /// The bits this note gives no meaning to. A non-zero value on a real image is evidence
    /// for U-5320.
    #[must_use]
    pub const fn unassigned(self) -> u32 {
        self.0 & !(Self::DLL | Self::NO_ENTRY_CALLS | Self::FIXED_ADDRESS)
    }
}

/// Version of the tool that wrote the image: one byte major, one byte minor, sixteen bits
/// build, in that file order (recalled).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToolVersion {
    pub major: u8,
    pub minor: u8,
    pub build: u16,
}

impl ToolVersion {
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        let bytes = raw.to_le_bytes();
        Self {
            major: bytes[0],
            minor: bytes[1],
            build: u16::from_le_bytes([bytes[2], bytes[3]]),
        }
    }
}

/// The header, field by field, as raw words. Sizes that the format treats as signed are kept
/// unsigned here: a negative value is then simply out of bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Header {
    pub uid: [u32; 3],
    pub uid_checksum: u32,
    /// The raw CPU word; see [`Cpu::from_raw`].
    pub cpu: u32,
    pub code_checksum: u32,
    pub data_checksum: u32,
    pub tool_version: ToolVersion,
    /// Build time. The unit and epoch are those of the OS clock and are not interpreted here.
    pub time: u64,
    pub flags: Flags,
    /// Text, import address table and export directory together.
    pub code_size: u32,
    pub data_size: u32,
    pub heap_min: u32,
    pub heap_max: u32,
    pub stack_size: u32,
    pub bss_size: u32,
    /// Offset of the entry point inside the code section.
    pub entry_point: u32,
    /// Address the code was linked at.
    pub code_base: u32,
    /// Address the data was linked at.
    pub data_base: u32,
    /// Number of DLLs named in the import section.
    pub dll_ref_count: u32,
    pub export_dir_offset: u32,
    pub export_dir_count: u32,
    /// Size of the text alone; the import address table starts at this offset in the code.
    pub text_size: u32,
    pub code_offset: u32,
    pub data_offset: u32,
    pub import_offset: u32,
    pub code_reloc_offset: u32,
    pub data_reloc_offset: u32,
    pub priority: u32,
}

impl Header {
    /// Read the header from the start of a file.
    ///
    /// # Errors
    ///
    /// [`ImageError::Truncated`] when the file is shorter than the header, and
    /// [`ImageError::BadSignature`] when the signature word is wrong. Field values are not
    /// judged (crate header, quirk 2).
    pub fn parse(bytes: &[u8]) -> Result<Self, ImageError> {
        let word = |at: usize| u32_at(bytes, at).ok_or(ImageError::Truncated(Section::Header));
        let signature = word(offset::SIGNATURE)?;
        if signature != SIGNATURE {
            return Err(ImageError::BadSignature(signature));
        }
        let time_low = u64::from(word(offset::TIME_LOW)?);
        let time_high = u64::from(word(offset::TIME_HIGH)?);
        Ok(Self {
            uid: [
                word(offset::UID1)?,
                word(offset::UID2)?,
                word(offset::UID3)?,
            ],
            uid_checksum: word(offset::UID_CHECKSUM)?,
            cpu: word(offset::CPU)?,
            code_checksum: word(offset::CODE_CHECKSUM)?,
            data_checksum: word(offset::DATA_CHECKSUM)?,
            tool_version: ToolVersion::from_raw(word(offset::TOOL_VERSION)?),
            time: (time_high << 32) | time_low,
            flags: Flags(word(offset::FLAGS)?),
            code_size: word(offset::CODE_SIZE)?,
            data_size: word(offset::DATA_SIZE)?,
            heap_min: word(offset::HEAP_MIN)?,
            heap_max: word(offset::HEAP_MAX)?,
            stack_size: word(offset::STACK_SIZE)?,
            bss_size: word(offset::BSS_SIZE)?,
            entry_point: word(offset::ENTRY_POINT)?,
            code_base: word(offset::CODE_BASE)?,
            data_base: word(offset::DATA_BASE)?,
            dll_ref_count: word(offset::DLL_REF_COUNT)?,
            export_dir_offset: word(offset::EXPORT_DIR_OFFSET)?,
            export_dir_count: word(offset::EXPORT_DIR_COUNT)?,
            text_size: word(offset::TEXT_SIZE)?,
            code_offset: word(offset::CODE_OFFSET)?,
            data_offset: word(offset::DATA_OFFSET)?,
            import_offset: word(offset::IMPORT_OFFSET)?,
            code_reloc_offset: word(offset::CODE_RELOC_OFFSET)?,
            data_reloc_offset: word(offset::DATA_RELOC_OFFSET)?,
            priority: word(offset::PRIORITY)?,
        })
    }

    /// The bytes of the code section inside a file of `file_len` bytes.
    ///
    /// # Errors
    ///
    /// [`ImageError::OutOfBounds`] when the header places the section outside the file.
    pub fn code_range(&self, file_len: usize) -> Result<Range<usize>, ImageError> {
        span(self.code_offset, self.code_size, file_len, Section::Code)
    }

    /// The bytes of the initialised data inside a file of `file_len` bytes; empty when the
    /// image has none.
    ///
    /// # Errors
    ///
    /// [`ImageError::OutOfBounds`] when the header places the section outside the file.
    pub fn data_range(&self, file_len: usize) -> Result<Range<usize>, ImageError> {
        if self.data_size == 0 {
            return Ok(0..0);
        }
        span(self.data_offset, self.data_size, file_len, Section::Data)
    }

    /// File position of the first slot of the import address table: the code offset plus the
    /// text size (recalled).
    ///
    /// # Errors
    ///
    /// [`ImageError::OutOfBounds`] when the sum does not fit a file position.
    pub fn import_address_table(&self) -> Result<usize, ImageError> {
        let code = position(self.code_offset, Section::Code)?;
        let text = position(self.text_size, Section::Code)?;
        code.checked_add(text)
            .ok_or(ImageError::OutOfBounds(Section::Code))
    }
}

fn span(
    offset: u32,
    size: u32,
    file_len: usize,
    section: Section,
) -> Result<Range<usize>, ImageError> {
    let start = position(offset, section)?;
    let size = position(size, section)?;
    let end = start
        .checked_add(size)
        .ok_or(ImageError::OutOfBounds(section))?;
    if end > file_len {
        return Err(ImageError::OutOfBounds(section));
    }
    Ok(start..end)
}
