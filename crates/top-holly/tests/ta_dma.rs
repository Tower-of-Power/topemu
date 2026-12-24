// SPDX-License-Identifier: MPL-2.0
//! Channel 2 and sort DMA. The set-up values, end states and link tables are
//! those of the system architecture manual, §2.6.4, §2.6.5 and §8.4.1.1.

use top_holly::sb::{
    Interrupts, SB_C2DLEN, SB_C2DST, SB_C2DSTAT, SB_ISTERR, SB_ISTNRM, SB_LMMODE0, SB_LMMODE1,
    SB_SDBAAW, SB_SDDIV, SB_SDLAS, SB_SDST, SB_SDSTAW, SB_SDWLT, error, normal,
};
use top_holly::ta_dma::{SortStep, TaDma, Target};
use top_holly::vram::Path;

const POLYGON: u32 = 0x8000_0000;
const SPRITE: u32 = 0xA000_0000;
const VERTEX: u32 = 0xE000_0000;
const USER_CLIP: u32 = 0x2000_0000;
const TABLE: u32 = 0x0C60_0000;
const BASE: u32 = 0x0C60_4000;

fn set(dma: &mut TaDma, registers: &[(u32, u32)]) {
    for &(offset, value) in registers {
        assert!(dma.write(offset, value));
    }
}

/// Runs channel 2 to its end; returns the first and last destination and the
/// number of units.
fn run_channel_2(dma: &mut TaDma, irq: &mut Interrupts) -> (u32, u32, u32) {
    let first = dma.channel_2().expect("the channel runs");
    let (mut last, mut units) = (first, 0);
    while let Some(to) = dma.channel_2() {
        assert_eq!(irq.read(SB_ISTNRM), Some(0));
        last = to;
        units += 1;
        dma.channel_2_unit(irq);
    }
    (first, last, units)
}

#[test]
fn direct_texture_example() {
    let (mut dma, mut irq) = (TaDma::default(), Interrupts::default());
    set(
        &mut dma,
        &[
            (SB_LMMODE0, 0),
            (SB_C2DSTAT, 0x1140_0000),
            (SB_C2DLEN, 0x4000),
            (SB_C2DST, 1),
        ],
    );
    assert_eq!(dma.read(SB_C2DST), Some(1));
    // The manual sets 200 hexadecimal in the processor's transfer count.
    assert_eq!(
        run_channel_2(&mut dma, &mut irq),
        (0x1140_0000, 0x1140_3FE0, 0x200)
    );
    assert_eq!(dma.read(SB_C2DSTAT), Some(0x1140_4000));
    assert_eq!(dma.read(SB_C2DLEN), Some(0));
    assert_eq!(dma.read(SB_C2DST), Some(0));
    assert_eq!(irq.read(SB_ISTNRM), Some(1 << 19));
}

#[test]
fn display_list_and_video_examples_keep_the_destination() {
    for (to, bytes, units, target) in [
        (0x1000_0000, 0x8000, 0x400, Target::Polygon),
        (0x1080_0000, 0x6000, 0x300, Target::YuvConverter),
    ] {
        let (mut dma, mut irq) = (TaDma::default(), Interrupts::default());
        set(
            &mut dma,
            &[(SB_C2DSTAT, to), (SB_C2DLEN, bytes), (SB_C2DST, 1)],
        );
        assert_eq!(run_channel_2(&mut dma, &mut irq), (to, to, units));
        assert_eq!(dma.read(SB_C2DSTAT), Some(to));
        assert_eq!(Target::of(to), target);
        assert_eq!(irq.read(SB_ISTNRM), Some(1 << normal::CH2_DMA_DONE));
    }
}

#[test]
fn destination_areas_and_their_images() {
    for (first, last, target) in [
        (0x1000_0000, 0x107F_FFE0, Target::Polygon),
        (0x1080_0000, 0x10FF_FFE0, Target::YuvConverter),
        (0x1100_0000, 0x11FF_FFE0, Target::Texture),
        (0x1200_0000, 0x127F_FFE0, Target::Polygon),
        (0x1280_0000, 0x12FF_FFE0, Target::YuvConverter),
        (0x1300_0000, 0x13FF_FFE0, Target::Texture),
    ] {
        assert_eq!(Target::of(first), target);
        assert_eq!(Target::of(last), target);
    }
    // An address of zero selects 10000000.
    let mut dma = TaDma::default();
    set(&mut dma, &[(SB_C2DSTAT, 0), (SB_C2DLEN, 32), (SB_C2DST, 1)]);
    assert_eq!(dma.channel_2(), Some(0x1000_0000));
}

#[test]
fn bus_select_belongs_to_the_area() {
    let mut dma = TaDma::default();
    assert_eq!(dma.texture_path(0x1100_0000), Path::Wide);
    set(&mut dma, &[(SB_LMMODE0, 1)]);
    assert_eq!(dma.texture_path(0x11FF_FFE0), Path::Narrow);
    assert_eq!(dma.texture_path(0x1300_0000), Path::Wide);
    set(&mut dma, &[(SB_LMMODE0, 0), (SB_LMMODE1, 1)]);
    assert_eq!(dma.texture_path(0x1100_0000), Path::Wide);
    assert_eq!(dma.texture_path(0x13FF_FFE0), Path::Narrow);
}

#[test]
fn length_zero_is_16_mib() {
    let (mut dma, mut irq) = (TaDma::default(), Interrupts::default());
    set(
        &mut dma,
        &[(SB_C2DSTAT, 0x1000_0000), (SB_C2DLEN, 0), (SB_C2DST, 1)],
    );
    assert_eq!(run_channel_2(&mut dma, &mut irq).2, 16 * 1024 * 1024 / 32);
}

#[test]
fn channel_2_stops_without_an_interrupt_and_goes_on() {
    let (mut dma, mut irq) = (TaDma::default(), Interrupts::default());
    set(
        &mut dma,
        &[(SB_C2DSTAT, 0x1100_0000), (SB_C2DLEN, 0x80), (SB_C2DST, 1)],
    );
    dma.channel_2_unit(&mut irq);
    set(&mut dma, &[(SB_C2DST, 0)]);
    assert_eq!(dma.channel_2(), None);
    dma.channel_2_unit(&mut irq);
    assert_eq!(dma.read(SB_C2DLEN), Some(0x60));
    assert_eq!(irq.read(SB_ISTNRM), Some(0));
    set(&mut dma, &[(SB_C2DST, 1)]);
    assert_eq!(
        run_channel_2(&mut dma, &mut irq),
        (0x1100_0020, 0x1100_0060, 3)
    );
}

/// Sort DMA set up as in the manual's example, with other link formats.
fn sort_dma(wide: u32, shifted: u32) -> TaDma {
    let mut dma = TaDma::default();
    set(
        &mut dma,
        &[
            (SB_SDSTAW, TABLE),
            (SB_SDBAAW, BASE),
            (SB_SDWLT, wide),
            (SB_SDLAS, shifted),
            (SB_SDST, 1),
        ],
    );
    dma
}

/// `SB_SDWLT`, `SB_SDLAS`, then links with the addresses they stand for.
type LinkCase = (u32, u32, &'static [(u32, u32)]);

#[test]
fn start_link_values() {
    let cases: [LinkCase; 4] = [
        (
            0,
            0,
            &[(0, 0), (0x80, 0x80), (0xA0, 0xA0), (0xFFE0, 0xFFE0)],
        ),
        (0, 1, &[(0, 0), (4, 0x80), (5, 0xA0), (0xFFFF, 0x001F_FFE0)]),
        (
            1,
            0,
            &[
                (0, 0),
                (0x80, 0x80),
                (0xC0, 0xC0),
                (0x001F_FFE0, 0x001F_FFE0),
            ],
        ),
        (
            1,
            1,
            &[(0, 0), (4, 0x80), (6, 0xC0), (0x000F_FFFF, 0x01FF_FFE0)],
        ),
    ];
    for (wide, shifted, links) in cases {
        for &(link, offset) in links {
            let (mut dma, mut irq) = (sort_dma(wide, shifted), Interrupts::default());
            assert_eq!(
                dma.sort(),
                Some(SortStep::Link {
                    address: TABLE,
                    wide: wide == 1
                })
            );
            dma.sort_link(link, &mut irq);
            let address = BASE + offset;
            assert_eq!(dma.sort(), Some(SortStep::Unit { address }));
        }
        // End of list, then the next start link; then the end.
        let (mut dma, mut irq) = (sort_dma(wide, shifted), Interrupts::default());
        dma.sort_link(1, &mut irq);
        assert_eq!(
            dma.sort(),
            Some(SortStep::Link {
                address: TABLE + if wide == 1 { 4 } else { 2 },
                wide: wide == 1
            })
        );
        assert_eq!(irq.read(SB_ISTNRM), Some(0));
        dma.sort_link(2, &mut irq);
        assert_eq!(dma.sort(), None);
        assert_eq!(irq.read(SB_ISTNRM), Some(1 << 20));
    }
}

fn unit(control: u32, size: u32, next: u32) -> [u32; 8] {
    [control, 0, 0, 0, 0, 0, size, next]
}

/// Sends a block whose first unit is a global parameter; returns the address
/// of its first and last unit and their number.
fn run_block(dma: &mut TaDma, irq: &mut Interrupts, first: [u32; 8]) -> (u32, u32, u32) {
    let Some(SortStep::Unit { address: start }) = dma.sort() else {
        panic!("no block");
    };
    dma.sort_unit(&first, irq);
    let (mut last, mut units) = (start, 1);
    while let Some(SortStep::Unit { address }) = dma.sort() {
        if address != last + 32 {
            break;
        }
        last = address;
        units += 1;
        // A vertex whose words 6 and 7 look like a size and an end code.
        dma.sort_unit(&unit(VERTEX, 1, 2), irq);
    }
    (start, last, units)
}

#[test]
fn sort_dma_follows_two_lists() {
    let (mut dma, mut irq) = (sort_dma(1, 0), Interrupts::default());
    dma.sort_link(0x1000, &mut irq);
    assert_eq!(
        run_block(&mut dma, &mut irq, unit(POLYGON, 4, 0x80)),
        (BASE + 0x1000, BASE + 0x1060, 4)
    );
    assert_eq!(
        run_block(&mut dma, &mut irq, unit(SPRITE, 5, 1)),
        (BASE + 0x80, BASE + 0x100, 5)
    );
    dma.sort_link(0x2000, &mut irq);
    assert_eq!(dma.read(SB_SDST), Some(1));
    assert_eq!(irq.read(SB_ISTNRM), Some(0));
    assert_eq!(
        run_block(&mut dma, &mut irq, unit(POLYGON, 0xFF, 2)),
        (BASE + 0x2000, BASE + 0x2000 + 8160 - 32, 0xFF)
    );
    assert_eq!(dma.sort(), None);
    assert_eq!(dma.read(SB_SDST), Some(0));
    assert_eq!(dma.read(SB_SDDIV), Some(2));
    assert_eq!(irq.read(SB_ISTNRM), Some(1 << normal::SORT_DMA_DONE));
    assert_eq!(irq.read(SB_ISTERR), Some(0));
}

#[test]
fn size_zero_is_8192_bytes_and_counts_control_parameters() {
    let (mut dma, mut irq) = (sort_dma(0, 1), Interrupts::default());
    dma.sort_link(0, &mut irq);
    // Words 6 and 7 of a user tile clip are coordinates, not a size and a link.
    dma.sort_unit(&unit(USER_CLIP, 4, 2), &mut irq);
    let (_, last, units) = run_block(&mut dma, &mut irq, unit(POLYGON, 0, 2));
    assert_eq!((last, units), (BASE + 8192 - 32, 255));
    assert_eq!(irq.read(SB_ISTNRM), Some(1 << 20));
}

#[test]
fn missing_global_parameter_is_an_error() {
    let (mut dma, mut irq) = (sort_dma(1, 0), Interrupts::default());
    dma.sort_link(0, &mut irq);
    dma.sort_unit(&unit(VERTEX, 4, 2), &mut irq);
    assert_eq!(dma.sort(), None);
    assert_eq!(dma.read(SB_SDST), Some(0));
    assert_eq!(irq.read(SB_ISTERR), Some(1 << 28));
    assert_eq!(error::SORT_DMA_COMMAND_ERROR, 28);
    // Only the summary of the error register, no end interrupt.
    assert_eq!(irq.read(SB_ISTNRM), Some(1 << 31));
}

#[test]
fn sort_dma_stops_without_an_interrupt_and_starts_over() {
    let (mut dma, mut irq) = (sort_dma(1, 0), Interrupts::default());
    dma.sort_link(0x80, &mut irq);
    dma.sort_unit(&unit(POLYGON, 4, 2), &mut irq);
    set(&mut dma, &[(SB_SDST, 0)]);
    assert_eq!(dma.sort(), None);
    assert_eq!(dma.read(SB_SDDIV), Some(1));
    assert_eq!(irq.read(SB_ISTNRM), Some(0));
    set(&mut dma, &[(SB_SDSTAW, TABLE), (SB_SDST, 1)]);
    assert_eq!(dma.read(SB_SDDIV), Some(0));
    assert_eq!(
        dma.sort(),
        Some(SortStep::Link {
            address: TABLE,
            wide: true
        })
    );
}

#[test]
fn sort_registers_hold_system_memory_addresses() {
    let mut dma = TaDma::default();
    // Zero is handled as 08000000.
    assert_eq!(dma.read(SB_SDSTAW), Some(0x0800_0000));
    assert_eq!(dma.read(SB_SDBAAW), Some(0x0800_0000));
    set(&mut dma, &[(SB_SDSTAW, u32::MAX), (SB_SDBAAW, u32::MAX)]);
    assert_eq!(dma.read(SB_SDSTAW), Some(0x0FFF_FFE0));
    assert_eq!(dma.read(SB_SDBAAW), Some(0x0FFF_FFE0));
    assert!(!dma.write(SB_ISTNRM, 0));
    assert_eq!(dma.read(SB_ISTNRM), None);
}
