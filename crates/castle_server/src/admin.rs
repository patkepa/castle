//! The terminal that owns a standalone Iroh host can approve its first
//! device. There is no network method for self-enrollment.
use super::*;
use castle_sync::{PairingLink, PairingStatus};
use qrcodegen_no_heap::{QrCode, QrCodeEcc, Version};

pub(super) async fn pair(
    db: Rc<Mutex<Connection>>,
    host: iroh::EndpointId,
    account: String,
) -> Result<()> {
    ensure!(
        !account.trim().is_empty() && account.len() <= 256 && !account.contains(char::is_control),
        "Invalid account name"
    );
    let issuer = format!("terminal-{}", getrandom::u64()?);
    let id = store::pairing::start(&*db.lock().await, &issuer, None).await?;
    let id = id.as_str().context("Invalid pairing ID")?;
    let link = PairingLink::new(&format!("iroh://{host}"), id.to_owned())?;
    let len = Version::MAX.buffer_len();
    let mut output = vec![0; len];
    let code = QrCode::encode_text(
        &link.url(),
        &mut vec![0; len],
        &mut output,
        QrCodeEcc::Medium,
        Version::MIN,
        Version::MAX,
        None,
        true,
    )
    .map_err(|_| anyhow::anyhow!("Could not encode the pairing link"))?;
    eprintln!("Scan this code to pair with {account} or open the link in Castle.");
    for y in (-4..code.size() + 4).step_by(2) {
        let line: String = (-4..code.size() + 4)
            .map(
                |x| match (code.get_module(x, y), code.get_module(x, y + 1)) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                },
            )
            .collect();
        eprintln!("\x1b[30;107m{line}\x1b[0m");
    }
    eprintln!("{}", link.url());
    let device = loop {
        let state = store::pairing::check(&*db.lock().await, &issuer, id).await?;
        if let PairingStatus::Confirm { device, .. } = serde_json::from_value(state)? {
            break device;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    eprintln!("Enter the six digits on the {device} to approve access, or press Return to cancel.");
    let input = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    })
    .await??;
    let mut db = db.lock().await;
    let input = input.trim();
    if input.is_empty() {
        db.execute("DELETE FROM pairing WHERE issuer=?", [issuer])
            .await?;
        eprintln!("Pairing cancelled.");
        return Ok(());
    }
    let tx = db
        .transaction_with_behavior(turso::transaction::TransactionBehavior::Immediate)
        .await?;
    store::pairing::approve(&tx, &issuer, &account, id, input).await?;
    tx.commit().await?;
    eprintln!("{device} paired.");
    Ok(())
}
