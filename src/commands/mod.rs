mod account;
mod endpoint;
mod hooks;
mod repo;
mod sync;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result};

use crate::{
    auth::store,
    cli::{Cli, Command},
    config::{Account, Config, Endpoint, Target},
    forge::{self, Forge},
};

pub fn run(cli: Cli) -> Result<ExitCode> {
    let ok = |r: Result<()>| r.map(|()| ExitCode::SUCCESS);
    match cli.command {
        Command::Account(cmd) => ok(account::run(cmd)),
        Command::Endpoint(cmd) => ok(endpoint::run(cmd)),
        Command::Create { dir, on, name, org, description, public, private, gitignore, readme, link, yes } => {
            let visibility = match (public, private) {
                (true, _) => Some(true),
                (_, true) => Some(false),
                _ => None,
            };
            ok(repo::create(
                &on,
                &dir,
                repo::CreateOpts { name, org, description, public: visibility, gitignore, readme, link, yes },
            ))
        }
        Command::Link { repo, dir, on, yes } => ok(repo::link(&on, &repo, &dir, yes)),
        Command::Unlink { dir, keep_files, yes } => ok(repo::unlink(&dir, keep_files, yes)),
        Command::Relink { dir, from, keep_files, yes } => ok(repo::relink(&from, &dir, keep_files, yes)),
        Command::Check { no_fetch } => sync::check(!no_fetch),
        Command::Sync => ok(sync::sync()),
        Command::Hooks(cmd) => ok(hooks::run(cmd)),
        Command::Hook { name, args } => hooks::run_hook(&name, &args),
    }
}

/// Un compte résolu, prêt à appeler l'API de sa forge.
pub struct Session {
    pub account: Account,
    pub endpoint: Endpoint,
    pub forge: Box<dyn Forge>,
    pub token: String,
}

pub fn session(cfg: &Config, target: &str) -> Result<Session> {
    let t = Target::parse(target, cfg)?;
    let account = cfg.resolve(&t)?.clone();
    let endpoint = cfg.endpoint(&account.endpoint)?.clone();
    let forge = forge::for_endpoint(&endpoint)?;
    let token = store::load(&account.endpoint, &account.username)?.with_context(|| {
        format!(
            "aucun token pour `{}` : relance `ogit account login {}`",
            account.id(),
            account.endpoint
        )
    })?;
    Ok(Session { account, endpoint, forge, token })
}

/// `~/x` → `/home/…/x`
pub fn expand_tilde(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), dirs::home_dir()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_path_buf(),
    }
}

pub fn plural(n: u32, word: &str) -> String {
    if n > 1 { format!("{n} {word}s") } else { format!("{n} {word}") }
}
