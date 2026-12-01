use std::process::ExitCode;

use anyhow::{Context, Result, bail};

use super::plural;
use crate::git::Git;

fn repo_here() -> Result<Git> {
    let git = Git::new(".");
    if !git.ok(&["rev-parse", "--git-dir"]) {
        bail!("pas dans un dépôt git");
    }
    Ok(git)
}

/// Affiche l'état de `branch` par rapport à `upstream` ; renvoie true si à jour (ou en avance).
pub fn report(git: &Git, branch: &str, upstream: &str) -> Result<bool> {
    let (ahead, behind) = git.ahead_behind("HEAD", upstream)?;
    let ok = behind == 0;
    match (ahead, behind) {
        (0, 0) => println!("✓ `{branch}` est à jour avec `{upstream}`"),
        (a, 0) => println!("✓ `{branch}` a {} d'avance sur `{upstream}`, prêt à pousser", plural(a, "commit")),
        (0, b) => println!("✗ `{branch}` a {} de retard sur `{upstream}` → lance `ogit sync`", plural(b, "commit")),
        (a, b) => println!(
            "✗ `{branch}` a divergé de `{upstream}` : {} en local, {} en distant → lance `ogit sync`",
            plural(a, "commit"),
            plural(b, "commit")
        ),
    }
    Ok(ok)
}

pub fn check(fetch: bool) -> Result<ExitCode> {
    let git = repo_here()?;
    let branch = git.current_branch().context("HEAD détachée : aucune branche à vérifier")?;
    let Some(upstream) = git.try_output(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
    else {
        println!("ℹ `{branch}` ne suit aucune branche distante (`git push -u origin {branch}` pour en définir une)");
        return Ok(ExitCode::SUCCESS);
    };
    if fetch {
        let remote = git
            .try_output(&["config", &format!("branch.{branch}.remote")])
            .unwrap_or_else(|| "origin".into());
        if remote != "." {
            git.output(&["fetch", "--quiet", &remote])?;
        }
    }
    Ok(if report(&git, &branch, &upstream)? { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

pub fn sync() -> Result<()> {
    let git = repo_here()?;
    git.run(&["pull", "--rebase", "--autostash"])
}
