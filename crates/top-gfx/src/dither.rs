// SPDX-License-Identifier: MPL-2.0
//! Optional display enhancement. This is our pattern heuristic, not a model
//! of a video encoder, and never modifies a borrowed emulation frame.
use crate::{FrameRef, GfxError, PixelFormat};
use top_host_api::{EnhancementClass, GunGeometry, OptionDef, OptionValue, S32xView};

pub const KEY: &str = "dither_blending";
pub const HELP: &str = "Blends the dot patterns games used for transparency and gradients. Blend softens the whole picture. Smart only blends detected patterns. Not applied to the three-pane view without a shader. Very large CPU frames also stay unfiltered.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Blend,
    Smart,
}
impl From<Option<&str>> for Mode {
    fn from(value: Option<&str>) -> Self {
        match value {
            Some("blend") => Self::Blend,
            Some("smart") => Self::Smart,
            _ => Self::Off,
        }
    }
}

/// Each side-by-side source has its own horizontal sampling boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dither {
    pub mode: Mode,
    pub panes: u32,
    /// Source cells per native dot, independently for each 32X pane.
    pub pixel_steps: [u32; 3],
    /// Two for bobbed/woven fields: adjacent native rows are two rows apart.
    pub row_step: u32,
}
impl Default for Dither {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            panes: 1,
            pixel_steps: [1; 3],
            row_step: 1,
        }
    }
}
impl Dither {
    /// Conservative layout estimate targeting an 8 ms CPU budget. This is
    /// presentation policy, not a hardware timing claim or a runtime timer.
    /// Three-pane debug views always require the GPU pass. Other layouts use
    /// estimates of 8 ns/sample for Blend and 24 ns/sample for Smart, rounded
    /// up from the loaded-host measurements. Off retains the borrowed frame.
    #[must_use]
    pub fn for_cpu(mut self, width: u32, height: u32) -> Self {
        let cost = match self.mode {
            Mode::Off => return self,
            Mode::Blend => 8,
            Mode::Smart => 24,
        };
        if self.panes == 3 || u64::from(width) * u64::from(height) > 8_000_000 / cost {
            self.mode = Mode::Off;
        }
        self
    }

    #[must_use]
    pub fn fits(self, width: u32) -> bool {
        (1..=3).contains(&self.panes) && width > 0 && width % self.panes == 0
    }

    /// The resolver repeats native dots on its fine time grid. Retain its
    /// layout and use beam geometry to step by whole dots.
    #[must_use]
    pub fn native(mode: Mode, geometry: Option<GunGeometry>, view: Option<S32xView>) -> Self {
        let step = |dots: u32| {
            geometry
                .filter(|g| dots > 0 && g.active[2] % dots == 0)
                .map_or(1, |g| (g.active[2] / dots).max(1))
        };
        let md = step(geometry.map_or(0, |g| u32::from(g.beam[0])));
        let mars = step(320); // Adapter host samples per active row.
        let pixel_steps = match view {
            Some(S32xView::SideBySide | S32xView::SideBySideComposite) => [md, mars, mars],
            Some(S32xView::Mars | S32xView::Composite) => [mars; 3],
            _ => [md; 3],
        };
        Self {
            mode,
            panes: view.map_or(1, |v| u32::try_from(v.panes()).unwrap_or(1)),
            pixel_steps,
            row_step: 1,
        }
    }

    /// A view request can precede its frame. The displayed width and the
    /// frame's per-pane geometry, never that request, decide its boundaries.
    #[must_use]
    pub fn displayed(
        mode: Mode,
        width: u32,
        geometry: Option<GunGeometry>,
        view: Option<S32xView>,
    ) -> Self {
        let Some(view) = view else {
            return Self::native(mode, geometry, None);
        };
        let Some(pane_width) = geometry
            .map(|g| g.source[0])
            .filter(|&w| w > 0 && width % w == 0)
        else {
            return Self::default();
        };
        let panes = width / pane_width;
        let layout = match panes {
            1 => {
                if view == S32xView::MegaDrive {
                    view
                } else {
                    S32xView::Composite
                }
            }
            2 => S32xView::SideBySide,
            3 => S32xView::SideBySideComposite,
            _ => return Self::default(),
        };
        Self::native(mode, geometry, Some(layout))
    }
}

#[must_use]
pub fn option(key: &str) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: "Dither blending".into(),
        description: HELP.into(),
        category: Some("video".into()),
        values: [("off", "Off"), ("blend", "Blend"), ("smart", "Smart")]
            .into_iter()
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "off".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
    }
}

/// Reusable CPU fallback. Off and mismatched pane layouts borrow the original
/// frame. On converts each source sample once, then detects/blends RGB words.
#[derive(Default)]
pub struct Filter {
    pixels: Vec<u8>,
    words: Vec<u32>,
    output: Vec<u32>,
    pattern: Vec<u8>,
}
impl Filter {
    /// Live CPU presentation supplies `settings.for_cpu(width, height)`.
    /// The unrestricted primitive also serves as the GPU's pixel oracle.
    ///
    /// # Errors
    /// Refuses an invalid source byte layout. Pane mismatches bypass filtering.
    pub fn apply<'a>(
        &'a mut self,
        source: FrameRef<'a>,
        settings: Dither,
    ) -> Result<FrameRef<'a>, GfxError> {
        if settings.mode == Mode::Off || !settings.fits(source.width) {
            return Ok(source);
        }
        convert(&mut self.words, source)?;
        let size = [source.width as usize, source.height as usize];
        self.output.clone_from(&self.words);
        if settings.mode == Mode::Smart {
            mark_patterns(&mut self.pattern, &self.words, size, settings);
        }
        for (y, row) in self.output.chunks_exact_mut(size[0]).enumerate() {
            let pane_width = size[0] / settings.panes as usize;
            for (index, pane) in row.chunks_exact_mut(pane_width).enumerate() {
                let begin = index * pane_width;
                let step = (settings.pixel_steps[index].max(1) as usize).min(pane_width);
                let input = &self.words[y * size[0] + begin..y * size[0] + begin + pane_width];
                if settings.mode == Mode::Blend {
                    blend_row(pane, input, step);
                } else {
                    smart_row(
                        pane,
                        &self.words,
                        &self.pattern,
                        [begin, y],
                        size,
                        step,
                        settings.row_step.max(1) as usize,
                    );
                }
            }
        }
        self.pixels.resize(self.output.len() * 4, 0);
        for (pixel, word) in self.pixels.chunks_exact_mut(4).zip(&self.output) {
            pixel.copy_from_slice(&word.to_ne_bytes());
        }
        Ok(FrameRef {
            pixels: &self.pixels,
            pitch: source.width * 4,
            format: PixelFormat::Xrgb8888,
            ..source
        })
    }
}

fn convert(words: &mut Vec<u32>, source: FrameRef<'_>) -> Result<(), GfxError> {
    let bpp = if source.format == PixelFormat::Xrgb8888 {
        4
    } else {
        2
    };
    let row = (source.width as usize)
        .checked_mul(bpp)
        .ok_or(GfxError::InvalidFrame)?;
    let pitch = source.pitch as usize;
    let height = source.height as usize;
    if row == 0
        || height == 0
        || pitch < row
        || source.width.checked_mul(4).is_none()
        || (height - 1)
            .checked_mul(pitch)
            .and_then(|n| n.checked_add(row))
            .is_none_or(|n| n > source.pixels.len())
    {
        return Err(GfxError::InvalidFrame);
    }
    words.clear();
    for y in 0..height {
        let data = &source.pixels[y * pitch..y * pitch + row];
        if source.format == PixelFormat::Xrgb8888 {
            words.extend(
                data.chunks_exact(4)
                    .map(|p| u32::from_ne_bytes([p[0], p[1], p[2], p[3]]) & 0x00ff_ffff),
            );
        } else {
            words.extend(data.chunks_exact(2).map(|p| {
                let [r, g, b, _] = super::reference::unpack(source.format, p);
                u32::from_be_bytes([0, r, g, b])
            }));
        }
    }
    Ok(())
}

fn blend_row(output: &mut [u32], input: &[u32], step: usize) {
    for (x, pixel) in output.iter_mut().enumerate() {
        let (left, center, right) = (
            input[x.saturating_sub(step)],
            input[x],
            input[(x + step).min(input.len() - 1)],
        );
        let rb = ((left & 0x00ff_00ff)
            + 2 * (center & 0x00ff_00ff)
            + (right & 0x00ff_00ff)
            + 0x0002_0002)
            >> 2;
        let green = ((left & 0x0000_ff00)
            + 2 * (center & 0x0000_ff00)
            + (right & 0x0000_ff00)
            + 0x0000_0200)
            >> 2;
        *pixel = (rb & 0x00ff_00ff) | (green & 0x0000_ff00);
    }
}
fn average(first: u32, second: u32) -> u32 {
    ((first & 0x00fe_fefe) >> 1) + ((second & 0x00fe_fefe) >> 1) + ((first | second) & 0x0001_0101)
}

fn mark_patterns(
    pattern: &mut Vec<u8>,
    words: &[u32],
    [width, height]: [usize; 2],
    settings: Dither,
) {
    let pane = width / settings.panes as usize;
    pattern.resize(words.len(), 0);
    pattern.fill(0);
    for y in 0..height {
        for index in 0..settings.panes as usize {
            let begin = y * width + index * pane;
            let end = begin + pane;
            let step = (settings.pixel_steps[index].max(1) as usize).min(pane);
            for offset in 0..step {
                let mut previous = words[begin + offset];
                let mut older = previous;
                let mut run = 1;
                for at in (begin + offset + step..end).step_by(step) {
                    let current = words[at];
                    run = if current == previous {
                        1
                    } else if current == older {
                        run + 1
                    } else {
                        2
                    };
                    if run >= 6 {
                        pattern[at - 5 * step] = 1;
                    }
                    older = previous;
                    previous = current;
                }
            }
        }
    }
}
fn confirmed(
    words: &[u32],
    pattern: &[u8],
    at: usize,
    column: usize,
    step: usize,
    neighbors: [Option<usize>; 2],
) -> bool {
    if pattern[at] == 0 {
        return false;
    }
    let first = words[at];
    let second = words[at + step];
    neighbors.into_iter().flatten().any(|base| {
        let other = base + column;
        pattern[other] != 0
            && ((words[other] == first && words[other + step] == second)
                || (words[other] == second && words[other + step] == first))
    })
}

fn smart_row(
    output: &mut [u32],
    words: &[u32],
    pattern: &[u8],
    [begin, y]: [usize; 2],
    [width, height]: [usize; 2],
    step: usize,
    row_step: usize,
) {
    let neighbors = [
        y.checked_sub(row_step),
        y.checked_add(row_step).filter(|&next| next < height),
    ]
    .map(|row| row.map(|row| row * width));
    for offset in 0..step {
        let mut active = 0u8;
        for x in (offset..output.len()).step_by(step) {
            let at = y * width + begin + x;
            active = ((active << 1)
                | u8::from(confirmed(words, pattern, at, begin + x, step, neighbors)))
                & 63;
            if active != 0 {
                let back = 7 - active.leading_zeros() as usize;
                let start = at - back * step;
                output[x] = average(words[start], words[start + step]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Ratio;
    #[test]
    fn cpu_budget_borrows_three_pane_and_oversized_layouts() {
        for mode in [Mode::Blend, Mode::Smart] {
            let settings = Dither {
                mode,
                panes: 3,
                pixel_steps: [4; 3],
                ..Dither::default()
            };
            let pixels = image(
                3840,
                224,
                |x, y| if (x + y) % 2 == 0 { 0 } else { 0x00ff_ffff },
            );
            let source = frame(&pixels, 3840, 224);
            let mut filter = Filter::default();
            let output = filter
                .apply(source, settings.for_cpu(source.width, source.height))
                .unwrap();
            assert_eq!(output.pixels.as_ptr(), source.pixels.as_ptr());
            assert_eq!(output.pixels, source.pixels);
            assert!(
                filter.words.is_empty() && filter.output.is_empty() && filter.pixels.is_empty()
            );
        }
        let smart = Dither {
            mode: Mode::Smart,
            ..Dither::default()
        };
        assert_eq!(smart.for_cpu(320, 224).mode, Mode::Smart);
        assert_eq!(smart.for_cpu(1280, 240).mode, Mode::Smart);
        assert_eq!(smart.for_cpu(1280, 480).mode, Mode::Off);
        assert_eq!(smart.for_cpu(2560, 224).mode, Mode::Off);
        let blend = Dither {
            mode: Mode::Blend,
            ..smart
        };
        assert_eq!(blend.for_cpu(1280, 480).mode, Mode::Blend);
        assert_eq!(blend.for_cpu(u32::MAX, u32::MAX).mode, Mode::Off);
    }
    fn image(width: u32, height: u32, f: impl Fn(u32, u32) -> u32) -> Vec<u8> {
        (0..height)
            .flat_map(|y| {
                (0..width)
                    .flat_map(|x| f(x, y).to_ne_bytes())
                    .collect::<Vec<_>>()
            })
            .collect()
    }
    fn frame(pixels: &[u8], width: u32, height: u32) -> FrameRef<'_> {
        FrameRef {
            pixels,
            width,
            height,
            pitch: width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).unwrap(),
            },
            field: None,
        }
    }
    fn run(pixels: &[u8], width: u32, height: u32, mode: Mode, panes: u32) -> Vec<u8> {
        Filter::default()
            .apply(
                frame(pixels, width, height),
                Dither {
                    mode,
                    panes,
                    ..Dither::default()
                },
            )
            .unwrap()
            .pixels
            .to_vec()
    }

    #[test]
    fn stripes_and_checkerboards_become_the_same_two_colour_average() {
        for checker in [false, true] {
            let pixels = image(32, 12, |x, y| {
                if (x + if checker { y } else { 0 }) % 2 == 0 {
                    0x0020_3080
                } else {
                    0x00a0_e020
                }
            });
            let expected = image(32, 12, |_, _| 0x0060_8850);
            assert_eq!(run(&pixels, 32, 12, Mode::Smart, 1), expected);
            let blend = run(&pixels, 32, 12, Mode::Blend, 1);
            for y in 0..12usize {
                assert_eq!(
                    &blend[(y * 32 + 1) * 4..(y * 32 + 31) * 4],
                    &expected[(y * 32 + 1) * 4..(y * 32 + 31) * 4]
                );
            }
        }
    }

    #[test]
    fn smart_preserves_edges_single_pixel_text_and_diagonal_lines() {
        for pattern in 0..5 {
            let pixels = image(32, 24, |x, y| {
                let white = match pattern {
                    0 => x >= 16,
                    1 => x == 12 || y == 7,
                    2 => x == y || x + y == 31,
                    3 => {
                        (x == 8 || x == 12 || x == 16) && (5..18).contains(&y)
                            || y == 5 && (8..17).contains(&x)
                    }
                    _ => y == 12 && x % 2 == 0,
                };
                if white { 0x00ff_ffff } else { 0x0010_2030 }
            });
            assert_eq!(
                run(&pixels, 32, 24, Mode::Smart, 1),
                pixels,
                "pattern {pattern}"
            );
        }
    }

    #[test]
    fn off_returns_the_original_bytes_pointer_format_and_pitch() {
        let pixels = [0x55; 35];
        let source = FrameRef {
            pitch: 13,
            format: PixelFormat::Rgb565,
            ..frame(&pixels, 4, 3)
        };
        let mut filter = Filter::default();
        let off = filter.apply(source, Dither::default()).unwrap();
        assert_eq!(off.pixels.as_ptr(), source.pixels.as_ptr());
        assert_eq!(off.pixels, source.pixels);
        assert_eq!(off.format, source.format);
        assert_eq!(off.pitch, source.pitch);
        assert!(filter.pixels.is_empty());
    }

    #[test]
    fn each_pane_clamps_its_edges_and_detects_its_own_colours() {
        for panes in [1, 2, 3] {
            let pixels = image(12 * panes, 8, |x, _| {
                if x / 12 == 1 {
                    0x0080_4020
                } else {
                    0x0020_4080
                }
            });
            for mode in [Mode::Blend, Mode::Smart] {
                assert_eq!(run(&pixels, 12 * panes, 8, mode, panes), pixels);
            }
            let pixels = image(
                12 * panes,
                8,
                |x, _| if x % 2 == 0 { 0 } else { 0x00ff_ffff },
            );
            assert_eq!(
                run(&pixels, 12 * panes, 8, Mode::Smart, panes),
                image(12 * panes, 8, |_, _| 0x0080_8080)
            );
        }
    }

    #[test]
    fn bounded_windows_cover_every_sample_and_leave_the_background_clean() {
        for step in [1, 4, 5] {
            for count in [6, 8] {
                for checker in [false, true] {
                    let width = 24 * step;
                    let pixels = image(width, 5, |x, y| {
                        if (7 * step..(7 + count) * step).contains(&x) && (1..=3).contains(&y) {
                            if (x / step + if checker { y } else { 0 }) % 2 == 0 {
                                0x0020_3080
                            } else {
                                0x00a0_e020
                            }
                        } else {
                            0x0044_5566
                        }
                    });
                    let expected = image(width, 5, |x, y| {
                        if (7 * step..(7 + count) * step).contains(&x) && (1..=3).contains(&y) {
                            0x0060_8850
                        } else {
                            0x0044_5566
                        }
                    });
                    let mut filter = Filter::default();
                    let output = filter
                        .apply(
                            frame(&pixels, width, 5),
                            Dither {
                                mode: Mode::Smart,
                                pixel_steps: [step; 3],
                                ..Dither::default()
                            },
                        )
                        .unwrap();
                    assert_eq!(
                        output.pixels, expected,
                        "step {step}, count {count}, checker {checker}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_mismatched_pane_layout_borrows_the_unfiltered_frame() {
        let pixels = image(16, 3, |x, _| if x % 2 == 0 { 0 } else { 0x00ff_ffff });
        for mode in [Mode::Blend, Mode::Smart] {
            for panes in [0, 3, 5] {
                let mut filter = Filter::default();
                let output = filter
                    .apply(
                        frame(&pixels, 16, 3),
                        Dither {
                            mode,
                            panes,
                            ..Dither::default()
                        },
                    )
                    .unwrap();
                assert_eq!(output.pixels.as_ptr(), pixels.as_ptr());
            }
        }
    }

    #[test]
    fn rgb565_rgb1555_odd_pitch_and_truncated_layouts() {
        for format in [PixelFormat::Rgb565, PixelFormat::Rgb1555] {
            let mut pixels = Vec::new();
            for _ in 0..2 {
                for x in 0..8 {
                    pixels.extend_from_slice(
                        &(if x % 2 == 0 {
                            0u16
                        } else if format == PixelFormat::Rgb565 {
                            0xffff
                        } else {
                            0x7fff
                        })
                        .to_ne_bytes(),
                    );
                }
                pixels.push(0x55);
            }
            pixels.pop(); // no final-row padding required
            let source = FrameRef {
                pitch: 17,
                format,
                ..frame(&pixels, 8, 2)
            };
            let mut filter = Filter::default();
            let output = filter
                .apply(
                    source,
                    Dither {
                        mode: Mode::Smart,
                        panes: 1,
                        ..Dither::default()
                    },
                )
                .unwrap();
            assert_eq!(output.pixels, image(8, 2, |_, _| 0x0080_8080));
            let invalid = FrameRef {
                pixels: &pixels[..30],
                ..source
            };
            assert!(
                filter
                    .apply(
                        invalid,
                        Dither {
                            mode: Mode::Blend,
                            panes: 1,
                            ..Dither::default()
                        }
                    )
                    .is_err()
            );
        }
    }
}

#[cfg(test)]
mod benchmark {
    use super::*;
    #[test]
    #[ignore = "host timing; run in release with --nocapture"]
    fn native_frame_cost() {
        for (width, panes, step) in [(320, 1, 1), (1280, 1, 4), (3840, 3, 4)] {
            let pixels: Vec<_> = (0..224)
                .flat_map(|y| {
                    (0..width).flat_map(move |x| {
                        (if (x / step + y) % 2 == 0 {
                            0x0020_3080_u32
                        } else {
                            0x00a0_e020
                        })
                        .to_ne_bytes()
                    })
                })
                .collect();
            let source = FrameRef {
                pixels: &pixels,
                width,
                height: 224,
                pitch: width * 4,
                format: PixelFormat::Xrgb8888,
                aspect: crate::Ratio {
                    numerator: 4,
                    denominator: std::num::NonZeroU64::new(3).unwrap(),
                },
                field: None,
            };
            let mut filter = Filter::default();
            for mode in [Mode::Off, Mode::Blend, Mode::Smart] {
                let settings = Dither {
                    mode,
                    panes,
                    pixel_steps: [step; 3],
                    ..Dither::default()
                };
                filter
                    .apply(source, settings.for_cpu(source.width, source.height))
                    .unwrap();
                let mut batches = Vec::new();
                for _ in 0..5 {
                    let start = std::time::Instant::now();
                    for _ in 0..40 {
                        std::hint::black_box(
                            filter
                                .apply(
                                    std::hint::black_box(source),
                                    settings.for_cpu(source.width, source.height),
                                )
                                .unwrap(),
                        );
                    }
                    batches.push(start.elapsed() / 40);
                }
                batches.sort();
                eprintln!(
                    "dither CPU {mode:?} {width}x224, {panes} panes: median {:?}/frame (200 frames)",
                    batches[2]
                );
            }
        }
    }
}

#[cfg(test)]
mod fine_grid_tests {
    use super::*;
    #[test]
    fn beam_geometry_selects_native_spacing_independently_for_32x_panes() {
        let geometry = top_host_api::GunGeometry {
            source: [1280, 224],
            active: [0, 0, 1280, 224],
            beam: [256, 224],
        };
        let md = Dither::native(Mode::Smart, Some(geometry), None);
        assert_eq!(md.pixel_steps, [5; 3]);
        for (view, panes, steps) in [
            (S32xView::Composite, 1, [4; 3]),
            (S32xView::MegaDrive, 1, [5; 3]),
            (S32xView::Mars, 1, [4; 3]),
            (S32xView::SideBySide, 2, [5, 4, 4]),
            (S32xView::SideBySideComposite, 3, [5, 4, 4]),
        ] {
            let settings = Dither::native(Mode::Smart, Some(geometry), Some(view));
            assert_eq!(settings.panes, panes);
            assert_eq!(settings.pixel_steps, steps);
            let pixels: Vec<_> = (0..8)
                .flat_map(|y| {
                    (0..1280 * panes).flat_map(move |x| {
                        let step = steps[(x / 1280) as usize];
                        (if (x / step + y) % 2 == 0 {
                            0u32
                        } else {
                            0x00ff_ffff
                        })
                        .to_ne_bytes()
                    })
                })
                .collect();
            let frame = FrameRef {
                pixels: &pixels,
                width: 1280 * panes,
                height: 8,
                pitch: 1280 * panes * 4,
                format: PixelFormat::Xrgb8888,
                aspect: crate::Ratio {
                    numerator: 4,
                    denominator: std::num::NonZeroU64::new(3).unwrap(),
                },
                field: None,
            };
            let mut filter = Filter::default();
            let output = filter.apply(frame, settings).unwrap();
            assert!(
                output
                    .pixels
                    .chunks_exact(4)
                    .all(|p| p == 0x0080_8080_u32.to_ne_bytes())
            );
        }
    }
}
