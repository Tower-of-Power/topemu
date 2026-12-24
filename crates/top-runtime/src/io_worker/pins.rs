// SPDX-License-Identifier: MPL-2.0
//! What each way to open a save file does with the folder (ADR-0070, step 1).
//!
//! The rows say which files stand beside the save, and which lengths are
//! refused. They describe the code before the one writer of ADR-0070 replaces
//! it, and a family that moves there must still pass its row.
use std::time::Duration;

use super::*;

/// Every file of the folder, without the staging files of a replacement.
fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn write(worker: &SaveWorker, id: u64, bytes: Vec<u8>) {
    worker.write((id, bytes)).unwrap();
    let (reply, result) = worker
        .replies
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    assert_eq!(reply, id);
    result.unwrap();
}

type Open = fn(PathBuf) -> io::Result<(SaveWorker, Option<Vec<u8>>)>;

/// Name, opener, length, files after the first write.
const ROWS: [(&str, Open, usize, &[&str]); 8] = [
    ("game.sav", SaveWorker::start, 100, &["game.sav"]),
    (
        "a7800-x.ram",
        SaveWorker::start_a7800_battery,
        2048,
        &["a7800-x.ram", "a7800-x.ram.lock"],
    ),
    (
        "ngcd-cdz-jp.srm",
        SaveWorker::start_profile_card,
        8192,
        &[
            "ngcd-cdz-jp.srm",
            "ngcd-cdz-jp.srm.generation",
            "ngcd-cdz-jp.srm.lock",
        ],
    ),
    (
        "pcfx-internal.bkp",
        |path| SaveWorker::start_pcfx_backup(path, PcfxSaveStore::Internal),
        0x8000,
        &[
            "pcfx-internal.bkp",
            "pcfx-internal.bkp.generation",
            "pcfx-internal.bkp.lock",
        ],
    ),
    (
        "pcfx-fxbmp.bkp",
        |path| SaveWorker::start_pcfx_backup(path, PcfxSaveStore::FxBmp),
        0x2_0000,
        &[
            "pcfx-fxbmp.bkp",
            "pcfx-fxbmp.bkp.generation",
            "pcfx-fxbmp.bkp.lock",
        ],
    ),
    (
        "pce-bram-pce-duo-jp.srm",
        |path| SaveWorker::start_pce(path, 0x800),
        0x800,
        &[
            "pce-bram-pce-duo-jp.srm",
            "pce-bram-pce-duo-jp.srm.generation",
            "pce-bram-pce-duo-jp.srm.lock",
        ],
    ),
    (
        "jag-cd-butch2-eeprom.srm",
        |path| SaveWorker::start_jag(path, 128),
        128,
        &[
            "jag-cd-butch2-eeprom.srm",
            "jag-cd-butch2-eeprom.srm.generation",
            "jag-cd-butch2-eeprom.srm.lock",
        ],
    ),
    (
        "RAM Cart 4 MB-1.ram",
        |path| SaveWorker::start_pcb(path, 0x8_0000),
        0x8_0000,
        &["RAM Cart 4 MB-1.ram", "RAM Cart 4 MB-1.ram.lock"],
    ),
];

#[test]
fn a_save_file_is_the_memory_byte_for_byte() {
    for (name, open, length, files) in ROWS {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join(name);
        let old: Vec<u8> = (0..length).map(|i| i.to_le_bytes()[0] ^ 0x5a).collect();
        fs::write(&path, &old).unwrap();
        let (worker, initial) = open(path.clone()).unwrap();
        assert_eq!(initial.as_deref(), Some(old.as_slice()), "{name}");
        // Opening alone never changes the save.
        assert_eq!(fs::read(&path).unwrap(), old, "{name}");
        if worker.pcb {
            worker.close().unwrap();
        } else {
            let new = vec![0xc3; length];
            write(&worker, 1, new.clone());
            worker.close().unwrap();
            assert_eq!(fs::read(&path).unwrap(), new, "{name}");
        }
        assert_eq!(listing(scratch.path()), files, "{name}");
    }
}

/// A cartridge in the RAM slot writes pages, and a short file is filled up.
#[test]
fn a_ram_cartridge_file_grows_to_its_capacity_with_erased_bytes() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("RAM Cart 4 MB-1.ram");
    fs::write(&path, [1, 2, 3]).unwrap();
    let (worker, initial) = SaveWorker::start_pcb(path.clone(), 16).unwrap();
    assert_eq!(initial.as_deref(), Some([1, 2, 3].as_slice()));
    worker
        .write_pcb(top_session::PcbBatteryWrite {
            id: 1,
            pages: vec![top_session::SavePage {
                offset: 8,
                bytes: vec![8, 9],
            }],
        })
        .unwrap();
    let (_, result) = worker
        .replies
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    result.unwrap();
    worker.close().unwrap();
    let mut expected = [0xff; 16];
    expected[..3].copy_from_slice(&[1, 2, 3]);
    expected[8..10].copy_from_slice(&[8, 9]);
    assert_eq!(fs::read(path).unwrap(), expected);
}

#[test]
fn a_file_of_another_length_is_refused_or_taken_as_it_is() {
    for (name, open, length, _) in ROWS {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join(name);
        let short = vec![0x77; length - 1];
        fs::write(&path, &short).unwrap();
        // These two leave the length to the session, and the RAM cartridge
        // fills up.
        let lenient = ["game.sav", "a7800-x.ram", "RAM Cart 4 MB-1.ram"].contains(&name);
        match open(path.clone()) {
            Ok((worker, initial)) => {
                assert!(lenient, "{name}");
                assert_eq!(initial.as_deref(), Some(short.as_slice()), "{name}");
                worker.close().unwrap();
            }
            Err(error) => {
                assert!(!lenient, "{name}: {error}");
                assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{name}");
            }
        }
        assert_eq!(fs::read(&path).unwrap(), short, "{name}");
    }
}

/// Who may open a file that is open already, and who notices at the write.
#[test]
fn a_second_writer_meets_the_rule_of_its_kind() {
    for (name, open, length, _) in ROWS {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join(name);
        fs::write(&path, vec![0; length]).unwrap();
        let (first, _) = open(path.clone()).unwrap();
        let second = open(path.clone());
        let locked = ["a7800-x.ram", "RAM Cart 4 MB-1.ram"].contains(&name);
        assert_eq!(second.is_err(), locked, "{name}");
        if let Ok((second, _)) = second {
            write(&second, 1, vec![2; length]);
            first.write((1, vec![1; length])).unwrap();
            let (_, late) = first.replies.recv_timeout(Duration::from_secs(10)).unwrap();
            let last_wins = name == "game.sav";
            assert_eq!(late.is_ok(), last_wins, "{name}");
            let kept = if last_wins { 1 } else { 2 };
            assert_eq!(fs::read(&path).unwrap(), vec![kept; length], "{name}");
            second.close().unwrap();
        }
        first.close().unwrap();
    }
}
