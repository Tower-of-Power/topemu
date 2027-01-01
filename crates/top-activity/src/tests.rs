// SPDX-License-Identifier: MPL-2.0
use super::*;

static LINES: Mutex<Vec<(ThreadId, String)>> = Mutex::new(Vec::new());

fn keep(level: Level, area: Area, message: fmt::Arguments<'_>) {
    LINES.lock().unwrap().push((
        thread::current().id(),
        format!("{} {} {message}", level.name(), area.name()),
    ));
}

/// The lines this thread wrote, with the times taken out.
fn lines() -> Vec<String> {
    let me = thread::current().id();
    let all = std::mem::take(&mut *LINES.lock().unwrap());
    let (mine, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|(thread, _)| *thread == me);
    LINES.lock().unwrap().extend(others);
    mine.into_iter()
        .map(|(_, line)| {
            line.trim_end_matches(" ms")
                .trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')
                .to_owned()
        })
        .collect()
}

#[test]
fn a_step_is_written_at_its_begin_and_its_end() {
    set_sink(keep);
    set_enabled(true);
    {
        let mut step = step!(Start, "Open {}", "one");
        drop(small_step!(Firmware, "Read a file"));
        step.next("Open two");
    }
    activity!(Warn, App, "Done {}", "here");
    assert_eq!(
        lines(),
        [
            "info start Open one ",
            "debug firmware Read a file: ",
            "info start Open one: ",
            "info start Open two ",
            "info start Open two: ",
            "warn app Done here",
        ]
    );
}

#[test]
fn a_panic_ends_the_step_and_says_so() {
    set_sink(keep);
    set_enabled(true);
    let me = thread::spawn(|| {
        let caught = std::panic::catch_unwind(|| {
            let _step = step!(Files, "Read it");
            panic!("injected");
        });
        assert!(caught.is_err());
        lines()
    });
    assert_eq!(
        me.join().unwrap(),
        [
            "info files Read it ",
            "error files Read it: stopped by a panic after ",
        ]
    );
}

#[test]
fn a_step_that_is_off_writes_nothing() {
    let mut step = Step::off();
    step.next("Something");
    assert!(step.0.is_none());
}

fn open(id: u64, thread: ThreadId, at: Instant) -> Open {
    Open {
        id,
        thread,
        area: Area::Start,
        name: format!("step {id}"),
        started: at,
        resumed: at,
        told: 0,
        progressed: at,
    }
}

fn names(lines: &[Waiting]) -> Vec<(&str, u64)> {
    lines
        .iter()
        .map(|line| (line.name.as_str(), line.time.as_secs()))
        .collect()
}

#[test]
fn a_long_step_is_written_about_at_growing_intervals() {
    let start = Instant::now();
    let mut steps = [open(1, thread::current().id(), start)];
    let told: Vec<_> = (1..=100)
        .filter(|&second| !waiting(&mut steps, start + Duration::from_secs(second)).is_empty())
        .collect();
    assert_eq!(told, [2, 5, 10, 20, 60, 90]);
}

#[test]
fn a_late_check_writes_one_line() {
    let start = Instant::now();
    let mut steps = [open(1, thread::current().id(), start)];
    let late = start + Duration::from_secs(15);
    assert_eq!(names(&waiting(&mut steps, late)), [("step 1", 15)]);
    assert!(waiting(&mut steps, late).is_empty());
}

#[test]
fn only_the_innermost_step_of_each_thread_is_waited_for() {
    let here = thread::current().id();
    let other = thread::spawn(|| thread::current().id()).join().unwrap();
    let start = Instant::now();
    let mut steps = [
        open(1, here, start),
        open(2, other, start),
        open(3, here, start),
    ];
    let lines = waiting(&mut steps, start + Duration::from_secs(3));
    assert_eq!(names(&lines), [("step 2", 3), ("step 3", 3)]);
}

#[test]
fn progress_is_written_once_a_second_and_replaces_the_waiting() {
    let here = thread::current().id();
    let other = thread::spawn(|| thread::current().id()).join().unwrap();
    let start = Instant::now();
    let mut steps = [open(1, here, start), open(2, other, start)];
    let told: Vec<_> = (1..=40)
        .map(|tenth| start + Duration::from_millis(tenth * 100))
        .filter_map(|now| advance(&mut steps, here, now))
        .map(|line| line.time.as_secs())
        .collect();
    assert_eq!(told, [1, 2, 3, 4]);
    let lines = waiting(&mut steps, start + Duration::from_secs(5));
    assert_eq!(names(&lines), [("step 2", 5)]);
}

#[test]
fn progress_outside_a_step_writes_nothing() {
    let other = thread::spawn(|| thread::current().id()).join().unwrap();
    let start = Instant::now();
    let late = start + Duration::from_secs(9);
    assert!(advance(&mut [open(1, other, start)], thread::current().id(), late).is_none());
}

#[test]
fn names_read_back() {
    for level in Level::ALL {
        assert_eq!(Level::from_name(level.name()), Some(level));
    }
    for area in Area::ALL {
        assert_eq!(Area::from_name(area.name()), Some(area));
    }
    assert!(Level::Debug < Level::Error);
}

#[test]
fn times_are_short() {
    assert_eq!(Took(Duration::from_micros(12_340)).to_string(), "12.3 ms");
    assert_eq!(Took(Duration::from_millis(2_414)).to_string(), "2.41 s");
}

#[test]
fn a_window_that_stops_is_written_about_at_growing_intervals() {
    let (me, began) = (thread::current().id(), Instant::now());
    let mut beat = Beat {
        thread: me,
        at: began,
        told: 0,
    };
    let mut after = |open: &[Open], seconds| {
        silent(Some(&mut beat), open, began + Duration::from_secs(seconds))
            .map(|time| time.as_secs())
    };
    assert_eq!(after(&[], 1), None);
    assert_eq!(after(&[], 2), Some(2));
    assert_eq!(after(&[], 3), None);
    // A step on the same thread tells more than the silence does.
    assert_eq!(after(&[open(1, me, began)], 6), None);
    assert_eq!(after(&[], 7), Some(7));
    assert_eq!(after(&[], 9), None);
    assert_eq!(silent(None, &[], began), None);
}

#[test]
fn an_address_shows_neither_a_query_nor_a_login() {
    for (url, shown) in [
        (
            "https://example.org/a/b.png?u=someone&t=secret",
            "https://example.org/a/b.png",
        ),
        (
            "https://someone:secret@example.org/a@b",
            "https://example.org/a@b",
        ),
        ("https://someone:secret@example.org", "https://example.org"),
        ("https://example.org/#secret", "https://example.org/"),
        ("someone:secret@example.org", "example.org"),
        ("", ""),
    ] {
        assert_eq!(Address(url).to_string(), shown);
    }
}
