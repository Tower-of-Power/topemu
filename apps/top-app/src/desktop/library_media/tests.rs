// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
};
use top_ui::game_list::{MediaFile, MediaGame, MediaRequest};

struct Server {
    origin: String,
    urls: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    fn new(files: HashMap<String, Vec<u8>>) -> Self {
        Self::with_hook(files, |_| {})
    }

    fn with_hook(
        files: HashMap<String, Vec<u8>>,
        mut on_request: impl FnMut(&str) + Send + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let urls = Arc::<Mutex<Vec<String>>>::default();
        let request_log = Arc::clone(&urls);
        let stop = Arc::new(AtomicBool::new(false));
        let closing = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            for socket in listener.incoming() {
                if closing.load(Ordering::Acquire) {
                    break;
                }
                let mut socket = socket.unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&socket);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let url = line.split_whitespace().nth(1).unwrap().to_owned();
                assert!(line.starts_with("GET "));
                request_log.lock().unwrap().push(url.clone());
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                on_request(&url);
                let (status, data) = files.get(&url).map_or(("404 Not Found", &[][..]), |data| {
                    ("200 OK", data.as_slice())
                });
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len()
                )
                .unwrap();
                socket.write_all(data).unwrap();
            }
        });
        Self {
            origin,
            urls,
            stop,
            worker: Some(worker),
        }
    }

    fn transport(&self) -> Transport {
        Transport::loopback(self.origin.clone())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = std::net::TcpStream::connect(&self.origin[7..]);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

fn key(id: u8, height: u16) -> MediaKey {
    MediaKey {
        game: MediaGame {
            system: "md",
            sha1: [id; 20],
        },
        slot: MediaSlot::Front,
        source: MediaFile {
            url: format!("https://tower-of-power.github.io/games/media/{id}.png"),
            sha256: None,
        },
        height,
        effect: MediaEffect::Plain,
    }
}

fn png() -> Vec<u8> {
    encode(&ColorImage::from_rgb([32, 48], &[52; 32 * 48 * 3])).unwrap()
}

fn drain(worker: &Worker, last: usize) -> Vec<MediaKey> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut keys = Vec::new();
    while keys.len() < last {
        let (_, output) = worker
            .results
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        if let Output::Picture(key, _) = output {
            keys.push(key);
        }
    }
    keys
}

#[test]
fn library_media_http_respects_both_switches_and_cache_only_lookahead() {
    let temp = tempfile::tempdir().unwrap();
    let picture = png();
    let server = Server::new(
        [
            (
                "/compat/md.json".into(),
                br#"{"schema_version":1,"system":"md","games":{}}"#.to_vec(),
            ),
            ("/media/1.png".into(), picture.clone()),
            ("/media/2.png".into(), picture.clone()),
        ]
        .into(),
    );
    let online = Arc::new(AtomicBool::new(true));
    let cache = crate::games_index::Cache::new(temp.path().join("games"), Arc::clone(&online))
        .with_transport(server.transport());
    let root = temp.path().join("media");
    let mut disk = Disk::open(root.clone(), 1 << 20);
    assert!(disk.store_original(&key(3, 0), &picture));
    drop(disk);
    let worker = Worker::start(Arc::clone(&online), None, server.transport()).unwrap();
    let requests = [1, 2, 3, 4]
        .map(|id| MediaRequest {
            key: key(id, 24),
            online: id <= 2,
            need: Some(0),
        })
        .to_vec();
    let mut input = Input {
        root: root.clone(),
        plan: MediaPlan {
            pinned: vec![key(1, 0).game, key(2, 0).game],
            requests,
            ..MediaPlan::default()
        },
        online: true,
        download: false,
        budget: 1 << 20,
        ..Input::default()
    };
    crate::games_index::library_records(&cache, "md");
    worker.set(input.clone());
    assert_eq!(drain(&worker, 1), [key(3, 24)]);
    let indexes = server.urls.lock().unwrap().clone();
    assert!(indexes.contains(&"/compat/md.json".to_owned()));
    assert!(indexes.iter().all(|url| !url.starts_with("/media/")));

    input.download = true;
    worker.set(input.clone());
    assert_eq!(drain(&worker, 2), [key(1, 24), key(2, 24)]);
    let expected = [indexes, vec!["/media/1.png".into(), "/media/2.png".into()]].concat();
    assert_eq!(*server.urls.lock().unwrap(), expected);

    input.online = false;
    online.store(false, Ordering::Release);
    // Use a new worker so the offline result must come from disk.
    drop(worker);
    crate::games_index::library_records(&cache, "md");
    let worker = Worker::start(online, None, server.transport()).unwrap();
    input.plan.requests.push(MediaRequest {
        key: key(5, 24),
        online: true,
        need: Some(0),
    });
    worker.set(input);
    assert_eq!(drain(&worker, 3), [key(1, 24), key(2, 24), key(3, 24)]);
    drop(worker);
    assert_eq!(*server.urls.lock().unwrap(), expected);
}

#[test]
fn library_media_failed_url_waits_an_hour_and_oversize_stays_in_memory() {
    let temp = tempfile::tempdir().unwrap();
    let picture = png();
    let server = Server::new([("/media/2.png".into(), picture)].into());
    let mut loader = Loader::new(server.transport());
    let mut disk = Disk::open(temp.path().join("media"), 1);
    let online = AtomicBool::new(true);
    let access = Access {
        online: true,
        current: || true,
        database_online: &online,
        flight: None,
    };
    let now = Instant::now();
    for seconds in [0, 1, 3599, 3600] {
        assert!(
            loader
                .attempt(
                    &mut disk,
                    &key(1, 0),
                    now + Duration::from_secs(seconds),
                    &access
                )
                .1
                .is_none()
        );
    }
    let picture = loader
        .attempt(&mut disk, &key(2, 24), now + BACKOFF, &access)
        .1
        .unwrap();
    assert_eq!(picture.size, [16, 24]);
    assert!(disk.original(&key(2, 0)).unwrap().is_none());
    assert_eq!(disk.status(), (0, true));
    assert_eq!(
        *server.urls.lock().unwrap(),
        ["/media/1.png", "/media/1.png", "/media/2.png"]
    );
}

#[test]
fn jaguar_covers_are_recovered_and_accounted_for_after_restart() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("media");
    let picture = png();
    let keys = ["jag", "jagcd"].map(|system| {
        let mut cover = key(1, 0);
        cover.game.system = system;
        cover
    });
    let mut disk = Disk::open(root.clone(), 1 << 20);
    for cover in &keys {
        assert!(disk.store_original(cover, &picture));
    }
    drop(disk);
    let mut reopened = Disk::open(root, 1 << 20);
    assert_eq!(reopened.status().0, 2 * picture.len() as u64);
    for cover in &keys {
        assert_eq!(
            reopened.original(cover).unwrap().as_deref(),
            Some(picture.as_slice())
        );
    }
}

#[test]
fn library_media_clear_leaves_the_games_indexes_and_hashes_alone() {
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path().join("Cache");
    let games = cache.join("games");
    let hashes = cache.join("library-hashes");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::create_dir_all(&hashes).unwrap();
    let root = cache.join("media");
    let mut disk = Disk::open(root.clone(), 1 << 20);
    assert!(disk.store_original(&key(1, 0), &png()));
    assert!(root.is_dir());
    disk.clear();
    assert!(!root.exists() && games.is_dir() && hashes.is_dir());
}

#[test]
fn library_media_replaces_unstarted_fetches_when_the_view_moves() {
    let temp = tempfile::tempdir().unwrap();
    let picture = png();
    let (began, first) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let server = Server::with_hook(
        [
            ("/media/1.png".into(), picture.clone()),
            ("/media/3.png".into(), picture),
        ]
        .into(),
        move |url| {
            if url == "/media/1.png" {
                began.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
            }
        },
    );
    let worker = Worker::start(Arc::new(AtomicBool::new(true)), None, server.transport()).unwrap();
    let plan = |ids: &[u8]| MediaPlan {
        pinned: ids.iter().map(|&id| key(id, 0).game).collect(),
        requests: ids
            .iter()
            .map(|&id| MediaRequest {
                key: key(id, 24),
                online: true,
                need: Some(0),
            })
            .collect(),
        ..MediaPlan::default()
    };
    let mut input = Input {
        root: temp.path().join("media"),
        online: true,
        download: true,
        budget: 1 << 20,
        plan: plan(&[1, 2]),
        ..Input::default()
    };
    worker.set(input.clone());
    first.recv_timeout(Duration::from_secs(5)).unwrap();
    input.plan = plan(&[3]);
    worker.set(input);
    resume.send(()).unwrap();
    assert_eq!(drain(&worker, 1), [key(3, 24)]);
    drop(worker);
    assert_eq!(
        *server.urls.lock().unwrap(),
        ["/media/1.png", "/media/3.png"]
    );
}

#[test]
fn library_media_resends_a_cover_after_the_view_leaves_and_returns_during_a_download() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("media");
    let picture = png();
    let mut disk = Disk::open(root.clone(), 1 << 20);
    assert!(disk.store_original(&key(1, 0), &picture));
    drop(disk);
    let (began, first) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let server = Server::with_hook([("/media/2.png".into(), picture)].into(), move |url| {
        if url == "/media/2.png" {
            began.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    });
    let worker = Worker::start(Arc::new(AtomicBool::new(true)), None, server.transport()).unwrap();
    let request = |id, need| MediaRequest {
        key: key(id, 24),
        online: true,
        need: Some(need),
    };
    let mut input = Input {
        root,
        plan: MediaPlan {
            requests: vec![request(2, 1), request(1, 1)],
            ..MediaPlan::default()
        },
        online: true,
        download: true,
        budget: 1 << 20,
        ..Input::default()
    };
    worker.set(input.clone());
    first.recv_timeout(Duration::from_secs(5)).unwrap();
    // The lower-priority disk hit arrived before the earlier HTTP miss.
    assert_eq!(drain(&worker, 1), [key(1, 24)]);
    input.plan.requests = vec![request(2, 1)];
    worker.set(input.clone());
    input.plan.requests = vec![request(1, 2)];
    worker.set(input);
    resume.send(()).unwrap();
    assert_eq!(drain(&worker, 1), [key(1, 24)]);
    assert_eq!(*server.urls.lock().unwrap(), ["/media/2.png"]);
}

#[test]
fn library_media_shutdown_abandons_a_blocked_download() {
    let temp = tempfile::tempdir().unwrap();
    let (began, first) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let server = Server::with_hook([("/media/1.png".into(), png())].into(), move |_| {
        began.send(()).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    let worker = Worker::start(Arc::new(AtomicBool::new(true)), None, server.transport()).unwrap();
    worker.set(Input {
        root: temp.path().join("media"),
        plan: MediaPlan {
            requests: vec![MediaRequest {
                key: key(1, 24),
                online: true,
                need: Some(1),
            }],
            ..MediaPlan::default()
        },
        online: true,
        download: true,
        budget: 1 << 20,
        ..Input::default()
    });
    first.recv_timeout(Duration::from_secs(5)).unwrap();
    let (closed, shutdown) = mpsc::channel();
    let closing = thread::spawn(move || {
        drop(worker);
        closed.send(()).unwrap();
    });
    let completed = shutdown.recv_timeout(Duration::from_secs(2));
    resume.send(()).unwrap();
    closing.join().unwrap();
    assert!(completed.is_ok());
}

#[test]
fn library_media_cover_shrinking_averages_source_pixels() {
    let image = ColorImage::new(
        [2, 2],
        vec![
            Color32::BLACK,
            Color32::WHITE,
            Color32::BLACK,
            Color32::WHITE,
        ],
    );
    assert_eq!(thumbnail(&image, 1).pixels, [Color32::from_gray(128)]);
}

fn checkerboard(size: usize, cell: usize) -> ColorImage {
    let pixels = (0..size * size)
        .map(|index| {
            let (x, y) = (index % size / cell, index / size / cell);
            if (x + y).is_multiple_of(2) {
                Color32::BLACK
            } else {
                Color32::WHITE
            }
        })
        .collect();
    ColorImage::new([size, size], pixels)
}

#[test]
fn library_media_pixel_art_shrinks_without_inventing_colours() {
    // One-pixel cells: box art averages them to grey, pixel art keeps them.
    let fine = checkerboard(8, 1);
    let art = render(
        &fine,
        &MediaKey {
            height: 4,
            ..key(1, 0)
        },
    );
    assert_eq!(art.size, [4, 4]);
    assert!(
        art.pixels
            .iter()
            .all(|pixel| *pixel == Color32::from_gray(128))
    );
    let title = MediaKey {
        slot: MediaSlot::Title,
        height: 4,
        ..key(1, 0)
    };
    let pixel_art = render(&fine, &title);
    assert_eq!(pixel_art.size, [4, 4]);
    assert!(
        pixel_art
            .pixels
            .iter()
            .all(|pixel| [Color32::BLACK, Color32::WHITE].contains(pixel))
    );
    // A 4×4 picture upscaled 3× and shrunk to 8 rows keeps whole blocks.
    let blocks = checkerboard(12, 3);
    let sharp = render(&blocks, &MediaKey { height: 8, ..title });
    assert_eq!(sharp.size, [8, 8]);
    for (index, pixel) in sharp.pixels.iter().enumerate() {
        let (x, y) = (index % 8 / 2, index / 8 / 2);
        let expected = if (x + y).is_multiple_of(2) {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        assert_eq!(*pixel, expected, "pixel {index}");
    }
}

#[test]
fn library_media_backdrop_is_blurred_dimmed_and_deterministic() {
    // Left half black, right half white.
    let pixels = (0..64 * 32)
        .map(|index| {
            if index % 64 < 32 {
                Color32::BLACK
            } else {
                Color32::WHITE
            }
        })
        .collect();
    let image = ColorImage::new([64, 32], pixels);
    let request = key(1, 0).backdrop(16);
    assert_eq!(request.variant(), ImageVariant::BackdropBlur);
    let first = render(&image, &request);
    assert_eq!(first.size, [32, 16]);
    assert_eq!(first, render(&image, &request));
    let bright = u8::try_from(BACKDROP_DIM).unwrap();
    for row in first.pixels.chunks(32) {
        assert_eq!(row[0], Color32::BLACK);
        assert_eq!(
            row[31],
            Color32::from_rgba_premultiplied(bright, bright, bright, 255)
        );
        // The edge between the halves is smoothed over several pixels.
        for pixel in &row[15..=16] {
            assert!(pixel.r() > 0 && pixel.r() < bright, "{pixel:?}");
            assert_eq!(pixel.a(), 255);
        }
        assert!(row.iter().all(|pixel| pixel.r() <= bright));
    }
}

#[test]
fn library_media_worker_delivers_box_backs_and_backdrops_from_one_download() {
    let temp = tempfile::tempdir().unwrap();
    let server = Server::new([("/media/1.png".into(), png())].into());
    let worker = Worker::start(Arc::new(AtomicBool::new(true)), None, server.transport()).unwrap();
    let back = MediaKey {
        slot: MediaSlot::BoxBack,
        ..key(1, 24)
    };
    let backdrop = back.backdrop(12);
    worker.set(Input {
        root: temp.path().join("media"),
        plan: MediaPlan {
            requests: [back.clone(), backdrop.clone()]
                .into_iter()
                .zip(1_u64..)
                .map(|(key, need)| MediaRequest {
                    key,
                    online: true,
                    need: Some(need),
                })
                .collect(),
            ..MediaPlan::default()
        },
        online: true,
        download: true,
        budget: 1 << 20,
        ..Input::default()
    });
    let mut pictures = HashMap::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while pictures.len() < 2 {
        assert!(
            Instant::now() < deadline,
            "the worker delivered {pictures:?}"
        );
        if let Ok((_, Output::Picture(key, image))) =
            worker.results.recv_timeout(Duration::from_millis(50))
        {
            pictures.insert(key, image.size);
        }
    }
    assert_eq!(pictures[&back], [16, 24]);
    assert_eq!(pictures[&backdrop], [8, 12]);
    assert_eq!(*server.urls.lock().unwrap(), ["/media/1.png"]);
}
