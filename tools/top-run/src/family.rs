// SPDX-License-Identifier: MPL-2.0
//! Every declared family that starts through `top_runtime::family`.

use std::{ffi::OsString, path::PathBuf};

use top_content::{FamilyChoice, Source};
use top_runtime::tool::{self, Frame, short};

pub(super) const USAGE: &str = "top-run --family KEY IMAGE FRAMES [--bios-dir DIR]";

pub(super) fn dispatch(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let key = args.next().ok_or(USAGE)?;
    let family = tool::family(key.to_str().ok_or(USAGE)?)?;
    let path = PathBuf::from(args.next().ok_or(USAGE)?);
    let frames: u64 = args
        .next()
        .and_then(|count| count.to_str()?.parse().ok())
        .ok_or(USAGE)?;
    let mut firmware = PathBuf::new();
    while let Some(flag) = args.next() {
        if flag != "--bios-dir" {
            return Err(USAGE.into());
        }
        firmware = args.next().ok_or(USAGE)?.into();
    }
    let config = top_runtime::config::Config::default();
    let runtime = top_runtime::family::starting(family).ok_or(USAGE)?;
    let start = if let Some(result) = runtime.whole_set(&path, &firmware, &config, true, None) {
        let content = result.map_err(|e| e.to_string())?;
        runtime.prepare(&top_runtime::start::StartRequest {
            config: &config,
            key: "",
            content: &content,
            firmware: &firmware,
        })
    } else {
        let (image, _, _) = Source::file(&path)
            .read_family(FamilyChoice::Explicit(family), None)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        tool::prepare(family, &image, &firmware)
    }
    .map_err(|error| error.to_string())?;
    let mut session = start.session().map_err(|error| error.to_string())?;
    let mut last = Frame::default();
    for index in 0..frames {
        last = tool::run_frame(session.as_mut(), &last)?;
        let picture = last.picture.as_ref().map_or(0, short);
        println!(
            "{} frame={index} size={}x{} picture={picture:016x} sound={:016x}",
            family.key(),
            last.width,
            last.height,
            short(&last.sound),
        );
    }
    Ok(())
}
