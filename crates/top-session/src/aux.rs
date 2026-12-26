// SPDX-License-Identifier: MPL-2.0
//! Integer presentation and session-side [`AuxTap`] adapter for docked
//! auxiliary-screen parts (ADR-0078 §§6–7).
//!
//! Nothing here is machine state or serialized into savestates. Mounting
//! rotation ([`AuxRotation`]) and monochrome/greyscale colours
//! ([`AuxMonoPalette`]) are pure final presentation (ADR-0005 §8).

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::av::{AuxAspect, AuxAudioBuffer, AuxPixelFormat, AuxRotation, AuxScreenRef};
use top_host_api::{
    AuxAudioSink, AuxDeclarationError, AuxPicture, AuxSurfaceInfo, AuxTap, AuxView, DevicePath,
    FrameRef, PixelFormat, Ratio,
};

/// Final-presentation colours for monochrome and greyscale auxiliary screens
/// (ADR-0078 §3). Never enters machine state or canonical digests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuxMonoPalette {
    /// RGB888 colour of an unlit / light dot (`0`).
    pub off: [u8; 3],
    /// RGB888 colour of a lit / dark dot (`1` for `Mono`, `255` for `Gray8`).
    pub on: [u8; 3],
}

impl AuxMonoPalette {
    /// Reflective silver-green LCD look (Dreamcast VMU / `PocketStation`).
    pub const LCD_PAPER: Self = Self {
        off: [0xc8, 0xd4, 0xb8],
        on: [0x1c, 0x24, 0x18],
    };

    /// Pure white background and black ink.
    pub const HIGH_CONTRAST: Self = Self {
        off: [0xff, 0xff, 0xff],
        on: [0x00, 0x00, 0x00],
    };

    /// Linear integer blend between [`Self::off`] (`level = 0`) and
    /// [`Self::on`] (`level = 255`).
    #[must_use]
    pub const fn shade(self, level: u8) -> [u8; 3] {
        const fn mix(off: u8, on: u8, level: u8) -> u8 {
            let inv = (255 - level) as u16;
            let num = (off as u16) * inv + (on as u16) * (level as u16) + 127;
            // `num <= 255 * 255 + 127 = 65_152`, so `num / 255 <= 255`.
            (num / 255).to_le_bytes()[0]
        }
        [
            mix(self.off[0], self.on[0], level),
            mix(self.off[1], self.on[1], level),
            mix(self.off[2], self.on[2], level),
        ]
    }
}

impl Default for AuxMonoPalette {
    fn default() -> Self {
        Self::LCD_PAPER
    }
}

const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let rem = a % b;
        a = b;
        b = rem;
    }
    a
}

fn display_aspect(width: u16, height: u16, pixel_aspect: AuxAspect) -> Ratio {
    let num = u64::from(width) * u64::from(pixel_aspect.width.get());
    let den = u64::from(height) * u64::from(pixel_aspect.height.get());
    let div = gcd(num, den);
    Ratio {
        numerator: num / div,
        denominator: NonZeroU64::new(den / div).unwrap_or(NonZeroU64::MIN),
    }
}

/// Retains one docked part's latest canonical screen, renders its rotated
/// `Xrgb8888` presentation buffer, and enforces the by-construction
/// [`AuxView::unchanged`] rule (ADR-0063 §12.4, ADR-0078 §6).
pub struct AuxSurfacePresenter {
    info: AuxSurfaceInfo,
    palette: AuxMonoPalette,
    canonical_pixels: Vec<u8>,
    powered: bool,
    icons: u32,
    has_snapshot: bool,
    xrgb: Vec<u8>,
    revision: u64,
    handed_out: Option<u64>,
}

impl AuxSurfacePresenter {
    /// Allocate presentation storage for `info`.
    ///
    /// # Errors
    /// Returns an [`AuxDeclarationError`] if `info` is invalid or its pixel
    /// buffers do not fit in memory addressing limits.
    pub fn new(info: AuxSurfaceInfo, palette: AuxMonoPalette) -> Result<Self, AuxDeclarationError> {
        info.validate()?;
        let canonical_len = info
            .screen
            .pixel_bytes()
            .ok_or(AuxDeclarationError::Screen)?;
        let (dst_w, dst_h) = info.screen.rotated_size();
        let xrgb_len = usize::from(dst_w)
            .checked_mul(usize::from(dst_h))
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or(AuxDeclarationError::Screen)?;
        Ok(Self {
            info,
            palette,
            canonical_pixels: vec![0; canonical_len],
            powered: false,
            icons: 0,
            has_snapshot: false,
            xrgb: vec![0; xrgb_len],
            revision: 0,
            handed_out: None,
        })
    }

    #[must_use]
    pub const fn info(&self) -> &AuxSurfaceInfo {
        &self.info
    }

    #[must_use]
    pub const fn palette(&self) -> AuxMonoPalette {
        self.palette
    }

    /// Change the presentation palette immediately (including while paused)
    /// without altering canonical pixels or digests.
    pub fn set_palette(&mut self, palette: AuxMonoPalette) {
        if self.palette == palette {
            return;
        }
        self.palette = palette;
        if self.has_snapshot && self.powered {
            self.render_xrgb();
        }
        self.handed_out = None;
    }

    /// Forget what was last acknowledged by the presenter. Call after
    /// power-on, reset, state load, rewind, or a hot-plug change so
    /// [`AuxView::unchanged`] becomes `false`.
    pub const fn invalidate_handout(&mut self) {
        self.handed_out = None;
    }

    /// Record that a discarded speculative run-ahead pass mutated this part's
    /// display, so the host may hold a picture from the discarded branch
    /// (ADR-0063 §12.4).
    pub const fn note_speculative_mutation(&mut self) {
        self.handed_out = None;
    }

    /// Commit a new canonical snapshot from the machine at the current cut.
    ///
    /// Always ingests the validated pixels, power state and icon bitmask,
    /// re-renders the presentation buffer when powered, advances the revision
    /// counter and clears the handout tracker. If the machine proved by
    /// construction that nothing on this part's display changed on a cut, omit
    /// calling `commit` so [`AuxView::unchanged`] remains `true` after
    /// [`Self::mark_presented`].
    ///
    /// Returns `false` and leaves the presenter unchanged if `screen` does not
    /// match `self.info` or fails canonical validation.
    #[must_use]
    pub fn commit(&mut self, screen: AuxScreenRef<'_>) -> bool {
        if screen.path != self.info.path || screen.desc != self.info.screen || !screen.is_valid() {
            return false;
        }
        self.canonical_pixels.copy_from_slice(screen.pixels);
        self.powered = screen.powered;
        self.icons = screen.icons;
        self.has_snapshot = true;
        if self.powered {
            self.render_xrgb();
        }
        self.revision = self.revision.wrapping_add(1);
        self.handed_out = None;
        true
    }

    /// Record that the host presenter has uploaded or displayed the current
    /// powered view.
    pub const fn mark_presented(&mut self) {
        self.handed_out = if self.has_snapshot && self.powered {
            Some(self.revision)
        } else {
            None
        };
    }

    /// Borrow a read-only view of the current cut without mutating the
    /// presentation tracker.
    #[must_use]
    pub fn view(&self) -> AuxView<'_> {
        let canonical = self.has_snapshot.then_some(AuxScreenRef {
            path: self.info.path,
            desc: self.info.screen,
            powered: self.powered,
            icons: self.icons,
            pixels: &self.canonical_pixels,
        });
        let (picture, unchanged) = if !self.has_snapshot || !self.powered {
            (AuxPicture::Off, false)
        } else {
            let (width_u16, height_u16) = self.info.screen.rotated_size();
            let width = u32::from(width_u16);
            let height = u32::from(height_u16);
            let frame = FrameRef {
                pixels: &self.xrgb,
                width,
                height,
                pitch: width * 4,
                format: PixelFormat::Xrgb8888,
                aspect: display_aspect(width_u16, height_u16, self.info.screen.rotated_aspect()),
                field: None,
            };
            (
                AuxPicture::Software(frame),
                self.handed_out == Some(self.revision),
            )
        };
        AuxView {
            info: self.info,
            icons: self.icons,
            picture,
            unchanged,
            canonical,
        }
    }

    fn render_xrgb(&mut self) {
        let desc = self.info.screen;
        let src_w = usize::from(desc.width);
        let src_h = usize::from(desc.height);
        let (dst_w_u16, _) = desc.rotated_size();
        let dst_w = usize::from(dst_w_u16);
        let palette = self.palette;

        for sy in 0..src_h {
            for sx in 0..src_w {
                let src_index = sy * src_w + sx;
                let [red, green, blue] = match desc.format {
                    AuxPixelFormat::Mono => {
                        if self.canonical_pixels[src_index] == 0 {
                            palette.off
                        } else {
                            palette.on
                        }
                    }
                    AuxPixelFormat::Gray8 => palette.shade(self.canonical_pixels[src_index]),
                    AuxPixelFormat::Rgb888 => {
                        let base = src_index * 3;
                        [
                            self.canonical_pixels[base],
                            self.canonical_pixels[base + 1],
                            self.canonical_pixels[base + 2],
                        ]
                    }
                };
                let (dx, dy) = match desc.mounting {
                    AuxRotation::R0 => (sx, sy),
                    AuxRotation::R90 => (src_h - 1 - sy, sx),
                    AuxRotation::R180 => (src_w - 1 - sx, src_h - 1 - sy),
                    AuxRotation::R270 => (sy, src_w - 1 - sx),
                };
                let dst_base = (dy * dst_w + dx) * 4;
                let word = u32::from_be_bytes([0, red, green, blue]).to_ne_bytes();
                self.xrgb[dst_base..dst_base + 4].copy_from_slice(&word);
            }
        }
    }
}

/// Session-owned collection of attached auxiliary screens and their
/// rollback-capable speaker audio buffer, implementing [`AuxTap`] (ADR-0078 §6).
#[derive(Default)]
pub struct AuxBank {
    surfaces: Vec<AuxSurfaceInfo>,
    presenters: Vec<AuxSurfacePresenter>,
    audio: AuxAudioBuffer,
}

impl AuxBank {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            surfaces: Vec::new(),
            presenters: Vec::new(),
            audio: AuxAudioBuffer::new(),
        }
    }

    /// Attach or replace the auxiliary-screen part at `info.path`, preserving
    /// canonical [`DevicePath`] ordering and dropping any buffered speaker
    /// audio from a replaced unit at that path.
    ///
    /// # Errors
    /// Returns an [`AuxDeclarationError`] if `info` is invalid.
    pub fn attach(
        &mut self,
        info: AuxSurfaceInfo,
        palette: AuxMonoPalette,
    ) -> Result<(), AuxDeclarationError> {
        let presenter = AuxSurfacePresenter::new(info, palette)?;
        self.audio.discard_path(info.path);
        match self
            .surfaces
            .binary_search_by(|existing| existing.path.cmp(&info.path))
        {
            Ok(index) => {
                self.surfaces[index] = info;
                self.presenters[index] = presenter;
            }
            Err(index) => {
                self.surfaces.insert(index, info);
                self.presenters.insert(index, presenter);
            }
        }
        Ok(())
    }

    /// Detach the auxiliary-screen part at `path` and drop any buffered
    /// speaker audio for it. Returns `true` if a part was present.
    #[must_use]
    pub fn detach(&mut self, path: DevicePath) -> bool {
        self.audio.discard_path(path);
        if let Ok(index) = self
            .surfaces
            .binary_search_by(|existing| existing.path.cmp(&path))
        {
            self.surfaces.remove(index);
            self.presenters.remove(index);
            true
        } else {
            false
        }
    }

    /// Detach every part and clear buffered auxiliary audio.
    pub fn clear(&mut self) {
        self.surfaces.clear();
        self.presenters.clear();
        self.audio.clear();
    }

    /// Invalidate every presenter's handout tracker (after reset, load or
    /// rewind) without discarding retained pictures.
    pub fn invalidate_all(&mut self) {
        for presenter in &mut self.presenters {
            presenter.invalidate_handout();
        }
    }

    /// Mark that a discarded speculative pass touched the part at `path`.
    pub fn note_speculative_mutation(&mut self, path: DevicePath) {
        if let Ok(index) = self
            .surfaces
            .binary_search_by(|existing| existing.path.cmp(&path))
        {
            self.presenters[index].note_speculative_mutation();
        }
    }

    /// Update the final-presentation palette for the part at `path`.
    #[must_use]
    pub fn set_palette(&mut self, path: DevicePath, palette: AuxMonoPalette) -> bool {
        if let Ok(index) = self
            .surfaces
            .binary_search_by(|existing| existing.path.cmp(&path))
        {
            self.presenters[index].set_palette(palette);
            true
        } else {
            false
        }
    }

    /// Commit a new canonical screen snapshot for the attached part at
    /// `screen.path`. Returns `false` if no part is attached there or `screen`
    /// is invalid.
    #[must_use]
    pub fn commit_screen(&mut self, screen: AuxScreenRef<'_>) -> bool {
        let Ok(index) = self
            .surfaces
            .binary_search_by(|existing| existing.path.cmp(&screen.path))
        else {
            return false;
        };
        self.presenters[index].commit(screen)
    }

    /// Access the rollback-capable auxiliary speaker PCM buffer.
    #[must_use]
    pub const fn audio_buffer(&mut self) -> &mut AuxAudioBuffer {
        &mut self.audio
    }
}

impl AuxTap for AuxBank {
    fn surfaces(&self) -> &[AuxSurfaceInfo] {
        &self.surfaces
    }

    fn view(&self, path: DevicePath) -> Option<AuxView<'_>> {
        let index = self
            .surfaces
            .binary_search_by(|existing| existing.path.cmp(&path))
            .ok()?;
        Some(self.presenters[index].view())
    }

    fn mark_presented(&mut self, path: DevicePath) {
        if let Ok(index) = self
            .surfaces
            .binary_search_by(|existing| existing.path.cmp(&path))
        {
            self.presenters[index].mark_presented();
        }
    }

    fn drain_audio(&mut self, sink: &mut dyn AuxAudioSink) -> bool {
        self.audio.drain_ordered(|batch| sink.push(batch))
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU16;

    use top_core::av::{AuxAudioBatch, AuxScreenDesc};

    use super::*;

    const PATH_0_1: DevicePath = DevicePath {
        port: 0,
        sockets: [1, 0, 0],
    };
    const PATH_1_1: DevicePath = DevicePath {
        port: 1,
        sockets: [1, 0, 0],
    };

    fn pixel_rgb(frame: &FrameRef<'_>, x: usize, y: usize) -> [u8; 3] {
        let pitch = usize::try_from(frame.pitch).unwrap();
        let base = y * pitch + x * 4;
        let word = u32::from_ne_bytes([
            frame.pixels[base],
            frame.pixels[base + 1],
            frame.pixels[base + 2],
            frame.pixels[base + 3],
        ]);
        let [_, red, green, blue] = word.to_be_bytes();
        [red, green, blue]
    }

    fn render_rotated_grid(
        raw: &[u8],
        aspect: AuxAspect,
        mounting: AuxRotation,
    ) -> (u32, u32, Ratio, Vec<Vec<[u8; 3]>>) {
        let desc = AuxScreenDesc {
            width: 3,
            height: 2,
            format: AuxPixelFormat::Rgb888,
            aspect,
            mounting,
            icon_count: 0,
        };
        let info = AuxSurfaceInfo {
            path: PATH_0_1,
            key: "test-panel",
            label: "Test panel",
            screen: desc,
            has_speaker: false,
        };
        let mut presenter = AuxSurfacePresenter::new(info, AuxMonoPalette::default()).unwrap();
        let snap = AuxScreenRef {
            path: PATH_0_1,
            desc,
            powered: true,
            icons: 0,
            pixels: raw,
        };
        assert!(presenter.commit(snap));
        let view = presenter.view();
        assert!(!view.unchanged);
        let AuxPicture::Software(frame) = view.picture else {
            panic!("expected Software frame");
        };
        let width = usize::try_from(frame.width).unwrap();
        let height = usize::try_from(frame.height).unwrap();
        let mut grid = Vec::new();
        for row in 0..height {
            let mut line = Vec::new();
            for col in 0..width {
                line.push(pixel_rgb(&frame, col, row));
            }
            grid.push(line);
        }
        (frame.width, frame.height, frame.aspect, grid)
    }

    #[test]
    fn mounting_rotations_map_coordinates_and_aspect_exactly() {
        // Asymmetric 3 × 2 RGB888 image with six distinct pixels:
        //   (0,0)=p00  (1,0)=p10  (2,0)=p20
        //   (0,1)=p01  (1,1)=p11  (2,1)=p21
        let p00 = [10, 0, 0];
        let p10 = [20, 0, 0];
        let p20 = [30, 0, 0];
        let p01 = [40, 0, 0];
        let p11 = [50, 0, 0];
        let p21 = [60, 0, 0];
        let raw: Vec<u8> = [p00, p10, p20, p01, p11, p21]
            .into_iter()
            .flatten()
            .collect();
        let aspect = AuxAspect {
            width: NonZeroU16::new(3).unwrap(),
            height: NonZeroU16::new(2).unwrap(),
        };
        let landscape = Ratio {
            numerator: 9,
            denominator: NonZeroU64::new(4).unwrap(),
        };
        let portrait = Ratio {
            numerator: 4,
            denominator: NonZeroU64::new(9).unwrap(),
        };

        let (w0, h0, a0, g0) = render_rotated_grid(&raw, aspect, AuxRotation::R0);
        assert_eq!((w0, h0, a0), (3, 2, landscape));
        assert_eq!(g0, vec![vec![p00, p10, p20], vec![p01, p11, p21]]);

        let (w90, h90, a90, g90) = render_rotated_grid(&raw, aspect, AuxRotation::R90);
        assert_eq!((w90, h90, a90), (2, 3, portrait));
        assert_eq!(g90, vec![vec![p01, p00], vec![p11, p10], vec![p21, p20]]);

        let (w180, h180, a180, g180) = render_rotated_grid(&raw, aspect, AuxRotation::R180);
        assert_eq!((w180, h180, a180), (3, 2, landscape));
        assert_eq!(g180, vec![vec![p21, p11, p01], vec![p20, p10, p00]]);

        let (w270, h270, a270, g270) = render_rotated_grid(&raw, aspect, AuxRotation::R270);
        assert_eq!((w270, h270, a270), (2, 3, portrait));
        assert_eq!(g270, vec![vec![p20, p21], vec![p10, p11], vec![p00, p01]]);
    }

    #[test]
    fn monochrome_and_gray8_conversion_and_palette_change_preserve_aux1() {
        let desc = AuxScreenDesc {
            width: 3,
            height: 1,
            format: AuxPixelFormat::Gray8,
            aspect: AuxAspect::SQUARE,
            mounting: AuxRotation::R0,
            icon_count: 4,
        };
        let info = AuxSurfaceInfo {
            path: PATH_0_1,
            key: "gray-panel",
            label: "Gray panel",
            screen: desc,
            has_speaker: false,
        };
        let mut presenter = AuxSurfacePresenter::new(info, AuxMonoPalette::HIGH_CONTRAST).unwrap();
        let snap = AuxScreenRef {
            path: PATH_0_1,
            desc,
            powered: true,
            icons: 0b1001,
            pixels: &[0, 128, 255],
        };
        let expected_digest = snap.digest().unwrap();
        assert!(presenter.commit(snap));

        // Read-only view can be inspected multiple times (e.g. capture then presenter)
        // without consuming pixels or flipping `unchanged`.
        let capture = presenter.view();
        let view1 = presenter.view();
        assert!(!capture.unchanged && !view1.unchanged);
        assert_eq!(view1.icons, 0b1001);
        assert_eq!(
            view1.canonical.and_then(|c| c.digest()),
            Some(expected_digest)
        );
        let AuxPicture::Software(frame1) = view1.picture else {
            panic!("expected Software frame");
        };
        assert_eq!(pixel_rgb(&frame1, 0, 0), [255, 255, 255]);
        assert_eq!(pixel_rgb(&frame1, 1, 0), [127, 127, 127]);
        assert_eq!(pixel_rgb(&frame1, 2, 0), [0, 0, 0]);

        // Only after the presenter acknowledges presentation does `unchanged` become true,
        // while pixels remain readable for captures.
        presenter.mark_presented();
        let view2 = presenter.view();
        assert!(view2.unchanged);
        assert!(matches!(view2.picture, AuxPicture::Software(_)));

        // Live palette edit repaints without changing canonical AUX1 digest.
        presenter.set_palette(AuxMonoPalette::LCD_PAPER);
        let view3 = presenter.view();
        assert!(!view3.unchanged);
        assert_eq!(
            view3.canonical.and_then(|c| c.digest()),
            Some(expected_digest)
        );
        let AuxPicture::Software(frame3) = view3.picture else {
            panic!("expected repainted Software frame after palette change");
        };
        assert_eq!(pixel_rgb(&frame3, 0, 0), AuxMonoPalette::LCD_PAPER.off);
        assert_eq!(pixel_rgb(&frame3, 2, 0), AuxMonoPalette::LCD_PAPER.on);
    }

    #[test]
    fn unchanged_handout_invalidation_and_power_off_rules() {
        let desc = AuxScreenDesc {
            width: 48,
            height: 32,
            format: AuxPixelFormat::Mono,
            aspect: AuxAspect::SQUARE,
            mounting: AuxRotation::R180,
            icon_count: 4,
        };
        let info = AuxSurfaceInfo {
            path: PATH_0_1,
            key: "vmu",
            label: "Visual Memory",
            screen: desc,
            has_speaker: true,
        };
        let mut bank = AuxBank::new();
        assert_eq!(bank.attach(info, AuxMonoPalette::HIGH_CONTRAST), Ok(()));

        // Before first commit: powered off.
        let initial = bank.view(PATH_0_1).unwrap();
        assert_eq!(initial.picture, AuxPicture::Off);
        assert!(!initial.unchanged);

        let mut pixels = vec![0_u8; 48 * 32];
        // Bottom-right hardware dot becomes top-left after R180 mounting rotation.
        pixels[31 * 48 + 47] = 1;
        let on_snap = AuxScreenRef {
            path: PATH_0_1,
            desc,
            powered: true,
            icons: 0b0001,
            pixels: &pixels,
        };
        assert!(bank.commit_screen(on_snap));
        {
            let view = bank.view(PATH_0_1).unwrap();
            assert!(!view.unchanged);
            let AuxPicture::Software(frame) = view.picture else {
                panic!("expected Software frame");
            };
            assert_eq!(
                frame.aspect,
                Ratio {
                    numerator: 3,
                    denominator: NonZeroU64::new(2).unwrap(),
                }
            );
            assert_eq!(pixel_rgb(&frame, 0, 0), [0, 0, 0]);
            assert_eq!(pixel_rgb(&frame, 47, 31), [255, 255, 255]);
        }

        // Presenter marks displayed; no new commit -> unchanged == true, pixels still available.
        bank.mark_presented(PATH_0_1);
        let held = bank.view(PATH_0_1).unwrap();
        assert!(held.unchanged);
        assert!(matches!(held.picture, AuxPicture::Software(_)));

        // Invalidate after state load / reset / rewind -> unchanged == false.
        bank.invalidate_all();
        assert!(!bank.view(PATH_0_1).unwrap().unchanged);
        bank.mark_presented(PATH_0_1);
        assert!(bank.view(PATH_0_1).unwrap().unchanged);

        // Speculative run-ahead mutation -> unchanged == false.
        bank.note_speculative_mutation(PATH_0_1);
        assert!(!bank.view(PATH_0_1).unwrap().unchanged);
        bank.mark_presented(PATH_0_1);

        // Icon-only change via commit invalidates `unchanged`.
        let icon_snap = AuxScreenRef {
            icons: 0b0010,
            ..on_snap
        };
        assert!(bank.commit_screen(icon_snap));
        let icon_view = bank.view(PATH_0_1).unwrap();
        assert!(!icon_view.unchanged);
        assert_eq!(icon_view.icons, 0b0010);
        bank.mark_presented(PATH_0_1);

        // Power off -> Off (`unchanged == false`); power back on -> Software (`unchanged == false`).
        let off_snap = AuxScreenRef {
            powered: false,
            ..on_snap
        };
        assert!(bank.commit_screen(off_snap));
        let off_view = bank.view(PATH_0_1).unwrap();
        assert_eq!(off_view.picture, AuxPicture::Off);
        assert!(!off_view.unchanged);
        assert!(bank.commit_screen(on_snap));
        let on_again = bank.view(PATH_0_1).unwrap();
        assert!(matches!(on_again.picture, AuxPicture::Software(_)));
        assert!(!on_again.unchanged);
    }

    struct AudioCollect(Vec<(DevicePath, u64, Vec<i16>)>);
    impl AuxAudioSink for AudioCollect {
        fn push(&mut self, batch: AuxAudioBatch<'_>) {
            self.0
                .push((batch.path, batch.first, batch.samples.to_vec()));
        }
    }

    const POCKET_DESC: AuxScreenDesc = AuxScreenDesc {
        width: 32,
        height: 32,
        format: AuxPixelFormat::Mono,
        aspect: AuxAspect::SQUARE,
        mounting: AuxRotation::R0,
        icon_count: 0,
    };

    const fn pocket_info(path: DevicePath) -> AuxSurfaceInfo {
        AuxSurfaceInfo {
            path,
            key: "pocketstation",
            label: "PocketStation",
            screen: POCKET_DESC,
            has_speaker: true,
        }
    }

    #[test]
    fn bank_orders_parts_by_device_path_and_drains_audio() {
        let info_a = pocket_info(PATH_0_1);
        let info_b = pocket_info(PATH_1_1);
        let mut bank = AuxBank::new();
        // Attach out of order; AuxTap::surfaces must remain sorted by DevicePath.
        assert_eq!(bank.attach(info_b, AuxMonoPalette::default()), Ok(()));
        assert_eq!(bank.attach(info_a, AuxMonoPalette::default()), Ok(()));
        assert_eq!(bank.surfaces(), &[info_a, info_b]);

        // Push interleaved speaker batches and verify ordered drain through AuxTap.
        bank.audio_buffer().push(AuxAudioBatch {
            path: PATH_1_1,
            first: 0,
            rate: 48_000,
            samples: &[100, 200],
        });
        bank.audio_buffer().push(AuxAudioBatch {
            path: PATH_0_1,
            first: 0,
            rate: 48_000,
            samples: &[-50, 50],
        });
        bank.audio_buffer().push(AuxAudioBatch {
            path: PATH_1_1,
            first: 2,
            rate: 48_000,
            samples: &[300],
        });

        let mut collected = AudioCollect(Vec::new());
        let tap: &mut dyn AuxTap = &mut bank;
        assert!(tap.drain_audio(&mut collected));
        assert_eq!(
            collected.0,
            vec![
                (PATH_0_1, 0, vec![-50, 50]),
                (PATH_1_1, 0, vec![100, 200, 300]),
            ]
        );
    }

    #[test]
    fn bank_detach_and_replace_discard_pending_audio() {
        let info_a = pocket_info(PATH_0_1);
        let info_b = pocket_info(PATH_1_1);
        let mut bank = AuxBank::new();
        assert_eq!(bank.attach(info_a, AuxMonoPalette::default()), Ok(()));
        assert_eq!(bank.attach(info_b, AuxMonoPalette::default()), Ok(()));

        // Hot-unplugging part A discards any pending audio for part A while keeping part B.
        bank.audio_buffer().push(AuxAudioBatch {
            path: PATH_0_1,
            first: 2,
            rate: 48_000,
            samples: &[77],
        });
        bank.audio_buffer().push(AuxAudioBatch {
            path: PATH_1_1,
            first: 3,
            rate: 48_000,
            samples: &[88],
        });
        assert!(bank.detach(PATH_0_1));
        assert!(!bank.detach(PATH_0_1));
        assert_eq!(bank.surfaces(), &[info_b]);
        assert!(bank.view(PATH_0_1).is_none());
        assert!(bank.view(PATH_1_1).is_some());

        let mut collected = AudioCollect(Vec::new());
        assert!(bank.drain_audio(&mut collected));
        assert_eq!(collected.0, vec![(PATH_1_1, 3, vec![88])]);

        // Replacing an attached part at the same path also discards its pending audio.
        bank.audio_buffer().push(AuxAudioBatch {
            path: PATH_1_1,
            first: 4,
            rate: 48_000,
            samples: &[99],
        });
        assert_eq!(bank.attach(info_b, AuxMonoPalette::HIGH_CONTRAST), Ok(()));
        collected.0.clear();
        assert!(bank.drain_audio(&mut collected));
        assert!(collected.0.is_empty());
    }
}
