mod github;

use anyhow::{Result, bail};
use reqwest::blocking::Client;

use crate::config::{Endpoint, ForgeKind};

pub struct User {
    pub login: String,
    pub name: Option<String>,
}

pub struct SshKey {
    /// Ligne publique : `ssh-ed25519 AAAA… [commentaire]`.
    pub key: String,
}

pub struct NewRepo<'a> {
    pub name: &'a str,
    pub description: Option<&'a str>,
    pub private: bool,
    /// Organisation propriétaire (sinon : l'utilisateur connecté).
    pub org: Option<&'a str>,
    /// Commit initial côté serveur (README, + .gitignore si `gitignore_template`).
    pub auto_init: bool,
    pub gitignore_template: Option<&'a str>,
}

pub struct Repo {
    /// `owner/nom`
    pub full_name: String,
    pub html_url: String,
    pub default_branch: Option<String>,
    pub private: bool,
}

/// Opérations communes à toutes les forges (GitHub, Gitea/Forgejo, GitLab…).
pub trait Forge {
    /// Authentification interactive ; renvoie un access token.
    fn login(&self) -> Result<String>;
    /// Utilisateur associé au token.
    fn current_user(&self, token: &str) -> Result<User>;
    fn ssh_keys(&self, token: &str) -> Result<Vec<SshKey>>;
    fn add_ssh_key(&self, token: &str, title: &str, key: &str) -> Result<()>;
    fn create_repo(&self, token: &str, repo: &NewRepo) -> Result<Repo>;
    fn get_repo(&self, token: &str, full_name: &str) -> Result<Repo>;
    /// Noms des modèles de .gitignore proposés par la forge.
    fn gitignore_templates(&self, token: &str) -> Result<Vec<String>>;
    /// Contenu d'un modèle de .gitignore.
    fn gitignore_template(&self, token: &str, name: &str) -> Result<String>;
}

pub fn for_endpoint(ep: &Endpoint) -> Result<Box<dyn Forge>> {
    match ep.kind {
        ForgeKind::Github => Ok(Box::new(github::GitHub::new(ep, http()?))),
        other => bail!("le type de forge `{other:?}` n'est pas encore supporté"),
    }
}

fn http() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("ogit/", env!("CARGO_PKG_VERSION")))
        .build()?)
}
