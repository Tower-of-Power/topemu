// SPDX-License-Identifier: MPL-2.0
//! The console window: its own process (see `crate::console`). It reads what
//! the program writes, shows it, and closes when the program ends well. It
//! touches neither the settings nor the data folder of the program.
use std::{
    collections::VecDeque,
    fs,
    io::{self, BufReader, IsTerminal as _},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use top_activity::{Area, Level};
use top_i18n::t;
use top_ui::console_log::{ConsoleLog, Ending, Line};

use super::{Vsync, settings_ui::interface_locale};
use crate::{console::wire, diagnostic_log::Redactor};

/// Messages read ahead of the window. The pipe holds back the rest.
const ROOM: usize = 4096;
/// New lines are drawn together, this far apart.
const LINES_APART: Duration = Duration::from_millis(50);
const SHORTEST: Duration = Duration::from_millis(16);
const LONGEST: Duration = Duration::from_secs(1);

enum Message {
    Record(wire::Record),
    /// The program is gone.
    Closed,
    /// The Save dialog ended; `None` was a cancel.
    Saved(io::Result<Option<PathBuf>>),
}

#[derive(Default)]
struct Waiting {
    messages: VecDeque<Message>,
    /// Wakes the window's loop.
    wake: Option<Box<dyn Fn() + Send>>,
}

/// From the reader of the pipe to the window.
#[derive(Default)]
struct Inbox {
    waiting: Mutex<Waiting>,
    taken: Condvar,
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(mut waiting: MutexGuard<'_, Waiting>, message: Message) {
        waiting.messages.push_back(message);
        if waiting.messages.len() == 1
            && let Some(wake) = &waiting.wake
        {
            wake();
        }
    }

    /// Add a message, once there is room for it.
    fn put(&self, message: Message) {
        let waiting = self
            .taken
            .wait_while(self.lock(), |waiting| waiting.messages.len() >= ROOM)
            .unwrap_or_else(PoisonError::into_inner);
        Self::add(waiting, message);
    }

    /// Add a message from a thread that must not wait.
    fn put_now(&self, message: Message) {
        Self::add(self.lock(), message);
    }

    fn take(&self) -> VecDeque<Message> {
        let messages = std::mem::take(&mut self.lock().messages);
        self.taken.notify_one();
        messages
    }
}

/// What the messages of one turn ask of the window.
#[derive(Default)]
struct Turn {
    close: bool,
    language: Option<String>,
}

fn receive(log: &mut ConsoleLog, messages: VecDeque<Message>, redactor: &Redactor) -> Turn {
    let mut turn = Turn::default();
    for message in messages {
        match message {
            Message::Record(wire::Record::Line {
                ms,
                level,
                area,
                text,
            }) => log.push(&Line {
                ms,
                level: Level::from_name(&level).unwrap_or(Level::Info),
                area: Area::from_name(&area).unwrap_or(Area::App),
                text,
            }),
            Message::Record(wire::Record::Dropped { count }) => log.dropped(count),
            Message::Record(wire::Record::Language { setting }) => turn.language = Some(setting),
            Message::Record(wire::Record::End { error: None }) => turn.close = true,
            Message::Record(wire::Record::End { error: Some(error) }) => {
                log.end(Ending::Failed(error));
            }
            Message::Closed => log.end(Ending::Lost),
            Message::Saved(Ok(None)) => {}
            Message::Saved(Ok(Some(path))) => {
                log.saved(Ok(redactor.redact(path.display().to_string())));
            }
            Message::Saved(Err(error)) => log.saved(Err(error.to_string())),
        }
    }
    turn
}

/// Show what the program writes to this process, until one of them ends.
pub(crate) fn run() -> io::Result<()> {
    if io::stdin().is_terminal() {
        return Err(io::Error::other(
            "TopEmu opens its console window itself; use --console",
        ));
    }
    let inbox = Arc::new(Inbox::default());
    let reader = Arc::clone(&inbox);
    thread::Builder::new()
        .name("console-reader".into())
        .spawn(move || {
            // An unreadable pipe is as good as a closed one.
            let _ = wire::read(BufReader::new(io::stdin()), |record| {
                reader.put(Message::Record(record));
            });
            reader.put(Message::Closed);
        })?;
    show(&inbox)
}

#[allow(clippy::too_many_lines)] // The window and its loop.
fn show(inbox: &Arc<Inbox>) -> io::Result<()> {
    top_platform_sdl::stay_in_background();
    let sdl = top_platform_sdl::init()?;
    #[cfg(target_os = "macos")]
    top_platform_sdl::become_accessory();
    let video = sdl.video().map_err(io::Error::other)?;
    let mut locale = interface_locale("");
    let title = top_i18n::with_locale(&locale, || t!("console-title"));
    let window = top_platform_sdl::create_side_window(&video, &title, [1000, 600])?;
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let window = super::window_icon::set(window);
    let mut platform = top_platform_sdl::SdlPlatform::without_controllers(
        &sdl,
        top_platform_sdl::DesktopAccessibility::default(),
    )?;
    let mut backend = super::SdlBackend::default();
    backend.attach_window(super::create_canvas(&window, None)?);
    let mut presenter = super::Presenter::new(backend);
    let mut bridge = top_ui::UiBridge::default();
    bridge.set_font_fallbacks(super::fonts::system_cjk());
    bridge.set_locale(locale.clone());
    inbox.lock().wake = Some(Box::new(top_platform_sdl::repaint_waker(&sdl)?));

    let redactor = Redactor::home();
    let mut log = ConsoleLog::default();
    let started = Instant::now();
    // When the window was drawn last, and when it has to be again.
    let mut drawn = started;
    let mut redraw = started;
    let mut surface = None;
    let mut fresh = false;
    loop {
        let events = platform.pump(&window, &bridge, None, true);
        if events.quit {
            return Ok(());
        }
        for event in events.render {
            super::recover_renderer(&window, &mut presenter.backend, event, None)?;
            redraw = Instant::now();
        }
        let messages = inbox.take();
        fresh |= !messages.is_empty();
        let turn = receive(&mut log, messages, &redactor);
        if turn.close {
            return Ok(());
        }
        if let Some(setting) = turn.language {
            locale = interface_locale(&setting);
            bridge.set_locale(locale.clone());
            let title = top_i18n::with_locale(&locale, || t!("console-title"));
            let _ = window.set_title(&title);
        }

        let input = super::ui_input(&window, started.elapsed().as_secs_f64());
        if window.is_minimized() || input.size.contains(&0) {
            platform.wait_event(LINES_APART);
            continue;
        }
        let now = Instant::now();
        let changed = (input.size, input.focused);
        let due = if fresh {
            redraw.min(drawn + LINES_APART)
        } else {
            redraw
        };
        if events.ui.is_empty() && surface == Some(changed) && now < due {
            platform.wait_event(due - now);
            continue;
        }
        surface = Some(changed);
        fresh = false;
        drawn = now;

        let mut save = None;
        let mut frame = bridge.run(input, events.ui, |ui| {
            if let Some(text) = log.show(ui) {
                save = Some(text);
            }
        });
        redraw = now + frame.repaint_after.clamp(SHORTEST, LONGEST);
        frame.clipboard = frame.clipboard.take().map(|text| redactor.redact(text));
        if let Err(error) = platform.apply_frame(&window, &mut frame) {
            log.saved(Err(error.to_string()));
        }
        presenter
            .draw(input.size, None, frame, Vsync::Off, None, None)
            .map_err(|error| io::Error::other(format!("Console window: {error:?}")))?;
        if let Some(text) = save
            && let Err(error) = save_as(&window, redactor.redact(text), inbox)
        {
            log.saved(Err(error.to_string()));
        }
    }
}

/// Ask where to save `text`, and write it there.
fn save_as(window: &super::Window, text: String, inbox: &Arc<Inbox>) -> io::Result<()> {
    let name = top_platform_sdl::screenshot_timestamp().map_or_else(
        |_| "topemu-console.txt".to_owned(),
        |time| format!("topemu-console-{time}.txt"),
    );
    let inbox = Arc::clone(inbox);
    top_platform_sdl::choose_export(window, &name, "txt", move |chosen| {
        inbox.put_now(Message::Saved(chosen.and_then(|path| {
            if let Some(path) = &path {
                fs::write(path, text)?;
            }
            Ok(path)
        })));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Message {
        Message::Record(wire::Record::Line {
            ms: 5,
            level: "warn".into(),
            area: "audio".into(),
            text: text.into(),
        })
    }

    fn end(error: Option<&str>) -> Message {
        Message::Record(wire::Record::End {
            error: error.map(str::to_owned),
        })
    }

    fn turn(log: &mut ConsoleLog, messages: impl Into<VecDeque<Message>>) -> Turn {
        receive(log, messages.into(), &Redactor::default())
    }

    #[test]
    fn a_normal_end_closes_the_window() {
        let mut log = ConsoleLog::default();
        assert!(!turn(&mut log, [line("one")]).close);
        assert!(turn(&mut log, [line("two"), end(None), Message::Closed]).close);
    }

    #[test]
    fn an_error_or_a_crash_keeps_it_open_and_says_why() {
        let mut log = ConsoleLog::default();
        let after = turn(
            &mut log,
            [line("one"), end(Some("No video")), Message::Closed],
        );
        assert!(!after.close);
        // The end of the pipe does not replace the reason.
        assert_eq!(log.ending(), Some(&Ending::Failed("No video".into())));

        let mut log = ConsoleLog::default();
        assert!(!turn(&mut log, [line("one"), Message::Closed]).close);
        assert_eq!(log.ending(), Some(&Ending::Lost));
    }

    /// Copy and Save redact the text of the log once more, whatever came
    /// through the pipe.
    #[test]
    fn copied_and_saved_text_carries_no_credentials() {
        let mut log = ConsoleLog::default();
        let quoted = "7 | token = \"dummysecret\"\n  |  ^";
        turn(&mut log, [line(quoted), end(Some(quoted))]);
        let text = Redactor::default().redact(log.text());
        assert!(!text.contains("dummysecret"), "{text}");
        assert_eq!(text.matches("token = \"<redacted>").count(), 2, "{text}");
    }

    #[test]
    fn lines_language_and_names_arrive() {
        let mut log = ConsoleLog::default();
        let unknown = Message::Record(wire::Record::Line {
            ms: 6,
            level: "new".into(),
            area: "new".into(),
            text: "two".into(),
        });
        let language = Message::Record(wire::Record::Language {
            setting: "ja".into(),
        });
        let after = turn(&mut log, [line("one"), unknown, language]);
        assert_eq!(after.language.as_deref(), Some("ja"));
        let text = log.text();
        assert!(text.contains("WARN  audio     one"), "{text}");
        assert!(text.contains("INFO  app       two"), "{text}");
    }

    #[test]
    fn a_full_inbox_holds_the_reader_back_and_loses_nothing() {
        let inbox = Arc::new(Inbox::default());
        let reader = Arc::clone(&inbox);
        let count = ROOM + 100;
        let thread = thread::spawn(move || {
            for _ in 0..count {
                reader.put(line("one"));
            }
        });
        let mut taken = 0;
        while taken < count {
            let messages = inbox.take();
            assert!(messages.len() <= ROOM);
            taken += messages.len();
            thread::yield_now();
        }
        thread.join().unwrap();
        assert_eq!(taken, count);
    }
}
