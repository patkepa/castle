//! Read-only discovery for a computer running Castle Server and Tailscale.
//! Changing Serve listeners, tailnet policy or VPN state is always explicit.
use super::*;
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
use std::process::Command;

fn private_endpoint(config: &Value) -> Result<String> {
    let mut found = None;
    for (authority, web) in config["Web"].as_object().into_iter().flatten() {
        let Some((host, port)) = authority.rsplit_once(':') else {
            continue;
        };
        let proxy = web["Handlers"]["/"]["Proxy"]
            .as_str()
            .unwrap_or("")
            .trim_end_matches('/');
        if !matches!(proxy, "http://127.0.0.1:8941" | "http://localhost:8941")
            || config["TCP"][port]["HTTPS"] != true
        {
            continue;
        }
        ensure!(
            config["AllowFunnel"][authority] != true,
            "This Castle route uses public Tailscale Funnel. Configure a private Serve route first."
        );
        ensure!(
            web["Handlers"]
                .as_object()
                .is_some_and(|handlers| handlers.len() == 1),
            "Use a dedicated Tailscale Serve port for Castle."
        );
        let url = url::Url::parse(&format!("https://{authority}"))?;
        ensure!(
            url.host_str() == Some(host)
                && host.ends_with(".ts.net")
                && port.parse::<u16>().is_ok_and(|value| value != 0),
            "Check the Tailscale Serve hostname and port."
        );
        ensure!(
            found.is_none(),
            "Multiple Castle routes found. Enter the HTTPS address you want to use."
        );
        found = Some(url.origin().ascii_serialization());
    }
    found.context("No private Castle route found. On the server, check that port 8443 is free, then run tailscale serve --bg --https=8443 http://127.0.0.1:8941")
}

fn discover() -> Result<String> {
    let mut cli = "tailscale";
    if cfg!(target_os = "macos")
        && std::path::Path::new("/Applications/Tailscale.app/Contents/MacOS/Tailscale").is_file()
    {
        cli = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
    }
    let status = Command::new(cli)
        .args(["serve", "status", "--json"])
        .output()
        .context(
            "Install Tailscale on the computer hosting Castle Server or enter its HTTPS address.",
        )?;
    ensure!(
        status.status.success(),
        "Connect Tailscale on this computer and try again."
    );
    private_endpoint(
        &serde_json::from_slice(&status.stdout)
            .context("Could not read Tailscale Serve settings.")?,
    )
}

impl CastleApp {
    pub(super) fn tailscale_button(&self, panel: &CloudPanel, cx: &mut Context<Self>) -> Button {
        Button::new("cloud-tailscale").label("Find Tailscale server on this computer")
            .disabled(panel.busy).on_click(cx.listener(|app, _, _, cx| {
                let Some(panel) = &mut app.cloud else { return };
                panel.busy = true;
                panel.message = "Checking Tailscale Serve…".into();
                let bg = cx.background_executor().clone();
                panel.job = Some(cx.spawn(async move |this, cx| {
                    let result = bg.spawn(async { discover() }).await;
                    let _ = this.update(cx, |app, cx| {
                        let Some(panel) = &mut app.cloud else { return };
                        panel.busy = false;
                        match result {
                            Ok(endpoint) => {
                                // Do not carry a ticket across a server change.
                                panel.ticket.update(cx, |input, cx| input.clear(cx));
                                panel.endpoint.update(cx, |input, cx| input.set_text(endpoint, cx));
                                panel.message = "Address found. Check it and enter a ticket for your first sign-in.".into();
                            }
                            Err(e) => panel.message = e.to_string(),
                        }
                        cx.notify();
                    });
                }));
                cx.notify();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_dedicated_private_https_proxy_to_castle_is_suggested() {
        let address = "pc.tail123.ts.net:8443";
        let config = json!({
            "TCP": {"8443":{"HTTPS":true}},
            "Web": {address:{"Handlers":{"/":{"Proxy":"http://127.0.0.1:8941/"}}}}
        });
        assert_eq!(
            private_endpoint(&config).unwrap(),
            format!("https://{address}")
        );
        let mut public = config.clone();
        public["AllowFunnel"] = json!({address:true});
        assert!(private_endpoint(&public).is_err());
        let mut shared = config.clone();
        shared["Web"][address]["Handlers"]["/v1"] = json!({"Proxy":"http://127.0.0.1:9999"});
        assert!(private_endpoint(&shared).is_err());
        let mut other = config.clone();
        other["Web"][address]["Handlers"]["/"]["Proxy"] = json!("http://127.0.0.1:89410");
        assert!(private_endpoint(&other).is_err());
        let mut plain = config;
        plain["TCP"]["8443"]["HTTPS"] = json!(false);
        assert!(private_endpoint(&plain).is_err());
        assert!(private_endpoint(&json!({})).is_err());
    }
}
