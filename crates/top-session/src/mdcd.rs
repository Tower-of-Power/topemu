// SPDX-License-Identifier: MPL-2.0
//! `NativeSession<MdCd>`: Mode 1 (cartridge + Mega CD) session.
//!
//! The debugger is in `mdcd/debug.rs`. `probe()` returns `None` in integrity
//! mode and for Mega LD. Rewind is in `cd_rewind.rs`.
//!
//! Run-ahead is explicitly unavailable for `MdCd`: its helper reports
//! unavailability instead of silently no-oping. Memory import is likewise
//! unavailable; named RAM is read-only outside the debugger.
use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};

use top_core::{CdMachine, InputEvent, MdCd, PortId, Slot, System};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, Effect, EffectKind, EventError, Field,
    FrameOutputs, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl,
    MemoryMap, OptionSet, PcmBatch, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome,
    SessionCaps, SourceId, StateContext, StateError, StateSink, StateSource, StateToken, Time,
    VideoOut,
};

use crate::{
    Capture, FrameDigests, MdSettings, NativeSession, SessionSystem, Surface,
    history::History,
    md::{NoMemory, PCM_RATE, RASTER_ROWS, event_error, md_buttons, md_port},
    project,
    settings::{APERTURE_KEY, DAC_PROFILE_KEY},
    system::{X32Search, play_cd, stopped},
};

pub(crate) mod debug;

pub const SUB_68K: top_host_api::SourceId = top_host_api::SourceId(8);
pub const SUB_68K_SPACE: top_host_api::AddressSpace = top_host_api::AddressSpace(5);
pub const WORD_RAM_SPACE: top_host_api::AddressSpace = top_host_api::AddressSpace(6);

pub(crate) const SUB_CPU: top_host_api::DebugCpu = top_host_api::DebugCpu {
    source: SUB_68K,
    name: "Sub 68000",
    space: SUB_68K_SPACE,
    address_digits: 6,
    ram_start: 0,
};

/// Last writers observed during contiguous armed execution. The per-call
/// journal is committed at the returned cut and rewound with provisional runs.
pub(crate) struct WordWriters<T = top_host_api::AppliedWrite> {
    from: Time,
    pcs: [Option<u32>; 3],
    retained: BTreeMap<u32, T>,
    journal: Vec<(u32, T)>,
}

pub(crate) struct WordWriterMark {
    pcs: [Option<u32>; 3],
    len: usize,
}

impl<T> WordWriters<T> {
    pub(crate) fn new(from: Time) -> Self {
        Self {
            from,
            pcs: [None; 3],
            retained: BTreeMap::new(),
            journal: Vec::new(),
        }
    }

    fn cpu(source: top_host_api::SourceId) -> Option<usize> {
        match source {
            crate::debug::M68K => Some(0),
            crate::debug::Z80 => Some(1),
            SUB_68K => Some(2),
            _ => None,
        }
    }

    pub(crate) fn pc(&mut self, source: top_host_api::SourceId, pc: u32) {
        if let Some(cpu) = Self::cpu(source) {
            self.pcs[cpu] = Some(pc);
        }
    }

    pub(crate) fn mark(&self) -> WordWriterMark {
        WordWriterMark {
            pcs: self.pcs,
            len: self.journal.len(),
        }
    }

    pub(crate) fn rewind(&mut self, mark: &WordWriterMark) {
        self.pcs = mark.pcs;
        self.journal.truncate(mark.len);
    }

    pub(crate) fn retain(&mut self) {
        self.retained.extend(self.journal.drain(..));
    }
}

impl WordWriters {
    pub(crate) fn apply(&mut self, effect: &top_core::Apply) {
        use top_host_api::{AppliedWrite, SourceId, WriterOrigin};
        if effect.class != top_core::ApplyClass::Change
            || effect.status != top_core::CycleStatus::Ok
        {
            return;
        }
        let top_core::SourceId::Master(master) = effect.source else {
            return;
        };
        let Some(source) = top_core::S32xCd::debugger_source(master) else {
            return;
        };
        let source = SourceId(u32::from(source));
        let origin = if let Some(cpu) = Self::cpu(source) {
            self.pcs[cpu].map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction { pc })
        } else {
            // Each CD engine applies at most one beat on its own edge.
            WriterOrigin::Dma {
                beat: effect.at.edge,
            }
        };
        self.journal.push((
            effect.addr,
            AppliedWrite {
                origin,
                source,
                lanes: 1,
                value: u64::from(effect.written),
                at: effect.at,
            },
        ));
    }

    pub(crate) fn last_writer(&self, offset: u32, through: Time) -> top_host_api::LastWriter {
        use top_host_api::LastWriter;
        self.retained.get(&offset).map_or(
            LastWriter::UnknownBeforeCoverage {
                from: self.from,
                through,
            },
            |&write| LastWriter::Covered {
                from: self.from,
                through,
                write,
            },
        )
    }
}

pub(crate) const fn cd_ticks_per_second(pal: bool) -> NonZeroU64 {
    let md_hz = if pal { 53_203_424 } else { 53_693_175 };
    NonZeroU64::new(md_hz * 3).unwrap()
}

impl NativeSession<MdCd> {
    /// The program and ordered discs of this assembly, independent of tray state.
    #[must_use]
    pub fn cd_mounts(&self) -> top_core::CdMounts<'_> {
        self.system.cd_mounts()
    }

    #[must_use]
    pub fn is_cd_boot(&self) -> bool {
        self.system.cd_expansion_base() == 0
    }

    pub(crate) fn apply_media_event(&mut self, swap: crate::CdSwap) -> Result<(), EventError> {
        let at = self.system.cut();
        match swap {
            crate::CdSwap::Port { port, device } => {
                return crate::settings::apply_port_option(self, Some((port, device)));
            }
            crate::CdSwap::Tray(open) => self.system.set_cd_tray(at, open),
            crate::CdSwap::Disc(index) => {
                let selected = if index == self.system.cd_disc_count() {
                    None
                } else {
                    Some(index)
                };
                self.system.select_cd_disc(at, selected)
            }
        }
        .map_err(event_error)?;
        if let Some(movie) = &mut self.staging.swap_movie {
            movie.events.push(crate::CdSwapEvent { at, swap });
        }
        Ok(())
    }

    pub fn set_profiling(&mut self, hooks: Option<crate::profile::Callbacks>) {
        self.staging.profiling = hooks;
    }

    /// The surface policy is independent of machine execution and digests.
    pub fn set_dac_profile(&mut self, profile: crate::DacProfile) {
        self.profile = profile;
        self.surface.clear();
        self.field_info = None;
    }

    /// Build a session bound to the imported disc. Power-on reset requires a new
    /// session. Only soft reset is supported in place.
    ///
    /// # Errors
    /// Rejects a timeline without a canonical fingerprint.
    pub fn new_cd(system: System<MdCd>) -> Result<Self, top_core::CdLoadError> {
        let settings = MdSettings::new(system.md_board(), system.md_options());
        Self::configured_cd(system, settings)
    }

    /// Build a Mode 2 session with explicit closed-tray `NoDisc` media.
    /// # Errors
    /// Rejects cartridge boot or a mounted disc.
    pub fn new_no_disc(system: System<MdCd>) -> Result<Self, top_core::CdLoadError> {
        if system.cd_expansion_base() != 0 || system.cd_disc_count() != 0 {
            return Err(top_core::CdLoadError::InvalidProfile);
        }
        let settings = MdSettings::new(system.md_board(), system.md_options());
        Self::configured_no_disc(system, settings)
    }

    pub(crate) fn configured_no_disc(
        system: System<MdCd>,
        settings: MdSettings,
    ) -> Result<Self, top_core::CdLoadError> {
        if system.cd_expansion_base() != 0 || system.cd_disc_count() != 0 {
            return Err(top_core::CdLoadError::InvalidProfile);
        }
        Ok(Self::configured_media(
            system,
            settings,
            *b"top-mega-cd-no-disc-media-v1____",
        ))
    }

    pub(crate) fn configured_cd(
        system: System<MdCd>,
        settings: MdSettings,
    ) -> Result<Self, top_core::CdLoadError> {
        if !system.cd_disc_set_verified() || system.cd_disc_count() == 0 {
            return Err(top_core::CdLoadError::MissingDiscFingerprint);
        }
        let fingerprint = system.cd_media_digest();
        Ok(Self::configured_media(system, settings, fingerprint))
    }

    pub(crate) fn configured_media(
        mut system: System<MdCd>,
        mut settings: MdSettings,
        fingerprint: [u8; 32],
    ) -> Self {
        settings.remove_m68k_clock();
        settings.scope_svp(system.cartridge_board().mapper == top_core::cartridge::Mapper::Svp);
        system.set_audio_mix(settings.audio_mix());
        system.set_board_filter(settings.board_filter());
        let mut surface = Surface::md();
        let (last, first) = system.video_field_rows(top_host_api::Parity::Progressive);
        surface.set_md_raster_order(last, first);
        let crop_active = settings.value(APERTURE_KEY) == Some("active");
        surface.show_area(system.video_active_area(), crop_active);
        let ld = system.cd_board() == top_core::CdBoard::SegaPac;
        Self {
            staging: Box::new(system.staging(fingerprint)),
            system,
            capture: Capture::new(),
            surface,
            palette: None,
            profile: settings.dac_profile(),
            crop_active,
            settings,
            info: CoreInfo {
                name: "TopEmu".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec![if ld { "mld" } else { "mcd" }.into()],
                content_types: if ld {
                    vec!["mmi".into()]
                } else {
                    vec![
                        "bin".into(),
                        "md".into(),
                        "gen".into(),
                        "smd".into(),
                        "cue".into(),
                        "iso".into(),
                        "chd".into(),
                        "m3u".into(),
                    ]
                },
            },
            caps: SessionCaps {
                probe: !ld,
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            integrity_gate: crate::IntegrityGate::default(),
            next_index: 0,
            field_info: None,
            digests: None,
            cheats: top_cheats::Patches::new(),
            port_movie: None,
        }
    }

    /// Scale of the graphics-operation enhancement, or `None` while the
    /// native picture is shown. Integrity mode always shows it.
    fn internal_resolution(&self) -> Option<top_enhance::Scale> {
        self.settings
            .internal_resolution()
            .filter(|_| !self.integrity_gate.forced && self.staging.ld.is_none())
    }

    /// Fixed mounted-media descriptor bound at construction.
    #[must_use]
    pub const fn mounted_media(&self) -> crate::MountedMedia {
        self.staging.media
    }

    #[must_use]
    pub fn video_columns(&self) -> u8 {
        self.system.video_columns()
    }

    #[must_use]
    pub fn ticks_per_second(&self) -> NonZeroU64 {
        cd_ticks_per_second(self.system.md_board().pal)
    }

    #[must_use]
    pub fn pad_buttons(&self, port: PortId) -> Option<u16> {
        self.system.pad_buttons(port)
    }

    /// # Errors
    /// Returns the port or queue refusal for this sample.
    pub fn sample_pad(&mut self, port: u32, buttons_mask: u16) -> Result<(), EventError> {
        let port = md_port(port)?;
        let buttons = md_buttons(buttons_mask);
        if self.pad_buttons(port).is_none_or(|held| held == buttons) {
            return Ok(());
        }
        self.system
            .submit_input(self.system.next_md_tick(), port, InputEvent::Pad(buttons))
            .map_err(event_error)
    }

    #[must_use]
    pub fn active_video_lines(&self) -> u16 {
        self.system.video_active_area().1
    }

    #[must_use]
    pub const fn fired_video_hacks(&self) -> u16 {
        self.staging.fired_video_hacks
    }

    #[must_use]
    pub fn settings(&self) -> &MdSettings {
        &self.settings
    }

    /// Read-only named RAM at the current cut. Import is unavailable for
    /// `MdCd` (see module docs); there is deliberately no import method.
    #[must_use]
    pub fn memory_region(&self, region: top_core::MdMemoryRegion) -> Option<&[u8]> {
        match region {
            top_core::MdMemoryRegion::WorkRam => Some(self.system.work_ram()),
            top_core::MdMemoryRegion::SoundRam => Some(self.system.sound_ram()),
            top_core::MdMemoryRegion::SaveRam => {
                let bytes = self.system.export_save();
                (!bytes.is_empty()).then_some(bytes)
            }
        }
    }

    /// Run-ahead is not ported to `MdCd`; always `None`.
    #[must_use]
    pub const fn run_ahead_depth(&self) -> Option<NonZeroU8> {
        None
    }
}

impl MediaControl for NativeSession<MdCd> {
    fn ejected(&self) -> bool {
        self.system.cd_tray_open()
    }
    fn image_count(&self) -> u32 {
        self.system.cd_disc_count()
    }
    // libretro uses image_count as the no-disc sentinel.
    fn image_index(&self) -> u32 {
        self.system.cd_disc_index().unwrap_or(self.image_count())
    }
    fn set_ejected(&mut self, open: bool) -> Result<(), ControlError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::DiscEjected(open),
        })
        .map_err(|_| ControlError::Refused)
    }
    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        if index > self.image_count() {
            return Err(ControlError::Invalid);
        }
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::DiscIndex(index),
        })
        .map_err(|_| ControlError::Refused)
    }
}

impl NativeSession<MdCd> {
    /// Run one field. `mirror` belongs to the history of a session around this
    /// one. A confirmed run without it uses this session's own history.
    #[allow(clippy::too_many_lines)] // One field transaction through capture, evidence and delivery.
    pub(crate) fn run_field<'frame>(
        &'frame mut self,
        ctl: RunControl,
        mirror: Option<&mut Slot<CdMachine>>,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.apply_cheats_at_cut();
        out.video = VideoOut::None;
        self.capture.view = None;
        self.digests = None;
        self.field_info = None;
        self.staging.rewound = None;
        let cut = self.cut();
        let partial = self.staging.partial.take();
        if let Some(ld) = &mut self.staging.ld {
            ld.begin(ctl.phase == top_host_api::ExecutionPhase::Speculative);
            if partial.is_none() {
                self.staging.output.start_ld_field();
            }
        }
        let Some(interval) = partial
            .map(|(interval, _)| interval)
            .or_else(|| self.system.predict_field())
        else {
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        let target = Time::md(interval.end);
        // The debugger's run feeds no enhancement, so it shows the native picture.
        let resolution = self.internal_resolution().filter(|_| {
            !self
                .staging
                .debug
                .as_ref()
                .is_some_and(|debug| debug.active())
        });
        if self.staging.hd.as_ref().map(|hd| hd.scale()) != resolution {
            let word_ram = self.system.cd_expansion_base() + 0x20_0000;
            self.staging.hd = resolution.map(|scale| Box::new(crate::hd::Hd::new(scale, word_ram)));
        }
        let (mut video, pcm, projected) = self.capture.start(
            self.system.audio_position(),
            partial.map(|(_, prefix)| prefix),
            None,
        );
        let prior_hacks = self.staging.fired_video_hacks;
        let prior_x32 = self.staging.x32;
        let confirmed = ctl.phase == top_host_api::ExecutionPhase::Retained;
        let mut history = self.staging.states.rewind.take();
        let mirror = mirror.or_else(|| {
            let history = history.as_mut().filter(|_| confirmed);
            history.map(History::recovery)
        });
        let staging = &mut self.staging;
        // A provisional frame cannot publish evidence or consume a retained
        // fetch. Internal stop discovery and replay use the observer mark.
        let saved_cdl = staging
            .debug
            .as_mut()
            .filter(|_| !confirmed)
            .and_then(|d| d.cdl.take());
        let mut stop = play_cd(&mut self.system, target, staging, mirror, &mut video, pcm).err();
        if let Some((debug, log)) = staging.debug.as_mut().zip(saved_cdl) {
            debug.cdl = Some(log);
        }
        self.staging.states.rewind = history;
        if !confirmed {
            self.staging.fired_video_hacks = prior_hacks;
            self.staging.x32 = prior_x32;
        }
        if let Some(reason) = stop.as_mut() {
            reason.field_target = target;
            if reason.cut != target {
                self.staging.partial = Some((interval, video.prefix()));
                let field = video.finish(self.system.field_info(self.next_index, interval));
                let mut info = project(&field, projected);
                info.end = reason.cut;
                info.complete = false;
                self.capture.view = Some((info, field.spans.len(), field.codes.len()));
                return RunOutcome::Stopped(stop.unwrap());
            }
        }
        if let Some(reason) = &mut stop {
            reason.field_finalized = true;
        }
        pcm.complete &= self.system.audio_position() == pcm.first + pcm.frames.len() as u64;
        let mut metadata = self.system.field_info(self.next_index, interval);
        let missing_prefix = core::mem::take(&mut self.staging.missing_prefix);
        metadata.complete &= !missing_prefix;
        let field = video.finish(metadata);
        self.next_index = self.next_index.wrapping_add(1);
        let mut info = project(&field, projected);
        info.complete &= pcm.complete;
        if let Some(ld) = &mut self.staging.ld {
            ld.finish(
                &field,
                self.staging.output.ld_video(&field),
                pcm.digest().filter(|_| !missing_prefix),
                ctl,
                crate::mld::Settings {
                    dac: self.profile,
                    active: self.crop_active,
                    h40: self.system.video_columns() == 40,
                },
            );
        } else {
            self.digests = field
                .digest()
                .zip(pcm.digest())
                .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        }
        if let Some(hd) = &mut self.staging.hd {
            hd.resolve(ctl.video);
        }
        let view = (info, field.spans.len(), field.codes.len());
        if ctl.phase == top_host_api::ExecutionPhase::Retained {
            self.staging.saves.confirm(self.system.export_save());
            self.staging.confirm_cd_bram(&self.system);
            // The field is complete, so nothing takes this back.
            if self.staging.x32 == X32Search::Seen {
                self.staging.x32 = X32Search::Reported;
                out.effects.stage(Effect {
                    time: self.system.cut(),
                    source: SourceId(0),
                    ordinal: 0,
                    kind: EffectKind::X32Sought,
                });
            }
        }
        if let Some(ld) = &self.staging.ld {
            if ctl.video {
                self.field_info = Some(info);
            }
            if let Some(frame) = ld.frame() {
                out.video = VideoOut::Software(frame);
            }
        } else if ctl.video {
            let (last, first) = self.system.video_field_rows(info.parity);
            self.surface.set_md_raster_order(last, first);
            self.surface.resolve(
                &Field {
                    info,
                    lines: projected,
                    spans: field.spans,
                    codes: field.codes,
                    select: &[],
                },
                self.profile,
            );
            self.surface
                .show_area(self.system.video_active_area(), self.crop_active);
            let info = self.field_info.insert(info);
            // Bob and weave expect native rows.
            let hd = self
                .staging
                .hd
                .as_mut()
                .filter(|_| info.parity == top_host_api::Parity::Progressive);
            out.video = VideoOut::Software(if let Some(hd) = hd {
                hd.paint(
                    &self.surface,
                    self.profile,
                    &self.system.video_active_area().0,
                    u16::from(self.system.video_columns()) * 8,
                );
                hd.frame(&self.surface, info)
            } else {
                self.surface.frame(info)
            });
        }
        if ctl.audio && pcm.complete && !pcm.frames.is_empty() {
            out.audio.push(PcmBatch {
                first: pcm.first,
                rate: PCM_RATE,
                frames: &pcm.frames,
            });
        }
        self.capture.view = Some(view);
        stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }
}

impl CoreSession for NativeSession<MdCd> {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &self.caps
    }

    fn av_info(&self) -> AvInfo {
        let lines = if self.system.md_board().pal { 313 } else { 262 };
        AvInfo {
            width: if self.staging.ld.is_some() {
                if self.crop_active { 1280 } else { 1495 }
            } else {
                self.surface.width()
            },
            height: if self.staging.ld.is_some() {
                if self.crop_active { 224 } else { 262 }
            } else {
                self.surface.height()
            },
            max_width: u32::from(crate::system::LINE_TICKS / 6),
            // 313 rows at the largest internal resolution.
            max_height: u32::from(RASTER_ROWS) * 4,
            aspect: if self.staging.ld.is_some() {
                crate::mld::aspect(self.crop_active)
            } else {
                self.surface.aspect()
            },
            fps: Ratio {
                numerator: self.ticks_per_second().get() / 3,
                denominator: NonZeroU64::new(3420 * lines).unwrap(),
            },
            sample_rate: PCM_RATE,
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        &mut self.settings
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        Some(self)
    }
    fn memory(&self) -> &dyn MemoryMap {
        &NoMemory
    }
    fn levels(&self) -> Option<&[Level]> {
        self.system.levels()
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let cut = self.system.next_md_tick();
        let at = ev.at.filter(|at| *at != self.cut()).unwrap_or(cut);
        if at.domain != cut.domain || at.edge == u64::MAX {
            return Err(EventError::Unsupported);
        }
        if at.edge < cut.edge {
            return Err(EventError::Past);
        }
        match ev.kind {
            HostEventKind::DiscEjected(open) if at == cut => {
                self.apply_media_event(crate::CdSwap::Tray(open))
            }
            HostEventKind::DiscIndex(index) if at == cut => {
                self.apply_media_event(crate::CdSwap::Disc(index))
            }

            HostEventKind::Pad { port, buttons } if at == cut => self.sample_pad(port, buttons),
            HostEventKind::Pad { port, buttons } => self
                .system
                .submit_input(at, md_port(port)?, InputEvent::Pad(md_buttons(buttons)))
                .map_err(event_error),
            kind if crate::md::is_port_input(&kind) => {
                let Some((port, event)) = crate::md::peripheral_input(&kind, self)? else {
                    return Ok(());
                };
                self.system
                    .submit_input(at, port, event)
                    .map_err(event_error)
            }
            HostEventKind::Gun {
                port,
                secondary,
                input,
            } => {
                if port != 1
                    || !matches!(
                        self.system.accessory(PortId::Two),
                        top_core::Accessory::Menacer | top_core::Accessory::Justifier
                    )
                {
                    return Ok(());
                }
                self.system
                    .submit_input(
                        at,
                        md_port(port)?,
                        InputEvent::Gun {
                            secondary,
                            input: top_core::GunInput {
                                x: input.x,
                                y: input.y,
                                offscreen: input.offscreen,
                                buttons: input.buttons,
                            },
                        },
                    )
                    .map_err(event_error)
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                self.system.submit_soft_reset(at).map_err(event_error)?;
                self.staging.swap_movie = None;
                if let Some(debug) = &mut self.staging.debug {
                    debug.clear_search();
                    debug.reset_cdl(self.system.cut());
                }
                Ok(())
            }
            HostEventKind::Option { key, value }
                if at == cut && crate::settings::PAD_KEYS.contains(&key.as_str()) =>
            {
                crate::settings::apply_port_option(
                    self,
                    crate::settings::md_port_choice(&key, &value),
                )
            }
            HostEventKind::Option { key, value } if at == cut => {
                if self
                    .settings
                    .definition(&key)
                    .is_some_and(|option| !option.allowed_in_integrity_mode())
                {
                    self.integrity_gate.check()?;
                }
                self.settings.update_live(&key, &value)?;
                if self.settings.is_audio_option(&key) {
                    self.system.set_audio_mix(self.settings.audio_mix());
                    self.system.set_board_filter(self.settings.board_filter());
                }
                if key == APERTURE_KEY {
                    self.crop_active = value == "active";
                }
                if key == DAC_PROFILE_KEY {
                    let profile = self.settings.dac_profile();
                    if self.profile.id != profile.id {
                        self.set_dac_profile(profile);
                    }
                }
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.run_field(ctl, None, out)
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.save_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.load_bytes(ctx, src)
    }
    fn release_state(&mut self, _: StateToken) {}
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = self.settings.integrity(
            self.profile.id,
            self.system.video_hacks(),
            self.using_svp_cartridge_boot(),
            self.integrity_gate.forced,
        );
        if self.outside_writes() != 0 {
            report
                .enhancements
                .push(top_host_api::EnhancementClass::MachineAltering);
        }
        if self.internal_resolution().is_some() {
            let class = top_host_api::EnhancementClass::InformedPresentation;
            if !report.enhancements.contains(&class) {
                report.enhancements.push(class);
            }
        }
        report.options.push((
            "mcd_machine_fingerprint".into(),
            alloc::format!(
                "{:032x}",
                u128::from_be_bytes(self.mounted_media().machine_fingerprint)
            ),
        ));
        report.options.push((
            "mcd_profile".into(),
            self.mounted_media().profile.unwrap_or("strict").into(),
        ));
        if self.staging.ld.is_some() {
            report.options.push(("mld_evidence".into(), "MLD1".into()));
            report.options.push((
                "mld_compositor".into(),
                alloc::format!("{}", crate::mld::COMPOSITOR_REVISION),
            ));
        }
        report
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        if self.debugger_admitted() {
            Some(self)
        } else {
            None
        }
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

#[cfg(test)]
mod no_disc_tests {
    use super::*;
    use alloc::boxed::Box;
    use top_core::{CdBios, CdBiosStatus, CdModel, CdRegion, Mode2Config, WordRamProfile};

    struct Discard;
    impl top_host_api::AudioSink for Discard {
        fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
    }
    impl top_host_api::EffectSink for Discard {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }
    fn bios(byte: u8, status: CdBiosStatus, program: &[u8]) -> CdBios {
        let mut bytes = vec![0; top_core::CD_BIOS_LEN];
        bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        bytes[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
        bytes[0x200..0x200 + program.len()].copy_from_slice(program);
        bytes[0x1000] = byte;
        CdBios::new(
            bytes.into_boxed_slice(),
            CdRegion::Usa,
            CdModel::Model1,
            status,
        )
        .unwrap()
    }

    fn config(bios: CdBios) -> Mode2Config {
        Mode2Config {
            board: top_core::Board::EARLY_NTSC,
            options: top_core::MdOptions::default(),
            bios,
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: WordRamProfile::default(),
        }
    }

    #[test]
    fn l4_no_disc_is_explicit_and_l6_metadata_does_not_change_identity() {
        let config = |byte, status| config(bios(byte, status, &[0x60, 0xfe]));
        let system = System::power_on_mode2(
            config(0, CdBiosStatus::Candidate),
            Box::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        assert!(matches!(
            NativeSession::new_cd(system),
            Err(top_core::CdLoadError::MissingDiscFingerprint)
        ));
        let mut first = NativeSession::new_no_disc(
            System::power_on_mode2(
                config(0, CdBiosStatus::Candidate),
                Box::default(),
                NonZeroU64::MIN,
            )
            .unwrap(),
        )
        .unwrap();
        let media = first.mounted_media();
        assert!(media.no_disc);
        assert_eq!(media.profile, Some(top_core::CD_BOOT_NONSTRICT_PROFILE));
        let mut second = NativeSession::new_no_disc(
            System::power_on_mode2(
                config(0, CdBiosStatus::Verified),
                Box::default(),
                NonZeroU64::MIN,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            media.machine_fingerprint,
            second.mounted_media().machine_fingerprint
        );
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        assert_eq!(
            first.run_frame(
                RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase: top_host_api::ExecutionPhase::Retained
                },
                &mut out
            ),
            RunOutcome::FrameDone
        );
        let hash = first.state_hash().unwrap();
        let state = first.save_slot("no disc").unwrap();
        second.begin_swap_movie();
        second.load_slot(&state).unwrap();
        assert_eq!(second.state_hash().unwrap(), hash);
        assert!(second.finish_swap_movie().is_none());
        second.begin_swap_movie();
        second.undo_load().unwrap();
        assert!(second.finish_swap_movie().is_none());
        let mut other = NativeSession::new_no_disc(
            System::power_on_mode2(
                config(1, CdBiosStatus::Verified),
                Box::default(),
                NonZeroU64::MIN,
            )
            .unwrap(),
        )
        .unwrap();
        assert!(other.load_slot(&state).is_err());
    }
    #[derive(Default)]
    struct Sent(Vec<top_host_api::Effect>);
    impl top_host_api::EffectSink for Sent {
        fn stage(&mut self, effect: top_host_api::Effect) {
            self.0.push(effect);
        }
    }

    /// A session whose firmware double runs `program`, then loops.
    fn running(program: &[u8]) -> NativeSession<MdCd> {
        let mut looped = Vec::with_capacity(program.len() + 2);
        looped.extend_from_slice(program);
        looped.extend_from_slice(&[0x60, 0xfe]);
        let system = System::power_on_mode2(
            config(bios(0, CdBiosStatus::Candidate, &looped)),
            Box::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        NativeSession::new_no_disc(system).unwrap()
    }

    fn sent(
        session: &mut NativeSession<MdCd>,
        phase: top_host_api::ExecutionPhase,
        fields: usize,
    ) -> Vec<top_host_api::Effect> {
        let mut sent = Sent::default();
        for _ in 0..fields {
            let control = RunControl {
                // A slot needs a picture.
                video: true,
                audio: false,
                audio_never_needed: false,
                phase,
            };
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut Discard,
                effects: &mut sent,
            };
            assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
        }
        sent.0
    }

    #[test]
    fn a_program_that_looks_for_a_32x_is_reported_once() {
        use top_host_api::ExecutionPhase::{Retained, Speculative};
        for program in [
            // cmpi.l #'MARS',$a130ec
            &[0x0c, 0xb9, 0x4d, 0x41, 0x52, 0x53, 0, 0xa1, 0x30, 0xec][..],
            // move.w $a130ee,d0
            &[0x30, 0x39, 0, 0xa1, 0x30, 0xee],
            // tst.b $a130ef
            &[0x4a, 0x39, 0, 0xa1, 0x30, 0xef],
            // move.b #1,$a15101 and move.w #1,$a15100, which nothing answers
            &[0x13, 0xfc, 0, 1, 0, 0xa1, 0x51, 0x01],
            &[0x33, 0xfc, 0, 1, 0, 0xa1, 0x51, 0x00],
        ] {
            // move.w #$ffff,d0; dbra d0,*: some five fields before the search,
            // so that a slot can be saved before it.
            let wait = [0x30, 0x3c, 0xff, 0xff, 0x51, 0xc8, 0xff, 0xfe];
            let mut session = running(&[&wait[..], program].concat());
            assert_eq!(sent(&mut session, Retained, 1), []);
            let start = session.save_slot("start").unwrap();
            assert_eq!(sent(&mut session, Speculative, 12), []);
            session.load_slot(&start).unwrap();
            let first = sent(&mut session, Retained, 12);
            assert_eq!(first.len(), 1, "{program:x?}");
            assert_eq!(first[0].kind, EffectKind::X32Sought);
            // Playing the search again is not news.
            session.load_slot(&start).unwrap();
            assert_eq!(sent(&mut session, Retained, 12), []);
        }
    }

    #[test]
    fn other_accesses_are_not_a_search_for_a_32x() {
        let program = [
            // move.l $a130e8,d0 and move.l $a130f0,d0: the neighbours
            &[0x20, 0x39, 0, 0xa1, 0x30, 0xe8][..],
            &[0x20, 0x39, 0, 0xa1, 0x30, 0xf0],
            // move.w d0,$a130ec: the identification is read only
            &[0x33, 0xc0, 0, 0xa1, 0x30, 0xec],
            // move.w $a12000,d0: the gate array
            &[0x30, 0x39, 0, 0xa1, 0x20, 0x00],
            // move.w $a15180,d0: open, but not the adapter control register
            &[0x30, 0x39, 0, 0xa1, 0x51, 0x80],
        ]
        .concat();
        let mut session = running(&program);
        let retained = top_host_api::ExecutionPhase::Retained;
        assert_eq!(sent(&mut session, retained, 4), []);
    }

    #[cfg(feature = "pac-test-fixtures")]
    #[test]
    fn mega_ld_user_slot_restores_state_and_includes_thumbnail() {
        use crate::mld::{Decoder, MldSession, PictureKey};

        struct NoPictures;
        impl Decoder for NoPictures {
            fn picture(&mut self, _: PictureKey) -> Option<&[u8]> {
                None
            }
        }

        // Set CRAM entry 0 (the backdrop) to red, then loop.
        let program = [
            0x23, 0xfc, 0xc0, 0, 0, 0, 0, 0xc0, 0, 4, // MOVE.L #$C0000000,$C00004
            0x33, 0xfc, 0, 0x0e, 0, 0xc0, 0, 0, // MOVE.W #$000E,$C00000
            0x60, 0xfe, // BRA.S *
        ];
        let config = config(bios(0, CdBiosStatus::Candidate, &program));
        let mut session =
            MldSession::from_authored_pac(config, NonZeroU64::MIN, vec![], None, None).unwrap();
        assert!(!session.slot_ready());
        let run = |session: &mut MldSession| {
            assert_eq!(
                session.run_frame(
                    RunControl {
                        video: true,
                        audio: true,
                        audio_never_needed: false,
                        phase: top_host_api::ExecutionPhase::Retained,
                    },
                    &mut FrameOutputs {
                        video: VideoOut::None,
                        audio: &mut Discard,
                        effects: &mut Discard,
                    },
                ),
                RunOutcome::FrameDone,
            );
            let request = session.take_mld_request().unwrap();
            assert!(session.accept_mld(request.project(&mut NoPictures)));
        };
        run(&mut session);
        run(&mut session);
        for depth in [None, Some(NonZeroU8::MIN)] {
            session.set_run_ahead_depth(depth).unwrap();
            run(&mut session);
            assert!(session.slot_ready());
            let hash = session.state_hash().unwrap();
            let displayed = session.picture().unwrap();
            let displayed_index = displayed.field.unwrap().index;
            let thumbnail = crate::state::thumbnail(displayed);
            assert!(thumbnail.iter().any(|&value| value != 0));
            let bytes = session.save_user("Mega LD").unwrap();
            let mut directory = crate::Directory::new(128);
            let slot = crate::state::inspect_slot(&bytes, &mut directory).unwrap();
            assert_eq!(slot.thumbnail_rgb, thumbnail);
            assert_eq!(slot.field, displayed_index - u64::from(depth.is_some()));

            run(&mut session);
            assert_ne!(session.state_hash().unwrap(), hash);
            session.load_user(&bytes).unwrap();
            assert_eq!(session.state_hash().unwrap(), hash);
            assert!(!session.slot_ready());
        }
    }
}
