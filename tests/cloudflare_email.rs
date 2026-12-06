use laravel::config::Env;
use laravel::http::client;
use laravel::mail::{self, Mailable, Message};
use laravel::testing::prelude::*;
use laravel_rust_cloudflare_email::{
    CloudflareEmailClient, CloudflareEmailConfig, CloudflareEmailError, CloudflareEmailMessage,
    CloudflareEmailSender, CloudflareEmailServiceProvider, CloudflareSendStatus,
};
use serde_json::{Value, json};

const TEST_ACCOUNT: &str = "0123456789abcdef0123456789abcdef";

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(CloudflareEmailServiceProvider);
        })
        .with_envs([
            ("APP_NAME", "Kitze"),
            ("MAIL_MAILER", "cloudflare"),
            ("MAIL_FROM_ADDRESS", "hi@kitze.io"),
            ("MAIL_FROM_NAME", "Kitze"),
            ("SPONSOR_REPLY_TO", "hi@kitze.io"),
            ("CLOUDFLARE_ACCOUNT_ID", TEST_ACCOUNT),
            ("CLOUDFLARE_EMAIL_API_TOKEN", "cf_test_token_123"),
        ])
        .create()
}

fn create_unconfigured() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(CloudflareEmailServiceProvider);
        })
        .with_envs([
            ("APP_NAME", "Kitze"),
            ("MAIL_MAILER", "cloudflare"),
            ("SPONSOR_EMAIL_FROM", "hi@kitze.io"),
            ("SPONSOR_EMAIL_FROM_NAME", "Kitze"),
            ("SPONSOR_REPLY_TO", "hi@kitze.io"),
        ])
        .create()
}

struct SponsorMagicLinkMail {
    with_cc: bool,
    with_text: bool,
    with_html: bool,
    reply_override: Option<&'static str>,
}

impl Mailable for SponsorMagicLinkMail {
    fn build(&self) -> laravel::Result<Message> {
        let mut msg = Message::new().subject("Sign in to your kitze.io sponsor panel");
        if let Some(reply) = self.reply_override {
            msg = msg.reply_to(reply);
        }
        if self.with_html {
            msg = msg.html("<p>Click to sign in</p>");
        }
        if self.with_text {
            msg = msg.text("Click to sign in: https://www.kitze.io/verify?token=abc");
        }
        if self.with_cc {
            msg = msg.cc("cc@example.com");
        }
        Ok(msg)
    }
}

#[test]
fn config_reads_sponsor_env_fallbacks_validates_urls_and_redacts_debug() {
    let env = Env::from_iter([
        ("CLOUDFLARE_ACCOUNT_ID", TEST_ACCOUNT),
        ("CLOUDFLARE_EMAIL_API_TOKEN", "cf_super_secret"),
        ("SPONSOR_EMAIL_FROM", "hi@kitze.io"),
        ("SPONSOR_EMAIL_FROM_NAME", "Kitze"),
        ("SPONSOR_REPLY_TO", "reply@kitze.io"),
    ]);
    let cfg = CloudflareEmailConfig::from_env(&env);
    assert!(cfg.is_configured());
    assert_eq!(cfg.from_address, "hi@kitze.io");
    assert_eq!(cfg.from_name, "Kitze");
    assert_eq!(cfg.reply_to, "reply@kitze.io");
    assert_eq!(
        cfg.send_endpoint().unwrap(),
        format!("https://api.cloudflare.com/client/v4/accounts/{TEST_ACCOUNT}/email/sending/send")
    );

    let dbg = format!("{cfg:?}");
    assert!(!dbg.contains("cf_super_secret"));
    assert!(dbg.contains("[REDACTED]"));

    // Origin-only override (matching TS CLOUDFLARE_API_BASE_URL) appends /client/v4 cleanly.
    let mut origin_cfg = cfg.clone();
    origin_cfg.api_base_url = "https://api.cloudflare.com/".into();
    assert_eq!(
        origin_cfg.send_endpoint().unwrap(),
        format!("https://api.cloudflare.com/client/v4/accounts/{TEST_ACCOUNT}/email/sending/send")
    );

    // Insecure HTTP rejected unless loopback + opt-in.
    origin_cfg.api_base_url = "http://evil.example.com".into();
    assert!(origin_cfg.send_endpoint().is_err());

    origin_cfg.api_base_url = "http://127.0.0.1:8787".into();
    assert!(origin_cfg.send_endpoint().is_err());
    origin_cfg.allow_insecure_api_url = true;
    assert_eq!(
        origin_cfg.send_endpoint().unwrap(),
        format!("http://127.0.0.1:8787/client/v4/accounts/{TEST_ACCOUNT}/email/sending/send")
    );

    // Embedded credentials and path traversal in account_id are rejected.
    origin_cfg.api_base_url = "https://user:pass@api.cloudflare.com/client/v4".into();
    assert!(origin_cfg.send_endpoint().is_err());

    let mut bad_acct = CloudflareEmailConfig::new("../evil", "tok");
    assert!(bad_acct.send_endpoint().is_err());
    bad_acct.account_id = TEST_ACCOUNT.into();
    assert!(bad_acct.send_endpoint().is_ok());

    assert_eq!(
        CloudflareEmailSender::parse("Kitze <hi@kitze.io>"),
        CloudflareEmailSender::named("hi@kitze.io", "Kitze")
    );
    assert_eq!(
        CloudflareEmailSender::parse("hi@kitze.io"),
        CloudflareEmailSender::new("hi@kitze.io")
    );
}

#[laravel::test(app = create)]
async fn direct_client_matches_cloudflare_email_ts_payload_byte_for_byte(
    app: Application,
) -> laravel::Result<()> {
    let endpoint =
        format!("https://api.cloudflare.com/client/v4/accounts/{TEST_ACCOUNT}/email/sending/send");
    let http = client::fake().with(
        endpoint.as_str(),
        client::response().status(200).json(json!({
            "success": true,
            "result": { "id": "cf_msg_123" }
        })),
    );

    let cf = app.resolve::<CloudflareEmailClient>().await;
    let outcome = cf
        .send(&CloudflareEmailMessage::new(
            "Ada@Acme.dev",
            "Sign in to your kitze.io sponsor panel",
            "<p>Hello</p>",
            "Hello",
        ))
        .await?;
    assert_eq!(outcome.status, CloudflareSendStatus::Sent);
    assert_eq!(outcome.message_id.as_deref(), Some("cf_msg_123"));

    let recorded = http.recorded();
    assert_eq!(recorded.len(), 1);
    let (req, _resp) = &recorded[0];
    assert_eq!(req.url(), endpoint);
    assert_eq!(
        req.header("authorization"),
        Some("Bearer cf_test_token_123")
    );
    assert_eq!(req.header("content-type"), Some("application/json"));

    let raw_json = std::str::from_utf8(req.body()).expect("utf-8 json body");
    assert_eq!(
        raw_json,
        r#"{"from":{"address":"hi@kitze.io","name":"Kitze"},"html":"<p>Hello</p>","reply_to":"hi@kitze.io","subject":"Sign in to your kitze.io sponsor panel","text":"Hello","to":"Ada@Acme.dev"}"#
    );

    Ok(())
}

#[laravel::test(app = create)]
async fn laravel_mail_transport_delivers_and_rejects_unsupported_cc(
    _app: Application,
) -> laravel::Result<()> {
    let endpoint =
        format!("https://api.cloudflare.com/client/v4/accounts/{TEST_ACCOUNT}/email/sending/send");
    let http = client::fake().with(
        endpoint.as_str(),
        client::response()
            .status(200)
            .json(json!({ "success": true })),
    );

    let sent = mail::to("ada@acme.dev")
        .send(SponsorMagicLinkMail {
            with_cc: false,
            with_text: true,
            with_html: true,
            reply_override: None,
        })
        .await?;
    assert_eq!(sent.id(), None);

    let recorded = http.recorded();
    assert_eq!(recorded.len(), 1);
    let body: Value = serde_json::from_slice(recorded[0].0.body()).expect("json body");
    assert_eq!(
        body["from"],
        json!({ "address": "hi@kitze.io", "name": "Kitze" })
    );
    assert_eq!(body["to"], "ada@acme.dev");
    assert_eq!(body["reply_to"], "hi@kitze.io");
    assert_eq!(body["subject"], "Sign in to your kitze.io sponsor panel");
    assert_eq!(body["html"], "<p>Click to sign in</p>");
    assert_eq!(
        body["text"],
        "Click to sign in: https://www.kitze.io/verify?token=abc"
    );

    // Multi-recipient send serializes `to` as an array and honors explicit reply_to.
    mail::to(["one@acme.dev", "two@acme.dev"])
        .send(SponsorMagicLinkMail {
            with_cc: false,
            with_text: true,
            with_html: false,
            reply_override: Some("support@kitze.io"),
        })
        .await?;

    let second: Value = serde_json::from_slice(http.recorded()[1].0.body()).expect("json body");
    assert_eq!(second["to"], json!(["one@acme.dev", "two@acme.dev"]));
    assert_eq!(second["reply_to"], "support@kitze.io");
    assert!(second.get("html").is_none());
    assert!(
        second["text"]
            .as_str()
            .unwrap()
            .contains("verify?token=abc")
    );

    // CC recipients fail explicitly instead of being silently dropped.
    let err = mail::to("ada@acme.dev")
        .send(SponsorMagicLinkMail {
            with_cc: true,
            with_text: true,
            with_html: true,
            reply_override: None,
        })
        .await
        .expect_err("cc should fail explicitly");
    assert!(err.to_string().contains("cc or bcc"));

    Ok(())
}

#[laravel::test(app = create)]
async fn cloudflare_api_errors_are_surfaced_cleanly(app: Application) -> laravel::Result<()> {
    let endpoint =
        format!("https://api.cloudflare.com/client/v4/accounts/{TEST_ACCOUNT}/email/sending/send");
    let _http = client::fake().with(
        endpoint.as_str(),
        client::response().status(403).json(json!({
            "success": false,
            "errors": [{ "code": 10000, "message": "Authentication error" }]
        })),
    );

    let cf = app.resolve::<CloudflareEmailClient>().await;
    let err = cf
        .send(&CloudflareEmailMessage::new(
            "ada@acme.dev",
            "Test",
            "<p>Hi</p>",
            "Hi",
        ))
        .await
        .expect_err("403 error");

    match err {
        CloudflareEmailError::Api {
            status_code,
            message,
            errors,
        } => {
            assert_eq!(status_code, 403);
            assert!(message.contains("10000"));
            assert!(message.contains("Authentication error"));
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0].code, Some(10000));
        }
        other => panic!("unexpected error: {other:?}"),
    }

    Ok(())
}

#[laravel::test(app = create_unconfigured)]
async fn unconfigured_client_skips_without_http_and_strict_fails(
    app: Application,
) -> laravel::Result<()> {
    let http = client::fake();
    let cf = app.resolve::<CloudflareEmailClient>().await;
    assert!(!cf.is_configured());

    let outcome = cf
        .send(&CloudflareEmailMessage::new(
            "ada@acme.dev",
            "Test",
            "<p>Hi</p>",
            "Hi",
        ))
        .await?;
    assert!(outcome.is_skipped());
    assert!(http.recorded().is_empty());

    let strict_err = cf
        .send_strict(&CloudflareEmailMessage::new(
            "ada@acme.dev",
            "Test",
            "<p>Hi</p>",
            "Hi",
        ))
        .await
        .expect_err("strict send should fail when unconfigured");
    assert!(matches!(strict_err, CloudflareEmailError::InvalidConfig(_)));

    // Laravel mail transport MUST fail explicitly instead of silently reporting success.
    let transport_err = mail::to("ada@acme.dev")
        .send(SponsorMagicLinkMail {
            with_cc: false,
            with_text: true,
            with_html: true,
            reply_override: None,
        })
        .await
        .expect_err("transport send must fail when unconfigured");
    assert!(transport_err.to_string().contains("CLOUDFLARE_ACCOUNT_ID"));
    assert!(http.recorded().is_empty());

    Ok(())
}

#[laravel::test(app = create)]
async fn rejects_subject_control_chars_multiple_reply_to_and_invalid_2xx_envelopes(
    app: Application,
) -> laravel::Result<()> {
    let endpoint =
        format!("https://api.cloudflare.com/client/v4/accounts/{TEST_ACCOUNT}/email/sending/send");
    let _http = client::fake().with(
        endpoint.as_str(),
        client::sequence()
            .push(client::response().status(200).json(json!({
                "success": false,
                "result": [],
                "errors": [{ "code": 9001, "message": "Rejected with array result" }]
            })))
            .push(client::response().status(200).body("<html>Proxy OK</html>"))
            .push(client::response().status(200).json(json!({}))),
    );

    let cf = app.resolve::<CloudflareEmailClient>().await;

    // Control characters in subject are rejected before any HTTP call.
    let crlf_err = cf
        .send(&CloudflareEmailMessage::text(
            "ada@acme.dev",
            "Hello\r\nBcc: attacker@evil.test",
            "Hi",
        ))
        .await
        .expect_err("subject CRLF must be rejected");
    assert!(matches!(crlf_err, CloudflareEmailError::InvalidRequest(_)));

    // Multiple reply_to addresses on Laravel Message fail explicitly.
    let multi_reply_err = mail::to("ada@acme.dev")
        .send(
            Message::new()
                .subject("Multi reply-to")
                .text("Body")
                .reply_to("first@kitze.io")
                .reply_to("second@kitze.io"),
        )
        .await
        .expect_err("multiple reply_to must fail explicitly");
    assert!(multi_reply_err.to_string().contains("reply_to"));

    let msg = CloudflareEmailMessage::new("ada@acme.dev", "Test", "<p>Hi</p>", "Hi");

    // 200 with `success: false` and array `result: []` surfaces the API error (never Sent).
    let err_array_result = cf.send(&msg).await.expect_err("array result failure");
    match err_array_result {
        CloudflareEmailError::Api {
            status_code,
            message,
            errors,
        } => {
            assert_eq!(status_code, 200);
            assert!(message.contains("Rejected with array result"));
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0].code, Some(9001));
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // 200 with non-JSON body fails instead of reporting Sent.
    let err_non_json = cf.send(&msg).await.expect_err("non-json 200 must fail");
    assert!(matches!(
        err_non_json,
        CloudflareEmailError::Api {
            status_code: 200,
            ..
        }
    ));

    // 200 with `{}` lacking `success: true` fails instead of reporting Sent.
    let err_missing_success = cf
        .send(&msg)
        .await
        .expect_err("missing success=true must fail");
    assert!(matches!(
        err_missing_success,
        CloudflareEmailError::Api {
            status_code: 200,
            ..
        }
    ));

    Ok(())
}

#[laravel::test(app = create)]
async fn handles_non_json_error_and_200_success_false(app: Application) -> laravel::Result<()> {
    let endpoint =
        format!("https://api.cloudflare.com/client/v4/accounts/{TEST_ACCOUNT}/email/sending/send");
    let _http = client::fake().with(
        endpoint.as_str(),
        client::sequence()
            .push(client::response().status(502).body("Bad Gateway"))
            .push(client::response().status(200).json(json!({
                "success": false,
                "errors": [{ "code": 9001, "message": "Rejected by policy" }]
            }))),
    );

    let cf = app.resolve::<CloudflareEmailClient>().await;
    let msg = CloudflareEmailMessage::new("ada@acme.dev", "Test", "<p>Hi</p>", "Hi");

    let err1 = cf.send(&msg).await.expect_err("502 error");
    match err1 {
        CloudflareEmailError::Api {
            status_code,
            message,
            errors,
        } => {
            assert_eq!(status_code, 502);
            assert_eq!(message, "Bad Gateway");
            assert!(errors.is_empty());
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let err2 = cf.send(&msg).await.expect_err("200 success=false error");
    match err2 {
        CloudflareEmailError::Api {
            status_code,
            message,
            ..
        } => {
            assert_eq!(status_code, 200);
            assert!(message.contains("Rejected by policy"));
        }
        other => panic!("unexpected error: {other:?}"),
    }

    Ok(())
}
