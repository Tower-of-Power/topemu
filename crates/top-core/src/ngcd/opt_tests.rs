// SPDX-License-Identifier: MPL-2.0
//! Synthetic unit tests for I-NGCD-OPT (CD speed multipliers, overrun/backpressure,
//! audio invariance, copy-protection rules, evidence diagnostics, and state identity).

use super::*;
use crate::{CdMedia, CdTrack, Frame, FrameSource, MediaFault, SectorKind};
use alloc::sync::Arc;
use sha2::{Digest, Sha256};
use top_bus::av::{AudioSink, PcmBatch};
use top_bus::{HackId, NgcdProtectionLayer, NgcdProtectionReason};
use top_disc::cdrom::{
    EvidenceHasher, IndexEvidence, MainChannelEvidence, SectorEvidence, SectorEvidenceSource,
    SubcodeEvidence,
};

const FIRST: u32 = 150;
const DATA_LEN: u32 = 400; // Covers LBA 0..400 (crosses 300-sector position-index step)
const AUDIO_START: u32 = FIRST + DATA_LEN;
const END: u32 = AUDIO_START + 60;
const STOP_CPU: [u16; 2] = [0x4e72, 0x2700];

fn make_mode1_sector(lba: u32, payload: &[u8; 2048]) -> [u8; 2352] {
    let mut raw = [0u8; 2352];
    raw[1..11].fill(0xff);
    let abs = FIRST + lba;
    let bcd = |n: u32| u8::try_from(((n / 10) << 4) + n % 10).unwrap();
    raw[12..16].copy_from_slice(&[bcd(abs / 4500), bcd((abs / 75) % 60), bcd(abs % 75), 1]);
    raw[16..2064].copy_from_slice(payload);
    let edc = top_disc::cdrom::edc(&raw[..2064]).to_le_bytes();
    raw[2064..2068].copy_from_slice(&edc);
    raw
}

fn valid_q_bytes(track: u8, index: u8, lba: u32) -> [u8; 12] {
    let bcd = |n: u32| u8::try_from(((n / 10) << 4) + n % 10).unwrap();
    let abs = FIRST + lba;
    let mut q = [
        0x41,
        bcd(u32::from(track)),
        bcd(u32::from(index)),
        bcd(lba / 4500),
        bcd((lba / 75) % 60),
        bcd(lba % 75),
        0x00,
        bcd(abs / 4500),
        bcd((abs / 75) % 60),
        bcd(abs % 75),
        0,
        0,
    ];
    let mut crc = 0u16;
    for &b in &q[..10] {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    let inv = !crc;
    let [hi, lo] = inv.to_be_bytes();
    q[10] = hi;
    q[11] = lo;
    q
}

fn encode_q_channel(q: [u8; 12]) -> [u8; 96] {
    let mut sub = [0u8; 96];
    for (byte_idx, &b) in q.iter().enumerate() {
        for bit in 0..8 {
            if (b >> (7 - bit)) & 1 != 0 {
                sub[byte_idx * 8 + bit] |= 0x40;
            }
        }
    }
    sub
}

struct OptFixture {
    tag: u8,
    special_lba: u32,
    special_payload: [u8; 2048],
    iso_root_file: Option<&'static [u8]>,
    main_ev: MainChannelEvidence,
    valid_q_index: Option<u8>,
    authored_index: Option<u8>,
}

impl OptFixture {
    fn new(tag: u8, special_lba: u32, special_payload: &[u8; 2048]) -> Self {
        Self {
            tag,
            special_lba,
            special_payload: *special_payload,
            iso_root_file: None,
            main_ev: MainChannelEvidence::SuppliedRaw,
            valid_q_index: None,
            authored_index: None,
        }
    }

    fn payload_for(&self, lba: u32) -> [u8; 2048] {
        if lba == self.special_lba {
            self.special_payload
        } else if let Some(name) = self.iso_root_file
            && let Some(block) = iso_block(lba, name, self.special_lba)
        {
            block
        } else {
            let mut p = [0u8; 2048];
            p[0..4].copy_from_slice(&lba.to_be_bytes());
            p[4] = self.tag;
            p
        }
    }

    fn evidence_for(&self, frame: u32) -> SectorEvidence {
        if frame < FIRST {
            return SectorEvidence {
                main: MainChannelEvidence::VirtualGap,
                subcode: SubcodeEvidence::Synthesized,
                index: IndexEvidence::Synthesized(0),
            };
        }
        let lba = frame - FIRST;
        if let Some(idx) = self.valid_q_index {
            let q = valid_q_bytes(1, idx, lba);
            return SectorEvidence {
                main: self.main_ev,
                subcode: SubcodeEvidence::SuppliedValidQ(q),
                index: IndexEvidence::SuppliedValidQ(idx),
            };
        }
        let index = match self.authored_index {
            Some(idx) => IndexEvidence::AuthoredLayout(idx),
            None => IndexEvidence::Synthesized(1),
        };
        SectorEvidence {
            main: self.main_ev,
            subcode: SubcodeEvidence::Synthesized,
            index,
        }
    }

    fn build_disc(self) -> Disc {
        let arc = Arc::new(self);
        let tracks = Box::new([
            CdTrack {
                start: 0,
                index_one: FIRST,
                data: true,
            },
            CdTrack {
                start: AUDIO_START,
                index_one: AUDIO_START,
                data: false,
            },
        ]);
        let media = CdMedia::new(tracks, END)
            .unwrap()
            .with_frame_source(arc.clone())
            .unwrap()
            .with_evidence(arc);
        Disc::new(media).unwrap()
    }
}

impl FrameSource for OptFixture {
    fn identity(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update([
            self.tag,
            self.main_ev as u8,
            self.valid_q_index.unwrap_or(0),
            self.authored_index.unwrap_or(0),
        ]);
        h.update(self.special_lba.to_le_bytes());
        h.update(self.special_payload);
        if let Some(name) = self.iso_root_file {
            h.update(name);
        }
        h.finalize().into()
    }

    fn media_digest(&self) -> [u8; 32] {
        self.identity()
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        *out = Frame::default();
        if frame < AUDIO_START {
            out.kind = SectorKind::Mode1;
            let lba = frame.saturating_sub(FIRST);
            let payload = self.payload_for(lba);
            out.raw = make_mode1_sector(lba, &payload);
            if let Some(idx) = self.valid_q_index {
                out.subcode = encode_q_channel(valid_q_bytes(1, idx, lba));
            }
        } else {
            out.kind = SectorKind::Audio;
            for (i, pair) in out.raw.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let l =
                    i16::try_from(frame - AUDIO_START).unwrap() * 20 + i16::try_from(i).unwrap();
                let r = -(l.wrapping_mul(3));
                pair[..2].copy_from_slice(&l.to_le_bytes());
                pair[2..].copy_from_slice(&r.to_le_bytes());
            }
        }
        Ok(())
    }
}

impl SectorEvidenceSource for OptFixture {
    fn evidence_digest(&self) -> [u8; 32] {
        let mut h = EvidenceHasher::new(END);
        for frame in 0..END {
            h.push(self.evidence_for(frame));
        }
        h.finish()
    }

    fn data_track_user_sha256(&self) -> Option<[u8; 32]> {
        let mut h = Sha256::new();
        for lba in 0..DATA_LEN {
            h.update(self.payload_for(lba));
        }
        Some(h.finalize().into())
    }

    fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        (self.main_ev == MainChannelEvidence::SuppliedRaw).then(|| {
            let mut h = sha1::Sha1::new();
            for lba in 0..DATA_LEN {
                h.update(make_mode1_sector(lba, &self.payload_for(lba)));
            }
            h.finalize().into()
        })
    }

    fn sector_evidence(&self, frame: u32) -> Result<SectorEvidence, MediaFault> {
        Ok(self.evidence_for(frame))
    }
}

#[derive(Default)]
struct CaptureAudio(Vec<[i16; 2]>, Option<u64>);

impl AudioSink for CaptureAudio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.1.get_or_insert(batch.first);
        self.0.extend_from_slice(batch.frames);
    }
}

fn boot_opt(
    board: Board,
    disc: Disc,
    options: NgcdOptions,
    probe_unqualified: bool,
) -> Result<System<Ngcd>, NgcdBootError> {
    let profile = Profile {
        board,
        region: Region::Japan,
    };
    let fw = firmware(&STOP_CPU);
    let speed = options.speed;
    if probe_unqualified {
        System::ngcd_boot_unqualified_speed_probe(
            profile,
            fw,
            None,
            NonZeroU64::MIN,
            Box::new([disc]),
            Some(0),
            options,
        )
        .map_err(|_| NgcdBootError::UnqualifiedSpeed {
            board,
            speed,
            reason: "boot error",
        })
    } else {
        System::ngcd_boot_with_options(
            profile,
            fw,
            None,
            NonZeroU64::MIN,
            Box::new([disc]),
            Some(0),
            options,
        )
    }
}

fn dec_write(m: &mut NgcdMachine, reg: u8, value: u8) {
    write(m, 0xff_0101, Size::Byte, u32::from(reg));
    write(m, 0xff_0103, Size::Byte, u32::from(value));
}

fn dec_read_pt(m: &mut NgcdMachine) -> u16 {
    write(m, 0xff_0101, Size::Byte, 8);
    let lo = u16::try_from(read(m, 0xff_0103, Size::Byte)).unwrap();
    let hi = u16::try_from(read(m, 0xff_0103, Size::Byte)).unwrap();
    lo | (hi << 8)
}

fn payload_lba(m: &mut NgcdMachine) -> u32 {
    let pt = dec_read_pt(m);
    let ram = m.memory.ram[board::DECODER_RAM].bytes();
    u32::from_be_bytes([4, 5, 6, 7].map(|offset| ram[usize::from(pt.wrapping_add(offset))]))
}

fn send_obs(m: &mut NgcdMachine, exec: &mut Inspect<Trace>, mut bytes: [u8; 10], at: u64) {
    bytes[9] = !(bytes[..9].iter().sum::<u8>() + 5) & 15;
    for nibble in bytes {
        let req_cmd = CycleReq {
            addr: 0xff_0163,
            size: Size::Byte,
            kind: CycleKind::Write,
            data: u32::from(nibble),
            ..CycleReq::default()
        };
        let _ = m.memory.main_bus(
            &mut m.controls,
            m.config.profile,
            &req_cmd,
            at,
            m.audio.mixer.cdda(),
        );
        let req_clk = CycleReq {
            addr: 0xff_0165,
            size: Size::Byte,
            kind: CycleKind::Write,
            data: 1,
            ..CycleReq::default()
        };
        let _ = m.memory.main_bus(
            &mut m.controls,
            m.config.profile,
            &req_clk,
            at,
            m.audio.mixer.cdda(),
        );
        let mut ctx = Execution::new_reference(exec, Time::ngcd(at), Ngcd::table(TableKind::Fast));
        m.drive_strobe(&mut ctx, req_clk, at).unwrap();
    }
}

fn recv_packet(m: &mut NgcdMachine) -> [u8; 10] {
    core::array::from_fn(|_| {
        write(m, 0xff_0165, Size::Byte, 2);
        let value = u8::try_from(read(m, 0xff_0161, Size::Byte)).unwrap();
        write(m, 0xff_0165, Size::Byte, 3);
        value
    })
}

fn query_obs(m: &mut NgcdMachine, exec: &mut Inspect<Trace>, selector: u8, at: u64) -> [u8; 10] {
    send_obs(m, exec, [2, 0, 0, selector, 0, 0, 0, 0, 0, 0], at);
    recv_packet(m)
}

fn save_file_bytes(sys: &mut System<Ngcd>) -> Vec<u8> {
    let mut scratch = sys.state_scratch();
    let mut buf = vec![0u8; 9 * 1024 * 1024];
    let len = sys.save_ngcd_file(&mut buf, &mut scratch).unwrap();
    buf.truncate(len);
    buf
}

fn load_file_bytes(sys: &mut System<Ngcd>, bytes: &[u8]) -> Result<(), top_state::file::Error> {
    let mut scratch = sys.state_scratch();
    let mut directory = top_state::file::Directory::new(32);
    sys.load_ngcd_file(bytes, &mut scratch, &mut directory)
        .map(|_| ())
}

#[test]
fn cd_speed_exact_periods_and_unqualified_rejection() {
    for board in [Board::Front, Board::EarlyTop, Board::LateTop, Board::Cdz] {
        let native = CdSpeed::Native.data_period(board);
        assert_eq!(CdSpeed::X1_25.data_period(board) * 5, native * 4);
        assert_eq!(CdSpeed::X1_5.data_period(board) * 3, native * 2);
        assert_eq!(CdSpeed::X2.data_period(board) * 2, native);
        assert_eq!(CdSpeed::X4.data_period(board) * 4, native);
        assert_eq!(CdSpeed::X8.data_period(board) * 8, native);
        assert_eq!(CdSpeed::Max.data_period(board), 2352);
    }

    // Synthetic test firmware hash is not in SPEED_ALLOWLIST -> unpaced enhancement rejected.
    let disc = OptFixture::new(1, 0, &[0u8; 2048]).build_disc();
    let err = boot_opt(
        Board::Cdz,
        disc.clone(),
        NgcdOptions {
            speed: CdSpeed::X1_5,
            protection: ProtectionMode::Off,
            rules: ProtectionRules::empty(),
        },
        false,
    )
    .err()
    .expect("unqualified speed must be rejected");
    assert!(matches!(
        err,
        NgcdBootError::UnqualifiedSpeed {
            board: Board::Cdz,
            speed: CdSpeed::X1_5,
            ..
        }
    ));
    let fw_hash = firmware(&STOP_CPU).identity().system_sha256;
    assert_eq!(qualified_speeds(Board::Cdz, fw_hash), vec![CdSpeed::Native]);
    assert!(native_only_reason(Board::Cdz, fw_hash).is_some());

    // Native is always admitted.
    assert!(boot_opt(Board::Cdz, disc, NgcdOptions::default(), false).is_ok());

    // Catalogued real BIOS hashes expose their qualified speeds from SPEED_ALLOWLIST.
    assert!(!SPEED_ALLOWLIST.is_empty());
    let cdz_row = SPEED_ALLOWLIST
        .iter()
        .find(|r| r.board == Board::Cdz && !r.qualified.is_empty())
        .expect("CDZ stock row");
    assert_eq!(
        qualified_speeds(Board::Cdz, cdz_row.system_sha256),
        vec![CdSpeed::Native, CdSpeed::X1_25, CdSpeed::X1_5]
    );
    assert!(!is_speed_qualified(
        Board::Cdz,
        cdz_row.system_sha256,
        CdSpeed::X2
    ));
}

#[test]
fn unpaced_overrun_coalesces_pt_and_recovers_on_reread() {
    let disc = OptFixture::new(0x33, 999, &[0u8; 2048]).build_disc();
    let mut sys = boot_opt(
        Board::EarlyTop,
        disc,
        NgcdOptions {
            speed: CdSpeed::X1_5,
            protection: ProtectionMode::Off,
            rules: ProtectionRules::empty(),
        },
        true,
    )
    .ok()
    .unwrap();
    let mut slot = sys.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);

    // Enable decoder write + decode (CTRL0 = $A4 = DECEN | ECOR | WRRQ), CPU stopped (IRQs masked).
    tamper(&mut sys, |m| {
        dec_write(m, 1, 0x20);
        dec_write(m, 10, 0xa4);
        // Play MSF 00:02:00 (LBA 0).
        send_obs(m, &mut exec, [3, 0, 0, 0, 0, 2, 0, 0, 0, 0], 0);
    });

    // Advance 4 data periods (+1 for exclusive cut) with IRQs unserviced -> 4 sectors published unpaced.
    let period = CdSpeed::X1_5.data_period(Board::EarlyTop);
    let mut at = period * 4 + 1;
    run(&mut sys, &mut exec, at, &mut slot);

    let sectors: Vec<u32> = exec
        .obs
        .events
        .iter()
        .filter_map(|&(_, e)| match e {
            Event::NgcdSector { lba, .. } => Some(lba),
            _ => None,
        })
        .collect();
    assert!(
        sectors.len() >= 4,
        "expected >=4 unpaced sectors, got {sectors:?}"
    );
    let latest_lba = *sectors.last().unwrap();
    assert!(latest_lba >= 3);
    assert_eq!(tamper(&mut sys, payload_lba), latest_lba);

    // Explicit seek/reread of LBA 0 recovers cleanly.
    tamper(&mut sys, |m| {
        send_obs(m, &mut exec, [3, 0, 0, 0, 0, 2, 0, 0, 0, 0], at);
    });
    at += period;
    run(&mut sys, &mut exec, at, &mut slot);
    let recovered = exec
        .obs
        .events
        .iter()
        .rev()
        .find_map(|&(_, e)| match e {
            Event::NgcdSector { lba, .. } => Some(lba),
            _ => None,
        })
        .unwrap();
    assert_eq!(recovered, 0);
}

#[test]
fn fast_speeds_wait_for_ack_and_dma_without_losing_or_bursting_sectors() {
    let disc = OptFixture::new(0x33, 999, &[0; 2048]).build_disc();
    for speed in CdSpeed::FLOW_CONTROLLED {
        let options = NgcdOptions {
            speed,
            ..NgcdOptions::default()
        };
        let mut sys = boot_opt(Board::Cdz, disc.clone(), options, false).unwrap();
        let mut slot = sys.slot();
        let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
        tamper(&mut sys, |m| {
            // Poll the decoder with CPU interrupts masked.
            dec_write(m, 1, 0x02);
            dec_write(m, 10, 0x84);
            send_obs(m, &mut exec, [3, 0, 0, 0, 0, 2, 0, 0, 0, 0], 0);
        });
        let native = Grid::CDZ_DATA_SECTOR;
        let period = speed.data_period(Board::Cdz).max(native / 16);
        run(&mut sys, &mut exec, period, &mut slot);
        assert_eq!(sys.machine().controls.drive.data_frame(), Some(FIRST));
        run(&mut sys, &mut exec, native + 1, &mut slot);
        assert!(
            exec.obs
                .events
                .iter()
                .any(|(_, e)| matches!(e, Event::NgcdCommunication { .. }))
        );
        tamper(&mut sys, |m| {
            assert_eq!(m.controls.drive.data_frame(), Some(FIRST + 1));
            assert_eq!(dec_read_pt(m), 2352);
            // An armed source still owns its bytes after STAT3.
            dec_write(m, 6, 0);
            write(m, 0xff_0101, Size::Byte, 15);
            read(m, 0xff_0103, Size::Byte);
        });
        run(&mut sys, &mut exec, native + period, &mut slot);
        let pending = save_file_bytes(&mut sys);
        let mut expected = None;
        for replay in [false, true] {
            if replay {
                load_file_bytes(&mut sys, &pending).unwrap();
            }
            let next = tamper(&mut sys, |m| {
                assert_eq!(m.controls.drive.data_frame(), Some(FIRST + 1));
                assert!(m.controls.valid(Board::Cdz, speed));
                let mut invalid = m.controls;
                invalid.next_data = 2 * period + 1;
                assert!(!invalid.valid(Board::Cdz, speed));
                invalid.next_data = period + native + CdSpeed::BUS_CYCLE;
                assert!(!invalid.valid(Board::Cdz, speed));
                m.controls.decoder.end_transfer();
                m.controls.next_data
            });
            run(&mut sys, &mut Play, next + 1, &mut slot);
            assert_eq!(sys.machine().controls.drive.data_frame(), Some(FIRST + 2));
            assert_eq!(sys.machine().controls.next_data, next + period);
            let digest = hash(&mut sys);
            assert_eq!(*expected.get_or_insert(digest), digest);
        }
    }
}

fn polling_guest(speed: CdSpeed, sr: u16, mask: u32, ifctrl: u8) -> System<Ngcd> {
    // Poll active-low IFSTAT.DECI, acknowledge via STAT3, capture PT low
    // and repeat. No interrupt handler is needed to advance the stream.
    let code = [
        0x46fc, sr, 0x13fc, 1, 0xff, 0x0101, 0x1039, 0xff, 0x0103, // IFSTAT
        0x0800, 5, 0x66ec, // BTST #5,D0 / BNE back 20 bytes
        0x13fc, 15, 0xff, 0x0101, 0x1039, 0xff, 0x0103, // STAT3
        0x13fc, 8, 0xff, 0x0101, 0x13f9, 0xff, 0x0103, 0, 0x0800, // PT -> RAM
        0x60ca, // BRA back 54 bytes
    ];
    let disc = OptFixture::new(0x33, 999, &[0; 2048]).build_disc();
    let mut sys = System::ngcd_boot_with_options(
        Profile {
            board: Board::Cdz,
            region: Region::Japan,
        },
        firmware(&code),
        None,
        NonZeroU64::MIN,
        Box::new([disc]),
        Some(0),
        NgcdOptions {
            speed,
            ..NgcdOptions::default()
        },
    )
    .unwrap();
    tamper(&mut sys, |m| {
        write(m, 0xff_0002, Size::Word, mask);
        dec_write(m, 1, ifctrl);
        dec_write(m, 10, 0x84);
        let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
        send_obs(m, &mut exec, [3, 0, 0, 0, 0, 2, 0, 0, 0, 0], 0);
    });
    sys
}

#[test]
fn chip_irq_enabled_polling_cannot_stall_behind_board_or_cpu_mask() {
    for speed in CdSpeed::FLOW_CONTROLLED {
        for (sr, mask) in [(0x2000, 0), (0x2700, 0x0500)] {
            let mut sys = polling_guest(speed, sr, mask, 0x22);
            let mut slot = sys.slot();
            let native = Grid::CDZ_DATA_SECTOR;
            for n in 1..=2 {
                run(&mut sys, &mut Play, n * native, &mut slot);
                assert_eq!(sys.machine().controls.next_data, n * native);
                run(&mut sys, &mut Play, n * native + 300_000, &mut slot);
                assert_eq!(
                    sys.ngcd_ram_slice(0).unwrap()[0x800],
                    (2352 * n).to_le_bytes()[0]
                );
            }
        }
    }
}

#[test]
fn fast_sector_does_not_preempt_vblank() {
    let mut sys = polling_guest(CdSpeed::X2, 0x2000, 0x0500, 0x22);
    let mut slot = sys.slot();
    let due = Grid::CDZ_DATA_SECTOR / 2;
    run(&mut sys, &mut Play, due, &mut slot);
    tamper(&mut sys, |m| {
        let c = &mut m.controls;
        assert_eq!(c.next_data, due);
        c.irq.set_vblank_mask(0x30);
        c.irq.vblank();
    });
    run(&mut sys, &mut Play, due + 1, &mut slot);
    let c = &sys.machine().controls;
    assert_eq!(c.drive.data_frame(), Some(FIRST));
    assert_eq!(c.next_data, due + Grid::CDZ_DATA_SECTOR / 16);
}

#[test]
fn max_polling_preserves_pt_after_stat3() {
    let mut sys = polling_guest(CdSpeed::Max, 0x2700, 0, 0x02);
    let mut slot = sys.slot();
    let interval = Grid::CDZ_DATA_SECTOR / 16;
    run(&mut sys, &mut Play, interval + 300_000, &mut slot);
    assert_eq!(sys.ngcd_ram_slice(0).unwrap()[0x800], 0x30);
    let next = sys.machine().controls.next_data;
    assert!(next > 2 * interval && next < 3 * interval);
    run(&mut sys, &mut Play, next + 300_000, &mut slot);
    assert_eq!(sys.ngcd_ram_slice(0).unwrap()[0x800], 0x60);
}

#[test]
fn fast_interrupt_delivery_requires_an_open_mask_and_finishes_decoder_dma() {
    // Loop at IPL 0. Acknowledge both latches before arming and starting
    // the decoder DMA, just as a guest that inspects HEAD first can do.
    let mut code = vec![0x46fc, 0x2000, 0x60fe];
    code.resize(0x60, 0x4e71);
    code.extend([
        0x13fc, 0x20, 0xff, 0x000f, // clear board decoder request
        0x13fc, 15, 0xff, 0x0101, 0x1039, 0xff, 0x0103, // STAT3
        0x13fc, 6, 0xff, 0x0101, 0x13fc, 0, 0xff, 0x0103, // DTTRG
        0x13fc, 0x40, 0xff, 0x0061, // start DMA
        0x33fc, 0x50, 0xff, 2, // mask while draining the staging buffer
        0x33fc, 0x550, 0xff, 2, 0x4e73, // reopen and RTE
    ]);
    let disc = OptFixture::new(0x33, 999, &[0; 2048]).build_disc();
    let mut sys = System::ngcd_boot_with_options(
        Profile {
            board: Board::Cdz,
            region: Region::Japan,
        },
        firmware(&code),
        None,
        NonZeroU64::MIN,
        Box::new([disc]),
        Some(0),
        NgcdOptions {
            speed: CdSpeed::Max,
            ..NgcdOptions::default()
        },
    )
    .unwrap();
    let mut slot = sys.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys, |m| {
        dma_tests::program(m, 0xffc5, 0x800, 0, 1024);
        for (reg, value) in [(1, 0x22), (2, 0xff), (3, 7), (4, 0x34), (5, 9), (10, 0x84)] {
            dec_write(m, reg, value);
        }
        send_obs(m, &mut exec, [3, 0, 0, 0, 0, 2, 0, 0, 0, 0], 0);
    });
    let period = Grid::CDZ_DATA_SECTOR;
    run(&mut sys, &mut exec, period, &mut slot);
    tamper(&mut sys, |m| {
        assert_eq!(m.controls.drive.data_frame(), Some(FIRST));
        write(m, 0xff_0002, Size::Word, 0x0550);
    });
    run(&mut sys, &mut exec, period + 1_000_000, &mut slot);
    let c = &sys.machine().controls;
    let release = c.dma.release.unwrap();
    assert!(c.next_data >= 2 * period);
    assert_eq!(sys.ngcd_ram_slice(0).unwrap()[0x804], 0x33);
    run(&mut sys, &mut exec, release, &mut slot);
    assert_eq!(sys.machine().controls.drive.data_frame(), Some(FIRST + 1));
    run(
        &mut sys,
        &mut exec,
        release + period / 16 + 100_000,
        &mut slot,
    );
    assert_eq!(sys.machine().controls.drive.data_frame(), Some(FIRST + 2));
}

// Step the drive alone, including any elapsed periods after a command strobe.
fn service_at(m: &mut NgcdMachine, at: u64) {
    let mut play = Play;
    let mut exec = Execution::new_reference(&mut play, Time::ngcd(at + 1), &TABLE);
    m.service_drive(&mut exec, at).unwrap();
}

fn consume_sector(m: &mut NgcdMachine, expected: u32) {
    assert_eq!(m.controls.irq.acknowledge(2), Some(0x15));
    write(m, 0xff_0101, Size::Byte, 1);
    assert_eq!(read(m, 0xff_0103, Size::Byte) & 0x20, 0); // Active-low DECI.
    assert_eq!(payload_lba(m), expected);
    write(m, 0xff_0101, Size::Byte, 15);
    read(m, 0xff_0103, Size::Byte); // STAT3
    write(m, 0xff_000f, Size::Byte, 0x20);
}

#[test]
fn cdz_pause_resume_delivers_each_numbered_sector_once_across_ring_wrap() {
    // Drive §3, #5165. Sweep either side of every data and idle boundary.
    // Read through the guest's single PT, since even a lost sector appears
    // in the publication trace.
    const P: u64 = Grid::CDZ_DATA_SECTOR;
    const IDLE: u64 = Grid::IDLE_COMM;
    let disc = OptFixture::new(0x44, 999, &[0; 2048]).build_disc();
    let mut sys = boot_opt(Board::Cdz, disc, NgcdOptions::default(), false).unwrap();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys, |m| {
        let mut command = |m: &mut NgcdMachine, packet, at: u64| {
            // The serial strobe also gates CD-DA. Align the silent mixer
            // to this fixture's drive time without running the CPUs.
            m.audio.mixer = top_audio::NgcdMixer::silent_at(at, at.div_ceil(Grid::OUTPUT_PAIR));
            send_obs(m, &mut trace, packet, at);
            service_at(m, at);
        };
        write(m, 0xff_0002, Size::Word, 0x0500);
        dec_write(m, 1, 0x20);
        dec_write(m, 10, 0x84);
        command(m, [3, 0, 0, 0, 0, 2, 0, 0, 0, 0], 0);
        for lba in 0..35 {
            service_at(m, (u64::from(lba) + 1) * P);
            consume_sector(m, lba);
        }
        let playing = m.controls;
        for pause in [36 * P - 1, 36 * P, 36 * P + 1] {
            m.controls = playing;
            service_at(m, pause); // A due publication precedes a coincident PAUSE.
            command(m, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0], pause);
            let first = if pause < 36 * P {
                35
            } else {
                consume_sector(m, 35);
                36
            };
            let idle = m.controls.next_comm;
            service_at(m, idle);
            assert_eq!(m.controls.next_data, u64::MAX);
            let checkpoint = m.controls;
            for edge in [P, 2 * P, IDLE] {
                for phase in [edge - 1, edge, edge + 1] {
                    m.controls = checkpoint;
                    let resume = idle + phase;
                    service_at(m, resume);
                    command(m, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0], resume);
                    assert!(!m.controls.irq.decoder_pending(), "phase {phase}");
                    assert_eq!(m.controls.drive.data_frame(), Some(FIRST + first));
                    let mut due = if phase >= IDLE {
                        idle + IDLE + P
                    } else {
                        idle + (phase / P + 1) * P
                    };
                    assert_eq!(m.controls.next_comm, due);
                    for lba in first..42 {
                        assert_eq!(m.controls.next_data, due);
                        service_at(m, due);
                        consume_sector(m, lba);
                        due += P;
                    }
                    assert_eq!(m.controls.drive.data_frame(), Some(FIRST + 42));
                }
            }
        }
    });
}

#[test]
fn play_from_idle_spaces_every_sector_by_a_whole_period() {
    // Drive §3, #5463. Start a stream at each side of every data and idle
    // boundary, and read each numbered payload through the guest's single PT.
    const IDLE: u64 = Grid::IDLE_COMM;
    let disc = OptFixture::new(0x44, 999, &[0; 2048]).build_disc();
    for board in [Board::Front, Board::EarlyTop, Board::LateTop, Board::Cdz] {
        let period = CdSpeed::Native.data_period(board);
        let mut sys = boot_opt(board, disc.clone(), NgcdOptions::default(), false).unwrap();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
        tamper(&mut sys, |m| {
            write(m, 0xff_0002, Size::Word, 0x0500);
            dec_write(m, 1, 0x20);
            dec_write(m, 10, 0x84);
            let idle = m.controls.next_comm;
            service_at(m, idle);
            assert_eq!(m.controls.next_data, u64::MAX);
            let checkpoint = m.controls;
            // Play at 00:02:00, and Move to track 1.
            for packet in [
                [3, 0, 0, 0, 0, 2, 0, 0, 0, 0],
                [0xb, 0, 0, 1, 0, 0, 0, 0, 0, 0],
            ] {
                for edge in [1, period / 2, period, 2 * period, IDLE] {
                    for phase in [edge - 1, edge, edge + 1] {
                        m.controls = checkpoint;
                        let play = idle + phase;
                        service_at(m, play);
                        m.audio.mixer =
                            top_audio::NgcdMixer::silent_at(play, play.div_ceil(Grid::OUTPUT_PAIR));
                        send_obs(m, &mut trace, packet, play);
                        service_at(m, play);
                        let case = (board, packet[0], phase);
                        assert!(!m.controls.irq.decoder_pending(), "{case:?}");
                        assert_eq!(m.controls.drive.data_frame(), Some(FIRST), "{case:?}");
                        // The divider restarts only at an idle exchange.
                        let origin = if phase >= IDLE { idle + IDLE } else { idle };
                        let mut due = origin + ((play - origin) / period + 1) * period;
                        assert_eq!(m.controls.next_comm, due, "{case:?}");
                        for lba in 0..4 {
                            assert_eq!(m.controls.next_data, due, "{case:?}");
                            service_at(m, due - 1);
                            assert!(!m.controls.irq.decoder_pending(), "{case:?}");
                            service_at(m, due);
                            consume_sector(m, lba);
                            due += period;
                        }
                    }
                }
            }
        });
    }
}

#[test]
fn play_during_a_stream_keeps_the_deadline_of_the_next_sector() {
    // Drive §3, #5463. A Play while data plays moves the head. It does not
    // start a stream, so the decoder slots stay where they are.
    const PLAY: [u8; 10] = [3, 0, 0, 0, 0, 2, 0, 0, 0, 0];
    let disc = OptFixture::new(0x44, 999, &[0; 2048]).build_disc();
    for board in [Board::Front, Board::EarlyTop, Board::LateTop, Board::Cdz] {
        let period = CdSpeed::Native.data_period(board);
        let mut sys = boot_opt(board, disc.clone(), NgcdOptions::default(), false).unwrap();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
        tamper(&mut sys, |m| {
            write(m, 0xff_0002, Size::Word, 0x0500);
            dec_write(m, 1, 0x20);
            dec_write(m, 10, 0x84);
            let play = |m: &mut NgcdMachine, trace: &mut Inspect<Trace>, at: u64| {
                service_at(m, at);
                m.audio.mixer = top_audio::NgcdMixer::silent_at(at, at.div_ceil(Grid::OUTPUT_PAIR));
                send_obs(m, trace, PLAY, at);
            };
            let idle = m.controls.next_comm;
            service_at(m, idle);
            let checkpoint = m.controls;
            // Repeat the command before the first sector, and after the second.
            for published in [0, 2] {
                for phase in [1, period / 2, period - 1] {
                    let case = (board, published, phase);
                    m.controls = checkpoint;
                    play(m, &mut trace, idle);
                    let mut due = idle + period;
                    for lba in 0..published {
                        service_at(m, due);
                        consume_sector(m, lba);
                        due += period;
                    }
                    play(m, &mut trace, due - period + phase);
                    assert_eq!(m.controls.drive.data_frame(), Some(FIRST), "{case:?}");
                    for lba in 0..3 {
                        assert_eq!(m.controls.next_data, due, "{case:?}");
                        assert_eq!(m.controls.next_comm, due, "{case:?}");
                        service_at(m, due - 1);
                        assert!(!m.controls.irq.decoder_pending(), "{case:?}");
                        service_at(m, due);
                        consume_sector(m, lba);
                        due += period;
                    }
                }
            }
        });
    }
}

#[test]
fn guest_backpressure_pause_drain_and_resume() {
    let disc = OptFixture::new(0x44, 999, &[0u8; 2048]).build_disc();
    let mut sys = boot_opt(
        Board::EarlyTop,
        disc,
        NgcdOptions {
            speed: CdSpeed::X1_5,
            protection: ProtectionMode::Off,
            rules: ProtectionRules::empty(),
        },
        true,
    )
    .ok()
    .unwrap();
    let mut slot = sys.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys, |m| {
        dec_write(m, 1, 0x20);
        dec_write(m, 10, 0xa4);
        send_obs(m, &mut exec, [3, 0, 0, 0, 0, 2, 0, 0, 0, 0], 0);
    });
    let period = CdSpeed::X1_5.data_period(Board::EarlyTop);
    let mut at = period * 2;
    run(&mut sys, &mut exec, at, &mut slot);
    let before_pause: Vec<u32> = exec
        .obs
        .events
        .iter()
        .filter_map(|&(_, e)| match e {
            Event::NgcdSector { lba, .. } => Some(lba),
            _ => None,
        })
        .collect();
    assert!(!before_pause.is_empty());

    // Pause ($6) -> no further sectors publish during drain window.
    tamper(&mut sys, |m| {
        send_obs(m, &mut exec, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0], at);
    });
    let count_at_pause = exec
        .obs
        .events
        .iter()
        .filter(|&&(_, e)| matches!(e, Event::NgcdSector { .. }))
        .count();
    at += period * 4;
    run(&mut sys, &mut exec, at, &mut slot);
    let count_after_drain = exec
        .obs
        .events
        .iter()
        .filter(|&&(_, e)| matches!(e, Event::NgcdSector { .. }))
        .count();
    assert_eq!(count_at_pause, count_after_drain);

    // Resume ($7) -> continues from next sequential LBA with no gap or duplicate.
    tamper(&mut sys, |m| {
        send_obs(m, &mut exec, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0], at);
    });
    at += period * 2;
    run(&mut sys, &mut exec, at, &mut slot);
    let all_lbas: Vec<u32> = exec
        .obs
        .events
        .iter()
        .filter_map(|&(_, e)| match e {
            Event::NgcdSector { lba, .. } => Some(lba),
            _ => None,
        })
        .collect();
    assert!(all_lbas.len() > count_after_drain);
    for pair in all_lbas.windows(2) {
        assert_eq!(
            pair[1],
            pair[0] + 1,
            "expected contiguous LBAs across pause/resume: {all_lbas:?}"
        );
    }
}

#[test]
fn audio_only_cdda_pcm_invariant_across_speeds() {
    let disc = OptFixture::new(0x55, 999, &[0u8; 2048]).build_disc();
    let run_speed = |speed| {
        let mut sys = boot_opt(
            Board::Cdz,
            disc.clone(),
            NgcdOptions {
                speed,
                protection: ProtectionMode::Off,
                rules: ProtectionRules::empty(),
            },
            true,
        )
        .ok()
        .unwrap();
        let mut slot = sys.slot();
        let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
        // Play track 2 (audio) at MSF 00:07:25 (frame 550 = AUDIO_START).
        tamper(&mut sys, |m| {
            send_obs(m, &mut exec, [3, 0, 0, 0, 0, 7, 2, 5, 0, 0], 0);
        });
        let mut audio = CaptureAudio::default();
        let end = Time::ngcd(Grid::FIELD * 4);
        assert!(matches!(
            sys.run_ngcd_with_audio(&mut Play, end, &mut slot, &mut audio),
            RunOutcome::Reached(c) if c == end
        ));
        (audio.1, audio.0)
    };

    let native = run_speed(CdSpeed::Native);
    assert!(!native.1.is_empty());
    for speed in CdSpeed::ALL {
        assert_eq!(native, run_speed(speed), "CD-DA diverged at {speed:?}");
    }
}

#[test]
fn protection_recognition_off_override_and_on_unavailable() {
    let disc = OptFixture::new(0x61, 999, &[0u8; 2048]).build_disc();
    let data_hash = disc.data_track_user_sha256().unwrap();

    // 1) Protection Off (generic $02)
    let mut sys_off = boot_opt(Board::Cdz, disc.clone(), NgcdOptions::default(), false)
        .ok()
        .unwrap();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    let resp = tamper(&mut sys_off, |m| query_obs(m, &mut exec, 7, 0));
    assert_eq!(resp[0], 9);
    assert_eq!(resp[1], 7);
    assert_eq!((resp[2] << 4) | resp[3], 0x02);
    assert!(exec.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionSubstitution {
            reason: NgcdProtectionReason::Recognition,
            ..
        }
    )));
    assert!(exec.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::HardwareHypothesis {
            id: HackId::NgcdProtectionBypass,
            ..
        }
    )));

    // 2) Protection Off with hash-scoped override ($0F)
    let mut rules = ProtectionRules::empty();
    rules.recognition.push(RecognitionRule {
        key: ProtectionRuleKey::UserSha256(data_hash),
        verified: true,
        board: Some(Board::Cdz),
        system_sha256: None,
        payload_byte: 0x0f,
    });
    let mut sys_ovr = boot_opt(
        Board::Cdz,
        disc.clone(),
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::Off,
            rules,
        },
        false,
    )
    .ok()
    .unwrap();
    let mut exec_ovr = Inspect::trace(Trace::default(), TableKind::Fast);
    let resp_ovr = tamper(&mut sys_ovr, |m| query_obs(m, &mut exec_ovr, 7, 0));
    assert_eq!((resp_ovr[2] << 4) | resp_ovr[3], 0x0f);

    // 3) Protection On -> $00 payload + PhysicalRecognition evidence unavailable
    let mut sys_on = boot_opt(
        Board::Cdz,
        disc.clone(),
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::empty(),
        },
        false,
    )
    .ok()
    .unwrap();
    let mut exec_on = Inspect::trace(Trace::default(), TableKind::Fast);
    let resp_on = tamper(&mut sys_on, |m| query_obs(m, &mut exec_on, 7, 0));
    assert_eq!((resp_on[2] << 4) | resp_on[3], 0x00);
    assert!(sys_on.ngcd_protection_status().any_evidence_unavailable());
    assert!(exec_on.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionEvidenceUnavailable {
            layer: NgcdProtectionLayer::PhysicalRecognition,
            ..
        }
    )));

    // 4) Non-CDZ board without a board-matched override does NOT return generic $02 or fire HACK-0026.
    let mut sys_top = boot_opt(Board::EarlyTop, disc, NgcdOptions::default(), false)
        .ok()
        .unwrap();
    let mut exec_top = Inspect::trace(Trace::default(), TableKind::Fast);
    let resp_top = tamper(&mut sys_top, |m| query_obs(m, &mut exec_top, 7, 0));
    assert_eq!((resp_top[2] << 4) | resp_top[3], 0x00);
    assert_eq!(sys_top.ngcd_protection_status().fired_reasons, 0);
    assert!(!exec_top.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionSubstitution {
            reason: NgcdProtectionReason::Recognition,
            ..
        }
    )));
}

#[test]
fn firmware_classification_builtin_rules_binding_and_unknown_evidence_fallback() {
    // Built-in position rules bind stock board/BIOS pairs and overlays bind TOP-SPD.
    for rule in ProtectionRules::builtin().position_index {
        let board = rule.board.expect("built-in position rule binds a board");
        let system = rule
            .system_sha256
            .expect("built-in position rule binds a BIOS");
        assert_eq!(classify_firmware(board, system), NgcdFirmwareClass::Stock);
        assert!(rule.lba_min <= rule.lba_max);
    }

    // Firmware classification: Stock vs Universe vs DiagnosticOverride.
    for row in SPEED_ALLOWLIST {
        let class = classify_firmware(row.board, row.system_sha256);
        if row.bios_label.starts_with("Universe") {
            assert_eq!(class, NgcdFirmwareClass::Universe);
        } else if row.board == Board::LateTop {
            assert_eq!(class, NgcdFirmwareClass::DiagnosticOverride);
        } else {
            assert_eq!(class, NgcdFirmwareClass::Stock);
        }
    }
    assert_eq!(
        classify_firmware(Board::Cdz, firmware(&STOP_CPU).identity().system_sha256),
        NgcdFirmwareClass::DiagnosticOverride
    );

    // Core fallback for CdMedia without an attached evidence view reports Unknown (never SuppliedRaw)
    // and emits RawMainChannelParity unavailable under Protection On.
    let raw_source = Arc::new(OptFixture::new(0xa5, 999, &[0u8; 2048]));
    let unbacked_ev_media = CdMedia::new(
        Box::new([CdTrack {
            start: 0,
            index_one: FIRST,
            data: true,
        }]),
        AUDIO_START,
    )
    .unwrap()
    .with_frame_source(raw_source)
    .unwrap();
    let disc = Disc::new(unbacked_ev_media).unwrap();
    assert_eq!(
        disc.sector_evidence(FIRST).unwrap().main,
        MainChannelEvidence::Unknown
    );
    let mut sys = boot_opt(
        Board::Cdz,
        disc,
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::empty(),
        },
        false,
    )
    .ok()
    .unwrap();
    let mut slot = sys.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys, |m| {
        dec_write(m, 1, 0x20);
        dec_write(m, 10, 0x84);
        send_obs(m, &mut exec, [3, 0, 0, 0, 0, 2, 0, 0, 0, 0], 0);
    });
    let at = CdSpeed::Native.data_period(Board::Cdz) + 1;
    run(&mut sys, &mut exec, at, &mut slot);
    assert!(exec.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionEvidenceUnavailable {
            layer: NgcdProtectionLayer::RawMainChannelParity,
            ..
        }
    )));
}

#[test]
#[allow(clippy::too_many_lines)]
fn protection_position_index_evidence_precedence_and_on_vs_off() {
    // Seek/Play LBA 305 (MSF = 150 + 305 = 455 -> 00:06:05), where synthesized index = 1 + 305/300 = 2.
    let seek_lba305 = [3, 0, 0, 0, 0, 6, 0, 5, 0, 0];

    // A) Absent subcode + Protection Off + matching PositionIndexRule -> synthesized index 02.
    let disc_absent = OptFixture::new(0x71, 999, &[0u8; 2048]).build_disc();
    let mut rules = ProtectionRules::empty();
    let system_sha256 = firmware(&STOP_CPU).identity().system_sha256;
    rules.position_index.push(PositionIndexRule {
        key: ProtectionRuleKey::RedumpSha1(disc_absent.data_track_raw_sha1().unwrap()),
        verified: false,
        board: Some(Board::EarlyTop),
        system_sha256: Some(system_sha256),
        lba_min: 0,
        lba_max: 399,
    });
    let mut cooked = OptFixture::new(0x71, 999, &[0u8; 2048]);
    cooked.main_ev = MainChannelEvidence::ReconstructedCooked;
    let cooked = cooked.build_disc();
    assert_eq!(
        disc_absent.data_track_user_sha256(),
        cooked.data_track_user_sha256()
    );
    assert!(
        rules
            .match_position_index(&cooked, Board::EarlyTop, system_sha256, 305)
            .is_none()
    );
    assert!(
        rules
            .match_position_index(&disc_absent, Board::Front, system_sha256, 305)
            .is_none()
    );
    assert!(
        rules
            .match_position_index(&disc_absent, Board::EarlyTop, [0; 32], 305)
            .is_none()
    );
    let mut sys_off = boot_opt(
        Board::EarlyTop,
        disc_absent.clone(),
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::Off,
            rules: rules.clone(),
        },
        false,
    )
    .ok()
    .unwrap();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys_off, |m| send_obs(m, &mut exec, seek_lba305, 0));
    let resp = tamper(&mut sys_off, |m| query_obs(m, &mut exec, 2, 0));
    assert_eq!(
        (resp[4] << 4) | resp[5],
        0x02,
        "expected synthesized BCD index 02, got {resp:02x?}"
    );
    assert!(exec.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionSubstitution {
            reason: NgcdProtectionReason::PositionIndex,
            ..
        }
    )));

    // B) Absent subcode + Protection On -> index 01 (no synthesis) + SubcodeQ evidence unavailable.
    let mut sys_on = boot_opt(
        Board::EarlyTop,
        disc_absent,
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules,
        },
        false,
    )
    .ok()
    .unwrap();
    let mut exec_on = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys_on, |m| send_obs(m, &mut exec_on, seek_lba305, 0));
    let resp_on = tamper(&mut sys_on, |m| query_obs(m, &mut exec_on, 2, 0));
    assert_eq!((resp_on[4] << 4) | resp_on[5], 0x01);
    assert!(exec_on.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionEvidenceUnavailable {
            layer: NgcdProtectionLayer::SubcodeQ,
            ..
        }
    )));

    // C) Valid Q subcode with index 07 takes precedence over synthesis even under Protection Off!
    let mut fix_q = OptFixture::new(0x72, 999, &[0u8; 2048]);
    fix_q.valid_q_index = Some(7);
    let disc_q = fix_q.build_disc();
    let mut rules_q = ProtectionRules::empty();
    rules_q.position_index.push(PositionIndexRule {
        key: ProtectionRuleKey::UserSha256(disc_q.data_track_user_sha256().unwrap()),
        verified: true,
        board: None,
        system_sha256: None,
        lba_min: 0,
        lba_max: 399,
    });
    let mut sys_q = boot_opt(
        Board::EarlyTop,
        disc_q,
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::Off,
            rules: rules_q,
        },
        false,
    )
    .ok()
    .unwrap();
    let mut exec_q = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys_q, |m| send_obs(m, &mut exec_q, seek_lba305, 0));
    let resp_q = tamper(&mut sys_q, |m| query_obs(m, &mut exec_q, 2, 0));
    assert_eq!(
        (resp_q[4] << 4) | resp_q[5],
        0x07,
        "valid Q must override synthesis"
    );
    assert!(!exec_q.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionSubstitution {
            reason: NgcdProtectionReason::PositionIndex,
            ..
        }
    )));

    // D) Authored CUE INDEX 05 takes precedence over synthesis without firing a substitution.
    let mut fix_cue = OptFixture::new(0x73, 999, &[0u8; 2048]);
    fix_cue.authored_index = Some(5);
    let disc_cue = fix_cue.build_disc();
    let mut rules_cue = ProtectionRules::empty();
    rules_cue.position_index.push(PositionIndexRule {
        key: ProtectionRuleKey::UserSha256(disc_cue.data_track_user_sha256().unwrap()),
        verified: true,
        board: None,
        system_sha256: None,
        lba_min: 0,
        lba_max: 399,
    });
    let mut sys_cue = boot_opt(
        Board::EarlyTop,
        disc_cue,
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::Off,
            rules: rules_cue,
        },
        false,
    )
    .ok()
    .unwrap();
    let mut exec_cue = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys_cue, |m| send_obs(m, &mut exec_cue, seek_lba305, 0));
    let resp_cue = tamper(&mut sys_cue, |m| query_obs(m, &mut exec_cue, 2, 0));
    assert_eq!((resp_cue[4] << 4) | resp_cue[5], 0x05);
}

fn iso_block(lba: u32, name: &[u8], file_lba: u32) -> Option<[u8; 2048]> {
    fn both32(dst: &mut [u8], value: u32) {
        dst[..4].copy_from_slice(&value.to_le_bytes());
        dst[4..8].copy_from_slice(&value.to_be_bytes());
    }

    fn entry(dst: &mut [u8], lba: u32, byte_len: u32, flags: u8, name: &[u8]) -> usize {
        let len = 33 + name.len() + usize::from(name.len().is_multiple_of(2));
        dst[0] = u8::try_from(len).unwrap();
        both32(&mut dst[2..10], lba);
        both32(&mut dst[10..18], byte_len);
        dst[25] = flags;
        dst[28..32].copy_from_slice(&[1, 0, 0, 1]);
        dst[32] = u8::try_from(name.len()).unwrap();
        dst[33..33 + name.len()].copy_from_slice(name);
        len
    }

    const ROOT: u32 = 20;
    let mut block = [0; 2048];
    match lba {
        16 => {
            block[..7].copy_from_slice(b"\x01CD001\x01");
            both32(&mut block[80..88], DATA_LEN);
            block[128..132].copy_from_slice(&[0, 8, 8, 0]);
            entry(&mut block[156..190], ROOT, 2048, 2, &[0]);
        }
        17 => block[..7].copy_from_slice(b"\xffCD001\x01"),
        ROOT => {
            let this = entry(&mut block, ROOT, 2048, 2, &[0]);
            let parent = entry(&mut block[this..], ROOT, 2048, 2, &[1]);
            entry(&mut block[this + parent..], file_lba, 64, 0, name);
        }
        _ => return None,
    }
    Some(block)
}

fn iso_cpy_disc(
    tag: u8,
    lba: u32,
    record: &[u8; 2048],
    file_name: &'static [u8],
    main: MainChannelEvidence,
) -> Disc {
    let mut fixture = OptFixture::new(tag, lba, record);
    fixture.iso_root_file = Some(file_name);
    fixture.main_ev = main;
    fixture.build_disc()
}

fn read_iso_record(
    disc: Disc,
    options: NgcdOptions,
    board: Board,
    stock: bool,
    probe: bool,
    ctrl0: u8,
    lba: u32,
) -> ([u8; 2048], bool) {
    let profile = Profile {
        board,
        region: Region::Japan,
    };
    let mut fw = firmware(&STOP_CPU);
    if stock {
        // Use the stock hash for rule selection with a synthetic stopped CPU.
        fw.identity.system_sha256 = SPEED_ALLOWLIST
            .iter()
            .find(|row| {
                row.board == board
                    && classify_firmware(board, row.system_sha256) == NgcdFirmwareClass::Stock
            })
            .expect("stock board fixture")
            .system_sha256;
    }
    let mut sys = System::ngcd_boot_with_options(
        profile,
        fw,
        None,
        NonZeroU64::MIN,
        Box::new([disc]),
        Some(0),
        options,
    )
    .unwrap();
    let mut slot = sys.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys, |m| {
        if probe {
            query_obs(m, &mut exec, 7, 0);
        }
        dec_write(m, 1, 0x20);
        dec_write(m, 10, ctrl0);
        let seconds = (lba + FIRST) / 75;
        let frames = (lba + FIRST) % 75;
        let digit = |n| u8::try_from(n).unwrap();
        send_obs(
            m,
            &mut exec,
            [
                3,
                0,
                0,
                0,
                digit(seconds / 10),
                digit(seconds % 10),
                digit(frames / 10),
                digit(frames % 10),
                0,
                0,
            ],
            0,
        );
    });
    run(
        &mut sys,
        &mut exec,
        CdSpeed::Native.data_period(board) + 1,
        &mut slot,
    );
    let payload = tamper(&mut sys, |m| {
        let offset = usize::from(dec_read_pt(m).wrapping_add(4));
        m.memory.ram[board::DECODER_RAM].bytes()[offset..offset + 2048]
            .try_into()
            .unwrap()
    });
    let applied = exec.obs.events.iter().any(|&(_, event)| {
        matches!(
            event,
            Event::NgcdProtectionSubstitution {
                reason: NgcdProtectionReason::BootRecordOverlay,
                lba: at_lba,
                request: at_ctrl0,
                ..
            } if (at_lba, at_ctrl0) == (lba, ctrl0)
        )
    });
    (payload, applied)
}

#[test]
fn kof98_cdz_boot_record_requires_recognition_and_exact_decoder_mode() {
    // Use the reference 790 probe and exact CTRL0 predicate with an authored payload.
    let mut record = [0; 2048];
    record[..8].copy_from_slice(b"CDZ TEST");
    let mut options = NgcdOptions::default();
    assert!(options.rules.boot_record_overlay.is_empty());
    options.rules.cdz_boot_record_sha256 = vec![Sha256::digest(record).into()];
    let lba = 23;
    let disc = iso_cpy_disc(
        0x98,
        lba,
        &record,
        b"CPY.TXT;1",
        MainChannelEvidence::SuppliedRaw,
    );

    for (protection, probe, ctrl0, applied) in [
        (ProtectionMode::Off, true, 0xa7, true),
        (ProtectionMode::Off, false, 0xa7, false),
        (ProtectionMode::Off, true, 0x84, false),
        (ProtectionMode::On, true, 0xa7, false),
    ] {
        options.protection = protection;
        let mut expected = record;
        expected[0x7ff] = u8::from(applied);
        assert_eq!(
            read_iso_record(
                disc.clone(),
                options.clone(),
                Board::Cdz,
                true,
                probe,
                ctrl0,
                lba
            ),
            (expected, applied)
        );
    }
}

#[test]
fn cdz_boot_record_follows_iso_extent_and_payload_across_pressings() {
    let mut record = [0; 2048];
    record[..8].copy_from_slice(b"CDZ TEST");
    let mut options = NgcdOptions::default();
    options.rules.cdz_boot_record_sha256 = vec![Sha256::digest(record).into()];
    let mut other_record = record;
    other_record[19] = 1;
    let raw = MainChannelEvidence::SuppliedRaw;
    let cooked = MainChannelEvidence::ReconstructedCooked;

    for (lba, name, payload, evidence, board, stock, applied) in [
        (
            23,
            b"CPY.TXT;1" as &[u8],
            &record,
            raw,
            Board::Cdz,
            true,
            true,
        ),
        (307, b"cpy.txt", &record, cooked, Board::Cdz, true, true),
        (
            23,
            b"CPY.TXT;1",
            &other_record,
            raw,
            Board::Cdz,
            true,
            false,
        ),
        (23, b"OTHER.TXT;1", &record, raw, Board::Cdz, true, false),
        (23, b"CPY.TXT;1", &record, raw, Board::Cdz, false, false),
        (23, b"CPY.TXT;1", &record, raw, Board::Front, true, false),
        (23, b"CPY.TXT;1", &record, raw, Board::EarlyTop, true, false),
    ] {
        let disc = iso_cpy_disc(0x99, lba, payload, name, evidence);
        let mut expected = *payload;
        expected[0x7ff] = u8::from(applied);
        assert_eq!(
            read_iso_record(disc, options.clone(), board, stock, true, 0xa7, lba),
            (expected, applied),
            "LBA {lba}, file {name:?}, board {board:?}, stock {stock}"
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn protection_boot_record_overlay_one_shot_negative_twins_restore_and_cooked_on() {
    let mut record = [0u8; 2048];
    record[0..8].copy_from_slice(b"SYNTHREC");
    record[0x7ff] = 0x00;
    let record_hash: [u8; 32] = Sha256::digest(record).into();

    let disc = OptFixture::new(0x81, 10, &record).build_disc();
    let disc_hash = disc.data_track_user_sha256().unwrap();

    let rule = BootRecordOverlayRule {
        key: ProtectionRuleKey::UserSha256(disc_hash),
        verified: true,
        record_sha256: record_hash,
        board: Board::Cdz,
        system_sha256: None,
        lba: 10,
        ctrl0_mask: 0x84,
        ctrl0_value: 0x84,
        payload_offset: 0x7ff,
        expected_byte: 0x00,
        replacement_byte: 0x01,
        require_recognition_probe: true,
    };
    let mut rules = ProtectionRules::empty();
    rules.boot_record_overlay.push(rule);

    let read_lba10_byte = |sys: &mut System<Ngcd>,
                           exec: &mut Inspect<Trace>,
                           slot: &mut Slot<NgcdMachine>,
                           at: &mut u64|
     -> u8 {
        tamper(sys, |m| {
            dec_write(m, 1, 0x20);
            dec_write(m, 10, 0xa7);
            // Seek/Play LBA 10 (frame 160 = 00:02:10).
            send_obs(m, exec, [3, 0, 0, 0, 0, 2, 1, 0, 0, 0], *at);
        });
        *at += CdSpeed::Native.data_period(Board::Cdz) + 1;
        run(sys, exec, *at, slot);
        let pt = tamper(sys, dec_read_pt);
        let off = usize::from(pt.wrapping_add(4 + 0x7ff));
        sys.machine().memory.ram[super::board::DECODER_RAM].bytes()[off]
    };

    // 1) Positive case: recognition probed + Off -> first read applies overlay, second read does NOT.
    let mut sys = boot_opt(
        Board::Cdz,
        disc.clone(),
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::Off,
            rules: rules.clone(),
        },
        false,
    )
    .ok()
    .unwrap();
    let mut slot = sys.slot();
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut at = 0u64;
    let _ = tamper(&mut sys, |m| query_obs(m, &mut exec, 7, 0));
    assert_eq!(
        read_lba10_byte(&mut sys, &mut exec, &mut slot, &mut at),
        0x01
    );
    assert!(exec.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionSubstitution {
            reason: NgcdProtectionReason::BootRecordOverlay,
            lba: 10,
            ..
        }
    )));

    // Save/restore via Slot AND File must preserve the consumed one-shot latch!
    let mut saved_slot = sys.slot();
    sys.save(&mut saved_slot).unwrap();
    let saved_file = save_file_bytes(&mut sys);
    assert_eq!(
        read_lba10_byte(&mut sys, &mut exec, &mut slot, &mut at),
        0x00
    );

    sys.load(&mut saved_slot).unwrap();
    assert!(sys.machine().controls.decoder.boot_overlay_consumed);
    load_file_bytes(&mut sys, &saved_file).unwrap();
    assert!(sys.machine().controls.decoder.boot_overlay_consumed);

    // 2) Negative twin: Protection On does NOT modify byte.
    let mut sys_on = boot_opt(
        Board::Cdz,
        disc,
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: rules.clone(),
        },
        false,
    )
    .ok()
    .unwrap();
    let mut slot_on = sys_on.slot();
    let mut exec_on = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut at_on = 0u64;
    let _ = tamper(&mut sys_on, |m| query_obs(m, &mut exec_on, 7, 0));
    assert_eq!(
        read_lba10_byte(&mut sys_on, &mut exec_on, &mut slot_on, &mut at_on),
        0x00
    );

    // 3) Negative twin: wrong record SHA-256 on same disc hash does NOT apply.
    let mut bad_record = record;
    bad_record[16] = 0xfe;
    let bad_disc = OptFixture::new(0x81, 10, &bad_record).build_disc();
    let mut bad_rules = rules;
    bad_rules.boot_record_overlay[0].key =
        ProtectionRuleKey::UserSha256(bad_disc.data_track_user_sha256().unwrap());
    let mut sys_bad = boot_opt(
        Board::Cdz,
        bad_disc,
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::Off,
            rules: bad_rules,
        },
        false,
    )
    .ok()
    .unwrap();
    let mut slot_bad = sys_bad.slot();
    let mut exec_bad = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut at_bad = 0u64;
    let _ = tamper(&mut sys_bad, |m| query_obs(m, &mut exec_bad, 7, 0));
    assert_eq!(
        read_lba10_byte(&mut sys_bad, &mut exec_bad, &mut slot_bad, &mut at_bad),
        0x00
    );

    // 4) Cooked media + Protection On + correction bypassed emits RawMainChannelParity unavailable.
    let mut fix_cooked = OptFixture::new(0x82, 10, &record);
    fix_cooked.main_ev = MainChannelEvidence::ReconstructedCooked;
    let cooked_disc = fix_cooked.build_disc();
    let mut sys_cooked = boot_opt(
        Board::Cdz,
        cooked_disc,
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::empty(),
        },
        false,
    )
    .ok()
    .unwrap();
    let mut slot_c = sys_cooked.slot();
    let mut exec_c = Inspect::trace(Trace::default(), TableKind::Fast);
    tamper(&mut sys_cooked, |m| {
        dec_write(m, 1, 0x20);
        dec_write(m, 10, 0x84); // DECEN | WRRQ, ECOR=0 (correction bypassed)
        send_obs(m, &mut exec_c, [3, 0, 0, 0, 0, 2, 1, 0, 0, 0], 0);
    });
    let at_c = CdSpeed::Native.data_period(Board::Cdz) + 1;
    run(&mut sys_cooked, &mut exec_c, at_c, &mut slot_c);
    assert!(exec_c.obs.events.iter().any(|&(_, e)| matches!(
        e,
        Event::NgcdProtectionEvidenceUnavailable {
            layer: NgcdProtectionLayer::RawMainChannelParity,
            ..
        }
    )));
}

#[test]
fn file_state_rejects_mismatched_speed_protection_and_rules() {
    let disc = OptFixture::new(0x91, 999, &[0u8; 2048]).build_disc();
    let mut sys_off = boot_opt(Board::Cdz, disc.clone(), NgcdOptions::default(), false)
        .ok()
        .unwrap();
    let file_off = save_file_bytes(&mut sys_off);

    // Protection mismatch rejected.
    let mut sys_on = boot_opt(
        Board::Cdz,
        disc.clone(),
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::builtin(),
        },
        false,
    )
    .ok()
    .unwrap();
    assert!(load_file_bytes(&mut sys_on, &file_off).is_err());

    // Speed mismatch rejected.
    let mut sys_x2 = boot_opt(
        Board::Cdz,
        disc.clone(),
        NgcdOptions {
            speed: CdSpeed::X2,
            protection: ProtectionMode::Off,
            rules: ProtectionRules::builtin(),
        },
        true,
    )
    .ok()
    .unwrap();
    assert!(load_file_bytes(&mut sys_x2, &file_off).is_err());

    // Rules digest mismatch rejected.
    let mut custom_rules = ProtectionRules::empty();
    custom_rules.recognition.push(RecognitionRule {
        key: ProtectionRuleKey::UserSha256([0xaa; 32]),
        verified: true,
        board: None,
        system_sha256: None,
        payload_byte: 0x0f,
    });
    let mut sys_rules = boot_opt(
        Board::Cdz,
        disc,
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::Off,
            rules: custom_rules,
        },
        false,
    )
    .ok()
    .unwrap();
    assert!(load_file_bytes(&mut sys_rules, &file_off).is_err());
}
