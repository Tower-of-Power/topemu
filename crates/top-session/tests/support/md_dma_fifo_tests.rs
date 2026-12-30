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
    capture(&mut session, 16);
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
    assert!(history(&session).records.is_empty());
    assert!(
        session.dma_fifo_view().unwrap().transfers.is_empty(),
        "speculative pass must not record transfers"
    );
    let mut audio = new_sink();
    audio.first = session.system.audio_position();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    assert!(history(&session).records.is_empty());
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
    capture(&mut tracked, 16);
    tracked.set_last_writer_tracking(true).unwrap();
    tracked.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut tracked, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(&mut tracked, &mut audio), RunOutcome::FrameDone);

    assert_eq!(tracked.digests(), plain.digests());
    assert_eq!(hash(&mut tracked.system), hash(&mut plain.system));
    assert_eq!(audio.frames, plain_audio.frames);
    let before = history(&tracked);
    assert_eq!(before.records.len(), 8);
    let slot = tracked.save_slot("dma").unwrap();
    assert_eq!(slot, plain.save_slot("dma").unwrap());
    tracked.load_slot(&slot).unwrap();
    let after = history(&tracked);
    assert!(after.segment > before.segment);
    assert!(after.records.is_empty());
}

#[test]
fn integrity_detaches_and_pbc_refuses_dma_fifo_tracking() {
    let mut session = new_session(&bus_dma_rom(), 1);
    session.set_last_writer_tracking(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    assert_eq!(session.dma_fifo_tracking(), Some(true));
    capture(&mut session, 16);
    session.set_integrity_mode(true).unwrap();
    assert_eq!(
        session.md_ext().unwrap().md_dma_provenance(),
        Err(DebugError::Refused)
    );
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
    assert!(pbc.transfer_provenance().is_none());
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

fn capture(session: &mut DebugSession, capacity: usize) {
    session
        .transfer_provenance_mut()
        .unwrap()
        .set_config(Some(top_host_api::provenance::ProvenanceConfig {
            capacity,
        }))
        .unwrap();
}

fn history(session: &DebugSession) -> top_host_api::MdDmaProvenance {
    session.md_ext().unwrap().md_dma_provenance().unwrap()
}

fn dma_command(rom: &mut Vec<u8>, source: u32, dest: [u16; 2]) {
    let [lo, mid, hi, _] = (source >> 1).to_le_bytes();
    for word in [
        0x8154,
        0x8f02,
        0x9302,
        0x9400,
        0x9500 | u16::from(lo),
        0x9600 | u16::from(mid),
        0x9700 | u16::from(hi),
        dest[0],
        dest[1],
    ] {
        fixture::write(rom, 0xc0_0004, word, true);
    }
    fixture::emit(rom, &[0x60fe]);
}

#[test]
fn dma_history_matches_rom_lanes_writer_order_and_exclusive_cuts() {
    use top_host_api::{DmaDestSpace, MdDmaLane, Rule, RuleSelector, evidence::StoreId};

    let rom = bus_dma_rom();
    let mut direct = new_session(&rom, 1);
    let mut split = new_session(&rom, 2);
    capture(&mut direct, 16);
    capture(&mut split, 16);
    direct.set_last_writer_tracking(true).unwrap();
    let mut audio = new_sink();
    assert_eq!(run_frame(&mut direct, &mut audio), RunOutcome::FrameDone);
    let expected = history(&direct);
    assert_eq!(expected.records.len(), 8);
    let vram = space(&direct, "VRAM");
    let shared = direct.transfer_provenance().unwrap().view().unwrap();
    for (i, row) in (0_u64..).zip(&expected.records) {
        let transfer = row.transfer;
        assert_eq!(row.kind, DmaKind::Bus);
        assert_eq!(row.target, DmaDestSpace::Vram);
        assert_eq!(
            (row.destination_start, row.length_beats, row.increment),
            (0x100, 4, 2)
        );
        assert_eq!(row.source_start, Some(0x400));
        assert_eq!(u64::from(row.beat), i / 2);
        assert_eq!(
            row.lane,
            if i & 1 == 0 {
                MdDmaLane::High
            } else {
                MdDmaLane::Low
            }
        );
        assert_eq!(transfer.seq, i);
        assert_eq!(transfer.context.pc, Some(0x140));
        assert_eq!(transfer.context.channel, Some(row.beat));
        assert!(row.started_at.edge < row.bus_time.unwrap().edge);
        assert!(row.bus_time.unwrap().edge <= transfer.at.edge);
        let source = transfer.source.unwrap().span;
        assert_eq!((source.store, source.start), (StoreId(2), 0x400 + i));
        let span = transfer.destination.span;
        assert_eq!((span.store, span.start), (StoreId(5), (0x100 + i) ^ 1));
        assert_eq!(
            shared.latest_writer(span, None, None).unwrap(),
            Some(&transfer)
        );
        assert_eq!(covered(&direct, vram, span.start).at, transfer.at);
    }

    // Stop on the first instruction after the command. Depending on the
    // bus hold, some words may still be queued when the CPU resumes.
    let rule = split
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0x148 },
        })
        .unwrap();
    let mut pcm = new_sink();
    assert!(matches!(
        run_frame(&mut split, &mut pcm),
        RunOutcome::Stopped(_)
    ));
    let cut = split.cut();
    let count = expected
        .records
        .partition_point(|r| r.transfer.at.edge < cut.edge);
    assert_eq!(history(&split).records, expected.records[..count]);
    split.clear_rule(rule).unwrap();
    assert_eq!(run_frame(&mut split, &mut pcm), RunOutcome::FrameDone);
    assert_eq!(history(&split), expected);
    assert_eq!(pcm.frames, audio.frames);
    assert_eq!(split.state_hash().unwrap(), direct.state_hash().unwrap());
}

#[test]
fn dma_bus_counter_carries_at_64k_and_wraps_within_the_same_128k_bank() {
    for (start, next, wraps) in [(0x2_fffe, 0x3_0000, false), (0x3_fffe, 0x2_0000, true)] {
        let mut rom = fixture::header();
        dma_command(&mut rom, start, [0x4100, 0x0080]);
        rom.resize(0x4_0000, 0);
        let mut session = new_session(&rom, 1);
        capture(&mut session, 16);
        run_to(&mut session, Time::md(100_000));
        let rows = history(&session).records;
        assert_eq!(rows.len(), 4);
        for row in &rows[..2] {
            assert!(row.rollover_64k);
            assert_eq!(row.rollover_128k, wraps);
            assert_eq!(row.source_address, Some(start));
        }
        assert_eq!(rows[2].source_address, Some(next));
        assert_eq!(rows[2].transfer.source.unwrap().span.start, u64::from(next));
        assert!(!rows[2].rollover_64k);
        assert!(!rows[2].rollover_128k);
    }
}

#[test]
fn dma_banked_program_uses_the_mapper_at_the_sample() {
    let mut rom = fixture::header();
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom.extend_from_slice(b"SEGA SSF        ");
    rom.resize(0x200, 0);
    fixture::write(&mut rom, 0xa1_30f3, 3, false);
    dma_command(&mut rom, 0x8_0020, [0x4100, 0x0080]);
    rom.resize(0x50_0000, 0);
    let mut session = new_session(&rom, 1);
    capture(&mut session, 16);
    run_to(&mut session, Time::md(100_000));
    let row = history(&session).records[0];
    assert_eq!(row.bank, Some(3));
    let source = row.transfer.source.unwrap();
    assert_eq!(source.logical, Some(0x8_0020));
    assert_eq!(source.span.start, 0x18_0020);
}

#[test]
fn dma_work_ram_words_reach_colour_and_scroll_ram_and_skip_unpopulated_words() {
    use top_host_api::{DmaDestSpace, evidence::StoreId};
    for (command, target, store, offset, count) in [
        ([0xc010, 0x0080], DmaDestSpace::Cram, StoreId(6), 0x10, 4),
        ([0x4010, 0x0090], DmaDestSpace::Vsram, StoreId(7), 0x10, 4),
        ([0x404e, 0x0090], DmaDestSpace::Vsram, StoreId(7), 0x4e, 2),
    ] {
        let mut rom = fixture::header();
        fixture::write(&mut rom, 0xff_0020, 0x02ee, true);
        dma_command(&mut rom, 0xff_0020, command);
        let mut session = new_session(&rom, 1);
        capture(&mut session, 16);
        run_to(&mut session, Time::md(100_000));
        let rows = history(&session).records;
        assert_eq!(rows.len(), count);
        assert_eq!(
            rows[0].transfer.context.event,
            rows[1].transfer.context.event
        );
        for (i, row) in (0_u64..).zip(rows) {
            assert_eq!((row.target, row.lanes), (target, 3));
            let src = row.transfer.source.unwrap().span;
            assert_eq!((src.store, src.start), (StoreId(3), 0x20 + i));
            let dst = row.transfer.destination.span;
            assert_eq!((dst.store, dst.start), (store, offset + i));
        }
    }
}

#[test]
fn dma_fill_and_copy_preserve_trigger_and_copy_source_writers() {
    use top_host_api::provenance::TransferKind;
    let mut fill = new_session(&fill_rom(), 1);
    capture(&mut fill, 16);
    run_to(&mut fill, Time::md(100_000));
    let rows = history(&fill).records;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].transfer.destination.span.start, 0x203);
    assert_eq!(rows[0].transfer.kind, TransferKind::DmaFill);
    assert_eq!(rows[0].kind, DmaKind::Fill);
    assert_eq!(rows[0].transfer.source, None);
    assert_eq!(rows[0].bus_time, None);
    let shared = fill.transfer_provenance().unwrap().view().unwrap();
    assert_eq!(shared.records()[0].kind, TransferKind::CpuWrite);
    assert_eq!(shared.records()[0].context.pc, Some(0x138));

    let mut copy = new_session(&copy_rom(), 2);
    capture(&mut copy, 16);
    run_to(&mut copy, Time::md(100_000));
    let rows = history(&copy).records;
    assert_eq!(rows.len(), 4);
    let shared = copy.transfer_provenance().unwrap().view().unwrap();
    for (i, row) in (0_u64..).zip(rows) {
        assert_eq!(row.kind, DmaKind::Copy);
        assert_eq!(row.increment, 1);
        assert!(row.bus_time.unwrap().edge < row.transfer.at.edge);
        assert_eq!(row.transfer.source.unwrap().span.start, (0x300 + i) ^ 1);
        assert_eq!(row.transfer.destination.span.start, (0x400 + i) ^ 1);
        let chain = shared
            .trace_chain(row.transfer.destination.span, None, 4)
            .unwrap();
        assert_eq!(chain.hops.len(), 2);
        assert_eq!(chain.hops[0].record, row.transfer);
        assert_eq!(chain.hops[1].record.kind, TransferKind::CpuWrite);
    }
}

#[test]
fn dma_ring_splits_at_every_commit_and_survives_other_collectors_detaching() {
    let rom = bus_dma_rom();
    let mut direct = new_session(&rom, 1);
    let mut split = new_session(&rom, 2);
    capture(&mut direct, 16);
    capture(&mut split, 3);
    split.set_dma_fifo_tracking(true).unwrap();
    split.set_last_writer_tracking(true).unwrap();
    split.set_dma_fifo_tracking(false).unwrap();
    split.set_last_writer_tracking(false).unwrap();
    let end = Time::md(100_000);
    run_to(&mut direct, end);
    let rows = history(&direct).records;
    assert_eq!(rows.len(), 8);
    for (i, row) in rows.iter().enumerate() {
        run_to(&mut split, row.transfer.at);
        let page = history(&split);
        let first = i.saturating_sub(3);
        assert_eq!(page.records, rows[first..i]);
        assert_eq!(page.counters.evicted, first as u64);
    }
    run_to(&mut split, end);
    let page = history(&split);
    assert_eq!(page.records, rows[5..]);
    assert_eq!(page.counters.evicted, 5);
    split.transfer_provenance_mut().unwrap().clear().unwrap();
    let cleared = history(&split);
    assert!(cleared.segment > page.segment);
    assert!(cleared.records.is_empty());
    split
        .transfer_provenance_mut()
        .unwrap()
        .set_config(None)
        .unwrap();
    assert_eq!(
        split.md_ext().unwrap().md_dma_provenance(),
        Err(DebugError::Unavailable)
    );
}

fn asset_rom(staged: bool, command: [u16; 2]) -> Vec<u8> {
    let mut rom = fixture::header();
    if staged {
        // Write the first word through a mirror. DMA uses the canonical alias.
        fixture::write(&mut rom, 0xe0_0020, 0x1234, true);
        fixture::write(&mut rom, 0xff_0022, 0xabcd, true);
    }
    for word in [
        0x8154, 0x824f, 0x831a, 0x840a, 0x8541, 0x8b03, 0x8c87, 0x8d64, 0x9000,
    ] {
        fixture::write(&mut rom, 0xc0_0004, word, true);
    }
    dma_command(&mut rom, if staged { 0xff_0020 } else { 0x400 }, command);
    rom.resize(0x404, 0);
    rom[0x400..].copy_from_slice(&[0x12, 0x34, 0xab, 0xcd]);
    rom
}

#[test]
fn dma_assets_match_direct_and_staged_bytes_and_link_each_writer() {
    use top_host_api::{MdVdpAsset as Asset, evidence::StoreId};

    for (command, base) in [
        ([0xc010, 0x0080], 0x10),
        ([0x4010, 0x0090], 0x10),
        ([0x6000, 0x0080], 0x2000),
        ([0x4000, 0x0081], 0x4000),
        ([0x6000, 0x0081], 0x6000),
        ([0x4000, 0x0082], 0x8000),
        ([0x5000, 0x0082], 0x9000),
        ([0x6000, 0x0082], 0xa000),
    ] {
        for staged in [false, true] {
            let mut session = new_session(&asset_rom(staged, command), 1);
            capture(&mut session, 16);
            run_to(&mut session, Time::md(100_000));
            let page = history(&session);
            assert_eq!(page.records.len(), 4);
            let shared = session.transfer_provenance().unwrap().view().unwrap();
            for (i, row) in (0_u32..).zip(page.records) {
                let index = i / 2;
                let expected = match command {
                    [0xc010, _] => Asset::Palette { entry: 8 + index },
                    [_, 0x0090] => Asset::VerticalScroll { word: 8 + index },
                    _ => Asset::Vram {
                        plane_a: (base == 0x2000).then_some(index),
                        plane_b: (base == 0x4000).then_some(index),
                        window: (base == 0x6000).then_some(index),
                        sprite: (base == 0x8000).then_some(0),
                        hscroll_word: (base == 0x9000).then_some(index),
                        tile: Some(base / 64),
                        tile_bytes: 64,
                        wide: false,
                        h40: true,
                        planes_known: true,
                    },
                };
                assert_eq!(row.asset, expected, "base {base:x} lane {i}");
                let source = row.transfer.source.unwrap();
                if staged {
                    assert_eq!(source.span.store, StoreId(3));
                    assert_eq!(source.span.start, u64::from(0x20 + i));
                    assert_eq!(source.logical, Some(u64::from(0xff_0020 + i)));
                    assert_eq!(row.staging.unwrap().writer_seq, Some(u64::from(i)));
                    let chain = shared
                        .trace_chain(row.transfer.destination.span, None, 4)
                        .unwrap();
                    assert_eq!(chain.hops.len(), 2);
                    let writer = chain.hops[1].record;
                    assert_eq!(writer.destination.span, source.span);
                    assert_eq!(writer.context.pc, Some(u64::from(0x100 + index * 8)));
                    assert_eq!(writer.seq, u64::from(i));
                } else {
                    assert_eq!(source.span.store, StoreId(2));
                    assert_eq!(source.span.start, u64::from(0x400 + i));
                    assert_eq!(row.staging, None);
                }
            }
        }
    }
}

#[test]
fn staged_assets_replay_across_the_read_and_report_evicted_writers() {
    use top_host_api::provenance::ChainStopReason;

    let rom = asset_rom(true, [0x6000, 0x0081]);
    let mut direct = new_session(&rom, 1);
    let mut split = new_session(&rom, 2);
    let mut small = new_session(&rom, 3);
    capture(&mut direct, 16);
    capture(&mut split, 16);
    capture(&mut small, 5);
    split.set_last_writer_tracking(true).unwrap();
    let end = Time::md(100_000);
    run_to(&mut direct, end);
    let expected = history(&direct);
    run_to(&mut split, expected.records[0].bus_time.unwrap());
    assert!(history(&split).records.is_empty());
    run_to(&mut split, expected.records[1].transfer.at);
    assert_eq!(history(&split).records, expected.records[..1]);
    run_to(&mut split, end);
    assert_eq!(history(&split), expected);
    run_to(&mut small, end);
    let page = history(&small);
    assert_eq!(page.counters.evicted, 3);
    let shared = small.transfer_provenance().unwrap().view().unwrap();
    for (i, row) in page.records.iter().enumerate() {
        assert_eq!(row.asset, expected.records[i].asset);
        assert_eq!(row.staging.unwrap().writer_seq, (i == 3).then_some(3));
        let chain = shared
            .trace_chain(row.transfer.destination.span, None, 4)
            .unwrap();
        if i < 3 {
            assert_eq!(chain.stop, ChainStopReason::TruncatedByLoss);
        } else {
            assert_eq!(chain.hops[1].record.seq, 3);
        }
    }
}
