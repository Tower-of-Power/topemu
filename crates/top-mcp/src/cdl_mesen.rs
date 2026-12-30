// SPDX-License-Identifier: MPL-2.0
//! Lossy projection of frozen `topemu.cdl/2` claims onto a Mesen-style
//! `CDLv2` file, with an exact report of what the file cannot say (ADR-0085).
//!
//! **File layout**, confirmed in the reference \[1]: the five ASCII bytes
//! `CDLv2`, a little-endian CRC-32 of the ROM, then one flag byte per ROM
//! byte. Zero means never logged.
//!
//! | Bit | Meaning | Source here |
//! | --- | --- | --- |
//! | 0x01 | executed | opcode and operand claims |
//! | 0x02 | read as data | read claims |
//! | 0x04 | jump target | never set, CDL claims record no transfers |
//! | 0x08 | subroutine entry | never set, for the same reason |
//! | 0x10-0x80 | per system \[2] | never set, not in the evidence |
//!
//! A write is not a read, so it sets nothing and is reported instead.
//!
//! **Flattening.** Stores follow each other in ID order. All selected images
//! of one store share its bytes, with flags united. The CRC covers the image
//! of the highest generation of each store, in file order.
//!
//! **References**
//! 1. Mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2
//!    `Core/Debugger/CodeDataLogger.cpp`, `Core/Debugger/DebugTypes.h:52-62`
//! 2. The same commit, `Core/SNES/Debugger/SnesCodeDataLogger.h`

use std::collections::BTreeMap;

use serde_json::{Value, json};
use top_host_api::{
    CdlFlags,
    evidence::{EvidenceImage, ProducerId, StoreDescriptor, StoreId},
};

pub(crate) const SCHEMA: &str = "topemu.cdl-mesen/1";
const MAGIC: &[u8; 5] = b"CDLv2";
const HEADER: usize = MAGIC.len() + 4;
const CODE: u8 = 0x01;
const DATA: u8 = 0x02;

/// Everything one producer did to one byte through one mapping.
#[derive(Clone, Copy)]
pub(crate) struct Claim {
    pub producer: ProducerId,
    pub store: StoreId,
    pub start: u64,
    /// The claim carries a logical address and a mapping revision.
    pub mapped: bool,
    pub flags: CdlFlags,
    pub observations: u64,
}

/// Bytes `start..end` that one device read, whole. Expanding a sample ROM
/// into claims would cost many times its size.
#[derive(Clone, Copy)]
pub(crate) struct DeviceRead {
    pub producer: ProducerId,
    pub store: StoreId,
    pub start: u64,
    pub end: u64,
}

pub(crate) struct Projected {
    pub file: Vec<u8>,
    /// Layout, checksum, totals and losses. The caller adds the snapshot.
    pub report: Value,
}

struct Cell {
    flags: CdlFlags,
    producer: ProducerId,
    shared: bool,
}

/// Exact counts by (detail, unit), in report order. Zero is no loss.
#[derive(Default)]
pub(crate) struct Losses(BTreeMap<(&'static str, &'static str), u64>);

impl Losses {
    pub(crate) fn add(&mut self, detail: &'static str, unit: &'static str, count: u64) {
        if count != 0 {
            *self.0.entry((detail, unit)).or_default() += count;
        }
    }

    pub(crate) fn json(&self) -> Vec<Value> {
        self.0
            .iter()
            .map(|(&(detail, unit), count)| {
                json!({"detail":detail, "unit":unit, "count":count.to_string()})
            })
            .collect()
    }
}

const fn project_flags(flags: CdlFlags) -> u8 {
    let mut out = 0;
    if flags.intersects(CdlFlags::CODE.union(CdlFlags::OPERAND)) {
        out |= CODE;
    }
    if flags.intersects(CdlFlags::DATA_READ) {
        out |= DATA;
    }
    out
}

/// Set one bit for each reader in every byte it read, until the flags replace
/// them. Returns the readers in bit order.
fn mark_readers(
    file: &mut [u8],
    offsets: &BTreeMap<StoreId, usize>,
    reads: &[DeviceRead],
) -> Vec<ProducerId> {
    let mut readers = Vec::new();
    for read in reads {
        let known = readers.iter().position(|&id| id == read.producer);
        let bit = known.unwrap_or(readers.len());
        if known.is_none() {
            readers.push(read.producer);
        }
        let at = |byte: u64| {
            offsets[&read.store] + usize::try_from(byte).expect("bounded by image length")
        };
        for mark in &mut file[at(read.start)..at(read.end)] {
            *mark |= 1u8 << bit;
        }
    }
    readers
}

/// `stores` ascend by ID and `images` by (store, generation). Each claim and
/// read must name one of these stores and bytes inside its images. At most
/// eight devices can own the reads.
pub(crate) fn project(
    stores: &[StoreDescriptor],
    images: &[&EvidenceImage],
    claims: impl IntoIterator<Item = Claim>,
    reads: &[DeviceRead],
) -> Projected {
    let mut losses = Losses::default();
    let mut crc = crc32fast::Hasher::new();
    let mut file = vec![0; HEADER];
    let mut offsets = BTreeMap::new();
    let mut layout = Vec::new();
    for store in stores {
        let own: Vec<_> = images.iter().filter(|i| i.store == store.id).collect();
        let Some(last) = own.last() else {
            losses.add("store_image", "store", 1);
            continue;
        };
        let offset = file.len();
        offsets.insert(store.id, offset);
        crc.update(&last.bytes);
        file.resize(offset + last.bytes.len(), 0);
        losses.add("store", "store", 1);
        losses.add("generation", "image", own.len() as u64 - 1);
        layout.push(json!({
            "store":store.id.0, "offset":(offset - HEADER).to_string(),
            "byte_len":last.bytes.len().to_string(),
            "generations":own.iter().map(|i| i.generation.to_string()).collect::<Vec<_>>(),
            "crc_generation":last.generation.to_string(),
        }));
    }

    let mut cells = BTreeMap::<usize, Cell>::new();
    for claim in claims {
        losses.add("producer", "claim", 1);
        losses.add("logical", "claim", u64::from(claim.mapped));
        losses.add("observations", "observation", claim.observations);
        let start = usize::try_from(claim.start).expect("bounded by image length");
        let cell = cells.entry(offsets[&claim.store] + start).or_insert(Cell {
            flags: CdlFlags::NONE,
            producer: claim.producer,
            shared: false,
        });
        cell.flags |= claim.flags;
        cell.shared |= cell.producer != claim.producer;
    }

    let readers = mark_readers(&mut file, &offsets, reads);
    // A claim is one byte. Coverage keeps no read count, so no observation is lost.
    let claimed = reads.iter().map(|read| read.end - read.start).sum();
    losses.add("producer", "claim", claimed);

    let (mut code, mut data, mut both) = (0u64, 0u64, 0u64);
    let mut cells = cells.into_iter().peekable();
    for (at, byte) in file.iter_mut().enumerate().skip(HEADER) {
        let read_by = *byte;
        let mut cell = match cells.next_if(|&(next, _)| next == at) {
            Some((_, mut cell)) => {
                let own = readers.iter().position(|&id| id == cell.producer);
                cell.shared |= read_by & !own.map_or(0, |bit| 1u8 << bit) != 0;
                cell
            }
            None if read_by != 0 => Cell {
                flags: CdlFlags::NONE,
                producer: readers[read_by.trailing_zeros() as usize],
                shared: read_by.count_ones() > 1,
            },
            None => continue,
        };
        if read_by != 0 {
            cell.flags |= CdlFlags::DATA_READ;
        }
        let mark = project_flags(cell.flags);
        *byte = mark;
        code += u64::from(mark & CODE != 0);
        data += u64::from(mark & DATA != 0);
        both += u64::from(mark == CODE | DATA);
        let has = |flag| u64::from(cell.flags.intersects(flag));
        losses.add("operand", "byte", has(CdlFlags::OPERAND));
        losses.add("write", "byte", has(CdlFlags::DATA_WRITE));
        losses.add("modified_code", "byte", has(CdlFlags::MODIFIED_CODE));
        losses.add("shared_producers", "byte", u64::from(cell.shared));
        losses.add("unmarked", "byte", u64::from(mark == 0));
    }

    let crc = crc.finalize();
    file[..MAGIC.len()].copy_from_slice(MAGIC);
    file[MAGIC.len()..HEADER].copy_from_slice(&crc.to_le_bytes());
    let report = json!({
        "format": "CDLv2",
        "file_bytes": file.len().to_string(),
        "crc32": format!("{crc:08x}"),
        "layout": layout,
        "totals": {"code_bytes":code.to_string(), "data_bytes":data.to_string(),
            "code_and_data_bytes":both.to_string()},
        "never_set": ["jump_target", "sub_entry_point", "system_specific"],
        "losses": losses.json(),
    });
    Projected { file, report }
}
