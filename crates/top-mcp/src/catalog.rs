// SPDX-License-Identifier: MPL-2.0
//! Client names for the processors and memories a probe reports.

use top_host_api::{AddressSpace, GBA_ARM_BUS, Probe, SourceId};

use crate::{
    Result, ToolError,
    args::{self, Address},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Cpu {
    pub id: String,
    pub name: &'static str,
    pub source: SourceId,
    pub space: AddressSpace,
    pub digits: usize,
    pub mask: u64,
}

impl Cpu {
    /// The address as this processor's debuggers usually write it.
    pub fn display(&self, address: u64) -> String {
        if matches!(self.name, "S-CPU" | "SA-1") {
            format!("${:02X}:{:04X}", address >> 16, address & 0xffff)
        } else {
            format!("0x{address:0width$x}", width = self.digits)
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Space {
    pub id: AddressSpace,
    pub name: String,
    /// Where this memory starts in the probe's space.
    pub base: u64,
    pub len: Option<u64>,
    /// The processor whose bus this is, for a logical view.
    pub cpu: Option<String>,
    pub editable: bool,
}

/// Lower-case letters and digits only, so spelling variants compare equal.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn slug(name: &str) -> String {
    match name {
        "68000" | "Main 68000" => return "m68k".into(),
        "Sub 68000" => return "mcd-m68k".into(),
        _ => {}
    }
    let mut out = String::new();
    // "SH-2" and "SA-1" keep their usual short spelling.
    for c in name.replace("SH-2", "sh2").replace("SA-1", "sa1").chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out
}

pub(crate) fn cpus(probe: &dyn Probe) -> Vec<Cpu> {
    let mut out: Vec<Cpu> = Vec::new();
    for cpu in probe.cpus() {
        let mut id = slug(cpu.name);
        if out.iter().any(|other| other.id == id) {
            id = format!("{id}-{}", out.len());
        }
        out.push(Cpu {
            id,
            name: cpu.name,
            source: cpu.source,
            space: cpu.space,
            digits: cpu.address_digits,
            mask: cpu.address_mask(),
        });
    }
    out
}

pub(crate) fn find_cpu(probe: &dyn Probe, want: Option<&str>) -> Result<Cpu> {
    let cpus = cpus(probe);
    let Some(want) = want else {
        return cpus
            .into_iter()
            .next()
            .ok_or_else(|| ToolError::new("This system exposes no processor to the debugger."));
    };
    let key = plain(want);
    let key = match key.as_str() {
        "main" if cpus.iter().any(|cpu| cpu.name == "Main 68000") => "m68k",
        "main68000" | "68000" | "m68000" => "m68k",
        "sub68000" => "mcdm68k",
        "mastersh2" => "sh2master",
        "slavesh2" => "sh2slave",
        // Names the Mesen skill uses for the processor of each console.
        "snes" => "scpu",
        "nes" => "rp2a03",
        "spc" => "spc700",
        "gsu" => "superfx",
        "pce" => "huc6280",
        "gba" => "arm7tdmi",
        "gameboy" => "sm83",
        "sms" => "z80",
        other => other,
    };
    let known = cpus
        .iter()
        .map(|cpu| cpu.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    cpus.iter()
        .find(|cpu| plain(&cpu.id) == key || plain(cpu.name) == key)
        .cloned()
        .ok_or_else(|| {
            ToolError(format!(
                "No processor is named `{want}`. This system has: {known}."
            ))
        })
}

/// The GBA probe reads these only through the processor's bus (GBATEK, memory
/// map), so each is a window onto it.
const GBA_WINDOWS: [(&str, u64, u64); 6] = [
    ("BIOS", 0, 0x4000),
    ("Palette RAM", 0x0500_0000, 0x400),
    ("VRAM", 0x0600_0000, 0x1_8000),
    ("OAM", 0x0700_0000, 0x400),
    ("Cartridge ROM", 0x0800_0000, 0x0200_0000),
    ("Cartridge save", 0x0e00_0000, 0x1_0000),
];

pub(crate) fn spaces(probe: &dyn Probe) -> Vec<Space> {
    let cpus = cpus(probe);
    let editable = probe.editable_spaces();
    let mut out: Vec<Space> = probe
        .address_spaces()
        .iter()
        .map(|&(id, name)| Space {
            id,
            name: name.into(),
            base: 0,
            len: probe.memory_len(id),
            cpu: None,
            editable: editable.contains(&id),
        })
        .collect();
    for cpu in cpus {
        if let Some(space) = out.iter_mut().find(|space| space.id == cpu.space) {
            space.cpu = Some(cpu.id);
        } else {
            out.push(Space {
                id: cpu.space,
                name: format!("{} bus", cpu.name),
                base: 0,
                len: None,
                cpu: Some(cpu.id),
                editable: false,
            });
        }
    }
    if let Some(cpu) = out
        .iter()
        .find(|space| space.id == GBA_ARM_BUS)
        .and_then(|space| space.cpu.clone())
    {
        out.extend(GBA_WINDOWS.map(|(name, base, len)| Space {
            id: GBA_ARM_BUS,
            name: name.into(),
            base,
            len: Some(len),
            cpu: Some(cpu.clone()),
            editable: false,
        }));
    }
    out
}

/// The bus of `cpu` as a memory.
pub(crate) fn bus(probe: &dyn Probe, cpu: &Cpu) -> Result<Space> {
    spaces(probe)
        .into_iter()
        .find(|space| space.id == cpu.space)
        .map(|space| Space {
            len: space.len.or(Some(cpu.mask + 1)),
            ..space
        })
        .ok_or_else(|| ToolError(format!("The {} has no memory view.", cpu.name)))
}

/// Names the skills use, by what is left after the console prefix.
fn alias(key: &str) -> &'static [&'static str] {
    let mut rest = key;
    for prefix in ["snes", "nes", "pce", "gba", "gameboy", "gb", "sms"] {
        if let Some(stripped) = key.strip_prefix(prefix) {
            rest = stripped;
            break;
        }
    }
    match rest {
        "prgrom" | "cartridgerom" => &["rom", "cartridgerom", "hucard", "card"],
        "workram" => &["wram", "workram", "68000workram", "ram"],
        "68000mainram" | "main68000ram" => &["68000workram"],
        "megacdprgram" | "prgram" => &["sub68000prgram"],
        "megacdwordram" | "wordram" => &["wordramphysical"],
        "32xrom" => &["cartridgerom"],
        "intworkram" => &["iwram"],
        "extworkram" => &["ewram"],
        "saveram" => &["sram", "cartridgesram", "cartridgesave"],
        "videoram" => &["vram"],
        "cgram" | "paletteram" => &["cgram", "cram", "paletteram"],
        "bootrom" => &["bios", "bootrom"],
        "spriteram" => &["oam"],
        "highram" => &["hram"],
        "spcram" => &["aramphysical"],
        "spcmemory" => &["spc700logical"],
        _ => &[],
    }
}

pub(crate) fn find_space(probe: &dyn Probe, prefix: &str, want: &str) -> Result<Space> {
    let spaces = spaces(probe);
    if let Some(id) = want.strip_prefix(prefix) {
        return id
            .parse::<usize>()
            .ok()
            .and_then(|index| spaces.get(index).cloned())
            .ok_or_else(|| ToolError(format!("No memory has the handle `{want}`.")));
    }
    if want.starts_with("mem-") {
        return Err(ToolError(format!(
            "The memory handle `{want}` belongs to another session."
        )));
    }
    let key = plain(want);
    let named = |name: &str| spaces.iter().find(|space| plain(&space.name) == name);
    if let Some(space) = named(&key).or_else(|| alias(&key).iter().find_map(|name| named(name))) {
        return Ok(space.clone());
    }
    // A processor name, or Mesen's `snesMemory`, means that processor's bus.
    let cpu = key.strip_suffix("memory").unwrap_or(&key);
    if let Ok(cpu) = find_cpu(probe, Some(cpu))
        && let Some(space) = spaces.iter().find(|space| space.id == cpu.space)
    {
        return Ok(space.clone());
    }
    Err(ToolError(format!(
        "No memory is named `{want}`. This system has: {}.",
        spaces
            .iter()
            .map(|space| space.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    )))
}

/// [`resolve`] for a memory, where a number counts from the memory's start. A
/// symbol already names a place in the whole space.
pub(crate) fn resolve_in(probe: &dyn Probe, space: &Space, address: &Address) -> Result<u64> {
    let at = resolve(probe, space.id, address)?;
    let symbol = matches!(address, Address::Text(text) if args::parse_number(text).is_none());
    if symbol && space.base != 0 {
        return Ok(at);
    }
    at.checked_add(space.base)
        .ok_or_else(|| ToolError::new("The address is too large."))
}

/// Turn an address argument into a number in `space`.
pub(crate) fn resolve(probe: &dyn Probe, space: AddressSpace, address: &Address) -> Result<u64> {
    let text = match address {
        Address::Number(number) => return Ok(*number),
        Address::Text(text) => text.trim(),
    };
    if text.starts_with("0x") || text.starts_with("0X") || text.starts_with('$') {
        if let Some(number) = args::parse_number(text) {
            return Ok(number);
        }
        if let Some((bank, offset)) = text.trim_start_matches('$').split_once(':')
            && let (Some(bank @ 0..=0xff), Some(offset @ 0..=0xffff)) =
                (args::parse_hex(bank), args::parse_hex(offset))
        {
            return Ok(bank << 16 | offset);
        }
    }
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ToolError(format!(
            "`{text}` is ambiguous. Send a JSON number, or write 0x{text}."
        )));
    }
    if text.starts_with("sym:") {
        return Err(ToolError::new(
            "This address requires a supported symbol mapping guard.",
        ));
    }
    probe.evaluate_address(space, text).map_err(|error| {
        ToolError(format!(
            "Could not resolve the address `{text}`. {}",
            ToolError::from(error)
        ))
    })
}
