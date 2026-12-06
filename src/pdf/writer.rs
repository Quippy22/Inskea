use super::page_builder::escape_pdf_text;
use super::PdfPage;

#[inline]
fn push_usize(buf: &mut Vec<u8>, mut value: usize) {
    let mut digits = [0u8; 20];
    let mut idx = digits.len();
    loop {
        idx -= 1;
        digits[idx] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    buf.extend_from_slice(&digits[idx..]);
}

#[inline]
fn push_u32(buf: &mut Vec<u8>, value: u32) {
    push_usize(buf, value as usize);
}

#[inline]
fn push_f2(buf: &mut Vec<u8>, v: f64) {
    let scaled = (v * 100.0).round();
    if !scaled.is_finite() || scaled.abs() > 9e15 {
        use std::io::Write;
        let _ = write!(buf, "{v:.2}");
        return;
    }
    let mut n = scaled as i64;
    if n < 0 {
        buf.push(b'-');
        n = -n;
    }
    let int_part = (n / 100) as usize;
    let frac = (n % 100) as u8;
    push_usize(buf, int_part);
    buf.push(b'.');
    buf.push(b'0' + frac / 10);
    buf.push(b'0' + frac % 10);
}

#[inline]
fn push_xref_entry(buf: &mut Vec<u8>, mut offset: usize) {
    let mut entry = *b"0000000000 00000 n \n";
    let mut idx = 10;
    while idx > 0 && offset > 0 {
        idx -= 1;
        entry[idx] = b'0' + (offset % 10) as u8;
        offset /= 10;
    }
    buf.extend_from_slice(&entry);
}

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
    buf.extend_from_slice(b"1 0 obj\n<<\n  /Type /Catalog\n  /Pages 2 0 R\n>>\nendobj\n");

    // 3. Object 2: Pages root
    offsets.push(buf.len());
    buf.extend_from_slice(b"2 0 obj\n<<\n  /Type /Pages\n  /Kids [");
    for layout in &layouts {
        push_usize(&mut buf, layout.page_id);
        buf.extend_from_slice(b" 0 R ");
    }
    buf.extend_from_slice(b"]\n  /Count ");
    push_usize(&mut buf, num_pages);
    buf.extend_from_slice(b"\n>>\nendobj\n");

    // 4. Object 3: Font /F1 (Helvetica)
    offsets.push(buf.len());
    buf.extend_from_slice(
        b"3 0 obj\n<<\n  /Type /Font\n  /Subtype /Type1\n  /BaseFont /Helvetica\n  /Encoding /WinAnsiEncoding\n>>\nendobj\n",
    );

    // 5. Object 4: Font /F2 (Helvetica-Bold)
    offsets.push(buf.len());
    buf.extend_from_slice(
        b"4 0 obj\n<<\n  /Type /Font\n  /Subtype /Type1\n  /BaseFont /Helvetica-Bold\n  /Encoding /WinAnsiEncoding\n>>\nendobj\n",
    );

    // 6. Page objects, contents streams, and image XObjects
    for (i, page) in pages.iter().enumerate() {
        let layout = &layouts[i];

        // Page Object
        offsets.push(buf.len());
        push_usize(&mut buf, layout.page_id);
        buf.extend_from_slice(b" 0 obj\n<<\n  /Type /Page\n  /Parent 2 0 R\n  /MediaBox [0 0 ");
        push_f2(&mut buf, page.width_pt);
        buf.push(b' ');
        push_f2(&mut buf, page.height_pt);
        buf.extend_from_slice(
            b"]\n  /Resources <<\n    /ProcSet [/PDF /Text /ImageC]\n    /Font <<\n      /F1 3 0 R\n      /F2 4 0 R\n    >>\n    /ExtGState <<\n",
        );
        for (idx, &op) in page.opacities.iter().enumerate() {
            buf.extend_from_slice(b"      /GS");
            push_usize(&mut buf, idx);
            buf.extend_from_slice(b" << /Type /ExtGState /ca ");
            push_f2(&mut buf, op);
            buf.extend_from_slice(b" /CA ");
            push_f2(&mut buf, op);
            buf.extend_from_slice(b" >>\n");
        }
        buf.extend_from_slice(b"\n    >>\n    /XObject <<\n");
        for (img_idx, img) in page.images.iter().enumerate() {
            buf.extend_from_slice(b"      /Im");
            push_usize(&mut buf, img.id);
            buf.push(b' ');
            push_usize(&mut buf, layout.image_ids[img_idx]);
            buf.extend_from_slice(b" 0 R\n");
        }
        buf.extend_from_slice(b"\n    >>\n  >>\n  /Contents ");
        push_usize(&mut buf, layout.contents_id);
        buf.extend_from_slice(b" 0 R\n>>\nendobj\n");

        // Contents Object
        offsets.push(buf.len());
        push_usize(&mut buf, layout.contents_id);
        buf.extend_from_slice(b" 0 obj\n<<\n  /Length ");
        push_usize(&mut buf, page.contents.len());
        buf.extend_from_slice(b"\n>>\nstream\n");
        buf.extend_from_slice(&page.contents);
        buf.extend_from_slice(b"\nendstream\nendobj\n");

        // Image Objects
        for (img_idx, img) in page.images.iter().enumerate() {
            offsets.push(buf.len());
            push_usize(&mut buf, layout.image_ids[img_idx]);
            buf.extend_from_slice(b" 0 obj\n<<\n  /Type /XObject\n  /Subtype /Image\n  /Width ");
            push_u32(&mut buf, img.width);
            buf.extend_from_slice(b"\n  /Height ");
            push_u32(&mut buf, img.height);
            buf.extend_from_slice(
                b"\n  /ColorSpace /DeviceRGB\n  /BitsPerComponent 8\n  /Filter /DCTDecode\n  /Length ",
            );
            push_usize(&mut buf, img.jpeg_data.len());
            buf.extend_from_slice(b"\n>>\nstream\n");
            buf.extend_from_slice(&img.jpeg_data);
            buf.extend_from_slice(b"\nendstream\nendobj\n");
        }
    }

    let info_id = next_obj_id;
    next_obj_id += 1;

    // 7. Document Info Dictionary (indirect object per PDF 1.4 Table 3.13)
    let escaped_title = escape_pdf_text(title);
    offsets.push(buf.len());
    push_usize(&mut buf, info_id);
    buf.extend_from_slice(b" 0 obj\n<<\n  /Title (");
    buf.extend_from_slice(escaped_title.as_bytes());
    buf.extend_from_slice(b")\n  /Producer (Inskea)\n>>\nendobj\n");

    // 8. Cross-Reference Table
    let xref_offset = buf.len();
    let total_objs = next_obj_id; // 1..=total_objs-1
    buf.extend_from_slice(b"xref\n0 ");
    push_usize(&mut buf, total_objs);
    buf.extend_from_slice(b"\n0000000000 65535 f \n");
    for &offset in &offsets {
        push_xref_entry(&mut buf, offset);
    }

    // 9. Trailer
    buf.extend_from_slice(b"trailer\n<<\n  /Size ");
    push_usize(&mut buf, total_objs);
    buf.extend_from_slice(b"\n  /Root 1 0 R\n  /Info ");
    push_usize(&mut buf, info_id);
    buf.extend_from_slice(b" 0 R\n>>\nstartxref\n");
    push_usize(&mut buf, xref_offset);
    buf.extend_from_slice(b"\n%%EOF\n");

    buf
}
