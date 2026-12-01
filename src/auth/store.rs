//! Stockage des tokens : trousseau système en priorité, fichier 0600 en secours.

use std::{collections::BTreeMap, fmt, fs, io::Write, path::PathBuf};

use anyhow::{Context, Result};

const SERVICE: &str = "ogit";

pub enum Backend {
    Keyring,
    File { path: PathBuf, reason: String },
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Backend::Keyring => write!(f, "trousseau système"),
            Backend::File { path, .. } => write!(f, "{}", path.display()),
        }
    }
}

fn key(endpoint: &str, username: &str) -> String {
    format!("{endpoint}:{username}")
}

fn entry(key: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, key)
}

pub fn save(endpoint: &str, username: &str, token: &str) -> Result<Backend> {
    let key = key(endpoint, username);
    match entry(&key).and_then(|e| e.set_password(token)) {
        Ok(()) => {
            // Nettoie un éventuel ancien token en clair.
            let _ = remove_from_file(&key);
            Ok(Backend::Keyring)
        }
        Err(err) => {
            let mut creds = read_file()?;
            creds.insert(key, token.to_owned());
            write_file(&creds)?;
            Ok(Backend::File { path: creds_path()?, reason: err.to_string() })
        }
    }
}

pub fn load(endpoint: &str, username: &str) -> Result<Option<String>> {
    let key = key(endpoint, username);
    match entry(&key).and_then(|e| e.get_password()) {
        Ok(token) => Ok(Some(token)),
        Err(_) => Ok(read_file()?.remove(&key)),
    }
}

pub fn delete(endpoint: &str, username: &str) -> Result<()> {
    let key = key(endpoint, username);
    match entry(&key).and_then(|e| e.delete_credential()) {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(err) => eprintln!("avertissement : trousseau inaccessible ({err})"),
    }
    remove_from_file(&key)
}

fn creds_path() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("impossible de trouver le dossier de données")?
        .join("ogit")
        .join("credentials.toml"))
}

fn read_file() -> Result<BTreeMap<String, String>> {
    let path = creds_path()?;
    match fs::read_to_string(&path) {
        Ok(s) => toml::from_str(&s).with_context(|| format!("fichier invalide : {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e).with_context(|| format!("lecture de {}", path.display())),
    }
}

fn write_file(creds: &BTreeMap<String, String>) -> Result<()> {
    let path = creds_path()?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        opts.mode(0o600);
        if path.exists() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        }
    }
    let mut f = opts.open(&path).with_context(|| format!("écriture de {}", path.display()))?;
    f.write_all(toml::to_string(creds)?.as_bytes())?;
    Ok(())
}

fn remove_from_file(key: &str) -> Result<()> {
    let mut creds = read_file()?;
    if creds.remove(key).is_some() {
        write_file(&creds)?;
    }
    Ok(())
}
