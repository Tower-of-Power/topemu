// SPDX-License-Identifier: MPL-2.0
//! Synthetic data disc and BIOS that drain the CDC through every strobe.
//!
//! The Sub 68000 plays from LBA 16, lets the decoder store two sectors from
//! ring address 0, stops it and then moves, in order:
//!
//! 1. 64 bytes of ring $0010 to PRG RAM $8000,
//! 2. 32 bytes of ring $0920, across the sector boundary, to 2M Word RAM
//!    $1000,
//! 3. 9 bytes of ring $0010 to wave RAM 4,
//! 4. two host words of ring $0014, which it reads itself to PRG RAM $2000,
//! 5. two host words of ring $0018, which Main reads to Work RAM $0100,
//! 6. 16 bytes of ring $0020 to its 1M Word RAM bank, packed offset $200.
//!
//! It then swaps the banks, and Main moves those 16 bytes on to VRAM $0102 by
//! DMA. The first beat, to VRAM $0100, delivers what the gate latched before.
#![allow(dead_code)] // Not every test uses everything.
extern crate alloc;
use self::alloc::{boxed::Box, vec, vec::Vec};
use top_core::{
    CD_BIOS_LEN, CdBios, CdBiosStatus, CdMedia, CdModel, CdRegion, CdSector, CdTrack, S32xFirmware,
};
use top_host_api::{
    MdCdcFormat, MdCdcProvenance, MdCdcTransferKind as Kind, MdChainEnd, MdChainHopKind,
    MdChainLayout, MdChainQuery, MdChainSpan, MdChainStore, MdOverlays, MdTransferChains,
    evidence::StoreId,
};

/// First sector the Sub reads.
pub const LBA: i32 = 16;
/// Whole fields after power-on that end before the first sector arrives. The
/// seek to [`LBA`] takes at least ten drive frames of 1/75 s.
pub const SEEK_FIELDS: usize = 7;
/// Limit for the whole program, about twice what it needs.
pub const FIELDS: usize = 30;
/// PRG RAM word the Sub sets to [`DONE`] at the end.
pub const FLAG: usize = 0x2010;
pub const DONE: [u8; 2] = [0x60, 0x0d];
/// Rows of the transfer history: kind, LBA, raw offset and length.
pub const ROUTES: [(Kind, i32, u16, u32); 7] = [
    (Kind::PrgDma, LBA, 16, 64),
    (Kind::WordDma, LBA, 2336, 16),
    (Kind::WordDma, LBA + 1, 0, 16),
    (Kind::PcmDma, LBA, 16, 9),
    (Kind::SubHost, LBA, 20, 4),
    (Kind::MainHost, LBA, 24, 4),
    (Kind::WordDma, LBA, 32, 16),
];

const SUB: u16 = 0x100;
const LEAD_OUT: u32 = 200;

fn bcd(value: u32) -> u8 {
    u8::try_from(value / 10 * 16 + value % 10).unwrap()
}

/// ECMA-130 error detection code.
fn edc(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xd801_8001 & 0u32.wrapping_sub(crc & 1))
        })
    })
}

/// Raw Mode 1 sector. Its data depends on the frame and the offset. The one
/// after [`LBA`] has a wrong error detection code.
pub fn raw(lba: i32) -> [u8; 2352] {
    let frame = u32::try_from(lba + 150).unwrap();
    let mut raw = [0; 2352];
    raw[1..11].fill(0xff);
    raw[12] = bcd(frame / 4500);
    raw[13] = bcd(frame / 75 % 60);
    raw[14] = bcd(frame % 75);
    raw[15] = 1;
    for (i, byte) in (16u32..).zip(&mut raw[16..2064]) {
        *byte = u8::try_from((i * 7 + frame * 31) % 251 + 1).unwrap();
    }
    let mut code = edc(&raw[..2064]);
    if lba == LBA + 1 {
        code ^= 1;
    }
    raw[2064..2068].copy_from_slice(&code.to_le_bytes());
    for (i, byte) in (0u32..).zip(&mut raw[2068..]) {
        *byte = u8::try_from((i * 11 + frame) % 250 + 1).unwrap();
    }
    raw
}

pub fn disc() -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let sectors: Vec<_> = (0..LEAD_OUT)
        .map(|frame| CdSector {
            raw: raw(i32::try_from(frame).unwrap() - 150),
            subcode: [0; 96],
        })
        .collect();
    CdMedia::new(Box::new([track]), LEAD_OUT)
        .unwrap()
        .with_sectors(sectors.into())
        .unwrap()
        .with_fingerprint([0x19; 32])
}

/// `MOVE.W #value,$FF8xxx.L`.
fn gate(code: &mut Vec<u16>, register: u16, value: u16) {
    code.extend([0x33fc, value, 0x00ff, register]);
}

/// Wait until `bit` of the byte at `$FF8xxx` is set or clear.
fn wait(code: &mut Vec<u16>, register: u16, bit: u16, set: bool) {
    let branch = if set { 0x67f6 } else { 0x66f6 };
    code.extend([0x0839, bit, 0x00ff, register, branch]);
}

/// Arm a transfer of `len` bytes from ring address `from`. DMA addresses are
/// in units of eight bytes.
fn arm(code: &mut Vec<u16>, destination: u16, address: u16, from: u16, len: u16) {
    gate(code, 0x8004, (destination << 8) | 1);
    gate(code, 0x800a, address);
    let [count_hi, count_lo] = (len - 1).to_be_bytes();
    let [from_hi, from_lo] = from.to_be_bytes();
    for value in [2, count_lo, count_hi, from_lo, from_hi, 0] {
        gate(code, 0x8006, value.into());
    }
}

/// Sub program and the offset of its first transfer.
fn sub() -> (Vec<u16>, usize) {
    let mut code = Vec::new();
    gate(&mut code, 0x8036, 4); // HOCK
    gate(&mut code, 0x8004, 10); // select CTRL0
    gate(&mut code, 0x8006, 0x84); // DECEN and WRRQ
    // Play 00:02:16. The last nibble is the checksum.
    for (register, value) in (0x8042..)
        .step_by(2)
        .zip([0x0300_u16, 0x0000, 0x0002, 0x0106, 0x0003])
    {
        gate(&mut code, register, value);
    }
    for _ in 0..2 {
        gate(&mut code, 0x8004, 1); // select IFSTAT
        // BTST #5,$FF8007 / BNE to the select: DECI is active low.
        code.extend([0x0839, 5, 0x00ff, 0x8007, 0x66ee]);
        gate(&mut code, 0x8004, 15);
        code.extend([0x4a39, 0x00ff, 0x8007]); // STAT3 releases DECI
    }
    gate(&mut code, 0x8004, 10);
    gate(&mut code, 0x8006, 0);
    wait(&mut code, 0x8003, 1, true); // Main gave the 2M Word RAM away
    let drain = code.len();
    arm(&mut code, 5, 0x1000, 0x10, 64);
    wait(&mut code, 0x8004, 7, true);
    arm(&mut code, 7, 0x200, 2336, 32);
    wait(&mut code, 0x8004, 7, true);
    arm(&mut code, 4, 1, 0x10, 9);
    wait(&mut code, 0x8004, 7, true);
    arm(&mut code, 3, 0, 0x14, 4);
    for to in [0x2000, 0x2002] {
        wait(&mut code, 0x8004, 6, true);
        code.extend([0x33f9, 0x00ff, 0x8008, 0, to]);
    }
    arm(&mut code, 2, 0, 0x18, 4);
    wait(&mut code, 0x8004, 7, true);
    wait(&mut code, 0x8004, 6, false); // Main took the last word
    code.extend([0x13fc, 4, 0x00ff, 0x8003]); // split, Sub owns bank 1
    arm(&mut code, 7, 0x40, 0x20, 16);
    wait(&mut code, 0x8004, 7, true);
    code.extend([0x13fc, 5, 0x00ff, 0x8003]); // Main owns bank 1
    wait(&mut code, 0x800e, 0, true); // Main copied it to VRAM
    code.extend([0x33fc, u16::from_be_bytes(DONE), 0, 0x2010]);
    code.extend([0x4e72, 0x2700]);
    (code, drain)
}

/// Sub PC before the first transfer.
pub fn drain_pc() -> u32 {
    u32::from(SUB) + u32::try_from(sub().1 * 2).unwrap()
}

pub fn bios() -> CdBios {
    let mut main = vec![0x13fc, 2, 0x00a1, 0x2001]; // hold the Sub
    let upload = (0u16..)
        .step_by(2)
        .zip([7, 0xfff0, 0, SUB])
        .chain((SUB..).step_by(2).zip(sub().0));
    for (address, word) in upload {
        main.extend([0x33fc, word, 2, address]);
    }
    main.extend([
        0x13fc, 1, 0x00a1, 0x2001, // release it
        0x13fc, 2, 0x00a1, 0x2003, // DMNA
        0x207c, 0x00ff, 0x0100, // MOVEA.L #$FF0100,A0
    ]);
    for _ in 0..2 {
        main.extend([
            0x1039, 0x00a1, 0x2004, // MOVE.B $A12004,D0
            0x0200, 0x0047, 0x0c00, 0x0042, 0x66f0, // until DSR with DD = 2
            0x30f9, 0x00a1, 0x2008, // MOVE.W $A12008,(A0)+
        ]);
    }
    main.extend([
        0x1039, 0x00a1, 0x2003, // MOVE.B $A12003,D0
        0x0200, 5, 0x0c00, 5, 0x66f0, // until split with bank 1 here
    ]);
    // DMA nine words from $200200 to VRAM $0100.
    for word in [
        0x8154, 0x8f02, 0x9309, 0x9400, 0x9500, 0x9601, 0x9710, 0x4100, 0x0080,
    ] {
        main.extend([0x33fc, word, 0x00c0, 4]);
    }
    main.extend([
        0x3039, 0x00c0, 4, 0x0240, 0x0200, 0x67f4, // until the FIFO is empty
        0x13fc, 1, 0x00a1, 0x200e, // tell the Sub
        0x4e72, 0x2700,
    ]);
    let mut bios = vec![0; CD_BIOS_LEN];
    bios[..8].copy_from_slice(&0x00ff_fff0_0000_0200_u64.to_be_bytes());
    for (pair, word) in bios[0x200..].chunks_exact_mut(2).zip(main) {
        pair.copy_from_slice(&word.to_be_bytes());
    }
    CdBios::new(
        bios.into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap()
}

/// 32X boot ROMs that put both SH-2s to sleep. They run from power-on and the
/// program does not use them. Their stores would fill the overlay journal, and
/// a loop would take most of the time of the test.
pub fn adapter() -> S32xFirmware {
    // Reset PC and SP, then SLEEP, BRA back to it and NOP.
    let boot = [0, 0, 0, 8, 6, 3, 0xff, 0, 0, 0x1b, 0xaf, 0xfd, 0, 9];
    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    master[..boot.len()].copy_from_slice(&boot);
    slave[..boot.len()].copy_from_slice(&boot);
    S32xFirmware {
        overlay: Box::new([0; 256]),
        master,
        slave,
    }
}

/// Bytes `len` from `offset` of the sector at `lba`.
pub fn payload(lba: i32, offset: u16, len: u32) -> Vec<u8> {
    let start = usize::from(offset);
    raw(lba)[start..start + usize::try_from(len).unwrap()].to_vec()
}

/// The two sectors and seven transfers, against the disc and the memory the
/// program left.
pub fn check_routes(view: &MdCdcProvenance, prg: &[u8], work: &[u8], pcm: Option<&[u8]>) {
    assert_eq!((view.dropped, view.gaps), (0, 0));
    assert_eq!((view.sectors_evicted, view.transfers_evicted), (0, 0));
    for (row, (lba, ring)) in view.sectors.iter().zip([(LBA, 0), (LBA + 1, 2352)]) {
        assert_eq!((row.lba, row.ring), (lba, ring));
        assert_eq!((row.start, row.bytes), (0, 2352));
        let block = row.block.expect("a finished block");
        assert_eq!(block.format(), MdCdcFormat::Mode1);
        assert_eq!(block.header[..], raw(lba)[12..16]);
        assert_eq!(block.error_free(), lba == LBA);
        assert!(row.first.edge < row.last.edge && row.last.edge <= block.at.edge);
    }
    assert!(view.sectors.len() >= 2);
    let rows: Vec<_> = view
        .transfers
        .iter()
        .map(|row| {
            let source = row.source.expect("a known source");
            assert_eq!(
                view.sectors[usize::try_from(source.sector).unwrap()].lba,
                source.lba
            );
            let ring = u32::try_from(source.lba - LBA).unwrap() * 2352 + u32::from(source.offset);
            assert_eq!(row.ring.map(u32::from), Some(ring));
            (row.kind, source.lba, source.offset, row.bytes)
        })
        .collect();
    assert_eq!(rows, ROUTES);
    let destinations: Vec<_> = view
        .transfers
        .iter()
        .map(|row| {
            row.destination
                .map(|to| (to.store.0, to.start, to.interleaved))
        })
        .collect();
    assert_eq!(
        destinations,
        [
            Some((10, 0x8000, false)),
            Some((14, 0x1000, false)),
            Some((14, 0x1010, false)),
            Some((12, 4, false)),
            None,
            None,
            Some((14, 0x402, true)),
        ]
    );
    let requests: Vec<_> = view
        .transfers
        .iter()
        .map(|row| row.request.map(|request| (request.id, request.length)))
        .collect();
    assert_eq!(
        requests,
        [(1, 64), (2, 32), (2, 32), (3, 9), (4, 4), (5, 4), (6, 16)].map(Some)
    );
    assert_eq!(prg[0x8000..0x8040], payload(LBA, 16, 64));
    assert_eq!(prg[0x2000..0x2004], payload(LBA, 20, 4));
    assert_eq!(work[0x100..0x104], payload(LBA, 24, 4));
    if let Some(pcm) = pcm {
        assert_eq!(pcm[4..13], payload(LBA, 16, 9));
    }
}

/// Every chain into VRAM.
pub fn vram_chains() -> MdChainQuery {
    MdChainQuery {
        store: Some(MdChainStore::Vram),
        ..MdChainQuery::default()
    }
}

/// The chains of [`vram_chains`]: two bytes of the first DMA beat, whose
/// source nothing observed, and 16 from the disc through Word RAM.
pub fn check_chains(view: &MdTransferChains) {
    assert_eq!((view.dropped, view.gaps, view.transfers_evicted), (0, 0, 0));
    let vram = |start| MdChainSpan {
        store: MdChainStore::Vram,
        start,
        layout: MdChainLayout::Swapped,
    };
    let [stale, disc] = &view.chains[..] else {
        panic!("{:?}", view.chains);
    };
    assert_eq!((stale.destination, stale.bytes), (vram(0x101), 2));
    assert_eq!(stale.hops.len(), 1);
    assert_eq!(stale.hops[0].source, None);
    assert_eq!(stale.end, MdChainEnd::Unresolved);

    assert_eq!((disc.destination, disc.bytes), (vram(0x103), 16));
    let [video, gate] = &disc.hops[..] else {
        panic!("{:?}", disc.hops);
    };
    let bank = MdChainSpan {
        store: MdChainStore::WordRam,
        start: 0x402,
        layout: MdChainLayout::Interleaved,
    };
    assert_eq!(video.kind, MdChainHopKind::VdpDma);
    assert_eq!((video.source, video.length), (Some(bank), 16));
    assert_eq!(gate.kind, MdChainHopKind::CdcDma);
    assert_eq!((gate.destination, gate.length), (bank, 16));
    assert!(gate.transfer < video.transfer);
    let MdChainEnd::Disc(source) = disc.end else {
        panic!("{:?}", disc.end);
    };
    assert_eq!((source.lba, source.offset), (LBA, 32));
}

/// Every PRG and Word RAM byte belongs to a live generation that holds the
/// disc byte the transfer names.
pub fn check_generations(view: &MdCdcProvenance, overlays: &MdOverlays) {
    assert_eq!(view.overlays, Some(overlays.segment));
    for row in &view.transfers {
        let to = row.destination.filter(|to| to.store != StoreId(12));
        let mut covered = 0;
        for part in view
            .generations
            .iter()
            .filter(|part| part.transfer == row.seq)
        {
            let to = to.expect("only PRG and Word RAM hold generations");
            let image = overlays
                .images
                .iter()
                .find(|image| image.generation.occurrence == part.generation)
                .expect("a listed installation");
            assert_eq!(part.offset, covered);
            assert_eq!(part.span.store, to.store);
            assert_eq!(part.span.start, u64::from(to.offset(part.offset)));
            let len = u32::try_from(part.span.end - part.span.start).unwrap();
            let at = usize::try_from(part.span.start - image.span.start).unwrap();
            let source = row.source.unwrap();
            let offset = source.offset + u16::try_from(part.offset).unwrap();
            assert_eq!(
                image.bytes[at..at + usize::try_from(len).unwrap()],
                payload(source.lba, offset, len)
            );
            assert_eq!(part.active, len);
            covered += len;
        }
        assert_eq!(covered, if to.is_some() { row.bytes } else { 0 });
    }
}
