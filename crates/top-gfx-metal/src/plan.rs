// SPDX-License-Identifier: MPL-2.0
//! The work of one frame as flat arrays, in the layout that the kernels read.

use top_pvr2::number::Real;
use top_pvr2::scene::{ListPointer, Registers, Snapshot, SubPixel, TILE_PIXELS};
use top_pvr2::series::{Job, Series};
use top_pvr2_format::bit;
use top_pvr2_format::region::{RegionControl, RegionEntry};

use crate::{MAX_SCALE, Refusal};

/// Limit of the primitives of a frame. A tile that lists a primitive counts it
/// once.
pub const MAX_PRIMITIVES: usize = 1 << 18;

/// Limit of the entries of the region array. A picture of 640 by 480 has 300
/// tiles.
pub const MAX_REGIONS: usize = 1 << 16;

/// Limit of the pictures that the tiles write, counted once for each part of a
/// pixel. It keeps the buffer for them at 128 MiB. The region array has no limit
/// of its own: it can fill the texture memory.
pub const MAX_PICTURES: usize = 1 << 14;

/// Limit of the parts of a pixel, as in `Uniforms` of the shader.
pub const MAX_PARTS: usize = (MAX_SCALE * MAX_SCALE) as usize;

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
    /// Lists the work of `snapshot` for a device that draws `parts` of each
    /// pixel. `series` is at its end afterwards.
    pub fn new(
        snapshot: &Snapshot<'_>,
        series: &mut Series,
        parts: usize,
    ) -> Result<Self, Refusal> {
        let mut plan = Self::default();
        while let Some(job) = series.next_job(snapshot) {
            let first = plan.passes();
            let mut pictures = Vec::new();
            for region in job.entries(snapshot) {
                plan.pass(snapshot, &region)?;
                if !region.control.no_flush() {
                    pictures.push(region.control);
                    plan.pictures += 1;
                    if plan.pictures * parts > MAX_PICTURES {
                        return Err(Refusal::TooManyRegions);
                    }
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
        if self.passes() == MAX_REGIONS {
            return Err(Refusal::TooManyRegions);
        }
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

/// The registers, the palette, the fog table and the sampling points of `parts`
/// in the layout of `Uniforms`.
pub fn uniforms(snapshot: &Snapshot<'_>, plan: &Plan, parts: &[SubPixel]) -> Vec<u32> {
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
        // The plan has fewer of both than its limits.
        u32::try_from(plan.jobs.len()).unwrap_or(0),
        u32::try_from(plan.pictures).unwrap_or(0),
    ];
    words.extend(snapshot.palette);
    words.extend(snapshot.fog_table);
    let mut points = [0; 4 * MAX_PARTS];
    for (point, &sub_pixel) in points.chunks_exact_mut(4).zip(parts) {
        let part = Registers {
            sub_pixel,
            ..*registers
        };
        let ([x, y], [u, v]) = (part.sample(), part.shading_sample());
        point.copy_from_slice(&[x, y, u, v].map(Real::bits));
    }
    words.extend(points);
    words
}

fn word(value: usize) -> Result<u32, Refusal> {
    // The top bit of a pass number is the quad flag.
    match u32::try_from(value) {
        Ok(value) if !bit(value, 31) => Ok(value),
        _ => Err(Refusal::TooManyPrimitives),
    }
}

#[cfg(test)]
mod tests {
    use top_pvr2_format::VramGeometry;

    use super::*;

    /// A region array of `entries` without a list and without an end: it fills
    /// the memory when `entries` is `None`.
    fn plan(control: u32, entries: Option<usize>, parts: usize) -> Result<Plan, Refusal> {
        const LAST: u32 = 1 << 31;
        const EMPTY: u32 = 1 << 31;
        let geometry = VramGeometry::DREAMCAST;
        let mut memory = vec![0; geometry.bytes_usize()];
        let mut put = |word: u32, value: u32| {
            let place = geometry.place_narrow(4 * word);
            memory[place..place + 4].copy_from_slice(&value.to_le_bytes());
        };
        let room = geometry.words() / 6;
        let count = entries.map_or(room, |entries| u32::try_from(entries).unwrap());
        for entry in 0..count {
            let last = entries.is_some() && entry + 1 == count;
            put(6 * entry, control | if last { LAST } else { 0 });
            for list in 1..6 {
                put(6 * entry + list, EMPTY);
            }
        }
        let snapshot = Snapshot {
            memory: &memory,
            palette: &[0; 1024],
            fog_table: &[0; 128],
            registers: Registers {
                param_config: 1 << 21,
                ..Registers::default()
            },
        };
        Plan::new(&snapshot, &mut Series::for_snapshot(&snapshot), parts)
    }

    fn refusal(plan: Result<Plan, Refusal>) -> Option<Refusal> {
        plan.err()
    }

    #[test]
    fn a_frame_has_a_limited_number_of_pictures() {
        assert_eq!(plan(0, Some(300), 16).unwrap().pictures, 300);
        assert_eq!(
            plan(0, Some(MAX_PICTURES), 1).unwrap().pictures,
            MAX_PICTURES
        );
        for (entries, parts) in [
            (Some(MAX_PICTURES + 1), 1),
            (Some(MAX_PICTURES / 16 + 1), 16),
            // The memory full of entries that all write a picture.
            (None, 1),
        ] {
            let refusal = refusal(plan(0, entries, parts));
            assert_eq!(refusal, Some(Refusal::TooManyRegions), "{entries:?}");
        }
    }

    #[test]
    fn a_frame_has_a_limited_number_of_regions() {
        const NO_FLUSH: u32 = 1 << 28;
        let full = plan(NO_FLUSH, Some(MAX_REGIONS), 1).unwrap();
        assert_eq!((full.passes(), full.pictures), (MAX_REGIONS, 0));
        let refusal = refusal(plan(NO_FLUSH, None, 1));
        assert_eq!(refusal, Some(Refusal::TooManyRegions));
    }
}
