// SPDX-License-Identifier: MPL-2.0
//! ADR-0079 headless observation. Only the seat owns the process and MS01.
//! No debugger expressions, arbitrary arguments, file states or replay evidence.

use std::{collections::BTreeMap, path::Path, time::Duration};

use serde_json::{Value, json};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent, PcmBatch,
    RunControl, RunOutcome, StateContext, StateError, StateSink, StateSource, StopReason, Time,
    VideoOut,
};
use top_mame_seat::{
    Binding, Cassette, Fault, FrameTransform, Launch, MameSession, Orientation, Rotation, Speaker,
    Stamp, TapeAction, validate_media, validate_slots,
};

use crate::{
    AudioChunk, AvSummary, Machine, MachineInfo, Picture, ProbeOperation, Result, ToolError,
    args::{self, Address, Args},
    server::{Output, Session},
};

struct MameBinding {
    binding: Binding,
    key: Option<String>,
}

pub(crate) const ATTOS_PER_MS: u128 = 1_000_000_000_000_000;

pub(crate) struct Mame {
    seat: MameSession,
    driver: String,
    media: BTreeMap<String, String>,
    slots: BTreeMap<String, String>,
    bindings: Vec<MameBinding>,
    picture: Option<Picture>,
    audio: Audio,
}

fn cassette_json(deck: &Cassette) -> Value {
    json!({"tag":deck.tag,"position":deck.position,"length":deck.length,
        "playing":deck.playing,"stopped":deck.stopped,"motor_state":deck.motor_state})
}

fn error(fault: Fault) -> ToolError {
    ToolError(format!("MAME reference: {fault:?}"))
}

fn invalid(key: &str) -> ToolError {
    ToolError(format!("Missing or invalid MAME `{key}`."))
}

fn text<'a>(args: &'a Args, key: &str) -> Result<&'a str> {
    args.text(key)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(key))
}

fn field<T: TryFrom<u64>>(value: &Value, key: &str) -> Result<T> {
    value[key]
        .as_u64()
        .and_then(|n| T::try_from(n).ok())
        .ok_or_else(|| invalid(key))
}

fn name(value: &Value, key: &str) -> Result<String> {
    value[key]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid(key))
}

fn binding(value: &Value) -> Result<MameBinding> {
    let Some(obj) = value.as_object() else {
        return Err(invalid("bindings"));
    };
    let has_key = obj.contains_key("key");
    let expected_len = if has_key { 6 } else { 5 };
    if obj.len() != expected_len {
        return Err(invalid("bindings"));
    }
    let key = if has_key {
        let label = name(value, "key")?;
        if label.is_empty()
            || label.len() > 64
            || label.trim() != label
            || label.chars().any(char::is_control)
        {
            return Err(invalid("bindings"));
        }
        Some(label)
    } else {
        None
    };
    Ok(MameBinding {
        binding: Binding {
            port: field(value, "port")?,
            button: field(value, "button")?,
            tag: name(value, "tag")?,
            mask: field(value, "mask")?,
            token: name(value, "token")?,
        },
        key,
    })
}

fn string_map(args: &Args, key: &str) -> Result<BTreeMap<String, String>> {
    let Some(value) = args.any(key) else {
        return Ok(BTreeMap::new());
    };
    serde_json::from_value(value.clone()).map_err(|_| invalid(key))
}

fn transform(args: &Args) -> Result<FrameTransform> {
    if args.has("rotate") && args.has("upright") {
        return Err(ToolError::new(
            "Give at most one of `rotate` and `upright`.",
        ));
    }
    if args.has("rotate") {
        return match args.int("rotate") {
            Some(0) => Ok(FrameTransform::Raw),
            Some(90) => Ok(FrameTransform::Rotate(Rotation::Deg90)),
            Some(180) => Ok(FrameTransform::Rotate(Rotation::Deg180)),
            Some(270) => Ok(FrameTransform::Rotate(Rotation::Deg270)),
            _ => Err(invalid("rotate")),
        };
    }
    if args.flag("upright", false) {
        Ok(FrameTransform::Upright)
    } else {
        Ok(FrameTransform::Raw)
    }
}

fn orientation_json(orientation: Orientation) -> Value {
    json!({
        "rotation": orientation.rotation.degrees(),
        "flip_x": orientation.flip_x,
        "flip_y": orientation.flip_y,
    })
}

fn speaker(value: &Value) -> Result<Speaker> {
    if value.as_object().is_none_or(|o| o.len() != 2) {
        return Err(invalid("speakers"));
    }
    Ok(Speaker {
        tag: name(value, "tag")?,
        channel: field(value, "channel")?,
    })
}

fn launch(path: &Path, args: &Args) -> Result<(Launch, Vec<MameBinding>)> {
    if ["args", "cwd", "env", "options", "bios", "base_dir", "a8"]
        .iter()
        .any(|key| args.has(key))
    {
        return Err(ToolError::new("MAME accepts no process or ROM overrides."));
    }
    let rom_path = Path::new(text(args, "rompath")?);
    if !path.is_absolute() || !path.is_file() || !rom_path.is_absolute() {
        return Err(ToolError::new(
            "Give an absolute MAME executable path and ROM directory.",
        ));
    }
    let Some([left, right]) = args
        .any("speakers")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return Err(invalid("speakers"));
    };
    let mame_bindings: Vec<MameBinding> = match args.any("bindings") {
        None => Vec::new(),
        Some(Value::Array(rows)) if rows.len() <= 32 => {
            rows.iter().map(binding).collect::<Result<_>>()?
        }
        _ => return Err(invalid("bindings")),
    };
    for (i, row) in mame_bindings.iter().enumerate() {
        if let Some(label) = row.key.as_deref()
            && mame_bindings[..i].iter().any(|prev| {
                prev.binding.port == row.binding.port
                    && prev
                        .key
                        .as_deref()
                        .is_some_and(|other| other.eq_ignore_ascii_case(label))
            })
        {
            return Err(invalid("bindings"));
        }
    }
    let media = string_map(args, "media")?;
    validate_media(&media).map_err(|_| invalid("media"))?;
    let slots = string_map(args, "slots")?;
    validate_slots(&slots, &media).map_err(|_| invalid("slots"))?;
    let transform = transform(args)?;
    let config = Launch {
        executable: path.into(),
        rom_path: rom_path.into(),
        system: text(args, "driver")?.into(),
        bindings: mame_bindings.iter().map(|b| b.binding.clone()).collect(),
        speakers: [speaker(left)?, speaker(right)?],
        timeout: Duration::from_millis(args.count("timeout_ms", 30_000, 600_000)?),
        media,
        slots,
        transform,
        // Unknown. MCP never places this instance on a bench or exports an identity.
        media_digest: [0; 32],
        options_digest: [0; 32],
        law_digest: [0; 16],
    };
    Ok((config, mame_bindings))
}

fn stamp(stamp: Stamp) -> Value {
    json!({"frame":stamp.frame,"seconds":stamp.time.seconds,
        "attoseconds":stamp.time.attoseconds.to_string()})
}

pub(crate) fn step(session: &mut Session, args: &Args, count: u64) -> Result<Output> {
    if args.text("mode") != Some("field")
        || ["cpu", "address", "max_frames"]
            .iter()
            .any(|key| args.has(key))
    {
        return Err(ToolError::new(
            "MAME steps whole fields only. Use mode field and count.",
        ));
    }
    let outcome = session.run(count, None)?;
    Ok(json!({
        "steps": outcome.frames, "completed": outcome.frames == count,
        "frames": outcome.frames, "breakpoint_hit": outcome.halt, "status": session.status(),
    })
    .into())
}

impl Mame {
    pub fn open(path: &Path, args: &Args) -> Result<Self> {
        let (config, bindings) = launch(path, args)?;
        let seat = MameSession::launch(&config, None).map_err(error)?;
        duration_period(&seat)?;
        Ok(Self {
            seat,
            driver: config.system,
            media: config.media,
            slots: config.slots,
            bindings,
            picture: None,
            audio: Audio::default(),
        })
    }

    pub fn frames_for_ms(&self, ms: u64, remaining: u128) -> Result<(u64, u128)> {
        let period = duration_period(&self.seat)?;
        let budget = u128::from(ms) * ATTOS_PER_MS + remaining;
        let frames = u64::try_from(budget / period).map_err(|_| invalid("frame count"))?;
        Ok((frames, budget % period))
    }

    pub fn elapsed_attoseconds(&self) -> u128 {
        self.seat.elapsed_attoseconds()
    }

    pub fn status(&self, out: &mut Value) {
        out["canonical"] = false.into();
        out["stamp"] = stamp(self.seat.stamp());
        if let Some(fault) = self.seat.fault() {
            out["stopped_at"] = json!({"reason":format!("{fault:?}"),"retired":true});
        }
    }

    pub fn describe(&self, out: &mut Value) {
        let info = self.seat.info();
        out["canonical"] = false.into();
        out["driver"] = self.driver.as_str().into();
        out["version"] = info.version.as_str().into();
        out["build"] = info.build_id.as_str().into();
        out["screen"] = self.seat.screen().into();
        out["orientation"] = orientation_json(self.seat.orientation());
        out["applied_orientation"] = orientation_json(self.seat.applied_orientation());
        out["origin"] = stamp(self.seat.origin());
        if !self.media.is_empty() {
            out["media"] = json!(self.media);
        }
        if !self.slots.is_empty() {
            out["slots"] = json!(self.slots);
        }
        out["bindings"] = self
            .bindings
            .iter()
            .map(|row| {
                let b = &row.binding;
                let mut entry = json!({
                    "port":b.port,"button":b.button,"tag":b.tag,"mask":b.mask,"token":b.token,
                });
                if let Some(key) = &row.key {
                    entry["key"] = key.as_str().into();
                }
                entry
            })
            .collect();
    }

    pub fn pulse(&self, action: &str) -> Result<(u32, u64)> {
        let mut matches = self
            .bindings
            .iter()
            .filter(|b| b.binding.token.eq_ignore_ascii_case(action));
        let b = matches.next().ok_or_else(|| invalid("action"))?;
        if matches.next().is_some() {
            return Err(ToolError::new(
                "Ambiguous MAME token. Use input.tap with a port.",
            ));
        }
        Ok((b.binding.port.into(), 1 << b.binding.button))
    }

    pub fn key(&self, name: &str, port: Option<u32>) -> Result<(u32, u64)> {
        if name.is_empty() {
            return Err(invalid("key"));
        }
        let matches_port =
            |row: &MameBinding| port.is_none_or(|p| u32::from(row.binding.port) == p);
        let pick = |rows: Vec<&MameBinding>| -> Result<Option<(u32, u64)>> {
            match rows.as_slice() {
                [] => Ok(None),
                [only] => Ok(Some((
                    only.binding.port.into(),
                    1u64 << only.binding.button,
                ))),
                _ => Err(ToolError(format!(
                    "Ambiguous MAME key `{name}`. Pass `port` or assign distinct `key` names in `bindings`."
                ))),
            }
        };
        if let Some(found) = pick(
            self.bindings
                .iter()
                .filter(|row| {
                    matches_port(row)
                        && row
                            .key
                            .as_deref()
                            .is_some_and(|k| k.eq_ignore_ascii_case(name))
                })
                .collect(),
        )? {
            return Ok(found);
        }
        if let Some(found) = pick(
            self.bindings
                .iter()
                .filter(|row| matches_port(row) && row.binding.token.eq_ignore_ascii_case(name))
                .collect(),
        )? {
            return Ok(found);
        }
        if let Some(pad_idx) = crate::input::pad_button_index(name)
            && let Some(found) = pick(
                self.bindings
                    .iter()
                    .filter(|row| matches_port(row) && usize::from(row.binding.button) == pad_idx)
                    .collect(),
            )?
        {
            return Ok(found);
        }
        Err(ToolError(format!("No MAME key binding named `{name}`.")))
    }

    pub fn tape(&mut self, args: &Args) -> Result<Value> {
        if args.has("load") {
            return Err(ToolError::new(
                "MAME cassettes do not support load selection.",
            ));
        }
        let action = match text(args, "action")? {
            "status" => TapeAction::Status,
            "play" => TapeAction::Play,
            "stop" => TapeAction::Stop,
            "rewind" => TapeAction::Rewind,
            _ => {
                return Err(ToolError::new(
                    "MAME cassette actions are status, play, stop and rewind.",
                ));
            }
        };
        let tag = args.has("tag").then(|| text(args, "tag")).transpose()?;
        self.seat
            .tape(action, tag)
            .map(|deck| cassette_json(&deck))
            .map_err(|fault| match fault {
                Fault::NoCassette => ToolError::new("No matching MAME cassette device."),
                Fault::AmbiguousCassette => {
                    ToolError::new("Multiple MAME cassettes. Specify a device `tag`.")
                }
                Fault::EmptyCassette => ToolError::new("No cassette mounted in this MAME device."),
                Fault::Unavailable => {
                    ToolError::new("MAME cassette operation failed or is unsupported.")
                }
                _ => error(fault),
            })
    }

    pub fn tape_status(&mut self) -> Result<Option<Value>> {
        if !self.media.keys().any(|slot| slot.starts_with("cass")) || self.seat.fault().is_some() {
            return Ok(None);
        }
        match self.seat.tape(TapeAction::Status, None) {
            Ok(deck) => Ok(Some(cassette_json(&deck))),
            Err(
                Fault::NoCassette
                | Fault::AmbiguousCassette
                | Fault::EmptyCassette
                | Fault::Unavailable,
            ) => Ok(None),
            Err(fault) => Err(error(fault)),
        }
    }

    pub fn register(&mut self, args: &Args) -> Result<Value> {
        let device = text(args, "cpu")?;
        let register = text(args, "register")?;
        let value = self.seat.register(device, register).map_err(error)?;
        Ok(
            json!({"cpu":device,"registers":[{"name":register,"value":value,
            "display":format!("0x{value:016x}")}]}),
        )
    }

    pub fn ram(
        &mut self,
        args: &Args,
        address: &Address,
        len: u64,
    ) -> Result<(String, u64, Vec<u8>)> {
        if args.has("region") || !args.has("address") {
            return Err(ToolError::new("MAME RAM needs cpu, memory and address."));
        }
        let device = text(args, "cpu")?;
        let space = text(args, "memory")?;
        let start = match address {
            Address::Number(n) => *n,
            Address::Text(s) => args::parse_number(s).ok_or_else(|| invalid("address"))?,
        };
        let address = u32::try_from(start).map_err(|_| invalid("address"))?;
        let length = u16::try_from(len).map_err(|_| invalid("length"))?;
        let bytes = self
            .seat
            .ram(device, space, address, length)
            .map_err(error)?;
        Ok((space.into(), start, bytes))
    }
}

// Keep the 1000 Hz bound on every duration conversion, including after
// mode changes and loads. Explicit field stepping needs no conversion.
fn duration_period(seat: &MameSession) -> Result<u128> {
    let period = u128::from(seat.period_attoseconds());
    if period < ATTOS_PER_MS {
        return Err(invalid("frame rate"));
    }
    Ok(period)
}

#[derive(Default)]
struct Audio(Vec<AudioChunk>);

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        // MS01 verifies 48 kHz on every incoming cut.
        self.0.push(AudioChunk {
            sample_rate: 48_000.0,
            samples: batch.frames.to_vec(),
        });
    }
}

struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, _: Effect) {}
}

#[derive(Default)]
struct Image(Vec<u8>);

impl StateSink for Image {
    fn write(&mut self, bytes: &[u8]) -> std::result::Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

impl Machine for Mame {
    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: "mame".into(),
            game: self.driver.clone(),
        }
    }

    fn av_info(&self) -> Option<AvSummary> {
        let av = self.seat.av_info();
        Some(AvSummary {
            width: av.width,
            height: av.height,
            fps_num: av.fps.numerator,
            fps_den: av.fps.denominator.get(),
            sample_rate_num: av.sample_rate.numerator,
            sample_rate_den: av.sample_rate.denominator.get(),
            aspect_num: av.aspect.numerator,
            aspect_den: av.aspect.denominator.get(),
        })
    }

    fn cut(&self) -> Time {
        Time {
            edge: self.seat.field_index(),
            ..Time::default()
        }
    }

    fn take_audio(&mut self) -> Vec<AudioChunk> {
        std::mem::take(&mut self.audio.0)
    }

    fn run_field(&mut self) -> Result<Option<StopReason>> {
        let ctl = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut self.audio,
            effects: &mut Effects,
        };
        let outcome = self.seat.run_frame(ctl, &mut output);
        let (RunOutcome::FrameDone, VideoOut::Software(frame)) = (outcome, output.video) else {
            return Err(error(self.seat.fault().unwrap_or(Fault::BadCut)));
        };
        // Tight little-endian XRGB8888, after any configured orientation transform.
        self.picture = Some(Picture {
            width: frame.width,
            height: frame.height,
            rgb: frame
                .pixels
                .chunks_exact(4)
                .flat_map(|p| [p[2], p[1], p[0]])
                .collect(),
        });
        Ok(None)
    }

    fn input(&mut self, event: HostEvent) -> Result<()> {
        self.seat.push_event(event).map_err(|err| {
            ToolError(format!(
                "MAME accepts mapped pad bits and soft reset only ({err:?}). Reopen for power-on."
            ))
        })
    }

    fn probe(&mut self, _: ProbeOperation) -> Result<()> {
        Err(ToolError::new(
            "MAME supports only integer cpu.registers and mapped RAM reads.",
        ))
    }

    fn picture(&mut self) -> Result<Picture> {
        self.picture
            .clone()
            .ok_or_else(|| ToolError::new("Run a MAME field for a picture."))
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        let mut image = Image::default();
        self.seat
            .save_state(StateContext::SameInstance, &mut image)
            .map_err(|err| {
                let frame = self.cut().edge;
                let advice = if self.seat.fault().is_some() {
                    "The reference was retired."
                } else {
                    "No restore attempted. For frame search use restore_best: false."
                };
                ToolError(format!(
                    "MAME checkpoint failed at frame {frame} ({err:?}). {advice}"
                ))
            })?;
        Ok(image.0)
    }

    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        self.seat
            .load_state(StateContext::SameInstance, StateSource::Bytes(&state))
            .map_err(|err| ToolError(format!("MAME checkpoint restore failed ({err:?}).")))?;
        self.picture = None;
        self.audio.0.clear();
        Ok(())
    }
}
