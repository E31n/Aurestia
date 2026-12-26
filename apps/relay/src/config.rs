//! Parse host policy once. Errors never quote input, which might include credentials.

use std::{
    collections::{BTreeSet, HashMap},
    net::SocketAddr,
    path::PathBuf,
};

use serde::Serialize;
use url::Url;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Settings {
    local_files: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    server: Option<String>,
}

pub struct Config {
    pub listen: SocketAddr,
    pub(crate) web_dir: PathBuf,
    pub(crate) settings: Settings,
    pub(crate) servers: HashMap<String, Url>,
    pub(crate) origins: BTreeSet<String>,
    pub(crate) art_hosts: BTreeSet<String>,
    pub(crate) zerochan_user: Option<String>,
}

impl Config {
    /// Arguments exclude the executable name. A command-line list replaces the corresponding environment list.
    pub fn parse(
        mut args: impl Iterator<Item = String>,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, &'static str> {
        let mut listen = env("AURESTIA_LISTEN").unwrap_or_else(|| "127.0.0.1:7700".into());
        let mut web_dir = env("AURESTIA_WEB_DIR");
        let mut local = env("AURESTIA_LOCAL_FILES").unwrap_or_else(|| "off".into());
        let mut zerochan_user = env("AURESTIA_ZEROCHAN_USER").filter(|s| !s.is_empty());
        let mut servers = Vec::new();
        let mut hosts = Vec::new();
        while let Some(flag) = args.next() {
            if flag == "--local-files" {
                local = "on".into();
                continue;
            }
            let value = args
                .next()
                .filter(|v| !v.starts_with("--"))
                .ok_or("missing relay option value")?;
            match flag.as_str() {
                "--listen" => listen = value,
                "--web-dir" => web_dir = Some(value),
                "--art-host" => hosts.push(value),
                "--server" => servers.push(value),
                "--zerochan-user" => zerochan_user = Some(value),
                _ => return Err("unknown relay option"),
            }
        }
        if zerochan_user.as_deref().is_some_and(|s| !identifier(s)) {
            return Err("invalid Zerochan username");
        }
        let mut config = Self {
            listen: listen
                .parse()
                .map_err(|_| "expected an IP address and port for --listen")?,
            web_dir: web_dir
                .filter(|s| !s.is_empty())
                .ok_or("set --web-dir or AURESTIA_WEB_DIR")?
                .into(),
            settings: Settings {
                local_files: match local.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err("AURESTIA_LOCAL_FILES must be on or off"),
                },
                server: None,
            },
            servers: HashMap::new(),
            origins: BTreeSet::new(),
            art_hosts: [
                "www.zerochan.net",
                "static.zerochan.net",
                "s1.zerochan.net",
                "s3.zerochan.net",
                "cdn.jsdelivr.net",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            zerochan_user,
        };
        for host in list(hosts, env("AURESTIA_ART_HOST")) {
            let name = host.to_ascii_lowercase();
            if !name.contains('.')
                || name.len() > 253
                || name.split('.').any(|label| {
                    label.is_empty()
                        || label.len() > 63
                        || label.starts_with('-')
                        || label.ends_with('-')
                        || !label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                })
                || name.parse::<std::net::IpAddr>().is_ok()
            {
                return Err("expected a DNS name for --art-host");
            }
            config.art_hosts.insert(name);
        }
        for entry in list(servers, env("AURESTIA_SERVER")) {
            config.add_server(&entry)?;
        }
        Ok(config)
    }

    fn add_server(&mut self, entry: &str) -> Result<(), &'static str> {
        let (name, address) = match entry.split_once('=') {
            Some((name, address)) if identifier(name) => (Some(name), address),
            Some(_) => return Err("invalid server name"),
            None => (None, entry),
        };
        let url = Url::parse(address).map_err(|_| "invalid server URL")?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || url
                .domain()
                .is_some_and(|host| !host.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("use an HTTP or HTTPS base URL without credentials, query or fragment");
        }
        self.origins.insert(url.origin().ascii_serialization());
        let page_address = if let Some(name) = name {
            if self.servers.insert(name.to_owned(), url).is_some() {
                return Err("duplicate server name");
            }
            format!("/proxy/server/{name}")
        } else {
            url.to_string()
        };
        self.settings.server.get_or_insert(page_address);
        Ok(())
    }
}

fn identifier(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

fn list(args: Vec<String>, env: Option<String>) -> Vec<String> {
    if !args.is_empty() {
        return args;
    }
    env.as_deref()
        .unwrap_or_default()
        .split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}
