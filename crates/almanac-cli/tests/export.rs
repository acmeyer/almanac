use std::path::Path;
use std::process::{Command, Output};

use almanac_core::Workspace;
use almanac_core::chats::Chat;
use almanac_core::llm::Message;

fn almanac(home: &Path, args: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_almanac")).args(args).env("ALMANAC_HOME", home).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    output
}

#[test]
fn export_prints_saves_and_saves_all() {
    let home = tempfile::tempdir().unwrap();
    let ws = Workspace::open(home.path()).unwrap();
    let mut chat = Chat::new("m");
    chat.title = "Water: how much".into();
    chat.messages.push(Message::user("How much water should we store?"));
    chat.messages.push(Message {
        role: "assistant".into(),
        content: Some("A gallon a day.".into()),
        ..Default::default()
    });
    chat.save(&ws).unwrap();

    let shown = String::from_utf8(almanac(home.path(), &["export", "last"]).stdout).unwrap();
    assert!(shown.starts_with("# Water: how much\n"), "{shown}");
    assert!(shown.contains("How much water should we store?") && shown.contains("A gallon a day."), "{shown}");

    let out = tempfile::tempdir().unwrap();
    let json = out.path().join("water.json");
    almanac(home.path(), &["export", &chat.id, "-o", json.to_str().unwrap()]);
    let saved: Chat = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(saved.id, chat.id);

    almanac(home.path(), &["export", "--all", out.path().to_str().unwrap()]);
    let folder = std::fs::read_dir(out.path()).unwrap().flatten().find(|e| e.path().is_dir()).unwrap().path();
    let names: Vec<String> =
        std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().any(|n| n.ends_with(" Water - how much.md")), "{names:?}");
    assert!(folder.join("json").join(format!("{}.json", chat.id)).exists());
}

#[test]
fn export_needs_a_chat_or_all() {
    let home = tempfile::tempdir().unwrap();
    let output =
        Command::new(env!("CARGO_BIN_EXE_almanac")).arg("export").env("ALMANAC_HOME", home.path()).output().unwrap();
    assert!(!output.status.success());
}
