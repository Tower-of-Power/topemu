// SPDX-License-Identifier: MPL-2.0
//! M4-1 (C1) VDP DMA/FIFO telemetry and VRAM/CRAM/VSRAM last-writer tests
//! for stand-alone MD. Self-authored synthetic 68000 programs only.
use super::{fixture, *};
use crate::{DebugSession, M68K};
use top_host_api::{
    AddressSpace, CoreSession, DebugError, DmaKind, ExecutionPhase, LastWriter, Probe, RunControl,
    RunOutcome, WriterOrigin,
};

fn new_session(rom: &[u8], id: u64) -> DebugSession {
    DebugSession::new(fixture::machine(Board::EARLY_NTSC, rom, id))
}

fn new_sink() -> Sink {
    Sink {
        first: 0,
        frames: Vec::new(),
    }
}

fn run_frame(session: &mut DebugSession, audio: &mut Sink) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}

fn space(session: &DebugSession, name: &str) -> AddressSpace {
    session
        .address_spaces()
        .iter()
        .find(|(_, n)| *n == name)
        .map_or_else(|| panic!("no space {name}"), |(id, _)| *id)
}

fn covered(session: &DebugSession, space: AddressSpace, offset: u64) -> top_host_api::AppliedWrite {
    let LastWriter::Covered { write, .. } = session.last_writer(space, offset).unwrap() else {
        panic!("expected covered write at offset {offset}");
    };
    write
}

/// CPU data-port writes to VRAM (two byte slots), CRAM and VSRAM.
/// Each `fixture::write` is one 8-byte instruction starting at 0x100.
fn cpu_fifo_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8144, true); // 0x100 reg1: display + DMA enable
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true); // 0x108 reg15: increment 2
    fixture::write(&mut rom, 0xc0_0004, 0x4020, true); // 0x110 VRAM write word 1, addr 0x20
    fixture::write(&mut rom, 0xc0_0004, 0x0000, true); // 0x118 word 2
    fixture::write(&mut rom, 0xc0_0000, 0xaabb, true); // 0x120 data -> VRAM
    fixture::write(&mut rom, 0xc0_0004, 0xc000, true); // 0x128 CRAM write word 1, addr 0
    fixture::write(&mut rom, 0xc0_0004, 0x0000, true); // 0x130 word 2
    fixture::write(&mut rom, 0xc0_0000, 0x0efe, true); // 0x138 data -> CRAM (masks to 0x0EEE)
    fixture::write(&mut rom, 0xc0_0004, 0x4010, true); // 0x140 VSRAM write word 1, addr 0x10
    fixture::write(&mut rom, 0xc0_0004, 0x0010, true); // 0x148 word 2 (CD2)
    fixture::write(&mut rom, 0xc0_0000, 0x03ff, true); // 0x150 data -> VSRAM
    fixture::emit(&mut rom, &[0x60fe]);
    rom
}

/// Bus DMA: four words from ROM 0x400 to VRAM 0x100.
fn bus_dma_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8154, true); // reg1: display + DMA enable
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true); // reg15 inc 2
    fixture::write(&mut rom, 0xc0_0004, 0x9304, true); // reg19 length lo = 4
    fixture::write(&mut rom, 0xc0_0004, 0x9400, true); // reg20 length hi = 0
    fixture::write(&mut rom, 0xc0_0004, 0x9500, true); // reg21 source word lo (0x400>>1)&0xff
    fixture::write(&mut rom, 0xc0_0004, 0x9602, true); // reg22 source word hi
    fixture::write(&mut rom, 0xc0_0004, 0x9700, true); // reg23 type 00 (bus)
    fixture::write(&mut rom, 0xc0_0004, 0x4100, true); // VRAM write word 1, addr 0x100
    fixture::write(&mut rom, 0xc0_0004, 0x0080, true); // word 2 with CD5 -> bus DMA
    fixture::emit(&mut rom, &[0x60fe]);
    rom.resize(0x408, 0);
    rom[0x400..0x408].copy_from_slice(&[0x11, 0x11, 0x22, 0x22, 0x33, 0x33, 0x44, 0x44]);
    rom
}

/// VRAM fill: trigger word 0xABCD at 0x200, then four generated beats.
fn fill_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8154, true); // reg1: display + DMA enable
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true); // reg15 inc 2
    fixture::write(&mut rom, 0xc0_0004, 0x9304, true); // reg19 length lo = 4
    fixture::write(&mut rom, 0xc0_0004, 0x9400, true); // reg20 length hi = 0
    fixture::write(&mut rom, 0xc0_0004, 0x9780, true); // reg23 type 10 (fill)
    fixture::write(&mut rom, 0xc0_0004, 0x4200, true); // VRAM write word 1, addr 0x200
    fixture::write(&mut rom, 0xc0_0004, 0x0080, true); // word 2 with CD5 -> await fill word
    fixture::write(&mut rom, 0xc0_0000, 0xabcd, true); // trigger data write
    fixture::emit(&mut rom, &[0x60fe]);
    rom
}

/// VRAM copy: bytes at 0x300 copied to 0x400, four bytes, increment 1.
fn copy_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8154, true); // reg1: display + DMA enable
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true); // reg15 inc 2 (setup writes)
    fixture::write(&mut rom, 0xc0_0004, 0x4300, true); // VRAM write word 1, addr 0x300
    fixture::write(&mut rom, 0xc0_0004, 0x0000, true); // word 2
    fixture::write(&mut rom, 0xc0_0000, 0x1122, true); // -> VRAM 0x300 (swapped lanes)
    fixture::write(&mut rom, 0xc0_0000, 0x3344, true); // -> VRAM 0x302
    fixture::write(&mut rom, 0xc0_0004, 0x8f01, true); // reg15 inc 1 (copy)
    fixture::write(&mut rom, 0xc0_0004, 0x9304, true); // reg19 length lo = 4
    fixture::write(&mut rom, 0xc0_0004, 0x9400, true); // reg20 length hi = 0
    fixture::write(&mut rom, 0xc0_0004, 0x9500, true); // reg21 copy source lo (byte addr 0x300)
    fixture::write(&mut rom, 0xc0_0004, 0x9603, true); // reg22 copy source hi
    fixture::write(&mut rom, 0xc0_0004, 0x97c0, true); // reg23 type 11 (copy)
    fixture::write(&mut rom, 0xc0_0004, 0x0400, true); // copy word 1, dest addr 0x400
    fixture::write(&mut rom, 0xc0_0004, 0x00c0, true); // word 2 CD5+CD4 -> copy
    fixture::emit(&mut rom, &[0x60fe]);
    rom
}

/// Tight data-port write loop for FIFO-full stalls. The loop write is at
/// 0x120; the branch at 0x128 targets it (displacement -10).
fn burst_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8144, true);
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true);
    fixture::write(&mut rom, 0xc0_0004, 0x5000, true); // VRAM write addr 0x1000
    fixture::write(&mut rom, 0xc0_0004, 0x0000, true);
    fixture::write(&mut rom, 0xc0_0000, 0x5a5a, true); // 0x120 loop top
    fixture::emit(&mut rom, &[0x60f6]); // BRA.S loop top
    rom
}

#[test]
fn cpu_fifo_writes_attribute_vram_cram_vsram_to_the_instruction() {
    let mut session = new_session(&cpu_fifo_rom(), 1);
    let video_ram = space(&session, "VRAM");
    let colour_ram = space(&session, "CRAM");
    let scroll_ram = space(&session, "VSRAM");
    assert_eq!(
        session.last_writer_storage(video_ram, 0x20),
        Some((video_ram, 0x20))
    );
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let initial_epoch = session.dma_fifo_view().unwrap().epoch;
    assert_eq!(
        session.last_writer_storage(video_ram, 0x20),
        Some((video_ram, 0x20))
    );
    assert_eq!(session.last_writer_storage(video_ram, 0x1_0000), None);
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);

    // Non-full CPU writes must never record FIFO-full stalls.
    let view = session.dma_fifo_view().unwrap();
    assert!(
        view.waits.is_empty(),
        "unexpected waits on non-full CPU writes: {:?}",
        view.waits
    );
    // Disabling and re-enabling DMA/FIFO tracking bumps its epoch.
    session.set_dma_fifo_tracking(false).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    assert!(session.dma_fifo_view().unwrap().epoch > initial_epoch);

    // 64 KiB VRAM: high byte commits first at addr^1, low byte at addr.
    let high = covered(&session, video_ram, 0x21);
    assert_eq!(
        (high.source, high.lanes, high.value, high.origin),
        (M68K, 1, 0xaa, WriterOrigin::Instruction { pc: 0x120 })
    );
    let low = covered(&session, video_ram, 0x20);
    assert_eq!(
        (low.source, low.lanes, low.value, low.origin),
        (M68K, 1, 0xbb, WriterOrigin::Instruction { pc: 0x120 })
    );
    // CRAM word 0x0E0E masked to 0x0EEE, big-endian bytes.
    let cram_hi = covered(&session, colour_ram, 0);
    assert_eq!(
        (cram_hi.source, cram_hi.lanes, cram_hi.value, cram_hi.origin),
        (M68K, 3, 0x0e, WriterOrigin::Instruction { pc: 0x138 })
    );
    let cram_lo = covered(&session, colour_ram, 1);
    assert_eq!(cram_lo.value, 0xee);
    assert_eq!(cram_lo.origin, WriterOrigin::Instruction { pc: 0x138 });
    // VSRAM word at 0x10.
    let vsram_lo = covered(&session, scroll_ram, 0x11);
    assert_eq!(
        (
            vsram_lo.source,
            vsram_lo.lanes,
            vsram_lo.value,
            vsram_lo.origin
        ),
        (M68K, 3, 0xff, WriterOrigin::Instruction { pc: 0x150 })
    );
    assert_eq!(covered(&session, scroll_ram, 0x10).value, 0x03);
}

#[test]
fn bus_dma_attributes_beats_and_records_the_transfer() {
    let mut session = new_session(&bus_dma_rom(), 1);
    let vram = space(&session, "VRAM");
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);

    let view = session.dma_fifo_view().unwrap();
    assert!(view.enabled);
    assert_eq!(view.snapshot.occupancy, 0);
    assert_eq!(view.snapshot.active_kind, None);
    let bus: Vec<_> = view
        .transfers
        .iter()
        .filter(|t| t.kind == DmaKind::Bus)
        .collect();
    assert_eq!(bus.len(), 1, "transfers: {:?}", view.transfers);
    let rec = bus[0];
    assert_eq!(rec.source, 0x400);
    assert_eq!(rec.dest_space, Some(top_host_api::DmaDestSpace::Vram));
    assert_eq!(rec.dest_address, 0x100);
    assert_eq!(rec.length_beats, 4);
    assert_eq!(rec.beats_done, 4);
    assert!(rec.completed);
    assert!(
        rec.bus_hold_ticks > 0,
        "bus hold ticks: {}",
        rec.bus_hold_ticks
    );
    assert!(rec.ended_at.is_some());

    for beat in 0..4u64 {
        let addr = 0x100 + beat * 2;
        let expected_byte = 0x11 * (beat + 1);
        let high = covered(&session, vram, addr ^ 1);
        assert_eq!(
            (high.source, high.lanes, high.value, high.origin),
            (crate::VDP, 1, expected_byte, WriterOrigin::Dma { beat })
        );
        let low = covered(&session, vram, addr);
        assert_eq!(
            (low.source, low.lanes, low.value, low.origin),
            (crate::VDP, 1, expected_byte, WriterOrigin::Dma { beat })
        );
    }
}

#[test]
fn cram_bus_dma_same_slot_pop_and_enqueue_attributes_every_beat() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8154, true); // reg1: display + DMA enable
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true); // reg15 inc 2
    fixture::write(&mut rom, 0xc0_0004, 0x9310, true); // reg19 length lo = 16
    fixture::write(&mut rom, 0xc0_0004, 0x9400, true); // reg20 length hi = 0
    fixture::write(&mut rom, 0xc0_0004, 0x9500, true); // reg21 source word lo (0x400>>1)&0xff
    fixture::write(&mut rom, 0xc0_0004, 0x9602, true); // reg22 source word hi
    fixture::write(&mut rom, 0xc0_0004, 0x9700, true); // reg23 type 00 (bus)
    fixture::write(&mut rom, 0xc0_0004, 0xc000, true); // CRAM write word 1, addr 0x00
    fixture::write(&mut rom, 0xc0_0004, 0x0080, true); // word 2 with CD5 -> bus DMA
    fixture::write(&mut rom, 0xc0_0004, 0xc020, true); // follow-up CPU CRAM write at 0x20
    fixture::write(&mut rom, 0xc0_0004, 0x0000, true);
    let cpu_write_pc = u32::try_from(rom.len()).unwrap();
    fixture::write(&mut rom, 0xc0_0000, 0x0e0e, true);
    fixture::emit(&mut rom, &[0x60fe]);
    assert!(rom.len() <= 0x400);
    rom.resize(0x420, 0);
    let colors: Vec<u16> = (0..16u16)
        .map(|i| (((i & 7) << 1) | (((i >> 3) & 1) << 5) | 0x0200) & 0x0eee)
        .collect();
    for (i, &w) in colors.iter().enumerate() {
        let base = 0x400 + i * 2;
        rom[base..base + 2].copy_from_slice(&w.to_be_bytes());
    }

    let mut session = new_session(&rom, 1);
    let cram = space(&session, "CRAM");
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);

    let view = session.dma_fifo_view().unwrap();
    assert_eq!(view.snapshot.occupancy, 0);
    assert_eq!(view.snapshot.active_kind, None);
    let bus: Vec<_> = view
        .transfers
        .iter()
        .filter(|t| t.kind == DmaKind::Bus)
        .collect();
    assert_eq!(bus.len(), 1, "transfers: {:?}", view.transfers);
    let rec = bus[0];
    assert_eq!(rec.dest_space, Some(top_host_api::DmaDestSpace::Cram));
    assert_eq!(rec.length_beats, 16);
    assert_eq!(rec.beats_done, 16);
    assert!(rec.completed);
    assert!(rec.bus_hold_ticks > 0);

    for (i, &w) in colors.iter().enumerate() {
        let beat = u64::try_from(i).unwrap();
        let hi = covered(&session, cram, beat * 2);
        assert_eq!(
            (hi.source, hi.lanes, hi.value, hi.origin),
            (crate::VDP, 3, u64::from(w >> 8), WriterOrigin::Dma { beat }),
            "CRAM hi beat {i}"
        );
        let lo = covered(&session, cram, beat * 2 + 1);
        assert_eq!(
            (lo.source, lo.lanes, lo.value, lo.origin),
            (
                crate::VDP,
                3,
                u64::from(w & 0xff),
                WriterOrigin::Dma { beat }
            ),
            "CRAM lo beat {i}"
        );
    }

    let cpu_hi = covered(&session, cram, 0x20);
    assert_eq!(
        (cpu_hi.source, cpu_hi.lanes, cpu_hi.value, cpu_hi.origin),
        (
            M68K,
            3,
            0x0e,
            WriterOrigin::Instruction { pc: cpu_write_pc }
        )
    );
    let cpu_lo = covered(&session, cram, 0x21);
    assert_eq!(
        (cpu_lo.source, cpu_lo.lanes, cpu_lo.value, cpu_lo.origin),
        (
            M68K,
            3,
            0x0e,
            WriterOrigin::Instruction { pc: cpu_write_pc }
        )
    );
}

#[test]
fn aborted_fill_emits_incomplete_dma_end_and_clears_active_snapshot() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8154, true); // reg1: display + DMA enable
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true); // reg15 inc 2
    fixture::write(&mut rom, 0xc0_0004, 0x9304, true); // reg19 length lo = 4
    fixture::write(&mut rom, 0xc0_0004, 0x9400, true); // reg20 length hi = 0
    fixture::write(&mut rom, 0xc0_0004, 0x9780, true); // reg23 type 10 (fill)
    fixture::write(&mut rom, 0xc0_0004, 0x4200, true); // VRAM write word 1 -> AwaitFillWord
    fixture::write(&mut rom, 0xc0_0004, 0x0080, true);
    fixture::write(&mut rom, 0xc0_0004, 0x4000, true); // abort via non-DMA command pair -> Idle
    fixture::write(&mut rom, 0xc0_0004, 0x0000, true);
    fixture::emit(&mut rom, &[0x60fe]);

    let mut session = new_session(&rom, 1);
    session.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);

    let view = session.dma_fifo_view().unwrap();
    assert_eq!(view.snapshot.active_kind, None);
    assert_eq!(view.transfers.len(), 1, "transfers: {:?}", view.transfers);
    let rec = &view.transfers[0];
    assert_eq!(rec.seq, 0);
    assert_eq!(rec.kind, DmaKind::Fill);
    assert!(!rec.completed);
    assert!(rec.ended_at.is_some());
}

#[test]
fn fill_and_copy_attribute_generated_beats_to_dma() {
    // Fill: trigger word at 0x200 from the CPU, beats 0..4 after it.
    let mut session = new_session(&fill_rom(), 1);
    let vram = space(&session, "VRAM");
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let view = session.dma_fifo_view().unwrap();
    let fill: Vec<_> = view
        .transfers
        .iter()
        .filter(|t| t.kind == DmaKind::Fill)
        .collect();
    assert_eq!(fill.len(), 1, "transfers: {:?}", view.transfers);
    assert_eq!(fill[0].beats_done, 4);
    assert!(fill[0].completed);
    assert_eq!(fill[0].dest_address, 0x200);
    // Trigger word low byte is the CPU's (pc of the data write at 0x138:
    // seven 8-byte writes precede it starting at 0x100).
    let trigger = covered(&session, vram, 0x200);
    assert_eq!(trigger.origin, WriterOrigin::Instruction { pc: 0x138 });
    // First generated beat: high byte 0xAB at 0x202^1.
    let beat0 = covered(&session, vram, 0x203);
    assert_eq!(
        (beat0.source, beat0.value, beat0.origin),
        (crate::VDP, 0xab, WriterOrigin::Dma { beat: 0 })
    );
    let beat3 = covered(&session, vram, 0x209);
    assert_eq!(beat3.origin, WriterOrigin::Dma { beat: 3 });

    // Copy: four bytes 0x300..0x304 -> 0x400..0x404 (swapped lanes).
    let mut session = new_session(&copy_rom(), 2);
    let vram = space(&session, "VRAM");
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let view = session.dma_fifo_view().unwrap();
    let copy: Vec<_> = view
        .transfers
        .iter()
        .filter(|t| t.kind == DmaKind::Copy)
        .collect();
    assert_eq!(copy.len(), 1, "transfers: {:?}", view.transfers);
    assert_eq!(copy[0].source, 0x300);
    assert_eq!(copy[0].beats_done, 4);
    assert!(copy[0].completed);
    let first = covered(&session, vram, 0x401);
    assert_eq!(
        (first.source, first.value, first.origin),
        (crate::VDP, 0x11, WriterOrigin::Dma { beat: 0 })
    );
    let last = covered(&session, vram, 0x402);
    assert_eq!(
        (last.source, last.value, last.origin),
        (crate::VDP, 0x44, WriterOrigin::Dma { beat: 3 })
    );
}

#[test]
fn fifo_full_burst_records_waits() {
    let mut session = new_session(&burst_rom(), 1);
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let view = session.dma_fifo_view().unwrap();
    assert!(!view.waits.is_empty(), "expected FIFO-full waits");
    assert!(
        view.waits
            .iter()
            .any(|w| w.wait_ticks > 0 && w.source == M68K),
        "waits: {:?}",
        view.waits.iter().take(4).collect::<Vec<_>>()
    );
}

fn run_to(session: &mut DebugSession, target: Time) {
    session
        .staging
        .debug
        .run(
            &mut session.system,
            target,
            &mut session.staging.recovery,
            &mut session.staging.output,
            None,
            &mut (),
            &mut (),
        )
        .unwrap();
}

#[test]
fn paused_copy_resyncs_after_an_unobserved_interval() {
    let mut session = new_session(&copy_rom(), 1);
    for edge in (64..100_000).step_by(64) {
        run_to(&mut session, Time::md(edge));
        let device = session.system.debug_fifo_view();
        if matches!(
            device.dma_phase,
            top_core::DmaPhase::CopyRead | top_core::DmaPhase::CopyWrite
        ) && device.dma_length < 4
        {
            session.set_dma_fifo_tracking(true).unwrap();
            let paused = session.dma_fifo_view().unwrap();
            assert_eq!(
                paused.snapshot.active_source,
                Some(0x304 - u32::from(device.dma_length))
            );
            assert_eq!(paused.snapshot.active_dest, Some(device.address));
            assert_eq!(paused.transfers[0].seq, u64::MAX);
            run_to(&mut session, Time::md(edge + 1));
            let _ = session.system.run_with_output(
                &mut top_core::Play,
                Time::md(200_000),
                &mut session.staging.recovery,
                &mut session.staging.output,
                &mut (),
                &mut (),
            );
            assert!(session.dma_fifo_view().unwrap().transfers.is_empty());
            run_to(&mut session, Time::md(201_000));
            assert!(session.dma_fifo_view().unwrap().transfers.is_empty());
            return;
        }
    }
    panic!("expected a partially completed copy");
}

#[test]
fn writer_only_dma_does_not_consume_history_sequence_numbers() {
    let mut session = new_session(&bus_dma_rom(), 1);
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let epoch = session.dma_fifo_view().unwrap().epoch;
    session.set_dma_fifo_tracking(false).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert!(matches!(
        covered(&session, space(&session, "VRAM"), 0x100).origin,
        WriterOrigin::Dma { .. }
    ));
    session.set_dma_fifo_tracking(true).unwrap();
    let view = session.dma_fifo_view().unwrap();
    assert!(view.epoch > epoch);
    assert!(view.transfers.is_empty());
}

#[test]
fn entries_predating_tracking_shadow_as_unknown() {
    // Enable tracking at a mid-frame cut where the FIFO holds entries that
    // were pushed before tracking existed; those pop as Unknown, later
    // tracked pushes pop with their instruction PC. During active display
    // the burst keeps the FIFO occupied, so some tried cut must name one.
    let mut saw_both = false;
    for delta in [
        300_000u64, 600_000, 900_000, 1_200_000, 1_500_000, 1_900_000,
    ] {
        let mut session = new_session(&burst_rom(), 1);
        let vram = space(&session, "VRAM");
        run_to(&mut session, Time::md(delta));
        session.set_last_writer_tracking(true).unwrap();
        session.set_dma_fifo_tracking(true).unwrap();
        assert_eq!(
            session.dma_fifo_view().unwrap().snapshot.occupancy,
            session.system.debug_fifo_view().count
        );
        run_to(&mut session, Time::md(delta + 400_000));
        let mut saw_unknown = false;
        let mut saw_instruction = false;
        for offset in (0x1000..0x1400).step_by(2) {
            if let LastWriter::Covered { write, .. } = session.last_writer(vram, offset).unwrap() {
                match write.origin {
                    WriterOrigin::Unknown => saw_unknown = true,
                    WriterOrigin::Instruction { .. } => saw_instruction = true,
                    WriterOrigin::Dma { .. } | WriterOrigin::DebugMutation | WriterOrigin::Echo => {
                    }
                }
            }
        }
        if saw_unknown && saw_instruction {
            saw_both = true;
            break;
        }
    }
    assert!(saw_both, "pre-tracking entries Unknown, tracked entries PC");
}

#[test]
fn speculative_replay_never_duplicates_transfers() {
    // A retained-only session records the bus transfer exactly once.
    let mut retained = new_session(&bus_dma_rom(), 1);
    retained.set_last_writer_tracking(true).unwrap();
    retained.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut retained, &mut audio), RunOutcome::FrameDone);
    let retained_bus = retained
        .dma_fifo_view()
        .unwrap()
        .transfers
        .iter()
        .filter(|t| t.kind == DmaKind::Bus)
        .count();
    assert_eq!(retained_bus, 1);

    // The speculative pass executes the frame (VRAM is written) but must
    // not record it; the following retained frame adds no duplicate.
    let mut session = new_session(&bus_dma_rom(), 2);
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let mut scratch = new_sink();
    assert_eq!(
        session.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: true,
                phase: ExecutionPhase::Speculative,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut scratch,
                effects: &mut Effects,
            },
        ),
        RunOutcome::FrameDone
    );
    assert_eq!(session.vdp().unwrap().vram[0x100], 0x11);
    assert!(
        session.dma_fifo_view().unwrap().transfers.is_empty(),
        "speculative pass must not record transfers"
    );
    let mut audio = new_sink();
    audio.first = session.system.audio_position();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert!(
        session.dma_fifo_view().unwrap().transfers.is_empty(),
        "retained continuation must not duplicate the speculative DMA"
    );
}

#[test]
fn tracking_play_parity_matches_untracked_digests() {
    fn hash(md: &mut System<Md>) -> top_core::StateHash {
        let (mut scratch, mut cache) = md.hash_tools();
        md.state_hash(&mut scratch, &mut cache).unwrap()
    }
    let rom = bus_dma_rom();
    let mut plain = new_session(&rom, 1);
    let mut plain_audio = new_sink();
    assert_eq!(
        run_frame(&mut plain, &mut plain_audio),
        RunOutcome::FrameDone
    );
    assert_eq!(
        run_frame(&mut plain, &mut plain_audio),
        RunOutcome::FrameDone
    );

    let mut tracked = new_session(&rom, 2);
    tracked.set_last_writer_tracking(true).unwrap();
    tracked.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut tracked, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut tracked, &mut audio), RunOutcome::FrameDone);

    assert_eq!(tracked.digests(), plain.digests());
    assert_eq!(hash(&mut tracked.system), hash(&mut plain.system));
    assert_eq!(audio.frames, plain_audio.frames);
}

#[test]
fn integrity_detaches_and_pbc_refuses_dma_fifo_tracking() {
    let mut session = new_session(&bus_dma_rom(), 1);
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    assert_eq!(session.dma_fifo_tracking(), Some(true));
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.dma_fifo_tracking(), None);
    assert_eq!(session.last_writer_tracking(), None);
    assert_eq!(
        session.set_dma_fifo_tracking(true),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.set_last_writer_tracking(true),
        Err(DebugError::Refused)
    );
    assert_eq!(session.dma_fifo_view(), Err(DebugError::Refused));

    let mut pbc = pbc_battery();
    assert_eq!(pbc.dma_fifo_tracking(), None);
    assert_eq!(
        pbc.last_writer(AddressSpace(5), 0),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        pbc.last_writer(AddressSpace(3), 0),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        pbc.set_dma_fifo_tracking(true),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        pbc.set_last_writer_tracking(true),
        Err(DebugError::Unsupported)
    );
}
