// SPDX-License-Identifier: MPL-2.0
//! # Intel 80386SX system tables (DBG2)
//!
//! Used in the FM Towns Marty family. These views sample the current cut.
//! They issue no guest accesses, raise no exceptions and consume no clocks.
//!
//! # Register map
//!
//! | Register | Address and entry format |
//! |---|---|
//! | GDTR, LDTR | Linear base plus eight times the selector index |
//! | IDTR | Linear base plus four (real) or eight (protected) times the vector |
//! | TR | Cached linear base of the current task state segment (TSS) |
//! | CR3 | Physical base of a directory of 1024 doublewords |
//!
//! # Behaviour and quirks
//!
//! 1. Selector bit 2 chooses the local table. The two privilege bits do
//!    not participate in addressing. Check the last byte against the inclusive
//!    limit before adding the base. Display even null, reserved and absent
//!    entries so a fault can be diagnosed. Segment limits include scaling by
//!    the granularity bit. Only wide gates use both offset halves. A task
//!    gate names a TSS by selector alone. Official \[1]\[3].
//! 2. A real vector holds IP then CS. Both protected and virtual 8086 modes
//!    use the protected IDT. Show the actual descriptor even if its type
//!    would fault on delivery. Official \[1]\[3].
//! 3. Use the cached TR and LDTR even if software has rewritten the GDT.
//!    The TSS image contains a backlink, three privilege stacks and saved
//!    registers. In the 286 layout the register image starts at 0Eh and
//!    ends with LDTR at 2Ah. The 386 adds CR3 at 1Ch, starts the register
//!    image at 20h, includes FS and GS and ends with the trap bit at 64h
//!    and I/O map offset at 66h. Selectors occupy the low word. Show only
//!    stored bits, without simulating a task switch. Official \[1]\[2]\[4].
//! 4. Linear reads follow the live translation cache. The page view instead
//!    indexes memory with linear bits 31..22 and 21..12, stopping at the first
//!    absent entry. Both entries must allow a user access. Physical addresses
//!    wrap on the 24-bit SX bus. Official \[1]\[2]\[3]. The machine supplies
//!    the word lanes, including the wave RAM exception (single-source \[5]).
//!
//! # Known unknowns
//!
//! - U-4733 covers cache replacement and page-bit writes during execution.
//! - U-4735 covers task switch side effects. Neither operation runs here.
//!
//! # References
//!
//! 1. Intel, *80386 Programmer's Reference Manual*, 230985-001, pp. 5-2–5-11,
//!    6-2–6-6, 6-11–6-12, 6-20–6-22, 7-1–7-6, 9-4–9-10, 14-5–14-7,
//!    17-69–17-70. <https://archive.org/details/bitsavers_intel80386ammersReferenceManual1986_27457025>
//! 2. Intel, *Intel386 SX Microprocessor*, 240187-008, pp. 18–19, 33–38.
//!    <https://www.ardent-tool.com/CPU/docs/Intel/386/datasheets/240187-008.pdf>
//! 3. Processor specification, `crates/top-i386/src/lib.rs:70–83,269–303,318–347`.
//! 4. Task formats, `crates/top-i386/src/lib.rs:408–424` and
//!    `crates/top-i386/src/execute/task.rs:129–169`.
//! 5. Board specification, `crates/top-marty/src/lib.rs:87–91` (FMT and Geartowns).

use top_core::marty::{
    CpuMode, Machine,
    cpu_regs::CR0_PG,
    debug::{
        descriptor::{Descriptor, Kind, Selector},
        paging,
    },
};
use top_host_api::{
    DebugError, MartyDescriptorKind, MartyDescriptorView, MartyInterruptView, MartyPageEntryView,
    MartyPageWalkView, MartyTaskStack, MartyTaskStateView, marty_physical_mask,
};

fn field(machine: &Machine, linear: u32, wide: bool) -> Result<u32, DebugError> {
    machine
        .peek_system_field(linear, wide)
        .ok_or(DebugError::Unavailable)
}

fn read_descriptor(machine: &Machine, linear: u32) -> Result<MartyDescriptorView, DebugError> {
    let entry = Descriptor {
        low: field(machine, linear, true)?,
        high: field(machine, linear.wrapping_add(4), true)?,
    };
    let base = entry.base();
    let limit = entry.limit();
    let big = entry.big();
    let gate = entry.gate();
    let selector = gate.selector.0;
    let offset = gate.offset;
    let kind = match entry.kind() {
        Kind::Data {
            expand_down,
            writable,
        } => MartyDescriptorKind::Data {
            base,
            limit,
            big,
            expand_down,
            writable,
        },
        Kind::Code {
            conforming,
            readable,
        } => MartyDescriptorKind::Code {
            base,
            limit,
            big,
            conforming,
            readable,
        },
        Kind::Ldt => MartyDescriptorKind::Ldt { base, limit },
        Kind::Tss { wide, busy } => MartyDescriptorKind::Tss {
            base,
            limit,
            wide,
            busy,
        },
        Kind::CallGate { wide } => MartyDescriptorKind::CallGate {
            selector,
            offset,
            wide,
            parameters: gate.parameters,
        },
        Kind::TaskGate => MartyDescriptorKind::TaskGate { selector },
        Kind::InterruptGate { wide } => MartyDescriptorKind::InterruptGate {
            selector,
            offset,
            wide,
        },
        Kind::TrapGate { wide } => MartyDescriptorKind::TrapGate {
            selector,
            offset,
            wide,
        },
        Kind::Reserved => MartyDescriptorKind::Reserved,
    };
    Ok(MartyDescriptorView {
        linear,
        raw: u64::from(entry.low) | (u64::from(entry.high) << 32),
        kind,
    })
}

pub(super) fn descriptor(
    machine: &Machine,
    selector: u16,
) -> Result<MartyDescriptorView, DebugError> {
    let r = &machine.processor().registers;
    let selector = Selector(selector);
    let (base, limit) = if selector.local() {
        if r.ldtr.kind() != Kind::Ldt {
            return Err(DebugError::Unavailable);
        }
        (r.ldtr.base, r.ldtr.limit)
    } else {
        (r.gdtr.base, u32::from(r.gdtr.limit))
    };
    if !selector.within(limit) {
        return Err(DebugError::InvalidTarget);
    }
    read_descriptor(machine, base.wrapping_add(u32::from(selector.offset())))
}

pub(super) fn interrupt(machine: &Machine, vector: u8) -> Result<MartyInterruptView, DebugError> {
    let r = &machine.processor().registers;
    let real = r.mode() == CpuMode::Real;
    let size = if real { 4 } else { 8 };
    let offset = u16::from(vector) * size;
    if offset + size - 1 > r.idtr.limit {
        return Err(DebugError::InvalidTarget);
    }
    let linear = r.idtr.base.wrapping_add(u32::from(offset));
    if real {
        let [ip_lo, ip_hi, cs_lo, cs_hi] = field(machine, linear, true)?.to_le_bytes();
        Ok(MartyInterruptView::Real {
            linear,
            cs: u16::from_le_bytes([cs_lo, cs_hi]),
            ip: u16::from_le_bytes([ip_lo, ip_hi]),
        })
    } else {
        read_descriptor(machine, linear).map(MartyInterruptView::Protected)
    }
}

pub(super) fn task_state(machine: &Machine) -> Result<MartyTaskStateView, DebugError> {
    let tr = machine.processor().registers.tr;
    let Kind::Tss { wide, .. } = tr.kind() else {
        return Err(DebugError::Unavailable);
    };
    if !tr.contains(0, if wide { 0x68 } else { 0x2c }) {
        return Err(DebugError::InvalidTarget);
    }
    // Both formats start with seven slots for the backlink and ring stacks.
    // Only the 386 inserts a CR3 slot before the saved instruction pointer.
    let stride = if wide { 4 } else { 2 };
    let slot = |index: u32| tr.base.wrapping_add(index * stride);
    let value = |index| field(machine, slot(index), wide);
    let word = |at| -> Result<u16, DebugError> {
        let [lo, hi, ..] = field(machine, at, false)?.to_le_bytes();
        Ok(u16::from_le_bytes([lo, hi]))
    };
    let low_word = |index| word(slot(index));
    let stack = |index| -> Result<MartyTaskStack, DebugError> {
        Ok(MartyTaskStack {
            esp: value(index)?,
            ss: low_word(index + 1)?,
        })
    };
    let ip = if wide { 8 } else { 7 };
    let mut gpr = [0; 8];
    for (register, index) in gpr.iter_mut().zip(ip + 2..) {
        *register = value(index)?;
    }
    Ok(MartyTaskStateView {
        tr: super::map_segment(tr),
        backlink: low_word(0)?,
        stacks: [stack(1)?, stack(3)?, stack(5)?],
        cr3: wide.then(|| value(7)).transpose()?,
        eip: value(ip)?,
        eflags: value(ip + 1)?,
        gpr,
        es: low_word(ip + 10)?,
        cs: low_word(ip + 11)?,
        ss: low_word(ip + 12)?,
        ds: low_word(ip + 13)?,
        fs: wide.then(|| low_word(22)).transpose()?,
        gs: wide.then(|| low_word(23)).transpose()?,
        ldtr: low_word(if wide { 24 } else { 21 })?,
        trap: wide.then(|| low_word(25)).transpose()?.map(|t| t & 1 != 0),
        io_map_base: wide.then(|| word(tr.base.wrapping_add(0x66))).transpose()?,
    })
}

pub(super) fn page_walk(machine: &Machine, linear: u32) -> Result<MartyPageWalkView, DebugError> {
    let r = &machine.processor().registers;
    if r.cr0 & CR0_PG == 0 {
        return Err(DebugError::Unavailable);
    }
    let read = |address| MartyPageEntryView {
        physical: marty_physical_mask(address),
        raw: machine.peek_page_entry(address),
    };
    let directory = read(paging::directory_entry(r.cr3, linear));
    let table = directory
        .present()
        .then(|| read(paging::table_entry(directory.raw, linear)));
    let leaf = table.filter(|entry| entry.present());
    let allowed = |write| {
        leaf.is_some_and(|entry| {
            paging::permission(
                directory.raw,
                entry.raw,
                paging::Access { user: true, write },
            )
            .is_ok()
        })
    };
    Ok(MartyPageWalkView {
        linear,
        directory,
        table,
        physical: leaf.map(|entry| marty_physical_mask(paging::physical(entry.raw, linear))),
        user_readable: allowed(false),
        user_writable: allowed(true),
    })
}
