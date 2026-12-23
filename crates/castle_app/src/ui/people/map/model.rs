use std::collections::{BTreeMap, HashSet};

use castle_runtime::{RelationshipNode, RelationshipNodeKind, RelationshipView, locale_compare};

use super::{Coordinate, Precision};
pub(super) struct Location {
    pub id: String,
    pub address: String,
    pub maps_url: String,
    pub precision: Precision,
    pub coordinate: Coordinate,
    pub color: String,
    pub placements: Vec<Placement>,
}

impl Location {
    pub fn people_count(&self) -> usize {
        self.placements
            .iter()
            .map(|p| &p.person_id)
            .collect::<HashSet<_>>()
            .len()
    }
}

pub(super) struct Placement {
    pub id: String,
    pub person_id: String,
    pub note_id: String,
    pub name: String,
    pub label: String,
}

struct Source {
    address: String,
    url: String,
    color: String,
    coordinate: Option<Coordinate>,
    placements: Vec<Placement>,
}

pub(super) fn map_locations(view: &RelationshipView) -> Vec<Location> {
    let mut by_address = BTreeMap::<String, Source>::new();
    let mut add = |node: &RelationshipNode,
                   id: String,
                   label: &str,
                   address: &str,
                   url: &str,
                   coordinate: Option<Coordinate>| {
        let address = address.trim();
        if address.is_empty() || url.is_empty() {
            return;
        }
        let source = by_address
            .entry(address.to_lowercase())
            .or_insert_with(|| Source {
                address: address.to_owned(),
                url: url.to_owned(),
                color: if node.relation_color.is_empty() {
                    node.color.clone()
                } else {
                    node.relation_color.clone()
                },
                coordinate: None,
                placements: Vec::new(),
            });
        source.coordinate = source.coordinate.or(coordinate);
        source.placements.push(Placement {
            id,
            person_id: node.id.clone(),
            note_id: node.note_id.clone(),
            name: node.label.clone(),
            label: label.to_owned(),
        });
    };
    for person in view
        .nodes
        .iter()
        .filter(|node| node.kind == RelationshipNodeKind::Person)
    {
        if person.locations.is_empty() {
            add(
                person,
                format!("{}:location:0", person.note_id),
                "Location",
                &person.location,
                &person.maps_url,
                Coordinate::new(person.latitude, person.longitude),
            );
        } else {
            for location in &person.locations {
                add(
                    person,
                    location.id.clone(),
                    &location.label,
                    &location.address,
                    &location.maps_url,
                    Coordinate::new(location.latitude, location.longitude),
                );
            }
        }
    }

    let mut locations = BTreeMap::<String, Location>::new();
    for (_, source) in by_address {
        let Some(coordinate) = source.coordinate else {
            continue;
        };
        let first = source.address.split(',').next().unwrap_or_default();
        let precision = if first.chars().any(|ch| ch.is_ascii_digit()) {
            Precision::Address
        } else {
            Precision::City
        };
        let tag = if precision == Precision::Address {
            "address"
        } else {
            "city"
        };
        let id = format!("{tag}:{:.6}:{:.6}", coordinate.lat, coordinate.lon);
        locations
            .entry(id.clone())
            .and_modify(|location| {
                location.address.push_str("; ");
                location.address.push_str(&source.address);
            })
            .or_insert_with(|| Location {
                id,
                address: source.address,
                maps_url: source.url,
                precision,
                coordinate,
                color: source.color,
                placements: Vec::new(),
            })
            .placements
            .extend(source.placements);
    }

    let mut locations = locations.into_values().collect::<Vec<_>>();
    for location in &mut locations {
        location
            .placements
            .sort_by(|left, right| locale_compare(&left.name, &right.name));
    }
    locations.sort_by(|left, right| locale_compare(&left.address, &right.address));
    locations
}
