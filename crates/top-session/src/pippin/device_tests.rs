// SPDX-License-Identifier: MPL-2.0
//! P-7. Exercise the panels through the family extension at real session cuts.

use super::*;
use top_host_api::{KeySet, PippinDevices, PippinDmaDirection, PippinTraceKind, PippinTransfer};

const IO: u32 = 0xf304_0000;
const TAOS: u32 = 0xf080_0000;
const VIA: u32 = IO + 0x1_6000;
const MESH: u32 = IO + 0x1_8000;

fn panels(session: &PippinSession) -> PippinDevices<'_> {
    session.pippin_ext().unwrap().pippin_devices()
}

fn little(words: &mut Vec<u32>, address: u32, value: u32) {
    store(words, address, value.swap_bytes());
}

/// Enable PCI memory decoding at a non-default base.
fn open_io() -> Vec<u32> {
    let mut words = Vec::new();
    store(&mut words, 0xf280_0000, 0x2810);
    little(&mut words, 0xf2c0_0000, IO);
    store(&mut words, 0xf280_0000, 0x2804);
    little(&mut words, 0xf2c0_0000, 2);
    words
}

fn byte(words: &mut Vec<u32>, address: u32, value: u8) {
    words.extend([
        0x3fc0_0000 | address >> 16,
        0x63de_0000 | (address & 0xffff),
        0x3be0_0000 | u32::from(value),
        0x9bfe_0000, // stb r31,0(r30)
    ]);
}

fn delay(words: &mut Vec<u32>, count: u16) {
    // li r3,count / mtctr r3 / bdnz .
    words.extend([0x3860_0000 | u32::from(count), 0x7c69_03a6, 0x4200_0000]);
}

fn next_pc(words: &[u32]) -> u32 {
    RESET + 4 * u32::try_from(words.len()).unwrap()
}

#[test]
fn pippin_panels_follow_the_live_tray_and_batteries_before_io_is_mapped() {
    let kept = Kept {
        parameters: [0x43; 256],
        seconds: 123,
    };
    let mut session = start(Launch {
        kept: Some(&kept),
        away: Some(5),
        ..launch()
    });
    let hash = session.state_hash().unwrap();
    let probe = session.probe().unwrap();
    let view = probe.pippin_ext().unwrap().pippin_devices();
    assert_eq!(view.cut, Time::pippin(0));
    assert_eq!(view.io_base, None);
    assert_eq!(view.bank_sizes, 0xaa);
    assert_eq!(view.video.raster, None);
    assert_eq!(view.dma.len(), 11);
    assert!(view.dma.iter().all(|dma| dma.transfer.is_none()));
    assert_eq!(view.scsi.phase, 8);
    assert_eq!(view.scsi.disc, Some(0));
    assert!(!view.scsi.tray_open);
    assert_ne!(view.video.pins & (1 << 27), 0);
    assert_eq!(view.cuda.seconds, 128);
    assert_eq!(view.cuda.parameter_ram, &kept.parameters);
    let jack = view.cuda.ports[0].unwrap();
    assert_eq!((jack.device, jack.address, jack.handler), (APPLEJACK, 3, 1));
    assert_eq!(view.cuda.ports[1], None);
    assert_eq!(view.cuda.last_adb, None);
    assert_eq!(view.flash.len(), 128 * 1024);
    assert_eq!(view.flash_next_change, None);
    assert_eq!(session.state_hash().unwrap(), hash);
    session.set_ejected(true).unwrap();
    assert_eq!(panels(&session).video.pins & (1 << 27), 0);
    session.set_image_index(1).unwrap();
    let drive = panels(&session).scsi;
    assert!(drive.tray_open);
    assert_eq!(drive.disc, Some(1));
    session.set_image_index(2).unwrap();
    assert_eq!(panels(&session).scsi.disc, None);
}

#[test]
fn pippin_panels_separate_taos_programming_from_running_timing_and_masked_events() {
    let mut words = open_io();
    for (offset, value) in [
        (0x34, 10),
        (0x3c, 18),
        (0x40, 200),
        (0x54, 2),
        (0x58, 5),
        (0x64, 10),
    ] {
        store(&mut words, TAOS + offset, value << 20);
    }
    store(&mut words, TAOS, 3 << 24);
    store(&mut words, TAOS + 4, 16 << 20);
    store(&mut words, TAOS + 8, 1 << 31);
    store(&mut words, 0xf100_03fc, 0x1234_56ff);
    store(&mut words, TAOS + 0x7c, 1 << 21);
    store(&mut words, TAOS + 0x20, 1 << 24);
    // New HPIX only takes effect on another control write.
    store(&mut words, TAOS + 0x40, 250 << 20);
    let mut session = boot(words);
    run(&mut session, RETAIN);
    let hash = session.state_hash().unwrap();
    let view = panels(&session);
    assert_eq!(view.io_base, Some(IO));
    let video = view.video;
    assert_eq!((video.first_pixel, video.row_bytes), (6, 16));
    assert_eq!(video.bytes_per_pixel, 2);
    assert_eq!(video.colours[255], [0x12, 0x34, 0x56]);
    assert_eq!(video.pixel_clock, (31_334_400, 1));
    assert_eq!(video.fields, 1);
    assert_eq!(video.programmed.pixels, 250);
    let raster = video.raster.unwrap();
    let active = raster.timing;
    assert_eq!((active.pixels, active.lines), (200, 10));
    assert_eq!((active.left, active.right), (10, 18));
    assert_eq!((active.top, active.bottom), (2, 5));
    assert!(raster.vertical_blank);
    assert_eq!(video.levels, 1 << 21);
    assert!(video.interrupt);
    let irq = view.interrupts;
    assert_eq!((irq.latched, irq.levels), (1 << 28, 1 << 28));
    assert_eq!((irq.events, irq.mask), (0, 0));
    assert!(!irq.output);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn pippin_panels_show_dma_progress_and_awacs_in_device_order() {
    let mut words = open_io();
    let audio = IO + 0x1_4000;
    little(&mut words, audio, 0x300);
    little(&mut words, audio + 0x10, 0x005a_6abc);
    little(&mut words, audio + 0x30, 0x1234_5678);
    little(&mut words, audio + 0x40, 1);
    // Input descriptor waiting on MESH. Overwrite its count in RAM
    // after the channel has fetched it.
    little(&mut words, 0x4000, 0x3000_0024);
    little(&mut words, 0x4004, 0x5000);
    little(&mut words, 0x4008, 0);
    little(&mut words, IO + 0x8a0c, 0x4000);
    little(&mut words, IO + 0x8a10, 0x0102_0304);
    little(&mut words, IO + 0x8a14, 0x0506_0708);
    little(&mut words, IO + 0x8a18, 0x1122_3344);
    little(&mut words, IO + 0x8a00, 0x8000_8000);
    little(&mut words, 0x4000, 0);
    let mut session = start(Launch::new(Model::Atmark, raster(words), CivilTime::MIN));
    run(&mut session, RETAIN);
    let hash = session.state_hash().unwrap();
    let view = panels(&session);
    let dma = view.dma[10];
    assert_eq!(dma.status, 0x84e0);
    assert_eq!(dma.command_pointer, 0x4000);
    assert_eq!(dma.interrupt_select, 0x0102_0304);
    assert_eq!(dma.branch_select, 0x0506_0708);
    assert_eq!(dma.wait_select, 0x1122_3344);
    assert_eq!(
        dma.transfer,
        Some(PippinTransfer {
            direction: PippinDmaDirection::ToMemory,
            next_address: 0x5000,
            residual: 36,
        })
    );
    assert_eq!(view.scsi.dma_request, None);
    let sound = view.awacs;
    assert_eq!(sound.control, 0x300);
    assert_eq!(sound.command, 0x005a_6abc);
    assert_eq!(sound.registers[6], 0xabc);
    assert_eq!(sound.clip_count, 0x1234_5678);
    assert!(sound.byte_swap);
    assert_eq!(sound.clocks_per_sample, 1280);
    assert_eq!(session.state_hash().unwrap(), hash);
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(panels(&session).dma[10].transfer, None);
    assert_eq!(panels(&session).awacs.command, 0);
}

#[test]
fn pippin_panels_leave_mesh_fifo_and_asserted_interrupt_for_the_guest() {
    let mut words = open_io();
    little(&mut words, IO + 0x24, 1 << 13);
    byte(&mut words, MESH + 0x90, 7); // unmask controller interrupts
    byte(&mut words, MESH + 0xc0, 3); // CD-ROM target
    byte(&mut words, MESH + 0x30, 2); // select without ATN
    delay(&mut words, 500);
    byte(&mut words, MESH + 0x20, 0x5a);
    let read = next_pc(&words);
    words.push(0x887e_0000); // lbz r3,0(r30) from FIFO
    // Ask for six command bytes with the DMA channel still idle.
    byte(&mut words, MESH, 6);
    byte(&mut words, MESH + 0x30, 0x83);
    let request = next_pc(&words);
    let mut session = boot(words);
    session.set_rule(at(read)).unwrap();
    let cut = stop(&mut session).cut;
    let hash = session.state_hash().unwrap();
    for _ in 0..2 {
        let view = panels(&session);
        assert_eq!(view.cut, cut);
        assert_eq!(view.scsi.phase, 2); // command
        assert_eq!(view.scsi.pending, 1);
        assert!(view.scsi.interrupt);
        assert_eq!(view.interrupts.events, 1 << 13);
        assert!(view.interrupts.output);
        assert_eq!(view.dma[10].status & 0xe0, 0xc0);
    }
    assert_eq!(session.state_hash().unwrap(), hash);
    session.step(STEP).unwrap();
    stop(&mut session);
    assert_eq!(session.system().machine().cpu().reg.gpr[3], 0x5a);
    session.set_rule(at(request)).unwrap();
    stop(&mut session);
    let waiting = session.state_hash().unwrap();
    let view = panels(&session);
    assert_eq!(view.scsi.dma_request, Some(PippinDmaDirection::ToDevice));
    assert_eq!(view.dma[10].transfer, None);
    assert_eq!(view.interrupts.levels & (1 << 13), 0);
    assert_eq!(view.interrupts.events, 1 << 13);
    let history = session.pippin_ext().unwrap().pippin_trace();
    let kinds: Vec<_> = history.entries.iter().map(|event| event.kind).collect();
    assert_eq!(
        kinds,
        [
            PippinTraceKind::Mask {
                before: 0,
                after: 1 << 13,
            },
            PippinTraceKind::Level {
                source: 13,
                active: true,
            },
            PippinTraceKind::Level {
                source: 13,
                active: false,
            },
        ]
    );
    assert!(history.entries[1].at.edge < cut.edge);
    assert!(history.entries[2].at.edge >= cut.edge);
    assert_eq!(session.state_hash().unwrap(), waiting);
}

#[test]
fn pippin_panels_observe_cuda_talk_without_consuming_input_or_via_flags() {
    let mut words = open_io();
    // Start timer 1 with its IRQ enabled. Shift an ADB packet through
    // the VIA, allowing each byte to finish before changing BYTEACK.
    for (register, value) in [
        (0, 0x30),
        (2, 0x30),
        (14, 0xc0),
        (4, 10),
        (5, 0),
        (11, 0x1c),
    ] {
        byte(&mut words, VIA + register * 0x200, value);
    }
    for (data, lines) in [(0, 0x10), (0x2c, 0)] {
        byte(&mut words, VIA + 0x1400, data);
        byte(&mut words, VIA, lines);
        delay(&mut words, 20_000);
    }
    byte(&mut words, VIA + 0x1600, 0x0c);
    words.push(0x887e_fe00); // lbz r3,-512(r30) from the shift register
    byte(&mut words, VIA, 0x30);
    delay(&mut words, 2_000);
    let mut session = start(Launch::new(Model::Atmark, raster(words), CivilTime::MIN));
    session.set_device(0, ADB_KEYBOARD).unwrap();
    session.set_device(1, ADB_MOUSE).unwrap();
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Keys {
                path: DevicePath::port(0),
                down: KeySet::EMPTY.with(0x38).with(0),
            },
        })
        .unwrap();
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Device {
                path: DevicePath::port(1),
                input: DeviceInput {
                    actions: 1,
                    ..DeviceInput::default()
                },
            },
        })
        .unwrap();
    let before = session.state_hash().unwrap();
    let [keyboard, mouse] = panels(&session).cuda.ports;
    assert_eq!(keyboard.unwrap().address, 2);
    assert_eq!(mouse.unwrap().address, 3);
    assert!(keyboard.unwrap().wants_service && mouse.unwrap().wants_service);
    assert_eq!(session.state_hash().unwrap(), before);
    run(&mut session, RETAIN);
    let saved = session.save_bytes(StateContext::SameInstance).unwrap();
    let hash = session.state_hash().unwrap();
    for _ in 0..2 {
        let view = panels(&session);
        let cuda = view.cuda;
        let event = cuda.last_adb.unwrap();
        assert!(event.at.edge > 0 && event.at.edge <= view.cut.edge);
        assert_eq!(event.command, 0x2c);
        assert_eq!(event.data, [0x38, 0]);
        assert!(event.service_request);
        assert!(!cuda.ports[0].unwrap().wants_service);
        assert!(cuda.ports[1].unwrap().wants_service);
        assert!(cuda.tip && cuda.byteack);
        assert_eq!(cuda.via[13] & 0xc0, 0xc0);
        assert_eq!(view.interrupts.levels & (1 << 18), 1 << 18);
    }
    assert_eq!(session.state_hash().unwrap(), hash);
    session
        .load_bytes(StateContext::SameInstance, &saved)
        .unwrap();
    assert_eq!(panels(&session).cuda.last_adb, None);
    assert!(panels(&session).cuda.ports[1].unwrap().wants_service);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn pippin_panels_read_the_flash_array_without_toggling_program_status() {
    let mut words = Vec::new();
    for (address, value) in [(0x5555, 0xaa_u8), (0x2aaa, 0x55), (0x5555, 0xa0), (7, 0x12)] {
        store(
            &mut words,
            0x4000_0000 + address * 4,
            u32::from(value.reverse_bits()) << 24,
        );
    }
    let busy = next_pc(&words);
    let mut session = start(Launch::new(Model::Atmark, raster(words), CivilTime::MIN));
    let id = session.set_rule(at(busy)).unwrap();
    stop(&mut session);
    let hash = session.state_hash().unwrap();
    let view = panels(&session);
    assert_eq!(view.flash[7], 0xff);
    let due = view.flash_next_change.unwrap();
    assert!(due.edge > view.cut.edge);
    assert_eq!(session.state_hash().unwrap(), hash);
    session.clear_rule(id).unwrap();
    run(&mut session, RETAIN);
    let view = panels(&session);
    assert!(view.cut.edge >= due.edge);
    assert_eq!(view.flash_next_change, None);
    assert_eq!(view.flash[7], 0x12);
}
