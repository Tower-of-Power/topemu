// SPDX-License-Identifier: MPL-2.0
//! Passive SM85CPU disassembly using `top-sm85`'s decode table.

use alloc::{format, string::String};

use top_core::gamecom::{
    Board,
    cpu::disasm::{Instruction, MAX_LENGTH},
};
use top_host_api::ListingLine;

pub(super) fn decode(pc: u16, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let mut buf = [0u8; MAX_LENGTH];
    let copy = bytes.len().min(MAX_LENGTH);
    buf[..copy].copy_from_slice(&bytes[..copy]);
    let inst = Instruction {
        address: pc,
        bytes: buf,
    };
    if !inst.is_established() || bytes.len() < usize::from(inst.length()) {
        return None;
    }
    Some(format!("{inst}"))
}

pub(super) fn row(board: &Board, pc: u16) -> (ListingLine, u8) {
    let bytes = [
        board.peek_fetch(pc, true),
        board.peek_fetch(pc.wrapping_add(1), false),
        board.peek_fetch(pc.wrapping_add(2), false),
        board.peek_fetch(pc.wrapping_add(3), false),
    ];
    let inst = Instruction { address: pc, bytes };
    let len = inst.length();
    let line = ListingLine {
        pc: u32::from(pc),
        bytes: bytes[..usize::from(len)].to_vec(),
        label: None,
        text: format!("{inst}"),
        target: None,
    };
    (line, len)
}
