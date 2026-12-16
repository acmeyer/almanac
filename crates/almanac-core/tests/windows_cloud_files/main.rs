//! Windows Files On-Demand. CI uses a disposable provider, live OneDrive is opt-in.
#![cfg(windows)]

mod provider;

use std::collections::BTreeSet;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use almanac_core::{
    Workspace,
    access::{Access, check_grant},
    agent::tools::{self, Action, Allowances, Check},
    library::Libraries,
    settings::Mode,
    undo::Undo,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::Storage::{CloudFilters::*, FileSystem::*};

const NAME: &str = "Café notes.txt";
const ORIGINAL: &str = "Original line\r\nCafé\r\n";

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn check_hr(hr: i32, operation: &str) -> Result<()> {
    ensure!(hr >= 0, "{operation} failed ({hr:#010x})");
    Ok(())
}

// Inspect the reparse tag without opening the file for data and hydrating it ourselves.
fn state(path: &Path) -> Result<(u32, u32)> {
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: the path is nul-terminated and data is a writable output buffer.
    let handle = unsafe { FindFirstFileW(wide(path).as_ptr(), &mut data) };
    if handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: close the valid search handle once. Both inputs come from the same entry.
    unsafe {
        FindClose(handle);
        Ok((data.dwFileAttributes, CfGetPlaceholderStateFromAttributeTag(data.dwFileAttributes, data.dwReserved0)))
    }
}

#[derive(Debug, Copy, Clone)]
enum State {
    Synced,
    OnlineOnly,
    Pinned,
}

async fn wait_for(path: &Path, target: State) -> Result<()> {
    let start = Instant::now();
    loop {
        let (attrs, flags) = state(path)?;
        let offline = attrs & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0;
        if flags != CF_PLACEHOLDER_STATE_INVALID
            && flags & CF_PLACEHOLDER_STATE_PLACEHOLDER != 0
            && flags & CF_PLACEHOLDER_STATE_IN_SYNC != 0
            && match target {
                State::Synced => true,
                State::OnlineOnly => offline,
                State::Pinned => !offline && attrs & FILE_ATTRIBUTE_PINNED != 0,
            }
        {
            return Ok(());
        }
        ensure!(
            start.elapsed() < Duration::from_secs(120),
            "timed out waiting for {target:?} (attributes {attrs:#x}, placeholder flags {flags:#x})"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn exercise(folder: &Path, target: State, live: bool) -> Result<()> {
    let path = folder.join(NAME);
    let (name, args, expected) = match target {
        State::OnlineOnly => (
            "edit_file",
            json!({"path": NAME, "old_text": "Original", "new_text": "Edited"}),
            "Edited line\r\nCafé\r\n",
        ),
        State::Pinned => ("write_file", json!({"path": NAME, "content": "Replacement"}), "Replacement"),
        State::Synced => unreachable!(),
    };
    let home = tempfile::tempdir()?;
    let ws = Workspace::open(&home.path().join("Almanac"))?;
    let grant = check_grant(&ws, folder, true, false)?;
    let access = Access::new(&ws, &[grant], Mode::Ask)?;
    let libs = Libraries::open(&ws, None)?;
    let undo = Undo::new(&ws.state_dir());
    let mut ctx = tools::Ctx {
        ws: &ws,
        access: &access,
        libs: &libs,
        undo: &undo,
        chat_id: "test",
        workdir: folder,
        known: &mut BTreeSet::new(),
        command_timeout: 10,
        cancel: &CancellationToken::new(),
    };
    wait_for(&path, target).await?;
    if matches!(target, State::OnlineOnly) && !live {
        // Losing connectivity during the backup must leave the placeholder untouched.
        let write = json!({"path": NAME, "content": "Must not be saved"});
        provider::OFFLINE.store(true, Ordering::SeqCst);
        let failed = tools::run(&mut ctx, "write_file", &write).await;
        provider::OFFLINE.store(false, Ordering::SeqCst);
        ensure!(!failed.ok && failed.text.contains("for undo"), "expected a failed backup: {}", failed.text);
        ensure!(failed.change.is_none() && undo.all()?.is_empty(), "failed backup recorded a change");
        wait_for(&path, State::OnlineOnly).await?;
        println!("Unavailable download: overwrite refused, placeholder and Undo journal intact");
    }
    match tools::check(&ctx, name, &args, &Allowances::default()) {
        Check::Ask(Action::WriteFile { new_file: false, .. } | Action::EditFile { .. }) => {}
        Check::Refuse(reason) => bail!("{name} refused: {reason}"),
        _ => bail!("expected approval to change an existing file"),
    }
    let out = tools::run(&mut ctx, name, &args).await;
    ensure!(out.ok, "{name}: {}", out.text);
    assert_eq!(fs::read(&path)?, expected.as_bytes());
    if live {
        wait_for(&path, State::Synced).await?;
    }
    let was_pinned = matches!(target, State::Pinned);
    assert_eq!(state(&path)?.0 & FILE_ATTRIBUTE_PINNED != 0, was_pinned, "pin changed on save");
    undo.undo(out.change.context("missing Undo entry")?)?;
    assert_eq!(fs::read(&path)?, ORIGINAL.as_bytes());
    if live {
        wait_for(&path, State::Synced).await?;
    }
    assert_eq!(state(&path)?.0 & FILE_ATTRIBUTE_PINNED != 0, was_pinned, "pin changed on Undo");
    println!("{target:?}: {name} and Undo passed, pin preserved");
    Ok(())
}

fn attrib(path: &Path, flags: [&str; 2]) -> Result<()> {
    ensure!(Command::new("attrib.exe").args(flags).arg(path).status()?.success(), "attrib failed");
    Ok(())
}

#[tokio::test]
#[ignore = "registers a temporary sync root on Windows with the Cloud Files filter"]
async fn local_placeholders() -> Result<()> {
    for target in [State::OnlineOnly, State::Pinned] {
        let temp = tempfile::tempdir()?;
        let folder = dunce::canonicalize(temp.path())?;
        let provider = provider::Root::create(&folder)?;
        if matches!(target, State::Pinned) {
            let path = folder.join(NAME);
            assert_eq!(fs::read(&path)?, ORIGINAL.as_bytes());
            attrib(&path, ["+P", "-U"])?;
        }
        exercise(&folder, target, false).await?;
        drop(provider);
        temp.close()?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a signed-in OneDrive test folder and uploads synthetic files"]
async fn live_onedrive() -> Result<()> {
    let root =
        std::env::var_os("ALMANAC_TEST_ONEDRIVE").context("set ALMANAC_TEST_ONEDRIVE to a OneDrive test folder")?;
    let root = dunce::canonicalize(root)?;
    let mut info = CF_SYNC_ROOT_PROVIDER_INFO::default();
    // SAFETY: the path is nul-terminated and the buffer matches the requested class and size.
    let hr = unsafe {
        CfGetSyncRootInfoByPath(
            wide(&root).as_ptr(),
            CF_SYNC_ROOT_INFO_PROVIDER,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
            std::ptr::null_mut(),
        )
    };
    check_hr(hr, "CfGetSyncRootInfoByPath")?;
    let name = String::from_utf16_lossy(&info.ProviderName);
    ensure!(name.to_lowercase().contains("onedrive"), "expected a OneDrive sync root");
    for (target, flags) in [(State::OnlineOnly, ["-P", "+U"]), (State::Pinned, ["+P", "-U"])] {
        let temp = tempfile::Builder::new().prefix("Almanac test ").tempdir_in(&root)?;
        let path = temp.path().join(NAME);
        fs::write(&path, ORIGINAL)?;
        wait_for(&path, State::Synced).await?;
        attrib(&path, flags)?;
        exercise(temp.path(), target, true).await?;
        temp.close()?;
    }
    Ok(())
}
