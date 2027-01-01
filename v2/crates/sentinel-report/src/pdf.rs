//! PDF, set by Typst inside this process: no browser, no other program, no
//! network. The template is `report.typ`; it gets the report as JSON.

use std::sync::LazyLock;

use serde_json::{Value, json};
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Duration, Smart};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;

use crate::{Document, Logo, ReportError};

const TEMPLATE: &str = include_str!("report.typ");
const FONTS: [&[u8]; 4] = [
    include_bytes!("../fonts/Geist-Regular.ttf"),
    include_bytes!("../fonts/Geist-Medium.ttf"),
    include_bytes!("../fonts/Geist-SemiBold.ttf"),
    include_bytes!("../fonts/Geist-Bold.ttf"),
];

struct Shared {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

static SHARED: LazyLock<Shared> = LazyLock::new(|| {
    let fonts: Vec<Font> = FONTS.iter().flat_map(|f| Font::iter(Bytes::new(*f))).collect();
    Shared {
        library: LazyHash::new(Library::default()),
        book: LazyHash::new(FontBook::from_fonts(&fonts)),
        fonts,
    }
});

/// All that the template can see: itself, the report and the logo.
struct Desk {
    main: Source,
    data: Bytes,
    logo: Option<(String, Bytes)>,
}

fn file(name: &str) -> Result<FileId, ReportError> {
    let path = VirtualPath::new(name).map_err(|e| ReportError::Typeset(format!("{e:?}")))?;
    Ok(RootedPath::new(VirtualRoot::Project, path).intern())
}

impl Desk {
    fn new(data: &Value, logo: Option<&Logo>) -> Result<Self, ReportError> {
        let data = serde_json::to_vec(data).map_err(|e| ReportError::Typeset(e.to_string()))?;
        Ok(Self {
            main: Source::new(file("report.typ")?, TEMPLATE.to_owned()),
            data: Bytes::new(data),
            logo: logo.map(|l| (l.file_name().to_owned(), Bytes::new(l.bytes.clone()))),
        })
    }
}

impl World for Desk {
    fn library(&self) -> &LazyHash<Library> {
        &SHARED.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &SHARED.book
    }
    fn main(&self) -> FileId {
        self.main.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            Ok(self.main.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let name = id.vpath().get_without_slash();
        match &self.logo {
            _ if name == "data.json" => Ok(self.data.clone()),
            Some((logo, bytes)) if name == logo => Ok(bytes.clone()),
            _ => Err(FileError::AccessDenied),
        }
    }
    fn font(&self, index: usize) -> Option<Font> {
        SHARED.fonts.get(index).cloned()
    }
    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }
}

fn typeset(data: &Value, logo: Option<&Logo>) -> Result<PagedDocument, ReportError> {
    let desk = Desk::new(data, logo)?;
    let made = typst::compile::<PagedDocument>(&desk)
        .output
        .map_err(|e| wrong(&e));
    // What Typst remembers of earlier reports would stay in memory for good.
    typst::comemo::evict(0);
    made
}

fn wrong(errors: &[SourceDiagnostic]) -> ReportError {
    ReportError::Typeset(
        errors
            .iter()
            .map(|e| e.message.to_string())
            .collect::<Vec<_>>()
            .join("; "),
    )
}

fn data(doc: &Document, logo: Option<&Logo>) -> Result<Value, ReportError> {
    let mut data = serde_json::to_value(doc).map_err(|e| ReportError::Typeset(e.to_string()))?;
    data["logo"] = json!(logo.map_or("", Logo::file_name));
    Ok(data)
}

/// The report as PDF.
pub fn pdf(doc: &Document, logo: Option<&Logo>) -> Result<Vec<u8>, ReportError> {
    let pages = typeset(&data(doc, logo)?, logo)?;
    let options = PdfOptions {
        ident: Smart::Auto,
        ..PdfOptions::default()
    };
    typst_pdf::pdf(&pages, &options).map_err(|e| wrong(&e))
}

/// One thing by itself as a picture.
pub(crate) struct Picture {
    /// PNG.
    pub png: Vec<u8>,
    /// Its size in points.
    pub size: (f32, f32),
}

/// Dots per point: sharp on paper at about 200 dots per inch.
const DOTS: f32 = 2.8;

/// A chart (or `{"type": "logo"}`) as a picture, for Word.
pub(crate) fn picture(doc: &Document, logo: Option<&Logo>, only: &Value) -> Result<Picture, ReportError> {
    let mut data = data(
        &Document {
            sections: Vec::new(),
            ..doc.clone()
        },
        logo,
    )?;
    data["only"] = only.clone();
    let pages = typeset(&data, logo)?;
    let page = pages
        .pages()
        .first()
        .ok_or_else(|| ReportError::Typeset("no picture".to_owned()))?;
    let options = typst_render::RenderOptions {
        pixel_per_pt: typst::utils::Scalar::new(f64::from(DOTS)),
        ..typst_render::RenderOptions::default()
    };
    let drawn = typst_render::render(page, &options);
    let png = drawn
        .encode_png()
        .map_err(|e| ReportError::Typeset(e.to_string()))?;
    // No picture is as large as the numbers that a float cannot hold.
    #[allow(clippy::cast_precision_loss)]
    let size = (drawn.width() as f32 / DOTS, drawn.height() as f32 / DOTS);
    Ok(Picture { png, size })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// deny.toml lets two warnings through about what reads bibliographies.
    #[test]
    fn the_template_has_no_bibliography_and_runs_no_text() {
        for word in ["bibliography", "cite(", "eval(", "#include", "#import"] {
            assert!(!TEMPLATE.contains(word), "{word}");
        }
    }
}
