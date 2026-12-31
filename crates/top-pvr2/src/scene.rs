// SPDX-License-Identifier: MPL-2.0
//! # Snapshot, region array and object lists
//!
//! ## Overview
//!
//! [`Snapshot`] is the input of a render. [`Snapshot::regions`] walks the region
//! array and [`Snapshot::objects`] one object list. The layouts are in
//! `top_pvr2_format::region`. (official \[1] §3.7.7, §3.7.8, confidence high)
//!
//! All addresses are on the 32-bit path of the texture memory. The memory is
//! one block in the order of the 64-bit path, as `top-holly` keeps it: 8 MiB
//! on Dreamcast ([`VramGeometry::DREAMCAST`]) or 16 MiB on NAOMI / NAOMI 2
//! ([`VramGeometry::NAOMI`], U-5841).
//!
//! ## Behaviour and quirks
//!
//! 1. The region array starts at `REGION_BASE` and ends with the entry that has
//!    the last-region bit. That entry is drawn too. (official \[1] §3.7.7,
//!    confidence high)
//! 2. Bit 21 of `FPU_PARAM_CFG` selects entries of six words, with a
//!    punch-through list and a sort mode of their own. Entries of five words
//!    take the sort mode from bit 0 of `ISP_FEED_CFG`. (official \[1] §3.4.2,
//!    confidence high)
//! 3. An object list goes on in another block at a link, and ends at a link
//!    with the end bit. (official \[1] §3.7.8, confidence high)
//! 4. An entry with the code `110` draws nothing. (U-5225)
//! 5. A walk stops when it has read as many words as the populated VRAM has
//!    (`geometry.words()`). The chip would not stop. (U-5237)
//! 6. [`SubPixel`] is not of the chip. A host that shows a finer picture draws
//!    the frame once for each part of a pixel, as a chip whose pixels are that
//!    much smaller would sample them. The mip-map level comes from the change
//!    of the texture coordinates over a whole pixel, calculated at the place of
//!    the part. The dither pattern is that of the whole pixel. Such a picture
//!    never goes into the memory of a machine. (`choice`, ADR-0096)
//!
//! ## Known unknowns
//!
//! U-5225, U-5237, and U-5841 (16 MiB NAOMI narrow-view page/bank layout).
//!
//! ## References
//!
//! See the crate root (`docs/research/naomi/README.md`, `plan.md` §2.2, and
//! `U-5841`).

pub use top_pvr2_format::region::{ListPointer, ObjectEntry, RegionEntry, TILE_PIXELS};
use top_pvr2_format::{VramGeometry, bit};

use crate::number::Real;

/// Raw values of the registers that a render reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Registers {
    /// `PARAM_BASE`.
    pub param_base: u32,
    /// `REGION_BASE`.
    pub region_base: u32,
    /// `FPU_SHAD_SCALE`.
    pub shadow_scale: u32,
    /// `FPU_CULL_VAL`.
    pub cull: u32,
    /// `FPU_PARAM_CFG`.
    pub param_config: u32,
    /// `HALF_OFFSET`.
    pub half_offset: u32,
    /// `ISP_BACKGND_D`.
    pub background_depth: u32,
    /// `ISP_BACKGND_T`.
    pub background_tag: u32,
    /// `ISP_FEED_CFG`.
    pub feed_config: u32,
    /// `TEXT_CONTROL`.
    pub texture_control: u32,
    /// `PAL_RAM_CTRL`.
    pub palette_control: u32,
    /// `FOG_COL_RAM`.
    pub fog_table_colour: u32,
    /// `FOG_COL_VERT`.
    pub fog_vertex_colour: u32,
    /// `FOG_DENSITY`.
    pub fog_density: u32,
    /// `FOG_CLAMP_MAX`.
    pub clamp_max: u32,
    /// `FOG_CLAMP_MIN`.
    pub clamp_min: u32,
    /// `PT_ALPHA_REF`.
    pub alpha_reference: u32,
    /// `FB_W_CTRL`.
    pub write_control: u32,
    /// `FB_W_LINESTRIDE`.
    pub write_stride: u32,
    /// `FB_W_SOF1` and `FB_W_SOF2`.
    pub write_start: [u32; 2],
    /// `FB_X_CLIP`.
    pub clip_x: u32,
    /// `FB_Y_CLIP`.
    pub clip_y: u32,
    /// `SCALER_CTL`.
    pub scaler: u32,
    /// `Y_COEFF`.
    pub y_coeff: u32,
    /// Not a register: which part of each pixel the picture shows. A machine
    /// leaves it at [`SubPixel::WHOLE`].
    pub sub_pixel: SubPixel,
}

/// The part of a pixel that a picture shows (quirk 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubPixel {
    scale: u32,
    column: u32,
    row: u32,
}

impl SubPixel {
    /// The pixel of the chip.
    pub const WHOLE: Self = Self {
        scale: 1,
        column: 0,
        row: 0,
    };

    /// The parts of a pixel that is `scale` parts wide and high, by rows.
    pub fn all(scale: u32) -> impl Iterator<Item = Self> {
        (0..scale * scale).map(move |part| Self {
            scale,
            column: part % scale,
            row: part / scale,
        })
    }

    /// Where the part is sampled, counted from the corner of the pixel: at its
    /// centre or at its corner.
    #[must_use]
    pub fn point(self, centre: bool) -> [Real; 2] {
        let inside = if centre { Real::HALF } else { Real::ZERO };
        [self.column, self.row]
            .map(|place| (Real::from_whole(place) + inside) / Real::from_whole(self.scale))
    }
}

impl Default for SubPixel {
    fn default() -> Self {
        Self::WHOLE
    }
}

impl Registers {
    /// Entries of the region array have six words.
    #[must_use]
    pub const fn region_type2(&self) -> bool {
        bit(self.param_config, 21)
    }

    /// Polygons with the shadow bit have a second set of parameters
    /// (parameter selection volume mode). Otherwise area 1 is darker.
    #[must_use]
    pub const fn two_volumes(&self) -> bool {
        !bit(self.shadow_scale, 8)
    }
}

/// Everything a render reads.
#[derive(Clone, Copy, Debug)]
pub struct Snapshot<'a> {
    /// Texture memory (8 MiB on Dreamcast, 16 MiB on NAOMI), in the order of
    /// the 64-bit path.
    pub memory: &'a [u8],
    /// `PALETTE_RAM`.
    pub palette: &'a [u32; 1024],
    /// `FOG_TABLE`.
    pub fog_table: &'a [u32; 128],
    pub registers: Registers,
}

impl<'a> Snapshot<'a> {
    /// Builds a snapshot explicitly bounded to `geometry` (`8 MiB` Dreamcast
    /// or `16 MiB` NAOMI), slicing `memory` to `geometry.bytes_usize()`.
    ///
    /// # Panics
    ///
    /// When `memory` is shorter than `geometry.bytes()`.
    #[must_use]
    pub fn with_geometry(
        memory: &'a [u8],
        palette: &'a [u32; 1024],
        fog_table: &'a [u32; 128],
        registers: Registers,
        geometry: VramGeometry,
    ) -> Self {
        Self {
            memory: &memory[..geometry.bytes_usize()],
            palette,
            fog_table,
            registers,
        }
    }

    /// Physical VRAM geometry inferred from [`Self::memory`]:
    /// [`VramGeometry::NAOMI`] when `memory.len() >= 16 MiB`, otherwise
    /// [`VramGeometry::DREAMCAST`].
    #[must_use]
    pub const fn geometry(&self) -> VramGeometry {
        VramGeometry::from_memory_len(self.memory.len())
    }

    /// The word at `address` on the 32-bit path, using [`Self::geometry`].
    ///
    /// # Panics
    ///
    /// When the memory is shorter than `self.geometry().bytes()`.
    #[must_use]
    pub fn word(&self, address: u32) -> u32 {
        self.word_with(address, self.geometry())
    }

    /// The word at `address` on the 32-bit path under an explicit `geometry`.
    ///
    /// # Panics
    ///
    /// When the memory is shorter than `geometry.bytes()`.
    #[must_use]
    pub fn word_with(&self, address: u32, geometry: VramGeometry) -> u32 {
        let place = geometry.place_narrow(address & !3);
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&self.memory[place..place + 4]);
        u32::from_le_bytes(bytes)
    }

    /// The entries of the region array, in drawing order.
    #[must_use]
    pub const fn regions(self) -> Regions<'a> {
        let (next, left) = Regions::start_with(&self.registers, self.geometry());
        Regions::resume(self, next, left)
    }

    /// The objects of a list, in the order of the list, without the links.
    #[must_use]
    pub const fn objects(self, list: ListPointer) -> Objects<'a> {
        let (next, left) = match list.address() {
            Some(address) => (address, self.geometry().words()),
            None => (0, 0),
        };
        Objects {
            snapshot: self,
            next,
            left,
        }
    }

    /// Whether the translucent polygons of `region` are drawn in list order
    /// (quirk 2).
    #[must_use]
    pub const fn pre_sorted(&self, region: &RegionEntry) -> bool {
        if self.registers.region_type2() {
            region.control.pre_sort()
        } else {
            bit(self.registers.feed_config, 0)
        }
    }
}

/// See [`Snapshot::regions`].
#[derive(Clone, Debug)]
pub struct Regions<'a> {
    snapshot: Snapshot<'a>,
    next: u32,
    /// Words that the walk may still read.
    left: u32,
}

impl<'a> Regions<'a> {
    /// Address of the first entry, and the words that a walk may read under
    /// `geometry`.
    pub(crate) const fn start_with(registers: &Registers, geometry: VramGeometry) -> (u32, u32) {
        (registers.region_base & 0x00FF_FFFC, geometry.words())
    }

    /// The walk from a [`position`](Self::position) on.
    pub(crate) const fn resume(snapshot: Snapshot<'a>, next: u32, left: u32) -> Self {
        Self {
            snapshot,
            next,
            left,
        }
    }

    pub(crate) const fn position(&self) -> (u32, u32) {
        (self.next, self.left)
    }

    /// Byte address of the next header on the 32-bit path, before mirroring.
    #[must_use]
    pub const fn address(&self) -> u32 {
        self.next
    }
}

impl Iterator for Regions<'_> {
    type Item = RegionEntry;

    fn next(&mut self) -> Option<RegionEntry> {
        let type2 = self.snapshot.registers.region_type2();
        let count = if type2 { 6 } else { 5 };
        self.left = self.left.checked_sub(count)?;
        let mut words = [0; 6];
        for word in words.iter_mut().take(count as usize) {
            *word = self.snapshot.word(self.next);
            self.next = self.next.wrapping_add(4);
        }
        let entry = RegionEntry::parse(&words, type2);
        if entry.control.last() {
            self.left = 0;
        }
        Some(entry)
    }
}

/// See [`Snapshot::objects`].
#[derive(Clone, Debug)]
pub struct Objects<'a> {
    snapshot: Snapshot<'a>,
    next: u32,
    /// Words that the walk may still read.
    left: u32,
}

impl Objects<'_> {
    /// Advance one word, including links, the end marker and unknown codes.
    /// Returns its 32-bit path byte address, raw word and interpretation.
    /// This and the drawing iterator share the cursor and walk limit.
    ///
    /// # Panics
    /// When the memory of the snapshot is shorter than 8 MiB.
    pub fn next_word(&mut self) -> Option<(u32, u32, ObjectEntry)> {
        self.left = self.left.checked_sub(1)?;
        let address = self.next;
        let word = self.snapshot.word(address);
        let entry = ObjectEntry::parse(word);
        self.next = address.wrapping_add(4);
        match entry {
            ObjectEntry::Link {
                end_of_list: true, ..
            } => self.left = 0,
            ObjectEntry::Link { next, .. } => self.next = next,
            _ => {}
        }
        Some((address, word, entry))
    }
}

impl Iterator for Objects<'_> {
    type Item = ObjectEntry;

    fn next(&mut self) -> Option<ObjectEntry> {
        loop {
            let (_, _, entry) = self.next_word()?;
            match entry {
                ObjectEntry::Link { .. } | ObjectEntry::Undocumented(_) => {}
                _ => return Some(entry),
            }
        }
    }
}
