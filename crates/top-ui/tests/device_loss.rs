// SPDX-License-Identifier: MPL-2.0
//! The painter's device-loss scene on the reference (frontend plan 8.1,
//! Q29). Each backend runs the same scene and compares with these passes.
use top_gfx::{reference::Reference, scenes::Loss};
use top_ui::scenes::painter_device_loss;

#[test]
fn painter_recovers_its_atlas_after_device_loss() {
    let passes = painter_device_loss(&mut Reference::default(), |r| {
        r.invalidate(Loss::Device);
    })
    .unwrap();
    // The page draws something, and the second page is not the first.
    let (pixels, _) = passes[0].as_chunks::<4>();
    assert!(pixels.iter().any(|p| *p != [0, 0, 0, 255]));
    assert_ne!(passes[0], passes[1]);
}
