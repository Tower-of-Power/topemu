// SPDX-License-Identifier: MPL-2.0
//! The renderer: uploads a frame, runs the kernels and stores the pictures.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use top_pvr2::number::Real;
use top_pvr2::renderer::{Job, RunJobs};
use top_pvr2::scene::{Registers, Snapshot, SubPixel, TILE_PIXELS};
use top_pvr2::series::{Canvas, Series};
use top_pvr2::shade::Accumulators;
use top_pvr2::texture::{COS_Q64, SIN_ELEV};
use top_pvr2_format::VramGeometry;

use crate::device::{Buffer, Device, Dispatch, Kernel};
use crate::plan::{MAX_PARTS, Plan, subnormal, uniforms};
use crate::{FrameReport, MAX_SCALE, MetalError, Refusal};

const PIXELS: usize = (TILE_PIXELS * TILE_PIXELS) as usize;
/// Bytes of the accumulation buffers of a tile.
const PICTURE_BYTES: usize = PIXELS * size_of::<Accumulators>();
/// Bytes of `Cover` in the shader.
const COVER_BYTES: usize = 18 * 4;

// Arguments of the kernels.
const MEMORY: usize = 0;
const UNIFORMS: usize = 1;
const PRIMITIVES: usize = 2;
const PASSES: usize = 3;
const JOBS: usize = 4;
const COVERS: usize = 5;
const PICTURES: usize = 6;
const FAILED: usize = 7;
const BUFFERS: usize = 8;

/// Draws `PowerVR2` frames with the default Metal device of the system.
pub struct MetalRenderer {
    device: Device,
    set_up: Kernel,
    draw: Kernel,
    buffers: [Buffer; BUFFERS],
}

impl MetalRenderer {
    /// Opens the device, compiles the kernels and checks the arithmetic.
    ///
    /// # Errors
    ///
    /// When there is no device, or it cannot be trusted with the picture.
    pub fn new() -> Result<Self, MetalError> {
        let device = Device::open()?;
        let [set_up, draw, arithmetic] =
            device.kernels(&source(), ["set_up", "draw", "arithmetic"])?;
        check_arithmetic(&device, &arithmetic)?;
        let mut buffers = Vec::with_capacity(BUFFERS);
        for index in 0..BUFFERS {
            let bytes = if index == MEMORY {
                VramGeometry::DREAMCAST.bytes_usize()
            } else {
                0
            };
            buffers.push(device.buffer(bytes)?);
        }
        let buffers = buffers
            .try_into()
            .map_err(|_| MetalError::Device("a buffer is missing".to_owned()))?;
        Ok(Self {
            device,
            set_up,
            draw,
            buffers,
        })
    }

    /// Name of the device.
    #[must_use]
    pub fn device_name(&self) -> String {
        self.device.name()
    }

    /// Draws `snapshot` into `memory`, which is the live memory in the layout
    /// of [`Snapshot::memory`]. The bytes are those of
    /// [`top_pvr2::frame::render`].
    ///
    /// # Errors
    ///
    /// A [`Refusal`] leaves `memory` as it was. The caller draws the frame with
    /// the model.
    pub fn render(
        &mut self,
        snapshot: &Snapshot<'_>,
        memory: &mut [u8],
    ) -> Result<FrameReport, Refusal> {
        if memory.len() != VramGeometry::DREAMCAST.bytes_usize() {
            return Err(Refusal::Memory);
        }
        self.render_with(snapshot, &mut into(memory))
    }

    /// Like [`Self::render`], with the bytes going to `store` in the order of
    /// the region array.
    ///
    /// # Errors
    ///
    /// After a [`Refusal`], `store` was not called.
    pub fn render_with(
        &mut self,
        snapshot: &Snapshot<'_>,
        store: &mut dyn FnMut(usize, &[u8]),
    ) -> Result<FrameReport, Refusal> {
        let mut frame = self.draw(snapshot, &[snapshot.registers.sub_pixel])?;
        // Nothing fails from here on, so a refused frame has stored nothing.
        let part = self.drawn(&frame, 0);
        let software_tiles = part.store(snapshot, &frame.plan, &mut frame.series, store);
        Ok(FrameReport {
            tiles: frame.plan.jobs.len(),
            software_tiles,
            primitives: frame.plan.primitives(),
        })
    }

    /// Draws `snapshot` once for each part of a pixel, as
    /// [`FrameRenderer::render_parts`](top_pvr2::renderer::FrameRenderer::render_parts)
    /// says. Returns the tiles that the model drew, counted once for each part.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] leaves `memories` as they were.
    pub fn render_parts(
        &mut self,
        snapshot: &Snapshot<'_>,
        scale: u32,
        memories: &mut [Vec<u8>],
        run: &RunJobs<'_>,
    ) -> Result<usize, Refusal> {
        if !(1..=MAX_SCALE).contains(&scale) {
            return Err(Refusal::Scale);
        }
        let parts: Vec<SubPixel> = SubPixel::all(scale).collect();
        let bytes = VramGeometry::DREAMCAST.bytes_usize();
        if memories.len() != parts.len() || memories.iter().any(|memory| memory.len() != bytes) {
            return Err(Refusal::Memory);
        }
        let frame = self.draw(snapshot, &parts)?;
        let software_tiles = AtomicUsize::new(0);
        let mut jobs: Vec<_> = memories
            .iter_mut()
            .zip(parts)
            .enumerate()
            .map(|(index, (memory, sub_pixel))| {
                let part = self.drawn(&frame, index);
                let (plan, software_tiles) = (&frame.plan, &software_tiles);
                let registers = Registers {
                    sub_pixel,
                    ..snapshot.registers
                };
                move || {
                    let snapshot = Snapshot {
                        registers,
                        ..*snapshot
                    };
                    let mut series = Series::for_snapshot(&snapshot);
                    let tiles = part.store(&snapshot, plan, &mut series, &mut into(memory));
                    software_tiles.fetch_add(tiles, Ordering::Relaxed);
                }
            })
            .collect();
        let mut jobs: Vec<_> = jobs.iter_mut().map(|job| job as &mut Job<'_>).collect();
        run(&mut jobs);
        Ok(software_tiles.load(Ordering::Relaxed))
    }

    /// Draws the accumulation buffers of every tile for each of `parts`.
    fn draw(&mut self, snapshot: &Snapshot<'_>, parts: &[SubPixel]) -> Result<Frame, Refusal> {
        if snapshot.memory.len() != VramGeometry::DREAMCAST.bytes_usize() {
            return Err(Refusal::Memory);
        }
        if subnormal(snapshot.registers.background_depth & !0xF) {
            return Err(Refusal::BackgroundDepth);
        }
        let mut series = Series::for_snapshot(snapshot);
        let plan = Plan::new(snapshot, &mut series, parts.len())?;
        self.upload(snapshot, &plan, parts)?;
        self.device.run(
            &mut self.buffers,
            &[
                Dispatch {
                    kernel: &self.set_up,
                    grid: [plan.primitives(), 1],
                },
                Dispatch {
                    kernel: &self.draw,
                    grid: [PIXELS, plan.jobs.len() * parts.len()],
                },
            ],
        )?;
        Ok(Frame { plan, series })
    }

    /// What the device drew for the part with this number.
    fn drawn(&self, frame: &Frame, part: usize) -> Part<'_> {
        let (jobs, pixels) = (frame.plan.jobs.len(), frame.plan.pictures * PIXELS);
        Part {
            pictures: &self.buffers[PICTURES].accumulators()[part * pixels..][..pixels],
            // A tile that failed the set-up failed for every part.
            failed: (0..jobs)
                .map(|job| {
                    [job, part * jobs + job]
                        .into_iter()
                        .any(|index| self.buffers[FAILED].word(index) != 0)
                })
                .collect(),
        }
    }

    fn upload(
        &mut self,
        snapshot: &Snapshot<'_>,
        plan: &Plan,
        parts: &[SubPixel],
    ) -> Result<(), MetalError> {
        self.buffers[MEMORY]
            .bytes_mut()
            .copy_from_slice(snapshot.memory);
        for (index, words) in [
            (UNIFORMS, &uniforms(snapshot, plan, parts)),
            (PRIMITIVES, &plan.primitive_words),
            (PASSES, &plan.pass_words),
            (JOBS, &plan.job_words),
            (FAILED, &vec![0; plan.jobs.len() * parts.len()]),
        ] {
            self.reserve(index, 4 * words.len())?;
            self.buffers[index].write_words(words);
        }
        self.reserve(COVERS, COVER_BYTES * plan.primitives())?;
        self.reserve(PICTURES, PICTURE_BYTES * plan.pictures * parts.len())
    }

    fn reserve(&mut self, index: usize, bytes: usize) -> Result<(), MetalError> {
        if self.buffers[index].bytes().len() < bytes {
            self.buffers[index] = self.device.buffer(bytes.next_power_of_two())?;
        }
        Ok(())
    }
}

/// A frame on the device: what it was asked to draw, and the series for the
/// first part.
struct Frame {
    plan: Plan,
    series: Series,
}

/// What the device drew for one part of a pixel.
struct Part<'a> {
    /// The pictures of the plan, one after the other.
    pictures: &'a [Accumulators],
    /// The tiles that failed the guard.
    failed: Vec<bool>,
}

impl Part<'_> {
    /// Hands every picture to the scaler of the model in region order. The
    /// model draws the tiles that failed the guard. Returns how many there are.
    fn store(
        &self,
        snapshot: &Snapshot<'_>,
        plan: &Plan,
        series: &mut Series,
        mut store: &mut dyn FnMut(usize, &[u8]),
    ) -> usize {
        let mut software_tiles = 0;
        let mut canvas = None;
        let mut pictures = self.pictures.chunks_exact(PIXELS);
        for (planned, &failed) in plan.jobs.iter().zip(&self.failed) {
            let drawn = pictures.by_ref().take(planned.pictures.len());
            if !failed {
                for (control, picture) in planned.pictures.iter().zip(drawn) {
                    series.store_picture(snapshot, *control, picture, &mut store);
                }
                continue;
            }
            // Leaves out the pictures of this tile.
            drawn.for_each(drop);
            software_tiles += 1;
            let canvas = canvas.get_or_insert_with(Box::<Canvas>::default);
            canvas.begin(planned.job);
            loop {
                canvas.draw(snapshot);
                let Some((control, picture)) = canvas.picture() else {
                    break;
                };
                series.store_picture(snapshot, control, picture, &mut store);
            }
        }
        series.finish(snapshot, &mut store);
        software_tiles
    }
}

fn into(memory: &mut [u8]) -> impl FnMut(usize, &[u8]) {
    move |at, bytes| memory[at..at + bytes.len()].copy_from_slice(bytes)
}

/// The shader with the bump tables of the model.
fn source() -> String {
    let list = |values: &[u16]| {
        values.iter().fold(String::new(), |mut list, value| {
            let _ = write!(list, "{value},");
            list
        })
    };
    include_str!("shader.metal")
        .replace("MAX_PARTS", &MAX_PARTS.to_string())
        .replace("/*SIN_ELEVATION*/", &list(&SIN_ELEV))
        .replace("/*COS_QUADRANT*/", &list(&COS_Q64))
}

/// Pairs for the device check: every combination of notable numbers, then a
/// fixed pseudo-random sequence with exponents near each other.
fn pairs() -> Vec<u32> {
    const NOTABLE: [u32; 20] = [
        0x0000_0000,
        0x8000_0000,
        0x0000_0001,
        0x807F_FFFF,
        0x0080_0000,
        0x8080_0001,
        0x0100_0000,
        0x3F00_0000,
        0x3F80_0000,
        0xBF80_0000,
        0x3F80_0001,
        0x3F7F_FFFF,
        0x4040_0000,
        0x42FE_0000,
        0x4B7F_FFFF,
        0x7F7F_FFFF,
        0xFF7F_FFFF,
        0x7F80_0000,
        0xFF80_0000,
        0x7FC0_0000,
    ];
    let mut words = Vec::new();
    for one in NOTABLE {
        for other in NOTABLE {
            words.extend([one, other]);
        }
    }
    let mut state = 0x2545_F491_u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for round in 0..8192 {
        let (one, other) = (next(), next());
        // Half of the pairs have close exponents, where addition rounds.
        let other = if round % 2 == 0 {
            other & 0x807F_FFFF
                | (one & 0x7F80_0000).wrapping_add((other >> 26) << 23) & 0x7F80_0000
        } else {
            other
        };
        words.extend([one, other]);
    }
    words
}

/// Compares the device with the numbers of the model. A result may differ only
/// where the guard of the kernels rejects it.
fn check_arithmetic(device: &Device, kernel: &Kernel) -> Result<(), MetalError> {
    let words = pairs();
    let count = words.len() / 2;
    let mut buffers = [device.buffer(8 * count)?, device.buffer(20 * count)?];
    buffers[0].write_words(&words);
    device.run(
        &mut buffers,
        &[Dispatch {
            kernel,
            grid: [count, 1],
        }],
    )?;
    let agrees = |index: usize, pair: &[u32]| {
        let (a, b) = (Real::from_bits(pair[0]), Real::from_bits(pair[1]));
        let rejected = buffers[1].word(5 * index + 4);
        [a + b, a - b, a * b, a / b]
            .into_iter()
            .enumerate()
            .all(|(n, expected)| {
                let result = Real::from_bits(buffers[1].word(5 * index + n));
                rejected >> n & 1 != 0
                    || result.bits() == expected.bits()
                    || result.is_nan() && expected.is_nan()
            })
    };
    if words
        .chunks_exact(2)
        .enumerate()
        .all(|(index, pair)| agrees(index, pair))
    {
        Ok(())
    } else {
        Err(MetalError::Arithmetic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The guard must not reject ordinary numbers, or every tile would go back
    /// to the model.
    #[test]
    fn the_guard_accepts_ordinary_numbers() {
        let device = match Device::open() {
            Ok(device) => device,
            Err(error) => {
                eprintln!("skipped: {error}");
                return;
            }
        };
        let [arithmetic] = device.kernels(&source(), ["arithmetic"]).unwrap();
        let mut buffers = [device.buffer(16).unwrap(), device.buffer(40).unwrap()];
        let numbers = [3.0_f32, 7.0, -0.0, 640.0].map(f32::to_bits);
        buffers[0].write_words(&numbers);
        let dispatch = Dispatch {
            kernel: &arithmetic,
            grid: [2, 1],
        };
        device.run(&mut buffers, &[dispatch]).unwrap();
        let results: Vec<u32> = (0..10).map(|index| buffers[1].word(index)).collect();
        let quotient = (3.0_f32 / 7.0).to_bits();
        assert_eq!(
            results[..5],
            [
                10.0_f32.to_bits(),
                (-4.0_f32).to_bits(),
                21.0_f32.to_bits(),
                quotient,
                0
            ]
        );
        assert_eq!(results[9], 0);
    }
}
