use base64::{engine::general_purpose::STANDARD, Engine};
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use qrcode::{render::svg, QrCode};
use rand_core::{OsRng, RngCore};
use sha1::Sha1;
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha1 = Hmac<Sha1>;

/// Generates a cryptographically secure 160-bit Base32 secret for RFC 6238 TOTP.
pub fn generate_secret() -> String {
    let mut bytes = [0u8; 20];
    OsRng.fill_bytes(&mut bytes);
    BASE32_NOPAD.encode(&bytes)
}

/// Builds the standard `otpauth://totp/...` URI compatible with Google Authenticator, Authy, 1Password.
pub fn otpauth_uri(email: &str, secret: &str) -> String {
    let encoded_email = url::form_urlencoded::byte_serialize(email.as_bytes()).collect::<String>();
    format!(
        "otpauth://totp/Pluxa:{}?secret={}&issuer=Pluxa&algorithm=SHA1&digits=6&period=30",
        encoded_email, secret
    )
}

/// Renders a crisp QR code locally as a `data:image/svg+xml;base64,...` URI (zero external API calls).
pub fn qr_data_uri(uri: &str) -> Option<String> {
    let code = QrCode::new(uri.as_bytes()).ok()?;
    let svg_xml = code
        .render::<svg::Color>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#09090b"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Some(format!(
        "data:image/svg+xml;base64,{}",
        STANDARD.encode(svg_xml.as_bytes())
    ))
}

fn hotp(secret_bytes: &[u8], counter: u64) -> Option<u32> {
    let mut mac = HmacSha1::new_from_slice(secret_bytes).ok()?;
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let bin = ((u32::from(digest[offset]) & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    Some(bin % 1_000_000)
}

/// Verifies a 6-digit TOTP code allowing ±1 time step (30s) clock drift.
pub fn verify_code(secret: &str, input: &str) -> bool {
    let clean: String = input.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean.len() != 6 {
        return false;
    }
    let Ok(expected_num) = clean.parse::<u32>() else {
        return false;
    };
    let Ok(secret_bytes) = BASE32_NOPAD.decode(secret.trim().to_uppercase().as_bytes()) else {
        return false;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let step = now / 30;

    for delta in [-1i64, 0, 1] {
        let candidate_step = (step as i64 + delta).max(0) as u64;
        if let Some(code) = hotp(&secret_bytes, candidate_step) {
            if code == expected_num {
                return true;
            }
        }
    }
    false
}
