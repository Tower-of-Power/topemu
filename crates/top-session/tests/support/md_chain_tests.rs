// SPDX-License-Identifier: MPL-2.0
//! Transfer chains of a synthetic Mega Drive program that stages ROM in Work
//! RAM, sends it to VRAM by DMA and then reuses the buffer.
use super::{fixture, *};
use crate::DebugSession;
use top_host_api::{
    CoreSession, DebugError, MdChainCpu, MdChainEnd, MdChainHopKind, MdChainLayout, MdChainQuery,
    MdChainSpan, MdChainStore, MdProbeExt, MdTransferChains, RunControl, RunOutcome,
};

/// First copy, and the write that reuses its buffer.
const COPY: u32 = 0x100;
const REUSE: u32 = 0x15c;

fn rom() -> Vec<u8> {
    let mut rom = fixture::header();
    // MOVE.L $400.L,$FF1000.L and the next long.
    fixture::emit(&mut rom, &[0x23f9, 0, 0x0400, 0x00ff, 0x1000]);
    fixture::emit(&mut rom, &[0x23f9, 0, 0x0404, 0x00ff, 0x1004]);
    // DMA four words from $FF1000 to VRAM $0100.
    for word in [
        0x8154, 0x8f02, 0x9304, 0x9400, 0x9500, 0x9688, 0x977f, 0x4100, 0x0080,
    ] {
        fixture::write(&mut rom, 0xc0_0004, word, true);
    }
    assert_eq!(rom.len(), REUSE as usize);
    fixture::emit(&mut rom, &[0x23fc, 0x5566, 0x7788, 0x00ff, 0x1000]);
    fixture::emit(&mut rom, &[0x60fe]);
    rom.resize(0x400, 0);
    rom.extend(1..=8);
    rom
}

fn session(rom: &[u8]) -> DebugSession {
    DebugSession::new(fixture::machine(Board::EARLY_NTSC, rom, 1))
}

fn sink() -> Sink {
    Sink {
        first: 0,
        frames: Vec::new(),
    }
}

fn field(session: &mut DebugSession, audio: &mut Sink) {
    let outcome = session.run_frame(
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
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
}

const fn linear(store: MdChainStore, start: u32) -> MdChainSpan {
    MdChainSpan {
        store,
        start,
        layout: MdChainLayout::Linear,
    }
}

fn of(store: MdChainStore) -> MdChainQuery {
    MdChainQuery {
        store: Some(store),
        ..MdChainQuery::default()
    }
}

fn check(view: &MdTransferChains) {
    assert_eq!((view.dropped, view.gaps), (0, 0));
    let [chain] = &view.chains[..] else {
        panic!("{:?}", view.chains);
    };
    let to = MdChainSpan {
        store: MdChainStore::Vram,
        start: 0x101,
        layout: MdChainLayout::Swapped,
    };
    assert_eq!((chain.destination, chain.bytes), (to, 8));
    let [video, copy] = &chain.hops[..] else {
        panic!("{:?}", chain.hops);
    };
    let staging = linear(MdChainStore::WorkRam, 0x1000);
    let program = linear(MdChainStore::Program, 0x400);
    assert_eq!(video.kind, MdChainHopKind::VdpDma);
    assert_eq!((video.source, video.length), (Some(staging), 8));
    assert_eq!(copy.kind, MdChainHopKind::CpuCopy(MdChainCpu::Main));
    assert_eq!((copy.pc, copy.source), (Some(COPY), Some(program)));
    assert_eq!((copy.destination, copy.length), (staging, 8));
    assert!(copy.transfer < video.transfer);
    assert_eq!(chain.end, MdChainEnd::Origin(program));
}

#[test]
fn staged_rom_bytes_chain_to_vram_after_the_buffer_is_reused() {
    let rom = rom();
    let mut plain = session(&rom);
    let mut traced = session(&rom);
    let mut audio = [sink(), sink()];
    let video = of(MdChainStore::Vram);
    assert_eq!(
        traced.md_transfer_chains(&video),
        Err(DebugError::Unavailable)
    );
    traced.md_set_transfer_chains(true).unwrap();
    for _ in 0..2 {
        field(&mut plain, &mut audio[0]);
        field(&mut traced, &mut audio[1]);
        assert_eq!(traced.digests(), plain.digests());
        assert_eq!(traced.state_hash().unwrap(), plain.state_hash().unwrap());
    }
    let view = traced.md_transfer_chains(&video).unwrap();
    assert!(view.running);
    check(&view);

    // The buffer itself now holds a CPU value and the rest of the copy.
    let buffer = MdChainQuery {
        range: Some(0x1000..0x1008),
        min_hops: 0,
        ..of(MdChainStore::WorkRam)
    };
    let staged = traced.md_transfer_chains(&buffer).unwrap();
    let [reused, copied] = &staged.chains[..] else {
        panic!("{:?}", staged.chains);
    };
    assert_eq!((reused.bytes, reused.hops.len()), (4, 0));
    assert!(matches!(
        reused.end,
        MdChainEnd::CpuWrite {
            cpu: MdChainCpu::Main,
            pc: Some(REUSE),
            ..
        }
    ));
    assert_eq!((copied.bytes, copied.hops.len()), (4, 1));
    assert_eq!(copied.hops[0].offset, 4);
    let rest = linear(MdChainStore::Program, 0x404);
    assert_eq!(copied.end, MdChainEnd::Origin(rest));

    traced.md_set_transfer_chains(false).unwrap();
    let frozen = traced.md_transfer_chains(&video).unwrap();
    assert!(!frozen.running);
    check(&frozen);
    field(&mut traced, &mut audio[1]);
    assert_eq!(traced.md_transfer_chains(&video).unwrap(), frozen);
}

#[test]
fn integrity_mode_refuses_the_chains() {
    let mut session = session(&rom());
    session.md_set_transfer_chains(true).unwrap();
    field(&mut session, &mut sink());
    session.set_integrity_mode(true).unwrap();
    let query = MdChainQuery::default();
    assert_eq!(session.md_transfer_chains(&query), Err(DebugError::Refused));
    for enabled in [true, false] {
        assert_eq!(
            session.md_set_transfer_chains(enabled),
            Err(DebugError::Refused)
        );
    }
}
