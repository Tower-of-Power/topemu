// SPDX-License-Identifier: MPL-2.0
//! U-0725 CD data-speed qualification harness against real verified BIOS images.
//!
//! Generates a synthetic 4,129-sector consecutively numbered ISO 9660 disc in
//! memory (no game or BIOS bytes in the repo), boots it through the supplied
//! real BIOS at each unpaced and flow-controlled speed,
//! verifies every published/consumed LBA and final RAM byte digest across
//! ring wraps and phase sweeps, checks host-throttling invariance, and checks
//! audio-only CD-DA PCM invariance across all speeds.

use std::ffi::OsString;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::sync::Arc;

use top_content::firmware::ngcd::{Request, Resolved, Revision, Selection, Strap, load};
use top_core::av::audio_digest;
use top_core::ngcd::{
    Board, CARD_LEN, CdSpeed, Disc, Input, Ngcd, NgcdOptions, NgcdTimebase as Grid, ProtectionMode,
    ProtectionRules,
};
use top_core::{
    Apply, CdMedia, CdTrack, CycleKind, Event, Flow, Frame, FrameSource, Inspect, MediaFault,
    Observer, Play, ProbeEvent, Rewind, RunOutcome, SectorKind, System, TableKind, Time,
};

use super::Audio;

const BLOCK: usize = 2048;
const BLOCK_U32: u32 = 2048;
const PROGRAM_ORIGIN: u32 = 150;
const PVD: u32 = 16;
const ROOT: u32 = 20;
const IPL: u32 = 21;
const ABS_LBA: u32 = 22;
const BIB_LBA: u32 = 23;
const CPY_LBA: u32 = 24;
const TITLE_LBA: u32 = 25;
const PRG_LBA: u32 = 29;
const FIX_LBA: u32 = 30;
const FIX_SECTORS: u32 = 16;
const Z80_LBA: u32 = FIX_LBA + FIX_SECTORS;
const Z80_SECTORS: u32 = 16;
const PCM0_LBA: u32 = Z80_LBA + Z80_SECTORS;
const PCM0_SECTORS: u32 = 256;
const PCM1_LBA: u32 = PCM0_LBA + PCM0_SECTORS;
const PCM1_SECTORS: u32 = 256;
const SPR0A_LBA: u32 = PCM1_LBA + PCM1_SECTORS;
const SPR_BANK_SECTORS: u32 = 512;
const SPR1A_LBA: u32 = SPR0A_LBA + SPR_BANK_SECTORS;
const SPR2A_LBA: u32 = SPR1A_LBA + SPR_BANK_SECTORS;
const SPR3A_LBA: u32 = SPR2A_LBA + SPR_BANK_SECTORS;
const SPR0B_LBA: u32 = SPR3A_LBA + SPR_BANK_SECTORS;
const SPR1B_LBA: u32 = SPR0B_LBA + SPR_BANK_SECTORS;
const SPR2B_LBA: u32 = SPR1B_LBA + SPR_BANK_SECTORS;
const TOTAL_BLOCKS: u32 = SPR2B_LBA + SPR_BANK_SECTORS + 8;

const IPL_TEXT: &[u8] = concat!(
    "FONT.FIX,0,0\r\n",
    "SOUND.Z80,0,0\r\n",
    "VOICE0.PCM,0,0\r\n",
    "VOICE1.PCM,1,0\r\n",
    "TILES0A.SPR,0,0\r\n",
    "TILES1A.SPR,1,0\r\n",
    "TILES2A.SPR,2,0\r\n",
    "TILES3A.SPR,3,0\r\n",
    "TILES0B.SPR,0,0\r\n",
    "TILES1B.SPR,1,0\r\n",
    "TILES2B.SPR,2,0\r\n",
    "MAIN.PRG,0,0\r\n",
    "\x1a"
)
.as_bytes();

fn numbered_sector(lba: u32) -> [u8; BLOCK] {
    let mut buf = [0u8; BLOCK];
    buf[..4].copy_from_slice(&lba.to_be_bytes());
    let mut state = lba.wrapping_mul(0x9e37_79b9) ^ 0xa5a5_5a5a;
    for chunk in buf[4..].as_chunks_mut::<4>().0 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        chunk.copy_from_slice(&state.to_be_bytes());
    }
    if lba == Z80_LBA {
        // DI; HALT so the Z80 never mutates Z80 RAM when the BIOS releases reset before USER.
        buf[0] = 0xf3;
        buf[1] = 0x76;
    }
    buf
}

fn prg_sector() -> [u8; BLOCK] {
    let mut buf = [0u8; BLOCK];
    // Loaded at $000000 (Program RAM offset 0):
    // Preserve standard Neo Geo CD BIOS jump-table vectors for CD IRQs (21..24)
    // and forward VBlank (Level 1/2) to SYSTEM_INT1 ($C00438).
    buf[0x00..0x04].copy_from_slice(&0x0010_f300u32.to_be_bytes());
    buf[0x04..0x08].copy_from_slice(&0x00c0_0402u32.to_be_bytes());
    for vec in (0x08..0x100).step_by(4) {
        buf[vec..vec + 4].copy_from_slice(&0x0000_0320u32.to_be_bytes());
    }
    buf[0x54..0x58].copy_from_slice(&0x00c0_04f2u32.to_be_bytes()); // Vector 21: BIOS CD decoder IRQ
    buf[0x58..0x5c].copy_from_slice(&0x00c0_04ecu32.to_be_bytes()); // Vector 22: BIOS CD comm IRQ
    buf[0x5c..0x60].copy_from_slice(&0x00c0_04e6u32.to_be_bytes()); // Vector 23: BIOS CD IRQ 3
    buf[0x60..0x64].copy_from_slice(&0x00c0_04e0u32.to_be_bytes()); // Vector 24: BIOS spurious
    buf[0x64..0x68].copy_from_slice(&0x0000_0310u32.to_be_bytes()); // Level 1 -> SYSTEM_INT1
    buf[0x68..0x6c].copy_from_slice(&0x0000_0310u32.to_be_bytes()); // Level 2 (NGCD VBlank) -> SYSTEM_INT1
    // $0100: Neo Geo program header.
    buf[0x100..0x108].copy_from_slice(b"NEO-GEO\0");
    buf[0x108..0x10a].copy_from_slice(&0x0999u16.to_be_bytes());
    buf[0x10a..0x10e].copy_from_slice(&0x0000_0800u32.to_be_bytes());
    buf[0x10e..0x112].copy_from_slice(&0x0010_8000u32.to_be_bytes());
    buf[0x112..0x114].copy_from_slice(&0x0000u16.to_be_bytes());
    buf[0x114] = 0x02; // No BIOS eyecatcher
    buf[0x115] = 0x00;
    buf[0x116..0x11a].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    buf[0x11a..0x11e].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    buf[0x11e..0x122].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    // $0122 USER, $0128 PLAYER_START, $012E DEMO_END, $0134 COIN_SOUND -> JMP $000300
    for off in [0x122usize, 0x128, 0x12e, 0x134] {
        buf[off..off + 6].copy_from_slice(&[0x4e, 0xf9, 0x00, 0x00, 0x03, 0x00]);
    }
    // $0200 soft dips
    buf[0x200..0x210].copy_from_slice(b"TOP QUALIFY     ");
    // $0300 idle loop kicking watchdog: MOVE.B D0, $300001; BRA.S -8
    buf[0x300..0x308].copy_from_slice(&[0x13, 0xc0, 0x00, 0x30, 0x00, 0x01, 0x60, 0xf8]);
    // $0310 VBlank IRQ: JMP $00C00438 (BIOS SYSTEM_INT1)
    buf[0x310..0x316].copy_from_slice(&[0x4e, 0xf9, 0x00, 0xc0, 0x04, 0x38]);
    // $0320 IRQ ack + RTE: MOVE.W #$0007, $3C000C; MOVE.B D0, $300001; RTE
    buf[0x320..0x330].copy_from_slice(&[
        0x33, 0xfc, 0x00, 0x07, 0x00, 0x3c, 0x00, 0x0c, 0x13, 0xc0, 0x00, 0x30, 0x00, 0x01, 0x4e,
        0x73,
    ]);
    buf
}

fn dual32(out: &mut [u8], value: u32) {
    out[..4].copy_from_slice(&value.to_le_bytes());
    out[4..8].copy_from_slice(&value.to_be_bytes());
}

fn iso_record(out: &mut [u8], name: &[u8], sector: u32, bytes: u32, flags: u8) -> usize {
    let len = (33 + name.len()).next_multiple_of(2);
    out[0] = u8::try_from(len).unwrap();
    dual32(&mut out[2..10], sector);
    dual32(&mut out[10..18], bytes);
    out[18..25].copy_from_slice(&[126, 12, 12, 0, 0, 0, 0]);
    out[25] = flags;
    out[28..32].copy_from_slice(&[1, 0, 0, 1]);
    out[32] = u8::try_from(name.len()).unwrap();
    out[33..33 + name.len()].copy_from_slice(name);
    len
}

fn build_meta_sectors() -> Vec<[u8; BLOCK]> {
    let mut meta = vec![[0u8; BLOCK]; (PRG_LBA + 1) as usize];
    let pvd = &mut meta[PVD as usize];
    pvd[..7].copy_from_slice(b"\x01CD001\x01");
    pvd[8..72].fill(b' ');
    pvd[40..51].copy_from_slice(b"TOP U0725  ");
    dual32(&mut pvd[80..88], TOTAL_BLOCKS);
    pvd[120..132].copy_from_slice(&[1, 0, 0, 1, 1, 0, 0, 1, 0, 8, 8, 0]);
    dual32(&mut pvd[132..140], 10);
    pvd[140..144].copy_from_slice(&18_u32.to_le_bytes());
    pvd[148..152].copy_from_slice(&19_u32.to_be_bytes());
    iso_record(&mut pvd[156..190], &[0], ROOT, BLOCK_U32, 2);
    pvd[190..813].fill(b' ');
    for (offset, name) in [(702, b"CPY.TXT"), (739, b"ABS.TXT"), (776, b"BIB.TXT")] {
        pvd[offset..offset + name.len()].copy_from_slice(name);
    }
    pvd[881] = 1;
    let root_u8 = u8::try_from(ROOT).unwrap();
    meta[17][..7].copy_from_slice(b"\xffCD001\x01");
    meta[18][..10].copy_from_slice(&[1, 0, root_u8, 0, 0, 0, 1, 0, 0, 0]);
    meta[19][..10].copy_from_slice(&[1, 0, 0, 0, 0, root_u8, 0, 1, 0, 0]);

    let root = &mut meta[ROOT as usize];
    let mut off = iso_record(root, &[0], ROOT, BLOCK_U32, 2);
    off += iso_record(&mut root[off..], &[1], ROOT, BLOCK_U32, 2);
    let files: [(&[u8], u32, u32); 19] = [
        (b"ABS.TXT", ABS_LBA, BLOCK_U32),
        (b"BIB.TXT", BIB_LBA, BLOCK_U32),
        (b"CPY.TXT", CPY_LBA, BLOCK_U32),
        (b"FONT.FIX", FIX_LBA, FIX_SECTORS * BLOCK_U32),
        (b"IPL.TXT", IPL, u32::try_from(IPL_TEXT.len()).unwrap()),
        (b"MAIN.PRG", PRG_LBA, BLOCK_U32),
        (b"SOUND.Z80", Z80_LBA, Z80_SECTORS * BLOCK_U32),
        (b"TILES0A.SPR", SPR0A_LBA, SPR_BANK_SECTORS * BLOCK_U32),
        (b"TILES0B.SPR", SPR0B_LBA, SPR_BANK_SECTORS * BLOCK_U32),
        (b"TILES1A.SPR", SPR1A_LBA, SPR_BANK_SECTORS * BLOCK_U32),
        (b"TILES1B.SPR", SPR1B_LBA, SPR_BANK_SECTORS * BLOCK_U32),
        (b"TILES2A.SPR", SPR2A_LBA, SPR_BANK_SECTORS * BLOCK_U32),
        (b"TILES2B.SPR", SPR2B_LBA, SPR_BANK_SECTORS * BLOCK_U32),
        (b"TILES3A.SPR", SPR3A_LBA, SPR_BANK_SECTORS * BLOCK_U32),
        (b"TITLE_E.SYS", TITLE_LBA, 7200),
        (b"TITLE_J.SYS", TITLE_LBA, 7200),
        (b"TITLE_U.SYS", TITLE_LBA, 7200),
        (b"VOICE0.PCM", PCM0_LBA, PCM0_SECTORS * BLOCK_U32),
        (b"VOICE1.PCM", PCM1_LBA, PCM1_SECTORS * BLOCK_U32),
    ];
    for (name, lba, size) in files {
        off += iso_record(&mut root[off..], name, lba, size, 0);
    }

    meta[IPL as usize][..IPL_TEXT.len()].copy_from_slice(IPL_TEXT);
    let abs = b"Abstracted by SNK corporation\x1a";
    let bib = b"Bibliographiced by SNK corporation\x1a";
    let cpy = b"Copyright by SNK corporation\x1a";
    meta[ABS_LBA as usize][..abs.len()].copy_from_slice(abs);
    meta[BIB_LBA as usize][..bib.len()].copy_from_slice(bib);
    meta[CPY_LBA as usize][..cpy.len()].copy_from_slice(cpy);
    meta[PRG_LBA as usize] = prg_sector();
    meta
}

fn edc(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xd801_8001 & 0u32.wrapping_sub(crc & 1));
        }
    }
    crc
}

struct QualifySource {
    meta: Vec<[u8; BLOCK]>,
}

impl FrameSource for QualifySource {
    fn identity(&self) -> [u8; 32] {
        [0x75; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        self.identity()
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        out.subcode = [0; 96];
        out.kind = SectorKind::Mode1;
        out.raw = [0; 2352];
        out.raw[1..11].fill(0xff);
        let bcd = |n: u32| u8::try_from(((n / 10) << 4) + n % 10).unwrap();
        let mins = frame / 4500;
        let secs = (frame / 75) % 60;
        let f = frame % 75;
        out.raw[12..16].copy_from_slice(&[bcd(mins), bcd(secs), bcd(f), 1]);
        if frame >= PROGRAM_ORIGIN {
            let lba = frame - PROGRAM_ORIGIN;
            let payload = if (lba as usize) < self.meta.len() {
                self.meta[lba as usize]
            } else {
                numbered_sector(lba)
            };
            out.raw[16..2064].copy_from_slice(&payload);
        }
        let crc = edc(&out.raw[..2064]).to_le_bytes();
        out.raw[2064..2068].copy_from_slice(&crc);
        Ok(())
    }
}

struct AudioRampSource;

impl FrameSource for AudioRampSource {
    fn identity(&self) -> [u8; 32] {
        [0x76; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        self.identity()
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        out.subcode = [0; 96];
        out.kind = SectorKind::Audio;
        for (i, chunk) in out.raw.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let idx = u32::try_from(i).unwrap();
            let [lo_l, hi_l, _, _] = frame
                .wrapping_mul(17)
                .wrapping_add(idx.wrapping_mul(3))
                .to_le_bytes();
            let [lo_r, hi_r, _, _] = frame
                .wrapping_mul(13)
                .wrapping_add(idx.wrapping_mul(5))
                .to_le_bytes();
            let l = i16::from_le_bytes([lo_l, hi_l]).wrapping_mul(11);
            let r = -i16::from_le_bytes([lo_r, hi_r]).wrapping_mul(9);
            chunk[..2].copy_from_slice(&l.to_le_bytes());
            chunk[2..].copy_from_slice(&r.to_le_bytes());
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
struct QualifyTrace {
    user_entry: Option<u64>,
    last_pc: u32,
    ram_pcs: Vec<u32>,
    published: Vec<(u64, u32)>,
    decoder_ar: u8,
    dma_mode: u16,
    dma_count: u32,
    pending_pub: Option<(u64, u32)>,
    pending_irq: Option<u64>,
    pending_pt: Option<u64>,
    max_pub_to_irq: u64,
    max_pub_to_pt: u64,
    max_service_ticks: u64,
    coalesced_overwrites: u32,
    dma_completions: u32,
}

impl QualifyTrace {
    fn new() -> Self {
        Self::default()
    }
}

impl Observer for QualifyTrace {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_core::bus_probes::NONE;

    fn event(&mut self, _: u8, event: &Event) {
        match *event {
            Event::NgcdSector { at, lba } => {
                if let Some((_prev_at, prev_lba)) = self.pending_pub {
                    // Only count as an overwrite during sustained interior payload streaming
                    // (exclude the BIOS's intentional 3-sector seek pre-roll before each file).
                    let file_starts = [
                        FIX_LBA, Z80_LBA, PCM0_LBA, PCM1_LBA, SPR0A_LBA, SPR1A_LBA, SPR2A_LBA,
                        SPR3A_LBA, SPR0B_LBA, SPR1B_LBA, SPR2B_LBA,
                    ];
                    let is_preroll_or_boundary = file_starts.iter().any(|&s| {
                        (prev_lba + 4 >= s && prev_lba < s)
                            || prev_lba == s + FIX_SECTORS
                            || prev_lba == s + Z80_SECTORS
                            || prev_lba == s + PCM0_SECTORS
                            || prev_lba == s + SPR_BANK_SECTORS
                    });
                    if (FIX_LBA..SPR2B_LBA + SPR_BANK_SECTORS).contains(&prev_lba)
                        && lba == prev_lba + 1
                        && !is_preroll_or_boundary
                    {
                        self.coalesced_overwrites += 1;
                    }
                }
                self.published.push((at, lba));
                self.pending_pub = Some((at, lba));
                self.pending_irq = None;
                self.pending_pt = None;
            }
            Event::Cycle {
                kind: CycleKind::Iack,
                data: 0x15,
                effect,
                ..
            } => {
                if let Some((pub_at, lba)) = self.pending_pub
                    && lba >= FIX_LBA
                    && self.pending_irq.is_none()
                {
                    self.pending_irq = Some(effect);
                    self.max_pub_to_irq = self.max_pub_to_irq.max(effect.saturating_sub(pub_at));
                }
            }
            Event::Cycle {
                addr,
                kind,
                data,
                effect,
                ..
            } => {
                let slot = addr & 0xff_ffff;
                if kind.is_write() {
                    match slot {
                        0xff_0101 => self.decoder_ar = data.to_le_bytes()[0] & 0xf,
                        0xff_0070 => {
                            self.dma_count = (self.dma_count & 0xffff) | ((data & 0xffff) << 16);
                        }
                        0xff_0072 => {
                            self.dma_count = (self.dma_count & 0xffff_0000) | (data & 0xffff);
                        }
                        0xff_007e => {
                            let [lo, hi, _, _] = data.to_le_bytes();
                            self.dma_mode = u16::from_le_bytes([lo, hi]);
                        }
                        0xff_0061 | 0xff_0060 if data & 0xff == 0x40 => {
                            let clocks_per_iter: u64 = match self.dma_mode {
                                0xffc5 | 0xff89 => 12,
                                0xfc2d => 16,
                                _ => 0,
                            };
                            if clocks_per_iter != 0
                                && let Some((pub_at, lba)) = self.pending_pub.take()
                                && lba >= FIX_LBA
                            {
                                let words = u64::from(self.dma_count.min(1024));
                                let release = effect + words * clocks_per_iter * 588;
                                let service = release.saturating_sub(pub_at);
                                self.max_service_ticks = self.max_service_ticks.max(service);
                                self.dma_completions += 1;
                            }
                        }
                        _ => {}
                    }
                } else if slot == 0xff_0103 {
                    let ar = self.decoder_ar;
                    if ar != 0 {
                        self.decoder_ar = ar % 15 + 1;
                    }
                    if ar == 8
                        && let Some((pub_at, lba)) = self.pending_pub
                        && lba >= FIX_LBA
                        && self.pending_pt.is_none()
                    {
                        self.pending_pt = Some(effect);
                        self.max_pub_to_pt = self.max_pub_to_pt.max(effect.saturating_sub(pub_at));
                    }
                }
            }
            _ => {}
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn { master: 0, pc, at } = *event {
            self.last_pc = pc;
            if pc < 0x20_0000 && self.ram_pcs.len() < 8 && !self.ram_pcs.contains(&pc) {
                self.ram_pcs.push(pc);
            }
            if pc == 0x122 {
                self.user_entry.get_or_insert(at);
            }
        }
        Flow::Continue
    }
}

impl Rewind for QualifyTrace {
    type Mark = usize;
    fn mark(&mut self) -> Self::Mark {
        self.published.len()
    }
    fn rewind(&mut self, &mark: &Self::Mark) {
        self.published.truncate(mark);
    }
}

#[derive(Clone, Copy, Default)]
struct CddaCounter {
    cdda_events: u64,
    nonzero_pairs: u64,
}

impl Observer for CddaCounter {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_core::bus_probes::NONE;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::NgcdCdda { sample, .. } = event {
            self.cdda_events += 1;
            self.nonzero_pairs += u64::from(*sample != [0; 2]);
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for CddaCounter {
    type Mark = Self;
    fn mark(&mut self) -> Self::Mark {
        *self
    }
    fn rewind(&mut self, &mark: &Self::Mark) {
        *self = mark;
    }
}

fn verify_ram_bytes(system: &System<Ngcd>) -> Result<(), String> {
    let check_range = |bank: usize, offset: usize, start_lba: u32, count: u32, name: &str| {
        let ram = system.ngcd_ram_slice(bank).unwrap();
        for i in 0..count {
            let expected = numbered_sector(start_lba + i);
            let actual = &ram[offset + i as usize * BLOCK..offset + (i as usize + 1) * BLOCK];
            if actual != expected {
                return Err(format!(
                    "{name} mismatch at sector +{i} (lba {}): got {:02x?} want {:02x?}",
                    start_lba + i,
                    &actual[..8],
                    &expected[..8]
                ));
            }
        }
        Ok(())
    };
    check_range(2, 0, PCM0_LBA, PCM0_SECTORS, "PCM0")?;
    check_range(2, 0x8_0000, PCM1_LBA, PCM1_SECTORS, "PCM1")?;
    check_range(1, 0, SPR0B_LBA, SPR_BANK_SECTORS, "SPR0B")?;
    check_range(1, 0x10_0000, SPR1B_LBA, SPR_BANK_SECTORS, "SPR1B")?;
    check_range(1, 0x20_0000, SPR2B_LBA, SPR_BANK_SECTORS, "SPR2B")?;
    check_range(1, 0x30_0000, SPR3A_LBA, SPR_BANK_SECTORS, "SPR3A")?;
    let prog = system.ngcd_ram_slice(0).unwrap();
    if prog[0x100..BLOCK] != prg_sector()[0x100..BLOCK] {
        return Err("MAIN.PRG mismatch".into());
    }
    Ok(())
}

fn qualification_disc() -> Result<Disc, String> {
    let meta = build_meta_sectors();
    let media = CdMedia::new(
        Box::new([CdTrack {
            start: 0,
            index_one: PROGRAM_ORIGIN,
            data: true,
        }]),
        PROGRAM_ORIGIN + TOTAL_BLOCKS,
    )
    .unwrap()
    .with_frame_source(Arc::new(QualifySource { meta }))
    .unwrap();
    Disc::new(media).map_err(|e| e.to_string())
}

// Universe defaults to TOPLOAD on a blank card. Use its own player to select
// CDZ once, then cold-boot every measured run with the same guest-written card.
// This keeps setup out of the phase sweep, including the throttling replay.
fn qualification_card(resolved: Resolved) -> Result<Option<[u8; CARD_LEN]>, String> {
    if resolved.profile.board != Board::Cdz
        || !matches!(
            resolved.system.revision,
            Some(Revision::Universe32 | Revision::Universe33)
        )
    {
        return Ok(None);
    }
    let mut player = System::ngcd_boot(resolved.profile, resolved.firmware, None, NonZeroU64::MIN)
        .map_err(|e| format!("CDZ player boot: {e:?}"))?;
    for (field, duration, pad, start_select) in [
        (180, 10, 0x10, 1), // Skip the intro with A + Start.
        (400, 20, 0, 2),    // Select opens Universe settings.
        (500, 4, 0x02, 0),  // Down to SYSTEM.
        (550, 4, 0x08, 0),  // Right to CDZ.
        (600, 4, 0x40, 0),  // C saves and restarts the player.
    ] {
        for (at, buttons, switches) in [(field, pad, start_select), (field + duration, 0, 0)] {
            player
                .submit_ngcd_pad(Time::ngcd(at * Grid::FIELD), 0, buttons, switches)
                .map_err(|e| format!("CDZ setup input at field {at}: {e:?}"))?;
        }
    }
    let mut slot = player.slot();
    let target = Time::ngcd(650 * Grid::FIELD);
    let outcome = player.run_until(&mut Play, target, &mut slot);
    if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
        return Err(format!("CDZ player setup: {outcome:?}"));
    }
    let card = player.ngcd_card();
    // System §6.2, reference 747. Never patch a card if the menu sequence failed.
    if card[2] & 2 == 0 {
        return Err("Universe player did not save SYSTEM = CDZ".into());
    }
    Ok(Some(card.try_into().unwrap()))
}

#[allow(clippy::too_many_lines)]
pub(super) fn run_qualify(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let mut bios_path = None;
    let mut zoom_path = None;
    let mut board = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--bios") => bios_path = Some(PathBuf::from(args.next().ok_or("missing --bios")?)),
            Some("--zoom") => zoom_path = Some(PathBuf::from(args.next().ok_or("missing --zoom")?)),
            Some("--board") => {
                board = Some(match args.next().as_deref().and_then(|v| v.to_str()) {
                    Some("front") => Board::Front,
                    Some("top") => Board::EarlyTop,
                    Some("late-top") => Board::LateTop,
                    Some("cdz") => Board::Cdz,
                    _ => return Err("invalid --board".into()),
                });
            }
            _ => return Err(format!("unknown arg: {}", arg.to_string_lossy())),
        }
    }
    let request = Request {
        board,
        strap: Strap::Japan,
        selection: Selection::Image,
    };
    let resolved = load(request, bios_path.as_deref(), zoom_path.as_deref())
        .map_err(|e| format!("firmware load error: {e:?}"))?;
    let profile = resolved.profile;
    let fw_id = resolved.firmware.identity();
    let mut sha_hex = String::new();
    for b in fw_id.system_sha256 {
        use std::fmt::Write;
        let _ = write!(sha_hex, "{b:02x}");
    }
    eprintln!(
        "=== U-0725 Qualification: board={:?} revision={:?} system_sha256={sha_hex} ===",
        profile.board, resolved.system.revision
    );

    let card = qualification_card(resolved)?;
    let disc = qualification_disc()?;

    let audio_media = CdMedia::new(
        Box::new([CdTrack {
            start: 0,
            index_one: PROGRAM_ORIGIN,
            data: false,
        }]),
        PROGRAM_ORIGIN + 300,
    )
    .unwrap()
    .with_frame_source(Arc::new(AudioRampSource))
    .unwrap();
    let audio_disc = Disc::new(audio_media).map_err(|e| e.to_string())?;

    let mut baseline_audio_digest = None;
    for speed in CdSpeed::ALL {
        let period = speed.data_period(profile.board);
        // Phase sweep: test 4 distinct initial disc-close phases across a full data period.
        let mut worst_service = 0u64;
        let mut worst_irq = 0u64;
        let mut worst_pt = 0u64;
        let mut min_slack = u64::MAX;
        let mut total_overwrites = 0u32;
        let mut user_fields = Vec::new();
        let mut passed = true;
        let mut fail_reason = String::new();

        for phase_idx in 0..4u64 {
            let fw = load(request, bios_path.as_deref(), zoom_path.as_deref())
                .map_err(|e| format!("firmware reload: {e:?}"))?
                .firmware;
            let mut sys = System::ngcd_boot_unqualified_speed_probe(
                profile,
                fw,
                card.as_ref(),
                NonZeroU64::MIN,
                Box::new([disc.clone()]),
                Some(0),
                NgcdOptions {
                    speed,
                    protection: ProtectionMode::Off,
                    rules: ProtectionRules::builtin(),
                },
            )
            .map_err(|e| format!("boot error: {e:?}"))?;

            // Vary starting phase by briefly opening and closing the tray at phase offset.
            if phase_idx > 0 {
                let open_at = Time::ngcd(0);
                let close_at = Time::ngcd(phase_idx * (period / 4));
                sys.submit_ngcd(open_at, Input::TrayOpen(true)).unwrap();
                sys.submit_ngcd(close_at, Input::TrayOpen(false)).unwrap();
            }

            let mut slot = sys.slot();
            let mut exec = Inspect::trace(QualifyTrace::new(), TableKind::Fast);
            let mut audio = Audio::default();
            // 75 emulated seconds max (4,500 fields) per sustained run; native Front/Top
            // finishes loading all 4,128 numbered sectors around fields 3,714–3,719.
            let max_fields = 4_500u64;
            let mut reached_user = false;
            let mut quiet_fields = 0u64;
            let mut last_pub_count = 0usize;
            for f in 0..max_fields {
                if matches!(f, 180 | 350 | 550) {
                    let t = Time::ngcd(f * Grid::FIELD);
                    sys.submit_ngcd(t, Input::StartSelect(0x01)).unwrap();
                    sys.submit_ngcd(
                        t,
                        Input::Pad {
                            port: 0,
                            pressed: 0x10,
                        },
                    )
                    .unwrap();
                } else if matches!(f, 190 | 360 | 560) {
                    let t = Time::ngcd(f * Grid::FIELD);
                    sys.submit_ngcd(t, Input::StartSelect(0x00)).unwrap();
                    sys.submit_ngcd(
                        t,
                        Input::Pad {
                            port: 0,
                            pressed: 0x00,
                        },
                    )
                    .unwrap();
                }
                let target = Time::ngcd((f + 1) * Grid::FIELD);
                audio.frames.clear();
                let out = sys.run_ngcd_with_audio(&mut exec, target, &mut slot, &mut audio);
                if !matches!(out, RunOutcome::Reached(c) if c == target) {
                    passed = false;
                    fail_reason =
                        format!("phase {phase_idx}: run stopped early at field {f}: {out:?}");
                    break;
                }
                if exec.obs.user_entry.is_some() {
                    reached_user = true;
                    break;
                }
                if exec.obs.published.len() == last_pub_count {
                    quiet_fields += 1;
                    if (last_pub_count > 0 && f > 450 && quiet_fields > 240)
                        || (f > 1200 && last_pub_count == 0)
                    {
                        // Drive went completely idle without reaching USER (e.g., returned to CD player).
                        break;
                    }
                } else {
                    last_pub_count = exec.obs.published.len();
                    quiet_fields = 0;
                }
            }
            if !reached_user && passed {
                passed = false;
                fail_reason = format!(
                    "phase {phase_idx}: did not reach USER within {max_fields} fields (published={} last_pc=0x{:06x} ram_pcs={:06x?} dma={} ram_check={:?})",
                    exec.obs.published.len(),
                    exec.obs.last_pc,
                    exec.obs.ram_pcs,
                    exec.obs.dma_completions,
                    verify_ram_bytes(&sys),
                );
            }
            if passed && let Err(err) = verify_ram_bytes(&sys) {
                passed = false;
                fail_reason = format!("phase {phase_idx}: {err}");
            }
            let expected_payload_count = SPR2B_LBA + SPR_BANK_SECTORS - FIX_LBA;
            let slack = period.saturating_sub(exec.obs.max_service_ticks);
            worst_service = worst_service.max(exec.obs.max_service_ticks);
            worst_irq = worst_irq.max(exec.obs.max_pub_to_irq);
            worst_pt = worst_pt.max(exec.obs.max_pub_to_pt);
            min_slack = min_slack.min(slack);
            total_overwrites += exec.obs.coalesced_overwrites;
            if let Some(u) = exec.obs.user_entry {
                user_fields.push(u / Grid::FIELD);
            }
            // Zero unexpected losses or duplicate DMA transfers: every payload sector must
            // be DMA-consumed exactly once with zero coalesced overwrites.
            if passed
                && (exec.obs.coalesced_overwrites > 0
                    || exec.obs.dma_completions != expected_payload_count)
            {
                passed = false;
                fail_reason = format!(
                    "phase {phase_idx}: coalesced_overwrites={} dma_completions={} expected={expected_payload_count}",
                    exec.obs.coalesced_overwrites, exec.obs.dma_completions
                );
            }
            if !passed {
                break;
            }
        }

        // Check host throttling invariance (1-field vs 7-field slices) on phase 0 if passed.
        if passed {
            let fw_b = load(request, bios_path.as_deref(), zoom_path.as_deref())
                .map_err(|e| format!("firmware reload: {e:?}"))?
                .firmware;
            let mut sys_b = System::ngcd_boot_unqualified_speed_probe(
                profile,
                fw_b,
                card.as_ref(),
                NonZeroU64::MIN,
                Box::new([disc.clone()]),
                Some(0),
                NgcdOptions {
                    speed,
                    protection: ProtectionMode::Off,
                    rules: ProtectionRules::builtin(),
                },
            )
            .map_err(|e| format!("boot error: {e:?}"))?;
            let mut slot_b = sys_b.slot();
            for field in [180u64, 350, 550] {
                let t = Time::ngcd(field * Grid::FIELD);
                sys_b.submit_ngcd(t, Input::StartSelect(0x01)).unwrap();
                sys_b
                    .submit_ngcd(
                        t,
                        Input::Pad {
                            port: 0,
                            pressed: 0x10,
                        },
                    )
                    .unwrap();
            }
            for field in [190u64, 360, 560] {
                let t = Time::ngcd(field * Grid::FIELD);
                sys_b.submit_ngcd(t, Input::StartSelect(0x00)).unwrap();
                sys_b
                    .submit_ngcd(
                        t,
                        Input::Pad {
                            port: 0,
                            pressed: 0x00,
                        },
                    )
                    .unwrap();
            }
            let target_fields = user_fields[0] + 2;
            let mut f = 0u64;
            while f < target_fields {
                f = (f + 7).min(target_fields);
                let target = Time::ngcd(f * Grid::FIELD);
                let out = sys_b.run_until(&mut Play, target, &mut slot_b);
                if !matches!(out, RunOutcome::Reached(c) if c == target) {
                    passed = false;
                    fail_reason = format!("throttling invariance run failed: {out:?}");
                    break;
                }
            }
            if passed && let Err(err) = verify_ram_bytes(&sys_b) {
                passed = false;
                fail_reason = format!("throttling invariance RAM mismatch: {err}");
            }
        }

        // A skips the intro. The audio cursor runs during recognition but
        // its samples are gated. Check cadence activity and PCM invariance
        // here. The core's synthetic player test checks audible playback.
        let fw_a = load(request, bios_path.as_deref(), zoom_path.as_deref())
            .map_err(|e| format!("firmware reload: {e:?}"))?
            .firmware;
        let mut sys_a = System::ngcd_boot_unqualified_speed_probe(
            profile,
            fw_a,
            card.as_ref(),
            NonZeroU64::MIN,
            Box::new([audio_disc.clone()]),
            Some(0),
            NgcdOptions {
                speed,
                protection: ProtectionMode::Off,
                rules: ProtectionRules::builtin(),
            },
        )
        .map_err(|e| format!("audio boot error: {e:?}"))?;
        let mut slot_a = sys_a.slot();
        let mut audio = Audio::default();
        let mut audio_exec = Inspect::trace(CddaCounter::default(), TableKind::Fast);
        for (field, pressed) in [(160u64, 0x10u8), (170, 0x00), (220, 0x10), (230, 0x00)] {
            sys_a
                .submit_ngcd(
                    Time::ngcd(field * Grid::FIELD),
                    Input::Pad { port: 0, pressed },
                )
                .unwrap();
        }
        let target_a = Time::ngcd(300 * Grid::FIELD);
        let out_a = sys_a.run_ngcd_with_audio(&mut audio_exec, target_a, &mut slot_a, &mut audio);
        if !matches!(out_a, RunOutcome::Reached(c) if c == target_a) {
            passed = false;
            fail_reason = format!("audio-only run failed: {out_a:?}");
        } else if audio_exec.obs.cdda_events == 0 {
            passed = false;
            fail_reason = "audio-only run did not advance the CD-DA cursor".into();
        }
        let pcm_hash = audio_digest(audio.first, &audio.frames).unwrap_or(0);
        let nonzero_pairs = audio_exec.obs.nonzero_pairs;
        if let Some(base) = baseline_audio_digest {
            if pcm_hash != base {
                passed = false;
                fail_reason =
                    format!("audio-only PCM diverged: got {pcm_hash:016x} want {base:016x}");
            }
        } else {
            baseline_audio_digest = Some(pcm_hash);
        }

        let status = if passed { "PASS" } else { "FAIL" };
        let policy = if speed.flow_controlled() {
            "flow-controlled"
        } else {
            "unpaced"
        };
        let slack_pct = min_slack
            .saturating_mul(100)
            .checked_div(period)
            .unwrap_or(0);
        println!(
            "  {:<6} {policy} period={:<10} {status}  user_fields={:?}  max_irq={:<8} max_pt={:<8} max_service={:<10} min_slack={:<10} ({slack_pct:>2}%) overwrites={total_overwrites} audio_pcm={pcm_hash:016x} cdda_nonzero_pairs={nonzero_pairs} {}",
            speed.key(),
            period,
            user_fields,
            worst_irq,
            worst_pt,
            worst_service,
            if min_slack == u64::MAX { 0 } else { min_slack },
            fail_reason
        );
    }
    Ok(())
}

#[test]
#[ignore = "set TOP_NGCD_BIOS_DIR to a private directory with both Universe CD ROMs and 000-lo.lo"]
fn universe_cdz_reads_qualification_disc_after_card_reopen() {
    let dir = PathBuf::from(std::env::var_os("TOP_NGCD_BIOS_DIR").unwrap());
    for name in ["uni-bioscd32.rom", "uni-bioscd33.rom"] {
        let resolved = load(
            Request {
                board: Some(Board::Cdz),
                strap: Strap::Japan,
                selection: Selection::Image,
            },
            Some(&dir.join(name)),
            Some(&dir.join("000-lo.lo")),
        )
        .unwrap();
        let profile = resolved.profile;
        let firmware = resolved.firmware.clone();
        let card = qualification_card(resolved).unwrap().unwrap();
        let mut sys = System::ngcd_boot_with_options(
            profile,
            firmware,
            Some(&card),
            NonZeroU64::MIN,
            Box::new([qualification_disc().unwrap()]),
            Some(0),
            NgcdOptions::default(),
        )
        .unwrap();
        let mut slot = sys.slot();
        let mut exec = Inspect::trace(QualifyTrace::new(), TableKind::Fast);
        sys.submit_ngcd_pad(Time::ngcd(180 * Grid::FIELD), 0, 0x10, 1)
            .unwrap();
        sys.submit_ngcd_pad(Time::ngcd(190 * Grid::FIELD), 0, 0, 0)
            .unwrap();
        let target = Time::ngcd(400 * Grid::FIELD);
        assert!(
            matches!(sys.run_until(&mut exec, target, &mut slot), RunOutcome::Reached(cut) if cut == target)
        );
        assert!(
            exec.obs.published.iter().any(|&(_, lba)| lba == PVD),
            "{name} did not read the volume descriptor"
        );
    }
}
