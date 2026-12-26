// SPDX-License-Identifier: MPL-2.0
//! Picture packing regression for #2313. The same colour bars run from a
//! card or the Duo's firmware socket. This measures the ring with synthetic
//! video, without game-specific graphics or disc traffic.

use super::*;

fn colour_bars(len: usize) -> Vec<u8> {
    let mut image = vec![0; len];
    let program = [
        0xa9, 0xff, 0x53, 0x04, // Map I/O at $4000.
        0xa2, 0x00, // Start with colour zero.
        0xa9, 0x01, 0x8d, 0x03, 0x44, // Select border ($100).
        0x8e, 0x04, 0x44, // Write its low byte.
        0x9c, 0x03, 0x44, // Select backdrop ($000).
        0x8e, 0x04, 0x44, // Write the same colour.
        0xe8, 0x4c, 0x06, 0xe0, // Next colour, repeat.
    ];
    image[..program.len()].copy_from_slice(&program);
    // Reset maps MPR7 to bank zero, even for the 256 KiB Duo firmware.
    image[0x1ffe..0x2000].copy_from_slice(&0xe000u16.to_le_bytes());
    image
}

fn ten_seconds(mut session: PceSession) {
    // PlaybackConfig defaults, with the driver's whole-field rounding.
    const LIMIT: usize = 512 << 20;
    let fields = usize::try_from(10 * Grid::TICKS_PER_SECOND / Grid::FIELD).unwrap();
    session.set_viewport(PceViewport::FullRaster);
    assert!(session.configure_rewind(LIMIT, fields));
    let mut audio = Audio::default();
    let first = frame(&mut session, &mut audio);
    let pixels = session.retained_picture().unwrap().pixels.to_vec();
    // Both colours must have reached the raster from the palette loop.
    for colour in [0x00ff_0000_u32, 0x0000_00ff] {
        assert!(pixels.chunks_exact(4).any(|p| p == colour.to_ne_bytes()));
    }
    assert!(pixels.len() * fields > LIMIT);
    let hash = session.state_hash().unwrap();

    // Include both endpoints and forbid coarsening under memory pressure.
    // Finish each worker job before the next field to isolate storage costs.
    for index in 0..=fields {
        if index != 0 {
            assert!(frame(&mut session, &mut audio).complete);
        }
        let job = session.capture_rewind().unwrap().unwrap().keep_every_cut();
        if let Some(result) = job.compress() {
            assert!(session.accept_rewind(result));
        }
    }
    let (cuts, bytes, limited) = session.rewind_storage();
    assert_eq!(cuts, fields + 1, "{bytes} bytes, limited={limited}");
    assert!(
        !limited && bytes <= LIMIT,
        "{cuts} cuts, {bytes} bytes, limited={limited}"
    );
    assert_eq!(session.rewind_available(), fields);
    session.rewind(fields).unwrap();
    assert_eq!(session.state_hash().unwrap(), hash);
    let restored = session.retained_picture().unwrap();
    assert_eq!(*restored.field.unwrap(), first);
    assert_eq!(restored.pixels, pixels.as_slice());
}

#[test]
fn pc_engine_keeps_ten_seconds_of_rewind() {
    let profile = PceProfile::default();
    ten_seconds(PceSession::boot(profile, &colour_bars(8192), NonZeroU64::MIN).unwrap());
}

#[test]
fn supergrafx_keeps_ten_seconds_of_rewind() {
    let profile = PceProfile::supergrafx();
    ten_seconds(PceSession::boot(profile, &colour_bars(8192), NonZeroU64::MIN).unwrap());
}

#[test]
fn pc_engine_cd_keeps_ten_seconds_of_rewind() {
    ten_seconds(boot_duo(
        FirmwareRole::IntegratedSystem3,
        &colour_bars(0x4_0000),
    ));
}
