// SPDX-License-Identifier: MPL-2.0
//! Architecture descriptors and guarded sessions for the GDB stub.
//!
//! Both transports use the descriptor for register layout, addresses, and rule
//! translation. The session owns side-effect-free reads and admits mutations
//! through the same probe contract as the desktop debugger.
//!
//! Protocol reference: [GNU GDB target description format] and [RSP packets].
//!
//! [GNU GDB target description format]: https://sourceware.org/gdb/current/onlinedocs/gdb.html/Target-Description-Format.html
//! [RSP packets]: https://sourceware.org/gdb/current/onlinedocs/gdb.html/Packets.html

use std::ops::RangeInclusive;

use top_host_api::{
    AccessKind, AddressSpace, DebugError, Probe, Register, RegisterPoke, Rule, RuleId, SourceId,
    Time,
};
use top_session::{DebugSession, NeoGeoSession, NeoMapAccess, NgcdSession, jag::JagSession};

use super::{
    m68k::DEFAULT_M68K,
    protocol::{hex_decode_exact, hex_encode, read_chunk},
};

/// Byte order of register values on the wire. Addresses and packet lengths
/// are always written as hexadecimal numbers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ByteOrder {
    Big,
    Little,
}

impl ByteOrder {
    /// Encode the low `width` bytes of a register as hexadecimal.
    /// Returns `None` if the width is outside 1–8 bytes.
    #[must_use]
    pub fn encode(self, value: u64, width: usize) -> Option<String> {
        if !(1..=8).contains(&width) {
            return None;
        }
        let bytes = match self {
            Self::Big => value.to_be_bytes(),
            Self::Little => value.to_le_bytes(),
        };
        let slice = match self {
            Self::Big => bytes.get(8usize.checked_sub(width)?..)?,
            Self::Little => bytes.get(..width)?,
        };
        Some(hex_encode(slice))
    }

    /// Decode exactly `width` bytes of hexadecimal register data.
    /// Returns `None` for malformed data or a width outside 1–8 bytes.
    #[must_use]
    pub fn decode(self, hex: &str, width: usize) -> Option<u64> {
        if !(1..=8).contains(&width) {
            return None;
        }
        let bytes = hex_decode_exact(hex, width)?;
        let mut value = [0; 8];
        let dst = match self {
            Self::Big => value.get_mut(8usize.checked_sub(width)?..)?,
            Self::Little => value.get_mut(..width)?,
        };
        for (slot, byte) in dst.iter_mut().zip(bytes) {
            *slot = byte;
        }
        Some(match self {
            Self::Big => u64::from_be_bytes(value),
            Self::Little => u64::from_le_bytes(value),
        })
    }
}

/// A register advertised in the target description.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GdbRegister {
    /// Register number in `p` and `P`. Numbers may have gaps.
    pub number: usize,
    /// Name used by the session's probe.
    pub name: &'static str,
    /// Width on the wire in bytes (1–8). This agrees with the XML bitsize.
    pub width: usize,
}

/// The GDB register file and address/rule semantics for one CPU target.
///
/// A descriptor is stable for the lifetime of an attachment. It describes
/// operations only. The handler submits the resulting pokes and rules through
/// the session's guarded probe interface.
pub trait GdbArch {
    /// Probe source used for registers and forward instruction stepping.
    fn master(&self) -> SourceId;

    /// Architectural address space used for memory packets.
    fn memory_space(&self) -> AddressSpace;

    /// Last address in the architectural address space.
    fn max_address(&self) -> u32 {
        u32::MAX
    }

    /// The ASCII XML document for `target.xml` or any included annex.
    /// Unknown annexes return `None`.
    fn target_xml(&self, annex: &str) -> Option<&'static str>;

    /// Registers in `g`/`G` packet order, matching the target description.
    fn registers(&self) -> &'static [GdbRegister];

    /// Byte order of register values.
    fn byte_order(&self) -> ByteOrder;

    /// GDB register number used for an explicit continue or step address.
    fn pc_register(&self) -> usize;

    /// Decode a single-register write. The default requires the advertised width.
    fn decode_single_register(&self, register: GdbRegister, hex: &str) -> Option<u64> {
        self.byte_order().decode(hex, register.width)
    }

    /// Validate an incoming register value for `P`, `G`, or resume at an
    /// explicit address. The session still decides whether it can admit the poke.
    ///
    /// # Errors
    /// Returns `InvalidTarget` for a value that the architecture cannot accept.
    fn validate_register_write(
        &self,
        _register: GdbRegister,
        _value: u64,
    ) -> Result<(), DebugError> {
        Ok(())
    }

    /// Prepare a single atomic batch from a validated `G` packet. `values`
    /// follows the order of [`Self::registers`]; unavailable entries and any
    /// slots past `values.len()` are omitted. Implementations should use
    /// checked access rather than panicking on a short slice. Architectures
    /// may reorder or retain writes whose effects depend on other registers.
    fn register_pokes(&self, values: &[Option<u64>], current: &[Register]) -> Vec<RegisterPoke> {
        self.registers()
            .iter()
            .zip(values)
            .filter_map(|(register, value)| {
                let value = (*value)?;
                (register_value(current, register.name) != Some(value)).then_some(RegisterPoke {
                    master: self.master(),
                    name: register.name,
                    value,
                })
            })
            .collect()
    }

    /// Translate a Z0 or Z1 address and RSP kind into an instruction rule.
    /// The handler checks that the starting address fits the address space.
    ///
    /// # Errors
    /// Returns `InvalidTarget` for an unsupported kind or invalid alignment.
    fn breakpoint(&self, address: u32, kind: u32) -> Result<Rule, DebugError>;

    /// Translate one read or write half of a Z2/Z3/Z4 watchpoint into a probe
    /// rule. The handler provides a nonempty range within the address space.
    ///
    /// # Errors
    /// Returns `InvalidTarget` for an unsupported watchpoint range or access kind.
    fn watchpoint(
        &self,
        kind: AccessKind,
        addresses: RangeInclusive<u32>,
    ) -> Result<Rule, DebugError>;
}

pub(super) fn thread_arch(target: &dyn GdbTarget, thread: usize) -> Option<&'static dyn GdbArch> {
    match thread {
        0 => None,
        1 => Some(target.arch()),
        _ => target.additional_cpus().get(thread - 2).copied(),
    }
}

pub(super) fn register_value(registers: &[Register], name: &str) -> Option<u64> {
    registers
        .iter()
        .find(|reg| reg.name == name)
        .map(|reg| reg.value)
}

pub(super) fn format_register(
    register: GdbRegister,
    order: ByteOrder,
    registers: &[Register],
) -> String {
    register_value(registers, register.name)
        .and_then(|value| order.encode(value, register.width))
        .unwrap_or_else(|| "xx".repeat(register.width))
}

pub(super) fn format_registers(arch: &dyn GdbArch, registers: &[Register]) -> String {
    arch.registers()
        .iter()
        .map(|&register| format_register(register, arch.byte_order(), registers))
        .collect()
}

pub(super) fn features_read(arch: &dyn GdbArch, packet: &str) -> String {
    let Some(rest) = packet.strip_prefix("qXfer:features:read:") else {
        return String::new();
    };
    let Some((annex, range)) = rest.split_once(':') else {
        return String::new();
    };
    arch.target_xml(annex)
        .map_or_else(String::new, |document| read_chunk(range, document))
}

/// One window of the target address space for a GDB client's memory map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryRegion {
    /// First address of the window.
    pub start: u64,
    /// Window length in bytes.
    pub len: u64,
    /// Whether the session admits a write there (`ram`), or refuses every
    /// write (`rom`).
    pub writable: bool,
}

/// A session the GDB stub can serve.
pub trait GdbTarget: Probe {
    /// The architecture exposed by this session. Existing Mega Drive and Neo
    /// Geo sessions use the 68000 descriptor.
    fn arch(&self) -> &'static dyn GdbArch {
        &DEFAULT_M68K
    }

    /// Additional CPUs exposed as threads 2 onward in the order of this slice.
    /// Keep the slice stable throughout an attachment and give each CPU a
    /// distinct probe source. GDB uses one register layout and byte order per
    /// attachment, so expose CPUs with different wire layouts on separate
    /// attachments, each using its own primary descriptor.
    fn additional_cpus(&self) -> &'static [&'static dyn GdbArch] {
        &[]
    }

    /// Whether this target can attach or process any GDB command.
    fn permits_gdb(&self) -> bool {
        true
    }

    /// Write policy for the blocking server's implicit configuration.
    fn default_allow_writes(&self) -> bool {
        true
    }

    /// Install a transport-owned breakpoint or watchpoint.
    ///
    /// # Errors
    /// Returns the probe's rule admission error.
    fn install_gdb_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.set_rule(rule)
    }

    /// Whether this target admits writes when the transport permits them.
    fn permits_writes(&self) -> bool {
        true
    }

    /// The current cut: the time a GDB write must name to be admitted.
    fn cut(&self) -> Time;

    /// The windows of the target address space where a read answers storage, in
    /// ascending order. Empty when the target does not describe its map, in
    /// which case the stub does not offer `qXfer:memory-map:read`.
    /// GDB caches this map for the entire attachment. Return an empty map if
    /// exposed CPUs have different maps.
    fn memory_map(&self) -> Vec<MemoryRegion> {
        Vec::new()
    }
}

impl GdbTarget for DebugSession {
    fn cut(&self) -> Time {
        Self::cut(self)
    }
}

impl GdbTarget for JagSession {
    fn permits_gdb(&self) -> bool {
        !top_host_api::CoreSession::local_play_only(self) && !self.integrity_mode()
    }

    fn cut(&self) -> Time {
        Self::cut(self)
    }

    fn permits_writes(&self) -> bool {
        false
    }
}

impl GdbTarget for NgcdSession {
    fn cut(&self) -> Time {
        Self::cut(self)
    }

    fn memory_map(&self) -> Vec<MemoryRegion> {
        self.neo_main_map()
            .iter()
            .map(|region| MemoryRegion {
                start: u64::from(region.start),
                len: u64::from(region.len),
                writable: region.access == NeoMapAccess::ReadWrite,
            })
            .collect()
    }
}

impl GdbTarget for NeoGeoSession {
    fn cut(&self) -> Time {
        Self::cut(self)
    }

    fn memory_map(&self) -> Vec<MemoryRegion> {
        self.neo_main_map()
            .iter()
            .map(|region| MemoryRegion {
                start: u64::from(region.start),
                len: u64::from(region.len),
                writable: region.access == NeoMapAccess::ReadWrite,
            })
            .collect()
    }
}

/// The memory-map document for `regions`, in GDB's memory-map format: a
/// writable window is `ram`, a window every write to which is refused is
/// `rom`. GDB treats an address outside every region as inaccessible.
#[must_use]
pub fn memory_map_xml(regions: &[MemoryRegion]) -> String {
    use std::fmt::Write as _;

    let mut xml = String::from(concat!(
        "<?xml version=\"1.0\"?>\n",
        "<!DOCTYPE memory-map PUBLIC \"+//IDN gnu.org//DTD GDB Memory Map V1.0//EN\" ",
        "\"http://sourceware.org/gdb/gdb-memory-map.dtd\">\n",
        "<memory-map>\n",
    ));
    for region in regions {
        let kind = if region.writable { "ram" } else { "rom" };
        let _ = writeln!(
            xml,
            "<memory type=\"{kind}\" start=\"{:#x}\" length=\"{:#x}\"/>",
            region.start, region.len
        );
    }
    xml.push_str("</memory-map>\n");
    xml
}

/// Answer a `qXfer:memory-map:read::offset,length` packet over `regions`
/// with the same chunking as feature reads. Anything that is not a
/// memory-map read gets the empty reply; malformed numbers get `E22`.
#[must_use]
pub fn memory_map_read(packet: &str, regions: &[MemoryRegion]) -> String {
    let Some(rest) = packet.strip_prefix("qXfer:memory-map:read::") else {
        return String::new();
    };
    read_chunk(rest, &memory_map_xml(regions))
}
