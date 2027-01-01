// SPDX-License-Identifier: MPL-2.0
//! Blocking HTTPS transport abstraction and `ureq 3.x` implementation.
//!
//! All requests execute on a dedicated background worker thread so emulation
//! and UI threads never stall on network I/O. Request bodies (which carry
//! credentials during `login2`) are redacted from [`core::fmt::Debug`] and
//! wiped on drop.

use core::fmt;
use core::time::Duration;

use top_activity::{Address, activity, small_step};

use crate::secret::wipe_bytes;

/// HTTP method issued by the worker thread.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HttpMethod {
    /// HTTP `GET` request (for example badge downloads).
    Get,
    /// HTTP `POST` request (for example `RetroAchievements` Connect API calls).
    Post,
}

/// Outbound HTTP request handed to an [`HttpTransport`].
///
/// The custom [`fmt::Debug`] implementation redacts `body` so credentials or
/// tokens inside POST payloads never appear in diagnostic output. Dropping the
/// request zeroes `body` bytes in place.
pub struct HttpRequest {
    /// Target URL.
    pub url: String,
    /// HTTP method.
    pub method: HttpMethod,
    /// Optional request body bytes (wiped on drop).
    pub body: Option<Vec<u8>>,
    /// Optional `Content-Type` header value.
    pub content_type: Option<String>,
    /// Canonical `TopEmu/<version> (<os>) <rc_client_clause>` `User-Agent`.
    pub user_agent: String,
    /// Hard cap on response body size in bytes.
    pub max_response_bytes: u64,
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpRequest")
            .field("url", &self.url)
            .field("method", &self.method)
            .field("body", &self.body.as_ref().map(|_| "<redacted>"))
            .field("content_type", &self.content_type)
            .field("user_agent", &self.user_agent)
            .field("max_response_bytes", &self.max_response_bytes)
            .finish()
    }
}

impl Drop for HttpRequest {
    fn drop(&mut self) {
        if let Some(body) = self.body.as_mut() {
            wipe_bytes(body);
            body.clear();
        }
    }
}

/// HTTP response returned by an [`HttpTransport`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpResponse {
    /// HTTP status code, or one of the sentinel client error codes.
    pub status_code: i32,
    /// Raw response body bytes.
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// Non-retryable client or transport error sentinel (matches
    /// `top_rcheevos::client::ServerResponse::CLIENT_ERROR`).
    pub const CLIENT_ERROR: i32 = -1;
    /// Retryable client or transport error sentinel (matches
    /// `top_rcheevos::client::ServerResponse::RETRYABLE_CLIENT_ERROR`).
    pub const RETRYABLE_CLIENT_ERROR: i32 = -2;

    /// Constructs a successful HTTP 200 response with `body`.
    #[must_use]
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status_code: 200,
            body: body.into(),
        }
    }

    /// Constructs a response with an explicit status code and `body`.
    #[must_use]
    pub fn with_status(status_code: i32, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status_code,
            body: body.into(),
        }
    }
}

/// Injectable blocking HTTP transport executed on the worker thread.
///
/// Offline unit tests supply a mock implementation to exercise login, game
/// loading, unlocks, leaderboards, reset handling, and badge downloads without
/// network access.
pub trait HttpTransport: Send + Sync + 'static {
    /// Executes `request` synchronously and returns the response or sentinel
    /// error status.
    fn execute(&self, request: HttpRequest) -> HttpResponse;
}

/// Production blocking HTTPS transport backed by `ureq 3.x` with `rustls`.
pub struct UreqTransport {
    agent: ureq::Agent,
    https_only: bool,
}

impl UreqTransport {
    /// Creates a new [`UreqTransport`].
    ///
    /// When `allow_insecure_http` is `false` (the default for production),
    /// plain `http://` URLs are rejected both by configuration and before
    /// sending the request.
    #[must_use]
    pub fn new(allow_insecure_http: bool, timeout: Duration) -> Self {
        let https_only = !allow_insecure_http;
        let config = ureq::Agent::config_builder()
            .https_only(https_only)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_resolve(Some(timeout))
            .timeout_connect(Some(timeout))
            .timeout_global(Some(timeout))
            .timeout_per_read(Some(timeout))
            .build();
        Self {
            agent: config.into(),
            https_only,
        }
    }

    fn url_permitted(&self, url: &str) -> bool {
        if self.https_only {
            url.starts_with("https://")
        } else {
            url.starts_with("https://") || url.starts_with("http://")
        }
    }
}

impl HttpTransport for UreqTransport {
    fn execute(&self, request: HttpRequest) -> HttpResponse {
        if !top_activity::enabled() {
            return self.exchange(request);
        }
        // The query and the body may hold a login: only the address is said.
        let address = Address(&request.url).to_string();
        let method = match request.method {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
        };
        let step = small_step!(Network, "{method} {address}");
        let response = self.exchange(request);
        drop(step);
        let bytes = response.body.len();
        match response.status_code {
            HttpResponse::CLIENT_ERROR => activity!(Warn, Network, "{address}: no answer"),
            HttpResponse::RETRYABLE_CLIENT_ERROR => {
                activity!(Warn, Network, "{address}: no answer, it can be tried again");
            }
            status @ 200..=299 => {
                activity!(Debug, Network, "{address}: status {status}, {bytes} bytes");
            }
            status => activity!(Warn, Network, "{address}: status {status}, {bytes} bytes"),
        }
        response
    }
}

impl UreqTransport {
    fn exchange(&self, request: HttpRequest) -> HttpResponse {
        if !self.url_permitted(&request.url) {
            return HttpResponse::with_status(
                HttpResponse::CLIENT_ERROR,
                b"disallowed URL scheme".to_vec(),
            );
        }

        let response = match request.method {
            HttpMethod::Get => self
                .agent
                .get(&request.url)
                .header("User-Agent", &request.user_agent)
                .call(),
            HttpMethod::Post => {
                let mut builder = self
                    .agent
                    .post(&request.url)
                    .header("User-Agent", &request.user_agent);
                if let Some(content_type) = request.content_type.as_deref() {
                    builder = builder.header("Content-Type", content_type);
                }
                let payload = request.body.as_deref().unwrap_or(&[]);
                builder.send(payload)
            }
        };

        let mut response = match response {
            Ok(resp) => resp,
            Err(err) => {
                let status = if is_retryable_ureq_error(&err) {
                    HttpResponse::RETRYABLE_CLIENT_ERROR
                } else {
                    HttpResponse::CLIENT_ERROR
                };
                return HttpResponse::with_status(status, Vec::new());
            }
        };

        let status_code = i32::from(response.status().as_u16());
        let Ok(body) = response
            .body_mut()
            .with_config()
            .limit(request.max_response_bytes)
            .read_to_vec()
        else {
            return HttpResponse::with_status(HttpResponse::RETRYABLE_CLIENT_ERROR, Vec::new());
        };

        // Ensure `request` (and any POST credential body) is dropped/wiped
        // before returning to the caller.
        drop(request);

        HttpResponse { status_code, body }
    }
}

fn is_retryable_ureq_error(error: &ureq::Error) -> bool {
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
