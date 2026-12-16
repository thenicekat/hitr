//! In-memory MCP activity. Only the broker owns the prepared HTTP request.
//! The desktop returns a one-shot decision, never a replacement request.
use super::{redact_body, McpMode};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::{oneshot, watch};

const HISTORY: usize = 20;
const REVIEW_LIMIT: usize = 16 * 1024;
pub(super) const REVIEW_TIME: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum Phase {
    Pending,
    Sending,
    Complete,
    Failed,
    Denied,
    Expired,
    Cancelled,
}

#[derive(Serialize)]
struct Entry {
    id: u64,
    method: String,
    name: String,
    environment: String,
    started: u64,
    phase: Phase,
    status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<&'static str>,
    latency: Option<u64>,
    review: Option<String>,
    #[serde(skip)]
    decision: Option<oneshot::Sender<bool>>,
}

#[derive(Default)]
struct Log {
    next: u64,
    entries: VecDeque<Entry>,
}

pub(crate) struct Activity {
    log: Mutex<Log>,
    changed: watch::Sender<()>,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            log: Mutex::default(),
            changed: watch::channel(()).0,
        }
    }
}

impl Activity {
    pub(crate) fn subscribe(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    pub(crate) fn snapshot(&self) -> serde_json::Value {
        serde_json::json!(self.log.lock().unwrap().entries)
    }

    pub(crate) fn decide(&self, id: u64, allow: bool) -> Result<(), String> {
        let mut log = self.log.lock().unwrap();
        let sender = log
            .entries
            .iter_mut()
            .find(|row| row.id == id)
            .and_then(|row| row.decision.take())
            .ok_or("This request is no longer waiting.")?;
        sender
            .send(allow)
            .map_err(|_| "This request has ended.".into())
    }

    pub(super) fn start(
        &self,
        request: &reqwest::Request,
        name: &str,
        environment: &str,
        mode: McpMode,
        secrets: &[String],
    ) -> (Call<'_>, Option<oneshot::Receiver<bool>>) {
        let method = request.method().as_str();
        let review = (mode == McpMode::ApprovalRequired).then(|| preview(request, secrets));
        self.record(method, name, environment, review)
    }

    pub(super) fn record(
        &self,
        method: &str,
        name: &str,
        environment: &str,
        review: Option<String>,
    ) -> (Call<'_>, Option<oneshot::Receiver<bool>>) {
        let (decision, response) = if review.is_some() {
            let (tx, rx) = oneshot::channel();
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };
        let mut log = self.log.lock().unwrap();
        log.next += 1;
        let id = log.next;
        log.entries.push_front(Entry {
            id,
            started: crate::http::now_ms(),
            method: method.to_string(),
            name: name.chars().take(160).collect(),
            environment: environment.chars().take(120).collect(),
            phase: if review.is_some() {
                Phase::Pending
            } else {
                Phase::Sending
            },
            status: None,
            failure: None,
            latency: None,
            review,
            decision,
        });
        self.changed.send_replace(());
        (
            Call {
                activity: self,
                id,
                finished: false,
            },
            response,
        )
    }
}

// Headers and query values can carry arbitrary credentials. Show the initial
// destination and a bounded body only while the decision is outstanding.
fn preview(request: &reqwest::Request, secrets: &[String]) -> String {
    let url = request.url();
    let mut text = redact_body(
        format!("{}{}", url.origin().ascii_serialization(), url.path()),
        secrets,
    );
    if url.query().is_some() {
        text.push_str("\nQuery values hidden");
    }
    if let Some(body) = request.body() {
        text.push_str("\n\n");
        match body
            .as_bytes()
            .filter(|bytes| bytes.len() <= REVIEW_LIMIT)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
        {
            Some(raw) => {
                let redacted = redact_body(raw.to_string(), secrets);
                text.push_str(&redacted);
            }
            None => text.push_str("Body hidden (binary or over 16 KiB)"),
        }
    }
    text
}

pub(super) struct Call<'a> {
    activity: &'a Activity,
    id: u64,
    finished: bool,
}

impl Call<'_> {
    // Only static, adapter-authored messages reach activity. The upstream
    // result, request data and account credentials never enter diagnostics.
    pub(super) fn plugin_result(&mut self, failure: Option<&'static str>, elapsed: Duration) {
        self.finish(
            if failure.is_some() {
                Phase::Failed
            } else {
                Phase::Complete
            },
            None,
            Some(elapsed.as_millis() as u64),
            failure,
        );
    }

    pub(super) fn update(&mut self, phase: Phase, result: Option<(u16, u64)>) {
        self.finish(phase, result.map(|r| r.0), result.map(|r| r.1), None)
    }

    fn finish(
        &mut self,
        phase: Phase,
        status: Option<u16>,
        latency: Option<u64>,
        failure: Option<&'static str>,
    ) {
        let mut log = self.activity.log.lock().unwrap();
        if let Some(row) = log.entries.iter_mut().find(|row| row.id == self.id) {
            row.phase = phase;
            row.review = None;
            row.decision = None;
            row.status = status;
            row.latency = latency;
            row.failure = failure;
        }
        self.finished = phase != Phase::Sending;
        let mut completed = 0;
        log.entries.retain(|row| {
            if matches!(row.phase, Phase::Pending | Phase::Sending) {
                return true;
            }
            completed += 1;
            completed <= HISTORY
        });
        self.activity.changed.send_replace(());
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.update(Phase::Cancelled, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fully_approved_calls_skip_review_and_history_cannot_evict_pending() {
        let activity = Activity::default();
        let client = reqwest::Client::new();
        let request = client
            .post("https://example.test/items?custom=private")
            .header("authorization", "Bearer test-secret")
            .body(r#"{"count":3,"password":"test-secret","value":"key123"}"#)
            .build()
            .unwrap();
        let (call, decision) = activity.start(
            &request,
            "Update",
            "test",
            McpMode::ApprovalRequired,
            &["key123".into()],
        );
        assert!(decision.is_some());
        let preview = activity.snapshot()[0]["review"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(preview.contains("https://example.test/items") && preview.contains("count"));
        for secret in ["test-secret", "key123", "private", "authorization"] {
            assert!(!preview.contains(secret));
        }
        for method in ["GET", "HEAD", "PATCH", "PUT", "OPTIONS", "DELETE", "CUSTOM"] {
            let req = client
                .request(method.parse().unwrap(), "https://example.test")
                .build()
                .unwrap();
            let (_active, rx) =
                activity.start(&req, method, "test", McpMode::ApprovalRequired, &[]);
            assert!(rx.is_some());
        }
        for method in ["GET", "HEAD"].into_iter().cycle().take(HISTORY + 1) {
            let req = client
                .request(method.parse().unwrap(), "https://example.test")
                .build()
                .unwrap();
            let (mut active, rx) =
                activity.start(&req, method, "test", McpMode::FullyApproved, &[]);
            assert!(rx.is_none());
            active.update(Phase::Complete, Some((200, 12)));
        }
        assert_eq!(activity.snapshot().as_array().unwrap().len(), HISTORY + 1);
        assert!(activity.decide(call.id, false).is_ok());
        drop(call);
        assert_eq!(activity.snapshot().as_array().unwrap().len(), HISTORY);
        assert!(!activity.snapshot().to_string().contains("count"));
    }
}
