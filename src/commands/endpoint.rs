use anyhow::{Result, bail};

use crate::{
    cli::EndpointCmd,
    config::{Config, Endpoint, GITHUB_ENDPOINT},
};

pub fn run(cmd: EndpointCmd) -> Result<()> {
    let mut cfg = Config::load()?;
    match cmd {
        EndpointCmd::Add { name, kind, api, web, ssh_host, ssh_port, client_id } => {
            if name.is_empty() || name.contains([':', '@', '/']) {
                bail!("nom d'endpoint invalide : `{name}` (pas de `:`, `@` ni `/`)");
            }
            if cfg.endpoints.contains_key(&name) {
                bail!("l'endpoint `{name}` existe déjà");
            }
            let ep = Endpoint {
                kind,
                api: api.trim_end_matches('/').to_owned(),
                web: web.trim_end_matches('/').to_owned(),
                ssh_host,
                ssh_port,
                client_id,
            };
            cfg.endpoints.insert(name.clone(), ep);
            cfg.save()?;
            println!("✓ Endpoint `{name}` ajouté");
        }
        EndpointCmd::List => {
            for (name, ep) in &cfg.endpoints {
                println!("{name:<12} {:<8} {}  (ssh: {})", format!("{:?}", ep.kind).to_lowercase(), ep.web, ep.ssh_host);
            }
        }
        EndpointCmd::Remove { name } => {
            if name == GITHUB_ENDPOINT {
                bail!("l'endpoint `github` est intégré et ne peut pas être supprimé");
            }
            cfg.endpoint(&name)?;
            if cfg.accounts.iter().any(|a| a.endpoint == name) {
                bail!("des comptes sont encore liés à `{name}` : fais `ogit account logout {name}:<user>` d'abord");
            }
            cfg.endpoints.remove(&name);
            cfg.save()?;
            println!("✓ Endpoint `{name}` supprimé");
        }
    }
    Ok(())
}
