// SPDX-License-Identifier: MPL-2.0
//! PERF-10. Time the machine phases and renderer separately. Hashing and
//! lockstep checks run outside all measured intervals, including warm-up.

use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use top_core::dc::{
    Sh4PlayConfig, Sh4PlayEngine,
    machine::Caller,
    play::census::{Census, Mode},
};
use top_gfx::pvr2::{
    GpuTextureAtlas, Pvr2RenderOptions, RendererBudgetReport, TileScalingReport,
    corpus::CensusScene,
};
use top_jit::{Sh4NativeBlocks, Sh4NativeConfig};

pub(super) struct Options {
    pub warmup: u32,
    pub fields: u32,
    pub json: Option<std::path::PathBuf>,
}

#[derive(Default)]
struct Audio {
    start: Cell<Option<Instant>>,
    elapsed: Cell<Duration>,
    pcm: RefCell<Vec<[i16; 2]>>,
}

impl Caller for Audio {
    fn sample_start(&self) {
        self.start.set(Some(Instant::now()));
    }

    fn sample_end(&self, pcm: [i16; 2]) {
        self.elapsed
            .set(self.elapsed.get() + self.start.take().unwrap().elapsed());
        self.pcm.borrow_mut().push(pcm);
    }
}

type FieldState = ([u64; 2], Vec<[i16; 2]>);

#[derive(Default)]
struct Reference {
    cuts: Vec<FieldState>,
    pixels: Vec<u8>,
}

#[derive(Default)]
struct Budget {
    cpu: [Duration; 2],
    audio: Duration,
    translation: Duration,
    atlas: Duration,
    tiles: TileScalingReport,
    total: Duration,
}

impl Budget {
    fn report(&self, fields: u32) -> Value {
        let ms = |time: Duration| time.as_secs_f64() * 1000. / f64::from(fields);
        json!({
            "sh4": ms(self.cpu[0]), "memory_sq": ms(self.cpu[1]),
            "aica": ms(self.audio), "translation": ms(self.translation),
            "atlas": ms(self.atlas), "tiles": ms(self.tiles.elapsed),
            "total": ms(self.total), "over_budget": ms(self.total) - 1000./60.,
        })
    }
}

/// The block engine with host code. Only [`Mode::Native`] uses it.
fn native_engine() -> Result<Sh4PlayEngine, String> {
    let backend = Sh4NativeBlocks::new(Sh4NativeConfig::new())
        .map_err(|e| format!("native SH-4 backend unavailable: {e:?}"))?;
    let mut engine = Sh4PlayEngine::new(Sh4PlayConfig::new().with_native(true));
    engine.set_native_blocks(Some(Box::new(backend)));
    Ok(engine)
}

fn run_board(
    machine: &mut Census,
    engine: &mut Sh4PlayEngine,
    field: u32,
    mut timed: Option<&mut Budget>,
) -> Result<FieldState, String> {
    let mut audio = Audio::default();
    let mut cuts = [0; 2];
    for (i, memory) in [false, true].into_iter().enumerate() {
        let start = Instant::now();
        machine
            .run_phase(
                field,
                memory,
                &mut audio,
                |driver, chip, bus, policy, limit| {
                    let mut executor = engine.bind_with_policy(chip, bus, policy);
                    Some(
                        driver
                            .step(&mut executor, limit)
                            .expect("native SH-4 schedule"),
                    )
                },
            )
            .map_err(|e| format!("field {field}: {e:?}"))?;
        let elapsed = start.elapsed();
        if let Some(budget) = &mut timed {
            let sound = audio.elapsed.take();
            budget.audio += sound;
            budget.cpu[i] += elapsed.saturating_sub(sound);
            budget.total += elapsed;
        }
        cuts[i] = machine.state().map_err(|e| format!("{e:?}"))?;
    }
    Ok((cuts, audio.pcm.into_inner()))
}

fn measure(
    opts: &Options,
    mode: Mode,
    workers: usize,
    scale: u8,
    scene: &CensusScene,
    reference: &mut Reference,
) -> Result<(Budget, Value), String> {
    let mut machine = Census::new(mode);
    let mut engine = if mode == Mode::Native {
        native_engine()?
    } else {
        Sh4PlayEngine::with_defaults()
    };
    let mut atlas = GpuTextureAtlas::new();
    let options = Pvr2RenderOptions::play_factor(scale).map_err(|e| e.to_string())?;
    // Enhanced output has its own serial oracle. Only 1x claims Exact parity.
    let enhanced = if scale > 1 {
        Some(
            options
                .render_snapshot(
                    &scene.snapshot(),
                    CensusScene::SIZE,
                    &mut GpuTextureAtlas::new(),
                    &mut top_gfx::draw3d::SoftwareFallbackBackend::default(),
                )
                .map_err(|e| e.to_string())?
                .frame
                .rgba8,
        )
    } else {
        None
    };
    let mut budget = Budget::default();
    budget.tiles.workers = workers;
    let count = opts
        .fields
        .checked_add(opts.warmup)
        .ok_or("too many fields")?;
    for field in 1..=count {
        let timed = field > opts.warmup;
        let (cuts, pcm) = run_board(
            &mut machine,
            &mut engine,
            field,
            timed.then_some(&mut budget),
        )?;
        let start = Instant::now();
        if mode == Mode::Exact {
            let pixels = scene.exact();
            if timed {
                let elapsed = start.elapsed();
                budget.total += elapsed;
                budget.tiles.elapsed += elapsed;
            }
            reference.pixels = pixels;
            reference.cuts.push((cuts, pcm));
        } else {
            let (frame, report) = RendererBudgetReport::measure(
                &scene.snapshot(),
                CensusScene::SIZE,
                options,
                &mut atlas,
                workers,
            )
            .map_err(|e| e.to_string())?;
            if timed {
                budget.total += start.elapsed();
                budget.translation += report.translation;
                budget.atlas += report.atlas;
                budget.tiles.record(report);
            }
            let (expected, samples) = &reference.cuts[field as usize - 1];
            let pixels = enhanced.as_ref().unwrap_or(&reference.pixels);
            if &cuts != expected || &pcm != samples || &frame.rgba8 != pixels {
                return Err(format!(
                    "{mode:?} field {field} diverged: cuts {cuts:?} vs {expected:?}, PCM equal {}, RGBA equal {}",
                    &pcm == samples,
                    &frame.rgba8 == pixels
                ));
            }
        }
    }
    let fast = machine.fast_memory();
    let native = engine.native_stats().instructions;
    if mode == Mode::Native && (native == 0 || machine.idle_clocks() == 0) {
        return Err("no SH-4 host code ran, or the ARM did not collapse its idle loop".into());
    }
    if mode != Mode::Exact
        && (fast.fast_reads == 0
            || fast.fast_writes == 0
            || fast.sq_fast_ram_bursts == 0
            || fast.sq_slow_bursts == 0
            || fast.bitmap_skipped_invalidations == 0)
    {
        return Err(format!("missing memory coverage: {fast:?}"));
    }
    let cache = atlas.stats();
    let row = json!({
        "mode": format!("{mode:?}"), "workers": workers, "scale": scale, "ms_per_field": budget.report(opts.fields),
        "native_instructions": native, "idle_clocks": machine.idle_clocks(), "ram_bursts": fast.sq_fast_ram_bursts,
        "ta_bursts": fast.sq_slow_bursts, "bitmap_skips": fast.bitmap_skipped_invalidations,
        "atlas_hits": cache.texture_hits, "atlas_misses": cache.texture_decodes,
        "rgba_bytes": cache.rgba_bytes, "cache_bytes": cache.cache_bytes, "mip_chains": cache.mip_chains,
        "evictions": cache.evictions, "invalidations": cache.invalidations, "mip_levels": cache.mip_levels_uploaded,
        "cache_budget": cache.cache_budget, "uploaded_bytes": cache.uploaded_bytes,
    });
    Ok((budget, row))
}

pub(super) fn run(opts: &Options) -> Result<(), String> {
    let scene = CensusScene::textured();
    let mut reference = Reference::default();
    let (exact, first) = measure(opts, Mode::Exact, 1, 1, &scene, &mut reference)?;
    let mut rows = vec![first];
    let mut serial = None;
    for (mode, workers, scale) in [
        (Mode::Cached, 1, 1),
        (Mode::Native, 1, 1),
        (Mode::Native, 2, 1),
        (Mode::Native, 4, 1),
        (Mode::Native, 4, 2),
    ] {
        let (budget, mut row) = measure(opts, mode, workers, scale, &scene, &mut reference)?;
        row["speedup"] = json!(exact.total.as_secs_f64() / budget.total.as_secs_f64());
        if mode == Mode::Native && scale == 1 {
            if let Some(base) = &serial {
                row["tile_speedup"] = json!(budget.tiles.speedup(base));
            } else {
                serial = Some(budget.tiles);
            }
        }
        rows.push(row);
    }
    let report = json!({
        "workload": "dc", "title": "Synthetic translated ALU, SQ, PCM and textured tiles",
        "target": format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        "warmup": opts.warmup, "fields": opts.fields, "budget_ms": 1000./60.,
        "state": reference.cuts.last().map(|(cuts,_)| cuts[1]), "rows": rows,
    });
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    println!("{text}");
    if let Some(path) = &opts.json {
        std::fs::write(path, text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[test]
fn native_board_matches_exact_with_translated_fetch_and_arm_idle() {
    let Ok(mut engine) = native_engine() else {
        return;
    };
    let exact = run_board(&mut Census::new(Mode::Exact), &mut engine, 1, None).unwrap();
    let mut native = Census::new(Mode::Native);
    let play = run_board(&mut native, &mut engine, 1, None).unwrap();
    assert_eq!(play.0, exact.0);
    assert_eq!(play.1, exact.1);
    assert!(engine.native_stats().instructions > 0);
    assert!(native.idle_clocks() > 0);
}
