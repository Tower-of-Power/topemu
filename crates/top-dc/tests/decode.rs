// SPDX-License-Identifier: MPL-2.0
//! Exhaustive comparison of the Dreamcast board address decoders.
use top_dc::map::{Target, decode};

/// Compare every physical byte address, including holes and image offsets.
/// Run with `top-cargo test --release -p top-dc --test decode -- --ignored`.
#[test]
#[ignore = "checks all 2^29 physical byte addresses"]
fn every_physical_address_matches_the_original_decoder() {
    for address in 0..=PHYSICAL_MASK {
        assert_eq!(decode(address), original(address), "{address:08X}");
    }
}

// Frozen from crates/top-dc/src/map.rs at 530cb3ef9. Keep the constants and
// image folding independent of the production decoder.
const PHYSICAL_MASK: u32 = 0x1FFF_FFFF;
const MAIN_RAM_LEN: u32 = 0x0100_0000;

const fn fold_images(physical: u32) -> u32 {
    if matches!(physical, 0x0200_0000..=0x023F_FFFF) {
        return physical;
    }
    match physical >> 24 {
        // Area 0 image, area 1 image, area 4 image.
        0x02 | 0x03 | 0x06 | 0x07 | 0x12 | 0x13 => physical & !0x0200_0000,
        _ => physical,
    }
}

const fn original(address: u32) -> Target {
    let physical = fold_images(address & PHYSICAL_MASK);
    match physical {
        0x0000_0000..=0x001F_FFFF => Target::BootRom(physical),
        0x0020_0000..=0x0021_FFFF => Target::Flash(physical - 0x0020_0000),
        0x005F_6800..=0x005F_69FF => Target::SystemBus(physical - 0x005F_6800),
        0x005F_6C00..=0x005F_6CFF => Target::Maple(physical - 0x005F_6C00),
        0x005F_7000..=0x005F_70FF => Target::GdRom(physical - 0x005F_7000),
        0x005F_7400..=0x005F_74FF => Target::G1Control(physical - 0x005F_7400),
        0x005F_7800..=0x005F_78FF => Target::G2Control(physical - 0x005F_7800),
        0x005F_7C00..=0x005F_7CFF => Target::GraphicsDma(physical - 0x005F_7C00),
        0x005F_8000..=0x005F_9FFF => Target::GraphicsCore(physical - 0x005F_8000),
        0x0060_0000..=0x0060_07FF => Target::Modem(physical - 0x0060_0000),
        0x0070_0000..=0x0070_7FFF => Target::AicaRegisters(physical - 0x0070_0000),
        0x0071_0000..=0x0071_000B => Target::AicaClock(physical - 0x0071_0000),
        0x0080_0000..=0x009F_FFFF => Target::SoundRam(physical - 0x0080_0000),
        0x0100_0000..=0x01FF_FFFF | 0x1400_0000..=0x17FF_FFFF => Target::Expansion(physical),
        0x0400_0000..=0x047F_FFFF => Target::Texture64(physical - 0x0400_0000),
        0x0500_0000..=0x057F_FFFF => Target::Texture32(physical - 0x0500_0000),
        0x0C00_0000..=0x0FFF_FFFF => Target::MainRam(physical & (MAIN_RAM_LEN - 1)),
        0x1000_0000..=0x107F_FFFF => Target::TaParameters(physical - 0x1000_0000),
        0x1080_0000..=0x10FF_FFFF => Target::TaYuv(physical - 0x1080_0000),
        0x1100_0000..=0x11FF_FFFF => Target::TaTexture(physical - 0x1100_0000),
        0x1C00_0000..=0x1FFF_FFFF => Target::Internal(physical),
        _ => Target::Unmapped(physical),
    }
}
