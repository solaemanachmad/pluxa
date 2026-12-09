use std::env;

#[derive(Debug, Clone)]
pub struct Config {
    pub bind_addr: String,
    pub master_token: String,
    pub public_url: String,
    pub router_url: String,
    pub research_url: String,
    pub research_internal_url: String,
    pub research_token: String,
    pub database_url: String,
    pub open_signup: bool,
    pub resend_api_key: String,
    pub mail_from: String,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let bind_addr = env::var("PLUXA_BIND")
            .unwrap_or_else(|_| "0.0.0.0:8080".to_string());
        let master_token = required_env("PLUXA_TOKEN")?;
        let public_url = env::var("PLUXA_PUBLIC_URL")
            .unwrap_or_else(|_| "https://pluxa.tech".to_string())
            .trim_end_matches('/')
            .to_string();
        let router_url = env::var("NINE_ROUTER_URL")
            .unwrap_or_else(|_| "https://router.pluxa.tech/v1".to_string());
        let research_url = env::var("RESEARCH_URL")
            .unwrap_or_else(|_| "https://research.pluxa.tech".to_string());
        let research_internal_url = env::var("RESEARCH_INTERNAL_URL")
            .unwrap_or_default()
            .trim()
            .trim_end_matches('/')
            .to_string();
        let research_token = env::var("RESEARCH_TOKEN")
            .unwrap_or_default()
            .trim()
            .to_string();
        let database_url = required_env("DATABASE_URL")?;
        let signup_requested = env::var("PLUXA_SIGNUP")
            .or_else(|_| env::var("PLUXA_OPEN_SIGNUP"))
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let resend_api_key = env::var("RESEND_API_KEY").unwrap_or_default().trim().to_string();
        let signup_requires_email = env::var("PLUXA_SIGNUP_REQUIRE_EMAIL")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let open_signup = signup_requested && (!signup_requires_email || !resend_api_key.is_empty());
        if signup_requested && !open_signup {
            tracing::warn!("Public signup is disabled until email verification is configured");
        }
        let mail_from = env::var("MAIL_FROM")
            .unwrap_or_else(|_| "Pluxa <noreply@pluxa.tech>".to_string());

        Ok(Self {
            bind_addr,
            master_token,
            public_url,
            router_url,
            research_url,
            research_internal_url,
            research_token,
            database_url,
            open_signup,
            resend_api_key,
            mail_from,
        })
    }
}

fn required_env(name: &str) -> anyhow::Result<String> {
    let value = env::var(name).map_err(|_| anyhow::anyhow!("Missing required configuration: {name}"))?;
    if value.trim().is_empty() { anyhow::bail!("Empty required configuration: {name}"); }
    Ok(value)
}
