//! Image distante d'un message, chargée à la demande une à une et renvoyée en URL de données : le document du message garde sa CSP fermée.

use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine;

/// Au-delà, l'image n'est pas chargée : elle alourdirait l'affichage du message.
pub const MAX_IMAGE: usize = 10 * 1024 * 1024;

/// Charge l'image demandée par un clic sur son emplacement dans un message.
#[tauri::command]
pub async fn remote_image(url: String) -> Result<String, String> {
    fetch(&url, MAX_IMAGE).await
}

fn client() -> Option<&'static reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            // Ni cookie ni `Referer` : l'expéditeur n'apprend que ce qu'un chargement d'image lui dit forcément.
            reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .referer(false)
                .user_agent(concat!("ThodaMail/", env!("CARGO_PKG_VERSION")))
                .build()
                .ok()
        })
        .as_ref()
}

/// Télécharge une image en HTTP(S), `max` octets au plus, et la renvoie en `data:`. Tout ce qui n'est pas une image est refusé.
async fn fetch(url: &str, max: usize) -> Result<String, String> {
    let url = reqwest::Url::parse(url).map_err(|_| "Adresse d'image invalide.".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Seules les images web se chargent.".into());
    }
    let client = client().ok_or("Chargement des images indisponible.")?;
    let failed = |e: reqwest::Error| format!("Image impossible à charger : {e}");
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(failed)?;
    let too_big = || format!("Image trop lourde (plus de {} Mo).", max / (1024 * 1024));
    if response.content_length().is_some_and(|n| n > max as u64) {
        return Err(too_big());
    }
    let declared = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase());
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > max {
            return Err(too_big());
        }
    }
    let content_type = declared
        .filter(|t| t.starts_with("image/"))
        .or_else(|| sniff(&bytes).map(str::to_owned))
        .ok_or("Ce n'est pas une image.")?;
    Ok(format!(
        "data:{content_type};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    ))
}

/// Type d'une image servie sans le bon `Content-Type`, d'après ses premiers octets.
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    const SIGNATURES: &[(&[u8], &str)] = &[
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
    ];
    SIGNATURES
        .iter()
        .find(|(magic, _)| bytes.starts_with(magic))
        .map(|(_, t)| *t)
        .or_else(|| {
            (bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP").then_some("image/webp")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Serveur HTTP d'un seul échange, qui répond `response` et renvoie son adresse.
    async fn serve(response: Vec<u8>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 2048];
            let _ = socket.read(&mut request).await;
            socket.write_all(&response).await.unwrap();
        });
        format!("http://{address}/image")
    }

    fn reply(content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[tokio::test]
    async fn an_image_comes_back_as_a_data_url() {
        let url = serve(reply("image/png", PNG)).await;
        assert_eq!(
            fetch(&url, MAX_IMAGE).await.unwrap(),
            "data:image/png;base64,iVBORw0KGgoAAAANSUhEUg=="
        );
    }

    #[tokio::test]
    async fn an_image_served_without_its_type_is_recognized() {
        let url = serve(reply("application/octet-stream", PNG)).await;
        assert!(
            fetch(&url, MAX_IMAGE)
                .await
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
    }

    #[tokio::test]
    async fn anything_else_than_an_image_is_refused() {
        let url = serve(reply("text/html", b"<script>x()</script>")).await;
        assert!(fetch(&url, MAX_IMAGE).await.is_err());
        assert!(fetch("file:///etc/passwd", MAX_IMAGE).await.is_err());
        assert!(fetch("javascript:alert(1)", MAX_IMAGE).await.is_err());
    }

    #[tokio::test]
    async fn an_oversized_image_is_refused() {
        let url = serve(reply("image/png", &[0; 64])).await;
        assert!(fetch(&url, 32).await.is_err());
    }
}
