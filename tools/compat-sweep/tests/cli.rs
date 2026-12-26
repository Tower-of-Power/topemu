// SPDX-License-Identifier: MPL-2.0
use std::{
    env, fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

use serde_json::Value;
use sha1::{Digest, Sha1};
use sha2::Sha256;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = env::temp_dir().join(format!(
            "top-compat-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn cartridge(program: &[u8]) -> Vec<u8> {
    let mut image = vec![0; 0x8000];
    image[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0x00, 0x00, 0x00, 0x02, 0x00]);
    image[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    image[0x200..][..program.len()].copy_from_slice(program);
    image
}

fn z80_cartridge(region: u8, program: &[u8], nmi: &[u8]) -> Vec<u8> {
    let mut image = vec![0; 0x8000];
    image[..program.len()].copy_from_slice(program);
    image[0x66..][..nmi.len()].copy_from_slice(nmi);
    image[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
    image[0x7fff] = (region << 4) | 0x0c;
    image
}

// LD HL,$C001; INC (HL); JR back to INC. All PCs fit in the tight-loop window.
const WRAM_LOOP: &[u8] = &[0x21, 0x01, 0xc0, 0x34, 0x18, 0xfd];
const RETN: &[u8] = &[0xed, 0x45];

fn backdrop(gg: bool, colour: u8) -> Vec<u8> {
    let index = if gg { 0x20 } else { 0x10 };
    let mut program = vec![
        0x3e, index, 0xd3, 0xbf, 0x3e, 0xc0, 0xd3, 0xbf, 0x3e, colour, 0xd3, 0xbe,
    ];
    if gg {
        program.extend([0xaf, 0xd3, 0xbe]); // XOR A; OUT ($BE),A: high byte of GG colour.
        program.extend([0x3e, 0x04, 0xd3, 0xbf, 0x3e, 0x80, 0xd3, 0xbf]); // Enable Mode 4.
    }
    program
}

fn cli(args: &[&str], paths: &[&Path]) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_compat-sweep"))
        .args(args)
        .args(paths)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

fn run(output: &Path, image: &Path, args: &[&str]) {
    let mut flags = vec![
        "run",
        "--fields",
        "6",
        "--black-fields",
        "3",
        "--stuck-fields",
        "3",
    ];
    flags.extend_from_slice(args);
    flags.push("--output");
    cli(&flags, &[output, Path::new("--"), image]);
}

fn records(output: &Path) -> Vec<Value> {
    fs::read_to_string(output.join("results.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn svp_cartridge() -> Vec<u8> {
    let mut rom = cartridge(&[0x4e, 0x72, 0x27, 0x00]);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    rom[0x1ca..0x1cc].copy_from_slice(&[0, 1]);
    rom[0x1ce..0x1d0].copy_from_slice(&[0x04, 0]); // DSP entry $0400
    rom[0x800..0x804].copy_from_slice(&[0x4c, 0, 0x04, 0]); // BRA $0400
    rom
}

#[test]
fn a_supplied_svp_internal_rom_replaces_the_hypothesis_and_is_recorded() {
    let scratch = Scratch::new();
    let rom_path = scratch.0.join("svp-game.bin");
    fs::write(&rom_path, svp_cartridge()).unwrap();
    // Synthetic: only the reset vector, which enters the cartridge at $0400.
    let mut irom = vec![0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&[0x04, 0]);
    let irom_path = scratch.0.join("irom.bin");
    fs::write(&irom_path, &irom).unwrap();
    let option = ["--svp-irom", irom_path.to_str().unwrap()];

    let output = scratch.0.join("sweep");
    run(&output, &rom_path, &[]);
    // The second run with the ROM resumes the first one.
    run(&output, &rom_path, &option);
    run(&output, &rom_path, &option);
    let rows = records(&output);
    assert_eq!(rows.len(), 2);
    let [without, with] = &rows[..] else {
        unreachable!()
    };
    assert_eq!(without["sha1"], with["sha1"]);
    assert!(without.get("svp_irom_sha256").is_none());
    assert!(without.get("run_key").is_none());
    assert_eq!(
        with["svp_irom_sha256"],
        format!("{:x}", Sha256::digest(&irom))
    );
    assert_eq!(with["normal"]["status"], "completed");
    assert_eq!(with["strict"]["status"], "completed");
    assert_eq!(with["strict"]["fields"], 6);
    assert!(with["strict"].get("hypotheses").is_none());
    // The journal stays readable by the summary.
    let results = output.join("results.jsonl");
    assert!(cli(&["summary"], &[&results]).contains("U-0197"));

    // A cartridge without the chip runs as if the option were absent.
    let plain_path = scratch.0.join("plain.bin");
    fs::write(&plain_path, cartridge(&[0x4e, 0x72, 0x27, 0x00])).unwrap();
    let plain = scratch.0.join("plain");
    run(&plain, &plain_path, &option);
    let rows = records(&plain);
    assert_eq!(rows[0]["normal"]["status"], "completed");
    assert!(rows[0].get("svp_irom_sha256").is_none());

    fs::write(&irom_path, &irom[..2047]).unwrap();
    let refused = Command::new(env!("CARGO_BIN_EXE_compat-sweep"))
        .args(["run", "--output"])
        .arg(scratch.0.join("refused"))
        .args(option)
        .arg("--")
        .arg(&rom_path)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("2048 bytes"));
}

#[test]
fn svp_boot_is_a_default_hypothesis_in_the_strict_replay() {
    let scratch = Scratch::new();
    let rom_path = scratch.0.join("svp-game.bin");
    fs::write(&rom_path, svp_cartridge()).unwrap();

    let output = scratch.0.join("sweep");
    run(&output, &rom_path, &[]);
    let rows = records(&output);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["normal"]["status"], "completed");
    assert_eq!(row["strict"]["status"], "completed");
    assert_eq!(row["strict"]["fields"], 6);
    assert_eq!(
        row["strict"]["hypotheses"][0],
        serde_json::json!({"field": 0, "tick": 0, "unknowns": ["U-0197"]})
    );
}

#[test]
fn classifiers_and_resume() {
    let scratch = Scratch::new();
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    // Interrupt mask 7 plus BRA.s to itself.
    fs::write(
        roms.join("a.bin"),
        cartridge(&[0x46, 0xfc, 0x27, 0x00, 0x60, 0xfe]),
    )
    .unwrap();
    // Same branch and reset display state, with the CPU interrupt mask clear.
    let black = cartridge(&[0x46, 0xfc, 0x20, 0x00, 0x60, 0xfe]);
    fs::write(roms.join("b.bin"), &black).unwrap();
    fs::write(roms.join("c-alias.bin"), black).unwrap();

    let output = scratch.0.join("sweep");
    run(&output, &roms, &[]);
    let first = records(&output);
    assert_eq!(first.len(), 2);
    assert_eq!(first[0]["class"], "stuck");
    assert_eq!(first[0]["stuck_probe"], "unresponsive");
    // Never showed a picture, as distinct from going black at the end.
    assert_eq!(first[1]["class"], "no_picture");
    assert!(first[1]["first_picture_field"].is_null());
    assert!(first[1].get("stuck_probe").is_none());
    for row in &first {
        assert_eq!(row["scripted"], false);
        assert_eq!(row["idle"]["class"], row["class"]);
        assert_eq!(row["input_sensitive"], false);
        assert_eq!(row["normal"]["status"], "completed");
        assert_eq!(row["normal"]["fields"], 6);
        assert_eq!(row["black"], true);
        assert_eq!(row["silent"], false);
        assert!(!row["sha1"].as_str().unwrap().is_empty());
        assert_eq!(row["vid2"].as_str().unwrap().len(), 16);
        assert_eq!(row["aud1"].as_str().unwrap().len(), 16);
        assert!(row.get("file_name").is_none());
    }
    let results = output.join("results.jsonl");
    let summary = cli(&["summary", "--hashes"], &[&results]);
    assert!(summary.contains("no_picture 1\n"));
    assert!(summary.contains("stuck 1\n"));
    let index = output.join("private-index.jsonl");
    let private = fs::read_to_string(&index).unwrap();
    assert_eq!(private.lines().count(), 2);
    assert!(private.contains("\"file_name\":\"a.bin\""));

    // Simulate an interrupted append and restart on the same ROMs.
    fs::OpenOptions::new()
        .append(true)
        .open(results)
        .unwrap()
        .write_all(b"{\"sha1\":")
        .unwrap();
    run(&output, &roms, &[]);
    assert_eq!(records(&output), first);
    assert_eq!(fs::read_to_string(index).unwrap(), private);
}

#[test]
fn paused_game_polling_with_interrupts_masked_is_not_stuck() {
    let scratch = Scratch::new();
    let path = scratch.0.join("pause.bin");
    #[rustfmt::skip]
    let program = [
        0x46, 0xfc, 0x27, 0x00,                         // move #$2700,sr
        0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x00, 0x09, // move.b #$40,$a10009
        0x13, 0xfc, 0x00, 0x00, 0x00, 0xa1, 0x00, 0x03, // move.b #0,$a10003
        0x08, 0x39, 0x00, 0x05, 0x00, 0xa1, 0x00, 0x03, // poll: btst #5,$a10003
        0x66, 0xf6,                                     // bne.s poll (Start up)
        0x52, 0x39, 0x00, 0xff, 0x00, 0x00,             // run: addq.b #1,$ff0000
        0x60, 0xf8,                                     // bra.s run
    ];
    fs::write(&path, cartridge(&program)).unwrap();
    let output = scratch.0.join("sweep");
    run(&output, &path, &[]);
    let row = &records(&output)[0];
    assert_eq!(row["stuck_probe"], "responsive", "{row}");
    assert_eq!(row["stuck"], false);
    assert_eq!(row["class"], "no_picture");
}

#[test]
fn strict_replay_continues_past_registry_default_hypotheses() {
    let scratch = Scratch::new();
    let path = scratch.0.join("display.bin");
    // Enable the display at an arbitrary dot of field 0, then idle.
    let program = [
        0x33, 0xfc, 0x81, 0x44, 0x00, 0xc0, 0x00, 0x04, // move.w #$8144,$c00004
        0x60, 0xfe, // bra.s *
    ];
    fs::write(&path, cartridge(&program)).unwrap();
    let output = scratch.0.join("sweep");
    run(&output, &path, &[]);
    let row = &records(&output)[0];
    let strict = &row["strict"];
    assert_eq!(strict["status"], "completed", "{row}");
    assert_eq!(strict["fields"], 6);
    assert_eq!(strict["hypotheses"][0]["field"], 0);
    assert_eq!(strict["hypotheses"][0]["unknowns"][0], "U-0292");
    assert!(strict.get("faults").is_none());
    let summary = cli(&["summary"], &[&output.join("results.jsonl")]);
    assert!(summary.contains("  U-0292 1\n"), "{summary}");
}

#[test]
#[ignore = "fixture assembled by tools/frontend-mf1.sh"]
fn mf1() {
    let scratch = Scratch::new();
    let fixture = PathBuf::from(env::var_os("TOP_MF1_FIXTURE").unwrap()).join("frontend-sweep.bin");
    let output = scratch.0.join("sweep");
    run(&output, &fixture, &["--fields", "12"]);
    let result = &records(&output)[0];
    // The fixture sets R0.M4 one instruction before setting R1.M5.
    // Strict replay runs that brief native Mode 4 interval without a hypothesis.
    assert_eq!(result["class"], "ok", "{result}");
    assert_eq!(result["strict"]["fields"], 12);
    assert!(result["strict"].get("hypotheses").is_none(), "{result}");
    assert_eq!(result["black"], false);
    assert_eq!(result["stuck"], false);
    assert_eq!(result["silent"], false);
    assert!(result["pcm_peak"].as_u64().unwrap() >= 32);

    let output = scratch.0.join("silent");
    run(
        &output,
        &fixture,
        &["--fields", "12", "--silent-below", "32769"],
    );
    assert_eq!(records(&output)[0]["class"], "silent");
}

/// `crates/top-cart/src/board.rs`, compatibility decision: over 32 MiB and up
/// to 128 MiB, an unidentified image gets the wide SSF board. The report does
/// not name a Mega Drive board, so the program reads a bank that only this board can select.
#[test]
fn image_above_the_ssf_ceiling_runs_on_the_wide_ssf_board() {
    let scratch = Scratch::new();
    #[rustfmt::skip]
    let program = [
        0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x30, 0xf3, // move.b #64,$a130f3
        0x0c, 0x79, 0x5a, 0xa5, 0x00, 0x08, 0x00, 0x00, // cmpi.w #$5aa5,$080000
        0x66, 0x04,                                     // bne.s idle
        0x46, 0xfc, 0x20, 0x00,                         // move #$2000,sr
        0x60, 0xfe,                                     // idle: bra.s idle
    ];
    let mut image = cartridge(&program);
    image.resize(0x200_0000, 0);
    // Bank 64, which the standard six-bit SSF registers cannot select.
    image.extend([0x5a, 0xa5]);
    let path = scratch.0.join("large.bin");
    fs::write(&path, image).unwrap();

    let output = scratch.0.join("sweep");
    run(&output, &path, &[]);
    let row = &records(&output)[0];
    assert_eq!(row["normal"]["status"], "completed", "{row}");
    assert_eq!(row["normal"]["fields"], 6);
    // With interrupts still masked, the idle loop would be "stuck".
    assert_eq!(row["class"], "no_picture", "{row}");
}

#[test]
fn image_with_unresolved_save_wiring_needs_a_board_profile() {
    let scratch = Scratch::new();
    let mut image = cartridge(&[0x60, 0xfe]);
    // This product family has a serial EEPROM that the header does not describe.
    image[0x183..0x189].copy_from_slice(b"T-5740");
    let path = scratch.0.join("serial.bin");
    fs::write(&path, image).unwrap();

    let output = scratch.0.join("sweep");
    run(&output, &path, &[]);
    let row = &records(&output)[0];
    assert_eq!(row["class"], "needs_board_profile");
    assert_eq!(row["normal"]["status"], "needs_board_profile");
    assert_eq!(row["normal"]["fields"], 0);
    assert!(row["user_instructions"].is_null());
}

#[test]
fn z80_progress_keeps_black_sms_and_gg_runs_live() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    for (extension, region) in [("sms", 4), ("gg", 6)] {
        let path = scratch.0.join(format!("live.{extension}"));
        let image = z80_cartridge(region, WRAM_LOOP, RETN);
        fs::write(&path, &image).unwrap();
        run(&output, &path, &[]);
        let row = records(&output).pop().unwrap();
        assert_eq!(row["family"], extension, "{row}");
        assert_eq!(row["cartridge_board"], "Linear");
        assert_eq!(row["cartridge_board_inferred"], true);
        assert_eq!(row["sha256"], format!("{:x}", Sha256::digest(&image)));
        assert!(row.get("sha1").is_none());
        assert_eq!(row["normal"]["fields"], 6);
        assert_eq!(row["strict"]["status"], "not_applicable");
        assert_eq!(row["class"], "no_picture", "{row}");
        assert_eq!(row["black"], true);
        assert_eq!(row["video_changes"], 0);
        assert_eq!(row["silent"], true);
        assert!(row.get("stuck_probe").is_none());
        assert_eq!(row["vid2"].as_str().unwrap().len(), 16);
        assert_eq!(row["aud1"].as_str().unwrap().len(), 16);
    }
}

#[test]
fn static_scenes_respond_to_sms_pause_pad_buttons_and_gg_start() {
    let scratch = Scratch::new();
    for (name, extension, region) in [
        ("pause", "sms", 4),
        ("start", "gg", 6),
        ("pad1", "sms", 4),
        ("pad2", "sms", 4),
    ] {
        let gg = extension == "gg";
        let path = scratch.0.join(format!("{name}.{extension}"));
        let mut program = backdrop(gg, 3);
        if gg {
            // IN A,($00); BIT 7,A; JR NZ to poll while Start is released.
            program.extend([0xdb, 0x00, 0xcb, 0x7f, 0x20, 0xfa]);
        } else if name.starts_with("pad") {
            // IN A,($DC); BIT 4 or 5,A; JR NZ back to IN until the button is pressed.
            let bit = if name == "pad1" { 0x67 } else { 0x6f };
            program.extend([0xdb, 0xdc, 0xcb, bit, 0x20, 0xfa]);
        } else {
            // LD HL,$C020; BIT 0,(HL); JR Z back to BIT until Pause sets the flag.
            program.extend([0x21, 0x20, 0xc0, 0xcb, 0x46, 0x28, 0xfc]);
        }
        program.extend(WRAM_LOOP);
        // PUSH AF; LD A,1; LD ($C020),A; POP AF; RETN.
        let nmi = [0xf5, 0x3e, 0x01, 0x32, 0x20, 0xc0, 0xf1, 0xed, 0x45];
        let handler = if name.starts_with("pad") { RETN } else { &nmi };
        fs::write(&path, z80_cartridge(region, &program, handler)).unwrap();
        let output = scratch.0.join(name);
        run(&output, &path, &[]);
        let row = &records(&output)[0];
        assert_eq!(row["class"], "silent", "{row}");
        assert!(row["video_changes"].as_u64().unwrap() <= 1, "{row}");
        assert_eq!(row["first_picture_field"], 1);
        assert_eq!(row["last_picture_field"], 6);
        assert_eq!(row["stuck_probe"], "responsive");
        assert_eq!(row["stuck"], false);
    }
}

#[test]
fn unresponsive_sms_and_gg_loops_are_stuck() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    for (extension, region) in [("sms", 4), ("gg", 6)] {
        let path = scratch.0.join(format!("stuck.{extension}"));
        // The SMS handler does nothing but return. NMI stack writes alone
        // cannot establish that the ROM responded to Pause.
        fs::write(&path, z80_cartridge(region, &[0xf3, 0x18, 0xfe], RETN)).unwrap();
        run(&output, &path, &[]);
        let row = records(&output).pop().unwrap();
        assert_eq!(row["class"], "stuck", "{row}");
        assert_eq!(row["normal"]["fields"], 6);
        assert_eq!(row["stuck_probe"], "unresponsive");
    }
}

#[test]
fn sms_pause_register_saves_do_not_make_a_hung_loop_responsive() {
    let scratch = Scratch::new();
    let path = scratch.0.join("stuck.sms");
    // LD SP,$DFF0; LD BC,$1234; DI; JR to itself.
    let program = [0x31, 0xf0, 0xdf, 0x01, 0x34, 0x12, 0xf3, 0x18, 0xfe];
    // PUSH AF; PUSH BC; POP BC; POP AF; RETN.
    let nmi = [0xf5, 0xc5, 0xc1, 0xf1, 0xed, 0x45];
    fs::write(&path, z80_cartridge(4, &program, &nmi)).unwrap();
    let output = scratch.0.join("sweep");
    run(&output, &path, &[]);
    let row = &records(&output)[0];
    assert_eq!(row["class"], "stuck", "{row}");
    assert_eq!(row["stuck_probe"], "unresponsive");
}

#[test]
fn scripted_gg_start_can_end_on_black_after_a_picture() {
    let scratch = Scratch::new();
    let path = scratch.0.join("picture.gg");
    let mut program = backdrop(true, 3);
    program.extend([0xdb, 0x00, 0xcb, 0x7f, 0x20, 0xfa]); // Poll Start.
    program.extend([0x3e, 0x01, 0xd3, 0xbf, 0x3e, 0x87, 0xd3, 0xbf]); // Select backdrop 17.
    program.extend(WRAM_LOOP);
    fs::write(&path, z80_cartridge(6, &program, RETN)).unwrap();
    let script = scratch.0.join("start.json");
    fs::write(&script, r#"[{"field":2,"port":0,"buttons":128}]"#).unwrap();
    let output = scratch.0.join("sweep");
    run(&output, &path, &["--script", script.to_str().unwrap()]);
    let row = &records(&output)[0];
    assert_eq!(row["class"], "black", "{row}");
    assert_eq!(row["first_picture_field"], 1);
    assert_eq!(row["last_picture_field"], 2);
    assert_eq!(row["longest_black_run"], 4);
    assert!(row["video_changes"].as_u64().unwrap() >= 1, "{row}");
}

#[test]
fn competing_bin_headers_are_ambiguous_until_overridden() {
    let scratch = Scratch::new();
    let path = scratch.0.join("neutral.bin");
    let mut image = z80_cartridge(6, WRAM_LOOP, RETN);
    image[0x100..0x104].copy_from_slice(b"SEGA");
    fs::write(&path, &image).unwrap();

    let output = scratch.0.join("sweep");
    run(&output, &path, &[]);
    let first = &records(&output)[0];
    assert_eq!(first["class"], "ambiguous", "{first}");
    assert_eq!(first["candidates"], serde_json::json!(["md", "gg"]));
    assert_eq!(first["normal"]["fields"], 0);
    let summary = cli(&["summary", "--hashes"], &[&output.join("results.jsonl")]);
    assert!(summary.contains("unresolved ambiguous 1\n"), "{summary}");

    run(&output, &path, &["--family", "gg"]);
    let second = &records(&output)[1];
    assert_eq!(second["family"], "gg", "{second}");
    assert_eq!(second["class"], "no_picture", "{second}");
    assert_eq!(first["sha256"], second["sha256"]);
    assert_ne!(first["run_key"], second["run_key"]);
}

#[test]
fn input_admission_failure_is_a_retryable_host_failure() {
    let scratch = Scratch::new();
    let path = scratch.0.join("input.sms");
    fs::write(&path, z80_cartridge(4, WRAM_LOOP, RETN)).unwrap();
    let script = scratch.0.join("overflow.json");
    let changes = vec![serde_json::json!({"field": 1, "port": 0, "buttons": 0}); 65];
    fs::write(&script, serde_json::to_vec(&changes).unwrap()).unwrap();

    let output = scratch.0.join("sweep");
    let args = ["--script", script.to_str().unwrap()];
    run(&output, &path, &args);
    run(&output, &path, &args);
    let rows = records(&output);
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row["class"], "host_failure", "{row}");
        assert_eq!(row["normal"]["fields"], 1);
        assert_eq!(row["stuck"], false);
    }
}

#[test]
fn timed_sms_worker_reports_timeout_and_completed_run_separately() {
    let scratch = Scratch::new();
    let path = scratch.0.join("worker.gg");
    fs::write(&path, z80_cartridge(6, WRAM_LOOP, RETN)).unwrap();
    let output = scratch.0.join("sweep");
    let args = ["--fields", "10000000", "--timeout-seconds", "1"];
    run(&output, &path, &args);
    run(&output, &path, &args);
    let timeouts = records(&output);
    assert_eq!(timeouts.len(), 2);
    assert_eq!(timeouts[0]["run_key"], timeouts[1]["run_key"]);
    for row in timeouts {
        assert_eq!(row["class"], "host_timeout", "{row}");
        assert_eq!(row["stuck"], false);
    }
    run(&output, &path, &["--timeout-seconds", "60"]);
    let completed = &records(&output)[2];
    assert_eq!(completed["class"], "no_picture", "{completed}");
    assert_eq!(completed["normal"]["fields"], 6);
}

#[test]
fn unavailable_sms_and_32x_boot_profiles_are_reported() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    let image = z80_cartridge(4, WRAM_LOOP, RETN);
    let sms = scratch.0.join("boot.sms");
    let adapter = scratch.0.join("boot.32x");
    let mut adapter_image = cartridge(&[0x60, 0xfe]);
    adapter_image[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
    fs::write(&sms, &image).unwrap();
    fs::write(&adapter, adapter_image).unwrap();
    run(&output, &sms, &["--boot", "bios"]);
    run(&output, &sms, &["--pal"]);
    run(&output, &adapter, &[]);
    let rows = records(&output);
    assert_eq!(rows[0]["class"], "unavailable_bios");
    assert_eq!(rows[1]["class"], "needs_board_profile");
    assert_eq!(rows[2]["class"], "unavailable_bios");
    for row in rows {
        assert_eq!(row["normal"]["fields"], 0, "{row}");
    }
}

#[test]
fn sms_and_gg_resume_requires_the_same_configuration_and_payload() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    let sms = scratch.0.join("one.sms");
    let gg = scratch.0.join("two.gg");
    let mut bytes = vec![0; 0x8001]; // Headerless aliases resolved by extension.
    bytes[..WRAM_LOOP.len()].copy_from_slice(WRAM_LOOP);
    fs::write(&sms, &bytes).unwrap();
    fs::write(&gg, &bytes).unwrap();
    let script = scratch.0.join("empty.json");
    fs::write(&script, b"[]").unwrap();

    for path in [&sms, &gg] {
        run(&output, path, &[]);
        run(&output, path, &["--wall-time"]);
    }
    let first = records(&output);
    assert_eq!(first.len(), 2);
    assert_eq!(first[0]["sha256"], first[1]["sha256"]);
    assert_ne!(first[0]["run_key"], first[1]["run_key"]);
    run(&output, &sms, &["--fields", "7"]);
    run(&output, &sms, &["--stuck-fields", "4"]);
    run(&output, &sms, &["--script", script.to_str().unwrap()]);
    run(&output, &sms, &["--boot", "bios"]);
    assert_eq!(records(&output).len(), 6);

    *bytes.last_mut().unwrap() = 0xa5;
    fs::write(&sms, &bytes).unwrap();
    run(&output, &sms, &[]);
    let rows = records(&output);
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[6]["sha256"], format!("{:x}", Sha256::digest(&bytes)));
    assert_ne!(rows[6]["sha256"], rows[0]["sha256"]);
}

#[test]
fn sg_and_sc_resume_by_payload_build_profile_wiring_script_and_budget() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    let sg = scratch.0.join("test.sg");
    let sc = scratch.0.join("test.sc");
    let mut payload = vec![0; 0x8001];
    payload[0] = 0x76;
    let hash = format!("{:x}", Sha256::digest(&payload));
    fs::write(&sg, &payload).unwrap();
    fs::write(&sc, &payload).unwrap();
    run(&output, &sg, &[]);
    run(&output, &sc, &[]);
    run(&output, &sc, &["--wall-time"]);

    let manifest = scratch.0.join("manifest.json");
    fs::write(
        &manifest,
        format!(r#"{{"{hash}":{{"board":"sc-basic-iii-b"}}}}"#),
    )
    .unwrap();
    let manifest_path = manifest.to_str().unwrap();
    run(&output, &sc, &["--sg-manifest", manifest_path]);
    // Keep the halted cartridge below the detection windows to exercise
    // required_override when no other class applies.
    run(
        &output,
        &sc,
        &[
            "--stuck-fields",
            "7",
            "--black-fields",
            "7",
            "--silent-below",
            "0",
            "--sg-manifest",
            manifest_path,
        ],
    );
    fs::write(
        &manifest,
        format!(r#"{{"{hash}":{{"peripheral":"cassette"}}}}"#),
    )
    .unwrap();
    run(&output, &sc, &["--sg-manifest", manifest_path]);
    run(&output, &sc, &["--pal"]);
    run(&output, &sc, &["--fields", "8"]);
    let script = scratch.0.join("empty.json");
    fs::write(&script, b"[]").unwrap();
    run(&output, &sc, &["--script", script.to_str().unwrap()]);

    *payload.last_mut().unwrap() = 0xff;
    fs::write(&sc, &payload).unwrap();
    run(&output, &sc, &[]);

    let rows = records(&output);
    assert_eq!(rows.len(), 9);
    assert_eq!(rows[0]["family"], "sg");
    assert_eq!(rows[1]["family"], "sc");
    let stuck = &rows[2];
    assert_eq!(stuck["required_override"], "BASIC III B", "{stuck}");
    assert_eq!(stuck["class"], "stuck", "{stuck}");
    assert_eq!(rows[3]["class"], "required_override");
    assert_eq!(rows[3]["normal"]["status"], "completed");
    assert_eq!(rows[4]["class"], "unsupported_peripheral");
    assert_eq!(rows[5]["profile"], "sc3000_pal");
    for row in &rows[..8] {
        assert_eq!(row["sha256"], hash);
        assert!(row["build"].as_str().is_some_and(|build| build.len() == 64));
    }
    assert_eq!(rows[8]["sha256"], format!("{:x}", Sha256::digest(&payload)));
    assert_eq!(
        rows.iter()
            .map(|row| row["run_key"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        rows.len(),
    );
}

#[test]
fn sg_manifest_warns_when_no_discrete_cartridge_is_swept() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    let manifest = scratch.0.join("manifest.json");
    let sms = scratch.0.join("test.sms");
    fs::write(&manifest, b"{}").unwrap();
    fs::write(&sms, z80_cartridge(4, WRAM_LOOP, RETN)).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_compat-sweep"))
        .args(["run", "--fields", "1", "--sg-manifest"])
        .arg(&manifest)
        .arg("--output")
        .arg(&output)
        .arg(&sms)
        .output()
        .unwrap();
    assert!(result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("--sg-manifest applies only to SG/SC cartridges"),
        "{stderr}"
    );
    assert_eq!(records(&output)[0]["family"], "sms");
}

#[test]
fn sf7000_media_is_hashed_once_without_cartridge_boot() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    let payload = vec![0x42; 163_840];
    fs::write(scratch.0.join("disk.sf"), &payload).unwrap();
    // Exercise directory discovery as used by the library wrapper.
    run(&output, &scratch.0, &[]);
    let index = output.join("private-index.jsonl");
    let original = fs::read_to_string(&index).unwrap();
    run(&output, &scratch.0, &[]);
    assert_eq!(fs::read_to_string(&index).unwrap(), original);

    fs::write(scratch.0.join("alias.sf"), &payload).unwrap();
    run(&output, &scratch.0, &[]);
    let with_alias = fs::read_to_string(&index).unwrap();
    assert_eq!(with_alias.lines().count(), 2);
    assert!(with_alias.contains("\"file_name\":\"alias.sf\""));
    run(&output, &scratch.0, &[]);
    assert_eq!(fs::read_to_string(&index).unwrap(), with_alias);
    let rows = records(&output);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["sha256"], format!("{:x}", Sha256::digest(&payload)));
    assert_eq!(row["family"], "sc");
    assert_eq!(row["media"], "sf7000_disk");
    assert_eq!(row["class"], "unsupported_peripheral");
    assert_eq!(row["unsupported_peripheral"], "sf7000");
    assert_eq!(row["booted"], false);
    assert_eq!(row["normal"]["fields"], 0);
}

#[test]
fn legacy_md_sha1_journal_resumes_without_a_family_or_run_key() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    fs::create_dir(&output).unwrap();
    let path = scratch.0.join("legacy.bin");
    let image = cartridge(&[0x60, 0xfe]);
    let hash = format!("{:x}", Sha1::digest(&image));
    fs::write(&path, image).unwrap();
    let results = output.join("results.jsonl");
    let legacy = format!("{{\"sha1\":\"{hash}\",\"class\":\"ok\"}}\n");
    fs::write(&results, &legacy).unwrap();
    run(&output, &path, &["--fields", "9", "--pal"]);
    assert_eq!(fs::read_to_string(&results).unwrap(), legacy);
    let summary = cli(&["summary", "--hashes"], &[&results]);
    assert!(summary.contains(&format!("ok 1\n  {hash}\n")), "{summary}");
}

#[cfg(target_os = "linux")]
#[test]
fn sms_journal_distinguishes_executable_builds() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    let path = scratch.0.join("build.sms");
    fs::write(&path, z80_cartridge(4, WRAM_LOOP, RETN)).unwrap();
    run(&output, &path, &["--fields", "1"]);

    // The ELF loader ignores trailing bytes. Change the executable identity
    // and leave all emulated input and options identical.
    let second_build = scratch.0.join("second-build");
    fs::copy(env!("CARGO_BIN_EXE_compat-sweep"), &second_build).unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(&second_build)
        .unwrap()
        .write_all(b"alternate build")
        .unwrap();
    let second = Command::new(second_build)
        .args([
            "run",
            "--fields",
            "1",
            "--black-fields",
            "3",
            "--stuck-fields",
            "3",
            "--output",
        ])
        .args([&output, Path::new("--"), &path])
        .output()
        .unwrap();
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let rows = records(&output);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["sha256"], rows[1]["sha256"]);
    assert_ne!(rows[0]["build"], rows[1]["build"]);
    assert_ne!(rows[0]["run_key"], rows[1]["run_key"]);
}

#[test]
fn s32x_requires_firmware_and_resumes_by_configuration() {
    let scratch = Scratch::new();
    let output = scratch.0.join("sweep");
    let rom = scratch.0.join("adapter.32x");
    let mut image = cartridge(&[0x60, 0xfe]);
    image[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
    fs::write(&rom, image).unwrap();
    run(&output, &rom, &[]);
    let rows = records(&output);
    assert_eq!(rows[0]["family"], "32x");
    assert_eq!(rows[0]["class"], "unavailable_bios");
    assert_eq!(rows[0]["normal"]["fields"], 0);
    assert_eq!(rows[0]["state"], "nothing");
    assert_eq!(rows[0]["run_key"].as_str().unwrap().len(), 64);
    run(&output, &rom, &[]);
    assert_eq!(records(&output).len(), 1);
    run(&output, &rom, &["--pal"]);
    let rows = records(&output);
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["run_key"], rows[1]["run_key"]);
    assert!(cli(&["summary"], &[&output.join("results.jsonl")]).contains("32x unavailable_bios 2"));
}

// Display tile zero with one coloured row, then poll Start with TH low.
// The idle branch has an unmasked CPU and never leaves the polling loop.
fn md_menu() -> Vec<u8> {
    let mut program = Vec::new();
    for (word, port) in [
        (0x8104_u16, 4),
        (0x8230, 4),
        (0x8407, 4), // Mode 5, planes at C000/E000
        (0xc002, 4),
        (0, 4),
        (0x000e, 0), // CRAM colour 1
        (0x4000, 4),
        (0, 4),
        (0x1111, 0), // first half of tile zero's first row
        (0x8144, 4), // display on
    ] {
        program.extend([0x33, 0xfc]);
        program.extend(word.to_be_bytes());
        program.extend([0x00, 0xc0, 0x00, port]);
    }
    #[rustfmt::skip]
    let poll = [
        0x46, 0xfc, 0x20, 0x00,                         // move #$2000,sr
        0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x00, 0x09, // TH output
        0x13, 0xfc, 0x00, 0x00, 0x00, 0xa1, 0x00, 0x03, // TH low
        0x08, 0x39, 0x00, 0x05, 0x00, 0xa1, 0x00, 0x03, // poll Start
        0x66, 0xf6,
    ];
    program.extend(poll);
    program
}

fn md_transition(transition: &[u8], class: &str) -> Value {
    let scratch = Scratch::new();
    let path = scratch.0.join("menu.md");
    let mut program = md_menu();
    program.extend_from_slice(transition);
    fs::write(&path, cartridge(&program)).unwrap();
    let script = scratch.0.join("start.json");
    fs::write(&script, r#"[{"field":2,"port":0,"buttons":128}]"#).unwrap();
    let output = scratch.0.join("sweep");
    run(&output, &path, &["--script", script.to_str().unwrap()]);
    let row = records(&output).remove(0);
    assert_eq!(row["idle"]["class"], "ok", "{row}");
    assert_eq!(row["idle"]["last_picture_field"], 6);
    assert_eq!(row["normal"]["fields"], 6);
    assert_eq!(row["class"], class, "{row}");
    assert_eq!(row["input_sensitive"], true);
    assert_eq!(row["recent_inputs"][0]["field"], 2);
    let hash = row["sha1"].as_str().unwrap();
    let summary = cli(&["summary", "--hashes"], &[&output.join("results.jsonl")]);
    assert!(
        summary.contains(&format!("md idle ok 1\n  {hash}\n")),
        "{summary}"
    );
    assert!(
        summary.contains(&format!(
            "md scripted {class} (cleared at idle) 1\n  {hash}\n"
        )),
        "{summary}"
    );
    row
}

#[test]
fn md_black_tail_recovers_on_a_without_changing_the_measured_picture() {
    #[rustfmt::skip]
    let transition = [
        0x33, 0xfc, 0x81, 0x04, 0x00, 0xc0, 0x00, 0x04, // display off
        0x08, 0x39, 0x00, 0x04, 0x00, 0xa1, 0x00, 0x03, // poll A
        0x66, 0xf6,
        0x33, 0xfc, 0x81, 0x44, 0x00, 0xc0, 0x00, 0x04, // display on
        0x60, 0xfe,
    ];
    let row = md_transition(&transition, "black");
    assert_eq!(row["black_probe"], "picture");
    assert!(matches!(row["last_picture_field"].as_u64(), Some(2 | 3)));
}

#[test]
fn md_scripted_stuck_loop_keeps_idle_boot_coverage() {
    let row = md_transition(&[0x46, 0xfc, 0x27, 0x00, 0x60, 0xfe], "stuck");
    assert_eq!(row["stuck_probe"], "unresponsive");
    assert_eq!(row["last_picture_field"], 6);
}
