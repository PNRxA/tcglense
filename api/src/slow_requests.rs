//! One WARN line per slow HTTP request, so a latency spike can be traced to a route.
//!
//! sqlx already logs a slow *statement*; this is its HTTP twin. The time measured is from the
//! request reaching the middleware stack to its response **headers** (a streamed body, such as
//! an export, is not timed).
//!
//! **Privacy:** the line carries the method, axum's route *template* (`/api/u/{handle}`), the
//! status and the elapsed time, and nothing else. Never add the raw path, the query string, a
//! header, a user, a handle, an IP or an id. A request no route matched (a page document, a
//! static file, a 404) is logged as [`UNMATCHED`], because its path is all there would be to
//! name it by.

use std::time::Duration;

use axum::{
    extract::{MatchedPath, Request, State},
    http::{Method, StatusCode},
    middleware::Next,
    response::Response,
};
use tokio::time::Instant;

/// The route label of a request that matched no route.
const UNMATCHED: &str = "(unmatched)";

/// Route templates that hold a request open **by design**, so being slow says nothing: the
/// devices' long polls, MCP (a play-table wait lasts up to 45 s, and every tool shares the one
/// route) and the play table's socket. A new long-poll route joins this list;
/// `security_tests::slow_requests` fails when an entry no longer names a real route.
pub(crate) const HELD_OPEN_ROUTES: &[&str] = &[
    "/api/printers/device/jobs/next",
    "/api/life-devices/device/games/{game_id}",
    "/api/card-displays/device/state",
    crate::mcp::MCP_PATH,
    "/api/tools/{game}/play/rooms/{code}/ws",
];

/// `SLOW_REQUEST_MS` as the middleware's state: `0` turns the log off.
pub(crate) fn threshold(slow_request_ms: u64) -> Option<Duration> {
    (slow_request_ms > 0).then(|| Duration::from_millis(slow_request_ms))
}

/// Middleware: log the request if it takes at least the threshold. Must be applied with
/// `Router::layer`, which runs after routing, or there is no [`MatchedPath`] to read.
pub(crate) async fn log_slow_requests(
    State(threshold): State<Option<Duration>>,
    request: Request,
    next: Next,
) -> Response {
    let Some(threshold) = threshold else {
        return next.run(request).await;
    };
    let mut timer = RequestTimer {
        started: Instant::now(),
        threshold,
        method: request.method().clone(),
        route: request.extensions().get::<MatchedPath>().cloned(),
        status: None,
    };
    let response = next.run(request).await;
    timer.status = Some(response.status());
    response
}

/// Logs on drop, so a request whose client gave up (the server drops its future, and nothing
/// after the `await` runs) is still reported: it has no `status`.
struct RequestTimer {
    started: Instant,
    threshold: Duration,
    method: Method,
    route: Option<MatchedPath>,
    status: Option<StatusCode>,
}

impl Drop for RequestTimer {
    fn drop(&mut self) {
        let elapsed = self.started.elapsed();
        if elapsed < self.threshold {
            return;
        }
        let route = self.route.as_ref().map_or(UNMATCHED, MatchedPath::as_str);
        if HELD_OPEN_ROUTES.contains(&route) {
            return;
        }
        tracing::warn!(
            method = method_label(&self.method),
            route,
            status = self.status.map(|status| status.as_u16()),
            elapsed_ms = elapsed.as_millis() as u64,
            aborted = self.status.is_none(),
            "slow request"
        );
    }
}

/// The method's name, or `OTHER` for an extension method: that is free text from the client.
fn method_label(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::PATCH => "PATCH",
        Method::DELETE => "DELETE",
        Method::OPTIONS => "OPTIONS",
        _ => "OTHER",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    use axum::{Router, body::Body, middleware::from_fn_with_state, routing::any};
    use tower::ServiceExt;
    use tracing_subscriber::{EnvFilter, fmt::MakeWriter};

    use super::*;

    /// Everything logged on this thread while its guard lives, under production's `RUST_LOG`.
    #[derive(Clone, Default)]
    pub(crate) struct CapturedLog(Arc<Mutex<Vec<u8>>>);

    impl CapturedLog {
        pub(crate) fn start() -> (Self, tracing::subscriber::DefaultGuard) {
            let log = Self::default();
            let subscriber = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_env_filter(EnvFilter::new("info,sqlx::query=warn"))
                .with_writer(log.clone())
                .finish();
            (log, tracing::subscriber::set_default(subscriber))
        }

        /// The slow-request lines so far.
        pub(crate) fn slow_lines(&self) -> Vec<String> {
            String::from_utf8(self.0.lock().unwrap().clone())
                .unwrap()
                .lines()
                .filter(|line| line.contains("slow request"))
                .map(str::to_string)
                .collect()
        }
    }

    impl io::Write for CapturedLog {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for CapturedLog {
        type Writer = Self;
        fn make_writer(&'a self) -> Self {
            self.clone()
        }
    }

    /// A route (and a fallback) that each take `takes` of tokio's paused time to answer.
    fn app(route: &str, takes: Duration, slow_request_ms: u64) -> Router {
        let handler = move || async move {
            tokio::time::sleep(takes).await;
            StatusCode::IM_A_TEAPOT
        };
        Router::new()
            .route(route, any(handler))
            .fallback(handler)
            .layer(from_fn_with_state(
                threshold(slow_request_ms),
                log_slow_requests,
            ))
    }

    fn request(method: &str, uri: &str) -> Request {
        Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap()
    }

    const ROUTE: &str = "/api/u/{handle}/cards/{id}";
    const URI: &str = "/api/u/alice-0001/cards/98765?q=private-search";

    fn assert_names_nobody(line: &str) {
        for secret in ["alice", "0001", "98765", "private-search", "?"] {
            assert!(!line.contains(secret), "{secret} leaked: {line}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_at_the_threshold_logs_its_template_and_nothing_private() {
        let (log, _guard) = CapturedLog::start();
        let response = app(ROUTE, Duration::from_millis(1000), 1000)
            .oneshot(request("GET", URI))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::IM_A_TEAPOT);

        let lines = log.slow_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        let line = &lines[0];
        for field in [
            "WARN",
            "method=\"GET\"",
            "route=\"/api/u/{handle}/cards/{id}\"",
            "status=418",
            "elapsed_ms=100",
            "aborted=false",
        ] {
            assert!(line.contains(field), "{field} missing: {line}");
        }
        assert_names_nobody(line);
    }

    #[tokio::test(start_paused = true)]
    async fn a_fast_request_is_not_logged() {
        let (log, _guard) = CapturedLog::start();
        app(ROUTE, Duration::from_millis(900), 1000)
            .oneshot(request("GET", URI))
            .await
            .unwrap();
        assert!(log.slow_lines().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn zero_turns_it_off() {
        let (log, _guard) = CapturedLog::start();
        app(ROUTE, Duration::from_secs(60), 0)
            .oneshot(request("GET", URI))
            .await
            .unwrap();
        assert!(log.slow_lines().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn routes_held_open_by_design_are_not_logged() {
        let (log, _guard) = CapturedLog::start();
        for route in HELD_OPEN_ROUTES {
            let uri = route.replace(['{', '}'], "");
            let response = app(route, Duration::from_secs(45), 1000)
                .oneshot(request("GET", &uri))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::IM_A_TEAPOT);
        }
        assert!(log.slow_lines().is_empty(), "{:?}", log.slow_lines());
    }

    #[tokio::test(start_paused = true)]
    async fn an_aborted_request_is_logged_without_a_status() {
        let (log, _guard) = CapturedLog::start();
        let slow = app(ROUTE, Duration::from_secs(60), 1000);

        // Gone before the threshold: nothing to report.
        let early = slow.clone().oneshot(request("GET", URI));
        assert!(
            tokio::time::timeout(Duration::from_millis(500), early)
                .await
                .is_err()
        );
        assert!(log.slow_lines().is_empty());

        let late = slow.oneshot(request("POST", URI));
        assert!(
            tokio::time::timeout(Duration::from_secs(5), late)
                .await
                .is_err()
        );
        let lines = log.slow_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("aborted=true"), "{}", lines[0]);
        assert!(lines[0].contains("method=\"POST\""), "{}", lines[0]);
        assert!(!lines[0].contains("status="), "{}", lines[0]);
        assert_names_nobody(&lines[0]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_unmatched_request_gets_the_fixed_label_and_an_odd_method_a_generic_one() {
        let (log, _guard) = CapturedLog::start();
        app("/api/other", Duration::from_secs(2), 1000)
            .oneshot(request("ALICE-0001", URI))
            .await
            .unwrap();
        let lines = log.slow_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("route=\"(unmatched)\""), "{}", lines[0]);
        assert!(lines[0].contains("method=\"OTHER\""), "{}", lines[0]);
        assert_names_nobody(&lines[0]);
    }
}
