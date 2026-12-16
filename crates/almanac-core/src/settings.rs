//! `settings.toml` in the workspace: the person's choices, kept as a commented file they can edit.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// The file written on first run. Comments explain each setting; edits made through Almanac keep them.
pub const TEMPLATE: &str = r#"# Almanac settings. Edit freely: Almanac reads this file each time it starts.

# The model to chat with: a file name from the models folder, or the full path to a .gguf file.
# Leave empty to use the only model there is, or the first one found.
model = ""

# Where models and installed packs are kept. Relative paths are inside this folder.
models_dir = "models"
packs_dir = "packs"

[engine]
context = 32768      # tokens the model can see at once: the chat, tool results and library passages
gpu_layers = 999     # model layers run on the GPU; 0 runs everything on the CPU
threads = 0          # CPU threads; 0 lets the engine choose

[agent]
mode = "ask"         # ask: asks before writing files or running commands
                     # auto: writes files and runs sandboxed commands unless they look destructive
                     # read-only: no file edits or memory changes. Commands require a sandbox.
reasoning = "medium" # how long the model may think before answering: off, short, medium, long or unlimited
max_rounds = 30      # tool calls in a row before it must answer
condense = true      # when a chat is 70% full, the model sums up its earlier part so the chat can go on
                     # (false: the oldest parts are dropped instead)
command_timeout = 120  # seconds a command may run

[app]
theme = "system"     # the desktop app's look: system (follows the computer), light or dark
check_for_updates = false  # when the app starts, ask GitHub whether there's a newer version
notify = true        # when a chat finishes or needs your OK while you're in another app, say so

[voice]
listen = ""          # what turns your speech into text: "apple" (a Mac's own, macOS 26 and later), a
                     # speech model's name from the voice folder, or empty to choose: Apple's where it
                     # can, else the first speech model that listens
speak = ""           # what reads answers aloud: "system" (the computer's own voices), a speech model's
                     # name, or empty to choose: a speech model that speaks if there is one, else the
                     # computer's voices
voice = ""           # which of its voices, such as af_heart; empty for its first
speed = 1.0          # how fast it reads: 1.0 is its own pace
read_aloud = false   # read each answer aloud when it's done
language = ""        # the language you speak, such as en or fr; empty for the computer's own

[sandbox]
# Extra folders commands may read, such as toolchains in your home folder ("~/.cargo", "~/.rustup").
read_paths = []

# Folders the assistant may use besides this one. Add with `almanac grant PATH` (read-only)
# or `almanac grant --write PATH`. network = true lets commands run there use the internet.
#
# [[grants]]
# path = "/path/to/a/project"
# write = true
# network = false
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub model: String,
    pub models_dir: String,
    pub packs_dir: String,
    pub engine: EngineSettings,
    pub agent: AgentSettings,
    pub app: AppSettings,
    pub voice: VoiceSettings,
    pub sandbox: SandboxSettings,
    pub grants: Vec<Grant>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            model: String::new(),
            models_dir: "models".into(),
            packs_dir: "packs".into(),
            engine: EngineSettings::default(),
            agent: AgentSettings::default(),
            app: AppSettings::default(),
            voice: VoiceSettings::default(),
            sandbox: SandboxSettings::default(),
            grants: Vec::new(),
        }
    }
}

/// Speaking questions and hearing answers: see [`crate::voice`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceSettings {
    /// What turns speech into text: "apple", a speech model's name, or empty to choose.
    pub listen: String,
    /// What reads answers aloud: "system", a speech model's name, or empty to choose.
    pub speak: String,
    /// Which of its voices; empty for its first.
    pub voice: String,
    /// How fast it reads: 1.0 is its own pace.
    pub speed: f32,
    /// Read each answer aloud when it's done.
    pub read_aloud: bool,
    /// The language spoken, such as `en`; empty for the computer's own.
    pub language: String,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        VoiceSettings {
            listen: String::new(),
            speak: String::new(),
            voice: String::new(),
            speed: 1.0,
            read_aloud: false,
            language: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineSettings {
    pub context: u32,
    pub gpu_layers: i32,
    pub threads: u32,
}

impl Default for EngineSettings {
    fn default() -> Self {
        EngineSettings { context: 32768, gpu_layers: 999, threads: 0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Ask,
    Auto,
    ReadOnly,
}

impl std::str::FromStr for Mode {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "ask" => Ok(Mode::Ask),
            "auto" => Ok(Mode::Auto),
            "read-only" | "readonly" => Ok(Mode::ReadOnly),
            _ => anyhow::bail!("unknown mode {s:?}: use ask, auto or read-only"),
        }
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Mode::Ask => "ask",
            Mode::Auto => "auto",
            Mode::ReadOnly => "read-only",
        })
    }
}

/// The desktop app's look.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Follows the computer's light or dark setting.
    #[default]
    System,
    Light,
    Dark,
}

impl std::str::FromStr for Theme {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "system" => Ok(Theme::System),
            "light" => Ok(Theme::Light),
            "dark" => Ok(Theme::Dark),
            _ => anyhow::bail!("unknown theme {s:?}: use system, light or dark"),
        }
    }
}

impl std::fmt::Display for Theme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        })
    }
}

/// Settings only the desktop app uses.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: Theme,
    /// Look for a newer version when the app starts. Off unless the person turns it on: until
    /// then the app goes online only when asked to.
    pub check_for_updates: bool,
    /// A system notification when a chat finishes or needs the person's OK while they're in
    /// another app.
    pub notify: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings { theme: Theme::default(), check_for_updates: false, notify: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    pub mode: Mode,
    pub reasoning: String,
    pub max_rounds: u32,
    pub command_timeout: u64,
    /// Condense a chat nearing the context limit (see `agent::condense`) instead of dropping its
    /// oldest parts.
    pub condense: bool,
}

impl Default for AgentSettings {
    fn default() -> Self {
        AgentSettings {
            mode: Mode::Ask,
            reasoning: "medium".into(),
            max_rounds: 30,
            command_timeout: 120,
            condense: true,
        }
    }
}

impl AgentSettings {
    /// Tokens of reasoning allowed per round (-1: no limit, 0: none).
    pub fn reasoning_budget(&self) -> i32 {
        match self.reasoning.as_str() {
            "off" => 0,
            "short" => 1024,
            "long" => 16384,
            "unlimited" | "none" => -1,
            _ => 4096,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SandboxSettings {
    pub read_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Grant {
    pub path: String,
    #[serde(default)]
    pub write: bool,
    #[serde(default)]
    pub network: bool,
}

impl Settings {
    pub fn load(path: &Path) -> Result<Settings> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("{} has a mistake in it", path.display()))
    }

    /// A folder setting resolved against the workspace: `~` expands, relative paths are inside it.
    pub fn resolve_dir(root: &Path, value: &str) -> PathBuf {
        let expanded = expand_home(value);
        if expanded.is_absolute() { expanded } else { root.join(expanded) }
    }
}

pub fn expand_home(value: &str) -> PathBuf {
    if value == "~" {
        return dirs::home_dir().unwrap_or_default();
    }
    if let Some(rest) = value.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(value)
}

/// Edits `settings.toml` in place, keeping its comments and layout.
pub struct SettingsEditor {
    path: PathBuf,
    doc: toml_edit::DocumentMut,
}

impl SettingsEditor {
    pub fn open(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let doc = text.parse().with_context(|| format!("{} has a mistake in it", path.display()))?;
        Ok(SettingsEditor { path: path.to_owned(), doc })
    }

    pub fn set_str(&mut self, table: Option<&str>, key: &str, value: &str) {
        self.set(table, key, value);
    }

    /// Sets a value (a string, number or boolean), adding the table if it's missing.
    pub fn set(&mut self, table: Option<&str>, key: &str, value: impl Into<toml_edit::Value>) {
        match table {
            Some(t) => {
                if !self.doc.contains_table(t) {
                    self.doc[t] = toml_edit::table();
                }
                self.doc[t][key] = toml_edit::value(value);
            }
            None => self.doc[key] = toml_edit::value(value),
        }
    }

    /// Adds a grant, or updates the one for the same folder.
    pub fn upsert_grant(&mut self, grant: &Grant) {
        let grants = self.grants_mut();
        for table in grants.iter_mut() {
            if table.get("path").and_then(|v| v.as_str()) == Some(grant.path.as_str()) {
                table["write"] = toml_edit::value(grant.write);
                table["network"] = toml_edit::value(grant.network);
                return;
            }
        }
        let mut table = toml_edit::Table::new();
        table["path"] = toml_edit::value(grant.path.clone());
        table["write"] = toml_edit::value(grant.write);
        table["network"] = toml_edit::value(grant.network);
        grants.push(table);
    }

    /// Removes the grant for a folder; returns whether there was one.
    pub fn remove_grant(&mut self, path: &str) -> bool {
        let grants = self.grants_mut();
        let before = grants.len();
        grants.retain(|t| t.get("path").and_then(|v| v.as_str()) != Some(path));
        before != grants.len()
    }

    fn grants_mut(&mut self) -> &mut toml_edit::ArrayOfTables {
        if self.doc.get("grants").and_then(|g| g.as_array_of_tables()).is_none() {
            self.doc["grants"] = toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new());
        }
        self.doc["grants"].as_array_of_tables_mut().expect("grants is an array of tables")
    }

    pub fn save(&self) -> Result<()> {
        let text = self.doc.to_string();
        toml::from_str::<Settings>(&text).context("the new settings don't read back")?;
        crate::fsutil::write_atomic(&self.path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parses_to_defaults() {
        let s: Settings = toml::from_str(TEMPLATE).unwrap();
        assert_eq!(s.agent.mode, Mode::Ask);
        assert_eq!(s.engine.context, 32768);
        assert_eq!(s.app.theme, Theme::System);
        assert!(!s.app.check_for_updates, "the app goes online only when asked to");
        assert!(s.app.notify);
        assert!(AppSettings::default().notify, "a settings file without it notifies");
        assert!(s.agent.condense);
        assert!(s.grants.is_empty());
        assert_eq!(s.voice, VoiceSettings::default(), "the template's voice settings are the defaults");
        // Settings files from before voice existed get the defaults.
        let before = TEMPLATE.split("[voice]").next().unwrap();
        assert_eq!(toml::from_str::<Settings>(before).unwrap().voice.speed, 1.0);
        // Settings files from before condensing existed condense too.
        let old: String = TEMPLATE.lines().filter(|l| !l.starts_with("condense")).collect::<Vec<_>>().join("\n");
        assert!(toml::from_str::<Settings>(&old).unwrap().agent.condense);
    }

    #[test]
    fn theme_is_added_to_files_from_before_it_existed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let old =
            TEMPLATE.replace("[app]\n", "").lines().filter(|l| !l.starts_with("theme")).collect::<Vec<_>>().join("\n");
        std::fs::write(&path, format!("{old}\n[[grants]]\npath = \"/tmp/a\"\nwrite = true\n")).unwrap();
        assert_eq!(Settings::load(&path).unwrap().app.theme, Theme::System);
        let mut ed = SettingsEditor::open(&path).unwrap();
        ed.set_str(Some("app"), "theme", "dark");
        ed.save().unwrap();
        let s = Settings::load(&path).unwrap();
        assert_eq!(s.app.theme, Theme::Dark);
        assert_eq!(s.grants.len(), 1);
        assert!("Dark".parse::<Theme>().is_err());
    }

    #[test]
    fn editor_keeps_comments_and_adds_grants() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, TEMPLATE).unwrap();
        let mut ed = SettingsEditor::open(&path).unwrap();
        ed.upsert_grant(&Grant { path: "/tmp/a".into(), write: true, network: false });
        ed.upsert_grant(&Grant { path: "/tmp/b".into(), write: false, network: false });
        ed.upsert_grant(&Grant { path: "/tmp/a".into(), write: false, network: true });
        ed.set_str(None, "model", "x.gguf");
        ed.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# Almanac settings"));
        let s = Settings::load(&path).unwrap();
        assert_eq!(s.model, "x.gguf");
        assert_eq!(s.grants.len(), 2);
        assert_eq!(s.grants[0], Grant { path: "/tmp/a".into(), write: false, network: true });
        let mut ed = SettingsEditor::open(&path).unwrap();
        assert!(ed.remove_grant("/tmp/a"));
        ed.save().unwrap();
        assert_eq!(Settings::load(&path).unwrap().grants.len(), 1);
    }
}
