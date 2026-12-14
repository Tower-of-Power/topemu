// SPDX-License-Identifier: MPL-2.0
//! Local login and link termination for the Mega Net HTTP exchange API.
//!
//! # Used in
//!
//! The host modem in `super.rs` (`crates/top-runtime/src/meganet.rs`),
//! behind the Tec Toy Mega Net UART in `crates/top-cart/src/meganet.rs`.
//! Enabled by the `meganet-gateway` runtime feature (desktop app).
//!
//! # Overview
//!
//! After CONNECT, the gateway sends the Mega Net banner and login prompt.
//! It accepts the cartridge's fixed host credentials and ACKs `MAURICIO`
//! and the first DLE or NUL training byte once each. These steps happen
//! locally (single-source \[1] §3).
//!
//! The gateway accepts frames of up to 127 bytes. The checksum is the
//! 16-bit sum of length, sequence and all payload bytes. The cartridge
//! sends it low byte first and the gateway sends it high byte first. The
//! gateway ACKs valid frames and duplicates, delivering each payload only
//! once. Valid empty cartridge frames are `ACKed` and dropped without
//! starting an exchange. The gateway NAKs bad frames and ends the call
//! after ten bad frames without accepting a new one. Server frames are
//! nonempty and use stop-and-wait, with ten attempts and ten seconds per
//! ACK. One reader recognizes ACK and NAK bytes outside frames and can ACK
//! incoming frames while an HTTP request is pending (single-source \[1] §4
//! and the reference bridge \[3]). See `link.rs`.
//!
//! The gateway posts to `/v1/exchange` with User-Agent
//! `TowerOfPower-MegaNet/1`. It starts with
//! `{"v":1,"state":null,"acked":null,"data":""}` and relays the Worker's
//! welcome. Responses contain a signed `state` string, an integer
//! `response` ID, base64 `data` and boolean `hangup`. For each subsequent
//! request, the gateway combines queued cartridge payloads, passes the
//! previous state and supplies the ID of the latest nonempty response
//! whose frames were all `ACKed`. Empty responses leave that ID unchanged.
//! There is one request in flight at a time. Each exchange has a 30 s
//! timeout, matching the reference bridge. Network errors and HTTP 5xx
//! responses permit three retries with backoff. The cartridge may time
//! out before all retries finish. A retry after an ambiguous failure can
//! repeat a side effect such as a mail upload. Exhausted retries or a
//! Worker hang-up end the call, and input is discarded until Hayes escape.
//! See the [Worker API contract][worker] \[2] and [reference bridge][bridge]
//! \[3].
//!
//! # Register / port map
//!
//! ```text
//! POST /v1/exchange  {"v":1,"state":<signed state|null>,
//!                     "acked":<response id|null>,"data":<base64>}
//! Response           {"state":<signed>,"response":<id>,
//!                     "data":<base64>,"hangup":<bool>}
//! GET  /v1/health    probed on a worker thread (10 s) before CONNECT
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Login and training** happen locally before any exchange:
//!    `login_and_train` accepts the cartridge's fixed host credentials,
//!    ACKs `MAURICIO`, then ACKs the first DLE or NUL training byte.
//! 2. **Framing** is in `link.rs`: frames up to 127 bytes, 16-bit checksum
//!    over length, sequence and payload, low byte first from the
//!    cartridge and high byte first from the gateway; valid frames and
//!    duplicates are `ACKed` and delivered once, empty valid frames are
//!    dropped, bad frames are `NAKed` and ten bad frames end the call.
//! 3. **Exchange relay.** One request in flight at a time; each subsequent
//!    request combines queued cartridge payloads, passes the previous
//!    signed `state`, and supplies the ID of the latest nonempty response
//!    whose frames were all `ACKed`. Empty responses leave that ID
//!    unchanged. Network errors and HTTP 5xx permit three retries with
//!    backoff under a 30 s timeout; exhausted retries or a Worker hang-up
//!    end the call. See `run` and `exchange`.
//!
//! # Known unknowns
//!
//! - [U-0592] — Modem line timing and result codes on production hardware:
//!   `crates/top-runtime/src/meganet.rs`.
//!
//! # References
//!
//! 1. Archived project notes, *Tec Toy Mega Net (Brazil, 1995)*, MN1;
//!    see `crates/top-runtime/src/meganet.rs` \[1].
//! 2. Tower of Power, [Worker API contract](https://github.com/Tower-of-Power/meganet-server/blob/feat/https-worker/worker/README.md#api-v1).
//! 3. Tower of Power, [reference bridge](https://github.com/Tower-of-Power/meganet-server/blob/feat/https-worker/meganet_server/bridge.py).
//!
//! [worker]: https://github.com/Tower-of-Power/meganet-server/blob/feat/https-worker/worker/README.md#api-v1
//! [bridge]: https://github.com/Tower-of-Power/meganet-server/blob/feat/https-worker/meganet_server/bridge.py
//! [U-0592]: archived source
mod link;

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use ureq::http::Uri;

use link::{ACK, Input, Link};

const USER_AGENT: &str = "TowerOfPower-MegaNet/1";
const HEALTH_TIMEOUT: Duration = Duration::from_secs(10);
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(30);

type CallResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(super) enum Output {
    Connected,
    Bytes(Vec<u8>),
    Ended(String),
}

/// The UART side of a call. Dropping it wakes the reader and stops HTTP
/// retries. A request already in flight is bounded by the HTTP timeout.
pub(super) struct Connection {
    input: mpsc::Sender<Vec<u8>>,
    output: mpsc::Receiver<Output>,
    cancelled: Arc<AtomicBool>,
}

impl Connection {
    pub(super) fn start(server: &str) -> io::Result<Self> {
        let health_url = endpoint(server, "health")?;
        let exchange_url = endpoint(server, "exchange")?;
        let (input, batches) = mpsc::channel();
        let (wire, output) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&cancelled);
        thread::Builder::new()
            .name("meganet-gateway".into())
            .spawn(move || {
                let agent = agent(&health_url);
                let reason = match probe(&agent, &health_url) {
                    Ok(()) => {
                        if wire.send(Output::Connected).is_err() {
                            return;
                        }
                        run(Input::new(batches), &wire, &agent, &exchange_url, &stopped)
                            .map_or_else(
                                |error| error.to_string(),
                                |()| "gateway hung up".to_owned(),
                            )
                    }
                    Err(error) => format!("Worker health check failed: {error}"),
                };
                let _ = wire.send(Output::Ended(reason));
            })?;
        Ok(Self {
            input,
            output,
            cancelled,
        })
    }

    pub(super) fn send(&self, bytes: Vec<u8>) {
        let _ = self.input.send(bytes);
    }

    pub(super) fn poll(&self) -> Option<Output> {
        match self.output.try_recv() {
            Ok(output) => Some(output),
            Err(mpsc::TryRecvError::Disconnected) => Some(Output::Ended("gateway closed".into())),
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn endpoint(server: &str, route: &str) -> io::Result<Uri> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "invalid Mega Net gateway URL");
    let scheme = super::scheme(server).ok_or_else(invalid)?;
    let server = format!("{scheme}://{}", &server[scheme.len() + 3..]);
    let base: Uri = server.parse().map_err(|_| invalid())?;
    match (base.scheme_str(), base.host()) {
        (Some("https"), Some(_)) | (Some("http"), Some("127.0.0.1" | "[::1]")) => {}
        _ => return Err(invalid()),
    }
    if base.query().is_some() || server.contains(['#', '@']) {
        return Err(invalid());
    }
    format!("{}/v1/{route}", server.trim_end_matches('/'))
        .parse()
        .map_err(|_| invalid())
}

fn agent(endpoint: &Uri) -> ureq::Agent {
    let mut config = ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .max_redirects(0)
        .timeout_global(Some(EXCHANGE_TIMEOUT));
    if endpoint.scheme_str() == Some("http") {
        config = config.proxy(None);
    }
    config.build().into()
}

fn probe(agent: &ureq::Agent, endpoint: &Uri) -> Result<(), ureq::Error> {
    let mut response = agent
        .get(endpoint)
        .config()
        .timeout_global(Some(HEALTH_TIMEOUT))
        .build()
        .call()?;
    if !response.status().is_success() {
        return Err(ureq::Error::StatusCode(response.status().as_u16()));
    }
    response
        .body_mut()
        .with_config()
        .limit(1024)
        .read_to_vec()?;
    Ok(())
}

fn send(wire: &mpsc::Sender<Output>, bytes: &[u8]) -> io::Result<()> {
    wire.send(Output::Bytes(bytes.to_vec()))
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "modem disconnected"))
}

fn login_and_train(input: &mut Input, wire: &mpsc::Sender<Output>) -> io::Result<()> {
    const LOGIN: &[u8] = b"\r\nlogin: ";
    const ID: &[u8] = b"MAURICIO";
    let timeout = Duration::from_secs(60);
    send(wire, b"\r\nMEGA NET\r\n\r\nlogin: ")?;
    loop {
        let user = input.line(Duration::from_secs(120))?;
        if user.is_empty() {
            send(wire, LOGIN)?;
            continue;
        }
        send(wire, b"\r\nPassword: ")?;
        let password = input.line(timeout)?;
        if user == b"meganet" && password == b"guerta" {
            break;
        }
        send(wire, b"\r\nLogin incorrect\r\nlogin: ")?;
    }
    let mut window = [0; ID.len()];
    while window.as_slice() != ID {
        window.rotate_left(1);
        window[ID.len() - 1] = input.byte(timeout)?;
    }
    send(wire, &[ACK])?;
    while !matches!(input.byte(timeout)?, 0x10 | 0x00) {}
    send(wire, &[ACK])
}

#[derive(Serialize)]
struct Request<'a> {
    v: u8,
    state: Option<&'a str>,
    acked: Option<u64>,
    data: String,
}

#[derive(Deserialize)]
struct Response {
    state: String,
    #[serde(rename = "response")]
    id: u64,
    data: String,
    hangup: bool,
}

fn post(agent: &ureq::Agent, endpoint: &Uri, body: &[u8]) -> Result<Vec<u8>, ureq::Error> {
    let mut response = agent
        .post(endpoint)
        .header("Content-Type", "application/json")
        .send(body)?;
    if !response.status().is_success() {
        return Err(ureq::Error::StatusCode(response.status().as_u16()));
    }
    response.body_mut().read_to_vec()
}

fn retryable(error: &ureq::Error) -> bool {
    matches!(
        error,
        ureq::Error::StatusCode(500..=599)
            | ureq::Error::Io(_)
            | ureq::Error::Timeout(_)
            | ureq::Error::HostNotFound
            | ureq::Error::ConnectionFailed
            | ureq::Error::Protocol(_)
    )
}

fn exchange(
    agent: &ureq::Agent,
    endpoint: &Uri,
    request: &Request<'_>,
    cancelled: &AtomicBool,
) -> CallResult<Response> {
    let body = serde_json::to_vec(request)?;
    for delay in [250, 500, 1000, 0] {
        if cancelled.load(Ordering::Relaxed) {
            return Err("modem disconnected".into());
        }
        match post(agent, endpoint, &body) {
            Ok(response) => return Ok(serde_json::from_slice(&response)?),
            Err(error) if delay == 0 || !retryable(&error) => return Err(error.into()),
            Err(_) => thread::sleep(Duration::from_millis(delay)),
        }
    }
    unreachable!("the final attempt always returns")
}

fn run(
    mut input: Input,
    wire: &mpsc::Sender<Output>,
    agent: &ureq::Agent,
    endpoint: &Uri,
    cancelled: &AtomicBool,
) -> CallResult<()> {
    login_and_train(&mut input, wire)?;
    let mut link = Link::start(input, wire.clone())?;
    let mut state: Option<String> = None;
    let mut acked = None;
    let mut data = Vec::new();
    loop {
        let request = Request {
            v: 1,
            state: state.as_deref(),
            acked,
            data: STANDARD.encode(&data),
        };
        let response = exchange(agent, endpoint, &request, cancelled)?;
        let output = STANDARD.decode(response.data)?;
        link.transmit(&output)?;
        if !output.is_empty() {
            acked = Some(response.id);
        }
        if response.hangup {
            return Ok(());
        }
        state = Some(response.state);
        data = link.receive()?;
    }
}

#[cfg(test)]
mod tests;
