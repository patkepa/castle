use super::{Yaml, join_source, parse_person_frontmatter, set_field, split_source};
use anyhow::{Context, Result, ensure};

fn valid(latitude: f64, longitude: f64) -> bool {
    (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)
}

fn refresh(
    location: &mut Yaml,
    address_key: &str,
    resolve: &mut impl FnMut(&str) -> Result<(f64, f64)>,
) -> Result<bool> {
    let fields = location
        .as_mapping_mut()
        .context("Expected a location mapping")?;
    let address = fields
        .get(address_key)
        .and_then(Yaml::as_str)
        .unwrap_or_default()
        .trim();
    if address.is_empty() || address.eq_ignore_ascii_case("unknown") {
        return Ok(fields.remove("coordinates").is_some());
    }
    if let Some(old) = fields.get("coordinates")
        && old["resolved_from"].as_str() == Some(address)
        && let (Some(lat), Some(lon)) = (old["latitude"].as_f64(), old["longitude"].as_f64())
        && valid(lat, lon)
    {
        return Ok(false);
    }
    let (latitude, longitude) = resolve(address)?;
    ensure!(valid(latitude, longitude), "Invalid geocoding result");
    let new = serde_yaml::to_value(serde_json::json!({
        "latitude": latitude,
        "longitude": longitude,
        "resolved_from": address,
    }))?;
    fields.insert("coordinates".into(), new);
    Ok(true)
}

/// Update only the location field that owns the coordinates. The caller supplies
/// the resolver so checking a project never needs network access.
pub fn update_person_coordinates(
    markdown: &str,
    mut resolve: impl FnMut(&str) -> Result<(f64, f64)>,
) -> Result<Option<String>> {
    let source = split_source(markdown, "person")?;
    let mut fields = parse_person_frontmatter(source.frontmatter)?;
    if fields["type"].as_str() != Some("person") {
        return Ok(None);
    }
    let key = if let Some(locations) = fields.get_mut("locations").and_then(Yaml::as_sequence_mut) {
        let mut changed = false;
        for location in locations {
            changed |= refresh(location, "address", &mut resolve)?;
        }
        if !changed {
            return Ok(None);
        }
        "locations"
    } else {
        if !refresh(&mut fields, "location", &mut resolve)? {
            return Ok(None);
        }
        "coordinates"
    };
    let replacement = fields
        .get(key)
        .map(serde_yaml::to_string)
        .transpose()?
        .map(|yaml| {
            std::iter::once(format!("{key}:"))
                .chain(yaml.lines().map(|line| format!("  {line}")))
                .collect()
        });
    let mut updated = set_field(source.frontmatter, key, replacement);
    if source.opening.ends_with("\r\n") && !updated.contains("\r\n") {
        updated = updated.replace('\n', "\r\n");
    }
    ensure!(
        parse_person_frontmatter(&updated)? == fields,
        "Could not safely rewrite person coordinates"
    );
    Ok(Some(join_source(&source, &updated, source.body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshes_stale_and_invalid_coordinates_and_preserves_note_content() {
        for old in [
            "{latitude: 1, longitude: 2, resolved_from: Rome}",
            "{latitude: 123, longitude: 2, resolved_from: Paris}",
        ] {
            let input = format!(
                "---\r\ntype: person\r\nlocation: Paris\r\ncoordinates: {old}\r\ntags: [friend] # keep\r\n---\r\n# Note\r\n"
            );
            let updated = update_person_coordinates(&input, |address| {
                assert_eq!(address, "Paris");
                Ok((48.85, 2.35))
            })
            .unwrap()
            .unwrap();
            assert!(updated.ends_with("tags: [friend] # keep\r\n---\r\n# Note\r\n"));
            assert!(updated.contains("latitude: 48.85\r\n"));
            assert!(!updated.contains("\r\r"));
            assert!(
                update_person_coordinates(&updated, |_| panic!())
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn handles_multiple_addresses_and_removes_obsolete_coordinates() {
        let input = "---\ntype: person\nlocations:\n  - {label: Home, address: Oslo, primary: true}\n  - {label: Work, address: unknown, coordinates: {latitude: 2}}\n---\nbody";
        let result = update_person_coordinates(input, |name| {
            assert_eq!(name, "Oslo");
            Ok((59.9, 10.7))
        })
        .unwrap()
        .unwrap();
        let data =
            parse_person_frontmatter(split_source(&result, "person").unwrap().frontmatter).unwrap();
        assert_eq!(data["locations"][0]["primary"].as_bool(), Some(true));
        assert_eq!(data["locations"][0]["coordinates"]["resolved_from"], "Oslo");
        assert!(data["locations"][1].get("coordinates").is_none());
        let single = "---\ntype: person\nlocation: Unknown\ncoordinates: {}\n---\n";
        assert_eq!(
            update_person_coordinates(single, |_| panic!())
                .unwrap()
                .unwrap(),
            single.replace("coordinates: {}\n", "")
        );
    }
}
