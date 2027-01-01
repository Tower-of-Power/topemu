// SPDX-License-Identifier: MPL-2.0
//! # Sound synthesis formats and arithmetic shared by chips
//!
//! Pure functions. The chip that calls them owns the clock, the bus and every
//! saved field, so a change here never moves a saved layout.
//!
//! - [`wave`]: the 12-byte directory entry of a sample and the three linear
//!   sample formats it can name.
//! - [`envelope`]: the eight-step patterns that spread fractional envelope
//!   rates over time.
//! - [`fm`]: the sine and exponent tables of the FM operators.
//!
//! ## References
//!
//! - \[1] TopEmu, `crates/top-multipcm/src/lib.rs`, behaviour notes 2 and 3
//!   (directory entry and packed samples), at
//!   `1aa9a7abe9ac435af2296c0ba6799c1d43a5b3f0`.
//! - \[2] Aaron Giles, ymfm, `3rdparty/ymfm/src/ymfm_pcm.cpp:397-434,546-569`
//!   and `ymfm_fm.ipp:135-168`.
//!   <https://github.com/mamedev/mame/tree/mame0289/3rdparty/ymfm/src>
//! - \[3] openMSX, `src/sound/YMF278.cc:54-128,443-480,615-650`.
//!   <https://github.com/openMSX/openMSX/blob/23a88c296ce52a38b14b7f492475572dfede7663/src/sound/YMF278.cc>
//! - \[4] TopEmu, `crates/top-ym2413/src/lib.rs`, claim C17a, and
//!   `crates/top-ym2151/src/lib.rs`, note 4, at
//!   `1aa9a7abe9ac435af2296c0ba6799c1d43a5b3f0`.
//! - \[5] Aaron Giles, ymfm, `3rdparty/ymfm/src/ymfm_fm.ipp:43-133`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod envelope;
pub mod fm;
pub mod wave;
