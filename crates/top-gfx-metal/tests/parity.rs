// SPDX-License-Identifier: MPL-2.0
//! The Metal renderer against the software reference, byte for byte.
//!
//! The tests need a Metal device. Without one they say so and pass. They also
//! pass on a device that rounds in another way, unless the probe offers it to
//! the player. With `TOP_REQUIRE_METAL` set, both cases fail
//! (`.github/workflows/metal.yml`).

#![cfg(target_os = "macos")]

mod scenes;

use scenes::{Rng, Scene};
use top_gfx::draw3d::{BackendKind, MetalProbe};
use top_gfx::pvr2::{CorpusFallbackStatus, run_pvr2_parity_corpus_on};
use top_gfx_metal::{MetalError, MetalRenderer, Refusal, SystemMetalProbe};

fn renderer() -> Option<MetalRenderer> {
    match MetalRenderer::new() {
        Ok(renderer) => Some(renderer),
        Err(error @ (MetalError::NoDevice | MetalError::Arithmetic))
            if !SystemMetalProbe.probe().available
                && std::env::var_os("TOP_REQUIRE_METAL").is_none() =>
        {
            eprintln!("skipped: {error}");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn every_corpus_scene_is_equal_and_drawn_by_the_device() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let report = run_pvr2_parity_corpus_on(|snapshot, memory| {
        let frame = renderer.render(snapshot, memory).unwrap();
        assert!(frame.tiles > 0);
        if frame.software_tiles == 0 {
            CorpusFallbackStatus::NativeGpu(BackendKind::Metal)
        } else {
            CorpusFallbackStatus::DirectSoftware
        }
    });
    println!("{}: {report}", renderer.device_name());
    assert_eq!(report.total_scenes(), 12);
    assert!(report.all_exact(), "{report}");
    assert_eq!(report.fallback_scenes(), 0, "{report}");
}

/// Compares `count` scenes from `build` and returns the tiles of all of them
/// with the ones that went back to the model.
fn compare(count: u32, build: impl Fn(&mut Rng) -> Scene) -> Option<[usize; 2]> {
    let mut renderer = renderer()?;
    let mut tiles = [0; 2];
    for seed in 1..=count {
        let scene = build(&mut Rng::new(seed));
        let snapshot = scene.snapshot();
        let mut expected = scene.memory.clone();
        top_pvr2::frame::render(&snapshot, &mut expected);
        let mut actual = scene.memory.clone();
        let report = renderer.render(&snapshot, &mut actual).unwrap();
        let different = expected.iter().zip(&actual).filter(|(a, b)| a != b).count();
        assert_eq!(different, 0, "seed {seed}: {different} bytes, {report:?}");
        assert_ne!(expected, scene.memory, "seed {seed} draws nothing");
        tiles[0] += report.tiles;
        tiles[1] += report.software_tiles;
    }
    println!("{} tiles, {} in software", tiles[0], tiles[1]);
    Some(tiles)
}

/// Polygons with sensible coordinates and random modes: all of them on the
/// device.
#[test]
fn generated_scenes_are_equal() {
    if let Some([tiles, software]) = compare(60, Scene::ordinary) {
        assert!(software * 50 < tiles, "{software} of {tiles} in software");
    }
}

/// Random words as parameters, so that infinities, numbers under the smallest
/// normal one and values that are not numbers go through every step.
#[test]
fn scenes_of_random_words_are_equal() {
    compare(60, Scene::hostile);
}

#[test]
fn a_refused_frame_leaves_the_memory_alone() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut scene = Scene::ordinary(&mut Rng::new(1));
    scene.registers.background_depth = 0x0000_0010;
    let mut memory = scene.memory.clone();
    let refusal = renderer.render(&scene.snapshot(), &mut memory);
    assert_eq!(refusal, Err(Refusal::BackgroundDepth));
    assert_eq!(memory, scene.memory);

    let mut short = vec![0; 1024];
    let refusal = renderer.render(&scene.snapshot(), &mut short);
    assert_eq!(refusal, Err(Refusal::Memory));
}
