// SPDX-License-Identifier: MPL-2.0
//! Local login and link termination for the Mega Net HTTP exchange API.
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
