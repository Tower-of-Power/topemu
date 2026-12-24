// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS symbols from the shared Atari assembler importers.
//!
//! 1. MADS `-t` writes hex virtual-bank, value and name columns. Its `-l`
//!    listing adds source rows and assignments. Virtual banks stay in each
//!    place, with no inferred correspondence to a cartridge's bank selector.
//!    A name in one is used only where no other bank names that address.
//! 2. xasm's label table ends each row with a hex value and a name. The table
//!    can also follow the source listing. These labels carry no ROM bank.
//! 3. `ATasm`'s symbol export lists equates by name and hex value. Its
//!    MADS-compatible listing supplies source rows and assignments. The symbol
//!    export carries no ROM bank.
//! 4. ca65 with ld65 `--dbgfile` writes v2 records. A symbol in a file-backed
//!    segment carries the segment's output offset plus its displacement. The
//!    file-backed segments must describe one linked cartridge payload.
//! 5. DASM `-s` writes name/value rows. A matching `-l` listing can locate the
//!    label in the output when ORG describes a flat image and RORG describes
//!    the CPU address. Without a matching listing the name has only its CPU
//!    address. Export the listing and the symbols from the same assembly.
//! 6. The XEGS cartridge apertures are $8000–$BFFF. Imported output offsets
//!    in these apertures refer to the headerless cartridge payload. A label
//!    carrying an offset has to match both the CPU address and the mapped ROM
//!    byte. A CPU-only name may describe a mapped fixed ROM byte, ordinary
//!    RAM or I/O, and is suppressed where a switch can select a different ROM
//!    byte. The session makes that decision using the fitted cartridge.
//!
//! U-1958 lists the undocumented assembler-output details
//! inherited from the 5200. See the format notes in [`crate::a5200`].
//!
//! References
//! - MADS manual <https://github.com/tebe6502/Mad-Assembler/blob/master/doc/mads_eng.html>.
//! - xasm manual <https://github.com/pfusik/xasm/blob/master/xasm.1.asciidoc>.
//! - `ATasm` manual and changelog <https://github.com/CycoPH/atasm>.
//! - ld65 debug info guide <https://cc65.github.io/doc/ld65.html#s7>.
//! - DASM manual <https://raw.githubusercontent.com/dasm-assembler/dasm/master/docs/dasm.pdf>.
//! - Cartridge decode: `crates/top-cart/src/a8/cartridge.rs:292`.
//! - Board map: `crates/top-machine-a8/src/lib.rs:25`.

mod names;

pub use names::{os_variable, register_name};

use crate::{
    a2600::listing::Window,
    a5200::{A5200Symbols, AssemblyTarget, Place, Symbol},
};
use alloc::{format, string::String, vec::Vec};

/// The per-file read limit for hosts discovering sidecars.
pub const MAX_SIDECAR_BYTES: usize = 8 * 1024 * 1024;

const MAX_IMPORT_BYTES: usize = 4 * MAX_SIDECAR_BYTES;
const MAX_FILES: usize = 16;

const WINDOW: Window = Window {
    bus_mask: 0xffff,
    // DASM can assemble the payload starting at file-relative ORG 0.
    cart_base: 0,
    in_cart: |address| (0x8000..0xc000).contains(&address),
};

/// Imported XEGS names and their recorded locations. Host data only.
#[derive(Clone, Debug, Default)]
pub struct Symbols(A5200Symbols);

impl Symbols {
    /// Import sidecars by content. A bad file contributes no symbols. Files
    /// are subject to the session import budget and the shared parser limits.
    #[must_use]
    pub fn import(files: &[(&str, &[u8])]) -> (Self, Vec<String>) {
        let mut table = A5200Symbols::default();
        let mut diagnostics = Vec::new();
        let mut accepted = Vec::new();
        let mut bytes_left = MAX_IMPORT_BYTES;
        for &(name, bytes) in files.iter().take(MAX_FILES) {
            if bytes.len() > MAX_SIDECAR_BYTES {
                diagnostics.push(format!(
                    "symbols not loaded: {name}: file exceeds the debugger's size limit"
                ));
            } else if let Err(error) = core::str::from_utf8(bytes) {
                let line = bytes[..error.valid_up_to()]
                    .split(|&byte| byte == b'\n')
                    .count();
                diagnostics.push(format!(
                    "symbols not loaded: {name}: line {line}: invalid UTF-8"
                ));
            } else if let Some(remaining) = bytes_left.checked_sub(bytes.len()) {
                bytes_left = remaining;
                accepted.push((name, bytes));
            } else {
                diagnostics.push(format!(
                    "symbols not loaded: {name}: import exceeds the size limit"
                ));
            }
        }
        if files.len() > MAX_FILES {
            diagnostics.push("symbols not loaded: too many sidecars".into());
        }
        diagnostics.extend(table.import_for(&accepted, AssemblyTarget::Xegs(WINDOW)));
        (Self(table), diagnostics)
    }

    /// The imported names, including virtual banks whose physical placement is
    /// unknown. Only mapped names should decorate a live listing.
    pub fn entries(&self) -> impl Iterator<Item = Symbol<'_>> {
        self.0.entries()
    }

    /// Every place the input files give to a name.
    pub fn places(&self, name: &str) -> impl Iterator<Item = Place> {
        self.0.places(name)
    }

    /// The assembler bank whose names hold at a CPU address without a physical
    /// placement: bank 0, or else the only bank with a name there.
    #[must_use]
    pub fn plain_bank(&self, address: u16) -> Option<u16> {
        self.0.plain_bank(address)
    }

    /// The exact name at the mapped byte. Supply `allow_plain` only if a name
    /// with just a CPU address is valid in this mapping.
    #[must_use]
    pub fn resolve(&self, address: u16, image: Option<u32>, allow_plain: bool) -> Option<&str> {
        self.0.exact_name(address, image, allow_plain)
    }
}
