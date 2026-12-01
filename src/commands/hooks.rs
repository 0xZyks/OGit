//! Hooks git globaux (core.hooksPath) : protection du push + chaînage des hooks locaux.

use std::{
    fs,
    io::{self, BufRead},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, bail};

use crate::{
    cli::HooksCmd,
    git::{self, Git, ZERO_SHA},
};

/// Hooks côté client pour lesquels on installe un relais vers `.git/hooks/<nom>`.
/// (Un core.hooksPath global désactive sinon les hooks locaux des dépôts.)
const RELAY_HOOKS: &[&str] = &[
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "post-rewrite",
    "pre-auto-gc",
    "push-to-checkout",
];

const MARKER: &str = "# Généré par ogit";

fn hooks_dir() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("impossible de trouver le dossier de configuration")?
        .join("ogit")
        .join("hooks"))
}

fn same_path(a: &str, b: &Path) -> bool {
    let a = super::expand_tilde(Path::new(a));
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

fn relay_script() -> String {
    format!(
        r#"#!/bin/sh
{MARKER} : relaie vers le hook local du dépôt (.git/hooks).
h="$(git rev-parse --git-common-dir)/hooks/$(basename "$0")"
[ -x "$h" ] && exec "$h" "$@"
exit 0
"#
    )
}

fn pre_push_script(ogit: &str) -> String {
    format!(
        r#"#!/bin/sh
{MARKER} : hook local du dépôt, puis vérification ogit.
input=$(cat)
feed() {{ if [ -n "$input" ]; then printf '%s\n' "$input"; fi; }}

h="$(git rev-parse --git-common-dir)/hooks/pre-push"
if [ -x "$h" ]; then
    feed | "$h" "$@" || exit $?
fi

[ "${{OGIT_SKIP:-}}" = 1 ] && exit 0
ogit={ogit}
[ -x "$ogit" ] || ogit=$(command -v ogit)
if [ -z "$ogit" ]; then
    echo "ogit : introuvable, vérification du push ignorée" >&2
    exit 0
fi
feed | "$ogit" __hook pre-push "$@"
"#,
        ogit = sh_quote(ogit)
    )
}

fn write_exec(path: &Path, content: &str) -> Result<()> {
    fs::write(path, content).with_context(|| format!("écriture de {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

pub fn run(cmd: HooksCmd) -> Result<()> {
    let dir = hooks_dir()?;
    let current = git::global_config_get("core.hooksPath");
    let installed = current.as_deref().is_some_and(|c| same_path(c, &dir));

    match cmd {
        HooksCmd::Install => {
            if let Some(c) = current.as_deref().filter(|_| !installed) {
                bail!(
                    "core.hooksPath global est déjà défini sur `{c}`.\n  \
                     ogit ne l'écrase pas : retire-le (git config --global --unset core.hooksPath) puis relance."
                );
            }
            fs::create_dir_all(&dir)?;
            let exe = std::env::current_exe()?.canonicalize()?;
            write_exec(&dir.join("pre-push"), &pre_push_script(&exe.to_string_lossy()))?;
            for name in RELAY_HOOKS {
                write_exec(&dir.join(name), &relay_script())?;
            }
            git::global_config_set("core.hooksPath", &dir.to_string_lossy())?;
            println!("✓ Hooks installés dans {}", dir.display());
            println!("  `git push` est maintenant protégé dans tous tes dépôts.");
            println!("  Les hooks locaux (.git/hooks) restent exécutés.");
            println!("  Pour passer outre ponctuellement : OGIT_SKIP=1 git push …");
        }
        HooksCmd::Uninstall => {
            if !installed {
                println!("Les hooks ogit ne sont pas installés.");
                return Ok(());
            }
            git::global_config_unset("core.hooksPath")?;
            fs::remove_dir_all(&dir).ok();
            println!("✓ Hooks désinstallés (core.hooksPath retiré)");
        }
        HooksCmd::Status => {
            match (&current, installed) {
                (_, true) => println!("✓ Hooks ogit installés ({})", dir.display()),
                (Some(c), false) => println!("✗ core.hooksPath global pointe ailleurs : {c}"),
                (None, false) => println!("✗ Hooks non installés (`ogit hooks install`)"),
            }
            let here = Git::new(".");
            if let Some(local) = here.try_output(&["config", "--local", "--get", "core.hooksPath"]) {
                println!("⚠ Ce dépôt définit son propre core.hooksPath (`{local}`, ex. husky) :");
                println!("  les hooks ogit n'y sont pas exécutés.");
            }
        }
    }
    Ok(())
}

pub fn run_hook(name: &str, args: &[String]) -> Result<ExitCode> {
    match name {
        "pre-push" => pre_push(args.first().map(String::as_str).unwrap_or("origin")),
        _ => Ok(ExitCode::SUCCESS),
    }
}

/// Bloque un push qui écraserait des commits distants jamais récupérés en local.
///
/// Entrée (stdin) : `<ref locale> <sha local> <ref distante> <sha distant>` par ligne.
fn pre_push(remote: &str) -> Result<ExitCode> {
    let git = Git::new(".");
    let mut blocked = Vec::new();

    for line in io::stdin().lock().lines() {
        let line = line?;
        let [_, local_sha, remote_ref, remote_sha] = line.split_whitespace().collect::<Vec<_>>()[..]
        else {
            continue;
        };
        // Suppression de branche, ou nouvelle branche distante : rien à protéger.
        if local_sha == ZERO_SHA || remote_sha == ZERO_SHA {
            continue;
        }
        // Avance rapide : le local contient déjà tout le distant.
        if git.is_ancestor(remote_sha, local_sha) {
            continue;
        }
        // Réécriture d'historique : tolérée seulement si on a vu l'état distant actuel
        // (équivalent automatique de --force-with-lease).
        let known = git.object_exists(remote_sha);
        let tracking = remote_ref
            .strip_prefix("refs/heads/")
            .and_then(|b| git.rev_parse(&format!("refs/remotes/{remote}/{b}")));
        let seen = known && tracking.as_deref().is_none_or(|t| t == remote_sha);
        if !seen {
            blocked.push(remote_ref.strip_prefix("refs/heads/").unwrap_or(remote_ref).to_owned());
        }
    }

    if blocked.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    eprintln!();
    eprintln!("✗ ogit : push bloqué vers `{remote}` ({})", blocked.join(", "));
    eprintln!("  Le distant contient des commits que tu n'as pas encore récupérés.");
    eprintln!("  → récupère-les d'abord : ogit sync  (git pull --rebase)");
    eprintln!("  → pour forcer quand même : OGIT_SKIP=1 git push …");
    eprintln!();
    Ok(ExitCode::FAILURE)
}
