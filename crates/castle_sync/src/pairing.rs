//! A QR code identifies an expiring request. Only the signed-in device that
//! created it can grant access. No keychain material crosses the URL handler.
use super::{Client, Request, valid_id};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use url::Url;

pub const PAIRING_SECONDS: u64 = 300;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingLink {
    endpoint: String,
    id: String,
}

impl PairingLink {
    pub fn new(endpoint: &str, id: String) -> Result<Self> {
        super::peer::parse(endpoint)?;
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
            Err(e) if super::is_unauthorized(&e) => {}
            // A locked keychain or a missing entitlement must stop enrollment.
            Err(e) => {
                return Err(e.context("Unlock this device and check Castle's Keychain access"));
            }
        }
        Ok(None)
    }

    pub fn start_pairing(&self) -> Result<PairingLink> {
        self.start_pairing_for(None)
    }

    /// Keep the QR format unchanged. The host only reveals the project
    /// behind a code to an authenticated device on the same account.
    pub fn start_pairing_for(&self, project: Option<String>) -> Result<PairingLink> {
        #[derive(Deserialize)]
        struct Started {
            id: String,
        }
        let session: Started = if let Some(project) = project {
            ensure!(valid_id(&project, 32), "Invalid project ID");
            match self.call(&Request::StartProjectPairing { project }) {
                // Older hosts reject unknown requests before starting a pairing.
                Err(e) if super::is_rejected(&e) => self.call(&Request::StartPairing)?,
                result => result?,
            }
        } else {
            self.call(&Request::StartPairing)?
        };
        PairingLink::new(self.endpoint(), session.id)
    }

    pub fn pairing_project(&self, id: &str) -> Result<Option<String>> {
        ensure!(valid_id(id, 32), "Invalid Castle pairing ID");
        match self.call(&Request::PairingProject { id: id.into() }) {
            Err(e) if super::is_rejected(&e) => Ok(None),
            result => result,
        }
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
        let qr = PairingLink::new(&endpoint, ID.into()).unwrap().url();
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
