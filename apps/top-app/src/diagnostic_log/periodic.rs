// SPDX-License-Identifier: MPL-2.0
use std::fmt::Write as _;
use top_runtime::diagnostics::DiagnosticEvent;

// Allow an alternating field pattern and a short irregularity before
// treating repeated activity as interrupted.
const MAX_GAP: u64 = 4;
const HISTORY: usize = 4;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    WordRam,
    Irq1,
    Irq2,
    Stamp,
    Vdp,
    SubCpu,
    Fader,
    CddaMute,
    Adapter,
    Mapper,
    Pwm,
    Tmss,
    Status,
    Query,
    Framebuffer,
    Rv,
    Output,
}

const KINDS: [Kind; 17] = [
    Kind::WordRam,
    Kind::Irq1,
    Kind::Irq2,
    Kind::Stamp,
    Kind::Vdp,
    Kind::SubCpu,
    Kind::Fader,
    Kind::CddaMute,
    Kind::Adapter,
    Kind::Mapper,
    Kind::Pwm,
    Kind::Tmss,
    Kind::Status,
    Kind::Query,
    Kind::Framebuffer,
    Kind::Rv,
    Kind::Output,
];

impl Kind {
    fn of(event: DiagnosticEvent) -> Option<Self> {
        Some(match event {
            DiagnosticEvent::WordRam { .. } => Self::WordRam,
            DiagnosticEvent::SubIrqs { irq1: 0, .. } => Self::Irq2,
            DiagnosticEvent::SubIrqs { .. } => Self::Irq1,
            DiagnosticEvent::Stamp { .. } => Self::Stamp,
            DiagnosticEvent::VdpMode { .. } => Self::Vdp,
            DiagnosticEvent::SubCpu { .. } => Self::SubCpu,
            DiagnosticEvent::Fader { .. } => Self::Fader,
            DiagnosticEvent::CddaMute { .. } => Self::CddaMute,
            DiagnosticEvent::Adapter { .. } => Self::Adapter,
            DiagnosticEvent::MapperBank { .. } => Self::Mapper,
            DiagnosticEvent::Pwm { .. } => Self::Pwm,
            DiagnosticEvent::Tmss { .. } => Self::Tmss,
            DiagnosticEvent::DriveCommand {
                op: 0,
                valid_packet: true,
                ..
            } => Self::Status,
            DiagnosticEvent::DriveCommand {
                op: 2,
                valid_packet: true,
                ..
            } => Self::Query,
            DiagnosticEvent::FramebufferSwaps(_) => Self::Framebuffer,
            DiagnosticEvent::RvToggles(_) => Self::Rv,
            _ => return None,
        })
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::WordRam => "Word RAM changes",
            Self::Irq1 => "IRQ1 ack",
            Self::Irq2 => "IRQ2 ack",
            Self::Stamp => "Stamp jobs started",
            Self::Vdp => "VDP mode changes",
            Self::SubCpu => "Sub CPU changes",
            Self::Fader => "CDD fader changes",
            Self::CddaMute => "CD-DA mute changes",
            Self::Adapter => "32X adapter changes",
            Self::Mapper => "Cartridge mapper writes",
            Self::Pwm => "32X PWM changes",
            Self::Tmss => "TMSS changes",
            Self::Status => "CD status replies",
            Self::Query => "CD track/status replies",
            Self::Framebuffer => "32X framebuffer swaps",
            Self::Rv => "32X RV toggles",
            Self::Output => "Video output changes",
        }
    }

    fn reports_gap(self) -> bool {
        matches!(
            self,
            Self::WordRam | Self::Irq1 | Self::Irq2 | Self::Framebuffer | Self::Rv
        )
    }
}

pub(super) enum Notice {
    Event(Sample),
    Started(Kind),
    Gap(Kind, u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sample {
    Device(DiagnosticEvent),
    Video(u32, u32, bool),
}

#[derive(Default)]
struct Pattern {
    events: Vec<Sample>,
    field: u64,
}

#[derive(Default)]
struct Series {
    pending: Vec<Sample>,
    recent: [Pattern; HISTORY],
    last_repeat: Option<u64>,
    count: u64,
    stamp_finishes: u64,
}

impl Series {
    fn finish(&mut self, kind: Kind, field: u64, notices: &mut Vec<Notice>) {
        if self.pending.is_empty() {
            if let Some(last) = self.last_repeat
                && field.saturating_sub(last) >= MAX_GAP
            {
                self.last_repeat = None;
                if kind.reports_gap() {
                    notices.push(Notice::Gap(kind, last));
                }
            }
            return;
        }
        if self.last_repeat.is_some() {
            self.last_repeat = Some(field);
        }
        if matches!(kind, Kind::Status | Kind::Query) {
            self.finish_polls(field, notices);
            return;
        }
        let rate = matches!(kind, Kind::Framebuffer | Kind::Rv);
        if let Some(sample) = self.recent.iter_mut().find(|sample| {
            (1..=MAX_GAP).contains(&field.saturating_sub(sample.field))
                && (sample.events == self.pending || rate && !sample.events.is_empty())
        }) {
            sample.field = field;
            self.last_repeat = Some(field);
            self.tally(0);
        } else {
            if rate {
                notices.push(Notice::Started(kind));
                self.tally(0);
            } else {
                let count = self.pending.len();
                // A scanline write can repeat hundreds of times in the first
                // field. Show one pass through a short exact cycle.
                let visible = (1..=4)
                    .find(|&n| count >= n * 3 && self.pending[n..] == self.pending[..count - n])
                    .unwrap_or(count);
                notices.extend(self.pending[..visible].iter().copied().map(Notice::Event));
                self.tally(visible);
            }
            self.remember(field);
        }
        self.pending.clear();
    }

    fn finish_polls(&mut self, field: u64, notices: &mut Vec<Notice>) {
        // A 75 Hz drive exchange straddles the video field boundaries.
        // Compare individual replies so a recurring query rotation is
        // recognized even when a different pair falls into a field.
        for (index, &reply) in self.pending.iter().enumerate() {
            if self.pending[..index].contains(&reply)
                || self.recent.iter().any(|sample| {
                    (1..=MAX_GAP).contains(&field.saturating_sub(sample.field))
                        && sample.events.contains(&reply)
                })
            {
                self.count = self.count.saturating_add(1);
            } else {
                notices.push(Notice::Event(reply));
            }
        }
        self.remember(field);
        self.pending.clear();
    }

    fn remember(&mut self, field: u64) {
        let oldest = self
            .recent
            .iter_mut()
            .min_by_key(|sample| (!sample.events.is_empty(), sample.field))
            .expect("nonempty pattern history");
        oldest.field = field;
        core::mem::swap(&mut oldest.events, &mut self.pending);
    }

    fn tally(&mut self, from: usize) {
        for &sample in &self.pending[from..] {
            let count = match sample {
                Sample::Device(DiagnosticEvent::SubIrqs { irq1, irq2 }) => {
                    u64::from(irq1) + u64::from(irq2)
                }
                Sample::Device(
                    DiagnosticEvent::FramebufferSwaps(count) | DiagnosticEvent::RvToggles(count),
                ) => u64::from(count),
                Sample::Device(DiagnosticEvent::Stamp { active: false }) => {
                    self.stamp_finishes = self.stamp_finishes.saturating_add(1);
                    continue;
                }
                _ => 1,
            };
            self.count = self.count.saturating_add(count);
        }
    }
}

#[derive(Default)]
pub(super) struct Periodic([Series; KINDS.len()]);

impl Periodic {
    /// Return true when this event belongs to a field pattern.
    pub(super) fn record(&mut self, event: DiagnosticEvent) -> bool {
        let Some(kind) = Kind::of(event) else {
            return false;
        };
        self.push(kind, Sample::Device(event))
    }

    pub(super) fn video(&mut self, width: u32, height: u32, progressive: bool) -> bool {
        self.push(Kind::Output, Sample::Video(width, height, progressive))
    }

    fn push(&mut self, kind: Kind, sample: Sample) -> bool {
        let pending = &mut self.0[kind as usize].pending;
        // A drain is bounded in the core. Keep the same bound even if
        // commands cause several drains at one field boundary.
        if pending.len() == 256 {
            return false;
        }
        pending.push(sample);
        true
    }

    pub(super) fn finish_field(&mut self, field: u64) -> Vec<Notice> {
        let mut notices = Vec::new();
        for (kind, series) in KINDS.into_iter().zip(&mut self.0) {
            series.finish(kind, field, &mut notices);
        }
        notices
    }

    pub(super) fn append_counts(&mut self, line: &mut String, seconds: f64) {
        for (kind, series) in KINDS.into_iter().zip(&mut self.0) {
            let count = core::mem::take(&mut series.count);
            if count > 0
                && seconds > 0.0
                && matches!(kind, Kind::Framebuffer | Kind::Rv)
                && let Ok(samples) = u32::try_from(count)
            {
                let rate = f64::from(samples) / seconds;
                append(
                    line,
                    format_args!("{} ×{count} ({rate:.1}/s)", kind.label()),
                );
            } else if count > 0 {
                append(line, format_args!("{} ×{count}", kind.label()));
            }
            let finishes = core::mem::take(&mut series.stamp_finishes);
            if finishes > 0 {
                append(line, format_args!("Stamp jobs finished ×{finishes}"));
            }
        }
    }
}

pub(super) fn append(line: &mut String, entry: std::fmt::Arguments<'_>) {
    if !line.is_empty() {
        line.push_str(" | ");
    }
    let _ = write!(line, "{entry}");
}
