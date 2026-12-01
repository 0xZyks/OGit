use std::path::PathBuf;

use anyhow::{Context, Result};

use super::{Session, expand_tilde, session};
use crate::{
    auth::store::{self, Backend},
    cli::AccountCmd,
    config::{Config, Target},
    forge,
    ssh::{self, HostBlock, LocalKey},
    tui,
};

pub fn run(cmd: AccountCmd) -> Result<()> {
    let mut cfg = Config::load()?;
    match cmd {
        AccountCmd::Login { endpoint } => login(&mut cfg, &endpoint),
        AccountCmd::Logout { target } => logout(&mut cfg, &target),
        AccountCmd::List => list(&cfg),
        AccountCmd::Ssh { target, key, new } => ssh_link(&mut cfg, &target, key, new),
        AccountCmd::Default { target } => {
            let t = Target::parse(&target, &cfg)?;
            let username = cfg.resolve(&t)?.username.clone();
            cfg.set_default(&t.endpoint, &username)?;
            cfg.save()?;
            println!("✓ `{}:{username}` est maintenant le compte par défaut", t.endpoint);
            Ok(())
        }
    }
}

fn login(cfg: &mut Config, endpoint: &str) -> Result<()> {
    let target = Target::parse(endpoint, cfg)?;
    let ep = cfg.endpoint(&target.endpoint)?;
    let forge = forge::for_endpoint(ep)?;

    let token = forge.login()?;
    let user = forge.current_user(&token)?;
    let backend = store::save(&target.endpoint, &user.login, &token)?;

    cfg.upsert_account(&target.endpoint, &user.login);
    cfg.save()?;

    let display = match &user.name {
        Some(name) => format!("{} ({name})", user.login),
        None => user.login.clone(),
    };
    println!("✓ Connecté à `{}` en tant que {display}", target.endpoint);
    if let Backend::File { reason, .. } = &backend {
        eprintln!("avertissement : trousseau système indisponible ({reason})");
        eprintln!("               token stocké en clair (permissions 0600) dans {backend}");
    } else {
        println!("  token stocké dans le {backend}");
    }
    Ok(())
}

fn logout(cfg: &mut Config, target: &str) -> Result<()> {
    let t = Target::parse(target, cfg)?;
    let account = cfg.resolve(&t)?.clone();
    store::delete(&account.endpoint, &account.username)?;
    cfg.remove_account(&account.endpoint, &account.username);
    cfg.save()?;

    println!("✓ Compte `{}:{}` délié", account.endpoint, account.username);
    if let Ok(ep) = cfg.endpoint(&account.endpoint) {
        println!(
            "  Pour révoquer aussi l'accès côté serveur : {}/settings/applications",
            ep.web.trim_end_matches('/')
        );
    }
    Ok(())
}

fn list(cfg: &Config) -> Result<()> {
    if cfg.accounts.is_empty() {
        println!("Aucun compte lié. Lance `ogit account login`.");
        return Ok(());
    }
    for a in &cfg.accounts {
        let token = match store::load(&a.endpoint, &a.username)? {
            Some(_) => "token ok",
            None => "token absent (relance `ogit account login`)",
        };
        let default = if a.default { " (défaut)" } else { "" };
        println!("{}:{}{default}  —  {token}", a.endpoint, a.username);
        if let (Some(key), Some(alias)) = (&a.ssh_key, &a.ssh_alias) {
            println!("    ssh : {} (Host {alias})", ssh::tilde(key));
        }
    }
    Ok(())
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "machine".into())
}

fn upload(s: &Session, key: &LocalKey) -> Result<()> {
    let line = std::fs::read_to_string(&key.public)?;
    let title = format!("ogit ({})", hostname());
    s.forge
        .add_ssh_key(&s.token, &title, line.trim())
        .context("envoi de la clé publique")?;
    println!("✓ Clé {} envoyée sur `{}`", ssh::tilde(&key.public), s.account.endpoint);
    Ok(())
}

/// Clé dédiée `~/.ssh/ogit_<endpoint>_<user>` : réutilisée si elle existe, sinon générée.
fn dedicated_key(s: &Session) -> Result<LocalKey> {
    let path = ssh::ssh_dir()?.join(format!("ogit_{}_{}", s.account.endpoint, s.account.username));
    if path.exists() {
        return ssh::read_key(&path);
    }
    println!("Génération d'une nouvelle clé ed25519 ({})…", ssh::tilde(&path));
    ssh::generate(&path, &format!("{} (ogit)", s.account.id()))
}

fn ssh_link(cfg: &mut Config, target: &str, key: Option<PathBuf>, new: bool) -> Result<()> {
    let s = session(cfg, target)?;
    let remote: Vec<String> = s
        .forge
        .ssh_keys(&s.token)?
        .iter()
        .filter_map(|k| ssh::key_id(&k.key))
        .collect();
    let is_linked = |k: &LocalKey| remote.contains(&k.id);

    let key = if let Some(path) = key {
        // Clé imposée : on l'envoie si le serveur ne la connaît pas.
        let k = ssh::read_key(&expand_tilde(&path))?;
        if is_linked(&k) {
            println!("✓ La clé {} est déjà liée au compte", ssh::tilde(&k.public));
        } else {
            upload(&s, &k)?;
        }
        k
    } else {
        let locals = ssh::local_keys()?;
        let dedicated = format!("ogit_{}_{}", s.account.endpoint, s.account.username);
        let mut linked: Vec<&LocalKey> = locals.iter().filter(|k| is_linked(k)).collect();
        // Préférence pour la clé dédiée ogit si elle est déjà liée.
        linked.sort_by_key(|k| k.private.file_name().is_none_or(|n| n != dedicated.as_str()));

        match linked.first() {
            Some(k) if !new => {
                println!("✓ Clé existante déjà liée au compte : {}", ssh::tilde(&k.public));
                (*k).clone()
            }
            _ => {
                let unlinked: Vec<&LocalKey> = locals.iter().filter(|k| !is_linked(k)).collect();
                if new || unlinked.is_empty() {
                    let k = dedicated_key(&s)?;
                    if !is_linked(&k) {
                        upload(&s, &k)?;
                    }
                    k
                } else {
                    let mut options: Vec<String> = unlinked
                        .iter()
                        .map(|k| format!("Envoyer la clé existante {}", ssh::tilde(&k.public)))
                        .collect();
                    options.push("Générer une nouvelle clé dédiée".into());
                    let idx = tui::select(
                        "Aucune clé locale n'est liée à ce compte. Que faire ?",
                        &options,
                        0,
                        None,
                    )
                    .context("relance avec --key <chemin> ou --new")?;
                    let k = match unlinked.get(idx) {
                        Some(k) => (*k).clone(),
                        None => dedicated_key(&s)?,
                    };
                    if !is_linked(&k) {
                        upload(&s, &k)?;
                    }
                    k
                }
            }
        }
    };

    // Alias SSH dédié au compte (permet plusieurs comptes sur la même forge).
    let alias = format!("{}-{}", s.endpoint.ssh_host, s.account.username);
    let config_path = ssh::upsert_host_block(&HostBlock {
        id: &s.account.id(),
        alias: &alias,
        hostname: &s.endpoint.ssh_host,
        port: s.endpoint.ssh_port,
        identity: &key.private,
    })?;
    println!("✓ Host `{alias}` configuré dans {}", ssh::tilde(&config_path));

    if let Some(a) = cfg.account_mut(&s.account.endpoint, &s.account.username) {
        a.ssh_key = Some(key.private.clone());
        a.ssh_alias = Some(alias.clone());
    }
    cfg.save()?;

    let msg = ssh::test_connection(&alias)?;
    if msg.to_lowercase().contains(&s.account.username.to_lowercase()) {
        println!("✓ Connexion SSH OK : {msg}");
    } else {
        println!("⚠ Test de connexion SSH non concluant :\n  {msg}");
        println!("  (si la clé a une passphrase, ajoute-la à l'agent : ssh-add {})", ssh::tilde(&key.private));
    }
    println!("  Les remotes créés par ogit utiliseront git@{alias}:<owner>/<repo>.git");
    Ok(())
}
