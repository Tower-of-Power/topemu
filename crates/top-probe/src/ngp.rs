// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket debugger symbols (TLCS-900/H and the sound Z80).
//!
//! Used in: the Neo Geo Pocket and Pocket Color debugger (M-NGP DBG-4). The
//! importer reads the `TopEmu` text map. Nothing here touches an emulated bus.
//!
//! Overview
//!
//! A program's names come from a text file next to the cartridge image. The
//! importer turns them into names of one of the machine's two CPUs: the
//! TLCS-900/H main CPU and the sound Z80. The host asks [`NgpSymbols::resolve`]
//! for the nearest name at or before a program counter. No toolchain format is
//! imported (see "Formats that are not imported").
//!
//! Text map
//!
//! 1. A line is `tlcs900 ADDRESS name` or `z80 ADDRESS name`, with the address
//!    in hexadecimal, no `$` or `0x`. Blank lines are skipped, and `#` starts a
//!    comment that runs to the end of the line. A line has exactly three
//!    fields. The tags are lower case.
//! 2. The TLCS-900/H drives a 24-bit address \[1], so a `tlcs900` address is at
//!    most `FFFFFF`. The sound Z80 has a 16-bit address \[1], so a `z80`
//!    address is at most `FFFF`. The Z80's own map places the 4 KiB shared RAM
//!    at `0000..0FFF`; the same bytes are `007000..007FFF` on the main CPU
//!    \[1]. A name is bound to the CPU whose map the address belongs to, and
//!    the two CPUs do not share names: the same name may appear once under each
//!    tag.
//! 3. Within a CPU a name is unique. A repeated name is an error. Several
//!    names may share an address: the first one in file order is displayed.
//! 4. A file imports completely or not at all. An error names the file and the
//!    line.
//! 5. One file is limited to 8 MiB of text and a program to 65 536 names, so a
//!    malformed or hostile file cannot grow the debugger without bound. This is
//!    an engineering limit, not a hardware fact.
//!
//! Lookup
//!
//! 6. A name is the nearest symbol at or before an address, and the distance
//!    from it. A name never reaches farther than [`MAX_DISTANCE`] (64 KiB)
//!    bytes: past it the address has no name. This is a display convention; a
//!    name is no region boundary, and the map does not say where one ends.
//! 7. The names of the main CPU label main-CPU addresses, and the names of the
//!    Z80 label addresses of the Z80's map. A byte of the shared RAM has one
//!    name under each CPU.
//!
//! Formats that are not imported
//!
//! 8. The homebrew toolchain in use for this system is Toshiba's `cc900`
//!    driver with its `asm900` assembler and `tulink` linker, with a second,
//!    open toolchain (`t900as` and `t900ld`) in the `NgpCraft` community reference
//!    \[2]. The community reference shows the linker's `.map` only as one row
//!    (`name`, a hexadecimal address, a section; confidence: single secondary
//!    source) and says nothing about its header, its other tables or the
//!    treatment of locals. The linked `.abs` and the objects are IEEE-695
//!    binaries \[2]. No format description of the `.map` and no tool to write a
//!    fixture from our own source were available, so none of these is
//!    imported. A program built with them uses the text map for names; its
//!    rows are one line each.
//! 9. No source-line importer exists for the main CPU, for the same reason. The
//!    Pocket debugger shows names, not source lines.
//! 10. There is no GDB stub for this CPU: GDB has no TLCS-900 architecture, so
//!     there is no remote protocol to speak and no ELF flavour to read.
//!
//! Known unknowns
//!
//! - None recorded. The range U-1300..U-1359 is full, and these are format
//!   facts, not hardware ones. A format becomes importable when a real file
//!   from the toolchain and a documentation of its columns are in hand.
//!
//! References
//!
//! - \[1] `TopEmu` Neo Geo Pocket bus models: the module headers of
//!   `crates/top-core/src/ngp/mod.rs` (address maps, shared RAM) and
//!   `crates/top-tlcs900/src/lib.rs` (24-bit address).
//! - \[2] `NgpCraft` developer reference, "Build Toolchain" (sections 8.2b, 9.1,
//!   10.1, 10.5), <https://tixul.github.io/NgpCraft_dev_ref/02_CPU-and-Toolchain/Build-Toolchain/>,
//!   read 2026-12-18.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};

/// A name never reaches this far from its address.
pub const MAX_DISTANCE: u32 = 0x1_0000;
/// The most text a host should hand to [`NgpSymbols::import`] for one file.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// The most names one program carries.
pub const MAX_SYMBOLS: usize = 65_536;
/// The extensions of the sidecars a host looks for beside an image, in the
/// order they are read.
pub const SIDECAR_EXTENSIONS: [&str; 2] = ["map", "sym"];

/// The CPU a name belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Cpu {
    /// The TLCS-900/H main CPU, with a 24-bit address.
    Tlcs900,
    /// The sound Z80, with a 16-bit address.
    Z80,
}

impl Cpu {
    /// The highest address of the CPU's map.
    #[must_use]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Tlcs900 => 0xff_ffff,
            Self::Z80 => 0xffff,
        }
    }

    /// The tag of a text map line.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Tlcs900 => "tlcs900",
            Self::Z80 => "z80",
        }
    }
}

/// A name and where it lives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Symbol<'a> {
    pub name: &'a str,
    pub address: u32,
    /// The file the name came from.
    pub origin: &'a str,
}

/// The kind of file a host has in front of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sidecar {
    /// A `TopEmu` text map: [`NgpSymbols::add_map`].
    Map,
}

/// Classify a sidecar by its text.
///
/// A text map is recognised by its first line that is not blank or a `#`
/// comment, which is what [`NgpSymbols::add_map`] skips.
#[must_use]
pub fn detect(text: &str) -> Option<Sidecar> {
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))?;
    let tag = first.split_whitespace().next()?;
    (tag == Cpu::Tlcs900.tag() || tag == Cpu::Z80.tag()).then_some(Sidecar::Map)
}

/// Names of one Neo Geo Pocket program.
///
/// A name can alias an address. At an address the first imported name is
/// displayed.
#[derive(Clone, Debug, Default)]
pub struct NgpSymbols {
    /// The displayed name of each address.
    labels: BTreeMap<(Cpu, u32), String>,
    /// Every name, with the addresses it means and the file of each.
    names: BTreeMap<(Cpu, String), BTreeMap<u32, String>>,
    count: usize,
}

impl NgpSymbols {
    /// Whether nothing has been imported.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// All names of one CPU, in name and address order.
    pub fn entries(&self, cpu: Cpu) -> impl Iterator<Item = Symbol<'_>> {
        self.names
            .range((cpu, String::new())..)
            .take_while(move |((owner, _), _)| *owner == cpu)
            .flat_map(|((_, name), addresses)| {
                addresses.iter().map(move |(&address, origin)| Symbol {
                    name,
                    address,
                    origin,
                })
            })
    }

    /// The address a name means, when it means exactly one.
    #[must_use]
    pub fn lookup(&self, cpu: Cpu, name: &str) -> Option<u32> {
        let addresses = self.names.get(&(cpu, name.into()))?;
        match (addresses.len(), addresses.first_key_value()) {
            (1, Some((&address, _))) => Some(address),
            _ => None,
        }
    }

    /// The nearest name of `cpu` at or before `pc`, and the distance from it.
    /// An address beyond the CPU's map, or [`MAX_DISTANCE`] or more past the
    /// nearest name, has none.
    #[must_use]
    pub fn resolve(&self, cpu: Cpu, pc: u32) -> Option<(&str, u32)> {
        if pc > cpu.mask() {
            return None;
        }
        let ((_, address), name) = self.labels.range((cpu, 0)..=(cpu, pc)).next_back()?;
        let distance = pc - address;
        (distance < MAX_DISTANCE).then_some((name.as_str(), distance))
    }

    /// Import a `TopEmu` text map. The whole file is added or none of it.
    ///
    /// # Errors
    /// Text that is too long, malformed lines, an address outside the CPU's
    /// map, a name that is already defined, and more than [`MAX_SYMBOLS`]
    /// names.
    pub fn add_map(&mut self, file: &str, text: &str) -> Result<(), String> {
        if text.len() > MAX_BYTES {
            return Err(format!("{file}: file is too large"));
        }
        let mut pending = Vec::new();
        let mut seen = BTreeSet::new();
        for (index, line) in text.lines().enumerate() {
            let error = |message: &str| format!("{file}:{}: {message}", index + 1);
            let mut fields = line.split('#').next().unwrap_or("").split_whitespace();
            let Some(tag) = fields.next() else { continue };
            let cpu = match tag {
                "tlcs900" => Cpu::Tlcs900,
                "z80" => Cpu::Z80,
                _ => return Err(error("unknown CPU")),
            };
            let value = fields.next().ok_or_else(|| error("missing address"))?;
            let address = hex(value)
                .filter(|&address| address <= cpu.mask())
                .ok_or_else(|| error("invalid address"))?;
            let name = fields.next().ok_or_else(|| error("missing label"))?;
            if fields.next().is_some() {
                return Err(error("unexpected text after label"));
            }
            if self.names.contains_key(&(cpu, name.into())) || !seen.insert((cpu, name)) {
                return Err(error("duplicate name"));
            }
            pending.push((cpu, address, name));
        }
        if self.count + pending.len() > MAX_SYMBOLS {
            return Err(format!("{file}: too many symbols"));
        }
        for (cpu, address, name) in pending {
            self.labels
                .entry((cpu, address))
                .or_insert_with(|| name.into());
            self.names
                .entry((cpu, name.into()))
                .or_default()
                .insert(address, file.into());
            self.count += 1;
        }
        Ok(())
    }

    /// Import the sidecars a host found beside an image: `(file name, text)`
    /// pairs, the text already read. A text map is imported by its text, not
    /// its file name. A file that is no symbol file, or that fails to import,
    /// does not stop the others, and each is one message in the result.
    pub fn import<'a>(
        &mut self,
        files: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Vec<String> {
        let mut messages = Vec::new();
        for (name, text) in files {
            let result = match detect(text) {
                Some(Sidecar::Map) => self.add_map(name, text),
                None => Err(format!(
                    "{name}: not a TopEmu text map (other symbol formats are not imported for the Neo Geo Pocket)"
                )),
            };
            if let Err(error) = result {
                messages.push(format!("symbols not loaded: {error}"));
            }
        }
        messages
    }
}

/// Digits only, at most six.
fn hex(field: &str) -> Option<u32> {
    if field.is_empty() || field.len() > 6 || !field.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(field, 16).ok()
}
