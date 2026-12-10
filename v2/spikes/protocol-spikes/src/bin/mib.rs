//! Spike: mib-rs on the IETF MIBs Sentinel ships today, plus a broken upload.
//!
//! `cargo run -p protocol-spikes --bin mib [dir]` (default: the v1 IETF set).

use std::time::Instant;

use anyhow::Context;

fn main() -> anyhow::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "../backend/internal/mib/ietf".to_owned());

    let t = Instant::now();
    let mib = mib_rs::Loader::new()
        .source(mib_rs::source::dir(&dir).with_context(|| format!("reading {dir}"))?)
        .load()
        .context("loading all modules")?;
    println!(
        "loaded {} modules from {dir} in {:?}, {} diagnostics",
        mib.modules().count(),
        t.elapsed(),
        mib.diagnostics().len()
    );

    for name in [
        "ifHCInOctets",
        "ifOperStatus",
        "sysUpTime",
        "upsBatteryStatus",
        "ifDescr.7",
    ] {
        match mib.resolve_oid(name) {
            Ok(oid) => {
                let back = mib.lookup_oid(&oid);
                println!("  {name} -> {oid} -> {}", back.name());
            }
            Err(e) => println!("  {name}: not resolved ({e})"),
        }
    }

    // A vendor MIB someone uploads with a mistake: missing import.
    let broken = mib_rs::source::memory(
        "BROKEN-MIB",
        r#"BROKEN-MIB DEFINITIONS ::= BEGIN
IMPORTS MODULE-IDENTITY, OBJECT-TYPE, enterprises FROM SNMPv2-SMI;
brokenMib MODULE-IDENTITY
    LAST-UPDATED "202612100000Z" ORGANIZATION "x" CONTACT-INFO "x" DESCRIPTION "x"
    ::= { enterprises 99998 }
temp OBJECT-TYPE
    SYNTAX DisplayString
    MAX-ACCESS read-only
    STATUS current
    DESCRIPTION "uses DisplayString without importing it"
    ::= { brokenMib 1 }
END
"#,
    );
    match mib_rs::Loader::new()
        .source(broken)
        .modules(["BROKEN-MIB"])
        .load()
    {
        Ok(m) => {
            println!("broken MIB loaded with {} diagnostics:", m.diagnostics().len());
            for d in m.diagnostics().iter().take(5) {
                println!("  {d:?}");
            }
            println!(
                "  temp resolves to {:?}",
                m.resolve_oid("temp").map(|o| o.to_string())
            );
        }
        Err(e) => println!("broken MIB refused: {e}"),
    }
    Ok(())
}
