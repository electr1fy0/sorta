//! The words inside a file: in documents, and in pictures and scans, which are read on this computer.
//!
//! Files come from anywhere, so a broken one must only mean that there is no text.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// PDFs are read whole, and larger ones are seldom worth the wait.
const MAX_PDF_BYTES: u64 = 100_000_000;
/// Even a one-pixel GIF needs a header, an image descriptor and pixel data.
const MIN_PICTURE_BYTES: u64 = 26;
const MAX_PICTURE_BYTES: u64 = 40_000_000;

/// What a document is about is said near its start.
const TEXT_PAGES: usize = 20;
/// Reading a page from how it looks takes a second or so.
const SCAN_PAGES: u32 = 3;
const MAX_TEXT_BYTES: usize = 500_000;

/// A scan can have a page number or a stamp as real text. A page of writing has far more.
const FEW_LETTERS: usize = 40;

/// What Windows-1252 has at 0x80 to 0x9f. From there on it is the same as Unicode.
const WINDOWS: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’',
    '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// How web pages write the characters from U+00A0 to U+00FF.
const LETTERS: &str = "\
    nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute \
    micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring \
    AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml \
    times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil \
    egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash \
    ugrave uacute ucirc uuml yacute thorn yuml";

const PICTURES: [&str; 10] = ["jpg", "jpeg", "png", "heic", "heif", "tif", "tiff", "webp", "bmp", "gif"];
const PLAIN: [&str; 4] = ["txt", "md", "csv", "tsv"];

/// The text near the start of a file, with its lines. `ending` is in lower case.
pub(crate) fn text_of(path: &Path, ending: &str, size: u64) -> Option<String> {
    let text = match ending {
        "pdf" if size <= MAX_PDF_BYTES => Some(pdf(path)?),
        ending if PICTURES.contains(&ending) && (MIN_PICTURE_BYTES..=MAX_PICTURE_BYTES).contains(&size) => {
            Some(sorta_read::picture(path)?)
        }
        ending if PLAIN.contains(&ending) => plain(path),
        "html" | "htm" => plain(path).map(|page| without_tags(&page)),
        "docx" => packed(path, |name| name == "word/document.xml"),
        "pptx" => packed(path, |name| name.starts_with("ppt/slides/") && name.ends_with(".xml")),
        "xlsx" => packed(path, |name| {
            name == "xl/sharedStrings.xml" || name.starts_with("xl/worksheets/") && name.ends_with(".xml")
        }),
        "odt" | "ods" | "odp" => packed(path, |name| name == "content.xml"),
        "epub" => packed(path, |name| name.ends_with(".xhtml") || name.ends_with(".html")),
        _ => None,
    };
    let mut text = text.unwrap_or_default();
    text.truncate(text.floor_char_boundary(MAX_TEXT_BYTES));
    Some(text)
}

fn pdf(path: &Path) -> Option<String> {
    let file = lopdf::Document::load(path).ok();
    let written = file.as_ref().map(written_in_pdf).unwrap_or_default();
    let letters = written.chars().filter(|c| c.is_alphanumeric()).take(FEW_LETTERS).count();
    // A page with a little writing and no picture is only nearly empty. Reading it from how it looks finds
    // nothing more, and the first time a Mac does that it takes a minute.
    if letters == FEW_LETTERS || letters > 0 && file.is_some_and(|file| !has_pictures(&file)) {
        return Some(written);
    }
    Some(written + &sorta_read::pages(path, SCAN_PAGES)?)
}

fn written_in_pdf(file: &lopdf::Document) -> String {
    let pages: Vec<u32> = file.get_pages().into_keys().take(TEXT_PAGES).collect();
    let mut text = String::new();
    for part in file.extract_text_chunks(&pages).into_iter().flatten() {
        text += &part;
        if text.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    text
}

/// Whether a page that would be read from how it looks has a picture, or anything that could be one. A page
/// that can't be looked into counts as having one.
fn has_pictures(file: &lopdf::Document) -> bool {
    file.get_pages().into_values().take(SCAN_PAGES as usize).any(|page| {
        let Ok((own, inherited)) = file.get_page_resources(page) else { return true };
        let inherited = inherited.into_iter().filter_map(|id| file.get_dictionary(id).ok());
        let placed = own.into_iter().chain(inherited).any(|resources| resources.has(b"XObject"));
        // Small pictures can be written into the page itself.
        placed
            || file
                .get_and_decode_page_content(page)
                .map_or(true, |content| content.operations.iter().any(|operation| operation.operator == "BI"))
    })
}

/// The start of a text file, which may be UTF-16 if Windows wrote it.
fn plain(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(MAX_TEXT_BYTES as u64).read_to_end(&mut bytes).ok()?;
    let wide = |order: fn([u8; 2]) -> u16| {
        let units = bytes[2..].as_chunks::<2>().0.iter().map(|pair| order(*pair));
        char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
    };
    Some(match bytes.get(..2) {
        Some([0xff, 0xfe]) => wide(u16::from_le_bytes),
        Some([0xfe, 0xff]) => wide(u16::from_be_bytes),
        _ => utf8_or_windows(&bytes),
    })
}

/// Text in UTF-8, or in the encoding that Excel and older programs use for much of Europe and America.
fn utf8_or_windows(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text += chunk.valid();
        text.extend(chunk.invalid().iter().map(|byte| match byte {
            0x80..=0x9f => WINDOWS[usize::from(byte - 0x80)],
            _ => char::from(*byte),
        }));
    }
    text
}

/// The text of the parts of a zip file that `wanted` picks, as office documents and books are.
fn packed(path: &Path, wanted: impl Fn(&str) -> bool) -> Option<String> {
    let mut zip = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut names: Vec<String> = zip.file_names().filter(|name| wanted(name)).map(str::to_owned).collect();
    // `slide2` comes before `slide10`.
    names.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
    let mut text = String::new();
    for name in names.into_iter().take(TEXT_PAGES) {
        let mut xml = Vec::new();
        // Unpacked, a part can be far larger than the file.
        zip.by_name(&name).ok()?.take(4 * MAX_TEXT_BYTES as u64).read_to_end(&mut xml).ok()?;
        text += &without_tags(&String::from_utf8_lossy(&xml));
        text.push('\n');
        if text.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    Some(text)
}

/// What is between the tags of XML or HTML. Paragraphs and cells end lines, and words that are split over
/// several tags stay whole.
fn without_tags(markup: &str) -> String {
    let mut text = String::new();
    let mut rest = markup;
    loop {
        let (between, tag) = rest.split_once('<').unwrap_or((rest, ""));
        unescape(between, &mut text);
        if let Some(comment) = tag.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let Some((tag, after)) = tag.split_once('>') else { break };
        rest = after;
        let closes = tag.starts_with('/');
        let name = tag.trim_start_matches('/').split([' ', '/', '\n', '\t', '\r']).next().unwrap_or_default();
        let name = name.rsplit(':').next().unwrap_or_default().to_ascii_lowercase();
        match name.as_str() {
            // Scripts and styles are not for reading, and a `<` in them starts no tag.
            "script" | "style" if !closes && !tag.ends_with('/') => rest = &rest[end_of(&name, rest)..],
            "tab" | "s" => text.push('\t'),
            "br" | "line-break" => text.push('\n'),
            // A cell of a table in a web page.
            "td" | "th" if closes => text.push('\t'),
            "p" | "h" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "tr" | "si" | "row" | "div" | "title"
                if closes =>
            {
                text.push('\n');
            }
            "c" if closes => text.push('\t'),
            _ => {}
        }
        if text.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    text
}

/// Where the end tag of this name starts, or where the text ends.
fn end_of(name: &str, text: &str) -> usize {
    let ends = |rest: &str| rest.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name));
    text.match_indices("</").map(|(at, _)| at).find(|at| ends(&text[at + 2..])).unwrap_or(text.len())
}

fn unescape(escaped: &str, into: &mut String) {
    let mut rest = escaped;
    while let Some((before, after)) = rest.split_once('&') {
        *into += before;
        let known = after.split_once(';').filter(|(name, _)| name.len() <= 8).and_then(|(name, after)| {
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                name if !name.starts_with('#') => {
                    let at = LETTERS.split(' ').position(|letter| letter == name)?;
                    char::from(u8::try_from(0xa0 + at).ok()?)
                }
                number => {
                    let number = &number[1..];
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => number.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((c, after))
        });
        let (c, after) = known.unwrap_or(('&', after));
        into.push(c);
        rest = after;
    }
    *into += rest;
}

#[cfg(test)]
pub(crate) mod samples {
    use std::io::Write;

    /// A zip file with these parts, as a `.docx` is.
    pub fn packed(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_as(name: &str, data: &[u8]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        text_of(&path, name.rsplit_once('.').unwrap().1, data.len() as u64).unwrap_or_default()
    }

    #[test]
    fn text_from_older_programs_is_read() {
        assert_eq!(read_as("a.csv", b"Ums\xe4tze;5 \x80"), "Umsätze;5 €");
        assert_eq!(read_as("a.txt", "Umsätze".as_bytes()), "Umsätze");
        assert_eq!(
            read_as("a.html", b"<p>M&uuml;ller &amp; S&ouml;hne &yuml;&half;</p>").trim(),
            "Müller & Söhne ÿ&half;"
        );
    }

    #[test]
    fn scripts_and_comments_hide_only_themselves() {
        let page = "<SCRIPT>for (i=0; i<3; i++) {}</Script><!-- a > b <script> --><p>Invoice</p><style>a<b";
        assert_eq!(read_as("a.html", page.as_bytes()).trim(), "Invoice");
        assert_eq!(read_as("b.html", b"<p>Bill</p><!-- never ends").trim(), "Bill");
    }

    #[test]
    fn a_nearly_empty_pdf_is_not_taken_for_a_scan() {
        let written = crate::names::details::samples::pdf_with_text("Probe");
        assert!(!has_pictures(&lopdf::Document::load_mem(written.as_bytes()).unwrap()));
        let scan = include_bytes!("../../sorta-read/testdata/scan.pdf");
        assert!(has_pictures(&lopdf::Document::load_mem(scan).unwrap()));
    }

    #[test]
    fn documents_are_read() {
        // Word splits words over runs as it likes.
        let word = "<w:body><w:p><w:r><w:t>Invo</w:t></w:r><w:r><w:t>ice No: 7 &amp; 8</w:t></w:r></w:p>\
                    <w:p><w:r><w:t xml:space=\"preserve\">Total</w:t><w:tab/><w:t>&#8377;500</w:t></w:r></w:p></w:body>";
        let docx = samples::packed(&[("word/document.xml", word), ("word/styles.xml", "<a>Heading</a>")]);
        assert_eq!(read_as("a.docx", &docx).trim(), "Invoice No: 7 & 8\nTotal\t₹500");
        let sheet = samples::packed(&[("xl/sharedStrings.xml", "<sst><si><t>Rent</t></si><si><t>May</t></si></sst>")]);
        assert_eq!(read_as("a.xlsx", &sheet).trim(), "Rent\nMay");
        let writer = samples::packed(&[("content.xml", "<text:p>Lease<text:s/>agreement</text:p>")]);
        assert_eq!(read_as("a.odt", &writer).trim(), "Lease\tagreement");
        let page = "<html><style>p { x: y }</style><p>Boarding pass</p><script>var a = 1 < 2;</script></html>";
        assert_eq!(read_as("a.html", page.as_bytes()).trim(), "Boarding pass");
        assert_eq!(read_as("a.txt", b"\xff\xfeH\0i\0"), "Hi");
        assert_eq!(read_as("a.csv", b"name,total\n"), "name,total\n");
        for broken in ["a.docx", "a.pdf", "a.zip"] {
            assert_eq!(read_as(broken, b"not one"), "", "{broken}");
        }
    }
}
