//! A QR code identifies an expiring request. Only the signed-in device that
//! created it can grant access. No keychain material crosses the URL handler.
use super::{Client, Request, valid_id};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

pub const PAIRING_SECONDS: u64 = 300;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingLink {
    endpoint: String,
    id: String,
}

impl PairingLink {
    fn validate_endpoint(endpoint: &str) -> Result<()> {
        if endpoint.starts_with("iroh://") {
            super::peer::parse(endpoint)?;
            return Ok(());
        }
        let url = Url::parse(endpoint)?;
        let remote_host = match url.host() {
            Some(Host::Domain(name)) => {
                let name = name.trim_end_matches('.');
                !name.is_empty() && name != "localhost" && !name.ends_with(".localhost")
            }
            Some(Host::Ipv4(ip)) => !ip.is_loopback() && !ip.is_unspecified(),
            Some(Host::Ipv6(ip)) => {
                !ip.is_loopback() && !ip.is_unspecified() && ip.to_ipv4_mapped().is_none()
            }
            None => false,
        };
        ensure!(
            remote_host
                && url.scheme() == "https"
                && url.port() != Some(0)
                && url.origin().ascii_serialization() == endpoint
                && endpoint.len() <= 300,
            "Pairing needs an HTTPS server address reachable from both devices. Use the full Tailscale Serve address."
        );
        Ok(())
    }

    pub fn new(endpoint: &str, id: String) -> Result<Self> {
        Self::validate_endpoint(endpoint)?;
        ensure!(valid_id(&id, 32), "Invalid Castle pairing ID");
        Ok(Self {
            endpoint: endpoint.into(),
            id,
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn url(&self) -> String {
        let server = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("server", &self.endpoint)
            .finish();
        format!("castle://pair/v1/{}?{server}", self.id)
    }

    pub fn parse(raw: &str) -> Option<Self> {
        if raw.len() > 1024 {
            return None;
        }
        let url = Url::parse(raw).ok()?;
        let id = url.path().strip_prefix("/v1/")?;
        let (_, endpoint) = url.query_pairs().next()?;
        let link = Self::new(&endpoint, id.into()).ok()?;
        // Reject extra fields, credentials, fragments and ambiguous spellings.
        (raw == link.url()).then_some(link)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PairingStatus {
    Waiting,
    Confirm { device: String, code: String },
    Paired,
}

impl Client {
    /// Reuse a working sign-in. Only replace missing or revoked sessions.
    pub fn existing(endpoint: &str) -> Result<Option<Self>> {
        match Self::saved(endpoint) {
            Ok(existing) => match existing.projects() {
                Ok(_) => return Ok(Some(existing)),
                Err(e) if super::is_unauthorized(&e) => {}
                Err(e) => return Err(e),
            },
            // Only errSecItemNotFound means the Apple keychain has no entry.
            // A locked keychain or a missing entitlement must stop enrollment.
            #[cfg(target_vendor = "apple")]
            Err(e)
                if !e
                    .downcast_ref::<security_framework::base::Error>()
                    .is_some_and(|s| s.code() == -25300) =>
            {
                return Err(e.context("Unlock this device and check Castle's Keychain access"));
            }
            Err(_) => {}
        }
        Ok(None)
    }

    pub fn start_pairing(&self) -> Result<PairingLink> {
        #[derive(Deserialize)]
        struct Started {
            id: String,
            iroh: Option<String>,
        }
        let local = self.endpoint().starts_with("http://");
        if !local {
            PairingLink::validate_endpoint(self.endpoint())?;
        }
        let session: Started = self.call(&Request::StartPairing)?;
        let endpoint = if local {
            let url = session.iroh.as_deref().context(
                "Start Castle Server with --iroh or use the HTTPS address from Tailscale Serve.",
            )?;
            super::peer::parse(url)?;
            url
        } else {
            self.endpoint()
        };
        PairingLink::new(endpoint, session.id)
    }
}

/// Pending credentials stay in memory, separate from the current sign-in.
/// Repeating the request with the same credential survives a dropped reply.
pub struct PairingDevice {
    client: Client,
    request: Request,
}

impl PairingDevice {
    /// Return None when the existing device credential still works.
    pub fn begin(link: &PairingLink, device: String) -> Result<Option<Self>> {
        // An external link must not silently switch a working account,
        // especially if this endpoint has locally queued edits.
        if Client::existing(link.endpoint())?.is_some() {
            return Ok(None);
        }
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)?;
        let secret = super::digest(&bytes);
        Ok(Some(Self {
            client: Client::new(link.endpoint(), secret)?,
            request: Request::PairDevice {
                id: link.id.clone(),
                device,
            },
        }))
    }

    pub fn cancel(&self, id: String) -> Result<bool> {
        self.client.call(&Request::CancelPairing { id })
    }

    pub fn poll(&self) -> Result<PairingStatus> {
        let status = self.client.call(&self.request)?;
        if status == PairingStatus::Paired {
            self.client
                .save_device()
                .context("Could not save this device's credential")?;
        }
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn only_canonical_server_addresses_can_be_paired() {
        let endpoint = format!("iroh://{}", iroh::SecretKey::generate().public());
        let link = PairingLink::new(&endpoint, ID.into()).unwrap();
        assert_eq!(PairingLink::parse(&link.url()), Some(link));
        for bad in [
            "iroh://",
            "iroh://abc",
            &endpoint.to_uppercase(),
            &format!("{endpoint}/"),
            &format!("{endpoint}?relay=extra"),
        ] {
            assert!(PairingLink::new(bad, ID.into()).is_err());
        }

        for endpoint in [
            "https://pc.tail123.ts.net",
            "https://castle.example:8443",
            "https://[fd00::7]",
        ] {
            let link = PairingLink::new(endpoint, ID.into()).unwrap();
            assert_eq!(PairingLink::parse(&link.url()), Some(link));
        }
        for endpoint in [
            "http://pc.ts.net",
            "http://localhost",
            "https://localhost",
            "https://127.0.0.2",
            "https://[::1]",
            "https://[::ffff:7f00:1]",
            "https://pc.ts.net:0",
            "https://pc.ts.net@evil.example",
            "https://pc.ts.net/../",
            "https://pc.ts.net?extra",
            "https://pc.ts.net#secret",
            "https://pc.ts.net\n",
            "file:///tmp/server",
        ] {
            assert!(
                PairingLink::new(endpoint, ID.into()).is_err(),
                "{endpoint:?}"
            );
        }
        let qr = PairingLink::new("https://pc.tail123.ts.net", ID.into())
            .unwrap()
            .url();
        for bad in [
            qr.replace("pair/", "user@pair/"),
            qr.replace("v1", "v2"),
            qr.replace("server=", "ticket="),
            qr.replace(ID, "short"),
            format!("{qr}#x"),
            format!("{qr}&server=https://malicious.test"),
            format!("{qr}&ticket=secret"),
            format!("{qr}\n"),
        ] {
            assert!(PairingLink::parse(&bad).is_none());
        }
    }
}
