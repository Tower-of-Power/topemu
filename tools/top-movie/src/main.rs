// SPDX-License-Identifier: MPL-2.0
//! `top-movie`: describe a movie, drop what is not part of it, or make one of
//! another program's (ADR-0042 §2.14).
//!
//! The tool reads the container only. It knows no machine, so it cannot say
//! whether a movie plays. Text that comes from a file is printed escaped.
mod fm2;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::process::ExitCode;

use top_workbench::{
    BenchMovie, Console, MAX_MOVIE_FILE_BYTES, Manifest, Medium, MovieStart, SeatManifest,
};

const USAGE: &str = "Usage:
  top-movie info <movie.topmovie>
  top-movie strip <movie.topmovie> -o out.topmovie  (out must not exist)
  top-movie import fm2 <movie.fm2> -o out.topmovie  (out must not exist)

An imported movie belongs to no machine yet and has nothing to compare with.";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match run(&args) {
        Ok(text) => match io::stdout().write_all(text.as_bytes()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        },
        Err(message) => {
            eprintln!("top-movie: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[OsString]) -> Result<String, String> {
    match args {
        [command, input] if command == "info" => read(Path::new(input)).map(|movie| info(&movie)),
        [command, input, flag, output] if command == "strip" && flag == "-o" => {
            let bytes = strip(read(Path::new(input))?)?;
            write(Path::new(output), &bytes)?;
            Ok(String::new())
        }
        [command, format, input, flag, output]
            if command == "import" && format == "fm2" && flag == "-o" =>
        {
            let bytes = import_fm2(Path::new(input))?;
            write(Path::new(output), &bytes)?;
            Ok(String::new())
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn read(path: &Path) -> Result<BenchMovie, String> {
    let bytes = read_bounded(path, MAX_MOVIE_FILE_BYTES)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    BenchMovie::decode(&bytes)
        .map_err(|error| format!("{}: not a readable movie: {error:?}", path.display()))
}

fn read_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a regular file",
        ));
    }
    if meta.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "the movie file is {} bytes, more than the {limit} byte limit",
                meta.len()
            ),
        ));
    }
    let hint = usize::try_from(meta.len().min(1024 * 1024)).unwrap_or(0);
    let mut bytes = Vec::with_capacity(hint);
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the movie file exceeds the {limit} byte limit"),
        ));
    }
    Ok(bytes)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn import_fm2(path: &Path) -> Result<Vec<u8>, String> {
    let name = path.display();
    let bytes =
        read_bounded(path, MAX_MOVIE_FILE_BYTES).map_err(|error| format!("{name}: {error}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{name}: not an FM2 text"))?;
    let movie = fm2::parse_fm2(&text)
        .and_then(|movie| fm2::import(&movie))
        .map_err(|error| format!("{name}: {error}"))?;
    movie
        .encode()
        .map_err(|defect| format!("the movie cannot be written: {defect:?}"))
}

/// Keep the manifest, the start, the end and the log.
fn strip(movie: BenchMovie) -> Result<Vec<u8>, String> {
    let mut kept = BenchMovie::new(movie.manifest, movie.start);
    kept.end = movie.end;
    kept.log = movie.log;
    kept.encode()
        .map_err(|defect| format!("the movie cannot be written: {defect:?}"))
}

fn info(movie: &BenchMovie) -> String {
    let mut out = String::new();
    let start = match &movie.start {
        MovieStart::PowerOn { .. } => "power-on".to_owned(),
        MovieStart::Cut(file) => format!("saved bench at turn {}", file.turns),
        MovieStart::Reference { sha256, turns } => {
            format!("bench file {} at turn {turns}, kept elsewhere", hex(sha256))
        }
    };
    line(&mut out, 0, "start", &start);
    line(&mut out, 0, "end", &format!("turn {}", movie.end));
    let turns = movie.end.saturating_sub(movie.start.turns());
    line(&mut out, 0, "turns", &turns.to_string());
    line(
        &mut out,
        0,
        "records",
        &movie.log.records().len().to_string(),
    );
    line(&mut out, 0, "anchors", &movie.anchors.len().to_string());
    line(&mut out, 0, "keyframes", &movie.keyframes.len().to_string());
    if let Some(counters) = &movie.counters {
        line(&mut out, 0, "rerecords", &counters.rerecords.to_string());
        for (seat, lag) in counters.lag.iter().enumerate() {
            let lag = lag.map_or_else(|| "not known".to_owned(), |turns| turns.to_string());
            line(&mut out, 0, &format!("lag of seat {}", seat + 1), &lag);
        }
    }
    for (key, value) in &movie.metadata {
        line(
            &mut out,
            0,
            &format!("about {key:?}"),
            &format!("{value:?}"),
        );
    }
    for (tag, bytes) in &movie.others {
        let text = format!("{}, {} bytes", tag.escape_ascii(), bytes.len());
        line(&mut out, 0, "unknown section", &text);
    }
    match &movie.manifest {
        Manifest::Unbound => line(&mut out, 0, "machines", "not bound"),
        Manifest::Unknown(identity) => {
            let text = format!("{} seats, contents not recorded", identity.seats.len());
            line(&mut out, 0, "machines", &text);
        }
        Manifest::Bound { identity, seats } => {
            line(&mut out, 0, "cables", &identity.cables.len().to_string());
            for (index, seat) in seats.iter().enumerate() {
                seat_info(&mut out, index + 1, seat);
            }
        }
    }
    out
}

fn seat_info(out: &mut String, number: usize, seat: &SeatManifest) {
    line(
        out,
        0,
        &format!("seat {number}"),
        &format!("{:?}", seat.system),
    );
    let law = &seat.law;
    line(
        out,
        1,
        "law",
        &format!(
            "core {:?}, profile {:?}, epoch {}, schema {:016x}, field cut {}",
            law.core, law.profile, law.epoch, law.schema, law.field_cut
        ),
    );
    for entry in &seat.entries {
        let default = if entry.default { " (default)" } else { "" };
        line(
            out,
            1,
            &format!("{:?}", entry.kind),
            &format!("{:?} = {:?}{default}", entry.id, entry.value),
        );
    }
    for console in &seat.consoles {
        console_info(out, console);
    }
}

fn console_info(out: &mut String, console: &Console) {
    line(out, 1, "console", &format!("{:?}", console.name));
    for medium in &console.media {
        line(out, 2, "medium", &medium_text(medium));
    }
    for medium in &console.firmware {
        line(out, 2, "firmware", &medium_text(medium));
    }
    for image in &console.durable {
        let text = format!(
            "{:?} {}, {} bytes",
            image.role,
            hex(&image.sha256),
            image.bytes.len()
        );
        line(out, 2, "save memory", &text);
    }
    for (key, value) in &console.boot {
        line(out, 2, &format!("boot {key:?}"), &hex(value));
    }
}

fn medium_text(medium: &Medium) -> String {
    format!(
        "{:?} {:?} {}, {} bytes",
        medium.role,
        medium.scheme,
        hex(&medium.digest),
        medium.size
    )
}

fn line(out: &mut String, depth: usize, name: &str, value: &str) {
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str(name);
    out.push_str(": ");
    out.push_str(value);
    out.push('\n');
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing to a string does not fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use top_workbench::{BenchMovie, InputRouter, Manifest, MovieStart};

    use super::{info, run, strip};

    fn movie() -> BenchMovie {
        let start = MovieStart::PowerOn {
            router: InputRouter::default(),
        };
        let mut movie = BenchMovie::new(Manifest::Unbound, start);
        movie.end = 12;
        movie
            .metadata
            .push(("title".to_owned(), "a\u{1b}[2Jb".to_owned()));
        movie
    }

    #[test]
    fn strip_keeps_what_the_movie_is() {
        let movie = movie();
        let stripped = BenchMovie::decode(&strip(movie.clone()).unwrap()).unwrap();
        assert_eq!(stripped.manifest, movie.manifest);
        assert_eq!(stripped.start, movie.start);
        assert_eq!(stripped.end, movie.end);
        assert_eq!(stripped.log, movie.log);
        assert!(stripped.metadata.is_empty());
    }

    #[test]
    fn info_never_prints_control_characters_of_the_file() {
        let text = info(&movie());
        assert!(text.contains("turns: 12\n"));
        assert!(text.contains("machines: not bound\n"));
        assert!(!text.contains('\u{1b}'));
    }

    #[test]
    fn a_wrong_command_line_shows_the_usage() {
        assert!(run(&[]).unwrap_err().starts_with("Usage:"));
        assert!(run(&["strip".into(), "a".into()]).is_err());
    }

    /// A folder of one test, which goes also when the test panics.
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_fm2_movie_becomes_a_movie_file_and_a_refused_one_writes_nothing() {
        let dir = std::env::temp_dir().join(format!("top-movie-fm2-{}", std::process::id()));
        // A run that was stopped may have left it.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let scratch = Scratch(dir);
        let dir = &scratch.0;
        let import = |text: &str, output: &std::path::Path| {
            let input = dir.join("in.fm2");
            std::fs::write(&input, text).unwrap();
            let args = ["import".into(), "fm2".into(), input.into(), "-o".into()];
            run(&[&args[..], &[output.into()]].concat())
        };
        let good = dir.join("good.topmovie");
        let done = import(
            "version 3\npalFlag 0\nport0 1\nport1 1\n|0|.......A|........||\n",
            &good,
        );
        let movie = super::read(&good);
        let bad = dir.join("bad.topmovie");
        let refused = import("version 3\npalFlag 0\nport0 1\nport1 1\nFDS 1\n", &bad);
        let written = bad.exists();
        done.unwrap();
        assert_eq!(movie.unwrap().end, 1);
        assert!(refused.unwrap_err().contains("Disk System"));
        assert!(!written);
    }

    #[test]
    fn an_oversized_movie_file_is_refused_without_reading_it_whole() {
        let dir = std::env::temp_dir().join(format!("top-movie-size-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("huge.topmovie");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(super::MAX_MOVIE_FILE_BYTES + 1).unwrap();
        drop(file);
        let error = super::read(&path).unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(error.contains("byte limit"), "{error}");
    }
}
