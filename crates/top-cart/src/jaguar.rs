// SPDX-License-Identifier: MPL-2.0
//! Atari Jaguar media identification, from an image prefix and its file name.
//!
//! # Used in
//!
//! Library scans, archive scans and Open game. The container layouts and the
//! load rules are notes 9 to 17 of the [cartridge
//! specification](crate::microwire). This module states only what makes
//! a file recognisable. The loader checks every range again.
//!
//! # Overview
//!
//! A Jaguar image has no signature that every file shares, and its extensions
//! do not say what is inside: `.abs` files often hold COFF, and `.cof` files
//! can hold a cartridge image. The extension only decides which files are
//! looked at. The contents decide the kind.
//!
//! ```text
//! #  Test, first match wins                                 Kind
//! 1  extension .j64                                         cartridge
//! 2  word 0 = $601B, sizes and load address fit (ABS)       executable
//! 3  word 0 = $0150, $44 = $A8, sizes and load address fit  executable
//! 4  word 0 = $601A, "JAGR" at $1C, type 2 or 3             executable
//! 5  $04040404 at $400 and an entry address at $404         cartridge
//! 6  extension .jag, and the marker or a whole number of MiB  cartridge
//! 7  no boot header (notes 2 and 3)                         headerless cartridge
//! 8  anything else                                          not recognised
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Boot header.** The first 8 KiB of the cartridge window hold the
//!    encrypted boot block and, at `$400`, the ROM configuration word and the
//!    entry address. The marker of row 5 is that configuration word. A 512-byte
//!    copier header moves both by `$200`. `single-source (Virtual Jaguar)` \[1\].
//! 2. **Headerless images.** `.rom` files normally leave the boot header out.
//!    The file then starts with the code linked for `$802000`, so its size is
//!    8 KiB short of a whole number of 512 KiB steps. `single-source (Virtual
//!    Jaguar)` for the class \[1\], and a survey of 172 `.rom` images: none has
//!    the marker and all but one have such a size.
//! 3. **Evidence in a headerless image.** The size alone could name another
//!    system's file. Either the size of note 2 and an address inside the image's
//!    own window or in Tom and Jerry (`$F00000–$F1FFFF`) in the first 64 bytes,
//!    or a first instruction `JMP` or `JSR` into that window whatever the size.
//!    The survey found this in 170 of 172 images. The other two start with
//!    relative branches or a DRAM copy loop; the player can still name their
//!    system. This is a file heuristic, not hardware behaviour.
//! 4. **Shared extension.** Other systems use `.rom`. A recognised header of
//!    another system wins over rows 2 to 7. The caller checks that.
//!
//! # Known unknowns
//!
//! - `U-2879`: container variants that the references read differently.
//!
//! # References
//!
//! \[1\] [Virtual Jaguar libretro v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e),
//! `src/core/file.c:25-86`, `:355-540`, `:568-860`, as recorded by the
//! cartridge specification.

const MIB: u64 = 0x10_0000;
const MARKER: [u8; 4] = [4; 4];
const COPIER: usize = 0x200;
/// Bytes of the boot header a headerless image leaves out.
pub const BOOT_HEADER_LEN: usize = 0x2000;
/// Cartridge window, without the Butch registers at its end.
const WINDOW: core::ops::Range<u64> = 0x80_0000..0xdf_ff00;
const DRAM_LEN: u64 = 0x20_0000;
/// Where the code of a headerless image starts.
const CODE: u64 = WINDOW.start + BOOT_HEADER_LEN as u64;

/// What an image holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Media {
    /// A cartridge image that starts at `$800000`.
    Cartridge,
    /// A cartridge image without its boot header, which starts at `$802000`.
    Headerless,
    /// An ABS, COFF or `JagServer` program.
    Executable,
}

fn known(extension: &str) -> bool {
    owned_extension(extension) || extension.eq_ignore_ascii_case("rom")
}

/// Whether only the Jaguar uses this extension.
#[must_use]
pub fn owned_extension(extension: &str) -> bool {
    ["j64", "jag", "abs", "cof"]
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

fn word(head: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*head.get(at..)?.first_chunk()?))
}

fn long(head: &[u8], at: usize) -> Option<u64> {
    Some(u32::from_be_bytes(*head.get(at..)?.first_chunk()?).into())
}

/// Whether `len` bytes at `load` lie in DRAM or in the cartridge window.
fn placed(load: u64, len: u64) -> bool {
    load % 2 == 0
        && len != 0
        && (load + len <= DRAM_LEN || (load >= WINDOW.start && load + len <= WINDOW.end))
}

fn executable(head: &[u8], len: u64) -> Option<bool> {
    let fits = |start: u64, size: u64, load: u64| start + size <= len && placed(load, size);
    Some(match word(head, 0)? {
        0x601b => {
            let size = long(head, 0x02)? + long(head, 0x06)?;
            fits(0x24, size, long(head, 0x16)?)
        }
        0x0150 => {
            let size = long(head, 0x18)? + long(head, 0x1c)?;
            let load = long(head, 0x28)?;
            long(head, 0x44)? == 0xa8
                && fits(0xa8, size, load)
                && (load..load + size).contains(&long(head, 0x24)?)
        }
        0x601a if head.get(0x1c..0x20) == Some(b"JAGR") => matches!(word(head, 0x20)?, 2 | 3),
        _ => false,
    })
}

/// A marker at `at` followed by an entry address in the window.
fn boot_header(head: &[u8], at: usize) -> bool {
    head.get(at..at + 4) == Some(&MARKER)
        && long(head, at + 4).is_some_and(|entry| entry % 2 == 0 && WINDOW.contains(&entry))
}

/// Whether the size is that of a whole image without its boot header.
#[must_use]
pub const fn headerless_len(len: u64) -> bool {
    len != 0 && len <= WINDOW.end - CODE && (len + BOOT_HEADER_LEN as u64) % (MIB / 2) == 0
}

fn headerless(head: &[u8], len: u64) -> bool {
    if len == 0 || len > WINDOW.end - CODE {
        return false;
    }
    let own = |address: u64| (CODE..CODE + len).contains(&address);
    let enters = matches!(word(head, 0), Some(0x4ef9 | 0x4eb9))
        && long(head, 2).is_some_and(|target| target % 2 == 0 && own(target));
    enters
        || headerless_len(len)
            && (0..0x40).step_by(2).any(|at| {
                long(head, at)
                    .is_some_and(|value| own(value) || (0xf0_0000..0xf2_0000).contains(&value))
            })
}

/// Recognise an image from its first bytes, its length and its extension.
/// `None` means that nothing in it says Jaguar.
#[must_use]
pub fn classify(extension: Option<&str>, head: &[u8], len: u64) -> Option<Media> {
    let extension = extension.filter(|extension| known(extension))?;
    if extension.eq_ignore_ascii_case("j64") {
        return (len != 0).then_some(Media::Cartridge);
    }
    contents(head, len, extension.eq_ignore_ascii_case("jag"))
}

/// Rows 2 to 7 of the module table; `jag` allows row 6.
fn contents(head: &[u8], len: u64, jag: bool) -> Option<Media> {
    if executable(head, len) == Some(true) {
        return Some(Media::Executable);
    }
    let copied = len % MIB != 0 && boot_header(head, 0x400 + COPIER);
    let jag = jag && (len != 0 && len % MIB == 0 || head.get(0x400..0x404) == Some(&MARKER));
    if boot_header(head, 0x400) || copied || jag {
        return Some(Media::Cartridge);
    }
    headerless(head, len).then_some(Media::Headerless)
}

/// The kind of an image the player or a catalogue says is for the Jaguar. Its
/// contents decide under any name, except that `.j64` is always a cartridge.
/// Without evidence it is a cartridge, headerless when a `.rom` has that size.
/// A `.abs` or `.cof` stays an executable, so that its loader says what is wrong.
#[must_use]
pub fn classify_declared(extension: Option<&str>, head: &[u8], len: u64) -> Media {
    let named = |known: &str| extension.is_some_and(|ext| ext.eq_ignore_ascii_case(known));
    let evidence = match extension.filter(|extension| known(extension)) {
        Some(extension) => classify(Some(extension), head, len),
        None => contents(head, len, false),
    };
    evidence.unwrap_or_else(|| {
        if named("rom") && headerless_len(len) {
            Media::Headerless
        } else if named("abs") || named("cof") {
            Media::Executable
        } else {
            Media::Cartridge
        }
    })
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn abs(load: u32) -> Vec<u8> {
        let mut bytes = vec![0; 0x24 + 0x40];
        bytes[..2].copy_from_slice(&[0x60, 0x1b]);
        put(&mut bytes, 0x02, 0x40);
        put(&mut bytes, 0x16, load);
        bytes
    }

    fn coff(load: u32) -> Vec<u8> {
        let mut bytes = vec![0; 0xa8 + 0x40];
        bytes[..2].copy_from_slice(&[0x01, 0x50]);
        put(&mut bytes, 0x18, 0x40);
        put(&mut bytes, 0x24, load);
        put(&mut bytes, 0x28, load);
        put(&mut bytes, 0x44, 0xa8);
        bytes
    }

    fn server() -> Vec<u8> {
        let mut bytes = vec![0; 0x80];
        bytes[..2].copy_from_slice(&[0x60, 0x1a]);
        bytes[0x1c..0x20].copy_from_slice(b"JAGR");
        bytes[0x21] = 3;
        bytes
    }

    fn cartridge() -> Vec<u8> {
        let mut bytes = vec![0; 0x4000];
        bytes[0x400..0x404].copy_from_slice(&MARKER);
        put(&mut bytes, 0x404, 0x80_2000);
        bytes
    }

    fn kind(extension: &str, bytes: &[u8]) -> Option<Media> {
        classify(Some(extension), bytes, bytes.len() as u64)
    }

    #[test]
    fn contents_decide_the_kind_under_any_jaguar_extension() {
        for extension in ["rom", "ROM", "cof", "abs", "jag"] {
            for bytes in [abs(0x4000), abs(0x80_2000), coff(0x4000), server()] {
                assert_eq!(kind(extension, &bytes), Some(Media::Executable));
            }
            assert_eq!(kind(extension, &cartridge()), Some(Media::Cartridge));
        }
        assert_eq!(kind("j64", &[0; 16]), Some(Media::Cartridge));
        assert_eq!(kind("bin", &abs(0x4000)), None);
        assert_eq!(classify(None, &cartridge(), 0x4000), None);
        let mut copied = vec![0; COPIER];
        copied.extend(cartridge());
        assert_eq!(kind("rom", &copied), Some(Media::Cartridge));
    }

    #[test]
    fn a_jag_file_of_whole_mebibytes_stays_a_cartridge() {
        assert_eq!(
            classify(Some("jag"), &[0; 0x800], MIB),
            Some(Media::Cartridge)
        );
        assert_eq!(classify(Some("rom"), &[0; 0x800], MIB), None);
        for extension in ["jag", "j64"] {
            assert_eq!(kind(extension, &[]), None);
        }
    }

    #[test]
    fn a_named_system_reads_the_contents_under_any_extension() {
        for extension in [None, Some("bin"), Some("rom")] {
            let declared = |bytes: &[u8]| classify_declared(extension, bytes, bytes.len() as u64);
            for program in [abs(0x4000), coff(0x4000), server()] {
                assert_eq!(declared(&program), Media::Executable);
            }
            let mut jump = vec![0; 0x100];
            jump[..6].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x80, 0x20, 0x10]);
            assert_eq!(declared(&jump), Media::Headerless);
            assert_eq!(declared(&cartridge()), Media::Cartridge);
            assert_eq!(declared(&[0; 0x100]), Media::Cartridge);
        }
        assert_eq!(classify(Some("bin"), &abs(0x4000), 0x64), None);
        assert!(!headerless_len(u64::MAX - 0x2000 + 1));
        assert_eq!(classify(Some("rom"), &[0; 0x100], u64::MAX), None);
    }

    #[test]
    fn malformed_containers_are_not_evidence() {
        let mut short = abs(0x4000);
        short.pop();
        let mut odd = abs(0x4001);
        let mut moved = coff(0x4000);
        put(&mut moved, 0x44, 0xac);
        let mut entry = coff(0x4000);
        put(&mut entry, 0x24, 0x9000);
        let mut other = server();
        other[0x21] = 4;
        let gap = abs(0x30_0000);
        for bytes in [&short, &odd, &moved, &entry, &other, &gap] {
            assert_eq!(kind("cof", bytes), None);
        }
        put(&mut odd, 0x02, u32::MAX);
        put(&mut odd, 0x06, u32::MAX);
        assert_eq!(kind("abs", &odd), None);
        assert_eq!(kind("abs", &[0x60, 0x1b]), None);
    }

    #[test]
    fn headerless_images_need_a_size_and_a_jaguar_address() {
        let len = MIB - BOOT_HEADER_LEN as u64;
        let mut head = vec![0; 0x100];
        // MOVE #$2700,SR then MOVE.W #$7FFF,VI.
        head[..12].copy_from_slice(&[
            0x46, 0xfc, 0x27, 0x00, 0x33, 0xfc, 0x7f, 0xff, 0x00, 0xf0, 0x00, 0x4e,
        ]);
        assert_eq!(classify(Some("rom"), &head, len), Some(Media::Headerless));
        assert_eq!(classify(Some("rom"), &head, len + 2), None);
        assert_eq!(classify(Some("rom"), &[0; 0x100], len), None);
        assert_eq!(
            classify_declared(Some("rom"), &[0; 0x100], len),
            Media::Headerless
        );
        assert_eq!(
            classify_declared(Some("bin"), &[0; 0x100], len),
            Media::Cartridge
        );
        // JMP into the image settles an unusual size; one past its end does not.
        let mut jump = vec![0; 0x100];
        jump[..2].copy_from_slice(&[0x4e, 0xf9]);
        put(&mut jump, 2, 0x80_2010);
        assert_eq!(kind("rom", &jump), Some(Media::Headerless));
        put(&mut jump, 2, 0x80_2100);
        assert_eq!(kind("rom", &jump), None);
    }
}
