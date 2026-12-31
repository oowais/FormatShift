//! Minimal original PDF writer (image → PDF).
//!
//! Hand-rolled to keep the app dependency-light: JPEG images are embedded
//! as-is (`/DCTDecode` passthrough), other images are embedded as
//! zlib-compressed RGB (`/FlateDecode`). One image per page.

use crate::error::{Error, Result};
use std::io::Write;
use std::path::Path;

/// Page geometry for image → PDF.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageSize {
    /// Page matches the image size (1 px = 1 pt).
    Fit,
    /// A4: 595.28 x 841.89 pt.
    A4,
    /// US Letter: 612 x 792 pt.
    Letter,
}

impl PageSize {
    fn dimensions(self, image_width: u32, image_height: u32) -> (f64, f64) {
        match self {
            PageSize::Fit => (image_width as f64, image_height as f64),
            PageSize::A4 => (595.28, 841.89),
            PageSize::Letter => (612.0, 792.0),
        }
    }
}

/// How image data is embedded in the PDF.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImageKind {
    /// Original JPEG bytes, passed through with /DCTDecode (RGB).
    Jpeg,
    /// Original grayscale JPEG bytes, passed through with /DCTDecode.
    JpegGray,
    /// Raw RGB bytes, zlib-compressed with /FlateDecode.
    RgbFlate,
    /// Raw gray bytes, zlib-compressed with /FlateDecode.
    GrayFlate,
}

/// One image to place on one page.
#[derive(Debug)]
pub struct ImageEntry {
    pub width: u32,
    pub height: u32,
    pub kind: ImageKind,
    pub data: Vec<u8>,
}

/// Write a single- or multi-page PDF with one image per page.
pub fn write_pdf(images: &[ImageEntry], page_size: PageSize, output: &Path) -> Result<()> {
    if images.is_empty() {
        return Err(Error::InvalidInput(
            "no images to write into the PDF".to_string(),
        ));
    }

    // Object numbering: 1 = catalog, 2 = pages, then per image
    // (image, content, page) triples starting at 3.
    let mut objects: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut page_ids = Vec::new();

    for (i, img) in images.iter().enumerate() {
        let image_id = 3 + (i as u32) * 3;
        let content_id = image_id + 1;
        let page_id = image_id + 2;
        page_ids.push(page_id);

        let (filter, color_space) = match img.kind {
            ImageKind::Jpeg => ("/DCTDecode", "/DeviceRGB"),
            ImageKind::JpegGray => ("/DCTDecode", "/DeviceGray"),
            ImageKind::RgbFlate => ("/FlateDecode", "/DeviceRGB"),
            ImageKind::GrayFlate => ("/FlateDecode", "/DeviceGray"),
        };
        let mut image_obj = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {} /BitsPerComponent 8 /Filter {} /Length {} >>\nstream\n",
            img.width,
            img.height,
            color_space,
            filter,
            img.data.len()
        )
        .into_bytes();
        image_obj.extend_from_slice(&img.data);
        image_obj.extend_from_slice(b"\nendstream");
        objects.push((image_id, image_obj));

        let (page_w, page_h) = page_size.dimensions(img.width, img.height);
        // Fit the image inside the page, preserving aspect ratio.
        let scale = if page_size == PageSize::Fit {
            1.0
        } else {
            (page_w / img.width as f64).min(page_h / img.height as f64)
        };
        let draw_w = img.width as f64 * scale;
        let draw_h = img.height as f64 * scale;
        let x = (page_w - draw_w) / 2.0;
        let y = (page_h - draw_h) / 2.0;

        let content = format!(
            "q\n{:.2} 0 0 {:.2} {:.2} {:.2} cm\n/Im{} Do\nQ\n",
            draw_w, draw_h, x, y, i
        );
        objects.push((
            content_id,
            format!(
                "<< /Length {} >>\nstream\n{}endstream",
                content.len(),
                content
            )
            .into_bytes(),
        ));
        objects.push((
            page_id,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /XObject << /Im{} {} 0 R >> >> /Contents {} 0 R >>",
                page_w, page_h, i, image_id, content_id
            )
            .into_bytes(),
        ));
    }

    let kids = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    objects.push((1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()));
    objects.push((
        2,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids,
            images.len()
        )
        .into_bytes(),
    ));

    objects.sort_by_key(|(id, _)| *id);

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = vec![0; objects.len() + 1];
    for (id, body) in &objects {
        offsets[*id as usize] = out.len();
        out.extend_from_slice(format!("{} 0 obj\n", id).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref_pos = out.len();
    let count = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {count}\n").as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets.iter().skip(1) {
        out.extend_from_slice(format!("{:010} 00000 n \n", offset).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            count, xref_pos
        )
        .as_bytes(),
    );

    let mut file = std::fs::File::create(output)?;
    file.write_all(&out)?;
    Ok(())
}

/// Parse a JPEG's SOF marker for dimensions and component count.
/// Returns (width, height, components). Components: 1 = gray, 3 = YCbCr,
/// 4 = CMYK (unsupported for passthrough).
pub fn jpeg_info(data: &[u8]) -> Option<(u32, u32, u8)> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut pos = 2;
    while pos + 4 <= data.len() {
        if data[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let marker = data[pos + 1];
        // Standalone markers without a length field.
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            pos += 2;
            continue;
        }
        if pos + 4 > data.len() {
            return None;
        }
        let len = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as usize;
        if len < 2 || pos + 2 + len > data.len() {
            return None;
        }
        // SOF0/1/2 (baseline, extended, progressive).
        if matches!(marker, 0xC0..=0xC2) && len >= 8 {
            let height = u16::from_be_bytes([data[pos + 5], data[pos + 6]]) as u32;
            let width = u16::from_be_bytes([data[pos + 7], data[pos + 8]]) as u32;
            let components = data[pos + 9];
            return Some((width, height, components));
        }
        pos += 2 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_jpeg_sof() {
        // Minimal JFIF header with a SOF0 marker: 2x3 px, 3 components.
        let mut jpeg = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00,
        ];
        jpeg.extend_from_slice(&[0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
        jpeg.extend_from_slice(&[
            0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x03, 0x00, 0x02, 0x03, 0x01, 0x11, 0x00, 0x02,
            0x11, 0x01, 0x03, 0x11, 0x01,
        ]);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(jpeg_info(&jpeg), Some((2, 3, 3)));
        assert_eq!(jpeg_info(b"not a jpeg"), None);
    }

    #[test]
    fn writes_a_valid_single_page_pdf() {
        let dir = std::env::temp_dir().join(format!("formatshift-pdf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("out.pdf");

        // 2x2 red RGB image, zlib-compressed.
        let rgb = [255u8, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0];
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&rgb).unwrap();
        let data = encoder.finish().unwrap();

        write_pdf(
            &[ImageEntry {
                width: 2,
                height: 2,
                kind: ImageKind::RgbFlate,
                data,
            }],
            PageSize::Fit,
            &out,
        )
        .unwrap();

        let bytes = std::fs::read(&out).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(bytes.windows(5).any(|w| w == b"%%EOF"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Type /Catalog"));
        assert!(text.contains("/Count 1"));
        assert!(!text.contains("/DCTDecode"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
