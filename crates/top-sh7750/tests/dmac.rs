// SPDX-License-Identifier: MPL-2.0
//! DMA controller. The expected values come from chapter 14 of the SH7750
//! hardware manual (crate reference 2): its bit tables, figures 14.3 and 14.4
//! and the example of table 14.10.
use top_sh7750::dmac::{Dmac, Module, Unit};
use top_sh7750::intc::Intc;
use top_sh7750::peripherals::intc::IPRC;

const SAR: u32 = 0xFFA0_0000;
const DAR: u32 = 0xFFA0_0004;
const DMATCR: u32 = 0xFFA0_0008;
const CHCR: u32 = 0xFFA0_000C;
const DMAOR: u32 = 0xFFA0_0040;

const DE: u32 = 1;
const TE: u32 = 2;
const IE: u32 = 4;
const BURST: u32 = 0x80;
const EDGE: u32 = 1 << 19;
const DME: u32 = 1;
const NMIF: u32 = 2;
const AE: u32 = 4;
const DDT: u32 = 0x8000;
const ROUND_ROBIN: u32 = 0x300;
/// Auto-request, memory to memory, both addresses up, bytes.
const AUTO_BYTES: u32 = 0x5410;

fn at(register: u32, n: usize) -> u32 {
    register + 0x10 * u32::try_from(n).unwrap()
}

/// Sets a channel for `count` units from area 3 to area 0.
fn setup(d: &mut Dmac, n: usize, count: u32, chcr: u32) {
    for (register, value) in [
        (SAR, 0x0C00_0000),
        (DAR, 0x0040_0000),
        (DMATCR, count),
        (CHCR, chcr),
    ] {
        assert!(d.write(at(register, n), value));
    }
}

fn run(d: &mut Dmac) -> Option<Unit> {
    let unit = d.start()?;
    d.finish(unit);
    Some(unit)
}

/// Channels of the next units.
fn channels(d: &mut Dmac, units: usize) -> Vec<usize> {
    (0..units)
        .map_while(|_| run(d))
        .map(|u| u.channel)
        .collect()
}

#[test]
fn registers() {
    let mut d = Dmac::new();
    for n in 0..4 {
        for (register, kept) in [
            (SAR, u32::MAX),
            (DAR, u32::MAX),
            (DMATCR, 0x00FF_FFFF),
            // Bits 23:20 and 3 are reserved, TE cannot be set, and channels 2
            // and 3 have no bits 18 and 16.
            (CHCR, if n < 2 { 0xFF0F_FFF5 } else { 0xFF0A_FFF5 }),
        ] {
            assert!(d.write(at(register, n), u32::MAX));
            assert_eq!(d.read(at(register, n)), Some(kept), "{n} {register:X}");
        }
        assert!(d.write(at(CHCR, n), 0));
    }
    assert!(d.write(DMAOR, u32::MAX));
    assert_eq!(d.read(DMAOR), Some(0x8301));
    assert_eq!(d.read(0xFFA0_0044), None);
    assert!(!d.write(0xFFA0_0044, 0));
    d.reset();
    assert_eq!(d.read(DMAOR), Some(0));
    assert_eq!(d.read(CHCR), Some(0));
}

#[test]
fn sizes_and_address_modes() {
    for (ts, bytes) in [(0, 8), (1, 1), (2, 2), (3, 4), (4, 32)] {
        for (mode, delta) in [(0, 0), (1, bytes), (2, 0_u32.wrapping_sub(bytes))] {
            let mut d = Dmac::new();
            d.write(DMAOR, DME);
            // Source by `mode`, destination up.
            setup(&mut d, 1, 2, 0x4400 | mode << 12 | ts << 4 | DE);
            let unit = run(&mut d).unwrap();
            assert_eq!(unit.bytes, bytes);
            assert_eq!(unit.source, Some(0x0C00_0000));
            assert_eq!(unit.destination, Some(0x0040_0000));
            assert_eq!(
                d.read(at(SAR, 1)),
                Some(0x0C00_0000_u32.wrapping_add(delta))
            );
            assert_eq!(d.read(at(DAR, 1)), Some(0x0040_0000 + bytes));
            assert_eq!(d.read(at(DMATCR, 1)), Some(1));
            // The same with the two ends swapped.
            setup(&mut d, 1, 2, 0x1400 | mode << 14 | ts << 4 | DE);
            run(&mut d).unwrap();
            assert_eq!(d.read(at(SAR, 1)), Some(0x0C00_0000 + bytes));
            assert_eq!(
                d.read(at(DAR, 1)),
                Some(0x0040_0000_u32.wrapping_add(delta))
            );
        }
    }
}

#[test]
fn count_zero_is_the_maximum() {
    let mut d = Dmac::new();
    d.write(DMAOR, DME);
    setup(&mut d, 0, 0, AUTO_BYTES | DE);
    run(&mut d).unwrap();
    assert_eq!(d.read(DMATCR), Some(0x00FF_FFFF));
    assert_eq!(d.read(CHCR).unwrap() & TE, 0);
}

#[test]
fn end_flag_and_interrupt() {
    let mut d = Dmac::new();
    let mut intc = Intc::new();
    intc.write(IPRC, 0x0700);
    d.write(DMAOR, DME);
    setup(&mut d, 2, 2, AUTO_BYTES | IE | DE);
    run(&mut d).unwrap();
    d.drive(&mut intc);
    assert_eq!(intc.request(), None);
    run(&mut d).unwrap();
    assert_eq!(run(&mut d), None);
    d.drive(&mut intc);
    assert_eq!(intc.request().map(|r| r.code), Some(0x680));

    // A zero written before the flag was read does not clear it.
    let control = at(CHCR, 2);
    d.write(control, AUTO_BYTES | IE);
    assert_eq!(d.peek(control), Some(AUTO_BYTES | IE | TE));
    d.write(control, AUTO_BYTES);
    assert_eq!(d.read(control), Some(AUTO_BYTES | TE));
    // Writing one keeps it, writing zero now clears it.
    d.write(control, AUTO_BYTES | TE);
    assert_eq!(d.peek(control), Some(AUTO_BYTES | TE));
    d.write(control, AUTO_BYTES);
    assert_eq!(d.peek(control), Some(AUTO_BYTES));
    d.drive(&mut intc);
    assert_eq!(intc.request(), None);
}

#[test]
fn stop_and_resume() {
    let mut d = Dmac::new();
    d.write(DMAOR, DME);
    setup(&mut d, 0, 3, AUTO_BYTES | DE);
    // A unit under way ends although DE is cleared.
    let unit = d.start().unwrap();
    d.write(CHCR, AUTO_BYTES);
    d.finish(unit);
    assert_eq!(d.read(DMATCR), Some(2));
    assert_eq!(d.start(), None);
    assert_eq!(d.read(CHCR), Some(AUTO_BYTES));
    d.write(CHCR, AUTO_BYTES | DE);
    d.write(DMAOR, 0);
    assert_eq!(d.start(), None);
    d.write(DMAOR, DME);
    assert_eq!(run(&mut d).unwrap().source, Some(0x0C00_0001));
}

#[test]
fn address_errors_stop_all_channels() {
    // Misaligned source, misaligned destination, area 7 as memory.
    for (sar, dar, ts) in [
        (0x0C00_0004, 0, 0),
        (0, 0x0C00_0010, 4),
        (0x1C00_0000, 0, 3),
        (0, 0xFC00_0000, 3),
    ] {
        let mut d = Dmac::new();
        let mut intc = Intc::new();
        intc.write(IPRC, 0x0700);
        d.write(DMAOR, DME);
        setup(&mut d, 0, 4, AUTO_BYTES | DE);
        d.write(at(SAR, 1), sar);
        d.write(at(DAR, 1), dar);
        d.write(at(CHCR, 1), 0x5400 | ts << 4);
        assert_eq!(d.peek(DMAOR), Some(DME));
        d.write(at(CHCR, 1), 0x5400 | ts << 4 | DE);
        assert_eq!(d.start(), None);
        d.drive(&mut intc);
        assert_eq!(intc.request().map(|r| r.code), Some(0x6C0));
        // Clear: stop the channel, read the flag, write zero.
        d.write(at(CHCR, 1), 0);
        d.write(DMAOR, DME);
        assert_eq!(d.read(DMAOR), Some(DME | AE));
        d.write(DMAOR, DME);
        assert_eq!(d.read(DMAOR), Some(DME));
        assert_eq!(run(&mut d).unwrap().channel, 0);
    }
}

#[test]
fn error_reported_by_the_owner_keeps_the_unit() {
    let mut d = Dmac::new();
    d.write(DMAOR, DME);
    // Memory to a module: an area 7 address is right here.
    setup(&mut d, 0, 4, 0x1530 | DE);
    d.write(DAR, 0x1FE8_0100);
    let unit = d.start().unwrap();
    assert_eq!(unit.destination, Some(0x1FE8_0100));
    d.address_error();
    assert_eq!(d.start(), None);
    assert_eq!(d.read(SAR), Some(0x0C00_0000));
    assert_eq!(d.read(DMATCR), Some(4));
    assert_eq!(d.read(CHCR), Some(0x1530 | DE));
    assert_eq!(d.read(DMAOR), Some(DME | AE));
}

#[test]
fn nmi_suspends() {
    let mut d = Dmac::new();
    // The flag appears although nothing runs.
    d.nmi();
    assert_eq!(d.peek(DMAOR), Some(NMIF));
    d.write(DMAOR, DME);
    setup(&mut d, 0, 2, AUTO_BYTES | DE);
    assert_eq!(d.start(), None);
    d.read(DMAOR);
    d.write(DMAOR, DME);
    run(&mut d).unwrap();
    d.nmi();
    assert_eq!(d.start(), None);
    assert_eq!(d.read(DMATCR), Some(1));
    assert_eq!(d.read(CHCR).unwrap() & TE, 0);
}

#[test]
fn fixed_priorities() {
    for (pr, order) in [(0, [0, 1, 2, 3]), (1, [0, 2, 3, 1]), (2, [2, 0, 1, 3])] {
        let mut d = Dmac::new();
        for n in 0..4 {
            setup(&mut d, n, 1, AUTO_BYTES | BURST | DE);
        }
        d.write(DMAOR, pr << 8 | DME);
        assert_eq!(channels(&mut d, 9), order);
    }
}

#[test]
fn round_robin_example() {
    // Figure 14.4: requests for channels 0 and 3, then one for channel 1
    // during the transfer of channel 0. Channel 1 goes before channel 3.
    let mut d = Dmac::new();
    setup(&mut d, 0, 1, AUTO_BYTES | DE);
    setup(&mut d, 3, 1, AUTO_BYTES | DE);
    d.write(DMAOR, ROUND_ROBIN | DME);
    let unit = d.start().unwrap();
    assert_eq!(unit.channel, 0);
    setup(&mut d, 1, 1, AUTO_BYTES | DE);
    d.finish(unit);
    assert_eq!(channels(&mut d, 9), [1, 3]);
    // Channels alternate, also when both are in burst mode.
    let mut d = Dmac::new();
    setup(&mut d, 0, 2, AUTO_BYTES | BURST | DE);
    setup(&mut d, 1, 3, AUTO_BYTES | BURST | DE);
    d.write(DMAOR, ROUND_ROBIN | DME);
    assert_eq!(channels(&mut d, 9), [0, 1, 0, 1, 1]);
}

#[test]
fn burst_gives_way_to_a_higher_channel() {
    let mut d = Dmac::new();
    d.write(DMAOR, DME);
    setup(&mut d, 1, 3, AUTO_BYTES | BURST | DE);
    assert_eq!(channels(&mut d, 1), [1]);
    setup(&mut d, 0, 2, AUTO_BYTES | DE);
    assert_eq!(channels(&mut d, 9), [0, 0, 1, 1]);
}

#[test]
fn external_request_by_level() {
    // Table 14.10: 32 words from 0C000000 down to a device, channel 1, burst,
    // order 2013. The printed CHCR1 selects detection by level.
    let mut d = Dmac::new();
    setup(&mut d, 1, 0x20, 0x22A5);
    d.write(DMAOR, 0x0201);
    assert_eq!(d.start(), None);
    d.set_dreq(1, true);
    let unit = run(&mut d).unwrap();
    assert_eq!(
        unit,
        Unit {
            channel: 1,
            source: Some(0x0C00_0000),
            destination: None,
            bytes: 2,
            burst: true
        }
    );
    assert_eq!(d.read(at(SAR, 1)), Some(0x0BFF_FFFE));
    assert_eq!(d.read(at(DAR, 1)), Some(0x0040_0000));
    d.set_dreq(1, false);
    assert_eq!(d.start(), None);
    d.set_dreq(1, true);
    assert_eq!(channels(&mut d, 99).len(), 31);
    assert_eq!(d.read(at(CHCR, 1)), Some(0x22A7));
}

#[test]
fn external_request_by_edge() {
    let mut d = Dmac::new();
    // Device to memory, cycle steal. The edge before DME is held.
    setup(&mut d, 0, 3, 0x4330 | EDGE | DE);
    d.set_dreq(0, true);
    d.write(DMAOR, DME);
    let unit = run(&mut d).unwrap();
    assert_eq!((unit.source, unit.destination), (None, Some(0x0040_0000)));
    // One unit for each edge.
    assert_eq!(d.start(), None);
    d.set_dreq(0, true);
    assert_eq!(d.start(), None);
    d.set_dreq(0, false);
    d.set_dreq(0, true);
    assert_eq!(channels(&mut d, 9).len(), 1);
    // In burst mode one edge does the whole transfer.
    setup(&mut d, 0, 5, 0x4330 | EDGE | BURST | DE);
    d.set_dreq(0, false);
    d.set_dreq(0, true);
    assert_eq!(channels(&mut d, 9).len(), 5);
    // Edges after the end, or after an NMI, are lost.
    d.set_dreq(0, false);
    d.set_dreq(0, true);
    d.read(CHCR);
    setup(&mut d, 0, 5, 0x4330 | EDGE | BURST | DE);
    assert_eq!(d.start(), None);
    d.set_dreq(0, false);
    d.set_dreq(0, true);
    d.nmi();
    d.read(DMAOR);
    d.write(DMAOR, DME);
    assert_eq!(d.start(), None);
    // The pins serve channels 0 and 1 only.
    setup(&mut d, 2, 1, 0x4330 | DE);
    d.set_dreq(2, true);
    assert_eq!(d.start(), None);
}

#[test]
fn module_requests() {
    let table = [
        (8, Module::SciTransmit),
        (9, Module::SciReceive),
        (10, Module::ScifTransmit),
        (11, Module::ScifReceive),
        (12, Module::Capture),
        (13, Module::Capture),
        (14, Module::Capture),
    ];
    for (rs, module) in table {
        let mut d = Dmac::new();
        d.write(DMAOR, DME);
        setup(&mut d, 3, 3, rs << 8 | 0x10 | DE);
        for (_, other) in table {
            d.set_request(other, other != module);
        }
        assert_eq!(d.start(), None, "RS {rs}");
        d.set_request(module, true);
        assert_eq!(channels(&mut d, 9), [3], "one unit for a request");
        d.set_request(module, true);
        d.set_request(module, false);
        assert_eq!(d.start(), None);
    }
    // In burst mode the request lives until the last unit.
    let mut d = Dmac::new();
    d.write(DMAOR, DME);
    setup(&mut d, 0, 3, 0xC10 | BURST | DE);
    d.set_request(Module::Capture, true);
    assert_eq!(channels(&mut d, 9).len(), 3);
    d.read(CHCR);
    setup(&mut d, 0, 3, 0xC10 | BURST | DE);
    assert_eq!(d.start(), None);
}

#[test]
fn prohibited_settings_do_not_run() {
    for chcr in [0x100, 0x700, 0xF00, 0x450, 0x460, 0x470] {
        let mut d = Dmac::new();
        d.write(DMAOR, DME);
        setup(&mut d, 0, 1, chcr | DE);
        d.set_dreq(0, true);
        assert_eq!(d.start(), None, "{chcr:X}");
    }
}

#[test]
fn on_demand_channel_2() {
    let mut d = Dmac::new();
    assert!(!d.demand(2), "outside on-demand mode");
    d.write(DMAOR, DDT | 0x200 | DME);
    // 32-byte blocks from memory to the device, burst by level.
    setup(&mut d, 2, 6, 0x12C1);
    assert_eq!(d.start(), None);
    // Four requests fit in the queue.
    assert_eq!(
        [(); 5].map(|()| d.demand(2)),
        [true, true, true, true, false]
    );
    assert_eq!(channels(&mut d, 9), [2; 4]);
    assert_eq!(d.read(at(SAR, 2)), Some(0x0C00_0080));
    // A request without a channel repeats the last one.
    assert!(d.demand_again());
    assert_eq!(channels(&mut d, 9), [2]);
    // The format needs only the channel field.
    assert!(d.demand_format(2 << 58));
    assert_eq!(channels(&mut d, 9), [2]);
    assert!(!d.demand(2), "after the end");
    assert_eq!(d.read(at(CHCR, 2)), Some(0x12C3));
}

#[test]
fn on_demand_channel_0() {
    let mut d = Dmac::new();
    d.write(SAR, 0x0C12_3450);
    d.write(DMAOR, DDT | DME);
    assert!(!d.demand_again(), "nothing to repeat yet");
    // The program can read the registers of channel 0 and not write them.
    d.write(SAR, 0);
    assert_eq!(d.read(SAR), Some(0x0C12_3450));
    // 32 bytes, memory write, burst by edge, three units.
    let format = 4 << 61 | 1 << 60 | 1 << 56 | 3 << 48 | 0x0C00_0020;
    assert!(d.demand_format(format));
    assert_eq!(d.read(CHCR), Some(0x0008_53C1));
    assert_eq!(d.read(DAR), Some(0x0C00_0020));
    assert_eq!(d.read(DMATCR), Some(3));
    // The end command does not reach a burst by edge.
    let end = 7 << 61 | 3 << 56;
    assert!(!d.demand_format(end));
    let unit = run(&mut d).unwrap();
    assert_eq!((unit.source, unit.destination), (None, Some(0x0C00_0020)));
    assert_eq!(channels(&mut d, 9), [0, 0]);

    // Words, memory read, cycle steal, no count: runs until the end command.
    let format = 1 << 61 | 3 << 56 | 0x0C00_0100;
    assert!(d.demand_format(format));
    assert_eq!(d.read(CHCR), Some(0x5221));
    assert_eq!(d.read(DMATCR), Some(0));
    assert_eq!(channels(&mut d, 9), [0]);
    assert!(d.demand(0));
    assert!(!d.demand(0), "one request at a time");
    // The clear command empties the queues.
    assert!(d.demand_format(6 << 61 | 2 << 56));
    assert_eq!(d.start(), None);
    assert!(d.demand_format(end));
    assert_eq!(d.read(CHCR), Some(0x5220));
}
