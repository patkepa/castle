//! Core Graphics reads the PDF on demand. Only the worker handling the current
//! request owns the document, including while it measures the pages.
use super::{Layout, RasterSize};
use gpui::RenderImage;
use objc2_core_foundation::{CFRetained, CFURL, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGPDFBox, CGPDFDocument, CGPDFPage, CGRectIntersection,
};
use std::path::Path;

pub(super) struct Document(CFRetained<CGPDFDocument>);

// SAFETY: A CGPDFDocument may be used on a background thread, but concurrent
// access is unsafe. We move the sole handle into each job and never share it
// or let a CGPDFPage escape the job.
unsafe impl Send for Document {}

impl Document {
    pub(super) fn open(path: &Path) -> Result<(Self, Layout), &'static str> {
        let url = CFURL::from_file_path(path).ok_or("PDF unavailable")?;
        let document = CGPDFDocument::with_url(Some(&url)).ok_or("Could not read PDF")?;
        if !CGPDFDocument::is_unlocked(Some(&document)) {
            return Err("Password-protected PDF");
        }
        let count = CGPDFDocument::number_of_pages(Some(&document));
        if count == 0 {
            return Err("PDF has no pages");
        }
        let ratios = (1..=count).map(|number| {
            let page = CGPDFDocument::page(Some(&document), number)?;
            let bounds = CGRectIntersection(
                CGPDFPage::box_rect(Some(&page), CGPDFBox::CropBox),
                CGPDFPage::box_rect(Some(&page), CGPDFBox::MediaBox),
            );
            let size = bounds.size;
            if bounds.is_empty() {
                return None;
            }
            Some(
                if CGPDFPage::rotation_angle(Some(&page)).rem_euclid(180) == 90 {
                    size.width / size.height
                } else {
                    size.height / size.width
                },
            )
        });
        let layout = Layout::new(ratios);
        Ok((Self(document), layout))
    }

    pub(super) fn render(&mut self, index: usize, size: RasterSize) -> Option<RenderImage> {
        let page = CGPDFDocument::page(Some(&self.0), index + 1)?;
        let space = CGColorSpace::new_device_rgb()?;
        let RasterSize { width, height } = size;
        // White paper, in GPUI's native BGRA order.
        let mut pixels = image::RgbaImage::from_pixel(width, height, image::Rgba([255; 4]));
        // SAFETY: The buffer is exactly height rows of width * 4 bytes, and
        // remains exclusively borrowed until the bitmap context is dropped.
        let context = unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                width as usize,
                height as usize,
                8,
                width as usize * 4,
                Some(&space),
                CGImageByteOrderInfo::Order32Little.0 | CGImageAlphaInfo::PremultipliedFirst.0,
            )
        }?;
        let bounds = CGRect::new(CGPoint::ZERO, CGSize::new(width.into(), height.into()));
        let transform =
            CGPDFPage::drawing_transform(Some(&page), CGPDFBox::CropBox, bounds, 0, true);
        CGContext::concat_ctm(Some(&context), transform);
        CGContext::draw_pdf_page(Some(&context), Some(&page));
        drop(context);
        Some(RenderImage::new([image::Frame::new(pixels)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizes_each_page_upright_using_its_crop_box_and_rotation() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/canvas/field_notes.pdf");
        let (mut document, layout) = Document::open(&path).unwrap();
        assert_eq!(layout.pages.len(), 3);
        // The middle page has /Rotate 90. The last has a smaller, offset crop box.
        for (index, (height, bgra)) in [
            (450, [37, 69, 192, 255]),
            (200, [157, 101, 23, 255]),
            (300, [105, 121, 24, 255]),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!((layout.pages[index].height * 0.3).round() as u32, height);
            let image = document
                .render(index, RasterSize { width: 300, height })
                .unwrap();
            let bytes = image.as_bytes(0).unwrap();
            let pixel = |x: usize, y: usize| &bytes[(y * 300 + x) * 4..][..4];
            assert_eq!(pixel(150, 6), bgra);
            assert_eq!(pixel(150, height as usize - 6), [255; 4]);
        }
    }
}
