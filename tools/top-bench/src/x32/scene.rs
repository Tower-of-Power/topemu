// SPDX-License-Identifier: MPL-2.0
use super::{
    CONTROL, CoreSession, FrameOutputs, RunOutcome, Sink, Value, VideoOut, black_box, env, fs,
    json, load, sha,
};
use std::collections::BTreeMap;
use std::io::Write;

fn schedule(row: &str) -> BTreeMap<u32, u16> {
    let doc: Value = serde_json::from_str(include_str!(
        "../../../../testroms/x32/boundary/movies.json"
    ))
    .unwrap();
    let scene = doc["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == row)
        .unwrap();
    scene["movie"]
        .as_array()
        .unwrap()
        .iter()
        .map(|edge| {
            let mask = edge[1]
                .as_str()
                .unwrap()
                .split('+')
                .map(|key| match key {
                    "-" => 0,
                    "Start" => 8,
                    "A" => 2,
                    "B" => 1,
                    "C" => 256,
                    "Up" => 16,
                    "Down" => 32,
                    "Left" => 64,
                    "Right" => 128,
                    _ => panic!("input"),
                })
                .fold(0, |a, b| a | b);
            (u32::try_from(edge[0].as_u64().unwrap()).unwrap(), mask)
        })
        .collect()
}
fn observe_picture(
    pic: top_host_api::FrameRef<'_>,
    shots: Option<&std::path::Path>,
    field: u32,
) -> usize {
    if let Some(dir) = shots {
        let mut out =
            std::io::BufWriter::new(fs::File::create(dir.join(format!("{field}.ppm"))).unwrap());
        writeln!(out, "P6\n{} {}\n255", pic.width, pic.height).unwrap();
        for row in pic
            .pixels
            .chunks_exact(pic.pitch as usize)
            .take(pic.height as usize)
        {
            for pixel in row[..pic.width as usize * 4].chunks_exact(4) {
                out.write_all(&[pixel[2], pixel[1], pixel[0]]).unwrap();
            }
        }
    }
    pic.pixels
        .chunks_exact(4)
        .filter(|pixel| pixel[..3] != [0; 3])
        .count()
}

pub(super) fn run() {
    let args: Vec<_> = env::args().collect();
    let row = &args[2];
    let length: u32 = args[3].parse().unwrap();
    let (mut session, ids) = load(row);
    let mut movie = super::movie().unwrap_or_else(|| schedule(row));
    if env::var_os("TOP_X32_NEUTRAL").is_some() && row == "star-wars" {
        movie.retain(|&f, _| f < 2500);
    }
    let all_pictures = env::var_os("TOP_X32_ALL_PICTURES").is_some();
    let mut observations = Vec::new();
    let mut pcm = Sink::default();
    let mut pixels = 0u64;
    let mut incomplete = 0;
    let shots = env::var_os("TOP_X32_SHOTS").map(std::path::PathBuf::from);
    for f in 0..length {
        if let Some(&v) = movie.get(&f) {
            session.sample_pad(0, v).unwrap();
        }
        let mut eff = Sink::default();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut pcm,
            effects: &mut eff,
        };
        let r = session.run_frame(CONTROL, &mut out);
        assert!(
            matches!(r, RunOutcome::FrameDone),
            "field {f}, tick {}, {r:?}",
            session.cut().edge
        );
        let VideoOut::Software(pic) = out.video else {
            panic!("no video at {f}")
        };
        if !pic.field.is_some_and(|i| i.complete) {
            incomplete += 1;
        }
        pixels += u64::from(pic.width) * u64::from(pic.height);
        black_box(pic.pixels);
        if all_pictures
            || (720..752).contains(&f)
            || (988..1020).contains(&f)
            || (2496..2560).contains(&f)
            || length <= 64
        {
            observations.push((f, sha(pic.pixels)));
        }
        if f % 60 == 0 || f < 4 || [511, 571, 751, 1351, 2169, 2501].contains(&f) {
            let nonblack = observe_picture(pic, shots.as_deref(), f);
            println!(
                "{f} {nonblack} {:?} {:?}",
                session.benchmark_retirements(),
                session.digests()
            );
        }
    }
    let report = json!({"row":row,"media":ids,"end":session.cut().edge,"fields":length,
        "retirements":session.benchmark_retirements(),"pixels":pixels,"pcm_frames":pcm.frames,"incomplete":incomplete,
        "pictures":observations,"digests":format!("{:?}", session.digests()),"surface":format!("{:?}",session.surface_digest())});
    fs::write(
        env::var_os("TOP_X32_REPORT").expect("TOP_X32_REPORT"),
        report.to_string(),
    )
    .unwrap();
}
