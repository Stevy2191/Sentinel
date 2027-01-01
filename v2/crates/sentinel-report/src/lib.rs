//! Reports on paper (phase 5, H2). [`Document`] is a report as headings, words,
//! figures, tables and charts, with every time already written out; the page in
//! the browser draws the same. Pure: no network, no database, no other program.
//!
//! Developer notes: `v2/docs/dev/reports.md`.

mod docx;
mod model;
mod pdf;

pub use docx::docx;
pub use model::*;
pub use pdf::pdf;

/// Why a report could not be made.
#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    /// Setting the pages failed.
    #[error("the report could not be typeset: {0}")]
    Typeset(String),
    /// Packing the Word file failed.
    #[error("the Word file could not be made: {0}")]
    Pack(String),
}

/// A logo to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    /// The picture.
    pub bytes: Vec<u8>,
    /// What it is.
    pub kind: LogoKind,
}

/// Kinds of pictures a logo may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoKind {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
}

impl Logo {
    fn file_name(&self) -> &'static str {
        match self.kind {
            LogoKind::Png => "logo.png",
            LogoKind::Jpeg => "logo.jpg",
        }
    }
}
