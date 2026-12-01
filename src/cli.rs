use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::config::ForgeKind;

#[derive(Parser)]
#[command(name = "ogit", version, about = "Git, en plus simple.")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Gérer les comptes liés (login, logout, clé SSH…)
    #[command(subcommand)]
    Account(AccountCmd),
    /// Gérer les endpoints (GitHub, instance auto-hébergée…)
    #[command(subcommand)]
    Endpoint(EndpointCmd),
    /// Créer un repo distant, et le lier à un dossier local avec --link
    Create {
        /// Dossier local (le nom du repo en est déduit)
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Compte cible : `github`, `github:username`…
        #[arg(long, default_value = "github")]
        on: String,
        /// Nom du repo (défaut : nom du dossier)
        #[arg(long)]
        name: Option<String>,
        /// Créer le repo dans une organisation
        #[arg(long)]
        org: Option<String>,
        /// Description du repo
        #[arg(short, long)]
        description: Option<String>,
        /// Repo public
        #[arg(long, conflicts_with = "private")]
        public: bool,
        /// Repo privé (par défaut)
        #[arg(long)]
        private: bool,
        /// Modèle de .gitignore GitHub (ex. Rust, Node, Python)
        #[arg(long)]
        gitignore: Option<String>,
        /// Ajouter un README.md
        #[arg(long)]
        readme: bool,
        /// Initialiser le dossier, ajouter `origin` et pousser
        #[arg(long)]
        link: bool,
        /// Ne rien demander : utiliser les options et les valeurs par défaut
        #[arg(short, long)]
        yes: bool,
    },
    /// Lier un dossier local à un repo distant existant
    Link {
        /// Repo distant : `nom` (sur ton compte) ou `owner/nom`
        repo: String,
        /// Dossier local
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Compte cible : `github`, `github:username`…
        #[arg(long, default_value = "github")]
        on: String,
        /// Ne rien demander
        #[arg(short, long)]
        yes: bool,
    },
    /// Défaire le lien d'un dossier (supprime .git et les fichiers suivis, s'ils sont sur le distant)
    Unlink {
        /// Dossier à délier
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Ne supprimer que .git, garder les fichiers
        #[arg(long)]
        keep_files: bool,
        /// Ne rien demander
        #[arg(short, long)]
        yes: bool,
    },
    /// Déplacer le lien vers un autre dossier (unlink de l'ancien + link du nouveau)
    Relink {
        /// Nouveau dossier à lier
        dir: PathBuf,
        /// Ancien dossier lié par erreur
        #[arg(long, default_value = ".")]
        from: PathBuf,
        /// Garder les fichiers dans l'ancien dossier (ne supprimer que .git)
        #[arg(long)]
        keep_files: bool,
        /// Ne rien demander
        #[arg(short, long)]
        yes: bool,
    },
    /// Vérifier si la branche courante est à jour avec le distant
    Check {
        /// Ne pas faire de `git fetch` avant de comparer
        #[arg(long)]
        no_fetch: bool,
    },
    /// Récupérer les commits distants (pull --rebase --autostash)
    Sync,
    /// Gérer les hooks git globaux d'ogit (protection du push)
    #[command(subcommand)]
    Hooks(HooksCmd),
    /// Point d'entrée interne appelé par les hooks git
    #[command(name = "__hook", hide = true)]
    Hook {
        name: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum AccountCmd {
    /// Se connecter à un endpoint via OAuth (device flow)
    Login {
        /// Endpoint cible : `github`, `git@github.com`, `https://github.com`…
        #[arg(default_value = "github")]
        endpoint: String,
    },
    /// Supprimer un compte lié et son token local
    Logout {
        /// Compte cible : `github:username` (ou `github` pour le compte par défaut)
        target: String,
    },
    /// Lister les comptes liés
    List,
    /// Définir le compte par défaut d'un endpoint
    Default {
        /// Compte cible : `github:username`
        target: String,
    },
    /// Lier une clé SSH au compte (clé existante détectée, ou nouvelle clé)
    Ssh {
        /// Compte cible : `github`, `github:username`…
        #[arg(default_value = "github")]
        target: String,
        /// Utiliser cette clé (privée ou .pub) ; elle est envoyée si besoin
        #[arg(long)]
        key: Option<PathBuf>,
        /// Générer une nouvelle clé dédiée même si une clé est déjà liée
        #[arg(long, conflicts_with = "key")]
        new: bool,
    },
}

#[derive(Subcommand)]
pub enum EndpointCmd {
    /// Ajouter un endpoint
    Add {
        /// Nom court utilisé dans les cibles (ex. `home` → `home:username`)
        name: String,
        /// Type de forge
        #[arg(long, value_enum)]
        kind: ForgeKind,
        /// URL de base de l'API (ex. https://git.maison.lan/api/v1)
        #[arg(long)]
        api: String,
        /// URL de l'interface web (ex. https://git.maison.lan)
        #[arg(long)]
        web: String,
        /// Hôte SSH (ex. git.maison.lan)
        #[arg(long)]
        ssh_host: String,
        /// Port SSH s'il n'est pas 22
        #[arg(long)]
        ssh_port: Option<u16>,
        /// Client ID OAuth de l'application enregistrée sur cette forge
        #[arg(long)]
        client_id: Option<String>,
    },
    /// Lister les endpoints
    List,
    /// Supprimer un endpoint
    Remove { name: String },
}

#[derive(Subcommand)]
pub enum HooksCmd {
    /// Installer les hooks globaux (core.hooksPath)
    Install,
    /// Désinstaller les hooks globaux
    Uninstall,
    /// Afficher l'état des hooks
    Status,
}
