//! Incrementally read one JSON-RPC reply. GitHub sends event-stream responses
//! and may leave the stream open after the matching event arrives.
use super::{client::NETWORK, INVALID};
use serde_json::Value;

const LARGE: &str = "The server returned too much data. Try a smaller request.";

#[derive(Default)]
struct Events {
    data: Vec<u8>,
    line: Vec<u8>,
}

impl Events {
    fn push(&mut self, chunk: &[u8], id: u64) -> Result<Option<Value>, &'static str> {
        for segment in chunk.split_inclusive(|&c| c == b'\n') {
            self.line.extend_from_slice(segment);
            if !segment.ends_with(b"\n") {
                continue;
            }
            let line = &self.line[..self.line.len() - 1];
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if line.is_empty() && !self.data.is_empty() {
                let event: Value = serde_json::from_slice(&self.data).map_err(|_| INVALID)?;
                self.data.clear();
                if event["id"] == id && event.get("method").is_none() {
                    return Ok(Some(event));
                }
            } else if let Some(value) = line.strip_prefix(b"data:") {
                self.data
                    .extend_from_slice(value.strip_prefix(b" ").unwrap_or(value));
                self.data.push(b'\n');
            }
            self.line.clear();
        }
        Ok(None)
    }
}

pub(super) async fn read(
    mut response: reqwest::Response,
    limit: usize,
    id: u64,
) -> Result<Value, &'static str> {
    let streaming = match response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .map(str::trim)
    {
        Some("application/json") => false,
        Some("text/event-stream") => true,
        _ => return Err(INVALID),
    };
    let mut remaining = limit;
    let mut events = Events::default();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        remaining = remaining.checked_sub(chunk.len()).ok_or(LARGE)?;
        if streaming {
            if let Some(event) = events.push(&chunk, id)? {
                return Ok(event);
            }
        } else {
            body.extend_from_slice(&chunk)
        }
    }
    if streaming {
        return events.push(b"\n\n", id)?.ok_or(INVALID);
    }
    serde_json::from_slice(&body).map_err(|_| INVALID)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_comments_notifications_crlf_split_utf8_and_multiline_data() {
        let bytes=": ping\r\n\r\ndata: {\"method\":\"notifications/progress\"}\n\ndata: {\"id\":3}\n\nevent: message\r\ndata: {\"id\":4,\r\ndata: \"result\":\"café\"}\r\n\r\n".as_bytes();
        for size in 1..=bytes.len() {
            let mut reader = Events::default();
            let value = bytes
                .chunks(size)
                .find_map(|chunk| reader.push(chunk, 4).unwrap())
                .unwrap();
            assert_eq!(value["result"], "café");
        }
    }
}
