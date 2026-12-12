// SPDX-License-Identifier: MPL-2.0
//! The free-running timer (FRT) and the two INTC registers that route its
//! requests (IPRB, VCRC/VCRD), from S-SH2 "DMA and peripherals" and
//! "Peripheral control fields" (H §11, §5).
//!
//! Only the internal clocks are modelled (TCR CKS 0–2: φ/8, /32, /128).
//! Input capture and the external clock are not (no FTI/FTCI pin here):
//! selecting the external clock is reported as unmodelled. Readings the
//! spec does not settle are listed in the crate README.

/// FRT register block FFFFFE10–FFFFFE19 and the FRT part of the INTC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frt {
    /// TIER: ICIE(7) OCIAE(3) OCIBE(2) OVIE(1); bit 0 reads 1.
    pub tier: u8,
    /// FTCSR: ICF(7) OCFA(3) OCFB(2) OVF(1) CCLRA(0).
    pub ftcsr: u8,
    /// FRC.
    pub frc: u16,
    /// OCRA, OCRB.
    pub ocr: [u16; 2],
    /// TCR: IEDG(7) CKS(1:0).
    pub tcr: u8,
    /// TOCR: OCRS(4) OLVLA(1) OLVLB(0); bits 7:5 read 1.
    pub tocr: u8,
    /// The temporary register of the 16-bit byte pairs.
    pub temp: u8,
    /// FTCSR flags read as 1 since they were last set (the "read 1, then
    /// write 0" clearing condition).
    pub read_set: u8,
    /// IPRB (FFFFFE60): SCI bits 15:12, FRT bits 11:8.
    pub iprb: u16,
    /// VCRC (FFFFFE66): capture vector 14:8, compare vector 6:0.
    pub vcrc: u16,
    /// VCRD (FFFFFE68): overflow vector 14:8.
    pub vcrd: u16,
    /// Clocks since power-on that the reference's clock 0 corresponds to
    /// (the prescaler counts from power-on).
    pub phase: u64,
    /// Absolute clock up to which counting has been applied.
    pub synced: u64,
    /// Clocks (this core's, not absolute) of the count edges that set
    /// OCFA.
    pub matches_a: Vec<u64>,
    /// This core's clock at which the pending request last rose (None
    /// while no request is pending). H table 5.8: the INTC sees an on-chip
    /// request `REQUEST_LATENCY` states after it occurs.
    pub request_rise: Option<u64>,
}

/// States from the occurrence of an on-chip peripheral interrupt request
/// to the first ID sample that can accept it: H table 5.8, "Compare
/// identified interrupt priority with SR mask level", 2 for NMI and the
/// peripheral modules (one merged cell), 5 for IRL.
pub const REQUEST_LATENCY: u64 = 2;

/// FTCSR bits.
pub mod ftcsr {
    /// Input capture flag.
    pub const ICF: u8 = 0x80;
    /// Output compare flag A.
    pub const OCFA: u8 = 0x08;
    /// Output compare flag B.
    pub const OCFB: u8 = 0x04;
    /// Overflow flag.
    pub const OVF: u8 = 0x02;
    /// Clear FRC on compare match A.
    pub const CCLRA: u8 = 0x01;
    /// The flags.
    pub const FLAGS: u8 = ICF | OCFA | OCFB | OVF;
}

impl Frt {
    /// Power-on values (S-SH2: TIER 01, FTCSR 00, FRC 0000, OCRA/B FFFF,
    /// TCR 00, TOCR E0, ICR 0000; IPRB and VCRs 0).
    #[must_use]
    pub fn new(phase: u64) -> Self {
        Self {
            tier: 0x01,
            ftcsr: 0,
            frc: 0,
            ocr: [0xFFFF; 2],
            tcr: 0,
            tocr: 0xE0,
            temp: 0,
            read_set: 0,
            iprb: 0,
            vcrc: 0,
            vcrd: 0,
            phase,
            synced: 0,
            matches_a: Vec::new(),
            request_rise: None,
        }
    }

    fn divider(&self) -> Option<u64> {
        match self.tcr & 3 {
            0 => Some(8),
            1 => Some(32),
            2 => Some(128),
            _ => None,
        }
    }

    /// Apply every count edge in (synced, clock], `clock` being the
    /// reference's own clock. A count edge is the end of every `div`-th
    /// clock since power-on. Returns false if the external clock is
    /// selected (not modelled).
    pub fn sync(&mut self, clock: u64) -> bool {
        let to = clock + self.phase;
        let Some(div) = self.divider() else {
            self.synced = self.synced.max(to);
            return false;
        };
        if to <= self.synced {
            return true;
        }
        // Edges e = k·div with synced < e <= to.
        let mut e = (self.synced / div + 1) * div;
        while e <= to {
            self.count(e, CountMode::Normal);
            self.note_request(e);
            e += div;
        }
        self.synced = to;
        true
    }

    /// Record when the request line rose (absolute clock `abs`).
    fn note_request(&mut self, abs: u64) {
        let pending = self.raw_request().is_some();
        if !pending {
            self.request_rise = None;
        } else if self.request_rise.is_none() {
            self.request_rise = Some(abs.saturating_sub(self.phase));
        }
    }

    fn set_flag(&mut self, f: u8) {
        if self.ftcsr & f == 0 {
            self.read_set &= !f;
        }
        self.ftcsr |= f;
    }

    /// One count edge. H §11.4.6 and fig. 11.11: the compare match signal
    /// is generated in the last state in which FRC and OCR matched, at the
    /// timing for updating the count value that matched; it sets the flag.
    /// With CCLRA that same update loads 0 instead of the increment (fig.
    /// 11.7). Inside an FRC lower-byte write cycle the increment is lost
    /// (the write wins, §11.7 item 3) but a compare-match-A clear wins over
    /// the write (§11.7 item 2). Inside an OCR lower-byte write cycle the
    /// compare match of that OCR is disabled (§11.7 item 4).
    fn count(&mut self, edge: u64, mode: CountMode) -> bool {
        let match_a = self.frc == self.ocr[0] && mode != CountMode::OcrWrite(0);
        let match_b = self.frc == self.ocr[1] && mode != CountMode::OcrWrite(1);
        let clear = self.ftcsr & ftcsr::CCLRA != 0 && match_a;
        let mut write_cancelled = false;
        if clear {
            self.frc = 0;
            write_cancelled = mode == CountMode::FrcWrite;
        } else if mode != CountMode::FrcWrite {
            let next = self.frc.wrapping_add(1);
            if self.frc == 0xFFFF {
                self.set_flag(ftcsr::OVF);
            }
            self.frc = next;
        }
        if match_a {
            self.set_flag(ftcsr::OCFA);
            if let Some(c) = edge.checked_sub(self.phase) {
                self.matches_a.push(c);
            }
        }
        if match_b {
            self.set_flag(ftcsr::OCFB);
        }
        write_cancelled
    }

    /// The request after `REQUEST_LATENCY` (H table 5.8), as the ID sample
    /// at this core's clock `clock` sees it.
    #[must_use]
    pub fn request_at(&self, clock: u64) -> Option<(u8, u8)> {
        match self.request_rise {
            Some(r) if r + REQUEST_LATENCY <= clock => self.raw_request(),
            _ => None,
        }
    }

    /// The FRT's pending request: (level, vector), if any, with no INTC
    /// latency applied.
    #[must_use]
    pub fn raw_request(&self) -> Option<(u8, u8)> {
        let level = ((self.iprb >> 8) & 0xF) as u8;
        if level == 0 {
            return None;
        }
        let f = self.ftcsr;
        let t = self.tier;
        // H table 5.4 order within the FRT: capture, compare, overflow.
        if f & ftcsr::ICF != 0 && t & 0x80 != 0 {
            return Some((level, ((self.vcrc >> 8) & 0x7F) as u8));
        }
        if (f & ftcsr::OCFA != 0 && t & 0x08 != 0) || (f & ftcsr::OCFB != 0 && t & 0x04 != 0) {
            return Some((level, (self.vcrc & 0x7F) as u8));
        }
        if f & ftcsr::OVF != 0 && t & 0x02 != 0 {
            return Some((level, ((self.vcrd >> 8) & 0x7F) as u8));
        }
        None
    }

    /// Whether `addr`/`size` is a register this block owns.
    #[must_use]
    pub fn owns(addr: u32, size: u32) -> bool {
        (size == 1 && (0xFFFF_FE10..=0xFFFF_FE19).contains(&addr))
            || (matches!(addr, 0xFFFF_FE60 | 0xFFFF_FE66 | 0xFFFF_FE68) && size == 2)
    }

    /// A register read at the reference's clock `clock`.
    pub fn read(&mut self, addr: u32, clock: u64) -> u32 {
        self.sync(clock);
        let ocrs = usize::from(self.tocr & 0x10 != 0);
        u32::from(match addr {
            0xFFFF_FE10 => self.tier | 0x01,
            0xFFFF_FE11 => {
                self.read_set |= self.ftcsr & ftcsr::FLAGS;
                self.ftcsr
            }
            0xFFFF_FE12 => {
                self.temp = self.frc as u8;
                (self.frc >> 8) as u8
            }
            0xFFFF_FE13 => self.temp,
            // OCR reads bypass the temporary register.
            0xFFFF_FE14 => (self.ocr[ocrs] >> 8) as u8,
            0xFFFF_FE15 => self.ocr[ocrs] as u8,
            0xFFFF_FE16 => self.tcr,
            0xFFFF_FE17 => self.tocr | 0xE0,
            // ICR: no capture is modelled.
            0xFFFF_FE18 => {
                self.temp = 0;
                0
            }
            0xFFFF_FE19 => self.temp,
            0xFFFF_FE60 => return u32::from(self.iprb),
            0xFFFF_FE66 => return u32::from(self.vcrc),
            0xFFFF_FE68 => return u32::from(self.vcrd),
            _ => 0,
        })
    }

    /// A register write occupying this core's clocks [`start`, `end`). The
    /// written value takes effect at the end of the write cycle (H figs.
    /// 11.14–11.16 draw the internal write signal at the end of the cycle
    /// and FRC changing as it ends); count edges inside the cycle follow
    /// `count`'s contention rules. Returns false if the write selects
    /// behaviour that is not modelled.
    pub fn write(&mut self, addr: u32, data: u32, start: u64, end: u64) -> bool {
        self.sync(start);
        let mode = match addr {
            0xFFFF_FE13 => CountMode::FrcWrite,
            0xFFFF_FE15 => CountMode::OcrWrite(usize::from(self.tocr & 0x10 != 0)),
            _ => CountMode::Normal,
        };
        // Edges inside the write cycle.
        let mut cancelled = false;
        if let Some(div) = self.divider() {
            let to = end + self.phase;
            let mut e = (self.synced / div + 1) * div;
            while e <= to {
                cancelled |= self.count(e, mode);
                self.note_request(e);
                e += div;
            }
        }
        self.synced = self.synced.max(end + self.phase);
        let v = data as u8;
        let ocrs = usize::from(self.tocr & 0x10 != 0);
        let mut ok = true;
        match addr {
            0xFFFF_FE10 => self.tier = (v & 0x8E) | 0x01,
            0xFFFF_FE11 => {
                // Flags clear only where 0 is written after a read of 1.
                let clear = !v & self.read_set & ftcsr::FLAGS;
                self.ftcsr = (self.ftcsr & !clear & ftcsr::FLAGS) | (v & ftcsr::CCLRA);
                self.read_set &= !clear;
            }
            0xFFFF_FE12 | 0xFFFF_FE14 => self.temp = v,
            0xFFFF_FE13 => {
                if !cancelled {
                    self.frc = u16::from_be_bytes([self.temp, v]);
                }
            }
            0xFFFF_FE15 => self.ocr[ocrs] = u16::from_be_bytes([self.temp, v]),
            0xFFFF_FE16 => {
                self.tcr = v & 0x83;
                ok = v & 3 != 3;
            }
            0xFFFF_FE17 => self.tocr = (v & 0x13) | 0xE0,
            0xFFFF_FE60 => self.iprb = data as u16 & 0xFF00,
            0xFFFF_FE66 => self.vcrc = data as u16 & 0x7F7F,
            0xFFFF_FE68 => self.vcrd = data as u16 & 0x7F00,
            _ => {}
        }
        self.note_request(end + self.phase);
        ok
    }
}

/// What a count edge falls inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CountMode {
    Normal,
    /// An FRC lower-byte write cycle.
    FrcWrite,
    /// An OCRA (0) or OCRB (1) lower-byte write cycle.
    OcrWrite(usize),
}

#[cfg(test)]
mod tests {
    use super::{Frt, REQUEST_LATENCY, ftcsr};

    /// A register write that takes no time (test set-up).
    fn poke(f: &mut Frt, addr: u32, v: u32, at: u64) {
        assert!(f.write(addr, v, at, at));
    }

    #[test]
    fn compare_a_flags_at_the_update_and_clears() {
        let mut f = Frt::new(0);
        poke(&mut f, 0xFFFF_FE11, 0x01, 0); // CCLRA
        poke(&mut f, 0xFFFF_FE14, 0x00, 0);
        poke(&mut f, 0xFFFF_FE15, 0x03, 0); // OCRA = 3
        poke(&mut f, 0xFFFF_FE12, 0x00, 0);
        poke(&mut f, 0xFFFF_FE13, 0x00, 1); // FRC = 0
        f.sync(31);
        // FRC has read 3 since the edge at 24; the match is signalled when
        // that value is updated (H §11.4.6, fig. 11.11).
        assert_eq!((f.frc, f.ftcsr & ftcsr::OCFA), (3, 0));
        f.sync(32);
        assert_eq!(
            (f.frc, f.ftcsr & ftcsr::OCFA),
            (0, ftcsr::OCFA),
            "fig. 11.7"
        );
        assert_eq!(f.matches_a, [32]);
        // Writing 0 before reading the flag as 1 does not clear it.
        poke(&mut f, 0xFFFF_FE11, 0x01, 33);
        assert_ne!(f.ftcsr & ftcsr::OCFA, 0);
        assert_eq!(f.read(0xFFFF_FE11, 34) as u8 & ftcsr::OCFA, ftcsr::OCFA);
        poke(&mut f, 0xFFFF_FE11, 0x01, 35);
        assert_eq!(f.ftcsr, ftcsr::CCLRA);
    }

    #[test]
    fn written_match_signals_at_the_next_update() {
        let mut f = Frt::new(0);
        poke(&mut f, 0xFFFF_FE14, 0x00, 0);
        poke(&mut f, 0xFFFF_FE15, 0x05, 0); // OCRA = 5
        poke(&mut f, 0xFFFF_FE12, 0x00, 0);
        poke(&mut f, 0xFFFF_FE13, 0x05, 2); // FRC = 5 = OCRA
        f.sync(7);
        assert_eq!(f.ftcsr & ftcsr::OCFA, 0);
        f.sync(8);
        assert_eq!((f.frc, f.ftcsr & ftcsr::OCFA), (6, ftcsr::OCFA));
    }

    #[test]
    fn frc_write_takes_effect_at_the_end_and_beats_the_increment() {
        let mut f = Frt::new(0);
        poke(&mut f, 0xFFFF_FE12, 0x01, 0);
        // FRC lower-byte write over clocks [5, 16): edges 8 and 16 fall
        // inside it and are lost (H §11.7 item 3).
        assert!(f.write(0xFFFF_FE13, 0x00, 5, 16));
        assert_eq!(f.frc, 0x0100);
        f.sync(24);
        assert_eq!(f.frc, 0x0101);
        // A short write cycle with one edge inside loses that edge too.
        let mut g = Frt::new(0);
        g.sync(7);
        poke(&mut g, 0xFFFF_FE12, 0x01, 7);
        assert!(g.write(0xFFFF_FE13, 0x00, 7, 9));
        assert_eq!(g.frc, 0x0100);
    }

    #[test]
    fn clear_beats_an_frc_write_and_an_ocr_write_disables_the_match() {
        let mut f = Frt::new(0);
        poke(&mut f, 0xFFFF_FE11, 0x01, 0); // CCLRA
        poke(&mut f, 0xFFFF_FE14, 0x00, 0);
        poke(&mut f, 0xFFFF_FE15, 0x01, 0); // OCRA = 1
        f.sync(8); // FRC = 1
        poke(&mut f, 0xFFFF_FE12, 0x00, 9);
        assert!(f.write(0xFFFF_FE13, 0x40, 9, 20)); // edge 16: match A
        assert_eq!(f.frc, 0, "§11.7 item 2: the clear wins");
        assert_ne!(f.ftcsr & ftcsr::OCFA, 0);
        let mut g = Frt::new(0);
        poke(&mut g, 0xFFFF_FE14, 0x00, 0);
        poke(&mut g, 0xFFFF_FE15, 0x01, 0); // OCRA = 1
        g.sync(8); // FRC = 1
        assert!(g.write(0xFFFF_FE15, 0x09, 9, 20)); // edge 16 inside
        assert_eq!(g.ftcsr & ftcsr::OCFA, 0, "§11.7 item 4: match disabled");
        assert_eq!((g.frc, g.ocr[0]), (2, 9));
    }

    #[test]
    fn request_needs_level_enable_and_latency() {
        let mut f = Frt::new(5);
        poke(&mut f, 0xFFFF_FE15, 0x00, 0); // OCRA = 0000 (temp 0)
        f.sync(8);
        assert_eq!(f.request_at(8), None, "level 0");
        poke(&mut f, 0xFFFF_FE60, 0x0900, 9);
        poke(&mut f, 0xFFFF_FE66, 0x0060, 9);
        assert_eq!(f.request_at(9), None, "OCIAE clear");
        poke(&mut f, 0xFFFF_FE10, 0x08, 10);
        f.sync(8 * 0x1_0000 + 8);
        assert_ne!(f.ftcsr & ftcsr::OCFA, 0, "FRC passed OCRA = 0");
        let rise = f.request_rise.expect("pending");
        assert_eq!(f.request_at(rise + REQUEST_LATENCY - 1), None);
        assert_eq!(f.request_at(rise + REQUEST_LATENCY), Some((9, 0x60)));
    }
}
