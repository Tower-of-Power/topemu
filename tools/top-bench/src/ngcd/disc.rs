// SPDX-License-Identifier: MPL-2.0
//! Opt-in disc run. Keep the BIOS, image, filenames and pixels out of reports.
//! See ADR-0016 and crates/top-core/src/ngcd/board.rs:482-493 for the USER
//! handoff. The PC range comes from crates/top-session/src/ngcd/debug.rs:7-10.

use super::{BUDGET, advance, capture, pad};
use serde::Serialize;
use serde_json::{Value, json};
use std::{fmt::Write, path::PathBuf};
use top_content::{
    DiscFamily, ImportOptions, StreamOptions,
    firmware::ngcd::{Request, Selection, load},
    identify_disc, stream_disc,
};
use top_core::ngcd::{Input, NgcdFirmwareClass, NgcdOptions, NgcdTimebase, classify_firmware};
use top_host_api::{Probe, Rule, RuleSelector, RunOutcome};
use top_session::{NEO_M68K, NgcdSession};

#[derive(Default)]
pub(crate) struct Media {
    disc: Option<PathBuf>,
    bios: Option<PathBuf>,
    zoom: Option<PathBuf>,
    inputs: Vec<Change>,
}

#[derive(Serialize)]
struct Change {
    field: u32,
    pad: u8,
    start: u8,
}

impl Media {
    pub(crate) fn add(&mut self, key: &str, value: String) -> Result<(), String> {
        let path = match key {
            "--disc" => &mut self.disc,
            "--bios" => &mut self.bios,
            "--zoom" => &mut self.zoom,
            "--input" => {
                let error = "expected --input FIELD:PAD:START (decimal field, hex masks)";
                let mut parts = value.split(':');
                let field = parts.next().ok_or(error)?.parse().map_err(|_| error)?;
                let pad = u8::from_str_radix(parts.next().ok_or(error)?, 16).map_err(|_| error)?;
                let start =
                    u8::from_str_radix(parts.next().ok_or(error)?, 16).map_err(|_| error)?;
                if start > 3 || parts.next().is_some() {
                    return Err(error.into());
                }
                if self.inputs.last().is_some_and(|last| last.field >= field) {
                    return Err("NGCD input fields must increase".into());
                }
                self.inputs.push(Change { field, pad, start });
                return Ok(());
            }
            _ => return Err(format!("unknown NGCD option {key}")),
        };
        if path.replace(value.into()).is_some() {
            return Err(format!("duplicate {key}"));
        }
        Ok(())
    }

    pub(crate) fn validate(&self, warmup: u32) -> Result<(), String> {
        match (&self.disc, &self.bios, &self.zoom) {
            (None, None, None) if self.inputs.is_empty() => Ok(()),
            (Some(_), Some(_), Some(_)) => {
                if self.inputs.last().is_some_and(|last| last.field >= warmup) {
                    return Err("NGCD inputs must be inside warmup".into());
                }
                Ok(())
            }
            _ => Err("NGCD disc mode requires --disc, --bios and --zoom together".into()),
        }
    }

    pub(crate) fn synthetic(&self) -> bool {
        self.disc.is_none()
    }

    pub(super) fn boot(&self, warmup: u32) -> Result<(NgcdSession, Value), String> {
        let request = Request {
            selection: Selection::Image,
            ..Request::default()
        };
        let fw = load(request, self.bios.as_deref(), self.zoom.as_deref())
            .map_err(|error| format!("NGCD firmware: {error:?}"))?;
        let system_hash = fw.firmware.identity().system_sha256;
        let class = classify_firmware(fw.profile.board, system_hash);
        if class != NgcdFirmwareClass::Stock {
            return Err("NGCD disc measurements require a stock BIOS".into());
        }
        let image = stream_disc(
            self.disc.as_deref().ok_or("missing disc")?,
            &ImportOptions::new(),
            &StreamOptions::default(),
        )
        .map_err(|_| "NGCD disc import failed")?;
        let evidence = identify_disc(Some(&image)).map_err(|_| "disc identification failed")?;
        if evidence.identification.select(None) != Some(DiscFamily::NeoGeoCd) {
            return Err("expected an unambiguous Neo Geo CD disc".into());
        }
        let disc = image
            .ngcd_media()
            .map_err(|_| "NGCD disc admission failed")?;
        let raw = disc
            .data_track_raw_sha1()
            .ok_or("need a raw Mode 1 data track for Redump SHA-1")?;
        let mut report = json!({
            "synthetic": false,
            "bios_sha1": fw.system.sha1,
            "zoom_sha1": fw.zoom.sha1,
            "system_sha256": hex(&system_hash),
            "firmware_class": class.as_str(),
            "disc_data_track_sha1": hex(&raw),
            "disc_identity": hex(&disc.identity()),
            "board": format!("{:?}", fw.profile.board),
            "region": format!("{:?}", fw.profile.region),
            "warmup_inputs": self.inputs,
        });
        let mut session = NgcdSession::boot_with_options(
            fw.profile,
            fw.firmware,
            None,
            Box::new([disc]),
            Some(0),
            NgcdOptions::default(),
            fw.strap_override,
        )
        .map_err(|e| format!("NGCD boot: {e:?}"))?;
        report["user_entry_field"] = json!(self.warm_up(&mut session, warmup)?);
        if !session.configure_rewind(BUDGET, usize::MAX) {
            return Err("NGCD rewind unavailable".into());
        }
        // Seed the mirror once at the last warmup cut. Boot uploads and
        // loading screens cannot consume any of the measured history.
        capture(&mut session, warmup - 1)?;
        Ok((session, report))
    }

    fn warm_up(&self, session: &mut NgcdSession, warmup: u32) -> Result<u32, String> {
        let rule = session
            .set_rule(Rule {
                source: NEO_M68K,
                selector: RuleSelector::Instruction { pc: 0x122 },
            })
            .map_err(|e| format!("NGCD USER probe: {e:?}"))?;
        let mut changes = self.inputs.iter().peekable();
        let mut entry = None;
        for index in 0..warmup {
            if self.inputs.is_empty() {
                // Start + A for ten fields every three seconds. Leave the
                // final twenty seconds to A alone to avoid pausing play.
                let start = if warmup - index > 1_200 { 8 } else { 0 };
                let pressed = if index >= 180 && index % 180 < 10 {
                    256 | start
                } else {
                    0
                };
                pad(session, pressed)?;
            } else if let Some(change) = changes.next_if(|change| change.field == index) {
                for input in [
                    Input::Pad {
                        port: 0,
                        pressed: change.pad,
                    },
                    Input::StartSelect(change.start),
                ] {
                    session
                        .submit_input(session.cut(), input)
                        .map_err(|e| format!("NGCD warmup input: {e:?}"))?;
                }
            }
            if let RunOutcome::Stopped(stop) = advance(session) {
                if !stop.device_errors.is_empty() || !stop.stops.iter().any(|s| s.rule_id == rule) {
                    return Err(format!("NGCD stopped during warmup field {index}"));
                }
                session
                    .clear_rule(rule)
                    .map_err(|e| format!("NGCD USER probe: {e:?}"))?;
                entry = Some(index);
                if !stop.field_finalized && advance(session) != RunOutcome::FrameDone {
                    return Err(format!("NGCD could not resume USER field {index}"));
                }
            }
        }
        entry.ok_or_else(|| "NGCD did not reach USER ($0122) before measurement".into())
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

// Host joypad order. Alternate right and left, with A then B pulses.
pub(super) fn buttons(index: u32) -> u16 {
    let direction = if index % 120 < 60 { 1 << 7 } else { 1 << 6 };
    direction
        | match index % 30 {
            0..=4 => 1 << 8,
            15..=19 => 1,
            _ => 0,
        }
}

#[derive(Default)]
pub(super) struct Evidence {
    video: Vec<u64>,
    in_program: Vec<bool>,
}

fn video(session: &NgcdSession) -> Result<u64, String> {
    session
        .digests()
        .map(|d| d.vid2)
        .ok_or_else(|| "missing NGCD field digest".into())
}

impl Evidence {
    pub(super) fn observe(&mut self, session: &NgcdSession) -> Result<(), String> {
        self.video.push(video(session)?);
        let location = session
            .location(NEO_M68K)
            .map_err(|e| format!("NGCD PC: {e:?}"))?;
        self.in_program
            .push((0x80..0x20_0000).contains(&location.pc));
        Ok(())
    }

    // Undo each third in turn and replay it without pressing anything.
    // Restarting the comparison at each cut rules out one early difference
    // persisting through two later intervals that ignore the controller.
    pub(super) fn verify(&self, session: &mut NgcdSession, warmup: u32) -> Result<Value, String> {
        let fields = self.video.len();
        let mut windows = Vec::new();
        for part in (0..3).rev() {
            let start = fields * part / 3;
            let end = fields * (part + 1) / 3;
            // After a neutral replay the newest kept cut itself is behind us.
            let count = end - start + usize::from(end != fields);
            session
                .rewind(count)
                .map_err(|e| format!("NGCD replay rewind: {e:?}"))?;
            let first = u64::from(warmup) + u64::try_from(start).unwrap();
            if session.cut().edge != first * NgcdTimebase::FIELD {
                return Err("NGCD replay reached the wrong cut".into());
            }
            let program = self.in_program[start..end].iter().filter(|&&v| v).count();
            let mut different = 0;
            for &digest in &self.video[start..end] {
                pad(session, 0)?;
                if advance(session) != RunOutcome::FrameDone {
                    return Err("NGCD stopped during neutral replay".into());
                }
                different += usize::from(video(session)? != digest);
            }
            if program == 0 || different == 0 {
                return Err(format!(
                    "insufficient play evidence from field {first}: {program} program RAM cuts, {different} pictures differing from neutral"
                ));
            }
            windows.push(json!({
                "first_field": first, "fields": end - start,
                "program_ram_cuts": program, "video_differs_from_neutral": different,
            }));
        }
        windows.reverse();
        Ok(Value::Array(windows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Options,
        ngcd::{field, fixture},
    };
    use top_core::ngcd::{Board, Firmware, Profile, Region, SYSTEM_ROM_LEN, ZOOM_ROM_LEN};

    #[test]
    fn ngcd_disc_args_are_opt_in_and_checked_before_opening_media() {
        let parse = |args: &str| Options::parse_args(args.split_whitespace().map(str::to_owned));
        let (opts, control) = parse("ngcd-rewind").unwrap();
        assert!(control.synthetic());
        assert_eq!(opts.fields, 1_200);
        let full = "ngcd-rewind --disc image --bios system --zoom zoom";
        let (opts, media) = parse(&format!("{full} --input 2:10:01 --input 3:00:00")).unwrap();
        assert_eq!(opts.warmup, 5_400);
        assert!(!media.synthetic());
        assert_eq!(media.inputs[0].pad, 16);
        assert!(parse("ngcd-rewind --bios system --zoom zoom").is_err());
        assert!(parse("ngcd-rewind --input 1:10:01").is_err());
        assert!(parse("n64-rewind --disc image").is_err());
        for extra in [
            "--disc other",
            "--input 1:xx:0",
            "--input 2:0:4",
            "--input 120:0:0 --warmup 120",
            "--input 2:0:0 --input 2:0:1",
        ] {
            assert!(parse(&format!("{full} {extra}")).is_err());
        }
    }

    #[test]
    fn firmware_without_user_entry_is_rejected() {
        let (mut session, _) = fixture().unwrap();
        let error = Media::default().warm_up(&mut session, 1).unwrap_err();
        assert!(error.contains("USER"));
    }

    // Enable video and install a loop at USER that copies the P1 port to
    // the backdrop colour. The second version ignores input in program RAM.
    fn handoff(interactive: bool) -> NgcdSession {
        let mut rom = vec![0; SYSTEM_ROM_LEN];
        rom[..8].copy_from_slice(&[0, 0x10, 0xd0, 0, 0, 0xc0, 1, 0]);
        let mut code = vec![0x13fc_u16, 1, 0x00ff, 0x0119];
        let program = [
            0x1039, 0x0030, 0, // move.b $300000,d0
            0x33c0, 0x0040, 0x1ffe, // move.w d0,$401ffe
            0x60f2, // bra.s USER
        ];
        for (addr, word) in (0x122..).step_by(2).zip(program) {
            code.extend([0x33fc, word, 0, addr]);
        }
        if !interactive {
            code.extend([0x33fc, 0x60fe, 0, 0x122]);
        }
        code.extend([0x4ef9, 0, 0x122]);
        for (bytes, word) in rom[0x100..].chunks_exact_mut(2).zip(code) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        let fw = Firmware::from_normalized(rom.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
        let profile = Profile {
            board: Board::EarlyTop,
            region: Region::Japan,
        };
        NgcdSession::boot(profile, fw, None, Box::default(), None).unwrap()
    }

    #[test]
    fn user_entry_and_video_response_are_independent_requirements() {
        for interactive in [false, true] {
            let mut session = handoff(interactive);
            assert_eq!(Media::default().warm_up(&mut session, 1).unwrap(), 0);
            assert!(!session.armed());
            assert!(session.configure_rewind(BUDGET, usize::MAX));
            capture(&mut session, 0).unwrap();
            let mut evidence = Evidence::default();
            for index in 0..7 {
                field(&mut session, index + 1, buttons(index)).unwrap();
                evidence.observe(&session).unwrap();
            }
            let result = evidence.verify(&mut session, 1);
            if interactive {
                let windows = result.unwrap();
                assert_eq!(windows[0]["first_field"], 1);
                assert_eq!(windows[1]["first_field"], 3);
                assert_eq!(windows[2]["first_field"], 5);
                assert_eq!(windows[2]["fields"], 3);
            } else {
                assert!(result.unwrap_err().contains("0 pictures"));
            }
        }
    }
}
