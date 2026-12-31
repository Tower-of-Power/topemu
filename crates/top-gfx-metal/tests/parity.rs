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
use top_gfx_metal::{MAX_SCALE, MetalError, MetalRenderer, Refusal, SystemMetalProbe};
use top_pvr2::renderer::{Declined, FrameRenderer, Job};
use top_pvr2::scene::{Registers, Snapshot, SubPixel};
use top_pvr2::series::{Canvas, Series};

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

/// The renderer as the machine gets it.
fn lent() -> Option<Box<dyn FrameRenderer>> {
    renderer()?;
    Some(top_gfx_metal::open().unwrap())
}

/// What the software reference stores, call by call.
fn stores(snapshot: &Snapshot<'_>) -> Vec<(usize, Vec<u8>)> {
    let mut stores = Vec::new();
    let mut series = Series::for_snapshot(snapshot);
    let mut canvas = [Canvas::default()];
    while !series.deal(snapshot, &mut canvas).is_empty() {
        canvas[0].draw(snapshot);
        series.collect_with(snapshot, &mut canvas, &mut |at, bytes| {
            stores.push((at, bytes.to_vec()));
        });
    }
    stores
}

/// Also with tiles that go back to the model in between.
#[test]
fn a_machine_gets_the_stores_of_the_model_in_their_order() {
    let Some(renderer) = lent() else {
        return;
    };
    assert!(!renderer.name().is_empty());
    let mut software = 0;
    for (seed, build) in [
        (1, Scene::ordinary as fn(&mut Rng) -> Scene),
        (2, Scene::hostile),
    ] {
        let scene = build(&mut Rng::new(seed));
        let snapshot = scene.snapshot();
        let mut actual = Vec::new();
        let drawn = renderer
            .render(&snapshot, &mut |at, bytes| {
                actual.push((at, bytes.to_vec()));
            })
            .unwrap();
        assert!(drawn.tiles > 0);
        software += drawn.software_tiles;
        assert!(actual == stores(&snapshot), "seed {seed}");
    }
    assert!(software > 0, "no tile went back to the model");
}

#[test]
fn a_declined_frame_stores_nothing_and_the_next_one_is_drawn() {
    let Some(renderer) = lent() else {
        return;
    };
    let mut scene = Scene::ordinary(&mut Rng::new(1));
    let depth = core::mem::replace(&mut scene.registers.background_depth, 0x0000_0010);
    let declined = renderer.render(&scene.snapshot(), &mut |_, _| panic!("a store"));
    assert_eq!(declined, Err(Declined::Frame));
    scene.registers.background_depth = depth;
    let mut count = 0;
    let drawn = renderer.render(&scene.snapshot(), &mut |_, _| count += 1);
    assert!(drawn.is_ok() && count > 0);
}

/// Runs each job on a thread of its own.
fn on_threads(jobs: &mut [&mut Job<'_>]) {
    std::thread::scope(|scope| {
        for job in jobs {
            scope.spawn(job);
        }
    });
}

/// Compares the parts of `count` scenes from `build` at each scale with the
/// model, over the whole memory. Returns how many tiles the model drew.
fn compare_parts(count: u32, build: impl Fn(&mut Rng) -> Scene) -> Option<usize> {
    let mut renderer = renderer()?;
    let mut software = 0;
    for scale in 1..=MAX_SCALE {
        for seed in 1..=count {
            let scene = build(&mut Rng::new(100 * scale + seed));
            let snapshot = scene.snapshot();
            let mut parts = vec![scene.memory.clone(); (scale * scale) as usize];
            software += renderer
                .render_parts(&snapshot, scale, &mut parts, &on_threads)
                .unwrap();
            let mut different = 0;
            for (part, (sub_pixel, actual)) in SubPixel::all(scale).zip(&parts).enumerate() {
                let snapshot = Snapshot {
                    registers: Registers {
                        sub_pixel,
                        ..snapshot.registers
                    },
                    ..snapshot
                };
                let mut expected = scene.memory.clone();
                top_pvr2::frame::render(&snapshot, &mut expected);
                assert!(
                    expected == *actual,
                    "scale {scale}, seed {seed}, part {part}"
                );
                different += usize::from(*actual != parts[0]);
            }
            assert!(scale == 1 || different > 0, "all parts are the same");
        }
    }
    println!("{software} tiles in software");
    Some(software)
}

#[test]
fn the_parts_of_generated_scenes_are_equal() {
    compare_parts(4, Scene::ordinary);
}

/// Also when the model draws some tiles again.
#[test]
fn the_parts_of_random_words_are_equal() {
    if let Some(software) = compare_parts(4, Scene::hostile) {
        assert!(software > 0, "no tile went back to the model");
    }
}

#[test]
fn refused_parts_leave_the_memories_alone() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut scene = Scene::ordinary(&mut Rng::new(1));
    let before = vec![scene.memory.clone(); 4];
    let mut memories = before.clone();
    let mut refusal = |scene: &Scene, scale, memories: &mut [Vec<u8>]| {
        renderer
            .render_parts(&scene.snapshot(), scale, memories, &on_threads)
            .err()
    };
    for scale in [0, MAX_SCALE + 1] {
        assert_eq!(refusal(&scene, scale, &mut memories), Some(Refusal::Scale));
    }
    let short = refusal(&scene, 2, &mut memories[..3]);
    assert_eq!(short, Some(Refusal::Memory));
    scene.registers.background_depth = 0x0000_0010;
    let depth = refusal(&scene, 2, &mut memories);
    assert_eq!(depth, Some(Refusal::BackgroundDepth));
    assert!(memories == before);
}

/// The buffer for the pictures grows with the region array, which the program
/// writes.
#[test]
fn a_region_array_without_an_end_is_declined_before_any_buffer_grows() {
    let Some(renderer) = lent() else {
        return;
    };
    let mut scene = Scene::ordinary(&mut Rng::new(1));
    scene.flood();
    let declined = renderer.render(&scene.snapshot(), &mut |_, _| panic!("a store"));
    assert_eq!(declined, Err(Declined::Frame));
    let scene = Scene::ordinary(&mut Rng::new(1));
    assert!(renderer.render(&scene.snapshot(), &mut |_, _| ()).is_ok());
}
