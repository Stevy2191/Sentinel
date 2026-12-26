//! The built-in list of outside services. A person can add any other.

use serde::Serialize;
use utoipa::ToSchema;

/// A service on the list.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct Known {
    /// Its name.
    pub name: &'static str,
    /// Its status page for people; empty without one.
    pub page: &'static str,
    /// Its status feed; empty when it has none that is open to everybody.
    pub feed: &'static str,
    /// What Sentinel checks itself: web pages to load, addresses to ping.
    pub checks: &'static [&'static str],
    /// What to know before adding it; empty when nothing.
    pub note: &'static str,
}

const fn known(
    name: &'static str,
    page: &'static str,
    feed: &'static str,
    checks: &'static [&'static str],
) -> Known {
    Known {
        name,
        page,
        feed,
        checks,
        note: "",
    }
}

const REGIONS: &str =
    "It has notices of all regions. Enter yours, such as us-east-1, so that only those count.";

/// By name.
pub const KNOWN: &[Known] = &[
    known(
        "Atlassian Jira",
        "https://jira-software.status.atlassian.com/",
        "https://jira-software.status.atlassian.com/api/v2/summary.json",
        &["https://www.atlassian.com/"],
    ),
    Known {
        note: REGIONS,
        ..known(
            "AWS",
            "https://health.aws.amazon.com/health/status",
            "https://status.aws.amazon.com/rss/all.rss",
            &["https://aws.amazon.com/"],
        )
    },
    Known {
        note: "It has notices of all regions. Enter yours, such as South Central US, so that only those count.",
        ..known(
            "Azure",
            "https://azure.status.microsoft/en-us/status",
            "https://rssfeed.azure.status.microsoft/en-us/status/feed/",
            &["https://portal.azure.com/"],
        )
    },
    Known {
        note: "One of its many places is nearly always in maintenance. Choose the parts you use.",
        ..known(
            "Cloudflare",
            "https://www.cloudflarestatus.com/",
            "https://www.cloudflarestatus.com/api/v2/summary.json",
            &["https://www.cloudflare.com/"],
        )
    },
    known(
        "Dropbox",
        "https://status.dropbox.com/",
        "https://status.dropbox.com/api/v2/summary.json",
        &["https://www.dropbox.com/"],
    ),
    known(
        "Duo",
        "https://status.duo.com/",
        "https://status.duo.com/api/v2/summary.json",
        &["https://duo.com/"],
    ),
    known(
        "GitHub",
        "https://www.githubstatus.com/",
        "https://www.githubstatus.com/api/v2/summary.json",
        &["https://github.com/"],
    ),
    Known {
        note: "Choose the parts you use, such as DNS.",
        ..known(
            "GoDaddy",
            "https://status.godaddy.com/",
            "https://status.godaddy.com/api/v2/summary.json",
            &["https://www.godaddy.com/"],
        )
    },
    known(
        "Google Workspace",
        "https://www.google.com/appsstatus/dashboard/",
        "https://www.google.com/appsstatus/dashboard/en/feed.atom",
        &["https://mail.google.com/"],
    ),
    Known {
        note: "Microsoft tells how it is only to people who sign in, so Sentinel checks it from here. For SharePoint, add a line with your own address, such as https://example.sharepoint.com/.",
        ..known(
            "Microsoft 365",
            "https://status.cloud.microsoft/",
            "",
            &[
                "https://outlook.office.com/",
                "https://teams.microsoft.com/",
                "https://login.microsoftonline.com/",
            ],
        )
    },
    known("Okta", "https://status.okta.com/", "", &["https://www.okta.com/"]),
    known("Public DNS", "", "", &["1.1.1.1", "8.8.8.8"]),
    known(
        "Slack",
        "https://slack-status.com/",
        "https://slack-status.com/api/v2.0.0/current",
        &["https://slack.com/"],
    ),
    known(
        "Twilio",
        "https://status.twilio.com/",
        "https://status.twilio.com/api/v2/summary.json",
        &["https://www.twilio.com/"],
    ),
    known(
        "Webex",
        "https://status.webex.com/",
        "https://status.webex.com/index.json",
        &["https://www.webex.com/"],
    ),
    known(
        "Zoho",
        "https://us.zohostatus.com/",
        "https://us.zohostatus.com/rss",
        &["https://www.zoho.com/"],
    ),
    known(
        "Zoom",
        "https://status.zoom.us/",
        "https://status.zoom.us/api/v2/summary.json",
        &["https://zoom.us/"],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::check::VendorParams;
    use crate::probes::HttpParams;
    use serde_json::json;

    #[test]
    fn every_one_can_be_added() {
        let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_lowercase()).collect();
        assert!(names.is_sorted(), "{names:?}");
        for k in KNOWN {
            assert!(!k.checks.is_empty(), "{}", k.name);
            assert!(
                k.feed.is_empty() || VendorParams::parse(&json!({"url": k.feed})).is_ok(),
                "{}",
                k.name
            );
            for c in k.checks {
                assert!(
                    c.parse::<std::net::IpAddr>().is_ok() || HttpParams::parse(&json!({"url": c})).is_ok(),
                    "{c}"
                );
            }
        }
    }
}
