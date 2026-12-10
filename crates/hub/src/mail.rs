use anyhow::{anyhow, Result};
use rand_core::{OsRng, RngCore};
use serde_json::json;

/// Generates a cryptographically secure 6-digit numeric OTP code.
pub fn generate_otp() -> String {
    let n = OsRng.next_u32() % 1_000_000;
    format!("{:06}", n)
}

/// Sends a clean transactional OTP email using Resend API (`https://api.resend.com/emails`).
pub async fn send_otp(
    api_key: &str,
    from: &str,
    to: &str,
    subject: &str,
    heading: &str,
    code: &str,
) -> Result<()> {
    let html = format!(
        r#"<div style="font-family:Inter,system-ui,-apple-system,sans-serif;background:#09090b;color:#f4f4f5;padding:32px;border-radius:12px;max-width:460px;margin:0 auto">
  <div style="font-weight:700;font-size:15px;letter-spacing:-0.02em;margin-bottom:20px">pluxa.tech</div>
  <h2 style="margin:0 0 8px;font-size:19px">{heading}</h2>
  <p style="margin:0 0 22px;color:#a1a1aa;font-size:13.5px;line-height:1.5">Use the verification code below. This code expires in 10 minutes.</p>
  <div style="background:#18181d;border:1px solid #2e2e38;border-radius:8px;padding:16px;text-align:center;font-family:monospace;font-size:28px;font-weight:700;letter-spacing:0.25em;color:#10b981">{code}</div>
  <p style="margin:20px 0 0;color:#71717a;font-size:12px">If you did not request this email, you can safely ignore it.</p>
</div>"#
    );

    let client = reqwest::Client::new();
    let resp = client
        .post("https://api.resend.com/emails")
        .bearer_auth(api_key)
        .json(&json!({
            "from": from,
            "to": [to],
            "subject": subject,
            "html": html
        }))
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Resend API error ({}): {}", status, body));
    }

    Ok(())
}

/// Sends a clean notification email (e.g. manuscript revision deadline reminder) via Resend API.
pub async fn send_notice(
    api_key: &str,
    from: &str,
    to: &str,
    subject: &str,
    heading: &str,
    body_html: &str,
) -> Result<()> {
    let html = format!(
        r#"<div style="font-family:Inter,system-ui,-apple-system,sans-serif;background:#09090b;color:#f4f4f5;padding:32px;border-radius:12px;max-width:520px;margin:0 auto">
  <div style="font-weight:700;font-size:15px;letter-spacing:-0.02em;margin-bottom:18px">pluxa.tech · Research</div>
  <h2 style="margin:0 0 12px;font-size:19px">{heading}</h2>
  <div style="color:#d4d4d8;font-size:13.5px;line-height:1.6">{body_html}</div>
  <p style="margin:22px 0 0;color:#71717a;font-size:12px">Sent from Pluxa Research Studio.</p>
</div>"#
    );

    let client = reqwest::Client::new();
    let resp = client
        .post("https://api.resend.com/emails")
        .bearer_auth(api_key)
        .json(&json!({
            "from": from,
            "to": [to],
            "subject": subject,
            "html": html
        }))
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Resend API error ({}): {}", status, body));
    }

    Ok(())
}
