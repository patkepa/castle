//! Reuse GPUI's decoded image and fit calculation. Picking a pixel never
//! captures another window, reloads a file or samples outside the image.
use super::{Drawing, OpenCanvas, Pixels, Point, Tool, canvas};
use gpui::{Bounds, ImgResourceLoader, ObjectFit, RenderImage, Resource, prelude::*};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc};

#[derive(Clone, Default)]
pub(super) struct Images(Rc<RefCell<HashMap<String, Image>>>);

struct Image {
    pixels: Arc<RenderImage>,
    bounds: Bounds<Pixels>,
}

impl Image {
    fn color(&self, at: Point<Pixels>) -> Option<u32> {
        if !self.bounds.contains(&at) {
            return None;
        }
        let size = self.pixels.size(0);
        let (w, h) = (usize::from(size.width), usize::from(size.height));
        let offset = at - self.bounds.origin;
        let x = (offset.x / self.bounds.size.width * w as f32) as usize;
        let y = (offset.y / self.bounds.size.height * h as f32) as usize;
        if x >= w || y >= h {
            return None;
        }
        let i = 4 * (y * w + x);
        let &[b, g, r, a] = self.pixels.as_bytes(0)?.get(i..i + 4)? else {
            return None;
        };
        (a > 0).then_some(u32::from_be_bytes([0, r, g, b]))
    }
}

impl Drawing {
    pub(in crate::ui::canvas) fn image_for_picker(
        &self,
        id: &str,
        path: &std::path::Path,
    ) -> Option<impl IntoElement + use<>> {
        (self.tool == Some(Tool::Pick)).then(|| {
            let images = self.images.clone();
            let id = id.to_owned();
            let resource = Resource::from(PathBuf::from(path));
            canvas(
                move |bounds, window, cx| {
                    if let Some(Ok(pixels)) = window.get_asset::<ImgResourceLoader>(&resource, cx) {
                        let bounds = ObjectFit::Contain.get_bounds(bounds, pixels.size(0));
                        images.0.borrow_mut().insert(id, Image { pixels, bounds });
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full()
        })
    }

    pub(super) fn clear_images(&self) {
        self.images.0.borrow_mut().clear();
    }
}

impl OpenCanvas {
    pub(super) fn pick_background(&self, at: Point<Pixels>) -> u32 {
        let Some(node) = self.widget_at(self.canvas_world_point(Some(at))) else {
            return crate::theme::CANVAS;
        };
        if let Some(color) = self
            .drawing
            .images
            .0
            .borrow()
            .get(&node.id)
            .and_then(|image| image.color(at))
        {
            return color;
        }
        super::super::edges::canvas_color(node.text("color"), crate::theme::BUTTON)
    }
}

#[test]
fn eyedropper_reads_scaled_bgra_pixels_and_skips_empty_space() {
    use gpui::{point, px, size};
    let pixels = image::RgbaImage::from_raw(2, 1, vec![0x11, 0x22, 0x33, 255, 0, 0, 0, 0]).unwrap();
    let image = Image {
        pixels: Arc::new(RenderImage::new([image::Frame::new(pixels)])),
        bounds: Bounds::new(point(px(10.), px(20.)), size(px(160.), px(80.))),
    };
    assert_eq!(image.color(point(px(88.), px(60.))), Some(0x332211));
    assert_eq!(image.color(point(px(91.), px(60.))), None);
    assert_eq!(image.color(point(px(9.), px(60.))), None);
    assert_eq!(image.color(point(px(10.), px(101.))), None);
}
