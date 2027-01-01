// SPDX-License-Identifier: MPL-2.0
//! Synchronized multi-session comparison tools (`compare.*`) for comparing two
//! ports of a game side by side.

use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    Result, Server, ToolError,
    args::Args,
    audio,
    inspect::{hex, write_file},
    server::{Backend, FrameRemainder, Output, Session},
    visual::{self, CompareOptions, Rect},
};

const MAX_STEP_FRAMES: u64 = 100_000;
const MAX_DURATION_MS: u64 = 600_000;
const MAX_FILMSTRIP_COUNT: u64 = 12;
const MAX_FIND_FRAMES: u64 = 600;

pub(crate) fn pair_handles(server: &Server, args: &Args) -> Result<(String, String)> {
    let a = args
        .text("a")
        .ok_or_else(|| ToolError::new("`a` is required."))?;
    let b = args
        .text("b")
        .ok_or_else(|| ToolError::new("`b` is required."))?;
    let ha = server.resolve_session(a)?;
    let hb = server.resolve_session(b)?;
    if ha == hb {
        return Err(ToolError::new(
            "`a` and `b` must name two different open sessions.",
        ));
    }
    Ok((ha, hb))
}

fn signed_i32(args: &Args, name: &str, min: i32, max: i32) -> Result<i32> {
    let Some(value) = args.any(name) else {
        return Ok(0);
    };
    let n = value
        .as_i64()
        .ok_or_else(|| ToolError(format!("`{name}` must be an integer.")))?;
    let v = i32::try_from(n)
        .ok()
        .filter(|&v| v >= min && v <= max)
        .ok_or_else(|| ToolError(format!("`{name}` must be from {min} to {max}.")))?;
    Ok(v)
}

pub(crate) fn preflight_output_path(path: &str) -> Result<()> {
    let p = Path::new(path);
    if p.is_dir() {
        return Err(ToolError(format!(
            "`{path}` is a directory, not an output file."
        )));
    }
    if let Some(parent) = p.parent()
        && !parent.as_os_str().is_empty()
        && !parent.is_dir()
    {
        return Err(ToolError(format!(
            "Output directory `{}` does not exist.",
            parent.display()
        )));
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct StepInput {
    port: u32,
    mask: u64,
    hold_frames: Option<u64>,
}

fn parse_step_input(session: &Session, value: &Value, arg_name: &str) -> Result<StepInput> {
    let obj = value.as_object().ok_or_else(|| {
        ToolError(format!(
            "`{arg_name}` must be an object with `buttons`, `md_buttons` or `neogeo_buttons`."
        ))
    })?;
    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "port" | "buttons" | "md_buttons" | "neogeo_buttons" | "hold_frames"
        ) {
            return Err(ToolError(format!(
                "Unknown key `{key}` in `{arg_name}`. Accepted: port, buttons, md_buttons, neogeo_buttons, hold_frames."
            )));
        }
    }
    let port = match obj.get("port") {
        None => 0u32,
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| {
                ToolError(format!("`{arg_name}.port` must be a non-negative integer."))
            })?,
    };
    let hold_frames = match obj.get("hold_frames") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .filter(|&n| n >= 1)
                .ok_or_else(|| ToolError(format!("`{arg_name}.hold_frames` must be >= 1.")))?,
        ),
    };
    let mask = session.parse_pad(
        obj.get("buttons"),
        obj.get("md_buttons"),
        obj.get("neogeo_buttons"),
    )?;
    Ok(StepInput {
        port,
        mask,
        hold_frames,
    })
}

fn step_already_applied(
    session: &mut Session,
    frames: u64,
    input: Option<&StepInput>,
) -> Result<Value> {
    let start_frame = session.frame;
    let start_ms = session.virtual_time_ms();
    let mut ran = 0u64;
    let mut halt = None;

    if let Some(input) = input
        && let Some(hold) = input.hold_frames
    {
        let first = hold.min(frames);
        if first > 0 {
            let out = session.run(first, None)?;
            ran += out.frames;
            halt = out.halt;
        }
        if halt.is_none() {
            session.set_pad(input.port, 0)?;
            let rest = frames.saturating_sub(first);
            if rest > 0 {
                let out = session.run(rest, None)?;
                ran += out.frames;
                halt = out.halt;
            }
        }
    } else if frames > 0 {
        let out = session.run(frames, None)?;
        ran += out.frames;
        halt = out.halt;
    }

    let end_ms = session.virtual_time_ms();
    let elapsed_ms = start_ms
        .zip(end_ms)
        .map(|(s, e)| ((e - s) * 100.0).round() / 100.0);

    Ok(json!({
        "session": session.handle,
        "name": session.name,
        "system": session.info.system,
        "requested_frames": frames,
        "frames": ran,
        "start_frame": start_frame,
        "frame": session.frame,
        "fps": session.fps_hz(),
        "virtual_time_ms": end_ms,
        "elapsed_ms": elapsed_ms,
        "breakpoint_hit": halt,
    }))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn step_size(session: &Session, ms: Option<u64>, frames: u64) -> Result<(u64, FrameRemainder)> {
    let Some(duration_ms) = ms else {
        return Ok((frames, session.time_remainder_frames));
    };
    if let Backend::Mame(reference) = &session.machine {
        let remaining = match session.time_remainder_frames {
            FrameRemainder::MameAttoseconds(value) => value,
            _ => 0,
        };
        let (count, rest) = reference.frames_for_ms(duration_ms, remaining)?;
        return Ok((count, FrameRemainder::MameAttoseconds(rest)));
    }
    if matches!(session.machine, Backend::Native(_)) {
        let av = session.machine.av_info().unwrap();
        let denominator = 1000 * u128::from(av.fps_den);
        let mut ticks = u128::from(duration_ms) * u128::from(av.fps_num);
        if let FrameRemainder::Native(remainder) = session.time_remainder_frames {
            ticks += remainder;
        }
        let count = u64::try_from(ticks / denominator).unwrap();
        return Ok((count, FrameRemainder::Native(ticks % denominator)));
    }
    let fps = session.fps_hz().unwrap_or(60.0);
    let mut exact = (duration_ms as f64) * fps / 1000.0;
    if let FrameRemainder::Host(remainder) = session.time_remainder_frames {
        exact += remainder;
    }
    let whole = exact.floor().max(0.0) as u64;
    Ok((whole, FrameRemainder::Host(exact - (whole as f64))))
}

#[allow(clippy::too_many_lines)]
pub(crate) fn step(server: &mut Server, args: &Args) -> Result<Output> {
    let (ha, hb) = pair_handles(server, args)?;
    let has_frames = args.has("frames");
    let has_ms = args.has("duration_ms");
    if has_frames && has_ms {
        return Err(ToolError::new(
            "Give either `frames` or `duration_ms`, not both.",
        ));
    }
    let clear_audio = args.flag("clear_audio", false);
    let input_a = args
        .any("input_a")
        .map(|v| parse_step_input(server.session_mut(&ha)?, v, "input_a"))
        .transpose()?;
    let input_b = args
        .any("input_b")
        .map(|v| parse_step_input(server.session_mut(&hb)?, v, "input_b"))
        .transpose()?;

    // Pre-validate counts before touching either session.
    let duration_ms = if has_ms {
        Some(args.count("duration_ms", 100, MAX_DURATION_MS)?)
    } else {
        None
    };
    let fixed_frames = if has_ms {
        0
    } else {
        args.count("frames", 1, MAX_STEP_FRAMES)?
    };

    let (frames_a, remainder_a) = step_size(server.session_mut(&ha)?, duration_ms, fixed_frames)?;
    let (frames_b, remainder_b) = step_size(server.session_mut(&hb)?, duration_ms, fixed_frames)?;

    // Apply both inputs transactionally before clearing audio or advancing time.
    let prev_pad_a = if let Some(ref inp) = input_a {
        let sa = server.session_mut(&ha)?;
        let prev = sa.pads.get(&inp.port).copied();
        sa.set_pad(inp.port, inp.mask)?;
        Some((inp.port, prev))
    } else {
        None
    };

    if let Some(ref inp) = input_b
        && let Err(err) = server.session_mut(&hb)?.set_pad(inp.port, inp.mask)
    {
        if let Some((port, prev)) = prev_pad_a {
            let sa = server.session_mut(&ha)?;
            if let Err(rollback) = sa.set_pad(port, prev.unwrap_or(0)) {
                return Err(ToolError(format!(
                    "{err} Restoring input_a also failed: {rollback}"
                )));
            }
            if prev.is_none() {
                sa.pads.remove(&port);
            }
        }
        return Err(err);
    }

    for (handle, remainder) in [(&ha, remainder_a), (&hb, remainder_b)] {
        let session = server.session_mut(handle)?;
        session.time_remainder_frames = remainder;
        if clear_audio {
            session.audio.clear();
        }
    }

    let res_a = {
        let sa = server.session_mut(&ha)?;
        step_already_applied(sa, frames_a, input_a.as_ref())?
    };
    let res_b = {
        let sb = server.session_mut(&hb)?;
        step_already_applied(sb, frames_b, input_b.as_ref())?
    };

    let elapsed_a = res_a["elapsed_ms"].as_f64();
    let elapsed_b = res_b["elapsed_ms"].as_f64();
    let step_drift_ms = elapsed_a
        .zip(elapsed_b)
        .map(|(ea, eb)| ((eb - ea) * 100.0).round() / 100.0);

    let time_a = res_a["virtual_time_ms"].as_f64();
    let time_b = res_b["virtual_time_ms"].as_f64();
    let session_time_diff_ms = time_a
        .zip(time_b)
        .map(|(ta, tb)| ((tb - ta) * 100.0).round() / 100.0);

    Ok(json!({
        "a": res_a,
        "b": res_b,
        "step_drift_ms": step_drift_ms,
        "session_time_diff_ms": session_time_diff_ms,
    })
    .into())
}

pub(crate) fn pixel(server: &mut Server, args: &Args) -> Result<Output> {
    let (ha, hb) = pair_handles(server, args)?;
    let x = args.int("x").unwrap();
    let y = args.int("y").unwrap();
    let sample = |s: &mut Session| -> Result<[u8; 3]> {
        let pic = s.current_picture()?;
        if x >= u64::from(pic.width) || y >= u64::from(pic.height) {
            return Err(ToolError(format!(
                "Pixel is outside the {}x{} picture.",
                pic.width, pic.height
            )));
        }
        let i = usize::try_from((y * u64::from(pic.width) + x) * 3).unwrap();
        Ok(pic.rgb[i..i + 3].try_into().unwrap())
    };
    let a = sample(server.session_mut(&ha)?)?;
    let b = sample(server.session_mut(&hb)?)?;
    let delta = [0, 1, 2].map(|i| i16::from(b[i]) - i16::from(a[i]));
    Ok(json!({"x":x,"y":y,"a":a,"b":b,"delta_rgb":delta,"equal":a==b}).into())
}

pub(crate) fn palette(server: &mut Server, args: &Args) -> Result<Output> {
    let (ha, hb) = pair_handles(server, args)?;
    let mut analyze = |handle: &str, crop: &str| -> Result<_> {
        let mut pic = server.session_mut(handle)?.current_picture()?;
        if let Some(rect) = args.any(crop) {
            pic = visual::crop(&pic, Rect::from_value(rect)?)?;
        }
        Ok(visual::analyze_with_colors(&pic))
    };
    let (a, ca) = analyze(&ha, "crop_a")?;
    let (b, cb) = analyze(&hb, "crop_b")?;
    let shared = ca.keys().filter(|key| cb.contains_key(*key)).count();
    Ok(json!({"a":a,"b":b,"shared_colors":shared,"only_a":ca.len()-shared,"only_b":cb.len()-shared}).into())
}

pub(crate) fn frames(server: &mut Server, args: &Args) -> Result<Output> {
    let (ha, hb) = pair_handles(server, args)?;
    if let Some(path) = args.text("path") {
        preflight_output_path(path)?;
    }
    if let Some(diff_path) = args.text("diff_path") {
        preflight_output_path(diff_path)?;
    }
    let crop_a = args.any("crop_a").map(Rect::from_value).transpose()?;
    let crop_b = args.any("crop_b").map(Rect::from_value).transpose()?;
    let threshold = u8::try_from(args.int("threshold").unwrap_or(8))
        .map_err(|_| ToolError::new("`threshold` must be from 0 to 255."))?;
    let diff_gain = u8::try_from(args.count("diff_gain", 4, 16)?)
        .map_err(|_| ToolError::new("`diff_gain` must be from 1 to 16."))?;
    let scale = u32::try_from(args.count("scale", 1, 3)?)
        .map_err(|_| ToolError::new("`scale` must be from 1 to 3."))?;
    let opts = CompareOptions {
        trim_borders: args.flag("trim_borders", false),
        auto_align: args.flag("auto_align", false),
        offset_x: signed_i32(args, "offset_x", -64, 64)?,
        offset_y: signed_i32(args, "offset_y", -64, 64)?,
        threshold,
        diff_gain,
        include_diff: args.flag("include_diff", true),
        scale,
    };

    let (pic_a, label_a, meta_a) = {
        let sa = server.session_mut(&ha)?;
        let mut pic = sa.current_picture()?;
        if let Some(rect) = crop_a {
            pic = visual::crop(&pic, rect)?;
        }
        let tag = sa.name.as_deref().unwrap_or(&sa.info.system);
        let label = format!("A:{tag} F={}", sa.frame);
        let meta = json!({
            "session": sa.handle,
            "name": sa.name,
            "system": sa.info.system,
            "frame": sa.frame,
            "virtual_time_ms": sa.virtual_time_ms(),
            "sha256": hex(&Sha256::digest(&pic.rgb)),
        });
        (pic, label, meta)
    };

    let (pic_b, label_b, meta_b) = {
        let sb = server.session_mut(&hb)?;
        let mut pic = sb.current_picture()?;
        if let Some(rect) = crop_b {
            pic = visual::crop(&pic, rect)?;
        }
        let tag = sb.name.as_deref().unwrap_or(&sb.info.system);
        let label = format!("B:{tag} F={}", sb.frame);
        let meta = json!({
            "session": sb.handle,
            "name": sb.name,
            "system": sb.info.system,
            "frame": sb.frame,
            "virtual_time_ms": sb.virtual_time_ms(),
            "sha256": hex(&Sha256::digest(&pic.rgb)),
        });
        (pic, label, meta)
    };

    let result = visual::compare(&pic_a, &label_a, &pic_b, &label_b, opts)?;
    let composite_png = visual::encode_png(&result.composite)?;
    let path = args.text("path");
    let mut value = json!({
        "session_a": meta_a,
        "session_b": meta_b,
        "metrics": result.metrics,
        "composite_width": result.composite.width,
        "composite_height": result.composite.height,
    });
    if let Some(path) = path {
        write_file(path, &composite_png)?;
        value["path"] = path.into();
    }
    if let Some(diff_path) = args.text("diff_path") {
        let diff_png = visual::encode_png(&result.diff)?;
        write_file(diff_path, &diff_png)?;
        value["diff_path"] = diff_path.into();
    }
    Ok(Output {
        value,
        meta: None,
        image: args.flag("inline", path.is_none()).then_some(composite_png),
    })
}

pub(crate) fn compare_audio(server: &mut Server, args: &Args) -> Result<Output> {
    let (ha, hb) = pair_handles(server, args)?;
    if let Some(p) = args.text("path_a") {
        preflight_output_path(p)?;
    }
    if let Some(p) = args.text("path_b") {
        preflight_output_path(p)?;
    }
    if let Some(p) = args.text("mix_path") {
        preflight_output_path(p)?;
    }
    let start_ms = args.int("start_ms");
    let end_ms = args.int("end_ms");

    let (samples_a, native_a, meta_a) = {
        let sa = server.session_mut(&ha)?;
        let samples = sa.audio.slice_ms(start_ms, end_ms)?;
        let meta = json!({
            "session": sa.handle,
            "name": sa.name,
            "system": sa.info.system,
        });
        (samples, sa.audio.native_rate_hz, meta)
    };
    let (samples_b, native_b, meta_b) = {
        let sb = server.session_mut(&hb)?;
        let samples = sb.audio.slice_ms(start_ms, end_ms)?;
        let meta = json!({
            "session": sb.handle,
            "name": sb.name,
            "system": sb.info.system,
        });
        (samples, sb.audio.native_rate_hz, meta)
    };

    if samples_a.is_empty() && samples_b.is_empty() {
        return Err(ToolError::new(
            "Neither session has captured audio in that window. Step frames first.",
        ));
    }
    if samples_a.is_empty() {
        return Err(ToolError(format!(
            "Session `a` ({}) has no captured audio in that window. Step frames before comparing.",
            meta_a["name"]
                .as_str()
                .unwrap_or_else(|| meta_a["session"].as_str().unwrap_or("a"))
        )));
    }
    if samples_b.is_empty() {
        return Err(ToolError(format!(
            "Session `b` ({}) has no captured audio in that window. Step frames before comparing.",
            meta_b["name"]
                .as_str()
                .unwrap_or_else(|| meta_b["session"].as_str().unwrap_or("b"))
        )));
    }

    let mut value = json!({
        "session_a": meta_a,
        "session_b": meta_b,
        "comparison": audio::compare_pcm(&samples_a, native_a, &samples_b, native_b),
    });

    if let Some(path_a) = args.text("path_a") {
        let wav = audio::encode_wav(&samples_a)?;
        write_file(path_a, &wav)?;
        value["path_a"] = path_a.into();
    }
    if let Some(path_b) = args.text("path_b") {
        let wav = audio::encode_wav(&samples_b)?;
        write_file(path_b, &wav)?;
        value["path_b"] = path_b.into();
    }
    if let Some(mix_path) = args.text("mix_path") {
        let wav = audio::encode_split_stereo_wav(&samples_a, &samples_b)?;
        write_file(mix_path, &wav)?;
        value["mix_path"] = mix_path.into();
        value["mix_channels"] = "left=a, right=b".into();
    }
    Ok(value.into())
}

#[allow(clippy::too_many_lines)]
pub(crate) fn filmstrip(server: &mut Server, args: &Args) -> Result<Output> {
    let (ha, hb) = pair_handles(server, args)?;
    if let Some(path) = args.text("path") {
        preflight_output_path(path)?;
    }
    let crop_a = args.any("crop_a").map(Rect::from_value).transpose()?;
    let crop_b = args.any("crop_b").map(Rect::from_value).transpose()?;
    let count = usize::try_from(args.count("count", 4, MAX_FILMSTRIP_COUNT)?)
        .map_err(|_| ToolError::new("`count` must be from 2 to 12."))?;
    if count < 2 {
        return Err(ToolError::new("`count` must be from 2 to 12."));
    }
    let has_frames = args.has("every_frames");
    let has_ms = args.has("every_ms");
    if has_frames && has_ms {
        return Err(ToolError::new(
            "Give either `every_frames` or `every_ms`, not both.",
        ));
    }
    let every_ms = if has_ms {
        Some(args.count("every_ms", 250, 60_000)?)
    } else {
        None
    };
    let every_frames = args.count("every_frames", 15, 10_000)?;
    let trim_borders = args.flag("trim_borders", false);
    let include_diff = args.flag("include_diff", true);
    let threshold = u8::try_from(args.int("threshold").unwrap_or(8))
        .map_err(|_| ToolError::new("`threshold` must be from 0 to 255."))?;
    let diff_gain = u8::try_from(args.count("diff_gain", 4, 16)?)
        .map_err(|_| ToolError::new("`diff_gain` must be from 1 to 16."))?;

    let mut cells_a = Vec::with_capacity(count);
    let mut cells_b = Vec::with_capacity(count);
    let mut cells_diff = Vec::with_capacity(count);
    let mut step_metrics = Vec::with_capacity(count);
    let mut cell_size: Option<(u32, u32)> = None;
    let mut breakpoint_hit: Option<Value> = None;

    for i in 0..count {
        if i > 0 {
            let (fa, ra) = step_size(server.session_mut(&ha)?, every_ms, every_frames)?;
            let (fb, rb) = step_size(server.session_mut(&hb)?, every_ms, every_frames)?;
            server.session_mut(&ha)?.time_remainder_frames = ra;
            server.session_mut(&hb)?.time_remainder_frames = rb;
            if fa > 0 {
                let out = server.session_mut(&ha)?.run(fa, None)?;
                if let Some(hit) = out.halt {
                    let name = server.session_mut(&ha)?.name.clone();
                    breakpoint_hit = Some(json!({"session": ha, "name": name, "hit": hit}));
                    break;
                }
            }
            if fb > 0 {
                let out = server.session_mut(&hb)?.run(fb, None)?;
                if let Some(hit) = out.halt {
                    let name = server.session_mut(&hb)?.name.clone();
                    breakpoint_hit = Some(json!({"session": hb, "name": name, "hit": hit}));
                    break;
                }
            }
        }

        let (pic_a, frame_a, time_a, label_a) = {
            let sa = server.session_mut(&ha)?;
            let mut pic = sa.current_picture()?;
            if let Some(rect) = crop_a {
                pic = visual::crop(&pic, rect)?;
            }
            let tag = sa.name.as_deref().unwrap_or(&sa.info.system);
            (
                pic,
                sa.frame,
                sa.virtual_time_ms(),
                format!("A:{tag} F={}", sa.frame),
            )
        };
        let (pic_b, frame_b, time_b, label_b) = {
            let sb = server.session_mut(&hb)?;
            let mut pic = sb.current_picture()?;
            if let Some(rect) = crop_b {
                pic = visual::crop(&pic, rect)?;
            }
            let tag = sb.name.as_deref().unwrap_or(&sb.info.system);
            (
                pic,
                sb.frame,
                sb.virtual_time_ms(),
                format!("B:{tag} F={}", sb.frame),
            )
        };

        let cmp = visual::compare(
            &pic_a,
            &label_a,
            &pic_b,
            &label_b,
            CompareOptions {
                trim_borders,
                threshold,
                diff_gain,
                include_diff: false,
                scale: 1,
                ..CompareOptions::default()
            },
        )?;

        let (cell_w, cell_h) = *cell_size.get_or_insert((cmp.diff.width, cmp.diff.height));
        let view_a = if trim_borders {
            visual::horizontal_active_bounds(&pic_a, 4)
                .and_then(|r| visual::crop(&pic_a, r).ok())
                .unwrap_or(pic_a)
        } else {
            pic_a
        };
        let view_b = if trim_borders {
            visual::horizontal_active_bounds(&pic_b, 4)
                .and_then(|r| visual::crop(&pic_b, r).ok())
                .unwrap_or(pic_b)
        } else {
            pic_b
        };
        cells_a.push((label_a, visual::resize_nearest(&view_a, cell_w, cell_h)));
        cells_b.push((label_b, visual::resize_nearest(&view_b, cell_w, cell_h)));
        cells_diff.push(visual::resize_nearest(&cmp.diff, cell_w, cell_h));
        step_metrics.push(json!({
            "index": i,
            "frame_a": frame_a,
            "frame_b": frame_b,
            "virtual_time_ms_a": time_a,
            "virtual_time_ms_b": time_b,
            "mae_rgb": cmp.metrics["mae_rgb"],
            "psnr_db": cmp.metrics["psnr_db"],
            "diff_pixel_pct": cmp.metrics["diff_pixel_pct"],
        }));
    }

    let strip = visual::render_filmstrip(
        &cells_a,
        &cells_b,
        include_diff.then_some(cells_diff.as_slice()),
    );
    let png = visual::encode_png(&strip)?;
    let path = args.text("path");
    let mut value = json!({
        "requested_count": count,
        "count": cells_a.len(),
        "stopped_early": breakpoint_hit.is_some(),
        "breakpoint_hit": breakpoint_hit,
        "width": strip.width,
        "height": strip.height,
        "steps": step_metrics,
    });
    if let Some(path) = path {
        write_file(path, &png)?;
        value["path"] = path.into();
    }
    Ok(Output {
        value,
        meta: None,
        image: args.flag("inline", path.is_none()).then_some(png),
    })
}

fn restore_find_snapshot(
    server: &mut Server,
    search_handle: &str,
    best_frame: u64,
    saved_remainder: FrameRemainder,
    state: Vec<u8>,
    pic: crate::Picture,
) -> Result<()> {
    let ss = server.session_mut(search_handle)?;
    match &mut ss.machine {
        Backend::Native(port) => port.restore(state, Some((best_frame, Some(&pic))))?,
        machine => machine.load_state(state)?,
    }
    ss.clear_mapping_history();
    ss.frame = best_frame;
    ss.time_remainder_frames = saved_remainder;
    ss.restored_picture = Some(pic);
    ss.audio.clear();
    ss.stopped = None;
    ss.forget_condition_faults();
    ss.seen.clear();
    ss.turning.extend(ss.pads.keys().copied());
    if matches!(ss.machine, Backend::Native(_)) {
        for (port, mask) in ss.pads.clone() {
            ss.send_pad(port, mask)?;
        }
    }
    Ok(())
}

/// Search forward on one session to find the frame that best visually matches
/// the other session's current frame (optionally masking HUD/credit regions).
#[allow(clippy::too_many_lines)]
pub(crate) fn find_frame(server: &mut Server, args: &Args) -> Result<Output> {
    let (ha, hb) = pair_handles(server, args)?;
    let search_side = args.text("search").unwrap_or("a");
    let (search_handle, ref_handle) = match search_side {
        "a" | "A" => (ha.clone(), hb.clone()),
        "b" | "B" => (hb.clone(), ha.clone()),
        other => {
            return Err(ToolError(format!(
                "`search` must be `a` or `b`, not `{other}`."
            )));
        }
    };
    let max_frames = args.count("max_frames", 120, MAX_FIND_FRAMES)?;
    let stride = args.count("stride", 1, 16)?;
    let top_k = usize::try_from(args.count("top_k", 5, 10)?)
        .map_err(|_| ToolError::new("`top_k` must be from 1 to 10."))?;
    let threshold = u8::try_from(args.int("threshold").unwrap_or(8))
        .map_err(|_| ToolError::new("`threshold` must be from 0 to 255."))?;
    let restore_best = args.flag("restore_best", true);
    if restore_best && let Backend::Native(port) = &server.session_mut(&search_handle)?.machine {
        port.require("state")?;
    }
    let crop_a = args.any("crop_a").map(Rect::from_value).transpose()?;
    let crop_b = args.any("crop_b").map(Rect::from_value).transpose()?;
    let exclude: Vec<Rect> = match args.any("exclude_regions") {
        None => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(Rect::from_value)
            .collect::<Result<Vec<_>>>()?,
        Some(_) => {
            return Err(ToolError::new(
                "`exclude_regions` must be an array of {x, y, width, height} rectangles.",
            ));
        }
    };

    let (ref_crop, search_crop) = if search_handle == ha {
        (crop_b, crop_a)
    } else {
        (crop_a, crop_b)
    };

    let (ref_pic, ref_frame) = {
        let sr = server.session_mut(&ref_handle)?;
        let mut pic = sr.current_picture()?;
        if let Some(rect) = ref_crop {
            pic = visual::crop(&pic, rect)?;
        }
        (pic, sr.frame)
    };

    let (start_frame, saved_remainder) = {
        let ss = server.session_mut(&search_handle)?;
        (ss.frame, ss.time_remainder_frames)
    };
    let mut candidates: Vec<(f64, f64, u64, Option<f64>)> = Vec::new();
    let mut best_snapshot: Option<(f64, f64, u64, Vec<u8>, crate::Picture)> = None;
    let mut ran = 0u64;
    let mut breakpoint_hit: Option<Value> = None;

    // Evaluate frame 0 (current position) and then advance in `stride` steps.
    loop {
        let capture = {
            let ss = server.session_mut(&search_handle)?;
            ss.current_picture().and_then(|native_pic| {
                let scored_pic = match search_crop {
                    Some(rect) => visual::crop(&native_pic, rect)?,
                    None => native_pic.clone(),
                };
                Ok((native_pic, scored_pic, ss.frame, ss.virtual_time_ms()))
            })
        };
        let (native_pic, scored_pic, frame, vms) = match capture {
            Ok(v) => v,
            Err(err) => {
                if let Some((_, _, best_frame, state, pic)) = best_snapshot {
                    let _ = restore_find_snapshot(
                        server,
                        &search_handle,
                        best_frame,
                        saved_remainder,
                        state,
                        pic,
                    );
                }
                return Err(err);
            }
        };
        let (mae, diff_pct, compared_pixels) =
            visual::masked_mae(&ref_pic, &scored_pic, &exclude, threshold);
        if compared_pixels == 0 {
            if let Some((_, _, best_frame, state, pic)) = best_snapshot {
                let _ = restore_find_snapshot(
                    server,
                    &search_handle,
                    best_frame,
                    saved_remainder,
                    state,
                    pic,
                );
            }
            return Err(ToolError::new(
                "`exclude_regions` masked out every pixel; nothing left to compare.",
            ));
        }
        candidates.push((mae, diff_pct, frame, vms));
        let is_better = match &best_snapshot {
            None => true,
            Some((best_mae, best_pct, _, _, _)) => {
                mae < *best_mae || ((mae - *best_mae).abs() <= 1e-9 && diff_pct < *best_pct)
            }
        };
        if is_better && restore_best {
            let ss = server.session_mut(&search_handle)?;
            match ss.machine.save_state() {
                Ok(state) => best_snapshot = Some((mae, diff_pct, frame, state, native_pic)),
                // Emulated sessions can refuse checkpoints at some cuts.
                Err(_) if matches!(ss.machine, Backend::Host(_)) => {}
                Err(error) => return Err(error),
            }
        }
        if ran >= max_frames {
            break;
        }
        let step = stride.min(max_frames - ran);
        let out = match server.session_mut(&search_handle)?.run(step, None) {
            Ok(out) => out,
            Err(err) => {
                if let Some((_, _, best_frame, state, pic)) = best_snapshot {
                    let _ = restore_find_snapshot(
                        server,
                        &search_handle,
                        best_frame,
                        saved_remainder,
                        state,
                        pic,
                    );
                }
                return Err(err);
            }
        };
        ran += out.frames;
        if let Some(hit) = out.halt {
            breakpoint_hit = Some(hit);
            break;
        }
    }

    candidates.sort_by(|x, y| {
        x.0.total_cmp(&y.0)
            .then_with(|| x.1.total_cmp(&y.1))
            .then_with(|| x.2.cmp(&y.2))
    });

    let mut restored_frame = None;
    if restore_best && let Some((_, _, best_frame, state, pic)) = best_snapshot {
        restore_find_snapshot(
            server,
            &search_handle,
            best_frame,
            saved_remainder,
            state,
            pic,
        )?;
        restored_frame = Some(best_frame);
    }

    let top: Vec<Value> = candidates
        .into_iter()
        .take(top_k)
        .map(|(mae, diff_pct, frame, vms)| {
            json!({
                "frame": frame,
                "offset_frames": frame.saturating_sub(start_frame),
                "virtual_time_ms": vms,
                "mae_rgb": mae,
                "diff_pixel_pct": diff_pct,
            })
        })
        .collect();

    Ok(json!({
        "searched": search_side,
        "searched_session": search_handle,
        "reference_session": ref_handle,
        "reference_frame": ref_frame,
        "start_frame": start_frame,
        "frames_searched": ran,
        "restored_frame": restored_frame,
        "breakpoint_hit": breakpoint_hit,
        "best": top.first().cloned(),
        "top_matches": top,
    })
    .into())
}
