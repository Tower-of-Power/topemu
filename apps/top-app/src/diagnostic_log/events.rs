// SPDX-License-Identifier: MPL-2.0
use std::{
    fmt::{self, Write as _},
    time::Duration,
};
use top_host_api::DevicePath;
use top_runtime::{
    AudioBand, AudioStatus,
    diagnostics::{
        AxisLevel, Buttons, DiagnosticEvent, Drive, DriveStatus, Entry, InputSource, Stamp,
    },
};

use super::{
    DetailMode, Writer,
    periodic::{self, Notice, Periodic, Sample},
};

#[derive(Clone, Copy)]
struct ReadRange {
    drive: Drive,
    first: i32,
    last: i32,
    start_ms: u64,
    end_ms: u64,
}

struct DrivePolls {
    drive: Drive,
    status: u64,
    query: u64,
}

#[derive(Default)]
pub(super) struct Summary {
    read: Option<ReadRange>,
    audio_since: Duration,
    audio_bands: Vec<(AudioBand, u64)>,
    activity_since_ms: Option<u64>,
    periodic: Periodic,
    polls: Option<DrivePolls>,
    band: Option<AudioBand>,
}

impl Writer {
    pub(super) fn runtime_entry(&mut self, stamp: Stamp, entry: Entry) {
        if !self.active || self.capped {
            return;
        }
        let elapsed = self.started.elapsed();
        if stamp.field != self.stamp.field || stamp.emulated_ms != self.stamp.emulated_ms {
            self.finish_field();
        }
        if stamp.emulated_ms < self.stamp.emulated_ms {
            self.flush_read();
            self.flush_activity();
            self.summary.periodic = Periodic::default();
            self.summary.activity_since_ms = None;
        }
        self.stamp = stamp;
        self.summary
            .activity_since_ms
            .get_or_insert(stamp.emulated_ms);
        if matches!(self.detail_mode, DetailMode::Resumed) {
            self.detail_mode = DetailMode::Events;
            self.detail(format_args!("Diagnostic logging enabled again"));
        }
        match entry {
            Entry::Position => self.progress(elapsed),
            Entry::Core(DiagnosticEvent::SectorRead { drive, lba }) => self.sector(drive, lba),
            Entry::Core(DiagnosticEvent::DrivePolls {
                drive,
                status,
                query,
            }) => {
                let polls = self.summary.polls.get_or_insert(DrivePolls {
                    drive,
                    status: 0,
                    query: 0,
                });
                polls.status = polls.status.saturating_add(u64::from(status));
                polls.query = polls.query.saturating_add(u64::from(query));
            }
            Entry::Core(DiagnosticEvent::SubIrqs { irq1, irq2 }) => {
                if irq1 > 0 {
                    self.note_device(DiagnosticEvent::SubIrqs { irq1, irq2: 0 });
                }
                if irq2 > 0 {
                    self.note_device(DiagnosticEvent::SubIrqs { irq1: 0, irq2 });
                }
            }
            Entry::Core(event) => self.note_device(event),
            Entry::CoreOverflow(count) => {
                self.finish_field();
                self.flush_read();
                self.detail(format_args!(
                    "Core diagnostics overflow ({count} events dropped)"
                ));
            }
            Entry::MldVideoFault(fault) => {
                self.detail(format_args!(
                    "Mega LD video output fault | cut {} | pass {}",
                    fault.pass.cut, fault.pass.id
                ));
                if let Some(key) = fault.key {
                    self.detail(format_args!(
                        "  Picture {} · {:?} {}",
                        super::hex(&key.side[..8]),
                        key.region,
                        key.index
                    ));
                }
            }
            Entry::Buttons(buttons) => self.detail(format_args!("{}", Input(buttons))),
            Entry::Axis(level) => self.axis(level),
            Entry::Controller { port, device } => self.controller(port, device),
            Entry::AudioBand(band) => {
                // The first entry of a run only names the current band.
                self.band_changes += u64::from(self.summary.band.is_some_and(|last| last != band));
                self.summary.band = Some(band);
                self.audio_band(band, elapsed);
            }
            Entry::Field(parts) => {
                self.recent.add(&parts);
                self.run.add(&parts);
            }
            Entry::Slip(late) => {
                self.recent.slip(late);
                self.run.slip(late);
            }
            Entry::Health {
                speed,
                p50,
                p99,
                audio,
                drive,
            } => {
                self.health(speed, p50.zip(p99), &audio, drive);
            }
            Entry::Rewind(activity) => self.detail(format_args!("{activity}")),
            Entry::Pictures(activity) => self.detail(format_args!("{activity}")),
        }
    }

    fn axis(&mut self, AxisLevel { path, label, value }: AxisLevel) {
        if path == DevicePath::CONSOLE {
            self.detail(format_args!("Input console {label} {value}"));
        } else {
            let player = path.port.saturating_add(1);
            self.detail(format_args!("Input P{player} {label} {value}"));
        }
    }

    fn controller(&mut self, port: u8, device: Option<u32>) {
        if let Some(device) = device {
            self.detail(format_args!("Controller P{port}: device {device}"));
        } else {
            self.detail(format_args!("Controller P{port}: disconnected"));
        }
    }

    fn health(
        &mut self,
        speed: f64,
        frame: Option<(Duration, Duration)>,
        audio: &AudioStatus,
        drive: Option<DriveStatus>,
    ) {
        self.finish_field();
        self.flush_activity();
        self.flush_read();
        let ms = |value: Duration| value.as_secs_f64() * 1000.0;
        let frame_time = frame.map_or_else(
            || "unavailable".into(),
            |(p50, p99)| format!("{:.2}/{:.2} ms", ms(p50), ms(p99)),
        );
        let disc = drive.map_or_else(|| "none".into(), |d| DriveLine(d).to_string());
        self.detail(format_args!(
            "Health: speed {:.1}% | frame p50/p99 {frame_time} | audio queue {}/{} frames (target {}) | underruns {} | {disc}",
            speed * 100.0, audio.fill, audio.capacity, audio.target, audio.underruns,
        ));
        let recent = core::mem::take(&mut self.recent);
        if !recent.is_empty() {
            let (slips, lost) = recent.slips();
            self.detail(format_args!(
                "Field time p50/p99: {recent} | slips {slips} ({:.0} ms lost)",
                ms(lost),
            ));
        }
    }

    fn progress(&mut self, elapsed: Duration) {
        let now = self.stamp.emulated_ms;
        if self
            .summary
            .read
            .is_some_and(|r| now.saturating_sub(r.end_ms) >= 100)
        {
            self.flush_read();
        }
        if elapsed.saturating_sub(self.summary.audio_since) >= Duration::from_secs(10) {
            self.flush_audio(elapsed);
        }
    }

    fn note_device(&mut self, event: DiagnosticEvent) {
        if !self.summary.periodic.record(event) {
            self.device_event(event);
        }
    }

    fn finish_field(&mut self) {
        for notice in self.summary.periodic.finish_field(self.stamp.field) {
            match notice {
                Notice::Event(Sample::Device(event)) => self.device_event(event),
                Notice::Event(Sample::Video(width, height, progressive)) => {
                    self.video_detail(width, height, progressive);
                }
                Notice::Started(kind) => self.detail(format_args!("{} started", kind.label())),
                Notice::Gap(kind, last) => {
                    self.detail(format_args!("{} paused after field {last}", kind.label()));
                }
            }
        }
    }

    pub(super) fn note_video(&mut self, width: u32, height: u32, progressive: bool) {
        if self.active && !self.capped && !self.summary.periodic.video(width, height, progressive) {
            self.video_detail(width, height, progressive);
        }
    }

    fn video_detail(&mut self, width: u32, height: u32, progressive: bool) {
        let scan = if progressive {
            "progressive"
        } else {
            "interlaced"
        };
        self.detail(format_args!("Video output: {width} × {height}, {scan}"));
    }

    fn flush_activity(&mut self) {
        let now = self.stamp.emulated_ms;
        let start = self.summary.activity_since_ms.replace(now).unwrap_or(now);
        let seconds = Duration::from_millis(now.saturating_sub(start)).as_secs_f64();
        let mut line = String::new();
        self.summary.periodic.append_counts(&mut line, seconds);
        if let Some(polls) = self.summary.polls.take() {
            periodic::append(
                &mut line,
                format_args!(
                    "{} unchanged polls ({} status, {} track/status)",
                    DriveName(polls.drive),
                    polls.status,
                    polls.query,
                ),
            );
        }
        if !line.is_empty() {
            self.detail(format_args!("Activity in {seconds:.1} emulated s: {line}"));
        }
    }

    fn sector(&mut self, drive: Drive, lba: i32) {
        let now = self.stamp.emulated_ms;
        if let Some(range) = &mut self.summary.read
            && range.drive == drive
            && range.last.checked_add(1) == Some(lba)
            && now.saturating_sub(range.start_ms) < 5000
        {
            range.last = lba;
            range.end_ms = now;
            return;
        }
        self.flush_read();
        self.summary.read = Some(ReadRange {
            drive,
            first: lba,
            last: lba,
            start_ms: now,
            end_ms: now,
        });
    }

    fn flush_read(&mut self) {
        let Some(range) = self.summary.read.take() else {
            return;
        };
        let name = match range.drive {
            Drive::Cdd => "CDC",
            Drive::NeoGeoCd => "Neo Geo CD decoder",
        };
        if range.first == range.last {
            self.detail(format_args!("{name} read LBA {}", range.first));
        } else {
            let seconds = Duration::from_millis(range.end_ms - range.start_ms).as_secs_f64();
            let count = i64::from(range.last) - i64::from(range.first) + 1;
            self.detail(format_args!(
                "{name} read LBA {}–{} ({count} sectors) in {seconds:.2} s",
                range.first, range.last,
            ));
        }
    }

    fn audio_band(&mut self, band: AudioBand, elapsed: Duration) {
        if let Some((_, count)) = self
            .summary
            .audio_bands
            .iter_mut()
            .find(|(old, _)| *old == band)
        {
            *count = count.saturating_add(1);
        } else {
            self.summary.audio_bands.push((band, 1));
            self.detail(format_args!("Audio band: {band:?}"));
        }
        if self.summary.audio_bands.len() == 1 && self.summary.audio_bands[0].1 == 1 {
            self.summary.audio_since = elapsed;
        }
    }

    fn flush_audio(&mut self, elapsed: Duration) {
        let period = elapsed
            .saturating_sub(self.summary.audio_since)
            .as_secs_f64();
        for (band, count) in core::mem::take(&mut self.summary.audio_bands) {
            if count > 1 {
                self.detail(format_args!(
                    "Audio band: {band:?} ×{count} in {period:.1} s"
                ));
            }
        }
        self.summary.audio_since = elapsed;
    }

    pub(super) fn flush_events(&mut self) {
        self.finish_field();
        self.flush_read();
        self.flush_activity();
        self.flush_audio(self.started.elapsed());
        self.summary = Summary::default();
    }

    #[allow(clippy::too_many_lines)] // One presentation row per device event.
    fn device_event(&mut self, event: DiagnosticEvent) {
        match event {
            DiagnosticEvent::DriveCommand {
                drive,
                op,
                query,
                track,
                lba,
                valid_packet,
                invalid_target,
                reply_status,
            } => {
                if op != 0 && op != 2 {
                    self.flush_read();
                }
                let name = DriveName(drive);
                let mut line = format!("{name} {}", command_name(drive, op));
                if let Some(track) = track {
                    let _ = write!(line, " track {track}");
                }
                if let Some(lba) = lba {
                    let _ = write!(line, " LBA {lba}");
                }
                if let Some(query) = query {
                    let _ = write!(line, " (query {query:#x})");
                }
                if matches!(command_name(drive, op), "unknown command") {
                    let _ = write!(line, " {op:#x}");
                }
                if let Some([status, format]) = reply_status {
                    let _ = write!(line, " returned status {status:#x} format {format:#x}");
                }
                if !valid_packet {
                    line.push_str(" (invalid packet)");
                } else if invalid_target {
                    line.push_str(" (invalid target)");
                }
                self.detail(format_args!("{line}"));
            }
            DiagnosticEvent::DriveStatus(status) => {
                self.flush_read();
                self.detail(format_args!("Drive: {}", DriveLine(status)));
            }
            DiagnosticEvent::DecoderError {
                drive,
                lba,
                no_sync,
            } => {
                let reason = if no_sync { "NOSYNC" } else { "decode error" };
                self.detail(format_args!(
                    "{} decoder {reason} at LBA {lba}",
                    DriveName(drive)
                ));
            }
            DiagnosticEvent::Fader {
                gain,
                deemphasis,
                soft,
            } => self.detail(format_args!(
                "CDD fader: target {gain}/1024, deemphasis {deemphasis}, SSF {soft}",
            )),
            DiagnosticEvent::CddaMute { drive, muted } => self.detail(format_args!(
                "{} CD-DA {}",
                DriveName(drive),
                if muted { "muted" } else { "unmuted" },
            )),
            DiagnosticEvent::WordRam { mode } => {
                let size = if mode & 4 == 0 { "2M" } else { "1M" };
                let ret = mode & 1;
                let dmna = (mode >> 1) & 1;
                if mode & 4 == 0 {
                    let owner = if ret == 1 { "Main" } else { "Sub" };
                    self.detail(format_args!(
                        "Word RAM: {size}, {owner} owns it, DMNA={dmna} RET={ret}"
                    ));
                } else {
                    self.detail(format_args!(
                        "Word RAM: {size}, Main bank {ret}, DMNA={dmna} RET={ret}"
                    ));
                }
            }
            DiagnosticEvent::Stamp { active } => self.detail(format_args!(
                "Stamp job {}",
                if active { "started" } else { "finished" },
            )),
            DiagnosticEvent::SubCpu {
                reset,
                busreq,
                granted,
            } => self.detail(format_args!(
                "Sub CPU: reset {reset}, bus request {busreq}, bus granted {granted}",
            )),
            DiagnosticEvent::SubIrqs { irq1, irq2 } => self.detail(format_args!(
                "Sub CPU IRQ acknowledgements this field: IRQ1 {irq1}, IRQ2 {irq2}",
            )),
            DiagnosticEvent::VdpMode {
                h40,
                interlace,
                display,
            } => self.detail(format_args!(
                "VDP: {}, interlace {interlace}, display {}",
                if h40 { "H40" } else { "H32" },
                if display { "on" } else { "off" },
            )),
            DiagnosticEvent::Tmss { boot_rom, unlocked } => self.detail(format_args!(
                "TMSS: boot ROM {}, VDP {}",
                if boot_rom { "mapped" } else { "unmapped" },
                if unlocked { "unlocked" } else { "locked" },
            )),
            DiagnosticEvent::Adapter { aden, rv, bank } => self.detail(format_args!(
                "32X adapter: ADEN={} RV={} bank {bank}",
                u8::from(aden),
                u8::from(rv)
            )),
            DiagnosticEvent::MapperBank { register, data } => self.detail(format_args!(
                "Cartridge mapper: bank register {register} ← {data:#04x}",
            )),
            DiagnosticEvent::MissingRom { sha1 } => self.detail(format_args!(
                "Cartridge: a ROM chip of this board is not loaded, SHA-1 {}",
                super::hex(&sha1),
            )),
            DiagnosticEvent::Pwm { running } => self.detail(format_args!(
                "32X PWM {}",
                if running { "started" } else { "stopped" },
            )),
            DiagnosticEvent::SectorRead { .. }
            | DiagnosticEvent::FramebufferSwaps(_)
            | DiagnosticEvent::RvToggles(_)
            | DiagnosticEvent::DrivePolls { .. } => {}
        }
    }
}

fn command_name(drive: Drive, op: u8) -> &'static str {
    match (drive, op) {
        (_, 0) => "status query",
        (_, 1) => "stop",
        (_, 2) => "track/status query",
        (_, 3) | (Drive::NeoGeoCd, 0xb) => "play",
        (_, 4) => "seek",
        (_, 6) => "pause",
        (_, 7) => "resume",
        (_, 8) => "scan forward",
        (_, 9) => "scan backward",
        (Drive::Cdd, 0xa) => "cue",
        (Drive::Cdd, 0xc) => "close tray",
        (Drive::Cdd, 0xd) => "open tray",
        _ => "unknown command",
    }
}

struct DriveName(Drive);

impl fmt::Display for DriveName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Drive::Cdd => "CDD",
            Drive::NeoGeoCd => "Neo Geo CD",
        })
    }
}

struct DriveLine(DriveStatus);

impl fmt::Display for DriveLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = self.0;
        write!(f, "{} {:?}", DriveName(d.drive), d.state)?;
        if let Some(track) = d.track {
            write!(f, ", track {track}")?;
        }
        write!(f, ", LBA {}", d.lba)?;
        if d.audio {
            f.write_str(" (CD-DA)")?;
        }
        Ok(())
    }
}

struct Input(Buttons);

impl fmt::Display for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Buttons { port, source, mask } = self.0;
        if source == InputSource::Console {
            return write!(f, "Input console {mask:#06x}");
        }
        write!(f, "Input P{}", port.saturating_add(1))?;
        match source {
            InputSource::Pad => f.write_str(" pad")?,
            InputSource::Tap { socket, ea } => write!(
                f,
                " {} pad {}",
                if ea { "4 Way Play" } else { "Team Player" },
                socket.saturating_add(1),
            )?,
            InputSource::Gun { secondary } => {
                f.write_str(if secondary { " gun 2" } else { " gun" })?;
            }
            InputSource::Mouse => f.write_str(" mouse")?,
            InputSource::Paddle => f.write_str(" paddle")?,
            InputSource::Trackball => f.write_str(" trackball")?,
            InputSource::Console => {}
        }
        write!(f, " {mask:#06x}")
    }
}
