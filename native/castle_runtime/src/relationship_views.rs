use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipViews {
    pub views: BTreeMap<String, RelationshipView>,
}

#[derive(Debug, Deserialize)]
pub struct RelationshipView {
    pub width: f32,
    pub height: f32,
    pub categories: Vec<RelationshipCategory>,
    pub nodes: Vec<RelationshipNode>,
    pub edges: Vec<RelationshipEdge>,
}

#[derive(Debug, Deserialize)]
pub struct RelationshipCategory {
    pub id: String,
    pub label: String,
    pub color: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelationshipNodeKind {
    Root,
    Category,
    Company,
    Department,
    Person,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipNode {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: RelationshipNodeKind,
    pub label: String,
    pub category_ids: Vec<String>,
    pub category_label: String,
    pub relation_label: String,
    pub relation_color: String,
    pub alignment_label: String,
    pub known_from_label: String,
    #[serde(default)]
    pub department_label: String,
    pub status: String,
    pub tags: Vec<String>,
    #[serde(default)]
    pub note_id: String,
    pub href: String,
    pub avatar_url: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub maps_url: String,
    #[serde(default)]
    pub locations: Vec<RelationshipLocation>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub color: String,
    pub radius: f32,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipLocation {
    pub id: String,
    pub label: String,
    pub address: String,
    pub maps_url: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelationshipEdgeKind {
    Category,
    Company,
    Department,
    Person,
    PersonRelation,
    NoteLink,
}

#[derive(Debug, Deserialize)]
pub struct RelationshipEdge {
    #[serde(rename = "type")]
    pub kind: RelationshipEdgeKind,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub color: String,
}
