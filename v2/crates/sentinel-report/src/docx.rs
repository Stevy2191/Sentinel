//! Word. Headings, text and tables are Word's own, so that people can go on
//! writing; charts are pictures. The file is WordprocessingML in a zip,
//! written here: what Sentinel needs of it is small.

use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use serde_json::json;
use zip::write::SimpleFileOptions;

use crate::pdf::{Picture, picture};
use crate::{Block, Cell, Column, Document, Fact, Figure, Logo, Paper, ReportError, Tone};

const INK: &str = "16191D";
const QUIET: &str = "5C656E";
const HAIR: &str = "D9DEE2";
const PALE: &str = "F3F5F6";
/// Word's units (twentieths of a point) in an inch.
const INCH: u32 = 1440;
/// The units of pictures in a point.
const EMU: f32 = 12_700.0;

/// Text that is safe inside XML: markup is written out, and characters that
/// XML does not allow are left out.
fn safe(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' => out.push(' '),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

/// How some text looks.
#[derive(Clone, Copy)]
struct Run<'a> {
    /// In half points.
    size: u32,
    color: &'a str,
    bold: bool,
}

impl Run<'_> {
    fn of(self, text: &str) -> String {
        let bold = if self.bold { "<w:b/>" } else { "" };
        format!(
            "<w:r><w:rPr>{bold}<w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
            self.color,
            self.size,
            safe(text)
        )
    }
}

const TEXT: Run<'_> = Run {
    size: 19,
    color: INK,
    bold: false,
};
const SMALL: Run<'_> = Run {
    size: 16,
    color: QUIET,
    bold: false,
};

/// A paragraph with these properties.
fn paragraph(properties: &str, runs: &str) -> String {
    format!("<w:p><w:pPr>{properties}</w:pPr>{runs}</w:p>")
}

struct File<'a> {
    doc: &'a Document,
    logo: Option<&'a Logo>,
    /// `RRGGBB`.
    accent: String,
    /// The width between the margins.
    wide: u32,
    body: String,
    pictures: Vec<Vec<u8>>,
}

impl File<'_> {
    fn picture(&mut self, p: Picture, about: &str) -> String {
        self.pictures.push(p.png);
        let n = self.pictures.len();
        // Points to units, both small and never below zero.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (w, h) = ((p.size.0 * EMU) as u32, (p.size.1 * EMU) as u32);
        let about = safe(about);
        format!(
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{w}\" cy=\"{h}\"/>\
             <wp:docPr id=\"{n}\" name=\"Picture {n}\" descr=\"{about}\"/><a:graphic>\
             <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic>\
             <pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Picture {n}\"/><pic:cNvPicPr/></pic:nvPicPr>\
             <pic:blipFill><a:blip r:embed=\"p{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
             <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>\
             </wp:inline></w:drawing></w:r>"
        )
    }

    fn top(&mut self) -> Result<(), ReportError> {
        let doc = self.doc;
        let mut name = String::new();
        if self.logo.is_some() {
            let logo = picture(doc, self.logo, &json!({"type": "logo"}))?;
            name = self.picture(logo, &doc.look.organization);
            name += &TEXT.of("  ");
        }
        if !doc.look.organization.is_empty() {
            name += &Run { size: 21, ..TEXT }.of(&doc.look.organization);
        }
        if !name.is_empty() {
            self.body += &paragraph("<w:spacing w:after=\"160\"/>", &name);
        }
        let line = format!(
            "<w:pStyle w:val=\"Title\"/><w:pBdr><w:top w:val=\"single\" w:sz=\"20\" w:space=\"8\" w:color=\"{}\"/></w:pBdr>",
            self.accent
        );
        self.body += &paragraph(
            &line,
            &format!(
                "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                safe(&doc.title)
            ),
        );
        let quiet = Run { size: 22, ..SMALL };
        self.body += &paragraph("<w:spacing w:after=\"80\"/>", &quiet.of(&doc.subtitle));
        if !doc.about.is_empty() {
            let facts: Vec<String> = doc.about.iter().map(about).collect();
            self.body += &paragraph("<w:spacing w:after=\"120\"/>", &facts.join(&SMALL.of("      ")));
        }
        Ok(())
    }

    fn words(&mut self, text: &str) {
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            self.body += &match line.strip_prefix("- ") {
                Some(item) => paragraph("<w:pStyle w:val=\"ListBullet\"/>", &TEXT.of(item)),
                None => paragraph("", &TEXT.of(line)),
            };
        }
    }

    /// A table: the widths, its borders, and rows that are already written.
    fn table(&mut self, widths: &[u32], borders: &str, rows: &str) {
        let grid: String = widths
            .iter()
            .map(|w| format!("<w:gridCol w:w=\"{w}\"/>"))
            .collect();
        let _ = write!(
            self.body,
            "<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/>{borders}<w:tblLayout w:type=\"fixed\"/>\
             <w:tblCellMar><w:left w:w=\"80\" w:type=\"dxa\"/><w:right w:w=\"80\" w:type=\"dxa\"/></w:tblCellMar>\
             </w:tblPr><w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl>",
            widths.iter().sum::<u32>()
        );
        // Without it two tables would run into each other.
        self.body += &paragraph(
            "<w:spacing w:after=\"0\" w:line=\"160\" w:lineRule=\"exact\"/>",
            "",
        );
    }

    fn figures(&mut self, items: &[Figure]) {
        let per = items.len().clamp(1, if items.len() == 5 { 5 } else { 4 });
        let wide = self.wide / u32::try_from(per).unwrap_or(1);
        let mut rows = String::new();
        for row in items.chunks(per) {
            rows += "<w:tr><w:trPr><w:cantSplit/></w:trPr>";
            for n in 0..per {
                let fill = if row.get(n).is_some() { PALE } else { "FFFFFF" };
                let _ = write!(
                    rows,
                    "<w:tc><w:tcPr><w:tcW w:w=\"{wide}\" w:type=\"dxa\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/></w:tcPr>"
                );
                let tight = "<w:spacing w:before=\"40\" w:after=\"40\"/>";
                if let Some(f) = row.get(n) {
                    rows += &paragraph(tight, &SMALL.of(&f.label));
                    rows += &paragraph(
                        tight,
                        &Run {
                            size: 34,
                            color: INK,
                            bold: true,
                        }
                        .of(&f.value),
                    );
                    if !f.note.is_empty() {
                        rows += &paragraph(tight, &SMALL.of(&f.note));
                    }
                } else {
                    rows += "<w:p/>";
                }
                rows += "</w:tc>";
            }
            rows += "</w:tr>";
        }
        let gap = "w:val=\"single\" w:sz=\"36\" w:space=\"0\" w:color=\"FFFFFF\"";
        let borders = format!("<w:tblBorders><w:insideH {gap}/><w:insideV {gap}/></w:tblBorders>");
        self.table(&vec![wide; per], &borders, &rows);
    }

    fn cells(&mut self, columns: &[Column], rows: &[Vec<Cell>]) {
        let widths = widths(columns, rows, self.wide);
        let cell = |n: usize, runs: &str| {
            let side = if columns.get(n).is_some_and(|c| c.right) {
                "<w:jc w:val=\"right\"/>"
            } else {
                ""
            };
            format!(
                "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>",
                widths.get(n).copied().unwrap_or(0),
                paragraph(
                    &format!("<w:spacing w:before=\"50\" w:after=\"50\"/>{side}"),
                    runs
                )
            )
        };
        // The headings again on every page.
        let mut out = "<w:tr><w:trPr><w:cantSplit/><w:tblHeader/></w:trPr>".to_owned();
        for (n, c) in columns.iter().enumerate() {
            out += &cell(n, &Run { bold: true, ..SMALL }.of(&c.title));
        }
        out += "</w:tr>";
        for row in rows {
            out += "<w:tr><w:trPr><w:cantSplit/></w:trPr>";
            for (n, c) in row.iter().enumerate() {
                let (color, bold) = match c.tone {
                    Some(Tone::Strong) => (INK, true),
                    Some(Tone::Quiet) => (QUIET, false),
                    Some(Tone::Good) => ("18794E", false),
                    Some(Tone::Warn) => ("9A5B00", false),
                    Some(Tone::Bad) => ("B42318", true),
                    None => (INK, false),
                };
                let mut runs = Run {
                    size: 18,
                    color,
                    bold,
                }
                .of(&c.text);
                if !c.note.is_empty() {
                    runs += "<w:r><w:br/></w:r>";
                    runs += &SMALL.of(&c.note);
                }
                out += &cell(n, &runs);
            }
            out += "</w:tr>";
        }
        let line = format!("w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"{HAIR}\"");
        let borders = format!("<w:tblBorders><w:bottom {line}/><w:insideH {line}/></w:tblBorders>");
        self.table(&widths, &borders, &out);
    }

    fn block(&mut self, b: &Block) -> Result<(), ReportError> {
        match b {
            Block::Words { text } => self.words(text),
            Block::Figures { items } => self.figures(items),
            Block::Table { columns, rows } => self.cells(columns, rows),
            Block::Nothing { text } => self.body += &paragraph("", &Run { color: QUIET, ..TEXT }.of(text)),
            Block::Bars { .. } | Block::Columns { .. } | Block::Days { .. } | Block::Line { .. } => {
                let only = serde_json::to_value(b).map_err(|e| ReportError::Pack(e.to_string()))?;
                let drawn = picture(self.doc, self.logo, &only)?;
                let run = self.picture(drawn, &in_words(b));
                self.body += &paragraph("", &run);
            }
        }
        Ok(())
    }
}

fn about(f: &Fact) -> String {
    SMALL.of(&format!("{} ", f.label)) + &Run { color: INK, ..SMALL }.of(&f.value)
}

/// A chart for people who cannot see it.
fn in_words(b: &Block) -> String {
    let list = |parts: Vec<String>| parts.join("; ");
    match b {
        Block::Bars { items } | Block::Columns { items } => list(
            items
                .iter()
                .map(|i| format!("{}: {}", i.label, i.shown))
                .collect(),
        ),
        Block::Days { items, from, to } => {
            let rows = list(
                items
                    .iter()
                    .map(|i| format!("{}: {}", i.label, i.shown))
                    .collect(),
            );
            format!("{from} to {to}. {rows}")
        }
        Block::Line { label, .. } => label.clone(),
        _ => String::new(),
    }
}

/// How wide each column is: as much as its text needs, and the rest by share.
fn widths(columns: &[Column], rows: &[Vec<Cell>], wide: u32) -> Vec<u32> {
    let needs = |n: usize, title: &str| {
        let longest = rows
            .iter()
            .filter_map(|r| r.get(n))
            .map(|c| c.text.chars().count().max(c.note.chars().count()))
            .chain([title.chars().count()])
            .max()
            .unwrap_or(0);
        // Six points a letter at most.
        (u32::try_from(longest).unwrap_or(40).min(40) * 115 + 180).max(600)
    };
    let mut out: Vec<u32> = columns
        .iter()
        .enumerate()
        .map(|(n, c)| if c.share == 0 { needs(n, &c.title) } else { 0 })
        .collect();
    let shares: u32 = columns.iter().map(|c| u32::from(c.share)).sum();
    let used: u32 = out.iter().sum();
    // Columns with a share get at least half of the paper.
    let most = if shares == 0 { wide } else { wide / 2 };
    if used > most || shares == 0 {
        for w in &mut out {
            *w = *w * most / used.max(1);
        }
    }
    let rest = wide - out.iter().sum::<u32>().min(wide);
    for (w, c) in out.iter_mut().zip(columns).filter(|(_, c)| c.share > 0) {
        *w = rest * u32::from(c.share) / shares;
    }
    out
}

const NAMES: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
    xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PARTS: &str = "http://schemas.openxmlformats.org/package/2006";
const WORD: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

fn styles(accent: &str) -> String {
    let heading = |n: u8, size: u8| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:name w:val=\"heading {n}\"/><w:basedOn w:val=\"Normal\"/>\
             <w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"320\" w:after=\"100\"/>\
             <w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{size}\"/></w:rPr></w:style>",
            n - 1
        )
    };
    format!(
        "{HEAD}<w:styles {NAMES}><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:ascii=\"Segoe UI\" w:hAnsi=\"Segoe UI\" w:eastAsia=\"Segoe UI\" w:cs=\"Segoe UI\"/>\
         <w:color w:val=\"{INK}\"/><w:sz w:val=\"19\"/><w:lang w:val=\"en-US\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr>\
         <w:spacing w:after=\"120\" w:line=\"264\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/>\
         <w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:spacing w:after=\"40\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>\
         <w:rPr><w:b/><w:sz w:val=\"44\"/></w:rPr></w:style>{}{}\
         <w:style w:type=\"paragraph\" w:styleId=\"ListBullet\"><w:name w:val=\"List Bullet\"/><w:basedOn w:val=\"Normal\"/>\
         <w:qFormat/><w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr><w:contextualSpacing/></w:pPr></w:style>\
         <w:style w:type=\"character\" w:styleId=\"Hyperlink\"><w:name w:val=\"Hyperlink\"/><w:rPr>\
         <w:color w:val=\"{accent}\"/></w:rPr></w:style></w:styles>",
        heading(1, 26),
        heading(2, 22)
    )
}

fn numbering(accent: &str) -> String {
    format!(
        "{HEAD}<w:numbering {NAMES}><w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>\
         <w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"•\"/><w:lvlJc w:val=\"left\"/>\
         <w:pPr><w:ind w:left=\"300\" w:hanging=\"240\"/></w:pPr><w:rPr><w:color w:val=\"{accent}\"/></w:rPr></w:lvl>\
         </w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>"
    )
}

fn footer(text: &str, wide: u32) -> String {
    let field = |what: &str| {
        format!(
            "<w:r><w:rPr><w:color w:val=\"{QUIET}\"/><w:sz w:val=\"16\"/></w:rPr><w:fldChar w:fldCharType=\"begin\"/></w:r>\
             <w:r><w:rPr><w:color w:val=\"{QUIET}\"/><w:sz w:val=\"16\"/></w:rPr><w:instrText xml:space=\"preserve\"> {what} </w:instrText></w:r>\
             <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>{}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
            SMALL.of("1")
        )
    };
    let runs = SMALL.of(text)
        + "<w:r><w:tab/></w:r>"
        + &SMALL.of("Page ")
        + &field("PAGE")
        + &SMALL.of(" of ")
        + &field("NUMPAGES");
    let style = format!(
        "<w:pBdr><w:top w:val=\"single\" w:sz=\"4\" w:space=\"6\" w:color=\"{HAIR}\"/></w:pBdr>\
         <w:tabs><w:tab w:val=\"right\" w:pos=\"{wide}\"/></w:tabs>"
    );
    format!("{HEAD}<w:ftr {NAMES}>{}</w:ftr>", paragraph(&style, &runs))
}

fn packed(files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, ReportError> {
    let wrong = |e: &dyn std::fmt::Display| ReportError::Pack(e.to_string());
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(name, SimpleFileOptions::default())
            .map_err(|e| wrong(&e))?;
        zip.write_all(&bytes).map_err(|e| wrong(&e))?;
    }
    Ok(zip.finish().map_err(|e| wrong(&e))?.into_inner())
}

/// The report as a Word file.
pub fn docx(doc: &Document, logo: Option<&Logo>) -> Result<Vec<u8>, ReportError> {
    let accent = doc.look.color.trim_start_matches('#');
    let accent = if accent.len() == 6 && accent.bytes().all(|b| b.is_ascii_hexdigit()) {
        accent
    } else {
        INK
    };
    // Margins of 0.8 inches, as in the PDF.
    let (w, h) = match doc.look.paper {
        Paper::Letter => (12_240, 15_840),
        Paper::A4 => (11_906, 16_838),
    };
    let side = INCH * 8 / 10;
    let mut f = File {
        doc,
        logo,
        accent: accent.to_uppercase(),
        wide: w - 2 * side,
        body: String::new(),
        pictures: Vec::new(),
    };
    f.top()?;
    for s in &doc.sections {
        let page = if s.new_page { "<w:pageBreakBefore/>" } else { "" };
        if !s.title.is_empty() {
            let run = format!("<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>", safe(&s.title));
            f.body += &paragraph(&format!("<w:pStyle w:val=\"Heading1\"/>{page}"), &run);
        } else if s.new_page {
            f.body += &paragraph(page, "");
        }
        for b in &s.blocks {
            f.block(b)?;
        }
    }
    let document = format!(
        "{HEAD}<w:document {NAMES}><w:body>{}<w:sectPr><w:footerReference w:type=\"default\" r:id=\"foot\"/>\
         <w:pgSz w:w=\"{w}\" w:h=\"{h}\"/><w:pgMar w:top=\"1224\" w:right=\"{side}\" w:bottom=\"1224\" w:left=\"{side}\" \
         w:header=\"600\" w:footer=\"600\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>",
        f.body
    );
    let mut links = format!(
        "{HEAD}<Relationships xmlns=\"{PARTS}/relationships\"><Relationship Id=\"style\" Type=\"{RELS}/styles\" Target=\"styles.xml\"/>\
         <Relationship Id=\"list\" Type=\"{RELS}/numbering\" Target=\"numbering.xml\"/>\
         <Relationship Id=\"foot\" Type=\"{RELS}/footer\" Target=\"footer1.xml\"/>"
    );
    for n in 1..=f.pictures.len() {
        let _ = write!(
            links,
            "<Relationship Id=\"p{n}\" Type=\"{RELS}/image\" Target=\"media/p{n}.png\"/>"
        );
    }
    links += "</Relationships>";
    let types = format!(
        "{HEAD}<Types xmlns=\"{PARTS}/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"{WORD}.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"{WORD}.styles+xml\"/>\
         <Override PartName=\"/word/numbering.xml\" ContentType=\"{WORD}.numbering+xml\"/>\
         <Override PartName=\"/word/footer1.xml\" ContentType=\"{WORD}.footer+xml\"/>\
         <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/></Types>"
    );
    let roots = format!(
        "{HEAD}<Relationships xmlns=\"{PARTS}/relationships\">\
         <Relationship Id=\"doc\" Type=\"{RELS}/officeDocument\" Target=\"word/document.xml\"/>\
         <Relationship Id=\"core\" Type=\"{PARTS}/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>"
    );
    let core = format!(
        "{HEAD}<cp:coreProperties xmlns:cp=\"{PARTS}/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:title>{}</dc:title><dc:creator>{}</dc:creator></cp:coreProperties>",
        safe(&doc.title),
        safe(&doc.look.organization)
    );
    let text = |name: &str, s: String| (name.to_owned(), s.into_bytes());
    let mut files = vec![
        text("[Content_Types].xml", types),
        text("_rels/.rels", roots),
        text("docProps/core.xml", core),
        text("word/document.xml", document),
        text("word/_rels/document.xml.rels", links),
        text("word/styles.xml", styles(&f.accent)),
        text("word/numbering.xml", numbering(&f.accent)),
        text("word/footer1.xml", footer(&doc.look.footer, f.wide)),
    ];
    for (n, png) in f.pictures.into_iter().enumerate() {
        files.push((format!("word/media/p{}.png", n + 1), png));
    }
    packed(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_from_a_device_becomes_markup() {
        assert_eq!(
            safe("<w:p/> & \"x\"\u{0}\u{8}"),
            "&lt;w:p/&gt; &amp; &quot;x&quot;"
        );
    }

    #[test]
    fn columns_fill_the_paper() {
        let column = |share| Column {
            share,
            ..Column::default()
        };
        let row = vec![
            Cell {
                text: "x".repeat(200),
                ..Cell::default()
            };
            3
        ];
        for shares in [[0, 2, 1], [0, 0, 0], [0, 0, 1]] {
            let sum: u32 = widths(&shares.map(column), std::slice::from_ref(&row), 9_936)
                .iter()
                .sum();
            assert!((9_930..=9_936).contains(&sum), "{shares:?}: {sum}");
        }
    }
}
