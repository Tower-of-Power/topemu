// SPDX-License-Identifier: MPL-2.0
//! Synthetic fixtures for the module header's tier 1 contract.

use alloc::{sync::Arc, vec};

use super::{CartEdge, Cartridge, Claims, Driven, Scheme, Slot, SlotConstraint};

fn edge(address: u16) -> CartEdge {
    CartEdge {
        time: top_time::Time::md(12),
        address,
    }
}

fn bank_pattern(scheme: Scheme) -> Arc<[u8]> {
    let geometry = scheme.geometry();
    (0..geometry.bytes)
        .map(|offset| (offset / geometry.bank_bytes).to_le_bytes()[0] ^ 0x80)
        .collect()
}

fn cart(scheme: Scheme) -> Cartridge {
    Cartridge::new(scheme, bank_pattern(scheme)).unwrap()
}

fn byte(cart: &Cartridge, address: u16, expected: u8) {
    assert_eq!(
        cart.peek(address),
        Driven::byte(expected),
        "{:?} at ${address:04X}",
        cart.scheme()
    );
}

#[test]
fn standard_apertures_and_padding() {
    for (scheme, address, pad) in [
        (Scheme::Standard2, 0xb800, Some(0xb7ff)),
        (Scheme::Standard4, 0xb000, Some(0xafff)),
        (Scheme::Standard8, 0xa000, None),
        (Scheme::Low8, 0x8000, None),
    ] {
        let mut unit = cart(scheme);
        byte(&unit, address, 0x80);
        if let Some(pad) = pad {
            byte(&unit, pad, 0xff);
        }
        let lower = address < 0xa000;
        assert_eq!(unit.claims(), Claims::new(lower, !lower));
        assert_eq!(unit.read(edge(0xd500)), Driven::OPEN);
        unit.write(edge(0xd500), 0xff);
        byte(&unit, address, 0x80);
    }

    let rom = [vec![0x42; 0x2000], vec![0x24; 0x2000]].concat();
    let unit = Cartridge::new(Scheme::Standard16, rom.into()).unwrap();
    assert_eq!(unit.claims(), Claims::new(true, true));
    byte(&unit, 0x9fff, 0x42);
    byte(&unit, 0xa000, 0x24);
    assert_eq!(Scheme::Low8.geometry().slot, SlotConstraint::Primary);
}

#[test]
fn xegs_and_db_keep_the_last_upper_bank_fixed() {
    for (normal, switchable, last) in [
        (Scheme::Xegs32, Scheme::SwitchableXegs32, 3),
        (Scheme::Xegs64, Scheme::SwitchableXegs64, 7),
        (Scheme::Xegs128, Scheme::SwitchableXegs128, 15),
        (Scheme::Xegs256, Scheme::SwitchableXegs256, 31),
        (Scheme::Xegs512, Scheme::SwitchableXegs512, 63),
        (Scheme::Xegs1024, Scheme::SwitchableXegs1024, 127),
    ] {
        for scheme in [normal, switchable] {
            let mut unit = cart(scheme);
            byte(&unit, 0x8000, 0x80);
            byte(&unit, 0xa000, 0x80 | last);
            assert_eq!(unit.read(edge(0xd5ff)), Driven::OPEN);
            byte(&unit, 0x8000, 0x80);
            unit.write(edge(0xd5ff), 0x82);
            if scheme == switchable {
                assert_eq!(unit.claims(), Claims::NONE);
            } else {
                byte(&unit, 0x8000, 0x82);
            }
            unit.write(edge(0xd501), 0x43);
            byte(&unit, 0x8000, 0x80 | (0x43 & last));
            byte(&unit, 0xbfff, 0x80 | last);
        }
    }

    let mut unit = cart(Scheme::Xegs64Alternate);
    byte(&unit, 0x8000, 0x80);
    unit.write(edge(0xd500), 3);
    assert_eq!(unit.claims(), Claims::new(true, true));
    assert_eq!(unit.read(edge(0x8000)), Driven::OPEN);
    unit.write(edge(0xd5ff), 11);
    byte(&unit, 0x8000, 0x83);
    byte(&unit, 0xa000, 0x87);

    let mut unit = cart(Scheme::Db32);
    assert_eq!(unit.read(edge(0xd5fe)), Driven::OPEN);
    byte(&unit, 0x8000, 0x80);
    unit.write(edge(0xd5fe), 1);
    byte(&unit, 0x8000, 0x82);
    byte(&unit, 0xa000, 0x83);
}

#[test]
fn mega_latches() {
    for (scheme, last) in [
        (Scheme::Mega16, 0),
        (Scheme::Mega32, 1),
        (Scheme::Mega64, 3),
        (Scheme::Mega128, 7),
        (Scheme::Mega256, 15),
        (Scheme::Mega512, 31),
        (Scheme::Mega1024, 63),
        (Scheme::Mega2048, 127),
    ] {
        let mut unit = cart(scheme);
        byte(&unit, 0x8000, 0x80);
        unit.write(edge(0xd5fe), 0x7f);
        byte(&unit, 0x8000, 0x80 | last);
        byte(&unit, 0xbfff, 0x80 | last);
        assert_eq!(unit.read(edge(0xd500)), Driven::OPEN);
        byte(&unit, 0x8000, 0x80 | last);
        unit.write(edge(0xd500), 0x80);
        assert_eq!(unit.claims(), Claims::NONE);
    }
}

#[test]
fn williams_reads_switch_express_and_diamond_reads_do_not() {
    // Williams and the Express/Diamond write-only decode follow Altirra (quirk 1).
    for (scheme, selected) in [
        (Scheme::Williams16, 1),
        (Scheme::Williams32, 3),
        (Scheme::Williams64, 7),
    ] {
        let mut unit = cart(scheme);
        byte(&unit, 0xd5f7, 0xff);
        byte(&unit, 0xa000, 0x80);
        assert_eq!(unit.read(edge(0xd5f7)), Driven::byte(0xff));
        byte(&unit, 0xa000, 0x80 | selected);
        unit.write(edge(0xd5f8), 0);
        assert_eq!(unit.claims(), Claims::NONE);
    }
    for (scheme, base) in [(Scheme::Express, 0xd570), (Scheme::Diamond, 0xd5d0)] {
        let mut unit = cart(scheme);
        unit.write(edge(base - 1), 0);
        assert_eq!(unit.read(edge(base + 2)), Driven::OPEN);
        byte(&unit, 0xa000, 0x80);
        unit.write(edge(base + 2), 0);
        byte(&unit, 0xa000, 0x85);
        unit.write(edge(base + 8), 0);
        assert_eq!(unit.claims(), Claims::NONE);
    }
}

#[test]
fn phoenix_and_blizzard_real_reads_disable() {
    for (scheme, lower) in [
        (Scheme::Phoenix, false),
        (Scheme::Blizzard4, false),
        (Scheme::Blizzard16, true),
    ] {
        let mut unit = cart(scheme);
        assert_eq!(unit.peek(0xd5ff), Driven::OPEN);
        assert_eq!(unit.claims(), Claims::new(lower, true));
        byte(&unit, 0xa000, 0x80);
        byte(&unit, 0xb000, 0x80);
        assert_eq!(unit.read(edge(0xd5ff)), Driven::OPEN);
        assert_eq!(unit.claims(), Claims::NONE);
    }
    // Blizzard 32 read-to-disable follows Altirra (U-3352).
    let mut unit = cart(Scheme::Blizzard32);
    for bank in 0..4 {
        assert_eq!(unit.peek(0xd501), Driven::OPEN);
        byte(&unit, 0xa000, 0x80 | bank);
        unit.write(edge(0xd501), 0);
    }
    assert_eq!(unit.claims(), Claims::NONE);
    unit.write(edge(0xd501), 0);
    assert_eq!(unit.claims(), Claims::NONE);
    let mut unit = cart(Scheme::Blizzard32);
    assert_eq!(unit.read(edge(0xd501)), Driven::OPEN);
    assert_eq!(unit.claims(), Claims::NONE);
}

#[test]
fn oss_read_strobes_and_simultaneous_selects() {
    // Altirra cold state and AND rule (U-3350).
    for (scheme, cold, fixed, combined) in [
        (Scheme::Oss034M, 2, 3, 0xcc),
        (Scheme::Oss043M, 2, 3, 0xaa),
        (Scheme::OssM091, 3, 0, 0xf0),
        (Scheme::Oss8, 1, 0, 0xcc),
    ] {
        let pages = [0xffu8, 0xcc, 0xaa, 0xf0];
        let rom = pages[..scheme.geometry().banks]
            .iter()
            .flat_map(|&byte| [byte; 4096])
            .collect();
        let mut unit = Cartridge::new(scheme, rom).unwrap();
        assert_eq!(unit.peek(0xd501), Driven::OPEN);
        byte(&unit, 0xa000, pages[cold]);
        byte(&unit, 0xbfff, pages[fixed]);
        assert_eq!(unit.read(edge(0xd501)), Driven::OPEN);
        byte(&unit, 0xa000, combined);
        if matches!(scheme, Scheme::Oss034M | Scheme::Oss043M) {
            assert_eq!(unit.read(edge(0xd505)), Driven::OPEN);
            byte(&unit, 0xa000, 0x88);
            unit.write(edge(0xd502), 0);
            byte(&unit, 0xa000, 0xff);
            assert!(unit.claims().rd5);
        }
        unit.write(edge(0xd508), 0);
        assert_eq!(unit.claims(), Claims::NONE);
    }
}

#[test]
fn sparta_owns_and_routes_its_downstream_connector() {
    // SDX gate and the write-only local hotspot follow Altirra (U-3351).
    for (scheme, e7_bank) in [(Scheme::SpartaDosX64, 0), (Scheme::SpartaDosX128, 8)] {
        let mut unit = Cartridge::with_downstream(
            scheme,
            bank_pattern(scheme),
            Slot::Mounted(cart(Scheme::Db32)),
        )
        .unwrap();
        assert_eq!(unit.read(edge(0xd5e7)), Driven::OPEN);
        byte(&unit, 0xa000, 0x80);
        unit.write(edge(0xd5e7), 0);
        byte(&unit, 0xa000, 0x80 | e7_bank);
        unit.write(edge(0xd5f6), 0);
        byte(&unit, 0xa000, if e7_bank == 8 { 0x81 } else { 0x80 });
        unit.write(edge(0xd5e8), 0);
        // Even the local gate strobe reaches the downstream DB32 latch.
        byte(&unit, 0x8000, 0x80);
        byte(&unit, 0xa000, 0x83);
        unit.write(edge(0xd502), 0);
        byte(&unit, 0x8000, 0x82);
        unit.write(edge(0xd5ec), 0);
        assert_eq!(unit.claims(), Claims::NONE);
    }
    let mut unit = Cartridge::with_downstream(
        Scheme::SpartaDosX64,
        vec![0; 0x10000].into(),
        Slot::Mounted(cart(Scheme::Williams64)),
    )
    .unwrap();
    byte(&unit, 0xd503, 0xff);
    assert_eq!(unit.read(edge(0xd503)), Driven::byte(0xff));
    unit.write(edge(0xd5e8), 0);
    // The gate write disables Williams through its A3 decode. Re-select
    // bank 3 through CCTL and sample it through the now-enabled H window.
    assert_eq!(unit.claims(), Claims::NONE);
    assert_eq!(unit.read(edge(0xd503)), Driven::byte(0xff));
    byte(&unit, 0xa000, 0x83);
    byte(&unit, 0xd505, 0xff);
    byte(&unit, 0xa000, 0x83);
    assert_eq!(unit.read(edge(0xd505)), Driven::byte(0xff));
    byte(&unit, 0xa000, 0x85);
}

#[test]
fn atrax_reorders_addresses_and_data() {
    for scheme in [Scheme::AtraxSdx64, Scheme::AtraxSdx128] {
        let mut rom = vec![0; scheme.geometry().bytes];
        rom[0x0040] = 0x10; // logical A0 reaches physical A6, D0 reads D4
        rom[0x0a00] = 0x20; // logical A13/A14 reach A9/A11
        if scheme == Scheme::AtraxSdx128 {
            rom[0x1_0000] = 1;
        }
        let mut unit = Cartridge::new(scheme, rom.into()).unwrap();
        byte(&unit, 0xa001, 1);
        assert_eq!(unit.read(edge(0xd5e7)), Driven::OPEN);
        byte(&unit, 0xa001, 1);
        unit.write(edge(0xd5e7), 0);
        if scheme == Scheme::AtraxSdx128 {
            byte(&unit, 0xa000, 2);
            unit.write(edge(0xd5f4), 0);
        } else {
            unit.write(edge(0xd5e4), 0);
        }
        byte(&unit, 0xa000, 4);
        unit.write(edge(0xd5e8), 0);
        assert_eq!(unit.claims(), Claims::NONE);
    }

    let mut rom = vec![0; Scheme::AtraxRaw.geometry().bytes];
    rom[0x0020] = 0x20;
    rom[0x2000] = 0x40;
    let mut raw = Cartridge::new(Scheme::AtraxRaw, rom.into()).unwrap();
    byte(&raw, 0xa001, 1);
    raw.write(edge(0xd5ff), 1);
    byte(&raw, 0xa000, 2);
    let mut decoded = cart(Scheme::AtraxDecoded);
    decoded.write(edge(0xd5ff), 0x0f);
    byte(&decoded, 0xa000, 0x8f);
    decoded.write(edge(0xd5aa), 0x80);
    assert_eq!(decoded.claims(), Claims::NONE);
}

#[test]
fn every_scheme_round_trips_its_reachable_mapper_latches() {
    for &scheme in Scheme::ALL {
        let mut active = cart(scheme);
        let mut restored = cart(scheme);
        let check = |active: &Cartridge, restored: &mut Cartridge| {
            let latch = active.mapper_latch();
            restored.restore_mapper_latch(latch).unwrap();
            assert_eq!(restored.mapper_latch(), latch);
            assert_eq!(scheme.mapper_claims(latch), Ok(active.claims()));
            assert_eq!(restored.claims(), active.claims());
            for address in [0x8000, 0x9fff, 0xa000, 0xb000, 0xbfff, 0xd500] {
                assert_eq!(restored.peek(address), active.peek(address), "{scheme:?}");
            }
        };
        check(&active, &mut restored);
        for offset in 0..=u8::MAX {
            let access = edge(0xd500 | u16::from(offset));
            active.write(access, offset);
            check(&active, &mut restored);
            active.read(access);
            check(&active, &mut restored);
        }
        let latch = restored.mapper_latch();
        assert_eq!(
            restored.restore_mapper_latch(u8::MAX),
            if scheme == Scheme::SwitchableXegs1024 {
                Ok(())
            } else {
                Err(top_state::StateError::InvalidScalar)
            }
        );
        if scheme != Scheme::SwitchableXegs1024 {
            assert_eq!(restored.mapper_latch(), latch);
        }
    }
}

/// A window names the ROM byte the bus reads, in every bank of every scheme.
#[test]
fn a_window_names_the_driven_rom_byte() {
    for &scheme in Scheme::ALL {
        let rom: Arc<[u8]> = (0..scheme.geometry().bytes)
            .map(|offset| (offset ^ (offset >> 8) ^ (offset >> 16)).to_le_bytes()[0])
            .collect();
        let mut cart = Cartridge::new(scheme, rom).unwrap();
        let mut seen = 0;
        // The power-on state comes first: a one-shot board drops its window on
        // any $D5xx access.
        for control in core::iter::once(None).chain((0..=u8::MAX).map(Some)) {
            let access = control.map(|control| (edge(0xd500 | u16::from(control)), control));
            if let Some((access, control)) = access {
                cart.write(access, control);
            }
            for address in [0x8000, 0x8123, 0x9fff, 0xa000, 0xafff, 0xb000, 0xbfff] {
                let Some(window) = cart.window(address) else {
                    continue;
                };
                seen += 1;
                let offset = usize::try_from(window.offset).unwrap();
                byte(&cart, address, cart.rom()[offset]);
            }
            if let Some((access, _)) = access {
                cart.read(access);
            }
        }
        assert!(seen > 0, "{scheme:?}");
        assert_eq!(cart.window(0x7fff), None);
        assert_eq!(cart.window(0xc000), None);
    }
}

#[cfg(feature = "identify")]
mod resolver {
    use super::super::{
        CandidateFamily, Fact, HeaderEvidence, HeaderRejection, Provenance, ResolveError, resolve,
        resolve_with_family_candidates,
    };
    use super::*;
    use crate::{a5200, identify::Family};
    use alloc::vec::Vec;

    const EMPTY_32_KIB: &[u8] = &[0; 0x8000];

    fn headered(id: u32, payload: &[u8]) -> Vec<u8> {
        let checksum: u32 = payload.iter().map(|&byte| u32::from(byte)).sum();
        let mut image = b"CART".to_vec();
        image.extend(id.to_be_bytes());
        image.extend(checksum.to_be_bytes());
        image.extend([0; 4]);
        image.extend(payload);
        image
    }

    #[test]
    fn every_tier_one_id_resolves_with_exact_geometry() {
        for &scheme in Scheme::ALL {
            let payload = vec![0; scheme.geometry().bytes];
            let image = headered(scheme.cart_type(), &payload);
            let resolved = resolve(&image, None, &[]).unwrap();
            assert_eq!(resolved.payload, payload);
            assert_eq!(resolved.scheme, scheme);
            assert_eq!(resolved.geometry, scheme.geometry());
            assert_eq!(resolved.provenance, Provenance::Header);
        }
    }

    #[test]
    fn precedence_payload_digest_and_rejected_header_evidence() {
        let payload = vec![1; 0x2000];
        let raw = resolve(&payload, Some(1), &[]).unwrap();
        let fact = Fact {
            sha1: raw.sha1,
            payload_len: payload.len(),
            type_id: 53,
        };
        let mut image = headered(39, &payload);
        let explicit = resolve(&image, Some(1), &[fact]).unwrap();
        assert_eq!(explicit.provenance, Provenance::Override);
        assert!(explicit.conflicting_hints);
        assert_eq!(explicit.sha256, raw.sha256);
        let by_hash = resolve(&image, None, &[fact]).unwrap();
        assert_eq!(
            (by_hash.scheme, by_hash.provenance),
            (Scheme::Low8, Provenance::Hash)
        );
        let by_header = resolve(&image, None, &[]).unwrap();
        assert_eq!(
            (by_header.scheme, by_header.provenance),
            (Scheme::Phoenix, Provenance::Header)
        );
        image[11] ^= 1;
        assert_eq!(
            resolve(&image, None, &[fact]).unwrap().header,
            HeaderEvidence::Rejected {
                type_id: 39,
                reason: HeaderRejection::Checksum
            }
        );
        assert!(matches!(
            resolve(&image, None, &[]),
            Err(ResolveError::AmbiguousScheme { .. })
        ));
        assert!(matches!(
            resolve(&image, Some(2), &[]),
            Err(ResolveError::InvalidOverride { .. })
        ));
        assert_eq!(
            resolve(&[0; 2048], None, &[]).unwrap().provenance,
            Provenance::Heuristic
        );
    }

    #[test]
    fn ambiguity_and_unsupported_types_are_typed() {
        let payload = vec![0; 0x2000];
        assert!(
            matches!(resolve(&payload, None, &[]), Err(ResolveError::AmbiguousScheme { candidates, .. })
            if candidates == [1, 39, 44, 53])
        );
        assert!(
            matches!(resolve_with_family_candidates(&payload, None, &[], &[Family::Atari5200]),
            Err(ResolveError::AmbiguousFamily { candidates, .. })
            if candidates == [CandidateFamily::Atari8Bit, CandidateFamily::Other(Family::Atari5200)])
        );
        assert!(matches!(
            resolve(&payload, Some(1234), &[]),
            Err(ResolveError::UnsupportedScheme { type_id: 1234, .. })
        ));
        assert!(matches!(
            resolve(&[0; 5], None, &[]),
            Err(ResolveError::InvalidPayloadSize { .. })
        ));
        assert_eq!(
            resolve(b"CART", None, &[]),
            Err(ResolveError::TruncatedHeader)
        );
    }

    #[test]
    fn retired_types_are_reported_by_id() {
        for type_id in [
            21, 41, 42, 47, 50, 51, 52, 54, 55, 56, 59, 61, 62, 63, 65, 66, 75, 84, 85, 94, 95, 96,
            97, 98, 99, 100, 101, 102,
        ] {
            let payload = [0; 0x2000];
            assert!(matches!(
                resolve(&headered(type_id, &payload), None, &[]),
                Err(ResolveError::UnsupportedScheme { type_id: id, .. }) if id == type_id
            ));
            assert!(matches!(
                resolve(&payload, Some(type_id), &[]),
                Err(ResolveError::UnsupportedScheme { type_id: id, .. }) if id == type_id
            ));
        }
    }

    #[test]
    fn cart_envelope_leaves_5200_type_and_rejection_policy_intact() {
        let mut image = headered(4, EMPTY_32_KIB);
        let valid = a5200::resolve(&image, None).unwrap();
        assert_eq!(valid.scheme, a5200::Scheme::Linear32);
        assert_eq!(valid.provenance, a5200::Provenance::Header);
        assert!(matches!(
            resolve(&image, None, &[]),
            Err(ResolveError::UnsupportedScheme { type_id: 4, .. })
        ));
        image[15] = 1;
        let rejected = a5200::resolve(&image, None).unwrap();
        assert_eq!(
            rejected.header,
            a5200::HeaderEvidence::Rejected(a5200::HeaderRejection::ReservedNotZero)
        );
        assert_eq!(rejected.provenance, a5200::Provenance::Heuristic);
    }
}
