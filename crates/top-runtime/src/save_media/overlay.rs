// SPDX-License-Identifier: MPL-2.0
//! ADR-0070 §2.6. A sector pool or family supplies an XOR body. The file layer
//! binds it to its original read-only medium and checks the whole envelope.
//! A mount with a player switch prefixes its session image with one byte.
//! Keeping it in the same offer pairs it with the right body on retries.

use super::{Attached, FileSize, SaveFiles, SaveKey, SaveStore, digest, io};
use std::{fs::File, io::Read as _, path::Path};
use top_content::MediumId;
use top_overlay::Geometry;
use top_session::save_set::DetachReason;

pub(super) struct Overlay {
    base: Vec<u8>,
    switch: bool,
    sectors: Option<Geometry>,
}

// Protection, form, length and checksum after the base identity.
const EXTRA: usize = 2 + 8 + 32;

impl Overlay {
    fn new(slug: &str, base: &MediumId) -> Self {
        let mut header = b"TOPW\0\x01".to_vec();
        // The header follows the same medium across slots as its file name.
        for name in [slug, crate::save_names::kind(&base.role)] {
            header.extend_from_slice(&(name.len() as u64).to_be_bytes());
            header.extend_from_slice(name.as_bytes());
        }
        header.push(base.scheme as u8);
        header.extend_from_slice(&base.digest);
        header.extend_from_slice(&base.size.to_be_bytes());
        Self {
            base: header,
            switch: false,
            sectors: None,
        }
    }

    fn form(&self) -> u8 {
        if self.sectors.is_some() { 1 } else { 2 }
    }

    fn accepts(&self, body: &[u8]) -> bool {
        self.sectors
            .is_none_or(|geometry| geometry.validate(body).is_ok())
    }

    pub(super) fn encode(&self, image: &[u8]) -> io::Result<Vec<u8>> {
        let (protected, body) = if self.switch {
            let [value @ 0..=1, body @ ..] = image else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid save protection switch",
                ));
            };
            (*value, body)
        } else {
            (0, image)
        };
        if !self.accepts(body) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid sector patches",
            ));
        }
        let mut bytes = Vec::with_capacity(self.base.len() + EXTRA + body.len());
        bytes.extend_from_slice(&self.base);
        bytes.extend([protected, self.form()]);
        bytes.extend_from_slice(&(body.len() as u64).to_be_bytes());
        bytes.extend_from_slice(body);
        let checksum = digest(&bytes);
        bytes.extend_from_slice(&checksum);
        Ok(bytes)
    }

    fn decode(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let (payload, checksum) = bytes.split_last_chunk::<32>()?;
        let [protected, form, rest @ ..] = payload.strip_prefix(&self.base[..])? else {
            return None;
        };
        let (len, body) = rest.split_first_chunk::<8>()?;
        if *form != self.form()
            || *protected > u8::from(self.switch)
            || u64::from_be_bytes(*len) != body.len() as u64
            || digest(payload) != *checksum
            || !self.accepts(body)
        {
            return None;
        }
        let mut image = Vec::with_capacity(usize::from(self.switch) + body.len());
        if self.switch {
            image.push(*protected);
        }
        image.extend_from_slice(body);
        Some(image)
    }

    /// The digest of the base that a whole file of the same kind was made
    /// from, if it is not the base of this start.
    fn other_base(&self, bytes: &[u8]) -> Option<[u8; 32]> {
        let (payload, checksum) = bytes.split_last_chunk::<32>()?;
        let (kind, own) = self.identity()?;
        let named = payload.strip_prefix(kind)?.first_chunk::<32>()?;
        (named != own && digest(payload) == *checksum).then_some(*named)
    }

    /// What comes before the digest of the base, and that digest. Its size is
    /// after it.
    fn identity(&self) -> Option<(&[u8], &[u8; 32])> {
        let (header, _size) = self.base.split_last_chunk::<8>()?;
        header.split_last_chunk::<32>()
    }

    /// Why [`Self::decode`] refuses a file, for the player.
    fn refusal(&self, bytes: &[u8]) -> io::Error {
        let hex = |digest: &[u8; 32]| crate::content_key::hex("", digest);
        let why = match (self.other_base(bytes), self.identity()) {
            (Some(named), Some((_, own))) => format!(
                "This save was made with another original image ({}). This start uses {}. \
                 Use that image again, or move the save file away.",
                hex(&named),
                hex(own)
            ),
            _ => "Invalid save overlay".into(),
        };
        io::Error::new(io::ErrorKind::InvalidData, why)
    }
}

/// The body that [`SaveStore::attach_family_overlay`] would find, without a
/// lock, a new folder or a right to write. For a start that owns no save.
///
/// # Errors
/// Names a file that cannot be read, is too long or is not of this base.
pub(crate) fn read_family_overlay(
    folder: &Path,
    files: &SaveFiles,
    slug: &str,
    base: &MediumId,
    max_body: u32,
) -> io::Result<Option<Vec<u8>>> {
    let name = files.memory.as_ref().ok_or(io::ErrorKind::InvalidInput)?;
    let path = folder.join(name);
    let overlay = Overlay::new(slug, base);
    let limit = (overlay.base.len() + EXTRA) as u64 + u64::from(max_body);
    let read = || {
        let file = match File::open(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            opened => opened?,
        };
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(overlay.refusal(&[]));
        }
        let body = overlay.decode(&bytes);
        body.map(Some).ok_or_else(|| overlay.refusal(&bytes))
    };
    read().map_err(|error| super::at_path(&path, error))
}

impl SaveStore {
    /// Attach a sector difference file (ADR-0070 W1–W6). The session image
    /// starts with the protection byte (0 or 1), then the canonical pool body.
    /// The base itself is never opened by the writer.
    ///
    /// # Errors
    /// Reports an inconsistent base size, a malformed file or an attachment
    /// error as for [`Self::attach`].
    pub fn attach_sector_overlay(
        &mut self,
        key: impl Into<SaveKey>,
        files: &SaveFiles,
        slug: &str,
        base: &MediumId,
        geometry: Geometry,
    ) -> io::Result<Attached> {
        if geometry.base_size() != base.size || files.memory.is_none() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut overlay = Overlay::new(slug, base);
        overlay.sectors = Some(geometry);
        overlay.switch = true;
        self.attach_overlay(key.into(), files, overlay, geometry.max_body())
    }

    pub(crate) fn attach_family_overlay(
        &mut self,
        key: impl Into<SaveKey>,
        files: &SaveFiles,
        slug: &str,
        base: &MediumId,
        max_body: u32,
    ) -> io::Result<Attached> {
        self.attach_overlay(key.into(), files, Overlay::new(slug, base), max_body)
    }

    pub(crate) fn attach_switched_overlay(
        &mut self,
        key: impl Into<SaveKey>,
        files: &SaveFiles,
        slug: &str,
        base: &MediumId,
        max_body: u32,
    ) -> io::Result<Attached> {
        let mut overlay = Overlay::new(slug, base);
        overlay.switch = true;
        self.attach_overlay(key.into(), files, overlay, max_body)
    }

    fn attach_overlay(
        &mut self,
        key: SaveKey,
        files: &SaveFiles,
        overlay: Overlay,
        max_body: u32,
    ) -> io::Result<Attached> {
        let max_file = (overlay.base.len() + EXTRA) as u64 + u64::from(max_body);
        let mut found = self.attach(key, files, FileSize::UpTo(max_file))?;
        if let Some(bytes) = found.memory.take() {
            if let Some(image) = overlay.decode(&bytes) {
                found.memory = Some(image);
            } else if self.leave_unfit {
                found.clock = None;
                found.detached = Some(DetachReason::Unfit);
            } else {
                let error = overlay.refusal(&bytes);
                // A failed mount must not leave the key or its lock behind.
                let medium = self.media.remove(&key).expect("attached medium");
                return Err(super::at_path(medium.path().expect("attached file"), error));
            }
        }
        self.media.get_mut(&key).expect("attached medium").overlay = Some(overlay);
        Ok(found)
    }
}

#[test]
fn family_overlay_rejects_another_base_wrong_length_and_torn_writes() {
    let source = crate::attachment::image_medium("simms", b"original");
    let overlay = Overlay::new("arcade", &source);
    let mut image = overlay.encode(b"patch").unwrap();
    assert_eq!(overlay.decode(&image).as_deref(), Some(&b"patch"[..]));
    assert!(!image.windows(8).any(|w| w == b"original"));
    let other = crate::attachment::image_medium("simms", b"replaced");
    let replaced = Overlay::new("arcade", &other);
    assert!(replaced.decode(&image).is_none());
    // The player reads which image the file belongs to.
    let reason = replaced.refusal(&image).to_string();
    for medium in [&source, &other] {
        assert!(reason.contains(&crate::attachment::digest_text(medium)));
    }
    let damaged = "Invalid save overlay";
    assert_eq!(replaced.refusal(&image[1..]).to_string(), damaged);
    assert_eq!(overlay.refusal(&image).to_string(), damaged);
    let elsewhere = Overlay::new("neogeo", &other);
    assert_eq!(elsewhere.refusal(&image).to_string(), damaged);
    assert!(overlay.decode(&image[1..]).is_none());
    image[overlay.base.len() + 10] ^= 1;
    assert!(overlay.decode(&image).is_none());
    assert_eq!(replaced.refusal(&image).to_string(), damaged);
    image[overlay.base.len() + 9] = 4;
    let end = image.len() - 32;
    let checksum = digest(&image[..end]);
    image[end..].copy_from_slice(&checksum);
    assert!(overlay.decode(&image).is_none());
}

#[test]
fn family_overlay_switch_is_checked_and_kept_out_of_the_body() {
    let base = crate::attachment::image_medium("floppy", b"disk");
    let fixed = Overlay::new("marty", &base);
    let mut switched = Overlay::new("marty", &base);
    switched.switch = true;
    let plain = fixed.encode(b"patch").unwrap();
    assert_eq!(switched.encode(b"\0patch").unwrap(), plain);
    assert_eq!(switched.decode(&plain).unwrap(), b"\0patch");
    let mut locked = switched.encode(b"\x01patch").unwrap();
    assert_eq!(switched.decode(&locked).unwrap(), b"\x01patch");
    assert!(fixed.decode(&locked).is_none());
    assert!(switched.encode(&[]).is_err());
    assert!(switched.encode(b"\x02patch").is_err());
    locked[fixed.base.len()] = 2;
    let end = locked.len() - 32;
    let sum = digest(&locked[..end]);
    locked[end..].copy_from_slice(&sum);
    assert!(switched.decode(&locked).is_none());
}

#[test]
fn sector_form_checks_the_body_on_both_sides_of_the_envelope() {
    let base = crate::attachment::image_medium("card", &[0; 8]);
    let geometry = Geometry::new(base.size, 4, 2).unwrap();
    let mut pool = top_overlay::SectorPool::new(geometry).unwrap();
    pool.write(1, &[1; 4], |_| Some(&[0; 4])).unwrap();
    let mut sectors = Overlay::new("test", &base);
    sectors.switch = true;
    sectors.sectors = Some(geometry);
    let mut family = Overlay::new("test", &base);
    family.switch = true;
    let mut image = vec![1];
    image.extend_from_slice(pool.body());
    let mut bytes = sectors.encode(&image).unwrap();
    let start = sectors.base.len();
    assert_eq!(&bytes[start..start + 2], &[1, 1]);
    assert_eq!(sectors.decode(&bytes).unwrap(), image);
    assert!(family.decode(&bytes).is_none());
    assert!(sectors.decode(&family.encode(&image).unwrap()).is_none());
    bytes[start + 10] ^= 1;
    assert!(sectors.decode(&bytes).is_none());
    // An out-of-range index with a valid checksum still fails W3.
    image[20] = 2;
    assert!(sectors.encode(&image).is_err());
    let end = bytes.len() - 32;
    bytes[start + 10..end].copy_from_slice(&image[1..]);
    let checksum = digest(&bytes[..end]);
    bytes[end..].copy_from_slice(&checksum);
    assert!(sectors.decode(&bytes).is_none());
}
