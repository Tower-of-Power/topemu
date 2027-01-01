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
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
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
/// How long the end of the program waits for the last lines to leave.
const END_WAIT: Duration = Duration::from_millis(500);
/// How long a panic waits for them.
const PANIC_WAIT: Duration = Duration::from_millis(200);

enum Item {
    Record(Record),
    /// Answered once everything before it is in the pipe.
    Flush(SyncSender<()>),
}

#[derive(Clone)]
struct Feed {
    items: SyncSender<Item>,
    dropped: Arc<AtomicU64>,
}

impl Feed {
    fn new(queue: usize) -> (Self, Receiver<Item>) {
        let (items, receiver) = sync_channel(queue);
        let dropped = Arc::new(AtomicU64::new(0));
        (Self { items, dropped }, receiver)
    }

    /// Never waits: a full queue counts the record instead.
    fn send(&self, record: Record) {
        if let Err(TrySendError::Full(_)) = self.items.try_send(Item::Record(record)) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Put `item` in the queue, waiting for room until `deadline`.
    fn push_until(&self, mut item: Item, deadline: Instant) -> bool {
        loop {
            match self.items.try_send(item) {
                Ok(()) => return true,
                Err(TrySendError::Disconnected(_)) => return false,
                Err(TrySendError::Full(back)) => item = back,
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Wait at most `limit` for what was sent to be in the pipe.
    fn flush(&self, limit: Duration) {
        let deadline = Instant::now() + limit;
        let (done, answer) = sync_channel(1);
        if self.push_until(Item::Flush(done), deadline) {
            let _ = answer.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        }
    }

    fn end(&self, error: Option<String>, limit: Duration) {
        let end = Item::Record(Record::End { error });
        if self.push_until(end, Instant::now() + limit) {
            self.flush(limit);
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
        feed.send(Record::Language {
            setting: setting.to_owned(),
        });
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
    let child = Command::new(env::current_exe()?)
        .arg(WINDOW_OPTION)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let (feed, items) = Feed::new(QUEUE);
    let dropped = Arc::clone(&feed.dropped);
    thread::Builder::new()
        .name("console-writer".into())
        .spawn(move || {
            if feed_window(child, &items, &dropped).is_err() {
                forget(&dropped);
            }
        })?;
    if let Some(setting) = lock(&LANGUAGE).clone() {
        feed.send(Record::Language { setting });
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
        feed.send(record);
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

/// The window of the feed with this counter was closed: nobody reads the
/// lines any more. A window opened since then keeps its feed.
fn forget(dropped: &Arc<AtomicU64>) {
    let mut feed = lock(&FEED);
    if feed
        .as_ref()
        .is_some_and(|feed| Arc::ptr_eq(&feed.dropped, dropped))
    {
        top_activity::set_enabled(false);
        *feed = None;
    }
}

/// Write the queue to the window, then wait for the window to close. An
/// error says that it closed before the program was done with it.
fn feed_window(mut child: Child, items: &Receiver<Item>, dropped: &AtomicU64) -> io::Result<()> {
    let written = child
        .stdin
        .take()
        .map_or(Ok(()), |pipe| write_items(items, dropped, pipe));
    if let Ok(status) = child.wait()
        && !status.success()
    {
        crate::diagnostic_log::stderr!("topemu: the console window failed ({status})");
    }
    written
}

/// Write records until every sender is gone.
fn write_items(items: &Receiver<Item>, dropped: &AtomicU64, pipe: impl Write) -> io::Result<()> {
    let mut out = BufWriter::new(pipe);
    while let Ok(first) = items.recv() {
        let mut flushed = Vec::new();
        for item in std::iter::once(first).chain(items.try_iter().take(BATCH)) {
            match item {
                Item::Record(record) => wire::write(&mut out, &record)?,
                Item::Flush(done) => flushed.push(done),
            }
        }
        let count = dropped.swap(0, Ordering::Relaxed);
        if count != 0 {
            wire::write(&mut out, &Record::Dropped { count })?;
        }
        out.flush()?;
        for done in flushed {
            let _ = done.try_send(());
        }
    }
    Ok(())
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
