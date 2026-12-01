//! Petites invites interactives (texte, oui/non, liste filtrable).

use std::io::{self, IsTerminal};

use anyhow::{Result, bail};
use inquire::{Confirm, InquireError, Select, Text};

/// stdin et stdout sont-ils un terminal ?
pub fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

fn map<T>(r: Result<T, InquireError>) -> Result<T> {
    match r {
        Ok(v) => Ok(v),
        Err(InquireError::OperationCanceled | InquireError::OperationInterrupted) => bail!("annulé"),
        Err(InquireError::NotTTY) => bail!("choix interactif impossible hors terminal"),
        Err(e) => Err(e.into()),
    }
}

/// Saisie de texte ; `default` est renvoyé si l'utilisateur valide à vide.
pub fn text(message: &str, default: Option<&str>, help: Option<&str>) -> Result<String> {
    let mut t = Text::new(message);
    if let Some(d) = default {
        t = t.with_default(d);
    }
    if let Some(h) = help {
        t = t.with_help_message(h);
    }
    Ok(map(t.prompt())?.trim().to_owned())
}

pub fn confirm(message: &str, default: bool) -> Result<bool> {
    let parser = &|s: &str| match s.trim().to_lowercase().as_str() {
        "o" | "oui" | "y" | "yes" => Ok(true),
        "n" | "non" | "no" => Ok(false),
        _ => Err(()),
    };
    let fmt = &|b: bool| if b { "oui".to_owned() } else { "non".to_owned() };
    let default_fmt = &|b: bool| if b { "O/n".to_owned() } else { "o/N".to_owned() };
    map(Confirm::new(message)
        .with_default(default)
        .with_parser(parser)
        .with_formatter(fmt)
        .with_default_value_formatter(default_fmt)
        .with_error_message("Réponds par o (oui) ou n (non)")
        .prompt())
}

/// Liste avec flèches + filtre par saisie ; renvoie l'index choisi.
pub fn select(message: &str, options: &[String], start: usize, help: Option<&str>) -> Result<usize> {
    let filter = options.len() > 5;
    let default_help = if filter {
        "↑↓ pour naviguer, tape pour filtrer, Entrée pour valider"
    } else {
        "↑↓ pour naviguer, Entrée pour valider"
    };
    let mut s = Select::new(message, options.to_vec())
        .with_starting_cursor(start.min(options.len().saturating_sub(1)))
        .with_page_size(10)
        .with_help_message(help.unwrap_or(default_help));
    if !filter {
        s = s.without_filtering();
    }
    Ok(map(s.raw_prompt())?.index)
}
