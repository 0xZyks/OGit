//! Appels au binaire `git` (respecte la config, l'agent SSH et les hooks de l'utilisateur).

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};

pub const ZERO_SHA: &str = "0000000000000000000000000000000000000000";

pub struct Git {
    dir: PathBuf,
}

impl Git {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self { dir: dir.as_ref().to_path_buf() }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new("git");
        c.arg("-C").arg(&self.dir).args(args);
        c
    }

    /// Exécute et renvoie stdout (trimé) ; échoue avec stderr en message.
    pub fn output(&self, args: &[&str]) -> Result<String> {
        let out = self
            .cmd(args)
            .stdin(Stdio::null())
            .output()
            .context("impossible de lancer `git` (est-il installé ?)")?;
        if !out.status.success() {
            bail!(
                "`git {}` a échoué : {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// Comme `output`, mais renvoie None en cas d'échec.
    pub fn try_output(&self, args: &[&str]) -> Option<String> {
        self.output(args).ok()
    }

    /// Exécute en silence et renvoie si la commande a réussi.
    pub fn ok(&self, args: &[&str]) -> bool {
        self.cmd(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// Exécute en affichant la sortie de git dans le terminal.
    pub fn run(&self, args: &[&str]) -> Result<()> {
        let status = self.cmd(args).status().context("impossible de lancer `git`")?;
        if !status.success() {
            bail!("`git {}` a échoué", args.join(" "));
        }
        Ok(())
    }

    /// Le dossier est-il la racine d'un dépôt git ?
    pub fn is_repo_root(&self) -> bool {
        let Some(top) = self.try_output(&["rev-parse", "--show-toplevel"]) else {
            return false;
        };
        match (Path::new(&top).canonicalize(), self.dir.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }

    pub fn has_commits(&self) -> bool {
        self.ok(&["rev-parse", "--verify", "-q", "HEAD"])
    }

    pub fn current_branch(&self) -> Option<String> {
        self.try_output(&["symbolic-ref", "--short", "-q", "HEAD"])
    }

    pub fn remote_url(&self, remote: &str) -> Option<String> {
        self.try_output(&["remote", "get-url", remote])
    }

    pub fn rev_parse(&self, rev: &str) -> Option<String> {
        self.try_output(&["rev-parse", "--verify", "-q", rev])
    }

    pub fn object_exists(&self, sha: &str) -> bool {
        self.ok(&["cat-file", "-e", &format!("{sha}^{{commit}}")])
    }

    pub fn is_ancestor(&self, ancestor: &str, of: &str) -> bool {
        self.ok(&["merge-base", "--is-ancestor", ancestor, of])
    }

    /// (en avance, en retard) de `a` par rapport à `b`.
    pub fn ahead_behind(&self, a: &str, b: &str) -> Result<(u32, u32)> {
        let out = self.output(&["rev-list", "--left-right", "--count", &format!("{a}...{b}")])?;
        let mut it = out.split_whitespace().map(str::parse::<u32>);
        match (it.next(), it.next()) {
            (Some(Ok(ahead)), Some(Ok(behind))) => Ok((ahead, behind)),
            _ => bail!("sortie inattendue de git rev-list : {out}"),
        }
    }
}

/// Lit/écrit la config git globale.
pub fn global_config_get(key: &str) -> Option<String> {
    Git::new(".").try_output(&["config", "--global", "--get", key])
}

pub fn global_config_set(key: &str, value: &str) -> Result<()> {
    Git::new(".").output(&["config", "--global", key, value]).map(drop)
}

pub fn global_config_unset(key: &str) -> Result<()> {
    Git::new(".").output(&["config", "--global", "--unset", key]).map(drop)
}
