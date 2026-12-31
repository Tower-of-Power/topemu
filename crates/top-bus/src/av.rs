// SPDX-License-Identifier: MPL-2.0
//! Native video-source observations (ADR-0005 §§3, 7).
pub mod aux_screen;
pub mod draw;
mod frame_step;
pub mod jag;
pub mod md_layers;
pub mod md_raster;
pub mod pcfx;
mod views;

pub use aux_screen::{
    AuxAspect, AuxAudioBatch, AuxAudioBuffer, AuxAudioMark, AuxPart, AuxPixelFormat, AuxRotation,
    AuxScreenDesc, AuxScreenRef, AuxSink, MAX_AUX_ICONS, aux_audio_digest,
};
pub use frame_step::ends_frame_step;
pub use views::{FrameSet, ViewId, ViewSet, ViewWriter, assert_forwards_views};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
/// Native DAC sample (ADR-0030). Bits 24–30 hold the tag when present.
/// Use the field or line source to select the format. Legacy SMS, GG and
/// TI codes can carry tag zero. The public flag masks apply to
/// legacy sources only. RGB888 and light own all 24 low bits.
pub struct PixelCode(pub u32);

/// What the low 24 bits of a source's samples hold (ADR-0063 §6).
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum PixelLayout {
    /// The source's own code and flags, with the colour in bits 0–14.
    Native,
    /// Red, green and blue. Bit 31 is blanking.
    Rgb888,
    /// An amount of light in the source's unit; 0 is dark. Bit 31 is blanking,
    /// and a source with no blanking inside its delivered rows never sets it.
    /// The largest code of a source is not its full brightness: that number
    /// belongs to the presentation profile.
    Light,
}

impl PixelCode {
    /// Blanking of every layout that owns the low 24 bits.
    const HIGH_BLANK: u32 = 1 << 31;

    /// Embedded tag, sufficient to distinguish the mixed MD and MARS stream.
    #[must_use]
    pub const fn source_tag(self) -> u8 {
        self.0.to_be_bytes()[0] & 0x7f
    }

    /// Encode a native RGB sample. `None` denotes blank.
    ///
    /// # Panics
    /// Panics if the source does not use RGB888.
    #[must_use]
    pub const fn rgb888(source: SourceId, sample: Option<[u8; 3]>) -> Self {
        assert!(
            matches!(source.layout(), PixelLayout::Rgb888),
            "expected an RGB888 source"
        );
        let payload = match sample {
            Some([r, g, b]) => u32::from_be_bytes([0, r, g, b]),
            None => Self::HIGH_BLANK,
        };
        Self(source.pixel_tag() | payload)
    }

    /// Return the encoder input (black during blanking). Reject mismatched
    /// tags and noncanonical blank words with a nonzero payload.
    #[must_use]
    pub const fn rgb_components(self, source: SourceId) -> Option<[u8; 3]> {
        let [_, r, g, b] = self.0.to_be_bytes();
        if !matches!(source.layout(), PixelLayout::Rgb888)
            || self.source_tag() != source as u8
            || (self.is_blank(source) && r | g | b != 0)
        {
            return None;
        }
        Some([r, g, b])
    }

    /// Encode an amount of light. `None` denotes blank.
    ///
    /// # Panics
    /// Panics if the source does not use [`PixelLayout::Light`] or the amount
    /// needs more than 24 bits.
    #[must_use]
    pub const fn light(source: SourceId, amount: Option<u32>) -> Self {
        assert!(
            matches!(source.layout(), PixelLayout::Light),
            "expected a light source"
        );
        let payload = match amount {
            Some(amount) => {
                assert!(amount < 1 << 24, "an amount of light has 24 bits");
                amount
            }
            None => Self::HIGH_BLANK,
        };
        Self(source.pixel_tag() | payload)
    }

    /// Return the amount of light (dark during blanking). Reject mismatched
    /// tags and noncanonical blank words with a nonzero payload.
    #[must_use]
    pub const fn light_amount(self, source: SourceId) -> Option<u32> {
        let amount = self.0 & 0x00ff_ffff;
        if !matches!(source.layout(), PixelLayout::Light)
            || self.source_tag() != source as u8
            || (self.is_blank(source) && amount != 0)
        {
            return None;
        }
        Some(amount)
    }

    /// Test blanking in a valid sample from the specified field or line.
    /// This selects a mask without validating the tag. Use [`Self::rgb_components`]
    /// or [`Self::light_amount`] to validate those layouts first.
    #[must_use]
    pub const fn is_blank(self, source: SourceId) -> bool {
        let mask = match source.layout() {
            PixelLayout::Rgb888 | PixelLayout::Light => Self::HIGH_BLANK,
            PixelLayout::Native if matches!(source, SourceId::PcfxMixer) => Self::HIGH_BLANK,
            PixelLayout::Native => Self::SOURCE_BLANK,
        };
        self.0 & mask != 0
    }

    /// The source is blank. Driven black can have all colour bits clear.
    pub const SOURCE_BLANK: u32 = 1 << 18;
    /// MD colour-index transparency presented to the 32X mux (YS).
    pub const MD_TRANSPARENT: u32 = 1 << 19;
    /// Through bit of the decoded 32X colour.
    pub const MARS_THROUGH: u32 = 1 << 19;
    /// Line-latched 32X screen priority.
    pub const MARS_PRIORITY: u32 = 1 << 20;
    /// Driven NES backdrop, border, or forced-blank palette sample
    /// (`SourceId::NesPpu`; `SOURCE_BLANK` is clear).
    pub const NES_BACKDROP: u32 = 1 << 19;
    /// RP2C02 dot-326 one-dot grayscale backdrop pulse (`SourceId::NesPpu`).
    pub const NES_BORDER_GRAY: u32 = 1 << 20;

    /// MD Mode 4 DAC select in the source colour code. The RGB222 components
    /// occupy the low two bits of each MD CRAM component field.
    pub const MD_MODE4: u32 = 1 << 12;

    /// Family source selectors. TI carries a palette index in bits 3–0.
    pub const TI_OUTPUT_MASK: u32 = 3 << 21;
    pub const TI_COMPOSITE: u32 = 1 << 21;
    pub const TI_COMPONENT: u32 = 2 << 21;
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Layer {
    PlaneA,
    PlaneB,
    Window,
    Sprite(u8),
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Fetch {
    pub layer: Layer,
    pub line: u16,
    pub slot: u16,
    pub x: i16,
    /// Logical pattern byte address, including the selected bank.
    pub pattern: u32,
    pub row: u8,
    pub attributes: u16,
    pub masked: bool,
}

pub trait LayerSink {
    const ENABLED: bool;
    #[doc(hidden)]
    const MD_RASTER: bool = false;
    #[doc(hidden)]
    fn md_raster(&mut self, _beam: md_raster::MdRasterBeam, _kind: md_raster::MdRasterEventKind) {}
    /// Beginning of a source line, a palette commit, or a control-register change.
    fn state(&mut self, _at: Position, _regs: &[u8; 24], _cram: &[u8]) {}
    /// A pixel the layer compositor must copy from the canonical source.
    fn native(&mut self, _at: Position, _code: PixelCode) {}
    /// Mux inputs of an active dot that needs no canonical copy.
    fn mux(&mut self, _dot: md_layers::MuxDot) {}

    /// Pattern words in low-byte-first order as seen by the fetch, borrowed for this call.
    fn fetch(&mut self, fetch: Fetch, bytes: &[u8]);
}
impl LayerSink for () {
    const ENABLED: bool = false;
    fn fetch(&mut self, _: Fetch, _: &[u8]) {}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Parity {
    Progressive,
    Even,
    Odd,
}

/// The native MD source emits the entire raster, including borders and blanking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Aperture {
    FullRaster,
}

/// The MD source has no output mux and its select track is empty.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldInfo {
    pub index: u64,
    pub complete: bool,
    pub aperture: Aperture,
    pub standard: VideoStandard,
    pub start: u64,
    pub end: u64,
    pub parity: Parity,
    pub aligned: bool,
    /// Presentation metadata for an interval that opens inside a scanline.
    /// This does not participate in VID2 or VID3.
    pub start_cut: Option<FieldCut>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldCut {
    pub raster: u16,
    /// Reference ticks from the start of the aperture row to the cut.
    pub offset: u64,
    pub line_ticks: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Span {
    pub raster: u16,
    /// Absolute reference tick of the first pixel in the batch.
    pub start: u64,
    pub period: u64,
}

/// NEC PAC presentation latches for one VCE line.
#[derive(Clone, Copy, Debug, Default)]
pub struct PceLdLine {
    /// Mounted side slot and absolute picture index.
    pub picture: Option<(u8, u32)>,
    pub second: bool,
    pub mode: u8,
    /// Sprite, background, backdrop, blanking.
    pub weights: [u8; 4],
}

/// Borrowed line segments. Split calls at a common period are contiguous in
/// time and belong to one canonical span in the consumer.
pub trait FrameSink {
    /// Whether a producer needs to compute and deliver pixel codes.
    fn wants_pixels(&self) -> bool {
        true
    }

    /// Optional debugger attribution, parallel to the following colour span.
    fn wants_palette(&self) -> bool {
        false
    }
    fn palette_span(&mut self, _codes: &[PixelCode]) {}
    fn span(&mut self, span: Span, codes: &[PixelCode]);
    /// Deliver a span with the horizontal position supplied by the device.
    fn positioned_span(&mut self, _x: u16, span: Span, codes: &[PixelCode]) {
        self.span(span, codes);
    }
    /// Deliver evenly spaced spans of one line. `codes` holds `group` codes
    /// for each span and the last one may be shorter. The spans differ from
    /// `first` only in their start, `step` ticks after the one before.
    fn positioned_groups(
        &mut self,
        mut x: u16,
        mut first: Span,
        step: u64,
        group: u16,
        codes: &[PixelCode],
    ) {
        for codes in codes.chunks(usize::from(group.max(1))) {
            self.positioned_span(x, first, codes);
            x = x.wrapping_add(group);
            first.start = first.start.wrapping_add(step);
        }
    }
    /// Deliver a span with the physical line origin, even when a capture
    /// opens after its first pixel.
    fn raster_span(&mut self, _origin: u64, span: Span, codes: &[PixelCode]) {
        self.span(span, codes);
    }
    /// A line segment of one view of a machine that shows several (ADR-0063
    /// §2). A sink that knows no views keeps the first. A sink that forwards
    /// to another one must forward this too, or it drops an eye.
    fn view_span(&mut self, view: ViewId, origin: u64, span: Span, codes: &[PixelCode]) {
        if view == ViewId::FIRST {
            self.raster_span(origin, span, codes);
        }
    }
    /// A board reset restarted the raster at `origin`. A capture of whole
    /// fields drops the picture of the field cut short. PCM stays contiguous.
    fn field_restart(&mut self, _origin: u64) {}

    /// One source of the Atari 7800 video mux, with its native line origin.
    fn a7800_raster(&mut self, origin: u64, span: Span, codes: &[PixelCode], selected: bool) {
        if selected {
            self.raster_span(origin, span, codes);
        }
    }

    /// Whether the sink accepts longer raster spans. Each raster source and
    /// each PCM stream keeps its own timestamp order, but calls from
    /// different streams may interleave differently between source
    /// selections. The Atari 7800 is the first user.
    fn relaxed_stream_order(&self) -> bool {
        false
    }

    /// The video source selected from this board tick onward.
    fn a7800_select(&mut self, _at: u64, _source: SourceId) {}

    /// Return at the first newly detected Atari 7800 frame boundary.
    fn a7800_stop_after_frame(&self) -> bool {
        false
    }

    /// Canonical PCM from a board that mixes sound in the same pass as its
    /// picture. The default drops it, as a picture-only sink must.
    fn pcm(&mut self, _batch: PcmBatch<'_>) {}
    /// Text from an opt-in developer log port, stamped with the producer's
    /// edge. `level` is the guest's severity, where its protocol has one.
    /// The default drops it, so discarded and predicted runs print nothing.
    fn debug_log(&mut self, _edge: u64, _level: Option<u8>, _text: &[u8]) {}
    /// PCE listening mix on the same grid as the canonical pair.
    /// Canonical consumers keep receiving the original output.
    fn pce_pcm(&mut self, canonical: PcmBatch<'_>, _listening: [i16; 2]) {
        self.pcm(canonical);
    }

    /// Optional NEC PAC presentation data alongside the canonical VCE spans.
    fn pce_ld_line(&mut self, _raster: u16, _line: PceLdLine) {}
    fn pce_ld_dot(&mut self, _class: u8, _overlay: PixelCode, span: Span, pixel: PixelCode) {
        self.span(span, &[pixel]);
    }

    /// Opt in to Game Boy APU inspection on the same grid as canonical PCM.
    fn wants_gb_apu_samples(&self) -> bool {
        false
    }
    fn gb_apu_sample(&mut self, _sample: GbApuSample) {}

    /// Opt in to retained GBA hardware compatibility evidence.
    fn wants_gba_guest_facts(&self) -> bool {
        false
    }
    fn gba_guest_fact(&mut self, _fact: crate::guest::GbaGuestFact) {}
    /// What the sink needs from accesses that the board answers in a batch.
    /// `None` asks for every access as a [`crate::guest::GbaGuestFact`],
    /// which costs a full bus transfer for each.
    ///
    /// Methods for one family on this shared trait are a known debt. New
    /// ones should wait for a family extension.
    fn gba_memory_watch(&mut self) -> Option<crate::guest::GbaMemoryWatch<'_>> {
        None
    }

    /// Atari 7800 listening channels. TIA occupies bits 0–1, cartridge
    /// POKEYs bits 2–9, XM POKEY bits 10–13 and YM2151 bits 14–21.
    /// None disables the extra audio projection.
    fn a7800_listening_mask(&self) -> Option<u32> {
        None
    }
    /// Accumulate the held listening level over this many reference ticks.
    fn a7800_listening_interval(&mut self, _ticks: u64, _level: i32) {}
    /// Close the parallel interval before the corresponding canonical PCM.
    fn a7800_listening_sample(&mut self, _ticks: u64) {}
    /// The held masked YM2151 frame, once the monitor has observed a full chip frame.
    fn a7800_listening_ym(&self) -> Option<[i16; 2]> {
        None
    }
    fn a7800_hold_listening_ym(&mut self, _sample: [i16; 2]) {}
}

/// Game Boy channel signals before the canonical mix and high-pass filter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbApuSample {
    pub index: u64,
    pub digital: [u8; 4],
    /// Integrated, stereo channel contributions in Q16 PCM units.
    pub input: [[i64; 2]; 4],
    pub connected: bool,
}

/// A picture sink paired with a PCM sink, for a board that produces both
/// in one pass.
pub struct AvSink<'a, V: FrameSink + ?Sized, A: AudioSink + ?Sized> {
    pub video: &'a mut V,
    pub audio: &'a mut A,
}

impl<V: FrameSink + ?Sized, A: AudioSink + ?Sized> FrameSink for AvSink<'_, V, A> {
    fn debug_log(&mut self, edge: u64, level: Option<u8>, text: &[u8]) {
        self.video.debug_log(edge, level, text);
    }
    fn wants_palette(&self) -> bool {
        self.video.wants_palette()
    }
    fn palette_span(&mut self, codes: &[PixelCode]) {
        self.video.palette_span(codes);
    }
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.video.span(span, codes);
    }
    fn positioned_span(&mut self, x: u16, span: Span, codes: &[PixelCode]) {
        self.video.positioned_span(x, span, codes);
    }
    fn positioned_groups(
        &mut self,
        x: u16,
        first: Span,
        step: u64,
        group: u16,
        codes: &[PixelCode],
    ) {
        self.video.positioned_groups(x, first, step, group, codes);
    }
    fn a7800_raster(&mut self, origin: u64, span: Span, codes: &[PixelCode], selected: bool) {
        self.video.a7800_raster(origin, span, codes, selected);
    }
    fn relaxed_stream_order(&self) -> bool {
        self.video.relaxed_stream_order()
    }
    fn a7800_select(&mut self, at: u64, source: SourceId) {
        self.video.a7800_select(at, source);
    }
    fn a7800_stop_after_frame(&self) -> bool {
        self.video.a7800_stop_after_frame()
    }
    fn pce_ld_line(&mut self, raster: u16, line: PceLdLine) {
        self.video.pce_ld_line(raster, line);
    }
    fn pce_ld_dot(&mut self, class: u8, overlay: PixelCode, span: Span, pixel: PixelCode) {
        self.video.pce_ld_dot(class, overlay, span, pixel);
    }
    fn wants_pixels(&self) -> bool {
        self.video.wants_pixels()
    }
    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.video.raster_span(origin, span, codes);
    }
    fn view_span(&mut self, view: ViewId, origin: u64, span: Span, codes: &[PixelCode]) {
        self.video.view_span(view, origin, span, codes);
    }
    fn field_restart(&mut self, origin: u64) {
        self.video.field_restart(origin);
    }
    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.audio.push(batch);
    }
}

/// Raster coordinates at which an observation becomes visible.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Position {
    pub line: u16,
    pub h: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SourceId {
    MegaDrive = 0,
    MasterSystem = 1,
    GameGear = 2,
    MarsVdp = 3,
    DiscreteTiVdp = 4,
    ScIoBus = 5,
    Tia = 6,
    GbPpu = 7,
    GbApu = 8,
    /// Atari Lynx LCD scanout.
    LynxLcd = 9,
    SnesPpu = 10,
    SnesApu = 11,
    NesPpu = 12,
    NesApu = 13,
    /// 3DO CLIO digital encoder-input video scanout.
    TdoClio = 14,
    /// PC Engine colour encoder at the digital output tap.
    PceVce = 15,
    /// Atari Jaguar Tom video: the field source, and the tag of RGB888
    /// samples and blanking (ADR-0035). Decode with [`jag::JagSample`].
    JagTom = 16,
    /// Sample-only tag for Tom's native 16-bit modes. Never a field source.
    JagTomNative = 17,
    GbaLcd = 18,
    GbaSound = 19,
    /// Atari 5200 GTIA packed colour-clock pairs (ADR-0036 §4).
    A5200Gtia = 20,
    /// PC-FX encoder-input YUV stream (ADR-0037).
    PcfxMixer = 21,
    /// Atari 7800 MARIA paletted raster (ADR-0038).
    Maria = 22,
    /// Atari 8-bit computer `GTIA` packed colour-clock pairs (ADR-0039 §6).
    A8Gtia = 23,
    /// Tiger Game.com LCD grey levels, 0 (lightest) to 4 (ADR-0052).
    GamecomLcd = 24,
    /// `PlayStation` graphics chip, 15-bit or 24-bit display output as RGB888
    /// (ADR-0053).
    PsxGpu = 25,
    /// Intel 8244 or 8245, one 4-bit colour index per half dot (ADR-0048 §3).
    I8244 = 26,
    /// Virtual Boy display: light in units of 5 ns (ADR-0046 §4.1).
    VbVip = 27,
    /// Intellivision STIC, 4-bit colour numbers with their border (ADR-0050).
    Stic = 28,
    /// Magnavox Odyssey video summer: 1 for the background grey and 2 for a
    /// spot, blank during sync (ADR-0047 §6).
    OdysseySummer = 29,
    /// Philips CD-i `MCD212` mixer output as RGB888, 768 samples to a line
    /// (ADR-0054).
    CdiMcd212 = 30,
    /// Zeebo posted display in the slot reserved by ADR-0062 §4.
    ZeeboDisplay = 31,
    /// Nintendo 64 video interface, after its filters and gamma, as RGB888
    /// (ADR-0059 §3).
    N64Vi = 32,
    /// Fairchild Channel F cell picture, colour numbers 0 to 7 with the row's
    /// background resolved, 128 cells to a line (ADR-0049).
    ChannelfCells = 33,
    /// Apple Pippin video controller, after its colour table, as RGB888
    /// (ADR-0058 §3).
    PippinVideo = 34,
    /// Sega Dreamcast video output with its border, one sample for each frame
    /// buffer pixel, as RGB888 (ADR-0060 §3).
    DcHolly = 35,
    /// FM Towns Marty output control, after its palettes, as RGB888
    /// (ADR-0055 §6).
    MartyVideo = 36,
    /// Amiga CD32 Lisa output, RGB888 (ADR-0057 §6).
    AgaLisa = 37,
    /// Bandai `WonderSwan` panel: a 12-bit colour, or a grey level of the
    /// monochrome chip in all three components (ADR-0051 §3).
    WswanLcd = 38,
    /// Sega Saturn VDP2 mixer output, RGB888 (ADR-0056 §5).
    SaturnVdp2 = 39,
    /// Motorola MC6847, one native colour code or blank per half clock (ADR-0081).
    Mc6847 = 40,
    /// Sunplus SPG290A TV encoder output as RGB888 (ADR-0083).
    Spg290 = 41,
    /// Nokia N-Gage and N-Gage QD LCD, native 12-bit colour (ADR-0094).
    NgageLcd = 42,
}

const _: () = assert!(SourceId::NgageLcd as u8 <= 0x7f);

impl SourceId {
    /// Source bits for a tagged pixel. Bit 31 is reserved for blanking.
    ///
    /// # Panics
    /// Panics if a future source exceeds the seven-bit tag space.
    #[must_use]
    pub const fn pixel_tag(self) -> u32 {
        assert!(self as u8 <= 0x7f);
        (self as u32) << 24
    }

    /// The layout of this source's samples. It never changes for a source.
    #[must_use]
    pub const fn layout(self) -> PixelLayout {
        match self {
            Self::TdoClio
            | Self::JagTom
            | Self::PsxGpu
            | Self::CdiMcd212
            | Self::ZeeboDisplay
            | Self::N64Vi
            | Self::PippinVideo
            | Self::DcHolly
            | Self::MartyVideo
            | Self::AgaLisa
            | Self::SaturnVdp2
            | Self::Spg290 => PixelLayout::Rgb888,
            Self::VbVip | Self::OdysseySummer => PixelLayout::Light,
            Self::MegaDrive
            | Self::MasterSystem
            | Self::GameGear
            | Self::MarsVdp
            | Self::DiscreteTiVdp
            | Self::ScIoBus
            | Self::Tia
            | Self::GbPpu
            | Self::GbApu
            | Self::LynxLcd
            | Self::SnesPpu
            | Self::SnesApu
            | Self::NesPpu
            | Self::NesApu
            | Self::PceVce
            | Self::JagTomNative
            | Self::GbaLcd
            | Self::GbaSound
            | Self::A5200Gtia
            | Self::PcfxMixer
            | Self::Maria
            | Self::A8Gtia
            | Self::GamecomLcd
            | Self::I8244
            | Self::Stic
            | Self::ChannelfCells
            | Self::WswanLcd
            | Self::Mc6847
            | Self::NgageLcd => PixelLayout::Native,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoStandard {
    Ntsc,
    Pal,
    Secam,
    /// 60 Hz scanning with PAL colour (ADR-0063 §8). It selects a colour
    /// profile, a composite filter and a label. It never selects a clock, a
    /// line count or a console model: the machine profile does.
    PalM,
}

/// The scanning family of a [`VideoStandard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldRate {
    Hz50,
    Hz60,
}

impl VideoStandard {
    /// The answer to "50 or 60", which a comparison with [`Self::Pal`] gets
    /// wrong for the other two standards. Not an exact rate.
    #[must_use]
    pub const fn fields_per_second_class(self) -> FieldRate {
        match self {
            Self::Ntsc | Self::PalM => FieldRate::Hz60,
            Self::Pal | Self::Secam => FieldRate::Hz50,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SourceLine {
    pub raster: u16,
    pub origin: u64,
    pub first_span: u32,
    pub span_count: u32,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SourceSpan {
    pub start: u64,
    pub period: u64,
    pub count: u16,
    pub first: u32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SelRun {
    pub raster: u16,
    pub start: u32,
    pub len: u32,
    pub pass: SourceId,
}

/// Borrowed until the session reuses the buffers for its next interval.
pub struct Field<'a> {
    pub info: FieldInfo,
    pub source: SourceId,
    pub lines: &'a [SourceLine],
    pub spans: &'a [SourceSpan],
    pub codes: &'a [PixelCode],
    pub select: &'a [SelRun],
}

/// Position in the session's video arenas at a canonical debugger cut.
#[derive(Clone, Copy)]
pub struct FieldPrefix {
    lines: usize,
    spans: usize,
    codes: usize,
    last_line_spans: u32,
    last_span_count: u16,
    complete: bool,
}

impl FieldPrefix {
    /// Native lines retained so far.
    #[must_use]
    pub const fn lines(&self) -> usize {
        self.lines
    }

    /// Native spans retained so far.
    #[must_use]
    pub const fn spans(&self) -> usize {
        self.spans
    }

    /// Colour codes retained so far. A parallel attribution arena indexes the
    /// same way.
    #[must_use]
    pub const fn codes(&self) -> usize {
        self.codes
    }

    /// Whether every span so far fit in the arenas.
    #[must_use]
    pub const fn complete(&self) -> bool {
        self.complete
    }
}

/// Session-lent arenas. A short arena marks the entire interval incomplete.
/// Appending across a debugger stop coalesces the same spans as a single run.
pub struct FieldWriter<'a> {
    lines: &'a mut [SourceLine],
    spans: &'a mut [SourceSpan],
    codes: &'a mut [PixelCode],
    nl: usize,
    ns: usize,
    nc: usize,
    complete: bool,
}
impl<'a> FieldWriter<'a> {
    pub fn new(
        lines: &'a mut [SourceLine],
        spans: &'a mut [SourceSpan],
        codes: &'a mut [PixelCode],
    ) -> Self {
        Self {
            lines,
            spans,
            codes,
            nl: 0,
            ns: 0,
            nc: 0,
            complete: true,
        }
    }
    #[must_use]
    pub const fn prefix(&self) -> FieldPrefix {
        FieldPrefix {
            lines: self.nl,
            spans: self.ns,
            codes: self.nc,
            last_line_spans: if self.nl != 0 {
                self.lines[self.nl - 1].span_count
            } else {
                0
            },
            last_span_count: if self.ns != 0 {
                self.spans[self.ns - 1].count
            } else {
                0
            },
            complete: self.complete,
        }
    }

    /// Reopen the same arenas at the saved end of their retained prefix.
    pub fn resume(&mut self, prefix: FieldPrefix) {
        self.nl = prefix.lines.min(self.lines.len());
        self.ns = prefix.spans.min(self.spans.len());
        self.nc = prefix.codes.min(self.codes.len());
        if self.nl != 0 && self.nl == prefix.lines {
            self.lines[self.nl - 1].span_count = prefix.last_line_spans;
        }
        if self.ns != 0 && self.ns == prefix.spans {
            self.spans[self.ns - 1].count = prefix.last_span_count;
        }
        self.complete = prefix.complete
            && (self.nl, self.ns, self.nc) == (prefix.lines, prefix.spans, prefix.codes);
    }

    #[must_use]
    pub fn finish(self, info: FieldInfo) -> Field<'a> {
        Field {
            info: FieldInfo {
                complete: info.complete && self.complete,
                ..info
            },
            source: SourceId::MegaDrive,
            lines: &self.lines[..self.nl],
            spans: &self.spans[..self.ns],
            codes: &self.codes[..self.nc],
            select: &[],
        }
    }
    /// Finish a raster whose first captured line can begin partway
    /// through a row. Keep the missing prefix in the span offsets.
    #[must_use]
    pub fn finish_source(mut self, info: FieldInfo, source: SourceId, origin: u64) -> Field<'a> {
        if self.nl != 0 {
            let first = &mut self.lines[0];
            let offset = first.origin.checked_sub(origin);
            if let Some(offset) = offset {
                first.origin = origin;
                for span in &mut self.spans[..first.span_count as usize] {
                    if let Some(start) = span.start.checked_add(offset) {
                        span.start = start;
                    } else {
                        self.complete = false;
                    }
                }
            } else {
                self.complete = false;
            }
        }
        let mut field = self.finish(info);
        field.source = source;
        field
    }

    /// Append whole groups that cannot merge, to a line already open.
    /// Returns false, with nothing written, if any of that does not hold.
    fn append_groups(&mut self, first: Span, step: u64, group: u16, codes: &[PixelCode]) -> bool {
        let size = usize::from(group);
        // A span merges with one that ends where it starts.
        let length = first.period.checked_mul(u64::from(group));
        if size == 0 || codes.len() % size != 0 || length.is_none_or(|length| length == step) {
            return false;
        }
        let count = codes.len() / size;
        let (Some(line), Some(last)) = (
            self.nl.checked_sub(1).map(|line| self.lines[line]),
            self.spans[..self.ns].last(),
        ) else {
            return false;
        };
        let Some(start) = first.start.checked_sub(line.origin) else {
            return false;
        };
        let follows = last.period == first.period
            && last
                .period
                .checked_mul(u64::from(last.count))
                .and_then(|length| last.start.checked_add(length))
                == Some(start);
        let fits = u32::try_from(self.nc + codes.len()).is_ok()
            && step
                .checked_mul(count as u64)
                .and_then(|length| first.start.checked_add(length))
                .is_some();
        if line.raster != first.raster || follows || !fits {
            return false;
        }
        let (Some(spans), Some(dst), Ok(code), Ok(added)) = (
            self.spans.get_mut(self.ns..self.ns + count),
            self.codes.get_mut(self.nc..self.nc + codes.len()),
            u32::try_from(self.nc),
            u32::try_from(count),
        ) else {
            return false;
        };
        dst.copy_from_slice(codes);
        let mut at = SourceSpan {
            start,
            period: first.period,
            count: group,
            first: code,
        };
        for span in spans {
            *span = at;
            at.start = at.start.wrapping_add(step);
            at.first = at.first.wrapping_add(u32::from(group));
        }
        self.lines[self.nl - 1].span_count += added;
        self.ns += count;
        self.nc += codes.len();
        true
    }

    fn append(&mut self, s: Span, c: &[PixelCode], line_origin: Option<u64>) -> Option<()> {
        let n = u16::try_from(c.len()).ok()?;
        let end = self.nc.checked_add(c.len())?;
        let dst = self.codes.get_mut(self.nc..end)?;
        // A programmed beam can emit the same raster twice in succession
        // (ADR-0005 §2.1). An explicit origin distinguishes the two rows.
        let previous = self.lines[..self.nl]
            .last()
            .filter(|line| line.raster == s.raster);
        let (same_line, origin) = match (previous, line_origin) {
            (Some(line), Some(origin)) if origin != line.origin => {
                let last = self.spans[..self.ns].last()?;
                let elapsed = origin.checked_sub(line.origin)?.checked_sub(last.start)?;
                if elapsed < last.period.checked_mul(u64::from(last.count))? {
                    return None;
                }
                (false, origin)
            }
            (Some(line), _) => (true, line.origin),
            (None, _) => (false, line_origin.unwrap_or(s.start)),
        };
        let start = s.start.checked_sub(origin)?;
        let merge = self.spans[..self.ns]
            .last()
            .filter(|p| {
                same_line
                    && p.period == s.period
                    && p.period
                        .checked_mul(u64::from(p.count))
                        .and_then(|n| p.start.checked_add(n))
                        == Some(start)
            })
            .and_then(|p| p.count.checked_add(n));
        if let Some(total) = merge {
            self.spans[self.ns - 1].count = total;
        } else {
            let new = SourceSpan {
                start,
                period: s.period,
                count: n,
                first: u32::try_from(self.nc).ok()?,
            };
            let span = self.spans.get_mut(self.ns)?;
            if !same_line {
                *self.lines.get_mut(self.nl)? = SourceLine {
                    raster: s.raster,
                    origin,
                    first_span: u32::try_from(self.ns).ok()?,
                    span_count: 0,
                };
                self.nl += 1;
            }
            *span = new;
            self.ns += 1;
            self.lines[self.nl - 1].span_count += 1;
        }
        dst.copy_from_slice(c);
        self.nc = end;
        Some(())
    }
}
impl FrameSink for FieldWriter<'_> {
    fn span(&mut self, s: Span, c: &[PixelCode]) {
        if self.complete && !c.is_empty() {
            self.complete = self.append(s, c, None).is_some();
        }
    }

    fn raster_span(&mut self, origin: u64, s: Span, c: &[PixelCode]) {
        if self.complete && !c.is_empty() {
            self.complete = self.append(s, c, Some(origin)).is_some();
        }
    }

    fn positioned_groups(
        &mut self,
        _: u16,
        mut first: Span,
        step: u64,
        group: u16,
        mut codes: &[PixelCode],
    ) {
        let size = usize::from(group.max(1));
        while self.complete && !codes.is_empty() {
            if self.append_groups(first, step, group, codes) {
                return;
            }
            // The first group may open the line or merge with the last span.
            let (head, rest) = codes.split_at(size.min(codes.len()));
            self.span(first, head);
            first.start = first.start.wrapping_add(step);
            codes = rest;
        }
    }
}

/// Frames on the power-on anchored 48 kHz grid (ADR-0005 §4).
pub struct PcmBatch<'a> {
    pub first: u64,
    pub rate: u32,
    pub frames: &'a [[i16; 2]],
}

pub trait AudioSink {
    fn push(&mut self, batch: PcmBatch<'_>);
}

impl AudioSink for () {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

/// Output that a stopped run can roll back to the end of its retained prefix.
///
/// A discarded pass writes tentative spans and samples. The sink must forget
/// them when the run restores its entry state and replays only the prefix, and
/// it must append the replayed prefix once, so that a run with stops produces
/// the output of one without.
pub trait Retain: FrameSink {
    /// A position in the output.
    type Mark: Copy;

    /// The end of what the sink holds.
    fn mark(&self) -> Self::Mark;

    /// Forget everything after `mark`.
    fn resume(&mut self, mark: Self::Mark);
}

impl Retain for FieldWriter<'_> {
    type Mark = FieldPrefix;

    fn mark(&self) -> FieldPrefix {
        self.prefix()
    }

    fn resume(&mut self, mark: FieldPrefix) {
        FieldWriter::resume(self, mark);
    }
}

impl FrameSink for () {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {}
}

enum VideoError {
    Invalid,
    Wide,
}

impl Field<'_> {
    /// ADR-0031 selects VID2 or VID3 according to referenced span timing.
    /// A partial field has no canonical digest.
    #[must_use]
    pub fn digest(&self) -> Option<u64> {
        let mut h = top_state::Xxh64::new(0);
        match self.write_video::<false>(&mut h) {
            Ok(()) => {}
            Err(VideoError::Invalid) => return None,
            Err(VideoError::Wide) => {
                h = top_state::Xxh64::new(0);
                self.write_video::<true>(&mut h).ok()?;
            }
        }
        Some(h.finish())
    }

    /// Append the tagged VID2 stream to a composition's evidence (ADR-0017).
    /// Returns `None` for incomplete fields, invalid ranges or counts, or
    /// referenced span timing above `u32::MAX`. Discard the sink on failure
    /// because it may already contain a prefix of the stream.
    pub fn write_vid2(&self, h: &mut impl top_state::Put) -> Option<()> {
        self.write_video::<false>(h).ok()
    }

    /// Whether a referenced span needs the VID3 widths.
    fn is_wide(&self) -> bool {
        let wide = |value: u64| u32::try_from(value).is_err();
        self.lines.iter().any(|line| {
            let first = line.first_span as usize;
            first
                .checked_add(line.span_count as usize)
                .and_then(|end| self.spans.get(first..end))
                .is_some_and(|spans| {
                    spans
                        .iter()
                        .any(|span| wide(span.start) || wide(span.period))
                })
        })
    }

    fn write_video<const WIDE: bool>(&self, h: &mut impl top_state::Put) -> Result<(), VideoError> {
        let count = u32::try_from(self.lines.len()).map_err(|_| VideoError::Invalid)?;
        video_header::<WIDE>(self.info, count, h)?;
        self.write_lines::<WIDE>(h)?;
        video_selection::<WIDE>(self.select, h)
    }

    fn write_lines<const WIDE: bool>(&self, h: &mut impl top_state::Put) -> Result<(), VideoError> {
        use VideoError::{Invalid, Wide};
        use top_state::Pod;
        // Keep adjacent span headers and dots together so the digest sink
        // usually handles a whole raster line in one write after its metadata.
        // Each header occupies three (VID2) or five (VID3) big-endian words.
        let mut words = [[0; 4]; 512];
        let header = if WIDE { 5 } else { 3 };
        for line in self.lines {
            (self.source as u8).put(h);
            line.raster.put(h);
            line.span_count.put(h);
            let first = line.first_span as usize;
            let end = first.checked_add(line.span_count as usize).ok_or(Invalid)?;
            let mut used = 0;
            for span in self.spans.get(first..end).ok_or(Invalid)? {
                let first = span.first as usize;
                let mut codes = self
                    .codes
                    .get(first..first.checked_add(usize::from(span.count)).ok_or(Invalid)?)
                    .ok_or(Invalid)?;
                if words.len() - used < header {
                    h.put(words[..used].as_flattened());
                    used = 0;
                }
                let dst = &mut words[used..used + header];
                if WIDE {
                    let bytes = dst.as_flattened_mut();
                    bytes[..8].copy_from_slice(&span.start.to_be_bytes());
                    bytes[8..16].copy_from_slice(&span.period.to_be_bytes());
                } else {
                    dst[0] = u32::try_from(span.start).map_err(|_| Wide)?.to_be_bytes();
                    dst[1] = u32::try_from(span.period).map_err(|_| Wide)?.to_be_bytes();
                }
                dst[header - 1] = u32::from(span.count).to_be_bytes();
                used += header;
                while !codes.is_empty() {
                    if used == words.len() {
                        h.put(words.as_flattened());
                        used = 0;
                    }
                    let (chunk, rest) = codes.split_at(codes.len().min(words.len() - used));
                    for (word, code) in words[used..].iter_mut().zip(chunk) {
                        *word = code.0.to_be_bytes();
                    }
                    used += chunk.len();
                    codes = rest;
                }
            }
            if used != 0 {
                h.put(words[..used].as_flattened());
            }
        }
        Ok(())
    }
}

/// Encode a complete interval with multiple source rasters and its mux track.
/// One span that needs the ADR-0031 widths makes the whole stream VID3.
#[must_use]
pub fn muxed_video_digest(info: FieldInfo, fields: &[Field<'_>], select: &[SelRun]) -> Option<u64> {
    let count = fields.iter().try_fold(0_u32, |count, field| {
        if !field.info.complete {
            return None;
        }
        count.checked_add(u32::try_from(field.lines.len()).ok()?)
    })?;
    let mut hash = top_state::Xxh64::new(0);
    if fields.iter().any(Field::is_wide) {
        write_muxed::<true>(info, count, fields, select, &mut hash).ok()?;
    } else {
        write_muxed::<false>(info, count, fields, select, &mut hash).ok()?;
    }
    Some(hash.finish())
}

fn write_muxed<const WIDE: bool>(
    info: FieldInfo,
    count: u32,
    fields: &[Field<'_>],
    select: &[SelRun],
    h: &mut impl top_state::Put,
) -> Result<(), VideoError> {
    video_header::<WIDE>(info, count, h)?;
    for field in fields {
        field.write_lines::<WIDE>(h)?;
    }
    video_selection::<WIDE>(select, h)
}

fn video_header<const WIDE: bool>(
    info: FieldInfo,
    count: u32,
    h: &mut impl top_state::Put,
) -> Result<(), VideoError> {
    use VideoError::Invalid;
    use top_state::Pod;
    if !info.complete {
        return Err(Invalid);
    }
    h.put(if WIDE { b"VID3" } else { b"VID2" });
    let parity: u8 = match info.parity {
        Parity::Progressive => 0,
        Parity::Even => 1,
        Parity::Odd => 2,
    };
    parity.put(h);
    info.aligned.put(h);
    count.put(h);
    Ok(())
}

fn video_selection<const WIDE: bool>(
    select: &[SelRun],
    h: &mut impl top_state::Put,
) -> Result<(), VideoError> {
    use VideoError::Invalid;
    use top_state::Pod;
    u32::try_from(select.len()).map_err(|_| Invalid)?.put(h);
    for run in select {
        run.raster.put(h);
        if WIDE {
            u64::from(run.start).put(h);
            u64::from(run.len).put(h);
        } else {
            run.start.put(h);
            run.len.put(h);
        }
        (run.pass as u8).put(h);
    }
    Ok(())
}

/// ADR-0005 §6, AUD1. Supply the contiguous PCM interval with its first
/// power-on grid index. The field's completeness is a session decision.
#[must_use]
pub fn audio_digest(first: u64, frames: &[[i16; 2]]) -> Option<u64> {
    use top_state::{Pod, Put, Xxh64};

    let mut h = Xxh64::new(0);
    h.put(b"AUD1");
    first.put(&mut h);
    u32::try_from(frames.len()).ok()?.put(&mut h);
    for frame in frames {
        frame.put(&mut h);
    }
    Some(h.finish())
}

/// A value the host holds and asserts again after every load and every
/// rollback burst (ADR-0006 §1.7). Rumble and LED values match libretro.
/// A speaker level is an instantaneous observation at the current cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Level {
    /// Game Gear's unmasked mono PSG level, in thousandths of one
    /// channel's full-scale amplitude.
    GameGearSpeaker {
        milli: i32,
    },
    /// A motor of the device at `at`: a pad, or a pack in one of its sockets
    /// (ADR-0065 §8).
    Rumble {
        at: crate::DevicePath,
        motor: RumbleMotor,
        strength: u16,
    },
    Led {
        index: u32,
        on: bool,
    },
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RumbleMotor {
    Strong = 0,
    Weak = 1,
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::*;
    use top_state::{Put, Xxh64};

    /// Only the default bodies of the trait on top of a writer.
    struct OneByOne<'a>(FieldWriter<'a>);

    impl FrameSink for OneByOne<'_> {
        fn span(&mut self, span: Span, codes: &[PixelCode]) {
            self.0.span(span, codes);
        }
    }

    type Arenas = (Vec<SourceLine>, Vec<SourceSpan>, Vec<PixelCode>);

    fn arenas(lines: usize, spans: usize, codes: usize) -> Arenas {
        (
            vec![SourceLine::default(); lines],
            vec![SourceSpan::default(); spans],
            vec![PixelCode(0); codes],
        )
    }

    #[test]
    fn consecutive_equal_rasters_keep_distinct_physical_origins() {
        let (mut lines, mut spans, mut codes) = arenas(2, 2, 4);
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let span = |start| Span {
            raster: 0,
            start,
            period: 2,
        };
        writer.raster_span(100, span(102), &[PixelCode(1)]);
        writer.raster_span(100, span(104), &[PixelCode(2)]);
        let prefix = writer.prefix();
        for invalid in [99, 101, 105] {
            writer.raster_span(invalid, span(106), &[PixelCode(3)]);
            assert!(!writer.prefix().complete());
            writer.resume(prefix);
        }
        writer.raster_span(106, span(106), &[PixelCode(3)]);
        writer.span(span(108), &[PixelCode(4)]);
        let field = writer.finish(INFO);
        assert!(field.digest().is_some());
        assert_eq!(field.lines.len(), 2);
        assert_eq!((field.lines[0].origin, field.lines[1].origin), (100, 106));
        assert_eq!(field.spans.len(), 2);
        assert_eq!((field.spans[0].start, field.spans[0].count), (2, 2));
        assert_eq!((field.spans[1].start, field.spans[1].count), (0, 2));
    }

    #[test]
    fn grouped_spans_equal_single_spans() {
        // Raster, start, period, step, group and code count of each call.
        let calls: [(u16, u64, u64, u64, u16, u16); 12] = [
            (0, 1_000, 0, 1_500, 2, 40),
            (0, 31_000, 0, 1_500, 2, 200),
            (1, 400_000, 0, 1_500, 2, 2),
            (1, 401_500, 0, 1_500, 2, 6),
            // Groups that end where the next one starts merge.
            (2, 800_000, 5, 10, 2, 12),
            (2, 800_060, 5, 10, 2, 4),
            // A last group that is not full, and an empty call.
            (3, 900_000, 3, 100, 4, 10),
            (3, 901_000, 3, 100, 4, 0),
            // Equal starts, and a line that opens again.
            (4, 950_000, 0, 0, 2, 6),
            (3, 990_000, 1, 50, 3, 9),
            // Before the origin of its line.
            (3, 980_000, 1, 50, 3, 9),
            (5, 999_999, 0, 1_500, 2, 8),
        ];
        let codes: Vec<_> = (0..200).map(PixelCode).collect();
        for (lines, spans, room) in [(8, 200, 400), (2, 200, 400), (8, 30, 400), (8, 200, 45)] {
            // `cut` calls run before the writer is dropped and resumed.
            for cut in 0..=calls.len() {
                for used in 0..=calls.len() {
                    let (mut a, mut b) = (arenas(lines, spans, room), arenas(lines, spans, room));
                    let mut prefixes = None;
                    for part in [&calls[..cut.min(used)], &calls[cut.min(used)..used]] {
                        let mut grouped = FieldWriter::new(&mut a.0, &mut a.1, &mut a.2);
                        let mut single = OneByOne(FieldWriter::new(&mut b.0, &mut b.1, &mut b.2));
                        if let Some((left, right)) = prefixes {
                            grouped.resume(left);
                            single.0.resume(right);
                        }
                        for &(raster, start, period, step, group, count) in part {
                            let first = Span {
                                raster,
                                start,
                                period,
                            };
                            let codes = &codes[..usize::from(count)];
                            grouped.positioned_groups(0, first, step, group, codes);
                            single.positioned_groups(0, first, step, group, codes);
                        }
                        prefixes = Some((grouped.prefix(), single.0.prefix()));
                    }
                    assert!(a == b, "{lines} {spans} {room} {cut} {used}");
                    let (left, right) = prefixes.unwrap();
                    let parts = |prefix: FieldPrefix| {
                        (
                            (prefix.lines, prefix.spans, prefix.codes),
                            (prefix.last_line_spans, prefix.last_span_count),
                            prefix.complete,
                        )
                    };
                    assert_eq!(parts(left), parts(right));
                    let digest = |arenas: &mut Arenas, prefix| {
                        let mut writer =
                            FieldWriter::new(&mut arenas.0, &mut arenas.1, &mut arenas.2);
                        writer.resume(prefix);
                        writer.finish(INFO).digest()
                    };
                    assert_eq!(digest(&mut a, left), digest(&mut b, right));
                }
            }
        }
    }

    #[test]
    fn pixel_tags_and_rgb_blanking_are_disjoint() {
        assert_eq!(size_of::<PixelCode>(), 4);
        for tag in [16u8, 19, 127] {
            for blank in [0, 0x80] {
                let code = PixelCode(u32::from_be_bytes([tag | blank, 0xff, 0xff, 0xff]));
                assert_eq!(code.source_tag(), tag);
            }
        }
        let source = SourceId::TdoClio;
        for red in 0..=255 {
            let rgb = [red, 255, 255];
            let code = PixelCode::rgb888(source, Some(rgb));
            assert_eq!(code.rgb_components(source), Some(rgb));
            assert!(!code.is_blank(source));
            assert_eq!(code.rgb_components(SourceId::MegaDrive), None);
        }
        let blank = PixelCode::rgb888(source, None);
        assert_eq!(blank.0, 0x8e00_0000);
        assert!(blank.is_blank(source));
        assert_eq!(PixelCode(blank.0 | 1).rgb_components(source), None);
        assert!(PixelCode(PixelCode::SOURCE_BLANK).is_blank(SourceId::GameGear));
    }

    #[test]
    #[should_panic(expected = "expected an RGB888 source")]
    fn legacy_sources_cannot_encode_rgb888() {
        let _ = PixelCode::rgb888(SourceId::GbPpu, Some([0; 3]));
    }

    const INFO: FieldInfo = FieldInfo {
        index: 0,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Pal,
        start: 0,
        end: 1 << 50,
        parity: Parity::Progressive,
        aligned: true,
        start_cut: None,
    };

    /// Mega CD detail observes individual VDP dots. A native H40 line must
    /// still fit the same single span and have the same VID2 as plain Play.
    #[test]
    fn h40_layer_observation_preserves_the_native_span_and_digest() {
        let codes: Vec<_> = (0..320).map(|x| PixelCode((x / 8 + x) & 63)).collect();
        let digest = |batch: usize| {
            let (mut lines, mut spans, mut pixels) = arenas(1, 1, codes.len());
            let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut pixels);
            for (i, chunk) in codes.chunks(batch).enumerate() {
                writer.span(
                    Span {
                        raster: 64,
                        start: 960 + 24 * (i * batch) as u64,
                        period: 24,
                    },
                    chunk,
                );
            }
            let field = writer.finish(INFO);
            assert_eq!(field.spans[0].count, 320);
            assert_eq!(field.codes, codes);
            field.digest().unwrap()
        };
        assert_eq!(digest(1), digest(320));
    }

    #[test]
    fn batched_video_matches_scalar_bytes_at_span_and_buffer_edges() {
        struct Bytes(Vec<u8>);
        impl Put for Bytes {
            fn put(&mut self, bytes: &[u8]) {
                self.0.extend_from_slice(bytes);
            }
        }

        let codes: Vec<_> = (0..=u32::from(u16::MAX))
            .map(|i| PixelCode(0x89ab_cdef ^ i))
            .collect();
        // Leave just enough room for the second header, split its dots,
        // force the header into a fresh buffer, or span several buffers.
        for count in [0, 1, 420, 502, 503, 506, 507, 508, 509, 510, 1025, u16::MAX] {
            for wide in [false, true] {
                let spans = [
                    SourceSpan {
                        start: 17,
                        period: 24,
                        count,
                        first: 1,
                    },
                    SourceSpan {
                        start: if wide { 1 << 35 } else { 42 },
                        period: 27,
                        count: 7,
                        first: 0,
                    },
                ];
                let field = Field {
                    info: INFO,
                    source: SourceId::MegaDrive,
                    lines: &[SourceLine {
                        raster: 2,
                        origin: 0,
                        first_span: 0,
                        span_count: 2,
                    }],
                    spans: &spans,
                    codes: &codes,
                    select: &[],
                };
                let mut expected = if wide { b"VID3" } else { b"VID2" }.to_vec();
                expected.extend_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0, 2, 0, 0, 0, 2]);
                for span in spans {
                    for time in [span.start, span.period] {
                        if wide {
                            expected.extend_from_slice(&time.to_be_bytes());
                        } else {
                            expected.extend_from_slice(&u32::try_from(time).unwrap().to_be_bytes());
                        }
                    }
                    expected.extend_from_slice(&u32::from(span.count).to_be_bytes());
                    for i in 0..u32::from(span.count) {
                        let code = codes[(span.first + i) as usize];
                        expected.extend_from_slice(&code.0.to_be_bytes());
                    }
                }
                expected.extend_from_slice(&[0; 4]); // No selection runs.
                let mut actual = Bytes(Vec::new());
                let result = if wide {
                    field.write_video::<true>(&mut actual)
                } else {
                    field.write_video::<false>(&mut actual)
                };
                assert!(result.is_ok());
                assert!(actual.0 == expected, "wide={wide} count={count}");
                assert_eq!(field.digest(), Some(top_state::xxh64(0, &expected)));
            }
        }
    }

    #[test]
    fn timing_width_is_selected_per_referenced_field() {
        let max = u64::from(u32::MAX);
        for (start, period) in [
            (max, max),
            (max + 1, max),
            (max, max + 1),
            (max + (1 << 32), max),
        ] {
            let spans = [
                SourceSpan {
                    start,
                    period,
                    count: 62,
                    first: 0,
                },
                SourceSpan {
                    start: u64::MAX,
                    ..SourceSpan::default()
                },
            ];
            let mut field = Field {
                info: INFO,
                source: SourceId::MegaDrive,
                lines: &[SourceLine {
                    raster: 2,
                    origin: 0,
                    first_span: 0,
                    span_count: 1,
                }],
                spans: &spans,
                codes: &[PixelCode(42); 62],
                select: &[SelRun {
                    raster: 2,
                    start: 1,
                    len: 2,
                    pass: SourceId::MegaDrive,
                }],
            };
            let wide = start > max || period > max;
            let mut expected = Xxh64::new(0);
            expected.put(if wide { b"VID3" } else { b"VID2" });
            expected.put(&[0, 1, 0, 0, 0, 1, 0, 0, 2, 0, 0, 0, 1]);
            if wide {
                expected.put(&start.to_be_bytes());
                expected.put(&period.to_be_bytes());
            } else {
                expected.put(&[255; 8]);
            }
            expected.put(&[0, 0, 0, 62]);
            for _ in 0..62 {
                expected.put(&[0, 0, 0, 42]);
            }
            expected.put(&[0, 0, 0, 1, 0, 2]);
            if wide {
                expected.put(&1u64.to_be_bytes());
                expected.put(&2u64.to_be_bytes());
            } else {
                expected.put(&1u32.to_be_bytes());
                expected.put(&2u32.to_be_bytes());
            }
            expected.put(&[0]);
            assert_eq!(field.digest(), Some(expected.finish()));
            assert_eq!(field.write_vid2(&mut Xxh64::new(0)).is_none(), wide);
            field.codes = &[];
            assert_eq!(field.digest(), None);
        }
    }

    #[test]
    fn a_muxed_field_is_wide_as_a_whole() {
        let max = u64::from(u32::MAX);
        let line = |raster| {
            [SourceLine {
                raster,
                origin: 0,
                first_span: 0,
                span_count: 1,
            }]
        };
        let (first, second) = (line(2), line(3));
        let span = |start| {
            [SourceSpan {
                start,
                period: 4,
                first: 0,
                count: 1,
            }]
        };
        let select = [SelRun {
            raster: 3,
            start: 1,
            len: 2,
            pass: SourceId::MegaDrive,
        }];
        for start in [max, max + 1] {
            let wide = start > max;
            let (narrow, other) = (span(7), span(start));
            let source = |lines, spans, codes| Field {
                info: INFO,
                source: SourceId::MegaDrive,
                lines,
                spans,
                codes,
                select: &[],
            };
            let fields = [
                source(&first, &narrow, &[PixelCode(42)]),
                source(&second, &other, &[PixelCode(43)]),
            ];
            let mut expected = Xxh64::new(0);
            expected.put(if wide { b"VID3" } else { b"VID2" });
            expected.put(&[0, 1, 0, 0, 0, 2]);
            for (raster, start, code) in [(2, 7, 42), (3, start, 43)] {
                // Source, raster, span count.
                expected.put(&[0, 0, raster, 0, 0, 0, 1]);
                if wide {
                    expected.put(&start.to_be_bytes());
                    expected.put(&4u64.to_be_bytes());
                } else {
                    expected.put(&u32::try_from(start).unwrap().to_be_bytes());
                    expected.put(&4u32.to_be_bytes());
                }
                expected.put(&[0, 0, 0, 1, 0, 0, 0, code]);
            }
            expected.put(&[0, 0, 0, 1, 0, 3]);
            if wide {
                expected.put(&1u64.to_be_bytes());
                expected.put(&2u64.to_be_bytes());
            } else {
                expected.put(&1u32.to_be_bytes());
                expected.put(&2u32.to_be_bytes());
            }
            expected.put(&[0]);
            assert_eq!(
                muxed_video_digest(INFO, &fields, &select),
                Some(expected.finish())
            );
        }
    }

    #[test]
    fn wide_prefix_and_resumed_spans_coalesce_without_wrapping() {
        let mut lines = [SourceLine::default(); 1];
        let mut spans = [SourceSpan::default(); 2];
        let mut codes = [PixelCode(0); 3];
        let period = 1u64 << 33;
        let span = Span {
            raster: 0,
            start: period,
            period,
        };
        let prefix = {
            let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
            writer.span(span, &[PixelCode(1)]);
            writer.prefix()
        };
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        writer.resume(prefix);
        writer.span(
            Span {
                start: period * 2,
                ..span
            },
            &[PixelCode(1)],
        );
        let field = writer.finish_source(INFO, SourceId::TdoClio, 0);
        assert_eq!(
            field.spans,
            &[SourceSpan {
                start: period,
                period,
                count: 2,
                first: 0
            }]
        );
        let digest = field.digest().unwrap();
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        writer.span(span, &[PixelCode(1); 2]);
        assert_eq!(
            writer.finish_source(INFO, SourceId::TdoClio, 0).digest(),
            Some(digest)
        );

        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let huge = Span {
            period: 1 << 63,
            ..span
        };
        writer.span(huge, &[PixelCode(1); 2]);
        writer.span(huge, &[PixelCode(1)]);
        let field = writer.finish_source(INFO, SourceId::TdoClio, period + 1);
        assert_eq!(field.spans.len(), 2);
        assert_eq!(field.digest(), None);
    }

    #[test]
    fn field_rate_classes_follow_the_scanning() {
        use VideoStandard::{Ntsc, Pal, PalM, Secam};
        let class = |standard: VideoStandard| standard.fields_per_second_class();
        assert_eq!([Ntsc, PalM].map(class), [FieldRate::Hz60; 2]);
        assert_eq!([Pal, Secam].map(class), [FieldRate::Hz50; 2]);
    }

    #[test]
    fn light_samples_keep_amount_and_blanking_apart() {
        const VIP: SourceId = SourceId::VbVip;
        assert_eq!(VIP as u8, 27);
        for amount in [0, 1, 128, 10_240, 0x00ff_ffff] {
            let code = PixelCode::light(VIP, Some(amount));
            assert_eq!(code.0, 0x1b00_0000 | amount);
            assert_eq!(code.light_amount(VIP), Some(amount));
            assert!(!code.is_blank(VIP));
        }
        let blank = PixelCode::light(VIP, None);
        assert_eq!(blank.0, 0x9b00_0000);
        assert!(blank.is_blank(VIP));
        assert_eq!(blank.light_amount(VIP), Some(0));
        assert_ne!(blank, PixelCode::light(VIP, Some(0)));
        // A blank word with light in it, another source's tag, other layouts.
        assert_eq!(PixelCode(0x9b00_0001).light_amount(VIP), None);
        assert_eq!(PixelCode(0x0e00_0001).light_amount(VIP), None);
        assert_eq!(PixelCode(0x0e00_0001).light_amount(SourceId::TdoClio), None);
        assert_eq!(blank.rgb_components(VIP), None);
    }

    #[test]
    #[should_panic(expected = "expected a light source")]
    fn light_needs_a_light_source() {
        let _ = PixelCode::light(SourceId::TdoClio, Some(1));
    }

    #[test]
    fn a_resumed_field_keeps_its_completeness() {
        let mut lines = [SourceLine::default(); 1];
        let mut spans = [SourceSpan::default(); 1];
        let mut codes = [PixelCode(0); 2];
        let span = |start| Span {
            raster: 0,
            start,
            period: 1,
        };
        let ends = |p: FieldPrefix| {
            let last = (p.last_line_spans, p.last_span_count);
            (p.lines, p.spans, p.codes, last, p.complete)
        };
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        writer.span(span(0), &[PixelCode(1)]);
        let whole = writer.prefix();
        assert_eq!(ends(whole), (1, 1, 1, (1, 1), true));
        // Two more codes do not fit. The prefix keeps the loss.
        writer.span(span(1), &[PixelCode(2); 2]);
        let cut = writer.prefix();
        assert_eq!(ends(cut), (1, 1, 1, (1, 1), false));
        // Going back to before the overflow forgets it.
        writer.resume(whole);
        assert_eq!(ends(writer.prefix()), ends(whole));
        // Resuming at the cut restores it, and what follows is not appended.
        writer.resume(cut);
        writer.span(span(1), &[PixelCode(3)]);
        assert_eq!(ends(writer.prefix()), ends(cut));
        // A prefix the arenas cannot hold is incomplete too.
        writer.resume(FieldPrefix { codes: 3, ..whole });
        assert!(!writer.prefix().complete);

        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        writer.resume(cut);
        let field = writer.finish(INFO);
        assert!(!field.info.complete);
        assert_eq!(field.codes, &[PixelCode(1)]);
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        writer.resume(whole);
        assert!(writer.finish(INFO).info.complete);
    }

    #[test]
    fn zeebo_and_ngage_keep_distinct_pixel_layouts() {
        let display = SourceId::ZeeboDisplay;
        let lcd = SourceId::NgageLcd;
        assert_eq!(display.layout(), PixelLayout::Rgb888);
        assert_eq!(lcd.layout(), PixelLayout::Native);
        let sample = PixelCode::rgb888(display, Some([0x12, 0x34, 0x56]));
        assert_eq!(sample.0, 0x1f12_3456);
        assert_eq!(sample.rgb_components(lcd), None);
        assert_eq!(PixelCode::rgb888(display, None).0, 0x9f00_0000);
        assert!(!PixelCode(lcd.pixel_tag() | 0x0fff).is_blank(lcd));
        assert!(PixelCode(lcd.pixel_tag() | PixelCode::SOURCE_BLANK).is_blank(lcd));
    }

    #[test]
    fn native_video_source_ids_are_stable_in_recordings() {
        const SOURCES: [SourceId; 43] = [
            SourceId::MegaDrive,
            SourceId::MasterSystem,
            SourceId::GameGear,
            SourceId::MarsVdp,
            SourceId::DiscreteTiVdp,
            SourceId::ScIoBus,
            SourceId::Tia,
            SourceId::GbPpu,
            SourceId::GbApu,
            SourceId::LynxLcd,
            SourceId::SnesPpu,
            SourceId::SnesApu,
            SourceId::NesPpu,
            SourceId::NesApu,
            SourceId::TdoClio,
            SourceId::PceVce,
            SourceId::JagTom,
            SourceId::JagTomNative,
            SourceId::GbaLcd,
            SourceId::GbaSound,
            SourceId::A5200Gtia,
            SourceId::PcfxMixer,
            SourceId::Maria,
            SourceId::A8Gtia,
            SourceId::GamecomLcd,
            SourceId::PsxGpu,
            SourceId::I8244,
            SourceId::VbVip,
            SourceId::Stic,
            SourceId::OdysseySummer,
            SourceId::CdiMcd212,
            SourceId::ZeeboDisplay,
            SourceId::N64Vi,
            SourceId::ChannelfCells,
            SourceId::PippinVideo,
            SourceId::DcHolly,
            SourceId::MartyVideo,
            SourceId::AgaLisa,
            SourceId::WswanLcd,
            SourceId::SaturnVdp2,
            SourceId::Mc6847,
            SourceId::Spg290,
            SourceId::NgageLcd,
        ];
        const {
            let mut i = 0;
            while i < SOURCES.len() {
                assert!(SOURCES[i].pixel_tag() <= 0x7f00_0000);
                i += 1;
            }
        }
        assert_eq!(
            SOURCES.map(|source| source as u8),
            [
                0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
                23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42
            ]
        );
    }

    /// The encodings and `VID2` bytes of the sources that predate the
    /// Jaguar tags, of the `PlayStation`, of the CD-i, of the Nintendo 64, of the
    /// Pippin, of the Dreamcast, of the Marty and of the Saturn (ADR-0005 §6).
    #[test]
    fn existing_source_encodings_hash_unchanged() {
        let cases = [
            (SourceId::MegaDrive, 0x0004_0eee_u32),
            (SourceId::MasterSystem, 0x0100_003f),
            (SourceId::GameGear, 0x0204_0000),
            (SourceId::MarsVdp, 0x0318_7fff),
            (SourceId::DiscreteTiVdp, 0x0420_000f),
            (SourceId::ScIoBus, 0x0500_0000),
            (SourceId::Tia, 0x0600_00fe),
            (SourceId::GbPpu, 0x0704_0003),
            (SourceId::GbApu, 0x0800_0000),
            (SourceId::LynxLcd, 0x0900_0fff),
            (SourceId::SnesPpu, 0x0a00_7fff),
            (SourceId::SnesApu, 0x0b00_0000),
            (SourceId::NesPpu, 0x0c08_003f),
            (SourceId::NesApu, 0x0d00_0000),
            (SourceId::TdoClio, 0x0e04_5678),
            (SourceId::TdoClio, 0x8e00_0000),
            (SourceId::PsxGpu, 0x1912_3456),
            (SourceId::PsxGpu, 0x9900_0000),
            (SourceId::CdiMcd212, 0x1e12_3456),
            (SourceId::CdiMcd212, 0x9e00_0000),
            (SourceId::ZeeboDisplay, 0x1f12_3456),
            (SourceId::ZeeboDisplay, 0x9f00_0000),
            (SourceId::N64Vi, 0x2012_3456),
            (SourceId::N64Vi, 0xa000_0000),
            (SourceId::ChannelfCells, 0x2100_0007),
            (SourceId::ChannelfCells, 0x2104_0000),
            (SourceId::PippinVideo, 0x2212_3456),
            (SourceId::PippinVideo, 0xa200_0000),
            (SourceId::DcHolly, 0x2312_3456),
            (SourceId::DcHolly, 0xa300_0000),
            (SourceId::MartyVideo, 0x2412_3456),
            (SourceId::MartyVideo, 0xa400_0000),
            (SourceId::AgaLisa, 0x2512_3456),
            (SourceId::AgaLisa, 0xa500_0000),
            (SourceId::WswanLcd, 0x2600_0fff),
            (SourceId::SaturnVdp2, 0x2712_3456),
            (SourceId::SaturnVdp2, 0xa700_0000),
            (SourceId::Mc6847, 0x2800_0001),
            (SourceId::Mc6847, 0x2804_0000),
            (SourceId::Spg290, 0x2912_3456),
            (SourceId::Spg290, 0xa900_0000),
            (SourceId::NgageLcd, 0x2a00_0fff),
            (SourceId::NgageLcd, 0x2a04_0000),
        ];
        for (source, word) in cases {
            let [tag, ..] = word.to_be_bytes();
            assert_eq!(source.pixel_tag(), u32::from(tag & 0x7f) << 24);
            let field = Field {
                info: INFO,
                source,
                lines: &[SourceLine {
                    raster: 2,
                    origin: 0,
                    first_span: 0,
                    span_count: 1,
                }],
                spans: &[SourceSpan {
                    start: 8,
                    period: 4,
                    count: 1,
                    first: 0,
                }],
                codes: &[PixelCode(word)],
                select: &[],
            };
            let mut expected = Xxh64::new(0);
            expected.put(b"VID2");
            expected.put(&[0, 1, 0, 0, 0, 1, source as u8, 0, 2, 0, 0, 0, 1]);
            expected.put(&[0, 0, 0, 8, 0, 0, 0, 4, 0, 0, 0, 1]);
            expected.put(&word.to_be_bytes());
            expected.put(&[0; 4]);
            assert_eq!(field.digest(), Some(expected.finish()));
        }
    }

    #[test]
    fn mid_span_resume_restores_merged_counts_and_line_span_count() {
        let mut lines = [SourceLine::default(); 2];
        let mut spans = [SourceSpan::default(); 4];
        let mut codes = [PixelCode(0); 8];
        let mut ref_lines = [SourceLine::default(); 2];
        let mut ref_spans = [SourceSpan::default(); 4];
        let mut ref_codes = [PixelCode(0); 8];

        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        writer.span(
            Span {
                raster: 0,
                start: 100,
                period: 12,
            },
            &[PixelCode(1), PixelCode(2)],
        );
        let prefix = writer.prefix();
        // Append contiguous pixels that merge into span 0, then a second span on the same line.
        writer.span(
            Span {
                raster: 0,
                start: 124,
                period: 12,
            },
            &[PixelCode(3), PixelCode(4)],
        );
        writer.span(
            Span {
                raster: 0,
                start: 200,
                period: 12,
            },
            &[PixelCode(5)],
        );
        // Rewind back to prefix and replay the exact remaining suffix.
        writer.resume(prefix);
        writer.span(
            Span {
                raster: 0,
                start: 124,
                period: 12,
            },
            &[PixelCode(3), PixelCode(4)],
        );
        writer.span(
            Span {
                raster: 0,
                start: 200,
                period: 12,
            },
            &[PixelCode(5)],
        );
        let resumed = writer.finish_source(INFO, SourceId::LynxLcd, 100);

        let mut reference = FieldWriter::new(&mut ref_lines, &mut ref_spans, &mut ref_codes);
        reference.span(
            Span {
                raster: 0,
                start: 100,
                period: 12,
            },
            &[PixelCode(1), PixelCode(2), PixelCode(3), PixelCode(4)],
        );
        reference.span(
            Span {
                raster: 0,
                start: 200,
                period: 12,
            },
            &[PixelCode(5)],
        );
        let straight = reference.finish_source(INFO, SourceId::LynxLcd, 100);

        assert_eq!(resumed.lines, straight.lines);
        assert_eq!(resumed.spans, straight.spans);
        assert_eq!(resumed.codes, straight.codes);
        assert_eq!(resumed.digest(), straight.digest());
        assert!(resumed.digest().is_some());
    }
}
