//! Checks from scripts that somebody put on the host of an agent (phase 5,
//! E1). A script prints a line for each check, as v1 and other tools know it:
//!
//! ```text
//! 0 "Backup age" hours=7;26;50 The last one is 7 hours old
//! P "Queue" length=12;100;500
//! 2 Mail - The mail server does not answer
//! ```
//!
//! First how it is: 0 fine, 1 warning, 2 critical, 3 unknown, or `P` when the
//! levels behind the numbers say it. Then its name, numbers or `-`, and a text.

/// Checks that the scripts of one host can have.
pub const MAX_CHECKS: usize = 200;
/// Characters of a name, and of a text.
pub const MAX_NAME: usize = 100;
/// Sentinel keeps a word of 500, and one has the state before it.
pub const MAX_TEXT: usize = 480;
/// Numbers of one check.
pub const MAX_NUMBERS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    Ok,
    Warning,
    /// Between the two, so that the worst of several is the highest.
    Unknown,
    Critical,
}

impl How {
    /// As the value `script_check` begins.
    pub fn word(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Unknown => "unknown",
            Self::Critical => "critical",
        }
    }
}

/// What a line says.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub how: How,
    pub name: String,
    pub numbers: Vec<Number>,
    pub text: String,
}

/// `size=12.5GB`: a number with its name and unit.
#[derive(Debug, Clone, PartialEq)]
pub struct Number {
    pub name: String,
    pub value: f64,
    pub unit: String,
}

/// Reads a line, or says what is wrong with it.
pub fn line(text: &str) -> Result<Line, &'static str> {
    let clean = |t: &str| -> String {
        // `\n` is how other tools write a second line.
        let t = t.replace("\\n", "\n");
        t.chars()
            .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
            .collect()
    };
    let (state, rest) = text.trim().split_once(char::is_whitespace).ok_or(SHAPE)?;
    let rest = rest.trim_start();
    let (name, rest) = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').ok_or("the name has no second quote")?,
        None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
    };
    let name = clean(name.trim()).replace('\n', " ");
    if name.is_empty() {
        return Err(SHAPE);
    }
    if name.chars().count() > MAX_NAME {
        return Err("the name is longer than 100 characters");
    }
    let rest = rest.trim_start();
    let (numbers, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let mut found = Vec::new();
    let mut worst = How::Ok;
    if !matches!(numbers, "" | "-") {
        for one in numbers.split('|') {
            let (number, how) = number(one)?;
            worst = worst.max(how);
            found.push(number);
        }
    }
    if found.len() > MAX_NUMBERS {
        return Err("a check can have 20 numbers");
    }
    let how = match state {
        "0" => How::Ok,
        "1" => How::Warning,
        "2" => How::Critical,
        "3" => How::Unknown,
        "P" if found.is_empty() => return Err("P needs a number with levels, such as size=12;80;90"),
        "P" => worst,
        _ => return Err("a line begins with 0, 1, 2, 3 or P"),
    };
    Ok(Line {
        how,
        name,
        numbers: found,
        text: clean(text.trim()).chars().take(MAX_TEXT).collect(),
    })
}

const SHAPE: &str = "a line looks like this: 0 \"Name\" - Text";

/// `size=12;80;90`: a number, and from when on it is a problem.
fn number(text: &str) -> Result<(Number, How), &'static str> {
    const WRONG: &str = "numbers look like this: size=12 or size=12;80;90, and - when there are none";
    let (name, rest) = text.split_once('=').ok_or(WRONG)?;
    let mut parts = rest.split(';');
    let first = parts.next().unwrap_or_default();
    let digits = first.trim_end_matches(|c: char| c.is_alphabetic() || matches!(c, '%' | '/' | '°'));
    let value: f64 = digits.parse().map_err(|_| WRONG)?;
    let unit = &first[digits.len()..];
    let fine = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/');
    if name.is_empty() || name.len() > 64 || !name.chars().all(fine) || unit.len() > 16 || !value.is_finite()
    {
        return Err(WRONG);
    }
    // Above `80`; or below 10 and above 80, as `10:80`.
    let mut over = || -> Result<bool, &'static str> {
        let level = parts.next().unwrap_or_default();
        let (low, high) = level.split_once(':').unwrap_or(("", level));
        let read = |t: &str| match t {
            "" => Ok(None),
            t => t.parse::<f64>().map(Some).map_err(|_| WRONG),
        };
        Ok(read(high)?.is_some_and(|h| value >= h) || read(low)?.is_some_and(|l| value < l))
    };
    let (warning, critical) = (over()?, over()?);
    let how = match (warning, critical) {
        (_, true) => How::Critical,
        (true, false) => How::Warning,
        _ => How::Ok,
    };
    let number = Number {
        name: name.to_owned(),
        value,
        unit: unit.to_owned(),
    };
    Ok((number, how))
}

/// The numbers as the agent sends them, `size=12.5GB free=3`, as many as fit;
/// none of the parts has a space in it.
pub fn write(numbers: &[Number]) -> String {
    let mut text = String::new();
    for n in numbers {
        let one = format!("{}={}{}", n.name, n.value, n.unit);
        if text.chars().count() + one.chars().count() > MAX_TEXT {
            break;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&one);
    }
    text
}

/// What [`write`] wrote. What cannot be read is left out.
pub fn read(text: &str) -> Vec<Number> {
    let all = text.split(' ').filter_map(|t| number(t).ok());
    all.take(MAX_NUMBERS).map(|(n, _)| n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_a_check() -> Result<(), &'static str> {
        let full = line("1 \"Backup age\" hours=27.5;26;50|size=812MB It is late\\nCall Alex\r")?;
        assert_eq!((full.how, full.name.as_str()), (How::Warning, "Backup age"));
        assert_eq!(full.text, "It is late\nCall Alex");
        assert_eq!(write(&full.numbers), "hours=27.5 size=812MB");
        assert_eq!(read(&write(&full.numbers)), full.numbers);
        assert_eq!(full.numbers[1].unit, "MB");

        let short = line("2 Mail - no answer")?;
        assert_eq!((short.how, short.name.as_str()), (How::Critical, "Mail"));
        assert_eq!((short.numbers.len(), short.text.as_str()), (0, "no answer"));
        assert_eq!(line("0 Mail")?.text, "");
        assert_eq!(line("3 \"Two words\"")?.how, How::Unknown);
        Ok(())
    }

    #[test]
    fn levels_say_how_it_is() -> Result<(), &'static str> {
        for (numbers, how) in [
            ("a=79;80;90", How::Ok),
            ("a=80;80;90", How::Warning),
            ("a=90%;80;90;0;100", How::Critical),
            ("a=9;10:80", How::Warning),
            ("a=1", How::Ok),
            ("a=1;;1|b=0", How::Critical),
            ("a=-5;-10;0", How::Warning),
        ] {
            assert_eq!(line(&format!("P x {numbers} text"))?.how, how, "{numbers}");
        }
        Ok(())
    }

    #[test]
    fn what_is_no_check_is_said() {
        for wrong in [
            "",
            "0",
            "4 x -",
            "OK all good",
            "0 \"x - text",
            "0 \"\" - text",
            "P x - text",
            "0 x text without numbers",
            "0 x a=b",
            "0 x a=1;high",
            "0 x a=NaN",
            "0 x =1",
        ] {
            assert!(line(wrong).is_err(), "{wrong}");
        }
        assert!(line(&format!("0 {} -", "a".repeat(101))).is_err());
    }
}
