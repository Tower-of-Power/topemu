// SPDX-License-Identifier: MPL-2.0
//! Desktop-only, bounded text logs. The active writer is shared with the
//! console, and each write is immediately available to attach to a report.
use std::{
    collections::HashMap,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use top_content::Source;
use top_runtime::{Command, Event, Status};

const PREFIX: &str = "Tower of Power diagnostic log";
const MAX_BYTES: u64 = 20_000_000;
const FOOTER_BYTES: u64 = 512;
const MAX_FILES: usize = 50;
const TRUNCATED: &str = "[Detail limit reached]\n";

#[derive(Clone)]
pub(crate) struct Log(Arc<Mutex<Writer>>);

struct Writer {
    file: File,
    bytes: u64,
    detail_limit: u64,
    capped: bool,
    active: bool,
    redactor: Redactor,
}

#[derive(Default)]
struct Redactor {
    paths: Vec<String>,
    account: Option<String>,
}

impl Redactor {
    fn home() -> Self {
        let Some(home) = std::env::home_dir() else {
            return Self::default();
        };
        let canonical = home.canonicalize().ok();
        Self::new(home, canonical)
    }

    fn new(home: PathBuf, canonical: Option<PathBuf>) -> Self {
        let account = home
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let mut paths: Vec<_> = [Some(home), canonical]
            .into_iter()
            .flatten()
            .flat_map(|path| {
                let path = path.to_string_lossy();
                let plain = path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned();
                [path.into_owned(), plain]
            })
            .flat_map(|path| {
                let debug = format!("{path:?}");
                let slash = if cfg!(windows) {
                    path.replace('\\', "/")
                } else {
                    String::new()
                };
                [path, debug[1..debug.len() - 1].to_owned(), slash]
            })
            .filter(|path| path.len() > 1)
            .collect();
        paths.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        paths.dedup();
        Self { paths, account }
    }

    fn redact(&self, mut text: String) -> String {
        for home in &self.paths {
            let mut end = 0;
            while let Some(at) = find_path(&text[end..], home) {
                let start = end + at;
                end = start + home.len();
                // Only redact the home directory itself or its descendants.
                if text[end..].chars().next().is_none_or(|c| {
                    matches!(
                        c,
                        '/' | '\\' | '"' | '\'' | ')' | ']' | ':' | ',' | '\n' | '\r' | ' '
                    )
                }) {
                    text.replace_range(start..end, "~");
                    end = start + 1;
                }
            }
        }
        if let Some(account) = &self.account {
            redact_account(&mut text, account);
        }
        text
    }
}

fn redact_account(text: &mut String, account: &str) {
    let slash = |c| matches!(c, '/' | '\\');
    let delimiter =
        |c| matches!(c, '"' | '\'' | ')' | ']' | ':' | ',' | ';') || char::is_whitespace(c);
    let mut end = 0;
    while let Some(at) = find_path(&text[end..], account) {
        let start = end + at;
        end = start + account.len();
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        let ends_component = after.is_none_or(|c| {
            slash(c)
                || c.is_whitespace()
                || ((delimiter(c) || c == '.')
                    && text[end + c.len_utf8()..]
                        .chars()
                        .next()
                        .is_none_or(|next| delimiter(next) || next == '.'))
        });
        let within_path = before.is_some_and(slash) && ends_component;
        let starts_path = before.is_none_or(delimiter) && after.is_some_and(slash);
        if within_path || starts_path {
            let placeholder = "<user>";
            text.replace_range(start..end, placeholder);
            end = start + placeholder.len();
        }
    }
}

fn find_path(text: &str, home: &str) -> Option<usize> {
    if cfg!(windows) {
        text.to_ascii_lowercase().find(&home.to_ascii_lowercase())
    } else {
        text.find(home)
    }
}

impl Writer {
    fn detail(&mut self, message: fmt::Arguments<'_>) {
        if !self.active || self.capped {
            return;
        }
        let line = self.redactor.redact(message.to_string());
        let remaining = self.detail_limit - self.bytes;
        if line.len() as u64 + 1 + TRUNCATED.len() as u64 > remaining {
            let _ = self.file.write_all(TRUNCATED.as_bytes());
            self.bytes += TRUNCATED.len() as u64;
            self.capped = true;
        } else if writeln!(self.file, "{line}").is_err() {
            self.capped = true;
        } else {
            self.bytes += line.len() as u64 + 1;
        }
    }

    fn footer(&mut self, footer: fmt::Arguments<'_>) -> io::Result<()> {
        self.active = false;
        self.file.set_len(self.bytes)?;
        self.file.seek(io::SeekFrom::Start(self.bytes))?;
        writeln!(self.file, "{footer}")
    }

    fn resume(&mut self) -> io::Result<()> {
        self.file.set_len(self.bytes)?;
        self.file.seek(io::SeekFrom::Start(self.bytes))?;
        self.active = true;
        Ok(())
    }
}

impl Log {
    pub fn detail(&self, message: fmt::Arguments<'_>) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .detail(message);
    }

    pub fn command(&self, tag: u64, command: &Command) {
        use top_host_api::HostEventKind;
        match command {
            Command::Input(event) => match &event.kind {
                HostEventKind::Reset(_)
                | HostEventKind::DiscIndex(_)
                | HostEventKind::DiscEjected(_)
                | HostEventKind::Option { .. } => {
                    self.detail(format_args!("Command {tag}: {:?}", event.kind));
                }
                _ => {}
            },
            Command::Save { label } => {
                self.detail(format_args!("Command {tag}: save state ({label})"));
            }
            Command::Load(_) => self.detail(format_args!("Command {tag}: load state")),
            Command::UndoLoad => self.detail(format_args!("Command {tag}: undo state load")),
            Command::Pause
            | Command::UserPause
            | Command::NoticePause
            | Command::Resume
            | Command::FastForward(_)
            | Command::RewindHold(_)
            | Command::Rewind { .. }
            | Command::SetPlayback(_)
            | Command::SetIntegrityMode(_) => {
                self.detail(format_args!("Command {tag}: {command:?}"));
            }
            _ => {}
        }
    }

    pub fn event(&self, event: &Event) {
        match event {
            Event::Command {
                tag,
                result: Err(error),
            } => self.detail(format_args!("Command {tag} failed: {error:?}")),
            Event::Stopped(stop) => {
                self.detail(format_args!(
                    "Stopped at {:?}: {:?}",
                    stop.cut, stop.device_errors
                ));
            }
            Event::Discontinuity(change)
                if !matches!(change, top_runtime::Discontinuity::Slip { .. }) =>
            {
                self.detail(format_args!("Runtime: {change:?}"));
            }
            Event::GuestDiagnostic(diagnostic) => {
                self.detail(format_args!("Guest diagnostic: {diagnostic:?}"));
            }
            // The console's Mega Net messages may contain a private gateway or dial string.
            Event::MegaNetDialFailed(_) => self.detail(format_args!("Mega Net: dial failed")),
            _ => {}
        }
    }
}

// One desktop session owns the console at a time. Tests use explicit session
// writers so parallel headless desktop instances never share their messages.
static CONSOLE: Mutex<Option<Weak<Mutex<Writer>>>> = Mutex::new(None);

pub(crate) fn attach_console(log: &Log) {
    if !cfg!(test)
        && let Ok(mut console) = CONSOLE.lock()
    {
        *console = Some(Arc::downgrade(&log.0));
    }
}

pub(crate) fn console(message: fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr().lock(), "{message}");
    copy_console(message);
}

fn copy_console(message: fmt::Arguments<'_>) {
    let log = CONSOLE
        .lock()
        .ok()
        .and_then(|console| console.as_ref()?.upgrade());
    if let Some(log) = log {
        Log(log).detail(message);
    }
}

pub(crate) fn runtime_console() {
    top_runtime::set_diagnostic_log_sink(|message| copy_console(format_args!("{message}")));
}

macro_rules! stderr {
    ($($arg:tt)*) => { $crate::diagnostic_log::console(format_args!($($arg)*)) };
}
pub(crate) use stderr;

/// Identify a library source without exposing its path through the log.
pub(crate) fn library_key(source: &Source, salt: &[u8; 32]) -> String {
    let mut hash = Sha256::new();
    let path = std::path::absolute(&source.path).unwrap_or_else(|_| source.path.clone());
    hash.update(path.as_os_str().as_encoded_bytes());
    if let Some(member) = &source.member {
        hash.update([0]);
        hash.update((member.index() as u64).to_le_bytes());
        hash.update(member.name());
    }
    hash.update(salt);
    hex(&hash.finalize())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

type Entry = ((u64, u32), PathBuf);

fn entries(dir: &Path) -> Vec<Entry> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            let name = entry.file_name();
            let (stem, seconds) = name.to_str()?.strip_suffix(".log")?.rsplit_once(' ')?;
            let sequence = stem
                .strip_suffix(')')
                .and_then(|stem| stem.rsplit_once(" ("))
                .and_then(|(_, n)| n.parse().ok())
                .unwrap_or(1);
            let path = entry.path();
            let mut prefix = [0; PREFIX.len()];
            File::open(&path).ok()?.read_exact(&mut prefix).ok()?;
            (prefix == PREFIX.as_bytes()).then_some(((seconds.parse().ok()?, sequence), path))
        })
        .collect();
    entries.sort_unstable();
    entries
}

fn prune(dir: &Path, current: &Path, limit: usize) {
    let entries = entries(dir);
    let mut excess = entries.len().saturating_sub(limit);
    for (_, path) in entries {
        if excess == 0 {
            break;
        }
        if path != current && fs::remove_file(path).is_ok() {
            excess -= 1;
        }
    }
}

pub(crate) fn recent(dir: &Path) -> HashMap<String, PathBuf> {
    entries(dir)
        .into_iter()
        .filter_map(|(_, path)| {
            let file = File::open(&path).ok()?;
            let mut lines = BufReader::new(file.take(256)).lines();
            lines.next()?.ok()?;
            let line = lines.next()?.ok()?;
            let key = line.strip_prefix("Library key: v2:")?;
            Some((key.to_owned(), path))
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Media {
    pub system: &'static str,
    pub region: Option<String>,
    pub firmware: Vec<Firmware>,
    pub discs: Vec<Disc>,
    pub is_disc_boot: bool,
}

pub(crate) enum Firmware {
    Known(String, String),
    File(&'static str, PathBuf),
}

impl Firmware {
    pub fn sha256(name: impl Into<String>, hash: &[u8; 32]) -> Self {
        Self::Known(name.into(), format!("SHA-256 {}", hex(hash)))
    }
}

pub(crate) struct Disc {
    fingerprint: [u8; 32],
    sha1: Option<[u8; 20]>,
    lead_out: u32,
    tracks: Vec<(bool, u32, u32)>,
}

impl Disc {
    pub fn from_toc(disc: &top_runtime::mdcd::CdToc) -> Self {
        Self {
            fingerprint: disc.fingerprint().unwrap_or_else(|| disc.media_digest()),
            sha1: disc.evidence().and_then(|e| e.data_track_raw_sha1()),
            lead_out: disc.lead_out(),
            tracks: disc
                .tracks()
                .iter()
                .map(|t| (t.data, t.start, t.index_one))
                .collect(),
        }
    }

    fn write(&self, log: &Log, index: usize) {
        log.detail(format_args!(
            "Disc {index}: SHA-256 {} | data track SHA-1 {} | lead-out {}",
            hex(&self.fingerprint),
            self.sha1
                .map_or_else(|| "unavailable".into(), |sha1| hex(&sha1)),
            self.lead_out,
        ));
        for (i, (data, start, index_one)) in self.tracks.iter().enumerate() {
            let kind = if *data { "data" } else { "audio" };
            let end = self
                .tracks
                .get(i + 1)
                .map_or(self.lead_out, |(_, start, _)| *start);
            log.detail(format_args!(
                "  Track {:02}: {kind}, start {start}, INDEX 01 {index_one}, end {end}",
                i + 1
            ));
        }
    }
}

impl Media {
    pub fn write(&self, log: &Log) {
        if self.firmware.is_empty() {
            log.detail(format_args!("BIOS / firmware: none"));
        }
        for image in &self.firmware {
            match image {
                Firmware::Known(name, identity) => {
                    log.detail(format_args!("BIOS / firmware: {name} | {identity}"));
                }
                Firmware::File(name, path) => {
                    let hash = File::open(path).and_then(|mut file| {
                        let mut hash = Sha256::new();
                        let mut buffer = [0; 8192];
                        loop {
                            let n = file.read(&mut buffer)?;
                            if n == 0 {
                                break;
                            }
                            hash.update(&buffer[..n]);
                        }
                        Ok(hex(&hash.finalize()))
                    });
                    log.detail(format_args!(
                        "BIOS / firmware: {name} | SHA-256 {}",
                        hash.as_deref().unwrap_or("unavailable")
                    ));
                }
            }
        }
        if self.discs.is_empty() {
            log.detail(format_args!("Disc track layout: none"));
        } else {
            log.detail(format_args!("Disc track layout (absolute frames):"));
            for (i, disc) in self.discs.iter().enumerate() {
                disc.write(log, i + 1);
            }
        }
    }

    pub fn content_sha1(&self) -> Option<String> {
        self.discs
            .first()
            .and_then(|disc| disc.sha1)
            .map(|hash| hex(&hash))
    }
}

pub(crate) struct Run {
    timestamp: u64,
    pub path: Option<PathBuf>,
    log: Option<Log>,
    last: Option<(Instant, Status)>,
    video_mode: Option<(u32, u32, bool)>,
    baseline: Status,
    totals: Totals,
}

#[derive(Default)]
struct Totals {
    logged_seconds: f64,
    speed: f64,
    active_seconds: f64,
    underruns: u64,
    dropped: u64,
    duplicated: u64,
}

impl Run {
    pub fn new() -> Self {
        Self {
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            path: None,
            log: None,
            last: None,
            video_mode: None,
            baseline: Status::default(),
            totals: Totals::default(),
        }
    }

    pub fn enable(
        &mut self,
        directory: &Path,
        title: &str,
        key: Option<&str>,
        status: &Status,
        header: impl FnOnce(&Log),
    ) -> io::Result<Log> {
        let log = if let Some(log) = &self.log {
            log.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .resume()?;
            log.detail(format_args!("Diagnostic logging enabled again"));
            log.clone()
        } else {
            fs::create_dir_all(directory)?;
            let stem = crate::folders::safe_stem(title);
            let mut sequence = 1..;
            let (path, file) = loop {
                let n = sequence.next().expect("unbounded run names");
                let title = if n == 1 {
                    stem.clone()
                } else {
                    format!("{stem} ({n})")
                };
                let path = directory.join(format!("{title} {}.log", self.timestamp));
                match OpenOptions::new().write(true).create_new(true).open(&path) {
                    Ok(file) => break (path, file),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
            };
            let log = Log(Arc::new(Mutex::new(Writer {
                file,
                bytes: 0,
                detail_limit: MAX_BYTES - FOOTER_BYTES,
                capped: false,
                active: true,
                redactor: Redactor::home(),
            })));
            log.detail(format_args!("{PREFIX}"));
            if let Some(key) = key {
                log.detail(format_args!("Library key: v2:{key}"));
            }
            log.detail(format_args!(
                "Run started (Unix seconds): {}",
                self.timestamp
            ));
            header(&log);
            prune(directory, &path, MAX_FILES);
            self.path = Some(path);
            self.log = Some(log.clone());
            log
        };
        self.baseline = *status;
        self.last = Some((Instant::now(), *status));
        Ok(log)
    }

    pub fn sample(&mut self, status: &Status) {
        let Some((then, previous)) = self.last.as_mut() else {
            return;
        };
        let now = Instant::now();
        let seconds = (now - *then).as_secs_f64();
        self.totals.logged_seconds += seconds;
        if !previous.paused && !previous.rewinding && previous.speed.is_finite() {
            self.totals.speed += seconds * previous.speed;
            self.totals.active_seconds += seconds;
        }
        if let Some(log) = &self.log {
            if previous.paused != status.paused {
                log.detail(format_args!("Paused: {}", status.paused));
            }
            if previous.cd_tray != status.cd_tray {
                log.detail(format_args!("Disc tray: {:?}", status.cd_tray));
            }
            if previous.audio.band != status.audio.band {
                log.detail(format_args!("Audio band: {:?}", status.audio.band));
            }
            if previous.fired_video_hacks != status.fired_video_hacks {
                log.detail(format_args!("Hacks fired: {:#x}", status.fired_video_hacks));
            }
        }
        *then = now;
        *previous = *status;
    }

    pub fn video_mode(&mut self, frame: top_host_api::FrameRef<'_>) {
        let progressive = frame
            .field
            .is_none_or(|field| field.parity == top_host_api::Parity::Progressive);
        let mode = (frame.width, frame.height, progressive);
        if self.video_mode != Some(mode)
            && let Some(log) = &self.log
        {
            self.video_mode = Some(mode);
            let scan = if progressive {
                "progressive"
            } else {
                "interlaced"
            };
            log.detail(format_args!(
                "Video output: {} × {}, {scan}",
                frame.width, frame.height
            ));
        }
    }

    pub fn finish(&mut self, status: &Status, outcome: &str) -> io::Result<()> {
        self.sample(status);
        if self.last.take().is_none() {
            return Ok(());
        }
        let totals = &mut self.totals;
        totals.underruns += status
            .audio
            .underruns
            .saturating_sub(self.baseline.audio.underruns);
        totals.dropped += status
            .dropped_frames
            .saturating_sub(self.baseline.dropped_frames);
        totals.duplicated += status
            .duplicated_frames
            .saturating_sub(self.baseline.duplicated_frames);
        let average = if totals.active_seconds > 0. {
            100. * totals.speed / totals.active_seconds
        } else {
            0.
        };
        if let Some(log) = &self.log {
            log.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).footer(format_args!(
                "\nRun summary ({outcome})\nLogged duration: {:.3} s\nAverage emulation speed: {average:.2}%\nAudio underruns: {}\nDropped frames: {}\nDuplicated frames: {}",
                totals.logged_seconds, totals.underruns, totals.dropped, totals.duplicated,
            ))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_account_in_path_components() {
        let redactor = Redactor::new("/home/alice".into(), None);
        let text = concat!(
            "Loaded /run/media/alice/SD/Game.md and /media/alice/USB/Disc.cue\n",
            "Opened /Volumes/Games/Disc.cue and /media/alice2/Game.md\n",
            "Tried /media/malice, /media/alice.rom and /media/alice's/Game.md. Alice logged in.\n",
            "Added /media/alice.\n",
            r#"Tried "C:\Games\alice\Disc.cue" and "C:\Games\alice-2\Disc.cue""#,
        );
        assert_eq!(
            redactor.redact(text.into()),
            concat!(
                "Loaded /run/media/<user>/SD/Game.md and /media/<user>/USB/Disc.cue\n",
                "Opened /Volumes/Games/Disc.cue and /media/alice2/Game.md\n",
                "Tried /media/malice, /media/alice.rom and /media/alice's/Game.md. Alice logged in.\n",
                "Added /media/<user>.\n",
                r#"Tried "C:\Games\<user>\Disc.cue" and "C:\Games\alice-2\Disc.cue""#,
            )
        );
        assert_eq!(redactor.redact("/home/alice/Games".into()), "~/Games");
    }

    #[test]
    fn library_key_is_scoped_to_the_installation() {
        let source = Source::file("/media/alice/Game.md");
        assert_ne!(
            library_key(&source, &[1; 32]),
            library_key(&source, &[2; 32])
        );
    }

    #[test]
    fn detail_cap_reserves_a_footer_and_redacts_home() {
        let path = tempfile::NamedTempFile::new().unwrap();
        let limit = 2048;
        let mut writer = Writer {
            file: path.reopen().unwrap(),
            bytes: 0,
            detail_limit: limit - FOOTER_BYTES,
            capped: false,
            active: true,
            redactor: Redactor::new("/home/example".into(), None),
        };
        writer.detail(format_args!("source: /home/example/games/game.md"));
        writer.detail(format_args!("{}", "x".repeat(900)));
        writer.detail(format_args!("{}", "x".repeat(900)));
        writer.detail(format_args!("Omitted"));
        writer.footer(format_args!("Run summary")).unwrap();
        let bytes = fs::read_to_string(path.path()).unwrap();
        assert!(bytes.len() as u64 <= limit);
        assert!(bytes.contains("~/games/game.md"));
        assert!(!bytes.contains("/home/example"));
        assert!(bytes.contains(TRUNCATED));
        assert!(!bytes.contains("Omitted"));
        assert!(bytes.ends_with("Run summary\n"));
        writer.resume().unwrap();
        writer.footer(format_args!("Replaced summary")).unwrap();
        assert!(
            !fs::read_to_string(path.path())
                .unwrap()
                .contains("Run summary")
        );
    }

    #[test]
    fn retention_keeps_fifty_newest_logs_and_preserves_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path();
        for stamp in 1..=MAX_FILES as u64 + 2 {
            fs::write(
                directory.join(format!("Game {stamp}.log")),
                format!("{PREFIX}\nLibrary key: v2:test\n"),
            )
            .unwrap();
        }
        let other = directory.join("Other 2.log");
        fs::write(&other, "personal file").unwrap();
        let current = directory.join(format!("Game {}.log", MAX_FILES + 2));
        prune(directory, &current, MAX_FILES);
        assert_eq!(entries(directory).len(), MAX_FILES);
        assert!(!directory.join("Game 1.log").exists());
        assert!(!directory.join("Game 2.log").exists());
        assert!(directory.join("Game 3.log").exists());
        assert!(other.exists());
        assert_eq!(recent(directory)["test"], current);
    }
}
