// SPDX-License-Identifier: MPL-2.0
//! Ricoh RF5C164(A), Sega 315-5476A
//!
//! **Used in** Mega CD and Sega CD.
//!
//! **Overview.** The 12.5 MHz input drives eight sign-magnitude PCM channels
//! over 64 KiB of wave RAM. A stereo frame starts every 384 input clocks
//! (1,536 CD master ticks), with zero-order hold between frames.
//!
//! **Register map** (chip byte offsets, Sub CPU low lane).
//!
//! | Offset | Access | Function |
//! |---|---|---|
//! | 00, 01 | W | Envelope and right/left 4-bit pan |
//! | 02–03, 04–05 | W | Address step and loop pointer, low byte first |
//! | 06 | W | Start page |
//! | 07 | W | Global enable and channel or wave bank select |
//! | 08 | W | Active-low channel enables |
//! | 10–1F | R | Live channel address bytes |
//! | 1000–1FFF | R/W | Wave RAM in the selected 4 KiB bank |
//!
//! **Behaviour and quirks**
//!
//! 1. A frame reads pre-write state at a same-edge strobe. An enabled channel
//!    fetches before stepping and re-reads the loop address on a marker
//!    (consensus except for the same-edge policy). \[1]
//! 2. Suspend freezes addresses and produces zero at the next frame. The
//!    non-strict model accepts accesses immediately, while strict access
//!    enforces the documented spacing and low-lane rules. \[1]
//! 3. Signed products use an arithmetic right shift. The sum clips once
//!    per side to 16 bits (consensus). The board feed uses [`crate::PcmInput`].
//!
//! **Known unknowns.** U-0022 covers slot timing, U-0220 reset scope,
//! U-0230 bus and RAM behaviour, and U-0231 quantization.
//!
//! **References**
//!
//! \[1] RF5C164 specification, `crates/top-core/src/mcd/pcm.rs` C1–C8
//! (pcm-g-v1). It pins `pcm.c:130–210,236–396` at 2499cd3e and
//! `pcm.cpp:18–117` at f14ca405 for the consensus and single-source choices.
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, pod_struct};
use top_time::Epoch;

pub const CONTRACT_VERSION: &str = "pcm-g-v1";
pub const FRAME_EDGES: u64 = 1536;
pub const WAVE_BYTES: usize = 0x10000;

/// Convert the 50 MHz CD oscillator to the host MD domain at power-on.
#[must_use]
pub const fn epoch(pal: bool, phase: u64) -> Option<Epoch> {
    let (num, den) = if pal {
        (4_987_821, 1_562_500)
    } else {
        (567, 176)
    };
    Epoch::new(0, 0, num, den, phase)
}

/// Access lies outside the strict profile's documented low-lane and timing rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcmWave;

const ADDRESS_MASK: u32 = (1 << 27) - 1;

#[derive(Clone, Copy)]
struct Channel {
    env: u8,
    pan: u8,
    fd: u16,
    ls: u16,
    st: u8,
    addr: u32,
}
pod_struct!(Channel {1=>env:u8,2=>pan:u8,3=>fd:u16,4=>ls:u16,5=>st:u8,6=>addr:u32});
impl Channel {
    const POWER: Self = Self {
        env: 0,
        pan: 255,
        fd: 0,
        ls: 0,
        st: 0,
        addr: 0,
    };
}

#[derive(Clone, Copy)]
pub struct Pcm {
    channels: [Channel; 8],
    on: bool,
    pub bank: u8,
    selected: u8,
    off: u8,
    pub held: [i16; 2],
    pub next: u64,
    last_wave: Option<u64>,
    last_register: Option<u64>,
}
pod_struct!(Pcm {1=>channels:[Channel;8],2=>on:bool,3=>bank:u8,4=>selected:u8,5=>off:u8,6=>held:[i16;2],7=>next:u64,8=>last_wave:Option<u64>,9=>last_register:Option<u64>});
impl Pcm {
    pub const POWER: Self = Self {
        channels: [Channel::POWER; 8],
        on: false,
        bank: 0,
        selected: 0,
        off: 255,
        held: [0; 2],
        next: 0,
        last_wave: None,
        last_register: None,
    };

    #[must_use]
    pub fn quiescent(&self) -> bool {
        !self.on && self.held == [0; 2]
    }

    /// Returns channel fetch count for the cost report (includes loop re-reads).
    /// # Panics
    /// Panics if the wave block does not cover the current address.
    pub fn frame(&mut self, wave: &MemBlock) -> u8 {
        self.frame_selected(wave, u8::MAX)
    }

    /// Advance all channels, projecting only the selected channels into the mix.
    /// # Panics
    /// Panics if the wave block does not cover the current address.
    pub fn frame_selected(&mut self, wave: &MemBlock, mask: u8) -> u8 {
        let mut sum = [0i32; 2];
        let mut fetches = 0;
        if self.on {
            for (n, c) in self.channels.iter_mut().enumerate() {
                if self.off & (1 << n) != 0 {
                    continue;
                }
                let mut b = wave.bytes()[usize::try_from(c.addr >> 11).unwrap()];
                fetches += 1;
                if b == 255 {
                    c.addr = u32::from(c.ls) << 11;
                    b = wave.bytes()[usize::from(c.ls)];
                    fetches += 1;
                } else {
                    c.addr = (c.addr + u32::from(c.fd)) & ADDRESS_MASK;
                }
                if b == 255 || mask & (1 << n) == 0 {
                    continue;
                }
                let magnitude = i32::from(b & 127);
                let value = if b & 128 != 0 { magnitude } else { -magnitude };
                sum[0] += (value * i32::from(c.env) * i32::from(c.pan & 15)) >> 5;
                sum[1] += (value * i32::from(c.env) * i32::from(c.pan >> 4)) >> 5;
            }
        }
        self.held =
            sum.map(|v| i16::try_from(v.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap());
        self.next += FRAME_EDGES;
        fetches
    }

    /// Reset the device and clear wave RAM while keeping the frame phase.
    /// # Panics
    /// Panics if the wave block cannot hold 64 KiB.
    pub fn reset(&mut self, wave: &mut MemBlock) {
        // RES0 resets fields and RAM, but the frame grid remains power-on anchored.
        let next = self.next;
        *self = Self {
            next,
            ..Self::POWER
        };
        assert!(wave.fill(0, WAVE_BYTES, 0));
    }

    /// Access the low-lane Sub CPU aperture.
    /// # Errors
    /// Returns [`PcmWave`] on an unsupported access in the strict profile.
    /// # Panics
    /// Panics if the wave block does not cover an addressed byte.
    pub fn access(
        &mut self,
        req: &CycleReq,
        edge: u64,
        strict: bool,
        open: u16,
        wave: &mut MemBlock,
    ) -> Result<u16, PcmWave> {
        let a = usize::try_from((req.addr >> 1) & 0x1fff).unwrap();
        let write = req.kind.is_write();
        let lower = req.strobes().1;
        if strict && !write && (req.size != Size::Byte || !lower) {
            return Err(PcmWave);
        }
        if !lower {
            return Ok(if write { 0 } else { open });
        }
        if strict {
            let too_close = |last: Option<u64>, clocks: u64| {
                last.is_some_and(|last| edge.saturating_sub(last) < clocks * 4)
            };
            if a >= 0x1000 && (!write || !self.on || too_close(self.last_wave, 18))
                || write && a <= 8 && too_close(self.last_register, if self.on { 385 } else { 49 })
            {
                return Err(PcmWave);
            }
        }
        if write {
            let b = req.data.to_le_bytes()[0];
            if a >= 0x1000 {
                self.write_wave(
                    wave,
                    (u16::from(self.bank) << 12) | (u16::try_from(a & 4095).unwrap()),
                    b,
                    edge,
                );
            } else {
                self.write_register(a, b, edge);
            }
            Ok(0)
        } else {
            Ok(u16::from(match a {
                0x10..=0x1f => {
                    (self.channels[(a - 0x10) / 2].addr >> (11 + (a & 1) * 8)).to_le_bytes()[0]
                }
                0x1000..=0x1fff => wave.bytes()[usize::from(self.bank) * 4096 + (a & 4095)],
                _ => 255,
            }))
        }
    }

    /// Write one addressed wave byte at the supplied CD edge.
    /// # Panics
    /// Panics if the wave block does not cover the address.
    pub fn write_wave(&mut self, wave: &mut MemBlock, address: u16, value: u8, edge: u64) {
        assert!(wave.set(usize::from(address), value));
        self.last_wave = Some(edge);
    }

    /// Write one chip register at the supplied CD edge, in the playable profile.
    pub fn write_register(&mut self, a: usize, b: u8, edge: u64) {
        let c = &mut self.channels[usize::from(self.selected)];
        match a {
            0 => c.env = b,
            1 => c.pan = b,
            2 => c.fd = (c.fd & 0xff00) | u16::from(b),
            3 => c.fd = (c.fd & 0x00ff) | (u16::from(b) << 8),
            4 => c.ls = (c.ls & 0xff00) | u16::from(b),
            5 => c.ls = (c.ls & 0x00ff) | (u16::from(b) << 8),
            6 => {
                c.st = b;
                if self.off & (1 << self.selected) != 0 {
                    c.addr = u32::from(b) << 19;
                }
            }
            7 => {
                self.on = b & 128 != 0;
                if b & 64 != 0 {
                    self.selected = b & 7;
                } else {
                    self.bank = b & 15;
                }
            }
            8 => {
                self.off = b;
                for (n, c) in self.channels.iter_mut().enumerate() {
                    if b & (1 << n) != 0 {
                        c.addr = u32::from(c.st) << 19;
                    }
                }
            }
            _ => {}
        }
        if a <= 8 {
            self.last_register = Some(edge);
        }
    }

    #[must_use]
    pub fn valid(&self, cut_edge: u64) -> bool {
        self.bank < 16
            && self.selected < 8
            && self.channels.iter().all(|c| c.addr <= ADDRESS_MASK)
            && self.next % FRAME_EDGES == 0
            && Some(self.next) == cut_edge.checked_next_multiple_of(FRAME_EDGES)
            && self.last_wave.is_none_or(|e| e < cut_edge)
            && self.last_register.is_none_or(|e| e < cut_edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::CycleKind;
    use top_state::{MemClass, MemId};
    fn ram() -> MemBlock {
        MemBlock::new(
            MemId {
                path: *b"test",
                key: 1,
            },
            MemClass::Volatile,
            65536,
        )
    }
    fn req(a: u32, b: u8, write: bool) -> CycleReq {
        CycleReq {
            addr: 0xff_0001 + 2 * a,
            data: u32::from(b),
            size: Size::Byte,
            kind: if write {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            ..CycleReq::default()
        }
    }
    fn write(p: &mut Pcm, w: &mut MemBlock, a: u32, b: u8) {
        p.access(&req(a, b, true), 0, false, 0, w).unwrap();
    }
    fn addr(p: &mut Pcm, w: &mut MemBlock, n: u32) -> u16 {
        p.access(&req(0x10 + 2 * n, 0, false), 0, false, 0, w)
            .unwrap()
            | (p.access(&req(0x11 + 2 * n, 0, false), 0, false, 0, w)
                .unwrap()
                << 8)
    }

    /// R1: pcm.md C2 signed-shift and clamp profile (consensus, U-0231).
    #[test]
    fn r1_all_channels_follow_the_hand_checked_signed_vectors() {
        for n in 0..8 {
            for (b, env, pan, expected) in [
                (0x81, 31, 1, [0, 0]),
                (1, 31, 1, [-1, 0]),
                (0xfe, 255, 0xf0, [0, 15060]),
                (0x7e, 255, 15, [-15061, 0]),
                (0x80, 255, 255, [0, 0]),
                (0, 255, 255, [0, 0]),
            ] {
                let mut p = Pcm::POWER;
                let mut w = ram();
                write(&mut p, &mut w, 7, 0xc0 | n);
                write(&mut p, &mut w, 0, env);
                write(&mut p, &mut w, 1, pan);
                write(&mut p, &mut w, 8, 255 ^ (1 << n));
                assert!(w.set(0, b));
                assert_eq!(p.frame(&w), 1);
                assert_eq!(p.held, expected, "channel {n}, byte {b}");
            }
        }
        for (b, expected) in [(0xfe, i16::MAX), (0x7e, i16::MIN)] {
            let mut p = Pcm::POWER;
            let mut w = ram();
            assert!(w.set(0, b));
            for n in 0..8 {
                write(&mut p, &mut w, 7, 0xc0 | n);
                write(&mut p, &mut w, 0, 255);
            }
            write(&mut p, &mut w, 8, 0);
            assert_eq!(p.frame(&w), 8);
            assert_eq!(p.held, [expected; 2]);
        }
    }

    /// R2: fetched markers reload without stepping; intervening markers skip.
    #[test]
    fn r2_loop_and_skipped_marker_address_tables() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        write(&mut p, &mut w, 7, 0xc0);
        write(&mut p, &mut w, 0, 255);
        write(&mut p, &mut w, 3, 0x10);
        write(&mut p, &mut w, 4, 4);
        write(&mut p, &mut w, 8, 254);
        assert!(w.write(0, &[0x81, 255, 0x82, 255, 0x83, 0x84, 255, 255]));
        for (address, held) in [(2, 119), (4, 239), (6, 358), (4, 358), (6, 358), (4, 358)] {
            p.frame(&w);
            assert_eq!(addr(&mut p, &mut w, 0), address);
            assert_eq!(p.held, [held; 2]);
        }
        // Marker at ST, a run of markers, and LS itself a marker.
        for (start, ls, expected_address, expected_level) in
            [(0, 4, 4, 358), (0, 6, 6, 0), (0, 7, 7, 0)]
        {
            assert!(w.set(start, 255));
            write(&mut p, &mut w, 8, 255);
            write(&mut p, &mut w, 4, ls);
            write(&mut p, &mut w, 8, 254);
            for i in 0..3 {
                p.frame(&w);
                assert_eq!(
                    addr(&mut p, &mut w, 0),
                    if ls == 4 && i == 1 {
                        6
                    } else {
                        expected_address
                    }
                );
                assert_eq!(p.held, [expected_level; 2]);
            }
        }
        p.channels[0].addr = ADDRESS_MASK;
        p.channels[0].fd = 1;
        assert!(w.set(65535, 0x81));
        p.frame(&w);
        assert_eq!(p.channels[0].addr, 0);
    }

    #[test]
    fn r3_st_and_repeated_choff_rebase_only_stopped_channels() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        write(&mut p, &mut w, 7, 0xc0);
        write(&mut p, &mut w, 6, 1);
        assert_eq!(addr(&mut p, &mut w, 0), 256);
        write(&mut p, &mut w, 8, 254);
        write(&mut p, &mut w, 6, 2);
        assert_eq!(addr(&mut p, &mut w, 0), 256);
        write(&mut p, &mut w, 8, 255);
        assert_eq!(addr(&mut p, &mut w, 0), 512);
        // Readback must not latch or suppress a subsequent CHOFF rewrite.
        p.channels[0].addr = 7 << 11;
        assert_eq!(addr(&mut p, &mut w, 0), 7);
        write(&mut p, &mut w, 8, 255);
        assert_eq!(addr(&mut p, &mut w, 0), 512);
    }

    #[test]
    fn r4_global_suspend_freezes_then_resumes() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        assert!(w.fill(0, 65536, 0x81));
        write(&mut p, &mut w, 7, 0xc0);
        write(&mut p, &mut w, 0, 255);
        write(&mut p, &mut w, 3, 8);
        write(&mut p, &mut w, 8, 254);
        p.frame(&w);
        assert_eq!(addr(&mut p, &mut w, 0), 1);
        assert_eq!(p.held, [119; 2]);
        write(&mut p, &mut w, 7, 0x40);
        assert_eq!(p.held, [119; 2]);
        for _ in 0..3 {
            assert_eq!(p.frame(&w), 0);
            assert_eq!(p.held, [0; 2]);
            assert_eq!(addr(&mut p, &mut w, 0), 1);
        }
        write(&mut p, &mut w, 7, 0xc0);
        p.frame(&w);
        assert_eq!(addr(&mut p, &mut w, 0), 2);
        assert_eq!(p.held, [119; 2]);
    }

    /// PAN=$FF and RES0 wave clearing are single-source (G), pcm.md C4.
    #[test]
    fn r6_power_and_peripheral_reset_fields_and_wave() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        assert_eq!(p.off, 255);
        assert!(!p.on);
        assert!(p.channels.iter().all(|c| c.pan == 255
            && c.addr == 0
            && c.env == 0
            && c.fd == 0
            && c.st == 0
            && c.ls == 0));
        write(&mut p, &mut w, 7, 0xc7);
        write(&mut p, &mut w, 6, 255);
        write(&mut p, &mut w, 0, 255);
        assert!(w.fill(0, 65536, 0xfe));
        p.frame(&w);
        p.reset(&mut w);
        assert_eq!(p.next, 1536);
        assert_eq!(p.bank, 0);
        assert_eq!(p.selected, 0);
        assert_eq!(p.off, 255);
        assert_eq!(p.held, [0; 2]);
        assert!(w.bytes().iter().all(|b| *b == 0));
        assert!(p.channels.iter().all(|c| c.pan == 255 && c.addr == 0));
    }

    #[test]
    fn r8_bulletin_spacing_boundaries_stop_before_mutation() {
        let mut w = ram();
        let mut p = Pcm::POWER;
        assert_eq!(
            p.access(&req(0x1000, 1, false), 0, true, 0, &mut w),
            Err(PcmWave)
        );
        assert_eq!(
            p.access(&req(0x1000, 1, true), 0, true, 0, &mut w),
            Err(PcmWave)
        );
        assert_eq!(w.bytes()[0], 0);
        p.access(&req(0, 3, true), 0, true, 0, &mut w).unwrap();
        assert_eq!(
            p.access(&req(0, 4, true), 195, true, 0, &mut w),
            Err(PcmWave)
        );
        assert_eq!(p.channels[0].env, 3);
        p.access(&req(7, 128, true), 196, true, 0, &mut w).unwrap();
        assert_eq!(
            p.access(&req(0, 5, true), 196 + 1539, true, 0, &mut w),
            Err(PcmWave)
        );
        p.access(&req(0, 5, true), 196 + 1540, true, 0, &mut w)
            .unwrap();
        p.access(&req(0x1000, 7, true), 2000, true, 0, &mut w)
            .unwrap();
        assert_eq!(
            p.access(&req(0x1000, 8, true), 2071, true, 0, &mut w),
            Err(PcmWave)
        );
        assert_eq!(w.bytes()[0], 7);
        p.access(&req(0x1000, 8, true), 2072, true, 0, &mut w)
            .unwrap();
        assert_eq!(w.bytes()[0], 8);
        let mut even = req(0, 0, false);
        even.addr -= 1;
        assert_eq!(p.access(&even, 2100, true, 0x1234, &mut w), Err(PcmWave));
        let word = CycleReq {
            size: Size::Word,
            ..even
        };
        assert_eq!(p.access(&word, 2100, true, 0, &mut w), Err(PcmWave));
        // Playable profile applies all accesses immediately, independent of history.
        p.access(&req(0x1000, 9, false), 2100, false, 0, &mut w)
            .unwrap();
        p.access(&req(7, 0, true), 2100, false, 0, &mut w).unwrap();
        p.access(&req(0x1000, 9, true), 2100, false, 0, &mut w)
            .unwrap();
        assert_eq!(w.bytes()[0], 9);
    }

    #[test]
    fn state_validation_checks_all_channel_and_phase_bounds() {
        let power = Pcm::POWER;
        assert!(power.valid(0));
        let mut bad = power;
        bad.bank = 16;
        assert!(!bad.valid(0));
        bad = power;
        bad.selected = 8;
        assert!(!bad.valid(0));
        bad = power;
        bad.channels[7].addr = 1 << 27;
        assert!(!bad.valid(0));
        bad = power;
        bad.next = 1;
        assert!(!bad.valid(0));
        assert!(!power.valid(1));
        assert!(!power.valid(u64::MAX));
    }

    /// Undriven-lane read values use the single-source (G) profile, pcm.md C5.
    #[test]
    fn r7_chip_reads_lanes_and_mirror() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        for a in 0..0x1000 {
            if (0x10..0x20).contains(&a) {
                continue;
            }
            assert_eq!(p.access(&req(a, 0, false), 0, false, 0, &mut w), Ok(255));
        }
        let mut even = req(0x1000, 0x55, true);
        even.addr -= 1;
        p.access(&even, 0, false, 0, &mut w).unwrap();
        assert_eq!(w.bytes()[0], 0);
        even.kind = CycleKind::Read;
        assert_eq!(p.access(&even, 0, false, 0xabcd, &mut w), Ok(0xabcd));
        let word = CycleReq {
            size: Size::Word,
            data: 0xab34,
            kind: CycleKind::Write,
            ..even
        };
        p.access(&word, 0, false, 0, &mut w).unwrap();
        assert_eq!(w.bytes()[0], 0x34);
        let mirror = CycleReq {
            addr: word.addr + 0x4000,
            kind: CycleKind::Read,
            ..word
        };
        assert_eq!(p.access(&mirror, 0, false, 0xffff, &mut w), Ok(0x34));
        // Consecutive word beats of a longword reach two successive chip bytes.
        p.access(
            &CycleReq {
                addr: word.addr + 2,
                data: 0xcd56,
                ..word
            },
            0,
            false,
            0,
            &mut w,
        )
        .unwrap();
        assert_eq!(&w.bytes()[..2], &[0x34, 0x56]);
    }
}
