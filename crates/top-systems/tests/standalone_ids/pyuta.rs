// SPDX-License-Identifier: MPL-2.0
use top_state::{
    Stateful,
    file::{Directory, FileMachine},
};
use top_systems::{
    Play, RunOutcome, Time,
    pyuta::{
        BEHAVIOUR_EPOCH, Cartridge, FIRMWARE_LEN, FIRMWARE_SHA1, Firmware, MACHINE_TAG, Machine,
        Pyuta, PyutaExt, Width,
    },
};

use super::common::{INSTANCE, KINDS, run};

// Fixture metadata stands in for content resolution. Identity hashes the
// actual synthetic bytes, including the reset pair and MOV @>8000,R1.
fn firmware() -> Firmware {
    let mut image = vec![0; FIRMWARE_LEN];
    image[..4].copy_from_slice(&[0xf0, 0, 2, 0]);
    image[512..518].copy_from_slice(&[0xc0, 0x60, 0x80, 0, 3, 0x40]);
    Firmware::resolve(Some((image.into(), FIRMWARE_SHA1))).unwrap()
}

#[test]
fn pyuta_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"PYJR");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"PYBD", 1));
    assert_eq!(BEHAVIOUR_EPOCH, 2);
    let table = Machine::resource_table();
    assert!(table.closed(1));
    assert_eq!(table.fingerprint(), 0xcd53_37f2_1629_b34e);
    for (size, previous, fingerprint) in [
        (
            0,
            0x1c7d_7568_a54d_9337_f1c1_0e68_a1b9_ff1b,
            0x7cba_e560_98dd_877f_1b03_2634_d1e8_07b8,
        ),
        (
            8192,
            0xbdaf_0de9_31ba_4c02_8735_afc2_e754_c1b7,
            0xe44f_dea0_462a_4dc4_e757_1a00_fbed_99fc,
        ),
        (
            16384,
            0xe9ff_ca28_25d6_94fb_a0ff_5af5_fa3b_c593,
            0x2774_625d_79ae_d867_c072_a724_4fcc_5c35,
        ),
        (
            32768,
            0xb93e_3a43_41fe_ae39_25bb_14a1_d8f1_6ea2,
            0xd4fa_ad1b_395c_d433_6830_2e58_60c6_94af,
        ),
    ] {
        let boot = || {
            let cart = (size != 0).then(|| Cartridge::new(vec![0x5a; size].into(), &[]).unwrap());
            Pyuta::power_on(firmware(), cart, INSTANCE).unwrap()
        };
        let mut system = boot();
        assert_eq!(
            u128::from_be_bytes(system.machine().prior_file_fingerprint(1).unwrap()),
            previous
        );
        assert_eq!(
            u128::from_be_bytes(system.machine().identity().fingerprint),
            fingerprint
        );
        let at = Time::md(8_000);
        assert_eq!(
            system.run_until(&mut Play, at, &mut system.slot()),
            RunOutcome::Reached(at)
        );
        assert_eq!(
            system.machine().cpu().peek(0xf002, Width::Word),
            Some(if size == 0 { 0xffff } else { 0x5a5a })
        );
        let mut scratch = system.state_scratch();
        let (size, count) = system.pyuta_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let length = system.pyuta_save_file(&mut file, &mut scratch).unwrap();
        let mut restored = boot();
        restored
            .pyuta_load_file(&file[..length], &mut scratch, &mut Directory::new(count))
            .unwrap();
        assert_eq!(restored.cut(), at);
        let mut second = vec![0; size];
        let written = restored.pyuta_save_file(&mut second, &mut scratch).unwrap();
        assert_eq!(file[..length], second[..written]);
    }
}

#[test]
fn pyuta_all_execution_policies_share_the_exact_trace() {
    let traces = KINDS.map(|kind| {
        let mut system = Pyuta::power_on(firmware(), None, INSTANCE).unwrap();
        run(&mut system, kind, 1)
    });
    assert_eq!(traces, [traces[0]; 3]);
}
