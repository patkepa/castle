//! Links to notes, images, equations and footnote numbers inside a line.

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use castle_runtime::{AppSnapshot, Atom, ResolvedNoteLink};
use gpui::{AnyElement, App, Pixels, SharedString, WeakEntity, Window, div, prelude::*, px, rgb};
use gpui_kit::base::text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, markdown_ast,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

use super::{Numbering, Room};
use crate::{
    theme::*,
    ui::{CastleApp, reading::LINK_LINE},
};

const NAME: &str = "castle-object";

/// Where the note is, for everything that depends on more than its text.
#[derive(Clone)]
pub(in crate::ui::note_editor) struct Host {
    pub(in crate::ui::note_editor) app: WeakEntity<CastleApp>,
    pub(in crate::ui::note_editor) note_id: String,
    pub(in crate::ui::note_editor) source_file: String,
    pub(in crate::ui::note_editor) snapshot: Option<Arc<AppSnapshot>>,
    /// The width of the page's text, as the bits of an `f32`.
    page_width: Arc<AtomicU32>,
}

struct Object {
    kind: Kind,
    room: Room,
}

enum Kind {
    Math {
        latex: SharedString,
        display: bool,
        is_alone: bool,
    },
    Link(SharedString),
    Footnote(SharedString),
    Asset {
        address: String,
        alt: String,
        /// Whether it is all there is in its paragraph.
        is_alone: bool,
    },
}

impl Host {
    pub(in crate::ui) fn new(
        app: WeakEntity<CastleApp>,
        note_id: String,
        source_file: String,
        snapshot: Option<Arc<AppSnapshot>>,
    ) -> Self {
        Self {
            app,
            note_id,
            source_file,
            snapshot,
            page_width: Arc::new(AtomicU32::new(700_f32.to_bits())),
        }
    }

    /// For a note outside of any library.
    #[cfg(test)]
    pub(in crate::ui::note_editor) fn detached(source_file: &str) -> Self {
        Self::new(
            WeakEntity::new_invalid(),
            String::new(),
            source_file.to_owned(),
            None,
        )
    }

    /// Returns whether it was another width before.
    pub(in crate::ui::note_editor) fn set_page_width(&self, width: Pixels) -> bool {
        let width = f32::from(width).to_bits();
        self.page_width.swap(width, Ordering::Relaxed) != width
    }

    pub(super) fn extensions(&self) -> Arc<MarkdownExtensions> {
        Arc::new(MarkdownExtensions::default().plugin(Objects(self.clone())))
    }

    pub(in crate::ui::note_editor) fn resolve(
        &self,
        target: &str,
        embed: bool,
    ) -> Option<ResolvedNoteLink> {
        self.snapshot
            .as_ref()?
            .resolve_note_link(target, embed, &self.source_file)
    }

    pub(in crate::ui::note_editor) fn label(
        &self,
        target: &str,
        label: Option<&str>,
        embed: bool,
    ) -> SharedString {
        note_label(target, label, self.resolve(target, embed).as_ref())
    }

    pub(super) fn object(
        &self,
        atom: &Atom,
        is_alone: bool,
        room: Room,
        numbering: &Numbering,
    ) -> MarkdownNode {
        let asset = |address: String, alt: &str| Kind::Asset {
            address,
            alt: alt.to_owned(),
            is_alone,
        };
        let (kind, name) = match atom {
            Atom::Math { latex, display } => {
                let latex = SharedString::from(latex.clone());
                (
                    Kind::Math {
                        latex: latex.clone(),
                        display: *display,
                        is_alone,
                    },
                    latex,
                )
            }
            Atom::Footnote { label } => {
                let number = numbering.footnote(label);
                let name = format!("Footnote {number}").into();
                (Kind::Footnote(number), name)
            }
            Atom::Image { alt, address, .. } => (asset(address.clone(), alt), alt.clone().into()),
            Atom::NoteLink {
                target,
                label,
                embed,
            } => {
                let resolved = self.resolve(target, *embed);
                if let Some(ResolvedNoteLink::Asset { source_file }) = &resolved {
                    let alt = label.as_deref().unwrap_or_default();
                    (
                        asset(asset_address(source_file), alt),
                        target.clone().into(),
                    )
                } else {
                    let label = note_label(target, label.as_deref(), resolved.as_ref());
                    (Kind::Link(label.clone()), label)
                }
            }
        };
        MarkdownNode::new(NAME, Object { kind, room })
            .text(name.clone())
            .accessibility_label(name)
    }
}

/// What a note link says, as the compiler has it.
fn note_label(
    target: &str,
    label: Option<&str>,
    resolved: Option<&ResolvedNoteLink>,
) -> SharedString {
    let (note, heading) = target.split_once('#').unwrap_or((target, ""));
    let title = match resolved {
        Some(ResolvedNoteLink::Note { title, .. }) => title.as_str(),
        _ => "",
    };
    [label.unwrap_or_default(), heading, title, note, target]
        .into_iter()
        .map(str::trim)
        .find(|label| !label.is_empty())
        .unwrap_or("Link")
        .to_owned()
        .into()
}

/// The address of a file of the library, from its root.
fn asset_address(source_file: &str) -> String {
    source_file.split('/').fold(String::new(), |path, part| {
        format!("{path}/{}", utf8_percent_encode(part, NON_ALPHANUMERIC))
    })
}

struct Objects(Host);

impl MarkdownPlugin for Objects {
    fn name(&self) -> &str {
        NAME
    }

    /// The document brings its objects itself.
    fn parse(&self, _: &markdown_ast::Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        None
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let Host {
            app,
            note_id,
            page_width,
            ..
        } = &self.0;
        let page_width = px(f32::from_bits(page_width.load(Ordering::Relaxed)));
        let Object { kind, room } = node.data()?;
        let width = room.width(page_width);
        Some(match kind {
            Kind::Math {
                latex,
                display,
                is_alone,
            } => crate::ui::markdown::math::inline(
                latex,
                *display,
                *is_alone,
                context.font_size(),
                width,
                cx,
            ),
            Kind::Link(label) => InlineElement::new(
                div()
                    .max_w(width)
                    .line_height(context.line_height())
                    .underline()
                    .text_decoration_color(rgb(LINK_LINE))
                    .cursor_pointer()
                    .child(label.clone()),
            ),
            Kind::Footnote(number) => InlineElement::new(
                div()
                    .h(context.line_height())
                    .px(px(1.))
                    .text_xs()
                    .line_height(px(14.))
                    .text_color(rgb(MUTED))
                    .cursor_pointer()
                    .child(number.clone()),
            ),
            Kind::Asset {
                address,
                alt,
                is_alone,
            } => {
                let drawn = app
                    .update(cx, |app, cx| {
                        app.note_asset(note_id, address, alt, *is_alone, cx)
                    })
                    .unwrap_or_else(|_| caption(address, alt));
                InlineElement::new(if *is_alone {
                    div().w(width).child(drawn)
                } else {
                    div().max_w(width).child(drawn)
                })
            }
        })
    }
}

fn caption(address: &str, alt: &str) -> AnyElement {
    let caption = if alt.is_empty() { address } else { alt };
    div()
        .text_color(rgb(MUTED))
        .child(caption.to_owned())
        .into_any_element()
}
