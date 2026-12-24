// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use top_content::Family;
use top_runtime::{
    Status,
    diagnostics::FieldParts,
    performance::{Hooks, LiveFrame, Measurement, Stage, X32CdGroup, measure},
};
use top_ui::shell::performance::{JagMaster, PanelData, Row};

#[derive(Clone, Copy)]
enum System {
    MegaDrive,
    MegaCd,
    Mars,
    MarsCd,
    Sega8,
    Pbc,
    Ngcd,
    Tdo,
    Mld,
    Atari2600,
    Atari5200,
    ColecoVision,
    Atari8Bit,
    Gamecom,
    Intellivision,
    VirtualBoy,
    PlayStation,
    Channelf,
    N64,
    Pocket,
    NeoGeo,
    GameBoy,
    GameBoyAdvance,
    Atari7800,
    Snes,
    Nes,
    Lynx,
    Pcfx,
    PcEngine,
    Jaguar,
    Odyssey,
    Odyssey2,
}

/// The `system` of a performance recording. Tools read it from saved files.
pub(super) const fn recording_id(family: Family, disc: bool) -> &'static str {
    match (family, disc) {
        (Family::MegaDrive, true) => "mcd",
        (Family::S32x, _) => "32x",
        (Family::MegaDrive, false) => "md",
        (Family::MasterSystem, _) => "sms",
        (Family::GameGear, _) => "gg",
        (Family::Sg1000, _) => "sg1000",
        (Family::Sc3000, _) => "sc3000",
        (Family::Atari2600, _) => "a26",
        (Family::NeoGeoCd, _) => "ngcd",
        (Family::NeoGeoPocket, _) => "ngp",
        (Family::NeoGeoPocketColor, _) => "ngpc",
        (Family::NeoGeo, _) => "neogeo",
        (Family::GameBoy, _) => "gb",
        (Family::GameBoyColor, _) => "gbc",
        (Family::GameBoyAdvance, _) => "gba",
        (Family::Atari7800, _) => "a78",
        (Family::Snes, _) => "snes",
        (Family::Nes, _) => "nes",
        (Family::Fds, _) => "fds",
        (Family::Lynx, _) => "lynx",
        (Family::Odyssey, _) => "odyssey",
        (Family::Odyssey2, _) => "odyssey2",
        (Family::PcEngine, _) => "pce",
        (Family::SuperGrafx, _) => "sgx",
        (Family::Atari5200, _) => "a52",
        (Family::Coleco, _) => "coleco",
        (Family::Atari8Bit, _) => "a8",
        (Family::Gamecom, _) => "gamecom",
        (Family::Intellivision, _) => "intv",
        (Family::VirtualBoy, _) => "vb",
        (Family::Psx, _) => "psx",
        (Family::Channelf, _) => "channelf",
        (Family::N64, _) => "n64",
        (Family::Jaguar, _) => "jag",
    }
}

impl System {
    fn for_game(game: &super::Running, status: &Status) -> Self {
        // The Virtual Boy counts in the time domain of the PC-FX (ADR-0046).
        if game.family == Family::VirtualBoy {
            Self::VirtualBoy
        } else if status.cut.domain == top_host_api::Time::pcfx(0).domain {
            Self::Pcfx
        } else if crate::launch::tdo::game_key(&game.key) {
            Self::Tdo
        } else if game
            .cd
            .as_ref()
            .is_some_and(|cd| cd.reading.kind == top_ui::shell::DiscKind::MegaLd)
        {
            Self::Mld
        } else if game.is_pbc() {
            Self::Pbc
        } else if game.is_x32cd() {
            Self::MarsCd
        } else {
            match game.family {
                Family::MegaDrive if game.cd.is_some() => Self::MegaCd,
                Family::MegaDrive => Self::MegaDrive,
                Family::S32x => Self::Mars,
                Family::Atari2600 => Self::Atari2600,
                Family::Atari5200 => Self::Atari5200,
                Family::Coleco => Self::ColecoVision,
                Family::Atari8Bit => Self::Atari8Bit,
                Family::Gamecom => Self::Gamecom,
                Family::Intellivision => Self::Intellivision,
                Family::VirtualBoy => Self::VirtualBoy,
                Family::Psx => Self::PlayStation,
                Family::Channelf => Self::Channelf,
                Family::N64 => Self::N64,
                Family::Jaguar => Self::Jaguar,
                Family::NeoGeoCd => Self::Ngcd,
                Family::NeoGeo => Self::NeoGeo,
                Family::NeoGeoPocket | Family::NeoGeoPocketColor => Self::Pocket,
                Family::GameBoy | Family::GameBoyColor => Self::GameBoy,
                Family::GameBoyAdvance => Self::GameBoyAdvance,
                Family::Atari7800 => Self::Atari7800,
                Family::Snes => Self::Snes,
                Family::Nes | Family::Fds => Self::Nes,
                Family::Lynx => Self::Lynx,
                Family::Odyssey => Self::Odyssey,
                Family::Odyssey2 => Self::Odyssey2,
                Family::PcEngine | Family::SuperGrafx => Self::PcEngine,
                Family::MasterSystem | Family::GameGear | Family::Sg1000 | Family::Sc3000 => {
                    Self::Sega8
                }
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn includes(self, stage: Stage) -> bool {
        use Stage::{
            BusDecode, CdDrive, CdStamp, Fm, Idle, K2geRender, LspcRender, LspcTiming, M68000,
            MdContext, MdMaterialize, MdTail, Mix, NesVideo, NgcdDma, NgcdMix, NgcdOutput, NgpMcu,
            NgpMix, Panel, PcfxAudio, PcfxCpu, PcfxKing, PcfxVideo, Presentation, Psg, Recovery,
            Scheduler, ShMaster, ShSlave, SnesCpu, SnesDsp, SnesPpu, SnesSmp, Sub68000, Svp, T6w28,
            Tlcs900, Ui, Vdp, Video, XChip, XDevices, XDriver, XPair, XPrefix, XScan, Ym2610, Z80,
        };
        if matches!(self, Self::Pcfx) {
            return top_runtime::performance::PCFX_STAGES.contains(&stage);
        }
        if matches!(self, Self::PcEngine) {
            return matches!(stage, Presentation | Scheduler | Idle | Ui | Panel)
                || top_runtime::performance::PCE_STAGES.contains(&stage);
        }
        if matches!(self, Self::Tdo) {
            return matches!(
                stage,
                Presentation
                    | Scheduler
                    | Idle
                    | Ui
                    | Panel
                    | Video
                    | Stage::TdoArm
                    | Stage::TdoCel
                    | Stage::TdoDspp
            );
        }
        if matches!(
            self,
            Self::GameBoyAdvance
                | Self::Atari5200
                | Self::Gamecom
                | Self::Odyssey
                | Self::Odyssey2
                | Self::ColecoVision
                | Self::Intellivision
                | Self::VirtualBoy
                | Self::PlayStation
                | Self::Channelf
                | Self::N64
        ) {
            return matches!(stage, Presentation | Scheduler | Idle | Ui | Panel);
        }
        if matches!(self, Self::Jaguar) {
            return matches!(
                stage,
                Presentation
                    | Scheduler
                    | Idle
                    | Ui
                    | Panel
                    | M68000
                    | Stage::JagGpu
                    | Stage::JagDsp
                    | Stage::JagBlitter
                    | Stage::JagObjects
            );
        }
        if matches!(self, Self::Atari7800) {
            return matches!(
                stage,
                Presentation
                    | Scheduler
                    | Idle
                    | Ui
                    | Panel
                    | Stage::Sally
                    | Stage::MariaDma
                    | Stage::A7800Raster
                    | Stage::A7800Audio
                    | Stage::A7800Io
            );
        }
        match stage {
            Presentation | Scheduler | Idle => true,
            Z80 => !matches!(
                self,
                Self::Atari2600 | Self::GameBoy | Self::Lynx | Self::Snes | Self::Nes
            ),
            M68000 => matches!(
                self,
                Self::MegaDrive | Self::MegaCd | Self::Mars | Self::Ngcd | Self::NeoGeo
            ),
            Video | Vdp | Psg | Mix => !matches!(
                self,
                Self::Ngcd
                    | Self::NeoGeo
                    | Self::Atari2600
                    | Self::Pocket
                    | Self::GameBoy
                    | Self::Lynx
                    | Self::Snes
                    | Self::Nes
            ),
            Fm | Svp => matches!(self, Self::MegaDrive | Self::MegaCd | Self::Mars),
            MdContext | MdTail | MdMaterialize => {
                matches!(
                    self,
                    Self::MegaDrive | Self::MegaCd | Self::Mars | Self::Pbc
                )
            }
            XPrefix | XScan | XDriver | XPair | XChip | XDevices => matches!(self, Self::Mars),
            CdDrive => matches!(self, Self::MegaCd | Self::Ngcd),
            Sub68000 | CdStamp => matches!(self, Self::MegaCd),
            LspcRender | LspcTiming | Ym2610 | NgcdDma | NgcdMix | Recovery | NgcdOutput
            | BusDecode => {
                matches!(self, Self::Ngcd)
                    || (matches!(self, Self::NeoGeo)
                        && matches!(
                            stage,
                            LspcRender | LspcTiming | Ym2610 | Recovery | NgcdOutput
                        ))
            }
            Tlcs900 | NgpMcu | K2geRender | T6w28 | NgpMix => matches!(self, Self::Pocket),
            SnesCpu | SnesPpu | SnesSmp | SnesDsp => matches!(self, Self::Snes),
            NesVideo => matches!(self, Self::Nes),
            Ui
            | Panel
            | ShMaster
            | ShSlave
            | Stage::PceBoard
            | Stage::PceCpu
            | Stage::PceVideo
            | Stage::PceSound
            | Stage::PceInput
            | Stage::PceExpansion
            | PcfxCpu
            | PcfxVideo
            | PcfxKing
            | PcfxAudio
            | Stage::Sally
            | Stage::MariaDma
            | Stage::A7800Raster
            | Stage::A7800Audio
            | Stage::A7800Io
            | Stage::JagGpu
            | Stage::JagDsp
            | Stage::JagBlitter
            | Stage::JagObjects
            | Stage::TdoArm
            | Stage::TdoCel
            | Stage::TdoDspp => false,
        }
    }

    fn label(self, stage: Stage) -> &'static str {
        match stage {
            Stage::Presentation => "Frame overhead",
            Stage::Scheduler if matches!(self, Self::Ngcd | Self::NeoGeo) => "Scheduler loop",
            Stage::Scheduler if matches!(self, Self::Atari2600) => "Console (6507, TIA, RIOT)",
            Stage::Scheduler if matches!(self, Self::Atari7800) => {
                "Console (board, RIOT, cartridge)"
            }
            Stage::Scheduler if matches!(self, Self::Atari5200) => {
                "Console (6502, ANTIC, GTIA, POKEY)"
            }
            Stage::Scheduler if matches!(self, Self::ColecoVision) => {
                "Console (Z80, TMS9928A, SN76489A)"
            }
            Stage::Scheduler if matches!(self, Self::Pocket) => "Console (scheduler, RTC, flash)",
            Stage::Scheduler if matches!(self, Self::GameBoy) => "Console (SM83, PPU, APU)",
            Stage::Scheduler if matches!(self, Self::Odyssey2) => "Console (8048, 8244 / 8245)",
            Stage::Scheduler if matches!(self, Self::Lynx) => "Console (65SC02, Mikey, Suzy)",
            Stage::Scheduler if matches!(self, Self::GameBoyAdvance) => {
                "Console (ARM7TDMI, PPU, APU)"
            }
            Stage::Scheduler if matches!(self, Self::Snes) => "Coordination (board, DMA, audio)",
            Stage::Scheduler if matches!(self, Self::Nes) => "Console (2A03/2A07, PPU, APU)",
            Stage::Scheduler if matches!(self, Self::Tdo) => "Console (CLIO, scanout, DMA, drive)",
            Stage::Scheduler if matches!(self, Self::Jaguar) => {
                "Console (bus, video timing, Jerry I/O)"
            }
            _ => stage.label(),
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    samples: VecDeque<(Measurement, Duration)>,
    /// The whole account of each sampled field, known one field later.
    accounts: VecDeque<FieldParts>,
    sampled: bool,
    fields: VecDeque<(Option<Duration>, Duration)>,
    paints: VecDeque<Measurement>,
    presentations: VecDeque<top_gfx::PresentTiming>,
    pending_conversion: Duration,
    instructions: Option<u64>,
    mld: VecDeque<top_runtime::performance::MldField>,
}

fn push<T>(queue: &mut VecDeque<T>, value: T, limit: usize) {
    if queue.len() == limit {
        queue.pop_front();
    }
    queue.push_back(value);
}

fn mean_available(values: impl Iterator<Item = Duration>) -> Option<f32> {
    let (sum, count) = values.fold((Duration::ZERO, 0_u16), |(sum, count), value| {
        (sum + value, count + 1)
    });
    (count != 0).then(|| sum.as_secs_f32() * 1000. / f32::from(count))
}

/// Each bus master's share of the last completed field. Empty until a whole
/// field has been counted.
fn jag_bus(load: Option<top_host_api::JagLoadView>) -> Vec<JagMaster> {
    let Some(load) = load else {
        return Vec::new();
    };
    let field = load.end.edge.saturating_sub(load.start.edge).max(1);
    #[allow(clippy::cast_precision_loss)] // A field is far below 2^52 ticks.
    let share = |ticks: u64| ticks as f32 / field as f32;
    [
        ("68000", load.m68k),
        ("GPU", load.gpu),
        ("DSP", load.dsp),
        ("Object Processor", load.object_processor),
        ("Blitter", load.blitter),
    ]
    .into_iter()
    .map(|(name, row)| JagMaster {
        name,
        held: share(row.busy),
        waiting: share(row.wait),
        transfers: row.transfers,
    })
    .collect()
}

fn mean_ms(sum: Duration, n: usize) -> f32 {
    sum.as_secs_f32() * 1000. / f32::from(u16::try_from(n.max(1)).unwrap())
}

impl History {
    pub fn field(&mut self, field: LiveFrame) {
        push(&mut self.fields, (field.interval, field.idle), 60);
        if std::mem::take(&mut self.sampled) {
            if let Some(parts) = field.previous
                && let Some((_, wait)) = self.samples.back_mut()
            {
                // The wait that followed the sampled field, not the one
                // before it, belongs to the same interval.
                *wait = parts.wait;
                push(&mut self.accounts, parts, 8);
            } else {
                // Playback jumped: this sample has no interval of its own.
                self.samples.pop_back();
            }
        }
        if let Some(mld) = field.mld {
            push(&mut self.mld, mld, 60);
        }
        if let Some(sample) = field.stages {
            push(&mut self.samples, (sample, field.idle), 8);
            self.sampled = true;
        } else {
            self.instructions = field.plain_instructions;
        }
    }
    pub fn converted(&mut self, elapsed: Duration) {
        self.pending_conversion += elapsed;
    }
    pub fn presented(&mut self, mut timing: top_gfx::PresentTiming) {
        timing.encode += std::mem::take(&mut self.pending_conversion);
        push(&mut self.presentations, timing, 60);
    }
    pub fn painted(&mut self, paint: Measurement) {
        push(&mut self.paints, paint, 60);
    }

    pub(super) fn view_for_game(&self, game: &super::Running, status: &Status) -> PanelData {
        let mut data = self.view(
            System::for_game(game, status),
            status,
            super::presentation::content_period(status.content_rate),
        );
        if game.family == Family::Jaguar {
            data.jaguar = Some(jag_bus(status.jag_load));
        }
        let (fill, underruns) = game.core.runtime.audio_snapshot();
        data.audio = (fill, status.audio.target, underruns);
        data
    }

    fn mld_rows(&self, status: &Status) -> Option<top_ui::shell::performance::MegaLd> {
        let status = status.mld?;
        let mut compositor: Vec<_> = self.mld.iter().map(|sample| sample.compositor).collect();
        compositor.sort_unstable();
        let p95 = (compositor.len() * 95).div_ceil(100).saturating_sub(1);
        Some(top_ui::shell::performance::MegaLd {
            core_ms: mean_available(self.mld.iter().map(|sample| sample.core)),
            compositor_p95_ms: compositor.get(p95).map(|time| time.as_secs_f32() * 1000.),
            decode_misses: status.decode.misses,
            prefetch_hits: status.decode.prefetch_hits,
        })
    }

    fn component_rows(&self, system: System) -> Vec<Row> {
        let row = |name, stages: &[Stage], work: Option<Stage>| {
            let idle = stages == [Stage::Idle];
            let elapsed = self.samples.iter().map(|(m, wait)| {
                let wall: Duration = stages.iter().map(|stage| m.wall[*stage as usize]).sum();
                if idle { wall + *wait } else { wall }
            });
            Row {
                name,
                ms: mean_ms(elapsed.sum(), self.samples.len()),
                unit: work.map_or("", Stage::unit),
                work: work.map_or(0, |stage| {
                    self.samples
                        .iter()
                        .map(|(m, _)| m.work[stage as usize])
                        .sum::<u64>()
                        / self.samples.len().max(1) as u64
                }),
                idle,
            }
        };
        let mut rows: Vec<_> = if matches!(system, System::MarsCd) {
            X32CdGroup::ALL
                .into_iter()
                .map(|group| row(group.label(), group.stages(), group.work_stage()))
                .chain([row(Stage::Idle.label(), &[Stage::Idle], None)])
                .collect()
        } else {
            Stage::ALL
                .into_iter()
                .filter(|stage| system.includes(*stage))
                .filter(|stage| {
                    !matches!(
                        stage,
                        Stage::XPrefix | Stage::XScan | Stage::MdContext | Stage::Svp
                    ) || self
                        .samples
                        .iter()
                        .any(|(m, _)| m.work[*stage as usize] != 0)
                })
                .map(|stage| row(system.label(stage), &[stage], Some(stage)))
                .collect()
        };
        // What the core thread does outside the machine's field. Together with
        // the stages and the wait, these make up the whole interval.
        if !self.accounts.is_empty() {
            type Part = fn(&FieldParts) -> Duration;
            let parts: [(_, Part); 4] = [
                ("Disc reads", |parts| parts.disc),
                ("Rewind capture", |parts| parts.rewind),
                ("Audio output", |parts| parts.audio),
                ("Other core thread work", |parts| parts.other),
            ];
            rows.extend(parts.map(|(name, part)| Row {
                name,
                ms: mean_ms(self.accounts.iter().map(part).sum(), self.accounts.len()),
                work: 0,
                unit: "",
                idle: false,
            }));
        }
        rows.sort_by(|a, b| a.idle.cmp(&b.idle).then_with(|| b.ms.total_cmp(&a.ms)));
        rows
    }

    fn view(&self, system: System, status: &Status, budget: Duration) -> PanelData {
        let budget = if matches!(system, System::Pcfx) && budget.is_zero() {
            top_runtime::performance::pcfx_field_budget(false)
        } else {
            budget
        };
        let rows = self.component_rows(system);
        let measured_ms = rows.iter().map(|row| row.ms).sum::<f32>();
        PanelData {
            jaguar: None,
            mld: self.mld_rows(status),
            presenter_rows: vec![
                (
                    "Drawable acquire / setup",
                    mean_available(self.presentations.iter().filter_map(|t| t.drawable)),
                ),
                (
                    "Upload / encode",
                    Some(mean_ms(
                        self.presentations.iter().map(|t| t.encode).sum(),
                        self.presentations.len(),
                    )),
                ),
                (
                    "Submit / present (incl. vsync)",
                    Some(mean_ms(
                        self.presentations.iter().map(|t| t.submit).sum(),
                        self.presentations.len(),
                    )),
                ),
                (
                    "UI (overlaps Upload / encode)",
                    Some(mean_ms(
                        self.paints.iter().map(|m| m.wall[Stage::Ui as usize]).sum(),
                        self.paints.len(),
                    )),
                ),
                (
                    "Performance panel",
                    Some(mean_ms(
                        self.paints
                            .iter()
                            .map(|m| m.wall[Stage::Panel as usize])
                            .sum(),
                        self.paints.len(),
                    )),
                ),
            ],
            recording_seconds: None,
            can_record: true,
            rows,
            frame_ms: self
                .fields
                .iter()
                .filter_map(|v| v.0.map(|t| t.as_secs_f32() * 1000.))
                .collect(),
            fields: self.samples.len(),
            budget_ms: budget.as_secs_f32() * 1000.,
            measured_ms,
            speed: status.speed,
            audio: (
                status.audio.fill,
                status.audio.target,
                status.audio.underruns,
            ),
            host_instructions: self.instructions,
        }
    }
}

use super::Desktop;
use std::io;
use top_runtime::{
    Clock, Command,
    performance::recording::{Frame, Recorder, Row as RecordRow},
};

impl<I: top_runtime::input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn performance_panel(
        &self,
        fullscreen: bool,
        status: Option<&top_runtime::Status>,
        record_toggle: std::rc::Rc<std::cell::Cell<bool>>,
    ) -> impl FnMut(&mut top_ui::Ui) + use<I> {
        let hooks = self.presenter.profiling;
        let data = self
            .performance
            .as_ref()
            .filter(|_| !fullscreen)
            .zip(status.zip(self.game.as_ref()))
            .map(|(history, (status, game))| {
                let _scope = hooks.map(|h| h.scope(Stage::Panel));
                let mut data = history.view_for_game(game, status);
                data.recording_seconds = self.recording.as_ref().map(|r| r.elapsed().as_secs_f64());
                data
            });
        move |ui| {
            if let Some(data) = &data {
                let _scope = hooks.map(|h| h.scope(Stage::Panel));
                if data.show(ui) {
                    record_toggle.set(true);
                }
            }
        }
    }

    pub(super) fn measure_paint<T>(&mut self, paint: impl FnOnce(&mut Self) -> T) -> T {
        self.paint_started = self.recording.as_ref().map(|_| Instant::now());
        if self.performance.is_none() {
            return paint(self);
        }
        let (result, sample) = measure(false, Stage::Ui, |hooks| {
            self.presenter.profiling = Some(hooks);
            let result = paint(self);
            self.presenter.profiling = None;
            result
        });
        if let Some(perf) = &mut self.performance {
            perf.painted(sample);
        }
        result
    }

    pub(super) fn pacing_wait(
        &mut self,
        synced: bool,
        max_wait: Option<Duration>,
        wait: impl FnOnce(Duration),
    ) {
        let base = Duration::from_millis(if synced { 1 } else { 4 });
        let timeout = max_wait.map_or(base, |cap| base.min(cap));
        if timeout.is_zero() {
            return;
        }
        let start = self.recording.as_ref().map(|_| std::time::Instant::now());
        wait(timeout);
        if let Some(start) = start {
            self.frontend_sleep += start.elapsed();
        }
    }

    pub(super) fn stop_recording(&mut self) {
        if let Some(recording) = &self.recording {
            recording.stop();
            if let Some(game) = &mut self.game {
                let _ = game.core.send(Command::RecordPerformance(None));
                let _ = game
                    .core
                    .send(Command::Performance(self.shell.library.view.performance));
            }
        }
    }

    pub(super) fn poll_recording(&mut self) -> bool {
        if let Some(result) = self.recording.as_ref().and_then(Recorder::poll) {
            self.stop_recording();
            self.recording = None;
            match result {
                Ok(path) => {
                    self.notify(
                        format!("Performance recording saved to {}", path.display()),
                        30.,
                    );
                    // The existing notice action reveals any saved artifact.
                    self.screenshot_file = Some(path);
                }
                Err(error) => self.report(format!("Could not save performance recording: {error}")),
            }
            return true;
        }
        false
    }

    #[allow(clippy::cast_precision_loss)] // Display refresh metadata.
    #[allow(clippy::too_many_lines)] // One report field per line.
    pub(super) fn toggle_recording(&mut self, window: &top_platform_sdl::Window) -> io::Result<()> {
        if self.recording.is_some() {
            self.stop_recording();
            return Ok(());
        }
        let backend = if self.gl_active() {
            "OpenGL"
        } else {
            self.presenter.backend.renderer_name().unwrap_or("SDL")
        }
        .to_owned();
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        let status = game.core.runtime.status();
        let system = System::for_game(game, &status);
        let system_id = if matches!(system, System::Pbc) {
            "md-pbc"
        } else if matches!(system, System::MarsCd) {
            "32xcd"
        } else if matches!(system, System::Pcfx) {
            "pcfx"
        } else if matches!(system, System::Tdo) {
            "tdo"
        } else {
            recording_id(game.family, game.cd.is_some())
        };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = self
            .folders
            .performance_path(&self.config.settings, &game.title, stamp);
        let refresh = top_platform_sdl::display_refresh(window)
            .map(|r| r.numerator as f64 / r.denominator.get() as f64);
        let mut metadata = serde_json::json!({
            "app_version": env!("TOP_APP_VERSION"),
            "git_commit": env!("TOP_GIT_COMMIT"),
            "build_profile": env!("TOP_BUILD_PROFILE"),
            "os": std::env::consts::OS,
            "logical_cores": std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get),
            "display_refresh_hz": refresh,
            "window_pixels": window.size_in_pixels(),
            "fullscreen": top_platform_sdl::is_fullscreen(window),
            "video_backend": backend,
            "pacing": format!("{:?}", status.pacing),
            "vsync": status.pacing == top_runtime::PacingMode::Vsync,
            "audio_device_rate": status.audio.device_rate,
            "audio_target_samples": status.audio.target,
            "audio_capacity_samples": status.audio.capacity,
            "audio_dynamic_threshold": self.audio_config.dynamic_threshold,
            "audio_dynamic_hold_ms": self.audio_config.hold.as_millis(),
            "audio_available": game.audio_owner.is_some(),
            "audio_device_buffer_samples": game.audio_owner.as_ref().and_then(top_platform_sdl::SdlAudio::buffer_samples),
            "title": game.title,
            "rom_sha256": game.key,
            "system": system_id,
            "stage_names": Stage::ALL.map(|s| system.label(s)).as_slice(),
            "sample_period_fields": top_runtime::performance::SAMPLE_PERIOD,
            "stage_timing": "sparse_adjacent_boundaries",
            "host_clock": "runtime monotonic origin; frame timestamp after present returns",
            "timing_semantics": "CPU wall time, concurrent core/presenter lanes. Metal drawable includes encoder setup; SDL submit may block for vsync. No GPU timestamps."
        });
        self.recording_underruns = game.core.runtime.audio_snapshot().1;
        let recorder = Recorder::start(path, move || {
            metadata["os_version"] = serde_json::Value::String(os_version());
            metadata["cpu_model"] = serde_json::Value::String(cpu_model());
            metadata
        })?;
        game.core
            .send(Command::RecordPerformance(Some(recorder.sink.clone())))?;
        self.last_present = None;
        self.frontend_sleep = Duration::ZERO;
        self.recording_conversion = Duration::ZERO;
        self.recording = Some(recorder);
        Ok(())
    }

    /// A picture reached the window. `submitted_ns` is the clock just before
    /// its present call, and `vblank_estimate_ns` what the presenter that
    /// showed it estimates for the next field, if it has a validated cadence.
    pub(super) fn record_presented(
        &mut self,
        submitted_ns: Option<u64>,
        vblank_estimate_ns: Option<u64>,
    ) {
        let returned = self.clock.now();
        let latency = self
            .presenter
            .field_input
            .take()
            .map(|input| input.latency(submitted_ns.map(Duration::from_nanos), returned));
        if let Some(latency) = &latency
            && let Some(game) = &mut self.game
            && let Some(log) = &game.core.diagnostic_log
            && let Some(line) = game.input_latency.push(returned, latency)
        {
            log.detail(format_args!("{line}"));
        }
        let field = self.presenter.field_timing.take();
        let timing = self.presenter.timing;
        if let Some(perf) = &mut self.performance {
            perf.presented(timing);
        }
        let Some(recorder) = &self.recording else {
            return;
        };
        let Some(game) = &self.game else {
            return;
        };
        let now = std::time::Instant::now();
        let interval_ms = self
            .last_present
            .replace(now)
            .map(|prev| (now - prev).as_secs_f64() * 1000.);
        let (fill, underruns) = game.core.runtime.audio_snapshot();
        let events = underruns.saturating_sub(self.recording_underruns);
        self.recording_underruns = underruns;
        let status = game.core.runtime.status();
        let elapsed = self.paint_started.map(|t| t.elapsed()).unwrap_or_default();
        // An unavailable drawable probe may have blocked before returning
        // NULL. Its unknown duration remains in this unattributed frontend
        // residual; drawable_wait_ms stays null rather than claiming a known
        // wait. This residual must not be interpreted as UI-only CPU work.
        let frontend = elapsed
            .saturating_sub(timing.encode + timing.submit + timing.drawable.unwrap_or_default());
        recorder.sink.push(RecordRow::Frame(Box::new(Frame {
            host_ns: u64::try_from(returned.as_nanos()).unwrap_or(u64::MAX),
            interval_ms,
            emulation_ms: field.map(|f| f.emulation.as_secs_f64() * 1000.),
            core_idle_ms: field.map(|f| f.idle.as_secs_f64() * 1000.),
            drawable_wait_ms: timing.drawable.map(|d| d.as_secs_f64() * 1000.),
            upload_encode_ms: (timing.encode + std::mem::take(&mut self.recording_conversion))
                .as_secs_f64()
                * 1000.,
            submit_present_ms: timing.submit.as_secs_f64() * 1000.,
            frontend_ms: frontend.as_secs_f64() * 1000.,
            frontend_sleep_ms: std::mem::take(&mut self.frontend_sleep).as_secs_f64() * 1000.,
            audio_fill_samples: fill,
            underrun_events: events,
            speed_percent: status.speed * 100.,
            audio_band: Some(status.audio.band),
            pacing: Some(status.pacing),
            missed_deadlines: Some(status.missed_deadlines),
            timer_slips: Some(status.slips),
            fast_forward: status.fast_forward.is_some(),
            rewind: status.rewinding,
            present_submitted_ns: submitted_ns,
            vblank_estimate_ns,
            latency: latency.unwrap_or_default(),
        })));
    }
}

fn command(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_else(
            || "unknown".into(),
            |o| String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        )
}
pub(super) fn os_version() -> String {
    if cfg!(target_os = "macos") {
        command("sw_vers", &["-productVersion"])
    } else if cfg!(target_os = "windows") {
        command("cmd", &["/C", "ver"])
    } else {
        command("uname", &["-sr"])
    }
}
pub(super) fn cpu_model() -> String {
    if cfg!(target_os = "macos") {
        command("sysctl", &["-n", "machdep.cpu.brand_string"])
    } else if cfg!(target_os = "windows") {
        std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into())
    } else {
        std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| {
                s.lines().find_map(|line| {
                    line.strip_prefix("model name")
                        .and_then(|s| s.split_once(':'))
                        .map(|(_, v)| v.trim().to_owned())
                })
            })
            .unwrap_or_else(|| "unknown".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::float_cmp)] // Exact synthetic duration.
    fn missing_drawables_are_excluded_from_the_mean() {
        let mut history = History::default();
        let view = || (Status::default(), Duration::from_millis(16));
        assert!(
            history
                .view(System::MegaDrive, &view().0, view().1)
                .presenter_rows[0]
                .1
                .is_none()
        );
        history.presented(top_gfx::PresentTiming::default());
        assert!(
            history
                .view(System::MegaDrive, &view().0, view().1)
                .presenter_rows[0]
                .1
                .is_none()
        );
        history.presented(top_gfx::PresentTiming {
            drawable: Some(Duration::from_millis(10)),
            ..top_gfx::PresentTiming::default()
        });
        assert_eq!(
            history
                .view(System::MegaDrive, &view().0, view().1)
                .presenter_rows[0]
                .1,
            Some(10.)
        );
    }

    #[test]
    #[allow(clippy::float_cmp)] // These synthetic millisecond values are exactly representable.
    fn component_partition_does_not_add_concurrent_presenter_wait() {
        let mut history = History::default();
        let mut sample = Measurement::default();
        sample.wall[Stage::M68000 as usize] = Duration::from_millis(4);
        sample.wall[Stage::Presentation as usize] = Duration::from_millis(2);
        history.field(LiveFrame {
            mld: None,
            interval: Some(Duration::from_millis(16)),
            idle: Duration::from_millis(10),
            emulation: Duration::from_millis(6),
            stages: Some(sample),
            plain_instructions: None,
            previous: None,
        });
        let mut paint = Measurement::default();
        paint.wall[Stage::Presentation as usize] = Duration::from_millis(12);
        paint.wall[Stage::Idle as usize] = Duration::from_millis(10);
        history.painted(paint);
        history.presented(top_gfx::PresentTiming {
            drawable: Some(Duration::from_millis(10)),
            encode: Duration::from_millis(2),
            submit: Duration::from_millis(1),
        });
        let view = history.view(
            System::MegaDrive,
            &Status::default(),
            Duration::from_millis(16),
        );
        assert_eq!(view.measured_ms, 16.);
        assert_eq!(
            view.rows
                .iter()
                .find(|r| r.name == "Frame overhead")
                .unwrap()
                .ms,
            2.
        );
        assert_eq!(
            view.rows
                .iter()
                .filter(|r| r.idle)
                .map(|r| r.ms)
                .sum::<f32>(),
            10.
        );
        assert_eq!(
            view.rows
                .iter()
                .map(|r| r.ms / view.measured_ms)
                .sum::<f32>(),
            1.
        );
        assert_eq!(view.presenter_rows[0].1, Some(10.));
    }

    #[test]
    fn rows_add_up_to_the_interval_with_work_outside_the_machine() {
        let ms = Duration::from_millis;
        let mut history = History::default();
        let frame = |stages, previous| LiveFrame {
            mld: None,
            interval: Some(ms(20)),
            idle: ms(1),
            emulation: ms(12),
            stages,
            plain_instructions: None,
            previous,
        };
        let mut sample = Measurement::default();
        sample.wall[Stage::M68000 as usize] = ms(11);
        history.field(frame(Some(sample.clone()), None));
        history.field(frame(
            None,
            Some(FieldParts {
                machine: ms(11),
                disc: ms(1),
                rewind: ms(5),
                audio: ms(1),
                other: ms(0),
                wait: ms(2),
            }),
        ));
        let view = |history: &History| history.view(System::MegaDrive, &Status::default(), ms(16));
        let shown = view(&history);
        assert!((shown.measured_ms - 20.).abs() < 0.001);
        for (name, expected) in [
            ("Rewind capture", 5.),
            ("Disc reads", 1.),
            ("Audio output", 1.),
        ] {
            let row = shown.rows.iter().find(|r| r.name == name).unwrap();
            assert!((row.ms - expected).abs() < 0.001, "{name}");
        }
        // A sample cut short by a pause or a jump is not averaged in.
        history.field(frame(Some(sample), None));
        history.field(frame(None, None));
        assert!((view(&history).measured_ms - 20.).abs() < 0.001);
    }

    #[test]
    fn mars_cd_rows_partition_the_sample_and_keep_both_sh_counts() {
        let mut sample = Measurement::default();
        for (i, group) in X32CdGroup::ALL.into_iter().enumerate() {
            sample.wall[group.stages()[0] as usize] = Duration::from_millis(i as u64 + 1);
        }
        sample.work[Stage::ShMaster as usize] = 123;
        sample.work[Stage::ShSlave as usize] = 456;
        let mut history = History::default();
        history
            .samples
            .push_back((sample, Duration::from_millis(9)));
        let view = history.view(System::MarsCd, &Status::default(), Duration::ZERO);
        assert_eq!(view.rows.len(), 9);
        assert!((view.measured_ms - 45.).abs() < 0.001);
        for (group, work) in [(X32CdGroup::ShMaster, 123), (X32CdGroup::ShSlave, 456)] {
            let row = view.rows.iter().find(|r| r.name == group.label()).unwrap();
            assert_eq!(row.unit, "instructions");
            assert_eq!(row.work, work);
            assert!(row.ms > 0.);
        }
    }

    #[test]
    fn rows_follow_the_running_hardware() {
        for (system, present, absent) in [
            (System::MegaDrive, Stage::Fm, Stage::Sub68000),
            (System::MegaCd, Stage::Sub68000, Stage::XChip),
            (System::MegaCd, Stage::CdDrive, Stage::LspcRender),
            (System::MegaCd, Stage::CdStamp, Stage::NgcdDma),
            (System::Mars, Stage::XChip, Stage::LspcRender),
            (System::Mars, Stage::XDevices, Stage::CdDrive),
            (System::Sega8, Stage::Psg, Stage::M68000),
            (System::Pbc, Stage::Vdp, Stage::Fm),
            (System::Ngcd, Stage::BusDecode, Stage::Vdp),
            (System::Snes, Stage::SnesCpu, Stage::M68000),
            (System::Snes, Stage::SnesPpu, Stage::Vdp),
            (System::Snes, Stage::SnesSmp, Stage::Z80),
            (System::Snes, Stage::SnesDsp, Stage::Fm),
            (System::Nes, Stage::NesVideo, Stage::M68000),
            (System::Nes, Stage::NesVideo, Stage::Vdp),
            (System::Nes, Stage::NesVideo, Stage::SnesCpu),
        ] {
            let view = History::default().view(system, &Status::default(), Duration::ZERO);
            assert!(view.rows.iter().any(|r| r.name == present.label()));
            assert!(!view.rows.iter().any(|r| r.name == absent.label()));
        }
        let snes_view = History::default().view(System::Snes, &Status::default(), Duration::ZERO);
        assert!(
            snes_view
                .rows
                .iter()
                .any(|r| r.name == "Coordination (board, DMA, audio)")
        );
        let nes_view = History::default().view(System::Nes, &Status::default(), Duration::ZERO);
        assert!(
            nes_view
                .rows
                .iter()
                .any(|r| r.name == "Console (2A03/2A07, PPU, APU)")
        );
        assert!(
            nes_view
                .rows
                .iter()
                .any(|r| r.name == Stage::NesVideo.label())
        );
    }
}
