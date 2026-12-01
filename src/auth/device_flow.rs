//! OAuth 2.0 Device Authorization Grant (RFC 8628), générique.

use std::{
    fmt, thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use reqwest::{blocking::Client, header::ACCEPT};
use serde::{Deserialize, de::DeserializeOwned};

pub struct DeviceFlow<'a> {
    pub device_code_url: String,
    pub token_url: String,
    pub client_id: &'a str,
    pub scopes: &'a [&'a str],
}

#[derive(Deserialize)]
struct CodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
}

#[derive(Debug, Deserialize)]
struct OAuthError {
    error: String,
    error_description: Option<String>,
    interval: Option<u64>,
}

impl fmt::Display for OAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.error_description {
            Some(d) => write!(f, "{} ({})", d, self.error),
            None => write!(f, "{}", self.error),
        }
    }
}

/// POST un formulaire et renvoie soit la réponse attendue, soit l'erreur OAuth.
fn post<T: DeserializeOwned>(
    http: &Client,
    url: &str,
    form: &[(&str, &str)],
) -> Result<std::result::Result<T, OAuthError>> {
    let body: serde_json::Value = http
        .post(url)
        .header(ACCEPT, "application/json")
        .form(form)
        .send()
        .with_context(|| format!("requête vers {url}"))?
        .json()
        .context("réponse OAuth illisible")?;
    if body.get("error").is_some() {
        return Ok(Err(serde_json::from_value(body)?));
    }
    Ok(Ok(serde_json::from_value(body).context("réponse OAuth inattendue")?))
}

/// Déroule le device flow et renvoie l'access token.
pub fn run(http: &Client, flow: &DeviceFlow) -> Result<String> {
    let scope = flow.scopes.join(" ");
    let code: CodeResponse = match post(
        http,
        &flow.device_code_url,
        &[("client_id", flow.client_id), ("scope", &scope)],
    )? {
        Ok(c) => c,
        Err(e) if e.error == "device_flow_disabled" => {
            bail!("le Device Flow n'est pas activé sur l'OAuth App (coche « Enable Device Flow »)")
        }
        Err(e) => bail!("demande de code refusée : {e}"),
    };

    eprintln!();
    eprintln!("  Ouvre {} et entre le code :", code.verification_uri);
    eprintln!();
    eprintln!("      {}", code.user_code);
    eprintln!();
    if webbrowser::open(&code.verification_uri).is_ok() {
        eprintln!("  (navigateur ouvert)");
    }
    eprintln!("  En attente de l'autorisation…");

    let mut interval = code.interval.unwrap_or(5);
    let deadline = Instant::now() + Duration::from_secs(code.expires_in);
    loop {
        thread::sleep(Duration::from_secs(interval));
        if Instant::now() >= deadline {
            bail!("le code a expiré, relance la commande");
        }
        let res = post::<TokenResponse>(
            http,
            &flow.token_url,
            &[
                ("client_id", flow.client_id),
                ("device_code", &code.device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        match res {
            Ok(t) => return Ok(t.access_token),
            Err(e) => match e.error.as_str() {
                "authorization_pending" => {}
                "slow_down" => interval = e.interval.unwrap_or(interval + 5),
                "expired_token" => bail!("le code a expiré, relance la commande"),
                "access_denied" => bail!("autorisation refusée"),
                _ => bail!("échec de l'authentification : {e}"),
            },
        }
    }
}
