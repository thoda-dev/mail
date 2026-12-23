//! Configuration automatique à partir d'une adresse, dans l'ordre de Thunderbird :
//!
//! 0. Proton, qui ne s'ouvre qu'à travers Proton Mail Bridge, sur cet ordinateur (adresse Proton, ou domaine dont le courrier arrive chez Proton) ;
//! 1. le fichier autoconfig publié par le domaine (`autoconfig.<domaine>`, `.well-known`) ;
//! 2. la base ISPDB de Thunderbird, pour le domaine puis pour celui de son serveur MX (domaine perso hébergé chez Google, OVH…) ;
//! 3. les enregistrements DNS SRV (RFC 6186 / 8314) ;
//! 4. des essais sur `imap.<domaine>`, `mail.<domaine>`, `<domaine>`.
//!
//! Le fichier du domaine reçoit l'adresse (c'est le fournisseur du compte) ; l'ISPDB et le DNS, seulement le domaine.

use std::time::Duration;

use hickory_resolver::TokioResolver;
use hickory_resolver::proto::rr::{RData, RecordType};
use serde::Serialize;
use specta::Type;

use crate::config::{ImapAccountConfig, Security, ServerConfig};
use crate::connect::probe;
use crate::oauth::OauthProvider;

const HTTP_TIMEOUT: Duration = Duration::from_secs(6);
const ISPDB: &str = "https://autoconfig.thunderbird.net/v1.1/";

/// Origine de la configuration trouvée, affichée à l'ajout du compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Autoconfig,
    Ispdb,
    Dns,
    Guess,
    /// Proton Mail Bridge, sur cet ordinateur.
    Bridge,
}

/// Résultat de la recherche.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Discovery {
    Found {
        config: ImapAccountConfig,
        source: Source,
    },
    /// Le fournisseur n'accepte que OAuth (Outlook, Hotmail…). `provider` manque s'il n'est pas pris en charge.
    #[serde(rename_all = "camelCase")]
    OauthOnly {
        provider_name: String,
        provider: Option<OauthProvider>,
    },
    /// Rien trouvé : formulaire manuel.
    NotFound,
}

pub async fn discover(email: &str) -> Discovery {
    let Some((local, domain)) = split(email) else {
        return Discovery::NotFound;
    };
    let Ok(http) = reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .user_agent(concat!("ThodaMail/", env!("CARGO_PKG_VERSION")))
        .build()
    else {
        return Discovery::NotFound;
    };
    let ctx = Ctx {
        email,
        local,
        domain: &domain,
    };

    if PROTON_DOMAINS.contains(&domain.as_str()) {
        return bridge(email).await;
    }
    let urls = config_urls(email, &domain);
    for (url, source) in urls {
        if let Some(found) = fetch_config(&http, &url, &ctx, source).await {
            return found;
        }
    }
    let resolver = TokioResolver::builder_tokio().ok().and_then(|b| b.build().ok());
    if let Some(resolver) = &resolver {
        let mx_domain = mx_base_domain(resolver, &domain).await;
        if mx_domain.as_deref().is_some_and(|d| PROTON_DOMAINS.contains(&d)) {
            return bridge(email).await;
        }
        if let Some(mx_domain) = mx_domain
            && mx_domain != domain
            && let Some(found) =
                fetch_config(&http, &format!("{ISPDB}{mx_domain}"), &ctx, Source::Ispdb).await
        {
            return found;
        }
        if let Some(config) = from_srv(resolver, email, &domain).await {
            return Discovery::Found {
                config,
                source: Source::Dns,
            };
        }
    }
    match guess(email, &domain).await {
        Some(config) => Discovery::Found {
            config,
            source: Source::Guess,
        },
        None => Discovery::NotFound,
    }
}

/// Domaines de Proton, ceux des adresses comme celui de ses serveurs MX (domaine perso).
const PROTON_DOMAINS: &[&str] = &["proton.me", "protonmail.com", "protonmail.ch", "pm.me"];

/// Proton Mail Bridge, sur cet ordinateur : les ports et le chiffrement qu'il utilise vraiment.
async fn bridge(email: &str) -> Discovery {
    Discovery::Found {
        config: crate::bridge::locate(email).await,
        source: Source::Bridge,
    }
}

/// Fichiers de configuration à essayer, dans l'ordre. Les deux adresses du fournisseur reçoivent l'adresse encodée.
fn config_urls(email: &str, domain: &str) -> Vec<(String, Source)> {
    let with_email = |url: String| {
        reqwest::Url::parse_with_params(&url, &[("emailaddress", email)]).map_or(url, String::from)
    };
    vec![
        (
            with_email(format!("https://autoconfig.{domain}/mail/config-v1.1.xml")),
            Source::Autoconfig,
        ),
        (
            with_email(format!(
                "https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml"
            )),
            Source::Autoconfig,
        ),
        (format!("{ISPDB}{domain}"), Source::Ispdb),
    ]
}

struct Ctx<'a> {
    email: &'a str,
    local: &'a str,
    domain: &'a str,
}

fn split(email: &str) -> Option<(&str, String)> {
    let (local, domain) = email.trim().rsplit_once('@')?;
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    (!local.is_empty() && domain.contains('.')).then_some((local, domain))
}

async fn fetch_config(http: &reqwest::Client, url: &str, ctx: &Ctx<'_>, source: Source) -> Option<Discovery> {
    let response = http.get(url).send().await.ok()?.error_for_status().ok()?;
    let xml = response.text().await.ok()?;
    match parse_autoconfig(&xml, ctx.email, ctx.local, ctx.domain) {
        Autoconfig::Config(config) => Some(Discovery::Found { config, source }),
        Autoconfig::OauthOnly {
            provider_name,
            provider,
        } => Some(Discovery::OauthOnly {
            provider_name,
            provider,
        }),
        Autoconfig::Unusable => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Autoconfig {
    Config(ImapAccountConfig),
    /// IMAP seulement par OAuth ; porte le nom affiché du fournisseur.
    OauthOnly {
        provider_name: String,
        provider: Option<OauthProvider>,
    },
    Unusable,
}

/// Lit un fichier `config-v1.1.xml` : premier serveur IMAP par mot de passe, TLS de préférence.
pub fn parse_autoconfig(xml: &str, email: &str, local: &str, domain: &str) -> Autoconfig {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Autoconfig::Unusable;
    };
    let Some(provider) = doc.descendants().find(|n| n.has_tag_name("emailProvider")) else {
        return Autoconfig::Unusable;
    };
    let substitute = |s: &str| {
        s.replace("%EMAILADDRESS%", email)
            .replace("%EMAILLOCALPART%", local)
            .replace("%EMAILDOMAIN%", domain)
    };
    let auths = |n: &roxmltree::Node<'_, '_>| -> Vec<String> {
        n.children()
            .filter(|c| c.has_tag_name("authentication"))
            .filter_map(|c| c.text())
            .map(|a| a.trim().to_lowercase())
            .collect()
    };
    // Sans précision, le mot de passe est la règle.
    let by_password = |n: &roxmltree::Node<'_, '_>| {
        let a = auths(n);
        a.is_empty() || a.iter().any(|a| a.starts_with("password"))
    };
    let servers = |tag: &str, kind: &str| -> Vec<ServerConfig> {
        let mut found: Vec<ServerConfig> = provider
            .children()
            .filter(|n| n.has_tag_name(tag) && n.attribute("type") == Some(kind))
            .filter(by_password)
            .filter_map(|n| {
                let text = |t: &str| {
                    n.children()
                        .find(|c| c.has_tag_name(t))
                        .and_then(|c| c.text())
                        .map(|s| substitute(s.trim()))
                };
                let security = match text("socketType")?.to_uppercase().as_str() {
                    "SSL" | "TLS" => Security::Tls,
                    "STARTTLS" => Security::Starttls,
                    _ => return None,
                };
                Some(ServerConfig {
                    host: text("hostname")?,
                    port: text("port")?.parse().ok()?,
                    security,
                    username: text("username").unwrap_or_else(|| email.to_owned()),
                    certificate: None,
                })
            })
            .collect();
        found.sort_by_key(|s| s.security != Security::Tls);
        found
    };
    if let Some(imap) = servers("incomingServer", "imap").into_iter().next() {
        let smtp = servers("outgoingServer", "smtp").into_iter().next();
        return Autoconfig::Config(ImapAccountConfig {
            imap,
            smtp,
            oauth: None,
        });
    }
    let oauth_imap = provider.children().find(|n| {
        n.has_tag_name("incomingServer")
            && n.attribute("type") == Some("imap")
            && auths(n).iter().any(|a| a == "oauth2")
    });
    if let Some(imap) = oauth_imap {
        let name = provider
            .children()
            .find(|c| c.has_tag_name("displayName"))
            .and_then(|c| c.text())
            .map_or_else(|| domain.to_owned(), |t| t.trim().to_owned());
        let host = imap
            .children()
            .find(|c| c.has_tag_name("hostname"))
            .and_then(|c| c.text())
            .unwrap_or_default();
        return Autoconfig::OauthOnly {
            provider_name: name,
            provider: OauthProvider::for_host(host),
        };
    }
    Autoconfig::Unusable
}

/// Domaine du serveur MX principal : `aspmx.l.google.com` → `google.com` (les deux derniers segments suffisent à l'ISPDB).
async fn mx_base_domain(resolver: &TokioResolver, domain: &str) -> Option<String> {
    let lookup = resolver.lookup(domain, RecordType::MX).await.ok()?;
    let best = lookup
        .answers()
        .iter()
        .filter_map(|r| match &r.data {
            RData::MX(mx) => Some((mx.preference, mx.exchange.to_utf8())),
            _ => None,
        })
        .min_by_key(|(pref, _)| *pref)?;
    base_domain(&best.1).map(|d| {
        // Nouveaux serveurs MX de Microsoft 365, absents de l'ISPDB.
        if d.eq_ignore_ascii_case("mx.microsoft") {
            "outlook.com".into()
        } else {
            d
        }
    })
}

fn base_domain(host: &str) -> Option<String> {
    let labels: Vec<&str> = host
        .trim_end_matches('.')
        .split('.')
        .filter(|l| !l.is_empty())
        .collect();
    (labels.len() >= 2).then(|| labels[labels.len() - 2..].join("."))
}

async fn from_srv(resolver: &TokioResolver, email: &str, domain: &str) -> Option<ImapAccountConfig> {
    let srv = async |service: &str, security: Security| -> Option<ServerConfig> {
        let lookup = resolver
            .lookup(format!("{service}.{domain}."), RecordType::SRV)
            .await
            .ok()?;
        let best = lookup
            .answers()
            .iter()
            .filter_map(|r| match &r.data {
                // Une cible « . » veut dire « service non proposé » (RFC 2782).
                RData::SRV(s) if !s.target.is_root() => Some(s.clone()),
                _ => None,
            })
            .min_by_key(|s| s.priority)?;
        Some(ServerConfig {
            host: best.target.to_utf8().trim_end_matches('.').to_owned(),
            port: best.port,
            security,
            username: email.to_owned(),
            certificate: None,
        })
    };
    let imap = match srv("_imaps._tcp", Security::Tls).await {
        Some(s) => s,
        None => srv("_imap._tcp", Security::Starttls).await?,
    };
    let smtp = match srv("_submissions._tcp", Security::Tls).await {
        Some(s) => Some(s),
        None => srv("_submission._tcp", Security::Starttls).await,
    };
    Some(ImapAccountConfig {
        imap,
        smtp,
        oauth: None,
    })
}

/// Dernier recours : les noms d'hôte habituels. Seul l'IMAP est vérifié ; le SMTP est déduit.
async fn guess(email: &str, domain: &str) -> Option<ImapAccountConfig> {
    for host in [
        format!("imap.{domain}"),
        format!("mail.{domain}"),
        domain.to_owned(),
    ] {
        for (port, security) in [(993, Security::Tls), (143, Security::Starttls)] {
            let server = ServerConfig {
                host: host.clone(),
                port,
                security,
                username: email.to_owned(),
                certificate: None,
            };
            if probe(&server).await {
                let smtp_host = if host.starts_with("imap.") {
                    format!("smtp.{domain}")
                } else {
                    host.clone()
                };
                return Some(ImapAccountConfig {
                    imap: server,
                    smtp: Some(ServerConfig {
                        host: smtp_host,
                        port: 465,
                        security: Security::Tls,
                        username: email.to_owned(),
                        certificate: None,
                    }),
                    oauth: None,
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const GMAIL: &str = r#"<?xml version="1.0"?>
<clientConfig version="1.1">
  <emailProvider id="googlemail.com">
    <domain>gmail.com</domain>
    <incomingServer type="pop3">
      <hostname>pop.gmail.com</hostname><port>995</port><socketType>SSL</socketType>
      <username>%EMAILADDRESS%</username><authentication>password-cleartext</authentication>
    </incomingServer>
    <incomingServer type="imap">
      <hostname>imap.gmail.com</hostname>
      <port>993</port>
      <socketType>SSL</socketType>
      <username>%EMAILADDRESS%</username>
      <authentication>OAuth2</authentication>
      <authentication>password-cleartext</authentication>
    </incomingServer>
    <outgoingServer type="smtp">
      <hostname>smtp.gmail.com</hostname><port>465</port><socketType>SSL</socketType>
      <username>%EMAILADDRESS%</username><authentication>OAuth2</authentication>
      <authentication>password-cleartext</authentication>
    </outgoingServer>
  </emailProvider>
</clientConfig>"#;

    #[test]
    fn reads_imap_and_smtp() {
        let Autoconfig::Config(c) = parse_autoconfig(GMAIL, "moi@gmail.com", "moi", "gmail.com") else {
            panic!("configuration attendue")
        };
        assert_eq!(
            c.imap,
            ServerConfig {
                host: "imap.gmail.com".into(),
                port: 993,
                security: Security::Tls,
                username: "moi@gmail.com".into(),
                certificate: None,
            }
        );
        assert_eq!(c.smtp.unwrap().host, "smtp.gmail.com");
    }

    #[test]
    fn prefers_tls_and_substitutes_placeholders() {
        let xml = r#"<clientConfig><emailProvider id="x">
          <incomingServer type="imap"><hostname>mail.%EMAILDOMAIN%</hostname><port>143</port>
            <socketType>STARTTLS</socketType><username>%EMAILLOCALPART%</username></incomingServer>
          <incomingServer type="imap"><hostname>mail.%EMAILDOMAIN%</hostname><port>993</port>
            <socketType>SSL</socketType><username>%EMAILLOCALPART%</username></incomingServer>
        </emailProvider></clientConfig>"#;
        let Autoconfig::Config(c) = parse_autoconfig(xml, "jo@exemple.fr", "jo", "exemple.fr") else {
            panic!("configuration attendue")
        };
        assert_eq!((c.imap.host.as_str(), c.imap.port), ("mail.exemple.fr", 993));
        assert_eq!(c.imap.username, "jo");
        assert_eq!(c.smtp, None);
    }

    #[test]
    fn reports_oauth_only_providers() {
        let xml = r#"<clientConfig><emailProvider id="outlook.com">
          <displayName>Outlook.com (Microsoft)</displayName>
          <incomingServer type="imap"><hostname>outlook.office365.com</hostname><port>993</port>
            <socketType>SSL</socketType><authentication>OAuth2</authentication></incomingServer>
        </emailProvider></clientConfig>"#;
        assert_eq!(
            parse_autoconfig(xml, "a@outlook.fr", "a", "outlook.fr"),
            Autoconfig::OauthOnly {
                provider_name: "Outlook.com (Microsoft)".into(),
                provider: Some(OauthProvider::Microsoft),
            }
        );
    }

    #[test]
    fn ignores_plaintext_servers_and_garbage() {
        let xml = r#"<clientConfig><emailProvider id="x">
          <incomingServer type="imap"><hostname>b</hostname><port>143</port>
            <socketType>plain</socketType></incomingServer>
        </emailProvider></clientConfig>"#;
        assert_eq!(parse_autoconfig(xml, "a@b.fr", "a", "b.fr"), Autoconfig::Unusable);
        assert_eq!(
            parse_autoconfig("pas du xml", "a@b.fr", "a", "b.fr"),
            Autoconfig::Unusable
        );
    }

    #[test]
    fn encodes_the_address_in_the_autoconfig_urls() {
        let urls = config_urls("alice+work&co#1@exemple.fr", "exemple.fr");
        assert_eq!(
            urls[0].0,
            "https://autoconfig.exemple.fr/mail/config-v1.1.xml?emailaddress=alice%2Bwork%26co%231%40exemple.fr"
        );
        assert_eq!(
            urls[1].0,
            "https://exemple.fr/.well-known/autoconfig/mail/config-v1.1.xml?emailaddress=alice%2Bwork%26co%231%40exemple.fr"
        );
    }

    #[tokio::test]
    async fn proton_goes_through_bridge() {
        let Discovery::Found { config, source } = discover("Moi@pm.me").await else {
            panic!("configuration attendue")
        };
        assert_eq!(source, Source::Bridge);
        assert_eq!(config.imap.host, "127.0.0.1");
        assert_eq!(config.smtp.map(|s| s.host).as_deref(), Some("127.0.0.1"));
    }

    #[test]
    fn splits_addresses_and_mx_hosts() {
        assert_eq!(split(" Moi@Exemple.FR "), Some(("Moi", "exemple.fr".to_owned())));
        assert_eq!(split("sans-arobase"), None);
        assert_eq!(split("a@localhost"), None);
        assert_eq!(base_domain("aspmx.l.google.com."), Some("google.com".into()));
        assert_eq!(base_domain("mx1.mail.ovh.net"), Some("ovh.net".into()));
        assert_eq!(base_domain("localhost"), None);
    }
}
