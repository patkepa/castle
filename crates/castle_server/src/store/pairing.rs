//! Each signed-in device can have one request. The first scanner reserves
//! it, but only the original device can approve that exact reservation.
//! All transitions run inside the sync request's immediate transaction.
use super::*;
use castle_sync::{PAIRING_SECONDS, PairingStatus};
use std::time::{SystemTime, UNIX_EPOCH};

pub const GONE: &str = "Pairing unavailable";

pub(super) fn device_kind(kind: &str) -> bool {
    matches!(kind, "iPhone" | "iPad" | "Computer")
}

fn now() -> Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64)
}

pub async fn start(db: &Connection, issuer: &str, project: Option<&str>) -> Result<Value> {
    let now = now()?;
    let expires = now + PAIRING_SECONDS as i64;
    let mut random = [0; 16];
    getrandom::fill(&mut random)?;
    let id = &digest(&random)[..32];
    db.execute(
        "DELETE FROM pairing WHERE issuer=? OR expires<=?",
        params![issuer, now],
    )
    .await?;
    db.execute(
        "DELETE FROM pairing_project WHERE expires<=? OR (device IS NULL AND id NOT IN (SELECT id FROM pairing))",
        [now],
    ).await?;
    db.execute(
        "INSERT INTO pairing(id,issuer,expires) VALUES(?,?,?)",
        params![id, issuer, expires],
    )
    .await?;
    if let Some(project) = project {
        db.execute(
            "INSERT INTO pairing_project(id,project,expires) VALUES(?,?,?)",
            params![id, project, expires],
        )
        .await?;
    }
    Ok(json!(id))
}

/// An already paired device can scan a live code without re-enrolling.
/// After approval, only the newly enrolled device can retry this lookup.
pub async fn project(db: &Connection, device: &str, account: &str, id: &str) -> Result<Value> {
    ensure!(valid_id(id, 32), GONE);
    let row = db
        .query(
            "SELECT t.project FROM pairing_project t
         JOIN member m ON m.project=t.project AND m.account=?
         LEFT JOIN pairing p ON p.id=t.id
         LEFT JOIN device issuer ON issuer.id=p.issuer
         WHERE t.id=? AND t.expires>? AND (t.device=? OR issuer.account=m.account)",
            params![account, id, now()?, device],
        )
        .await?
        .next()
        .await?;
    Ok(json!(row.map(|row| row.get::<String>(0)).transpose()?))
}

pub async fn claim(db: &Connection, secret: &str, id: &str, device: &str) -> Result<Value> {
    ensure!(valid_id(secret, 64) && valid_id(id, 32), GONE);
    ensure!(device_kind(device), "Invalid device");
    // Approval may have committed between polls, even if its response was lost.
    if device_id(db, secret).await?.is_some() {
        return Ok(json!(PairingStatus::Paired));
    }
    let hash = digest(secret.as_bytes());
    let row = db
        .query(
            "SELECT credential,code FROM pairing WHERE id=? AND expires>?",
            params![id, now()?],
        )
        .await?
        .next()
        .await?
        .context(GONE)?;
    let code = if let Some(reserved) = row.get::<Option<String>>(0)? {
        ensure!(reserved == hash, GONE);
        row.get::<String>(1)?
    } else {
        let code = format!("{:06}", getrandom::u32()? % 1_000_000);
        db.execute(
            "UPDATE pairing SET credential=?,label=?,code=? WHERE id=?",
            params![hash, device, code.as_str(), id],
        )
        .await?;
        code
    };
    Ok(json!(PairingStatus::Confirm {
        device: device.into(),
        code
    }))
}

pub async fn check(db: &Connection, issuer: &str, id: &str) -> Result<Value> {
    let row = db
        .query(
            "SELECT label,code FROM pairing WHERE id=? AND issuer=? AND expires>?",
            params![id, issuer, now()?],
        )
        .await?
        .next()
        .await?
        .context(GONE)?;
    Ok(json!(match row.get::<Option<String>>(1)? {
        None => PairingStatus::Waiting,
        Some(code) => PairingStatus::Confirm {
            device: row.get(0)?,
            code
        },
    }))
}

pub async fn approve(
    db: &Connection,
    issuer: &str,
    account: &str,
    id: &str,
    code: &str,
) -> Result<Value> {
    let row = db
        .query(
            "SELECT label,credential FROM pairing WHERE id=? AND issuer=? AND code=? AND expires>?",
            params![id, issuer, code, now()?],
        )
        .await?
        .next()
        .await?
        .context(GONE)?;
    let device = token(db).await?;
    db.execute(
        "INSERT INTO device VALUES(?,?,?,?)",
        params![
            device.as_str(),
            account,
            row.get::<String>(0)?,
            row.get::<String>(1)?
        ],
    )
    .await?;
    // Give the device time to fetch the project even if approval came in
    // just before expiry. The scan itself expires with the pairing row.
    db.execute(
        "UPDATE pairing_project SET device=?,expires=? WHERE id=?",
        params![device, now()? + PAIRING_SECONDS as i64, id],
    )
    .await?;
    db.execute("DELETE FROM pairing WHERE id=?", [id]).await?;
    Ok(json!(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn sign_in(db: &mut Connection, account: &str) -> Result<Value> {
        let (secret, id) = enroll_local(db, account, "Computer").await?;
        Ok(json!({"token":secret,"device":id,"account":account}))
    }

    async fn begin(db: &mut Connection, issuer: &str) -> Result<String> {
        Ok(handle(db, issuer, Request::StartPairing)
            .await?
            .as_str()
            .unwrap()
            .into())
    }

    fn claim_phone(id: &str) -> Request {
        Request::PairDevice {
            id: id.into(),
            device: "iPhone".into(),
        }
    }

    #[tokio::test]
    async fn pairing_target_is_private_and_bound_to_the_live_code_and_new_device() -> Result<()> {
        let storage = turso::Builder::new_local(":memory:").build().await?;
        let mut db = storage.connect()?;
        init(&db).await?;
        let (host, _) = enroll_local(&db, "owner", "Mac").await?;
        let (tablet, _) = enroll_local(&db, "owner", "iPad").await?;
        let (guest, _) = enroll_local(&db, "guest", "Computer").await?;
        let project = "a".repeat(32);
        handle(
            &mut db,
            &host,
            Request::Create {
                project: project.clone(),
                name: "Library".into(),
            },
        )
        .await?;
        let start = Request::StartProjectPairing {
            project: project.clone(),
        };
        assert!(handle(&mut db, &guest, start.clone()).await.is_err());
        db.execute(
            "INSERT INTO member VALUES(?,'guest','viewer')",
            [project.as_str()],
        )
        .await?;
        let id = handle(&mut db, &host, start.clone()).await?;
        let request = Request::PairingProject {
            id: id.as_str().unwrap().into(),
        };
        assert_eq!(handle(&mut db, &guest, request.clone()).await?, Value::Null);
        assert_eq!(handle(&mut db, &tablet, request.clone()).await?, project);
        let next = handle(&mut db, &host, start).await?;
        assert_eq!(handle(&mut db, &tablet, request).await?, Value::Null);
        let id = next.as_str().unwrap();
        let phone = "1".repeat(64);
        let claimed = handle(&mut db, &phone, claim_phone(id)).await?;
        let request = Request::PairingProject { id: id.into() };
        assert!(handle(&mut db, &phone, request.clone()).await.is_err());
        handle(
            &mut db,
            &host,
            Request::ApprovePairing {
                id: id.into(),
                code: claimed["code"].as_str().unwrap().into(),
            },
        )
        .await?;
        assert_eq!(handle(&mut db, &phone, request.clone()).await?, project);
        assert_eq!(
            handle(&mut db, &tablet, request.clone()).await?,
            Value::Null
        );
        db.execute("UPDATE pairing_project SET expires=0", ())
            .await?;
        assert_eq!(handle(&mut db, &phone, request).await?, Value::Null);
        Ok(())
    }

    #[tokio::test]
    async fn only_the_issuing_device_can_approve_the_first_scanner_once() -> Result<()> {
        let storage = turso::Builder::new_local(":memory:").build().await?;
        let mut db = storage.connect()?;
        init(&db).await?;
        let host = sign_in(&mut db, "owner").await?;
        let host = host["token"].as_str().unwrap();
        let other = sign_in(&mut db, "owner").await?;
        let other = other["token"].as_str().unwrap();
        let phone = "1".repeat(64);
        assert!(handle(&mut db, "", Request::StartPairing).await.is_err());
        let id = begin(&mut db, host).await?;
        let check = Request::CheckPairing { id: id.clone() };
        assert_eq!(
            handle(&mut db, host, check.clone()).await?,
            json!(PairingStatus::Waiting)
        );
        let claim = claim_phone(&id);
        assert!(handle(&mut db, "", claim.clone()).await.is_err());
        let status = handle(&mut db, &phone, claim.clone()).await?;
        assert_eq!(status, handle(&mut db, &phone, claim.clone()).await?);
        assert!(
            handle(&mut db, &"2".repeat(64), claim.clone())
                .await
                .is_err()
        );
        assert_eq!(status, handle(&mut db, host, check.clone()).await?);
        assert!(handle(&mut db, other, check.clone()).await.is_err());
        assert!(handle(&mut db, &phone, Request::Projects).await.is_err());
        let code = status["code"].as_str().unwrap();
        assert_eq!(code.len(), 6);
        let approve = Request::ApprovePairing {
            id: id.clone(),
            code: code.into(),
        };
        assert!(handle(&mut db, other, approve.clone()).await.is_err());
        assert!(
            handle(
                &mut db,
                host,
                Request::ApprovePairing {
                    id,
                    code: "wrong".into()
                }
            )
            .await
            .is_err()
        );
        handle(&mut db, host, approve.clone()).await?;
        assert!(handle(&mut db, host, approve).await.is_err());
        assert_eq!(
            handle(&mut db, &phone, claim.clone()).await?,
            json!(PairingStatus::Paired)
        );
        let devices = handle(&mut db, &phone, Request::Devices).await?;
        assert_eq!(devices.as_array().unwrap().len(), 3);
        let phone_id = devices
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["current"] == true)
            .unwrap();
        assert_eq!(phone_id["label"], "iPhone");
        handle(
            &mut db,
            host,
            Request::Revoke {
                device: phone_id["id"].as_str().unwrap().into(),
            },
        )
        .await?;
        assert!(handle(&mut db, &phone, claim).await.is_err());
        assert!(handle(&mut db, &phone, Request::Projects).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn expired_cancelled_replaced_and_revoked_requests_cannot_enroll() -> Result<()> {
        let storage = turso::Builder::new_local(":memory:").build().await?;
        let mut db = storage.connect()?;
        init(&db).await?;
        let desktop = sign_in(&mut db, "owner").await?;
        let host = desktop["token"].as_str().unwrap();
        let phone = "1".repeat(64);
        let first = begin(&mut db, host).await?;
        let id = begin(&mut db, host).await?;
        assert!(handle(&mut db, &phone, claim_phone(&first)).await.is_err());
        handle(&mut db, host, Request::CancelPairing { id: id.clone() }).await?;
        assert!(handle(&mut db, &phone, claim_phone(&id)).await.is_err());
        let id = begin(&mut db, host).await?;
        let status = handle(&mut db, &phone, claim_phone(&id)).await?;
        let cancel = Request::CancelPairing { id: id.clone() };
        handle(&mut db, &"2".repeat(64), cancel.clone()).await?;
        assert_eq!(handle(&mut db, &phone, claim_phone(&id)).await?, status);
        handle(&mut db, &phone, cancel).await?;
        assert!(handle(&mut db, &phone, claim_phone(&id)).await.is_err());
        let id = begin(&mut db, host).await?;
        let status = handle(&mut db, &phone, claim_phone(&id)).await?;
        db.execute("UPDATE pairing SET expires=0", ()).await?;
        assert!(handle(&mut db, &phone, claim_phone(&id)).await.is_err());
        let code = status["code"].as_str().unwrap().into();
        assert!(
            handle(&mut db, host, Request::ApprovePairing { id, code })
                .await
                .is_err()
        );
        let id = begin(&mut db, host).await?;
        handle(
            &mut db,
            host,
            Request::Revoke {
                device: desktop["device"].as_str().unwrap().into(),
            },
        )
        .await?;
        assert!(handle(&mut db, &phone, claim_phone(&id)).await.is_err());
        Ok(())
    }
}
