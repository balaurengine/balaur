//! The site's pages that open the game (`[android] app_links`): a verified
//! intent filter a host on the template's `org.balaur.platform.Redirect`,
//! where a link on one of the game's own schemes lands too.

use std::fmt::Write as _;

use anyhow::{Result, bail};

use super::schemes::{BROWSABLE, on_redirect};

const HTTPS: &str = "https://";
/// One segment of a path, whatever it says: a locale's, in `/*/games`.
const ANY_SEGMENT: &str = "*";
/// The same to an intent filter's `pathPattern`, which reads on to the next
/// slash.
const ANY_SEGMENT_PATTERN: &str = ".*";

/// `xml` with a verified filter for each host `links` names, each link the
/// page at its path and every page under it.
///
/// # Errors
/// For a link no filter matches, or a template with no redirect activity.
pub(super) fn declare(xml: &str, links: &[String]) -> Result<String> {
    let mut hosts: Vec<(&str, String)> = Vec::new();
    for link in links {
        let (host, path) = parts(link)?;
        let pages = pages(path);
        match hosts.iter_mut().find(|(named, _)| *named == host) {
            Some((_, data)) => data.push_str(&pages),
            None => hosts.push((host, pages)),
        }
    }
    let mut filters = String::new();
    for (host, pages) in hosts {
        let _ = write!(
            filters,
            "      <intent-filter android:autoVerify=\"true\">\n{BROWSABLE}        \
             <data android:scheme=\"https\" />\n        \
             <data android:host=\"{host}\" />\n{pages}      </intent-filter>\n"
        );
    }
    on_redirect(xml, &filters, "app_links")
}

/// The `data` matching the page at `path` and those under it; none for the
/// whole host.
fn pages(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    if path.split('/').any(|segment| segment == ANY_SEGMENT) {
        let pattern = path.replace(ANY_SEGMENT, ANY_SEGMENT_PATTERN);
        return format!(
            "        <data android:pathPattern=\"{pattern}\" />\n        \
             <data android:pathPattern=\"{pattern}/.*\" />\n"
        );
    }
    format!(
        "        <data android:path=\"{path}\" />\n        \
         <data android:pathPrefix=\"{path}/\" />\n"
    )
}

/// A link's host and its path, `""` for the whole host.
fn parts(link: &str) -> Result<(&str, &str)> {
    let rest = link.strip_prefix(HTTPS).unwrap_or_default();
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let named = host.contains('.')
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-.".contains(c));
    let shaped = path.is_empty()
        || path[1..].split('/').all(|segment| {
            segment == ANY_SEGMENT
                || (!segment.is_empty()
                    && segment
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)))
        });
    if !named || !shaped {
        bail!(
            "[android] app_links names {link:?}, which no intent filter matches: https, a \
             lowercase host, then segments of letters, digits, - or _, or * for any one, and \
             no slash at the end, e.g. \"https://game.studio.com/invite\""
        );
    }
    Ok((host, path))
}

#[cfg(test)]
mod tests {
    use super::super::AndroidConfig;
    use super::super::schemes::tests::TEMPLATE_WITH_REDIRECT;
    use super::super::test_config::{TEMPLATE, named};

    fn with(links: &[&str]) -> AndroidConfig {
        AndroidConfig {
            app_links: links.iter().map(|&s| s.to_string()).collect(),
            ..named()
        }
    }

    #[test]
    fn a_page_and_those_under_it_open_the_game() {
        let xml = with(&["https://t.studio.com/games", "https://t.studio.com/*/games"])
            .manifest(TEMPLATE_WITH_REDIRECT)
            .unwrap();
        for data in [
            r#"<data android:host="t.studio.com" />"#,
            r#"<data android:path="/games" />"#,
            r#"<data android:pathPrefix="/games/" />"#,
            r#"<data android:pathPattern="/.*/games" />"#,
            r#"<data android:pathPattern="/.*/games/.*" />"#,
        ] {
            assert_eq!(xml.matches(data).count(), 1, "{data}: {xml}");
        }
        assert_eq!(
            xml.matches("android:autoVerify=\"true\"").count(),
            1,
            "{xml}"
        );
        let redirect = xml.find("org.balaur.platform.Redirect").unwrap();
        let filter = xml.find("<intent-filter").unwrap();
        assert!(redirect < filter && filter < xml.find("</activity>").unwrap());
    }

    // Android matches a filter's hosts and paths in every combination, so two
    // hosts in one filter would each open the other's pages.
    #[test]
    fn each_host_has_a_filter_of_its_own() {
        let xml = with(&["https://a.studio.com/x", "https://b.studio.com"])
            .manifest(TEMPLATE_WITH_REDIRECT)
            .unwrap();
        assert_eq!(xml.matches("<intent-filter ").count(), 2, "{xml}");
    }

    #[test]
    fn a_game_that_names_none_has_no_verified_filter() {
        let xml = named().manifest(TEMPLATE_WITH_REDIRECT).unwrap();
        assert!(!xml.contains("autoVerify"), "{xml}");
    }

    #[test]
    fn a_link_no_filter_matches_is_refused() {
        for bad in [
            "",
            "t.studio.com",
            "http://t.studio.com/games",
            "https://T.studio.com",
            "https://t.studio.com/",
            "https://t.studio.com/games/",
            "https://t.studio.com/ga*",
            "https://t.studio.com/games?x=1",
        ] {
            let err = with(&[bad])
                .manifest(TEMPLATE_WITH_REDIRECT)
                .unwrap_err()
                .to_string();
            assert!(err.contains("[android] app_links"), "{bad}: {err}");
        }
    }

    #[test]
    fn a_link_needs_the_redirect_activity() {
        let err = with(&["https://t.studio.com"])
            .manifest(TEMPLATE)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("app_links") && err.contains("Redirect"),
            "{err}"
        );
    }
}
