// SPDX-License-Identifier: MPL-2.0
mod disk;

use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use top_runtime::{config::Config, input::InputProvider};
use top_ui::{
    Color32, ColorImage,
    game_list::{
        GameList, ImageVariant, MediaEffect, MediaKey, MediaPlan, MediaRequest, MediaSlot,
    },
    settings::{DataFolder, PictureCacheLimit},
};

use super::Desktop;
use crate::games_index::{Transport, cover_url};
use disk::Disk;

const PICTURE_LIMIT: u64 = 8 << 20;
const COVER_LIMIT: u64 = 1 << 20;
const BACKOFF: Duration = Duration::from_secs(3600);
const MAINTENANCE: Duration = Duration::from_secs(60);
/// A backdrop keeps this share of its brightness, out of 255, so text
/// stays readable over it.
const BACKDROP_DIM: u32 = 140;
/// Box-blur passes per axis; three approximate a Gaussian.
const BACKDROP_PASSES: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Input {
    root: PathBuf,
    plan: MediaPlan,
    online: bool,
    download: bool,
    budget: u64,
    epoch: u64,
    clear: Option<(u64, PathBuf)>,
}

#[derive(Default)]
struct Control {
    input: Input,
    revision: u64,
    stop: bool,
    downloading: bool,
}

impl Control {
    fn current(&self, revision: u64) -> bool {
        !self.stop && self.revision == revision
    }

    fn wants(&self, epoch: u64, wanted: &MediaRequest) -> bool {
        !self.stop
            && self.input.epoch == epoch
            && self
                .input
                .plan
                .requests
                .iter()
                .any(|request| request.key == wanted.key && request.need == wanted.need)
    }
}

type Shared = Arc<(Mutex<Control>, Condvar)>;
type Wake = Arc<dyn Fn() + Send + Sync>;

enum Output {
    Picture(MediaKey, Arc<ColorImage>),
    Status(u64, bool),
    Unavailable(MediaKey, u64),
}

struct Worker {
    shared: Shared,
    results: Receiver<(u64, Output)>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    fn start(
        online: Arc<AtomicBool>,
        wake: Option<Wake>,
        transport: Transport,
    ) -> io::Result<Self> {
        let shared = Shared::default();
        let control = Arc::clone(&shared);
        let (send, results) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("library pictures".into())
            .spawn(move || {
                run(&control, &online, &send, wake.as_deref(), transport);
            })?;
        Ok(Self {
            shared,
            results,
            thread: Some(thread),
        })
    }

    fn set(&self, input: Input) {
        let (control, ready) = &*self.shared;
        let mut state = control.lock().unwrap();
        if state.input != input {
            state.input = input;
            state.revision = state.revision.wrapping_add(1);
            ready.notify_one();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let (control, ready) = &*self.shared;
        let mut state = control.lock().unwrap();
        state.stop = true;
        let downloading = state.downloading;
        drop(state);
        ready.notify_one();
        if let Some(thread) = self.thread.take()
            && !downloading
        {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
pub(super) struct Media {
    worker: Option<Worker>,
    root: PathBuf,
    epoch: u64,
    clear: Option<(u64, PathBuf)>,
    pub bytes: u64,
    pub full: bool,
}

impl Media {
    fn update(
        &mut self,
        library: &mut GameList,
        mut input: Input,
        online: &Arc<AtomicBool>,
        wake: Option<&Wake>,
    ) -> bool {
        if self.root != input.root {
            self.root.clone_from(&input.root);
            self.epoch = self.epoch.wrapping_add(1);
            library.clear_pictures();
            if !input.plan.requests.is_empty() {
                input.plan = library.media_plan().clone();
            }
            (self.bytes, self.full) = (0, false);
        }
        input.epoch = self.epoch;
        input.clear.clone_from(&self.clear);
        if self.worker.is_none() {
            self.worker =
                Worker::start(Arc::clone(online), wake.cloned(), Transport::pictures()).ok();
        }
        let Some(worker) = &self.worker else {
            return false;
        };
        worker.set(input);
        let mut changed = false;
        while let Ok((epoch, output)) = worker.results.try_recv() {
            if epoch != self.epoch {
                continue;
            }
            match output {
                Output::Picture(key, image) => changed |= library.receive_picture(key, image),
                Output::Unavailable(key, need) => {
                    changed |= library.picture_unavailable(&key, need);
                }
                Output::Status(bytes, full) => {
                    changed |= (self.bytes, self.full) != (bytes, full);
                    (self.bytes, self.full) = (bytes, full);
                }
            }
        }
        changed
    }

    pub fn clear(&mut self, root: PathBuf) {
        self.epoch = self.epoch.wrapping_add(1);
        self.clear = Some((self.epoch, root));
    }
}

pub(super) fn download_enabled(config: &Config) -> bool {
    config
        .library_view
        .get("download_pictures")
        .and_then(toml::Value::as_bool)
        .unwrap_or(true)
}

pub(super) fn budget(config: &Config) -> PictureCacheLimit {
    PictureCacheLimit::from_mib(
        config
            .library_view
            .get("picture_cache_mib")
            .and_then(toml::Value::as_integer),
    )
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn poll_library_media(&mut self) -> bool {
        let library = &mut self.shell.library;
        let input = Input {
            root: self
                .folders
                .path(DataFolder::Root, &self.config.settings)
                .join("Cache/media"),
            plan: if self.game.is_none() {
                library.media_plan().clone()
            } else {
                MediaPlan::default()
            },
            online: self.database_online.load(Ordering::Acquire),
            download: download_enabled(&self.config.settings),
            budget: budget(&self.config.settings).bytes(),
            ..Input::default()
        };
        self.library_data.media.update(
            library,
            input,
            &self.database_online,
            self.library_data.repaint.as_ref(),
        )
    }
}

fn run(
    shared: &Shared,
    online: &AtomicBool,
    send: &Sender<(u64, Output)>,
    wake: Option<&(dyn Fn() + Send + Sync)>,
    transport: Transport,
) {
    let (control, ready) = &**shared;
    let mut revision = 0;
    let mut epoch = 0;
    let mut seen_clear = 0;
    let mut disk: Option<Disk> = None;
    let mut loader = Loader::new(transport);
    let mut done = HashMap::new();
    let mut status = None;
    loop {
        let state = control.lock().unwrap();
        let state = if state.revision == revision && !state.stop {
            ready.wait_timeout(state, MAINTENANCE).unwrap().0
        } else {
            state
        };
        if state.stop {
            break;
        }
        revision = state.revision;
        let input = state.input.clone();
        drop(state);
        if input.root.as_os_str().is_empty() {
            continue;
        }
        let root_changed = disk.as_ref().is_none_or(|disk| disk.root != input.root);
        if root_changed {
            disk = Some(Disk::open(input.root.clone(), input.budget));
            loader.recent = None;
            done.clear();
        }
        let disk = disk.as_mut().unwrap();
        if let Some((id, root)) = &input.clear
            && seen_clear != *id
        {
            seen_clear = *id;
            if root == &input.root {
                disk.clear();
                loader.recent = None;
                // Keep decoded pictures already shown in this view.
                for request in &input.plan.requests {
                    if let Some(need) = request.need {
                        done.insert(request.key.clone(), (need, Attempt::Ready));
                        publish(
                            send,
                            wake,
                            input.epoch,
                            Output::Unavailable(request.key.clone(), need),
                        );
                    }
                }
            }
        }
        if epoch != input.epoch {
            status = None;
            epoch = input.epoch;
        }
        disk.update(&input.plan.pinned, input.budget);
        let now = Instant::now();
        done.retain(|key, (need, result)| {
            input.plan.requests.iter().any(|request| {
                request.key == *key
                    && request.need == Some(*need)
                    && result.keep(request.online && input.online && input.download, now)
            })
        });
        let turn = Turn {
            control,
            revision,
            input: &input,
            online,
            send,
            wake,
            now,
        };
        turn.deliver(disk, &mut loader, &mut done);
        let current = disk.status();
        if status != Some(current) {
            status = Some(current);
            publish(send, wake, epoch, Output::Status(current.0, current.1));
        }
    }
}

struct Turn<'a> {
    control: &'a Mutex<Control>,
    revision: u64,
    input: &'a Input,
    online: &'a AtomicBool,
    send: &'a Sender<(u64, Output)>,
    wake: Option<&'a (dyn Fn() + Send + Sync)>,
    now: Instant,
}

impl Turn<'_> {
    fn deliver(
        &self,
        disk: &mut Disk,
        loader: &mut Loader,
        done: &mut HashMap<MediaKey, (u64, Attempt)>,
    ) {
        // Serve the entire disk-ready batch before starting any HTTP request.
        for network_pass in [false, true] {
            for request in &self.input.plan.requests {
                let Some(need) = request.need else { continue };
                if done.contains_key(&request.key) {
                    continue;
                }
                if !self.control.lock().unwrap().current(self.revision) {
                    return;
                }
                let allowed = request.online && self.input.online && self.input.download;
                let access = Access {
                    online: network_pass && allowed,
                    current: || {
                        // Receiving another picture changes the input revision.
                        // Acknowledgements alone do not invalidate this write.
                        let state = self.control.lock().unwrap();
                        state.wants(self.input.epoch, request)
                            && state.input.budget == self.input.budget
                            && state.input.plan.pinned == self.input.plan.pinned
                    },
                    database_online: self.online,
                    flight: Some((self.control, self.revision)),
                };
                let (attempt, result) = loader.attempt(disk, &request.key, self.now, &access);
                if !self
                    .control
                    .lock()
                    .unwrap()
                    .wants(self.input.epoch, request)
                {
                    return;
                }
                let output = if let Some(image) = result {
                    Output::Picture(request.key.clone(), image)
                } else if allowed && !network_pass {
                    continue;
                } else {
                    Output::Unavailable(request.key.clone(), need)
                };
                publish(self.send, self.wake, self.input.epoch, output);
                done.insert(request.key.clone(), (need, attempt));
            }
        }
    }
}

enum Attempt {
    Ready,
    Offline,
    Failed(Instant),
}

impl Attempt {
    fn keep(&self, allow: bool, now: Instant) -> bool {
        match self {
            Self::Ready => true,
            Self::Offline => !allow,
            Self::Failed(time) => !allow || now.duration_since(*time) < BACKOFF,
        }
    }
}

fn publish(
    send: &Sender<(u64, Output)>,
    wake: Option<&(dyn Fn() + Send + Sync)>,
    epoch: u64,
    output: Output,
) {
    if send.send((epoch, output)).is_ok()
        && let Some(wake) = wake
    {
        wake();
    }
}

struct Original {
    key: MediaKey,
    image: Arc<ColorImage>,
    sha256: String,
}

struct Access<'a, F> {
    online: bool,
    current: F,
    database_online: &'a AtomicBool,
    flight: Option<(&'a Mutex<Control>, u64)>,
}

impl<F: Fn() -> bool> Access<'_, F> {
    fn begin_download(&self) -> Option<Flight<'_>> {
        if !self.online || !self.database_online.load(Ordering::Acquire) || !(self.current)() {
            return None;
        }
        let mut request = Flight(None);
        if let Some((control, revision)) = self.flight {
            let mut state = control.lock().unwrap();
            if !state.current(revision) || !self.database_online.load(Ordering::Acquire) {
                return None;
            }
            state.downloading = true;
            request.0 = Some(control);
        }
        Some(request)
    }
}

struct Flight<'a>(Option<&'a Mutex<Control>>);

impl Drop for Flight<'_> {
    fn drop(&mut self) {
        if let Some(control) = self.0 {
            control.lock().unwrap().downloading = false;
        }
    }
}

struct Loader {
    transport: Transport,
    failed: HashMap<String, Instant>,
    recent: Option<Original>,
}

impl Loader {
    fn new(transport: Transport) -> Self {
        Self {
            transport,
            failed: HashMap::new(),
            recent: None,
        }
    }

    fn attempt(
        &mut self,
        disk: &mut Disk,
        key: &MediaKey,
        now: Instant,
        access: &Access<'_, impl Fn() -> bool>,
    ) -> (Attempt, Option<Arc<ColorImage>>) {
        match self.read(disk, key, now, access) {
            Ok(Some(image)) => (Attempt::Ready, Some(image)),
            Ok(None) => {
                let state = self
                    .failed
                    .get(&key.source.url)
                    .map_or(Attempt::Offline, |time| Attempt::Failed(*time));
                (state, None)
            }
            Err(_) => {
                self.failed.insert(key.source.url.clone(), now);
                (Attempt::Failed(now), None)
            }
        }
    }

    fn read(
        &mut self,
        disk: &mut Disk,
        key: &MediaKey,
        now: Instant,
        access: &Access<'_, impl Fn() -> bool>,
    ) -> io::Result<Option<Arc<ColorImage>>> {
        // Backdrops are cheap to remake from the original and are not
        // cached on disk; plain thumbnails are.
        let plain = key.effect == MediaEffect::Plain;
        if plain
            && key.height != 0
            && let Some(data) = disk.thumbnail(key)?
        {
            return decode(&data)
                .inspect_err(|_| disk.bad_decode(key, true))
                .map(Some);
        }
        let native = MediaKey {
            height: 0,
            effect: MediaEffect::Plain,
            ..key.clone()
        };
        if self.recent.as_ref().is_none_or(|entry| entry.key != native) {
            self.recent = self.original(disk, native, now, access)?;
        }
        let Some(original) = &self.recent else {
            return Ok(None);
        };
        if plain && key.height == 0 {
            return Ok(Some(Arc::clone(&original.image)));
        }
        // This runs on the media worker, never on the UI thread.
        let picture = render(&original.image, key);
        if plain
            && let Ok(bytes) = encode(&picture)
            && (access.current)()
        {
            disk.store_thumbnail(key, &bytes, &original.sha256);
        }
        Ok(Some(Arc::new(picture)))
    }

    fn original(
        &mut self,
        disk: &mut Disk,
        key: MediaKey,
        now: Instant,
        access: &Access<'_, impl Fn() -> bool>,
    ) -> io::Result<Option<Original>> {
        let cached = disk.original(&key)?;
        let limit = if key.slot == MediaSlot::Front && !cover_url(&key.source.url) {
            COVER_LIMIT
        } else {
            PICTURE_LIMIT
        };
        let downloaded = cached.is_none();
        let data = if let Some(data) = cached {
            data
        } else {
            self.failed
                .retain(|_, failed| now.duration_since(*failed) < BACKOFF);
            if self.failed.contains_key(&key.source.url) {
                return Ok(None);
            }
            let Some(_flight) = access.begin_download() else {
                return Ok(None);
            };
            self.transport.download(&key.source.url, limit)?
        };
        let sha256 = disk::digest(&data);
        let image = decode(&data)
            .and_then(|image| {
                if key
                    .source
                    .sha256
                    .as_ref()
                    .is_some_and(|expected| expected != &sha256)
                    || (key.slot == MediaSlot::Front
                        && (image.size[0] > 1200 || image.size[1] > 1800))
                {
                    return Err(io::Error::other(
                        "The picture differs from its index or exceeds the cover size.",
                    ));
                }
                Ok(image)
            })
            .inspect_err(|_| disk.bad_decode(&key, false))?;
        if downloaded && (access.current)() {
            disk.store_original(&key, &data);
        }
        Ok(Some(Original { key, image, sha256 }))
    }
}

fn decode(data: &[u8]) -> io::Result<Arc<ColorImage>> {
    match top_ui::hacks::Picture::decode(data)? {
        top_ui::hacks::Picture::Image { data, .. } => Ok(data),
        top_ui::hacks::Picture::Error(error) => Err(io::Error::other(error)),
    }
}

/// Resizes a decoded original as the key's variant asks.
fn render(image: &ColorImage, key: &MediaKey) -> ColorImage {
    let height = usize::from(key.height).max(1);
    match key.variant() {
        ImageVariant::Art => thumbnail(image, height),
        ImageVariant::PixelArt => nearest(image, height),
        ImageVariant::BackdropBlur => backdrop(image, height),
    }
}

/// Box art: box-filter the premultiplied channels over each source area.
fn thumbnail(image: &ColorImage, requested: usize) -> ColorImage {
    let [width, height] = image.size;
    let rows = height.min(requested);
    let columns = (width * rows / height).max(1);
    let mut pixels = Vec::with_capacity(rows * columns);
    for y in 0..rows {
        for x in 0..columns {
            let mut channels = [0_u32; 4];
            let mut samples = 0;
            // Box-filter the premultiplied channels over the source area.
            for row in y * height / rows..(y + 1) * height / rows {
                for column in x * width / columns..(x + 1) * width / columns {
                    for (sum, byte) in channels
                        .iter_mut()
                        .zip(image.pixels[row * width + column].to_array())
                    {
                        *sum += u32::from(byte);
                    }
                    samples += 1;
                }
            }
            let [r, g, b, a] =
                channels.map(|sum| u8::try_from((sum + samples / 2) / samples).unwrap_or(255));
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    ColorImage::new([columns, rows], pixels)
}

/// Pixel art: take the source pixel at the centre of each source area, so
/// the result only holds colours of the original and pixel edges stay sharp.
/// An integer reduction of upscaled pixel art gives the original pixels back.
fn nearest(image: &ColorImage, requested: usize) -> ColorImage {
    let [width, height] = image.size;
    if width == 0 || height == 0 {
        return image.clone();
    }
    let rows = height.min(requested).max(1);
    let columns = (width * rows / height).max(1);
    let mut pixels = Vec::with_capacity(rows * columns);
    for y in 0..rows {
        let row = ((2 * y + 1) * height / (2 * rows)).min(height - 1);
        for x in 0..columns {
            let column = ((2 * x + 1) * width / (2 * columns)).min(width - 1);
            pixels.push(image.pixels[row * width + column]);
        }
    }
    ColorImage::new([columns, rows], pixels)
}

/// A screen backdrop: shrink as box art, blur with repeated separable box
/// passes (about a Gaussian), then dim. Integer arithmetic only, so the
/// same original always gives the same bytes.
fn backdrop(image: &ColorImage, requested: usize) -> ColorImage {
    let small = thumbnail(image, requested);
    let [width, height] = small.size;
    if width == 0 || height == 0 {
        return small;
    }
    let radius = (height / 24).max(1);
    let mut channels: Vec<[u32; 4]> = small
        .pixels
        .iter()
        .map(|pixel| pixel.to_array().map(u32::from))
        .collect();
    for _ in 0..BACKDROP_PASSES {
        channels = blur_pass(&channels, [width, height], radius, true);
        channels = blur_pass(&channels, [width, height], radius, false);
    }
    let dim = |value: u32| u8::try_from((value * BACKDROP_DIM + 127) / 255).unwrap_or(255);
    let pixels = channels
        .into_iter()
        .map(|[r, g, b, a]| {
            // Premultiplied colour stays at or below its alpha when dimmed.
            let alpha = u8::try_from(a).unwrap_or(255);
            Color32::from_rgba_premultiplied(dim(r), dim(g), dim(b), alpha)
        })
        .collect();
    ColorImage::new([width, height], pixels)
}

/// One box-blur pass along rows (`horizontal`) or columns, repeating the
/// edge pixels beyond the border.
fn blur_pass(
    source: &[[u32; 4]],
    [width, height]: [usize; 2],
    radius: usize,
    horizontal: bool,
) -> Vec<[u32; 4]> {
    let (lines, length) = if horizontal {
        (height, width)
    } else {
        (width, height)
    };
    let index = |line: usize, at: usize| {
        if horizontal {
            line * width + at
        } else {
            at * width + line
        }
    };
    let window = 2 * radius + 1;
    let divisor = u32::try_from(window).unwrap_or(u32::MAX);
    let mut output = vec![[0; 4]; source.len()];
    for line in 0..lines {
        for at in 0..length {
            let mut sum = [0_u32; 4];
            for offset in 0..window {
                let along = (at + offset).saturating_sub(radius).min(length - 1);
                for (total, value) in sum.iter_mut().zip(source[index(line, along)]) {
                    *total += value;
                }
            }
            output[index(line, at)] = sum.map(|total| (total + divisor / 2) / divisor);
        }
    }
    output
}

fn encode(image: &ColorImage) -> io::Result<Vec<u8>> {
    let [width, height] = image.size.map(|axis| u32::try_from(axis).unwrap_or(0));
    let bytes: Vec<_> = image
        .pixels
        .iter()
        .flat_map(Color32::to_srgba_unmultiplied)
        .collect();
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&bytes)?;
    Ok(png)
}

#[cfg(test)]
mod tests;
