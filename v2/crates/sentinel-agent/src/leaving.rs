//! Whether the whole system stops, or only the agent: asked when the agent is
//! told to stop, so that Sentinel can say that a host went away on purpose.

/// systemd knows. It is asked over D-Bus, by hand: the agent starts no
/// programs, and one question needs no library. Whatever goes wrong, the
/// answer is no.
#[cfg(unix)]
pub fn system_stops() -> bool {
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let ask = || {
        let bus = UnixStream::connect("/run/dbus/system_bus_socket")?;
        bus.set_read_timeout(Some(Duration::from_secs(1)))?;
        bus.set_write_timeout(Some(Duration::from_secs(1)))?;
        dbus::system_state(bus, rustix::process::geteuid().as_raw())
    };
    ask().is_ok_and(|state| state == "stopping")
}

#[cfg(unix)]
mod dbus {
    use std::io::{self, BufRead, BufReader, Error, ErrorKind, Read, Write};

    /// The longest answer that makes sense.
    const LARGEST: usize = 64 * 1024;
    /// Messages to look at; a bus sends some that nobody asked for.
    const MOST: usize = 20;

    /// One word about the system, such as `running` or `stopping`.
    pub fn system_state<S: Read + Write>(bus: S, user: u32) -> io::Result<String> {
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
        let mut out = b"BEGIN\r\n".to_vec();
        out.extend(call(
            1,
            [
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "Hello",
            ],
            &[],
        ));
        out.extend(call(
            2,
            [
                "org.freedesktop.systemd1",
                "/org/freedesktop/systemd1",
                "org.freedesktop.DBus.Properties",
                "Get",
            ],
            &["org.freedesktop.systemd1.Manager", "SystemState"],
        ));
        bus.get_mut().write_all(&out)?;

        let mut answers = 0;
        for _ in 0..MOST {
            let (kind, body) = message(&mut bus)?;
            match kind {
                // Those come in the order of the calls.
                2 => answers += 1,
                3 => return Err(ErrorKind::Unsupported.into()),
                _ => continue,
            }
            if answers == 2 {
                return word(&body).ok_or_else(|| ErrorKind::InvalidData.into());
            }
        }
        Err(ErrorKind::InvalidData.into())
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

    /// A call of `[destination, path, interface, member]` with texts.
    fn call(serial: usize, [to, path, interface, member]: [&str; 4], texts: &[&str]) -> Vec<u8> {
        let mut body = Vec::new();
        for t in texts {
            text(&mut body, t);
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
        if !texts.is_empty() {
            pad(&mut fields, 8);
            fields.extend([8, 1, b'g', 0, u8::try_from(texts.len()).unwrap_or(0)]);
            fields.extend(texts.iter().map(|_| b's'));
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
            return Err(Error::from(ErrorKind::InvalidData));
        }
        let mut rest = vec![0; fields.next_multiple_of(8) + body];
        bus.read_exact(&mut rest)?;
        Ok((head[1], rest.split_off(fields.next_multiple_of(8))))
    }

    /// A text in a variant.
    fn word(body: &[u8]) -> Option<String> {
        let rest = body.strip_prefix(b"\x01s\0\0")?;
        let (size, rest) = rest.split_first_chunk()?;
        let text = rest.get(..u32::from_le_bytes(*size) as usize)?;
        String::from_utf8(text.to_vec()).ok()
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::Cursor;

        /// Says what it was told to, whatever it hears.
        struct Bus(Cursor<Vec<u8>>, Vec<u8>);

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

        fn says(kind: u8, body: &[u8]) -> Vec<u8> {
            let mut out = vec![b'l', kind, 1, 1];
            number(&mut out, body.len());
            number(&mut out, 9);
            // A field of 5 bytes, filled up to 8.
            number(&mut out, 5);
            out.extend([5, 1, b'u', 0, 1, 0, 0, 0]);
            out.extend(body);
            out
        }

        fn asked(messages: &[Vec<u8>]) -> io::Result<String> {
            let mut all = b"OK 1234\r\n".to_vec();
            all.extend(messages.concat());
            system_state(Bus(Cursor::new(all), Vec::new()), 998)
        }

        #[test]
        fn it_hears_that_the_system_stops() -> io::Result<()> {
            let hello = says(2, b"\x04\0\0\0:1.7\0");
            let signal = says(4, b"\x04\0\0\0:1.7\0");
            let state = says(2, b"\x01s\0\0\x08\0\0\0stopping\0");
            assert_eq!(asked(&[hello.clone(), signal, state])?, "stopping");
            // No systemd on this bus, nonsense, and nothing.
            assert!(asked(&[hello.clone(), says(3, b"")]).is_err());
            assert!(asked(&[hello.clone(), says(2, b"\x01s\0\0\xff\0\0\0x")]).is_err());
            assert!(asked(&[hello]).is_err());
            assert!(system_state(Bus(Cursor::new(b"REJECTED\r\n".to_vec()), Vec::new()), 0).is_err());
            Ok(())
        }
    }
}
