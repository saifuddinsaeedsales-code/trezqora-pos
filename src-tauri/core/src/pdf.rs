//! Minimal text-only PDF writer for PO documents (Blueprint 4 TP01, English PDF, < 200 ms).
//! Uses the standard Helvetica font, which every PDF reader ships, so no font file or extra crate is needed.
//! Text is limited to printable ASCII (anything else prints as `?`), which covers the English PO layout.

const PAGE_W: i32 = 595; // A4 in points
const PAGE_H: i32 = 842;
const MARGIN: i32 = 40;
const LINE_H: i32 = 14;

pub struct Line {
    pub text: String,
    pub bold: bool,
    pub size: i32,
}

impl Line {
    pub fn plain(t: impl Into<String>) -> Self {
        Line {
            text: t.into(),
            bold: false,
            size: 10,
        }
    }
    pub fn bold(t: impl Into<String>, size: i32) -> Self {
        Line {
            text: t.into(),
            bold: true,
            size,
        }
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

/// Builds a complete PDF. Lines flow top to bottom and continue on new pages.
pub fn build(lines: &[Line]) -> Vec<u8> {
    let per_page = ((PAGE_H - 2 * MARGIN) / LINE_H) as usize;
    let pages: Vec<&[Line]> = if lines.is_empty() {
        vec![&[][..]]
    } else {
        lines.chunks(per_page).collect()
    };
    let n = pages.len();
    // Objects: 1 catalog, 2 pages, 3 font regular, 4 font bold, then per page: page obj + content obj.
    let mut objs: Vec<String> = Vec::new();
    objs.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")));
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into());
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into());
    for (i, page) in pages.iter().enumerate() {
        let mut content = String::from("BT\n");
        let mut y = PAGE_H - MARGIN;
        for l in page.iter() {
            y -= LINE_H;
            content.push_str(&format!(
                "/{} {} Tf 1 0 0 1 {MARGIN} {y} Tm ({}) Tj\n",
                if l.bold { "F2" } else { "F1" },
                l.size,
                escape(&l.text)
            ));
        }
        content.push_str(&format!("/F1 8 Tf 1 0 0 1 {MARGIN} 20 Tm (Page {} of {n}) Tj\nET", i + 1));
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
            6 + 2 * i
        ));
        objs.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len() + 1));
    }
    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objs.len());
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

/// Fixed-width column helper for the monospace-looking table (pads/truncates to `w` chars).
pub fn col(s: &str, w: usize) -> String {
    let t: String = s.chars().take(w).collect();
    format!("{t:<w$}")
}
