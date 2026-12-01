//! Clés SSH locales et bloc géré dans ~/.ssh/config.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};

#[derive(Clone)]
pub struct LocalKey {
    pub public: PathBuf,
    pub private: PathBuf,
    /// `type base64` (sans commentaire), sert à comparer les clés.
    pub id: String,
}

pub fn ssh_dir() -> Result<PathBuf> {
    Ok(dirs::home_dir().context("dossier personnel introuvable")?.join(".ssh"))
}

/// `ssh-ed25519 AAAA… commentaire` → `ssh-ed25519 AAAA…`
pub fn key_id(line: &str) -> Option<String> {
    let mut it = line.split_whitespace();
    Some(format!("{} {}", it.next()?, it.next()?))
}

/// Normalise un chemin de clé (privée ou .pub) et lit la clé publique.
pub fn read_key(path: &Path) -> Result<LocalKey> {
    let (public, private) = if path.extension().is_some_and(|e| e == "pub") {
        (path.to_path_buf(), path.with_extension(""))
    } else {
        let mut p = path.as_os_str().to_owned();
        p.push(".pub");
        (PathBuf::from(p), path.to_path_buf())
    };
    let line = fs::read_to_string(&public)
        .with_context(|| format!("lecture de la clé publique {}", public.display()))?;
    let id = key_id(&line).with_context(|| format!("clé publique invalide : {}", public.display()))?;
    if !private.exists() {
        bail!("clé privée introuvable : {}", private.display());
    }
    Ok(LocalKey { public, private, id })
}

/// Toutes les paires de clés de ~/.ssh.
pub fn local_keys() -> Result<Vec<LocalKey>> {
    let dir = ssh_dir()?;
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut keys: Vec<LocalKey> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "pub"))
        .filter_map(|p| read_key(&p).ok())
        .collect();
    keys.sort_by(|a, b| a.public.cmp(&b.public));
    Ok(keys)
}

/// Génère une clé ed25519 (ssh-keygen demande la passphrase dans le terminal).
pub fn generate(private: &Path, comment: &str) -> Result<LocalKey> {
    if let Some(dir) = private.parent() {
        create_ssh_dir(dir)?;
    }
    let status = Command::new("ssh-keygen")
        .args(["-t", "ed25519", "-C", comment, "-f"])
        .arg(private)
        .status()
        .context("impossible de lancer `ssh-keygen`")?;
    if !status.success() {
        bail!("ssh-keygen a échoué");
    }
    read_key(private)
}

fn create_ssh_dir(dir: &Path) -> Result<()> {
    if !dir.exists() {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

/// Affiche `~/…` plutôt que le chemin absolu quand c'est possible.
pub fn tilde(path: &Path) -> String {
    match dirs::home_dir().and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

pub struct HostBlock<'a> {
    /// Identifiant du bloc géré (ex. `github:zyks`).
    pub id: &'a str,
    pub alias: &'a str,
    pub hostname: &'a str,
    pub port: Option<u16>,
    pub identity: &'a Path,
}

fn markers(id: &str) -> (String, String) {
    (format!("# >>> ogit {id}"), format!("# <<< ogit {id}"))
}

/// Retire le bloc géré `id` d'un contenu de ~/.ssh/config.
fn strip_block(content: &str, id: &str) -> String {
    let (start, end) = markers(id);
    let mut out = String::new();
    let mut skipping = false;
    for line in content.lines() {
        if line.trim() == start {
            skipping = true;
        } else if skipping && line.trim() == end {
            skipping = false;
        } else if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Ajoute (ou remplace) le bloc `Host` géré par ogit dans ~/.ssh/config.
pub fn upsert_host_block(block: &HostBlock) -> Result<PathBuf> {
    let dir = ssh_dir()?;
    create_ssh_dir(&dir)?;
    let path = dir.join("config");
    let existing = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("lecture de {}", path.display())),
    };

    let mut content = strip_block(&existing, block.id);
    let trimmed_len = content.trim_end().len();
    content.truncate(trimmed_len);
    if !content.is_empty() {
        content.push_str("\n\n");
    }
    let (start, end) = markers(block.id);
    content.push_str(&format!(
        "{start}\nHost {}\n    HostName {}\n    User git\n",
        block.alias, block.hostname
    ));
    if let Some(port) = block.port {
        content.push_str(&format!("    Port {port}\n"));
    }
    content.push_str(&format!(
        "    IdentityFile {}\n    IdentitiesOnly yes\n{end}\n",
        tilde(block.identity)
    ));

    let tmp = path.with_extension("ogit.tmp");
    fs::write(&tmp, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, &path).with_context(|| format!("écriture de {}", path.display()))?;
    Ok(path)
}

/// Teste la connexion SSH (`ssh -T`) ; renvoie la sortie du serveur.
pub fn test_connection(alias: &str) -> Result<String> {
    let out = Command::new("ssh")
        .args(["-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new", "-o", "ConnectTimeout=10"])
        .arg(format!("git@{alias}"))
        .stdin(Stdio::null())
        .output()
        .context("impossible de lancer `ssh`")?;
    // GitHub répond toujours avec un code 1 (« pas d'accès shell ») : on juge sur le message.
    let msg = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(msg.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_existing_block_only() {
        let cfg = "Host perso\n    User me\n\n# >>> ogit github:zyks\nHost old\n# <<< ogit github:zyks\nHost after\n";
        let out = strip_block(cfg, "github:zyks");
        assert_eq!(out, "Host perso\n    User me\n\nHost after\n");
        assert_eq!(strip_block(cfg, "github:other"), cfg);
    }

    #[test]
    fn key_id_ignores_comment() {
        assert_eq!(key_id("ssh-ed25519 AAAA me@host").unwrap(), "ssh-ed25519 AAAA");
        assert_eq!(key_id("ssh-ed25519 AAAA").unwrap(), "ssh-ed25519 AAAA");
        assert!(key_id("garbage").is_none());
    }
}
