// SPDX-License-Identifier: MPL-2.0
//! ADR-0070 §2.6. A family supplies a canonical XOR body. The file layer
//! binds it to its original read-only medium and checks the whole envelope.
//! A mount with a player switch prefixes its session image with one byte.
//! Keeping it in the same offer pairs it with the right body on retries.

use super::{Attached, FileSize, SaveFiles, SaveKey, SaveStore, digest, io};
use top_content::MediumId;
use top_session::save_set::DetachReason;

pub(super) struct FamilyOverlay {
    base: Vec<u8>,
    switch: bool,
}

// Protection, family form, length and checksum after the base identity.
const EXTRA: usize = 2 + 8 + 32;

impl FamilyOverlay {
    fn new(slug: &str, base: &MediumId) -> Self {
        let mut header = b"TOPW\0\x01".to_vec();
        for name in [slug, base.role.as_str()] {
            header.extend_from_slice(&(name.len() as u64).to_be_bytes());
            header.extend_from_slice(name.as_bytes());
        }
        header.push(base.scheme as u8);
        header.extend_from_slice(&base.digest);
        header.extend_from_slice(&base.size.to_be_bytes());
        Self {
            base: header,
            switch: false,
        }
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
        let mut bytes = Vec::with_capacity(self.base.len() + EXTRA + body.len());
        bytes.extend_from_slice(&self.base);
        bytes.extend([protected, 2]);
        bytes.extend_from_slice(&(body.len() as u64).to_be_bytes());
        bytes.extend_from_slice(body);
        let checksum = digest(&bytes);
        bytes.extend_from_slice(&checksum);
        Ok(bytes)
    }

    fn decode(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let (payload, checksum) = bytes.split_last_chunk::<32>()?;
        let [protected, 2, rest @ ..] = payload.strip_prefix(&self.base[..])? else {
            return None;
        };
        let (len, body) = rest.split_first_chunk::<8>()?;
        if *protected > u8::from(self.switch)
            || u64::from_be_bytes(*len) != body.len() as u64
            || digest(payload) != *checksum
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
}

impl SaveStore {
    pub(crate) fn attach_family_overlay(
        &mut self,
        key: impl Into<SaveKey>,
        files: &SaveFiles,
        slug: &str,
        base: &MediumId,
        max_body: u32,
    ) -> io::Result<Attached> {
        self.attach_overlay(key.into(), files, FamilyOverlay::new(slug, base), max_body)
    }

    pub(crate) fn attach_switched_overlay(
        &mut self,
        key: impl Into<SaveKey>,
        files: &SaveFiles,
        slug: &str,
        base: &MediumId,
        max_body: u32,
    ) -> io::Result<Attached> {
        let mut overlay = FamilyOverlay::new(slug, base);
        overlay.switch = true;
        self.attach_overlay(key.into(), files, overlay, max_body)
    }

    fn attach_overlay(
        &mut self,
        key: SaveKey,
        files: &SaveFiles,
        overlay: FamilyOverlay,
        max_body: u32,
    ) -> io::Result<Attached> {
        let max_file = (overlay.base.len() + EXTRA) as u64 + u64::from(max_body);
        let mut found = self.attach(key, files, FileSize::UpTo(max_file))?;
        if let Some(bytes) = found.memory.take() {
            if let Some(image) = overlay.decode(&bytes) {
                found.memory = Some(image);
            } else if self.leave_unfit {
                found.detached = Some(DetachReason::Unfit);
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid save overlay",
                ));
            }
        }
        self.media.get_mut(&key).expect("attached medium").overlay = Some(overlay);
        Ok(found)
    }
}

#[test]
fn family_overlay_rejects_another_base_wrong_length_and_torn_writes() {
    let source = crate::attachment::image_medium("simms", b"original");
    let overlay = FamilyOverlay::new("arcade", &source);
    let mut image = overlay.encode(b"patch").unwrap();
    assert_eq!(overlay.decode(&image).as_deref(), Some(&b"patch"[..]));
    assert!(!image.windows(8).any(|w| w == b"original"));
    let other = crate::attachment::image_medium("simms", b"replaced");
    assert!(
        FamilyOverlay::new("arcade", &other)
            .decode(&image)
            .is_none()
    );
    assert!(overlay.decode(&image[1..]).is_none());
    image[overlay.base.len() + 10] ^= 1;
    assert!(overlay.decode(&image).is_none());
    image[overlay.base.len() + 9] = 4;
    let end = image.len() - 32;
    let checksum = digest(&image[..end]);
    image[end..].copy_from_slice(&checksum);
    assert!(overlay.decode(&image).is_none());
}

#[test]
fn family_overlay_switch_is_checked_and_kept_out_of_the_body() {
    let base = crate::attachment::image_medium("floppy", b"disk");
    let fixed = FamilyOverlay::new("marty", &base);
    let mut switched = FamilyOverlay::new("marty", &base);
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
