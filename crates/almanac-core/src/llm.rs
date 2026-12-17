//! Talking to the engine: its OpenAI-style chat API, streamed.

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Photos sent with it, as data URLs. Not saved: they're kept as files with the chat.
    #[serde(skip)]
    pub images: Vec<String>,
}

impl Message {
    pub fn system(text: impl Into<String>) -> Self {
        Message { role: "system".into(), content: Some(text.into()), ..Default::default() }
    }
    pub fn user(text: impl Into<String>) -> Self {
        Message { role: "user".into(), content: Some(text.into()), ..Default::default() }
    }
    pub fn tool(call_id: &str, text: impl Into<String>) -> Self {
        Message {
            role: "tool".into(),
            content: Some(text.into()),
            tool_call_id: Some(call_id.into()),
            ..Default::default()
        }
    }
    pub fn text(&self) -> &str {
        self.content.as_deref().unwrap_or("")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "function_type")]
    pub kind: String,
    pub function: FunctionCall,
}

fn function_type() -> String {
    "function".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FunctionCall {
    pub name: String,
    /// JSON text, as the model wrote it.
    pub arguments: String,
}

impl ToolCall {
    /// The arguments as a JSON object; models occasionally send none or broken JSON.
    pub fn args(&self) -> Value {
        match serde_json::from_str::<Value>(self.function.arguments.trim()) {
            Ok(v @ Value::Object(_)) => v,
            _ => json!({}),
        }
    }
}

/// A piece of the answer as it streams in.
#[derive(Debug, Clone)]
pub enum Delta {
    Text(String),
    Reasoning(String),
    /// The model started writing a tool call.
    ToolCall(String),
}

#[derive(Debug, Clone, Default)]
pub struct Completion {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    /// stop, length, tool_calls; empty when cancelled.
    pub finish_reason: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub tokens_per_second: f64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Request<'a> {
    pub messages: &'a [Message],
    pub tools: Option<&'a [Value]>,
    pub max_tokens: Option<u32>,
    /// "none" turns reasoning off for models that reason.
    pub reasoning_effort: Option<&'a str>,
    pub temperature: Option<f32>,
}

#[derive(Clone)]
pub struct Llm {
    http: reqwest::Client,
    base: String,
    key: String,
}

/// A message as the engine takes it: one with photos has them as image parts before its text.
fn wire(m: &Message) -> Value {
    let mut v = serde_json::to_value(m).unwrap_or(Value::Null);
    if !m.images.is_empty() {
        let mut parts: Vec<Value> =
            m.images.iter().map(|url| json!({ "type": "image_url", "image_url": { "url": url } })).collect();
        parts.push(json!({ "type": "text", "text": m.text() }));
        v["content"] = Value::Array(parts);
    }
    v
}

impl Llm {
    pub fn new(base: String, key: String) -> Self {
        // Requests can include private documents. Keep them on the chosen loopback endpoint.
        // Each request gets a new connection: one kept open between requests can be closed by
        // the engine just as the next request goes out on it, and a loopback connection costs
        // next to nothing.
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(0)
            .build()
            .expect("http client");
        Llm { http, base, key }
    }

    /// Sends a chat request. If the connection fails before any answer comes back, it's tried
    /// once more after a moment: the engine either never got the request or dropped it unanswered.
    async fn post_chat(&self, body: &Value) -> reqwest::Result<reqwest::Response> {
        let send =
            || self.http.post(format!("{}/v1/chat/completions", self.base)).bearer_auth(&self.key).json(body).send();
        match send().await {
            Err(e) if e.is_connect() || e.is_request() => {
                tokio::time::sleep(Duration::from_millis(300)).await;
                send().await
            }
            sent => sent,
        }
    }

    pub async fn health(&self) -> Result<bool> {
        let resp = self.http.get(format!("{}/health", self.base)).bearer_auth(&self.key).send().await?;
        Ok(resp.status().is_success())
    }

    pub async fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let resp = self.http.get(format!("{}{path}", self.base)).bearer_auth(&self.key).send().await?;
        Ok(resp.error_for_status()?.json().await?)
    }

    fn body(req: &Request<'_>, stream: bool) -> Value {
        let messages: Vec<Value> = req.messages.iter().map(wire).collect();
        let mut body = json!({ "messages": messages, "stream": stream });
        if stream {
            body["stream_options"] = json!({ "include_usage": true });
        }
        if let Some(tools) = req.tools
            && !tools.is_empty()
        {
            body["tools"] = json!(tools);
        }
        if let Some(n) = req.max_tokens {
            body["max_tokens"] = json!(n);
        }
        if let Some(e) = req.reasoning_effort {
            body["reasoning_effort"] = json!(e);
        }
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }
        body
    }

    /// One answer, without streaming: for short side tasks.
    pub async fn complete(&self, req: &Request<'_>) -> Result<String> {
        let resp = self.post_chat(&Self::body(req, false)).await?;
        let status = resp.status();
        let v: Value = resp.json().await?;
        if !status.is_success() {
            bail!("engine error {status}: {}", error_text(&v));
        }
        Ok(v["choices"][0]["message"]["content"].as_str().unwrap_or("").to_owned())
    }

    /// Streams an answer, calling `on` for each piece; returns the whole of it.
    /// Cancelling ends the request (the engine stops generating) and returns what came so far.
    pub async fn stream(
        &self,
        req: &Request<'_>,
        cancel: &CancellationToken,
        mut on: impl FnMut(Delta),
    ) -> Result<Completion> {
        let body = Self::body(req, true);
        let send = self.post_chat(&body);
        let resp = tokio::select! {
            r = send => r.context("the engine isn't answering")?,
            _ = cancel.cancelled() => return Ok(Completion { cancelled: true, ..Default::default() }),
        };
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let v: Value = serde_json::from_str(&text).unwrap_or(json!({ "error": text }));
            bail!("engine error {status}: {}", error_text(&v));
        }

        let mut out = Completion::default();
        let mut calls: Vec<ToolCall> = Vec::new();
        let mut buf: Vec<u8> = Vec::new();
        let mut body = resp.bytes_stream();
        'read: loop {
            let chunk = tokio::select! {
                c = body.next() => c,
                _ = cancel.cancelled() => { out.cancelled = true; break 'read; }
            };
            let Some(chunk) = chunk else { break };
            buf.extend_from_slice(&chunk.context("the engine stopped mid-answer")?);
            while let Some(end) = find_event_end(&buf) {
                let event: Vec<u8> = buf.drain(..end.0 + end.1).collect();
                let event = String::from_utf8_lossy(&event[..end.0]).to_string();
                let data: String = event
                    .lines()
                    .filter_map(|l| l.strip_prefix("data:"))
                    .map(|l| l.strip_prefix(' ').unwrap_or(l))
                    .collect::<Vec<_>>()
                    .join("\n");
                if data.is_empty() {
                    continue;
                }
                if data == "[DONE]" {
                    break 'read;
                }
                let v: Value = serde_json::from_str(&data).with_context(|| format!("unreadable event: {data}"))?;
                if v.get("error").is_some() {
                    bail!("engine error: {}", error_text(&v));
                }
                apply_chunk(&v, &mut out, &mut calls, &mut on);
            }
        }
        out.tool_calls = calls.into_iter().filter(|c| !c.function.name.is_empty()).collect();
        for (i, call) in out.tool_calls.iter_mut().enumerate() {
            if call.id.is_empty() {
                call.id = format!("call_{i}");
            }
        }
        Ok(out)
    }
}

/// Where the first server-sent event in `buf` ends: (length, separator length).
fn find_event_end(buf: &[u8]) -> Option<(usize, usize)> {
    for i in 0..buf.len().saturating_sub(1) {
        if buf[i] == b'\n' && buf[i + 1] == b'\n' {
            return Some((i, 2));
        }
        if i + 3 < buf.len() && &buf[i..i + 4] == b"\r\n\r\n" {
            return Some((i, 4));
        }
    }
    None
}

fn apply_chunk(v: &Value, out: &mut Completion, calls: &mut Vec<ToolCall>, on: &mut impl FnMut(Delta)) {
    if let Some(usage) = v.get("usage").filter(|u| u.is_object()) {
        out.prompt_tokens = usage["prompt_tokens"].as_u64().unwrap_or(0) as u32;
        out.completion_tokens = usage["completion_tokens"].as_u64().unwrap_or(0) as u32;
    }
    if let Some(tps) = v["timings"]["predicted_per_second"].as_f64() {
        out.tokens_per_second = tps;
    }
    let Some(choice) = v["choices"].get(0) else { return };
    if let Some(reason) = choice["finish_reason"].as_str() {
        out.finish_reason = reason.to_owned();
    }
    let delta = &choice["delta"];
    if let Some(t) = delta["reasoning_content"].as_str().filter(|t| !t.is_empty()) {
        out.reasoning.push_str(t);
        on(Delta::Reasoning(t.to_owned()));
    }
    if let Some(t) = delta["content"].as_str().filter(|t| !t.is_empty()) {
        out.content.push_str(t);
        on(Delta::Text(t.to_owned()));
    }
    if let Some(parts) = delta["tool_calls"].as_array() {
        for part in parts {
            let index = part["index"].as_u64().unwrap_or(calls.len() as u64) as usize;
            while calls.len() <= index {
                calls.push(ToolCall { kind: "function".into(), ..Default::default() });
            }
            let call = &mut calls[index];
            if let Some(id) = part["id"].as_str() {
                call.id = id.to_owned();
            }
            if let Some(name) = part["function"]["name"].as_str() {
                if call.function.name.is_empty() {
                    on(Delta::ToolCall(name.to_owned()));
                }
                call.function.name.push_str(name);
            }
            if let Some(args) = part["function"]["arguments"].as_str() {
                call.function.arguments.push_str(args);
            }
        }
    }
}

/// The fields of a form upload (multipart/form-data): `file` goes as a file named `file_name`.
fn form(file: &[u8], file_name: &str, fields: &[(&str, &str)]) -> (String, Vec<u8>) {
    let boundary = format!("almanac-{}", hex::encode(rand::random::<[u8; 12]>()));
    let mut body = Vec::with_capacity(file.len() + 512);
    for (name, value) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
        );
    }
    // A file name with quotes or line breaks would break the form; it's only a label.
    let file_name: String = file_name.chars().filter(|c| !matches!(c, '"' | '\r' | '\n')).collect();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(file);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

impl Llm {
    /// The words in a recording (WAV, MP3 or FLAC), from an engine running a model that hears:
    /// see [`crate::voice`]. `language` is a code such as `en`, or empty to let the model tell.
    pub async fn transcribe(&self, audio: &[u8], file_name: &str, language: &str) -> Result<String> {
        let mut fields = vec![("response_format", "json")];
        if !language.is_empty() {
            fields.push(("language", language));
        }
        let (content_type, body) = form(audio, file_name, &fields);
        let resp = self
            .http
            .post(format!("{}/v1/audio/transcriptions", self.base))
            .bearer_auth(&self.key)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(body)
            .send()
            .await?;
        let status = resp.status();
        let v: Value = resp.json().await?;
        if !status.is_success() {
            bail!("engine error {status}: {}", error_text(&v));
        }
        Ok(v["text"].as_str().unwrap_or("").trim().to_owned())
    }

    /// `text` spoken, as a WAV recording, from an engine running a model that speaks. `voice` is
    /// one of its voices (empty for its default) and `speed` 1.0 for its own pace.
    pub async fn speak(&self, text: &str, voice: &str, speed: f32) -> Result<Vec<u8>> {
        let mut body = json!({ "input": text, "response_format": "wav" });
        if !voice.is_empty() {
            body["voice"] = json!(voice);
        }
        if (speed - 1.0).abs() > 0.01 {
            body["speed"] = json!(speed);
        }
        let resp =
            self.http.post(format!("{}/v1/audio/speech", self.base)).bearer_auth(&self.key).json(&body).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let v: Value = resp.json().await.unwrap_or(Value::Null);
            bail!("engine error {status}: {}", error_text(&v));
        }
        Ok(resp.bytes().await?.to_vec())
    }
}

fn error_text(v: &Value) -> String {
    v["error"]["message"].as_str().or_else(|| v["error"].as_str()).map(str::to_owned).unwrap_or_else(|| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn engine_requests_do_not_follow_redirects() {
        use std::io::{BufRead, BufReader, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            drop(listener);
            for line in BufReader::new(&socket).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            socket.write_all(b"HTTP/1.1 307 Temporary Redirect\r\nLocation: /elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        // Following the redirect would try to connect to the closed listener.
        assert!(!Llm::new(base, "test".into()).health().await.unwrap());
        server.join().unwrap();
    }

    #[tokio::test]
    async fn a_dropped_connection_is_tried_again() {
        use std::io::{BufRead, BufReader, Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            // The first connection closes as soon as the request's headers are in, unanswered.
            let (socket, _) = listener.accept().unwrap();
            for line in BufReader::new(&socket).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            drop(socket);
            // The second gets an answer.
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let event = json!({"choices":[{"delta":{"content":"hello"}}]});
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {event}\n\ndata: [DONE]\n\n"
            )
            .unwrap();
        });
        let llm = Llm::new(base, "test".into());
        let messages = [Message::user("hi")];
        let req = Request { messages: &messages, ..Default::default() };
        let done = llm.stream(&req, &CancellationToken::new(), |_| {}).await.unwrap();
        assert_eq!(done.content, "hello");
        server.join().unwrap();
    }

    #[test]
    fn assembles_streamed_tool_calls() {
        let mut out = Completion::default();
        let mut calls = Vec::new();
        let mut seen = Vec::new();
        let chunks = [
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","type":"function","function":{"name":"read_file","arguments":"{"}}]}}]}),
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"path\":\"x\"}"}}]}}]}),
            json!({"choices":[{"delta":{"reasoning_content":"hmm","content":"ok"},"finish_reason":"tool_calls"}]}),
            json!({"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5}}),
        ];
        for c in &chunks {
            apply_chunk(c, &mut out, &mut calls, &mut |d| seen.push(format!("{d:?}")));
        }
        assert_eq!(calls[0].function.name, "read_file");
        assert_eq!(calls[0].args()["path"], "x");
        assert_eq!(out.content, "ok");
        assert_eq!(out.reasoning, "hmm");
        assert_eq!(out.finish_reason, "tool_calls");
        assert_eq!(out.prompt_tokens, 10);
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn finds_event_boundaries() {
        assert_eq!(find_event_end(b"data: x\n\ndata: y"), Some((7, 2)));
        assert_eq!(find_event_end(b"data: x\r\n\r\n"), Some((7, 4)));
        assert_eq!(find_event_end(b"data: x\n"), None);
    }
}
