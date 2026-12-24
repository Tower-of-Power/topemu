// SPDX-License-Identifier: MPL-2.0
//! Cache control. The expected values come from chapter 4 of the SH7750
//! hardware manual (crate reference 2).
use top_sh7750::cache::{Cache, RAM_SIZE};
use top_sh7750::peripherals::ccn::{
    CCR, CCR_CB, CCR_ICE, CCR_ICI, CCR_IIX, CCR_OCE, CCR_OCI, CCR_OIX, CCR_ORA, CCR_WT,
};

fn ram_mode(extra: u32) -> Cache {
    let mut cache = Cache::new();
    cache.write(CCR, CCR_OCE | CCR_ORA | extra);
    cache
}

#[test]
fn control_register() {
    let mut cache = Cache::new();
    assert_eq!(cache.read(CCR), Some(0));
    assert!(cache.write(CCR, 0xFFFF_FFFF));
    // Figure 4.1, without the two invalidation bits, which read zero.
    let kept = CCR_IIX | CCR_ICE | CCR_OIX | CCR_ORA | CCR_CB | CCR_WT | CCR_OCE;
    assert_eq!(kept, 0x81A7);
    assert_eq!(cache.read(CCR), Some(kept));
    cache.reset();
    assert_eq!(cache.read(CCR), Some(0));
    assert_eq!(cache.read(CCR + 4), None);
    assert!(!cache.write(CCR + 4, 0));
}

#[test]
fn ram_areas_without_index_mode() {
    // The list of §4.3.6: areas 1, 1, 2, 2, then the same again.
    let cache = ram_mode(0);
    for (address, area) in [
        (0x7C00_0000, 1),
        (0x7C00_1000, 1),
        (0x7C00_2000, 2),
        (0x7C00_3000, 2),
        (0x7C00_4000, 1),
        (0x7FFF_F000, 2),
    ] {
        let start = (area - 1) * 0x1000;
        assert_eq!(cache.ram_offset(address), Some(start), "{address:08X}");
        assert_eq!(cache.ram_offset(address + 0xFFF), Some(start + 0xFFF));
    }
    // "A continuous 8-Kbyte RAM area" from 7C001000 to 7C002FFF.
    let whole: Vec<_> = (0x7C00_1000..0x7C00_3000)
        .map(|address| cache.ram_offset(address).unwrap())
        .collect();
    assert_eq!(whole, (0..RAM_SIZE).collect::<Vec<_>>());
}

#[test]
fn ram_areas_with_index_mode() {
    let cache = ram_mode(CCR_OIX);
    for (address, area) in [
        (0x7C00_0000, 1),
        (0x7C00_1000, 1),
        (0x7C00_2000, 1),
        (0x7DFF_F000, 1),
        (0x7E00_0000, 2),
        (0x7E00_1000, 2),
        (0x7FFF_F000, 2),
    ] {
        let start = (area - 1) * 0x1000;
        assert_eq!(cache.ram_offset(address), Some(start), "{address:08X}");
    }
    // The continuous area goes from 7DFFF000 to 7E000FFF.
    assert_eq!(cache.ram_offset(0x7DFF_FFFF), Some(0xFFF));
    assert_eq!(cache.ram_offset(0x7E00_0000), Some(0x1000));
}

#[test]
fn ram_needs_both_enables_and_its_window() {
    let mut cache = Cache::new();
    for ccr in [0, CCR_OCE, CCR_ORA] {
        cache.write(CCR, ccr);
        assert_eq!(cache.ram_offset(0x7C00_0000), None);
    }
    let cache = ram_mode(0);
    for address in [0x7BFF_FFFF, 0x8000_0000, 0xFC00_0000, 0x1C00_0000] {
        assert_eq!(cache.ram_offset(address), None);
    }
}

#[test]
fn ram_accesses_and_survival() {
    let mut cache = ram_mode(0);
    cache.ram_write32(0x10, 0x1122_3344);
    assert_eq!(cache.ram_read8(0x10), 0x44);
    assert_eq!(cache.ram_read16(0x12), 0x1122);
    cache.ram_write16(0x10, 0xAABB);
    cache.ram_write8(0x13, 0xCC);
    assert_eq!(cache.ram_read32(0x10), 0xCC22_AABB);
    // Invalidation clears V and U, not the data.
    cache.write(CCR, CCR_OCI | CCR_ICI | CCR_OCE | CCR_ORA);
    cache.reset();
    assert_eq!(cache.ram_read32(0x10), 0xCC22_AABB);
}

#[test]
fn memory_mapped_arrays() {
    let mut cache = ram_mode(0);
    // Line 128 is the start of the first half, line 384 that of the second,
    // whatever the mode bits are.
    cache.ram_write32(0x0000, 0x0128_0128);
    cache.ram_write32(0x1FFC, 0x0511_0511);
    cache.write(CCR, 0);
    assert_eq!(cache.read(0xF500_0000 | 128 << 5), Some(0x0128_0128));
    assert_eq!(
        cache.read(0xF5AB_C000 | 511 << 5 | 7 << 2),
        Some(0x0511_0511)
    );
    assert!(cache.write(0xF500_0000 | 384 << 5, 0x0384_0384));
    assert_eq!(cache.ram_read32(0x1000), 0x0384_0384);
    // Other lines hold nothing, and all tags are invalid.
    for address in [
        0xF500_0000,
        0xF500_0000 | 256 << 5,
        0xF400_0000 | 128 << 5,
        0xF000_0000,
        0xF100_0000,
    ] {
        assert!(cache.write(address, 0xFFFF_FFFF));
        assert_eq!(cache.read(address), Some(0), "{address:08X}");
    }
    assert_eq!(cache.ram_read32(0x0000), 0x0128_0128);
    // The TLB arrays lie between and beyond.
    for address in [0xF200_0000, 0xF300_0000, 0xF600_0000, 0xF700_0000] {
        assert_eq!(cache.read(address), None);
        assert!(!cache.write(address, 0));
    }
}
