use anyhow::Result;

#[cfg(target_vendor = "apple")]
pub fn load(endpoint: &str) -> Result<String> {
    match security_framework::passwords::get_generic_password("Castle Cloud", endpoint) {
        Ok(bytes) => Ok(String::from_utf8(bytes)?),
        // Only errSecItemNotFound means a fresh pairing can replace this entry.
        Err(e) if e.code() == -25300 => Err(super::Refused(401).into()),
        Err(e) => Err(e.into()),
    }
}
#[cfg(target_vendor = "apple")]
pub fn save(endpoint: &str, secret: &str) -> Result<()> {
    Ok(security_framework::passwords::set_generic_password(
        "Castle Cloud",
        endpoint,
        secret.as_bytes(),
    )?)
}

#[cfg(target_os = "linux")]
pub fn load(endpoint: &str) -> Result<String> {
    use anyhow::{Context, ensure};
    let out = std::process::Command::new("secret-tool")
        .args(["lookup", "application", "castle", "endpoint", endpoint])
        .output()
        .context("Install libsecret's secret-tool to open the desktop keyring")?;
    ensure!(out.status.success(), super::Refused(401));
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}
#[cfg(target_os = "linux")]
pub fn save(endpoint: &str, secret: &str) -> Result<()> {
    use anyhow::{Context, ensure};
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut child = Command::new("secret-tool")
        .args([
            "store",
            "--label=Castle Cloud",
            "application",
            "castle",
            "endpoint",
            endpoint,
        ])
        .stdin(Stdio::piped())
        .spawn()
        .context("Install libsecret's secret-tool to save a device credential")?;
    child
        .stdin
        .take()
        .context("Missing keyring input")?
        .write_all(secret.as_bytes())?;
    ensure!(
        child.wait()?.success(),
        "Could not save the Castle device credential"
    );
    Ok(())
}

#[cfg(windows)]
mod windows {
    use anyhow::{Result, ensure};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW, CredWriteW,
    };
    fn name(endpoint: &str) -> Vec<u16> {
        format!("Castle Cloud/{endpoint}\0")
            .encode_utf16()
            .collect()
    }
    pub fn load(endpoint: &str) -> Result<String> {
        let target = name(endpoint);
        let mut credential = std::ptr::null_mut();
        // CredReadW owns the buffer until CredFree. Copy before freeing it.
        unsafe {
            ensure!(
                CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) != 0,
                super::Refused(401)
            );
            let bytes = std::slice::from_raw_parts(
                (*credential).CredentialBlob,
                (*credential).CredentialBlobSize as usize,
            )
            .to_vec();
            CredFree(credential.cast());
            Ok(String::from_utf8(bytes)?)
        }
    }
    pub fn save(endpoint: &str, secret: &str) -> Result<()> {
        let mut target = name(endpoint);
        let mut data = secret.as_bytes().to_vec();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlobSize: data.len().try_into()?,
            CredentialBlob: data.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // The strings and blob remain live throughout this synchronous copy.
        ensure!(
            unsafe { CredWriteW(&credential, 0) } != 0,
            "Could not save the Castle device credential"
        );
        Ok(())
    }
}
#[cfg(windows)]
pub use windows::{load, save};
#[cfg(not(any(windows, target_vendor = "apple", target_os = "linux")))]
pub fn load(_: &str) -> Result<String> {
    anyhow::bail!("Castle cannot store device credentials on this platform")
}
#[cfg(not(any(windows, target_vendor = "apple", target_os = "linux")))]
pub fn save(_: &str, _: &str) -> Result<()> {
    anyhow::bail!("Castle cannot store device credentials on this platform")
}
