// SPDX-License-Identifier: MPL-2.0
//! Development sideload of an ABS, COFF or `JagServer` executable, or of a
//! cartridge image without its boot header (ADR-0035).
//!
//! File layouts, load rules and references are notes 11–14 and 17 of the
//! [cartridge specification](../../../top-cart/src/microwire.rs). The file is
//! untrusted: every range is checked here, before the machine exists.
//!
//! # Placement
//!
//! 1. **DRAM.** Text and data are copied into the 2 MiB DRAM at the ready
//!    boundary, and the BSS after them is cleared.
//! 2. **Cartridge window.** An image wholly inside `$802000..=$DFFEFF` is
//!    fitted as the cartridge from power-on, with `$FF` below it, and DRAM is
//!    not written. Its BSS is not cleared: the header gives a size but the
//!    program is in ROM, so its own startup has to prepare RAM, as on a real
//!    cartridge. The boot header area `$800000..=$801FFF` cannot be supplied.
//!    A cartridge image without its boot header needs no upload where the
//!    boot ROM accepts a blank header: [`Executable::cartridge`] is then
//!    started as any cartridge. The `$FF` stands for erased ROM, as in Atari's
//!    unencrypted test cartridges, and never for bytes of the dump. TopEmu's
//!    own boot ROM works that way, and `firmware/jag-open/README.md` has its
//!    rule for the bus width and the entry address (U-2833).
//!
//!    The Stubulators keep the upload, because it is how they run such a
//!    cartridge without anyone at the console. Both ROMs have a path that sets
//!    MEMCON1 to `$1865` and jumps to `$802000` without reading a header, but
//!    only when a controller button is held at power-on (`$E00030` in '93,
//!    `$E00064` in '94, both to `$E01BFA`). Otherwise the ROM ignores the
//!    fitted cartridge and waits in its monitor for the host to start the
//!    program. The image is fitted from power-on either way, and the ready PC
//!    stands for that host command. `inference`: from a disassembly of each
//!    dump.
//! 3. An image that straddles a region, or overlaps the boot header, is
//!    refused.
//!
//! # Ready PC
//!
//! The upload replaces the boot ROM's execution when the 68000 reaches this
//! PC with the reset overlay gone and MEMCON1 mapping DRAM at zero. In both
//! Stubulator ROMs it is the top of the monitor's host command loop, after
//! the screen, the vertical-blank handler and the monitor are set up. With no
//! host attached the ROM gets there once, near field 15, and then spins in
//! its host-port wait. `inference`: read from a disassembly of each dump and
//! confirmed by running it in this emulator, not on hardware.
//!
//! ```text
//! Boot ROM         SHA-1                                     Ready PC
//! Stubulator '93   8377ff6c6527721e2e7f8458314d782925ce4590  $E0131C
//! Stubulator '94   4f87982b6e16072e58a5653a3f763c8b4b3bffcc  $E01324
//! ```
//!
//! Any other development ROM has no known ready PC (U-2809), so the user
//! declares it. The PC is bound into the machine identity with the file.

use alloc::boxed::Box;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_state::file::Medium;

use super::{Cartridge, Console, Firmware, board::DRAM_LEN};

/// Largest accepted file, leaving room for symbols behind a full DRAM image.
pub const MAX_EXECUTABLE_LEN: usize = 0x80_0000;

const WINDOW: u64 = 0x80_0000;
/// Where the code of an image without its boot header starts and is entered.
const HEADERLESS_LOAD: u32 = 0x80_2000;
/// Butch owns the last 256 bytes of the window on a CD board.
const WINDOW_END: u64 = 0xdf_ff00;

/// Ready PC by the SHA-1 of the boot ROM. See the module header.
const READY: [([u8; 20], u32); 2] = [
    (
        [
            0x83, 0x77, 0xff, 0x6c, 0x65, 0x27, 0x72, 0x1e, 0x2e, 0x7f, 0x84, 0x58, 0x31, 0x4d,
            0x78, 0x29, 0x25, 0xce, 0x45, 0x90,
        ],
        0x00e0_131c,
    ),
    (
        [
            0x4f, 0x87, 0x98, 0x2b, 0x6e, 0x16, 0x07, 0x2e, 0x58, 0xa5, 0x65, 0x3a, 0x3f, 0x76,
            0x3c, 0x8b, 0x4b, 0x3b, 0xff, 0xcc,
        ],
        0x00e0_1324,
    ),
];

/// Container recognised from the file's contents, never from its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutableFormat {
    Abs,
    Coff,
    JagServer,
    /// A cartridge image that starts at `$802000`. It has no container, so
    /// the caller says so.
    Headerless,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideloadError {
    /// Larger than [`MAX_EXECUTABLE_LEN`].
    TooLarge,
    /// Not one of the three supported containers.
    Unrecognized,
    /// A header or payload field points past the end of the file.
    Truncated,
    /// A recognised container with a layout this loader does not accept.
    Layout,
    /// The image fits neither in DRAM, with its BSS, nor in the cartridge
    /// window behind the boot header.
    Range,
    /// The entry address is odd or outside the loaded bytes.
    Entry,
    /// The selected console ROM is not a development row.
    Firmware,
    /// The development-ready PC is odd or outside the 24-bit bus.
    ReadyPc,
}

impl core::fmt::Display for SideloadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "Jaguar executable is too large",
            Self::Unrecognized => "not a Jaguar ABS, COFF or JagServer executable",
            Self::Truncated => "Jaguar executable is truncated",
            Self::Layout => "Jaguar executable layout is not supported",
            Self::Range => {
                "Jaguar executable does not fit in DRAM or behind the cartridge boot header"
            }
            Self::Entry => "Jaguar executable has an invalid entry address",
            Self::Firmware => "Jaguar sideload needs a development boot ROM",
            Self::ReadyPc => "Jaguar sideload ready PC is invalid",
        })
    }
}

impl core::error::Error for SideloadError {}

/// A validated upload plan.
#[derive(Clone)]
pub struct Executable {
    format: ExecutableFormat,
    load: u32,
    /// Text followed by data.
    image: Box<[u8]>,
    bss: u32,
    entry: u32,
    file_hash: [u8; 32],
    file_len: u64,
}

fn word(bytes: &[u8], at: usize) -> Result<u16, SideloadError> {
    bytes
        .get(at..)
        .and_then(|tail| tail.first_chunk())
        .map(|word| u16::from_be_bytes(*word))
        .ok_or(SideloadError::Truncated)
}

fn long(bytes: &[u8], at: usize) -> Result<u32, SideloadError> {
    bytes
        .get(at..)
        .and_then(|tail| tail.first_chunk())
        .map(|long| u32::from_be_bytes(*long))
        .ok_or(SideloadError::Truncated)
}

impl Executable {
    /// Parse and bounds-check one executable.
    ///
    /// # Errors
    /// The file is unrecognised, malformed or does not fit in the console.
    pub fn parse(bytes: &[u8]) -> Result<Self, SideloadError> {
        if bytes.len() > MAX_EXECUTABLE_LEN {
            return Err(SideloadError::TooLarge);
        }
        let magic = word(bytes, 0).map_err(|_| SideloadError::Unrecognized)?;
        let (format, load, entry, start, len, bss) = match magic {
            0x601b => {
                let len = u64::from(long(bytes, 0x02)?) + u64::from(long(bytes, 0x06)?);
                let load = long(bytes, 0x16)?;
                (
                    ExecutableFormat::Abs,
                    load,
                    load,
                    0x24,
                    len,
                    long(bytes, 0x0a)?,
                )
            }
            0x0150 => {
                if long(bytes, 0x44)? != 0xa8 {
                    return Err(SideloadError::Layout);
                }
                let len = u64::from(long(bytes, 0x18)?) + u64::from(long(bytes, 0x1c)?);
                (
                    ExecutableFormat::Coff,
                    long(bytes, 0x28)?,
                    long(bytes, 0x24)?,
                    0xa8,
                    len,
                    long(bytes, 0x20)?,
                )
            }
            0x601a if bytes.get(0x1c..0x20) == Some(b"JAGR") => {
                let load = long(bytes, 0x22)?;
                match word(bytes, 0x20)? {
                    2 => {
                        let len = u64::from(long(bytes, 0x26)?);
                        (ExecutableFormat::JagServer, load, load, 0x2a, len, 0)
                    }
                    3 => {
                        let len = bytes
                            .len()
                            .checked_sub(0x2e)
                            .ok_or(SideloadError::Truncated)?;
                        (
                            ExecutableFormat::JagServer,
                            load,
                            long(bytes, 0x2a)?,
                            0x2e,
                            len as u64,
                            0,
                        )
                    }
                    _ => return Err(SideloadError::Layout),
                }
            }
            _ => return Err(SideloadError::Unrecognized),
        };
        if len == 0 {
            return Err(SideloadError::Layout);
        }
        let end = u64::from(load) + len;
        let dram = end + u64::from(bss) <= DRAM_LEN as u64;
        if !dram && (load < HEADERLESS_LOAD || end > WINDOW_END) {
            return Err(SideloadError::Range);
        }
        let image = usize::try_from(len)
            .ok()
            .and_then(|len| bytes.get(start..start + len))
            .ok_or(SideloadError::Truncated)?;
        if entry & 1 != 0 || entry < load || u64::from(entry) >= u64::from(load) + len {
            return Err(SideloadError::Entry);
        }
        Ok(Self {
            format,
            load,
            image: image.into(),
            bss,
            entry,
            file_hash: Sha256::digest(bytes).into(),
            file_len: bytes.len() as u64,
        })
    }

    /// Take a cartridge image without its boot header. The whole file is code
    /// linked for, and entered at, `$802000`.
    ///
    /// # Errors
    /// The file is empty or larger than the cartridge window.
    pub fn headerless(bytes: &[u8]) -> Result<Self, SideloadError> {
        if bytes.is_empty() {
            return Err(SideloadError::Truncated);
        }
        if u64::from(HEADERLESS_LOAD) + bytes.len() as u64 > WINDOW_END {
            return Err(SideloadError::Range);
        }
        Ok(Self {
            format: ExecutableFormat::Headerless,
            load: HEADERLESS_LOAD,
            image: bytes.into(),
            bss: 0,
            entry: HEADERLESS_LOAD,
            file_hash: Sha256::digest(bytes).into(),
            file_len: bytes.len() as u64,
        })
    }

    /// The cartridge this image is fitted as, or `None` for one in DRAM.
    #[must_use]
    pub fn cartridge(&self) -> Option<Cartridge> {
        let offset = u64::from(self.load).checked_sub(WINDOW)?;
        Some(Cartridge::fitted(
            usize::try_from(offset).ok()?,
            &self.image,
        ))
    }

    #[must_use]
    pub const fn format(&self) -> ExecutableFormat {
        self.format
    }

    #[must_use]
    pub const fn load_address(&self) -> u32 {
        self.load
    }

    /// Text followed by data.
    #[must_use]
    pub fn image(&self) -> &[u8] {
        &self.image
    }

    #[must_use]
    pub const fn bss_len(&self) -> u32 {
        self.bss
    }

    #[must_use]
    pub const fn entry(&self) -> u32 {
        self.entry
    }

    /// SHA-256 of the whole file.
    #[must_use]
    pub const fn file_hash(&self) -> [u8; 32] {
        self.file_hash
    }
}

/// An explicitly requested upload for one development boot ROM.
#[derive(Clone)]
pub struct Sideload {
    pub(super) executable: Executable,
    pub(super) ready_pc: u32,
}

/// Retail ROMs boot media through their own paths and never take an upload.
pub(super) const fn development(console: Console) -> bool {
    matches!(
        console,
        Console::Stubulator93 | Console::Stubulator94 | Console::Open
    )
}

fn ready_pc(console: &[u8]) -> Option<u32> {
    let hash: [u8; 20] = Sha1::digest(console).into();
    READY
        .iter()
        .find_map(|(known, pc)| (*known == hash).then_some(*pc))
}

impl Sideload {
    /// # Errors
    /// The console ROM is a retail row or `ready_pc` cannot be a 68000
    /// instruction address.
    pub fn new(
        firmware: &Firmware,
        executable: Executable,
        ready_pc: u32,
    ) -> Result<Self, SideloadError> {
        if !development(firmware.console_class) {
            return Err(SideloadError::Firmware);
        }
        if ready_pc & 1 != 0 || ready_pc > 0x00ff_fffe {
            return Err(SideloadError::ReadyPc);
        }
        Ok(Self {
            executable,
            ready_pc,
        })
    }

    #[must_use]
    pub const fn executable(&self) -> &Executable {
        &self.executable
    }

    /// Upload at the ready PC known for this exact boot ROM.
    ///
    /// # Errors
    /// The console ROM is a retail row, or no ready PC is known for it.
    pub fn qualified(firmware: &Firmware, executable: Executable) -> Result<Self, SideloadError> {
        if !development(firmware.console_class) {
            return Err(SideloadError::Firmware);
        }
        let ready_pc = ready_pc(&firmware.console.bytes).ok_or(SideloadError::ReadyPc)?;
        Self::new(firmware, executable, ready_pc)
    }

    /// Identity of the launch: trigger, boundary and file.
    pub(super) fn medium(&self) -> Medium {
        let mut hash = Sha256::new();
        hash.update(b"jag-sideload/1");
        hash.update(self.ready_pc.to_be_bytes());
        hash.update(self.executable.file_hash);
        Medium {
            hash: hash.finalize().into(),
            len: self.executable.file_len,
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn abs(load: u32, code: &[u8], bss: u32) -> Vec<u8> {
        let mut bytes = vec![0; 0x24];
        bytes[..2].copy_from_slice(&[0x60, 0x1b]);
        put(&mut bytes, 0x02, u32::try_from(code.len()).unwrap());
        put(&mut bytes, 0x0a, bss);
        put(&mut bytes, 0x16, load);
        bytes.extend_from_slice(code);
        bytes
    }

    fn coff(load: u32, entry: u32, code: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 0xa8];
        bytes[..2].copy_from_slice(&[0x01, 0x50]);
        put(&mut bytes, 0x18, u32::try_from(code.len()).unwrap());
        put(&mut bytes, 0x24, entry);
        put(&mut bytes, 0x28, load);
        put(&mut bytes, 0x44, 0xa8);
        bytes.extend_from_slice(code);
        bytes
    }

    fn server(kind: u8, load: u32, code: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 0x2a];
        bytes[..2].copy_from_slice(&[0x60, 0x1a]);
        bytes[0x1c..0x20].copy_from_slice(b"JAGR");
        bytes[0x21] = kind;
        put(&mut bytes, 0x22, load);
        put(&mut bytes, 0x26, u32::try_from(code.len()).unwrap());
        if kind == 3 {
            bytes.extend_from_slice(&(load + 2).to_be_bytes());
        }
        bytes.extend_from_slice(code);
        bytes
    }

    fn error(bytes: &[u8]) -> Option<SideloadError> {
        Executable::parse(bytes).err()
    }

    #[test]
    fn synthetic_containers_resolve_their_load_map() {
        let code = [0x60, 0xfe, 0x60, 0xfe];
        let parsed = Executable::parse(&abs(0x4000, &code, 8)).unwrap();
        assert_eq!(parsed.format(), ExecutableFormat::Abs);
        assert_eq!(
            (parsed.load_address(), parsed.entry(), parsed.bss_len()),
            (0x4000, 0x4000, 8)
        );
        assert_eq!(parsed.image(), code);

        let parsed = Executable::parse(&coff(0x4000, 0x4002, &code)).unwrap();
        assert_eq!(parsed.format(), ExecutableFormat::Coff);
        assert_eq!((parsed.load_address(), parsed.entry()), (0x4000, 0x4002));

        for (kind, entry) in [(2, 0x5000), (3, 0x5002)] {
            let parsed = Executable::parse(&server(kind, 0x5000, &code)).unwrap();
            assert_eq!(parsed.format(), ExecutableFormat::JagServer);
            assert_eq!((parsed.entry(), parsed.image()), (entry, &code[..]));
        }
    }

    #[test]
    fn images_behind_the_boot_header_are_fitted_as_the_cartridge() {
        let code = [0x60, 0xfe, 0x60, 0xfe];
        let check = |parsed: Executable, offset: usize| {
            let cartridge = parsed.cartridge().unwrap();
            assert_eq!(cartridge.bytes().len(), offset + code.len());
            assert!(cartridge.bytes()[..offset].iter().all(|&byte| byte == 0xff));
            assert_eq!(&cartridge.bytes()[offset..], &code);
            assert_eq!(cartridge.profile().rom_bytes, offset + code.len());
            assert_eq!(
                cartridge.profile().eeprom,
                Some(top_cart::microwire::Part::C46)
            );
        };
        check(Executable::headerless(&code).unwrap(), 0x2000);
        // The BSS of a program in ROM is its own business, whatever its size.
        check(
            Executable::parse(&abs(0x80_2000, &code, u32::MAX)).unwrap(),
            0x2000,
        );
        check(
            Executable::parse(&coff(0x80_4000, 0x80_4002, &code)).unwrap(),
            0x4000,
        );
        let dram = Executable::parse(&abs(0x4000, &code, 0)).unwrap();
        assert!(dram.cartridge().is_none());

        for load in [0x1f_fffe, 0x7f_fffe, 0x80_0000, 0x80_1ffe, 0xdf_fefe] {
            assert_eq!(error(&abs(load, &code, 0)), Some(SideloadError::Range));
        }
        assert!(Executable::parse(&abs(0xdf_fefc, &code, 0)).is_ok());
        assert_eq!(
            Executable::headerless(&[]).err(),
            Some(SideloadError::Truncated)
        );
        assert_eq!(
            Executable::headerless(&vec![0; 0x5f_df01]).err(),
            Some(SideloadError::Range)
        );
    }

    #[test]
    fn only_listed_boot_roms_have_a_ready_pc() {
        assert_eq!(ready_pc(&vec![0; 0x2_0000]), None);
        for (_, pc) in READY {
            assert!(pc & 1 == 0 && (0xe0_0000..0xe2_0000).contains(&pc));
        }
        let code = [0x60, 0xfe];
        let firmware = Firmware::synthetic(&code);
        let executable = Executable::parse(&abs(0x4000, &code, 0)).unwrap();
        assert_eq!(
            Sideload::qualified(&firmware, executable).err(),
            Some(SideloadError::ReadyPc)
        );
    }

    #[test]
    fn malformed_containers_are_refused() {
        let code = [0x60, 0xfe];
        assert_eq!(error(&[]), Some(SideloadError::Unrecognized));
        assert_eq!(error(&[0; 64]), Some(SideloadError::Unrecognized));
        assert_eq!(error(&[0x60, 0x1b, 0, 0]), Some(SideloadError::Truncated));
        let mut short = abs(0x4000, &code, 0);
        short.pop();
        assert_eq!(error(&short), Some(SideloadError::Truncated));
        assert_eq!(error(&abs(0x4000, &[], 0)), Some(SideloadError::Layout));
        assert_eq!(error(&abs(0x1f_ffff, &code, 0)), Some(SideloadError::Range));
        assert_eq!(error(&abs(u32::MAX, &code, 0)), Some(SideloadError::Range));
        assert_eq!(
            error(&abs(0x4000, &code, u32::MAX)),
            Some(SideloadError::Range)
        );
        assert_eq!(error(&abs(0x4001, &code, 0)), Some(SideloadError::Entry));
        assert_eq!(
            error(&coff(0x4000, 0x4002, &code)),
            Some(SideloadError::Entry)
        );
        let mut moved = coff(0x4000, 0x4000, &code);
        put(&mut moved, 0x44, 0xac);
        assert_eq!(error(&moved), Some(SideloadError::Layout));
        assert_eq!(
            error(&server(4, 0x5000, &code)),
            Some(SideloadError::Layout)
        );
        let mut huge = server(2, 0x5000, &code);
        put(&mut huge, 0x26, u32::MAX);
        assert_eq!(error(&huge), Some(SideloadError::Range));
        assert_eq!(
            error(&vec![0; MAX_EXECUTABLE_LEN + 1]),
            Some(SideloadError::TooLarge)
        );
    }
}
