// SPDX-License-Identifier: MPL-2.0
//! Measurement only: what stretches and the engine do, and their host price.
#![allow(missing_docs)]
extern crate std;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;

pub const LEN: usize = 56;
pub static COUNTS: [[AtomicU64; LEN]; 2] = [const { [const { AtomicU64::new(0) }; LEN] }; 2];
/// The CPU that runs, and whether its stretch is a sample.
pub static CPU: AtomicUsize = AtomicUsize::new(0);
pub static SAMPLE: AtomicBool = AtomicBool::new(false);
/// Reads the host instructions of this thread.
pub static CLOCK: OnceLock<fn() -> u64> = OnceLock::new();

pub fn clock() -> u64 {
    CLOCK.get().map_or(0, |f| f())
}

pub fn add(i: usize, n: u64) {
    let c = &COUNTS[CPU.load(Relaxed)][i];
    c.store(c.load(Relaxed) + n, Relaxed);
}

pub fn get(i: usize) -> u64 {
    COUNTS[CPU.load(Relaxed)][i].load(Relaxed)
}

/// Prints the totals so far, one line for each CPU.
pub fn print(field: u64) {
    for (cpu, row) in COUNTS.iter().enumerate() {
        std::print!("K {field} {cpu}");
        for n in row {
            std::print!(" {}", n.load(Relaxed));
        }
        std::println!();
    }
}

/// Where an access that a region could not do goes: 40..=51.
pub fn area(a: u32) -> usize {
    let p = a & 0x1fff_ffff;
    match (a >> 29, p) {
        (7, _) => 40,
        (2..=6, _) => 41,
        (_, 0x4020..=0x402f) => 42,
        (_, 0x4030..=0x403f) => 43,
        (_, 0x4000..=0x40ff) => 44,
        (_, 0x4100..=0x41ff) => 45,
        (_, 0x4200..=0x43ff) => 46,
        (_, 0..=0x3fff) => 47,
        (_, 0x0200_0000..=0x023f_ffff) => 48,
        (_, 0x0400_0000..=0x0403_ffff) => 49,
        (_, 0x0600_0000..=0x0603_ffff) => 50,
        _ => 51,
    }
}
