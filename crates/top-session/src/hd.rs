// SPDX-License-Identifier: MPL-2.0
//! Session side of the higher-resolution Mega CD graphics operations
//! (ADR-0005 §8.2). `top-enhance` owns the rendering. This module lends it to
//! the run and paints its patches over an enlarged copy of the native surface.
//!
//! All of this is host state. It is never serialized, does not enter a digest
//! and is dropped when the timeline changes, so a loaded state shows native
//! pictures until the game draws the next operation.
use crate::{DacProfile, video::Surface};
use alloc::vec::Vec;
use core::{cell::RefCell, ops::Range};
use top_core::{
    Apply, Event, Flow, Observer, ProbeEvent, Rewind, VdpFifoEvent,
    av::md_layers::{MdLayerEvent, StampJob},
};
use top_enhance::{Compositor, Journal, Scale};
use top_host_api::{FieldInfo, FrameRef};

pub(crate) struct Hd {
    journal: Journal,
    compositor: Compositor,
    word_ram: u32,
    pixels: Vec<u8>,
    size: [usize; 2],
}

/// Records one run. A repeated pass returns to the journal length at its mark.
pub(crate) struct Tap<'a>(RefCell<&'a mut Journal>);

impl Rewind for Tap<'_> {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.0.get_mut().len()
    }
    fn rewind(&mut self, to: &usize) {
        self.0.get_mut().truncate(*to);
    }
}

impl Observer for Tap<'_> {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const VDP_DMA_FIFO: bool = true;
    const VDP_LAYERS: bool = true;
    const MCD_STAMPS: bool = true;

    fn md_vdp_fifo(&self, event: VdpFifoEvent) {
        self.0.borrow_mut().fifo(event);
    }
    fn md_vdp_layer(&self, event: MdLayerEvent<'_>) {
        self.0.borrow_mut().layer(event);
    }
    fn mcd_stamp(&mut self, job: StampJob<'_>) {
        self.0.get_mut().stamp(&job);
    }
    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Hd {
    pub(crate) fn new(scale: Scale, word_ram: u32) -> Self {
        Self {
            journal: Journal::new(scale),
            compositor: Compositor::new(scale, word_ram),
            word_ram,
            pixels: Vec::new(),
            size: [0; 2],
        }
    }

    pub(crate) const fn scale(&self) -> Scale {
        self.compositor.scale()
    }

    /// Forget every origin after a change of timeline.
    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.scale(), self.word_ram);
    }

    pub(crate) fn tap(&mut self) -> Tap<'_> {
        Tap(RefCell::new(&mut self.journal))
    }

    /// Fold the journal of a finished field.
    pub(crate) fn resolve(&mut self, picture: bool) {
        self.compositor.resolve(&mut self.journal, picture);
    }

    /// Draw the native surface enlarged, with the finer dots over it. `area`
    /// is the horizontal extent of the active picture, `columns` its dots.
    pub(crate) fn paint(
        &mut self,
        surface: &Surface,
        profile: DacProfile,
        area: &Range<u16>,
        columns: u16,
    ) {
        self.size = surface.enlarge(self.scale().factor(), &mut self.pixels);
        surface.patch(
            self.scale().factor(),
            &mut self.pixels,
            profile,
            (area, columns),
            self.compositor.patches(),
        );
    }

    pub(crate) fn frame<'a>(&'a self, surface: &Surface, info: &'a FieldInfo) -> FrameRef<'a> {
        let [width, height] = self.size.map(|v| u32::try_from(v).unwrap_or_default());
        FrameRef {
            pixels: &self.pixels,
            width,
            height,
            pitch: width * 4,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: surface.aspect(),
            field: Some(info),
        }
    }
}

#[cfg(test)]
mod tests {
    mod scaling;

    use crate::{FrameDigests, MCD_RESOLUTION_KEY, SurfaceDigest, cd_rewind::tests::session_with};
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use top_host_api::{
        CoreSession, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, RunControl,
        RunOutcome, VideoOut,
    };

    const FIELDS: usize = 12;

    /// Turns the display on in H40 with both planes, sprites and the window
    /// registers at their defaults, fills the palette, and then writes a
    /// changing pattern through all of video memory for ever.
    fn busy_picture() -> Vec<u8> {
        let mut code: Vec<u16> = Vec::new();
        for [high, low] in [
            [0x8004, 0x8144], // Mode 5, display on.
            [0x8230, 0x8407], // Plane A at $C000, plane B at $E000.
            [0x8578, 0x8700], // Sprites at $F000, backdrop colour 0.
            [0x8c81, 0x8d3c], // H40, horizontal scroll at $F000.
            [0x8f02, 0x9001], // Step 2, planes of 64 by 32 cells.
            [0xc000, 0x0000], // Write the palette from entry 0.
        ] {
            code.extend([0x23fc, high, low, 0x00c0, 0x0004]); // MOVE.L #command,VDP.
        }
        code.extend([0x7200, 0x743f]); // MOVEQ #0,D1; MOVEQ #63,D2.
        code.extend([0x33c1, 0x00c0, 0x0000, 0x0641, 0x0123]); // MOVE.W D1,data; ADDI.W.
        code.extend([0x51ca, 0xfff4]); // DBRA D2, back to the MOVE.
        code.extend([0x23fc, 0x4000, 0x0000, 0x00c0, 0x0004]); // Write VRAM from 0.
        code.extend([0x33c1, 0x00c0, 0x0000, 0x0641, 0x0123]);
        code.push(0x60f4); // BRA.S, back to the MOVE.
        code.into_iter().flat_map(u16::to_be_bytes).collect()
    }

    struct Sink;
    impl top_host_api::AudioSink for Sink {
        fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
    }
    impl top_host_api::EffectSink for Sink {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }

    /// What the machine and its native picture were after one field.
    type Native = (
        top_core::StateHash,
        Option<FrameDigests>,
        Option<SurfaceDigest>,
    );

    /// Run with a detail setting. Returns each field's native evidence and
    /// the width of the picture shown.
    fn run(detail: &str, hooks: Option<crate::profile::Callbacks>) -> Vec<(Native, u32)> {
        let mut session = session_with(&busy_picture());
        session.set_profiling(hooks);
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: MCD_RESOLUTION_KEY.into(),
                    value: detail.into(),
                },
            })
            .unwrap();
        (0..FIELDS)
            .map(|_| {
                let mut output = FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut Sink,
                    effects: &mut Sink,
                };
                let control = RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                };
                assert_eq!(
                    session.run_frame(control, &mut output),
                    RunOutcome::FrameDone
                );
                let VideoOut::Software(frame) = output.video else {
                    panic!("a drawn field");
                };
                let width = frame.width;
                let native = (
                    session.state_hash().unwrap(),
                    session.digests(),
                    session.surface_digest(),
                );
                (native, width)
            })
            .collect()
    }

    /// With the option on, the VDP draws dot by dot rather than in spans. The
    /// machine and its native picture must not show it.
    #[test]
    fn detail_changes_neither_the_machine_nor_the_native_picture() {
        let native = run("native", None);
        assert!(native.iter().all(|((_, digests, _), _)| digests.is_some()));
        let changed = native
            .windows(2)
            .filter(|pair| pair[0].0.1 != pair[1].0.1)
            .count();
        assert!(changed > FIELDS / 2, "the picture must keep changing");
        for (detail, factor) in [("2x", 2), ("4x", 4)] {
            for (field, (expected, shown)) in native.iter().zip(run(detail, None)).enumerate() {
                assert_eq!(expected.0, shown.0, "{detail}, field {field}");
                // The fine grid of a whole raster already holds four or five
                // columns per dot, so only its rows are repeated.
                let factor = if expected.1 > 320 { 1 } else { factor };
                assert_eq!(expected.1 * factor, shown.1, "{detail}, field {field}");
            }
        }
    }

    static VDP: AtomicUsize = AtomicUsize::new(0);

    /// An installed profiler still sees the VDP, and changes nothing.
    #[test]
    fn a_profiler_sees_the_video_device_with_detail_on() {
        let hooks = crate::profile::Callbacks {
            enter: |stage| {
                if stage == crate::profile::Stage::Vdp {
                    VDP.fetch_add(1, Ordering::Relaxed);
                }
            },
            exit: |_| {},
            work: |_, _| {},
            sampling: None,
            inclusive_regions: false,
        };
        let plain = run("2x", None);
        let profiled = run("2x", Some(hooks));
        assert_eq!(plain, profiled);
        assert!(VDP.load(Ordering::Relaxed) > 0);
    }
}
