// SPDX-License-Identifier: MPL-2.0
//! The Atari Jaguar video viewers' data (F-JAG-DBG2a): object lists, line
//! buffers, CLUT and video timing.
//!
//! # Overview
//!
//! The per-line object record is opt-in. Nothing is recorded until
//! [`super::Probe::set_jag_video`] turns it on, which moves a session from the
//! play path to the observed path. Records are host-only session metadata:
//! never serialized, never part of a savestate or a digest. The registers,
//! CLUT and line buffers in the same view are peeks at the current cut.
//!
//! A line is one Object Processor pass, keyed by the halfline count latched at
//! its display start. It is what the OP fetched and stored, so it survives the
//! list writeback that consumes HEIGHT and DATA during the field. Field
//! layouts follow the OP contract in `top-tom`.

use alloc::{sync::Arc, vec::Vec};

/// Words in one physical line buffer.
pub const JAG_LINE_WORDS: usize = 720;

/// How a recorded pass ended.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum JagOpEnd {
    /// The cut falls inside the pass.
    #[default]
    Running,
    /// The list stopped, or reached the runaway object limit.
    Finished,
    /// The next display start arrived first.
    CutOff,
}

/// What a type-3 object did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JagOpBranch {
    /// The 3-bit condition code.
    pub condition: u8,
    pub ypos: u16,
    pub target: u32,
    pub taken: bool,
}

/// One object the OP visited, as the phrases it fetched.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct JagOpObject {
    pub address: u32,
    pub header: u64,
    pub attributes: Option<u64>,
    pub scale: Option<u64>,
    /// Where the list continued. `None` at its end or an unfinished object.
    pub next: Option<u32>,
    /// A type-3 object's condition held.
    pub taken: bool,
    /// Line-buffer words stored.
    pub words: u16,
    /// System ticks from this header's arrival to the next one's.
    pub ticks: u64,
}

impl JagOpObject {
    #[must_use]
    pub const fn kind(&self) -> u8 {
        (self.header & 7) as u8
    }

    #[must_use]
    pub const fn is_bitmap(&self) -> bool {
        self.kind() <= 1
    }

    #[must_use]
    pub const fn kind_name(&self) -> &'static str {
        match self.kind() {
            0 => "Bitmap",
            1 => "Scaled",
            2 => "GPU",
            3 => "Branch",
            4 => "Stop",
            _ => "Reserved",
        }
    }

    /// In halflines.
    #[must_use]
    pub const fn ypos(&self) -> u16 {
        ((self.header >> 3) & 0x7ff) as u16
    }

    /// Source rows left.
    #[must_use]
    pub const fn height(&self) -> u16 {
        ((self.header >> 14) & 0x3ff) as u16
    }

    #[must_use]
    pub const fn link(&self) -> u32 {
        (self.address & 0xc0_0000) | (((self.header >> 24) & 0x7ffff) as u32) << 3
    }

    /// Byte address of the current source row.
    #[must_use]
    pub const fn data(&self) -> u32 {
        (((self.header >> 43) as u32) << 3) & 0xff_ffff
    }

    /// Signed destination start in line-buffer words.
    #[must_use]
    pub fn x(&self) -> Option<i16> {
        self.attributes
            .map(|a| i16::from_ne_bytes((((a & 0xfff) as u16) << 4).to_ne_bytes()) >> 4)
    }

    /// Depth code 0 through 5, for 1 to 24 bits per pixel.
    #[must_use]
    pub fn depth(&self) -> Option<u8> {
        self.attributes.map(|a| ((a >> 12) & 7) as u8)
    }

    #[must_use]
    pub fn bits_per_pixel(&self) -> Option<u8> {
        self.depth()
            .filter(|depth| *depth < 6)
            .map(|depth| if depth == 5 { 32 } else { 1 << depth })
    }

    #[must_use]
    pub fn pitch(&self) -> Option<u8> {
        self.attributes.map(|a| ((a >> 15) & 7) as u8)
    }

    /// Phrases from one source row to the next.
    #[must_use]
    pub fn dwidth(&self) -> Option<u16> {
        self.attributes.map(|a| ((a >> 18) & 0x3ff) as u16)
    }

    /// Phrases fetched per row.
    #[must_use]
    pub fn iwidth(&self) -> Option<u16> {
        self.attributes.map(|a| ((a >> 28) & 0x3ff) as u16)
    }

    #[must_use]
    pub fn palette_index(&self) -> Option<u8> {
        self.attributes.map(|a| ((a >> 38) & 0x7f) as u8)
    }

    #[must_use]
    pub fn first_pixel(&self) -> Option<u8> {
        self.attributes.map(|a| ((a >> 49) & 0x3f) as u8)
    }

    /// REFLECT, RMW, TRANS and RELEASE.
    #[must_use]
    pub fn flags(&self) -> Option<[bool; 4]> {
        self.attributes
            .map(|a| [45, 46, 47, 48].map(|bit| a >> bit & 1 != 0))
    }

    /// HSCALE, VSCALE and REMAINDER in unsigned 3.5 fixed point.
    #[must_use]
    pub fn scaling(&self) -> Option<[u8; 3]> {
        self.scale.map(|scale| {
            let [h, v, remainder, ..] = scale.to_le_bytes();
            [h, v, remainder]
        })
    }

    #[must_use]
    pub fn branch(&self) -> Option<JagOpBranch> {
        (self.kind() == 3).then(|| JagOpBranch {
            condition: ((self.header >> 14) & 7) as u8,
            ypos: self.ypos(),
            target: self.link(),
            taken: self.taken,
        })
    }
}

/// One Object Processor pass.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct JagOpLine {
    /// Halfline count latched for the pass.
    pub vc: u16,
    /// HC at the display start.
    pub hc: u16,
    /// Reference tick of the display start.
    pub at: u64,
    pub olp: u32,
    pub vmode: u16,
    pub end: JagOpEnd,
    /// System ticks the pass ran for.
    pub ticks: u64,
    /// Phrases read and written on the bus.
    pub phrases: u32,
    pub objects: Vec<JagOpObject>,
    /// Objects past the record's bound.
    pub omitted: u32,
    /// Words the OP stored, [`JAG_LINE_WORDS`] long.
    pub words: Vec<u16>,
    /// The object that last stored each word, as its index plus one. Zero
    /// marks a word the pass did not store.
    pub owners: Vec<u16>,
    /// `words` decoded to RGB under the pass's VMODE.
    pub rgb: Vec<[u8; 3]>,
}

impl JagOpLine {
    /// The object that drew `word`, with its index in [`Self::objects`].
    /// `None` also for a word an omitted object drew.
    #[must_use]
    pub fn object_at(&self, word: usize) -> Option<(u16, &JagOpObject)> {
        let index = self.owners.get(word)?.checked_sub(1)?;
        Some((index, self.objects.get(usize::from(index))?))
    }
}

/// The source rows an object had left when first recorded, read from memory
/// at the current cut.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct JagBitmap {
    pub width: u16,
    pub height: u16,
    /// Row by row. `None` is a transparent or unreadable pixel.
    pub pixels: Vec<Option<[u8; 3]>>,
}

/// A Tom interrupt source that was raised.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct JagVideoIrq {
    pub at: u64,
    /// INT1 source bits: video, GPU, OP stop, PIT, Jerry.
    pub sources: u8,
    pub hc: u16,
    pub vc: u16,
}

/// Selects the object whose bitmap a view previews.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct JagVideoRequest {
    /// A line's VC and an index into its objects.
    pub object: Option<(u16, u16)>,
}

/// The video viewers' snapshot.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct JagVideoView {
    /// Whether passes and interrupts are being recorded.
    pub recording: bool,
    pub cut: u64,
    pub hc: u16,
    pub vc: u16,
    pub int1_pending: u8,
    pub int1_enabled: u8,
    pub olp: u32,
    pub object_flag: bool,
    /// Programmed video registers by name, in address order.
    pub registers: Vec<(&'static str, u16)>,
    pub clut: Vec<u16>,
    /// Each CLUT word decoded as CRY16.
    pub clut_cry: Vec<[u8; 3]>,
    /// Each CLUT word decoded as RGB16.
    pub clut_rgb: Vec<[u8; 3]>,
    /// Physical buffers A and B.
    pub buffers: [Vec<u16>; 2],
    /// Both buffers decoded under the current VMODE.
    pub buffer_rgb: [Vec<[u8; 3]>; 2],
    /// The bank video is scanning out: 0 is A.
    pub scan_bank: u8,
    /// Recorded passes in VC order.
    pub lines: Vec<Arc<JagOpLine>>,
    /// Newest last.
    pub irqs: Vec<JagVideoIrq>,
    /// Blitter commands of the last complete field.
    pub blits: super::JagBlitFrame,
    /// Blitter commands of the field in progress.
    pub blits_running: super::JagBlitFrame,
    pub bitmap: Option<JagBitmap>,
}

impl JagVideoView {
    #[must_use]
    pub fn line(&self, vc: u16) -> Option<&JagOpLine> {
        self.lines
            .binary_search_by_key(&vc, |line| line.vc)
            .ok()
            .map(|index| &*self.lines[index])
    }
}
