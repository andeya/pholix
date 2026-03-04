use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tracing::{debug, info, warn};

/// A DNS resolver that falls back to DNS-over-HTTPS (Google) when the system
/// resolver returns only private/virtual IPs (common with TUN-mode VPN clients
/// like Clash, V2Ray, etc. that intercept DNS and return fake IPs).
pub struct DohFallbackResolver {
    doh_client: reqwest::Client,
}

impl DohFallbackResolver {
    pub fn new() -> Result<Arc<Self>, String> {
        let doh_client = reqwest::Client::builder()
            .resolve(
                "dns.google",
                SocketAddr::new(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 443),
            )
            .timeout(std::time::Duration::from_secs(5))
            .danger_accept_invalid_certs(true)
            .build()
            .map_err(|e| format!("Failed to create DoH client: {}", e))?;
        Ok(Arc::new(Self { doh_client }))
    }

    fn is_private_ip(ip: &IpAddr) -> bool {
        match ip {
            IpAddr::V4(v4) => {
                v4.is_private()
                    || v4.is_loopback()
                    || v4.is_link_local()
                    || v4.octets()[0] == 100 && (v4.octets()[1] & 0xC0) == 64 // 100.64.0.0/10 CGNAT
            }
            IpAddr::V6(v6) => v6.is_loopback(),
        }
    }

    async fn resolve_via_doh(
        client: &reqwest::Client,
        domain: &str,
    ) -> Result<Vec<SocketAddr>, Box<dyn std::error::Error + Send + Sync>> {
        let url = format!(
            "https://dns.google/resolve?name={}&type=A",
            urlencoding::encode(domain)
        );
        let resp = client
            .get(&url)
            .header("accept", "application/dns-json")
            .send()
            .await?;
        let json: serde_json::Value = resp.json().await?;

        let mut addrs = Vec::new();
        if let Some(answers) = json["Answer"].as_array() {
            for answer in answers {
                if answer["type"].as_u64() == Some(1) {
                    if let Some(ip_str) = answer["data"].as_str() {
                        if let Ok(ip) = ip_str.parse::<IpAddr>() {
                            addrs.push(SocketAddr::new(ip, 0));
                        }
                    }
                }
            }
        }

        if addrs.is_empty() {
            return Err(format!("DoH: no A records for {}", domain).into());
        }
        Ok(addrs)
    }
}

impl Resolve for DohFallbackResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let client = self.doh_client.clone();
        let domain = name.as_str().to_string();

        Box::pin(async move {
            let sys_addrs: Vec<SocketAddr> =
                tokio::net::lookup_host(format!("{}:0", &domain))
                    .await
                    .map(|a| a.collect())
                    .unwrap_or_default();

            if sys_addrs.is_empty() {
                debug!(domain = %domain, "System DNS returned nothing, trying DoH");
                match DohFallbackResolver::resolve_via_doh(&client, &domain).await {
                    Ok(addrs) => {
                        info!(domain = %domain, ?addrs, "DoH resolved (system DNS empty)");
                        return Ok(Box::new(addrs.into_iter()) as Addrs);
                    }
                    Err(e) => {
                        return Err(
                            format!("DNS resolution failed for {}: {}", domain, e).into()
                        );
                    }
                }
            }

            let all_private = sys_addrs
                .iter()
                .all(|a| DohFallbackResolver::is_private_ip(&a.ip()));

            if !all_private {
                return Ok(Box::new(sys_addrs.into_iter()) as Addrs);
            }

            info!(domain = %domain, "System DNS returned private IPs, trying DoH");
            match DohFallbackResolver::resolve_via_doh(&client, &domain).await {
                Ok(addrs) => {
                    info!(domain = %domain, ?addrs, "DoH resolved");
                    Ok(Box::new(addrs.into_iter()) as Addrs)
                }
                Err(e) => {
                    warn!(domain = %domain, error = %e, "DoH failed, falling back to system DNS");
                    Ok(Box::new(sys_addrs.into_iter()) as Addrs)
                }
            }
        })
    }
}
