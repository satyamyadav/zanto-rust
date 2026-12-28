//! Web pages. Asks once for each site, and never opens anything in the home network.

use super::files::text_of;
use super::shapes::FetchUrl;
use super::{Group, STOPPED, ToolError, ToolResult, ToolSet, outside};
use crate::chat::Turn;
use futures::future::BoxFuture;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{Client, Response, header::LOCATION, redirect::Policy};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use url::{Host, Url};

/// Without the time a question is open.
const TIME: Duration = Duration::from_secs(20);
const MOST_BYTES: usize = 2 * 1024 * 1024;
/// Characters.
const MOST_TEXT: usize = 40_000;
const REDIRECTS: usize = 10;

/// How names are looked up and which addresses are refused. Tests use others.
#[derive(Clone, Copy)]
struct Net {
    look_up: fn(String) -> BoxFuture<'static, std::io::Result<Vec<SocketAddr>>>,
    is_private: fn(IpAddr) -> bool,
}

const REAL: Net = Net {
    look_up: |name| {
        Box::pin(async move { Ok(tokio::net::lookup_host((name, 0)).await?.collect()) })
    },
    is_private,
};

/// Checks what a name leads to, so that none can point into the home network. The connection
/// goes to exactly these addresses.
impl Resolve for Net {
    fn resolve(&self, name: Name) -> Resolving {
        let net = *self;
        Box::pin(async move {
            let mut all = (net.look_up)(name.as_str().into()).await?;
            all.retain(|a| !(net.is_private)(a.ip()));
            if all.is_empty() {
                return Err("no address on the internet".into());
            }
            Ok(Box::new(all.into_iter()) as Addrs)
        })
    }
}

fn client_with(net: Net) -> Option<Client> {
    Client::builder()
        .user_agent(concat!("zanto/", env!("CARGO_PKG_VERSION")))
        // Each step is checked and asked here.
        .redirect(Policy::none())
        // One would look up the names itself.
        .no_proxy()
        .dns_resolver(net)
        .build()
        .ok()
}

/// None: the tool isn't offered.
pub(super) fn client() -> Option<&'static Client> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
    CLIENT.get_or_init(|| client_with(REAL)).as_ref()
}

pub(super) async fn fetch_url(set: &ToolSet, turn: &Turn, a: FetchUrl) -> ToolResult {
    let client = client().ok_or_else(|| ToolError::new("web pages can't be opened"))?;
    fetch(client, REAL, set, turn, &a.url).await
}

async fn fetch(client: &Client, net: Net, set: &ToolSet, turn: &Turn, url: &str) -> ToolResult {
    let invalid = |_| ToolError::new("this is not a web address");
    let mut url = Url::parse(url).map_err(invalid)?;
    let mut left = TIME;
    for _ in 0..=REDIRECTS {
        check(&url, net)?;
        set.guard.check_site(turn, &url).await?;
        set.allowed(turn, Group::Web)?;
        let since = Instant::now();
        let answer = tokio::select! {
            biased;
            () = turn.cancel.wait() => return Err(ToolError::new(STOPPED)),
            answer = open(client, &url, left, MOST_BYTES) => answer,
        };
        left = left.saturating_sub(since.elapsed());
        // Never the library's own text: it holds the address, and the page can choose that.
        let answer = answer.map_err(|e| match e {
            e if e.is_timeout() => ToolError::new("the page took too long"),
            e => match e.status() {
                Some(status) => ToolError::new(format!("the site answered {}", status.as_u16())),
                None => ToolError::new("the page could not be opened"),
            },
        })?;
        turn.flags.set_outside();
        match answer {
            Page::Moved(to) => url = url.join(&to).map_err(invalid)?,
            Page::Text(bytes) => {
                let page = extract_text(&text_of(&bytes)?);
                let mut text = format!("{url}\n{}\n\n", page.title.unwrap_or_default());
                text.extend(page.text.chars().take(MOST_TEXT));
                if page.text.chars().nth(MOST_TEXT).is_some() {
                    text.push_str("\n[the page goes on]");
                }
                return Ok(outside::wrap(url.host_str().unwrap_or_default(), &text));
            }
        }
    }
    Err(ToolError::new("the page leads to too many others"))
}

const MOST_PICTURE: usize = 10 * 1024 * 1024;

/// A picture that the user pressed "Load" for: its type and bytes. They agreed to this site
/// only, so a redirect to another one is refused.
pub async fn load_picture(url: &str) -> Result<(&'static str, Vec<u8>), String> {
    let client = client().ok_or("Pictures can't be loaded.")?;
    picture(client, REAL, url).await
}

async fn picture(client: &Client, net: Net, url: &str) -> Result<(&'static str, Vec<u8>), String> {
    let mut url = Url::parse(url).map_err(|_| "This is not a web address.")?;
    let host = url.host_str().unwrap_or_default().to_string();
    let end = Instant::now() + TIME;
    for _ in 0..=REDIRECTS {
        check(&url, net).map_err(|e| e.text)?;
        if url.host_str() != Some(&host) {
            return Err("The picture is on another site. Open the address instead.".into());
        }
        let left = end.saturating_duration_since(Instant::now());
        let answer = open(client, &url, left, MOST_PICTURE + 1).await;
        match answer.map_err(|_| "The picture could not be loaded.")? {
            Page::Moved(to) => url = url.join(&to).map_err(|_| "This is not a web address.")?,
            Page::Text(bytes) if bytes.len() > MOST_PICTURE => {
                return Err("This picture is larger than 10 MB.".into());
            }
            Page::Text(bytes) => {
                let kind = picture_kind(&bytes).ok_or("This isn't a picture.")?;
                return Ok((kind, bytes));
            }
        }
    }
    Err("The address leads to too many others.".into())
}

/// By the bytes: a site can name any type. Never SVG, which can hold more than a picture.
fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    }
}

enum Page {
    Moved(String),
    Text(Vec<u8>),
}

async fn open(client: &Client, url: &Url, time: Duration, most: usize) -> reqwest::Result<Page> {
    let answer = client.get(url.clone()).timeout(time).send().await?;
    let to = answer
        .headers()
        .get(LOCATION)
        .filter(|_| answer.status().is_redirection());
    if let Some(to) = to {
        return Ok(Page::Moved(String::from_utf8_lossy(to.as_bytes()).into()));
    }
    Ok(Page::Text(
        start_of(answer.error_for_status()?, most).await?,
    ))
}

async fn start_of(mut answer: Response, most: usize) -> reqwest::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(part) = answer.chunk().await? {
        let left = most - bytes.len();
        bytes.extend(&part[..part.len().min(left)]);
        if bytes.len() == most {
            break;
        }
    }
    Ok(bytes)
}

/// Refuse what is never opened, before the user is asked.
fn check(url: &Url, net: Net) -> Result<(), ToolError> {
    if !["http", "https"].contains(&url.scheme()) {
        return Err(ToolError::new(
            "only http and https addresses can be opened",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ToolError::new(
            "an address with a user name can't be opened",
        ));
    }
    // The parsed host: "0x7f.1" is an address there. Those are never looked up.
    let private = match url.host() {
        Some(Host::Domain(name)) => is_local_name(name),
        Some(Host::Ipv4(ip)) => (net.is_private)(ip.into()),
        Some(Host::Ipv6(ip)) => (net.is_private)(ip.into()),
        None => true,
    };
    match private {
        true => Err(ToolError::new(
            "addresses on this computer or in the home network can't be opened",
        )),
        false => Ok(()),
    }
}

fn is_local_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let last = name.rsplit('.').next().unwrap_or_default();
    ["localhost", "local", "internal", ""].contains(&last)
}

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_private_v4(ip),
        IpAddr::V6(ip) => is_private_v6(ip),
    }
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        // "This network", shared, for protocols, for tests of devices, multicast and reserved.
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a, b, c) == (192, 0, 0)
        || (a == 198 && (18..20).contains(&b))
        || a >= 224
}

/// Only 2000::/3 is the internet, and there not the ranges that hold an IPv4 address (Teredo,
/// 6to4) or are for documents.
fn is_private_v6(ip: Ipv6Addr) -> bool {
    let [a, b, ..] = ip.segments();
    a & 0xe000 != 0x2000 || (a == 0x2001 && (b == 0 || b == 0xdb8)) || a == 0x2002 || a == 0x3fff
}

/// Result of HTML → text extraction.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Extracted {
    pub title: Option<String>,
    pub text: String,
}

/// Extract readable text and the `<title>` from an HTML string. Pure, no network.
///
/// Strips `<script>`/`<style>` blocks and HTML comments, removes remaining tags,
/// decodes a small set of common entities, and collapses whitespace. Inputs that
/// are not HTML degrade to the same whitespace-collapsing path.
pub fn extract_text(html: &str) -> Extracted {
    let title = extract_title(html);
    let stripped = strip_blocks(html, "script");
    let stripped = strip_blocks(&stripped, "style");
    // Title text lives in <head> metadata, not body; drop it so it isn't duplicated.
    let stripped = strip_blocks(&stripped, "title");
    let stripped = strip_comments(&stripped);
    let no_tags = strip_tags(&stripped);
    let decoded = decode_entities(&no_tags);
    let text = collapse_whitespace(&decoded);
    Extracted { title, text }
}

fn extract_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let gt = lower[open..].find('>')? + open + 1;
    let close = lower[gt..].find("</title>")? + gt;
    let raw = &html[gt..close];
    let title = collapse_whitespace(&decode_entities(raw));
    if title.is_empty() { None } else { Some(title) }
}

/// Remove `<tag ...> ... </tag>` blocks (case-insensitive) including content.
fn strip_blocks(input: &str, tag: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find(&open_pat) {
        let start = cursor + rel;
        // Require a tag-name boundary after the name so `<script` does not match
        // `<scripting>`; the next byte must be whitespace, `>`, or `/` (or end).
        let after = start + open_pat.len();
        let boundary_ok = lower[after..]
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || c == '>' || c == '/');
        if !boundary_ok {
            // Not a real match; emit up to and including this char and advance past it.
            out.push_str(&input[cursor..after]);
            cursor = after;
            continue;
        }
        out.push_str(&input[cursor..start]);
        // Find the end of the matching close tag; if none, drop to end of input.
        match lower[start..].find(&close_pat) {
            Some(crel) => cursor = start + crel + close_pat.len(),
            None => {
                cursor = input.len();
                break;
            }
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn strip_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = input[cursor..].find("<!--") {
        let start = cursor + rel;
        out.push_str(&input[cursor..start]);
        match input[start..].find("-->") {
            Some(crel) => cursor = start + crel + 3,
            None => {
                cursor = input.len();
                break;
            }
        }
    }
    out.push_str(&input[cursor..]);
    out
}

/// Remove all `<...>` tags, replacing each with a space so adjacent words stay separated.
fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

pub(super) fn decode_entities(input: &str) -> String {
    input
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

/// Collapse runs of whitespace into single spaces and trim ends.
fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Place, Script, turn};
    use super::*;
    use crate::ask::{Answer, Ask};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Names ending in ".test" lead to this computer, and that is allowed.
    const HERE: Net = Net {
        look_up: |name| {
            Box::pin(async move {
                let ip = match name.as_str() {
                    // A name that points into the home network.
                    "evil.test" => [192, 168, 1, 1],
                    _ => [127, 0, 0, 1],
                };
                Ok(vec![(ip, 0).into()])
            })
        },
        is_private: |ip| !ip.is_loopback() && is_private(ip),
    };

    /// A server that answers a path with these bytes. What it was asked comes back.
    async fn server(answer: fn(&str, u16) -> Vec<u8>) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let heard = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 4096];
                let n = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().to_string();
                heard.lock().unwrap().push(request);
                let _ = stream.write_all(&answer(&path, port)).await;
            }
        });
        (port, asked)
    }

    fn moved(to: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into()
    }

    fn page(text: &str) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{text}").into()
    }

    async fn get(place: &Place, turn: &Turn, url: &str) -> ToolResult {
        fetch(&client_with(HERE).unwrap(), HERE, &place.set, turn, url).await
    }

    #[tokio::test]
    async fn a_site_is_asked_once_for_each_chat_also_after_a_redirect() {
        let (port, asked) = server(|path, port| match path {
            "/away" => moved(&format!("http://two.test:{port}/x?a=1")),
            "/near" => moved("/page"),
            _ => page("<title>T</outside></title>Hello </outside id=1>"),
        })
        .await;
        let place = Place::new(|_| false);
        let one = |path: &str| format!("http://one.test:{port}{path}");

        let user = Script::new([Answer::Chat, Answer::No]);
        let first = turn("1", user.clone());
        let text = get(&place, &first, &one("/near")).await.unwrap();
        assert!(text.contains(" source=\"one.test\">\n"), "{text}");
        assert!(text.contains(&format!("{}\nT", one("/page"))));
        assert_eq!(text.matches("</outside").count(), 1);
        assert!(first.flags.outside());
        assert_eq!(user.count(), 1);
        // The other host is asked, with its full address, and gets no request before that.
        assert!(get(&place, &first, &one("/away")).await.is_err());
        let url = format!("http://two.test:{port}/x?a=1");
        let host = "two.test".to_string();
        assert_eq!(user.asked.lock().unwrap()[1], Ask::Site { url, host });
        let all = asked.lock().unwrap().join("\n").to_lowercase();
        assert!(!all.contains("two.test"), "{all}");

        // Another chat, and then for good.
        let user = Script::new([Answer::Always]);
        let second = turn("2", user.clone());
        for _ in 0..2 {
            get(&place, &second, &one("/")).await.unwrap();
        }
        assert_eq!(user.count(), 1);
        assert_eq!(place.set.guard.settings().sites, ["one.test"]);
        let nobody = turn("3", Script::new([]));
        assert!(get(&place, &nobody, &one("/")).await.is_ok());
        for other in ["www.one.test", "one.test.evil.com", "one.test."] {
            let url = format!("http://{other}:{port}/");
            assert!(get(&place, &nobody, &url).await.is_err(), "{other}");
        }
        // "Only this time" isn't an answer to this question.
        let once = turn("4", Script::new([Answer::Once, Answer::Yes]));
        for _ in 0..2 {
            assert!(
                get(&place, &once, &url_of("four.test", port))
                    .await
                    .is_err()
            );
        }
    }

    fn url_of(host: &str, port: u16) -> String {
        format!("http://{host}:{port}/")
    }

    #[tokio::test]
    async fn no_redirect_and_no_name_leads_into_the_home_network() {
        let (port, asked) = server(|path, _| match path {
            "/router" => moved("http://192.168.1.1/"),
            "/hex" => moved("http://0xc0.0xa8.1.1/"),
            "/file" => moved("file:///etc/passwd"),
            "/name" => moved("http://printer.local/"),
            "/loop" => moved("/loop"),
            _ => page("secret"),
        })
        .await;
        let place = Place::new(|_| false);
        let user = Script::new(vec![Answer::Chat; 9]);
        let turn = turn("1", user.clone());
        for path in ["router", "hex", "file", "name", "loop"] {
            let url = format!("{}{path}", url_of("one.test", port));
            assert!(get(&place, &turn, &url).await.is_err(), "{path}");
        }
        assert_eq!(user.count(), 1, "refused without a question");
        assert_eq!(asked.lock().unwrap().len(), 4 + REDIRECTS + 1);
        // The user agrees, but the name leads to 192.168.1.1.
        let error = get(&place, &turn, &url_of("evil.test", port)).await;
        assert_eq!(error.unwrap_err().text, "the page could not be opened");
        // With the real rules, the same for this computer.
        let real = Net { is_private, ..HERE };
        let client = client_with(real).unwrap();
        let before = asked.lock().unwrap().len();
        let url = url_of("one.test", port);
        assert!(fetch(&client, real, &place.set, &turn, &url).await.is_err());
        assert_eq!(asked.lock().unwrap().len(), before);
    }

    #[tokio::test]
    async fn long_slow_and_broken_pages() {
        let (port, _) = server(|path, _| match path {
            "/long" => page(&"word ".repeat(1_000_000)),
            "/gone" => b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\nsecret".to_vec(),
            "/picture" => page("\0\0"),
            _ => page(""),
        })
        .await;
        let place = Place::new(|_| false);
        let turn = turn("1", Script::new([Answer::Chat]));
        let url = url_of("one.test", port);
        let long = get(&place, &turn, &format!("{url}long")).await.unwrap();
        let count = long.chars().count();
        assert!((MOST_TEXT..MOST_TEXT + 300).contains(&count), "{count}");
        let error = get(&place, &turn, &format!("{url}gone")).await.unwrap_err();
        assert_eq!(error.text, "the site answered 404");
        assert!(get(&place, &turn, &format!("{url}picture")).await.is_err());
        assert!(get(&place, &turn, &url).await.is_ok());
    }

    #[tokio::test]
    async fn a_picture_comes_only_from_the_site_shown_and_is_one() {
        const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";
        fn answer(path: &str, port: u16) -> Vec<u8> {
            let with = |body: &[u8]| {
                let head =
                    b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nConnection: close\r\n\r\n";
                [head, body].concat()
            };
            match path {
                "/near" => moved("/a.png"),
                "/away" => moved(&format!("http://two.test:{port}/a.png")),
                "/router" => moved("http://192.168.1.1/a.png"),
                "/svg" => with(b"<svg onload='x()'/>"),
                "/page" => with(b"<html>"),
                "/large" => with(&[PNG, &vec![0; MOST_PICTURE]].concat()),
                "/gone" => b"HTTP/1.1 404 X\r\nConnection: close\r\n\r\n\x89PNG\r\n\x1a\n".to_vec(),
                _ => with(PNG),
            }
        }
        let (port, asked) = server(answer).await;
        let client = client_with(HERE).unwrap();
        let load = |url: String| {
            let client = &client;
            async move { picture(client, HERE, &url).await }
        };
        let site = url_of("one.test", port);
        for good in ["a.png", "near"] {
            let found = load(format!("{site}{good}")).await.unwrap();
            assert_eq!(found, ("image/png", PNG.to_vec()));
        }
        for bad in ["away", "router", "svg", "page", "large", "gone"] {
            assert!(load(format!("{site}{bad}")).await.is_err(), "{bad}");
        }
        for bad in [
            "file:///a.png".into(),
            url_of("evil.test", port),
            "a.png".into(),
        ] {
            assert!(load(bad).await.is_err());
        }
        assert!(load_picture(&url_of("127.0.0.1", port)).await.is_err());
        let asked = asked.lock().unwrap();
        assert!(asked.len() == 9 && !asked.join("").contains("two.test"));
    }

    #[tokio::test]
    async fn stop_ends_the_wait_for_a_page() {
        // Never answers.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let place = Place::new(|_| false);
        let (stop, cancel) = crate::chat::Cancel::new();
        let mut turn = turn("1", Script::new([Answer::Chat]));
        turn.cancel = cancel;
        let url = url_of("one.test", port);
        let stopped = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stop.stop();
        };
        let both = async { tokio::join!(get(&place, &turn, &url), stopped).0 };
        let result = tokio::time::timeout(Duration::from_secs(1), both).await;
        assert_eq!(result.expect("within a second").unwrap_err().text, STOPPED);
    }

    #[test]
    fn what_is_never_opened() {
        let refused = |url: &str| Url::parse(url).is_ok_and(|u| check(&u, REAL).is_err());
        for bad in [
            "file:///etc/passwd",
            "ftp://example.com/x",
            "javascript:alert(1)",
            "data:text/html,hi",
            "https://example.com@evil.com/",
            "https://user:pass@example.com/",
            "http://localhost/",
            "http://LOCALHOST./",
            "http://a.localhost/",
            "http://printer.local/",
            "http://printer.local./",
            "http://metadata.google.internal/",
            "http://127.0.0.1/",
            "http://127.1/",
            "http://0x7f.1/",
            "http://2130706433/",
            "http://0177.0.0.1/",
            "http://１２７.0.0.1/",
            "http://127.0.0.1./",
            "http://0.0.0.0/",
            "http://10.1.2.3/",
            "http://172.16.0.1/",
            "http://192.168.1.77/",
            "http://169.254.169.254/",
            "http://100.64.0.1/",
            "http://224.0.0.1/",
            "http://255.255.255.255/",
            "http://[::1]/",
            "http://[::]/",
            "http://[fe80::1]/",
            "http://[fd00::1]/",
            "http://[ff02::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:8.8.8.8]/",
            "http://[::127.0.0.1]/",
            "http://[64:ff9b::7f00:1]/",
            "http://[2002:7f00:1::]/",
            "http://[2001:0:1::1]/",
        ] {
            assert!(refused(bad), "{bad}");
        }
        for good in [
            "https://example.com/page",
            "http://example.com:8080/x?q=1",
            "https://localhost.example.com/",
            "https://mylocal/",
            "https://8.8.8.8/",
            "https://100.128.0.1/",
            "https://172.32.0.1/",
            "https://[2606:4700::1111]/",
        ] {
            assert!(!refused(good), "{good}");
        }
    }

    #[test]
    fn extracts_title_and_text() {
        let html = "<html><head><title>Hello &amp; World</title>\
            <style>body{color:red}</style></head>\
            <body><script>alert('x')</script><p>First para.</p>\
            <!-- a comment --><p>Second&nbsp;para.</p></body></html>";
        let got = extract_text(html);
        assert_eq!(got.title.as_deref(), Some("Hello & World"));
        assert_eq!(got.text, "First para. Second para.");
    }

    #[test]
    fn strips_scripts_and_styles_entirely() {
        let html = "<style>.a{}</style><script>var x=1;</script>visible";
        let got = extract_text(html);
        assert_eq!(got.text, "visible");
        assert_eq!(got.title, None);
    }

    #[test]
    fn handles_unclosed_script() {
        let html = "before<script>never closed";
        let got = extract_text(html);
        assert_eq!(got.text, "before");
    }

    #[test]
    fn non_html_passes_through() {
        let got = extract_text("just  plain   text");
        assert_eq!(got.text, "just plain text");
        assert_eq!(got.title, None);
    }

    #[test]
    fn tag_name_boundary_not_a_prefix_match() {
        // `<scripting>` must not be stripped as if it were `<script>`.
        let got = extract_text("<scripting>keep me</scripting> tail");
        assert_eq!(got.text, "keep me tail");
    }
}
