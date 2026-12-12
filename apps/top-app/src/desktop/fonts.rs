// SPDX-License-Identifier: MPL-2.0
use std::{fs, path::PathBuf};

pub(super) fn system_cjk() -> Vec<(Vec<u8>, u32)> {
    let mut seen = std::collections::HashSet::new();
    candidates()
        .into_iter()
        .filter_map(|(path, index)| {
            if !seen.insert(path.clone()) {
                return None;
            }
            fs::read(path).ok().map(|bytes| (bytes, index))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn candidates() -> Vec<(PathBuf, u32)> {
    [
        "ja:charset=3042",
        "zh-cn:charset=4e2d",
        "zh-tw:charset=570b",
        "ko:charset=ac00",
    ]
    .into_iter()
    .filter_map(|query| {
        let output = std::process::Command::new("fc-match")
            .args([
                "--format",
                "%{file}\n%{index}\n%{charset}\n",
                &format!(":lang={query}"),
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = std::str::from_utf8(&output.stdout).ok()?;
        let mut lines = stdout.lines();
        let path = PathBuf::from(lines.next()?);
        // Fontconfig stores named-instance bits above the collection index.
        let index = lines.next()?.parse::<u32>().ok()? & 0xffff;
        let wanted = u32::from_str_radix(query.split_once('=')?.1, 16).ok()?;
        let covers = lines.next()?.split_ascii_whitespace().any(|range| {
            let (lo, hi) = range.split_once('-').unwrap_or((range, range));
            u32::from_str_radix(lo, 16).is_ok_and(|lo| lo <= wanted)
                && u32::from_str_radix(hi, 16).is_ok_and(|hi| wanted <= hi)
        });
        covers.then_some((path, index))
    })
    .collect()
}

#[cfg(target_os = "windows")]
fn candidates() -> Vec<(PathBuf, u32)> {
    let Some(windows) = std::env::var_os("WINDIR") else {
        return Vec::new();
    };
    let fonts = PathBuf::from(windows).join("Fonts");
    ["YuGothR.ttc", "msyh.ttc", "msjh.ttc", "malgun.ttf"]
        .map(|name| (fonts.join(name), 0))
        .into()
}

#[cfg(target_os = "macos")]
fn candidates() -> Vec<(PathBuf, u32)> {
    let fonts = PathBuf::from("/System/Library/Fonts");
    [
        "ヒラギノ角ゴシック W3.ttc",
        "PingFang.ttc",
        "AppleSDGothicNeo.ttc",
    ]
    .map(|name| (fonts.join(name), 0))
    .into()
}
