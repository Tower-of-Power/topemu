// SPDX-License-Identifier: MPL-2.0
//! MPEG-1 video decoder and system stream demultiplexer (ISO/IEC 11172-2 and
//! ISO/IEC 11172-1).
//!
//! # Used in
//!
//! No machine yet. Consoles with an MPEG-1 decoder, on an expansion board or on
//! the main board, can share this crate. It holds the coding standard only:
//! host registers, buffer thresholds, decoding time, scaling and colour
//! conversion belong to the device that contains it.
//!
//! # Overview
//!
//! [`Video`] turns a video elementary stream into pictures.
//! [`system::Demultiplexer`] splits a system stream into elementary streams with
//! their time stamps. Both take input in pieces of any size, use integers only,
//! read no clock, and give the same output on every host.
//!
//! [`Video::push`] buffers coded data and [`Video::step`] consumes it up to the
//! next event, at most one picture. Between any two calls the whole state is in
//! [`VideoState`] and four memory blocks (coded data and three frame stores),
//! saved through [`top_state::Stateful`]. The demultiplexer is itself a
//! [`top_state::Pod`] value.
//!
//! The decoder has no clock, so it does not say when a picture is due. The
//! device decides when to call `step` and when to show the result.
//!
//! # Stream map
//!
//! Start codes are `00 00 01` and one more byte \[1] §2.4.1, \[3] §2.4.3.
//!
//! ```text
//! code    video elementary stream     code    system stream
//! 00      picture                     B9      end
//! 01-AF   slice, code = row + 1       BA      pack header
//! B2      user data, ignored          BB      system header, passed over
//! B3      sequence header             BC      reserved stream
//! B4      sequence error              BD, BF  private streams 1 and 2
//! B5      extension, ignored          BE      padding
//! B7      sequence end                C0-DF   audio streams 0 to 31
//! B8      group of pictures           E0-EF   video streams 0 to 15
//! ```
//!
//! # Behaviour and quirks
//!
//! Everything below is normative text of the cited standard unless it says
//! "project contract", which marks a choice that the standard leaves open.
//!
//! 1. **Limits.** Constrained-parameter pictures: at most 768 by 576 samples and
//!    396 macroblocks \[1] §2.4.3.2. A larger size is refused, together with
//!    all its pictures. The other limits (macroblock rate, bit rate, vector
//!    range) are not checked, because they do not affect decoding.
//! 2. **Units.** A header or picture is decoded once the start code that follows
//!    it is buffered, since nothing else marks its end. Zero bytes before a
//!    start code are stuffing. Slices, user data and extensions outside a
//!    picture are passed over. A unit larger than the 64 KiB buffer is dropped
//!    (project contract, the largest constrained picture is 40 KiB).
//! 3. **Picture order.** I and P pictures are shown when the next I or P picture
//!    has been decoded, B pictures at once \[1] §2.4.1. A sequence end code or a
//!    change of size shows the last one. P pictures predict from the most recent
//!    I or P picture, B pictures from the two most recent ones.
//! 4. **Missing references** (project contract). A P picture without a
//!    reference is dropped. So is a B picture without two of them, unless it
//!    follows the first reference of a group with `closed_gop`, where only
//!    backward prediction is legal. With `broken_link` set, B pictures before
//!    the second reference of the group are dropped \[1] §2.4.3.3. A sequence
//!    end code or a change of size ends the group.
//! 5. **Inverse quantization** \[1] §2.4.4.1 and §2.4.4.2. With level `l`, scale
//!    `q` and matrix entry `w`, the magnitude is `(2 * |l| * q * w) >> 4` for
//!    intra coefficients and `((2 * |l| + 1) * q * w) >> 4` for the others. An
//!    even magnitude other than 0 is reduced by 1 (mismatch control). Then the
//!    signed value is clipped to `-2048..=2047`. The intra DC coefficient is 8
//!    times its predicted level, with no scale, matrix or mismatch control.
//! 6. **Inverse transform** (project contract). The standard fixes accuracy, not
//!    arithmetic \[1] Annex A. It asks for the limits of IEEE 1180-1990, whose
//!    procedure is public in \[4] Annex A. This crate computes, for coefficient
//!    `F[v][u]` and sample `f[y][x]`:
//!
//!    ```text
//!    C[u][x] = round(8192 * k(u) / 2 * cos((2x + 1) * u * pi / 16))
//!              with k(0) = sqrt(1/2), otherwise k(u) = 1
//!    t[v][x] = (sum over u of F[v][u] * C[u][x] + 256) >> 9
//!    f[y][x] = (sum over v of t[v][x] * C[v][y] + 65536) >> 17
//!    ```
//!
//!    Shifts are arithmetic. All sums fit in 32 bits for any input in
//!    `-2048..=2047`. Sample output and saved states depend on this formula, so
//!    any change to it is a behaviour change that needs a new chunk version or
//!    epoch. A console whose decoder rounds in another way will differ by at
//!    most 1 per sample and picture, and P pictures accumulate it.
//! 7. **Motion vectors** \[1] §2.4.4.2 and §2.4.4.3. The predictor wraps into
//!    `-16f..16f` with `f` = 2^(`f_code` - 1). It returns to 0 at each slice
//!    and intra macroblock, and in P pictures also at a skipped macroblock or
//!    one without a vector. Full-sample vectors are doubled after prediction.
//!    Chrominance uses half the vector, truncated towards 0.
//! 8. **Prediction** \[1] §2.4.4.2 and §2.4.4.3. Half positions average 2 or 4
//!    samples and round halves up. Two directions average the same way. A
//!    skipped macroblock copies the reference in P pictures. In B pictures it
//!    repeats the previous vectors and directions with no residual.
//! 9. **Vectors that leave the picture** (project contract). The standard
//!    forbids them. Here the edge samples repeat.
//! 10. **Damaged data** (project contract). A forbidden bit pattern ends its
//!     slice. Macroblocks that no intact slice delivered are copied from the
//!     most recent reference picture, or painted black (16, 128, 128) if there
//!     is none. [`PictureInfo::concealed`] counts them. The bytes given to the
//!     decoder decide the result, never the way they were split.
//!     [`Video::step`] ignores sequence error codes. [`Video::step_or_hold`]
//!     checks I, P and B pictures with the required references. It drops a
//!     picture if a sequence error code ends it, its header or a slice is
//!     invalid, or macroblocks are missing. An unreadable type gives
//!     [`Skip::UnsupportedPicture`].
//!     A rejected reference breaks the prediction chain. A rejected B
//!     leaves it intact. The caller chooses which reference to hold.
//! 11. **D pictures** (`picture_coding_type` 4) are reported and dropped. They
//!     cannot appear together with the other types \[1] §2.4.3.4.
//! 12. **System stream** \[3] §2.4.3. A packet header holds up to 16 stuffing
//!     bytes, an optional buffer size, and then one time stamp, two, or the byte
//!     `0F`. Private stream 2 has none of these. Forbidden headers are reported,
//!     and the search for a start code continues after them. This includes the
//!     pack header of ISO/IEC 13818-1.
//! 13. **Time stamps.** The elementary stream does not carry them. A time stamp
//!     belongs to the first picture that starts in its packet \[3] §2.4.3. Match
//!     [`PictureInfo::stream_offset`] with the offset of each packet.
//! 14. **Out-of-band format** (project contract). [`Video::begin_sequence`]
//!     starts an independent prediction chain with caller-supplied dimensions
//!     and picture rate and the default matrices \[1] §2.4.3.2. It inserts no
//!     bytes or header event. A subsequent sequence header takes precedence.
//!     Without this call, pictures before the first header still yield
//!     [`Skip::NoSequence`].
//! 15. **Picture selection** (project contract). [`Video::step_or_hold_with`]
//!     exposes a complete picture's header and start offset after the checks
//!     in note 10 that precede slice decoding. The device may defer any
//!     picture or discard a B picture. B pictures never serve as predictors
//!     (note 3, \[1] §2.4.1). Neither operation writes a frame store, rotates
//!     references or changes which picture is shown. Deferral retains the
//!     coded picture for a later call. The decoder owns no timing policy.
//!
//! # Not implemented
//!
//! Audio (in `top-mpeg1-audio`), buffer model timing, D pictures and MPEG-2.
//!
//! # Provenance
//!
//! Written from the standards below. No other decoder was consulted. Table code
//! words were extracted from \[2] Annex B, whose tables B.1 to B.4, B.9, B.10 and
//! B.12 to B.14 repeat those of \[1] for 4:2:0 pictures, and §D.9 of \[2] lists
//! where the two standards differ. The text of \[1] and \[3] is not public, so
//! their section numbers are quoted from memory of the published edition and
//! have not been checked against it.
//!
//! # References
//!
//! - \[1] ISO/IEC 11172-2:1993, *Coding of moving pictures and associated audio
//!   for digital storage media at up to about 1,5 Mbit/s, Part 2: Video*.
//! - \[2] ITU-T Recommendation H.262 (07/1995), same text as ISO/IEC 13818-2.
//!   <https://www.itu.int/rec/T-REC-H.262>
//! - \[3] ISO/IEC 11172-1:1993, *Part 1: Systems*.
//! - \[4] ITU-T Recommendation H.261 (03/1993), Annex A, *Inverse transform
//!   accuracy specification*. <https://www.itu.int/rec/T-REC-H.261>

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod bits;
mod idct;
mod picture;
pub mod system;
mod tables;
mod video;

#[cfg(test)]
mod tests;

pub use video::{
    CODED_BYTES, FRAME_BYTES, Frame, Group, MAX_MACROBLOCKS, PictureAction, PictureInfo,
    PictureKind, Reference, Sequence, Skip, Step, Video, VideoState,
};
