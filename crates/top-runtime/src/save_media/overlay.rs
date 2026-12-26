// SPDX-License-Identifier: MPL-2.0
//! ADR-0070 §2.6. A family supplies a canonical XOR body. The file layer
//! binds it to its original read-only medium and checks the whole envelope.
//! A write-protect switch is absent on these mounts.

use super::{Attached, FileSize, SaveFiles, SaveKey, SaveStore, digest, io};
use top_content::MediumId;
use top_session::save_set::DetachReason;

pub(super) struct FamilyOverlay(Vec<u8>);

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
        header.extend_from_slice(&[0, 2]);
        Self(header)
    }

    pub(super) fn encode(&self, body: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.0.len() + 40 + body.len());
        bytes.extend_from_slice(&self.0);
        bytes.extend_from_slice(&(body.len() as u64).to_be_bytes());
        bytes.extend_from_slice(body);
        let checksum = digest(&bytes);
        bytes.extend_from_slice(&checksum);
        bytes
    }

    fn decode<'a>(&self, bytes: &'a [u8]) -> Option<&'a [u8]> {
        let (payload, checksum) = bytes.split_last_chunk::<32>()?;
        let (len, body) = payload
            .strip_prefix(&self.0[..])?
            .split_first_chunk::<8>()?;
        if u64::from_be_bytes(*len) != body.len() as u64 || digest(payload) != *checksum {
            return None;
        }
        Some(body)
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
        let key = key.into();
        let overlay = FamilyOverlay::new(slug, base);
        let max_file = overlay.0.len() as u64 + 40 + u64::from(max_body);
        let mut found = self.attach(key, files, FileSize::UpTo(max_file))?;
        if let Some(bytes) = found.memory.take() {
            if let Some(body) = overlay.decode(&bytes) {
                found.memory = Some(body.to_vec());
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
    let mut image = overlay.encode(b"patch");
    assert_eq!(overlay.decode(&image), Some(&b"patch"[..]));
    assert!(!image.windows(8).any(|w| w == b"original"));
    let other = crate::attachment::image_medium("simms", b"replaced");
    assert!(
        FamilyOverlay::new("arcade", &other)
            .decode(&image)
            .is_none()
    );
    assert!(overlay.decode(&image[1..]).is_none());
    image[overlay.0.len() + 8] ^= 1;
    assert!(overlay.decode(&image).is_none());
    image[overlay.0.len() + 7] = 4;
    let end = image.len() - 32;
    let checksum = digest(&image[..end]);
    image[end..].copy_from_slice(&checksum);
    assert!(overlay.decode(&image).is_none());
}
