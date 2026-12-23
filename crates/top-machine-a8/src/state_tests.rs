// SPDX-License-Identifier: MPL-2.0

extern crate alloc;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_state::{
    Scratch, Slot, Synced,
    file::{Directory, MediaPolicy},
    load, save, xxh64,
};

use super::*;

#[test]
fn hostile_keyboard_checkpoint_is_refused_before_installing_scalars() {
    let machine = Machine::new(
        Config::default(),
        RomImages {
            os: Some(vec![0; 0x4000].into()),
            ..RomImages::default()
        },
    )
    .unwrap();
    let identity = machine.identity();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::md(0));
    let mut slot = Slot::new(&synced, synced.sys.scalars());

    for bytes in [
        [0, 0, 0, 0, 0, 0, 0, 1, 0, 0], // L held on a detached panel.
        [0, 0, 0, 0, 0, 0, 0, 8, 0, 1], // Unfitted switch at scan code 3.
        [0, 0, 0, 0, 0, 0, 0, 0, 2, 1], // Unwired KR2 row.
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 1], // Presence differs from live TRIG2.
    ] {
        let KeyboardConnector::Detachable(mut panel) = KeyboardConnector::new(false);
        panel.get(&mut bytes.as_slice()).unwrap();
        synced.sys.keyboard = KeyboardConnector::Detachable(panel);
        save(&mut synced, &mut slot).unwrap();
        synced.sys.keyboard = KeyboardConnector::default();
        assert_eq!(load(&mut synced, &mut slot), Err(StateError::InvalidScalar));
        assert_eq!(synced.sys.keyboard, KeyboardConnector::default());
        assert_eq!(synced.cut(), Time::md(0));
    }
}

/// A File image with one scalar chunk cut out and the `END ` count lowered to
/// match, so only the absence of the chunk is wrong.
fn without(image: &[u8], key: file::Key) -> Vec<u8> {
    const HEADER: usize = 23;
    const END: usize = HEADER + 4 + 8;

    let mut frame = [0; 9];
    frame[..4].copy_from_slice(&key.tag);
    frame[4..8].copy_from_slice(&key.path);
    frame[8] = key.kind;
    let start = image
        .windows(frame.len())
        .position(|at| at == frame)
        .unwrap();
    let len = u32::from_be_bytes(image[start + 19..start + HEADER].try_into().unwrap());
    let next = start + HEADER + len as usize + 8;

    let mut cut = [&image[..start], &image[next..]].concat();
    let end = cut.len() - END;
    let (frame, sum) = cut[end..].split_at_mut(HEADER + 4);
    assert_eq!(&frame[..4], b"END ");
    let count = u32::from_be_bytes(frame[HEADER..].try_into().unwrap());
    frame[HEADER..].copy_from_slice(&(count - 1).to_be_bytes());
    sum.copy_from_slice(&xxh64(0, frame).to_be_bytes());
    cut
}

#[test]
fn file_state_without_the_controller_instance_is_refused() {
    let build = || {
        Machine::new(
            Config::default(),
            RomImages {
                os: Some(vec![0; 0x4000].into()),
                ..RomImages::default()
            },
        )
        .unwrap()
    };
    let reference = build();
    let machine = build();
    let identity = machine.identity();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::md(0));
    let mut scratch = Scratch::new(synced.sys.scalars());
    let mut directory = Directory::new(32);
    let key = file::Key {
        tag: *b"A8CT",
        path: [10, 0, 0, 0],
        kind: 1,
    };

    reference.params.with_file_identity(|id| {
        let mut image = vec![
            0;
            file::buffer_requirements(&synced, id, &mut scratch)
                .unwrap()
                .0
        ];
        let used = file::encode(&synced, id, &mut image, &mut scratch).unwrap();
        image.truncate(used);
        let hostile = without(&image, key);
        let refused = file::decode(
            &mut synced,
            id,
            &hostile,
            &mut scratch,
            &mut directory,
            MediaPolicy::Require,
        );
        assert!(matches!(refused, Err(file::Error::Missing(missing)) if missing == key));
        file::decode(
            &mut synced,
            id,
            &image,
            &mut scratch,
            &mut directory,
            MediaPolicy::Require,
        )
        .unwrap();
    });
}
