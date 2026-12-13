use laravel::errors::Status;
use laravel::mail::Address;
use serde::{Deserialize, Serialize};

/// Sender object sent to Cloudflare Email Sending (`{ "address": "...", "name": "..." }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudflareEmailSender {
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl CloudflareEmailSender {
    /// Creates a sender with an email address and no display name.
    #[must_use]
    pub fn new(address: impl Into<String>) -> Self {
        Self {
            address: address.into(),
            name: None,
        }
    }

    /// Creates a sender with both an email address and a display name.
    #[must_use]
    pub fn named(address: impl Into<String>, name: impl Into<String>) -> Self {
        let raw_name = name.into();
        let trimmed = raw_name.trim();
        Self {
            address: address.into(),
            name: (!trimmed.is_empty()).then(|| trimmed.to_owned()),
        }
    }

    /// Builds a [`CloudflareEmailSender`] from a Laravel [`Address`], optionally falling back
    /// to `default_name` when the address carries no display name.
    #[must_use]
    pub fn from_address(address: &Address, default_name: Option<&str>) -> Self {
        let email = address.email().trim().to_owned();
        let name = address
            .name()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .or_else(|| default_name.map(str::trim).filter(|n| !n.is_empty()))
            .map(str::to_owned);
        Self {
            address: email,
            name,
        }
    }

    /// Parses either a bare email (`"hi@kitze.io"`) or an RFC 5322 display-name string
    /// (`"Kitze <hi@kitze.io>"` / `"\"Ada \\\"Ace\\\" Smith\" <ada@example.com>"`).
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if let (Some(lt), Some(gt)) = (trimmed.rfind('<'), trimmed.rfind('>'))
            && lt < gt
            && gt == trimmed.len() - 1
        {
            let email = trimmed[lt + 1..gt].trim();
            if !email.is_empty() && !email.contains(['<', '>']) {
                return Self {
                    address: email.to_owned(),
                    name: decode_display_name(&trimmed[..lt]),
                };
            }
        }
        Self {
            address: trimmed.to_owned(),
            name: None,
        }
    }
}

fn decode_display_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut decoded = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(escaped) = chars.next() {
                    decoded.push(escaped);
                } else {
                    decoded.push('\\');
                }
            } else {
                decoded.push(ch);
            }
        }
        let cleaned = decoded.trim();
        (!cleaned.is_empty()).then(|| cleaned.to_owned())
    } else {
        Some(trimmed.to_owned())
    }
}

/// Recipient representation serialized as either a single JSON string (`"ada@acme.dev"`)
/// or an array of JSON strings (`["a@acme.dev", "b@acme.dev"]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CloudflareRecipients {
    Single(String),
    Multiple(Vec<String>),
}

impl CloudflareRecipients {
    /// Builds recipients from a list, collapsing a single-element list into
    /// [`CloudflareRecipients::Single`] so single-recipient JSON matches `"to": "user@example.com"`.
    #[must_use]
    pub fn from_list(mut list: Vec<String>) -> Self {
        if list.len() == 1 {
            Self::Single(list.remove(0))
        } else {
            Self::Multiple(list)
        }
    }

    /// Returns `true` when there are no recipients or any recipient address is blank.
    #[must_use]
    pub fn is_empty_or_blank(&self) -> bool {
        match self {
            Self::Single(addr) => addr.trim().is_empty(),
            Self::Multiple(addrs) => {
                addrs.is_empty() || addrs.iter().any(|addr| addr.trim().is_empty())
            }
        }
    }

    /// Returns `true` when any recipient contains ASCII control characters.
    #[must_use]
    pub fn has_control_chars(&self) -> bool {
        match self {
            Self::Single(addr) => addr.bytes().any(|b| b.is_ascii_control()),
            Self::Multiple(addrs) => addrs
                .iter()
                .any(|addr| addr.bytes().any(|b| b.is_ascii_control())),
        }
    }
}

impl From<&str> for CloudflareRecipients {
    fn from(value: &str) -> Self {
        Self::Single(value.to_owned())
    }
}

impl From<String> for CloudflareRecipients {
    fn from(value: String) -> Self {
        Self::Single(value)
    }
}

impl From<Vec<String>> for CloudflareRecipients {
    fn from(values: Vec<String>) -> Self {
        Self::from_list(values)
    }
}

/// Transactional email request passed to [`crate::CloudflareEmailClient::send`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudflareEmailMessage {
    pub to: CloudflareRecipients,
    pub subject: String,
    pub html: Option<String>,
    pub text: Option<String>,
    pub from: Option<CloudflareEmailSender>,
    pub reply_to: Option<String>,
}

impl CloudflareEmailMessage {
    /// Creates an email message with both HTML and plain-text bodies (matching `EmailMessage` in
    /// `cloudflare-email.ts`).
    #[must_use]
    pub fn new(
        to: impl Into<CloudflareRecipients>,
        subject: impl Into<String>,
        html: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            to: to.into(),
            subject: subject.into(),
            html: Some(html.into()),
            text: Some(text.into()),
            from: None,
            reply_to: None,
        }
    }

    /// Creates an HTML-only email message.
    #[must_use]
    pub fn html(
        to: impl Into<CloudflareRecipients>,
        subject: impl Into<String>,
        html: impl Into<String>,
    ) -> Self {
        Self {
            to: to.into(),
            subject: subject.into(),
            html: Some(html.into()),
            text: None,
            from: None,
            reply_to: None,
        }
    }

    /// Creates a plain-text-only email message.
    #[must_use]
    pub fn text(
        to: impl Into<CloudflareRecipients>,
        subject: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            to: to.into(),
            subject: subject.into(),
            html: None,
            text: Some(text.into()),
            from: None,
            reply_to: None,
        }
    }

    #[must_use]
    pub fn with_from(mut self, sender: CloudflareEmailSender) -> Self {
        self.from = Some(sender);
        self
    }

    #[must_use]
    pub fn with_reply_to(mut self, reply_to: impl Into<String>) -> Self {
        self.reply_to = Some(reply_to.into());
        self
    }

    #[must_use]
    pub fn with_html(mut self, html: impl Into<String>) -> Self {
        self.html = Some(html.into());
        self
    }

    #[must_use]
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }
}

/// Outcome status returned by [`crate::CloudflareEmailClient::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudflareSendStatus {
    /// Email was accepted by Cloudflare Email Sending.
    Sent,
    /// Delivery was skipped without an HTTP call because Cloudflare Email Sending is not configured.
    Skipped,
}

/// Result returned by [`crate::CloudflareEmailClient::send`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudflareSendResult {
    pub status: CloudflareSendStatus,
    pub message_id: Option<String>,
}

impl CloudflareSendResult {
    #[must_use]
    pub fn sent(message_id: Option<String>) -> Self {
        Self {
            status: CloudflareSendStatus::Sent,
            message_id,
        }
    }

    #[must_use]
    pub fn skipped() -> Self {
        Self {
            status: CloudflareSendStatus::Skipped,
            message_id: None,
        }
    }

    #[must_use]
    pub fn is_sent(&self) -> bool {
        self.status == CloudflareSendStatus::Sent
    }

    #[must_use]
    pub fn is_skipped(&self) -> bool {
        self.status == CloudflareSendStatus::Skipped
    }
}

/// Individual error entry in Cloudflare's standard v4 `errors` array.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CloudflareApiErrorDetail {
    #[serde(default)]
    pub code: Option<i64>,
    pub message: String,
}

/// Errors produced by [`crate::CloudflareEmailClient`] and [`crate::CloudflareMailTransport`].
#[derive(Debug, thiserror::Error, Status)]
#[non_exhaustive]
pub enum CloudflareEmailError {
    #[error("Invalid Cloudflare Email configuration: {0}")]
    #[status(500)]
    InvalidConfig(String),

    #[error("Cloudflare Email request validation error: {0}")]
    #[status(422)]
    InvalidRequest(String),

    #[error("Cloudflare Email transport unsupported feature: {0}")]
    #[status(422)]
    UnsupportedFeature(String),

    #[error("Email Sending failed with status {status_code}: {message}")]
    #[status(502)]
    Api {
        status_code: u16,
        message: String,
        errors: Vec<CloudflareApiErrorDetail>,
    },

    #[error("Cloudflare Email HTTP request failed: {0}")]
    #[status(502)]
    Http(String),
}
