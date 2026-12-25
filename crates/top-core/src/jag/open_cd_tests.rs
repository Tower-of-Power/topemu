// SPDX-License-Identifier: MPL-2.0
//! Host tests for the TopEmu open Jaguar CD expansion ROM (`firmware/jag-open-cd`)
//! on the real Jaguar core (68000, Tom, Jerry, GPU, Butch and CD drive).

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;

use top_time::Time;

use super::{
    Board, Console, Expansion, Firmware, Jag, OPEN_CD_SHA1, Profile, firmware::Image, open_boot,
    open_cd,
};
use crate::{
    CdIndex, CdLayout, CdMedia, CdRawStatus, CdSector, CdSession, CdTrack, CdTrackExtent, Play,
    RunOutcome, System,
};

const MAILBOX_ADDR: u32 = 0x10_0000;
const MAILBOX: usize = 0x10_0000;
const DONE_MARK: [u8; 4] = *b"OCOK";

/// Minimal synthetic console ROM that mirrors `open_boot`'s hand-off to an
/// 8-bit expansion ROM at `$802000` without spending one emulated second
/// clearing 2 MiB of DRAM.
fn fast_console_rom() -> Vec<u8> {
    let mut rom = vec![0xff; 0x2_0000];
    rom[0..4].copy_from_slice(&0x0000_4000_u32.to_be_bytes()); // SSP
    rom[4..8].copy_from_slice(&0x00e0_0008_u32.to_be_bytes()); // PC
    let code: &[u8] = &[
        0x33, 0xfc, 0x18, 0x61, 0x00, 0xf0, 0x00, 0x00, // MOVE.W #$1861,MEMCON1 (8-bit ROM)
        0x33, 0xfc, 0x35, 0xcc, 0x00, 0xf0, 0x00, 0x02, // MOVE.W #$35CC,MEMCON2
        0x33, 0xfc, 0x06, 0xc1, 0x00, 0xf0, 0x00, 0x28, // MOVE.W #$06C1,VMODE
        0x4e, 0xf9, 0x00, 0x80, 0x20, 0x00, //             JMP $802000
    ];
    rom[8..8 + code.len()].copy_from_slice(code);
    rom
}

fn cd_system(console: &[u8], disc: CdMedia) -> System<Jag> {
    let mut fw = Firmware::synthetic_cd(console, &open_cd::image());
    fw.profile = Profile {
        board: Board::Cd,
        ..Profile::default()
    };
    System::jag_power_on_with_discs(fw, None, Arc::from([disc]), 0, NonZeroU64::MIN).unwrap()
}

/// Write big-endian guest bytes into a raw CD sector starting at `byte_offset`
/// (with `byte_offset % 4 == 2` so Butch's FIFO delivers long-aligned words).
fn write_guest_to_sectors(
    sectors: &mut [CdSector],
    start_frame: usize,
    offset: usize,
    guest: &[u8],
) {
    let mut frame = start_frame;
    let mut pos = offset;
    for pair in guest.chunks_exact(2) {
        if pos >= 2352 {
            frame += 1;
            pos = 0;
        }
        sectors[frame].raw[pos] = pair[1];
        sectors[frame].raw[pos + 1] = pair[0];
        pos += 2;
    }
}

fn track_extent(start: u32, stored_start: u32, index_one: u32, end: u32) -> CdTrackExtent {
    let indices: Box<[CdIndex]> = if start < index_one {
        Box::new([
            CdIndex {
                number: 0,
                absolute: start,
            },
            CdIndex {
                number: 1,
                absolute: index_one,
            },
        ])
    } else {
        Box::new([CdIndex {
            number: 1,
            absolute: index_one,
        }])
    };
    CdTrackExtent {
        start,
        stored_start,
        index_one,
        program_end: end,
        raw_program_end: end,
        end,
        indices,
        stored_pregap: CdRawStatus::Stored,
        virtual_pregap: CdRawStatus::Synthesized,
    }
}

/// Build a synthetic two-session disc whose boot track (session 1, track 2)
/// carries the standard 96-byte Atari header (`ATRI` x 16 + 32-byte magic),
/// `entry`, `payload.len()`, and `payload`, plus an optional third track with
/// custom test data for `CD_init`/`CD_initf`/`CD_initm` tests.
fn two_session_disc(entry: u32, payload: &[u8], extra_track_data: Option<&[u8]>) -> CdMedia {
    let has_t3 = extra_track_data.is_some();
    let s1_start = 160_u32;
    let t2_index = 166_u32; // 6 frames of session-1 pregap (160..165)
    let t3_index = 172_u32;
    let s1_end = if has_t3 { 180 } else { 172 };

    let sessions = [
        CdSession {
            first_track: 1,
            last_track: 1,
            start: 0,
            lead_out: 154,
        },
        CdSession {
            first_track: 2,
            last_track: if has_t3 { 3 } else { 2 },
            start: s1_start,
            lead_out: s1_end,
        },
    ];
    let mut tracks = vec![
        CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        },
        CdTrack {
            start: s1_start,
            index_one: t2_index,
            data: false,
        },
    ];
    let t2_end = if has_t3 { t3_index } else { s1_end };
    let mut extents = vec![
        track_extent(0, 150, 150, 154),
        track_extent(s1_start, s1_start, t2_index, t2_end),
    ];
    if has_t3 {
        tracks.push(CdTrack {
            start: t3_index,
            index_one: t3_index,
            data: false,
        });
        extents.push(track_extent(t3_index, t3_index, t3_index, s1_end));
    }
    let layout = CdLayout::new(Box::new(sessions), extents.into_boxed_slice()).unwrap();

    let mut guest = b"ATRI".repeat(16);
    guest.extend_from_slice(b"ATARI APPROVED DATA HEADER ATRI ");
    guest.extend_from_slice(&entry.to_be_bytes());
    guest.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
    guest.extend_from_slice(payload);
    if guest.len() % 2 != 0 {
        guest.push(0);
    }

    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        };
        s1_end as usize
    ];
    write_guest_to_sectors(&mut sectors, t2_index as usize, 10, &guest);
    if let Some(extra) = extra_track_data {
        write_guest_to_sectors(&mut sectors, t3_index as usize, 10, extra);
    }

    CdMedia::with_layout(tracks.into_boxed_slice(), Arc::new(layout))
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap()
}

fn single_session_audio_disc() -> CdMedia {
    let sessions = [CdSession {
        first_track: 1,
        last_track: 1,
        start: 0,
        lead_out: 158,
    }];
    let tracks = [CdTrack {
        start: 0,
        index_one: 150,
        data: false,
    }];
    let extents = [track_extent(0, 150, 150, 158)];
    let layout = CdLayout::new(Box::new(sessions), Box::new(extents)).unwrap();
    let sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        };
        158
    ];
    CdMedia::with_layout(Box::new(tracks), Arc::new(layout))
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap()
}

fn run_until_done(sys: &mut System<Jag>, max_sectors: u64) -> bool {
    let mut recovery = sys.slot();
    let sector = sys.jag_timebase().sector_period(false);
    for step in 1..=max_sectors {
        let cut = Time::jag(step * sector);
        assert!(matches!(
            sys.run_until(&mut Play, cut, &mut recovery),
            RunOutcome::Reached(reached) if reached == cut
        ));
        if sys.jag_dram()[MAILBOX..MAILBOX + 4] == DONE_MARK {
            return true;
        }
    }
    false
}

/// Guest 68000 payload that records entry state (`A0`, `SR`, `SP`, `$3004`,
/// `$100` vector) at `$100004..$100017`, then writes `DONE_MARK` at `$100000`.
fn state_probe_payload() -> Vec<u8> {
    vec![
        0x23, 0xc8, 0x00, 0x10, 0x00, 0x04, // MOVE.L A0,$100004
        0x40, 0xf9, 0x00, 0x10, 0x00, 0x08, // MOVE.W SR,$100008
        0x33, 0xf8, 0x30, 0x04, 0x00, 0x10, 0x00, 0x0a, // MOVE.W $3004.W,$10000A
        0x23, 0xcf, 0x00, 0x10, 0x00, 0x0c, // MOVE.L SP,$10000C
        0x23, 0xf8, 0x01, 0x00, 0x00, 0x10, 0x00, 0x10, // MOVE.L $100.W,$100010
        0x23, 0xfc, b'O', b'C', b'O', b'K', 0x00, 0x10, 0x00, 0x00, // MOVE.L #'OCOK',$100000
        0x60, 0xfe, // BRA.S .
    ]
}

fn emit_jsr(buf: &mut Vec<u8>, addr: u32) {
    buf.extend_from_slice(&[0x4e, 0xb9]);
    buf.extend_from_slice(&addr.to_be_bytes());
}

fn emit_move_l_d(buf: &mut Vec<u8>, reg: u8, val: u32) {
    buf.extend_from_slice(&[0x20 | (reg << 1), 0x3c]);
    buf.extend_from_slice(&val.to_be_bytes());
}

fn emit_move_l_a(buf: &mut Vec<u8>, reg: u8, val: u32) {
    buf.extend_from_slice(&[0x20 | (reg << 1), 0x7c]);
    buf.extend_from_slice(&val.to_be_bytes());
}

fn emit_move_w_d0(buf: &mut Vec<u8>, val: u16) {
    buf.extend_from_slice(&[0x30, 0x3c]);
    buf.extend_from_slice(&val.to_be_bytes());
}

fn emit_move_l_abs(buf: &mut Vec<u8>, val: u32, addr: u32) {
    buf.extend_from_slice(&[0x23, 0xfc]);
    buf.extend_from_slice(&val.to_be_bytes());
    buf.extend_from_slice(&addr.to_be_bytes());
}

fn emit_branch_back(buf: &mut Vec<u8>, op: u8, target: usize) {
    let cur = isize::try_from(buf.len() + 2).unwrap();
    let dst = isize::try_from(target).unwrap();
    let disp = i8::try_from(dst - cur).unwrap().to_be_bytes()[0];
    buf.extend_from_slice(&[op, disp]);
}

struct TransferCall {
    init_slot: u32,
    block: u32,
    dest: u32,
    end: u32,
    marker: u32,
    circ_n: u32,
    target: u32,
}

fn emit_transfer(code: &mut Vec<u8>, call: &TransferCall) {
    emit_move_l_a(code, 0, call.block);
    emit_jsr(code, call.init_slot);
    emit_move_l_a(code, 0, call.dest);
    emit_move_l_a(code, 1, call.end);
    emit_move_l_d(code, 0, 0x0000_0216); // 00:02:22 = frame 172 (track 3)
    emit_move_l_d(code, 1, call.marker);
    emit_move_l_d(code, 2, call.circ_n);
    emit_jsr(code, 0x303c); // CD_read
    let loop_pos = code.len();
    emit_jsr(code, 0x304e); // CD_ptr -> A0
    code.extend_from_slice(&[0xb1, 0xfc]); // CMPA.L #target, A0
    code.extend_from_slice(&call.target.to_be_bytes());
    emit_branch_back(code, 0x65, loop_pos); // BCS.S loop_pos
    emit_jsr(code, 0x3042); // CD_uread
    emit_move_w_d0(code, 1);
    emit_jsr(code, 0x301e); // CD_stop(wait=1)
}

/// Build the 68000 payload that tests `CD_init`, `CD_initf`, `CD_initm`
/// (linear and circular) and every remaining non-lid BIOS slot.
fn build_gpu_transfer_payload() -> Vec<u8> {
    let mut code = Vec::new();
    emit_move_l_abs(&mut code, 0x00f0_3050, 0x00f0_2110); // G_PC = $F03050
    emit_move_l_abs(&mut code, 0x0000_0001, 0x00f0_2114); // G_CTRL = 1

    // 1. CD_init ($3000): raw transfer to $020000..$020100.
    emit_transfer(
        &mut code,
        &TransferCall {
            init_slot: 0x3000,
            block: 0x00f0_3200,
            dest: 0x2_0000,
            end: 0x2_0100,
            marker: 0,
            circ_n: 0,
            target: 0x2_00fc,
        },
    );
    // 2. CD_initf ($3066): fast burst transfer to $021000..$021100.
    emit_transfer(
        &mut code,
        &TransferCall {
            init_slot: 0x3066,
            block: 0x00f0_3400,
            dest: 0x2_1000,
            end: 0x2_1100,
            marker: 0,
            circ_n: 0,
            target: 0x2_10fc,
        },
    );
    // 3. CD_initm ($3060) linear: search for 'MARK', store 128 bytes at $022000.
    emit_transfer(
        &mut code,
        &TransferCall {
            init_slot: 0x3060,
            block: 0x00f0_3600,
            dest: 0x2_2000,
            end: 0x2_2080,
            marker: 0x4d41_524b,
            circ_n: 0,
            target: 0x2_207c,
        },
    );
    // 4. CD_initm ($3060) circular: 64-byte buffer (N=6) at $023000, wait for wrap.
    emit_move_l_a(&mut code, 0, 0x00f0_3600);
    emit_jsr(&mut code, 0x3060);
    emit_move_l_a(&mut code, 0, 0x2_3000);
    emit_move_l_a(&mut code, 1, 0x2_3080);
    emit_move_l_d(&mut code, 0, 0x0000_0216);
    emit_move_l_d(&mut code, 1, 0x4d41_524b);
    emit_move_l_d(&mut code, 2, 6);
    emit_jsr(&mut code, 0x303c);
    let wrap_loop = code.len();
    code.extend_from_slice(&[
        0x0c, 0xb9, 0xc0, 0xde, 0x00, 0x10, 0x00, 0x02, 0x30,
        0x00, // CMPI.L #$C0DE0010,$023000
    ]);
    emit_branch_back(&mut code, 0x66, wrap_loop); // BNE.S wrap_loop
    emit_jsr(&mut code, 0x3042);
    emit_move_w_d0(&mut code, 1);
    emit_jsr(&mut code, 0x301e);

    // 5. Remaining non-lid BIOS slots.
    for (slot, d0) in [
        (0x3006_u32, 0_u16), // CD_mode (1x audio)
        (0x3054, 1),         // CD_osamp(1)
        (0x3012, 1),         // CD_jeri(1)
        (0x3012, 0),         // CD_jeri(0)
        (0x3024, 1),         // CD_mute(1)
        (0x302a, 1),         // CD_umute(1)
        (0x3030, 1),         // CD_paus(1)
        (0x3036, 1),         // CD_upaus(1)
    ] {
        emit_move_w_d0(&mut code, d0);
        emit_jsr(&mut code, slot);
    }
    emit_move_w_d0(&mut code, 1);
    emit_move_l_d(&mut code, 1, 0);
    emit_jsr(&mut code, 0x3018); // CD_spin(wait=1, session=0)
    emit_move_l_d(&mut code, 0, 0x8000_0200); // Just Seek 00:02:00
    emit_jsr(&mut code, 0x303c); // CD_read
    emit_jsr(&mut code, 0x300c); // CD_ack
    emit_move_l_a(&mut code, 0, 0x2_4000);
    emit_jsr(&mut code, 0x305a); // CD_getoc
    emit_move_w_d0(&mut code, 1);
    emit_jsr(&mut code, 0x301e); // CD_stop(1)

    emit_move_l_abs(&mut code, u32::from_be_bytes(DONE_MARK), MAILBOX_ADDR);
    code.extend_from_slice(&[0x60, 0xfe]); // BRA.S .
    code
}

#[test]
fn open_cd_rom_matches_pinned_sha256_and_header() {
    let image = open_cd::image();
    assert_eq!(image.len(), 0x4_0000);
    let sha256 = alloc::format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&image));
    let pinned = include_str!("../../../../firmware/jag-open-cd/sha256")
        .lines()
        .find(|line| line.ends_with("  rom.bin"))
        .and_then(|line| line.split_whitespace().next());
    assert_eq!(pinned, Some(sha256.as_str()));
    assert_eq!(
        alloc::format!("{:x}", <sha1::Sha1 as sha1::Digest>::digest(&image)),
        OPEN_CD_SHA1
    );
    assert_eq!(&image[0x400..0x404], &0x0000_0000_u32.to_be_bytes());
    assert_eq!(&image[0x404..0x408], &0x0080_2000_u32.to_be_bytes());
    assert_eq!(&image[0x408..0x40c], &0x0000_0001_u32.to_be_bytes());
}

#[test]
fn open_cd_boots_two_session_disc_at_4000_with_entry_state() {
    let payload = state_probe_payload();
    let disc = two_session_disc(0x4000, &payload, None);
    let mut sys = cd_system(&fast_console_rom(), disc);
    assert!(
        run_until_done(&mut sys, 120),
        "open CD ROM did not enter $4000 boot track"
    );

    let dram = sys.jag_dram();
    assert_eq!(&dram[0x10_0004..0x10_0008], &0x0000_4000_u32.to_be_bytes());
    assert_eq!(&dram[0x10_0008..0x10_000a], &[0x20, 0x00]); // SR = $2000
    assert_eq!(&dram[0x10_000a..0x10_000c], &[0x04, 0x05]); // BIOS version $0405
    assert_eq!(&dram[0x10_000c..0x10_0010], &0x0020_0000_u32.to_be_bytes()); // SSP = $200000
    let vec100 = u32::from_be_bytes(dram[0x10_0010..0x10_0014].try_into().unwrap());
    assert!((0x3a00..0x3e00).contains(&vec100), "vec100=${vec100:06X}");

    // STOP object list at $3AF0 and TOC at $2C00 (two sessions, session bytes 0 and 1).
    assert_eq!(&dram[0x3af0..0x3af8], &[0, 0, 0, 0, 0, 0, 0, 4]);
    assert_eq!(dram[0x2c02], 1); // first track
    assert_eq!(dram[0x2c03], 2); // last track
    assert_eq!(dram[0x2c04], 2); // number of sessions
    assert_eq!(dram[0x2c08], 1); // track 1 number
    assert_eq!(dram[0x2c0c], 0); // track 1 session 0
    assert_eq!(dram[0x2c10], 2); // track 2 number
    assert_eq!(dram[0x2c14], 1); // track 2 session 1

    assert_eq!(&dram[0x4000..0x4000 + payload.len()], payload.as_slice());

    let jag = &sys.machine.sys;
    assert_eq!(jag.bus.state.memcon1, 0x1875);
    assert!(!jag.board.gpu.running());
    assert!(!jag.board.jerry.dsp.running());
    assert!(!jag.board.cd.as_ref().unwrap().chip.route_serial());
    assert!(!jag.board.cd.as_ref().unwrap().chip.rom_selected());
}

#[test]
fn open_cd_boots_code_at_50000() {
    let payload = state_probe_payload();
    let disc = two_session_disc(0x5_0000, &payload, None);
    let mut sys = cd_system(&fast_console_rom(), disc);
    assert!(
        run_until_done(&mut sys, 120),
        "open CD ROM did not enter $050000 boot track"
    );
    let dram = sys.jag_dram();
    assert_eq!(&dram[0x10_0004..0x10_0008], &0x0005_0000_u32.to_be_bytes());
    assert_eq!(
        &dram[0x5_0000..0x5_0000 + payload.len()],
        payload.as_slice()
    );
}

#[test]
fn open_cd_gpu_transfers_init_initf_and_initm() {
    let mut t3 = vec![0xaa_u8; 32];
    t3.extend(b"MARK".repeat(16));
    let mut expected = Vec::new();
    for i in 0_u32..32 {
        expected.extend_from_slice(&(0xc0de_0000 | i).to_be_bytes());
    }
    t3.extend_from_slice(&expected);
    t3.extend(vec![0x55_u8; 1024]);

    let code = build_gpu_transfer_payload();
    let disc = two_session_disc(0x4000, &code, Some(&t3));
    let mut sys = cd_system(&fast_console_rom(), disc);
    assert!(
        run_until_done(&mut sys, 200),
        "GPU CD transfer test did not finish"
    );

    let dram = sys.jag_dram();
    let needle = b"MARK".repeat(16);
    for (name, base) in [("CD_init", 0x2_0000_usize), ("CD_initf", 0x2_1000_usize)] {
        let slice = &dram[base..base + 0x100];
        let pos = slice
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
            .unwrap_or_else(|| panic!("{name} output missing 16x MARK marker"));
        let after = pos + needle.len();
        assert_eq!(
            &slice[after..after + 32],
            &expected[..32],
            "{name} payload mismatch after marker"
        );
    }

    assert_eq!(
        &dram[0x2_2000..0x2_2000 + expected.len()],
        expected.as_slice(),
        "CD_initm linear payload mismatch"
    );
    assert_eq!(
        &dram[0x2_3000..0x2_3004],
        &0xc0de_0010_u32.to_be_bytes(),
        "CD_initm circular did not wrap onto start"
    );
    assert_eq!(
        &dram[0x2_3040..0x2_3080],
        &[0; 64],
        "CD_initm circular wrote past 2^N boundary"
    );
    assert_eq!(&dram[0x2_4000..0x2_4400], &dram[0x2c00..0x3000]);
}

#[test]
fn open_cd_refuses_single_session_audio_disc() {
    let mut sys = cd_system(&fast_console_rom(), single_session_audio_disc());
    assert!(!run_until_done(&mut sys, 60));
    let dram = sys.jag_dram();
    assert_eq!(&dram[0x4000..0x4020], &[0; 32]);
    assert!(
        dram[0x1_0000..0x1_0f00].iter().any(|&b| b != 0),
        "refusal screen bitmap is blank"
    );
    assert!(
        sys.machine
            .sys
            .board
            .cd
            .as_ref()
            .unwrap()
            .chip
            .rom_selected()
    );
    assert_eq!(sys.machine.sys.bus.state.memcon1, 0x1861);
}

#[test]
#[ignore = "runs five boot attempts (~four emulated seconds)"]
fn open_cd_refuses_unreadable_boot_track() {
    let mut disc = two_session_disc(0x4000, &state_probe_payload(), None);
    let empty_sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        };
        172
    ];
    disc = disc.with_sectors(empty_sectors.into_boxed_slice()).unwrap();

    let mut sys = cd_system(&fast_console_rom(), disc);
    assert!(!run_until_done(&mut sys, 300));
    let dram = sys.jag_dram();
    assert_eq!(&dram[0x4000..0x4020], &[0; 32]);
    assert!(
        dram[0x1_0000..0x1_0f00].iter().any(|&b| b != 0),
        "refusal screen bitmap is blank after unreadable boot track"
    );
    assert!(
        sys.machine
            .sys
            .board
            .cd
            .as_ref()
            .unwrap()
            .chip
            .rom_selected()
    );
}

#[test]
#[ignore = "runs about two emulated seconds through open_boot and open_cd"]
fn open_boot_starts_open_cd_and_enters_two_session_disc() {
    let payload = state_probe_payload();
    let disc = two_session_disc(0x4000, &payload, None);
    let mut fw = Firmware::synthetic_cd(&open_boot::image(), &open_cd::image());
    fw.console_class = Console::TopEmu;
    fw.expansion_class = Expansion::Retail;
    fw.console = Image::new(&open_boot::image());
    let mut sys =
        System::jag_power_on_with_discs(fw, None, Arc::from([disc]), 0, NonZeroU64::MIN).unwrap();
    assert!(
        run_until_done(&mut sys, 225),
        "open_boot + open_cd did not start two-session disc within three seconds"
    );
    let dram = sys.jag_dram();
    assert_eq!(&dram[0x10_0004..0x10_0008], &0x0000_4000_u32.to_be_bytes());
    assert_eq!(&dram[0x10_000a..0x10_000c], &[0x04, 0x05]);
}
