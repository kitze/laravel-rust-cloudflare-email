use laravel::mail::{Email, SentMessage, Transport};

use crate::client::CloudflareEmailClient;
use crate::types::{
    CloudflareEmailError, CloudflareEmailMessage, CloudflareEmailSender, CloudflareRecipients,
};

/// Laravel mail [`Transport`] backed by [`CloudflareEmailClient`].
#[derive(Debug, Clone)]
pub struct CloudflareMailTransport {
    client: CloudflareEmailClient,
}

impl CloudflareMailTransport {
    #[must_use]
    pub fn new(client: CloudflareEmailClient) -> Self {
        Self { client }
    }
}

impl Transport for CloudflareMailTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        // Fail explicitly instead of silently dropping CC/BCC recipients or attachments that the
        // Cloudflare Email Sending REST payload does not accept.
        if !email.cc().is_empty() || !email.bcc().is_empty() {
            return Err(CloudflareEmailError::UnsupportedFeature(
                "Cloudflare Email Sending transport does not support cc or bcc recipients.".into(),
            )
            .into());
        }
        if !email.attachments().is_empty() {
            return Err(CloudflareEmailError::UnsupportedFeature(
                "Cloudflare Email Sending transport does not support binary email attachments."
                    .into(),
            )
            .into());
        }
        if email.reply_to().len() > 1 {
            return Err(CloudflareEmailError::UnsupportedFeature(
                "Cloudflare Email Sending transport supports at most one reply_to address.".into(),
            )
            .into());
        }

        let to_list: Vec<String> = email.to().iter().map(|a| a.email().to_owned()).collect();
        if to_list.is_empty() {
            return Err(CloudflareEmailError::InvalidRequest(
                "Email must have at least one recipient.".into(),
            )
            .into());
        }

        let html = email
            .html()
            .filter(|h| !h.trim().is_empty())
            .map(str::to_owned);
        let text = email
            .text()
            .filter(|t| !t.trim().is_empty())
            .map(str::to_owned);
        if html.is_none() && text.is_none() {
            return Err(CloudflareEmailError::InvalidRequest(
                "Email must have an HTML or plain-text body for Cloudflare Email Sending.".into(),
            )
            .into());
        }

        let from = CloudflareEmailSender::from_address(
            email.from(),
            self.client.config().default_from_name(),
        );
        let reply_to = email.reply_to().first().map(|a| a.email().to_owned());

        let msg = CloudflareEmailMessage {
            to: CloudflareRecipients::from_list(to_list),
            subject: email.subject().to_owned(),
            html,
            text,
            from: Some(from),
            reply_to,
        };

        let result = self.client.send_strict(&msg).await?;
        Ok(match result.message_id {
            Some(id) => SentMessage::new(id),
            None => SentMessage::default(),
        })
    }
}
