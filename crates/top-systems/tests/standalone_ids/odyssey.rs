// SPDX-License-Identifier: MPL-2.0

use top_systems::odyssey::{BEHAVIOUR_EPOCH, Card, Config, MACHINE_TAG, Machine};

#[test]
fn odyssey_cold_identity() {
    assert_eq!(MACHINE_TAG, *b"ODY1");
    assert_eq!(BEHAVIOUR_EPOCH, 1);
    let table = Machine::resource_table();
    assert!(table.closed(1));
    let machine = Machine::new(Config {
        links: Card::Card1.links(),
        ..Config::default()
    })
    .unwrap();
    let identity = machine.identity();
    assert_eq!(identity.behaviour_epoch, 1);
    assert_eq!(
        (
            table.fingerprint(),
            u128::from_be_bytes(identity.fingerprint)
        ),
        (
            0xdcca_2b48_c7e0_bf4a,
            0x4bbb_136d_a39a_2e28_55f7_8ecb_acc0_3e8f
        )
    );
}
