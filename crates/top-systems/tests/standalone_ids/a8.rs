// SPDX-License-Identifier: MPL-2.0

#[test]
fn atari_8_bit_machine_tag() {
    assert_eq!(top_systems::A8_MACHINE_TAG, *b"A8PC");
}
