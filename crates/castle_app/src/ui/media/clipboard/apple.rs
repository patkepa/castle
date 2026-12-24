use gpui::{Image, ImageFormat};
use objc2_foundation::{NSArray, NSString};

// Pick one representation of a copied image. Prefer the original animated
// formats over their static preview, and compressed images over TIFF.
fn representation(
    types: &NSArray<NSString>,
    data: impl Fn(&NSString) -> Option<Vec<u8>>,
) -> Option<Image> {
    for (name, format) in [
        ("com.compuserve.gif", ImageFormat::Gif),
        ("org.webmproject.webp", ImageFormat::Webp),
        ("public.png", ImageFormat::Png),
        ("public.jpeg", ImageFormat::Jpeg),
        ("public.tiff", ImageFormat::Tiff),
        ("com.microsoft.bmp", ImageFormat::Bmp),
        ("public.svg-image", ImageFormat::Svg),
    ] {
        let kind = NSString::from_str(name);
        if types.containsObject(&kind)
            && let Some(bytes) = data(&kind)
            && !bytes.is_empty()
        {
            return Some(Image::from_bytes(format, bytes));
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn item_image(item: &objc2_app_kit::NSPasteboardItem) -> Option<Image> {
    let types = item.types();
    // Let GPUI handle Finder copies, including multiple selected files.
    if types.containsObject(&NSString::from_str("public.file-url")) {
        return None;
    }
    representation(&types, |kind| Some(item.dataForType(kind)?.to_vec()))
}

#[cfg(target_os = "macos")]
pub(super) fn image() -> Option<Image> {
    let board = objc2_app_kit::NSPasteboard::generalPasteboard();
    board
        .pasteboardItems()?
        .iter()
        .find_map(|item| item_image(&item))
}

#[cfg(target_os = "ios")]
pub(super) fn image() -> Option<Image> {
    let board = objc2_ui_kit::UIPasteboard::generalPasteboard();
    // SAFETY: GPUI invokes paste actions on the UIKit main thread.
    let types = unsafe { board.pasteboardTypes() };
    representation(&types, |kind| {
        Some(board.dataForPasteboardType(kind)?.to_vec())
    })
    .or_else(|| {
        // SAFETY: Same main-thread access. UIKit can also supply a UIImage
        // when the producer didn't publish one of the encoded formats.
        let image = unsafe { board.image() }?;
        Some(Image::from_bytes(
            ImageFormat::Png,
            image.png_representation()?.to_vec(),
        ))
    })
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn reads_a_browser_image_even_when_the_url_is_listed_first() {
    use objc2_app_kit::NSPasteboardItem;
    use objc2_foundation::NSData;

    // This item is private to the test and never touches the general pasteboard.
    let item = NSPasteboardItem::new();
    let url = NSString::from_str("https://example.test/garden.png");
    assert!(item.setString_forType(&url, &NSString::from_str("public.utf8-plain-text")));
    assert!(item.setString_forType(&url, &NSString::from_str("public.url")));
    assert!(item_image(&item).is_none());
    let mut buffer = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(2, 1)
        .write_to(&mut buffer, image::ImageFormat::Png)
        .unwrap();
    let data = NSData::with_bytes(buffer.get_ref());
    assert!(item.setData_forType(&data, &NSString::from_str("public.png")));
    let image = item_image(&item).unwrap();
    assert_eq!(image.format(), ImageFormat::Png);
    assert_eq!(image.bytes(), buffer.get_ref());
}
