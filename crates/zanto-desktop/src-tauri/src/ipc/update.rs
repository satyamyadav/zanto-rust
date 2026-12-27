//! "Check for updates": asks GitHub for the list of releases. The answer is only shown;
//! nothing is downloaded.

use semver::Version;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, PartialEq, Serialize)]
pub struct Newer {
    version: String,
    url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

/// `home` is the address of the project on GitHub.
pub async fn newer(home: &str, now: &Version) -> Result<Option<Newer>, String> {
    let list =
        home.replacen("https://github.com/", "https://api.github.com/repos/", 1) + "/releases";
    let offline = |e: reqwest::Error| {
        eprintln!("check for updates: {e}");
        "zanto couldn't reach GitHub. Check your internet connection and try again.".to_string()
    };
    let answer = reqwest::Client::builder()
        // GitHub wants a name. No version, nothing about this Mac.
        .user_agent("zanto")
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(offline)?
        .get(list)
        .send()
        .await
        .map_err(offline)?;
    let status = answer.status();
    let text = answer.bytes().await.map_err(offline)?;
    if !status.is_success() {
        eprintln!("check for updates: {status}");
        return Err(NO_ANSWER.into());
    }
    newest(&text, home, now)
}

const NO_ANSWER: &str = "GitHub gave no usable answer. Please try again later.";

/// The newest release after `now`. A pre-release comes before its release.
fn newest(list: &[u8], home: &str, now: &Version) -> Result<Option<Newer>, String> {
    let releases: Vec<Release> = serde_json::from_slice(list).map_err(|e| {
        eprintln!("check for updates: {e}");
        NO_ANSWER
    })?;
    let newest = releases
        .iter()
        // Something else may be released there too, for example `v0.0.0-dev`.
        .filter_map(|r| Some((Version::parse(r.tag_name.strip_prefix('v')?).ok()?, r)))
        .filter(|(version, _)| version > now)
        .max_by(|a, b| a.0.cmp(&b.0));
    Ok(newest.map(|(version, release)| Newer {
        version: version.to_string(),
        url: format!("{home}/releases/tag/{}", release.tag_name),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "https://github.com/someone/zanto";

    fn after(now: &str, tags: &[&str]) -> Option<String> {
        let list: Vec<_> = tags
            .iter()
            .map(|t| serde_json::json!({"tag_name": t, "name": "zanto", "draft": false}))
            .collect();
        let list = serde_json::to_vec(&list).unwrap();
        newest(&list, HOME, &now.parse().unwrap())
            .unwrap()
            .map(|n| n.version)
    }

    #[test]
    fn versions_are_compared_with_their_pre_releases() {
        let beta = |n: &str| Some(format!("1.0.0-beta.{n}"));
        // Not in the order of the list, and 10 comes after 9.
        assert_eq!(
            after(
                "1.0.0-beta.4",
                &["v1.0.0-beta.9", "v1.0.0-beta.10", "v1.0.0-beta.3"]
            ),
            beta("10")
        );
        assert_eq!(
            after("1.0.0-beta.4", &["v1.0.0", "v1.0.0-beta.5"]),
            Some("1.0.0".into())
        );
        assert_eq!(after("1.9.0", &["v1.10.0"]), Some("1.10.0".into()));
        assert_eq!(
            after("1.0.0-beta.4", &["v1.0.0-beta.4", "v1.0.0-beta.3"]),
            None
        );
        assert_eq!(after("1.0.0", &["v1.0.0-beta.5", "v0.0.0-dev"]), None);
        assert_eq!(after("1.0.0", &[]), None);
        // Other tags are no version.
        assert_eq!(
            after("1.0.0", &["nightly", "v2", "2.0.0", "v../../x"]),
            None
        );
    }

    #[test]
    fn the_address_leads_to_the_release_page() {
        let list = br#"[{"tag_name": "v1.1.0", "html_url": "https://example.com/other"}]"#;
        let newer = newest(list, HOME, &Version::new(1, 0, 0)).unwrap().unwrap();
        assert_eq!(newer.url, format!("{HOME}/releases/tag/v1.1.0"));
    }

    #[test]
    fn another_answer_is_an_error_and_not_no_update() {
        for text in ["", "<html>", r#"{"message": "rate limit"}"#] {
            assert!(newest(text.as_bytes(), HOME, &Version::new(1, 0, 0)).is_err());
        }
    }
}
