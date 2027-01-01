// SPDX-License-Identifier: MPL-2.0
//! The console window, seen from the program it reports on.
//!
//! The window is a second process: this executable, started with
//! [`WINDOW_OPTION`], which reads [`wire::Record`]s from its standard input
//! (`desktop/console_window.rs`). It therefore goes on answering while the
//! program hangs, and stays open after the program crashes.
//!
//! The lines come from `top_activity`. Whoever reports one never waits: it
//! goes into a bounded queue that a thread writes to the pipe, and a line
//! that finds the queue full is counted and left out. Nothing here belongs
//! to emulation, and the modes without a window never start it.
mod preference;
#[cfg(test)]
mod tests;
pub(crate) mod wire;

use std::{
    env,
    ffi::OsString,
    fmt,
    io::{self, BufWriter, Write},
    panic,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, Once, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use top_activity::{Area, Level, activity};

pub(crate) use self::preference::wanted;
use self::wire::Record;

/// Starts the window process. Internal: the program passes it to itself.
const WINDOW_OPTION: &str = "--console-window";
/// Lines waiting for the window, at most.
const QUEUE: usize = 8192;
/// Records written before the count of the lines left out is, at most.
const BATCH: usize = 1024;
/// The longest line, in bytes.
const MAX_LINE: usize = 8 * 1024;
/// Errors kept beside a full queue, at most.
const KEPT_ERRORS: usize = 16;
/// How long the end of the program waits for the last lines to leave.
const END_WAIT: Duration = Duration::from_millis(500);
/// How long a panic waits for them.
const PANIC_WAIT: Duration = Duration::from_millis(200);

enum Item {
    Record(Record),
    /// Answered once everything before it is in the pipe.
    Flush(SyncSender<()>),
    /// Makes an idle writer look for the end.
    Wake,
}

/// The end of the program. It has its own place: a full queue must not lose
/// it, or the window would take a normal end for a crash.
struct End {
    error: Option<String>,
    /// Answered once the end is in the pipe.
    done: SyncSender<()>,
}

/// What the senders and the writer have beside the queue.
#[derive(Default)]
struct Shared {
    /// Lines left out and not yet told.
    dropped: AtomicU64,
    /// Errors that found the queue full, such as the reason of a panic.
    errors: Mutex<Vec<Record>>,
    /// The language setting, until it is told. Only the last one counts.
    language: Mutex<Option<String>>,
    end: Mutex<Option<End>>,
    /// The window, until the writer is done with it.
    window: Mutex<Option<Child>>,
    /// The window was closed from here, by force.
    stopped: AtomicBool,
}

impl Shared {
    /// Close a window that does not read.
    fn stop_window(&self) {
        if let Some(window) = &mut *lock(&self.window) {
            self.stopped.store(true, Ordering::Relaxed);
            let _ = window.kill();
        }
    }
}

#[derive(Clone)]
struct Feed {
    items: SyncSender<Item>,
    shared: Arc<Shared>,
}

impl Feed {
    fn new(queue: usize, window: Option<Child>) -> (Self, Receiver<Item>) {
        let (items, receiver) = sync_channel(queue);
        let shared = Arc::new(Shared {
            window: Mutex::new(window),
            ..Shared::default()
        });
        (Self { items, shared }, receiver)
    }

    /// Never waits: a full queue counts the record instead.
    fn send(&self, record: Record) {
        if let Err(TrySendError::Full(_)) = self.items.try_send(Item::Record(record)) {
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Like `send`, but a full queue does not lose the record, unless there
    /// are many of them.
    fn send_error(&self, record: Record) {
        if let Err(TrySendError::Full(Item::Record(record))) =
            self.items.try_send(Item::Record(record))
        {
            let mut errors = lock(&self.shared.errors);
            if errors.len() < KEPT_ERRORS {
                errors.push(record);
            } else {
                self.shared.dropped.fetch_add(1, Ordering::Relaxed);
            }
            drop(errors);
            // The writer may have emptied the queue since. A queue that is
            // still full needs no waking: its writer looks after every batch.
            let _ = self.items.try_send(Item::Wake);
        }
    }

    /// Never waits, and a full queue does not lose it.
    fn set_language(&self, setting: &str) {
        *lock(&self.shared.language) = Some(setting.to_owned());
        // A full queue needs no waking: its writer looks after every batch.
        let _ = self.items.try_send(Item::Wake);
    }

    /// Wait at most `limit` for what was sent to be in the pipe.
    fn flush(&self, limit: Duration) {
        let deadline = Instant::now() + limit;
        let (done, answer) = sync_channel(1);
        let mut item = Item::Flush(done);
        loop {
            match self.items.try_send(item) {
                Ok(()) => break,
                Err(TrySendError::Disconnected(_)) => return,
                Err(TrySendError::Full(back)) => item = back,
            }
            if Instant::now() >= deadline {
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
        let _ = answer.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    }

    /// Tell the window that the program ends, and wait at most `limit` for
    /// that to be in the pipe. A window that has not read until then is
    /// closed, unless there is an error to read.
    fn end(&self, error: Option<String>, limit: Duration) {
        let failed = error.is_some();
        let error = error.map(line_text);
        let (done, answer) = sync_channel(1);
        *lock(&self.shared.end) = Some(End { error, done });
        // A full queue needs no waking: its writer looks after every batch.
        if let Err(TrySendError::Disconnected(_)) = self.items.try_send(Item::Wake) {
            return;
        }
        if answer.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) && !failed {
            self.shared.stop_window();
        }
    }
}

static FEED: Mutex<Option<Feed>> = Mutex::new(None);
/// The language setting the program last told, for a window opened later.
static LANGUAGE: Mutex<Option<String>> = Mutex::new(None);
static STARTED: OnceLock<Instant> = OnceLock::new();

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this process is the window.
pub(crate) fn is_window(args: &[OsString]) -> bool {
    matches!(args, [option] if option == WINDOW_OPTION)
}

/// Take `--console` and `--no-console` out of the arguments of a mode with a
/// window. They overrule the preference for this run; the last one counts.
pub(crate) fn take_option(args: &[OsString]) -> (Vec<OsString>, Option<bool>) {
    let mut choice = None;
    let mut rest = args.to_vec();
    rest.retain(|arg| {
        let option = match arg.to_str() {
            Some("--console") => Some(true),
            Some("--no-console") => Some(false),
            _ => None,
        };
        choice = option.or(choice);
        option.is_none()
    });
    (rest, choice)
}

/// Open the window before anything else happens, if it is wanted. Only the
/// modes with a window call this.
pub(crate) fn start(choice: Option<bool>) {
    STARTED.get_or_init(Instant::now);
    if choice.unwrap_or_else(wanted) {
        open();
    }
}

/// Save whether the window opens, and open or close it now.
pub(crate) fn set_wanted(enabled: bool) -> io::Result<()> {
    if enabled {
        open();
    } else {
        finish(None);
    }
    preference::save(enabled)
}

/// The labels of the window follow the language of the program.
pub(crate) fn set_language(setting: &str) {
    *lock(&LANGUAGE) = Some(setting.to_owned());
    if let Some(feed) = &*lock(&FEED) {
        feed.set_language(setting);
    }
}

/// The program ends, or the window was turned off. It closes, unless there
/// is an error to read. Does nothing without a window.
pub(crate) fn finish(error: Option<String>) {
    let feed = lock(&FEED).take();
    if let Some(feed) = feed {
        top_activity::set_enabled(false);
        feed.end(error, END_WAIT);
    }
}

fn open() {
    if cfg!(test) || lock(&FEED).is_some() {
        return;
    }
    STARTED.get_or_init(Instant::now);
    // Without the window the program works as before.
    if let Err(error) = open_window() {
        crate::diagnostic_log::stderr!("topemu: could not open the console window: {error}");
    }
}

fn open_window() -> io::Result<()> {
    let window = Command::new(env::current_exe()?)
        .arg(WINDOW_OPTION)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let (feed, items) = Feed::new(QUEUE, Some(window));
    let shared = Arc::clone(&feed.shared);
    thread::Builder::new()
        .name("console-writer".into())
        .spawn(move || {
            if feed_window(items, &shared).is_err() {
                forget(&shared);
            }
        })?;
    if let Some(setting) = &*lock(&LANGUAGE) {
        feed.set_language(setting);
    }
    *lock(&FEED) = Some(feed);

    top_activity::set_sink(sink);
    top_activity::set_enabled(true);
    top_activity::watch();
    report_panics();
    activity!(
        Info,
        Start,
        "{} on {} {}",
        env!("TOP_APP_VERSION"),
        env::consts::OS,
        env::consts::ARCH
    );
    Ok(())
}

/// Where the lines of `top_activity` go.
fn sink(level: Level, area: Area, message: fmt::Arguments<'_>) {
    let text = line_text(message.to_string());
    let ms = STARTED
        .get()
        .map_or(0, |started| started.elapsed().as_millis());
    let record = Record::line(u64::try_from(ms).unwrap_or(u64::MAX), level, area, text);
    if let Some(feed) = &*lock(&FEED) {
        if level == Level::Error {
            feed.send_error(record);
        } else {
            feed.send(record);
        }
    }
}

/// A line without secrets and of a bounded length.
fn line_text(mut text: String) -> String {
    if text.len() > MAX_LINE {
        text.truncate(text.floor_char_boundary(MAX_LINE));
        text.push_str(" [...]");
    }
    crate::diagnostic_log::redact_ra_credentials(&text, &[])
}

/// The window of this feed was closed: nobody reads the lines any more. A
/// window opened since then keeps its feed.
fn forget(shared: &Arc<Shared>) {
    let mut feed = lock(&FEED);
    if feed
        .as_ref()
        .is_some_and(|feed| Arc::ptr_eq(&feed.shared, shared))
    {
        top_activity::set_enabled(false);
        *feed = None;
    }
}

/// Write the queue to the window, then wait for the window to close. An
/// error says that it closed before the program was done with it.
fn feed_window(items: Receiver<Item>, shared: &Shared) -> io::Result<()> {
    let pipe = lock(&shared.window)
        .as_mut()
        .and_then(|window| window.stdin.take());
    let written = pipe.map_or(Ok(()), |pipe| write_items(&items, shared, pipe));
    // Whoever waits for an answer learns that none will come.
    drop(items);
    lock(&shared.end).take();
    // From here on nobody stops it: it closes by itself.
    let window = lock(&shared.window).take();
    if let Some(mut window) = window
        && let Ok(status) = window.wait()
        && !status.success()
        && !shared.stopped.load(Ordering::Relaxed)
    {
        crate::diagnostic_log::stderr!("topemu: the console window failed ({status})");
    }
    written
}

/// Write records until the program ends or every sender is gone.
fn write_items(items: &Receiver<Item>, shared: &Shared, pipe: impl Write) -> io::Result<()> {
    let mut out = BufWriter::new(pipe);
    while let Ok(first) = items.recv() {
        write_batch(
            &mut out,
            std::iter::once(first).chain(items.try_iter().take(BATCH)),
            shared,
        )?;
        let end = lock(&shared.end).take();
        if let Some(End { error, done }) = end {
            // The last lines, but not a long queue: the time is short.
            write_batch(&mut out, items.try_iter().take(BATCH), shared)?;
            let left = items
                .try_iter()
                .filter(|item| matches!(item, Item::Record(_)))
                .count();
            write_dropped(&mut out, left as u64)?;
            wire::write(&mut out, &Record::End { error })?;
            out.flush()?;
            let _ = done.try_send(());
            return Ok(());
        }
    }
    Ok(())
}

fn write_batch(
    out: &mut impl Write,
    items: impl Iterator<Item = Item>,
    shared: &Shared,
) -> io::Result<()> {
    let mut flushed = Vec::new();
    for item in items {
        match item {
            Item::Record(record) => wire::write(out, &record)?,
            Item::Flush(done) => flushed.push(done),
            Item::Wake => {}
        }
    }
    // A sender must not wait for a window that does not read.
    let errors = std::mem::take(&mut *lock(&shared.errors));
    for record in errors {
        wire::write(out, &record)?;
    }
    let language = lock(&shared.language).take();
    if let Some(setting) = language {
        wire::write(out, &Record::Language { setting })?;
    }
    write_dropped(out, shared.dropped.swap(0, Ordering::Relaxed))?;
    out.flush()?;
    for done in flushed {
        let _ = done.try_send(());
    }
    Ok(())
}

fn write_dropped(out: &mut impl Write, count: u64) -> io::Result<()> {
    if count == 0 {
        return Ok(());
    }
    wire::write(out, &Record::Dropped { count })
}

/// Write a panic to the window too, before the process can end of it.
fn report_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            activity!(Error, App, "{info}");
            let feed = lock(&FEED).clone();
            if let Some(feed) = feed {
                feed.flush(PANIC_WAIT);
            }
            previous(info);
        }));
    });
}
