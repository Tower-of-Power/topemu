// SPDX-License-Identifier: MPL-2.0
//! What a batch of render jobs costs, and from what size a split pays
//! (ADR-0068 §7.1, item 9). Run it in a release build.
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use top_core::work::{Job, Serial, Workers};

fn work(units: u64) {
    let mut value = units;
    for number in 0..units {
        value = black_box(
            value
                .wrapping_mul(0xD134_2543_DE82_EF95)
                .wrapping_add(number),
        );
    }
    black_box(value);
}

/// Microseconds of a batch that one in ten, half and nine in ten stay under.
fn measure(workers: &dyn Workers, count: usize, units: u64) -> [f64; 3] {
    let mut times = Vec::new();
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(400) {
        let mut jobs: Vec<_> = (0..count).map(|_| move || work(units)).collect();
        let mut jobs: Vec<&mut Job<'_>> = jobs.iter_mut().map(|job| job as _).collect();
        let batch = Instant::now();
        workers.run(&mut jobs);
        times.push(batch.elapsed().as_secs_f64() * 1e6);
        // A machine does other work between two batches, so helpers sleep.
        std::thread::sleep(Duration::from_micros(300));
    }
    times.sort_by(f64::total_cmp);
    [1, 5, 9].map(|tenth| times[times.len() * tenth / 10])
}

fn main() {
    const UNITS: u32 = 20_000_000;
    let start = Instant::now();
    work(UNITS.into());
    let nanos = start.elapsed().as_nanos().max(1);
    let units = |micros: u64| u64::try_from(u128::from(UNITS) * u128::from(micros) * 1000 / nanos);
    let pool = top_runtime::render_pool();
    println!(
        "width {}; microseconds of a batch: 10 %, 50 %, 90 %",
        pool.width()
    );
    for count in [2, 4, 8] {
        for micros in [0, 5, 20, 50, 100, 300, 1000] {
            let units = units(micros).unwrap_or(u64::MAX);
            let [serial, drawn] = [&Serial, pool].map(|workers| measure(workers, count, units));
            println!("{count} jobs of {micros:4}: in place {serial:7.1?}, pool {drawn:7.1?}");
        }
    }
}
