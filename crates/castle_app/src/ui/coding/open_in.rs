//! Open the chat's current working directory in a local Mac application.
use super::{
    view::{row, thread_item, thread_menu_item},
    *,
};
use crate::{
    theme::MUTED,
    ui::{controls::toolbar_button, icons::icon},
};
use gpui::{Anchor, RenderImage, StyledImage, img};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use objc2_app_kit::NSWorkspace;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_foundation::NSString;
use std::{path::Path, process::Command, sync::Arc};

// Launch Services can find apps outside /Applications and distinguish release channels.
const TOOLS: &[(&str, &str)] = &[
    ("Visual Studio Code", "com.microsoft.VSCode"),
    (
        "Visual Studio Code Insiders",
        "com.microsoft.VSCodeInsiders",
    ),
    ("Zed", "dev.zed.Zed"),
    ("Zed Preview", "dev.zed.Zed-Preview"),
    ("Cursor", "com.todesktop.230313mzl4w4u92"),
    ("Windsurf", "com.exafunction.windsurf"),
    ("Sublime Text", "com.sublimetext.4"),
    ("Nova", "com.panic.Nova"),
    ("IntelliJ IDEA", "com.jetbrains.intellij"),
    ("RustRover", "com.jetbrains.rustrover"),
    ("WebStorm", "com.jetbrains.WebStorm"),
    ("Xcode", "com.apple.dt.Xcode"),
    ("Ghostty", "com.mitchellh.ghostty"),
    ("iTerm", "com.googlecode.iterm2"),
    ("Terminal", "com.apple.Terminal"),
    ("Finder", "com.apple.finder"),
];

#[derive(Default)]
struct AppIcons(HashMap<&'static str, Option<Arc<RenderImage>>>);
impl gpui::Global for AppIcons {}

fn app_icon(workspace: &NSWorkspace, path: &NSString) -> Option<Arc<RenderImage>> {
    // Ask for a menu-sized rendition. The full icon can contain dozens of bitmaps.
    const SIDE: usize = 40;
    let bounds = CGRect::new(CGPoint::ZERO, CGSize::new(SIDE as f64, SIDE as f64));
    let icon = workspace.iconForFile(path);
    let mut proposed = bounds;
    // SAFETY: AppKit may adjust its copy of the proposed rectangle. No hints are passed.
    let image = unsafe { icon.CGImageForProposedRect_context_hints(&mut proposed, None, None) }?;
    let space = CGColorSpace::new_device_rgb()?;
    let mut pixels = image::RgbaImage::new(SIDE as u32, SIDE as u32);
    // SAFETY: The RGBA buffer has SIDE rows of SIDE * 4 bytes and outlives the context.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            SIDE,
            SIDE,
            8,
            SIDE * 4,
            Some(&space),
            CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0,
        )
    }?;
    CGContext::draw_image(Some(&context), bounds, Some(&image));
    drop(context);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        gpui::swap_rgba_pa_to_bgra(pixel);
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

impl CastleApp {
    pub(super) fn code_open_in(&self, thread: &Thread, cx: &Context<Self>) -> impl IntoElement {
        let key = thread.key();
        let app = cx.weak_entity();
        toolbar_button("code-open-in")
            .debug_selector(|| "code-open-in".into())
            .accessibility_label("Open in")
            .when_some(thread.place(), |button, place| {
                button.tooltip(format!(
                    "Open {} in another application",
                    place.path().display()
                ))
            })
            .child("Open in")
            .child(icon("chevron-down", 12, MUTED))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let mut menu = menu.min_w(px(210.)).max_h(px(420.)).scrollable(true);
                let workspace = NSWorkspace::sharedWorkspace();
                let icons = &mut cx.default_global::<AppIcons>().0;
                for &(label, id) in TOOLS {
                    let Some(path) = workspace
                        .URLForApplicationWithBundleIdentifier(&NSString::from_str(id))
                        .and_then(|url| url.path())
                    else {
                        continue;
                    };
                    let image = icons
                        .entry(id)
                        .or_insert_with(|| app_icon(&workspace, &path))
                        .clone();
                    let item = PopupMenuItem::element(move |_, _| {
                        row()
                            .when_some(image.clone(), |row, image| {
                                row.child(img(image).size(px(20.)).grayscale(true))
                            })
                            .child(label)
                    })
                    .accessibility_label(label);
                    let path = PathBuf::from(path.to_string());
                    menu = menu.item(thread_menu_item(&app, key, item, move |app, _, cx| {
                        app.open_code_in(Some(path.clone()), cx);
                    }));
                }
                menu.separator().item(thread_item(
                    &app,
                    key,
                    "Other application…",
                    |app, _, cx| app.open_code_in(None, cx),
                ))
            })
    }

    fn open_code_in(&self, application: Option<PathBuf>, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        let key = thread.key();
        let Some(folder) = thread.place().cloned() else {
            return;
        };
        let path = folder.path().to_owned();
        cx.spawn(async move |this, cx| {
            if let Err(error) = open(folder, application, cx).await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(thread) = app.coding.threads.iter_mut().find(|t| {
                        t.key() == key && t.place().is_some_and(|place| place.path() == path)
                    }) {
                        thread.notice = Some(format!("Couldn’t open folder. {error}"));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

async fn open(
    folder: Workspace,
    application: Option<PathBuf>,
    cx: &gpui::AsyncApp,
) -> anyhow::Result<()> {
    let application = match application {
        Some(path) => path,
        None => {
            let request = cx.update(|cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Choose application".into()),
                })
            });
            let Some(path) = request.await??.and_then(|mut paths| paths.pop()) else {
                return Ok(());
            };
            path
        }
    };
    cx.background_spawn(async move {
        let output = launch_command(&folder, &application)?.output()?;
        anyhow::ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(())
    })
    .await
}

fn launch_command(folder: &Workspace, application: &Path) -> anyhow::Result<Command> {
    folder.verify()?;
    anyhow::ensure!(
        application
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
            && application.is_dir(),
        "Choose a Mac application (.app)."
    );
    let mut command = Command::new("/usr/bin/open");
    command.arg("-a").arg(application).arg(folder.path());
    Ok(command)
}

#[test]
fn launch_preserves_the_exact_folder_and_rejects_a_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("Zed Preview.app");
    let path = temp.path().join("project & tests");
    std::fs::create_dir(&app).unwrap();
    std::fs::create_dir(&path).unwrap();
    let folder = Workspace::open(&path).unwrap();
    let command = launch_command(&folder, &app).unwrap();
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            std::ffi::OsStr::new("-a"),
            app.as_os_str(),
            folder.path().as_os_str()
        ]
    );
    std::fs::rename(&path, temp.path().join("old")).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(launch_command(&folder, &app).is_err());
}
