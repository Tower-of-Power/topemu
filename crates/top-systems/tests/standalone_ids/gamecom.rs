// SPDX-License-Identifier: MPL-2.0
//! Game.com launch and state file identities (ADR-0052 §3).

use std::num::NonZeroU64;

use top_state::{
    StateError, Stateful,
    file::{self, Compatibility, Directory},
    xxh64,
};
use top_systems::{
    Play, RunOutcome, System, Time,
    gamecom::{
        BEHAVIOUR_EPOCH, Cartridge, EXTENDED_RAM_LEN, Gamecom, GamecomExt, MACHINE_TAG, Machine,
        Media, Model,
    },
};

use super::common::INSTANCE;

fn cartridge(byte: u8, len: usize) -> Cartridge {
    Cartridge::new(vec![byte; len].into()).unwrap()
}

fn media(model: Model) -> Media {
    let mut internal = vec![0xff; 0x1000];
    // At reset, write 5Ah into RAM at 90h, then loop in HALT.
    internal[0x20..0x26].copy_from_slice(&[0x58, 0x5a, 0x90, 0xf1, 0xd8, 0xfd]);
    Media {
        internal_rom: internal.into(),
        system_rom: vec![0x33; 0x4_0000].into(),
        cartridges: [
            Some(cartridge(0x11, 0x8000)),
            (model == Model::Original).then(|| cartridge(0x22, 0x1_0000)),
        ],
    }
}

fn save_file(system: &System<Gamecom>) -> (Vec<u8>, Directory) {
    let mut scratch = system.state_scratch();
    let (size, entries) = system.gamecom_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = system
        .gamecom_save_file(&mut bytes, &mut scratch, &[])
        .unwrap();
    bytes.truncate(len);
    (bytes, Directory::new(entries))
}

fn positional(system: &System<Gamecom>) -> Vec<u8> {
    let mut bytes = vec![0; system.gamecom_positional_len()];
    system
        .gamecom_encode(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

/// The reset digests follow the File v2 grammar with the five locked
/// scalar layouts, three zero-filled blocks and four manifest entries.
#[test]
fn gamecom_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"GCOM");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"GCBD", 1));
    assert_eq!(BEHAVIOUR_EPOCH, 4);
    assert_eq!(
        Machine::resource_table().fingerprint(),
        0xd687_ef01_b774_2d87
    );
    for (model, fingerprint, digest) in [
        (
            Model::Original,
            0xe1ef_c56f_b353_c7df_b5c3_ed4f_cf8a_1bb2_u128,
            0x1424_cf0e_3b69_9be9,
        ),
        (
            Model::PocketPro,
            0xe809_d3da_b2f6_5236_0ff5_f29e_1af1_dd04,
            0x6354_04c6_520b_de19,
        ),
    ] {
        let cold = Gamecom::power_on(model, media(model), INSTANCE).unwrap();
        assert_eq!(cold.state().schema_digest(), 0x9795_5604_622b_ec56);
        assert_eq!(u128::from_be_bytes(cold.gamecom_fingerprint()), fingerprint);
        let (file, mut directory) = save_file(&cold);
        assert_eq!(xxh64(0, &file), digest);

        // Battery contents and the instance number can differ at load.
        let kept = [0xa5; EXTENDED_RAM_LEN];
        let mut live = Gamecom::power_on_kept(
            model,
            media(model),
            Some(&kept),
            NonZeroU64::new(2).unwrap(),
        )
        .unwrap();
        let at = Time::gamecom(530_000);
        assert_eq!(
            live.run_until(&mut Play, at, &mut live.slot()),
            RunOutcome::Reached(at)
        );
        assert_eq!(live.machine().board().memory.ram.bytes()[0x90], 0x5a);
        assert_eq!(live.machine().extended_ram(), kept);
        let mut scratch = live.state_scratch();
        let report = live
            .gamecom_load_file(&file, &mut scratch, &mut directory)
            .unwrap();
        assert_eq!(report.compatibility, Compatibility::Exact);
        assert!(!report.tainted);
        assert_eq!(live.cut(), Time::gamecom(0));
        assert_eq!(positional(&live), positional(&cold));
        assert_eq!(save_file(&live).0, file);
    }
}

fn reject_launch(from: Model, to: Model, images: Media, error: file::Error) {
    let mut source = Gamecom::power_on(from, media(from), INSTANCE).unwrap();
    let at = Time::gamecom(524_289); // One tick into the first MOV.
    assert_eq!(
        source.run_until(&mut Play, at, &mut source.slot()),
        RunOutcome::Reached(at)
    );
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let (file, mut directory) = save_file(&source);
    let image = positional(&source);
    let mut target = Gamecom::power_on(to, images, NonZeroU64::new(2).unwrap()).unwrap();
    let before = positional(&target);
    let history = target.history_stamp();
    let mut scratch = target.state_scratch();
    assert_eq!(
        target.gamecom_load_file(&file, &mut scratch, &mut directory),
        Err(error)
    );
    assert_eq!(positional(&target), before);
    assert_eq!(
        target.gamecom_decode(&image, &mut scratch),
        Err(StateError::Identity)
    );
    assert_eq!(positional(&target), before);
    assert_eq!(target.load(&mut slot), Err(StateError::Identity));
    assert_eq!(positional(&target), before);
    assert!(target.history_stamp() == history);
}

/// All three forms reject a different launch before replacing any state.
/// A File also identifies the first differing field or manifest entry.
#[test]
fn gamecom_rejects_foreign_models_firmware_and_slots_atomically() {
    use Model::{Original, PocketPro};

    // Both launches have exactly one cartridge, in the same slot.
    reject_launch(
        PocketPro,
        Original,
        media(PocketPro),
        file::Error::Identity("model"),
    );
    let reject = |images, index| {
        reject_launch(Original, Original, images, file::Error::Manifest(index));
    };
    let mut internal = media(Original);
    internal.internal_rom[0] ^= 1;
    reject(internal, 0);
    let mut system = media(Original);
    system.system_rom[0] ^= 1;
    reject(system, 1);
    let mut swapped = media(Original);
    swapped.cartridges.swap(0, 1);
    reject(swapped, 2);
    let mut mirrored = media(Original);
    mirrored.cartridges[0] = Some(cartridge(0x11, 0x1_0000));
    reject(mirrored, 2);
    let mut changed = media(Original);
    changed.cartridges[1] = Some(cartridge(0x23, 0x1_0000));
    reject(changed, 3);
    reject(media(PocketPro), 3);
}
