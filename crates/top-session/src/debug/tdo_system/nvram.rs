// SPDX-License-Identifier: MPL-2.0
//! Bounded `LinkedMem` inspection from the layout in `top-machine-tdo/src/pbus.rs` §§6, 9.

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use top_core::{
    System,
    tdo::{Tdo, prelude::*},
};
use top_host_api::{TdoNvramBlock, TdoNvramFile, TdoNvramStatus, TdoNvramView};

use super::{be32, name};

const CAPACITY: usize = 32 * 1024;
const LABEL_LEN: usize = 0x84;
const HEADER_LEN: usize = 20;
const FILE_HEADER_LEN: usize = 64;
const ANCHOR: u32 = 0x855a_02b6;
const FREE: u32 = 0x7aa5_65bd;
const FILE: u32 = 0xbe4f_32a6;

/// Inspect the logical NVRAM image without going through the CPU bus.
#[must_use]
pub fn tdo_nvram_view(system: &System<Tdo>) -> TdoNvramView {
    parse_tdo_nvram(system.tdo_nvram())
}

/// Parse a logical 32 KiB `LinkedMem` image. A damaged ring retains the
/// validated prefix, with capacity figures withheld.
#[must_use]
pub fn parse_tdo_nvram(image: &[u8]) -> TdoNvramView {
    let formatted = image.starts_with(b"\x01ZZZZZ\x02");
    let mut view = TdoNvramView {
        status: if formatted {
            TdoNvramStatus::Corrupt
        } else {
            TdoNvramStatus::Unformatted
        },
        label: String::new(),
        free_bytes: None,
        used_bytes: None,
        anchor: None,
        free: Vec::new(),
        files: Vec::new(),
    };
    if formatted {
        if let Some(label) = image.get(0x28..0x48) {
            view.label = name(label);
        }
        if let Some(free) = walk(image, &mut view) {
            view.status = TdoNvramStatus::Valid;
            view.free_bytes = Some(free);
            view.used_bytes = Some(CAPACITY - free);
        }
    }
    view
}

fn walk(image: &[u8], view: &mut TdoNvramView) -> Option<usize> {
    if image.len() != CAPACITY || be32(image, 0x4c)? != 1 || offset(image, 0x50)? != CAPACITY {
        return None;
    }
    if be32(image, 0x5c)? != 1 || be32(image, 0x60)? != 0 {
        return None;
    }
    let anchor_at = offset(image, 0x64)?;
    let (anchor, bytes) = block(image, anchor_at)?;
    if anchor.bytes != HEADER_LEN || be32(bytes, 0)? != ANCHOR || offset(bytes, 16)? != HEADER_LEN {
        return None;
    }

    view.anchor = Some(anchor);
    let mut extents = BTreeMap::from([(anchor.offset, anchor.offset + anchor.bytes)]);
    let mut next = anchor.next;
    let mut previous = anchor.offset;
    let mut free_bytes = 0;
    for _ in 0..CAPACITY / HEADER_LEN {
        if next == anchor.offset {
            return (previous == anchor.previous && covers_volume(&extents)).then_some(free_bytes);
        }
        let (node, bytes) = block(image, next)?;
        let end = node.offset + node.bytes;
        if node.previous != previous || overlaps(&extents, next, end) {
            return None;
        }
        match (be32(bytes, 0)?, offset(bytes, 16)?) {
            (FREE, HEADER_LEN) => {
                view.free.push(node);
                free_bytes += node.bytes - HEADER_LEN;
            }
            (FILE, FILE_HEADER_LEN) => view.files.push(file(node, bytes)?),
            _ => return None,
        }
        extents.insert(next, end);
        previous = next;
        next = node.next;
    }
    None
}

fn overlaps(extents: &BTreeMap<usize, usize>, start: usize, end: usize) -> bool {
    extents
        .range(..end)
        .next_back()
        .is_some_and(|(_, &previous_end)| previous_end > start)
}

fn covers_volume(extents: &BTreeMap<usize, usize>) -> bool {
    extents.iter().try_fold(LABEL_LEN, |edge, (&start, &end)| {
        (edge == start).then_some(end)
    }) == Some(CAPACITY)
}

fn block(image: &[u8], at: usize) -> Option<(TdoNvramBlock, &[u8])> {
    if at < LABEL_LEN {
        return None;
    }
    let header = image.get(at..at.checked_add(HEADER_LEN)?)?;
    let len = offset(header, 12)?;
    if len < HEADER_LEN {
        return None;
    }
    Some((
        TdoNvramBlock {
            offset: at,
            bytes: len,
            next: offset(header, 4)?,
            previous: offset(header, 8)?,
        },
        image.get(at..at.checked_add(len)?)?,
    ))
}

fn file(node: TdoNvramBlock, bytes: &[u8]) -> Option<TdoNvramFile> {
    let payload = node.bytes.checked_sub(FILE_HEADER_LEN)?;
    let len = offset(bytes, 20)?;
    let file_name = name(bytes.get(32..FILE_HEADER_LEN)?);
    if len > payload || file_name.is_empty() {
        return None;
    }
    Some(TdoNvramFile {
        block: node,
        name: file_name,
        byte_len: len,
        data_offset: node.offset + FILE_HEADER_LEN,
    })
}

fn offset(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(be32(bytes, at)?).ok()
}
