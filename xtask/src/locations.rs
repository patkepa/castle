use std::{collections::HashMap, env, fs, path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use castle_project::Library;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;

pub(super) fn run(root: &Path, check: bool) -> Result<()> {
    let config = castle_core::load_castle_configuration(root)?;
    let mut library = Library::open_for_compilation(&config.library_path)?;
    let mut cache = HashMap::new();
    let count = update(&mut library, check, |address| {
        if let Some(pair) = cache.get(address) {
            return Ok(*pair);
        }
        let key = api_key(root).context(
            "Set GOOGLE_MAPS_API_KEY in the environment or .env to refresh person coordinates",
        )?;
        let pair = geocode(address, &key)?;
        cache.insert(address.to_owned(), pair);
        Ok(pair)
    })?;
    if count == 0 {
        println!("Person coordinates are current.");
    } else {
        println!(
            "Updated {count} person records using {} geocoded addresses.",
            cache.len()
        );
    }
    Ok(())
}

fn update(
    library: &mut Library,
    check: bool,
    mut geocode: impl FnMut(&str) -> Result<(f64, f64)>,
) -> Result<usize> {
    let people = library.root().join("people");
    if !people.try_exists()? {
        return Ok(0);
    }
    let mut changed = 0;
    for entry in fs::read_dir(people)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file()
            || !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("md" | "mdx")
            )
        {
            continue;
        }
        let source = fs::read_to_string(&path)?;
        let updated = castle_core::update_person_coordinates(&source, |address| {
            ensure!(
                !check,
                "Coordinates need geocoding. Run cargo xtask sync-person-locations"
            );
            geocode(address)
        })
        .with_context(|| format!("Checking people/{}", entry.file_name().to_string_lossy()))?;
        if let Some(updated) = updated {
            if check {
                bail!(
                    "Obsolete coordinates in people/{}. Run cargo xtask sync-person-locations",
                    entry.file_name().to_string_lossy()
                );
            }
            // Only the private working directory changes until every lookup succeeds.
            fs::write(path, updated)?;
            changed += 1;
        }
    }
    if changed > 0 {
        library.commit()?;
    }
    Ok(changed)
}

fn api_key(root: &Path) -> Option<String> {
    if let Ok(key) = env::var("GOOGLE_MAPS_API_KEY")
        && !key.trim().is_empty()
    {
        return Some(key);
    }
    fs::read_to_string(root.join(".env"))
        .ok()?
        .lines()
        .find_map(|line| {
            let (name, value) = line.trim().trim_start_matches("export ").split_once('=')?;
            let value = value.split('#').next()?.trim().trim_matches(['\'', '"']);
            (name.trim() == "GOOGLE_MAPS_API_KEY" && !value.is_empty()).then(|| value.to_owned())
        })
}

fn geocode(address: &str, key: &str) -> Result<(f64, f64)> {
    let url = format!(
        "https://geocode.googleapis.com/v4/geocode/address/{}",
        utf8_percent_encode(address, NON_ALPHANUMERIC)
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("X-Goog-Api-Key", key)
        .header("X-Goog-FieldMask", "results.location")
        .call()?;
    let data: Value = serde_json::from_reader(response.body_mut().as_reader())?;
    let location = &data["results"][0]["location"];
    Ok((
        location["latitude"].as_f64().context("Missing latitude")?,
        location["longitude"]
            .as_f64()
            .context("Missing longitude")?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_project::Project;

    #[test]
    fn check_is_offline_and_only_an_explicit_update_persists_coordinates() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("source");
        fs::create_dir_all(root.join("people"))?;
        let source = "---\ntype: person\nlocation: Berlin\n---\n# Person\n";
        fs::write(root.join("people/person.md"), source)?;
        let path = temp.path().join("sample.castle");
        Project::import(&root, &path)?;
        {
            let mut library = Library::open_for_compilation(&path)?;
            assert!(update(&mut library, true, |_| panic!()).is_err());
            assert_eq!(
                fs::read_to_string(library.root().join("people/person.md"))?,
                source
            );
            assert_eq!(update(&mut library, false, |_| Ok((52.5, 13.4)))?, 1);
        }
        let mut library = Library::open_for_compilation(&path)?;
        assert_eq!(update(&mut library, true, |_| panic!())?, 0);
        let source = fs::read_to_string(library.root().join("people/person.md"))?;
        assert!(source.contains("resolved_from: Berlin"));
        Ok(())
    }
}
