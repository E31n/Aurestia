//! Folders that bring songs. A plugin is a script in a sandbox, or a program of its own.
//!
//! Both have a `plugin.json`. A script says which hosts it talks to:
//!
//! ```json
//! { "id": "example-radio", "name": "Example Radio", "main": "main.js", "hosts": ["api.example.com"] }
//! ```
//!
//! A program can do whatever the user can, and speaks HTTP on this computer only:
//!
//! ```json
//! { "id": "example-radio", "name": "Example Radio", "version": "1.0.0", "author": "Somebody",
//!   "description": "Songs of a radio station", "icon": "music-note", "run": ["uv", "run", "main.py"],
//!   "page": "/setup", "settings": [{ "key": "quality", "label": "Quality", "kind": "choice", "options": ["low", "high"] }] }
//! ```

#[cfg(not(target_os = "android"))]
mod process;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use au_contracts::engine::PluginOptionKind;
use serde::{Deserialize, Serialize};

#[cfg(not(target_os = "android"))]
pub use self::process::{Launch, Process, last_words, listens};

/// Prefer the previous address so stored sources keep working after a restart.
pub fn free_port(wanted: Option<u16>) -> std::io::Result<u16> {
    Ok(reserve_port(wanted)?.local_addr()?.port())
}

/// Keep the socket bound from address selection until the script starts serving.
pub fn reserve_port(wanted: Option<u16>) -> std::io::Result<std::net::TcpListener> {
    use std::net::{Ipv4Addr, TcpListener};

    if let Some(port) = wanted.filter(|port| *port >= 1024)
        && let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
    {
        return Ok(listener);
    }
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
}

const FILE: &str = "plugin.json";
/// Longer than any honest description of a plugin.
const FILE_LIMIT: u64 = 64 * 1024;
const TEXT_LIMIT: usize = 300;

/// What a plugin says about itself.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub icon: String,
    /// The script. Either this or `run`.
    #[serde(default)]
    pub main: Option<String>,
    /// Where the script may go: `api.example.com`, or `*.example.com` for everything below it. Always with HTTPS.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// The program and its arguments. A program of the plugin itself begins with `./`.
    #[serde(default)]
    pub run: Vec<String>,
    /// A page for the browser, below the address of the plugin.
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub settings: Vec<Setting>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub help: String,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub default: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    Text,
    Secret,
    Switch,
    Choice,
}

impl Setting {
    pub fn option_kind(&self) -> PluginOptionKind {
        match self.kind {
            Kind::Text => PluginOptionKind::Text,
            Kind::Secret => PluginOptionKind::Secret,
            Kind::Switch => PluginOptionKind::Switch,
            Kind::Choice => PluginOptionKind::Choice {
                options: self.options.clone(),
            },
        }
    }

    /// Whether this value can be kept.
    pub fn takes(&self, value: &str) -> bool {
        match self.kind {
            Kind::Switch => matches!(value, "true" | "false"),
            Kind::Choice => self.options.iter().any(|option| option == value),
            Kind::Text | Kind::Secret => value.len() <= 4096,
        }
    }
}

/// A folder in the plugin folder. One whose file is wrong is shown as well, else nobody would know why it is missing.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub folder: PathBuf,
    pub manifest: Result<Manifest, String>,
}

impl Found {
    /// Its own id, or the name of its folder when it cannot be read.
    pub fn id(&self) -> String {
        match &self.manifest {
            Ok(manifest) => manifest.id.clone(),
            Err(_) => self
                .folder
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }
}

/// All plugins of the folder by name. Folders without a `plugin.json` are none.
pub fn scan(folder: &Path) -> Vec<Found> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<Found> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.join(FILE).is_file())
        .map(|folder| Found {
            manifest: read(&folder),
            folder,
        })
        .collect();
    found.sort_by(|a, b| a.folder.cmp(&b.folder));
    let mut seen = Vec::new();
    for plugin in &mut found {
        let id = plugin.id();
        if seen.contains(&id) {
            plugin.manifest = Err(format!("another plugin is called {id:?} already"));
        }
        seen.push(id);
    }
    found
}

fn read(folder: &Path) -> Result<Manifest, String> {
    let mut text = String::new();
    fs::File::open(folder.join(FILE))
        .and_then(|file| file.take(FILE_LIMIT + 1).read_to_string(&mut text))
        .map_err(|error| format!("{FILE}: {error}"))?;
    let manifest = parse_manifest(&text)?;
    if manifest.main.as_ref().is_some_and(|main| !folder.join(main).is_file()) {
        return Err(format!("{FILE}: \"main\" must name a file beside it"));
    }
    Ok(manifest)
}

/// The folder picker validates the same document as the scanner before it copies any files.
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    if text.len() as u64 > FILE_LIMIT {
        return Err(format!("{FILE}: file too large"));
    }
    let mut manifest: Manifest = serde_json::from_str(text).map_err(|error| format!("{FILE}: {error}"))?;
    let simple = |text: &str| {
        (1..=64).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !simple(&manifest.id) || manifest.id.starts_with('.') {
        return Err(format!("{FILE}: the id may only have letters, digits, dots and dashes"));
    }
    match &manifest.main {
        Some(_) if !manifest.run.is_empty() => {
            return Err(format!("{FILE}: it is either \"main\" or \"run\""));
        }
        Some(main) if !simple(main) || main.starts_with('.') || main == FILE => {
            return Err(format!("{FILE}: \"main\" must name a file beside it"));
        }
        None if cfg!(target_os = "android") => return Err(format!("{FILE}: Android supports scripts only")),
        None if manifest.run.first().is_none_or(String::is_empty) => {
            return Err(format!("{FILE}: neither \"main\" nor \"run\" says what to start"));
        }
        _ => {}
    }
    if let Some(host) = manifest.hosts.iter().find(|host| !is_host(host)) {
        return Err(format!("{FILE}: {host:?} is no name of a host"));
    }
    if manifest
        .page
        .as_deref()
        .is_some_and(|page| !page.starts_with('/') || page.contains([' ', '\\']))
    {
        return Err(format!("{FILE}: \"page\" must begin with /"));
    }
    for setting in &manifest.settings {
        if !simple(&setting.key) || (setting.kind == Kind::Choice && setting.options.is_empty()) {
            return Err(format!("{FILE}: the setting {:?} is not complete", setting.key));
        }
    }
    for text in [
        &mut manifest.name,
        &mut manifest.description,
        &mut manifest.version,
        &mut manifest.author,
    ] {
        *text = text.chars().filter(|c| !c.is_control()).take(TEXT_LIMIT).collect();
    }
    if manifest.name.trim().is_empty() {
        manifest.name.clone_from(&manifest.id);
    }
    Ok(manifest)
}

/// A full name, or `*.` and one with at least two parts: nobody may ask for half of the internet.
pub fn is_host(name: &str) -> bool {
    let name = name.strip_prefix("*.").unwrap_or(name);
    let part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    name.len() <= 253
        && name.contains('.')
        && name.split('.').all(part)
        && !name.ends_with(|c: char| c.is_ascii_digit())
}

/// What the user chose, kept as `plugins.json` beside the plugins. Secrets are not in here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Book(pub BTreeMap<String, Choice>);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choice {
    pub on: bool,
    /// Where it listened last. The same place again keeps its source as it is.
    pub port: Option<u16>,
    pub values: BTreeMap<String, String>,
}

impl Book {
    const FILE: &str = "plugins.json";

    /// A missing or broken file counts as empty: nothing is on.
    pub fn load(folder: &Path) -> Self {
        let text = fs::read_to_string(folder.join(Self::FILE)).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        fs::create_dir_all(folder)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let fresh = folder.join("plugins.json.new");
        fs::write(&fresh, text)?;
        fs::rename(fresh, folder.join(Self::FILE))
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests;
