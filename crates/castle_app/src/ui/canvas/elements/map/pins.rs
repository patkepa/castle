use crate::{
    theme::ACCENT_HOVER,
    ui::map::{Coordinate, Marker, Precision},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::HashSet;

const MAX_PINS: usize = 512;

pub(super) fn list(data: &Value) -> &[Value] {
    data["pins"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn coordinate(pin: &Value) -> Option<Coordinate> {
    Coordinate::new(pin["latitude"].as_f64(), pin["longitude"].as_f64())
}

pub(super) fn validate(data: &Value) -> Result<()> {
    let pins = data["pins"]
        .as_array()
        .context("Expected a list of locations")?;
    ensure!(
        pins.len() <= MAX_PINS,
        "This map is limited to {MAX_PINS} locations"
    );
    let mut ids = HashSet::new();
    for pin in pins {
        let id = pin["id"].as_str().context("Missing location ID")?;
        ensure!(
            !id.is_empty() && id.len() <= 128 && ids.insert(id),
            "Invalid or duplicate location ID"
        );
        ensure!(
            pin["label"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty() && s.len() <= 512),
            "Enter a short location label"
        );
        ensure!(
            coordinate(pin).is_some(),
            "Latitude must be within ±90° and longitude within ±180°"
        );
    }
    Ok(())
}

pub(super) fn markers(data: &Value) -> Vec<Marker> {
    list(data)
        .iter()
        .filter_map(|pin| {
            Some(Marker {
                id: pin["id"].as_str()?.to_owned(),
                coordinate: coordinate(pin)?,
                precision: Precision::Address,
                color: ACCENT_HOVER,
                count: 1,
            })
        })
        .collect()
}

pub(super) fn add(data: &mut Value, label: Option<&str>, lat: f64, lon: f64) -> Result<()> {
    let pins = data["pins"].as_array_mut().context("Missing locations")?;
    let ids = pins
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect::<HashSet<_>>();
    let n = (1..=MAX_PINS)
        .find(|n| !ids.contains(format!("p{n}").as_str()))
        .context("Map full")?;
    let label = label
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Pin {n}"));
    pins.push(json!({"id":format!("p{n}"),"label":label,"latitude":lat,"longitude":lon}));
    Ok(())
}

pub(super) fn update(
    data: &mut Value,
    id: &str,
    label: Option<&str>,
    lat: f64,
    lon: f64,
) -> Result<()> {
    let pin = data["pins"]
        .as_array_mut()
        .context("Missing locations")?
        .iter_mut()
        .find(|p| p["id"] == id)
        .context("Location removed")?;
    if let Some(label) = label {
        pin["label"] = label.into();
    }
    pin["latitude"] = lat.into();
    pin["longitude"] = lon.into();
    Ok(())
}
pub(super) fn remove(data: &mut Value, id: &str) -> Result<()> {
    data["pins"]
        .as_array_mut()
        .context("Missing locations")?
        .retain(|p| p["id"] != id);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pin_updates_preserve_extensions_and_validate_coordinates_and_ids() {
        let mut data = json!({"pins":[]});
        add(&mut data, Some("Market"), 52., 21.).unwrap();
        data["pins"][0]["extra"] = true.into();
        update(&mut data, "p1", None, 0., 0.).unwrap();
        assert_eq!(data["pins"][0]["extra"], true);
        assert!(validate(&data).is_ok());
        let pin = data["pins"][0].clone();
        data["pins"].as_array_mut().unwrap().push(pin);
        assert!(validate(&data).is_err());
        remove(&mut data, "p1").unwrap();
        add(&mut data, None, 91., 0.).unwrap();
        assert!(validate(&data).is_err());
    }
}
