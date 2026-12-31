// SPDX-License-Identifier: MPL-2.0
//! The work of one frame as flat arrays, in the layout that the kernels read.

use top_pvr2::scene::{ListPointer, Snapshot, TILE_PIXELS};
use top_pvr2::series::{Job, Series};
use top_pvr2_format::bit;
use top_pvr2_format::region::{RegionControl, RegionEntry};

use crate::Refusal;

/// Limit of the primitives of a frame. A tile that lists a primitive counts it
/// once.
pub const MAX_PRIMITIVES: usize = 1 << 18;

/// Words of a pass: corner, flags, job, picture and the limits of five lists.
const PASS_WORDS: usize = 11;
const PASS_KEEP_Z: u32 = 1;
const PASS_FLUSH: u32 = 2;
const PASS_PRE_SORTED: u32 = 4;
const QUAD: u32 = 1 << 31;

/// One tile and the pictures it writes.
pub struct PlannedJob {
    pub job: Job,
    /// Controls of the entries that write a picture, in order.
    pub pictures: Vec<RegionControl>,
}

/// The arrays of a frame.
#[derive(Default)]
pub struct Plan {
    pub jobs: Vec<PlannedJob>,
    /// First and end pass of each job.
    pub job_words: Vec<u32>,
    pub pass_words: Vec<u32>,
    /// Tag, then pass with the quad flag in bit 31.
    pub primitive_words: Vec<u32>,
    pub pictures: usize,
}

impl Plan {
    /// Lists the work of `snapshot`. `series` is at its end afterwards.
    pub fn new(snapshot: &Snapshot<'_>, series: &mut Series) -> Result<Self, Refusal> {
        let mut plan = Self::default();
        while let Some(job) = series.next_job(snapshot) {
            let first = plan.passes();
            let mut pictures = Vec::new();
            for region in job.entries(snapshot) {
                plan.pass(snapshot, &region)?;
                if !region.control.no_flush() {
                    pictures.push(region.control);
                    plan.pictures += 1;
                }
            }
            plan.job_words.extend([word(first)?, word(plan.passes())?]);
            plan.jobs.push(PlannedJob { job, pictures });
        }
        Ok(plan)
    }

    fn passes(&self) -> usize {
        self.pass_words.len() / PASS_WORDS
    }

    pub fn primitives(&self) -> usize {
        self.primitive_words.len() / 2
    }

    fn pass(&mut self, snapshot: &Snapshot<'_>, region: &RegionEntry) -> Result<(), Refusal> {
        let control = region.control;
        let pass = word(self.passes())?;
        let mut flags = 0;
        for (flag, set) in [
            (PASS_KEEP_Z, control.keep_z()),
            (PASS_FLUSH, !control.no_flush()),
            (PASS_PRE_SORTED, snapshot.pre_sorted(region)),
        ] {
            if set {
                flags |= flag;
            }
        }
        let mut words = [0; PASS_WORDS];
        words[..5].copy_from_slice(&[
            control.tile_x() * TILE_PIXELS,
            control.tile_y() * TILE_PIXELS,
            flags,
            word(self.jobs.len())?,
            word(self.pictures)?,
        ]);
        words[5] = word(self.primitives())?;
        for (list, end) in region.lists.into_iter().zip(&mut words[6..]) {
            self.list(snapshot, list, pass)?;
            *end = word(self.primitives())?;
        }
        self.pass_words.extend(words);
        Ok(())
    }

    fn list(
        &mut self,
        snapshot: &Snapshot<'_>,
        list: ListPointer,
        pass: u32,
    ) -> Result<(), Refusal> {
        for object in snapshot.objects(list) {
            for (tag, quad) in snapshot.primitives(object).keys() {
                if self.primitives() == MAX_PRIMITIVES {
                    return Err(Refusal::TooManyPrimitives);
                }
                let quad = if quad { QUAD } else { 0 };
                self.primitive_words.extend([tag.0, pass | quad]);
            }
        }
        Ok(())
    }
}

/// Whether the device may treat this number as zero although it is not.
pub const fn subnormal(word: u32) -> bool {
    word & 0x7F80_0000 == 0 && word & 0x007F_FFFF != 0
}

/// The registers, the palette and the fog table in the layout of `Uniforms`.
pub fn uniforms(snapshot: &Snapshot<'_>) -> Vec<u32> {
    let registers = &snapshot.registers;
    let two_volumes = registers.two_volumes();
    let mut words = vec![
        registers.param_base & 0x00F0_0000,
        u32::from(two_volumes),
        registers.half_offset,
        registers.cull,
        registers.background_depth & !0xF,
        registers.background_tag,
        registers.intensity(),
        registers.palette_control,
        top_pvr2_format::texture::stride_width(registers.texture_control),
        registers.fog_table_colour,
        registers.fog_vertex_colour,
        registers.fog_density().bits(),
        registers.clamp_max,
        registers.clamp_min,
        registers.alpha_reference,
        0,
    ];
    words.extend(snapshot.palette);
    words.extend(snapshot.fog_table);
    words
}

fn word(value: usize) -> Result<u32, Refusal> {
    // The top bit of a pass number is the quad flag.
    match u32::try_from(value) {
        Ok(value) if !bit(value, 31) => Ok(value),
        _ => Err(Refusal::TooManyPrimitives),
    }
}
