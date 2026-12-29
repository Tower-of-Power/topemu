// SPDX-License-Identifier: MPL-2.0
//! Declared families in a tool: a runner, a sweep or a bench (ADR-0064 §2.5).
//!
//! A tool takes two arguments for them, `--family` with [`Family::key`] and
//! `--bios-dir` with the folder of the firmware files. It reads no settings of
//! a player: every console starts with the defaults of its family.

use std::path::Path;

use sha2::{Digest as _, Sha256};
use top_content::{Family, Profile};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, FrameRef, PcmBatch,
    PixelFormat, RunControl, RunOutcome, VideoOut,
};

use crate::{
    attachment::image_medium,
    config::Config,
    family,
    start::{Content, FamilyStart, Medium, StartError, StartRequest},
};

/// The family with this key, if it starts here.
///
/// # Errors
/// Says which keys there are.
pub fn family(key: &str) -> Result<Family, String> {
    Family::from_key(key)
        .filter(|&family| family::starting(family).is_some())
        .ok_or_else(|| {
            let keys: Vec<_> = families().map(Family::key).collect();
            format!("{key:?} is none of the families {}", keys.join(", "))
        })
}

/// The families that a tool can start.
pub fn families() -> impl Iterator<Item = Family> {
    let rows = family::FAMILIES.iter().map(|&(family, _)| family);
    rows.filter(|&family| family::starting(family).is_some())
}

/// The content of a console started from the menu with no medium (ADR-0066 B8).
///
/// # Panics
/// If the library has no system for the family.
#[must_use]
pub fn empty_console(family: Family) -> Content {
    let profile = Profile::from_key(family.system().info().key).expect("a system of the library");
    Content::new(profile, [])
}

/// The content of an entry that is one cartridge.
///
/// # Panics
/// If the library has no system for the family.
#[must_use]
pub fn cartridge(family: Family, image: &[u8]) -> Content {
    const ROLE: &str = "cartridge";
    let profile = Profile::from_key(family.system().info().key).expect("a system of the library");
    let medium = Medium::Bytes(image.into());
    Content::new(profile, [(image_medium(ROLE, image), medium)])
}

/// Prepare a console with a cartridge and the firmware of a folder.
///
/// # Errors
/// Says what keeps the cartridge from starting. The text for a missing image
/// has "needs firmware" and the slot.
pub fn prepare(
    family: Family,
    image: &[u8],
    firmware: &Path,
) -> Result<Box<dyn FamilyStart>, StartError> {
    prepare_with_config(family, image, firmware, &Config::default(), "")
}

/// Prepare a cartridge with settings supplied by the calling host, including
/// its optional ADR-0077 files. Ordinary command-line runs use [`prepare`].
///
/// # Errors
/// Reports the same launch errors as [`prepare`].
pub fn prepare_with_config(
    family: Family,
    image: &[u8],
    firmware: &Path,
    config: &Config,
    key: &str,
) -> Result<Box<dyn FamilyStart>, StartError> {
    let runtime = family::starting(family)
        .ok_or_else(|| StartError::Start(std::io::ErrorKind::Unsupported.into()))?;
    runtime.prepare(&StartRequest {
        config,
        key,
        content: &cartridge(family, image),
        firmware,
    })
}

/// What a frame gave. A digest is SHA-256: of the size, the format and the rows
/// of the picture, and of the sound's frames.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// The digest of the picture on the screen, once there was one.
    pub picture: Option<[u8; 32]>,
    /// Whether that picture has more than one colour.
    pub visible: bool,
    pub sound: [u8; 32],
    /// The loudest sample.
    pub peak: u16,
}

/// Run to the end of the next frame. `last` is what the frame before gave: the
/// session may say that its picture still stands.
///
/// # Errors
/// Says why the machine stopped.
pub fn run_frame(session: &mut dyn CoreSession, last: &Frame) -> Result<Frame, String> {
    let mut audio = Sound::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut NoEffects,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    if let RunOutcome::Stopped(reason) = session.run_frame(control, &mut out) {
        return Err(format!("The machine stopped at {}", reason.cut.edge));
    }
    let picture = match out.video {
        VideoOut::Software(frame) => look(&frame),
        VideoOut::None | VideoOut::Duplicate => *last,
        VideoOut::Hardware(_) => return Err("The picture is not in memory".into()),
    };
    Ok(Frame {
        sound: audio.digest.finalize().into(),
        peak: audio.peak,
        ..picture
    })
}

fn look(frame: &FrameRef<'_>) -> Frame {
    let mut digest = Sha256::new();
    digest.update(frame.width.to_le_bytes());
    digest.update(frame.height.to_le_bytes());
    digest.update((frame.format as u32).to_le_bytes());
    let size = match frame.format {
        PixelFormat::Rgb1555 | PixelFormat::Rgb565 => 2,
        PixelFormat::Xrgb8888 => 4,
    };
    let row = frame.width as usize * size;
    let mut first = None;
    let mut visible = false;
    let rows = frame.pixels.chunks(frame.pitch.max(1) as usize);
    for line in rows.take(frame.height as usize) {
        let line = &line[..row.min(line.len())];
        digest.update(line);
        // The top byte of a word of four has no colour.
        let colours = line.chunks_exact(size).map(|pixel| &pixel[..size.min(3)]);
        for colour in colours {
            visible |= *first.get_or_insert(colour) != colour;
        }
    }
    Frame {
        width: frame.width,
        height: frame.height,
        picture: Some(digest.finalize().into()),
        visible,
        ..Frame::default()
    }
}

#[derive(Default)]
struct Sound {
    digest: Sha256,
    peak: u16,
}

impl AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        for sample in batch.frames.iter().flatten() {
            self.digest.update(sample.to_le_bytes());
            self.peak = self.peak.max(sample.unsigned_abs());
        }
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

/// The first eight bytes of a digest.
#[must_use]
pub fn short(digest: &[u8; 32]) -> u64 {
    u64::from_be_bytes(std::array::from_fn(|place| digest[place]))
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_host_api::Ratio;

    use super::*;

    /// Every family that starts names the firmware it has not, or starts
    /// without any. It never fails as unsupported.
    #[test]
    fn a_family_without_its_firmware_names_the_slot() {
        let folder = tempfile::tempdir().unwrap();
        for family in families() {
            assert_eq!(super::family(family.key()), Ok(family));
            if family == Family::Tvboy {
                // A tool has no processor override. An unlisted program
                // needs a board choice before it can request a mask.
                let error = prepare(family, &[0xa1; 4096], folder.path()).err();
                assert!(matches!(error, Some(StartError::Content(_))));
                continue;
            }
            if family == Family::CpsChanger {
                // A descriptor without the rest of the set needs game ROMs, never firmware.
                let error = prepare(family, b"sfzch", folder.path())
                    .err()
                    .expect("missing sockets");
                assert!(matches!(error, StartError::Content(_)));
                continue;
            }
            if family == Family::Wswan {
                let mut image = vec![0; 0x1_0000];
                image[0xfff0] = 0xf4; // HLT at the reset vector
                let start = prepare(family, &image, folder.path()).unwrap();
                let mut session = start.session().unwrap();
                let frame = run_frame(session.as_mut(), &Frame::default()).unwrap();
                assert_eq!((frame.width, frame.height), (224, 144));
                continue;
            }
            if family == Family::Arcade {
                let start = prepare(family, top_content::arcade::MARKER, folder.path()).unwrap();
                let mut session = start.session().unwrap();
                let frame = run_frame(session.as_mut(), &Frame::default()).unwrap();
                assert!(frame.visible && frame.peak > 0);
                continue;
            }
            // A synthetic cartridge accepted by the firmware-dependent families.
            let image = vec![0xa1; 0x8000];
            let image = if family == Family::Odyssey2 {
                &image[..0x800]
            } else {
                &image[..]
            };
            let error = if family == Family::Saturn {
                family::starting(family)
                    .unwrap()
                    .prepare(&StartRequest {
                        content: &empty_console(family),
                        firmware: folder.path(),
                        config: &Config::default(),
                        key: &crate::content_key::empty_console(family),
                    })
                    .err()
            } else {
                prepare(family, image, folder.path()).err()
            };
            let error = error.expect("no firmware is here").to_string();
            assert!(
                error.contains("needs firmware")
                    || (error.contains("firmware,") && error.contains("missing")),
                "{family:?}: {error}"
            );
            assert!(error.contains("SHA-1"), "{family:?}: {error}");
        }
        assert!(super::family("md").unwrap_err().contains("gamecom"));
    }

    #[test]
    fn a_picture_of_one_colour_is_not_visible() {
        let frame = |pixels| FrameRef {
            pixels,
            width: 2,
            height: 1,
            pitch: 12,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 4,
                denominator: NonZeroU64::new(3).unwrap(),
            },
            field: None,
        };
        // The top bytes and the end of the row are no part of the picture.
        let plain = look(&frame(&[1, 2, 3, 0, 1, 2, 3, 9, 7, 7, 7, 7]));
        assert!(!plain.visible);
        let other_end = look(&frame(&[1, 2, 3, 0, 1, 2, 3, 9, 8, 8, 8, 8]));
        assert_eq!(plain, other_end);
        let two = look(&frame(&[1, 2, 3, 0, 1, 2, 4, 9, 7, 7, 7, 7]));
        assert!(two.visible);
        assert_ne!(plain.picture, two.picture);
    }
}
