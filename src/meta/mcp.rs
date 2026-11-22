//! A minimal Model Context Protocol client over Streamable HTTP: JSON-RPC
//! requests POSTed to one URL, answered as JSON or as server-sent events.

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use ureq::Agent;

use crate::net::{body, truncate};

pub(crate) struct McpClient {
    pub url: String,
    pub http: Agent,
    pub session: String,
    pub proto: String,
    pub next_id: u64,
    pub agent: String,
    /// Requests are cut short at this time.
    pub deadline: Instant,
}

const LIMIT: u64 = 16 << 20;

fn rpc_error(e: &Value) -> String {
    let code = e.get("code").and_then(Value::as_i64).unwrap_or(0);
    let msg = e.get("message").and_then(Value::as_str).unwrap_or("");
    match e.get("data").filter(|d| !d.is_null()) {
        Some(d) => format!("rpc {code}: {msg} ({})", truncate(&d.to_string(), 300)),
        None => format!("rpc {code}: {msg}"),
    }
}

impl McpClient {
    fn timeout(&self) -> Duration {
        self.deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1))
    }

    fn post(&self, payload: &Value) -> Result<ureq::http::Response<ureq::Body>, String> {
        let mut req = self
            .http
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("User-Agent", &self.agent);
        if !self.session.is_empty() {
            req = req.header("Mcp-Session-Id", &self.session);
        }
        if !self.proto.is_empty() {
            req = req.header("MCP-Protocol-Version", &self.proto);
        }
        let t = self.timeout().min(Duration::from_secs(15));
        req.config()
            .timeout_global(Some(t))
            .build()
            .send(payload.to_string().as_bytes())
            .map_err(|e| e.to_string())
    }

    /// Sends a request and waits for its response.
    pub fn call(&mut self, method: &str, params: Option<Value>) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let mut payload = json!({"jsonrpc": "2.0", "id": id, "method": method});
        if let Some(p) = params {
            payload["params"] = p;
        }
        let mut resp = self.post(&payload)?;
        if let Some(sid) = resp
            .headers()
            .get("Mcp-Session-Id")
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
        {
            self.session = sid.to_string();
        }
        if resp.status() != 200 {
            let b = body(&mut resp, 2048).unwrap_or_default();
            return Err(format!(
                "{method}: HTTP {} {}",
                resp.status().as_u16(),
                truncate(String::from_utf8_lossy(&b).trim(), 300)
            ));
        }
        let sse = resp
            .headers()
            .get("Content-Type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.starts_with("text/event-stream"));
        let b = body(&mut resp, LIMIT).map_err(|e| format!("{method}: {e}"))?;
        let msgs = if sse {
            read_sse(&b)
        } else {
            decode_messages(&b)
        }
        .map_err(|e| format!("{method}: {e}"))?;
        let want = id.to_string();
        for m in msgs {
            let mid = match m.get("id") {
                Some(Value::String(s)) => s.clone(),
                Some(v) => v.to_string(),
                None => String::new(),
            };
            if mid != want {
                continue;
            }
            if let Some(e) = m.get("error").filter(|e| !e.is_null()) {
                return Err(rpc_error(e));
            }
            return Ok(m.get("result").cloned().unwrap_or(Value::Null));
        }
        Err(format!("{method}: no response with id {id}"))
    }

    /// Sends a notification (no response expected).
    pub fn notify(&self, method: &str) {
        if let Ok(mut resp) = self.post(&json!({"jsonrpc": "2.0", "method": method})) {
            let _ = body(&mut resp, 4096);
        }
    }

    /// Ends the session politely; failures are ignored.
    pub fn close(&self) {
        if self.session.is_empty() {
            return;
        }
        let mut req = self
            .http
            .delete(&self.url)
            .header("Mcp-Session-Id", &self.session)
            .header("User-Agent", &self.agent);
        if !self.proto.is_empty() {
            req = req.header("MCP-Protocol-Version", &self.proto);
        }
        let _ = req
            .config()
            .timeout_global(Some(self.timeout().min(Duration::from_secs(5))))
            .build()
            .call();
    }
}

fn decode_messages(b: &[u8]) -> Result<Vec<Value>, String> {
    let s = String::from_utf8_lossy(b);
    let s = s.trim();
    if s.is_empty() {
        return Err("empty response".into());
    }
    match serde_json::from_str::<Value>(s).map_err(|e| e.to_string())? {
        Value::Array(a) => Ok(a),
        v => Ok(vec![v]),
    }
}

/// Parses a text/event-stream body into JSON-RPC messages.
fn read_sse(b: &[u8]) -> Result<Vec<Value>, String> {
    let text = String::from_utf8_lossy(b);
    let mut out = Vec::new();
    let mut data: Vec<&str> = Vec::new();
    let flush = |data: &mut Vec<&str>, out: &mut Vec<Value>| {
        if !data.is_empty() {
            if let Ok(msgs) = decode_messages(data.join("\n").as_bytes()) {
                out.extend(msgs);
            }
            data.clear();
        }
    };
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            flush(&mut data, &mut out);
        } else if let Some(d) = line.strip_prefix("data:") {
            data.push(d.strip_prefix(' ').unwrap_or(d));
        }
    }
    flush(&mut data, &mut out);
    if out.is_empty() {
        return Err("no messages in event stream".into());
    }
    Ok(out)
}
