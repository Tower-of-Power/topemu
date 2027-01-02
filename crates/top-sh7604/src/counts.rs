// SPDX-License-Identifier: MPL-2.0
//! Measurement only: why stretches end.
#![allow(missing_docs)]
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub const NAMES: [&str; 44] = [
    "issues", "no_level", "no_area", "no_dma", "no_irq", "no_limit", "stretches", "clocks",
    "end_limit", "end_fetch", "end_load", "end_store", "end_other", "cache_off", "retired",
    "engine_asked", "engine_zero", "engine_retired", "engine_clocks", "lim_irq", "lim_cut",
    "lim_peer", "short", "waits", "mac",
    "a_sys", "a_comm", "a_pwm", "a_vdp", "a_pal", "a_cart", "a_fb", "a_sdram", "a_chip",
    "a_array", "a_boot", "a_other", "turns", "turn_retired", "x", "x", "x", "x", "x",
];
pub static COUNTS: [[AtomicU64; 44]; 2] = [const { [const { AtomicU64::new(0) }; 44] }; 2];

pub fn add(cpu: usize, i: usize, n: u64) {
    let c = &COUNTS[cpu & 1][i];
    c.store(c.load(Relaxed) + n, Relaxed);
}

pub fn area(a: u32) -> usize {
    let p = a & 0x1fff_ffff;
    match (a >> 29, p) {
        (7, _) => 33,
        (2..=6, _) => 34,
        (_, 0x4020..=0x402f) => 26,
        (_, 0x4030..=0x403f) => 27,
        (_, 0x4000..=0x40ff) => 25,
        (_, 0x4100..=0x41ff) => 28,
        (_, 0x4200..=0x43ff) => 29,
        (_, 0..=0x3fff) => 35,
        (_, 0x0200_0000..=0x023f_ffff) => 30,
        (_, 0x0400_0000..=0x0403_ffff) => 31,
        (_, 0x0600_0000..=0x0603_ffff) => 32,
        _ => 36,
    }
}
