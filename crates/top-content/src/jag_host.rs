// SPDX-License-Identifier: MPL-2.0
//! File exchange for the Jaguar development cartridges. The desktop supplies
//! one archive at launch and can save a new one on request. Member names are
//! only ever used inside the virtual card, never joined to a host path.

use std::io::{self, Cursor, Read, Write};

pub use top_cart::host_files::HostFileImage;
use top_cart::host_files::{DATA_LEN, MAX_FILES, normalize_file_path};
use zip::{
    CompressionMethod, ZipReadOptions, ZipWriter, read::Config, unstable::read::ZipIterable,
    write::SimpleFileOptions,
};

/// Room for the bounded card and ZIP headers.
pub const MAX_ARCHIVE_BYTES: usize = 2 * DATA_LEN;

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

/// Read a stored or deflated ZIP without extracting anything to disk.
///
/// # Errors
/// Refuses malformed archives, links, unsafe or duplicate paths and images
/// that exceed the virtual card's limits.
pub fn decode(bytes: &[u8]) -> io::Result<HostFileImage> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(invalid());
    }
    let mut zip = ZipIterable::try_new(Cursor::new(bytes), Config::default())?
        .enforce_header_consistency(true);
    let entries = zip.files()?;
    // Count directory headers too, before allocating or decoding member data.
    if entries.len() > crate::MAX_ARCHIVE_ENTRIES {
        return Err(invalid());
    }
    let mut remaining = DATA_LEN;
    let mut files = Vec::new();
    while let Some(entry) = entries.next() {
        let entry = entry?;
        let name = std::str::from_utf8(entry.name_raw()).map_err(|_| invalid())?;
        let name = normalize_file_path(name.strip_suffix('/').unwrap_or(name).as_bytes())
            .ok_or_else(invalid)?;
        if entry.is_symlink() || entry.encrypted() {
            return Err(invalid());
        }
        if entry.is_dir() {
            continue;
        }
        if files.len() == MAX_FILES
            || entry.size() > remaining as u64
            || !matches!(
                entry.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(invalid());
        }
        let size = entry.size();
        let mut data = Vec::new();
        entry
            .with_reader(entries.reader_mut(), ZipReadOptions::default())?
            .take(size + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 != size {
            return Err(invalid());
        }
        remaining -= data.len();
        files.push((name, data));
    }
    HostFileImage::from_entries(&files).map_err(io::Error::other)
}

/// Build a portable archive from a snapshot of the virtual host.
///
/// # Errors
/// Invalid paths, duplicate names, excessive contents or a ZIP encoding error.
pub fn encode(files: &[(String, Vec<u8>)]) -> io::Result<Vec<u8>> {
    let image = HostFileImage::from_entries(files).map_err(io::Error::other)?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, data) in image.entries() {
        zip.start_file(name.as_str(), options)?;
        zip.write_all(data)?;
    }
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamedrive_zip_round_trip_preserves_binary_data_and_nested_paths() {
        let files = vec![("z".into(), vec![]), ("dir/a".into(), vec![0, 0xff, 2])];
        let archive = encode(&files).unwrap();
        assert_eq!(
            decode(&archive).unwrap(),
            HostFileImage::from_entries(&files).unwrap()
        );
        assert!(decode(&archive[..archive.len() / 2]).is_err());
        assert!(decode(&encode(&[]).unwrap()).unwrap().is_empty());
    }

    #[test]
    fn skunkboard_zip_rejects_traversal_aliases_and_excess_data() {
        let archive = |names: &[&str], size| {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            for name in names {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(&vec![0; size]).unwrap();
            }
            zip.finish().unwrap().into_inner()
        };
        for bad in ["../bad", "/bad", "C:/bad", "dir/../bad"] {
            assert!(decode(&archive(&[bad], 1)).is_err());
        }
        assert!(decode(&archive(&["a/b", "a\\b"], 1)).is_err());
        assert!(decode(&archive(&["a", "b"], DATA_LEN / 2 + 1)).is_err());
    }
}
