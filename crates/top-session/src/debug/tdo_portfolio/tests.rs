// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Play, Rewind, RunOutcome, Time,
    tdo::{
        ROM_LEN, TdoConfig, TdoFirmware, TdoProfile,
        debug::{Access, Debugger, Outcome, Phase, Rule, Space},
    },
};
use top_host_api::{
    LayoutConfidence, TdoPortfolioCompletion, TdoPortfolioDiscovery as Path, TdoPortfolioRegisters,
    TdoPortfolioWarning as W,
};

use super::*;

const KERNEL: u32 = 0x4000;
const FOLIOS: u32 = 0x5000;
const TABLE: u32 = 0x6000;
const BLOCK0: u32 = 0x6400;
const TASK: u32 = 0x7000;
const READY: u32 = 0x7100;
const WAIT: u32 = 0x7200;
const PORT: u32 = 0x7300;
const MSG: u32 = 0x7400;
const SMALL: u32 = 0x7500;
const BUFFERED: u32 = 0x7600;
const DEVICE: u32 = 0x7700;
const IOREQ: u32 = 0x7800;
const SIGREQ: u32 = 0x7900;
const DYNAMIC: u32 = 0x7b00;
const DRAM_HDR: u32 = 0x9000;
const VRAM_HDR: u32 = 0x9100;
const DRAM_LIST: u32 = 0x9200;
const VRAM_LIST: u32 = 0x9300;
const BOOTED: Time = Time::tdo(8_000_000);
const TRACE_END: Time = Time::tdo(12_000_000);
const TRACE_PC: u32 = 0x0300_0030;

struct Image(Vec<u8>);

impl Image {
    fn new() -> Self {
        Self(vec![0; 0x20_0000])
    }

    fn put(&mut self, address: u32, bytes: &[u8]) {
        let start = address as usize;
        self.0[start..start + bytes.len()].copy_from_slice(bytes);
    }

    fn word(&mut self, addr: u32, value: u32) {
        self.put(addr, &value.to_be_bytes());
    }

    fn words(&mut self, addr: u32, words: &[u32]) {
        for (address, &word) in (addr..).step_by(4).zip(words) {
            self.word(address, word);
        }
    }

    fn node(&mut self, addr: u32, size: u32, ty: u8, flags: u8) {
        self.put(addr + 8, &[1, ty, 100, flags]);
        self.word(addr + 0xc, size);
    }

    fn item(&mut self, addr: u32, size: u32, ty: u8, handle: u32) {
        self.node(addr, size, ty, 0x10);
        self.word(addr + 0x18, handle);
    }

    fn named(&mut self, addr: u32, ptr: u32, bytes: &[u8], flags: u8) {
        self.put(addr + 0xb, &[flags | 0x80]);
        self.word(addr + 0x10, ptr);
        self.put(ptr, bytes);
    }

    fn list(&mut self, addr: u32, links: &[u32]) {
        self.node(addr, 0x20, 2, 0);
        let head = links.first().copied().unwrap_or(addr + 0x18);
        let tail = links.last().copied().unwrap_or(addr + 0x14);
        self.words(addr + 0x14, &[head, 0, tail]);
        let mut previous = addr + 0x14;
        for (index, &link) in links.iter().enumerate() {
            let next = links.get(index + 1).copied().unwrap_or(addr + 0x18);
            self.words(link, &[next, previous]);
            previous = link;
        }
    }

    fn slot(&mut self, block: u32, address: u32, handle: u32) {
        self.words(block + (handle & 0x7f) * 8, &[address, handle]);
    }

    fn kernel(&mut self, address: u32, low: bool, lists: u32, table: u32) {
        self.item(address, 0x11c, 4, 1);
        self.named(address, 0x3000, b"kernel\0", 0x10);
        self.put(address + 0x14, &[24, 5]);
        self.put(address + 0x29, &[43, 79]);
        self.list(lists, &[address]);
        self.word(address + 0x7c, lists);
        self.words(address + 0xac, &[table, 128, 8]);
        self.word(table, table + 0x400);
        self.slot(table + 0x400, address, 1);
        if low {
            self.word(0x28, 0x2000);
            self.word(0x2100, address);
        }
    }

    fn system(&self, boot: bool, trace: bool) -> System<Tdo> {
        let mut system = System::tdo_power_on(
            TdoConfig::stock(TdoProfile::Fz1Usa),
            firmware(trace),
            NonZeroU64::MIN,
        )
        .unwrap();
        assert!(system.tdo_write_host_ram(0, &self.0));
        if boot {
            let mut slot = system.slot();
            assert_eq!(
                system.run_until(&mut Play, BOOTED, &mut slot),
                RunOutcome::Reached(BOOTED)
            );
            assert!(!system.tdo_overlay_active());
        }
        system
    }
}

fn firmware(trace: bool) -> TdoFirmware {
    let mut rom = vec![0; ROM_LEN];
    let startup = [
        0xe59f_f008_u32,
        0,
        0,
        0,
        0x0300_0014, // branch to permanent ROM
        0xe3a0_4b01,
        0xe584_4000, // r4 = 0x400; store to remove overlay
    ];
    let tail: &[u32] = if trace {
        &[
            0xe3a0_0007,
            0xe3a0_1008,
            0xe3a0_2009,
            0xe3a0_300a,
            0xe59f_c00c, // ldr r12, =0x0010_0001
            0xef00_0000, // dynamic folio SWI
            0x0f01_0000, // SWIEQ is skipped
            0xef00_0011, // OS_Exit
            0xeaff_fffe,
            0x0010_0001,
        ]
    } else {
        &[0xeaff_fffe]
    };
    for (bytes, word) in rom.chunks_exact_mut(4).zip(startup.iter().chain(tail)) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    TdoFirmware::synthetic(rom.into_boxed_slice(), None).unwrap()
}

fn branch_vector(image: &mut Image, kernel: u32) {
    image.word(8, 0xea00_03fc); // B to 0x1000
    image.words(0x1000, &[0xe51f_800c, 0xe1b0_f00e]); // U=0, literal at 0xffc
    image.word(0xffc, kernel);
}

#[test]
fn discovery_paths_agree_and_disagreement_is_rejected() {
    let mut image = Image::new();
    assert!(
        tdo_portfolio_view(&image.system(true, false))
            .kernel
            .is_none()
    );
    image.kernel(KERNEL, true, FOLIOS, TABLE);
    let status = |image: &Image| {
        tdo_portfolio_view(&image.system(true, false))
            .kernel
            .unwrap()
    };
    assert_eq!(status(&image).discovery, Path::LowMem);
    assert!(
        tdo_portfolio_view(&image.system(false, false))
            .kernel
            .is_none()
    );
    branch_vector(&mut image, KERNEL);
    assert_eq!(status(&image).discovery, Path::Both);
    image.word(0x28, 0);
    assert_eq!(status(&image).discovery, Path::SwiVector);
    for (ldr, literal) in [(0xe59f_f014, 0x24), (0xe51f_f00c, 4)] {
        image.word(8, ldr);
        image.word(literal, 0x1000);
        image.word(0x1000, 0xe59f_8008); // U=1, literal at 0x1010
        image.word(0x1010, KERNEL);
        assert_eq!(status(&image).discovery, Path::SwiVector);
    }
    image.kernel(0x4800, true, 0x5700, 0x8000);
    let conflict = tdo_portfolio_view(&image.system(true, false));
    assert!(conflict.kernel.is_none());
    assert_eq!(
        conflict.warnings,
        [W::DiscoveryConflict {
            low_mem: 0x4800,
            swi_vector: KERNEL
        }]
    );
    image.word(BLOCK0 + 8, 0);
    assert_eq!(status(&image).address, 0x4800);
    image.word(0x8000 + 0x400 + 8, 0);
    assert!(
        tdo_portfolio_view(&image.system(true, false))
            .kernel
            .is_none()
    );
}

#[test]
fn corruption_guards_and_legacy_size_gating() {
    let mut image = full();
    image.put(KERNEL + 0x14, &[20, 1]);
    image.word(KERNEL + 0xc, 0x114);
    image.word(KERNEL + 0x114, 0xdead_beef);
    image.word(DRAM_LIST + 0xc, 0x30);
    image.word(DRAM_LIST + 0x30, 0xdead_beef);
    image.word(WAIT, WAIT);
    image.word(READY, 0x0310_0001);
    image.named(MSG, 0xd000, &[b'X'; 128], 0x10);
    let view = tdo_portfolio_view(&image.system(true, false));
    assert_eq!(
        view.kernel.unwrap().confidence,
        LayoutConfidence::PreV24Partial
    );
    assert_eq!(view.tasks.rows.len(), 3);
    assert!(view.tasks.warnings.contains(&W::CycleDetected(WAIT)));
    assert!(
        view.tasks
            .warnings
            .contains(&W::InvalidPointer(0x0310_0001))
    );
    assert!(view.tasks.warnings.contains(&W::PreV24Fallback(KERNEL)));
    assert!(view.items.warnings.contains(&W::Truncated(0xd000)));
    assert!(
        view.mem_lists
            .warnings
            .contains(&W::PreV24Fallback(DRAM_LIST))
    );
    let pool = view
        .mem_lists
        .rows
        .iter()
        .find(|row| row.address == DRAM_LIST)
        .unwrap();
    assert!(pool.aligned_allocations.is_none());
    assert!(
        !view
            .mem_lists
            .warnings
            .contains(&W::InvalidPointer(0xdead_beef))
    );

    let list_addr = 0x1_0000;
    let links: Vec<u32> = (0x1_1000..).step_by(0x10).take(1026).collect();
    image.list(list_addr, &links);
    let system = image.system(true, false);
    let walk = walk_list(system.tdo_arm_memory(), list_addr, 2048, LinkRegion::Dram);
    assert_eq!(walk.links.len(), 1024);
    assert_eq!(walk.warnings, [Warning::Truncated(links[1024])]);

    image.word(links[1], links[0]);
    image.word(links[1] + 4, 0);
    let system = image.system(true, false);
    let walk = walk_list(system.tdo_arm_memory(), list_addr, 8, LinkRegion::Dram);
    assert_eq!(
        walk.warnings,
        [
            Warning::BrokenBacklink(links[1]),
            Warning::CycleDetected(links[0])
        ]
    );
}

fn full() -> Image {
    let mut image = Image::new();
    image.kernel(KERNEL, true, FOLIOS, TABLE);
    branch_vector(&mut image, KERNEL);
    for (handle, address, ty, size) in [
        (16, TASK, 5, 0xe8),
        (17, READY, 5, 0xdc),
        (18, WAIT, 5, 0xdc),
        (19, PORT, 10, 0x50),
        (20, MSG, 9, 0x44),
        (21, SMALL, 9, 0x44),
        (22, BUFFERED, 9, 0x60),
        (23, DEVICE, 15, 0x70),
        (24, IOREQ, 14, 0x70),
        (25, SIGREQ, 14, 0x70),
        (0x2450_0010, DYNAMIC, 4, 0x70),
    ] {
        image.item(address, size, ty, handle);
        if address != DYNAMIC {
            image.slot(BLOCK0, address, handle);
        }
    }
    image.word(TABLE + 4, 0x6800);
    image.word(KERNEL + 0xb0, 256);
    image.word(DYNAMIC + 0x18, 0x0001_0080);
    image.slot(0x6800, DYNAMIC, 0x0001_0080);
    image.slot(0x6800, DYNAMIC, 0x0002_0081); // stale generation
    image.slot(BLOCK0, 0, 0x0001_001a); // a free slot
    image.named(TASK, 0x3040, b"main task\0", 0x14);
    image.named(DYNAMIC, 0x3080, b"extra folio\0", 0x10);
    image.list(FOLIOS, &[KERNEL, DYNAMIC]);
    image.put(DYNAMIC + 0x29, &[2, 1]);
    image.word(DYNAMIC - 4, 0x1800);
    image.word(DYNAMIC - 12, 0x1810);
    image.words(KERNEL + 0x74, &[0x5220, 0x5240, FOLIOS]);
    image.words(KERNEL + 0x84, &[0x5260, 0x5280, 0x52a0, 0x52c0, 0, TASK]);
    image.word(KERNEL + 0x114, 0x5300);
    image.list(0x5260, &[DEVICE]);
    image.list(0x5280, &[WAIT]);
    image.list(0x52a0, &[READY]);
    image.list(0x52c0, &[PORT]);
    image.list(0x5300, &[TASK + 0xd4, READY + 0xd4, WAIT + 0xd4]);
    image.word(TASK + 0xa8, 0x5320);
    image.word(READY + 0x24, TASK);
    image.word(READY + 0xa8, 0x5320);
    image.words(READY + 0x3c, &[0x10_000, 0x800, 0x1234]);
    image.words(READY + 0x80, &[0x1020, 0x10]);
    image.words(WAIT + 0x80, &[0x2300, 0x13, 0x10, 0x10500, 0x10700, 0xeabc]);
    image.words(WAIT + 0x9c, &[0x800, 0x11_000]);
    image.word(0x117f8, 0x1900);
    image.word(PORT + 0x24, 0x100);
    image.list(PORT + 0x28, &[MSG, SMALL]);
    image.put(MSG + 0xb, &[0x11]);
    image.put(SMALL + 0xb, &[0x15]);
    image.put(BUFFERED + 0xb, &[0x18]);
    image.words(MSG + 0x1c, &[16, 0, 19, 0, 0xd400, 0x20, 19]);
    image.words(SMALL + 0x2c, &[0x1234, 0x5678, 19]);
    image.words(BUFFERED + 0x2c, &[BUFFERED + 0x44, 8, 16, 0x1c]);
    image.list(DEVICE + 0x40, &[IOREQ + 0x24, SIGREQ + 0x24]);
    image.word(IOREQ + 0x2c, DEVICE);
    image.put(IOREQ + 0x34, &[2, 2, 1, 0]);
    image.words(
        IOREQ + 0x44,
        &[0xd400, 0x20, 0xd500, 0x40, 0x30, 1, 0xffff_fffe],
    );
    image.words(IOREQ + 0x68, &[20, 18]);
    image.word(SIGREQ + 0x2c, DEVICE);
    image.word(SIGREQ + 0x1c, 16);
    image.word(SIGREQ + 0x68, 16);

    memory_pools(&mut image);
    image
}

fn memory_pools(image: &mut Image) {
    image.list(0x5240, &[DRAM_HDR, VRAM_HDR]);
    image.list(0x5220, &[DRAM_LIST]);
    image.list(0x5320, &[VRAM_LIST]);
    for (header, list, free_list, base, size, page) in [
        (DRAM_HDR, DRAM_LIST, 0x5340, 0, 0x20_0000, 0x8000),
        (VRAM_HDR, VRAM_LIST, 0x5360, 0x20_0000, 0x10_0000, 0x4000),
    ] {
        image.node(header, 0x38, 3, 0);
        image.words(
            header + 0x18,
            &[
                page,
                page - 1,
                page,
                page - 1,
                header + 0x80,
                base,
                base + size,
            ],
        );
        image.put(header + 0x34, &[2, 0, 0, 0]);
        image.words(header + 0x80, &[0x8000_0001, 3]);
        image.node(list, 0x34, 11, 0);
        image.words(list + 0x18, &[list + 0x80, 0, header, free_list, 0]);
        image.put(list + 0x2c, &[2, 0, 0, 0]);
        image.word(list + 0x80, 3);
        image.list(free_list, &[]);
    }
    image.list(0x5340, &[0x12000]);
    image.node(0x12000, 0x100, 1, 0);
    image.word(DRAM_LIST + 0x30, 0x5380);
    image.list(0x5380, &[0x12400]);
    image.words(0x12408, &[0x16000, 0x300]);
    // The corresponding free node is populated through the VRAM write barrier.
    image.words(0x5360 + 0x14, &[0x0020_1000, 0, 0x0020_1000]);
}

#[test]
fn full_snapshot_is_passive_and_decodes_objects_and_accounting() {
    let mut system = full().system(true, false);
    let chunk = [0x5388_u32, 0x5374, 0x0101_0000, 0x200];
    let bytes: Vec<u8> = chunk.into_iter().flat_map(u32::to_be_bytes).collect();
    assert!(system.tdo_write_host_ram(0x20_1000, &bytes));
    let (mut scratch, mut cache) = system.hash_tools();
    let before = system.state_hash(&mut scratch, &mut cache).unwrap();
    let view = tdo_portfolio_view(&system);
    assert_eq!(before, system.state_hash(&mut scratch, &mut cache).unwrap());
    assert_eq!(view, tdo_portfolio_view(&system));
    assert_eq!(view.kernel.unwrap().confidence, LayoutConfidence::ExactV24);
    assert_eq!(view.items.warnings, [W::InvalidItem(DYNAMIC)]);
    assert_eq!(view.items.rows.len(), 12);
    assert_eq!(view.folios.rows[1].item.generation, 1);
    assert_eq!(view.folios.rows[1].number, 128);
    assert_eq!(view.folios.rows[1].user_handlers, [Some(0x1800)]);
    assert_eq!(view.folios.rows[1].handlers, [None, Some(0x1810)]);
    assert_eq!(view.current_task, Some(TASK));
    assert!(matches!(
        view.tasks.rows[0].registers,
        Some(TdoPortfolioRegisters::Live { .. })
    ));
    assert_eq!(view.tasks.rows[1].item.priority, 100);
    assert_eq!(view.tasks.rows[1].ready_position, Some(0));
    assert_eq!(view.tasks.rows[1].parent_task, Some(TASK));
    assert_eq!(view.tasks.rows[1].user_stack.unwrap().limit, Some(0x10080));
    assert!(matches!(
        view.tasks.rows[1].registers,
        Some(TdoPortfolioRegisters::Saved { user: None, .. })
    ));
    let Some(TdoPortfolioRegisters::Saved {
        user: Some(user), ..
    }) = view.tasks.rows[2].registers
    else {
        panic!("missing supervisor frame")
    };
    assert_eq!(user.return_pc, Some(0x1900));
    assert_eq!(view.tasks.rows[2].wait_position, Some(0));
    assert_eq!(view.ports.rows[0].signal, Some(0x100));
    assert_eq!(view.ports.rows[0].queue, [20, 21]);
    assert_eq!(view.messages.rows[0].item.owner, 16);
    assert_eq!(view.messages.rows[0].reply_port, Some(19));
    assert_eq!(view.messages.rows[1].data, Some(0x1234));
    assert_eq!(view.messages.rows[2].buffer_capacity, Some(0x1c));
    assert_eq!(view.devices.rows[0].requests, [24, 25]);
    let io = &view.io_requests.rows[0];
    assert_eq!(io.device, Some(23));
    assert_eq!(io.link, Some([SIGREQ + 0x24, DEVICE + 0x54]));
    assert_eq!(io.command, Some(2));
    assert_eq!(io.send.unwrap().address, 0xd400);
    assert_eq!(io.receive.unwrap().length, 0x40);
    assert_eq!(io.error, Some(-2));
    assert_eq!(io.signal_item, Some(18));
    assert_eq!(
        io.completion,
        Some(TdoPortfolioCompletion::Message {
            item: 20,
            reply_port: Some(19)
        })
    );
    assert_eq!(
        view.io_requests.rows[1].completion,
        Some(TdoPortfolioCompletion::Signal { task: 16, mask: 8 })
    );
    let dram = &view.mem_headers.rows[0];
    assert_eq!(dram.free_pages, [0x8000_0001, 3]);
    assert_eq!(dram.system_free, 4 * 0x8000);
    assert_eq!(dram.system_largest, 3 * 0x8000);
    assert_eq!(view.mem_lists.rows[0].owned, 0x10000);
    assert_eq!(view.mem_lists.rows[0].allocated, 0xff00);
    assert_eq!(view.mem_lists.rows[0].largest_chunk, 0x100);
    assert_eq!(
        view.mem_lists.rows[0].aligned_allocations.as_ref().unwrap()[0].size,
        0x300
    );
    assert_eq!(view.mem_lists.rows[1].free_chunks[0].address, 0x0020_1000);
    assert_eq!(view.mem_lists.rows[1].owner, 16);
}

#[test]
fn committed_swi_boundary_speculation_and_play_equivalence() {
    let mut image = full();
    // Assign the dynamic folio to slot 16 and move the current task to slot 26.
    image.word(TASK + 0x18, 26);
    image.slot(BLOCK0, TASK, 26);
    image.word(DYNAMIC + 0x18, 0x10010);
    image.slot(BLOCK0, DYNAMIC, 0x10010);
    let mut ahead = Debugger::new(image.system(false, true), false);
    ahead.record_portfolio_swi(true).unwrap();
    assert_eq!(
        ahead.run_until(TRACE_END).unwrap(),
        Outcome::Reached(TRACE_END)
    );
    let trace = ahead.portfolio_trace().unwrap();
    assert_eq!(trace.entries.len(), 2);
    let first = &trace.entries[0];
    assert_eq!(first.pc, TRACE_PC);
    assert_eq!(first.imm24, 0);
    assert_eq!(first.code, 0x0010_0001);
    assert_eq!(first.args, [7, 8, 9, 10]);
    assert_eq!(first.folio_name.as_deref(), Some("extra folio"));
    assert_eq!(first.index, 1);
    assert_eq!(first.handler, Some(0x1810));
    assert_eq!(first.task.as_ref().unwrap().0, 26);
    assert_eq!(first.task.as_ref().unwrap().1.as_deref(), Some("main task"));
    assert_eq!(trace.entries[1].function_name, Some("OS_Exit"));

    let mut split = Debugger::new(image.system(false, true), false);
    split.record_portfolio_swi(true).unwrap();
    let bp = split
        .set_rule(Rule {
            space: Space::Arm,
            access: Access::Execute,
            addresses: TRACE_PC..=TRACE_PC,
            phase: Phase::Pre,
            value: None,
            status: None,
        })
        .unwrap();
    assert!(matches!(
        split.run_until(TRACE_END).unwrap(),
        Outcome::Stopped { .. }
    ));
    assert!(split.portfolio_trace().unwrap().entries.is_empty());
    split.clear_rule(bp).unwrap();
    let edge = first.stamp.tick;
    for (cut, count) in [(edge - 1, 0), (edge, 0), (edge + 1, 1)] {
        assert_eq!(
            split.run_until(Time::tdo(cut)).unwrap(),
            Outcome::Reached(Time::tdo(cut))
        );
        assert_eq!(split.portfolio_trace().unwrap().entries.len(), count);
    }
    split.run_until(TRACE_END).unwrap();
    assert_eq!(split.portfolio_trace().unwrap(), trace);

    let mut paused = Debugger::new(image.system(false, true), false);
    paused.run_until(TRACE_END).unwrap();
    assert!(paused.portfolio_trace().unwrap().entries.is_empty());
    let mut play = image.system(false, true);
    let mut slot = play.slot();
    assert_eq!(
        play.run_until(&mut Play, TRACE_END, &mut slot),
        RunOutcome::Reached(TRACE_END)
    );
    let positional = |system: &System<Tdo>| {
        let mut bytes = vec![0; system.tdo_positional_len()];
        system
            .tdo_save_positional(&mut bytes, &mut system.state_scratch())
            .unwrap();
        bytes
    };
    let expected = positional(&play);
    for debugger in [&paused, &ahead, &split] {
        let actual = positional(debugger.system_view().unwrap());
        assert_eq!(actual.len(), expected.len());
        let mismatch = actual
            .iter()
            .zip(&expected)
            .position(|(actual, expected)| actual != expected);
        assert_eq!(mismatch, None);
    }

    let mut ring = split.swi_trace().unwrap().clone();
    let mark = ring.mark();
    ring = SwiTrace::default();
    ring.rewind(&mark);
    assert_eq!(portfolio_trace(&ring), trace);
}

#[test]
fn swi_resolution_reads_patched_vectors_with_live_range_checks() {
    use top_core::tdo::debug::SwiEvent;
    use top_host_api::TdoRasterStamp;

    let mut system = full().system(true, false);
    let mut event = SwiEvent {
        stamp: TdoRasterStamp {
            tick: 0,
            field: 0,
            line: 0,
            dot: 0,
        },
        pc: 0x1800,
        opcode: 0xef01_002a,
        args: [0; 4],
        r12: 0,
    };
    let slot = KERNEL - 4 * (79 + 1 + 42);
    assert!(system.tdo_write_host_ram(slot, &0x1810_u32.to_be_bytes()));
    let before = resolve_swi(system.tdo_arm_memory(), event);
    assert_eq!(before.function_name, Some("Print3DOHeader"));
    assert_eq!(before.handler, Some(0x1810));
    assert!(system.tdo_write_host_ram(slot, &0x1a10_u32.to_be_bytes()));
    assert_eq!(
        resolve_swi(system.tdo_arm_memory(), event).handler,
        Some(0x1a10)
    );
    assert_eq!(before.handler, Some(0x1810));
    event.opcode = 0xef01_002b;
    let past_end = resolve_swi(system.tdo_arm_memory(), event);
    assert_eq!(past_end.function_name, None);
    assert_eq!(past_end.handler, None);
}

#[test]
fn embedded_list_hooks_are_size_gated_before_following_links() {
    let mut image = full();
    image.word(READY + 0xc, 0xd4);
    image.word(READY + 0xd4, 0xdead_beef);
    image.word(IOREQ + 0xc, 0x24);
    image.word(IOREQ + 0x24, 0xdead_beef);
    let view = tdo_portfolio_view(&image.system(true, false));
    assert_eq!(view.tasks.rows.len(), 3);
    assert!(view.tasks.warnings.contains(&W::Truncated(READY)));
    assert!(view.devices.warnings.contains(&W::Truncated(IOREQ)));
    assert!(
        !view
            .tasks
            .warnings
            .contains(&W::InvalidPointer(0xdead_beef))
    );
    assert!(
        !view
            .devices
            .warnings
            .contains(&W::InvalidPointer(0xdead_beef))
    );
}

#[test]
fn swi_resolution_reads_live_system_folios() {
    use top_core::tdo::debug::SwiEvent;
    use top_host_api::TdoRasterStamp;

    let cases = [
        (2_u8, 39, "Graphics\0", "DrawCels"),
        (3, 3, "File\0", "UnimplementedSWI"),
        (4, 0, "Audio\0", "TweakKnob"),
        (5, 19, "Math\0", "MathError"),
    ];
    let mut image = Image::new();
    image.kernel(KERNEL, true, FOLIOS, TABLE);
    for &(number, index, folio_name, _) in &cases {
        let number = u32::from(number);
        let folio = 0x9000 + number * 0x400;
        image.item(folio, 0x70, 4, number);
        image.slot(BLOCK0, folio, number);
        image.named(folio, 0xb000 + number * 0x20, folio_name.as_bytes(), 0x10);
        image.put(folio + 0x29, &[index + 1, 1]);
        image.word(folio - 4 * (2 + u32::from(index)), 0x1800 + number * 4);
    }
    let system = image.system(true, false);
    let stamp = TdoRasterStamp {
        tick: 0,
        field: 0,
        line: 0,
        dot: 0,
    };
    for (number, index, folio_name, function) in cases {
        let number = u32::from(number);
        let context = resolve_swi(
            system.tdo_arm_memory(),
            SwiEvent {
                stamp,
                pc: 0x1700,
                opcode: 0xef00_0000 | (number << 16) | u32::from(index),
                args: [0; 4],
                r12: 0,
            },
        );
        assert_eq!(
            context.folio_name.as_deref(),
            Some(folio_name.trim_end_matches('\0'))
        );
        assert_eq!(context.function_name, Some(function));
        assert_eq!(context.handler, Some(0x1800 + number * 4));
    }
}
