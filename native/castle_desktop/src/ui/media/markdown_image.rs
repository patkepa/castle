use std::{path::PathBuf, sync::Arc};

use gpui::{AnyElement, App, IntoElement, Pixels, RenderOnce, Window, img, prelude::*};

use super::image_decode::{DecodedImage, local_image_source};

pub(in crate::ui) fn remote_markdown_image(
    image: Arc<DecodedImage>,
    max_height: Option<Pixels>,
) -> impl IntoElement {
    RemoteMarkdownImage { image, max_height }
}

#[derive(IntoElement)]
struct RemoteMarkdownImage {
    image: Arc<DecodedImage>,
    max_height: Option<Pixels>,
}

impl RenderOnce for RemoteMarkdownImage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        if self.image.svg.is_some() {
            return super::svg_animation::render(&self.image, self.max_height, _window, _cx);
        }
        img(self.image.source())
            .id(("remote-markdown-image", self.image.first().id.0))
            .max_w_full()
            .when_some(self.max_height, |image, height| image.max_h(height))
            .into_any_element()
    }
}

pub(in crate::ui) fn local_markdown_image(
    path: PathBuf,
    max_height: Option<Pixels>,
    fallback: Option<Box<dyn Fn() -> AnyElement>>,
) -> impl IntoElement {
    LocalMarkdownImage {
        path: path.into(),
        max_height,
        fallback,
    }
}

#[derive(IntoElement)]
struct LocalMarkdownImage {
    path: Arc<std::path::Path>,
    max_height: Option<Pixels>,
    fallback: Option<Box<dyn Fn() -> AnyElement>>,
}

impl RenderOnce for LocalMarkdownImage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let source = local_image_source(self.path.clone());
        #[cfg(target_os = "macos")]
        let source = if is_svg(&self.path) {
            match _window.use_asset::<LocalSvg>(&self.path, _cx) {
                Some(Some(image)) if image.svg.is_some() => {
                    return super::svg_animation::render(&image, self.max_height, _window, _cx);
                }
                Some(Some(image)) => image.source(),
                Some(None) => source,
                None => gpui::ImageSource::from(|_: &mut Window, _: &mut App| None),
            }
        } else {
            source
        };
        img(source)
            .id(self.path)
            .max_w_full()
            .when_some(self.max_height, |image, height| image.max_h(height))
            .when_some(self.fallback, |image, fallback| {
                image.with_fallback(fallback)
            })
            .into_any_element()
    }
}

#[cfg(target_os = "macos")]
struct LocalSvg;

#[cfg(target_os = "macos")]
impl gpui::Asset for LocalSvg {
    type Source = Arc<std::path::Path>;
    type Output = Option<Arc<DecodedImage>>;

    #[expect(
        clippy::manual_async_fn,
        reason = "The Send future cannot capture the app context"
    )]
    fn load(
        path: Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            use super::svg::{MAX_SVG_BYTES, decode};
            use std::{fs::File, io::Read};

            let mut bytes = Vec::new();
            File::open(path.as_ref())
                .ok()?
                .take(MAX_SVG_BYTES + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() as u64 > MAX_SVG_BYTES {
                return None;
            }
            decode(&bytes, None).ok()
        }
    }
}

#[cfg(target_os = "macos")]
fn is_svg(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}
