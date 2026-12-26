/// Test helper, shared by both crates with `include!`: a real PDF from
/// `(x, y, text)` items per page. `y` counts from the top. Text is Helvetica 10; an
/// item whose text starts with `>` ends at `x` instead of starting there.
fn make_pdf(pages: &[Vec<(f64, f64, &str)>]) -> Vec<u8> {
    // Widths of the characters that right-aligned amounts use.
    let width = |s: &str| -> f64 {
        s.chars().map(|c| match c {
            '0'..='9' => 5.56,
            ',' | '.' | ' ' => 2.78,
            '-' | '(' | ')' => 3.33,
            _ => 6.0,
        }).sum()
    };
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        String::new(),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_string(),
    ];
    let mut kids = String::new();
    for page in pages {
        let mut body = String::new();
        for (x, y, text) in page {
            let (x, text) = text.strip_prefix('>').map_or((*x, *text), |t| (x - width(t), t));
            let text = text.replace('(', "\\(").replace(')', "\\)");
            body += &format!("BT /F1 10 Tf {x:.2} {:.2} Td ({text}) Tj ET\n", 800.0 - y);
        }
        let n = objects.len() + 1;
        kids += &format!("{n} 0 R ");
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Resources<</Font<</F1 3 0 R>>>>/Contents {} 0 R>>",
            n + 1
        ));
        objects.push(format!("<</Length {}>>stream\n{body}\nendstream", body.len()));
    }
    objects[1] = format!("<</Type/Pages/Count {}/Kids[{kids}]>>", pages.len());

    let mut out = "%PDF-1.5\n".to_string();
    let mut offsets = String::new();
    for (i, object) in objects.iter().enumerate() {
        offsets += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let (count, xref) = (objects.len() + 1, out.len());
    out += &format!("xref\n0 {count}\n0000000000 65535 f \n{offsets}trailer\n<</Size {count}/Root 1 0 R/ID[<00112233445566778899aabbccddeeff><00112233445566778899aabbccddeeff>]>>\nstartxref\n{xref}\n%%EOF\n");
    out.into_bytes()
}
