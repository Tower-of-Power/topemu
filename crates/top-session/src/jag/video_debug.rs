// SPDX-License-Identifier: MPL-2.0
//! Retain OP passes, Tom interrupts and blits from committed scheduler phases, and
//! project them with peeks for the video viewers. Nothing here reaches the
//! machine or its saved image.

use alloc::{collections::VecDeque, sync::Arc, vec, vec::Vec};

use top_core::jag::debug::{Bank, DebugEvent, JagSample, OpStage, colour};
use top_host_api::{
    JAG_LINE_WORDS, JagBitmap, JagOpEnd, JagOpLine, JagOpObject, JagVideoIrq, JagVideoRequest,
    JagVideoView,
};

use super::{JagSession, blit_debug};

/// Objects kept per pass. A runaway list is counted past this.
const OBJECTS: usize = 256;
const IRQS: usize = 256;
const BITMAP_WIDTH: u16 = 640;
const BITMAP_HEIGHT: u16 = 256;
const REGISTERS: [(&str, u16); 24] = [
    ("VMODE", 0x28),
    ("BORD1", 0x2a),
    ("BORD2", 0x2c),
    ("HP", 0x2e),
    ("HBB", 0x30),
    ("HBE", 0x32),
    ("HS", 0x34),
    ("HVS", 0x36),
    ("HDB1", 0x38),
    ("HDB2", 0x3a),
    ("HDE", 0x3c),
    ("VP", 0x3e),
    ("VBB", 0x40),
    ("VBE", 0x42),
    ("VS", 0x44),
    ("VDB", 0x46),
    ("VDE", 0x48),
    ("VEB", 0x4a),
    ("VEE", 0x4c),
    ("VI", 0x4e),
    ("HEQ", 0x54),
    ("BG", 0x58),
    ("PIT0", 0x50),
    ("PIT1", 0x52),
];

#[derive(Default)]
pub(super) struct Recorder {
    lines: Vec<Arc<JagOpLine>>,
    current: Option<JagOpLine>,
    /// Arrival tick of the last object's header.
    object_at: u64,
    previous_vc: Option<u16>,
    irqs: VecDeque<JagVideoIrq>,
    blits: blit_debug::Log,
}

impl Recorder {
    pub fn retain(&mut self, at: u64, event: DebugEvent) {
        match event {
            DebugEvent::Reset => *self = Self::default(),
            DebugEvent::OpPass { vc, hc, olp, vmode } => {
                // A pass whose end fell outside the record is dropped.
                self.current = Some(JagOpLine {
                    vc,
                    hc,
                    at,
                    olp,
                    vmode,
                    words: vec![0; JAG_LINE_WORDS],
                    owners: vec![0; JAG_LINE_WORDS],
                    rgb: vec![[0; 3]; JAG_LINE_WORDS],
                    ..JagOpLine::default()
                });
                self.object_at = at;
            }
            DebugEvent::OpPhrase {
                stage,
                address,
                data,
                next,
                taken,
            } => self.phrase(at, stage, address, data, next, taken),
            DebugEvent::OpWrite { word, value } => {
                let Some(line) = &mut self.current else {
                    return;
                };
                let word = usize::from(word);
                let index = line.objects.len();
                if let Some(slot) = line.words.get_mut(word) {
                    *slot = value;
                    // Words of an omitted object have no listed owner.
                    line.owners[word] = if line.omitted == 0 {
                        u16::try_from(index).unwrap_or_default()
                    } else {
                        u16::MAX
                    };
                    if let Some(object) = line.objects.last_mut().filter(|_| line.omitted == 0) {
                        object.words = object.words.saturating_add(1);
                    }
                }
            }
            DebugEvent::OpPassEnd { cut_off } => {
                let end = if cut_off {
                    JagOpEnd::CutOff
                } else {
                    JagOpEnd::Finished
                };
                if let Some(line) = self.current.take() {
                    let line = self.close(line, at, end);
                    self.store(line);
                }
            }
            DebugEvent::TomIrq { sources, hc, vc } => {
                if self.irqs.len() == IRQS {
                    self.irqs.pop_front();
                }
                self.irqs.push_back(JagVideoIrq {
                    at,
                    sources,
                    hc,
                    vc,
                });
            }
            event => self.blits.retain(at, event),
        }
    }

    fn phrase(
        &mut self,
        at: u64,
        stage: OpStage,
        address: u32,
        data: u64,
        next: Option<u32>,
        taken: bool,
    ) {
        let Some(line) = &mut self.current else {
            return;
        };
        line.phrases = line.phrases.saturating_add(1);
        if stage == OpStage::Header {
            if line.omitted == 0
                && let Some(object) = line.objects.last_mut()
            {
                object.ticks = at.saturating_sub(self.object_at);
            }
            self.object_at = at;
            if line.objects.len() == OBJECTS {
                line.omitted = line.omitted.saturating_add(1);
            } else {
                line.objects.push(JagOpObject {
                    address,
                    header: data,
                    taken,
                    ..JagOpObject::default()
                });
            }
        }
        if line.omitted != 0 {
            return;
        }
        if let Some(object) = line.objects.last_mut() {
            match stage {
                OpStage::Attributes => object.attributes = Some(data),
                OpStage::Scale => object.scale = Some(data),
                _ => {}
            }
            if next.is_some() {
                object.next = next;
            }
        }
    }

    fn close(&self, mut line: JagOpLine, at: u64, end: JagOpEnd) -> JagOpLine {
        if line.omitted == 0
            && let Some(object) = line.objects.last_mut()
        {
            object.ticks = at.saturating_sub(self.object_at);
        }
        line.end = end;
        line.ticks = at.saturating_sub(line.at);
        line.rgb = decode_line(&line.words, line.vmode);
        line
    }

    /// Keep lines in VC order, dropping those the beam passed without a pass.
    fn store(&mut self, line: JagOpLine) {
        if let Some(previous) = self.previous_vc {
            let vc = line.vc;
            self.lines.retain(|old| {
                if previous < vc {
                    old.vc <= previous || old.vc > vc
                } else {
                    old.vc <= previous && old.vc > vc
                }
            });
        }
        self.previous_vc = Some(line.vc);
        match self.lines.binary_search_by_key(&line.vc, |old| old.vc) {
            Ok(index) => self.lines[index] = Arc::new(line),
            Err(index) => self.lines.insert(index, Arc::new(line)),
        }
    }

    /// Stored passes, with the unfinished one in its VC slot.
    fn lines(&self, cut: u64) -> Vec<Arc<JagOpLine>> {
        let mut lines = self.lines.clone();
        if let Some(current) = &self.current {
            let line = Arc::new(self.close(current.clone(), cut, JagOpEnd::Running));
            match lines.binary_search_by_key(&line.vc, |old| old.vc) {
                Ok(index) => lines[index] = line,
                Err(index) => lines.insert(index, line),
            }
        }
        lines
    }
}

fn rgb16(word: u16, vmode: u16) -> [u8; 3] {
    colour::rgb8(if vmode & 0x106 == 0x100 {
        JagSample::Mixed(word)
    } else if vmode & 6 == 6 {
        JagSample::Rgb16(word)
    } else {
        JagSample::Cry16(word)
    })
}

/// MODE 1 packs G, R, spare, B into two words; both take the pixel's colour.
fn decode_line(words: &[u16], vmode: u16) -> Vec<[u8; 3]> {
    if vmode & 6 != 2 {
        return words.iter().map(|&word| rgb16(word, vmode)).collect();
    }
    words
        .chunks_exact(2)
        .flat_map(|pair| {
            let [g, r] = pair[0].to_be_bytes();
            [[r, g, pair[1].to_be_bytes()[1]]; 2]
        })
        .collect()
}

impl JagSession {
    pub(super) fn video_view(&self, request: JagVideoRequest) -> JagVideoView {
        let raster = self.system.jag_debug_raster();
        let cut = self.cut().edge;
        let vmode = raster.register(0x28).unwrap_or_default();
        let (int1_pending, int1_enabled) = self.system.jag_debug_int1();
        let (olp, object_flag) = self.system.jag_debug_op();
        let table: Vec<u16> = (0..=u8::MAX).map(|index| raster.clut(index)).collect();
        let buffers = [Bank::A, Bank::B].map(|bank| raster.line_buffer(bank).to_vec());
        let recorder = self.debug.video.as_ref();
        let lines = recorder.map_or_else(Vec::new, |recorder| recorder.lines(cut));
        let (blits, blits_running) =
            recorder.map_or_else(Default::default, |recorder| recorder.blits.frames(cut));
        let bitmap = request
            .object
            .and_then(|(vc, index)| self.bitmap(&lines, vc, index));
        JagVideoView {
            recording: recorder.is_some(),
            cut,
            hc: raster.read(4).unwrap_or_default(),
            vc: raster.read(6).unwrap_or_default(),
            int1_pending,
            int1_enabled,
            olp,
            object_flag,
            registers: REGISTERS
                .iter()
                .map(|&(name, offset)| (name, raster.register(offset).unwrap_or_default()))
                .collect(),
            clut_cry: table
                .iter()
                .map(|&word| colour::rgb8(JagSample::Cry16(word)))
                .collect(),
            clut_rgb: table
                .iter()
                .map(|&word| colour::rgb8(JagSample::Rgb16(word)))
                .collect(),
            clut: table,
            buffer_rgb: [
                decode_line(&buffers[0], vmode),
                decode_line(&buffers[1], vmode),
            ],
            buffers,
            scan_bank: raster.scan_bank() as u8,
            lines,
            blits,
            blits_running,
            irqs: recorder.map_or_else(Vec::new, |r| r.irqs.iter().copied().collect()),
            bitmap,
        }
    }

    /// Decode the rows left in the earliest record of the selected object, so
    /// the preview does not shrink as the field consumes it.
    fn bitmap(&self, lines: &[Arc<JagOpLine>], vc: u16, index: u16) -> Option<JagBitmap> {
        let line = lines.iter().find(|line| line.vc == vc)?;
        let selected = line.objects.get(usize::from(index))?;
        let object = lines
            .iter()
            .flat_map(|line| &line.objects)
            .find(|object| {
                object.address == selected.address && object.attributes == selected.attributes
            })
            .unwrap_or(selected);
        let bits = u32::from(object.bits_per_pixel()?);
        let per_phrase = 64 / bits;
        let width = u16::try_from(u32::from(object.iwidth()?.max(1)) * per_phrase)
            .unwrap_or(u16::MAX)
            .min(BITMAP_WIDTH);
        let height = object.height().min(BITMAP_HEIGHT);
        let stride = u32::from(object.dwidth()?) * 8;
        let pitch = u32::from(object.pitch()?) * 8;
        let [_, _, trans, _] = object.flags()?;
        // The palette base fills the index bits a shallow pixel lacks.
        let mask = if bits <= 8 { u8::MAX >> (8 - bits) } else { 0 };
        let base = object.palette_index()?.wrapping_shl(1) & !mask;
        let vmode = line.vmode;
        let mut pixels = Vec::with_capacity(usize::from(width) * usize::from(height));
        for row in 0..u32::from(height) {
            let start = object.data().wrapping_add(row * stride);
            for x in 0..u32::from(width) {
                let phrase = start.wrapping_add(x / per_phrase * pitch);
                let offset = x % per_phrase * bits;
                let value = self.pixel(phrase, offset, bits);
                pixels.push(value.filter(|&value| value != 0 || !trans).map(|value| {
                    let [_, _, _, low] = value.to_be_bytes();
                    match bits {
                        32 => {
                            let [g, r, _, b] = value.to_be_bytes();
                            [r, g, b]
                        }
                        16 => {
                            let [_, _, high, low] = value.to_be_bytes();
                            rgb16(u16::from_be_bytes([high, low]), vmode)
                        }
                        _ => rgb16(self.system.jag_debug_raster().clut(base | low), vmode),
                    }
                }));
            }
        }
        Some(JagBitmap {
            width,
            height,
            pixels,
        })
    }

    /// `bits` bits at bit `offset` of the phrase at `address`, MSB first.
    fn pixel(&self, address: u32, offset: u32, bits: u32) -> Option<u32> {
        let mut value = 0;
        for byte in offset / 8..=(offset + bits - 1) / 8 {
            let address = address.wrapping_add(byte) & 0xff_ffff;
            value = value << 8 | u32::from(self.system.jag_debug_byte(true, address)?);
        }
        Some(if bits < 8 {
            value >> (8 - bits - offset % 8) & ((1 << bits) - 1)
        } else {
            value
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BITMAP: u64 = 4 << 14;

    fn pass(recorder: &mut Recorder, at: u64, vc: u16) {
        recorder.retain(
            at,
            DebugEvent::OpPass {
                vc,
                hc: 0,
                olp: 0x1000,
                vmode: 7,
            },
        );
    }

    fn header(recorder: &mut Recorder, at: u64, address: u32, data: u64) {
        recorder.retain(
            at,
            DebugEvent::OpPhrase {
                stage: OpStage::Header,
                address,
                data,
                next: None,
                taken: false,
            },
        );
    }

    #[test]
    fn writes_belong_to_the_object_being_drawn() {
        let mut recorder = Recorder::default();
        pass(&mut recorder, 10, 40);
        header(&mut recorder, 12, 0x1000, BITMAP);
        recorder.retain(
            13,
            DebugEvent::OpWrite {
                word: 3,
                value: 0xf800,
            },
        );
        header(&mut recorder, 20, 0x1010, 4);
        assert_eq!(recorder.lines(21)[0].end, JagOpEnd::Running);
        recorder.retain(25, DebugEvent::OpPassEnd { cut_off: true });
        let line = recorder.lines(30)[0].clone();
        assert_eq!(line.end, JagOpEnd::CutOff);
        assert_eq!((line.ticks, line.phrases), (15, 2));
        let (index, object) = line.object_at(3).unwrap();
        assert_eq!((index, object.words, object.ticks), (0, 1, 8));
        assert_eq!(line.object_at(4), None);
        assert_eq!(line.rgb[3], [0xf8, 0, 0]);
    }

    #[test]
    fn a_skipped_line_leaves_the_record() {
        let mut recorder = Recorder::default();
        for vc in [40, 42, 44, 40, 44] {
            pass(&mut recorder, u64::from(vc), vc);
            recorder.retain(u64::from(vc) + 1, DebugEvent::OpPassEnd { cut_off: false });
        }
        let kept: Vec<_> = recorder.lines(100).iter().map(|line| line.vc).collect();
        assert_eq!(kept, [40, 44]);
    }
}
