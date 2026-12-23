// SPDX-License-Identifier: MPL-2.0
//! The two containers of the music data that a launch reads (§5): the block
//! appended to an `.a78` image and the CDF text file.

use alloc::{string::String, vec::Vec};

use super::{Board, Music, MusicError, SONGS};

/// Start of the appended block: letters, two pack offsets and the song table.
const BLOCK_HEADER: usize = 12 + 4 * SONGS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockError {
    /// The block is too short for its table.
    Truncated,
    /// An offset of the table points outside the data of the block.
    Offset(u32),
    Music(MusicError),
}

impl core::fmt::Display for BlockError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated => f.write_str("the music block is cut short"),
            Self::Offset(at) => write!(f, "the music block has no data at offset {at}"),
            Self::Music(error) => error.fmt(f),
        }
    }
}

impl core::error::Error for BlockError {}

/// Read the block that follows the ROM of an `.a78` image. `None` when the
/// bytes are not such a block. The block does not name its board.
///
/// # Errors
/// Refuses a short block, offsets outside it and damaged chunks.
#[must_use]
pub fn appended(block: &[u8], board: Board) -> Option<Result<Music, BlockError>> {
    block.starts_with(b"ARSC").then(|| read(block, board))
}

fn read(block: &[u8], board: Board) -> Result<Music, BlockError> {
    let table: Vec<u32> = block
        .get(4..BLOCK_HEADER)
        .ok_or(BlockError::Truncated)?
        .chunks_exact(4)
        .map(|field| u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
        .collect();
    // A chunk has no length of its own. It ends where the next one starts.
    let chunk = |at: u32| {
        let next = table.iter().copied().filter(|&other| other > at).min();
        let start = usize::try_from(at).ok().filter(|&at| at >= BLOCK_HEADER);
        let end = next
            .and_then(|next| usize::try_from(next).ok())
            .map_or(block.len(), |next| next.min(block.len()));
        start
            .filter(|&start| start < end)
            .map(|start| &block[start..end])
            .ok_or(BlockError::Offset(at))
    };
    let mut songs = table[2..]
        .iter()
        .map(|&at| if at == 0 { Ok(&[][..]) } else { chunk(at) })
        .collect::<Result<Vec<_>, _>>()?;
    while songs.last().is_some_and(|song| song.is_empty()) {
        songs.pop();
    }
    Music::new(board, chunk(table[0])?, chunk(table[1])?, &songs).map_err(BlockError::Music)
}

/// What a CDF text file names. Paths are relative to the file and use `\`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cdf {
    pub board: Board,
    pub title: String,
    pub image: String,
    /// Sample pack, instrument pack, then the songs in their order. Empty for
    /// a cartridge without music.
    pub music: Vec<String>,
}

impl Cdf {
    /// `None` when the text is not a CDF of a board that carries the device.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut tokens = text
            .lines()
            .map(|line| line.split_once(';').map_or(line, |(line, _)| line))
            .flat_map(|line| line.split('\t'))
            .map(str::trim)
            .filter(|token| !token.is_empty());
        if !tokens.next()?.eq_ignore_ascii_case("ProSystem") {
            return None;
        }
        let mapper = tokens.next()?;
        let board = if ["SOUPER", "SUBPAR"]
            .iter()
            .any(|name| mapper.eq_ignore_ascii_case(name))
        {
            Board::Souper
        } else if mapper.eq_ignore_ascii_case("SUBLET") {
            Board::Sublet
        } else {
            return None;
        };
        let title = tokens.next()?.into();
        let image = tokens.next()?.into();
        let mut music: Vec<String> = tokens.map(Into::into).collect();
        if music
            .first()
            .is_some_and(|token| token.eq_ignore_ascii_case("CORETONE"))
        {
            music.remove(0);
        }
        Some(Self {
            board,
            title,
            image,
            music,
        })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::super::Chunk;
    use super::*;

    fn empty_pack(letters: [u8; 4]) -> Vec<u8> {
        [letters, [0; 4]].concat()
    }

    /// A block with both packs and songs in slots 0 and 2.
    fn block() -> (Vec<u8>, [Vec<u8>; 3]) {
        let chunks = [*b"CSMP", *b"CINS", *b"CMUS"].map(empty_pack);
        let start = u32::try_from(BLOCK_HEADER).unwrap();
        let mut table = [0; 2 + SONGS];
        table[..5].copy_from_slice(&[start, start + 8, start + 16, 0, start + 24]);
        let mut block = b"ARSC".to_vec();
        block.extend(table.iter().flat_map(|at: &u32| at.to_le_bytes()));
        block.extend(chunks.concat());
        block.extend(&chunks[2]);
        (block, chunks)
    }

    #[test]
    fn an_appended_block_gives_the_same_music_as_its_files() {
        let (block, [samples, instruments, song]) = block();
        let read = appended(&block, Board::Sublet).unwrap().unwrap();
        let files = Music::new(Board::Sublet, &samples, &instruments, &[&song, &[], &song]);
        assert_eq!(read.identity(), files.unwrap().identity());
        assert!(appended(b"padding", Board::Sublet).is_none());
        assert!(appended(&[], Board::Sublet).is_none());
    }

    #[test]
    fn a_damaged_block_is_refused() {
        let (good, _) = block();
        let refused = |block: &[u8]| appended(block, Board::Souper).unwrap().err();
        assert_eq!(
            refused(&good[..BLOCK_HEADER - 1]),
            Some(BlockError::Truncated)
        );
        for (field, at) in [(4, 0), (8, 0), (12, 4), (12, u32::MAX)] {
            let mut bad = good.clone();
            bad[field..field + 4].copy_from_slice(&at.to_le_bytes());
            assert_eq!(refused(&bad), Some(BlockError::Offset(at)), "{field}");
        }
        let mut bad = good;
        bad[BLOCK_HEADER] = 0;
        assert_eq!(
            refused(&bad),
            Some(BlockError::Music(MusicError::Signature(Chunk::Samples)))
        );
    }

    #[test]
    fn a_cdf_lists_the_board_the_image_and_the_music() {
        let text = "; made for this test\r\nProSystem\r\n\r\nSUBLET ; board\r\nTwo Words\r\n\
            game file.bin\r\nCORETONE\r\n\tmusic\\samples.smp\t; tab\r\nmusic\\inst.ins\r\na.sng\r\nb.sng";
        let cdf = Cdf::parse(text).unwrap();
        assert_eq!(cdf.board, Board::Sublet);
        assert_eq!(cdf.title, "Two Words");
        assert_eq!(cdf.image, "game file.bin");
        assert_eq!(
            cdf.music,
            ["music\\samples.smp", "music\\inst.ins", "a.sng", "b.sng"]
        );
        let bare = Cdf::parse("prosystem\nSubpar\nT\nr.bin").unwrap();
        assert_eq!((bare.board, bare.music), (Board::Souper, vec![]));
        for other in [
            "",
            "ProSystem\nSOUPER\nT",
            "ProSystem\nLINEAR\nT\nr",
            "Cue\nSOUPER\nT\nr",
        ] {
            assert!(Cdf::parse(other).is_none(), "{other:?}");
        }
    }
}
