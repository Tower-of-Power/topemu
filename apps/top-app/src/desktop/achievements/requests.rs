// SPDX-License-Identifier: MPL-2.0
//! The requests of `RetroAchievements`, written to the console window.

use top_achievements::{HttpMethod, HttpRequest, HttpResponse, HttpTransport};
use top_activity::{Address, Area, Level, small_step};

/// A transport that says what it asks for and what comes back. The query and
/// the body may hold a login, so only the address without them is written.
pub(super) struct Told<T>(pub(super) T);

impl<T: HttpTransport> HttpTransport for Told<T> {
    fn execute(&self, request: HttpRequest) -> HttpResponse {
        if !top_activity::enabled() {
            return self.0.execute(request);
        }
        let address = Address(&request.url).to_string();
        let method = match request.method {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
        };
        let step = small_step!(Network, "{method} {address}");
        let response = self.0.execute(request);
        drop(step);
        let (level, answer) = answer(&response);
        top_activity::report(level, Area::Network, format_args!("{address}: {answer}"));
        response
    }
}

fn answer(response: &HttpResponse) -> (Level, String) {
    let bytes = response.body.len();
    match response.status_code {
        HttpResponse::CLIENT_ERROR => (Level::Warn, "no answer".into()),
        HttpResponse::RETRYABLE_CLIENT_ERROR => {
            (Level::Warn, "no answer, it can be tried again".into())
        }
        status @ 200..=299 => (Level::Debug, format!("status {status}, {bytes} bytes")),
        status => (Level::Warn, format!("status {status}, {bytes} bytes")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_told_by_its_status_and_size_alone() {
        for (status, level, text) in [
            (200, Level::Debug, "status 200, 6 bytes"),
            (404, Level::Warn, "status 404, 6 bytes"),
            (HttpResponse::CLIENT_ERROR, Level::Warn, "no answer"),
            (
                HttpResponse::RETRYABLE_CLIENT_ERROR,
                Level::Warn,
                "no answer, it can be tried again",
            ),
        ] {
            let response = HttpResponse::with_status(status, "secret");
            assert_eq!(answer(&response), (level, text.into()));
        }
    }
}
