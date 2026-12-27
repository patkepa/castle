use resvg::{
    tiny_skia::{Path, Pixmap, Transform},
    usvg::{self, ImageHrefResolver, Node, Tree},
};

/// Named SVG layers, parsed once in their authored coordinate system.
/// External and embedded raster image references are disabled.
pub struct Artwork(Tree);

impl Artwork {
    /// Load SVG bytes without reading files or consulting system fonts.
    pub fn from_svg(bytes: &[u8]) -> Result<Self, usvg::Error> {
        let options = usvg::Options {
            image_href_resolver: ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..Default::default()
        };
        Tree::from_data(bytes, &options).map(Self)
    }

    /// Get an individual untransformed vector path for a mask or fill.
    pub fn path(&self, id: &str) -> Option<&Path> {
        match self.0.node_by_id(id)? {
            Node::Path(path) => Some(path.data()),
            _ => None,
        }
    }

    /// Paint one named layer at its original pivot. Returns false if the
    /// layer is missing or has no drawable bounds.
    pub fn draw(&self, image: &mut Pixmap, id: &str, transform: Transform) -> bool {
        let Some(node) = self.0.node_by_id(id) else {
            return false;
        };
        let Some(bounds) = node.abs_layer_bounding_box() else {
            return false;
        };
        // render_node places the bounding box at zero. Restore the authored pivot.
        resvg::render_node(
            node,
            transform.pre_translate(bounds.x(), bounds.y()),
            &mut image.as_mut(),
        )
        .is_some()
    }
}
