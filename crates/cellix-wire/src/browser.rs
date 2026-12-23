//! Browser operations across the agent socket and the window connection.
//! Keep the set closed. Page scripts, file paths and preview commands are
//! never valid operations across either boundary.
use serde::{Deserialize, Serialize};
use url::Url;
pub mod computer;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub tab: Option<u64>,
    pub verb: Verb,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Verb {
    Tabs,
    Open { url: String },
    Navigate { url: String },
    Select,
    Close,
    Read,
    Tree,
    Find { text: String },
    Click { selector: String },
    Type { selector: String, text: String },
    Fill { selector: String, text: String },
    Scroll { pixels: i32 },
    Screenshot,
    Console,
    Network,
    Computer { input: computer::Input },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub driver: String,
    pub action: Action,
}

impl Verb {
    pub fn destination(&self) -> Option<&str> {
        match self {
            Self::Open { url } | Self::Navigate { url } => Some(url),
            _ => None,
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Self::Tabs => "List tabs",
            Self::Open { .. } => "Open a tab",
            Self::Navigate { .. } => "Navigate",
            Self::Select => "Show a tab",
            Self::Close => "Close a tab",
            Self::Read => "Read page text",
            Self::Tree => "Read page structure",
            Self::Find { .. } => "Find elements",
            Self::Click { .. } => "Click an element",
            Self::Type { .. } => "Type text",
            Self::Fill { .. } => "Fill a field",
            Self::Scroll { .. } => "Scroll",
            Self::Screenshot => "Capture this page",
            Self::Console => "Read the console",
            Self::Network => "Read network requests",
            Self::Computer { input } => input.description(),
        }
    }
}

impl Action {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.tab == Some(0)
            || (self.tab.is_some() && matches!(self.verb, Verb::Open { .. } | Verb::Tabs))
        {
            return Err("Choose an existing tab only for a page action");
        }
        let selector_ok =
            |s: &str| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control);
        match &self.verb {
            Verb::Computer { input } => input.validate()?,
            Verb::Open { url } | Verb::Navigate { url } => {
                site(url)?;
            }
            Verb::Find { text } if text.is_empty() || text.len() > 512 => {
                return Err("Use a short search term");
            }
            Verb::Click { selector }
            | Verb::Fill { selector, .. }
            | Verb::Type { selector, .. }
                if !selector_ok(selector) =>
            {
                return Err("Use a short CSS selector");
            }
            Verb::Fill { text, .. } | Verb::Type { text, .. }
                if text.len() > 8192 || text.contains('\0') =>
            {
                return Err("Use at most 8 KiB of text");
            }
            Verb::Scroll { pixels } if pixels.unsigned_abs() > 100_000 => {
                return Err("Scroll at most 100000 pixels");
            }
            _ => {}
        }
        Ok(())
    }
}

/// What a browser action that needed the person's answer is told when another question was
/// up in Cellix, so none was asked: unlike a refusal, it may try again.
pub const QUESTION_UP: &str =
    "A question is up in Cellix, so site access wasn't asked. Try again once it's answered";

/// The exit status of `cellix browser` then: 75, a temporary failure (sysexits' EX_TEMPFAIL).
pub const QUESTION_UP_EXIT: u8 = 75;

/// A grant covers one scheme, host and effective port. Compute this on the
/// original workspace URL, before any SSH loopback substitution.
pub fn site(address: &str) -> Result<String, &'static str> {
    let bad = "Use an HTTP or HTTPS address without credentials";
    let url = Url::parse(address).map_err(|_| bad)?;
    let host = url.host_str().ok_or(bad)?.trim_end_matches('.');
    if !matches!(url.scheme(), "http" | "https")
        || !address.starts_with(&format!("{}://", url.scheme()))
        || address.contains('\\')
        || !url.username().is_empty()
        || url.password().is_some()
        || address.len() > 8192
        || address.chars().any(char::is_control)
        || host.is_empty()
        || url.port() == Some(0)
    {
        return Err(bad);
    }
    let restricted = [
        "accounts.google.com",
        "appleid.apple.com",
        "account.apple.com",
        "login.microsoftonline.com",
        "login.live.com",
        "paypal.com",
        "stripe.com",
        "1password.com",
        "bitwarden.com",
        "lastpass.com",
        "metadata.google.internal",
    ];
    let labels = [
        "bank",
        "banking",
        "onlinebanking",
        "payments",
        "wallet",
        "signin",
        "login",
        "passwords",
    ];
    let account_action = |s: &str| {
        let compact: String = s.chars().filter(char::is_ascii_alphanumeric).collect();
        [
            "logout",
            "signout",
            "changepassword",
            "resetpassword",
            "deleteaccount",
        ]
        .iter()
        .any(|key| compact.to_ascii_lowercase().contains(key))
    };
    let blocked = url
        .path_segments()
        .is_some_and(|mut parts| parts.any(account_action))
        || url
            .query_pairs()
            .any(|(key, value)| account_action(&key) || account_action(&value))
        || host.split('.').any(|s| labels.contains(&s))
        || restricted
            .iter()
            .any(|d| host == *d || host.strip_suffix(d).is_some_and(|p| p.ends_with('.')))
        || match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_link_local() || ip.is_unspecified(),
            Some(url::Host::Ipv6(ip)) => {
                ip.is_unicast_link_local()
                    || ip.is_unspecified()
                    || ip
                        .to_ipv4_mapped()
                        .is_some_and(|ip| ip.is_link_local() || ip.is_unspecified())
            }
            _ => false,
        };
    if blocked {
        return Err("This site is blocked for browser agents. Leave it to the person");
    }
    Ok(url.origin().ascii_serialization())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_permissions_use_the_exact_origin_and_reject_restricted_sites() {
        assert_eq!(
            site("https://FRUIT.example:443/a?secret=1#here"),
            Ok("https://fruit.example".into())
        );
        assert_ne!(
            site("http://localhost:3000/"),
            site("http://localhost:3001/")
        );
        assert_ne!(
            site("https://fruit.example/"),
            site("http://fruit.example/")
        );
        for url in [
            "file:///etc/hosts",
            "data:text/plain,foo",
            "https://me:secret@example.com/",
            "https://accounts.google.com./",
            "https://app.paypal.com/",
            "https://login.example.com",
            "https://example.com/account/sign-out",
            "https://example.com/?action=logout",
            "https:invalid",
            "http://169.254.169.254/",
            "http://[::ffff:a9fe:a9fe]/",
            "http://0.0.0.0/",
        ] {
            assert!(site(url).is_err(), "{url}");
        }
    }
}
