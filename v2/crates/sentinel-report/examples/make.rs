//! Makes the PDF, or Word file, of a report in a JSON file: `cargo run -p sentinel-report
//! --example make -- report.json report.pdf`. For work on the template.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(from), Some(to)) = (args.next(), args.next()) else {
        return Err("make <report.json> <report.pdf>".into());
    };
    let doc: sentinel_report::Document = serde_json::from_slice(&std::fs::read(from)?)?;
    let word = std::path::Path::new(&to).extension().is_some_and(|e| e == "docx");
    let made = if word {
        sentinel_report::docx(&doc, None)?
    } else {
        sentinel_report::pdf(&doc, None)?
    };
    std::fs::write(to, made)?;
    Ok(())
}
