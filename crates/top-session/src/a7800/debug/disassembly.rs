// SPDX-License-Identifier: MPL-2.0
//! DASM export at the retained cut (ADR-0013 and ADR-0038).
//!
//! Use the Memory subscription's ROM CDL and transfer evidence. CPU opcode
//! reads establish logical origins. MARIA's final DLL read and the DL tag
//! delimit records; only complete, contiguous cartridge-ROM records enter the
//! payload. A DLL lookahead flag alone is insufficient. RAM and BIOS reads
//! never become part of the cartridge export.

use alloc::{collections::BTreeMap, vec};
use core::fmt::Write as _;
use top_core::a7800::{BoardEvent, MariaFetchKind, MemoryLocation, MemoryRegion, SallyAccessKind};
use top_host_api::{A7800DisassemblyExport, A7800Page, A7800Probe, DebugError};
use top_probe::a7800::{MariaData, MariaRecord, export_dasm};

use super::{A7800Session, memory};

#[derive(Clone, Default)]
pub(super) struct Evidence {
    opcodes: BTreeMap<usize, u16>,
    maria: BTreeMap<usize, MariaData>,
}

#[derive(Clone, Copy, Default)]
struct Read {
    address: u16,
    offset: Option<usize>,
    byte: u8,
}

#[derive(Default)]
struct Record {
    reads: [Read; 5],
    count: usize,
}

impl Record {
    fn push(&mut self, read: Read) {
        if let Some(slot) = self.reads.get_mut(self.count) {
            *slot = read;
            self.count += 1;
        }
    }

    fn header_kind(&self) -> Option<MariaRecord> {
        if self.count < 2 {
            return None;
        }
        let tag = self.reads[1].byte;
        let kind = if tag & 0x5f == 0 {
            MariaRecord::Terminator
        } else if tag.trailing_zeros() >= 5 {
            MariaRecord::LongHeader
        } else {
            MariaRecord::ShortHeader
        };
        (self.count == kind.byte_len()).then_some(kind)
    }

    fn finish(&mut self, kind: MariaRecord, records: &mut BTreeMap<usize, MariaData>) {
        let first = self.reads[0];
        if self.count == kind.byte_len()
            && let Some(offset) = first.offset
            && self.reads[..self.count]
                .iter()
                .enumerate()
                .all(|(index, read)| {
                    read.offset == offset.checked_add(index)
                        && usize::from(read.address.wrapping_sub(first.address)) == index
                })
        {
            records.entry(offset).or_insert(MariaData {
                address: first.address,
                kind,
            });
        }
        self.count = 0;
    }
}

impl Evidence {
    pub(super) fn record(&mut self, events: &[memory::Event]) {
        let mut complete_pass = false;
        let mut dll = Record::default();
        let mut header = Record::default();
        for &memory::Event(event) in events {
            match event {
                BoardEvent::CpuStrobe {
                    proposal,
                    memory:
                        Some(MemoryLocation {
                            region: MemoryRegion::CartridgeRom,
                            offset,
                        }),
                    ..
                } if proposal.kind == SallyAccessKind::Opcode => {
                    self.opcodes
                        .entry(offset)
                        .or_insert(proposal.logical_address);
                }
                BoardEvent::DmaRead {
                    access,
                    data,
                    target,
                    zone,
                    ..
                } => {
                    if access.ordinal == 0 {
                        complete_pass = true;
                        dll.count = 0;
                        header.count = 0;
                    }
                    if !complete_pass {
                        continue;
                    }
                    let read = Read {
                        address: access.address,
                        offset: target.and_then(|target| target.cart_rom),
                        byte: data,
                    };
                    match access.kind {
                        MariaFetchKind::Dll => {
                            dll.push(read);
                            if zone.is_some() {
                                dll.finish(MariaRecord::Dll, &mut self.maria);
                            }
                        }
                        MariaFetchKind::Header => {
                            header.push(read);
                            if let Some(kind) = header.header_kind() {
                                header.finish(kind, &mut self.maria);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

pub(super) fn export(session: &A7800Session) -> Result<A7800DisassemblyExport, DebugError> {
    session.admit_debug()?;
    let (cdl, dropped) = memory::cdl(session).ok_or(DebugError::Unavailable)?;
    let mut evidence = session
        .page(A7800Page::Memory)
        .and_then(|page| page.downcast_ref::<memory::Collector>())
        .ok_or(DebugError::Unavailable)?
        .disassembly
        .clone();
    if let Some(trace) = memory::capture(session) {
        evidence.record(trace.events());
    }
    let image = session.a7800_debug_cartridge()?.rom_bytes();
    let mut flags = vec![0; image.len()];
    for (offset, use_flags) in cdl {
        if let Some(flag) = flags.get_mut(offset) {
            use top_host_api::A7800CdlFlags as Coverage;
            use top_probe::a2600::{CDL_CODE, CDL_DATA_READ, CDL_OPERAND};
            let bits = use_flags.bits();
            *flag = bits & (CDL_CODE | CDL_OPERAND);
            if bits & !(Coverage::CPU_OPCODE.bits() | Coverage::CPU_OPERAND.bits()) != 0 {
                *flag |= CDL_DATA_READ;
            }
        }
    }
    let symbols = session.debug_symbols().ok_or(DebugError::Unavailable)?;
    let export = export_dasm(image, &flags, &evidence.opcodes, &evidence.maria, symbols)
        .map_err(|_| DebugError::InvalidTarget)?;
    let mut source = export.source;
    if dropped != 0 {
        let _ = writeln!(source, "; Capture dropped {dropped} transfers.");
    }
    Ok(A7800DisassemblyExport { source })
}
