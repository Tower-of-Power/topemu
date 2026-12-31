// SPDX-License-Identifier: MPL-2.0
//! Time per frame of the Metal renderer and of the software reference.
//!
//! ```text
//! cargo test --release -p top-gfx-metal --test speed -- --ignored --nocapture
//! ```

#![cfg(target_os = "macos")]

mod scenes;

use std::time::{Duration, Instant};

use scenes::{Rng, Scene};
use top_gfx_metal::MetalRenderer;

const FRAMES: usize = 21;

/// Median time of `draw`.
fn time(mut draw: impl FnMut()) -> Duration {
    draw();
    let mut times: Vec<Duration> = (0..FRAMES)
        .map(|_| {
            let start = Instant::now();
            draw();
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    times[FRAMES / 2]
}

#[test]
#[ignore = "a measurement, for a release build on a machine with a Metal device"]
fn time_per_frame() {
    let mut renderer = MetalRenderer::new().unwrap();
    println!(
        "{}, 640x480, median of {FRAMES} frames",
        renderer.device_name()
    );
    for layers in [1, 2, 4, 8] {
        let scene = Scene::crowded(&mut Rng::new(layers), layers);
        let snapshot = scene.snapshot();
        let mut expected = scene.memory.clone();
        let mut actual = scene.memory.clone();
        let software = time(|| top_pvr2::frame::render(&snapshot, &mut expected));
        let mut report = None;
        let metal = time(|| report = Some(renderer.render(&snapshot, &mut actual).unwrap()));
        assert!(expected == actual, "{layers} layers: the pictures differ");
        println!(
            "{layers} opaque and {layers} translucent layers: software {software:.2?}, Metal {metal:.2?}, {:?}",
            report.unwrap()
        );
    }
}
