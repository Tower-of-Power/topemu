// SPDX-License-Identifier: MPL-2.0
use top_runtime::performance::recording::{Field, Frame, Recorder, Row, Sample};
use top_runtime::{CaptureKind, RewindActivity};

#[test]
fn recording_round_trips_through_linux_cli() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Performance/synthetic-123.topperf.jsonl");
    let recorder = Recorder::start(
        path.clone(),
        || serde_json::json!({"title": "synthetic", "rom_sha256": "0".repeat(64)}),
    )
    .unwrap();
    for i in 0..20_u32 {
        recorder.sink.push(Row::Frame(Box::new(Frame {
            host_ns: u64::from(i) * 16_000_000,
            interval_ms: Some(if i == 10 { 90. } else { 16. }),
            emulation_ms: Some(3.),
            drawable_wait_ms: Some(8.),
            upload_encode_ms: 2.,
            submit_present_ms: 1.,
            audio_fill_samples: if i == 11 { 0 } else { 500 },
            underrun_events: u64::from(i == 11 || i == 13),
            speed_percent: 100.,
            ..Frame::default()
        })));
    }
    recorder.sink.push(Row::Sample(Sample {
        host_ns: 0,
        field: 0,
        wall_ms: vec![1., 2.],
        work: vec![12, 34],
        clock_read_ns: 0,
        unattributed_ms: 0.,
    }));
    assert_eq!(recorder.finish().unwrap(), path);
    let rows: Vec<Row> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(matches!(rows[0], Row::Header { version: 1, .. }));
    assert_eq!(
        rows.iter()
            .filter(|row| matches!(row, Row::Frame(_)))
            .count(),
        20
    );
    assert!(matches!(rows.last().unwrap(), Row::End { dropped_rows: 0 }));
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_top-perf"))
        .arg(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("20 presented frames, 1 sampled fields"),
        "{text}"
    );
    assert!(
        text.contains("interval_ms: p50=16.000 p95=16.000 p99=90.000 max=90.000"),
        "{text}"
    );
    assert!(text.contains("sample.stage[1].work: p50=34.000"));
    let worst = text.split("10 worst frames").nth(1).unwrap();
    assert!(worst.lines().nth(1).unwrap().starts_with("frame 10:"));
    let cluster = text.split("Underrun cluster frames 11..13").nth(1).unwrap();
    assert!(
        cluster.contains("frame 8:"),
        "includes three preceding frames"
    );
    assert!(cluster.contains("\"drawable_wait_ms\":8.0"));
    assert!(cluster.contains("\"underrun_events\":1"));
}

#[test]
fn cli_rejects_malformed_or_unsupported_recordings() {
    for data in [
        "",
        "{\"type\":\"header\",\"version\":2,\"metadata\":{}}\n",
        "bad\n",
    ] {
        let mut out = Vec::new();
        assert!(top_runtime::performance::recording::summarize(data.as_bytes(), &mut out).is_err());
    }
}

#[test]
fn sample_slowdown_normalizes_each_stages_work() {
    let mut recording = Vec::new();
    let mut write =
        |row| top_runtime::performance::recording::write_row(&mut recording, &row).unwrap();
    write(Row::Header {
        version: 1,
        metadata: serde_json::json!({}),
    });
    for (field, wall, work) in [
        (1, vec![1., 2., 9.], vec![10, 100, 0]),
        (2, vec![2., 4., 9.], vec![20, 200, 0]),
        (3, vec![3., 6., 9.], vec![10, 100, 0]),
        (4, vec![0.], vec![0]),
    ] {
        write(Row::Sample(Sample {
            host_ns: field * 1000,
            field,
            wall_ms: wall,
            work,
            clock_read_ns: 0,
            unattributed_ms: 0.,
        }));
    }
    write(Row::End { dropped_rows: 0 });
    let mut out = Vec::new();
    top_runtime::performance::recording::summarize(recording.as_slice(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("1 1000 3.000 1.000x"), "{text}");
    assert!(text.contains("2 2000 6.000 1.000x"), "{text}");
    assert!(text.contains("3 3000 9.000 3.000x"), "{text}");
    assert!(text.contains("4 4000 0.000 n/a"), "{text}");
}

#[test]
fn field_rows_split_the_rewind_captures_by_kind() {
    let mut recording = Vec::new();
    let mut write =
        |row| top_runtime::performance::recording::write_row(&mut recording, &row).unwrap();
    write(Row::Header {
        version: 1,
        metadata: serde_json::json!({}),
    });
    // The counts jump at field 9, as after lost rows. Its own kind decides.
    for (field, full, deltas, rewind_ms, captured) in [
        (1, 1, 0, 4., Some(CaptureKind::Full)),
        (2, 1, 1, 0.5, Some(CaptureKind::Delta)),
        (3, 1, 1, 9., None),
        (9, 2, 6, 0.5, Some(CaptureKind::Delta)),
    ] {
        write(Row::Field(Field {
            field,
            rewind_ms,
            captured,
            rewind: RewindActivity {
                full,
                deltas,
                skipped: 7,
                ..Default::default()
            },
            ..Field::default()
        }));
    }
    write(Row::End { dropped_rows: 0 });
    let mut out = Vec::new();
    top_runtime::performance::recording::summarize(recording.as_slice(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("field.rewind.delta.ms: p50=0.500 p95=0.500"),
        "{text}"
    );
    assert!(
        text.contains("field.rewind.full.ms: p50=4.000 p95=4.000"),
        "{text}"
    );
    assert!(text.contains("4 core fields\nRewind: 0 cuts"), "{text}");
    assert!(text.contains("busy 7,"), "{text}");
}

/// A frame row as recorded before input was traced.
const LEGACY_FRAME: &str = r#"{"type":"frame","host_ns":16000000,"interval_ms":16.0,"emulation_ms":3.0,"core_idle_ms":12.0,"drawable_wait_ms":null,"upload_encode_ms":2.0,"submit_present_ms":1.0,"frontend_ms":1.0,"frontend_sleep_ms":0.0,"audio_fill_samples":500,"underrun_events":0,"speed_percent":100.0,"audio_band":null,"pacing":null,"missed_deadlines":0,"timer_slips":0,"fast_forward":false,"rewind":false}"#;

#[test]
fn a_recording_without_input_latency_still_reads() {
    let data = format!(
        "{{\"type\":\"header\",\"version\":1,\"metadata\":{{}}}}\n{LEGACY_FRAME}\n{{\"type\":\"end\",\"dropped_rows\":0}}\n"
    );
    let mut out = Vec::new();
    top_runtime::performance::recording::summarize(data.as_bytes(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("1 presented frames"), "{text}");
    assert!(text.contains("Input latency: not recorded"), "{text}");
}

#[test]
fn input_latency_prints_its_sample_counts_and_percentiles() {
    use top_runtime::performance::latency::Latency;
    let mut recording = Vec::new();
    let mut write =
        |row| top_runtime::performance::recording::write_row(&mut recording, &row).unwrap();
    write(Row::Header {
        version: 1,
        metadata: serde_json::json!({}),
    });
    for change in 1..=4_u32 {
        let ms = f64::from(change);
        write(Row::Frame(Box::new(Frame {
            latency: Latency {
                input_publication: Some(u64::from(change) + 10),
                input_change: Some(u64::from(change)),
                dequeue_to_latch_ms: Some(ms),
                dequeue_to_return_ms: Some(ms + 16.),
                missed_latch: Some(change == 4),
                latch_to_submit_ms: Some(5.),
                ..Latency::default()
            },
            ..Frame::default()
        })));
    }
    // A new field without a change, then a redraw.
    write(Row::Frame(Box::new(Frame {
        latency: Latency {
            input_publication: Some(20),
            ..Latency::default()
        },
        ..Frame::default()
    })));
    write(Row::Frame(Box::default()));
    write(Row::End { dropped_rows: 0 });
    let mut out = Vec::new();
    top_runtime::performance::recording::summarize(recording.as_slice(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("Input latency: 4 control changes shown, 1 read before a latch that missed them; 5 pictures of a new field, 4 with a submit time"),
        "{text}"
    );
    assert!(
        text.contains("dequeue_to_latch_ms: p50=2.000 p95=4.000 p99=4.000 max=4.000"),
        "{text}"
    );
    assert!(text.contains("dequeue_to_return_ms: p50=18.000"), "{text}");
    assert!(!text.contains("input_change: p50"), "{text}");
}

#[test]
fn latency_cli_reconstructs_control_age_and_excludes_redraws() {
    use top_runtime::performance::latency::Latency;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.topperf.jsonl");
    let mut data = Vec::new();
    let mut write = |row| top_runtime::performance::recording::write_row(&mut data, &row).unwrap();
    write(Row::Header {
        version: 1,
        metadata: serde_json::json!({}),
    });
    // The first field was overwritten. Only its change survives, and
    // the picture that reached the swap sampled a later publication.
    write(Row::Frame(Box::new(Frame {
        host_ns: 80_000_000,
        present_submitted_ns: Some(65_000_000),
        latency: Latency {
            input_publication: Some(8),
            input_change: Some(2),
            change_dequeued_ns: Some(10_000_000),
            change_published_ns: Some(44_000_000),
            change_latched_ns: Some(48_000_000),
            input_published_ns: Some(60_000_000),
            field_latched_ns: Some(62_000_000),
            mailbox_posted_ns: Some(63_000_000),
            mailbox_taken_ns: Some(64_000_000),
            missed_latch: Some(true),
            missed_latches: Some(2),
            ..Latency::default()
        },
        ..Frame::default()
    })));
    write(Row::Frame(Box::new(Frame {
        host_ns: 90_000_000,
        present_submitted_ns: Some(85_000_000),
        ..Frame::default()
    })));
    write(Row::Frame(Box::new(Frame {
        host_ns: 100_000_000,
        latency: Latency {
            input_publication: Some(9),
            input_published_ns: Some(91_000_000),
            field_latched_ns: Some(92_000_000),
            ..Latency::default()
        },
        ..Frame::default()
    })));
    write(Row::End { dropped_rows: 3 });
    std::fs::write(&path, data).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_top-perf"))
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    for expected in [
        "Dropped rows: 3",
        "Missed eligible latches: 2 (n=1, 0 unavailable)",
        "Events pending during swap: unavailable",
        "2 pictures of a new field, 1 with a submit time",
        "publish_to_return_ms: p50=9.000 p95=20.000 p99=20.000 max=20.000 (n=2)",
        "dequeue_to_latch_ms: p50=38.000 p95=38.000 p99=38.000 max=38.000 (n=1)",
        "latch_to_submit_ms: p50=3.000 p95=3.000 p99=3.000 max=3.000 (n=1)",
        "dequeue_to_return_ms: p50=70.000 p95=70.000 p99=70.000 max=70.000 (n=1)",
        "post_to_take_ms: p50=1.000",
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    assert!(!text.contains("_ns: p50"), "{text}");
    assert!(!text.contains("input_publication: p50"), "{text}");
}
