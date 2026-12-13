// SPDX-License-Identifier: MPL-2.0
//! Resident CUE audio for the 32X PRO model (crates/top-core/src/x32/pro/music.rs).

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::cue::{self, FileKind};
use super::wave::{self, WaveBody};
use super::{DiscError, ErrorKind, ImportOptions};

const LIMIT: u64 = 512 * 1024 * 1024;
const SECTOR: u64 = 2352;

/// Read the INDEX 01 extents of the cartridge's independent CUE.
/// Data tracks keep their numbers with empty PCM. Only 44.1 kHz 16-bit
/// stereo WAVE and raw CD audio are admitted.
///
/// # Errors
/// Returns path, format, extent or resource-limit errors before mounting.
pub fn import_pro_cue(
    cue_path: &Path,
    options: &ImportOptions<'_>,
) -> Result<top_core::ProMusicPack, DiscError> {
    let sheet = cue::load_sheet(cue_path)?;
    let mut tracks = Vec::new();
    let mut bytes = 0;
    for member in sheet.files {
        check_cancel(options)?;
        let path = cue::resolve_member(cue_path, &member.path)?;
        let (mut file, base, size) = payload(&path, member.kind)?;
        let indexed = member.tracks.iter().filter_map(|t| {
            t.indices
                .iter()
                .find(|&&(idx, _)| idx == 1)
                .map(|&(_, index)| (t, u64::from(index) * SECTOR))
        });
        let mut indexed = indexed.peekable();
        while let Some((track, from)) = indexed.next() {
            let end = indexed.peek().map_or(size, |&(_, next)| next.min(size));
            let count = if track.kind.data() {
                0
            } else {
                end.saturating_sub(from) / 4
            };
            bytes += count * 4;
            if bytes > LIMIT {
                return Err(DiscError::new(
                    ErrorKind::ResidentLimit,
                    "Mega EverDrive PRO MD+ exceeds 512 MiB of resident PCM.",
                ));
            }
            let samples = if count == 0 {
                Box::default()
            } else {
                file.seek(SeekFrom::Start(base + from))
                    .map_err(|e| io_at(&path, &e))?;
                read_pcm(&mut file, count, &path, options)?
            };
            tracks.push(top_core::ProTrack {
                number: track.number,
                samples,
            });
        }
    }
    top_core::ProMusicPack::new(tracks)
        .map_err(|error| DiscError::new(ErrorKind::InvalidTimeline, error.to_string()))
}

fn check_cancel(options: &ImportOptions<'_>) -> Result<(), DiscError> {
    if options.is_cancelled() {
        return Err(DiscError::new(ErrorKind::Cancelled, "import cancelled"));
    }
    Ok(())
}

fn io_at(path: &Path, error: &std::io::Error) -> DiscError {
    DiscError::new(ErrorKind::Io, format!("{}: {error}", path.display()))
}

fn payload(path: &Path, kind: FileKind) -> Result<(File, u64, u64), DiscError> {
    let mut file = File::open(path).map_err(|e| io_at(path, &e))?;
    let len = file.metadata().map_err(|e| io_at(path, &e))?.len();
    let invalid = || {
        DiscError::new(
            ErrorKind::UnsupportedFormat,
            format!(
                "{}: Mega EverDrive PRO MD+ requires BIN or 44.1 kHz 16-bit stereo WAVE.",
                path.display()
            ),
        )
    };
    let (base, size) = match kind {
        FileKind::Binary => (0, len),
        FileKind::Wave => match wave::survey(&mut file, path, len)? {
            WaveBody::Pcm(meta) if meta.is_identity() && meta.channels == 2 => {
                (meta.data_offset, meta.pairs * 4)
            }
            _ => return Err(invalid()),
        },
        _ => return Err(invalid()),
    };
    Ok((file, base, size))
}

fn read_pcm(
    file: &mut File,
    count: u64,
    path: &Path,
    options: &ImportOptions<'_>,
) -> Result<Box<[[i16; 2]]>, DiscError> {
    let len = usize::try_from(count).unwrap();
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| {
        DiscError::new(
            ErrorKind::AllocationFailed,
            "Could not allocate PRO MD+ PCM.",
        )
    })?;
    let mut file = BufReader::new(file);
    let mut block = [0; 4096];
    while out.len() < len {
        check_cancel(options)?;
        let len = (len - out.len()).min(block.len() / 4) * 4;
        file.read_exact(&mut block[..len])
            .map_err(|e| io_at(path, &e))?;
        out.extend(
            block[..len]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&[a, b, c, d]| [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]),
        );
    }
    Ok(out.into_boxed_slice())
}

#[test]
fn pro_cue_imports_a_mixed_data_and_wave_pack() {
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("music.cue");
    fs::write(
        &cue,
        concat!(
            "FILE \"data.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n",
            "FILE \"music.wav\" WAVE\n TRACK 02 AUDIO\n PREGAP 00:02:00\n",
            " REM LOOP 1\n INDEX 01 00:00:00\n",
        ),
    )
    .unwrap();
    fs::write(dir.path().join("data.bin"), [0; 2352]).unwrap();
    let mut wave = Vec::from(*b"RIFF");
    wave.extend(40_u32.to_le_bytes());
    wave.extend(b"WAVEfmt ");
    wave.extend(16_u32.to_le_bytes());
    wave.extend(1_u16.to_le_bytes());
    wave.extend(2_u16.to_le_bytes());
    wave.extend(44_100_u32.to_le_bytes());
    wave.extend(176_400_u32.to_le_bytes());
    wave.extend(4_u16.to_le_bytes());
    wave.extend(16_u16.to_le_bytes());
    wave.extend(b"data");
    wave.extend(4_u32.to_le_bytes());
    wave.extend([0x12, 0x34, 0x56, 0x78]);
    fs::write(dir.path().join("music.wav"), wave).unwrap();
    assert!(import_pro_cue(&cue, &ImportOptions::new()).is_ok());
}
