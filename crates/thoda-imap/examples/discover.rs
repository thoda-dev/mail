//! Affiche la configuration trouvée pour chaque adresse : `cargo run -p thoda-imap --example discover -- adresse@domaine.fr …`

#[tokio::main]
async fn main() {
    for email in std::env::args().skip(1) {
        match thoda_imap::discover(&email).await {
            thoda_imap::Discovery::Found { config, source } => println!(
                "{email}: {source:?} imap {}:{} {:?} user={} | smtp {:?}",
                config.imap.host,
                config.imap.port,
                config.imap.security,
                config.imap.username,
                config
                    .smtp
                    .map(|s| format!("{}:{} {:?}", s.host, s.port, s.security))
            ),
            other => println!("{email}: {other:?}"),
        }
    }
}
