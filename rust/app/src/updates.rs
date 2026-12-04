use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use std::{io::Read, time::Duration};
use ureq::{Agent, Proxy, tls::TlsConfig};
use url::Url;

const MAX_METADATA_BYTES: usize = 32 * 1024;
const MAX_GITHUB_METADATA_BYTES: usize = 512 * 1024;
const MAX_URL_BYTES: usize = 2048;
const GITHUB_FEED: &str = "https://api.github.com/repos/rainxh11/motp-desktop/releases/latest";
const GITHUB_RELEASES: &str = "https://github.com/rainxh11/motp-desktop/releases";

#[derive(Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Current,
    NoPublishedRelease,
    Available {
        version: Version,
        release_url: Url,
        download_url: Option<String>,
    },
}

#[derive(Deserialize)]
struct ReleaseMetadata {
    version: String,
    release_url: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    state: String,
    size: u64,
}

pub fn default_feed() -> &'static str {
    option_env!("MOTP_RELEASE_FEED_URL")
        .filter(|url| !url.trim().is_empty())
        .unwrap_or(GITHUB_FEED)
}

pub fn release_feed_url(raw: &str) -> Result<Url> {
    let raw = if raw.trim().is_empty() {
        default_feed()
    } else {
        raw
    };
    https_url(raw).context("Enter an HTTPS release feed URL without credentials or a fragment.")
}

pub fn check(feed: &Url) -> Result<UpdateStatus> {
    let agent = release_client(TlsConfig::default(), Proxy::try_from_env());
    check_with(&agent, feed, &Version::parse(env!("CARGO_PKG_VERSION"))?)
}

fn release_client(tls: TlsConfig, proxy: Option<Proxy>) -> Agent {
    Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(8)))
        .user_agent(concat!("mOTP/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls)
        .proxy(proxy)
        .build()
        .new_agent()
}

fn check_with(agent: &Agent, feed: &Url, current: &Version) -> Result<UpdateStatus> {
    let github = feed.as_str() == GITHUB_FEED;
    let request = agent.get(feed.as_str());
    let request = if github {
        request
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2026-03-10")
    } else {
        request.header("Accept", "application/json")
    };
    let response = request
        .header("Cache-Control", "no-cache")
        .call()
        .context("Could not reach the mOTP release feed.")?;
    let status = response.status();
    if github && status == 404 {
        return Ok(UpdateStatus::NoPublishedRelease);
    }
    ensure!(
        status == 200,
        "The mOTP release feed returned HTTP {}.",
        status.as_u16()
    );
    let limit = if github {
        MAX_GITHUB_METADATA_BYTES
    } else {
        MAX_METADATA_BYTES
    };
    let mut data = Vec::new();
    response
        .into_body()
        .into_reader()
        .take((limit + 1) as u64)
        .read_to_end(&mut data)
        .context("Could not read the mOTP release metadata.")?;
    if github {
        evaluate_github(&data, current)
    } else {
        evaluate(&data, current)
    }
}

fn evaluate(data: &[u8], current: &Version) -> Result<UpdateStatus> {
    ensure!(
        data.len() <= MAX_METADATA_BYTES,
        "The mOTP release metadata is too large."
    );
    let metadata: ReleaseMetadata =
        serde_json::from_slice(data).context("The mOTP release metadata is invalid.")?;
    let version =
        Version::parse(&metadata.version).context("The mOTP release version is invalid.")?;
    let release_url = https_url(&metadata.release_url)
        .context("The mOTP release page must be a valid HTTPS URL.")?;
    if version.cmp_precedence(current).is_gt() {
        Ok(UpdateStatus::Available {
            version,
            release_url,
            download_url: None,
        })
    } else {
        Ok(UpdateStatus::Current)
    }
}

fn evaluate_github(data: &[u8], current: &Version) -> Result<UpdateStatus> {
    ensure!(
        data.len() <= MAX_GITHUB_METADATA_BYTES,
        "The GitHub release metadata is too large."
    );
    let GitHubRelease {
        tag_name,
        draft,
        prerelease,
        assets,
    } = serde_json::from_slice(data).context("The GitHub release metadata is invalid.")?;
    if draft || prerelease {
        return Ok(UpdateStatus::NoPublishedRelease);
    }
    let version = Version::parse(tag_name.strip_prefix('v').unwrap_or(&tag_name))
        .context("The GitHub release tag must use a semantic version, such as v0.2.0.")?;
    if !version.pre.is_empty() {
        return Ok(UpdateStatus::NoPublishedRelease);
    }
    if !version.cmp_precedence(current).is_gt() {
        return Ok(UpdateStatus::Current);
    }
    let asset_name = format!("mOTP-v{version}-windows-x64.zip");
    let release_url = Url::parse(&format!("{GITHUB_RELEASES}/tag/{tag_name}"))?;
    let download_url = assets
        .iter()
        .any(|asset| asset.name == asset_name && asset.state == "uploaded" && asset.size > 0)
        .then(|| format!("{GITHUB_RELEASES}/download/{tag_name}/{asset_name}"));
    Ok(UpdateStatus::Available {
        version,
        release_url,
        download_url,
    })
}

fn https_url(raw: &str) -> Result<Url> {
    let raw = raw.trim();
    ensure!(raw.len() <= MAX_URL_BYTES, "The URL is too long.");
    let url = Url::parse(raw)?;
    ensure!(
        url.scheme() == "https"
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none(),
        "This URL must use HTTPS without credentials or a fragment."
    );
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ureq::tls::{Certificate, RootCerts};

    #[test]
    fn github_updates_match_stable_tags_and_the_windows_x64_asset() {
        let installed = Version::parse("0.1.0").unwrap();
        let response = |tag: &str, assets: serde_json::Value| {
            serde_json::to_vec(&serde_json::json!({
                "tag_name": tag,
                "draft": false,
                "prerelease": false,
                "assets": assets,
                "html_url": "https://unrelated.example/releases",
            }))
            .unwrap()
        };
        let assets = serde_json::json!([
            {"name": "mOTP-v0.2.0-windows-arm64.zip", "state": "uploaded", "size": 2048},
            {"name": "mOTP-v0.2.0-windows-x64.zip", "state": "uploaded", "size": 1024,
             "browser_download_url": "https://unrelated.example/download.zip"}
        ]);
        for tag in ["v0.2.0", "0.2.0"] {
            let status = evaluate_github(&response(tag, assets.clone()), &installed).unwrap();
            assert_eq!(
                status,
                UpdateStatus::Available {
                    version: Version::parse("0.2.0").unwrap(),
                    release_url: Url::parse(&format!("{GITHUB_RELEASES}/tag/{tag}")).unwrap(),
                    download_url: Some(format!(
                        "{GITHUB_RELEASES}/download/{tag}/mOTP-v0.2.0-windows-x64.zip"
                    )),
                }
            );
        }
        for tag in ["v0.0.9", "v0.1.0", "v0.1.0+rebuilt"] {
            assert_eq!(
                evaluate_github(&response(tag, assets.clone()), &installed).unwrap(),
                UpdateStatus::Current
            );
        }
        assert_eq!(
            evaluate_github(&response("v0.2.0-rc.1", assets), &installed).unwrap(),
            UpdateStatus::NoPublishedRelease
        );
        assert!(matches!(
            evaluate_github(
                &response(
                    "v0.2.0",
                    serde_json::json!([
                        {"name": "mOTP-v0.2.0-windows-x64.zip", "state": "starter", "size": 0}
                    ])
                ),
                &installed
            )
            .unwrap(),
            UpdateStatus::Available {
                download_url: None,
                ..
            }
        ));
        assert!(evaluate_github(&response("latest", serde_json::json!([])), &installed).is_err());
        assert_eq!(release_feed_url("  ").unwrap().as_str(), default_feed());
    }

    #[test]
    fn compares_release_precedence_and_rejects_invalid_metadata() {
        let current = Version::parse("0.2.0").unwrap();
        let metadata = |version| {
            format!(
                r#"{{"version":"{version}","release_url":"https://releases.example.test/motp"}}"#
            )
        };
        for version in ["0.1.9", "0.2.0", "0.2.0+build", "0.2.0-beta.1"] {
            assert_eq!(
                evaluate(metadata(version).as_bytes(), &current).unwrap(),
                UpdateStatus::Current
            );
        }
        assert!(
            matches!(evaluate(metadata("0.10.0").as_bytes(), &current).unwrap(), UpdateStatus::Available { version, .. }
            if version == Version::parse("0.10.0").unwrap())
        );
        assert!(evaluate(metadata("yesterday").as_bytes(), &current).is_err());
        assert!(evaluate(b"[]", &current).is_err());
        assert!(evaluate(&vec![b' '; MAX_METADATA_BYTES + 1], &current).is_err());
        assert!(
            evaluate(
                br#"{"version":"0.3.0","release_url":"http://releases.example.test"}"#,
                &current
            )
            .is_err()
        );
        for unsafe_url in [
            "http://host.test/a",
            "file:///C:/release.json",
            "https://user:secret@host.test",
            "https://host.test#feed",
        ] {
            assert!(release_feed_url(unsafe_url).is_err());
        }
    }

    #[test]
    #[ignore = "requires the local HTTPS release simulation documented in verification"]
    fn checks_postman_release_responses_over_https() {
        let base = std::env::var("MOTP_TEST_RELEASE_BASE").unwrap();
        let ca_path = std::env::var_os("MOTP_TEST_RELEASE_CA").unwrap();
        let pem = std::fs::read(ca_path).unwrap();
        let cert = Certificate::from_pem(&pem).unwrap();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::Specific(vec![cert].into()))
            .build();
        let agent = release_client(tls, None);
        let current = Version::parse("0.1.0").unwrap();
        let visit = |path| {
            check_with(
                &agent,
                &release_feed_url(&format!("{base}/{path}")).unwrap(),
                &current,
            )
        };
        assert!(
            matches!(visit("latest.json").unwrap(), UpdateStatus::Available { version, .. }
            if version == Version::parse("0.10.0").unwrap())
        );
        assert_eq!(visit("current.json").unwrap(), UpdateStatus::Current);
        assert!(
            visit("invalid.json")
                .unwrap_err()
                .to_string()
                .contains("invalid")
        );
        assert!(
            visit("unavailable.json")
                .unwrap_err()
                .to_string()
                .contains("503")
        );
        assert!(
            visit("redirect.json")
                .unwrap_err()
                .to_string()
                .contains("302")
        );
    }
}
