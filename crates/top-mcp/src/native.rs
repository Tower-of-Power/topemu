// SPDX-License-Identifier: MPL-2.0
//! Host-side Native Port Bridge v1. See docs/tools/native-port-bridge.md.
//! A port has a frame clock and named buttons, but no emulated CPU or bus.

mod memory;
pub(crate) mod transport;

use std::{path::Path, process::Command, time::Duration};

use serde_json::{Value, json};
use top_host_api::{HostEvent, HostEventKind, ResetKind, StopReason, Time};

use crate::{
    AudioChunk, AvSummary, Machine, MachineInfo, Picture, ProbeOperation, Result, Server,
    ToolError,
    args::Args,
    server::{Backend, Output},
};
use transport::{Frame, Transport};

fn invalid(field: &str) -> ToolError {
    ToolError(format!("Invalid TPB1 {field}."))
}

fn number(header: &Value, key: &str) -> Result<u64> {
    header[key].as_u64().ok_or_else(|| invalid(key))
}

fn text<'a>(header: &'a Value, key: &str) -> Result<&'a str> {
    header[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid(key))
}

fn names(header: &Value, key: &str) -> Result<Vec<String>> {
    let list = header[key]
        .as_array()
        .filter(|v| v.len() <= 64)
        .ok_or_else(|| invalid(key))?;
    let mut names: Vec<String> = Vec::new();
    for item in list {
        let name = item
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 128)
            .ok_or_else(|| invalid(key))?;
        if names.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            return Err(invalid(key));
        }
        names.push(name.to_owned());
    }
    Ok(names)
}

fn header_only(frame: Frame) -> Result<Value> {
    if !frame.binary.is_empty() {
        return Err(invalid("unexpected binary payload"));
    }
    Ok(frame.header)
}

fn geometry(h: &Value) -> Result<(u32, u32)> {
    let dimension = |key| {
        u32::try_from(number(h, key)?)
            .ok()
            .filter(|v| (1..=4096).contains(v))
            .ok_or_else(|| invalid(key))
    };
    let (w, h) = (dimension("width")?, dimension("height")?);
    if w * h > 4096 * 2160 {
        return Err(invalid("picture size"));
    }
    Ok((w, h))
}

struct Hello {
    name: String,
    av: AvSummary,
    fixed_aspect: bool,
    rgba: bool,
    rate: u32,
    buttons: Vec<String>,
    capabilities: Vec<String>,
}

impl Hello {
    fn parse(frame: Frame) -> Result<Self> {
        let h = header_only(frame)?;
        if number(&h, "protocol")? != 1 || number(&h, "audio_channels")? != 2 {
            return Err(invalid("protocol version or stereo channel count"));
        }
        let rgba = match text(&h, "pixel_format")? {
            "rgb24" => false,
            "rgba32" => true,
            _ => return Err(invalid("pixel_format")),
        };
        let (width, height) = geometry(&h)?;
        let fixed_aspect = h.get("aspect_num").is_some() || h.get("aspect_den").is_some();
        let (aspect_num, aspect_den) = if fixed_aspect {
            let ratio = (number(&h, "aspect_num")?, number(&h, "aspect_den")?);
            if ratio.0 == 0 || ratio.1 == 0 {
                return Err(invalid("display aspect ratio"));
            }
            ratio
        } else {
            (width.into(), height.into())
        };
        let fps_num = number(&h, "fps_num")?;
        let fps_den = number(&h, "fps_den")?;
        if fps_den == 0 || fps_num < fps_den || fps_num > fps_den.saturating_mul(1000) {
            return Err(invalid("frame rate"));
        }
        let rate = u32::try_from(number(&h, "audio_rate_hz")?)
            .ok()
            .filter(|v| (8000..=384_000).contains(v))
            .ok_or_else(|| invalid("audio_rate_hz"))?;
        let av = AvSummary {
            width,
            height,
            fps_num,
            fps_den,
            sample_rate_num: rate.into(),
            sample_rate_den: 1,
            aspect_num,
            aspect_den,
        };
        Ok(Self {
            name: text(&h, "name")?.to_owned(),
            av,
            fixed_aspect,
            rgba,
            rate,
            buttons: names(&h, "buttons")?,
            capabilities: names(&h, "capabilities")?,
        })
    }
}

struct Update {
    frame: u64,
    width: u32,
    height: u32,
    picture: Option<Picture>,
    samples: Vec<[i16; 2]>,
}

impl Update {
    fn parse(reply: Frame, rgba: bool, expected: Option<u64>) -> Result<Self> {
        let Frame { header: h, binary } = reply;
        let frame = number(&h, "frame_count")?;
        if expected.is_some_and(|n| n != frame) {
            return Err(invalid("frame_count"));
        }
        let (width, height) = geometry(&h)?;
        let video =
            usize::try_from(number(&h, "video_bytes")?).map_err(|_| invalid("video_bytes"))?;
        let audio = if expected.is_some() {
            usize::try_from(number(&h, "audio_bytes")?).map_err(|_| invalid("audio_bytes"))?
        } else {
            0
        };
        if video.checked_add(audio) != Some(binary.len()) || audio % 4 != 0 {
            return Err(invalid("video/audio lengths"));
        }
        let (pixels, pcm) = binary.split_at(video);
        let picture = if expected.is_none() && video == 0 {
            None
        } else {
            if video != (width * height) as usize * if rgba { 4 } else { 3 } {
                return Err(invalid("video_bytes for geometry"));
            }
            let rgb = if rgba {
                pixels
                    .chunks_exact(4)
                    .flat_map(|p| [p[0], p[1], p[2]])
                    .collect()
            } else {
                pixels.to_vec()
            };
            Some(Picture { width, height, rgb })
        };
        let samples = pcm
            .chunks_exact(4)
            .map(|p| {
                [
                    i16::from_le_bytes([p[0], p[1]]),
                    i16::from_le_bytes([p[2], p[3]]),
                ]
            })
            .collect();
        Ok(Self {
            frame,
            width,
            height,
            picture,
            samples,
        })
    }
}

pub(crate) struct NativeBridge {
    rpc: Transport,
    hello: Hello,
    av: AvSummary,
    pub frame: u64,
    picture: Option<Picture>,
    pending: Vec<AudioChunk>,
}

impl NativeBridge {
    pub fn open(path: &Path, args: &Args) -> Result<Self> {
        let timeout = Duration::from_millis(args.count("timeout_ms", 30_000, 600_000)?);
        // Resolve against the server's directory before setting the child's cwd.
        let executable = std::path::absolute(path)
            .map_err(|e| ToolError(format!("Invalid native path: {e}")))?;
        let mut cmd = Command::new(executable);
        if let Some(value) = args.any("args") {
            let arguments = value
                .as_array()
                .ok_or_else(|| ToolError::new("Native args must be an array."))?;
            for arg in arguments {
                cmd.arg(
                    arg.as_str()
                        .ok_or_else(|| ToolError::new("Native args must be strings."))?,
                );
            }
        } else {
            cmd.arg("--topemu-bridge");
        }
        if let Some(cwd) = args.text("cwd") {
            cmd.current_dir(cwd);
        }
        if let Some(env) = args.any("env") {
            let vars = env
                .as_object()
                .ok_or_else(|| ToolError::new("Native env must be an object."))?;
            for (key, value) in vars {
                if key.is_empty() || key.contains(['=', '\0']) {
                    return Err(ToolError::new("Invalid native env key."));
                }
                cmd.env(
                    key,
                    value
                        .as_str()
                        .ok_or_else(|| ToolError::new("Native env values must be strings."))?,
                );
            }
        }
        let mut rpc = Transport::spawn(&mut cmd, timeout)?;
        let hello = rpc.call(&json!({"cmd":"hello","protocol":1}), vec![], Hello::parse)?;
        Ok(Self {
            rpc,
            av: hello.av,
            hello,
            frame: 0,
            picture: None,
            pending: vec![],
        })
    }

    pub fn describe(&self, out: &mut Value) {
        out["capabilities"] = json!(self.hello.capabilities);
        out["buttons"] = json!(self.hello.buttons);
        out["pixel_format"] = if self.hello.rgba { "rgba32" } else { "rgb24" }.into();
    }

    pub fn require(&self, capability: &str) -> Result<()> {
        if self.hello.capabilities.iter().any(|s| s == capability) {
            Ok(())
        } else {
            Err(ToolError(format!(
                "Native {capability} is not supported by this port."
            )))
        }
    }

    pub fn buttons(&self) -> &[String] {
        &self.hello.buttons
    }

    pub fn set_pad(&mut self, port: u32, mask: u64) -> Result<()> {
        let buttons = crate::input::pressed(self.buttons(), mask);
        self.rpc.call(
            &json!({"cmd":"set_input","player":port,"buttons":buttons}),
            vec![],
            header_only,
        )?;
        Ok(())
    }

    pub fn step(&mut self, frames: u64) -> Result<()> {
        let expected = self
            .frame
            .checked_add(frames)
            .ok_or_else(|| invalid("frame_count overflow"))?;
        let update = self
            .rpc
            .call(&json!({"cmd":"step","frames":frames}), vec![], |reply| {
                Update::parse(reply, self.hello.rgba, Some(expected))
            })?;
        self.apply(update);
        Ok(())
    }

    pub fn restore(
        &mut self,
        state: Vec<u8>,
        checkpoint: Option<(u64, Option<&Picture>)>,
    ) -> Result<()> {
        self.require("state")?;
        let update = self
            .rpc
            .call(&json!({"cmd":"load_state"}), state, |reply| {
                let update = Update::parse(reply, self.hello.rgba, None)?;
                if let Some((frame, picture)) = checkpoint
                    && (frame != update.frame
                        || picture
                            .is_some_and(|p| (p.width, p.height) != (update.width, update.height)))
                {
                    return Err(invalid("restored checkpoint frame or geometry"));
                }
                Ok(update)
            })?;
        self.pending.clear();
        self.apply(update);
        Ok(())
    }

    pub fn read_state_file(path: &str) -> Result<Vec<u8>> {
        use std::io::Read;
        let mut state = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| {
                f.take(transport::MAX_BINARY as u64 + 1)
                    .read_to_end(&mut state)
            })
            .map_err(|error| ToolError(format!("Could not read {path}: {error}")))?;
        if state.len() > transport::MAX_BINARY {
            return Err(ToolError::new(
                "Native state exceeds the TPB1 payload limit.",
            ));
        }
        Ok(state)
    }

    fn apply(&mut self, update: Update) {
        self.frame = update.frame;
        self.av.width = update.width;
        self.av.height = update.height;
        if !self.hello.fixed_aspect {
            self.av.aspect_num = update.width.into();
            self.av.aspect_den = update.height.into();
        }
        self.picture = update.picture;
        if !update.samples.is_empty() {
            self.pending.push(AudioChunk {
                sample_rate: f64::from(self.hello.rate),
                samples: update.samples,
            });
        }
    }
}

impl Machine for NativeBridge {
    fn region_memory(&mut self) -> Option<&mut dyn crate::RegionMemory> {
        Some(self)
    }

    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: "native".into(),
            game: self.hello.name.clone(),
        }
    }

    fn av_info(&self) -> Option<AvSummary> {
        Some(self.av)
    }
    fn take_audio(&mut self) -> Vec<AudioChunk> {
        std::mem::take(&mut self.pending)
    }

    fn cut(&self) -> Time {
        // Only the edge is meaningful. Session::status reports the frame domain.
        Time {
            edge: self.frame,
            ..Time::default()
        }
    }

    fn run_field(&mut self) -> Result<Option<StopReason>> {
        self.step(1)?;
        Ok(None)
    }

    fn input(&mut self, event: HostEvent) -> Result<()> {
        match event.kind {
            HostEventKind::Pad { port, buttons } => self.set_pad(port, buttons.into()),
            HostEventKind::Reset(ResetKind::PowerOn) => {
                self.rpc.call(&json!({"cmd":"reset"}), vec![], |reply| {
                    if number(&header_only(reply)?, "frame_count")? != 0 {
                        return Err(invalid("reset frame_count"));
                    }
                    Ok(())
                })?;
                self.frame = 0;
                self.picture = None;
                self.pending.clear();
                self.av = self.hello.av;
                Ok(())
            }
            _ => Err(ToolError::new("This input is not supported by TPB1.")),
        }
    }

    fn probe(&mut self, _: ProbeOperation) -> Result<()> {
        Err(ToolError::new(
            "CPU debugging is not supported by TPB1. Use native.inspect or mem.spaces.",
        ))
    }

    fn picture(&mut self) -> Result<Picture> {
        self.picture
            .clone()
            .ok_or_else(|| ToolError::new("No native picture yet. Run at least one frame."))
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        self.require("state")?;
        self.rpc
            .call(&json!({"cmd":"save_state"}), vec![], |reply| {
                Ok(reply.binary)
            })
    }

    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        self.restore(state, None)
    }
}

pub(crate) fn inspect(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    let Backend::Native(port) = &mut session.machine else {
        return Err(ToolError::new("native.inspect needs a native session."));
    };
    port.require("inspect")?;
    let mut request = json!({"cmd":"inspect"});
    if let Some(query) = args.any("query") {
        if !query.is_string() && !query.is_object() {
            return Err(ToolError::new("Give query as text or an object."));
        }
        request["query"] = query.clone();
    }
    let data = port.rpc.call(&request, vec![], |reply| {
        let mut h = header_only(reply)?;
        h.get_mut("data")
            .map(Value::take)
            .ok_or_else(|| invalid("inspect data"))
    })?;
    Ok(json!({"session":session.handle,"frame":session.frame,"data":data}).into())
}
