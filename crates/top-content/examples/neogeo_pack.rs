// SPDX-License-Identifier: MPL-2.0
//! Pack region files into a prepared Neo Geo image, or print an image's manifest.
//!
//! ```text
//! neogeo_pack pack OUT RECIPE CART_RAM_BYTES [P=file] [S=file] [M1=file] [VA=file] [VB=file] [C=file]
//! neogeo_pack manifest IMAGE
//! neogeo_pack music-neo OUT SONG.topsong [SUBSONG]
//! ```
//!
//! `manifest` decodes and verifies the image, then prints the canonical text
//! manifest. Used by `testroms/neogeo/Makefile`.

use std::process::ExitCode;
use top_content::neogeo::{PreparedImage, Region};

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [cmd, out, recipe, ram, regions @ ..] if cmd == "pack" => {
            let ram: u32 = ram.parse().map_err(|e| format!("CART_RAM_BYTES: {e}"))?;
            let mut image = PreparedImage::new(recipe, ram).map_err(|e| e.to_string())?;
            for spec in regions {
                let (name, path) = spec
                    .split_once('=')
                    .ok_or_else(|| format!("expected NAME=file, got {spec}"))?;
                let region = Region::ALL
                    .into_iter()
                    .find(|r| r.name() == name)
                    .ok_or_else(|| format!("unknown region {name}"))?;
                let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                image.set_region(region, bytes).map_err(|e| e.to_string())?;
            }
            std::fs::write(out, image.encode()).map_err(|e| format!("{out}: {e}"))
        }
        [cmd, path] if cmd == "manifest" => {
            let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let image = PreparedImage::decode(&bytes).map_err(|e| e.to_string())?;
            print!("{}", image.manifest().to_text());
            Ok(())
        }
        [cmd, out, song_path] | [cmd, out, song_path, _] if cmd == "music-neo" => {
            let subsong: usize = args
                .get(3)
                .map(|s| s.parse().map_err(|e| format!("SUBSONG: {e}")))
                .transpose()?
                .unwrap_or(0);
            let song = top_music::format::load_song(std::path::Path::new(song_path))
                .map_err(|e| format!("{song_path}: {e}"))?;
            let neo = top_content::neogeo::export_music_neo(&song, subsong, None)
                .map_err(|e| e.to_string())?;
            std::fs::write(out, neo).map_err(|e| format!("{out}: {e}"))
        }
        _ => Err("usage: neogeo_pack pack OUT RECIPE CART_RAM_BYTES [REGION=file ...] | neogeo_pack manifest IMAGE | neogeo_pack music-neo OUT SONG.topsong [SUBSONG]".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("neogeo_pack: {message}");
            ExitCode::FAILURE
        }
    }
}
