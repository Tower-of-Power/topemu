// SPDX-License-Identifier: MPL-2.0
use super::*;

fn args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn line(text: &str) -> Record {
    Record::line(12, Level::Info, Area::App, text.into())
}

/// What the window would read from `bytes`.
fn records(bytes: &[u8]) -> Vec<Record> {
    let mut records = Vec::new();
    wire::read(bytes, |record| records.push(record)).unwrap();
    records
}

#[test]
fn records_survive_the_pipe() {
    let sent = [
        Record::line(
            1_234,
            Level::Warn,
            Area::Firmware,
            "Read \"a\nb\"\t\u{fc}".into(),
        ),
        Record::Dropped { count: 7 },
        Record::Language {
            setting: "pt-BR".into(),
        },
        Record::End { error: None },
        Record::End {
            error: Some("No video device".into()),
        },
    ];
    let mut bytes = Vec::new();
    for record in &sent {
        wire::write(&mut bytes, record).unwrap();
    }
    assert_eq!(bytes.split_inclusive(|&byte| byte == b'\n').count(), 5);
    assert_eq!(records(&bytes), sent);
}

#[test]
fn a_record_cut_short_is_skipped() {
    let mut bytes = b"not a record\n".to_vec();
    wire::write(&mut bytes, &line("whole")).unwrap();
    bytes.extend_from_slice(b"{\"line\":{\"ms\":1");
    assert_eq!(records(&bytes), [line("whole")]);
}

#[test]
fn a_full_queue_never_blocks_and_counts_what_it_leaves_out() {
    let (feed, items) = Feed::new(2, None);
    for text in ["one", "two", "three", "four"] {
        feed.send(line(text));
    }
    let shared = Arc::clone(&feed.shared);
    drop(feed);
    let mut bytes = Vec::new();
    write_items(&items, &shared, &mut bytes).unwrap();
    assert_eq!(
        records(&bytes),
        [line("one"), line("two"), Record::Dropped { count: 2 }]
    );
}

#[test]
fn a_full_queue_loses_neither_an_error_nor_the_language() {
    let (feed, items) = Feed::new(1, None);
    feed.send(line("one"));
    feed.send(line("two"));
    for number in 0..=KEPT_ERRORS {
        feed.send_error(line(&number.to_string()));
    }
    feed.set_language("ja");
    feed.set_language("de");
    let shared = Arc::clone(&feed.shared);
    drop(feed);
    let mut bytes = Vec::new();
    write_items(&items, &shared, &mut bytes).unwrap();
    let mut expected = vec![line("one")];
    expected.extend((0..KEPT_ERRORS).map(|number| line(&number.to_string())));
    expected.push(Record::Language {
        setting: "de".into(),
    });
    // The second line and the last error.
    expected.push(Record::Dropped { count: 2 });
    assert_eq!(records(&bytes), expected);
}

#[test]
fn a_window_that_does_not_read_holds_no_sender_back() {
    struct Pipe<'a>(&'a Shared, Vec<u8>);
    impl Write for Pipe<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            assert!(self.0.errors.try_lock().is_ok());
            assert!(self.0.language.try_lock().is_ok());
            self.1.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let shared = Shared::default();
    lock(&shared.errors).extend([line("one"), line("two")]);
    *lock(&shared.language) = Some("ja".into());
    let mut pipe = Pipe(&shared, Vec::new());
    write_batch(&mut pipe, std::iter::empty(), &shared).unwrap();
    assert_eq!(records(&pipe.1).len(), 3);
}

#[test]
fn the_language_reaches_an_idle_writer() {
    let (feed, items) = Feed::new(4, None);
    feed.set_language("ja");
    let shared = Arc::clone(&feed.shared);
    drop(feed);
    let mut bytes = Vec::new();
    write_items(&items, &shared, &mut bytes).unwrap();
    assert_eq!(
        records(&bytes),
        [Record::Language {
            setting: "ja".into()
        }]
    );
}

#[test]
fn the_end_waits_for_a_bounded_time() {
    // Nobody reads this queue.
    let (feed, _items) = Feed::new(1, None);
    feed.send(line("one"));
    let started = Instant::now();
    feed.end(None, Duration::from_millis(20));
    feed.flush(Duration::from_millis(20));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_closed_window_stops_the_feed() {
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (feed, items) = Feed::new(4, None);
    feed.send(line("one"));
    assert!(write_items(&items, &feed.shared, Closed).is_err());
    drop(items);
    // The program goes on, and this counts nothing as left out.
    feed.send(line("two"));
    feed.flush(Duration::from_secs(5));
    assert_eq!(feed.shared.dropped.load(Ordering::Relaxed), 0);
}

#[test]
fn a_full_queue_does_not_lose_the_end() {
    let (feed, items) = Feed::new(2, None);
    for text in ["one", "two", "three"] {
        feed.send(line(text));
    }
    // Nobody reads yet, so this gives up waiting, but not on the end.
    feed.end(None, Duration::from_millis(1));
    let mut bytes = Vec::new();
    write_items(&items, &feed.shared, &mut bytes).unwrap();
    assert_eq!(
        records(&bytes),
        [
            line("one"),
            line("two"),
            Record::Dropped { count: 1 },
            Record::End { error: None }
        ]
    );
}

#[test]
fn the_end_of_a_long_queue_leaves_lines_out_and_counts_them() {
    let (feed, items) = Feed::new(QUEUE, None);
    for _ in 0..QUEUE {
        feed.send(line("one"));
    }
    feed.end(None, Duration::from_millis(1));
    let mut bytes = Vec::new();
    write_items(&items, &feed.shared, &mut bytes).unwrap();
    let records = records(&bytes);
    // The first line, the rest of its batch, and one more batch.
    let written = 1 + 2 * BATCH;
    assert_eq!(records.len(), written + 2);
    assert_eq!(
        records[written..],
        [
            Record::Dropped {
                count: (QUEUE - written) as u64
            },
            Record::End { error: None }
        ]
    );
}

/// A process that stands in for the window.
#[cfg(unix)]
fn stand_in(script: &str) -> Child {
    Command::new("sh")
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

/// Feed `child` as the window.
#[cfg(unix)]
fn feed_to(child: Child, queue: usize) -> (Feed, thread::JoinHandle<io::Result<()>>) {
    let (feed, items) = Feed::new(queue, Some(child));
    let shared = Arc::clone(&feed.shared);
    let writer = thread::spawn(move || feed_window(items, &shared));
    (feed, writer)
}

/// Send lines until the pipe and the queue are full.
#[cfg(unix)]
fn fill(feed: &Feed) -> u64 {
    let long = "x".repeat(MAX_LINE);
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut sent = 0;
    while feed.shared.dropped.load(Ordering::Relaxed) < 100 {
        assert!(Instant::now() < deadline, "the pipe never filled");
        feed.send(line(&long));
        sent += 1;
        thread::sleep(Duration::from_millis(1));
    }
    sent
}

#[cfg(unix)]
#[test]
fn a_window_that_does_not_read_is_closed_at_a_normal_end() {
    let (feed, writer) = feed_to(stand_in("exec sleep 300"), 2);
    fill(&feed);
    let started = Instant::now();
    feed.end(None, Duration::from_millis(50));
    assert!(writer.join().unwrap().is_err());
    assert!(started.elapsed() < Duration::from_secs(60));
    assert!(feed.shared.stopped.load(Ordering::Relaxed));
}

#[cfg(unix)]
#[test]
fn an_error_waits_in_the_pipe_for_a_window_that_reads_late() {
    use std::io::Read as _;
    let mut child = stand_in("sleep 2; exec cat");
    let mut output = child.stdout.take().unwrap();
    let (feed, writer) = feed_to(child, 2);
    let sent = fill(&feed);
    feed.end(Some("It failed".into()), Duration::from_millis(50));
    assert!(!feed.shared.stopped.load(Ordering::Relaxed));
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes).unwrap();
    writer.join().unwrap().unwrap();
    let records = records(&bytes);
    assert_eq!(
        records.last(),
        Some(&Record::End {
            error: Some("It failed".into())
        })
    );
    let told: u64 = records
        .iter()
        .map(|record| match record {
            Record::Line { .. } => 1,
            Record::Dropped { count } => *count,
            _ => 0,
        })
        .sum();
    assert_eq!(told, sent);
}

#[cfg(unix)]
#[test]
fn the_window_process_gets_every_line_and_the_end() {
    use std::io::Read as _;
    let mut child = stand_in("cat");
    let mut output = child.stdout.take().unwrap();
    let (feed, writer) = feed_to(child, 8);
    feed.send(line("one"));
    feed.end(Some("It failed".into()), Duration::from_secs(20));
    drop(feed);
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes).unwrap();
    writer.join().unwrap().unwrap();
    assert_eq!(
        records(&bytes),
        [
            line("one"),
            Record::End {
                error: Some("It failed".into())
            }
        ]
    );
}

#[cfg(unix)]
#[test]
fn a_window_process_that_closes_first_ends_the_feed() {
    let child = stand_in("exit 0");
    let (feed, writer) = feed_to(child, 8);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !writer.is_finished() && Instant::now() < deadline {
        feed.send(line("Is anybody there?"));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(writer.is_finished());
    assert!(writer.join().unwrap().is_err());
}

#[test]
fn lines_are_bounded_and_carry_no_credentials() {
    assert_eq!(
        line_text("token=abc123 done".into()),
        "token=<redacted> done"
    );
    let long = line_text("\u{e9}".repeat(MAX_LINE));
    assert!(long.len() < MAX_LINE + 16);
    assert!(long.ends_with("\u{e9} [...]"));
}

/// An error about the settings file can quote the line with the token.
#[test]
fn the_error_at_the_end_carries_no_credentials() {
    for line in [
        r#"token = "dummysecret""#,
        r#"token = "dummysecret"#,
        "token = 'dummysecret'",
        "token = 'dummysecret\" dummysecret",
        "token\t  =   dummysecret",
        "token=\"dummysecret",
        "token= dummysecret",
        "\"token\" = \"dummysecret\"",
        "ra = { username = \"me\", Token = \"dummysecret\" }",
        "password = \"dummysecret",
    ] {
        let (feed, items) = Feed::new(4, None);
        let error = format!("TOML parse error\n  |\n7 | {line}\n  |  ^\nno such value");
        feed.end(Some(error), Duration::from_millis(1));
        let mut bytes = Vec::new();
        write_items(&items, &feed.shared, &mut bytes).unwrap();
        let records = records(&bytes);
        let [Record::End { error: Some(sent) }] = &records[..] else {
            panic!("no end for {line}");
        };
        assert!(!sent.contains("dummysecret"), "{sent}");
        // Only that line is touched.
        assert!(sent.starts_with("TOML parse error\n  |\n7 | "), "{sent}");
        assert!(sent.ends_with("\n  |  ^\nno such value"), "{sent}");
    }
}

#[test]
fn the_option_is_taken_out_and_the_last_one_counts() {
    assert_eq!(
        take_option(&args(&["--console", "game.md", "--no-console"])),
        (args(&["game.md"]), Some(false))
    );
    assert_eq!(
        take_option(&args(&["--no-console", "--console"])),
        (args(&[]), Some(true))
    );
    assert_eq!(
        take_option(&args(&["--living-room", "game.md"])),
        (args(&["--living-room", "game.md"]), None)
    );
}

#[test]
fn only_the_internal_option_alone_is_the_window() {
    assert!(is_window(&args(&["--console-window"])));
    assert!(!is_window(&args(&["--console"])));
    assert!(!is_window(&args(&["--console-window", "game.md"])));
    assert!(!is_window(&args(&[])));
}

/// The option belongs to the modes with a window: the others refuse it.
#[test]
fn modes_without_a_window_do_not_know_the_option() {
    for option in ["--console", "--no-console", "--console-window"] {
        assert!(crate::parse_desktop_args(&args(&[option])).is_err());
    }
    let (rest, _) = take_option(&args(&["--headless", "--console"]));
    assert!(crate::parse_desktop_args(&rest).is_err());
}

#[test]
fn the_preference_is_on_unless_the_file_says_off() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("new").join("console.toml");
    assert!(preference::read(&file));
    preference::write(&file, false).unwrap();
    assert!(!preference::read(&file));
    preference::write(&file, true).unwrap();
    assert!(preference::read(&file));
    std::fs::write(&file, "enabled = maybe").unwrap();
    assert!(preference::read(&file));
}
