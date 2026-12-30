//! A few questions to systemd over D-Bus, by hand: the agent starts no
//! programs, and questions that only read need no library. Wire format:
//! <https://dbus.freedesktop.org/doc/dbus-specification.html>.

use std::io::{self, BufRead, BufReader, Error, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// The longest answer that makes sense: a thousand units of 500 bytes.
const LARGEST: usize = 1024 * 1024;
/// Messages to look at; a bus sends some that nobody asked for.
const MOST: usize = 20;

const SYSTEMD: &str = "org.freedesktop.systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";

fn odd() -> Error {
    ErrorKind::InvalidData.into()
}

/// What a call takes along.
#[derive(Debug, Clone, Copy)]
enum Arg<'a> {
    Text(&'a str),
    Texts(&'a [&'a str]),
}

/// A unit that is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// With its kind: `nginx.service`.
    pub name: String,
    /// `active`, `inactive`, `failed`, `activating` and others.
    pub active: String,
    /// More exactly, by kind: `running`, `exited`, `auto-restart`.
    pub sub: String,
    /// To ask more about it.
    path: String,
}

/// A value of a unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Property {
    Text(String),
    Texts(Vec<String>),
    Number(i64),
}

/// systemd, as anyone may ask it.
#[derive(Debug)]
pub struct Systemd<S> {
    bus: BufReader<S>,
}

impl Systemd<UnixStream> {
    /// `long` is how long one answer may take.
    pub fn connect(long: Duration) -> io::Result<Self> {
        let bus = UnixStream::connect("/run/dbus/system_bus_socket")?;
        let long = Some(long);
        bus.set_read_timeout(long)?;
        bus.set_write_timeout(long)?;
        Self::new(bus, rustix::process::geteuid().as_raw())
    }
}

impl<S: Read + Write> Systemd<S> {
    pub fn new(bus: S, user: u32) -> io::Result<Self> {
        let mut bus = BufReader::new(bus);
        // Who we are, in letters, and those in hexadecimal.
        let user: String = user.to_string().bytes().map(|b| format!("{b:02x}")).collect();
        bus.get_mut()
            .write_all(format!("\0AUTH EXTERNAL {user}\r\n").as_bytes())?;
        let mut line = String::new();
        bus.by_ref().take(200).read_line(&mut line)?;
        if !line.starts_with("OK ") {
            return Err(ErrorKind::PermissionDenied.into());
        }
        bus.get_mut().write_all(b"BEGIN\r\n")?;
        let mut new = Self { bus };
        let bus = "org.freedesktop.DBus";
        new.ask([bus, "/org/freedesktop/DBus", bus, "Hello"], &[])?;
        Ok(new)
    }

    /// One word about the system, such as `running` or `stopping`.
    pub fn system_state(&mut self) -> io::Result<String> {
        match self.property(MANAGER_PATH, "Manager", "SystemState")? {
            Property::Text(state) => Ok(state),
            _ => Err(odd()),
        }
    }

    /// Loaded units, of these states and names; an empty list is any.
    pub fn units(&mut self, states: &[&str], names: &[&str]) -> io::Result<Vec<Unit>> {
        let args = [Arg::Texts(states), Arg::Texts(names)];
        let body = self.ask([SYSTEMD, MANAGER_PATH, MANAGER, "ListUnitsByPatterns"], &args)?;
        let mut body = Body::new(&body);
        body.list(|b| {
            let name = b.text()?;
            // What it is for, and whether its file could be read.
            b.text()?;
            b.text()?;
            let (active, sub) = (b.text()?, b.text()?);
            // What it follows; then its path, and a job that waits for it.
            b.text()?;
            let path = b.text()?;
            b.number()?;
            b.text()?;
            b.text()?;
            Some(Unit {
                name,
                active,
                sub,
                path,
            })
        })
        .ok_or_else(odd)
    }

    /// Unit files with these names: path, and `enabled`, `disabled`, `static`.
    pub fn unit_files(&mut self, names: &[&str]) -> io::Result<Vec<(String, String)>> {
        let args = [Arg::Texts(&[]), Arg::Texts(names)];
        let body = self.ask([SYSTEMD, MANAGER_PATH, MANAGER, "ListUnitFilesByPatterns"], &args)?;
        let mut body = Body::new(&body);
        body.list(|b| Some((b.text()?, b.text()?))).ok_or_else(odd)
    }

    /// A value of a unit: `Unit` and `Type`, or `Service` and `Result`.
    pub fn of_unit(&mut self, unit: &Unit, of: &str, name: &str) -> io::Result<Property> {
        self.property(&unit.path, of, name)
    }

    fn property(&mut self, path: &str, of: &str, name: &str) -> io::Result<Property> {
        let of = format!("{SYSTEMD}.{of}");
        let to = [SYSTEMD, path, "org.freedesktop.DBus.Properties", "Get"];
        let body = self.ask(to, &[Arg::Text(&of), Arg::Text(name)])?;
        Body::new(&body).variant().ok_or_else(odd)
    }

    /// Asks `[destination, path, interface, member]` and waits for the answer.
    fn ask(&mut self, to: [&str; 4], args: &[Arg<'_>]) -> io::Result<Vec<u8>> {
        // One at a time, so all may have the same number.
        self.bus.get_mut().write_all(&call(1, to, args))?;
        for _ in 0..MOST {
            match message(&mut self.bus)? {
                (2, body) => return Ok(body),
                (3, _) => return Err(ErrorKind::Unsupported.into()),
                _ => {}
            }
        }
        Err(odd())
    }
}

fn pad(out: &mut Vec<u8>, to: usize) {
    out.resize(out.len().next_multiple_of(to), 0);
}

fn number(out: &mut Vec<u8>, n: usize) {
    // None of ours is near the limit.
    out.extend(u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes());
}

fn text(out: &mut Vec<u8>, text: &str) {
    pad(out, 4);
    number(out, text.len());
    out.extend(text.as_bytes());
    out.push(0);
}

fn call(serial: usize, [to, path, interface, member]: [&str; 4], args: &[Arg<'_>]) -> Vec<u8> {
    let (mut body, mut kinds) = (Vec::new(), String::new());
    for arg in args {
        match arg {
            Arg::Text(t) => {
                kinds.push('s');
                text(&mut body, t);
            }
            Arg::Texts(all) => {
                kinds.push_str("as");
                let mut inner = Vec::new();
                for t in *all {
                    text(&mut inner, t);
                }
                // Both begin at a multiple of 4, so nothing moves.
                pad(&mut body, 4);
                number(&mut body, inner.len());
                body.extend(inner);
            }
        }
    }
    // Little endian, a call, no flags, version 1.
    let mut out = vec![b'l', 1, 0, 1];
    number(&mut out, body.len());
    number(&mut out, serial);
    let mut fields = Vec::new();
    for (code, kind, value) in [
        (1, b'o', path),
        (2, b's', interface),
        (3, b's', member),
        (6, b's', to),
    ] {
        pad(&mut fields, 8);
        fields.extend([code, 1, kind, 0]);
        text(&mut fields, value);
    }
    if !kinds.is_empty() {
        pad(&mut fields, 8);
        fields.extend([8, 1, b'g', 0, u8::try_from(kinds.len()).unwrap_or(0)]);
        fields.extend(kinds.as_bytes());
        fields.push(0);
    }
    number(&mut out, fields.len());
    out.extend(fields);
    pad(&mut out, 8);
    out.extend(body);
    out
}

/// The next message: its kind and its body.
fn message(bus: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 16];
    bus.read_exact(&mut head)?;
    if head[0] != b'l' {
        return Err(ErrorKind::Unsupported.into());
    }
    let at = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]) as usize;
    let (body, fields) = (at(4), at(12));
    if body > LARGEST || fields > LARGEST {
        return Err(odd());
    }
    let mut rest = vec![0; fields.next_multiple_of(8) + body];
    bus.read_exact(&mut rest)?;
    Ok((head[1], rest.split_off(fields.next_multiple_of(8))))
}

/// Reads an answer from its start to its end.
struct Body<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Body<'a> {
    fn new(all: &'a [u8]) -> Self {
        Self { all, at: 0 }
    }

    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        // A number begins at a multiple of its size.
        self.at = self.at.next_multiple_of(N);
        let found = *self.all.get(self.at..)?.first_chunk()?;
        self.at += N;
        Some(found)
    }

    fn number(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    /// A text or a path.
    fn text(&mut self) -> Option<String> {
        let size = usize::try_from(self.number()?).ok()?;
        let end = self.at.checked_add(size)?;
        let text = String::from_utf8_lossy(self.all.get(self.at..end)?).into_owned();
        self.at = end + 1;
        Some(text)
    }

    /// A list of structures, each of which begins at a multiple of 8.
    fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let size = usize::try_from(self.number()?).ok()?;
        self.at = self.at.next_multiple_of(8);
        let end = self.at.checked_add(size).filter(|end| *end <= self.all.len())?;
        let mut found = Vec::new();
        while self.at < end {
            self.at = self.at.next_multiple_of(8);
            found.push(one(self)?);
        }
        Some(found)
    }

    /// A list of texts.
    fn texts(&mut self) -> Option<Vec<String>> {
        let size = usize::try_from(self.number()?).ok()?;
        let end = self.at.checked_add(size).filter(|end| *end <= self.all.len())?;
        let mut found = Vec::new();
        while self.at < end {
            found.push(self.text()?);
        }
        Some(found)
    }

    fn variant(&mut self) -> Option<Property> {
        if self.all.get(self.at..self.at + 4) == Some(b"\x02as\0") {
            self.at += 4;
            return self.texts().map(Property::Texts);
        }
        let kind = self.all.get(self.at..self.at + 3)?;
        self.at += 3;
        // Otherwise a signature of one letter; `b` is a number that is 0 or 1.
        match kind {
            b"\x01s\0" => self.text().map(Property::Text),
            b"\x01b\0" | b"\x01u\0" => self.number().map(|n| Property::Number(n.into())),
            b"\x01t\0" => self
                .bytes()
                .map(u64::from_le_bytes)
                .map(|n| Property::Number(i64::try_from(n).unwrap_or(i64::MAX))),
            b"\x01i\0" => self
                .bytes()
                .map(i32::from_le_bytes)
                .map(|n| Property::Number(n.into())),
            _ => None,
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Cursor;

    /// Says what it was told to, whatever it hears.
    pub struct Bus(Cursor<Vec<u8>>, Vec<u8>);

    impl Read for Bus {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Bus {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.1.extend(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    pub fn says(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![b'l', kind, 1, 1];
        number(&mut out, body.len());
        number(&mut out, 9);
        // A field of 5 bytes, filled up to 8.
        number(&mut out, 5);
        out.extend([5, 1, b'u', 0, 1, 0, 0, 0]);
        out.extend(body);
        out
    }

    /// A bus with these answers, after the one to "Hello".
    pub fn bus(answers: &[Vec<u8>]) -> io::Result<Systemd<Bus>> {
        let mut all = b"OK 1234\r\n".to_vec();
        all.extend(says(2, b"\x04\0\0\0:1.7\0"));
        all.extend(answers.concat());
        Systemd::new(Bus(Cursor::new(all), Vec::new()), 998)
    }

    pub fn word(text: &str) -> Vec<u8> {
        let mut out = b"\x01s\0\0".to_vec();
        super::text(&mut out, text);
        says(2, &out)
    }

    pub fn words(all: &[&str]) -> Vec<u8> {
        let mut inner = Vec::new();
        for t in all {
            super::text(&mut inner, t);
        }
        let mut out = b"\x02as\0".to_vec();
        number(&mut out, inner.len());
        out.extend(inner);
        says(2, &out)
    }

    pub fn list(rows: &[&[&str]]) -> Vec<u8> {
        let mut inner = Vec::new();
        for row in rows {
            pad(&mut inner, 8);
            for (i, t) in row.iter().enumerate() {
                // A unit has the number of a job after its path.
                if i == 7 {
                    pad(&mut inner, 4);
                    number(&mut inner, 0);
                }
                super::text(&mut inner, t);
            }
        }
        let mut out = Vec::new();
        number(&mut out, inner.len());
        pad(&mut out, 8);
        out.extend(inner);
        says(2, &out)
    }

    #[test]
    fn it_hears_that_the_system_stops() -> io::Result<()> {
        let signal = says(4, b"\x04\0\0\0:1.7\0");
        assert_eq!(bus(&[signal, word("stopping")])?.system_state()?, "stopping");
        // No systemd on this bus, nonsense, and nothing.
        assert!(bus(&[says(3, b"")])?.system_state().is_err());
        assert!(bus(&[says(2, b"\x01s\0\0\xff\0\0\0x")])?.system_state().is_err());
        assert!(bus(&[])?.system_state().is_err());
        let no = Bus(Cursor::new(b"REJECTED\r\n".to_vec()), Vec::new());
        assert!(Systemd::new(no, 0).is_err());
        Ok(())
    }

    #[test]
    fn it_lists_units() -> io::Result<()> {
        let row = |name: &'static str, active, sub| {
            [name, "What it is", "loaded", active, sub, "", "/u/1", "", "/"]
        };
        let (a, b) = (
            row("nginx.service", "active", "running"),
            row("x.service", "failed", "failed"),
        );
        let units = bus(&[list(&[&a, &b])])?.units(&[], &["*.service"])?;
        let said: Vec<[&str; 3]> = units.iter().map(|u| [&*u.name, &*u.sub, &*u.path]).collect();
        assert_eq!(
            said,
            [
                ["nginx.service", "running", "/u/1"],
                ["x.service", "failed", "/u/1"]
            ]
        );
        assert_eq!(bus(&[list(&[])])?.units(&[], &[])?, []);
        // An answer that ends too early.
        assert!(bus(&[says(2, b"\xff\0\0\0\0\0\0\0")])?.units(&[], &[]).is_err());
        assert!(
            bus(&[says(2, b"\x08\0\0\0\0\0\0\0\xff\xff\xff\xff\0\0\0\0")])?
                .units(&[], &[])
                .is_err()
        );
        Ok(())
    }
}
