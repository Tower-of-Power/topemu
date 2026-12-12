// SPDX-License-Identifier: MPL-2.0
use super::{Cursor, Z80};
use alloc::{
    format,
    string::{String, ToString},
};
use core::fmt::Write;

#[derive(Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
pub(super) enum Space {
    Base,
    CB,
    ED,
    DD,
    FD,
    DDCB,
    FDCB,
}
pub(super) struct ZForm {
    pub(super) name: &'static str,
    pub(super) text: &'static str,
    pub(super) next: Option<Space>,
}
pub(super) fn instruction(pc: u32, c: &mut Cursor<'_>) -> Option<(&'static str, String)> {
    let mut space = Space::Base;
    let mut displacement = None;
    let form = loop {
        let form = &Z80[space as usize][usize::from(c.byte()?)];
        let Some(next) = form.next else { break form };
        if matches!(next, Space::DDCB | Space::FDCB) {
            displacement = Some(c.byte()?);
        }
        space = next;
    };
    let mut text = form.text.to_string();
    if text.contains("+d") {
        let d = i8::from_ne_bytes([displacement.or_else(|| c.byte())?]);
        text = text.replace("+d", &format!("{d:+}"));
    }
    if text.contains("nn") {
        let n = u16::from_le_bytes([c.byte()?, c.byte()?]);
        text = text.replace("nn", &format!("${n:04X}"));
    } else if text.contains('n') {
        text = text.replace('n', &format!("${:02X}", c.byte()?));
    } else if text.ends_with('e') {
        let d = i8::from_ne_bytes([c.byte()?]);
        let end = pc.wrapping_add(u32::try_from(c.pos & 0xffff).ok()?);
        text.pop();
        write!(text, "${:04X}", c.relative(end, i32::from(d), 0xffff)).ok()?;
    }
    Some((form.name, text))
}

/// Decode bytes from a full 16-bit address space, including instructions
/// spanning its wrap and repeated index prefixes. Examining one full
/// revolution is enough to detect an unterminated prefix train.
pub fn read_instruction(pc: u16, mut read: impl FnMut(u16) -> u8) -> (alloc::vec::Vec<u8>, bool) {
    let mut bytes = alloc::vec::Vec::new();
    let mut addresses = (0..=u16::MAX).map(|offset| read(pc.wrapping_add(offset)));
    let mut end = 16;
    loop {
        bytes.extend(addresses.by_ref().take(end - bytes.len()));
        if let Some(row) = super::decode(super::Cpu::Z80, u32::from(pc), &bytes) {
            bytes.truncate(row.bytes.len());
            return (bytes, true);
        }
        if end == 65_536 {
            return (bytes, false);
        }
        end *= 2;
    }
}
