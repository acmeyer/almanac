//! Apple's own speech recognition, on a Mac with macOS 26 or later: Apple's SpeechAnalyzer, run by
//! the `apple-speech` helper Almanac ships beside itself (its source is in app/src-tauri/apple-speech).
//!
//! It runs on the Mac, and audio never leaves it. macOS gets the model for each language from Apple
//! once, when asked to ([`install`]), the way it does for dictation. Elsewhere, and on older Macs,
//! nothing here is available, and a speech model does the listening.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// Whether Apple's speech recognition can be used, for the language asked for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// It runs on this Mac.
    pub available: bool,
    /// The language it would use, such as `en-US`.
    pub locale: Option<String>,
    /// `installed`; `supported`, when macOS can get the language's model; `downloading`; or
    /// `unsupported`, for a language it doesn't know.
    pub status: Option<String>,
    /// Why it's not available.
    pub reason: Option<String>,
}

impl Status {
    pub fn ready(&self) -> bool {
        self.available && self.status.as_deref() == Some("installed")
    }

    /// It can be used once macOS gets the language's model.
    pub fn installable(&self) -> bool {
        self.available && matches!(self.status.as_deref(), Some("supported" | "downloading"))
    }
}

/// The helper, where it's bundled (or built, in a source checkout). Only on a Mac.
pub fn helper() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let names = ["apple-speech".to_owned(), format!("apple-speech-{}", crate::engine::TARGET)];
    crate::bundle::find(&names)
}

fn command(args: &[&str], locale: &str) -> Result<tokio::process::Command> {
    let helper = helper().context("Apple's speech recognition isn't part of this copy of Almanac.")?;
    let mut cmd = tokio::process::Command::new(helper);
    cmd.args(args);
    if !locale.is_empty() {
        cmd.args(["--locale", locale]);
    }
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    cmd.kill_on_drop(true);
    Ok(cmd)
}

/// The helper's JSON lines.
fn lines(out: &[u8]) -> Vec<serde_json::Value> {
    String::from_utf8_lossy(out).lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn error_of(lines: &[serde_json::Value]) -> Option<String> {
    lines.iter().rev().find_map(|v| v["error"].as_str().map(str::to_owned))
}

/// Whether it can be used, for `locale` (such as `en-US`; empty for the Mac's own language).
pub async fn status(locale: &str) -> Status {
    let not = |reason: String| Status { reason: Some(reason), ..Default::default() };
    let cmd = match command(&["status"], locale) {
        Ok(cmd) => cmd,
        Err(e) => return not(e.to_string()),
    };
    match quick_output(cmd).await {
        Ok(out) => {
            let lines = lines(&out);
            match lines.last() {
                Some(v) if v.get("error").is_none() => serde_json::from_value(v.clone()).unwrap_or_default(),
                _ => not(error_of(&lines).unwrap_or_else(|| "Apple's speech recognition didn't answer.".into())),
            }
        }
        Err(e) => not(format!("{e:#}")),
    }
}

/// Asks macOS to get its speech model for `locale` from Apple. `progress` gets the fraction done.
pub async fn install(locale: &str, progress: &mut (dyn FnMut(f64) + Send)) -> Result<()> {
    use tokio::io::AsyncBufReadExt;
    let mut child = command(&["install"], locale)?.spawn()?;
    let mut out = tokio::io::BufReader::new(child.stdout.take().context("no output")?).lines();
    let mut last = serde_json::Value::Null;
    while let Some(line) = out.next_line().await? {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if let Some(p) = v["progress"].as_f64() {
            progress(p);
        } else {
            last = v;
        }
    }
    let status = child.wait().await?;
    if let Some(e) = last["error"].as_str() {
        bail!("{e}");
    }
    if !status.success() {
        bail!("macOS couldn't get its speech model ({status}).");
    }
    Ok(())
}

/// The words in each recording, in order: one result per file.
pub async fn transcribe(files: &[&Path], locale: &str) -> Result<Vec<Result<String>>> {
    let paths: Vec<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let mut args = vec!["transcribe"];
    args.extend(paths.iter().map(String::as_str));
    let out = command(&args, locale)?.output().await?;
    let lines = lines(&out.stdout);
    if let Some(e) = lines.iter().find(|v| v.get("file").is_none()).and_then(|v| v["error"].as_str()) {
        bail!("{e}");
    }
    Ok(paths
        .iter()
        .map(|p| {
            let v = lines.iter().find(|v| v["file"].as_str() == Some(p.as_str()));
            match v {
                Some(v) if v["text"].is_string() => Ok(v["text"].as_str().unwrap_or("").to_owned()),
                Some(v) => bail!("{}", v["error"].as_str().unwrap_or("Apple's speech recognition failed.")),
                None => bail!("Apple's speech recognition stopped before it got to this recording."),
            }
        })
        .collect())
}

/// The output of a quick command; one that takes over a minute has hung.
async fn quick_output(mut cmd: tokio::process::Command) -> Result<Vec<u8>> {
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), cmd.output())
        .await
        .context("Apple's speech recognition didn't answer within a minute.")??;
    Ok(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_helpers_status() {
        let s: Status = serde_json::from_str(r#"{"available":true,"locale":"en-US","status":"supported"}"#).unwrap();
        assert!(s.installable() && !s.ready());
        let s: Status = serde_json::from_str(r#"{"available":true,"locale":"en-US","status":"installed"}"#).unwrap();
        assert!(s.ready());
        let s: Status = serde_json::from_str(r#"{"available":false,"reason":"Needs macOS 26 or later."}"#).unwrap();
        assert!(!s.ready() && !s.installable());
    }
}
