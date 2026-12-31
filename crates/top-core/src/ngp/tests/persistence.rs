// SPDX-License-Identifier: MPL-2.0
//! PERSIST1. The durable images the host writer takes from the machine and
//! the boot from a durable flash save. The store, the writer and the formats
//! have their own tests in `top-ngp` and `top-cart`. Everything here is
//! project-authored bytes.
use super::*;
use top_cart::ngp::{FlashSave, SaveIdentity};

fn image() -> Vec<u8> {
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU SAVES");
    cart
}

fn cartridge(image: Vec<u8>) -> Cartridge {
    Cartridge {
        image: image.into(),
        evidence: Evidence::Auto,
        timing: Timing::IMMEDIATE,
    }
}

fn boot(
    model: Model,
    cart: Option<Vec<u8>>,
    flash: Option<&FlashSave>,
) -> Result<System<Ngp>, BootError> {
    System::ngp_boot_saved(
        model,
        vec![0xff; BIOS_LEN].into(),
        cart.map(cartridge),
        &Start::FIXED,
        flash,
        NonZeroU64::MIN,
    )
}

/// A machine that "programmed" two blocks, as completed flash effects leave
/// the array: a byte in block 2 and the boot block at the top.
fn programmed(model: Model) -> System<Ngp> {
    let mut s = boot(model, Some(image()), None).unwrap();
    s.access(&KEY).with_auxiliary(|m| {
        let flash = m.memory.flash[0].as_mut().unwrap();
        assert!(flash.write(0x2_0010, &[0x12, 0x34]));
        assert!(flash.write(0x7_c000, &[0x00]));
    });
    s
}

fn identity_of(cart: Vec<u8>) -> (top_cart::ngp::Profile, SaveIdentity) {
    cartridge(cart).save_identity().unwrap()
}

#[test]
fn a_pristine_cartridge_has_an_empty_save_and_a_stable_identity() {
    let s = boot(Model::Ngpc, Some(image()), None).unwrap();
    let save = s.ngp_flash_save().unwrap();
    assert!(save.records.is_empty());
    let (_, identity) = identity_of(image());
    assert_eq!(save.identity, identity);
    // Booting with an empty save is a different recording from none at all.
    let empty = boot(Model::Ngpc, Some(image()), Some(&save)).unwrap();
    assert_ne!(empty.ngp_flash_record(), s.ngp_flash_record());
    assert_eq!(empty.ngp_state_identity(), s.ngp_state_identity());
    assert_eq!(empty.ngp_boot_record(), s.ngp_boot_record());
    // No cartridge, no save.
    assert!(
        boot(Model::Ngp, None, None)
            .unwrap()
            .ngp_flash_save()
            .is_none()
    );
}

#[test]
fn a_save_boots_back_to_the_same_array_and_names_itself_in_the_flash_record() {
    let s = programmed(Model::Ngpc);
    let save = s.ngp_flash_save().unwrap();
    let blocks: Vec<(u8, u16)> = save.records.iter().map(|r| (r.chip, r.block)).collect();
    assert_eq!(blocks, vec![(0, 2), (0, 10)]);
    let (profile, identity) = identity_of(image());
    let decoded = FlashSave::from_body(&save.to_body(), &identity, &profile).unwrap();
    assert_eq!(decoded, save);
    let again = boot(Model::Ngpc, Some(image()), Some(&decoded)).unwrap();
    assert_eq!(again.ngp_flash_save().unwrap(), save);
    // The select decode belongs to the BIOS, so read the array itself.
    let array = again.machine().memory.flash[0].as_ref().unwrap().bytes();
    for (offset, want) in [
        (0x2_0010, 0x12),
        (0x2_0011, 0x34),
        (0x7_c000, 0),
        (0x7_c001, 0xff),
    ] {
        assert_eq!(array[offset], want, "offset {offset:#x}");
    }
    // The save is an input of the launch, so the state identity ignores it.
    let pristine = boot(Model::Ngpc, Some(image()), None).unwrap();
    let pristine_again = boot(Model::Ngpc, Some(image()), None).unwrap();
    let twice = boot(Model::Ngpc, Some(image()), Some(&decoded)).unwrap();
    assert_eq!(again.ngp_state_identity().0, twice.ngp_state_identity().0);
    assert_eq!(again.ngp_state_identity(), pristine.ngp_state_identity());
    // Its hash is recorded instead.
    assert_eq!(pristine.ngp_boot_record(), again.ngp_boot_record());
    assert_eq!(pristine.ngp_flash_record(), [0; 32]);
    assert_ne!(again.ngp_flash_record(), [0; 32]);
    assert_eq!(again.ngp_flash_record(), twice.ngp_flash_record());
    // A state brings its own array to a launch that started from another save.
    for (from, mut to) in [(&pristine, twice), (&again, pristine_again)] {
        to.load_ngp_positional(&snapshot(from), &mut to.state_scratch())
            .unwrap();
        assert_eq!(snapshot(&to), snapshot(from));
        assert_eq!(to.ngp_flash_save(), from.ngp_flash_save());
    }
}

#[test]
fn a_save_patch_holds_no_byte_of_the_game_and_gives_the_save_back() {
    let save = programmed(Model::Ngpc).ngp_flash_save().unwrap();
    let patch = cartridge(image()).save_patch(&save).unwrap();
    assert_ne!(patch, save.to_body());
    // Three bytes differ from the image, which is $FF there: the rest is zero.
    let (profile, identity) = identity_of(image());
    let bare = FlashSave::from_body(&patch, &identity, &profile).unwrap();
    let left: Vec<u8> = bare
        .records
        .iter()
        .flat_map(|record| record.data.iter().copied())
        .filter(|&byte| byte != 0)
        .collect();
    assert_eq!(left, [0x12 ^ 0xff, 0x34 ^ 0xff, 0xff]);
    assert_eq!(cartridge(image()).save_from_patch(&patch).unwrap(), save);

    let mut other = image();
    other[0x1000] = 7;
    let other = cartridge(other);
    assert_eq!(other.save_patch(&save).err(), Some(BootError::Flash));
    assert_eq!(other.save_from_patch(&patch).err(), Some(BootError::Flash));
    let cut = cartridge(image()).save_from_patch(&patch[..patch.len() - 1]);
    assert_eq!(cut.err(), Some(BootError::Flash));
}

#[test]
fn the_machine_names_its_firmware_and_its_cartridge() {
    let s = boot(Model::Ngpc, Some(image()), None).unwrap();
    let digest = |bytes: &[u8]| -> [u8; 32] { Sha256::digest(bytes).into() };
    assert_eq!(s.ngp_bios_sha256(), digest(&vec![0xff; BIOS_LEN]));
    let identity = s.ngp_save_identity().unwrap();
    assert_eq!(identity, identity_of(image()).1);
    assert_eq!(identity.base, digest(&image()));
    assert_eq!(identity.base_len, image().len() as u64);
    let empty = boot(Model::Ngpc, None, None).unwrap();
    assert_eq!(empty.ngp_save_identity(), None);
}

#[test]
fn a_save_of_another_cartridge_or_without_one_is_refused() {
    let save = programmed(Model::Ngpc).ngp_flash_save().unwrap();
    let mut other = image();
    other[0x1000] = 7;
    for cart in [Some(other), None] {
        assert_eq!(
            boot(Model::Ngpc, cart, Some(&save)).err(),
            Some(BootError::Flash)
        );
    }
    // Another geometry of the same bytes is another cartridge too.
    let mut explicit = cartridge(image());
    let mut chip = top_cart::ngp::Chip::toshiba(top_cart::ngp::Density::Mbit8);
    chip.writable = true;
    explicit.evidence = Evidence::Explicit([Some(chip), None]);
    let (_, geometry) = explicit.save_identity().unwrap();
    let (_, auto) = identity_of(image());
    assert_ne!(geometry.geometry, auto.geometry);
    assert_ne!(flash_key(&geometry), flash_key(&auto));
}

#[test]
fn the_key_names_the_cartridge_and_not_the_model_or_the_timing() {
    let (_, a) = identity_of(image());
    let mut timed = cartridge(image());
    timed.timing = Timing::MEASURED_16M;
    assert_eq!(flash_key(&timed.save_identity().unwrap().1), flash_key(&a));
    for model in [Model::Ngp, Model::Ngpc] {
        let s = boot(model, Some(image()), None).unwrap();
        assert_eq!(
            flash_key(&s.ngp_flash_save().unwrap().identity),
            flash_key(&a)
        );
    }
    let mut changed = image();
    changed[0x30000] = 1;
    assert_ne!(flash_key(&identity_of(changed).1), flash_key(&a));
}

#[test]
fn a_capture_holds_both_images_and_the_empty_member_without_a_cartridge() {
    let s = programmed(Model::Ngpc);
    let capture = s.ngp_capture(1_700_000_000);
    assert_eq!(capture.profile.model, 1);
    assert_eq!(capture.profile.anchor, 1_700_000_000);
    assert_eq!(capture.profile.work.len(), ConsoleProfile::WORK_LEN);
    assert_eq!(capture.profile.shared.len(), ConsoleProfile::SHARED_LEN);
    let cart = capture.cart.as_ref().unwrap();
    let save = s.ngp_flash_save().unwrap();
    assert_eq!(
        (cart.key, &cart.body),
        (flash_key(&save.identity), &save.to_body())
    );
    // The durable body is the profile the machine reports, in both directions.
    let profile = s.ngp_console_profile();
    assert_eq!(
        ConsoleProfile::from_body(&capture.profile, Model::Ngpc),
        Some(profile)
    );
    assert_eq!(
        ConsoleProfile::from_body(&capture.profile, Model::Ngp),
        None
    );
    // A bad length or clock never becomes a profile.
    let mut bad = capture.profile.clone();
    bad.work.pop();
    assert_eq!(ConsoleProfile::from_body(&bad, Model::Ngpc), None);
    let none = boot(Model::Ngp, None, None).unwrap().ngp_capture(5);
    assert!(none.cart.is_none() && none.profile.model == 0);
}

#[test]
fn the_capture_follows_the_guest_ram_and_a_sealed_profile_boots_back() {
    let mut s = boot(Model::Ngpc, Some(image()), None).unwrap();
    poke(&mut s, 0x4010, 0x77);
    poke(&mut s, 0x7010, 0x66);
    let capture = s.ngp_capture(42);
    assert_eq!(
        (capture.profile.work[0x10], capture.profile.shared[0x10]),
        (0x77, 0x66)
    );
    let bytes = capture.profile.seal(3);
    let (body, generation) = top_ngp::persist::ProfileBody::open(&bytes).unwrap();
    assert_eq!((body.anchor, generation), (42, 3));
    let start = Start {
        rtc: Inputs::host(rtc::FIXED, 0),
        profile: ConsoleProfile::from_body(&body, Model::Ngpc),
    };
    let again = System::ngp_boot(
        Model::Ngpc,
        vec![0xff; BIOS_LEN].into(),
        Some(cartridge(image())),
        &start,
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(
        (again.ngp_peek(0x4010), again.ngp_peek(0x7010)),
        (0x77, 0x66)
    );
    // The profile's own digest binds the recording to it.
    assert_ne!(
        again.ngp_boot_record()[27..],
        boot(Model::Ngpc, Some(image()), None)
            .unwrap()
            .ngp_boot_record()[27..]
    );
}
