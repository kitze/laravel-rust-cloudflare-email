use std::fmt;
use std::time::Duration;

use laravel::config::Section;
use url::{Host, Url};

use crate::types::CloudflareEmailSender;

pub const DEFAULT_CLOUDFLARE_API_BASE_URL: &str = "https://api.cloudflare.com/client/v4";
pub const DEFAULT_CLOUDFLARE_EMAIL_TIMEOUT_SECS: u64 = 15;
pub const MIN_CLOUDFLARE_EMAIL_TIMEOUT_SECS: u64 = 1;
pub const MAX_CLOUDFLARE_EMAIL_TIMEOUT_SECS: u64 = 120;

/// Configuration for `laravel-rust-cloudflare-email`, discovered automatically by
/// [`crate::CloudflareEmailServiceProvider`].
///
/// `Debug` always redacts `api_token` and any embedded URL credentials.
#[derive(Clone, Section)]
#[non_exhaustive]
pub struct CloudflareEmailConfig {
    /// Cloudflare account ID used in `/accounts/{account_id}/email/sending/send`.
    #[env("CLOUDFLARE_ACCOUNT_ID", default = "")]
    pub account_id: String,

    /// Cloudflare API token sent as `Authorization: Bearer <token>`.
    #[env("CLOUDFLARE_EMAIL_API_TOKEN", default = "")]
    pub api_token: String,

    /// Cloudflare API base URL (`https://api.cloudflare.com/client/v4` by default).
    /// Origin-only overrides such as `https://api.cloudflare.com` automatically append `/client/v4`.
    #[env(
        "CLOUDFLARE_API_BASE_URL",
        default = "https://api.cloudflare.com/client/v4"
    )]
    pub api_base_url: String,

    /// Default sender address (`MAIL_FROM_ADDRESS`, falling back to `SPONSOR_EMAIL_FROM`).
    #[env("MAIL_FROM_ADDRESS", "SPONSOR_EMAIL_FROM", default = "")]
    pub from_address: String,

    /// Default sender display name (`MAIL_FROM_NAME`, falling back to `SPONSOR_EMAIL_FROM_NAME`).
    #[env("MAIL_FROM_NAME", "SPONSOR_EMAIL_FROM_NAME", default = "")]
    pub from_name: String,

    /// Default Reply-To address (`SPONSOR_REPLY_TO`, falling back to `MAIL_REPLY_TO`).
    #[env("SPONSOR_REPLY_TO", "MAIL_REPLY_TO", default = "")]
    pub reply_to: String,

    /// Opt-in flag allowing `http://` ONLY for loopback hosts (`localhost`, `127.0.0.1`, `::1`)
    /// during local development or testing.
    #[env("CLOUDFLARE_EMAIL_ALLOW_INSECURE_API_URL", default = false)]
    pub allow_insecure_api_url: bool,

    /// Request timeout in seconds (clamped to `1..=120`, default `15`).
    #[env("CLOUDFLARE_EMAIL_TIMEOUT_SECS", default = 15)]
    pub timeout_secs: u64,

    /// Mailer name automatically registered on `config.mail` (default `"cloudflare"`).
    #[env("CLOUDFLARE_EMAIL_MAILER_NAME", default = "cloudflare")]
    pub mailer_name: String,
}

impl fmt::Debug for CloudflareEmailConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudflareEmailConfig")
            .field("account_id", &self.account_id)
            .field(
                "api_token",
                &if self.api_token.trim().is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("api_base_url", &sanitize_url_for_debug(&self.api_base_url))
            .field("from_address", &self.from_address)
            .field("from_name", &self.from_name)
            .field("reply_to", &self.reply_to)
            .field("allow_insecure_api_url", &self.allow_insecure_api_url)
            .field("timeout_secs", &self.timeout_secs)
            .field("mailer_name", &self.mailer_name)
            .finish()
    }
}

impl CloudflareEmailConfig {
    /// Returns a programmatic configuration for unit tests or manual construction.
    #[must_use]
    pub fn new(account_id: impl Into<String>, api_token: impl Into<String>) -> Self {
        Self {
            account_id: account_id.into(),
            api_token: api_token.into(),
            api_base_url: DEFAULT_CLOUDFLARE_API_BASE_URL.to_owned(),
            from_address: String::new(),
            from_name: String::new(),
            reply_to: String::new(),
            allow_insecure_api_url: false,
            timeout_secs: DEFAULT_CLOUDFLARE_EMAIL_TIMEOUT_SECS,
            mailer_name: "cloudflare".to_owned(),
        }
    }

    /// Returns `true` when both `account_id` and `api_token` are non-empty.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.account_id.trim().is_empty() && !self.api_token.trim().is_empty()
    }

    /// Returns the trimmed Cloudflare account ID if valid for URL path interpolation.
    pub fn validated_account_id(&self) -> Result<&str, String> {
        let id = self.account_id.trim();
        if id.is_empty() {
            return Err("CLOUDFLARE_ACCOUNT_ID is not configured.".into());
        }
        if id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(
                "CLOUDFLARE_ACCOUNT_ID must contain only ASCII alphanumeric characters, '-' or '_'."
                    .into(),
            );
        }
        Ok(id)
    }

    /// Returns the trimmed API token if non-empty and free of control characters.
    pub fn validated_api_token(&self) -> Result<&str, String> {
        let token = self.api_token.trim();
        if token.is_empty() {
            return Err("CLOUDFLARE_EMAIL_API_TOKEN is not configured.".into());
        }
        if token.bytes().any(|b| b.is_ascii_control()) {
            return Err("CLOUDFLARE_EMAIL_API_TOKEN must not contain control characters.".into());
        }
        Ok(token)
    }

    /// Validates and returns the normalized API base URL (without trailing slash).
    pub fn validated_api_base_url(&self) -> Result<String, String> {
        let raw = self.api_base_url.trim();
        if raw.is_empty() {
            return Err("CLOUDFLARE_API_BASE_URL must not be empty.".into());
        }
        if raw
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        {
            return Err(
                "CLOUDFLARE_API_BASE_URL must not contain control characters or whitespace.".into(),
            );
        }
        let parsed =
            Url::parse(raw).map_err(|err| format!("Invalid CLOUDFLARE_API_BASE_URL: {err}"))?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("CLOUDFLARE_API_BASE_URL must not contain embedded credentials.".into());
        }
        if parsed.query().is_some() || parsed.fragment().is_some() {
            return Err(
                "CLOUDFLARE_API_BASE_URL must not contain a query string or fragment.".into(),
            );
        }
        if parsed.host_str().is_none() {
            return Err("CLOUDFLARE_API_BASE_URL must include a host.".into());
        }
        match parsed.scheme() {
            "https" => {}
            "http" if self.allow_insecure_api_url && is_loopback(&parsed) => {}
            "http" => {
                return Err(
                    "CLOUDFLARE_API_BASE_URL must use https:// (plain http:// is only allowed for loopback hosts when CLOUDFLARE_EMAIL_ALLOW_INSECURE_API_URL=true)."
                        .into(),
                );
            }
            other => {
                return Err(format!(
                    "CLOUDFLARE_API_BASE_URL scheme '{other}' is not allowed; expected https."
                ));
            }
        }
        Ok(parsed.as_str().trim_end_matches('/').to_owned())
    }

    /// Builds the full Cloudflare Email Sending endpoint URL:
    /// `{base}/accounts/{account_id}/email/sending/send` (automatically adding `/client/v4`
    /// when `api_base_url` is an origin-only URL such as `https://api.cloudflare.com`).
    pub fn send_endpoint(&self) -> Result<String, String> {
        let base = self.validated_api_base_url()?;
        let account_id = self.validated_account_id()?;
        if base.ends_with("/client/v4") {
            Ok(format!("{base}/accounts/{account_id}/email/sending/send"))
        } else {
            Ok(format!(
                "{base}/client/v4/accounts/{account_id}/email/sending/send"
            ))
        }
    }

    /// Returns the default sender configured via `MAIL_FROM_ADDRESS` / `SPONSOR_EMAIL_FROM`
    /// and `MAIL_FROM_NAME` / `SPONSOR_EMAIL_FROM_NAME`, if an address is set.
    #[must_use]
    pub fn default_sender(&self) -> Option<CloudflareEmailSender> {
        let address = self.from_address.trim();
        if address.is_empty() {
            return None;
        }
        let name = self.default_from_name().map(str::to_owned);
        Some(CloudflareEmailSender {
            address: address.to_owned(),
            name,
        })
    }

    /// Returns the trimmed default sender display name, if configured.
    #[must_use]
    pub fn default_from_name(&self) -> Option<&str> {
        let name = self.from_name.trim();
        (!name.is_empty()).then_some(name)
    }

    /// Returns the trimmed default Reply-To address, if configured.
    #[must_use]
    pub fn default_reply_to(&self) -> Option<&str> {
        let reply = self.reply_to.trim();
        (!reply.is_empty()).then_some(reply)
    }

    /// Returns the effective HTTP timeout clamped to `1..=120` seconds.
    #[must_use]
    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.clamp(
            MIN_CLOUDFLARE_EMAIL_TIMEOUT_SECS,
            MAX_CLOUDFLARE_EMAIL_TIMEOUT_SECS,
        ))
    }

    /// Returns the validated mailer name (`"cloudflare"` when blank or invalid).
    #[must_use]
    pub fn normalized_mailer_name(&self) -> &str {
        let trimmed = self.mailer_name.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= 64
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            trimmed
        } else {
            "cloudflare"
        }
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn sanitize_url_for_debug(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match Url::parse(trimmed) {
        Ok(mut parsed) => {
            if !parsed.username().is_empty() || parsed.password().is_some() {
                let _ = parsed.set_username("[REDACTED]");
                let _ = parsed.set_password(None);
            }
            if parsed.query().is_some() {
                parsed.set_query(Some("[REDACTED]"));
            }
            parsed.set_fragment(None);
            parsed.to_string()
        }
        Err(_) => "[INVALID_URL]".into(),
    }
}
