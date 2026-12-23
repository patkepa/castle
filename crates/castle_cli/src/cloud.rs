use anyhow::{Context, Result, bail, ensure};
use castle_project::{CloudClient, CloudRequest, Project};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Connect {
        endpoint: String,
        ticket: Option<String>,
    },
    Open {
        endpoint: String,
        project: String,
    },
    Invite {
        endpoint: String,
        project: String,
        role: String,
    },
    Accept {
        endpoint: String,
        ticket: String,
    },
    Conflicts {
        endpoint: String,
        #[serde(default)]
        after: i64,
        project: String,
    },
    Resolve {
        endpoint: String,
        project: String,
        conflict: String,
        head: String,
        operation: String,
        use_incoming: bool,
        rename_to: Option<String>,
    },
    RemoveMember {
        endpoint: String,
        project: String,
        account: String,
    },
    Devices {
        endpoint: String,
    },
    Revoke {
        endpoint: String,
        device: String,
    },
    History {
        endpoint: String,
        project: String,
        before: Option<i64>,
    },
}
pub(super) fn run() -> Result<()> {
    let mut input = Vec::new();
    std::io::stdin().take(16385).read_to_end(&mut input)?;
    ensure!(input.len() <= 16384, "Cloud request too large");
    let result = match serde_json::from_slice::<Command>(&input)? {
        Command::Connect { endpoint, ticket } => {
            let client = match ticket.filter(|s| !s.is_empty()) {
                Some(t) => CloudClient::sign_in(&endpoint, t, "Castle Desktop".into())?,
                None => CloudClient::saved(&endpoint)?,
            };
            json!(client.projects()?)
        }
        Command::Open { endpoint, project } => {
            let client = CloudClient::saved(&endpoint)?;
            ensure!(
                client.projects()?.iter().any(|p| p.id == project),
                "Project access denied"
            );
            let path = client.replica_path(&project)?;
            if !path.try_exists()? {
                Project::download(&client, &project, &path)?;
            }
            json!(path.to_str().context("Invalid project path")?)
        }
        cmd => {
            let (endpoint, request) = match cmd {
                Command::Conflicts {
                    endpoint,
                    project,
                    after,
                } => (
                    endpoint,
                    CloudRequest::Conflicts {
                        project,
                        after,
                        revisions_only: false,
                    },
                ),
                Command::Resolve {
                    endpoint,
                    project,
                    conflict,
                    head,
                    operation,
                    use_incoming,
                    rename_to,
                } => (
                    endpoint,
                    CloudRequest::Resolve {
                        project,
                        conflict,
                        head,
                        operation,
                        use_incoming,
                        rename_to,
                    },
                ),
                Command::RemoveMember {
                    endpoint,
                    project,
                    account,
                } => (endpoint, CloudRequest::RemoveMember { project, account }),
                Command::Invite {
                    endpoint,
                    project,
                    role,
                } => (endpoint, CloudRequest::Invite { project, role }),
                Command::Accept { endpoint, ticket } => (endpoint, CloudRequest::Accept { ticket }),
                Command::Devices { endpoint } => (endpoint, CloudRequest::Devices),
                Command::Revoke { endpoint, device } => (endpoint, CloudRequest::Revoke { device }),
                Command::History {
                    endpoint,
                    project,
                    before,
                } => (endpoint, CloudRequest::History { project, before }),
                _ => bail!("Invalid cloud action"),
            };
            CloudClient::saved(&endpoint)?.call::<Value>(&request)?
        }
    };
    println!("{}", serde_json::to_string(&result)?);
    Ok(())
}
