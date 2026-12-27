// SPDX-License-Identifier: MPL-2.0
//! Guest-visible cartridge handoff through the host launch paths.

use super::*;
use top_core::{a8::OPEN_OS, cartridge::a8::Scheme};
use top_host_api::{CoreSession as _, EnhancementClass, StateContext, StateError};
use top_session::{
    IntegrityClaim,
    a8::{A8Refusal, A8RefusalReason},
};

fn peek(session: &A8Session, address: u16) -> u8 {
    session
        .machine()
        .machine()
        .peek(session.cut().edge, address)
        .value
}

// In both schemes the final 8 KiB occupies the upper window on cold boot.
// The run routine can only leave $A6 behind if init ran first and returned.
fn payload(scheme: Scheme) -> Vec<u8> {
    let mut image = vec![0xea; scheme.geometry().bytes];
    let last = image.len() - 0x2000;
    let upper = &mut image[last..];
    upper[..7].copy_from_slice(&[
        0xa5, 0x80, // LDA $80
        0x85, 0x81, // STA $81
        0x4c, 0x04, 0xa0, // JMP $A004
    ]);
    upper[0x10..0x15].copy_from_slice(&[0xa9, 0xa6, 0x85, 0x80, 0x60]); // init
    upper[0x1ffa..].copy_from_slice(&[0x00, 0xa0, 0, 4, 0x10, 0xa0]);
    image
}

fn cartridge(image: &[u8]) -> Cartridge<'_> {
    Cartridge {
        image,
        type_id: Some(Scheme::Standard8.cart_type()),
        catalog: &[],
    }
}

#[test]
fn xegs_cartridge_runs_on_supplied_and_bundled_firmware() {
    // Independent test OS for the explicit user slot. Keep stock hash
    // verification intact and exercise this path even on media-free CI.
    let mut os = vec![0xea; 0x4000];
    os[..10].copy_from_slice(&[
        0x78, // SEI
        0x20, 0x07, 0xc0, // JSR $C007
        0x6c, 0xfa, 0xbf, // JMP ($BFFA)
        0x6c, 0xfe, 0xbf, // JMP ($BFFE)
    ]);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xc000_u16.to_le_bytes());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("test.bin"), os).unwrap();
    for (scheme, video) in [(Scheme::Standard8, "ntsc"), (Scheme::Xegs32, "pal")] {
        std::fs::write(dir.path().join("cart.car"), payload(scheme)).unwrap();
        let options = Options {
            cartridge: Some("cart.car".into()),
            cart_type: Some(scheme.cart_type()),
            video: Some(video.into()),
            ..Options::default()
        };
        let mut open = options.start(dir.path()).unwrap();
        if scheme == Scheme::Standard8
            && let Some(path) = std::env::var_os("TOP_A8_FIRMWARE_DIR")
        {
            run_stock_cartridge(&options, dir.path(), path.into());
        }
        let mut supplied = Options {
            testboot: Some("test.bin".into()),
            ..options
        }
        .start(dir.path())
        .unwrap();
        assert_eq!(
            supplied.boot_identity().firmware_origin,
            A8FirmwareOrigin::Test
        );
        assert_eq!(open.boot_identity().firmware_origin, A8FirmwareOrigin::Open);
        assert_eq!(
            open.boot_identity().firmware[0],
            Some(Sha256::digest(OPEN_OS.as_slice()).into())
        );
        for session in [&mut open, &mut supplied] {
            run_fields(session, 2, None, |_| {}).unwrap();
            assert_eq!(peek(session, 0x81), 0xa6);
        }
        assert_eq!(peek(&open, 0x14), 1, "one vertical blank between cuts");
        assert_eq!(peek(&open, 0x278), 0x0f, "neutral stick");
        assert_eq!(peek(&open, 0x284), 1, "released trigger");
        let state = open.save_bytes(StateContext::File).unwrap();
        assert_eq!(
            supplied.load_bytes(StateContext::File, &state),
            Err(StateError::Incompatible)
        );
        open.load_bytes(StateContext::File, &state).unwrap();
    }
}

// Exercise the identical fixture on the user's actual stock ROM when present.
// Require verified stock provenance so a missing dump cannot pass by fallback.
fn run_stock_cartridge(options: &Options, base: &std::path::Path, folder: std::path::PathBuf) {
    let mut stock = Options {
        bios_dir: Some(folder),
        ..options.clone()
    }
    .start(base)
    .unwrap();
    assert!(matches!(
        stock.boot_identity().firmware_origin,
        A8FirmwareOrigin::Stock { .. }
    ));
    for _ in 0..12 {
        run_fields(&mut stock, 60, None, |_| {}).unwrap();
        if peek(&stock, 0x81) == 0xa6 {
            return;
        }
    }
    panic!("stock firmware did not reach the cartridge run routine");
}

#[test]
fn cartridge_installs_a_deferred_handler_on_the_bundled_os() {
    let mut image = payload(Scheme::Standard8);
    image[0x10..0x1a].copy_from_slice(&[
        0xa9, 7, 0xa2, 0xa0, 0xa0, 0x20, // Deferred handler at $A020.
        0x20, 0x5c, 0xe4, 0x60, // JSR SETVBV, RTS
    ]);
    image[0x20..0x25].copy_from_slice(&[0xe6, 0x82, 0x4c, 0x62, 0xe4]); // INC $82, JMP XITVBV
    let mut session = boot_with_firmware(
        A8Boot::default(),
        Images::default(),
        Some(cartridge(&image)),
        NonZeroU64::MIN,
    )
    .unwrap();
    run_fields(&mut session, 3, None, |_| {}).unwrap();
    assert_eq!(peek(&session, 0x14), 2);
    assert_eq!(peek(&session, 0x82), 2);
}

#[test]
fn open_os_checks_the_cartridge_signature_and_run_flag() {
    for (signature, flags, initialized) in [(1, 4, 0), (0, 0, 0xa6)] {
        let mut image = payload(Scheme::Standard8);
        image[0x1ffc] = signature;
        image[0x1ffd] = flags;
        let mut session = boot_with_firmware(
            A8Boot::default(),
            Images::default(),
            Some(cartridge(&image)),
            NonZeroU64::MIN,
        )
        .unwrap();
        run_fields(&mut session, 1, None, |_| {}).unwrap();
        assert_eq!(peek(&session, 0x80), initialized);
        assert_eq!(peek(&session, 0x81), 0);
    }
}

#[test]
fn open_os_refuses_hardcore_ranked_and_verify_before_other_claim_checks() {
    let image = payload(Scheme::Standard8);
    let cart = cartridge(&image);
    let session = boot_session(
        A8Boot::default(),
        &Folder::default(),
        FirmwareHashes::default(),
        Some(cart),
        NonZeroU64::MIN,
    )
    .unwrap();
    // A low-level caller supplying the same bytes with a stock label must
    // not be able to bypass the firmware check.
    let mislabeled = A8Session::boot(
        A8Boot::default(),
        RomImages {
            os: Some(OPEN_OS.as_slice().into()),
            ..RomImages::default()
        },
        A8FirmwareOrigin::Stock {
            sources: session.boot_identity().firmware,
        },
        Some(&resolve_cartridge(cart).unwrap()),
        NonZeroU64::MIN,
    )
    .unwrap();
    for machine in [&session, &mislabeled] {
        assert_eq!(
            machine.boot_identity().firmware_origin,
            A8FirmwareOrigin::Open
        );
        assert_eq!(
            machine.integrity().enhancements,
            [EnhancementClass::MachineAltering]
        );
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert_eq!(
                machine.enter_integrity_claim(claim),
                Err(A8Refusal {
                    claim: Some(claim),
                    reason: A8RefusalReason::Firmware,
                })
            );
        }
        assert_eq!(machine.active_integrity_claim(), None);
    }
}

#[test]
fn cartridge_fallback_preserves_pinned_and_invalid_firmware_errors() {
    let image = payload(Scheme::Standard8);
    let cart = Some(cartridge(&image));
    let instance = NonZeroU64::MIN;
    let boot = A8Boot::default();
    let hashes = FirmwareHashes {
        os: Some("decde89fbae90adb591ad2fc553d35f49030c129"),
        ..FirmwareHashes::default()
    };
    assert!(matches!(
        boot_session(boot, &Folder::default(), hashes, cart, instance),
        Err(LaunchError::FirmwareHashMissing { role: Role::Os, .. })
    ));
    let invalid_combined = vec![0; 0x8000];
    for os in [OPEN_OS.as_slice(), invalid_combined.as_slice()] {
        let images = Images {
            os: Some(os),
            ..Images::default()
        };
        assert!(matches!(
            boot_with_firmware(boot, images, cart, instance),
            Err(LaunchError::Firmware(FirmwareError::UnrecognizedFirmware {
                role: Role::Os,
                ..
            }))
        ));
    }
    let images = Images {
        basic: Some(&[0; 1]),
        ..Images::default()
    };
    assert!(matches!(
        boot_with_firmware(boot, images, cart, instance),
        Err(LaunchError::Firmware(FirmwareError::WrongFirmwareSize {
            role: Role::Basic,
            ..
        }))
    ));
}
