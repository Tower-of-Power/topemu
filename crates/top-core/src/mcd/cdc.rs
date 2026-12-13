// SPDX-License-Identifier: MPL-2.0
//! LC8951 indexed registers, decoder and gate transfer circuit (S-MCD-CD).
use super::gate::{Port, Unknown, merge};
use crate::cdrom::edc;
use top_bus::CycleReq;
use top_state::{MemBlock, pod_struct};

const fn status_edges(us: u64) -> u64 {
    (16_934_400 * us).div_ceil(1_000_000)
}

const MONITOR_VALID_US: u16 = 2750;
// End the monitor validity interval near the next normalized block sync.
pub(super) const MONITOR_REPORT_BYTE: usize =
    2352 - (2352 * 75 * MONITOR_VALID_US as usize).div_ceil(1_000_000);

#[derive(Clone, Copy)]
pub(super) struct Cdc {
    ar: u8,
    dest: u8,
    addr: u32,
    dac: u16,
    dbc: u16,
    wa: u16,
    pt: u16,
    ctrl: [u8; 2],
    interface: u8,
    pending: u8,
    head: [u8; 4],
    subhead: [u8; 4],
    status: [u8; 4],
    first: Option<u8>,
    host: u16,
    ready: bool,
    end: bool,
    pub next: Option<u64>,
    pub valid_until: Option<u64>,
    staged: Option<u16>,
    pub grant: Option<u64>,
    fifo: [u8; 2],
    buffered: u8,
    capture_start: Option<u16>,
    captured: Option<u16>,
}
pod_struct!(Cdc {1=>ar:u8=>0..16,2=>dest:u8=>0..8,3=>addr:u32,4=>dac:u16,5=>dbc:u16,
    6=>wa:u16,7=>pt:u16,8=>ctrl:[u8;2],9=>interface:u8,10=>pending:u8,11=>head:[u8;4],
    12=>subhead:[u8;4],13=>status:[u8;4],14=>first:Option<u8>,15=>host:u16,16=>ready:bool,
    17=>end:bool,18=>next:Option<u64>,19=>valid_until:Option<u64>,20=>staged:Option<u16>,21=>grant:Option<u64>,22=>fifo:[u8;2],23=>buffered:u8=>0..3,
    24=>capture_start:Option<u16>,25=>captured:Option<u16>});

pub(super) enum Beat {
    Pcm(usize, u8),
    Prg(usize, u16),
    Word(usize, u16),
}

impl Cdc {
    pub fn power() -> Self {
        Self {
            status: [0, 0, 0, 128],
            head: [0, 0, 0, 1],
            ar: 0,
            dest: 0,
            addr: 0,
            dac: 0,
            dbc: 0,
            wa: 0,
            pt: 0,
            ctrl: [0; 2],
            interface: 0,
            pending: 0,
            subhead: [0; 4],
            first: None,
            host: 0,
            ready: false,
            end: false,
            next: None,
            valid_until: None,
            staged: None,
            grant: None,
            fifo: [0; 2],
            buffered: 0,
            capture_start: None,
            captured: None,
        }
    }
    /// Gate-array RES0 also resets the mode and host/DMA readback (§4.1).
    pub fn peripheral_reset(&mut self) {
        *self = Self::power();
        self.host = 0xffff;
        self.addr = 0x7fff8;
    }

    pub fn valid(&self, next_sub: u64) -> bool {
        let future_edge = |e: u64| e >= next_sub && e % 4 == 0;
        self.ar < 16
            && self.dest < 8
            && self.addr <= 0x7ffff
            && self.staged.is_some() == self.grant.is_some()
            && self
                .grant
                .is_none_or(|e| future_edge(e) && matches!(self.dest, 4 | 5 | 7))
            && self.next.is_none_or(|e| {
                future_edge(e) && !self.end && !self.ready && matches!(self.dest, 2..=5 | 7)
            })
            && (!self.ready || matches!(self.dest, 2 | 3))
            && (self.dbc <= 0xfff || self.dbc == 0xffff)
            && self.pending & !0x60 == 0
            && self.buffered <= 2
            && (self.capture_start.is_none() || self.writing())
            && (self.captured.is_none() || self.decoding())
    }
    pub const fn irq(&self) -> bool {
        self.interface & self.pending & 0xe0 != 0
    }
    pub const fn destination(&self) -> u8 {
        self.dest
    }
    pub const fn decoding(&self) -> bool {
        self.ctrl[0] & 128 != 0
    }
    pub(super) const fn writing(&self) -> bool {
        self.ctrl[0] & 0x84 == 0x84
    }
    /// Earliest CD oscillator edge at which an active DMA transfer can raise DTEI (IRQ5).
    pub(super) fn dtei_irq_edge(&self) -> Option<u64> {
        if self.interface & 64 == 0 || self.end || self.ready {
            return None;
        }
        let next = self.next?;
        next.checked_add(u64::from(self.dbc).saturating_mul(self.period()))
    }
    const fn correcting_stream(&self) -> bool {
        self.writing() && self.ctrl[0] & 3 != 0
    }

    fn period(&self) -> u64 {
        if self.dest == 4 { 80 } else { 16 }
    }

    pub fn register(
        &mut self,
        port: Port,
        offset: u32,
        req: &CycleReq,
        edge: u64,
        strict: bool,
    ) -> Result<u16, Unknown> {
        let write = req.kind.is_write();
        let (upper, lower) = req.strobes();
        let value = req.data.to_be_bytes()[3];
        let mode = u16::from_be_bytes([
            (u8::from(self.end) << 7) | (u8::from(self.ready) << 6) | self.dest,
            if port == Port::Sub { self.ar } else { 0 },
        ]);
        match offset {
            4 => {
                if write && port == Port::Sub {
                    let [hi, lo] = merge(mode, req).to_be_bytes();
                    if upper {
                        if (self.next.is_some() || self.grant.is_some()) && strict {
                            return Err(Unknown::CdcDma);
                        }
                        self.dest = hi & 7;
                        self.addr = 0;
                        self.ready = false;
                        self.end = false;
                        self.next = None;
                        self.first = None;
                        self.staged = None;
                        self.grant = None;
                        self.buffered = 0;
                    }
                    if lower {
                        self.ar = lo & 15;
                    }
                }
                Ok(mode)
            }
            6 if port == Port::Sub => {
                if !lower {
                    return Ok(0);
                }
                let v = if write {
                    self.write(value, edge, strict)?;
                    0
                } else {
                    self.read(strict)?
                };
                if self.ar != 0 {
                    self.ar = (self.ar + 1) & 15;
                }
                Ok(u16::from(v))
            }
            8 => {
                if !write && self.ready && self.dest == if port == Port::Sub { 3 } else { 2 } {
                    self.ready = false;
                    if !self.end {
                        self.next = edge
                            .checked_next_multiple_of(4)
                            .and_then(|e| e.checked_add(self.period()));
                    }
                }
                Ok(self.host)
            }
            10 if port == Port::Sub => {
                let reg = ((self.addr >> 3) & 0xffff) as u16;
                if write {
                    self.addr = u32::from(merge(reg, req)) * 8;
                }
                Ok(reg)
            }
            _ => Err(Unknown::Reserved),
        }
    }
    fn read(&mut self, strict: bool) -> Result<u8, Unknown> {
        Ok(match self.ar {
            0 => {
                if strict {
                    return Err(Unknown::CdcDecode);
                }
                255
            }
            1 => {
                !(self.pending
                    | if self.next.is_some() || self.ready && !self.end {
                        0x0a
                    } else {
                        0
                    })
            }
            2 => self.dbc.to_le_bytes()[0],
            3 => (self.dbc >> 8) as u8,
            4..=7 => {
                (if self.ctrl[1] & 1 != 0 {
                    self.subhead
                } else {
                    self.head
                })[usize::from(self.ar - 4)]
            }
            8 => self.pt.to_le_bytes()[0],
            9 => (self.pt >> 8) as u8,
            10 => self.wa.to_le_bytes()[0],
            11 => (self.wa >> 8) as u8,
            15 => {
                self.pending &= !32;
                self.status[3]
            }
            ar => self.status[usize::from(ar - 12)],
        })
    }
    fn write(&mut self, v: u8, edge: u64, strict: bool) -> Result<(), Unknown> {
        fn byte(old: u16, high: bool, v: u8) -> u16 {
            let mut b = old.to_le_bytes();
            b[usize::from(high)] = v;
            u16::from_le_bytes(b)
        }
        match self.ar {
            0 | 14 => return Err(Unknown::CdcDecode),
            1 => {
                self.interface = v;
                if v & 2 == 0 {
                    self.next = None;
                    self.first = None;
                    self.staged = None;
                    self.grant = None;
                    self.buffered = 0;
                    self.ready = false;
                }
            }
            2 | 3 => self.dbc = byte(self.dbc, self.ar == 3, v) & 4095,
            4 | 5 => self.dac = byte(self.dac, self.ar == 5, v),
            6 if self.interface & 2 != 0 => {
                if strict || !matches!(self.dest, 2..=5 | 7) || self.next.is_some() || self.ready {
                    return Err(Unknown::CdcDma);
                }
                // DAC is a byte address. The gate pairs the bytes for RAM
                // writes without changing the source (CD-drive, Host transfers).
                self.end = false;
                self.first = None;
                self.buffered = 0;
                self.next = edge
                    .checked_next_multiple_of(4)
                    .and_then(|e| e.checked_add(self.period()));
            }
            6 => {}
            7 => self.pending &= !64,
            8 | 9 => {
                if self.ctrl[0] & 0x84 == 0x84 {
                    return Err(Unknown::CdcDecode);
                }
                self.wa = byte(self.wa, self.ar == 9, v);
            }
            10 => {
                if v & 8 != 0
                    || v & 3 != 0 && v & 4 == 0
                    || strict && v & 128 != 0 && !self.decoding()
                {
                    return Err(Unknown::CdcDecode);
                }
                self.ctrl[0] = v;
                if !self.writing() {
                    self.capture_start = None;
                }
                if !self.decoding() {
                    self.captured = None;
                    self.pending &= !32;
                    self.valid_until = None;
                    self.status[3] = 128;
                }
            }
            11 => self.ctrl[1] = v,
            12 | 13 => self.pt = byte(self.pt, self.ar == 13, v),
            15 => {
                let (dest, addr) = (self.dest, self.addr);
                *self = Self::power();
                self.dest = dest;
                self.addr = addr;
            }
            _ => unreachable!(),
        }
        Ok(())
    }
    pub fn check_mode(&self, index: usize, mode: u8) -> Result<(), Unknown> {
        if self.decoding() && matches!(index, 15 | 2351) && mode != 1 && self.ctrl[0] & 3 != 0 {
            return Err(Unknown::CdcDecode);
        }
        Ok(())
    }
    pub fn incoming(&mut self, index: usize, raw: &[u8; 2352], ram: &mut MemBlock, edge: u64) {
        if !self.decoding() {
            return;
        }
        if index == 0 {
            self.capture_start = self.writing().then_some(self.wa);
        }
        if self.writing() {
            assert!(ram.set(usize::from(self.wa & 0x3fff), raw[index]));
            self.wa = self.wa.wrapping_add(1);
        }
        match index {
            12..=15 => {
                if !self.correcting_stream() {
                    self.head[index - 12] = raw[index];
                }
                if index == 15 {
                    self.status[2] =
                        (self.status[2] & 15) | ((raw[15] & 7) << 4) | (u8::from(raw[15] > 7) << 7);
                }
            }
            16..=19 => {
                if !self.correcting_stream() {
                    self.subhead[index - 16] = raw[index];
                }
                if index == 18 {
                    self.status[2] = (self.status[2] & !1) | ((raw[18] >> 5) & 1);
                }
            }
            MONITOR_REPORT_BYTE if !self.writing() => {
                self.captured = None;
                let (form2, mismatch) = self.block_format(raw);
                self.publish_status(form2, mismatch, false, edge);
            }
            2351 if self.writing() => self.finish_block(raw, ram, edge),
            _ => {}
        }
    }

    fn finish_block(&mut self, incoming: &[u8; 2352], ram: &mut MemBlock, edge: u64) {
        let captured = self.capture_start.take();
        let previous = core::mem::replace(&mut self.captured, captured);
        let correcting = self.correcting_stream();
        // CD-drive spec, "Decoder controls, storage and status". EDAC
        // consumes the preceding captured block while input writes the next.
        let Some(start) = (if correcting { previous } else { captured }) else {
            return;
        };
        let mut stored = [0; 2352];
        let raw = if correcting {
            for (offset, byte) in stored.iter_mut().enumerate() {
                *byte = ram.bytes()[(usize::from(start) + offset) & 0x3fff];
            }
            &stored
        } else {
            incoming
        };
        let (form2, mismatch) = self.block_format(raw);
        let (block, passed, corrected) = self.decode_block(raw, ram, start, form2, mismatch);
        self.pt = start.wrapping_add(12);
        if correcting {
            self.head.copy_from_slice(&block[12..16]);
            self.subhead.copy_from_slice(&block[16..20]);
        }
        self.status[0] = (u8::from(passed) << 7) | u8::from(!passed && self.ctrl[0] & 3 != 0);
        self.publish_status(form2, mismatch, corrected, edge);
    }

    fn block_format(&self, raw: &[u8; 2352]) -> (bool, bool) {
        let mode2 = raw[15] == 2;
        let form2 = mode2
            && (if self.ctrl[0] & 16 != 0 {
                raw[18] & 32 != 0
            } else {
                self.ctrl[1] & 4 != 0
            });
        let mismatch = self.ctrl[1] & 2 != 0 && mode2 != (self.ctrl[1] & 8 != 0);
        (form2, mismatch)
    }

    fn publish_status(&mut self, form2: bool, mismatch: bool, corrected: bool, edge: u64) {
        self.status[2] =
            (self.status[2] & 0xf3) | (self.ctrl[1] & 8) | (u8::from(form2 || mismatch) << 2);
        self.status[3] = u8::from(corrected) << 5;
        self.pending |= 32;
        // S Appendix E nominal valid widths, expressed on the drive clock.
        let us = if !self.writing() {
            u64::from(MONITOR_VALID_US)
        } else if form2 {
            1500
        } else {
            1800
        };
        self.valid_until = edge.checked_add(status_edges(us));
    }

    fn decode_block(
        &self,
        raw: &[u8; 2352],
        ram: &mut MemBlock,
        start: u16,
        form2: bool,
        mismatch: bool,
    ) -> ([u8; 2352], bool, bool) {
        let (begin, end) = if raw[15] == 1 {
            (0, 2064)
        } else if form2 {
            (16, 2348)
        } else {
            (16, 2072)
        };
        let check =
            |bytes: &[u8; 2352]| edc(&bytes[begin..end]).to_le_bytes() == bytes[end..end + 4];
        let mut block = *raw;
        let mut corrected = false;
        let mut passed = check(raw);
        if !form2 && !mismatch && self.ctrl[0] & 0x20 != 0 && self.ctrl[0] & 3 != 0 {
            corrected =
                crate::cdrom::correct(&mut block, self.ctrl[0] & 1 != 0, self.ctrl[0] & 2 != 0);
            passed = check(&block);
            if passed && corrected && self.ctrl[1] & 0x10 != 0 {
                for (i, (&new, &old)) in block.iter().zip(raw).enumerate() {
                    if new != old {
                        assert!(ram.set((usize::from(start) + i) & 0x3fff, new));
                    }
                }
            }
        }
        if !passed || !corrected {
            block = *raw;
        }
        (block, passed, corrected)
    }

    pub(super) fn diagnostic_sector(
        &self,
        diagnostics: &mut crate::diagnostics::Ring,
        index: usize,
        frame: u32,
        raw: &[u8; 2352],
    ) {
        use crate::{DiagnosticEvent, Drive};
        if index == 0 && self.decoding() {
            diagnostics.push(DiagnosticEvent::SectorRead {
                drive: Drive::Cdd,
                lba: crate::diagnostics::lba(frame),
            });
        }
        if index == 2351 && self.writing() {
            let no_sync = raw[..12] != [0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0];
            if no_sync || self.status[0] & 1 != 0 {
                diagnostics.push(DiagnosticEvent::DecoderError {
                    drive: Drive::Cdd,
                    lba: crate::diagnostics::lba(frame),
                    no_sync,
                });
            }
        }
    }

    pub fn expire(&mut self) {
        self.pending &= !32;
        self.status[3] |= 128;
        self.valid_until = None;
    }
    pub fn strobe(&mut self, edge: u64, ram: &MemBlock) {
        // DAC follows the input of the two-byte FIFO. DBC follows its output.
        let wanted = self.dbc.min(1) as u8 + 1;
        while self.buffered < wanted {
            self.fifo[usize::from(self.buffered)] = ram.bytes()[usize::from(self.dac & 0x3fff)];
            self.dac = self.dac.wrapping_add(1);
            self.buffered += 1;
        }
        let value = self.fifo[0];
        self.fifo[0] = self.fifo[1];
        self.buffered -= 1;
        if self.dest == 4 {
            self.staged = Some(u16::from(value));
        } else if let Some(first) = self.first.take() {
            let word = u16::from_be_bytes([first, value]);
            if self.dest <= 3 {
                self.host = word;
                self.ready = true;
            } else {
                self.staged = Some(word);
            }
        } else {
            self.first = Some(value);
        }
        self.end = self.dbc == 0;
        self.dbc = self.dbc.wrapping_sub(1);
        if self.end {
            self.pending |= 64;
            self.first = None;
        }
        self.grant = self.staged.and_then(|_| edge.checked_add(4));
        self.next = if self.end || self.ready {
            None
        } else {
            edge.checked_add(self.period())
        };
    }
    pub fn commit(&mut self) -> Beat {
        let data = self.staged.take().expect("priced gate beat");
        self.grant = None;
        let address = self.addr as usize;
        self.addr = self.addr.wrapping_add(2) & 0x7ffff;
        match self.dest {
            4 => Beat::Pcm((address / 2) & 4095, data.to_le_bytes()[0]),
            5 => Beat::Prg(address & 0x7fffe, data),
            7 => Beat::Word(address, data),
            _ => unreachable!(),
        }
    }
}
