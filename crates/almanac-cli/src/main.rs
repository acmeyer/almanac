//! `almanac`: the command-line front end.

mod chat;
mod term;

use std::collections::HashMap;
use std::path::PathBuf;

use almanac_core::chats;
use almanac_core::fsutil::display;
use almanac_core::library::{self, Kind, Libraries, SyncProgress};
use almanac_core::settings::SettingsEditor;
use almanac_core::undo::Undo;
use almanac_core::{Workspace, engine, models, sandbox};
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

use term::{bold, dim, green, red, yellow};

#[derive(Parser)]
#[command(name = "almanac", version, about = "An AI assistant that runs entirely on your computer.")]
struct Cli {
    /// Almanac's folder (default: $ALMANAC_HOME, or ~/Almanac).
    #[arg(long, global = true, value_name = "PATH")]
    home: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    chat: chat::ChatOptions,
}

#[derive(Subcommand)]
enum Command {
    /// Chat with the assistant (the default).
    Chat(chat::ChatOptions),
    /// Ask one question and print the answer.
    Ask {
        question: Vec<String>,
        #[command(flatten)]
        opts: chat::ChatOptions,
    },
    /// Create Almanac's folder, if it doesn't exist yet, and show where it is.
    Init,
    /// List, add and choose models.
    #[command(subcommand)]
    Models(ModelsCmd),
    /// Libraries: collections of documents the assistant can search.
    #[command(subcommand, alias = "lib")]
    Library(LibraryCmd),
    /// Packs: ready-made libraries, and building them from recipes.
    #[command(subcommand)]
    Pack(PackCmd),
    /// Let the assistant use a folder in every chat (read-only unless --write).
    Grant {
        path: PathBuf,
        /// Let it change files there too.
        #[arg(long)]
        write: bool,
        /// Let commands run there use the internet.
        #[arg(long)]
        network: bool,
    },
    /// Stop letting the assistant use a folder.
    Revoke { path: PathBuf },
    /// List the folders the assistant may use.
    Grants,
    /// Undo the assistant's last file change (or the change with this number).
    Undo {
        id: Option<u64>,
        /// List recent changes instead.
        #[arg(long)]
        list: bool,
    },
    /// Show what Almanac remembers about you.
    Memory,
    /// List saved chats.
    Chats,
    /// Print a chat as Markdown, or save it with -o; or save every chat with --all.
    #[command(
        after_help = "Examples:\n  almanac export last > chat.md\n  almanac export ID -o chat.json\n  almanac export --all ~/Documents"
    )]
    Export {
        /// The chat's id (see `almanac chats`), or "last".
        #[arg(required_unless_present = "all")]
        id: Option<String>,
        /// Save it here instead: Markdown, or Almanac's own JSON when the name ends in .json.
        #[arg(long, short, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Save every chat in a new folder, "Almanac chats <date>", in DIR (default: this folder): a
        /// Markdown file for each, and Almanac's own files in json/.
        #[arg(long, value_name = "DIR", num_args = 0..=1, default_missing_value = ".", conflicts_with_all = ["id", "output"])]
        all: Option<PathBuf>,
    },
    /// Check that everything Almanac needs is in place.
    Doctor,
    /// Runs a command inside the Linux sandbox (used internally).
    #[command(name = "__sandbox", hide = true)]
    Sandbox { policy: String, script: String },
}

#[derive(Subcommand)]
enum ModelsCmd {
    /// List models in the models folder.
    List,
    /// Copy a .gguf model into the models folder (or link to it with --link).
    Add {
        path: PathBuf,
        /// Link to the file where it is instead of copying it (for models on an external drive).
        #[arg(long)]
        link: bool,
    },
    /// Make a model the default.
    Use { name: String },
    /// List the recommended models Almanac can download, with the memory each needs.
    Catalog {
        /// The catalog to list (default: the one Almanac was built with).
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    /// Download recommended models by name (see `almanac models catalog`) from Hugging Face,
    /// checking each against its SHA-256. A stopped download picks up where it left off.
    Download {
        #[arg(required = true)]
        models: Vec<String>,
        /// The catalog to download from (default: the one Almanac was built with).
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum LibraryCmd {
    /// List libraries.
    List,
    /// Create a library of your files, following the given folders.
    Create {
        name: String,
        /// Folders to index (repeatable). Files can also be added with `library import`.
        #[arg(long, short)]
        folder: Vec<PathBuf>,
        /// What's in it, shown to the assistant.
        #[arg(long, short, default_value = "")]
        description: String,
    },
    /// Make a library follow another folder.
    AddFolder { library: String, folder: PathBuf },
    /// Copy files into a library.
    Import { library: String, files: Vec<PathBuf> },
    /// Bring a library (or all) up to date with its folders.
    Sync { library: Option<String> },
    /// Search libraries.
    Search {
        query: Vec<String>,
        #[arg(long, short)]
        library: Option<String>,
    },
    /// Delete a library of your files (its folders are untouched), or uninstall a pack.
    Remove { library: String },
}

#[derive(Subcommand)]
enum PackCmd {
    /// List installed packs.
    List,
    /// List the published packs: what's in each, its size, and whether it's installed.
    Catalog,
    /// Download published packs by name (see `almanac pack catalog`) and install them. Each part
    /// is checked against the catalog's SHA-256; an interrupted download picks up where it stopped.
    Download {
        #[arg(required = true)]
        packs: Vec<String>,
        /// The catalog to download from (default: the one Almanac was built with).
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    /// Install a pack file (.almanac), copying it into the packs folder, or using it where it is
    /// with --link (for packs on an external drive). A published pack (.almanac.zst, or its parts
    /// .zst.001, .zst.002 and so on, all in one folder) is checked against the catalog's sizes and
    /// SHA-256 checksums, put back together and unpacked.
    Install {
        file: PathBuf,
        #[arg(long)]
        link: bool,
        /// The catalog to check a published pack against (default: the one Almanac was built with).
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    /// Turn a Kiwix ZIM archive you already have (Wikipedia, say) into a pack, reading it where it is.
    FromZim {
        file: PathBuf,
        /// The pack's name (default: the archive's title).
        #[arg(long)]
        name: Option<String>,
    },
    /// Download a recipe's sources, checking their checksums.
    Fetch {
        recipe: PathBuf,
        /// Where to keep downloads (default: .almanac/pack-sources in Almanac's folder).
        #[arg(long)]
        sources: Option<PathBuf>,
    },
    /// Build a pack from a recipe (packs/recipes/*.toml), downloading its sources first.
    Build {
        recipe: PathBuf,
        #[arg(long)]
        sources: Option<PathBuf>,
        /// Where to write the pack (default: the packs folder, so it's installed).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Take only this many documents from each source: a quick trial.
        #[arg(long)]
        limit: Option<usize>,
        /// Threads reading pages (default: one fewer than the computer's cores).
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Get a pack ready to publish: compress it, cut it into parts under GitHub's 2 GB limit,
    /// and add it to the catalog. Uploading the parts is left to you.
    Release {
        file: PathBuf,
        /// Where to write the parts (default: a release folder next to the pack).
        #[arg(long)]
        out: Option<PathBuf>,
        /// The catalog to add the pack to.
        #[arg(long, default_value = "packs/catalog.json")]
        catalog: PathBuf,
        /// Where the parts will be downloaded from (default: the pack's release on GitHub).
        #[arg(long)]
        base_url: Option<String>,
        /// zstd level, 1 to 22: higher is smaller and slower.
        #[arg(long, default_value_t = 19)]
        level: i32,
    },
    /// Show what's in a Kiwix ZIM archive, or one page of it as a pack would have it.
    Inspect {
        file: PathBuf,
        /// A page's path in the archive: print its text.
        #[arg(long)]
        page: Option<String>,
        /// Leave out elements matching this CSS selector too (repeatable), as a recipe's `drop` does.
        #[arg(long)]
        drop: Vec<String>,
        /// How many article paths to list.
        #[arg(long, default_value_t = 20)]
        sample: usize,
        /// Print the page's HTML instead of its text.
        #[arg(long)]
        raw: bool,
    },
}

fn main() -> Result<()> {
    // The Linux sandbox helper must restrict itself before any threads exist.
    almanac_core::run_helper_if_asked();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    match rt.block_on(run()) {
        Ok(()) => Ok(()),
        Err(e) => {
            eprintln!("{} {e:#}", red("Error:"));
            std::process::exit(1);
        }
    }
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let root = cli.home.clone().unwrap_or_else(Workspace::default_root);
    let ws = Workspace::open(&root)?;
    match cli.command {
        None => chat::interactive(ws, cli.chat).await,
        Some(Command::Chat(opts)) => chat::interactive(ws, opts).await,
        Some(Command::Ask { question, opts }) => {
            let q = question.join(" ");
            if q.trim().is_empty() {
                bail!("ask what? e.g. almanac ask \"how do I purify water?\"");
            }
            chat::ask(ws, opts, q).await
        }
        Some(Command::Init) => {
            println!("Almanac's folder is {}", bold(&display(&ws.root)));
            println!(
                "{}",
                dim(
                    "Download a model with `almanac models download NAME` (see `almanac models catalog`), or add any .gguf file with `almanac models add PATH`."
                )
            );
            Ok(())
        }
        Some(Command::Models(cmd)) => models_cmd(ws, cmd).await,
        Some(Command::Library(cmd)) => library_cmd(ws, cmd).await,
        Some(Command::Pack(cmd)) => pack_cmd(ws, cmd).await,
        Some(Command::Grant { path, write, network }) => {
            let grant = almanac_core::access::check_grant(&ws, &path, write, network)?;
            let real = PathBuf::from(&grant.path);
            let mut ed = SettingsEditor::open(&ws.settings_path())?;
            ed.upsert_grant(&grant);
            ed.save()?;
            let how = if write { "read and change" } else { "read" };
            let net = if network { ", and commands there can use the internet" } else { "" };
            println!("The assistant can now {how} {}{net}.", bold(&display(&real)));
            Ok(())
        }
        Some(Command::Revoke { path }) => {
            let p = dunce::canonicalize(&path).unwrap_or(path.clone()).to_string_lossy().to_string();
            let mut ed = SettingsEditor::open(&ws.settings_path())?;
            if ed.remove_grant(&p) || ed.remove_grant(&path.to_string_lossy()) {
                ed.save()?;
                println!("Removed access to {p}.");
            } else {
                println!("{p} wasn't granted.");
            }
            Ok(())
        }
        Some(Command::Grants) => {
            println!("{}  {}", bold(&display(&ws.root)), dim("(Almanac's folder: writes in notes/ and artifacts/)"));
            for g in &ws.settings.grants {
                let how = if g.write { "read and write" } else { "read-only" };
                let net = if g.network { ", internet for commands" } else { "" };
                println!("{}  {}", bold(&g.path), dim(&format!("({how}{net})")));
            }
            Ok(())
        }
        Some(Command::Undo { id, list }) => {
            let undo = Undo::new(&ws.state_dir());
            if list {
                for c in undo.all()?.iter().rev().take(20) {
                    let state = if c.undone { " (undone)" } else { "" };
                    println!("{:>4}  {}  {}{}", c.id, dim(&c.time), display(&c.path), dim(state));
                }
                return Ok(());
            }
            let id = match id {
                Some(id) => id,
                None => undo.last(None)?.context("no changes to undo")?.id,
            };
            let c = undo.undo(id)?;
            println!("{}", green(&format!("Undid change {} to {}", c.id, display(&c.path))));
            Ok(())
        }
        Some(Command::Memory) => {
            let notes = almanac_core::memory::notes(&ws.memory_path());
            if notes.is_empty() {
                println!("{}", dim("Nothing remembered yet."));
            }
            for n in notes {
                println!("- {n}");
            }
            println!("{}", dim(&format!("Edit {} to change these.", display(&ws.memory_path()))));
            Ok(())
        }
        Some(Command::Chats) => {
            for c in chats::list(&ws).iter().take(30) {
                println!("{}  {}  {}", dim(&c.created), c.title, dim(&c.id));
            }
            println!("{}", dim("Continue one with: almanac chat --resume ID (or --resume last)"));
            Ok(())
        }
        Some(Command::Export { id, output, all }) => export(&ws, id, output, all),
        Some(Command::Doctor) => doctor(&ws),
        Some(Command::Sandbox { .. }) => unreachable!(),
    }
}

/// `almanac export`: a chat to the screen or a file, or every chat to a new folder.
fn export(ws: &Workspace, id: Option<String>, output: Option<PathBuf>, all: Option<PathBuf>) -> Result<()> {
    let now = chrono::Local::now().naive_local();
    if let Some(dir) = all {
        let folder = chats::export_all(ws, &dir, &HashMap::new(), now)?;
        println!("{}", green(&format!("Saved your chats in {}", display(&folder))));
        return Ok(());
    }
    let id = match id.as_deref() {
        Some("last") => chats::list(ws).into_iter().next().context("no saved chats yet")?.id,
        Some(id) => id.to_owned(),
        None => bail!("give a chat's id, or last"),
    };
    match output {
        Some(path) => {
            chats::export(ws, &id, None, &path, now)?;
            eprintln!("{}", green(&format!("Saved {}", display(&path))));
        }
        None => print!("{}", chats::Chat::load(ws, &id)?.to_markdown(&now.format("%Y-%m-%d %H:%M").to_string())),
    }
    Ok(())
}

async fn models_cmd(ws: Workspace, cmd: ModelsCmd) -> Result<()> {
    match cmd {
        ModelsCmd::List => {
            let list = models::list(&ws);
            if list.is_empty() {
                println!("No models in {}. Add one with `almanac models add PATH`.", display(&ws.models_dir()));
            }
            let default = models::resolve(&ws, "").ok().map(|m| m.path);
            for m in list {
                let mark = if Some(&m.path) == default.as_ref() { green("● ") } else { "  ".into() };
                let vision = if m.mmproj.is_some() { dim(" (can see images)") } else { String::new() };
                println!("{mark}{}  {}{vision}", m.name, dim(&term::size(m.bytes)));
            }
            Ok(())
        }
        ModelsCmd::Add { path, link } => {
            if !link && let Ok(meta) = std::fs::metadata(&path) {
                println!("{}", dim(&format!("Copying {}…", term::size(meta.len()))));
            }
            let m = models::add(&ws, &path, link)?;
            let vision = if m.mmproj.is_some() { dim(" (can see images)") } else { String::new() };
            println!("{} {}{vision}", if link { "Linked" } else { "Added" }, bold(&m.name));
            Ok(())
        }
        ModelsCmd::Use { name } => {
            let m = models::resolve(&ws, &name)?;
            let mut ed = SettingsEditor::open(&ws.settings_path())?;
            ed.set_str(None, "model", &m.name);
            ed.save()?;
            println!("Using {} from now on.", bold(&m.name));
            Ok(())
        }
        ModelsCmd::Catalog { catalog } => {
            let catalog = model_catalog(catalog)?;
            let memory = models::catalog::total_memory();
            let suggested = catalog.recommended(memory).map(|m| m.id.clone());
            for m in &catalog.models {
                let status = if m.installed(&ws).is_some() {
                    green(" (installed)")
                } else if Some(&m.id) == suggested.as_ref() {
                    green(" (suggested for this computer)")
                } else if !m.fits(memory) {
                    yellow(" (needs more memory than this computer has)")
                } else {
                    String::new()
                };
                println!(
                    "{}{status}  {}",
                    bold(&m.id),
                    dim(&format!(
                        "{} by {}, {} to download, needs {} GB of memory, {}",
                        m.name,
                        m.maker,
                        term::size(m.size()),
                        m.memory,
                        m.license
                    ))
                );
                println!("    {}", m.description);
                println!("    {}", dim(&m.evals));
            }
            if let Some(bytes) = memory {
                // Memory is sold in GiB and called GB.
                println!(
                    "{}",
                    dim(&format!("This computer has {} GB of memory.", (bytes as f64 / (1u64 << 30) as f64).round()))
                );
            }
            println!(
                "{}",
                dim("Download with almanac models download NAME, or add any .gguf file with almanac models add.")
            );
            Ok(())
        }
        ModelsCmd::Download { models: names, catalog } => {
            let catalog = model_catalog(catalog)?;
            let memory = models::catalog::total_memory();
            for name in &names {
                let Some(m) = catalog.find(name) else {
                    let ids: Vec<_> = catalog.models.iter().map(|m| m.id.as_str()).collect();
                    bail!("There's no model called {name} in the catalog. The models: {}.", ids.join(", "));
                };
                // A copy that can't see photos yet gets just the part that lets it.
                let only_vision = m.vision_missing(&ws);
                if let Some(have) = m.installed(&ws)
                    && !only_vision
                {
                    println!("{} is already in the models folder ({}).", bold(&m.name), display(&have.path));
                    continue;
                }
                if !m.fits(memory) {
                    println!(
                        "{}",
                        yellow(&format!(
                            "{} needs {} GB of memory; it may not run well on this computer.",
                            m.name, m.memory
                        ))
                    );
                }
                let had_one = models::resolve(&ws, "").is_ok();
                let had = m.downloaded(&ws);
                let size = if only_vision { m.vision.as_ref().map_or(0, |v| v.size) } else { m.size() };
                println!(
                    "Downloading {}{} ({}{})…",
                    if only_vision { "the part that lets it see photos, for " } else { "" },
                    bold(&m.name),
                    term::size(size),
                    if had > 0 { format!(", {} of it from before", term::size(had)) } else { String::new() }
                );
                let mut last = std::time::Instant::now();
                let mut show = |done: u64, total: u64| {
                    if term::is_interactive() && last.elapsed().as_millis() >= 300 {
                        last = std::time::Instant::now();
                        term::clear_line();
                        let note = if done >= total {
                            "  Checking…".to_string()
                        } else {
                            format!("  {} of {}", term::size(done), term::size(total))
                        };
                        print!("{}", dim(&note));
                        term::flush();
                    }
                };
                let got = m.download(&ws, &mut show).await?;
                term::clear_line();
                // With no model Almanac could use before, this one becomes the default.
                if only_vision {
                    println!("{} can see photos now.", bold(&m.name));
                } else if !had_one {
                    let mut ed = SettingsEditor::open(&ws.settings_path())?;
                    ed.set_str(None, "model", &got.name);
                    ed.save()?;
                    println!("Downloaded {}, and it's the model Almanac uses.", bold(&m.name));
                } else {
                    println!("Downloaded {}. Use it with almanac models use {}.", bold(&m.name), got.name);
                }
            }
            Ok(())
        }
    }
}

fn model_catalog(path: Option<PathBuf>) -> Result<models::catalog::Catalog> {
    match path {
        Some(p) if !p.is_file() => bail!("{} doesn't exist", display(&p)),
        Some(p) => models::catalog::Catalog::load(&p),
        None => Ok(models::catalog::Catalog::built_in()),
    }
}

fn print_report(name: &str, r: &library::SyncReport) {
    let mut parts = Vec::new();
    if r.added > 0 {
        parts.push(format!("{} added", r.added));
    }
    if r.updated > 0 {
        parts.push(format!("{} updated", r.updated));
    }
    if r.removed > 0 {
        parts.push(format!("{} removed", r.removed));
    }
    if parts.is_empty() {
        parts.push("up to date".into());
    }
    if r.unchanged > 0 {
        parts.push(format!("{} unchanged", r.unchanged));
    }
    if !r.failed.is_empty() {
        parts.push(yellow(&format!("{} couldn't be read", r.failed.len())));
    }
    println!("{}: {}", bold(name), parts.join(", "));
}

fn sync_one(lib: &library::LibraryInfo) -> Result<()> {
    let report = library::sync(lib, |p| match p {
        SyncProgress::Reading(path) => {
            if !term::is_interactive() {
                return;
            }
            term::clear_line();
            print!("{}", dim(&format!("Reading {}", path.file_name().unwrap_or_default().to_string_lossy())));
            term::flush();
        }
        SyncProgress::Failed(path, why) => {
            term::clear_line();
            println!("{}", yellow(&format!("Skipped {}: {why}", display(&path))));
        }
    })?;
    term::clear_line();
    print_report(&lib.name, &report);
    Ok(())
}

async fn library_cmd(ws: Workspace, cmd: LibraryCmd) -> Result<()> {
    match cmd {
        LibraryCmd::List => {
            let libs = Libraries::open(&ws, None)?;
            let all = library::list(&ws)?;
            for s in libs.summaries() {
                let kind = match s.kind {
                    Kind::Pack => "pack",
                    Kind::Files => "your files",
                    Kind::Workspace => "Almanac's notes",
                };
                println!(
                    "{}  {}  {}",
                    bold(&s.name),
                    dim(&format!("[{}] {kind}, {} documents", s.slug, s.docs)),
                    s.description
                );
                if let Some(info) = all.iter().find(|l| l.slug == s.slug && l.kind == Kind::Files) {
                    for f in &info.folders {
                        println!("    {}", dim(&format!("follows {}", display(f))));
                    }
                }
            }
            Ok(())
        }
        LibraryCmd::Create { name, folder, description } => {
            let lib = library::create(&ws, &name, &description, &folder)?;
            println!("Created {} [{}]", bold(&lib.name), lib.slug);
            tokio::task::spawn_blocking(move || sync_one(&lib)).await??;
            Ok(())
        }
        LibraryCmd::AddFolder { library: name, folder } => {
            let lib = library::find(&ws, &name)?;
            let lib = library::add_folder(&ws, &lib, &folder)?;
            tokio::task::spawn_blocking(move || sync_one(&lib)).await??;
            Ok(())
        }
        LibraryCmd::Import { library: name, files } => {
            let lib = library::find(&ws, &name)?;
            let copied = library::import_files(&lib, &files)?;
            println!("Copied {} files into {}", copied.len(), bold(&lib.name));
            tokio::task::spawn_blocking(move || sync_one(&lib)).await??;
            Ok(())
        }
        LibraryCmd::Sync { library: name } => {
            let libs: Vec<_> = match name {
                Some(n) => vec![library::find(&ws, &n)?],
                None => library::list(&ws)?.into_iter().filter(|l| l.kind != Kind::Pack).collect(),
            };
            tokio::task::spawn_blocking(move || -> Result<()> {
                for lib in libs {
                    sync_one(&lib)?;
                }
                Ok(())
            })
            .await??;
            Ok(())
        }
        LibraryCmd::Search { query, library: lib } => {
            let libs = Libraries::open(&ws, None)?;
            let hits = libs.search(&query.join(" "), lib.as_deref(), 10)?;
            if hits.is_empty() {
                println!("No results.");
            }
            for h in hits {
                println!("{}  {}", bold(&h.title), dim(&format!("{} · {}", h.library, h.id)));
                println!("  {}", h.snippet);
                println!("  {}", dim(&display(std::path::Path::new(&h.location))));
            }
            Ok(())
        }
        LibraryCmd::Remove { library: name } => {
            let lib = library::find(&ws, &name)?;
            library::remove(&lib)?;
            match lib.kind {
                library::Kind::Files => println!("Removed {}. Its folders weren't touched.", bold(&lib.name)),
                _ => println!("Removed {}.", bold(&lib.name)),
            }
            Ok(())
        }
    }
}

async fn pack_cmd(ws: Workspace, cmd: PackCmd) -> Result<()> {
    use almanac_core::pack::{self, build, recipe::Recipe, release};
    let sources_dir = |s: Option<PathBuf>| s.unwrap_or_else(|| ws.state_dir().join("pack-sources"));
    match cmd {
        PackCmd::List => {
            let files = pack::files_in(&ws.packs_dir());
            if files.is_empty() {
                println!("No packs installed in {}.", display(&ws.packs_dir()));
            }
            for f in files {
                match pack::read_manifest(&f) {
                    Ok(m) => {
                        let nc = if m.noncommercial { yellow(" (parts non-commercial)") } else { String::new() };
                        let size = std::fs::metadata(&f).map(|m| term::size(m.len())).unwrap_or_default();
                        println!(
                            "{}  {}{nc}",
                            bold(&m.name),
                            dim(&format!("[{}] {}, {} documents, {size}", m.slug, m.version, m.docs))
                        );
                        println!("    {}", m.description);
                        for s in &m.sources {
                            println!(
                                "    {} {}",
                                dim("·"),
                                dim(&format!("{}: {} ({} documents)", s.name, s.license, s.docs))
                            );
                        }
                    }
                    Err(e) => println!("{} {}", yellow(&display(&f)), dim(&format!("{e:#}"))),
                }
            }
            Ok(())
        }
        PackCmd::Catalog => {
            let have: std::collections::HashMap<String, String> = pack::files_in(&ws.packs_dir())
                .iter()
                .filter_map(|f| pack::read_manifest(f).ok())
                .map(|m| (m.slug, m.version))
                .collect();
            for p in release::Catalog::built_in().packs {
                let m = &p.manifest;
                let status = match have.get(&m.slug) {
                    Some(v) if *v == m.version => green(" (installed)"),
                    Some(v) => yellow(&format!(" ({v} installed; {} is newer)", m.version)),
                    None => String::new(),
                };
                let nc = if m.noncommercial { yellow(" (parts non-commercial)") } else { String::new() };
                println!(
                    "{}{status}  {}{nc}",
                    bold(&m.slug),
                    dim(&format!(
                        "{}, {} documents, {} to download, {} on disk",
                        m.name,
                        m.docs,
                        term::size(p.download_size()),
                        term::size(p.size)
                    ))
                );
                println!("    {}", m.description);
            }
            println!("{}", dim("Install with almanac pack download NAME."));
            Ok(())
        }
        PackCmd::Download { packs, catalog } => {
            let catalog = match &catalog {
                Some(p) if !p.is_file() => bail!("{} doesn't exist", display(p)),
                Some(p) => release::Catalog::load(p)?,
                None => release::Catalog::built_in(),
            };
            for name in &packs {
                let Some(p) = catalog
                    .packs
                    .iter()
                    .find(|p| p.manifest.slug == *name || p.manifest.name.eq_ignore_ascii_case(name))
                else {
                    let names: Vec<_> = catalog.packs.iter().map(|p| p.manifest.slug.as_str()).collect();
                    bail!("There's no pack called {name}. The packs: {}.", names.join(", "));
                };
                release::check_space(&ws.root, p)?;
                let had = release::downloaded(&ws.root, p);
                println!(
                    "Downloading {} ({}{})…",
                    bold(&p.manifest.name),
                    term::size(p.download_size()),
                    if had > 0 { format!(", {} of it from before", term::size(had)) } else { String::new() }
                );
                let mut last = std::time::Instant::now();
                let mut show = |done: u64, total: u64| {
                    if term::is_interactive() && last.elapsed().as_millis() >= 300 {
                        last = std::time::Instant::now();
                        term::clear_line();
                        print!("{}", dim(&format!("  {} of {}", term::size(done), term::size(total))));
                        term::flush();
                    }
                };
                let parts = release::download_parts(&ws.root, p, &mut show).await?;
                term::clear_line();
                let (root, packs_dir, entry) = (ws.root.clone(), ws.packs_dir(), p.clone());
                let m = tokio::task::spawn_blocking(move || {
                    release::install_downloaded(&root, &packs_dir, &entry, &parts, &mut |done, total| {
                        if term::is_interactive() && total > 0 {
                            term::clear_line();
                            print!("{}", dim(&format!("  Unpacking… {}%", done * 100 / total)));
                            term::flush();
                        }
                    })
                })
                .await??;
                term::clear_line();
                println!("Installed {}", bold(&m.name));
            }
            Ok(())
        }
        PackCmd::Install { file, link, catalog } if release::is_compressed(&file) => {
            if link {
                bail!("A compressed pack is unpacked into the packs folder: install it without --link.");
            }
            let parts = release::parts_of(&file);
            if parts.is_empty() {
                bail!("{} doesn't exist", display(&file));
            }
            let catalog = match &catalog {
                Some(p) if !p.is_file() => bail!("{} doesn't exist", display(p)),
                Some(p) => release::Catalog::load(p)?,
                None => release::Catalog::built_in(),
            };
            let sha256 = match catalog.entry_for(&parts) {
                Some(entry) => {
                    release::check_parts(&parts, entry, &mut |done, total| {
                        if term::is_interactive() && total > 0 {
                            term::clear_line();
                            print!("{}", dim(&format!("Checking against the catalog… {}%", done * 100 / total)));
                            term::flush();
                        }
                    })?;
                    term::clear_line();
                    let n = entry.parts.len();
                    println!(
                        "{}",
                        dim(&if n == 1 {
                            "It matches the catalog's size and SHA-256 checksum.".to_owned()
                        } else {
                            format!("All {n} parts match the catalog's sizes and SHA-256 checksums.")
                        })
                    );
                    Some(entry.sha256.clone())
                }
                None => {
                    println!(
                        "{}",
                        dim("It isn't in the catalog, so only the checksum inside the compressed file is checked.")
                    );
                    None
                }
            };
            if parts.len() > 1 {
                println!("{}", dim(&format!("Putting {} parts together…", parts.len())));
            }
            let (_, m) = release::assemble(&parts, &ws.packs_dir(), sha256.as_deref(), &mut |done, total| {
                if term::is_interactive() && total > 0 {
                    term::clear_line();
                    print!("{}", dim(&format!("Unpacking… {}%", done * 100 / total)));
                    term::flush();
                }
            })?;
            term::clear_line();
            println!("Installed {}", bold(&m.name));
            Ok(())
        }
        PackCmd::Install { file, link, .. } => {
            let m = pack::read_manifest(&file)?;
            let dest = ws.packs_dir().join(format!("{}.{}", m.slug, pack::EXTENSION));
            std::fs::create_dir_all(ws.packs_dir())?;
            if dest.exists() || dest.is_symlink() {
                std::fs::remove_file(&dest)?;
            }
            if link {
                let real = dunce::canonicalize(&file)?;
                #[cfg(unix)]
                std::os::unix::fs::symlink(&real, &dest)?;
                #[cfg(windows)]
                std::os::windows::fs::symlink_file(&real, &dest)?;
                println!("Using {} where it is: {}", bold(&m.name), display(&real));
            } else {
                println!("{}", dim(&format!("Copying {}…", term::size(std::fs::metadata(&file)?.len()))));
                std::fs::copy(&file, &dest)?;
                println!("Installed {}", bold(&m.name));
            }
            Ok(())
        }
        PackCmd::Release { file, out, catalog, base_url, level } => {
            let m = pack::read_manifest(&file)?;
            let out = out.unwrap_or_else(|| file.parent().unwrap_or(std::path::Path::new(".")).join("release"));
            let tag = release::release_tag(&m);
            let own_host = base_url.is_some();
            let opts = release::ReleaseOptions {
                base_url: base_url.unwrap_or_else(|| format!("{}/{tag}", release::RELEASES)),
                level: level.clamp(1, 22),
                threads: std::thread::available_parallelism().map_or(4, |n| n.get() as u32),
                part_size: release::PART_SIZE,
            };
            println!("Compressing {} ({})…", bold(&m.name), term::size(std::fs::metadata(&file)?.len()));
            let entry = release::release(&file, &out, &opts, &mut |done, total| {
                if term::is_interactive() && total > 0 {
                    term::clear_line();
                    print!("{}", dim(&format!("  {}%", done * 100 / total)));
                    term::flush();
                }
            })?;
            term::clear_line();
            for p in &entry.parts {
                println!("  {}  {}", p.url.rsplit('/').next().unwrap_or_default(), dim(&term::size(p.size)));
            }
            let mut cat = release::Catalog::load(&catalog)?;
            cat.put(entry.clone());
            cat.save(&catalog)?;
            println!(
                "{} in {} part(s), {} to download. Added to {}.",
                bold(&m.name),
                entry.parts.len(),
                term::size(entry.download_size()),
                display(&catalog)
            );
            let place = if own_host { opts.base_url.clone() } else { format!("the release {tag}") };
            println!("{}", dim(&format!("To publish, upload the parts in {} to {place}.", display(&out))));
            Ok(())
        }
        PackCmd::FromZim { file, name } => {
            let file = dunce::canonicalize(&file).with_context(|| format!("{} doesn't exist", file.display()))?;
            let recipe = pack::recipe_for_zim(&file, name.as_deref())?;
            println!("Reading {} into a pack. The archive stays where it is.", bold(&recipe.name));
            let opts = build::Options::new(sources_dir(None), ws.packs_dir());
            run_build(recipe, opts).await
        }
        PackCmd::Fetch { recipe, sources } => {
            let recipe = Recipe::load(&recipe)?;
            fetch_sources(&recipe, &sources_dir(sources)).await
        }
        PackCmd::Build { recipe, sources, out, limit, threads } => {
            let recipe = Recipe::load(&recipe)?;
            let dir = sources_dir(sources);
            fetch_sources(&recipe, &dir).await?;
            let mut opts = build::Options::new(dir, out.unwrap_or_else(|| ws.packs_dir()));
            opts.limit = limit;
            if let Some(t) = threads {
                opts.threads = t.max(1);
            }
            run_build(recipe, opts).await
        }
        PackCmd::Inspect { file, page: Some(page), drop, raw, .. } => {
            let (title, text) = almanac_core::pack::zim_page(&file, &page, &drop, raw)?;
            println!("{}\n", bold(&title));
            println!("{text}");
            println!("\n{}", dim(&format!("{} words", almanac_core::pack::html::words(&text))));
            Ok(())
        }
        PackCmd::Inspect { file, page: None, sample, .. } => {
            let s = tokio::task::spawn_blocking(move || almanac_core::pack::inspect_zim(&file, sample)).await??;
            for (k, v) in &s.metadata {
                println!("{}  {v}", bold(k));
            }
            println!();
            let articles = s.articles.map(|n| format!(", {n} marked as articles")).unwrap_or_default();
            println!("{} entries, {} redirects{articles}", s.entries, s.redirects);
            for (t, n) in s.types.iter().take(12) {
                println!("  {n:>9}  {t}");
            }
            println!();
            for (path, title) in &s.sample {
                println!("{}  {}", path, dim(title));
            }
            Ok(())
        }
    }
}

async fn fetch_sources(recipe: &almanac_core::pack::recipe::Recipe, dir: &std::path::Path) -> Result<()> {
    use almanac_core::pack::{fetch, recipe::Recipe};
    for src in &recipe.sources {
        for f in src.downloads() {
            let dest = Recipe::download_path(dir, &f);
            if dest.exists() && term::is_interactive() {
                print!("{}", dim(&format!("Checking {}…", display(&dest))));
                term::flush();
            }
            let name = dest.file_name().unwrap_or_default().to_string_lossy().to_string();
            let mut last = std::time::Instant::now();
            let mut show = |done: u64, total: Option<u64>| {
                if last.elapsed().as_millis() < 300 {
                    return;
                }
                last = std::time::Instant::now();
                term::clear_line();
                let of = total.map(|t| format!(" of {}", term::size(t))).unwrap_or_default();
                print!("{}", dim(&format!("Downloading {name}: {}{of}", term::size(done))));
                term::flush();
            };
            fetch::fetch(&f.url, &dest, &f.sha256, &mut show).await?;
            term::clear_line();
            println!("{} {name}", green("✓"));
        }
    }
    Ok(())
}

async fn run_build(recipe: almanac_core::pack::recipe::Recipe, opts: almanac_core::pack::build::Options) -> Result<()> {
    use almanac_core::pack::build::{self, Progress};
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    let started = std::time::Instant::now();
    let built = tokio::task::spawn_blocking(move || {
        let (mut items, mut name) = (0usize, String::new());
        build::build(&recipe, &opts, &cancel, |p| match p {
            Progress::Source { name: n, items: i } => {
                term::clear_line();
                println!("{} {}", bold(&n), dim(&format!("({i} to read)")));
                (name, items) = (n, i);
            }
            Progress::Read { done, kept } => {
                if !term::is_interactive() {
                    return;
                }
                term::clear_line();
                print!("{}", dim(&format!("  {name}: {done} of {items} read, {kept} kept")));
                term::flush();
            }
            Progress::Finishing => {
                term::clear_line();
                println!("{}", dim("Merging the index and writing the pack…"));
                let _ = items;
            }
        })
    })
    .await??;
    term::clear_line();
    let m = &built.manifest;
    let size = std::fs::metadata(&built.path).map(|x| term::size(x.len())).unwrap_or_default();
    println!(
        "{} {} {}",
        green("Built"),
        bold(&m.name),
        dim(&format!(
            "{} documents, {} passages, {size}, in {:.0} s",
            m.docs,
            m.passages,
            started.elapsed().as_secs_f64()
        ))
    );
    for s in &m.sources {
        println!("  {}: {} documents", s.name, s.docs);
    }
    println!("{}", display(&built.path));
    if !built.failed.is_empty() {
        println!("{}", yellow(&format!("{} pages couldn't be read, such as:", built.failed.len())));
        for f in built.failed.iter().take(5) {
            println!("  {}", dim(f));
        }
    }
    Ok(())
}

fn doctor(ws: &Workspace) -> Result<()> {
    let ok = |t: &str| println!("{} {t}", green("✓"));
    let bad = |t: &str| println!("{} {t}", red("✗"));
    ok(&format!("Almanac's folder: {}", display(&ws.root)));
    let engine = engine::find_binary().and_then(|p| {
        let output = std::process::Command::new(&p)
            .arg("--version")
            .output()
            .with_context(|| format!("Couldn't run the engine at {}", display(&p)))?;
        if !output.status.success() {
            bail!("Engine {} failed its version check ({})", display(&p), output.status);
        }
        let text = String::from_utf8_lossy(&output.stderr).to_string() + &String::from_utf8_lossy(&output.stdout);
        let version = text.lines().find(|l| l.starts_with("version")).unwrap_or_default();
        ok(&format!("Engine: {} {}", display(&p), dim(version)));
        Ok(())
    });
    if let Err(e) = &engine {
        bad(&format!("{e:#}"));
    }
    if library::pdf::available() {
        ok("PDF reading (PDFium)")
    } else {
        bad("PDF reading: PDFium isn't installed next to Almanac")
    }
    match sandbox::kind() {
        sandbox::Kind::Seatbelt => ok("Sandbox: macOS Seatbelt"),
        sandbox::Kind::Landlock => ok("Sandbox: Linux Landlock"),
        sandbox::Kind::None => {
            println!("{} No sandbox. Read-only chats block commands. Each other command asks first.", yellow("!"))
        }
    }
    let list = models::list(ws);
    if list.is_empty() {
        bad(&format!("No models in {}", display(&ws.models_dir())));
    } else {
        ok(&format!(
            "{} model{}; default: {}",
            list.len(),
            if list.len() == 1 { "" } else { "s" },
            models::resolve(ws, "").map(|m| m.name).unwrap_or_default()
        ));
    }
    let libs = library::list(ws)?;
    ok(&format!("{} {}", libs.len(), if libs.len() == 1 { "library" } else { "libraries" }));
    // Finish the other diagnostics before returning a failure to scripts.
    anyhow::ensure!(engine.is_ok(), "engine check failed");
    Ok(())
}
