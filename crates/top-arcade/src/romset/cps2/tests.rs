// SPDX-License-Identifier: MPL-2.0
use super::*;

static REGISTRY: DriverRegistry = DriverRegistry {
    games: &[],
    auxiliary: &[
        TEST_DEVICE,
        DIAGNOSTIC,
        RomSetDef {
            parent: Some("cycle"),
            ..RomSetDef::empty("cycle")
        },
    ],
};

#[test]
fn cps2_assembled_sockets_cover_every_graphics_lane_once() {
    let files = members();
    let regions = assemble(&REGISTRY, &DIAGNOSTIC, &files).unwrap();
    assert!(is_diagnostic(&regions));
    assert_eq!(
        &regions.get(MainCpu).unwrap()[..8],
        &[0, 0xff, 0xff, 0xfc, 0, 0, 1, 0]
    );
    let samples = regions.get(Samples).unwrap();
    assert!(
        samples
            .iter()
            .enumerate()
            .all(|(i, b)| *b == i.to_le_bytes()[0])
    );
    let audio = regions.get(AudioCpu).unwrap();
    assert!(audio[0x8000..0x1_0000].iter().all(|&b| b == 0xff));
    assert_eq!([audio[0x1_0000], audio[0x1_4000]], [0x11, 0x77]);
    let graphics = regions.get(Graphics).unwrap();
    let mut occupied = vec![false; graphics.len()];
    for entry in DIAGNOSTIC.entries.iter().filter(|e| e.region == Graphics) {
        let (width, stride, bytes) = match entry.op {
            LoadOp::Fill(0) => (1, 1, None),
            LoadOp::Group { width, skip } => {
                assert_eq!(width + skip, 8);
                let (_, data) = files.iter().find(|(name, _)| *name == entry.name).unwrap();
                (usize::from(width), 8, Some(data))
            }
            _ => panic!("unexpected graphics socket"),
        };
        for i in 0..entry.length {
            let at = entry.offset + (i / width) * stride + i % width;
            assert!(!occupied[at], "overlap at {at:#x}");
            occupied[at] = true;
            assert_eq!(graphics[at], bytes.map_or(0, |source| source[i]));
        }
    }
    assert!(occupied.iter().all(|&written| written));
    assert_eq!(regions.get(DEVICE).unwrap().len(), DEVICE_LEN);
}

#[test]
fn cps2_clone_replaces_z80_continuation_and_shares_one_device() {
    static CLONE: RomSetDef = RomSetDef {
        parent: Some("cps2_test"),
        device_sets: &[TEST_DEVICE.set_name],
        entries: &[
            RomEntry {
                name: "clone",
                region: AudioCpu,
                length: 0x8000,
                sha1: [
                    0x6b, 0x6d, 0x1e, 0x3c, 0xa8, 0x16, 0x85, 0xeb, 0xa7, 0x85, 0x44, 0x6b, 0x4f,
                    0x9b, 0x33, 0x41, 0x1d, 0x93, 0xa5, 0x17,
                ],
                crc32: 0x6f01_c261,
                ..EMPTY
            },
            RomEntry {
                offset: 0x2_0000,
                ..BANKS
            },
        ],
        ..RomSetDef::empty("clone")
    };
    let layout = REGISTRY.resolve(&CLONE).unwrap();
    assert_eq!(layout.sets.len(), 3);
    assert_eq!(
        layout
            .loads()
            .iter()
            .filter(|l| l.entry.region == DEVICE)
            .count(),
        1
    );
    let mut files = members();
    let z80 = files.iter_mut().find(|f| f.0 == "z80").unwrap();
    z80.0 = "clone";
    z80.1[0x8000] = 0x44;
    let mut loaded = assemble(&REGISTRY, &CLONE, &files).unwrap();
    let audio = loaded.get(AudioCpu).unwrap();
    assert_eq!(
        [audio[0x1_0000], audio[0x2_0000], audio[0x2_4000]],
        [0xff, 0x44, 0x77]
    );
    assert!(!is_diagnostic(&loaded));
    loaded.digest = DIGEST;
    assert!(!is_diagnostic(&loaded));
}

#[test]
fn cps2_rejects_missing_truncated_or_changed_device_padding() {
    let mut files = members();
    let (_, mut dsp) = files.remove(files.iter().position(|f| f.0 == "dsp").unwrap());
    assert_eq!(
        assemble(&REGISTRY, &DIAGNOSTIC, &files).unwrap_err(),
        RomError::Missing("dsp")
    );
    dsp[DEVICE_LEN - 1] ^= 1;
    files.push(("dsp", dsp));
    assert_eq!(
        assemble(&REGISTRY, &DIAGNOSTIC, &files).unwrap_err(),
        RomError::WrongHash("dsp")
    );
    files.last_mut().unwrap().1.truncate(0x2000);
    assert_eq!(
        assemble(&REGISTRY, &DIAGNOSTIC, &files).unwrap_err(),
        RomError::WrongLength("dsp")
    );
}

#[test]
fn cps2_opaque_member_audit_bounds_and_cycles() {
    static OPAQUE: RomSetDef = RomSetDef {
        regions: &[RomRegion {
            id: RegionId::Key,
            length: 0x20,
            erased: 0,
        }],
        entries: &[RomEntry {
            name: "opaque",
            region: RegionId::Key,
            length: 20,
            sha1: [
                0x4d, 0x4b, 0xb3, 0x29, 0xe6, 0xa6, 0x46, 0xde, 0x8c, 0x8a, 0x6a, 0x6e, 0xca, 0x77,
                0xf7, 0xff, 0x48, 0x90, 0xe4, 0x5a,
            ],
            crc32: 0x7888_7412,
            ..EMPTY
        }],
        ..RomSetDef::empty("opaque")
    };
    static SHORT: RomSetDef = RomSetDef {
        regions: &[RomRegion {
            id: RegionId::Key,
            length: 19,
            erased: 0,
        }],
        ..OPAQUE
    };
    let audit = |bytes| assemble(&REGISTRY, &OPAQUE, &[("opaque", bytes)]);
    assert_eq!(
        audit(vec![0x59; 19]).unwrap_err(),
        RomError::WrongLength("opaque")
    );
    assert_eq!(
        audit(vec![0; 20]).unwrap_err(),
        RomError::WrongHash("opaque")
    );
    let loaded = audit(vec![0x59; 20]).unwrap();
    assert_eq!(&loaded.get(RegionId::Key).unwrap()[20..], &[0; 12]);
    assert!(!is_diagnostic(&loaded));
    assert_eq!(
        assemble(&REGISTRY, &SHORT, &[("opaque", vec![0x59; 20])]).unwrap_err(),
        RomError::Bounds(RegionId::Key)
    );
    assert_eq!(
        REGISTRY
            .resolve(REGISTRY.set("cycle").unwrap())
            .unwrap_err(),
        RomError::Cycle("cycle")
    );
}
