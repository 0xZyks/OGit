use std::{fs, path::Path};

use anyhow::{Context, Result, bail};

use super::{Session, session, sync};
use crate::{config::Config, forge::NewRepo, git::Git, tui};

pub struct CreateOpts {
    pub name: Option<String>,
    pub org: Option<String>,
    pub description: Option<String>,
    /// `Some(true)` public, `Some(false)` privé, `None` : à demander (privé par défaut).
    pub public: Option<bool>,
    pub gitignore: Option<String>,
    pub readme: bool,
    pub link: bool,
    /// Ne rien demander.
    pub yes: bool,
}

/// Ce qui sera créé, une fois les options et les réponses combinées.
struct Plan {
    name: String,
    description: Option<String>,
    public: bool,
    /// Nom du modèle + contenu.
    gitignore: Option<(String, String)>,
    readme: bool,
}

/// Nom du dossier (résout `.`).
fn dir_name(dir: &Path) -> Result<String> {
    let abs = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    abs.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .context("impossible de déduire le nom du repo : précise --name")
}

/// Devine le modèle de .gitignore d'après les fichiers du projet.
fn detect_template(dir: &Path) -> Option<&'static str> {
    let has = |f: &str| dir.join(f).exists();
    if has("Cargo.toml") {
        Some("Rust")
    } else if has("package.json") {
        Some("Node")
    } else if has("pyproject.toml") || has("requirements.txt") || has("setup.py") {
        Some("Python")
    } else if has("go.mod") {
        Some("Go")
    } else if has("pom.xml") || has("build.gradle") || has("build.gradle.kts") {
        Some("Java")
    } else if has("CMakeLists.txt") {
        Some("C++")
    } else {
        None
    }
}

/// Retrouve un modèle par son nom, sans tenir compte de la casse.
fn resolve_template(templates: &[String], wanted: &str) -> Result<String> {
    if let Some(t) = templates.iter().find(|t| t.eq_ignore_ascii_case(wanted)) {
        return Ok(t.clone());
    }
    let close: Vec<&str> = templates
        .iter()
        .filter(|t| t.to_lowercase().contains(&wanted.to_lowercase()))
        .map(String::as_str)
        .take(8)
        .collect();
    if close.is_empty() {
        bail!("modèle de .gitignore inconnu : `{wanted}`");
    }
    bail!("modèle de .gitignore inconnu : `{wanted}` (proches : {})", close.join(", "))
}

fn ask(s: &Session, dir: &Path, opts: &CreateOpts, default_name: String) -> Result<Plan> {
    let name = match &opts.name {
        Some(n) => n.clone(),
        None => tui::text("Nom du repo", Some(&default_name), None)?,
    };
    if name.is_empty() {
        bail!("le nom du repo ne peut pas être vide");
    }

    let description = match &opts.description {
        Some(d) => Some(d.clone()),
        None => Some(tui::text("Description", None, Some("optionnel, Entrée pour passer"))?),
    }
    .filter(|d| !d.is_empty());

    let public = match opts.public {
        Some(p) => p,
        None => tui::select("Visibilité", &["Privé".into(), "Public".into()], 0, None)? == 1,
    };

    let templates = s.forge.gitignore_templates(&s.token)?;
    let gitignore = match &opts.gitignore {
        Some(g) => Some(resolve_template(&templates, g)?),
        None => {
            let existing = opts.link && dir.join(".gitignore").exists();
            let mut options = vec![if existing { "Garder le .gitignore existant" } else { "Aucun" }.to_owned()];
            options.extend(templates.iter().cloned());
            let start = detect_template(dir)
                .and_then(|d| templates.iter().position(|t| t == d))
                .map_or(0, |i| i + 1);
            let message = if existing { "Compléter le .gitignore avec un modèle ?" } else { ".gitignore" };
            let idx = tui::select(message, &options, start, None)?;
            (idx > 0).then(|| templates[idx - 1].clone())
        }
    };

    let readme = if opts.readme {
        true
    } else if opts.link && dir.join("README.md").exists() {
        false
    } else {
        tui::confirm("Ajouter un README.md ?", true)?
    };

    let owner = opts.org.as_deref().unwrap_or(&s.account.username);
    println!();
    println!("  Repo        : {owner}/{name}");
    println!("  Description : {}", description.as_deref().unwrap_or("—"));
    println!("  Visibilité  : {}", if public { "public" } else { "privé" });
    println!("  .gitignore  : {}", gitignore.as_deref().unwrap_or("—"));
    println!("  README      : {}", if readme { "oui" } else { "non" });
    if opts.link {
        println!("  Dossier     : {} (init + origin + push)", dir.display());
    }
    println!();
    if !tui::confirm("Créer le repo ?", true)? {
        bail!("annulé");
    }

    let gitignore = match gitignore {
        Some(t) => Some((t.clone(), s.forge.gitignore_template(&s.token, &t)?)),
        None => None,
    };
    Ok(Plan { name, description, public, gitignore, readme })
}

fn plan_from_flags(s: &Session, opts: &CreateOpts, default_name: String) -> Result<Plan> {
    let gitignore = match &opts.gitignore {
        Some(g) => {
            let t = resolve_template(&s.forge.gitignore_templates(&s.token)?, g)?;
            let src = s.forge.gitignore_template(&s.token, &t)?;
            Some((t, src))
        }
        None => None,
    };
    Ok(Plan {
        name: opts.name.clone().unwrap_or(default_name),
        description: opts.description.clone(),
        public: opts.public.unwrap_or(false),
        gitignore,
        readme: opts.readme,
    })
}

pub fn create(on: &str, dir: &Path, opts: CreateOpts) -> Result<()> {
    let cfg = Config::load()?;
    let s = session(&cfg, on)?;
    let default_name = match &opts.name {
        Some(n) => n.clone(),
        None => dir_name(dir)?,
    };

    // On vérifie le local avant de créer quoi que ce soit côté serveur.
    if opts.link {
        ensure_no_origin(dir)?;
        guard_dir(dir, opts.yes)?;
    }

    let plan = if !opts.yes && tui::interactive() {
        ask(&s, dir, &opts, default_name)?
    } else {
        plan_from_flags(&s, &opts, default_name)?
    };

    // Sans --link, c'est le serveur qui crée le commit initial (README / .gitignore).
    // Avec --link, les fichiers sont écrits en local et partent avec le premier push.
    let server_init = !opts.link && (plan.readme || plan.gitignore.is_some());
    let repo = s.forge.create_repo(
        &s.token,
        &NewRepo {
            name: &plan.name,
            description: plan.description.as_deref(),
            private: !plan.public,
            org: opts.org.as_deref(),
            auto_init: server_init,
            gitignore_template: if opts.link { None } else { plan.gitignore.as_ref().map(|(t, _)| t.as_str()) },
        },
    )?;
    println!("✓ Repo créé : {} ({})", repo.html_url, if repo.private { "privé" } else { "public" });

    if !opts.link {
        println!("  Pour le lier à un dossier : ogit link {} <dossier>", repo.full_name);
        return Ok(());
    }

    fs::create_dir_all(dir).with_context(|| format!("création de {}", dir.display()))?;
    let mut added = Vec::new();
    if let Some((template, source)) = &plan.gitignore {
        let path = dir.join(".gitignore");
        if path.exists() {
            let mut content = fs::read_to_string(&path)?;
            if !content.ends_with('\n') {
                content.push('\n');
            }
            content.push_str(&format!("\n# --- Modèle GitHub : {template} ---\n{source}"));
            fs::write(&path, content)?;
            println!("✓ .gitignore complété avec le modèle {template}");
        } else {
            fs::write(&path, source)?;
            println!("✓ .gitignore ajouté (modèle {template})");
        }
        added.push(".gitignore");
    }
    if plan.readme {
        let path = dir.join("README.md");
        if path.exists() {
            println!("ℹ README.md existe déjà, conservé");
        } else {
            let mut content = format!("# {}\n", plan.name);
            if let Some(d) = &plan.description {
                content.push_str(&format!("\n{d}\n"));
            }
            fs::write(&path, content)?;
            println!("✓ README.md ajouté");
            added.push("README.md");
        }
    }
    let target = LinkTarget::new(&s, &repo.full_name, repo.default_branch);
    link_dir(&target, dir, true, &added)
}

pub fn link(on: &str, repo: &str, dir: &Path, yes: bool) -> Result<()> {
    ensure_no_origin(dir)?;
    guard_dir(dir, yes)?;
    let cfg = Config::load()?;
    let s = session(&cfg, on)?;
    let full_name = if repo.contains('/') {
        repo.trim_end_matches(".git").to_owned()
    } else {
        format!("{}/{repo}", s.account.username)
    };
    let repo = s.forge.get_repo(&s.token, &full_name)?;
    let target = LinkTarget::new(&s, &repo.full_name, repo.default_branch);
    link_dir(&target, dir, false, &[])
}

/// Où brancher un dossier : URL du remote + branche par défaut.
struct LinkTarget {
    url: String,
    default_branch: String,
    /// Nom du repo (pour un README minimal).
    name: String,
}

impl LinkTarget {
    fn new(s: &Session, full_name: &str, default_branch: Option<String>) -> Self {
        Self {
            url: s.account.remote_url(&s.endpoint, full_name),
            default_branch: default_branch.unwrap_or_else(|| "main".into()),
            name: full_name.rsplit('/').next().unwrap_or(full_name).to_owned(),
        }
    }
}

fn ensure_no_origin(dir: &Path) -> Result<()> {
    if dir.exists() {
        let git = Git::new(dir);
        if git.is_repo_root() {
            if let Some(url) = git.remote_url("origin") {
                bail!("{} a déjà un remote `origin` ({url})", dir.display());
            }
        }
    }
    Ok(())
}

/// Demande confirmation avant de lier un dossier qui ressemble à une erreur
/// (dossier personnel, dossier contenant d'autres dépôts, dossier à l'intérieur d'un dépôt).
fn guard_dir(dir: &Path, yes: bool) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let git = Git::new(dir);
    if git.is_repo_root() {
        return Ok(());
    }
    let abs = dir.canonicalize()?;
    let mut reasons = Vec::new();
    if dirs::home_dir().is_some_and(|h| h == abs) {
        reasons.push("c'est ton dossier personnel".to_owned());
    }
    let mut nested: Vec<String> = fs::read_dir(&abs)?
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir() && e.path().join(".git").exists())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    nested.sort();
    if !nested.is_empty() {
        let more = if nested.len() > 5 { format!(" (+{})", nested.len() - 5) } else { String::new() };
        nested.truncate(5);
        reasons.push(format!("il contient d'autres dépôts git : {}{more}", nested.join(", ")));
    }
    if let Some(top) = git.try_output(&["rev-parse", "--show-toplevel"]) {
        reasons.push(format!("il est à l'intérieur du dépôt {top}"));
    }
    if reasons.is_empty() {
        return Ok(());
    }

    println!("⚠ {} :", abs.display());
    for r in &reasons {
        println!("    {r}");
    }
    if yes {
        return Ok(());
    }
    if !tui::interactive() {
        bail!("dossier suspect : relance avec -y si c'est bien celui-là");
    }
    if !tui::confirm("Lier quand même ce dossier ?", false)? {
        bail!("annulé");
    }
    Ok(())
}

/// Initialise le dossier si besoin, branche `origin`, puis synchronise selon l'état des deux côtés.
fn link_dir(target: &LinkTarget, dir: &Path, remote_is_new: bool, added: &[&str]) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("création de {}", dir.display()))?;
    let git = Git::new(dir);
    let default_branch = target.default_branch.clone();

    if !git.is_repo_root() {
        git.output(&["init", "-b", &default_branch])?;
        println!("✓ Dépôt git initialisé dans {}", dir.display());
    }

    let url = &target.url;
    match git.remote_url("origin") {
        Some(existing) if existing == *url => {}
        Some(existing) => bail!(
            "`origin` pointe déjà vers {existing}\n  pour le remplacer : git remote set-url origin {url}"
        ),
        None => {
            git.output(&["remote", "add", "origin", url])?;
            println!("✓ Remote origin → {url}");
        }
    }

    if remote_is_new {
        return publish(&git, dir, &target.name, added);
    }

    git.run(&["fetch", "origin"])?;
    let remote_head = format!("origin/{default_branch}");
    let remote_has_commits = git.rev_parse(&format!("refs/remotes/{remote_head}")).is_some();

    match (git.has_commits(), remote_has_commits) {
        (false, false) => publish(&git, dir, &target.name, added),
        (true, false) => push_upstream(&git),
        (false, true) => {
            git.run(&["checkout", "-B", &default_branch, "--track", &remote_head])?;
            println!("✓ Branche `{default_branch}` récupérée depuis le distant");
            Ok(())
        }
        (true, true) => {
            let branch = git.current_branch().context("HEAD détachée")?;
            let upstream = format!("origin/{branch}");
            if git.rev_parse(&format!("refs/remotes/{upstream}")).is_none() {
                println!("ℹ `{branch}` n'existe pas encore sur le distant : `git push -u origin {branch}` pour la publier");
            } else if !git.ok(&["merge-base", "HEAD", &upstream]) {
                println!("⚠ Les historiques local et distant n'ont aucun commit commun.");
                println!("  Pour les fusionner : git pull --rebase origin {branch}  (ou --allow-unrelated-histories en merge)");
            } else {
                git.output(&["branch", "--set-upstream-to", &upstream])?;
                println!("✓ `{branch}` suit maintenant `{upstream}`");
                sync::report(&git, &branch, &upstream)?;
            }
            Ok(())
        }
    }
}

/// Premier push vers un repo distant vide.
/// Sans historique : commit initial de tout le dossier. Sinon : commit des fichiers ajoutés par ogit.
fn publish(git: &Git, dir: &Path, name: &str, added: &[&str]) -> Result<()> {
    if !git.has_commits() {
        let empty = fs::read_dir(dir)?
            .filter_map(Result::ok)
            .all(|e| e.file_name() == ".git");
        if empty {
            fs::write(dir.join("README.md"), format!("# {name}\n"))?;
        }
        git.output(&["add", "-A"])?;
        let files = git.output(&["diff", "--cached", "--name-only"])?;
        let files: Vec<&str> = files.lines().collect();
        if files.is_empty() {
            bail!("rien à commiter (tout est ignoré par .gitignore ?)");
        }
        git.output(&["commit", "-m", "Initial commit"])?;
        println!("✓ Commit initial ({} fichier{})", files.len(), if files.len() > 1 { "s" } else { "" });
        for f in files.iter().take(10) {
            println!("    {f}");
        }
        if files.len() > 10 {
            println!("    … et {} autres", files.len() - 10);
        }
    } else if !added.is_empty() {
        let mut args = vec!["add", "--"];
        args.extend_from_slice(added);
        git.output(&args)?;
        let message = format!("Ajout de {}", added.join(" et "));
        // Avec des chemins, `git commit` ne prend que ces fichiers (pas le reste de l'index).
        let mut args = vec!["commit", "-m", &message, "--"];
        args.extend_from_slice(added);
        git.output(&args)?;
        println!("✓ Commit « {message} »");
    }
    push_upstream(git)
}

fn push_upstream(git: &Git) -> Result<()> {
    git.run(&["push", "-u", "origin", "HEAD"])?;
    println!("✓ Poussé, la branche suit maintenant origin");
    Ok(())
}

/// État d'un dossier lié, vérifié avant de le délier.
struct Linked {
    url: String,
    branch: String,
    /// Fichiers suivis (hors sous-modules), relatifs au dossier.
    tracked: Vec<String>,
}

/// Vérifie qu'on peut délier `dir` sans rien perdre : tout est commité et poussé sur origin.
fn inspect_linked(dir: &Path) -> Result<Linked> {
    let git = Git::new(dir);
    if !git.is_repo_root() {
        bail!("{} n'est pas la racine d'un dépôt git", dir.display());
    }
    let url = git.remote_url("origin").context("ce dépôt n'a pas de remote `origin`")?;
    git.output(&["fetch", "--quiet", "origin"])
        .context("impossible de joindre origin pour vérifier que tout est poussé")?;

    let dirty = git.output(&["status", "--porcelain", "--untracked-files=no"])?;
    if !dirty.is_empty() {
        bail!("modifications non commitées :\n{dirty}\n  commite et pousse (ou annule) d'abord. Rien n'a été supprimé.");
    }
    if git.has_commits() {
        let unpushed = git.output(&["rev-list", "--count", "--branches", "--not", "--remotes=origin"])?;
        if unpushed != "0" {
            bail!("{unpushed} commit(s) local(aux) absents de origin : pousse-les d'abord. Rien n'a été supprimé.");
        }
    }
    if !git.output(&["stash", "list"])?.is_empty() {
        bail!("ce dépôt a des stashs (git stash list) qui seraient perdus. Rien n'a été supprimé.");
    }
    let worktrees = git.output(&["worktree", "list", "--porcelain"])?;
    if worktrees.lines().filter(|l| l.starts_with("worktree ")).count() > 1 {
        bail!("ce dépôt a d'autres worktrees (git worktree list). Rien n'a été supprimé.");
    }

    let listing = git.output(&["ls-files", "-s", "-z"])?;
    let tracked = listing
        .split('\0')
        .filter_map(|entry| entry.split_once('\t'))
        // 160000 = sous-module / dépôt imbriqué : on n'y touche jamais.
        .filter(|(meta, _)| !meta.starts_with("160000"))
        .map(|(_, path)| path.to_owned())
        .collect();

    let branch = git
        .try_output(&["rev-parse", "--abbrev-ref", "origin/HEAD"])
        .or_else(|| git.try_output(&["rev-parse", "--abbrev-ref", "@{u}"]))
        .and_then(|b| b.strip_prefix("origin/").map(str::to_owned))
        .or_else(|| git.current_branch())
        .unwrap_or_else(|| "main".into());

    Ok(Linked { url, branch, tracked })
}

/// Affiche ce qui va être supprimé et demande confirmation.
fn confirm_unlink(dir: &Path, linked: &Linked, keep_files: bool, yes: bool) -> Result<()> {
    let shown = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    println!("Délier {} (origin → {})", shown.display(), linked.url);
    println!("  • suppression de .git");
    if !keep_files && !linked.tracked.is_empty() {
        println!(
            "  • suppression des {} fichier(s) suivi(s), identiques à ceux du distant :",
            linked.tracked.len()
        );
        for f in linked.tracked.iter().take(10) {
            println!("      {f}");
        }
        if linked.tracked.len() > 10 {
            println!("      … et {} autres", linked.tracked.len() - 10);
        }
    }
    println!("  • les fichiers non suivis ne sont pas touchés, le repo distant non plus");
    if yes {
        return Ok(());
    }
    if !tui::interactive() {
        bail!("confirmation requise : relance avec -y");
    }
    if !tui::confirm("Continuer ?", false)? {
        bail!("annulé");
    }
    Ok(())
}

fn remove_link(dir: &Path, linked: &Linked, keep_files: bool) -> Result<()> {
    if !keep_files {
        for rel in &linked.tracked {
            let file = dir.join(rel);
            match fs::remove_file(&file) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("suppression de {}", file.display())),
            }
            // Retire les dossiers devenus vides (sans jamais remonter au-dessus de `dir`).
            let mut parent = file.parent();
            while let Some(d) = parent.filter(|d| *d != dir) {
                if fs::remove_dir(d).is_err() {
                    break;
                }
                parent = d.parent();
            }
        }
    }
    let git_dir = dir.join(".git");
    if git_dir.is_dir() {
        fs::remove_dir_all(&git_dir)?;
    } else {
        fs::remove_file(&git_dir)?;
    }
    Ok(())
}

pub fn unlink(dir: &Path, keep_files: bool, yes: bool) -> Result<()> {
    let linked = inspect_linked(dir)?;
    confirm_unlink(dir, &linked, keep_files, yes)?;
    remove_link(dir, &linked, keep_files)?;
    println!("✓ {} délié", dir.display());
    Ok(())
}

pub fn relink(from: &Path, to: &Path, keep_files: bool, yes: bool) -> Result<()> {
    let (Ok(a), b) = (from.canonicalize(), to.canonicalize()) else {
        bail!("dossier introuvable : {}", from.display());
    };
    if b.is_ok_and(|b| a == b) {
        bail!("l'ancien et le nouveau dossier sont identiques");
    }
    ensure_no_origin(to)?;
    let linked = inspect_linked(from)?;
    confirm_unlink(from, &linked, keep_files, yes)?;
    remove_link(from, &linked, keep_files)?;
    println!("✓ {} délié", from.display());

    guard_dir(to, yes)?;
    let name = linked
        .url
        .trim_end_matches(".git")
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("repo")
        .to_owned();
    let target = LinkTarget { url: linked.url, default_branch: linked.branch, name };
    link_dir(&target, to, false, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_template_case_insensitively() {
        let t: Vec<String> = ["Rust", "Node", "Python"].map(String::from).to_vec();
        assert_eq!(resolve_template(&t, "rust").unwrap(), "Rust");
        assert_eq!(resolve_template(&t, "NODE").unwrap(), "Node");
        let err = resolve_template(&t, "pyth").unwrap_err().to_string();
        assert!(err.contains("Python"), "{err}");
        assert!(resolve_template(&t, "zig").is_err());
    }

    #[test]
    fn detects_rust_project() {
        assert_eq!(detect_template(Path::new(env!("CARGO_MANIFEST_DIR"))), Some("Rust"));
    }
}
