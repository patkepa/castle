//! Serve the one selected document to an isolated child web view. The web
//! process gets no file URL, directory grant, local server or Castle commands.
use std::{
    cell::Cell,
    path::{Component, Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use gpui::{AnyElement, Bounds, Context, Pixels, Task, Window, canvas, prelude::*};
use percent_encoding::percent_decode_str;
use url::Url;
use wry::{
    WebView,
    http::{Method, Request, Response},
};

use super::{CastleApp, is_html, read_preview};
use crate::ui::media::webview;

const SCHEME: &str = "castlepreview";
const PAGE: &str = "castlepreview://local/preview.html";
// Generated reports often have inline charts and controls. Keep the scripts
// local and bar network requests, form submissions, frames and plug-ins.
const POLICY: &str = "default-src 'none'; base-uri 'none'; form-action 'none'; \
    script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob:; media-src 'self' data: blob:; font-src 'self' data:; \
    connect-src 'self'";

pub(super) struct Document {
    directory: PathBuf,
    url: Url,
    bytes: Vec<u8>,
}

impl Document {
    /// The caller has resolved the file against the checkout or original folder.
    pub(super) fn load(path: PathBuf, suffix: &str) -> Result<Self> {
        ensure!(is_html(&path), "Choose an HTML file.");
        let bytes = read_preview(&path).context("Couldn’t load this HTML file.")?;
        let url = Url::parse(PAGE)?.join(suffix)?;
        Ok(Self {
            directory: path.parent().context("Invalid preview path.")?.to_owned(),
            url,
            bytes,
        })
    }

    fn asset(&self, path: &str) -> Option<(&'static str, Vec<u8>)> {
        let name = percent_decode_str(path.strip_prefix('/')?)
            .decode_utf8()
            .ok()?;
        let relative = Path::new(name.as_ref());
        if !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return None;
        }
        let file = self.directory.join(relative).canonicalize().ok()?;
        if !file.starts_with(&self.directory) || !file.is_file() {
            return None;
        }
        // Check the resolved extension too, so a link can't serve arbitrary
        // project text under a different name.
        let mime = asset_type(relative)?;
        if asset_type(&file)? != mime {
            return None;
        }
        Some((mime, read_preview(&file).ok()?))
    }

    fn response(&self, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
        let uri = request.uri();
        let resource = if request.method() != Method::GET
            || uri.scheme_str() != Some(SCHEME)
            || uri.authority().map(|a| a.as_str()) != Some("local")
        {
            None
        } else if uri.path() == self.url.path() {
            Some(("text/html; charset=utf-8", self.bytes.clone()))
        } else {
            self.asset(uri.path())
        };
        let response = Response::builder()
            .header("Content-Security-Policy", POLICY)
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff");
        match resource {
            Some((mime, data)) => response.header("Content-Type", mime).body(data),
            None => response.status(404).body(Vec::new()),
        }
        .expect("fixed preview response headers")
    }
}

fn asset_type(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "css" => "text/css",
            "js" | "mjs" => "text/javascript",
            "png" | "apng" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "svg" => "image/svg+xml",
            "webp" => "image/webp",
            "avif" => "image/avif",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            _ => return castle_runtime::media_mime(path.to_str()?),
        },
    )
}

pub(super) struct Page {
    view: WebView,
    bounds: Cell<Option<Bounds<Pixels>>>,
    _events: Task<()>,
}

impl Page {
    pub(super) fn open(
        document: Document,
        window: &Window,
        cx: &mut Context<CastleApp>,
    ) -> Result<Rc<Self>> {
        let document = Arc::new(document);
        let background = cx.background_executor().clone();
        let (escape, events) = async_channel::bounded(1);
        let view = webview::builder()?
            .with_general_autofill_enabled(false)
            .with_devtools(false)
            .with_url(document.url.as_str())
            .with_navigation_handler(|address| address.split(['?', '#']).next() == Some(PAGE))
            .with_asynchronous_custom_protocol(SCHEME.into(), move |_, request, responder| {
                let document = document.clone();
                background
                    .spawn(async move {
                        responder.respond(document.response(&request));
                    })
                    .detach();
            })
            // WebKit can have keyboard focus instead of GPUI.
            .with_initialization_script(
                "addEventListener('keydown', e => {
                    if (e.isTrusted && e.key === 'Escape' && !e.defaultPrevented)
                        window.ipc.postMessage('escape');
                });",
            )
            .with_ipc_handler(move |request| {
                if request.body() == "escape" {
                    let _ = escape.try_send(());
                }
            })
            .build_as_child(window)
            .context("Couldn’t open the HTML preview.")?;
        let events = cx.spawn_in(window, async move |app, cx| {
            #[cfg(target_os = "linux")]
            while events.is_empty() {
                webview::pump(cx.background_executor()).await;
            }
            if events.recv().await.is_ok() {
                let _ = app.update_in(cx, |app, window, cx| {
                    app.close_chat_preview(window, cx);
                });
            }
        });
        Ok(Rc::new(Self {
            view,
            bounds: Cell::new(None),
            _events: events,
        }))
    }

    fn hide(&self) {
        if self.bounds.take().is_some() {
            let _ = self.view.set_visible(false);
            let _ = self.view.focus_parent();
        }
    }

    pub(super) fn surface(self: &Rc<Self>, app: &CastleApp) -> AnyElement {
        // Child views composite above GPUI, even when the inspector is clipped.
        let covered = !app.can_navigate_from_shell()
            || app.editor.is_some()
            || (app.view_settings.narrow && app.sidebar_visible());
        let page = Rc::downgrade(self);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let Some(page) = page.upgrade() else { return };
                let visible = bounds.intersect(&window.content_mask().bounds);
                if covered
                    || visible.is_empty()
                    || window
                        .context_stack()
                        .iter()
                        .any(|key| key.contains("PopupMenu") || key.contains("PopoverContent"))
                {
                    page.hide();
                    return;
                }
                let visible = crate::ui::zoom::native_bounds(visible, cx);
                if page.bounds.get() == Some(visible) {
                    return;
                }
                let rect = wry::Rect {
                    position: wry::dpi::LogicalPosition::new(
                        f32::from(visible.origin.x),
                        f32::from(visible.origin.y),
                    )
                    .into(),
                    size: wry::dpi::LogicalSize::new(
                        f32::from(visible.size.width),
                        f32::from(visible.size.height),
                    )
                    .into(),
                };
                if page.view.set_bounds(rect).is_err() {
                    page.hide();
                } else if page.bounds.replace(Some(visible)).is_none() {
                    let _ = page.view.set_visible(true);
                }
            },
        )
        .size_full()
        .into_any_element()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn serves_the_selected_page_and_its_local_assets_only() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().canonicalize().unwrap().join("report");
        fs::create_dir_all(directory.join("assets")).unwrap();
        let page = directory.join("demo.HTM");
        fs::write(&page, "<h1>Passed</h1>").unwrap();
        fs::write(directory.join("assets/main theme.css"), "h1{color:lime}").unwrap();
        fs::write(directory.join("other.html"), "another page").unwrap();
        fs::write(directory.join("private.txt"), "a note").unwrap();
        fs::write(temp.path().join("elsewhere.js"), "outside").unwrap();
        symlink("../elsewhere.js", directory.join("link.js")).unwrap();
        symlink("private.txt", directory.join("notes.css")).unwrap();

        let document = Document::load(page, "?run=1#summary").unwrap();
        assert_eq!(document.url.as_str(), format!("{PAGE}?run=1#summary"));
        let get = |url: &str| document.response(&Request::get(url).body(vec![]).unwrap());
        let main = get(PAGE);
        assert_eq!(main.headers()["Content-Type"], "text/html; charset=utf-8");
        assert_eq!(main.headers()["Content-Security-Policy"], POLICY);
        assert_eq!(main.body(), b"<h1>Passed</h1>");
        let css = get("castlepreview://local/assets/main%20theme.css?v=2");
        assert_eq!(css.headers()["Content-Type"], "text/css");
        assert_eq!(css.body(), b"h1{color:lime}");
        for url in [
            "https://local/preview.html",
            "castlepreview://remote/preview.html",
            "castlepreview://local/other.html",
            "castlepreview://local/private.txt",
            "castlepreview://local/%2E%2E/elsewhere.js",
            "castlepreview://local/%2fetc/elsewhere.js",
            "castlepreview://local/link.js",
            "castlepreview://local/notes.css",
        ] {
            assert_eq!(get(url).status(), 404, "{url}");
        }
        let post = Request::post(PAGE).body(vec![]).unwrap();
        assert_eq!(document.response(&post).status(), 404);
    }
}
