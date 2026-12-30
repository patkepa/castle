mod backlinks;
mod cache;

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, OnceLock},
    time::{Instant, SystemTime},
};

use anyhow::{Context, Result};
use castle_contracts::CONTENT_CONTRACT_VERSION;
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::{
    NoteLinkIndex,
    calendar::build_calendar_events,
    configuration::load_castle_configuration,
    frontmatter::parse_markdown,
    model::{
        BacklinkGroup, BacklinkOccurrence, CastleCompilation, CatalogNote, CompilationDiagnostics,
        CompilationStats, Heading, KnowledgeBase, LibraryFolder, NoteContent, NoteResource,
        OutgoingLinkOccurrence, SearchEntry, SearchIndex, SectionSummary, SourceNote,
    },
    normalization::{
        clean_inline_markdown, first_string, github_slug, humanize, locale_compare, normalize_list,
        normalize_lookup, strip_markdown,
    },
    records::validate_records,
    relationships::build_relationship_graph,
    sidebar::build_sidebar,
    source_storage::{distinct_route, source_note_id, source_route},
    tasks::build_tasks,
    wiki_links::{create_index as create_wiki_links_index, transform as transform_wiki_links},
};

static EXCERPT_SKIP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(#{1,6}\s|[-*+]\s|\d+\.\s|>|---+$|\|)").unwrap());
static HEADING_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(#{2,4})\s+([^\r\n\u{2028}\u{2029}]+?)\s*#*\s*$").unwrap());
static MARKDOWN_LINK_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[^\]]*\]\(([^)]+)\)").unwrap());

struct SectionDefinition {
    id: String,
    label: String,
    kind: SectionKind,
}

#[derive(Clone, Copy)]
enum SectionKind {
    Collection(&'static str),
    Custom,
    Records,
}

const BUILT_IN_SECTIONS: [(&str, SectionKind); 9] = [
    ("personal", SectionKind::Collection("person")),
    ("people", SectionKind::Records),
    ("wiki", SectionKind::Collection("book")),
    ("journal", SectionKind::Collection("calendar")),
    ("events", SectionKind::Records),
    ("notes", SectionKind::Collection("document")),
    ("playlists", SectionKind::Collection("video")),
    ("projects", SectionKind::Collection("folder-open")),
    ("tasks", SectionKind::Records),
];

fn section_kind(id: &str) -> Option<SectionKind> {
    if let Some((_, kind)) = BUILT_IN_SECTIONS.iter().find(|(name, _)| *name == id) {
        return Some(*kind);
    }
    // Exclude other apps, attachments, legacy shortcuts and the Trash folder namespace.
    if matches!(id, "assets" | "canvas" | "sheets" | "shortcuts" | "folders") {
        return None;
    }
    crate::library_creation::valid_folder_name(id).then_some(SectionKind::Custom)
}

/// A custom collection ID is valid only for a marked folder in the project.
pub fn is_custom_collection(id: &str) -> bool {
    matches!(section_kind(id), Some(SectionKind::Custom))
}

/// Record sources still participate in links, editing and search. Only
/// collections supply folders and notes for the Library browser.
pub fn is_library_section(id: &str) -> bool {
    matches!(
        section_kind(id),
        Some(SectionKind::Collection(_) | SectionKind::Custom)
    )
}

pub(crate) fn is_source_section(id: &str) -> bool {
    section_kind(id).is_some()
}

fn source_sections(root: &Path) -> Result<Vec<SectionDefinition>> {
    let mut sections = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        let Some(kind) = section_kind(&id) else {
            continue;
        };
        if matches!(kind, SectionKind::Custom)
            && !crate::library_creation::has_collection_marker(&entry.path())
        {
            continue;
        }
        let label = crate::library_creation::folder_label(&id);
        sections.push(SectionDefinition { id, label, kind });
    }
    // Preserve Castle's collection order and append custom collections by name.
    let rank = |id: &str| {
        BUILT_IN_SECTIONS
            .iter()
            .position(|(name, _)| *name == id)
            .unwrap_or(BUILT_IN_SECTIONS.len())
    };
    sections.sort_by(|a, b| rank(&a.id).cmp(&rank(&b.id)).then_with(|| a.id.cmp(&b.id)));
    Ok(sections)
}

#[derive(Debug, Clone)]
pub struct CompileOptions {
    pub library_root: PathBuf,
    pub repository_root: PathBuf,
    pub source_overrides: BTreeMap<PathBuf, String>,
}

impl CompileOptions {
    pub fn new(library_root: impl Into<PathBuf>, repository_root: impl Into<PathBuf>) -> Self {
        Self {
            library_root: library_root.into(),
            repository_root: repository_root.into(),
            source_overrides: BTreeMap::new(),
        }
    }

    pub fn for_library(library: &castle_project::Library, repository: &Path) -> Self {
        Self::new(library.root(), repository)
    }
}

pub fn compile_library(options: &CompileOptions) -> Result<CastleCompilation> {
    compile_initial(Cow::Borrowed(options), &BTreeMap::new(), None)
}

pub(crate) fn compile_initial(
    options: Cow<'_, CompileOptions>,
    stored: &BTreeMap<PathBuf, SystemTime>,
    cache: Option<&Path>,
) -> Result<CastleCompilation> {
    let library_root = options.library_root.canonicalize().with_context(|| {
        format!(
            "could not resolve library {}",
            options.library_root.display()
        )
    })?;
    let repository_root = options
        .repository_root
        .canonicalize()
        .unwrap_or_else(|_| options.repository_root.clone());
    let sections = source_sections(&library_root)?;
    let notes = read_sources(&library_root, &sections, &options.source_overrides, stored)?;
    // Release the app's initial source buffers before allocating derived
    // fields, search entries, note resources and the link index.
    drop(options);
    compile_notes(library_root, repository_root, &sections, notes, None, cache)
}

/// Check the same visible sources as the compiler before publishing a project.
/// Raw storage imports (including recovery archives) remain format agnostic.
pub fn import_project(source: &Path, destination: &Path) -> Result<()> {
    castle_project::Project::import_with_validation(source, destination, |root| {
        let sections = source_sections(root)?;
        check_note_ids(&read_sources(
            root,
            &sections,
            &BTreeMap::new(),
            &BTreeMap::new(),
        )?)
    })
}

fn check_note_ids(notes: &[Arc<SourceNote>]) -> Result<()> {
    let mut files = HashMap::with_capacity(notes.len());
    for note in notes {
        if let Some(previous) = files.insert(note.id.as_str(), note.source_file.as_str()) {
            anyhow::bail!(
                "{}: duplicate note id \"{}\" already used by {previous}",
                note.source_file,
                note.id
            );
        }
    }
    Ok(())
}

fn read_sources(
    library_root: &Path,
    sections: &[SectionDefinition],
    overrides: &BTreeMap<PathBuf, String>,
    stored: &BTreeMap<PathBuf, SystemTime>,
) -> Result<Vec<Arc<SourceNote>>> {
    let mut notes = Vec::new();
    for section in sections {
        let section_root = library_root.join(&section.id);
        // Keep discovery order, including which file reports an error first.
        let mut paths = list_markdown_files(&section_root)?;
        if !stored.is_empty() {
            paths.extend(
                stored
                    .range(section_root.clone()..)
                    .map(|(path, _)| path)
                    .take_while(|path| path.starts_with(&section_root))
                    .cloned(),
            );
            paths.sort();
            anyhow::ensure!(
                !paths.windows(2).any(|p| p[0] == p[1]),
                "Duplicate note path"
            );
        }
        let parsed = paths
            .par_iter()
            .with_min_len(128)
            .map(|path| {
                read_note(
                    section,
                    &section_root,
                    path,
                    library_root,
                    overrides,
                    stored.get(path).copied(),
                )
                .map(Arc::new)
            })
            .collect::<Vec<_>>();
        for note in parsed {
            notes.push(note?);
        }
    }

    Ok(notes)
}

/// The caller has verified that this is the only new working file. Revisit
/// link resolution (including previously missing targets) using the existing
/// parsed sources, in the same order as a fresh discovery.
pub(crate) fn compile_added_source(
    previous: &CastleCompilation,
    path: &Path,
) -> Result<CastleCompilation> {
    let root = &previous.library_root;
    let sections = source_sections(root)?;
    let relative = path.strip_prefix(root)?;
    let section = sections
        .iter()
        .find(|section| relative.starts_with(&section.id))
        .context("Castle could not find the new note's collection.")?;
    let note = read_note(
        section,
        &root.join(&section.id),
        path,
        root,
        &BTreeMap::new(),
        None,
    )?;
    let mut sources = previous.source_notes.clone();
    sources.push(Arc::new(note));
    compile_notes(
        root.clone(),
        previous.repository_root.clone(),
        &sections,
        sources,
        Some(previous),
        None,
    )
}

/// Single-source callers must refresh external changes before editing. The
/// set of folders and the number of notes in each folder are then known.
pub(crate) fn compile_source_override(
    previous: &CastleCompilation,
    source_path: &Path,
    markdown: String,
) -> Result<CastleCompilation> {
    compile_overrides(
        previous,
        &BTreeMap::from([(source_path.to_owned(), markdown)]),
        Some(&previous.knowledge_base),
    )
}

pub fn compile_source_overrides(
    previous: &CastleCompilation,
    source_overrides: &BTreeMap<PathBuf, String>,
) -> Result<CastleCompilation> {
    compile_overrides(previous, source_overrides, None)
}

fn compile_overrides(
    previous: &CastleCompilation,
    source_overrides: &BTreeMap<PathBuf, String>,
    known_layout: Option<&KnowledgeBase>,
) -> Result<CastleCompilation> {
    if source_overrides.is_empty() {
        anyhow::bail!("Castle requires at least one changed source document");
    }

    let sections = source_sections(&previous.library_root)?;
    let mut source_notes = previous.source_notes.clone();
    let mut changed_indexes = HashSet::with_capacity(source_overrides.len());
    let mut wiki_link_identity_changed = false;
    for source_path in source_overrides.keys() {
        let source_file = slash_path(source_path.strip_prefix(&previous.library_root)?);
        let section_id = source_file.split('/').next().unwrap_or_default();
        let section = sections
            .iter()
            .find(|section| section.id == section_id)
            .with_context(|| format!("unsupported Castle section for {source_file}"))?;
        let section_root = previous.library_root.join(&section.id);
        let mut replacement = read_note(
            section,
            &section_root,
            source_path,
            &previous.library_root,
            source_overrides,
            None,
        )?;
        let index = source_notes
            .iter()
            .position(|note| note.source_file == source_file)
            .with_context(|| format!("Castle could not find source note {source_file}"))?;
        // A body edit cannot change which other paths share this slug.
        replacement.route.clone_from(&source_notes[index].route);
        wiki_link_identity_changed |=
            wiki_link_identity(&source_notes[index]) != wiki_link_identity(&replacement);
        source_notes[index] = Arc::new(replacement);
        changed_indexes.insert(index);
    }

    // A changed identity can also change the text or target of existing links.
    if wiki_link_identity_changed || previous.compiled_notes.len() != source_notes.len() {
        return compile_notes(
            previous.library_root.clone(),
            previous.repository_root.clone(),
            &sections,
            source_notes,
            (previous.compiled_notes.len() == previous.source_notes.len()).then_some(previous),
            None,
        );
    }

    let compile_started = Instant::now();
    let records_started = Instant::now();
    let (record_count, record_warnings) = validate_records(&source_notes, &previous.library_root)?;
    log_compile_phase("incremental_records", records_started);

    let transform_started = Instant::now();
    let mut compiled_notes = previous.compiled_notes.clone();
    for &index in &changed_indexes {
        let mut note = transform_note(&source_notes[index], || previous.note_links());
        derive_note_fields(&mut note);
        compiled_notes[index] = Arc::new(note);
    }
    update_note_connections(
        &source_notes,
        &mut compiled_notes,
        Some((previous, &changed_indexes)),
    );
    log_compile_phase("incremental_transform_and_connections", transform_started);

    let compilation = finalize_compilation(
        previous.library_root.clone(),
        previous.repository_root.clone(),
        library_layout(
            &previous.library_root,
            &sections,
            &compiled_notes,
            known_layout,
        )?,
        source_notes,
        compiled_notes,
        previous.asset_files.clone(),
        record_count,
        record_warnings,
        previous.diagnostics.route_warnings.clone(),
        Arc::clone(&previous.note_links),
        Some(Reuse {
            previous,
            positions: None,
            same_ids_and_paths: true,
        }),
    )?;
    log_compile_phase("compile_source_overrides_total", compile_started);
    Ok(compilation)
}

pub fn compile_changed_sources(
    previous: &CastleCompilation,
    source_files: &[String],
) -> Result<CastleCompilation> {
    let mut source_overrides = BTreeMap::new();
    for source_file in source_files {
        let source_path = previous.library_root.join(source_file).canonicalize()?;
        if !source_path.starts_with(&previous.library_root) {
            anyhow::bail!("Castle rejected a source path outside the library");
        }
        source_overrides.insert(source_path.clone(), fs::read_to_string(&source_path)?);
    }
    compile_source_overrides(previous, &source_overrides)
}

/// Edits keep catalog positions stable. On insertion, find the previous
/// position by filename, since an editor may also have supplied an explicit ID.
struct Reuse<'a> {
    previous: &'a CastleCompilation,
    positions: Option<HashMap<&'a str, usize>>,
    same_ids_and_paths: bool,
}

impl<'a> Reuse<'a> {
    fn new(previous: &'a CastleCompilation, sources: &[Arc<SourceNote>]) -> Self {
        let positions = (previous.source_notes.len() != sources.len()).then(|| {
            previous
                .source_notes
                .iter()
                .enumerate()
                .map(|(i, note)| (note.source_file.as_str(), i))
                .collect()
        });
        let same_ids_and_paths = positions.is_none()
            && previous.source_notes.iter().zip(sources).all(|(a, b)| {
                Arc::ptr_eq(a, b) || (a.id == b.id && a.source_file == b.source_file)
            });
        Self {
            previous,
            positions,
            same_ids_and_paths,
        }
    }

    fn index(&self, index: usize, note: &SourceNote) -> Option<usize> {
        match &self.positions {
            Some(positions) => positions.get(note.source_file.as_str()).copied(),
            None => Some(index),
        }
    }
}

fn assign_routes(notes: &mut [Arc<SourceNote>]) -> Result<Vec<String>> {
    let mut first = HashMap::with_capacity(notes.len());
    let mut collisions = HashSet::new();
    let mut warnings = Vec::new();
    for (i, note) in notes.iter().enumerate() {
        // An incremental insertion may already have disambiguated siblings.
        let base = note.route.split('~').next().unwrap();
        let other = *first.entry(base).or_insert(i);
        if other != i {
            collisions.extend([other, i]);
            warnings.push(format!(
                "{} and {} share the route {base}. Castle assigned distinct links.",
                notes[other].source_file, note.source_file
            ));
        } else if base.ends_with('/') {
            // Punctuation-only names would otherwise lose their last segment.
            collisions.insert(i);
        }
    }
    let mut assigned = HashSet::new();
    for i in collisions {
        let note = &mut notes[i];
        let base = note.route.split('~').next().unwrap();
        let route = distinct_route(base, &note.source_file);
        anyhow::ensure!(
            assigned.insert(route.clone()),
            "Duplicate note route {route}"
        );
        if route != note.route {
            Arc::make_mut(note).route = route;
        }
    }
    Ok(warnings)
}

fn compile_notes(
    library_root: PathBuf,
    repository_root: PathBuf,
    sections: &[SectionDefinition],
    mut source_notes: Vec<Arc<SourceNote>>,
    previous: Option<&CastleCompilation>,
    cache: Option<&Path>,
) -> Result<CastleCompilation> {
    let compile_started = Instant::now();
    check_note_ids(&source_notes)?;
    let section_order = sections
        .iter()
        .enumerate()
        .map(|(index, section)| (section.id.as_str(), index))
        .collect::<HashMap<_, _>>();
    source_notes.sort_by(|left, right| {
        let order = if left.section == "journal" && right.section == "journal" {
            locale_compare(&right.relative_path, &left.relative_path)
        } else {
            section_order
                .get(left.section.as_str())
                .cmp(&section_order.get(right.section.as_str()))
                .then_with(|| locale_compare(&left.relative_path, &right.relative_path))
        };
        // WalkDir discovers equally collated paths in component order.
        order.then_with(|| Path::new(&left.relative_path).cmp(Path::new(&right.relative_path)))
    });
    let records_started = Instant::now();
    let route_warnings = assign_routes(&mut source_notes)?;
    let (record_count, record_warnings) = validate_records(&source_notes, &library_root)?;
    let asset_files = match previous {
        Some(old) => old.asset_files.clone(),
        None => list_asset_files(&library_root)?,
    };
    let reuse = previous.map(|old| Reuse::new(old, &source_notes));
    log_compile_phase("records_and_assets", records_started);
    let wiki_links_started = Instant::now();
    let note_links = Arc::new(OnceLock::new());
    let links = || {
        note_links.get_or_init(|| {
            let started = Instant::now();
            let index = NoteLinkIndex(create_wiki_links_index(
                &source_notes,
                &asset_files,
                &library_root,
            ));
            log_compile_phase("link_index", started);
            index
        })
    };
    let derived = cache
        .and_then(|path| cache::Cache::load(path).ok())
        .unwrap_or_default();
    let mut notes = source_notes
        .par_iter()
        .with_min_len(128)
        .enumerate()
        .map(|(i, source)| {
            let prior = reuse.as_ref().and_then(|reuse| {
                let old = reuse.previous;
                let j = reuse.index(i, source)?;
                Arc::ptr_eq(source, &old.source_notes[j]).then(|| &old.compiled_notes[j])
            });
            if let Some(old) = prior
                && !source.content.contains("[[")
            {
                return Arc::clone(old);
            }
            let mut note = transform_note(source, links);
            if let Some(old) = prior
                && note.content == old.content
                && note.wiki_link_diagnostics == old.wiki_link_diagnostics
                && note.wiki_link_replacement_count == old.wiki_link_replacement_count
            {
                return Arc::clone(old);
            }
            if !derived.restore(&mut note) {
                derive_note_fields(&mut note);
            }
            Arc::new(note)
        })
        .collect::<Vec<_>>();
    drop(derived);
    log_compile_phase("transform_and_derive", wiki_links_started);
    let connections_started = Instant::now();
    // Titles and aliases can change the rendered links, but leave ordinary
    // Markdown targets, IDs and the order used for suggestions intact.
    if let Some(reuse) = reuse.as_ref().filter(|reuse| reuse.same_ids_and_paths) {
        let old = reuse.previous;
        let changed = notes
            .iter()
            .zip(&old.compiled_notes)
            .enumerate()
            .filter_map(|(i, (note, prior))| (!Arc::ptr_eq(note, prior)).then_some(i))
            .collect();
        update_note_connections(&source_notes, &mut notes, Some((old, &changed)));
    } else {
        update_note_connections(&source_notes, &mut notes, None);
    }
    log_compile_phase("connections", connections_started);

    let layout = library_layout(&library_root, sections, &notes, None)?;
    let compilation = finalize_compilation(
        library_root,
        repository_root,
        layout,
        source_notes,
        notes,
        asset_files,
        record_count,
        record_warnings,
        route_warnings,
        note_links,
        reuse,
    )?;
    log_compile_phase("compile_notes_total", compile_started);
    Ok(compilation)
}

#[allow(clippy::too_many_arguments)]
fn finalize_compilation(
    library_root: PathBuf,
    repository_root: PathBuf,
    (sections, folders): (Vec<SectionSummary>, Vec<LibraryFolder>),
    source_notes: Vec<Arc<SourceNote>>,
    notes: Vec<Arc<SourceNote>>,
    asset_files: Vec<PathBuf>,
    record_count: usize,
    record_warnings: Vec<String>,
    route_warnings: Vec<String>,
    note_links: Arc<OnceLock<NoteLinkIndex>>,
    reuse: Option<Reuse<'_>>,
) -> Result<CastleCompilation> {
    let domains_started = Instant::now();
    let wiki_link_diagnostics = notes
        .iter()
        .flat_map(|note| note.wiki_link_diagnostics.iter().cloned())
        .collect();
    let wiki_link_replacement_count = notes
        .iter()
        .map(|note| note.wiki_link_replacement_count)
        .sum();
    let people = notes
        .iter()
        .filter(|note| note.section == "people")
        .map(AsRef::as_ref)
        .collect::<Vec<_>>();
    let configuration = load_castle_configuration(&repository_root)?;
    // Inserting or retitling another note can change rendered text and
    // outgoing task links even when the Markdown itself has not changed.
    // Backlinks and suggested notes do not feed the domain models.
    let unchanged = |reuse: &Reuse, i: usize| {
        let old = reuse.previous;
        reuse.index(i, &source_notes[i]).is_some_and(|j| {
            Arc::ptr_eq(&source_notes[i], &old.source_notes[j])
                && (Arc::ptr_eq(&notes[i], &old.compiled_notes[j])
                    || (notes[i].content == old.compiled_notes[j].content
                        && notes[i].outgoing_note_ids == old.compiled_notes[j].outgoing_note_ids))
        })
    };
    let same_section = |reuse: &Reuse, section: &str| {
        source_notes
            .iter()
            .enumerate()
            .all(|(i, note)| note.section != section || unchanged(reuse, i))
    };
    let same_people = reuse.as_ref().filter(|old| same_section(old, "people"));
    let tasks = if let Some(old) = same_people.filter(|old| same_section(old, "tasks")) {
        old.previous.knowledge_base.tasks.clone()
    } else {
        build_tasks(
            &notes
                .iter()
                .filter(|note| note.section == "tasks")
                .map(AsRef::as_ref)
                .collect::<Vec<_>>(),
            &people,
        )?
    };
    let calendar_events = if let Some(old) = same_people.filter(|old| same_section(old, "events")) {
        old.previous.knowledge_base.calendar_events.clone()
    } else {
        build_calendar_events(
            &notes
                .iter()
                .filter(|note| note.section == "events")
                .map(AsRef::as_ref)
                .collect::<Vec<_>>(),
            &people,
        )?
    };
    let owner = notes.iter().position(|note| {
        !configuration.owner_note_id.is_empty() && note.id == configuration.owner_note_id
    });
    let relationship_graph = if let Some(old) = same_people.filter(|old| {
        old.previous.configuration == configuration
            && match owner {
                Some(i) => unchanged(old, i),
                None => {
                    configuration.owner_note_id.is_empty()
                        || !old
                            .previous
                            .source_files_by_note_id
                            .contains_key(&configuration.owner_note_id)
                }
            }
    }) {
        Arc::clone(&old.previous.relationship_graph)
    } else {
        Arc::new(build_relationship_graph(
            &people,
            owner.map(|i| notes[i].as_ref()),
            &configuration.owner_display_name,
            &configuration.owner_avatar_url,
        )?)
    };
    drop(people);
    log_compile_phase("domain_projections", domains_started);

    let resources_started = Instant::now();
    let generated_at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let note_resources = notes
        .par_iter()
        .with_min_len(128)
        .enumerate()
        .map(|(index, note)| {
            if let Some(reuse) = &reuse
                && let Some(j) = reuse.index(index, note)
                && Arc::ptr_eq(note, &reuse.previous.compiled_notes[j])
            {
                return Ok(Arc::clone(&reuse.previous.note_resources[j]));
            }
            create_note_resource(note).map(Arc::new)
        })
        .collect::<Result<Vec<_>>>()?;
    let catalog_notes = notes
        .par_iter()
        .with_min_len(128)
        .zip(&note_resources)
        .map(|(note, resource)| to_catalog_note(note, &resource.content_path))
        .collect::<Vec<_>>();
    let source_files_by_note_id =
        if let Some(reuse) = reuse.as_ref().filter(|r| r.same_ids_and_paths) {
            Arc::clone(&reuse.previous.source_files_by_note_id)
        } else {
            Arc::new(
                notes
                    .iter()
                    .map(|note| (note.id.clone(), note.source_file.clone()))
                    .collect(),
            )
        };
    let search_index = SearchIndex {
        generated_at: generated_at.clone(),
        entries: notes
            .par_iter()
            .with_min_len(128)
            .map(|note| SearchEntry {
                id: note.id.clone(),
                text: note.search_text.clone(),
            })
            .collect(),
    };
    let knowledge_base = KnowledgeBase {
        contract_version: CONTENT_CONTRACT_VERSION,
        generated_at,
        sections,
        folders,
        notes: catalog_notes,
        calendar_events,
        tasks,
    };
    let stats = CompilationStats {
        note_count: notes.len(),
        section_count: knowledge_base.sections.len(),
        record_count,
        task_count: knowledge_base.tasks.len(),
        relationship_node_count: relationship_graph["peopleCount"]
            .as_u64()
            .unwrap_or_default() as usize,
        calendar_event_count: knowledge_base.calendar_events.len(),
        wiki_link_replacement_count,
    };
    let compilation = CastleCompilation {
        knowledge_base,
        note_resources,
        relationship_graph,
        search_index,
        library_root,
        repository_root,
        asset_files,
        source_files_by_note_id,
        diagnostics: CompilationDiagnostics {
            wiki_links: wiki_link_diagnostics,
            record_warnings,
            route_warnings,
        },
        stats,
        configuration,
        compiled_notes: notes,
        source_notes,
        note_links,
    };
    log_compile_phase("resources_and_catalog", resources_started);
    Ok(compilation)
}

fn library_layout(
    library_root: &Path,
    sections: &[SectionDefinition],
    notes: &[Arc<SourceNote>],
    known_layout: Option<&KnowledgeBase>,
) -> Result<(Vec<SectionSummary>, Vec<LibraryFolder>)> {
    if let Some(previous) = known_layout {
        let mut folders = previous.folders.clone();
        // Hidden entries do not invalidate the fingerprint, but still count
        // towards whether a folder is empty. Only revisit known subfolders.
        for folder in &mut folders {
            let mut path = library_root.join(&folder.section_id);
            path.extend(&folder.directory);
            folder.entry_count = fs::read_dir(path)?.count();
        }
        return Ok((previous.sections.clone(), folders));
    }

    // Count each note once for each ancestor, including its collection.
    let mut counts = HashMap::<&str, usize>::new();
    for note in notes {
        let mut path = note.source_file.as_str();
        while let Some((parent, _)) = path.rsplit_once('/') {
            *counts.entry(parent).or_default() += 1;
            path = parent;
        }
    }
    let sections = sections
        .iter()
        .filter_map(|section| {
            let icon = match section.kind {
                SectionKind::Collection(icon) => icon,
                SectionKind::Custom => "folder-open",
                SectionKind::Records => return None,
            };
            Some(SectionSummary {
                id: section.id.clone(),
                label: section.label.clone(),
                icon: icon.to_owned(),
                count: counts.get(section.id.as_str()).copied().unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();
    let folders = collect_library_folders(library_root, &sections, &counts)?;
    Ok((sections, folders))
}

fn collect_library_folders(
    library_root: &Path,
    sections: &[SectionSummary],
    counts: &HashMap<&str, usize>,
) -> Result<Vec<LibraryFolder>> {
    let mut folders = Vec::new();

    for section in sections {
        let section_root = library_root.join(&section.id);

        for entry in WalkDir::new(&section_root)
            .min_depth(1)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        {
            let entry = entry?;
            if !entry.file_type().is_dir() {
                continue;
            }
            let directory = entry
                .path()
                .strip_prefix(&section_root)?
                .components()
                .filter_map(|component| component.as_os_str().to_str().map(str::to_owned))
                .collect::<Vec<_>>();
            if directory.is_empty() {
                continue;
            }
            let entry_count = fs::read_dir(entry.path())?.count();
            let path = slash_path(entry.path().strip_prefix(library_root)?);
            let note_count = counts.get(path.as_str()).copied().unwrap_or_default();
            folders.push(LibraryFolder {
                section_id: section.id.to_owned(),
                directory,
                entry_count,
                note_count,
            });
        }
    }

    folders.sort_by(|left, right| {
        left.section_id
            .cmp(&right.section_id)
            .then_with(|| left.directory.cmp(&right.directory))
    });
    Ok(folders)
}

fn log_compile_phase(phase: &str, started: Instant) {
    if std::env::var_os("CASTLE_PROFILE_MUTATIONS").is_some() {
        eprintln!(
            "[castle:compile-profile] {phase}={}ms",
            started.elapsed().as_secs_f64() * 1_000.0
        );
    }
}

fn wiki_link_identity(note: &SourceNote) -> (&str, &str, &str, &str, &str, &[String]) {
    (
        &note.id,
        &note.section,
        &note.source_file,
        &note.route,
        &note.title,
        &note.aliases,
    )
}

fn transform_note<'a>(
    source: &SourceNote,
    links: impl FnOnce() -> &'a NoteLinkIndex,
) -> SourceNote {
    let mut note = source.clone();
    if source.content.contains("[[") {
        let result = transform_wiki_links(
            &source.content,
            &source.source_file,
            &links().0,
            source.content_line_offset,
        );
        note.content = result.content;
        note.wiki_link_diagnostics = result.diagnostics;
        note.wiki_link_replacement_count = result.replacement_count;
    }
    // Diagnostics above refer to the unmodified source. Indexed passages
    // start later if the reader drops a title or leading blank lines.
    let (body, skipped_lines) = remove_duplicate_title(&note.content, &note.title);
    note.content = body;
    note.content_line_offset += skipped_lines;
    note
}

fn derive_note_fields(note: &mut SourceNote) {
    note.headings = extract_headings(&note.content);
    note.excerpt = create_excerpt(&note.content);
    let plain = strip_markdown(&note.content);
    note.word_count = plain.split_whitespace().count();
    note.reading_minutes = usize::max(1, note.word_count.div_ceil(220));
    note.search_text = create_search_text(note, plain);
}

fn list_markdown_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            entry.path() == root || !entry.file_name().to_string_lossy().starts_with('.')
        })
    {
        let entry = entry?;
        if entry.path() != root && entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.file_type().is_file()
            && matches!(
                entry.path().extension().and_then(|value| value.to_str()),
                Some("md" | "mdx")
            )
        {
            files.push(entry.path().to_owned());
        }
    }
    Ok(files)
}

fn read_note(
    section: &SectionDefinition,
    section_root: &Path,
    source_path: &Path,
    library_root: &Path,
    source_overrides: &BTreeMap<PathBuf, String>,
    stored_modified: Option<SystemTime>,
) -> Result<SourceNote> {
    let source = if let Some(markdown) = source_overrides.get(source_path) {
        Cow::Borrowed(markdown.as_str())
    } else if !source_overrides.is_empty()
        && let Some(markdown) = source_overrides.get(&source_path.canonicalize()?)
    {
        Cow::Borrowed(markdown.as_str())
    } else {
        Cow::Owned(
            fs::read_to_string(source_path)
                .with_context(|| format!("could not read {}", source_path.display()))?,
        )
    };
    let mut parsed =
        parse_markdown(&source).with_context(|| format!("{}", source_path.display()))?;
    if section.id == "people" {
        let status = first_string(parsed.frontmatter.get("status"));
        if let Some(frontmatter) = parsed.frontmatter.as_object_mut() {
            if status == "former" {
                frontmatter.insert("status".to_owned(), Value::String(status));
            } else {
                frontmatter.shift_remove("status");
            }
        }
    }
    let modified = match stored_modified {
        Some(time) => time,
        None => fs::metadata(source_path)?.modified()?,
    };
    // The body is a suffix. Its text may also occur inside the YAML.
    let header = &source[..source.len() - parsed.content.len()];
    let content_line_offset = header.matches('\n').count();
    let relative_path = slash_path(source_path.strip_prefix(section_root)?);
    let source_file = slash_path(source_path.strip_prefix(library_root)?);
    let (title, _) = note_title(&parsed.frontmatter, &parsed.content, &source_file);
    let id = source_note_id(&source_file, &parsed.frontmatter);
    let route = source_route(&source_file);
    let tags = normalize_list(parsed.frontmatter.get("tags"));
    let aliases = normalize_aliases(
        parsed
            .frontmatter
            .get("aliases")
            .or_else(|| parsed.frontmatter.get("alias")),
    );
    let status =
        normalize_person_status(&section.id, first_string(parsed.frontmatter.get("status")));
    let avatar_url = resolve_asset_url(parsed.frontmatter.get("avatar"), &source_file);
    let modified_at = note_modified_at(&parsed.frontmatter, modified);
    let content = parsed.content;

    Ok(SourceNote {
        calendar_color: if section.id == "events" {
            header
                .lines()
                .find_map(crate::calendar_mutations::color_comment)
        } else {
            None
        },
        task_source_revision: (section.id == "tasks")
            .then(|| crate::source_storage::source_revision(&source)),
        id,
        section: section.id.to_owned(),
        section_label: section.label.to_owned(),
        relative_path,
        source_file,
        route,
        title,
        excerpt: String::new(),
        headings: Vec::new(),
        tags,
        aliases,
        status,
        avatar_url,
        modified_at,
        word_count: 0,
        reading_minutes: 0,
        pinned: parsed
            .frontmatter
            .get("pinned")
            .or_else(|| parsed.frontmatter.get("favorite"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        content,
        outgoing_note_ids: Vec::new(),
        outgoing_link_occurrences: Vec::new(),
        backlink_note_ids: Vec::new(),
        backlinks: Vec::new(),
        related_note_ids: Vec::new(),
        content_line_offset,
        frontmatter: parsed.frontmatter,
        search_text: String::new(),
        wiki_link_diagnostics: Vec::new(),
        wiki_link_replacement_count: 0,
    })
}

pub(crate) fn normalize_aliases(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| first_string(Some(value)))
            .filter(|value| !value.is_empty())
            .collect(),
        Some(Value::String(value)) => value
            .trim_matches(['[', ']'])
            .split(',')
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn normalize_person_status(section: &str, status: String) -> String {
    if section != "people" {
        return status;
    }
    match status.as_str() {
        "" | "active" | "current" => String::new(),
        "inactive" => "former".to_owned(),
        _ => status,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleSource {
    Property(&'static str),
    Heading,
    FileName,
}

pub(crate) fn note_title(frontmatter: &Value, content: &str, file: &str) -> (String, TitleSource) {
    for key in ["name", "title"] {
        let value = first_string(frontmatter.get(key));
        if !value.is_empty() {
            return (value, TitleSource::Property(key));
        }
    }
    let heading = first_heading(content);
    if !heading.is_empty() {
        return (heading, TitleSource::Heading);
    }
    let name = file.rsplit('/').next().unwrap_or(file);
    let stem = name
        .strip_suffix(".md")
        .or_else(|| name.strip_suffix(".mdx"))
        .unwrap_or(name);
    let title = if file.starts_with("journal/") {
        stem.to_owned()
    } else {
        humanize(stem)
    };
    (title, TitleSource::FileName)
}

pub(crate) fn first_heading(content: &str) -> String {
    content
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .find(|line| !line.trim().is_empty())
        .and_then(|line| line.strip_prefix("# "))
        .map(clean_inline_markdown)
        .unwrap_or_default()
}

pub(crate) fn repeats_title(heading: &str, title: &str) -> bool {
    heading.trim() == title
        || normalize_lookup(&clean_inline_markdown(heading)) == normalize_lookup(title)
}

fn remove_duplicate_title(content: &str, title: &str) -> (String, usize) {
    let mut body = content.trim_end();
    let mut skipped = 0;
    let mut removed_title = false;
    while !body.is_empty() {
        let (line, rest) = body.split_once('\n').unwrap_or((body, ""));
        if !line.trim().is_empty() {
            if removed_title
                || !line
                    .strip_prefix("# ")
                    .is_some_and(|h| repeats_title(h, title))
            {
                break;
            }
            removed_title = true;
        }
        body = rest;
        skipped += 1;
    }
    (body.replace("\r\n", "\n"), skipped)
}

fn extract_headings(content: &str) -> Vec<Heading> {
    // JavaScript's `.` does not match its four line terminators unless the
    // dotAll flag is enabled. Rust's regex engine only excludes `\n`, so spell
    // the character class out to preserve the legacy compiler contract.
    let mut inside_fence = false;
    let mut seen = HashMap::<String, usize>::new();
    let mut headings = Vec::new();
    for (index, line) in content
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .enumerate()
    {
        if line.trim_start().starts_with("```") {
            inside_fence = !inside_fence;
            continue;
        }
        if inside_fence {
            continue;
        }
        let Some(captures) = HEADING_PATTERN.captures(line) else {
            continue;
        };
        let label = clean_inline_markdown(&captures[2]);
        let base_id = github_slug(&label);
        let occurrence = seen.entry(base_id.clone()).or_insert(0);
        let id = if *occurrence == 0 {
            base_id
        } else {
            format!("{}-{}", base_id, occurrence)
        };
        *occurrence += 1;
        headings.push(Heading {
            depth: captures[1].len(),
            label,
            id,
            line: index + 1,
        });
    }
    headings
}

/// The excerpt of a note without text to take one from.
pub const NO_EXCERPT: &str = "Open this note to read more.";

fn create_excerpt(content: &str) -> String {
    let mut inside_fence = false;
    for line in content.split('\n').map(|line| line.trim_end_matches('\r')) {
        if line.trim_start().starts_with("```") {
            inside_fence = !inside_fence;
            continue;
        }
        if inside_fence {
            continue;
        }
        let trimmed = line.trim();
        if trimmed.chars().count() <= 24 || EXCERPT_SKIP.is_match(trimmed) {
            continue;
        }
        // Array.find() in the JavaScript compiler stops at the first source
        // line that passes the structural predicate. If stripping that line
        // (for example, an image-only line) produces no text, the result is
        // the fallback rather than the next paragraph.
        let plain = if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            trimmed.to_owned()
        } else {
            strip_markdown(trimmed)
        };
        if plain.is_empty() {
            return NO_EXCERPT.to_owned();
        }
        if plain.chars().count() > 180 {
            return format!(
                "{}…",
                plain.chars().take(177).collect::<String>().trim_end()
            );
        }
        return plain;
    }
    NO_EXCERPT.to_owned()
}

fn resolve_asset_url(value: Option<&Value>, source_file: &str) -> String {
    let mut target = first_string(value);
    if target.is_empty() {
        return String::new();
    }
    if let Some(inner) = target
        .strip_prefix("[[")
        .and_then(|value| value.strip_suffix("]]"))
    {
        target = inner.split('|').next().unwrap_or(inner).to_owned();
    }
    if target.starts_with("data:")
        || target.starts_with("http://")
        || target.starts_with("https://")
    {
        return target;
    }
    if target.starts_with('/') {
        return uri_path(&target);
    }
    let normalized = normalize_path(&target);
    if normalized.starts_with("assets/") {
        return uri_path(&format!("/{normalized}"));
    }
    let source_directory = source_file
        .rsplit_once('/')
        .map(|(directory, _)| directory)
        .unwrap_or("");
    uri_path(&format!(
        "/content-assets/{}",
        normalize_path(&format!("{source_directory}/{normalized}"))
    ))
}

fn uri_path(value: &str) -> String {
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b";/?:@&=+$,-_.!~*'()#".contains(&byte) {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

fn normalize_path(value: &str) -> String {
    let mut parts = Vec::new();
    let normalized = value.replace('\\', "/");
    for part in normalized.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

impl CastleCompilation {
    /// An override is compiled before atomic replacement. Publish the new
    /// file's timestamp in every view, respecting explicit dates in the note.
    pub(crate) fn record_saved_metadata(
        &mut self,
        id: &str,
        metadata: &fs::Metadata,
    ) -> Result<()> {
        let i = self
            .source_notes
            .iter()
            .position(|note| note.id == id)
            .context("Missing edited note")?;
        let modified = note_modified_at(&self.source_notes[i].frontmatter, metadata.modified()?);
        if self.source_notes[i].modified_at != modified {
            Arc::make_mut(&mut self.source_notes[i])
                .modified_at
                .clone_from(&modified);
            Arc::make_mut(&mut self.compiled_notes[i])
                .modified_at
                .clone_from(&modified);
            self.knowledge_base.notes[i]
                .modified_at
                .clone_from(&modified);
            if self.source_notes[i].section == "tasks"
                && let Some(task) = self
                    .knowledge_base
                    .tasks
                    .iter_mut()
                    .find(|task| task.note_id == id)
            {
                task.modified_at = modified;
            }
        }
        Ok(())
    }
}

fn note_modified_at(frontmatter: &Value, modified: SystemTime) -> String {
    for key in ["updated", "modified"] {
        let value = first_string(frontmatter.get(key));
        if !value.is_empty() {
            return parse_or_original_datetime(&value);
        }
    }
    if first_string(frontmatter.get("type")) != "task" {
        let value = first_string(frontmatter.get("date"));
        if !value.is_empty() {
            return parse_or_original_datetime(&value);
        }
    }
    system_time_iso(modified)
}

fn parse_or_original_datetime(value: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|value| {
            value
                .with_timezone(&Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        })
        .unwrap_or_else(|_| {
            chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()
                .and_then(|date| date.and_hms_opt(0, 0, 0))
                .map(|date| {
                    date.and_utc()
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                })
                .unwrap_or_else(|| value.to_owned())
        })
}

fn system_time_iso(value: SystemTime) -> String {
    let duration = value
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let rounded_millis = duration.as_secs() * 1000
        + u64::from(duration.subsec_nanos()) / 1_000_000
        + u64::from(duration.subsec_nanos() % 1_000_000 >= 500_000);
    DateTime::<Utc>::from(SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(rounded_millis))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn looks_like_asset(value: &str) -> bool {
    castle_project::media_mime(value).is_some()
        || Path::new(value)
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|extension| {
                matches!(
                    extension.to_lowercase().as_str(),
                    "png" | "apng" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "avif" | "pdf"
                )
            })
}

fn update_note_connections(
    sources: &[Arc<SourceNote>],
    notes: &mut [Arc<SourceNote>],
    edits: Option<(&CastleCompilation, &HashSet<usize>)>,
) {
    let by_route = std::cell::LazyCell::new(|| {
        sources
            .iter()
            .enumerate()
            .map(|(index, note)| (note.route.as_str(), index))
            .collect::<HashMap<_, _>>()
    });
    let by_source = std::cell::LazyCell::new(|| {
        sources
            .iter()
            .enumerate()
            .map(|(index, note)| (note.source_file.as_str(), index))
            .collect::<HashMap<_, _>>()
    });
    let occurrences_for = |index: usize, note: &SourceNote| {
        let source_dir = note_directory(note);
        let mut occurrences = Vec::new();
        let mut position = crate::note_links::LinkPosition::default();
        let mut paragraph = backlinks::Paragraph::default();
        // Only reused compiled notes have occurrences here. Their rendered
        // text is identical, but a formerly missing link may now resolve.
        let mut cached = note.outgoing_link_occurrences.iter().peekable();
        let literals =
            std::cell::LazyCell::new(|| crate::markdown_math::literal_ranges(&note.content, false));
        for captures in MARKDOWN_LINK_PATTERN.captures_iter(&note.content) {
            let Some(link_match) = captures.get(0) else {
                continue;
            };
            let at = link_match.start();
            let href = captures[1].trim();
            if href.starts_with('#')
                || href.starts_with("http:")
                || href.starts_with("https:")
                || href.starts_with("mailto:")
                || href.starts_with("tel:")
            {
                continue;
            }
            let pathname = href
                .split(['#', '?'])
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            let target = if pathname.starts_with("/note/") {
                by_route.get(pathname).copied()
            } else if pathname.ends_with(".md") || pathname.ends_with(".mdx") {
                by_source
                    .get(normalize_path(&format!("{source_dir}/{pathname}")).as_str())
                    .copied()
            } else {
                None
            };
            if let Some(target) = target.filter(|target| *target != index) {
                while cached.next_if(|link| link.offset < at).is_some() {}
                if let Some(previous) = cached.next_if(|link| link.offset == at) {
                    occurrences.push(OutgoingLinkOccurrence {
                        target,
                        ..previous.clone()
                    });
                    continue;
                }
                if crate::markdown_math::contains_offset(&literals, at) {
                    continue;
                }
                let (line, column) =
                    position.advance(&note.content, at, |text| text.encode_utf16().count());
                occurrences.push(OutgoingLinkOccurrence {
                    target,
                    offset: at,
                    anchor_id: format!("link-occurrence-{line}-{column}"),
                    context: paragraph.sentence(&note.content, link_match),
                });
            }
        }
        occurrences
    };

    let mut affected = HashSet::new();
    if let Some((previous, changed)) = edits {
        for &index in changed {
            let old = &previous.compiled_notes[index];
            let note = Arc::make_mut(&mut notes[index]);
            note.outgoing_link_occurrences = occurrences_for(index, note);
            if old.outgoing_link_occurrences == note.outgoing_link_occurrences {
                note.outgoing_note_ids.clone_from(&old.outgoing_note_ids);
                note.backlink_note_ids.clone_from(&old.backlink_note_ids);
                note.backlinks.clone_from(&old.backlinks);
                note.related_note_ids.clone_from(&old.related_note_ids);
            } else {
                // Both sets of targets need new backlinks, including links
                // that kept their target but changed context or anchor.
                affected.insert(index);
                affected.extend(old.outgoing_link_occurrences.iter().map(|link| link.target));
                affected.extend(
                    note.outgoing_link_occurrences
                        .iter()
                        .map(|link| link.target),
                );
            }
        }
        if affected.is_empty() {
            return;
        }
    } else {
        for (index, note) in notes.iter_mut().enumerate() {
            let occurrences = occurrences_for(index, note);
            if occurrences != note.outgoing_link_occurrences {
                Arc::make_mut(note).outgoing_link_occurrences = occurrences;
            }
        }
    }

    let mut backlinks = vec![Vec::<usize>::new(); notes.len()];
    for (source, note) in notes.iter().enumerate() {
        for link in &note.outgoing_link_occurrences {
            let incoming = &mut backlinks[link.target];
            if incoming.last() != Some(&source) {
                incoming.push(source);
            }
        }
    }
    let mut by_directory = HashMap::<&str, Vec<usize>>::new();
    let mut by_section = HashMap::<&str, Vec<usize>>::new();
    for (index, note) in sources.iter().enumerate() {
        by_directory
            .entry(note_directory(note))
            .or_default()
            .push(index);
        by_section.entry(&note.section).or_default().push(index);
    }
    for index in 0..notes.len() {
        if edits.is_some() && !affected.contains(&index) {
            continue;
        }
        let mut seen = HashSet::new();
        let outgoing = notes[index]
            .outgoing_link_occurrences
            .iter()
            .map(|link| link.target)
            .filter(|&target| seen.insert(target))
            .collect::<Vec<_>>();
        let outgoing_note_ids = outgoing
            .iter()
            .map(|target| notes[*target].id.clone())
            .collect();
        let backlink_note_ids = backlinks[index]
            .iter()
            .map(|source| notes[*source].id.clone())
            .collect();
        let groups = backlinks[index]
            .iter()
            .map(|source| BacklinkGroup {
                source_note_id: notes[*source].id.clone(),
                occurrences: notes[*source]
                    .outgoing_link_occurrences
                    .iter()
                    .filter(|occurrence| occurrence.target == index)
                    .map(|occurrence| BacklinkOccurrence {
                        anchor_id: occurrence.anchor_id.clone(),
                        context: occurrence.context.clone(),
                    })
                    .collect(),
            })
            .collect();
        let mut related = outgoing
            .iter()
            .chain(backlinks[index].iter())
            .take(6)
            .copied()
            .collect::<Vec<_>>();
        for &candidate in by_directory[note_directory(&notes[index])]
            .iter()
            .chain(&by_section[notes[index].section.as_str()])
        {
            if related.len() >= 6 {
                break;
            }
            if candidate != index && !related.contains(&candidate) {
                related.push(candidate);
            }
        }
        let related_note_ids = related
            .into_iter()
            .map(|candidate| notes[candidate].id.clone())
            .collect();
        let current = &notes[index];
        if current.outgoing_note_ids == outgoing_note_ids
            && current.backlink_note_ids == backlink_note_ids
            && current.backlinks == groups
            && current.related_note_ids == related_note_ids
        {
            continue;
        }
        let note = Arc::make_mut(&mut notes[index]);
        note.outgoing_note_ids = outgoing_note_ids;
        note.backlink_note_ids = backlink_note_ids;
        note.backlinks = groups;
        note.related_note_ids = related_note_ids;
    }
}

fn note_directory(note: &SourceNote) -> &str {
    note.source_file
        .rsplit_once('/')
        .map(|(directory, _)| directory)
        .unwrap_or("")
}

fn create_search_text(note: &SourceNote, plain: String) -> String {
    let frontmatter = note
        .frontmatter
        .as_object()
        .map(|object| {
            object
                .values()
                .flat_map(|value| match value {
                    Value::Array(values) => values.iter().collect::<Vec<_>>(),
                    value => vec![value],
                })
                .map(js_string)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    [
        note.title.clone(),
        note.section_label.clone(),
        note.relative_path.clone(),
        note.aliases.join(" "),
        note.tags.join(" "),
        frontmatter,
        plain,
    ]
    .join(" ")
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}

fn js_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Array(values) => values.iter().map(js_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

fn create_note_resource(note: &SourceNote) -> Result<NoteResource> {
    let content = NoteContent {
        id: note.id.clone(),
        content: note.content.clone(),
        headings: note.headings.clone(),
        outgoing_note_ids: note.outgoing_note_ids.clone(),
        backlink_note_ids: note.backlink_note_ids.clone(),
        backlinks: note.backlinks.clone(),
        related_note_ids: note.related_note_ids.clone(),
    };
    let serialized = serde_json::to_vec(&content)?;
    let hash = format!("{:x}", Sha256::digest(serialized));
    let content_path = format!("/generated/notes/{hash}.json");
    Ok(NoteResource {
        content_path,
        content,
    })
}

fn to_catalog_note(note: &SourceNote, content_path: &str) -> CatalogNote {
    CatalogNote {
        id: note.id.clone(),
        section: note.section.clone(),
        section_label: note.section_label.clone(),
        relative_path: note.relative_path.clone(),
        source_file: note.source_file.clone(),
        route: note.route.clone(),
        title: note.title.clone(),
        excerpt: note.excerpt.clone(),
        tags: note.tags.clone(),
        aliases: note.aliases.clone(),
        status: note.status.clone(),
        avatar_url: note.avatar_url.clone(),
        modified_at: note.modified_at.clone(),
        content_path: content_path.to_owned(),
        word_count: note.word_count,
        reading_minutes: note.reading_minutes,
        pinned: note.pinned,
        sidebar: build_sidebar(note),
    }
}

fn list_asset_files(library_root: &Path) -> Result<Vec<PathBuf>> {
    let mut assets = Vec::new();
    for entry in WalkDir::new(library_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            entry.path() == library_root || !entry.file_name().to_string_lossy().starts_with('.')
        })
    {
        let entry = entry?;
        if entry.file_type().is_file() && looks_like_asset(&entry.file_name().to_string_lossy()) {
            assets.push(entry.path().to_owned());
        }
    }
    assets.sort();
    Ok(assets)
}

fn slash_path(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn duplicate_ids_fail_before_import_and_before_building_lookup_maps() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        let notes = source.join("notes");
        fs::create_dir_all(&notes)?;
        let project = root.path().join("test.castle");
        let options = CompileOptions::new(&source, root.path());
        fs::write(notes.join("b.md"), "---\nid: notes/a\n---\n# B\n")?;
        for first in ["# A\n", "---\nid: notes/a\n---\n# A\n"] {
            fs::write(notes.join("a.md"), first)?;
            for error in [
                import_project(&source, &project).unwrap_err(),
                compile_library(&options).unwrap_err(),
            ] {
                let message = error.to_string();
                assert!(
                    message.contains("notes/a.md") && message.contains("notes/b.md"),
                    "{message}"
                );
            }
            assert!(!project.exists());
            assert_eq!(fs::read_to_string(notes.join("a.md"))?, first);
        }
        Ok(())
    }

    #[test]
    fn colliding_slugs_have_distinct_routes_and_backlinks_after_insert_and_reopen() -> Result<()> {
        let root = tempfile::tempdir()?;
        let notes = root.path().join("notes");
        fs::create_dir(&notes)?;
        fs::write(notes.join("my note.md"), "# Spaced")?;
        fs::write(
            notes.join("links.md"),
            "# Links\n\n[[Spaced]] [[Hyphenated]]",
        )?;
        let mut options = CompileOptions::new(root.path(), root.path());
        let old = compile_library(&options)?;
        assert_eq!(old.source_notes[1].route, "/note/notes/my-note");
        let path = notes.join("my-note.md");
        fs::write(&path, "# Hyphenated")?;
        let path = path.canonicalize()?;
        let inserted = compile_added_source(&old, &path)?;
        assert_eq!(inserted.diagnostics.route_warnings.len(), 1);
        let links = &inserted.note_resources[0].content;
        assert_eq!(links.outgoing_note_ids, ["notes/my note", "notes/my-note"]);
        let targets = &inserted.compiled_notes[1..];
        assert_ne!(targets[0].route, targets[1].route);
        for note in targets {
            assert!(links.content.contains(&format!("]({})", note.route)));
            assert_eq!(note.backlink_note_ids, ["notes/links"]);
        }
        assert_eq!(
            visible_compilation(&inserted),
            visible_compilation(&compile_library(&options)?)
        );
        let body = "# Hyphenated\n\nRevised".to_owned();
        let edited = compile_source_override(&inserted, &path, body.clone())?;
        options.source_overrides.insert(path, body);
        assert_eq!(
            visible_compilation(&edited),
            visible_compilation(&compile_library(&options)?)
        );
        Ok(())
    }

    #[test]
    fn code_examples_and_math_are_opaque_to_wiki_links_and_backlinks() -> Result<()> {
        let root = tempfile::tempdir()?;
        let notes = root.path().join("notes");
        fs::create_dir(&notes)?;
        let examples = "~~~md\n[[B]] [B](b.md) [[Missing]]\n~~~\n\n````md\n```\n[[B]] [B](b.md)\n````\n\n`[B](b.md)` and $[[B]]$\n\n    [B](b.md)";
        fs::write(notes.join("a.md"), format!("# A\n\n{examples}\n\n[[C]]"))?;
        fs::write(notes.join("b.md"), "# B")?;
        fs::write(notes.join("c.md"), "# C")?;
        let compiled = compile_library(&CompileOptions::new(root.path(), root.path()))?;
        assert!(compiled.diagnostics.wiki_links.is_empty());
        assert_eq!(compiled.stats.wiki_link_replacement_count, 1);
        assert_eq!(
            compiled.compiled_notes[0].content,
            format!("{examples}\n\n[C](/note/notes/c)")
        );
        assert_eq!(compiled.compiled_notes[0].outgoing_note_ids, ["notes/c"]);
        assert!(compiled.compiled_notes[1].backlink_note_ids.is_empty());
        Ok(())
    }

    #[test]
    fn dense_backlinks_keep_sentence_context_and_utf16_columns() -> Result<()> {
        let root = tempfile::tempdir()?;
        let notes = root.path().join("notes");
        fs::create_dir(&notes)?;
        let mut body = "# A\n\n".to_owned();
        for i in 1..=200 {
            body.push_str(&format!("- 😀 [[B|Dr. B]] item {i}. More [B](b.md)!\n"));
        }
        body.push_str("\n- [[B]] one\n- [[B]] two\n  continued\n- [[B]] three");
        fs::write(notes.join("a.md"), body)?;
        fs::write(notes.join("b.md"), "# B")?;
        let compiled = compile_library(&CompileOptions::new(root.path(), root.path()))?;
        let links = &compiled.compiled_notes[1].backlinks[0].occurrences;
        assert_eq!(links.len(), 403);
        for (i, pair) in links[..400].as_chunks::<2>().0.iter().enumerate() {
            assert_eq!(pair[0].anchor_id, format!("link-occurrence-{}-6", i + 1));
            assert_eq!(pair[0].context, format!("- 😀 Dr. B item {}.", i + 1));
            assert_eq!(pair[1].context, "More B!");
        }
        assert_eq!(links[400].context, "- B one");
        assert_eq!(links[401].context, "- B two continued");
        assert_eq!(links[402].context, "- B three");
        Ok(())
    }

    #[test]
    fn preserves_url_punctuation_in_excerpts() {
        let url = "https://www.youtube.com/watch?v=Fw8JQ5Q-ZwU";
        assert_eq!(create_excerpt(&format!("# Video\n\n{url}\n")), url);
    }

    #[test]
    fn untyped_notes_in_record_locations_fail_before_domain_projection() -> Result<()> {
        for (file, expected) in [
            ("tasks/check.mdx", "task"),
            ("people/sam.md", "person"),
            ("events/2026/meet.md", "calendar_event"),
        ] {
            let root = tempfile::tempdir()?;
            let path = root.path().join(file);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, "# Ordinary note")?;
            let error =
                compile_library(&CompileOptions::new(root.path(), root.path())).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("{file}: type must be \"{expected}\"")
            );
        }
        Ok(())
    }

    #[test]
    fn library_collections_exclude_records_and_legacy_shortcuts() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        fs::create_dir_all(&library).unwrap();
        let options = CompileOptions::new(&library, root.path());
        let empty = compile_library(&options).unwrap();
        assert!(empty.knowledge_base.sections.is_empty());
        fs::create_dir(library.join("notes")).unwrap();
        let empty = compile_library(&options).unwrap();
        assert_eq!(empty.knowledge_base.sections.len(), 1);
        assert_eq!(empty.knowledge_base.sections[0].id, "notes");
        assert_eq!(empty.knowledge_base.sections[0].count, 0);

        for (file, markdown) in [
            ("notes/tasks/plan.md", "# Plan\n\n[[tasks/check]]"),
            (
                "tasks/check.md",
                "---\ntype: task\nschema_version: 1\nid: task_check\ntitle: Check\nstatus: todo\n---\n# Check",
            ),
            (
                "people/sam.md",
                "---\ntype: person\nschema_version: 1\nid: person_sam\nname: Sam\nalignment: [friend]\nrelation: positive\nknown_from: [unknown]\nlocation: unknown\n---\n# Sam",
            ),
            (
                "events/2026/meet.md",
                "---\ntype: calendar_event\nschema_version: 1\nid: event_meet\ndate: '2026-07-14'\nstart: '10:00'\nkind: work\n---\n# Meet",
            ),
            (
                "shortcuts/old/main.md",
                "This is no longer a shortcut collection.",
            ),
        ] {
            let path = library.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, markdown).unwrap();
        }

        let compiled = compile_library(&options).unwrap();
        let catalog = &compiled.knowledge_base;
        assert_eq!(
            catalog
                .sections
                .iter()
                .map(|section| section.id.as_str())
                .collect::<Vec<_>>(),
            ["notes"]
        );
        assert_eq!(catalog.folders.len(), 1);
        assert_eq!(catalog.folders[0].section_id, "notes");
        assert_eq!(catalog.folders[0].directory, ["tasks"]);
        assert_eq!(catalog.notes.len(), 4);
        assert_eq!(catalog.tasks[0].id, "task_check");
        assert_eq!(catalog.calendar_events[0].id, "event_meet");
        assert_eq!(compiled.relationship_graph["peopleCount"], 1);
        assert!(
            compiled.compiled_notes.iter().any(|note| {
                note.section == "notes" && note.outgoing_note_ids == ["task_check"]
            })
        );
        assert!(library.join("shortcuts/old/main.md").is_file());
    }

    #[test]
    fn parallel_reads_keep_resources_in_order_and_report_the_first_invalid_path() -> Result<()> {
        let root = tempfile::tempdir()?;
        let notes = root.path().join("notes");
        fs::create_dir(&notes)?;
        for i in 0..300 {
            fs::write(
                notes.join(format!("{i:03}.md")),
                format!("# Note {i}\n\nBody {i}"),
            )?;
        }
        let options = CompileOptions::new(root.path(), root.path());
        let library = compile_library(&options)?;
        assert_eq!(library.note_resources.len(), 300);
        for (i, resource) in library.note_resources.iter().enumerate() {
            assert_eq!(resource.content.id, format!("notes/{i:03}"));
            assert_eq!(resource.content.content, format!("Body {i}"));
            assert_eq!(library.knowledge_base.notes[i].id, resource.content.id);
            assert_eq!(library.search_index.entries[i].id, resource.content.id);
        }
        for file in ["299.md", "004.md"] {
            fs::write(notes.join(file), "---\ninvalid: [\n---\n")?;
        }
        assert!(
            compile_library(&options)
                .unwrap_err()
                .to_string()
                .ends_with("004.md")
        );
        Ok(())
    }

    #[test]
    fn incremental_edits_reuse_only_unchanged_domain_inputs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let library = root.path().join("library");
        let person = "---\ntype: person\nschema_version: 1\nid: person_sam\nname: Sam\nalignment: [friend]\nrelation: positive\nknown_from: [unknown]\nlocation: unknown\n---\n# Sam";
        let task = "---\ntype: task\nschema_version: 1\nid: task_check\ntitle: Check\nstatus: todo\n---\n# Check";
        let event = "---\ntype: calendar_event\nschema_version: 1\nid: event_meet\ndate: '2026-07-14'\nstart: '10:00'\nkind: work\n---\n# Meet";
        for (file, markdown) in [
            ("notes/a.md", "# A"),
            ("notes/owner.md", "# Owner"),
            ("people/sam.md", person),
            ("tasks/check.md", task),
            ("events/2026/meet.md", event),
        ] {
            let path = library.join(file);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, markdown)?;
        }
        let config = root.path().join("CONFIGURATION.md");
        fs::write(&config, "---\nowner:\n  note_id: notes/owner\n---\n")?;
        let mut options = CompileOptions::new(&library, root.path());
        let mut old = compile_library(&options)?;
        for (file, content, shared) in [
            ("notes/a.md", "# A\n\n[[people/sam]]".into(), true),
            ("tasks/check.md", task.replace("todo", "done"), true),
            ("events/2026/meet.md", event.replace("10:00", "12:00"), true),
            (
                "people/sam.md",
                person.replace("positive", "neutral"),
                false,
            ),
            (
                "notes/owner.md",
                "---\navatar: assets/owner.png\n---\n# Owner".into(),
                false,
            ),
        ] {
            let path = library.join(file).canonicalize()?;
            let next = compile_source_override(&old, &path, content.clone())?;
            options.source_overrides.insert(path, content);
            assert_eq!(
                Arc::ptr_eq(&old.relationship_graph, &next.relationship_graph),
                shared,
                "{file}"
            );
            assert_eq!(
                visible_compilation(&next),
                visible_compilation(&compile_library(&options)?)
            );
            old = next;
        }
        fs::write(&config, "---\nowner:\n  display_name: Another owner\n---\n")?;
        let path = library.join("notes/a.md").canonicalize()?;
        let next = compile_source_override(&old, &path, options.source_overrides[&path].clone())?;
        assert_eq!(
            visible_compilation(&next),
            visible_compilation(&compile_library(&options)?)
        );
        Ok(())
    }

    #[test]
    fn folder_totals_include_descendants_and_keep_similar_names_separate() -> Result<()> {
        let root = tempfile::tempdir()?;
        for file in [
            "notes/a/one.md",
            "notes/a/sub/two.mdx",
            "notes/ab/three.md",
            "wiki/a/four.md",
        ] {
            let path = root.path().join(file);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, "Body")?;
        }
        fs::create_dir(root.path().join("notes/empty"))?;
        let options = CompileOptions::new(root.path(), root.path());
        let catalog = compile_library(&options)?.knowledge_base;
        assert_eq!(
            catalog
                .sections
                .iter()
                .map(|s| (s.id.as_str(), s.count))
                .collect::<Vec<_>>(),
            [("wiki", 1), ("notes", 3)]
        );
        assert_eq!(
            catalog
                .folders
                .iter()
                .map(|f| (f.section_id.as_str(), f.directory.join("/"), f.note_count))
                .collect::<Vec<_>>(),
            [
                ("notes", "a".into(), 2),
                ("notes", "a/sub".into(), 1),
                ("notes", "ab".into(), 1),
                ("notes", "empty".into(), 0),
                ("wiki", "a".into(), 1),
            ]
        );
        Ok(())
    }

    #[test]
    fn includes_playlist_notes_as_an_ordinary_library_section() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        let playlists = library.join("playlists").join("visual_math");
        fs::create_dir_all(&playlists).unwrap();
        fs::write(
            playlists.join("linear_algebra.md"),
            "# Essence of linear algebra\n\nhttps://www.youtube.com/watch?v=Fw8JQ5Q-ZwU\n",
        )
        .unwrap();

        let compilation = compile_library(&CompileOptions::new(&library, root.path())).unwrap();

        assert!(
            compilation
                .knowledge_base
                .sections
                .iter()
                .any(|section| section.id == "playlists" && section.count == 1)
        );
        assert!(compilation.knowledge_base.notes.iter().any(|note| {
            note.section == "playlists"
                && note.relative_path == "visual_math/linear_algebra.md"
                && note.excerpt == "https://www.youtube.com/watch?v=Fw8JQ5Q-ZwU"
        }));
    }

    #[test]
    fn groups_backlink_occurrences_with_sentence_context_and_stable_anchors() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        let notes = library.join("notes");
        fs::create_dir_all(&notes).unwrap();
        fs::write(
            notes.join("a.md"),
            "# A\n\nOpening sentence. Zażółć 😀 [B](b.md) appears here. A second [B mention](b.md) closes the thought.\n\n$[x](b.md)$\n",
        )
        .unwrap();
        fs::write(notes.join("b.md"), "# B\n\nTarget body.\n").unwrap();

        let compilation = compile_library(&CompileOptions::new(&library, root.path())).unwrap();
        let source_id = compilation
            .knowledge_base
            .notes
            .iter()
            .find(|note| note.title == "A")
            .map(|note| note.id.as_str())
            .unwrap();
        let target = compilation
            .note_resources
            .iter()
            .find(|resource| {
                compilation
                    .knowledge_base
                    .notes
                    .iter()
                    .any(|note| note.title == "B" && note.id == resource.content.id)
            })
            .unwrap();
        let backlink = target.content.backlinks.first().unwrap();

        assert_eq!(backlink.source_note_id, source_id);
        assert_eq!(backlink.occurrences.len(), 2);
        assert_eq!(backlink.occurrences[0].context, "Zażółć 😀 B appears here.");
        assert_eq!(
            backlink.occurrences[1].context,
            "A second B mention closes the thought."
        );
        assert_ne!(
            backlink.occurrences[0].anchor_id,
            backlink.occurrences[1].anchor_id
        );
        assert!(
            backlink
                .occurrences
                .iter()
                .all(|occurrence| occurrence.anchor_id.starts_with("link-occurrence-"))
        );
    }

    #[test]
    fn incremental_source_compilation_matches_a_full_compilation() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        let notes = library.join("notes");
        fs::create_dir_all(&notes).unwrap();
        fs::write(notes.join("a.md"), "# A\n\n[[b]]\n").unwrap();
        fs::write(notes.join("b.md"), "# B\n\nInitial body.\n").unwrap();
        let previous = compile_library(&CompileOptions::new(&library, root.path())).unwrap();
        let source_path = notes.join("a.md").canonicalize().unwrap();
        let markdown = "# A\n\nA changed body without the old link.\n".to_owned();
        let overrides = BTreeMap::from([(source_path, markdown)]);

        let incremental = compile_source_overrides(&previous, &overrides).unwrap();
        let mut options = CompileOptions::new(&library, root.path());
        options.source_overrides = overrides;
        let full = compile_library(&options).unwrap();

        assert_eq!(
            visible_compilation(&incremental),
            visible_compilation(&full)
        );
    }

    #[test]
    fn incremental_compilation_refreshes_link_context_and_shares_unaffected_resources() -> Result<()>
    {
        let root = tempfile::tempdir()?;
        let notes = root.path().join("notes");
        fs::create_dir(&notes)?;
        for (file, markdown) in [
            ("a.md", "# A\n\nSee [[B]]."),
            ("b.md", "# B\n\nOriginal."),
            ("c.md", "# C\n\nLinks to [A](a.md)."),
            ("d.md", "# D\n\nIndependent."),
        ] {
            fs::write(notes.join(file), markdown)?;
        }
        let mut options = CompileOptions::new(root.path(), root.path());
        let original = compile_library(&options)?;
        let before = visible_compilation(&original);
        let mut previous = original.clone();
        let a = notes.join("a.md").canonicalize()?;
        let b = notes.join("b.md").canonicalize()?;
        for (source, target) in [
            (
                "# A\n\nSee [[B]].\n\nAdded a paragraph.",
                "# B\n\nNew body.",
            ),
            (
                "# A\n\nNow see [[B]] twice and [B](b.md).",
                "# B\n\nNew body.",
            ),
            ("# A\n\nSee [[C]].", "# B\n\nSee [[C]] too."),
            ("# A\n\nNo more links.", "# B\n\nSee [[C]] too."),
        ] {
            options.source_overrides = BTreeMap::from([
                (a.clone(), source.to_owned()),
                (b.clone(), target.to_owned()),
            ]);
            let next = compile_source_overrides(&previous, &options.source_overrides)?;
            assert_eq!(
                visible_compilation(&next),
                visible_compilation(&compile_library(&options)?)
            );
            assert!(Arc::ptr_eq(&original.note_links, &next.note_links));
            assert!(Arc::ptr_eq(
                &original.source_files_by_note_id,
                &next.source_files_by_note_id
            ));
            assert!(Arc::ptr_eq(
                &original.note_resources[3],
                &next.note_resources[3]
            ));
            previous = next;
        }
        assert_eq!(visible_compilation(&original), before);
        Ok(())
    }

    #[test]
    fn inserting_and_retitling_notes_rechecks_targets_and_shares_unaffected_content() -> Result<()>
    {
        let root = tempfile::tempdir()?;
        let notes = root.path().join("notes");
        fs::create_dir_all(&notes)?;
        fs::create_dir(root.path().join("tasks"))?;
        fs::create_dir(root.path().join("wiki"))?;
        fs::write(
            notes.join("before.md"),
            "# Before\n\n[[Future]] and [after](z.md).",
        )?;
        fs::write(notes.join("z.md"), "# Last\n\n[New](middle.md)")?;
        fs::write(root.path().join("wiki/other.md"), "# Other\n\nIndependent.")?;
        fs::write(
            root.path().join("tasks/check.md"),
            "---\ntype: task\nschema_version: 1\nid: task_check\ntitle: Check\nstatus: todo\n---\n# Check\n\nSee [[notes/middle]].",
        )?;
        let mut options = CompileOptions::new(root.path(), root.path());
        let original = compile_library(&options)?;
        let old_view = visible_compilation(&original);
        let path = notes.join("middle.md");
        fs::write(&path, "# Future\n\nSee [[Last]].")?;
        let path = path.canonicalize()?;
        let inserted = compile_added_source(&original, &path)?;
        assert_eq!(
            visible_compilation(&inserted),
            visible_compilation(&compile_library(&options)?)
        );
        assert!(
            inserted.knowledge_base.tasks[0]
                .description
                .contains("Future")
        );
        let resource = |c: &CastleCompilation| {
            Arc::clone(
                c.note_resources
                    .iter()
                    .find(|r| r.content.id == "wiki/other")
                    .unwrap(),
            )
        };
        assert!(Arc::ptr_eq(&resource(&inserted), &resource(&original)));
        let mut previous = inserted;
        for markdown in [
            "# Different\n\nNow see [[Before]].",
            "---\naliases: [Future]\n---\n# Different",
            "---\nid: another_id\n---\n# Last",
        ] {
            options
                .source_overrides
                .insert(path.clone(), markdown.to_owned());
            let next = compile_source_override(&previous, &path, markdown.to_owned())?;
            assert_eq!(
                visible_compilation(&next),
                visible_compilation(&compile_library(&options)?)
            );
            assert!(Arc::ptr_eq(&resource(&next), &resource(&original)));
            previous = next;
        }
        assert_eq!(visible_compilation(&original), old_view);
        Ok(())
    }

    #[test]
    fn first_wiki_link_builds_the_index_and_alias_edits_replace_it() -> Result<()> {
        let root = tempfile::tempdir()?;
        let notes = root.path().join("notes");
        fs::create_dir(&notes)?;
        fs::write(notes.join("a.md"), "# A")?;
        fs::write(notes.join("b.md"), "---\naliases: [Harbor]\n---\n# B")?;
        let mut options = CompileOptions::new(root.path(), root.path());
        let plain = compile_library(&options)?;
        assert!(plain.note_links.get().is_none());
        options.source_overrides.insert(
            notes.join("a.md").canonicalize()?,
            "# A\n\n[[Harbor]]".into(),
        );
        let linked = compile_source_overrides(&plain, &options.source_overrides)?;
        assert_eq!(
            linked.note_resources[0].content.outgoing_note_ids,
            ["notes/b"]
        );
        assert!(plain.note_resources[1].content.backlinks.is_empty());
        let path = notes.join("b.md").canonicalize()?;
        let renamed = compile_source_override(&linked, &path, "# B".into())?;
        options.source_overrides.insert(path, "# B".into());
        assert_eq!(
            visible_compilation(&renamed),
            visible_compilation(&compile_library(&options)?)
        );
        assert!(
            renamed
                .note_links()
                .resolve("Harbor", false, "notes/a.md")
                .is_none()
        );
        assert!(
            linked
                .note_links()
                .resolve("Harbor", false, "notes/a.md")
                .is_some()
        );
        Ok(())
    }

    fn visible_compilation(compilation: &CastleCompilation) -> Value {
        let mut knowledge_base = serde_json::to_value(&compilation.knowledge_base).unwrap();
        knowledge_base["generatedAt"] = json!("normalized");
        let mut search_index = serde_json::to_value(&compilation.search_index).unwrap();
        search_index["generatedAt"] = json!("normalized");
        json!({
            "knowledgeBase": knowledge_base,
            "searchIndex": search_index,
            "relationshipGraph": compilation.relationship_graph.as_ref(),
            "noteResources": compilation.note_resources.iter().map(|resource| json!({
                "contentPath": resource.content_path,
                "content": resource.content,
            })).collect::<Vec<_>>(),
            "diagnostics": compilation.diagnostics,
            "stats": compilation.stats,
            "sourceFiles": compilation.source_files_by_note_id.as_ref(),
        })
    }
}
