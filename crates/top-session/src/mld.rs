// SPDX-License-Identifier: MPL-2.0
//! Mega LD canonical output. Only complete PAC passes have MLD1 evidence.
use top_core::{LdVideo, MdCd, av::Field};
use top_state::{Pod, Put, Xxh64};

pub const VIDEO_TAG: [u8; 4] = *b"MLD1";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Evidence {
    pub mld1: Option<u64>,
    pub aud1: Option<u64>,
}

impl Evidence {
    #[must_use]
    pub const fn complete(self) -> bool {
        self.mld1.is_some() && self.aud1.is_some()
    }
}

pub(crate) mod project;
mod session;
use alloc::{boxed::Box, sync::Arc};
pub use project::{
    COMPOSITOR_REVISION, Completion, DecodeStats, Decoder, Fault, Pass, Projection, Request, Worker,
};
pub(crate) use project::{Settings, aspect};
pub use session::{
    Checkpoint, CheckpointMismatch, ClaimError, MldSession, MldSlot, ReplayError, ReplayIdentity,
};
pub use top_core::{LdRegion, PictureKey};

impl crate::NativeSession<MdCd> {
    #[must_use]
    pub fn mld_evidence(&self) -> Option<Evidence> {
        self.staging.ld.as_ref()?.evidence
    }

    /// Install synchronous presentation through a host worker. Without a
    /// worker the host can take the packet for asynchronous presentation.
    /// # Errors
    /// Refuses an ordinary CD board.
    pub fn set_mld_worker(&mut self, worker: Box<dyn Worker>) -> Result<(), top_core::CdLoadError> {
        let ld = self
            .staging
            .ld
            .as_mut()
            .ok_or(top_core::CdLoadError::InvalidProfile)?;
        ld.begin(true);
        ld.worker = Some(worker);
        Ok(())
    }

    /// An asynchronous host must accept the completion before the next
    /// `run_frame`, which clears the selected pass.
    pub fn take_mld_request(&mut self) -> Option<Request> {
        self.staging.ld.as_mut()?.packet.take()
    }

    /// Returns false for a completion from a superseded pass or branch.
    pub fn accept_mld(&mut self, completion: Completion) -> bool {
        self.staging
            .ld
            .as_mut()
            .is_some_and(|ld| ld.accept(completion))
    }

    #[must_use]
    pub fn mld_result(&self) -> Option<Result<&Projection, &Fault>> {
        Some(self.staging.ld.as_ref()?.result.as_ref()?.as_ref())
    }
}

#[derive(Default)]
pub(crate) struct Output {
    pub evidence: Option<Evidence>,
    generation: u64,
    next: u64,
    selected: Option<(Pass, Arc<()>)>,
    packet: Option<Request>,
    result: Option<Result<Projection, Fault>>,
    worker: Option<Box<dyn Worker>>,
    defer: bool,
}

impl Output {
    pub fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.begin(false);
    }
    pub fn begin(&mut self, speculative: bool) {
        if !speculative {
            self.evidence = None;
        }
        self.selected = None;
        self.packet = None;
        self.result = None;
    }
    pub fn finish(
        &mut self,
        field: &Field<'_>,
        video: Option<LdVideo<'_>>,
        aud1: Option<u64>,
        ctl: top_host_api::RunControl,
        settings: Settings,
    ) {
        let mld1 = video.and_then(|tracks| digest(field, tracks));
        if ctl.phase != top_host_api::ExecutionPhase::Speculative {
            self.evidence = (mld1.is_some() || aud1.is_some()).then_some(Evidence { mld1, aud1 });
        }
        if let Some(video) = video.filter(|_| ctl.video && mld1.is_some()) {
            let pass = self.pass(field.info.end);
            self.select(Request::seal(pass, field, video, settings), !self.defer);
        }
    }

    fn pass(&mut self, cut: u64) -> Pass {
        self.next = self.next.wrapping_add(1);
        Pass {
            generation: self.generation,
            cut,
            id: self.next,
        }
    }

    fn select(&mut self, req: Request, immediate: bool) {
        self.packet = None;
        self.selected = Some((req.pass(), Arc::clone(&req.binding)));
        if let Some(worker) = self.worker.as_mut().filter(|_| immediate) {
            let fault = req.failed();
            let done = worker.present(req);
            if !self.accept(done) {
                self.accept(fault);
            }
        } else {
            self.packet = Some(req);
        }
    }

    fn publish(&mut self, mut req: Request) {
        req.retag(self.pass(req.pass().cut));
        self.select(req, true);
    }

    fn accept(&mut self, done: Completion) -> bool {
        if !self.selected.as_ref().is_some_and(|(pass, binding)| {
            *pass == done.pass && Arc::ptr_eq(binding, &done.binding)
        }) {
            return false;
        }
        self.selected = None;
        self.result = Some(done.result);
        true
    }
    pub fn frame(&self) -> Option<top_host_api::FrameRef<'_>> {
        Some(self.result.as_ref()?.as_ref().ok()?.frame())
    }
}

fn digest(field: &Field<'_>, video: LdVideo<'_>) -> Option<u64> {
    if field.lines.len() != video.lines.len() || field.codes.len() != video.backdrop.len() {
        return None;
    }
    let mut h = Xxh64::new(0);
    h.put(&VIDEO_TAG);
    field.write_vid2(&mut h)?;
    for (line, ld) in field.lines.iter().zip(video.lines) {
        if ld.raster != line.raster {
            return None;
        }
        let spans = field.spans.get(
            line.first_span as usize..line.first_span.checked_add(line.span_count)? as usize,
        )?;
        for span in spans {
            let first = span.first as usize;
            h.put(video.backdrop.get(first..first + usize::from(span.count))?);
        }
        let runs = video.runs.get(ld.runs.clone())?;
        let last = spans.last()?;
        let extent = last
            .start
            .checked_add(last.period.checked_mul(u64::from(last.count))?)?;
        let mut end = 0;
        for run in runs {
            if run.start != end || run.len == 0 {
                return None;
            }
            end = end.checked_add(run.len)?;
        }
        if u64::from(end) != extent.min(field.info.end.checked_sub(line.origin)?) {
            return None;
        }
        u32::try_from(runs.len()).ok()?.put(&mut h);
        for run in runs {
            run.start.put(&mut h);
            run.len.put(&mut h);
            let m = run.mix;
            m.picture.is_some().put(&mut h);
            if let Some(key) = m.picture {
                h.put(&key.side);
                (key.region as u8).put(&mut h);
                key.index.put(&mut h);
            }
            h.put(&[
                u8::from(m.second),
                m.mode,
                m.graphics,
                m.backdrop,
                u8::from(m.blank),
                u8::from(m.hold),
            ]);
        }
    }
    Some(h.finish())
}

#[cfg(test)]
mod tests;
