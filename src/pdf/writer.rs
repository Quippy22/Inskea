use super::page_builder::escape_pdf_text;
use super::PdfPage;
use std::io::Write;

/// Builds a valid multi-page PDF 1.4 document from a collection of [`PdfPage`]s.
pub fn build_pdf(pages: &[PdfPage], title: &str) -> Vec<u8> {
    if pages.is_empty() {
        return Vec::new();
    }

    let est_size: usize = pages
        .iter()
        .map(|p| {
            p.contents.len()
                + p.images
                    .iter()
                    .map(|im| im.jpeg_data.len() + 256)
                    .sum::<usize>()
                + p.opacities.len() * 64
                + 512
        })
        .sum::<usize>()
        + 1024;
    let mut buf = Vec::with_capacity(est_size);
    let mut offsets = Vec::with_capacity(pages.len() * 3 + 8);

    // 1. PDF Header
    buf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let num_pages = pages.len();

    // Fixed Objects:
    // 1: Catalog
    // 2: Pages root
    // 3: Font /F1 (Helvetica)
    // 4: Font /F2 (Helvetica-Bold)
    // Dynamic Objects per page: page_obj_id, contents_obj_id, image_obj_ids...
    let mut next_obj_id = 5;
    struct PageLayout {
        page_id: usize,
        contents_id: usize,
        image_ids: Vec<usize>,
    }

    let mut layouts = Vec::with_capacity(num_pages);
    for page in pages {
        let page_id = next_obj_id;
        next_obj_id += 1;
        let contents_id = next_obj_id;
        next_obj_id += 1;

        let mut image_ids = Vec::with_capacity(page.images.len());
        for _ in &page.images {
            image_ids.push(next_obj_id);
            next_obj_id += 1;
        }
        layouts.push(PageLayout {
            page_id,
            contents_id,
            image_ids,
        });
    }

    // 2. Object 1: Catalog
    offsets.push(buf.len());
    let _ = write!(
        buf,
        "1 0 obj\n<<\n  /Type /Catalog\n  /Pages 2 0 R\n>>\nendobj\n"
    );

    // 3. Object 2: Pages root
    offsets.push(buf.len());
    let mut kids = String::new();
    for layout in &layouts {
        use std::fmt::Write as _;
        let _ = write!(kids, "{} 0 R ", layout.page_id);
    }
    let _ = write!(
        buf,
        "2 0 obj\n<<\n  /Type /Pages\n  /Kids [{kids}]\n  /Count {num_pages}\n>>\nendobj\n"
    );

    // 4. Object 3: Font /F1 (Helvetica)
    offsets.push(buf.len());
    let _ = write!(
        buf,
        "3 0 obj\n<<\n  /Type /Font\n  /Subtype /Type1\n  /BaseFont /Helvetica\n  /Encoding /WinAnsiEncoding\n>>\nendobj\n"
    );

    // 5. Object 4: Font /F2 (Helvetica-Bold)
    offsets.push(buf.len());
    let _ = write!(
        buf,
        "4 0 obj\n<<\n  /Type /Font\n  /Subtype /Type1\n  /BaseFont /Helvetica-Bold\n  /Encoding /WinAnsiEncoding\n>>\nendobj\n"
    );

    // 6. Page objects, contents streams, and image XObjects
    for (i, page) in pages.iter().enumerate() {
        let layout = &layouts[i];

        let mut ext_gstates = String::new();
        for (idx, &op) in page.opacities.iter().enumerate() {
            use std::fmt::Write as _;
            let _ = writeln!(
                ext_gstates,
                "      /GS{} << /Type /ExtGState /ca {:.2} /CA {:.2} >>",
                idx, op, op
            );
        }

        let mut xobjects = String::new();
        for (img_idx, img) in page.images.iter().enumerate() {
            use std::fmt::Write as _;
            let img_obj_id = layout.image_ids[img_idx];
            let _ = writeln!(xobjects, "      /Im{} {} 0 R", img.id, img_obj_id);
        }

        // Page Object
        offsets.push(buf.len());
        let _ = write!(
            buf,
            "{} 0 obj\n<<\n  /Type /Page\n  /Parent 2 0 R\n  /MediaBox [0 0 {:.2} {:.2}]\n  /Resources <<\n    /ProcSet [/PDF /Text /ImageC]\n    /Font <<\n      /F1 3 0 R\n      /F2 4 0 R\n    >>\n    /ExtGState <<\n{}\n    >>\n    /XObject <<\n{}\n    >>\n  >>\n  /Contents {} 0 R\n>>\nendobj\n",
            layout.page_id,
            page.width_pt,
            page.height_pt,
            ext_gstates,
            xobjects,
            layout.contents_id
        );

        // Contents Object
        offsets.push(buf.len());
        let _ = write!(
            buf,
            "{} 0 obj\n<<\n  /Length {}\n>>\nstream\n",
            layout.contents_id,
            page.contents.len()
        );
        buf.extend_from_slice(&page.contents);
        buf.extend_from_slice(b"\nendstream\nendobj\n");

        // Image Objects
        for (img_idx, img) in page.images.iter().enumerate() {
            let img_obj_id = layout.image_ids[img_idx];
            offsets.push(buf.len());
            let _ = write!(
                buf,
                "{} 0 obj\n<<\n  /Type /XObject\n  /Subtype /Image\n  /Width {}\n  /Height {}\n  /ColorSpace /DeviceRGB\n  /BitsPerComponent 8\n  /Filter /DCTDecode\n  /Length {}\n>>\nstream\n",
                img_obj_id,
                img.width,
                img.height,
                img.jpeg_data.len()
            );
            buf.extend_from_slice(&img.jpeg_data);
            buf.extend_from_slice(b"\nendstream\nendobj\n");
        }
    }

    let info_id = next_obj_id;
    next_obj_id += 1;

    // 7. Document Info Dictionary (indirect object per PDF 1.4 Table 3.13)
    let escaped_title = escape_pdf_text(title);
    offsets.push(buf.len());
    let _ = write!(
        buf,
        "{info_id} 0 obj\n<<\n  /Title ({escaped_title})\n  /Producer (Inskea)\n>>\nendobj\n"
    );

    // 8. Cross-Reference Table
    let xref_offset = buf.len();
    let total_objs = next_obj_id; // 1..=total_objs-1
    let _ = write!(buf, "xref\n0 {total_objs}\n0000000000 65535 f \n");
    for offset in &offsets {
        let _ = write!(buf, "{offset:010} 00000 n \n");
    }

    // 9. Trailer
    let _ = write!(
        buf,
        "trailer\n<<\n  /Size {total_objs}\n  /Root 1 0 R\n  /Info {info_id} 0 R\n>>\nstartxref\n{xref_offset}\n%%EOF\n"
    );

    buf
}
