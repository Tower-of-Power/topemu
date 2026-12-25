// SPDX-License-Identifier: MPL-2.0
use std::fs;

use top_session::{SlotInfo, wrap_slot};

use super::*;

/// A slot of exactly `length` bytes: a stretch that packs well, then one that
/// does not.
fn slot(length: usize) -> Vec<u8> {
    let around = wrap_slot(7, [3; 32], "Level 2", None, b"").unwrap().len();
    let mut file = vec![0x5A; length - around];
    let half = file.len() / 2;
    let mut word = 0x9E37_79B9_7F4A_7C15_u64;
    for bytes in file[half..].chunks_mut(8) {
        word ^= word << 13;
        word ^= word >> 7;
        word ^= word << 17;
        bytes.copy_from_slice(&word.to_be_bytes()[..bytes.len()]);
    }
    let slot = wrap_slot(7, [3; 32], "Level 2", None, &file).unwrap();
    assert_eq!(slot.len(), length);
    slot
}

fn front_length(sealed: &[u8]) -> usize {
    Head::read(sealed).unwrap().unwrap().front
}

/// Where the first frame begins.
fn frames(sealed: &[u8]) -> usize {
    HEAD + front_length(sealed)
}

#[test]
fn a_slot_is_packed_above_one_mebibyte_and_comes_back() {
    let short = slot(FRAME);
    assert!(matches!(seal(&short), Cow::Borrowed(bytes) if bytes == short));
    for length in [FRAME + 1, 2 * FRAME, 9 * FRAME + 5] {
        let slot = slot(length);
        let sealed = seal(&slot);
        assert!(sealed.starts_with(MAGIC), "{length}");
        assert!(sealed.len() < length * 3 / 4, "{length}: {}", sealed.len());
        assert!(open(&sealed).unwrap() == slot, "{length}");
        let file = session_file(&sealed).unwrap();
        assert!(file == slot_file(&slot).unwrap(), "{length}");
    }
}

#[test]
fn a_slot_that_is_not_packed_opens_at_any_length() {
    for slot in [slot(FRAME), slot(3 * FRAME), b"another file".to_vec()] {
        assert!(matches!(open(&slot).unwrap(), Cow::Borrowed(bytes) if bytes == slot));
    }
    // Nothing to list: it stays as it is.
    let unknown = vec![1; 2 * FRAME];
    assert!(matches!(seal(&unknown), Cow::Borrowed(bytes) if bytes == unknown));
}

#[test]
fn a_list_reads_the_front_and_not_the_frames() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("game.slot1.state");
    let slot = slot(3 * FRAME);
    write(&path, &slot).unwrap();
    let mut file = fs::read(&path).unwrap();
    assert!(open(&file).unwrap() == slot, "another slot");
    let listed = |bytes: &[u8]| {
        let mut directory = Directory::new(1);
        let info = inspect_slot(bytes, &mut directory).unwrap();
        assert_eq!((info.field, info.content), (7, [3; 32]));
        assert_eq!(info.label, "Level 2");
        let (width, height) = SlotInfo::THUMBNAIL_SIZE;
        assert_eq!(info.thumbnail_rgb.len(), width * height * 3);
    };
    listed(&read_front(&path).unwrap());
    // Without the frames there is still all that a list shows.
    file.truncate(frames(&file));
    fs::write(&path, &file).unwrap();
    listed(&read_front(&path).unwrap());
    assert!(open(&file).is_err());

    // A slot that is not packed is given whole.
    fs::write(&path, b"plain").unwrap();
    assert_eq!(read_front(&path).unwrap(), b"plain");
}

#[test]
fn a_damaged_file_is_refused() {
    let slot = slot(2 * FRAME + 100);
    let sealed = seal(&slot).into_owned();
    let start = frames(&sealed);
    let changed = |at: usize, to: &[u8]| {
        let mut bytes = sealed.clone();
        bytes[at..at + to.len()].copy_from_slice(to);
        bytes
    };
    // Version, codec and the zero after it are another format.
    for (at, to) in [(5, 2), (6, 2), (7, 1)] {
        assert_eq!(open(&changed(at, &[to])), Err(StateError::Incompatible));
    }
    let length = |by: usize| ((slot.len() + by) as u64).to_be_bytes();
    let word = |value: usize| u32::try_from(value).unwrap().to_be_bytes();
    let front = front_length(&sealed);
    let cases = [
        ("longer", changed(8, &length(1))),
        ("too long", changed(8, &(MAX_SLOT + 1).to_be_bytes())),
        ("hash", changed(16, &[sealed[16] ^ 1])),
        ("front length", changed(24, &word(front + 1))),
        ("front too long", changed(24, &word(MAX_FRONT + 1))),
        ("front", changed(HEAD + 40, &[sealed[HEAD + 40] ^ 1])),
        ("empty frame", changed(start, &word(0))),
        ("frame too long", changed(start, &word(FRAME + 1))),
        ("frame gives more", changed(start, &word(FRAME - 1))),
        (
            "packed longer than raw",
            changed(start + 4, &word(FRAME + 1)),
        ),
        ("packed shorter", changed(start + 4, &word(100))),
        ("stream", changed(start + 8, &[0xFF; 8])),
        ("bytes after", [&sealed[..], &[0]].concat()),
    ];
    for (name, bytes) in cases {
        assert_eq!(open(&bytes), Err(StateError::Invalid), "{name}");
    }
    for length in [
        5,
        7,
        HEAD - 1,
        HEAD + 9,
        start,
        start + 7,
        start + 9,
        sealed.len() - 1,
    ] {
        assert_eq!(
            open(&sealed[..length]),
            Err(StateError::Invalid),
            "{length}"
        );
    }
}

#[test]
fn a_front_that_differs_from_the_slot_is_refused() {
    let slot = slot(FRAME + 1);
    let sealed = seal(&slot).into_owned();
    // A good front, of another slot.
    let other = wrap_slot(8, [3; 32], "Level 2", None, b"").unwrap();
    assert_eq!(other.len(), front_length(&sealed));
    let mut mixed = sealed;
    mixed[HEAD..HEAD + other.len()].copy_from_slice(&other);
    assert_eq!(open(&mixed), Err(StateError::Invalid));
}
