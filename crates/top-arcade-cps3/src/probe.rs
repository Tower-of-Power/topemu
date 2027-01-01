// SPDX-License-Identifier: MPL-2.0
//! Throwaway: event trace of two board loops. Not for main.
#![allow(warnings)]
use crate::{Board, Event};
use std::{
    env, format,
    fs::{File, OpenOptions, read_to_string},
    io::{BufWriter, Write},
    string::String,
    sync::{LazyLock, Mutex},
};

static DIR: LazyLock<Option<String>> = LazyLock::new(|| env::var("CPS3_TRACE").ok());
/// `ref` and `old` visit every tick. `old` also settles the clocks inside a
/// timer write, as the loop before #5321 did.
pub static REFERENCE: LazyLock<bool> =
    LazyLock::new(|| env::var("CPS3_LOOP").is_ok_and(|v| v == "ref" || v == "old"));
pub static OLD: LazyLock<bool> =
    LazyLock::new(|| env::var("CPS3_LOOP").is_ok_and(|v| v == "old"));
/// Host interval in ticks: `CPS3_CHUNK`.
pub static CHUNK: LazyLock<u64> = LazyLock::new(|| {
    env::var("CPS3_CHUNK").map_or(u64::MAX, |v| v.parse().unwrap())
});
/// Parts in use: 1 whole accesses, 2 one run for each visit. `CPS3_PART`.
pub static PART: LazyLock<u8> =
    LazyLock::new(|| env::var("CPS3_PART").map_or(3, |v| v.parse().unwrap()));
static OUT: LazyLock<Mutex<Option<BufWriter<File>>>> = LazyLock::new(|| {
    Mutex::new(DIR.as_ref().map(|d| {
        let file = OpenOptions::new().create(true).append(true).open(format!("{d}/log"));
        BufWriter::with_capacity(1 << 20, file.unwrap())
    }))
});
static WINDOW: Mutex<[u64; 2]> = Mutex::new([u64::MAX, 0]);

fn line(text: &str) {
    if let Some(out) = OUT.lock().unwrap().as_mut() {
        writeln!(out, "{text}").unwrap();
    }
}

pub fn begin() {
    let Some(dir) = DIR.as_ref() else { return };
    let mut window = [u64::MAX, 0];
    if let Ok(text) = read_to_string(format!("{dir}/window")) {
        for (to, word) in window.iter_mut().zip(text.split_whitespace()) {
            *to = word.parse().unwrap();
        }
    }
    *WINDOW.lock().unwrap() = window;
}

pub fn end() {
    if let Some(out) = OUT.lock().unwrap().as_mut() {
        out.flush().unwrap();
    }
}

pub fn event(at: u64, event: Event) {
    if DIR.is_some() && !matches!(event, Event::Strobe { .. } | Event::Irq(_)) {
        line(&format!("{at} {event:?}"));
    }
}

/// An event of the bus, with the processor behind it.
pub fn bus(board: &Board, what: &str) {
    if DIR.is_none() {
        return;
    }
    let s = board.cpu.state();
    let sum = s.regs.r.iter().fold(0_u32, |a, r| a.rotate_left(5) ^ r);
    line(&format!(
        "{} {what} now {} pc {:08x} sr {:03x} r {sum:08x} free {} mac {:08x}{:08x}",
        board.regs.tick, s.now, s.regs.pc, s.regs.sr, board.regs.free, s.regs.mach, s.regs.macl,
    ));
}

/// Everything at a visited edge, in the window only.
pub fn visit(board: &Board, what: &str) {
    if DIR.is_none() {
        return;
    }
    let at = board.regs.tick;
    let [from, to] = *WINDOW.lock().unwrap();
    if at < from || at > to {
        return;
    }
    line(&format!(
        "#{what} {at} free {} area {} irqs {} irl {} {} slots {:?} dma {} {} {} pend {:?} cpu {:?}",
        board.regs.free,
        board.regs.area,
        board.regs.irqs,
        board.regs.irl_since,
        board.regs.irl_id,
        board.regs.slots,
        board.video.busy(),
        board.video.waiting(),
        board.video.deadline(),
        board.cpu.state().pending_transfers(),
        board.cpu.state(),
    ));
}
