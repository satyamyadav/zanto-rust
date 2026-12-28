//! The address of a model server: where it is, and whether it may be asked at all
//! (10 section 3). Always decided on the parsed host, never on the text.

use url::{Host, Url};

/// The parsed address. None if it holds more than a server's address may.
fn parsed(address: &str) -> Option<Url> {
    let typed = address.trim();
    let start = |s: &str| {
        typed
            .get(..s.len())
            .is_some_and(|t| t.eq_ignore_ascii_case(s))
    };
    if !start("http://") && !start("https://") {
        return None;
    }
    let url = Url::parse(typed).ok()?;
    // The host as written must be the host as understood: "2130706433", "0x7f.1" and
    // "name@host" are not what they look like.
    let rest = typed.split_once("://")?.1;
    let written = rest
        .split(['/', '\\', '?', '#'])
        .next()?
        .to_ascii_lowercase();
    let host = url.host_str()?.to_ascii_lowercase();
    let port = written.strip_prefix(&host)?;
    let plain = port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()));
    (plain && url.query().is_none() && url.fragment().is_none()).then_some(url)
}

/// Whether an address is on this computer: localhost, 127.0.0.0/8 or ::1.
pub fn is_here(address: &str) -> bool {
    match parsed(address).as_ref().and_then(Url::host) {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Whether it is on this computer or in the home network.
fn is_near(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => {
            name == "localhost" || name.ends_with(".local") || name.ends_with(".home.arpa")
        }
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Some(Host::Ipv6(ip)) => {
            let first = ip.segments()[0];
            // Unique local (fc00::/7) and link local (fe80::/10).
            ip.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
        None => false,
    }
}

/// The address as it is saved, or why it can't be used.
pub fn check(typed: &str) -> Result<String, String> {
    let typed = typed.trim().trim_end_matches('/');
    let url = parsed(typed).ok_or(
        "Write the address like http://localhost:1234, without a user name or anything after \"?\".",
    )?;
    if url.scheme() == "http" && !is_near(&url) {
        return Err(
            "Only this Mac and your home network can use http://. Use https:// for this address."
                .into(),
        );
    }
    Ok(typed.into())
}

/// `host`, or `host:port`, to name the server to the user.
pub fn host(address: &str) -> Option<String> {
    let url = Url::parse(address.trim()).ok()?;
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.into(),
    })
}

/// Where the OpenAI calls are: without a path of its own, under `/v1`.
pub(crate) fn api_base(address: &str) -> String {
    let typed = address.trim().trim_end_matches('/');
    let bare = Url::parse(typed).is_ok_and(|u| u.path() == "/");
    match bare {
        true => format!("{typed}/v1"),
        false => typed.into(),
    }
}

/// The server without a path.
pub(crate) fn origin(address: &str) -> Option<String> {
    let url = Url::parse(address.trim()).ok()?;
    let origin = url.origin().ascii_serialization();
    (origin != "null").then_some(origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_computer_is_here() {
        for here in [
            "http://localhost:11434",
            "http://LocalHost:1234/v1",
            "HTTP://127.0.0.1:1/",
            "https://127.8.9.1",
            "http://[::1]:1",
        ] {
            assert!(is_here(here), "{here}");
        }
        for away in [
            "http://localhost.evil.com",
            "http://localhost.",
            "http://127.0.0.1.evil.com",
            "http://localhost@evil.com",
            "http://evil.com@localhost",
            "http://user:pw@127.0.0.1",
            "http://localhost:1@evil.com",
            "http://evil.com\\@localhost",
            "http://evil.com/#@localhost",
            "http://2130706433",
            "http://0x7f.1",
            "http://017700000001",
            "http://127.1",
            "http://0.0.0.0:1",
            "http://[::ffff:127.0.0.1]",
            "http://192.168.1.5",
            "ftp://localhost",
            "localhost:11434",
            "http:localhost",
            "nonsense",
            "",
        ] {
            assert!(!is_here(away), "{away}");
        }
    }

    #[test]
    fn http_is_only_for_this_computer_and_the_home_network() {
        for fine in [
            "http://localhost:1234/v1/",
            "http://192.168.1.5:8080",
            "http://10.0.0.2",
            "http://172.16.0.9",
            "http://169.254.1.1",
            "http://studio.local:1234",
            "http://nas.home.arpa",
            "http://[fd00::1]:1",
            "http://[fe80::1]",
            "https://models.example.com/v1",
            "https://8.8.8.8",
        ] {
            assert!(check(fine).is_ok(), "{fine}");
        }
        for refused in [
            "http://models.example.com",
            "http://8.8.8.8",
            "http://172.32.0.1",
            "http://100.64.0.1",
            "http://studio.local.evil.com",
            "http://localhost.evil.com",
            "http://2130706433",
            "https://me:secret@example.com",
            "https://example.com/v1?key=x",
            "file:///tmp/x",
            "example.com",
            "http://",
        ] {
            assert!(check(refused).is_err(), "{refused}");
        }
        assert_eq!(
            check(" http://localhost:1/v1/ ").unwrap(),
            "http://localhost:1/v1"
        );
    }

    #[test]
    fn a_bare_address_gets_the_usual_path() {
        assert_eq!(
            api_base("http://localhost:1234/"),
            "http://localhost:1234/v1"
        );
        assert_eq!(
            api_base("https://a.example/openai/v1"),
            "https://a.example/openai/v1"
        );
        assert_eq!(
            origin("https://a.example:8/v1").unwrap(),
            "https://a.example:8"
        );
        assert_eq!(host("http://[::1]:5/v1").unwrap(), "[::1]:5");
    }
}
