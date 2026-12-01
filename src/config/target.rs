use anyhow::{Context, Result, bail};

use super::Config;

/// Une cible `endpoint[:username]`.
///
/// Formes acceptées :
/// - `github`, `github:username`
/// - `git@github.com`, `git@github.com:username`
/// - `https://github.com`, `https://github.com/username`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub endpoint: String,
    pub username: Option<String>,
}

impl Target {
    pub fn parse(input: &str, cfg: &Config) -> Result<Self> {
        let input = input.trim();
        let (endpoint, user) = if input.contains("://") {
            let url = reqwest::Url::parse(input).with_context(|| format!("URL invalide : {input}"))?;
            let host = url.host_str().context("URL sans hôte")?;
            let user = url.path_segments().and_then(|mut s| s.next()).map(str::to_owned);
            (by_host(cfg, host)?, user)
        } else if let Some((_, rest)) = input.split_once('@') {
            let (host, user) = match rest.split_once(':') {
                Some((h, u)) => (h, Some(u.to_owned())),
                None => (rest, None),
            };
            (by_host(cfg, host)?, user)
        } else {
            let (name, user) = match input.split_once(':') {
                Some((n, u)) => (n, Some(u.to_owned())),
                None => (input, None),
            };
            cfg.endpoint(name)?;
            (name.to_owned(), user)
        };

        let username = user
            .map(|u| u.split('/').next().unwrap_or_default().trim_end_matches(".git").to_owned())
            .filter(|u| !u.is_empty());
        Ok(Self { endpoint, username })
    }
}

fn by_host(cfg: &Config, host: &str) -> Result<String> {
    match cfg.endpoint_by_host(host) {
        Some(name) => Ok(name.to_owned()),
        None => bail!("aucun endpoint configuré pour l'hôte `{host}` (voir `ogit endpoint add`)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        let mut c = Config::default();
        c.endpoints.insert("github".into(), super::super::Endpoint::github());
        c
    }

    fn t(e: &str, u: Option<&str>) -> Target {
        Target { endpoint: e.into(), username: u.map(Into::into) }
    }

    #[test]
    fn parses_all_forms() {
        let c = cfg();
        assert_eq!(Target::parse("github", &c).unwrap(), t("github", None));
        assert_eq!(Target::parse("github:zyks", &c).unwrap(), t("github", Some("zyks")));
        assert_eq!(Target::parse("git@github.com", &c).unwrap(), t("github", None));
        assert_eq!(Target::parse("git@github.com:zyks", &c).unwrap(), t("github", Some("zyks")));
        assert_eq!(Target::parse("git@github.com:zyks/repo.git", &c).unwrap(), t("github", Some("zyks")));
        assert_eq!(Target::parse("https://github.com/zyks", &c).unwrap(), t("github", Some("zyks")));
        assert_eq!(Target::parse("https://github.com", &c).unwrap(), t("github", None));
        assert!(Target::parse("nope:zyks", &c).is_err());
        assert!(Target::parse("git@gitlab.com:zyks", &c).is_err());
    }
}
