// SPDX-License-Identifier: MPL-2.0
//! Desktop-only, bounded text logs. The active writer is shared with the
//! console, and each write is immediately available to attach to a report.
mod events;
mod field_time;
#[cfg(test)]
#[path = "diagnostic_log/tests.rs"]
mod headless_tests;
mod periodic;

use std::{
    collections::HashMap,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use field_time::FieldTimes;
use sha2::{Digest, Sha256};
use top_activity::{Area, Level, activity};
use top_content::{
    Source,
    firmware::{identity::is_cloud_only, images},
};
use top_runtime::{
    Command, Event, Status,
    diagnostics::{Entry as RuntimeEntry, Sink, Stamp},
};

const PREFIX: &str = "TopEmu diagnostic log";
const LEGACY_PREFIX: &str = "Tower of Power diagnostic log";
const MAX_BYTES: u64 = 20_000_000;
const FOOTER_BYTES: u64 = 1024;
const MAX_FILES: usize = 50;
/// Enough for the prefix and the library key of a log.
const HEAD_BYTES: u64 = 256;
const TRUNCATED: &str = "[Detail limit reached]\n";

#[derive(Clone)]
pub(crate) struct Log(Arc<Mutex<Writer>>);

#[derive(Clone, Copy)]
enum DetailMode {
    Header,
    Events,
    Resumed,
}

struct Writer {
    file: File,
    bytes: u64,
    detail_limit: u64,
    capped: bool,
    active: bool,
    redactor: Redactor,
    started: Instant,
    detail_mode: DetailMode,
    stamp: Stamp,
    summary: events::Summary,
    /// Since the last health line, and over the whole run.
    recent: FieldTimes,
    run: FieldTimes,
    band_changes: u64,
}

#[derive(Default)]
pub(crate) struct Redactor {
    paths: Vec<String>,
    account: Option<String>,
}

impl Redactor {
    pub(crate) fn home() -> Self {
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

    pub(crate) fn redact(&self, mut text: String) -> String {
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
        redact_ra_credentials(&text, &[])
    }
}

/// Redacts `RetroAchievements` passwords, API tokens, and auth headers from
/// diagnostic log text (ADR-0022 §3.2).
pub(crate) fn redact_ra_credentials(text: &str, known_secrets: &[&str]) -> String {
    const KEY_MARKERS: [&str; 10] = [
        "password=",
        "\"password\":\"",
        "\"password\": \"",
        "token=",
        "\"token\":\"",
        "\"token\": \"",
        "authorization:",
        "&p=",
        "&t=",
        "&y=",
    ];
    let mut out = text.to_owned();
    for secret in known_secrets {
        if !secret.is_empty() {
            out = out.replace(secret, "<redacted>");
        }
    }
    redact_assignments(&mut out);
    let mut cursor = 0;
    while cursor < out.len() {
        let lower = out[cursor..].to_ascii_lowercase();
        let next = KEY_MARKERS
            .iter()
            .filter_map(|marker| lower.find(marker).map(|offset| (offset, marker.len())))
            .min_by_key(|&(offset, _)| offset);
        let Some((offset, marker_len)) = next else {
            break;
        };
        let val_start = cursor + offset + marker_len;
        if val_start >= out.len() {
            break;
        }
        // Skip leading horizontal whitespace for `Authorization: Bearer ...`.
        let skip = out[val_start..]
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count();
        let val_start = val_start + skip;
        let val_len = out[val_start..]
            .find(|c: char| {
                matches!(c, '&' | '"' | '\'' | ',' | '}' | ')' | '\r' | '\n' | ';')
                    || (c.is_whitespace()
                        && !out[..val_start]
                            .to_ascii_lowercase()
                            .ends_with("authorization:")
                        && !out[..val_start]
                            .to_ascii_lowercase()
                            .ends_with("authorization: "))
            })
            .unwrap_or(out.len() - val_start);
        if val_len > 0 {
            let placeholder = "<redacted>";
            out.replace_range(val_start..val_start + val_len, placeholder);
            cursor = val_start + placeholder.len();
        } else {
            cursor = out[val_start..]
                .chars()
                .next()
                .map_or(out.len(), |c| val_start + c.len_utf8());
        }
    }
    out
}

/// Redacts the secrets of a line of the settings file, `token = "..."`. An
/// error quotes the line because it is damaged, so its quotes say nothing:
/// the rest of the line goes.
fn redact_assignments(text: &mut String) {
    const PLACEHOLDER: &str = "<redacted>";
    let space = [' ', '\t', '"', '\''];
    for key in ["password", "token"] {
        let mut at = 0;
        while let Some(found) = text[at..].to_ascii_lowercase().find(key) {
            at += found + key.len();
            let Some(value) = text[at..].trim_start_matches(space).strip_prefix('=') else {
                continue;
            };
            // `token=...` of an address ends at the next parameter instead.
            if text[at..].starts_with('=') && !value.starts_with(space) {
                continue;
            }
            let start = text.len() - value.trim_start_matches(space).len();
            let end = text[start..]
                .find(['\r', '\n'])
                .map_or(text.len(), |length| start + length);
            if start < end {
                text.replace_range(start..end, PLACEHOLDER);
                at = start + PLACEHOLDER.len();
            }
        }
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
        let text = self.redactor.redact(message.to_string());
        if matches!(self.detail_mode, DetailMode::Header) {
            self.write_detail(&text, TRUNCATED);
            return;
        }
        let ms = self.stamp.emulated_ms;
        let tenths = self.started.elapsed().as_millis() / 100;
        let prefix = format!(
            "[f {} | {:02}:{:02}.{:03} | +{:02}:{:02}.{}] ",
            self.stamp.field,
            ms / 60_000,
            ms / 1000 % 60,
            ms % 1000,
            tenths / 600,
            tenths / 10 % 60,
            tenths % 10,
        );
        let marker = format!("{prefix}{TRUNCATED}");
        for line in text.lines() {
            self.write_detail(&format!("{prefix}{line}"), &marker);
            if self.capped {
                break;
            }
        }
    }

    fn write_detail(&mut self, text: &str, marker: &str) {
        // Reserve enough for a later marker even if its timestamp grows.
        const MARKER_RESERVE: u64 = 128;
        let remaining = self.detail_limit - self.bytes;
        if text.len() as u64 + 1 + MARKER_RESERVE > remaining {
            if self.file.write_all(marker.as_bytes()).is_ok() {
                self.bytes += marker.len() as u64;
            }
            self.capped = true;
        } else if writeln!(self.file, "{text}").is_err() {
            self.capped = true;
        } else {
            self.bytes += text.len() as u64 + 1;
        }
    }

    fn field_time_summary(&self) -> String {
        let (slips, lost) = self.run.slips();
        let mut text = format!(
            "\nAudio band changes: {}\nPacer slips: {slips} ({:.0} ms lost)",
            self.band_changes,
            lost.as_secs_f64() * 1000.0
        );
        if !self.run.is_empty() {
            let _ = fmt::Write::write_fmt(
                &mut text,
                format_args!("\nField time p50/p99: {}", self.run),
            );
        }
        text
    }

    fn footer(&mut self, footer: fmt::Arguments<'_>) -> io::Result<()> {
        self.flush_events();
        self.active = false;
        self.file.set_len(self.bytes)?;
        self.file.seek(io::SeekFrom::Start(self.bytes))?;
        writeln!(self.file, "{footer}")
    }

    fn resume(&mut self) -> io::Result<()> {
        self.file.set_len(self.bytes)?;
        self.file.seek(io::SeekFrom::Start(self.bytes))?;
        self.active = true;
        self.detail_mode = DetailMode::Resumed;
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

    pub fn runtime_sink(&self) -> Sink {
        let log = self.clone();
        Box::new(move |stamp: Stamp, entry: RuntimeEntry| {
            log.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .runtime_entry(stamp, entry);
        })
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
            Event::SaveFailed(error) => self.detail(format_args!("Save failed: {error}")),
            Event::SaveDetached(notice) => self.detail(format_args!("Save detached: {notice:?}")),
            Event::ConsoleOff(off) => self.detail(format_args!("Console off: {off:?}")),
            Event::RewindCaptureFailed(error) => {
                self.detail(format_args!("Rewind capture failed: {error:?}"));
            }
            Event::InputFailed(error) => self.detail(format_args!("Input failed: {error:?}")),
            Event::HardwareFrameUnsupported => {
                self.detail(format_args!("Runtime stopped: unsupported hardware frame"));
            }
            Event::GuestDiagnostic(diagnostic) => {
                self.detail(format_args!("Guest diagnostic: {diagnostic:?}"));
            }
            Event::Renderer(drawn_by) => self.detail(format_args!("Renderer: {drawn_by:?}")),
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
    top_activity::report(Level::Warn, Area::App, message);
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
    top_runtime::set_diagnostic_log_sink(|message| {
        top_activity::report(Level::Info, Area::Runtime, format_args!("{message}"));
        copy_console(format_args!("{message}"));
    });
}

/// Launch requests and outcomes, appended beside the per-run logs while
/// "Save diagnostic logs" is on. A launch that fails before a game runs has
/// no run log of its own, so this file is where a report finds it. Its name
/// has no space, so run-log listing and pruning never take it.
pub(crate) const LAUNCH_LOG: &str = "launches.log";
const LAUNCH_LOG_PREVIOUS: &str = "launches.previous.log";
const LAUNCH_LOG_BYTES: u64 = 1_000_000;

/// Append one line to the launch log, the home folder redacted as in run
/// logs. Past `LAUNCH_LOG_BYTES` the file moves aside, keeping one previous.
pub(crate) fn launch_event(directory: &Path, message: fmt::Arguments<'_>) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let path = directory.join(LAUNCH_LOG);
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > LAUNCH_LOG_BYTES) {
        fs::rename(&path, directory.join(LAUNCH_LOG_PREVIOUS))?;
    }
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let text = Redactor::home().redact(format!("[{seconds}] {message}"));
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    writeln!(file, "{text}")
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

/// A log in the folder that can be opened without a download.
struct Entry {
    /// When it was started, and its number among those of that second.
    order: (u64, u32),
    path: PathBuf,
    key: Option<String>,
}

/// The logs of earlier games, oldest first. One that is only in the cloud is
/// left out: to read its first lines would be to download it.
fn entries(dir: &Path) -> Vec<Entry> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let (stem, seconds) = name.to_str()?.strip_suffix(".log")?.rsplit_once(' ')?;
            let seconds = seconds.parse().ok()?;
            let sequence = stem
                .strip_suffix(')')
                .and_then(|stem| stem.rsplit_once(" ("))
                .and_then(|(_, n)| n.parse().ok())
                .unwrap_or(1);
            let path = entry.path();
            let meta = entry.metadata().ok()?;
            if !meta.is_file() || is_cloud_only(&path, &meta) {
                return None;
            }
            let mut head = Vec::new();
            File::open(&path)
                .ok()?
                .take(HEAD_BYTES)
                .read_to_end(&mut head)
                .ok()?;
            let current = head
                .strip_prefix(PREFIX.as_bytes())
                .is_some_and(|rest| rest.starts_with(b"\n"));
            if !current && !head.starts_with(LEGACY_PREFIX.as_bytes()) {
                return None;
            }
            let key = head
                .split(|byte| *byte == b'\n')
                .nth(1)
                .and_then(|line| line.strip_prefix(b"Library key: v2:"))
                .and_then(|key| str::from_utf8(key).ok())
                .map(|key| key.trim_end_matches('\r').to_owned());
            Some(Entry {
                order: (seconds, sequence),
                path,
                key,
            })
        })
        .collect();
    entries.sort_unstable_by(|a, b| (a.order, &a.path).cmp(&(b.order, &b.path)));
    entries
}

/// The newest log of each game, by its library key. The oldest logs above
/// [`MAX_FILES`] are deleted, but never `current`. This opens every log, so
/// it is for a worker thread.
pub(crate) fn tidy(dir: &Path, current: Option<&Path>) -> HashMap<String, PathBuf> {
    let entries = entries(dir);
    let mut excess = entries.len().saturating_sub(MAX_FILES);
    let mut newest = HashMap::new();
    for Entry { path, key, .. } in entries {
        if excess > 0 && current != Some(&*path) && fs::remove_file(&path).is_ok() {
            excess -= 1;
        } else if let Some(key) = key {
            newest.insert(key, path);
        }
    }
    newest
}

#[derive(Default)]
pub(crate) struct Media {
    pub system: &'static str,
    pub execution_profile: Option<&'static str>,
    pub region: Option<String>,
    pub firmware: Vec<Firmware>,
    pub discs: Vec<Disc>,
    pub mld: Option<MldMedia>,
    pub is_disc_boot: bool,
}

#[derive(Clone, Default)]
pub(crate) struct MldMedia {
    manifest: Option<[u8; 32]>,
    set: Option<[u8; 32]>,
    sides: Vec<MldSide>,
}

#[derive(Clone)]
struct MldSide {
    identity: [u8; 32],
    vbi: [u8; 32],
    regions: top_content::mmi::VideoRegions,
    indexing: std::time::Duration,
}

impl MldMedia {
    pub fn from_set(media: Option<&top_content::mmi::MmiSet>) -> Self {
        let Some(media) = media else {
            return Self::default();
        };
        Self {
            manifest: Some(media.manifest.sha256),
            set: Some(media.identity()),
            sides: media
                .sides()
                .iter()
                .map(|side| MldSide {
                    identity: side.identity(),
                    vbi: side.vbi_table_hash(),
                    regions: side.video.regions(),
                    indexing: side.vbi_indexing_time(),
                })
                .collect(),
        }
    }

    fn write(&self, log: &Log) {
        let Some((manifest, set)) = self.manifest.zip(self.set) else {
            log.detail(format_args!("Mega LD media: empty tray"));
            return;
        };
        log.detail(format_args!(
            "Mega LD media validated | sides {} | set {} | manifest {}",
            self.sides.len(),
            hex(&set[..8]),
            hex(&manifest[..8]),
        ));
        for (number, side) in self.sides.iter().enumerate() {
            log.detail(format_args!(
                "  Side {}: {} lead-in / {} active / {} lead-out pictures | VBI index {:.2} ms | side {} | VBI {}",
                number + 1, side.regions.lead_in, side.regions.active, side.regions.lead_out,
                side.indexing.as_secs_f64() * 1000., hex(&side.identity[..8]), hex(&side.vbi[..8]),
            ));
        }
    }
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
    /// Tell the console window what the game is about to run with. Nothing is
    /// read or hashed for it.
    pub fn report(&self) {
        activity!(
            Info,
            Game,
            "System: {}{}{}",
            self.system,
            self.region
                .as_ref()
                .map_or_else(String::new, |region| format!(", {region}")),
            self.execution_profile
                .map_or_else(String::new, |profile| format!(", {profile} profile")),
        );
        for image in &self.firmware {
            match image {
                Firmware::Known(name, identity) => {
                    activity!(Info, Firmware, "Firmware: {name} ({identity})");
                }
                Firmware::File(name, path) => activity!(
                    Info,
                    Firmware,
                    "Firmware: {name}, from {}",
                    crate::launch::report::file_name(path)
                ),
            }
        }
        for (index, disc) in self.discs.iter().enumerate() {
            activity!(
                Info,
                Game,
                "Disc {}: {} sectors, {} tracks",
                index + 1,
                disc.lead_out,
                disc.tracks.len()
            );
        }
    }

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
                    let hash = images::open(path).and_then(|mut file| {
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
        if let Some(media) = &self.mld {
            media.write(log);
        } else if self.discs.is_empty() {
            log.detail(format_args!("Disc track layout: none"));
        } else {
            log.detail(format_args!("Disc track layout (absolute frames):"));
            for (i, disc) in self.discs.iter().enumerate() {
                disc.write(log, i + 1);
            }
        }
    }

    pub fn content_sha1(&self) -> Option<String> {
        self.content_sha1_bytes().map(|hash| hex(&hash))
    }

    pub fn content_sha1_bytes(&self) -> Option<[u8; 20]> {
        self.discs.first().and_then(|disc| disc.sha1)
    }
}

pub(crate) struct Run {
    timestamp: u64,
    started: Instant,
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
    audio_dropped: u64,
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
            started: Instant::now(),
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
                started: self.started,
                detail_mode: DetailMode::Header,
                stamp: Stamp::default(),
                summary: events::Summary::default(),
                recent: FieldTimes::default(),
                run: FieldTimes::default(),
                band_changes: 0,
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
            log.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .detail_mode = DetailMode::Events;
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
            if previous.save_failures > 0 && status.save_failures == 0 {
                log.detail(format_args!("Save recovered"));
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
            log.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .note_video(frame.width, frame.height, progressive);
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
        totals.audio_dropped += status
            .audio
            .dropped
            .saturating_sub(self.baseline.audio.dropped);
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
            let mut log = log
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let timing = log.field_time_summary();
            log.footer(format_args!(
                "\nRun summary ({outcome})\nLogged duration: {:.3} s\nAverage emulation speed: {average:.2}%\nAudio underruns: {}\nAudio frames dropped, queue full: {}\nDropped frames: {}\nDuplicated frames: {}{timing}",
                totals.logged_seconds, totals.underruns, totals.audio_dropped, totals.dropped, totals.duplicated,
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
            started: Instant::now(),
            detail_mode: DetailMode::Header,
            stamp: Stamp::default(),
            summary: events::Summary::default(),
            recent: FieldTimes::default(),
            run: FieldTimes::default(),
            band_changes: 0,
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
    fn diagnostic_ranges_audio_and_health_share_the_event_timeline() {
        use top_runtime::{
            AudioBand, AudioStatus,
            diagnostics::{DiagnosticEvent, Drive, Entry},
        };

        let dir = tempfile::tempdir().unwrap();
        let mut run = Run::new();
        let status = Status::default();
        let log = run
            .enable(dir.path(), "Synthetic", None, &status, |_| {})
            .unwrap();
        let emit = log.runtime_sink();
        let stamp = |field, emulated_ms| Stamp { field, emulated_ms };
        for (field, lba) in (1..=3).zip(2475..=2477) {
            emit(
                stamp(field, field * 17),
                Entry::Core(DiagnosticEvent::SectorRead {
                    drive: Drive::Cdd,
                    lba,
                }),
            );
        }
        emit(stamp(3, 51), Entry::AudioBand(AudioBand::PitchChanging));
        emit(stamp(4, 68), Entry::AudioBand(AudioBand::Recovering));
        emit(stamp(5, 85), Entry::AudioBand(AudioBand::PitchChanging));
        emit(
            stamp(6, 102),
            Entry::Health {
                speed: 0.975,
                p50: Some(std::time::Duration::from_millis(6)),
                p99: Some(std::time::Duration::from_millis(11)),
                audio: AudioStatus {
                    fill: 700,
                    target: 800,
                    capacity: 3200,
                    underruns: 2,
                    ..AudioStatus::default()
                },
                drive: None,
            },
        );
        run.finish(&status, "closed").unwrap();
        let log = fs::read_to_string(run.path.unwrap()).unwrap();
        assert_eq!(log.matches("CDC read LBA").count(), 1);
        assert!(log.contains("[f 6 | 00:00.102 | +"));
        assert!(log.contains("CDC read LBA 2475–2477 (3 sectors) in 0.03 s"));
        assert!(log.contains("Audio band: PitchChanging ×2 in"));
        assert!(log.contains("Health: speed 97.5% | frame p50/p99 6.00/11.00 ms | audio queue 700/3200 frames (target 800) | underruns 2"));
    }

    #[test]
    fn retention_keeps_fifty_newest_logs_and_preserves_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path();
        for stamp in 1..=MAX_FILES as u64 + 2 {
            let prefix = if stamp % 2 == 0 {
                PREFIX
            } else {
                LEGACY_PREFIX
            };
            fs::write(
                directory.join(format!("Game {stamp}.log")),
                format!("{prefix}\nLibrary key: v2:test\n"),
            )
            .unwrap();
        }
        let other = directory.join("Other 2.log");
        fs::write(&other, "personal file").unwrap();
        let current = directory.join(format!("Game {}.log", MAX_FILES + 2));
        let newest = tidy(directory, Some(&current));
        assert_eq!(newest["test"], current);
        assert_eq!(entries(directory).len(), MAX_FILES);
        assert!(!directory.join("Game 1.log").exists());
        assert!(!directory.join("Game 2.log").exists());
        assert!(directory.join("Game 3.log").exists());
        assert!(other.exists());
    }

    #[test]
    fn a_log_that_is_only_in_the_cloud_is_not_opened_or_deleted() {
        crate::desktop::use_test_cloud();
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join(crate::desktop::CLOUD_FOLDER);
        fs::create_dir(&cloud).unwrap();
        for stamp in 1..=MAX_FILES + 2 {
            fs::write(
                cloud.join(format!("Game {stamp}.log")),
                format!("{PREFIX}\nLibrary key: v2:test\n"),
            )
            .unwrap();
        }
        assert!(tidy(&cloud, None).is_empty());
        assert_eq!(fs::read_dir(&cloud).unwrap().count(), MAX_FILES + 2);
    }
}
