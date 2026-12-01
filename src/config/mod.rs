mod target;

use std::{collections::BTreeMap, fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub use target::Target;

/// Client ID de l'OAuth App « ogit » sur github.com (public par nature).
pub const GITHUB_CLIENT_ID: &str = "Ov23liuq8s43h0VVBmYG";
pub const GITHUB_ENDPOINT: &str = "github";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    Github,
    Gitea,
    Forgejo,
    Gitlab,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Endpoint {
    pub kind: ForgeKind,
    pub api: String,
    pub web: String,
    pub ssh_host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

impl Endpoint {
    pub fn github() -> Self {
        Self {
            kind: ForgeKind::Github,
            api: "https://api.github.com".into(),
            web: "https://github.com".into(),
            ssh_host: "github.com".into(),
            ssh_port: None,
            client_id: None,
        }
    }

    /// Client ID OAuth à utiliser : celui de la config, sinon celui intégré pour github.com.
    pub fn client_id(&self) -> Option<&str> {
        self.client_id.as_deref().or_else(|| {
            (self.kind == ForgeKind::Github && self.web == "https://github.com")
                .then_some(GITHUB_CLIENT_ID)
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub endpoint: String,
    pub username: String,
    #[serde(default)]
    pub default: bool,
    /// Clé privée SSH liée à ce compte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_key: Option<PathBuf>,
    /// Alias `Host` dans ~/.ssh/config (ex. `github.com-zyks`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_alias: Option<String>,
}

impl Account {
    pub fn id(&self) -> String {
        format!("{}:{}", self.endpoint, self.username)
    }

    /// URL SSH d'un repo pour ce compte (via l'alias SSH si configuré).
    pub fn remote_url(&self, ep: &Endpoint, full_name: &str) -> String {
        match (&self.ssh_alias, ep.ssh_port) {
            (Some(alias), _) => format!("git@{alias}:{full_name}.git"),
            (None, Some(port)) if port != 22 => {
                format!("ssh://git@{}:{port}/{full_name}.git", ep.ssh_host)
            }
            (None, _) => format!("git@{}:{full_name}.git", ep.ssh_host),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub endpoints: BTreeMap<String, Endpoint>,
    #[serde(default, rename = "account", skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<Account>,
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        if let Some(p) = std::env::var_os("OGIT_CONFIG") {
            return Ok(p.into());
        }
        Ok(dirs::config_dir()
            .context("impossible de trouver le dossier de configuration")?
            .join("ogit")
            .join("config.toml"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        let mut cfg: Config = match fs::read_to_string(&path) {
            Ok(s) => toml::from_str(&s).with_context(|| format!("config invalide : {}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(e).with_context(|| format!("lecture de {}", path.display())),
        };
        cfg.endpoints
            .entry(GITHUB_ENDPOINT.into())
            .or_insert_with(Endpoint::github);
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, toml::to_string_pretty(self)?)?;
        fs::rename(&tmp, &path).with_context(|| format!("écriture de {}", path.display()))
    }

    pub fn endpoint(&self, name: &str) -> Result<&Endpoint> {
        self.endpoints
            .get(name)
            .with_context(|| format!("endpoint inconnu : `{name}` (voir `ogit endpoint list`)"))
    }

    /// Trouve un endpoint à partir d'un hôte (hôte SSH ou hôte de l'URL web).
    pub fn endpoint_by_host(&self, host: &str) -> Option<&str> {
        self.endpoints.iter().find_map(|(name, ep)| {
            let web_host = reqwest::Url::parse(&ep.web).ok()?.host_str()?.to_owned();
            (ep.ssh_host == host || web_host == host).then_some(name.as_str())
        })
    }

    /// Résout une cible vers un compte lié (compte par défaut si aucun username).
    pub fn resolve(&self, target: &Target) -> Result<&Account> {
        let mut accounts = self.accounts.iter().filter(|a| a.endpoint == target.endpoint);
        match &target.username {
            Some(user) => accounts
                .find(|a| a.username.eq_ignore_ascii_case(user))
                .with_context(|| format!("aucun compte `{user}` lié sur `{}`", target.endpoint)),
            None => {
                let all: Vec<_> = accounts.collect();
                all.iter()
                    .find(|a| a.default)
                    .or(all.first())
                    .copied()
                    .with_context(|| {
                        format!(
                            "aucun compte lié sur `{0}` (lance `ogit account login {0}`)",
                            target.endpoint
                        )
                    })
            }
        }
    }

    /// Ajoute (ou met à jour) un compte. Le premier compte d'un endpoint devient celui par défaut.
    pub fn upsert_account(&mut self, endpoint: &str, username: &str) {
        if self
            .accounts
            .iter()
            .any(|a| a.endpoint == endpoint && a.username == username)
        {
            return;
        }
        let first = !self.accounts.iter().any(|a| a.endpoint == endpoint);
        self.accounts.push(Account {
            endpoint: endpoint.into(),
            username: username.into(),
            default: first,
            ssh_key: None,
            ssh_alias: None,
        });
    }

    pub fn remove_account(&mut self, endpoint: &str, username: &str) {
        let was_default = self
            .accounts
            .iter()
            .any(|a| a.endpoint == endpoint && a.username == username && a.default);
        self.accounts
            .retain(|a| !(a.endpoint == endpoint && a.username == username));
        if was_default {
            if let Some(next) = self.accounts.iter_mut().find(|a| a.endpoint == endpoint) {
                next.default = true;
            }
        }
    }

    pub fn account_mut(&mut self, endpoint: &str, username: &str) -> Option<&mut Account> {
        self.accounts
            .iter_mut()
            .find(|a| a.endpoint == endpoint && a.username == username)
    }

    pub fn set_default(&mut self, endpoint: &str, username: &str) -> Result<()> {
        if !self
            .accounts
            .iter()
            .any(|a| a.endpoint == endpoint && a.username == username)
        {
            bail!("aucun compte `{username}` lié sur `{endpoint}`");
        }
        for a in self.accounts.iter_mut().filter(|a| a.endpoint == endpoint) {
            a.default = a.username == username;
        }
        Ok(())
    }
}
