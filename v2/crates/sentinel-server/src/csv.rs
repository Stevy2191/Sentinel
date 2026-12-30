//! CSV files for people who open them in a spreadsheet.

use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};

/// A CSV file being written (RFC 4180).
#[derive(Debug)]
pub struct Csv(String);

impl Csv {
    /// Starts with a header line.
    pub fn new(columns: &[&str]) -> Self {
        // The byte order mark makes Excel read it as UTF-8.
        let mut csv = Self("\u{feff}".to_owned());
        csv.row(columns);
        csv
    }

    /// Adds a line.
    pub fn row(&mut self, cells: &[&str]) {
        for (i, cell) in cells.iter().enumerate() {
            if i > 0 {
                self.0.push(',');
            }
            self.cell(cell);
        }
        self.0.push_str("\r\n");
    }

    fn cell(&mut self, text: &str) {
        // A spreadsheet runs a cell that starts like this as a formula, and
        // names and outputs come from devices.
        let formula = text.starts_with(['=', '+', '-', '@', '\t', '\r']) && text.parse::<f64>().is_err();
        if !formula && !text.contains([',', '"', '\n', '\r']) {
            self.0.push_str(text);
            return;
        }
        self.0.push('"');
        if formula {
            self.0.push('\'');
        }
        self.0.push_str(&text.replace('"', "\"\""));
        self.0.push('"');
    }

    /// The file.
    pub fn into_text(self) -> String {
        self.0
    }

    /// The answer to a download. `name` is a fixed file name.
    pub fn download(self, name: &'static str) -> Response {
        let mut res = self.0.into_response();
        let headers = res.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/csv; charset=utf-8"),
        );
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
            headers.insert(header::CONTENT_DISPOSITION, v);
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_quoted_and_never_formulas() {
        let mut csv = Csv::new(&["Host", "Output"]);
        csv.row(&["sw-1", "5 of 5, \"fine\"\nreally"]);
        csv.row(&["=HYPERLINK(\"http://x\")", "-3.5"]);
        csv.row(&["@sum", "-cmd"]);
        assert_eq!(
            csv.0,
            "\u{feff}Host,Output\r\nsw-1,\"5 of 5, \"\"fine\"\"\nreally\"\r\n\"'=HYPERLINK(\"\"http://x\"\")\",-3.5\r\n\"'@sum\",\"'-cmd\"\r\n"
        );
    }
}
