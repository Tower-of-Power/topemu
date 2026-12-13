// SPDX-License-Identifier: MPL-2.0
//! Standard RIFF/WAVE PCM with profile and engine metadata.

use super::{Frame, resample};
use crate::RenderProfile;
use std::io::{self, Write};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Rate {
    #[default]
    Hz48000,
    Hz44100,
}

impl Rate {
    #[must_use]
    pub const fn hz(self) -> u32 {
        match self {
            Self::Hz48000 => 48_000,
            Self::Hz44100 => 44_100,
        }
    }

    #[must_use]
    pub fn output_count(self, canonical_frames: u64) -> u64 {
        match self {
            Self::Hz48000 => canonical_frames,
            Self::Hz44100 => resample::output_count(canonical_frames),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Format {
    pub rate: Rate,
    pub render_profile: RenderProfile,
    pub engine: u32,
}

impl Format {
    fn comment(self) -> String {
        format!(
            "render_profile={}\nengine={}\0",
            self.render_profile.as_str(),
            self.engine
        )
    }

    fn sizes(frames: u64, comment: &str) -> io::Result<(u32, u32, u32, u32)> {
        let too_large =
            || io::Error::new(io::ErrorKind::InvalidInput, "PCM exceeds RIFF size limit");
        let text = u32::try_from(comment.len()).map_err(|_| too_large())?;
        let info = 12 + text.next_multiple_of(2);
        let data = frames
            .checked_mul(4)
            .and_then(|bytes| u32::try_from(bytes).ok())
            .ok_or_else(too_large)?;
        let riff = (44 + info).checked_add(data).ok_or_else(too_large)?;
        Ok((riff, info, data, text))
    }

    /// Check if the output length at this format's rate fits ordinary RIFF.
    ///
    /// # Errors
    /// Returns an error when the RIFF size field would overflow.
    pub fn validate_frame_count(self, frames: u64) -> io::Result<()> {
        Self::sizes(frames, &self.comment()).map(|_| ())
    }

    /// Write stereo PCM frames already at this format's sample rate.
    ///
    /// # Errors
    /// Returns an error when the file is too large for RIFF or the writer fails.
    pub fn write(self, mut out: impl Write, frames: &[Frame]) -> io::Result<()> {
        let comment = self.comment();
        let (riff, info, data, comment_size) = Self::sizes(frames.len() as u64, &comment)?;
        let rate = self.rate.hz();

        chunk(&mut out, *b"RIFF", riff)?;
        out.write_all(b"WAVE")?;
        chunk(&mut out, *b"fmt ", 16)?;
        out.write_all(&[1, 0, 2, 0])?; // Integer PCM, two channels.
        out.write_all(&rate.to_le_bytes())?;
        out.write_all(&(rate * 4).to_le_bytes())?;
        out.write_all(&[4, 0, 16, 0])?; // Bytes per frame, bits per sample.
        chunk(&mut out, *b"LIST", info)?;
        out.write_all(b"INFO")?;
        chunk(&mut out, *b"ICMT", comment_size)?;
        out.write_all(comment.as_bytes())?;
        if comment_size % 2 != 0 {
            out.write_all(&[0])?;
        }
        chunk(&mut out, *b"data", data)?;
        for [left, right] in frames {
            let [l0, l1] = left.to_le_bytes();
            let [r0, r1] = right.to_le_bytes();
            out.write_all(&[l0, l1, r0, r1])?;
        }
        Ok(())
    }
}

fn chunk(out: &mut impl Write, kind: [u8; 4], bytes: u32) -> io::Result<()> {
    out.write_all(&kind)?;
    out.write_all(&bytes.to_le_bytes())
}
