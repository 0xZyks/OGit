use anyhow::{Context, Result, bail};
use reqwest::{
    Method,
    blocking::{Client, RequestBuilder, Response},
};
use serde::Deserialize;
use serde_json::json;

use super::{Forge, NewRepo, Repo, SshKey, User};
use crate::{
    auth::device_flow::{self, DeviceFlow},
    config::Endpoint,
};

/// `repo` : créer/gérer les repos · `admin:public_key` : gérer les clés SSH · `read:user` : profil.
const SCOPES: &[&str] = &["repo", "admin:public_key", "read:user"];

pub struct GitHub {
    api: String,
    web: String,
    client_id: Option<String>,
    http: Client,
}

impl GitHub {
    pub fn new(ep: &Endpoint, http: Client) -> Self {
        Self {
            api: ep.api.trim_end_matches('/').to_owned(),
            web: ep.web.trim_end_matches('/').to_owned(),
            client_id: ep.client_id().map(str::to_owned),
            http,
        }
    }

    fn req(&self, method: Method, path: &str, token: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.api))
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
    }
}

#[derive(Deserialize)]
struct ApiError {
    message: String,
    #[serde(default)]
    errors: Vec<serde_json::Value>,
}

/// Envoie la requête et transforme une réponse non-2xx en erreur lisible.
fn send(req: RequestBuilder) -> Result<Response> {
    let resp = req.send().context("requête vers l'API GitHub")?;
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let msg = match resp.json::<ApiError>() {
        Ok(e) => {
            let details: Vec<String> = e
                .errors
                .iter()
                .filter_map(|d| d.get("message").and_then(|m| m.as_str()).map(str::to_owned))
                .collect();
            if details.is_empty() { e.message } else { format!("{} ({})", e.message, details.join(", ")) }
        }
        Err(_) => status.to_string(),
    };
    bail!("GitHub a répondu {} : {msg}", status.as_u16())
}

#[derive(Deserialize)]
struct GhRepo {
    full_name: String,
    html_url: String,
    default_branch: Option<String>,
    private: bool,
}

impl From<GhRepo> for Repo {
    fn from(r: GhRepo) -> Self {
        Repo {
            full_name: r.full_name,
            html_url: r.html_url,
            default_branch: r.default_branch,
            private: r.private,
        }
    }
}

impl Forge for GitHub {
    fn login(&self) -> Result<String> {
        let client_id = self.client_id.as_deref().context(
            "aucun client_id OAuth pour cet endpoint (ajoute `client_id` dans la config de l'endpoint)",
        )?;
        device_flow::run(
            &self.http,
            &DeviceFlow {
                device_code_url: format!("{}/login/device/code", self.web),
                token_url: format!("{}/login/oauth/access_token", self.web),
                client_id,
                scopes: SCOPES,
            },
        )
    }

    fn current_user(&self, token: &str) -> Result<User> {
        #[derive(Deserialize)]
        struct GhUser {
            login: String,
            name: Option<String>,
        }
        let u: GhUser = send(self.req(Method::GET, "/user", token))?.json()?;
        Ok(User { login: u.login, name: u.name })
    }

    fn ssh_keys(&self, token: &str) -> Result<Vec<SshKey>> {
        #[derive(Deserialize)]
        struct GhKey {
            key: String,
        }
        let keys: Vec<GhKey> =
            send(self.req(Method::GET, "/user/keys?per_page=100", token))?.json()?;
        Ok(keys.into_iter().map(|k| SshKey { key: k.key }).collect())
    }

    fn add_ssh_key(&self, token: &str, title: &str, key: &str) -> Result<()> {
        send(
            self.req(Method::POST, "/user/keys", token)
                .json(&json!({ "title": title, "key": key })),
        )?;
        Ok(())
    }

    fn create_repo(&self, token: &str, repo: &NewRepo) -> Result<Repo> {
        let path = match repo.org {
            Some(org) => format!("/orgs/{org}/repos"),
            None => "/user/repos".to_owned(),
        };
        let mut body = json!({
            "name": repo.name,
            "private": repo.private,
            "auto_init": repo.auto_init,
        });
        if let Some(d) = repo.description {
            body["description"] = json!(d);
        }
        if let Some(t) = repo.gitignore_template {
            body["gitignore_template"] = json!(t);
        }
        let r: GhRepo = send(self.req(Method::POST, &path, token).json(&body))?.json()?;
        Ok(r.into())
    }

    fn get_repo(&self, token: &str, full_name: &str) -> Result<Repo> {
        let r: GhRepo = send(self.req(Method::GET, &format!("/repos/{full_name}"), token))
            .with_context(|| format!("repo `{full_name}` introuvable ou inaccessible"))?
            .json()?;
        Ok(r.into())
    }

    fn gitignore_templates(&self, token: &str) -> Result<Vec<String>> {
        Ok(send(self.req(Method::GET, "/gitignore/templates", token))?.json()?)
    }

    fn gitignore_template(&self, token: &str, name: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Template {
            source: String,
        }
        let t: Template =
            send(self.req(Method::GET, &format!("/gitignore/templates/{name}"), token))?.json()?;
        Ok(t.source)
    }
}
