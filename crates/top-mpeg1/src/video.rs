// SPDX-License-Identifier: MPL-2.0
//! Sequence, group and picture layers, reference handling and saved state.

use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};

use crate::bits::Bits;
use crate::picture::{Picture, next_start_code};
use crate::tables::{DEFAULT_INTER, DEFAULT_INTRA};

/// Largest picture of a constrained-parameter stream, in macroblocks.
pub const MAX_MACROBLOCKS: usize = 396;
/// Bytes of one frame store: luminance, then Cb, then Cr.
pub const FRAME_BYTES: usize = MAX_MACROBLOCKS * 384;
/// Capacity of the coded data buffer. A constrained-parameter picture needs at
/// most 40 KiB (`vbv_buffer_size` 20).
pub const CODED_BYTES: usize = 64 * 1024;

const MAX_WIDTH: u16 = 768;
const MAX_HEIGHT: u16 = 576;
/// Frame store of B pictures. Stores 0 and 1 hold the reference pictures.
const BIDIRECTIONAL_STORE: u8 = 2;
/// `shown` value while there is no picture to show.
const NOTHING: u8 = 3;

const fn id(key: u8) -> MemId {
    MemId {
        path: Video::CHUNK,
        key,
    }
}
const CODED: MemId = id(1);
const FRAMES: [MemId; 3] = [id(2), id(3), id(4)];

const PICTURE_START: u8 = 0x00;
const USER_DATA: u8 = 0xb2;
const SEQUENCE_HEADER: u8 = 0xb3;
const SEQUENCE_ERROR: u8 = 0xb4;
const EXTENSION: u8 = 0xb5;
const SEQUENCE_END: u8 = 0xb7;
const GROUP_START: u8 = 0xb8;

/// `picture_coding_type` \[1] §2.4.3.4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum PictureKind {
    Intra = 1,
    Predicted = 2,
    Bidirectional = 3,
}

/// Which reference to hold if a B picture between two references is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reference {
    Earlier,
    Later,
}

/// Active sequence parameters \[1] §2.4.3.2. With an out-of-band format,
/// fields absent from [`Video::begin_sequence`] are zero or false.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Sequence {
    /// Displayed size in luminance samples. Both are 0 without a format.
    #[id(1)]
    pub width: u16,
    #[id(2)]
    pub height: u16,
    /// `pel_aspect_ratio` code.
    #[id(3)]
    pub aspect_code: u8,
    /// `picture_rate` code, see [`Sequence::picture_rate`].
    #[id(4)]
    pub rate_code: u8,
    /// `bit_rate`, in units of 400 bits per second. `0x3ffff` means variable.
    #[id(5)]
    pub bit_rate: u32,
    /// `vbv_buffer_size`, in units of 2 KiB.
    #[id(6)]
    pub buffer_size: u16,
    #[id(7)]
    pub constrained: bool,
    /// Quantizer matrices in zigzag order.
    #[id(8)]
    pub intra_matrix: [u8; 64],
    #[id(9)]
    pub inter_matrix: [u8; 64],
}

impl Sequence {
    const NONE: Self = Self {
        width: 0,
        height: 0,
        aspect_code: 0,
        rate_code: 0,
        bit_rate: 0,
        buffer_size: 0,
        constrained: false,
        intra_matrix: DEFAULT_INTRA,
        inter_matrix: DEFAULT_INTER,
    };

    fn parse(unit: &[u8]) -> Self {
        let mut bits = Bits::new(unit);
        let word = |bits: &mut Bits, count| u16::try_from(bits.take(count)).unwrap_or(0);
        let byte = |bits: &mut Bits, count| u8::try_from(bits.take(count)).unwrap_or(0);
        let mut sequence = Self::NONE;
        sequence.width = word(&mut bits, 12);
        sequence.height = word(&mut bits, 12);
        sequence.aspect_code = byte(&mut bits, 4);
        sequence.rate_code = byte(&mut bits, 4);
        sequence.bit_rate = bits.take(18);
        bits.skip(1);
        sequence.buffer_size = word(&mut bits, 10);
        sequence.constrained = bits.flag();
        for matrix in [&mut sequence.intra_matrix, &mut sequence.inter_matrix] {
            if bits.flag() {
                *matrix = core::array::from_fn(|_| byte(&mut bits, 8));
            }
        }
        sequence
    }

    /// Whether the picture fits the frame stores.
    fn supported(&self) -> bool {
        let (columns, rows) = self.macroblocks();
        (1..=MAX_WIDTH).contains(&self.width)
            && (1..=MAX_HEIGHT).contains(&self.height)
            && columns * rows <= MAX_MACROBLOCKS
    }

    /// Coded size in macroblocks, columns then rows.
    #[must_use]
    pub fn macroblocks(&self) -> (usize, usize) {
        (
            usize::from(self.width.div_ceil(16)),
            usize::from(self.height.div_ceil(16)),
        )
    }

    /// Pictures per second as a fraction \[1] §2.4.3.2, or `None` for a
    /// forbidden or reserved code.
    #[must_use]
    pub const fn picture_rate(&self) -> Option<(u32, u32)> {
        Some(match self.rate_code {
            1 => (24_000, 1001),
            2 => (24, 1),
            3 => (25, 1),
            4 => (30_000, 1001),
            5 => (30, 1),
            6 => (50, 1),
            7 => (60_000, 1001),
            8 => (60, 1),
            _ => return None,
        })
    }
}

/// Header fields and decoding result of one picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PictureInfo {
    #[id(1)]
    pub kind: PictureKind,
    /// Display position inside the group of pictures, modulo 1024.
    #[id(2)]
    pub temporal_reference: u16,
    #[id(3)]
    pub vbv_delay: u16,
    /// Macroblocks that no intact slice delivered, see crate header, quirk 10.
    #[id(4)]
    pub concealed: u16,
    /// Offset of the picture start code in the bytes pushed since construction
    /// or reset. Match it with packet offsets to find the time stamp.
    #[id(5)]
    pub stream_offset: u64,
}

impl PictureInfo {
    const NONE: Self = Self {
        kind: PictureKind::Intra,
        temporal_reference: 0,
        vbv_delay: 0,
        concealed: 0,
        stream_offset: 0,
    };
}

/// Fields of the last group of pictures header \[1] §2.4.3.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Group {
    /// Raw 25-bit `time_code`.
    #[id(1)]
    pub time_code: u32,
    #[id(2)]
    pub closed: bool,
    #[id(3)]
    pub broken_link: bool,
}

impl Group {
    const NONE: Self = Self {
        time_code: 0,
        closed: false,
        broken_link: false,
    };
}

/// Scalar state of [`Video`]. Coded data and samples live in memory blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct VideoState {
    #[id(1)]
    sequence: Sequence,
    #[id(2)]
    group: Group,
    /// What each frame store holds.
    #[id(3)]
    pictures: [PictureInfo; 3],
    /// Stream offset of the first buffered byte.
    #[id(4)]
    offset: u64,
    /// Buffered bytes.
    #[id(5)]
    fill: u32,
    /// Buffered bytes already searched for the end of the first unit.
    #[id(6)]
    searched: u32,
    /// Store (0 or 1) of the most recent reference picture.
    #[id(7)]
    newer: u8,
    /// Decoded reference pictures, saturating at 2.
    #[id(8)]
    references: u8,
    /// The same count, restarted by each group header.
    #[id(9)]
    group_references: u8,
    /// The most recent reference picture was not shown yet.
    #[id(10)]
    pending: bool,
    /// Store of the picture to show, or 3.
    #[id(11)]
    shown: u8,
}

impl VideoState {
    /// State after power-on, also usable as a seed for snapshot slots.
    pub const COLD: Self = Self {
        sequence: Sequence::NONE,
        group: Group::NONE,
        pictures: [PictureInfo::NONE; 3],
        offset: 0,
        fill: 0,
        searched: 0,
        newer: 0,
        references: 0,
        group_references: 0,
        pending: false,
        shown: NOTHING,
    };
}

/// A device's choice before slice decoding (crate note 15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureAction {
    Decode,
    /// Leave the picture buffered, including its start code.
    Defer,
    /// Discard a B picture. Decode an I or P picture normally.
    SkipB,
}

/// Why a picture or header was discarded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// The sequence header asks for a picture outside the supported size.
    UnsupportedSize,
    /// A picture arrived without a usable sequence header.
    NoSequence,
    /// A picture lacks the reference pictures it predicts from.
    MissingReference,
    /// A B picture after an edit, before the second reference picture.
    BrokenLink,
    /// A D picture, or a reserved or malformed picture header.
    UnsupportedPicture,
    /// [`Video::step_or_hold`] rejected a damaged picture of this type.
    DamagedPicture(PictureKind),
    /// The caller discarded a B picture before slice decoding.
    DiscardedB,
    /// A header or picture larger than [`CODED_BYTES`].
    TooLarge,
}

/// Outcome of one [`Video::step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// No complete unit is buffered. Push more data.
    NeedInput,
    /// [`Video::step_or_hold_with`] left a complete picture at this offset.
    Deferred { stream_offset: u64 },
    /// A sequence header was accepted.
    Sequence,
    /// A picture was decoded. If `shows` is set, [`Video::shown`] now returns
    /// the next picture in display order.
    Picture { decoded: PictureInfo, shows: bool },
    /// The last reference picture before a sequence end or a change of size
    /// became the shown picture.
    Flush,
    /// A sequence end code was consumed.
    End,
    /// Something was discarded, starting at this stream offset.
    Skipped { reason: Skip, stream_offset: u64 },
}

/// The picture to show, in 4:2:0 planes of whole macroblocks.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub info: PictureInfo,
    /// Displayed size. The planes can be larger.
    pub width: usize,
    pub height: usize,
    /// Samples per line of `luma`. The chrominance planes use half of it.
    pub stride: usize,
    pub luma: &'a [u8],
    pub cb: &'a [u8],
    pub cr: &'a [u8],
}

/// Incremental video elementary stream decoder.
pub struct Video {
    state: VideoState,
    coded: MemBlock,
    frames: [MemBlock; 3],
}

impl Default for Video {
    fn default() -> Self {
        Self::new()
    }
}

/// One buffered unit found by [`Video::next_unit`].
enum Unit {
    /// Start code byte, position, and end of the unit.
    Complete(u8, usize, usize),
    /// Everything before this position can go, the rest is incomplete.
    Partial(usize),
}

impl Video {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: VideoState::COLD,
            coded: MemBlock::new(CODED, MemClass::Volatile, CODED_BYTES),
            frames: FRAMES.map(|id| MemBlock::new(id, MemClass::Volatile, FRAME_BYTES)),
        }
    }

    /// Returns to the power-on state, frame stores included.
    pub fn reset(&mut self) {
        self.state = VideoState::COLD;
        for block in core::iter::once(&mut self.coded).chain(&mut self.frames) {
            let _ = block.fill(0, block.len(), 0);
        }
    }

    /// Start a new prediction chain with the default quantizer matrices
    /// and an out-of-band format (crate note 14). Discard any pending or
    /// shown picture, keeping buffered input and its original offsets.
    /// Returns false without changing anything for an unsupported size or
    /// a reserved or forbidden MPEG-1 picture rate code.
    #[must_use]
    pub fn begin_sequence(&mut self, width: u16, height: u16, rate_code: u8) -> bool {
        let sequence = Sequence {
            width,
            height,
            rate_code,
            ..Sequence::NONE
        };
        if !sequence.supported() || sequence.picture_rate().is_none() {
            return false;
        }
        self.forget_references();
        self.state.pending = false;
        self.state.shown = NOTHING;
        self.state.sequence = sequence;
        true
    }

    /// Buffers as much of `data` as fits and returns that length.
    ///
    /// A unit ends where the next start code begins, so the last picture is
    /// decoded only after a sequence end code or another header follows it.
    pub fn push(&mut self, data: &[u8]) -> usize {
        let fill = self.fill();
        let count = data.len().min(CODED_BYTES - fill);
        if self.coded.write(fill, &data[..count]) {
            self.state.fill = narrow(fill + count);
        }
        count
    }

    /// Buffered bytes that no step has consumed yet.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.fill()
    }

    /// Number of elementary stream bytes consumed since construction or reset.
    #[must_use]
    pub const fn stream_offset(&self) -> u64 {
        self.state.offset
    }

    /// The active format from a sequence header or [`Self::begin_sequence`].
    #[must_use]
    pub const fn sequence(&self) -> Option<&Sequence> {
        if self.state.sequence.width == 0 {
            None
        } else {
            Some(&self.state.sequence)
        }
    }

    /// The last group of pictures header. A sequence end or a change of size
    /// clears it.
    #[must_use]
    pub const fn group(&self) -> Group {
        self.state.group
    }

    /// The next picture in display order. Valid until the next step.
    #[must_use]
    pub fn shown(&self) -> Option<Frame<'_>> {
        let store = usize::from(self.state.shown);
        let info = *self.state.pictures.as_slice().get(store)?;
        let sequence = &self.state.sequence;
        let (columns, rows) = sequence.macroblocks();
        let luma = columns * rows * 256;
        let samples = self.frames[store].bytes();
        let (samples, _) = samples.split_at(luma / 2 * 3);
        let (luma, chroma) = samples.split_at(luma);
        let (cb, cr) = chroma.split_at(chroma.len() / 2);
        Some(Frame {
            info,
            width: usize::from(sequence.width),
            height: usize::from(sequence.height),
            stride: columns * 16,
            luma,
            cb,
            cr,
        })
    }

    /// Consumes buffered data up to the next event, at most one picture.
    pub fn step(&mut self) -> Step {
        self.step_inner(None, |_| PictureAction::Decode)
    }

    /// Like [`Self::step`], but discard damaged pictures instead of using
    /// concealed samples for presentation or prediction (crate note 10).
    /// [`Self::shown`] holds the last good reference if one exists. For a
    /// damaged B with two references, `nearest` selects which one to hold.
    /// This does not consume the pending presentation of the later one.
    pub fn step_or_hold(&mut self, nearest: Reference) -> Step {
        self.step_or_hold_with(nearest, |_| PictureAction::Decode)
    }

    /// Like [`Self::step_or_hold`], but let the device select what to do
    /// with a complete picture before writing any samples (crate note 15).
    /// The header already has its stream offset. Its concealed count is
    /// still zero. The same picture is offered again after [`Step::Deferred`].
    pub fn step_or_hold_with(
        &mut self,
        nearest: Reference,
        select: impl FnOnce(&PictureInfo) -> PictureAction,
    ) -> Step {
        self.step_inner(Some(nearest), select)
    }

    fn step_inner(
        &mut self,
        hold: Option<Reference>,
        select: impl FnOnce(&PictureInfo) -> PictureAction,
    ) -> Step {
        loop {
            let (code, start, end) = match self.next_unit() {
                Unit::Complete(code, start, end) => (code, start, end),
                Unit::Partial(start) => {
                    self.consume(start);
                    if self.fill() < CODED_BYTES {
                        return Step::NeedInput;
                    }
                    // The buffer is full and the unit has no end. Dropping its
                    // start code makes the search pass over the rest.
                    return self.skip(Skip::TooLarge, 4);
                }
            };
            self.consume(start);
            let length = end - start;
            match code {
                SEQUENCE_HEADER => return self.sequence_header(length),
                SEQUENCE_END => {
                    if self.flush() {
                        return Step::Flush;
                    }
                    self.forget_references();
                    self.consume(length);
                    return Step::End;
                }
                GROUP_START => {
                    let mut bits = Bits::new(&self.coded.bytes()[4..length]);
                    self.state.group = Group {
                        time_code: bits.take(25),
                        closed: bits.flag(),
                        broken_link: bits.flag(),
                    };
                    self.state.group_references = 0;
                    self.consume(length);
                }
                _ => return self.picture(length, hold, select),
            }
        }
    }

    fn fill(&self) -> usize {
        usize::try_from(self.state.fill).unwrap_or(0)
    }

    /// Finds the next header or picture. Slices, user data and extensions
    /// outside a picture are passed over.
    fn next_unit(&mut self) -> Unit {
        let data = &self.coded.bytes()[..self.fill()];
        let mut at = 0;
        loop {
            let Some(start) = next_start_code(data, at) else {
                // The last three bytes can begin a start code.
                return Unit::Partial(data.len().saturating_sub(3).max(at));
            };
            let code = data[start + 3];
            at = start + 4;
            if code == SEQUENCE_END {
                return Unit::Complete(code, start, at);
            }
            if !matches!(code, PICTURE_START | SEQUENCE_HEADER | GROUP_START) {
                continue;
            }
            let searched = usize::try_from(self.state.searched).unwrap_or(0);
            let mut from = if start == 0 { searched.max(at) } else { at };
            while let Some(end) = next_start_code(data, from) {
                let inside = code == PICTURE_START
                    && matches!(data[end + 3], 0x01..=0xaf | USER_DATA | EXTENSION);
                if !inside {
                    return Unit::Complete(code, start, end);
                }
                from = end + 4;
            }
            let from = from.max(data.len().saturating_sub(3));
            // `consume` moves the unit to the front of the buffer.
            self.state.searched = narrow(from);
            return Unit::Partial(start);
        }
    }

    /// Drops buffered bytes and clears the space, so that the buffer contents
    /// do not depend on how the data was split between pushes.
    fn consume(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let fill = self.fill();
        let _ = self.coded.update(0, fill, |data| {
            data.copy_within(count.., 0);
            data[fill - count..].fill(0);
        });
        let count = narrow(count);
        self.state.fill -= count;
        self.state.offset += u64::from(count);
        self.state.searched = self.state.searched.saturating_sub(count);
    }

    fn skip(&mut self, reason: Skip, length: usize) -> Step {
        let stream_offset = self.state.offset;
        self.consume(length);
        Step::Skipped {
            reason,
            stream_offset,
        }
    }

    /// Shows the reference picture that still waits for its turn.
    const fn flush(&mut self) -> bool {
        let pending = self.state.pending;
        if pending {
            self.state.shown = self.state.newer;
            self.state.pending = false;
        }
        pending
    }

    /// Nothing after this point may predict from an earlier picture. The group
    /// ends too, so its flags cannot apply to later pictures.
    const fn forget_references(&mut self) {
        self.state.references = 0;
        self.state.group_references = 0;
        self.state.group = Group::NONE;
    }

    fn sequence_header(&mut self, length: usize) -> Step {
        let sequence = Sequence::parse(&self.coded.bytes()[4..length]);
        let old = &self.state.sequence;
        if (sequence.width, sequence.height) != (old.width, old.height) {
            if self.flush() {
                return Step::Flush;
            }
            self.forget_references();
            self.state.shown = NOTHING;
        }
        if !sequence.supported() {
            self.state.sequence = Sequence::NONE;
            return self.skip(Skip::UnsupportedSize, length);
        }
        self.state.sequence = sequence;
        self.consume(length);
        Step::Sequence
    }

    fn reject(&mut self, kind: PictureKind, length: usize, nearest: Reference) -> Step {
        let state = &mut self.state;
        if kind == PictureKind::Bidirectional {
            state.shown = if state.references == 2 && nearest == Reference::Earlier {
                1 - state.newer
            } else {
                state.newer
            };
        } else {
            // The older store may already contain partially decoded samples.
            // Keep the last complete reference for display only. With no
            // predictors left, only an I picture can restart the chain.
            self.flush();
            self.forget_references();
        }
        self.skip(Skip::DamagedPicture(kind), length)
    }

    fn picture(
        &mut self,
        length: usize,
        hold: Option<Reference>,
        select: impl FnOnce(&PictureInfo) -> PictureAction,
    ) -> Step {
        let state = &self.state;
        if state.sequence.width == 0 {
            return self.skip(Skip::NoSequence, length);
        }
        let unit = &self.coded.bytes()[4..length];
        let Some(kind) = picture_kind(unit) else {
            return self.skip(Skip::UnsupportedPicture, length);
        };
        let leading = state.group_references == 1;
        let prediction = match kind {
            PictureKind::Predicted if state.references == 0 => Some(Skip::MissingReference),
            PictureKind::Bidirectional if leading && state.group.broken_link => {
                Some(Skip::BrokenLink)
            }
            PictureKind::Bidirectional if leading && state.group.closed => None,
            PictureKind::Bidirectional if state.references < 2 => Some(Skip::MissingReference),
            _ => None,
        };

        // Keep the ordinary header diagnostic. When recovering, pass over
        // pictures lacking predictors without reporting another data error.
        // next_unit has already buffered the four bytes of the delimiter.
        let (mut info, vectors, header) = match (hold, picture_header(unit, kind), prediction) {
            (None, None, _) => return self.skip(Skip::UnsupportedPicture, length),
            (_, _, Some(reason)) => return self.skip(reason, length),
            (Some(nearest), _, _) if self.coded.bytes()[length + 3] == SEQUENCE_ERROR => {
                return self.reject(kind, length + 4, nearest);
            }
            (Some(nearest), None, _) => return self.reject(kind, length, nearest),
            (_, Some(header), _) => header,
        };
        info.stream_offset = state.offset;
        let bidirectional = info.kind == PictureKind::Bidirectional;
        match select(&info) {
            PictureAction::Defer => {
                return Step::Deferred {
                    stream_offset: state.offset,
                };
            }
            PictureAction::SkipB if bidirectional => return self.skip(Skip::DiscardedB, length),
            PictureAction::Decode | PictureAction::SkipB => {}
        }
        let (newer, older) = (state.newer, 1 - state.newer);
        let target = if bidirectional {
            BIDIRECTIONAL_STORE
        } else {
            older
        };
        let (columns, rows) = state.sequence.macroblocks();
        let samples = columns * rows * 384;
        let [a, b, c] = &mut self.frames;
        // Two disjoint reference stores and the target.
        let (forward, backward, output) = match (target, newer) {
            (0, _) => (&*b, &*b, a),
            (1, _) => (&*a, &*a, b),
            (_, 0) => (&*b, &*a, c),
            _ => (&*a, &*b, c),
        };
        let picture = Picture {
            kind: info.kind,
            columns,
            rows,
            vectors,
            matrices: [&state.sequence.intra_matrix, &state.sequence.inter_matrix],
            references: [&forward.bytes()[..samples], &backward.bytes()[..samples]],
            conceal: (state.references != 0).then(|| &backward.bytes()[..samples]),
        };
        let mut malformed = false;
        let _ = output.update(0, samples, |output| {
            (info.concealed, malformed) = picture.decode(&unit[header..], output);
        });
        if let Some(nearest) = hold.filter(|_| malformed || info.concealed != 0) {
            return self.reject(kind, length, nearest);
        }

        let state = &mut self.state;
        state.pictures[usize::from(target)] = info;
        let shows = if bidirectional {
            state.shown = target;
            true
        } else {
            let shows = state.pending;
            if shows {
                state.shown = newer;
            }
            state.newer = target;
            state.pending = true;
            state.references = (state.references + 1).min(2);
            state.group_references = (state.group_references + 1).min(2);
            shows
        };
        self.consume(length);
        Step::Picture {
            decoded: info,
            shows,
        }
    }
}

type Header = (PictureInfo, [(bool, u8); 2], usize);

/// Three bits after the ten-bit temporal reference, even if the remaining
/// header is damaged.
fn picture_kind(unit: &[u8]) -> Option<PictureKind> {
    match (unit.get(1)? >> 3) & 7 {
        1 => Some(PictureKind::Intra),
        2 => Some(PictureKind::Predicted),
        3 => Some(PictureKind::Bidirectional),
        _ => None,
    }
}

/// Parses the picture header \[1] §2.4.2.5 and returns its length in bytes.
fn picture_header(unit: &[u8], kind: PictureKind) -> Option<Header> {
    let mut bits = Bits::new(unit);
    let temporal_reference = u16::try_from(bits.take(10)).ok()?;
    bits.skip(3);
    let vbv_delay = u16::try_from(bits.take(16)).ok()?;
    let mut vectors = [(false, 0); 2];
    let used = match kind {
        PictureKind::Intra => 0,
        PictureKind::Predicted => 1,
        PictureKind::Bidirectional => 2,
    };
    for (full, size) in &mut vectors[..used] {
        *full = bits.flag();
        *size = u8::try_from(bits.take(3)).ok()?.checked_sub(1)?;
    }
    // extra_information_picture
    while bits.flag() {
        bits.skip(8);
    }
    if bits.overrun() {
        return None;
    }
    let info = PictureInfo {
        kind,
        temporal_reference,
        vbv_delay,
        ..PictureInfo::NONE
    };
    Some((info, vectors, bits.bytes_read()))
}

/// Buffer positions are at most [`CODED_BYTES`].
fn narrow(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

impl Stateful for Video {
    type Scalars = VideoState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"MP1V";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut VideoState) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &VideoState) {
        self.state = *src;
    }

    fn validate(s: &VideoState, (): &()) -> Result<(), StateError> {
        let sized = s.sequence.width != 0;
        if s.fill > narrow(CODED_BYTES)
            || s.searched > s.fill
            || (sized && !s.sequence.supported())
            || (!sized && (s.sequence.height != 0 || s.shown != NOTHING || s.references != 0))
            || s.newer > 1
            || s.references > 2
            || s.group_references > s.references
            || (s.pending && s.references == 0)
            || s.shown > NOTHING
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        s: &VideoState,
        _cut: top_time::Time,
    ) -> Result<(), StateError> {
        // Free buffer space is always clear.
        let fill = usize::try_from(s.fill).unwrap_or(usize::MAX);
        if id == CODED
            && wire
                .get(fill..)
                .is_none_or(|free| free.iter().any(|b| *b != 0))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.coded);
        self.frames.iter().for_each(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.coded);
        self.frames.iter_mut().for_each(f);
    }
}

const _: () = assert!(MemId::ordered(&[CODED, FRAMES[0], FRAMES[1], FRAMES[2]]));
