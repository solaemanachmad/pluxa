use std::env;

#[derive(Debug, Clone)]
pub struct Config {
    pub bind_addr: String,
    pub master_token: String,
    pub public_url: String,
    pub router_url: String,
}

impl Config {
    pub fn from_env() -> Self {
        let bind_addr = env::var("PLUXA_BIND")
            .or_else(|_| env::var("SYNAPSE_BIND"))
            .unwrap_or_else(|_| "0.0.0.0:8080".to_string());
        let master_token = env::var("PLUXA_TOKEN")
            .or_else(|_| env::var("SYNAPSE_TOKEN"))
            .unwrap_or_else(|_| "pluxa-dev-secret-token".to_string());
        let public_url = env::var("PLUXA_PUBLIC_URL")
            .or_else(|_| env::var("SYNAPSE_PUBLIC_URL"))
            .unwrap_or_else(|_| "https://mcp.pluxa.tech".to_string());
        let router_url = env::var("NINE_ROUTER_URL")
            .unwrap_or_else(|_| "https://router.pluxa.tech/v1".to_string());

        Self {
            bind_addr,
            master_token,
            public_url,
            router_url,
        }
    }
}
