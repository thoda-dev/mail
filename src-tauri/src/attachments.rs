//! Pièces jointes : ouvrir ou enregistrer celles d'un message reçu, choisir les fichiers à joindre à un envoi.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use thoda_core::tr;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use thoda_core::{AccountKind, MessageId, OutgoingAttachment};
use tokio::sync::OwnedMutexGuard;

use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Au-delà, la plupart des serveurs refusent le message.
pub const MAX_ATTACHMENTS: u64 = 25 * 1024 * 1024;

/// Pièce jointe reçue la plus lourde qu'on télécharge : elle passe entière en mémoire.
const MAX_RECEIVED: u64 = 100 * 1024 * 1024;

/// Types qui lancent un programme quand on les ouvre : seulement enregistrés, jamais ouverts d'un clic.
const RISKY: &[&str] = &[
    "app",
    "command",
    "tool",
    "terminal",
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "fish",
    "pkg",
    "mpkg",
    "scpt",
    "scptd",
    "applescript",
    "workflow",
    "action",
    "jar",
    "exe",
    "msi",
    "bat",
    "cmd",
    "com",
    "scr",
    "ps1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "lnk",
    "reg",
    "py",
    "pl",
    "rb",
    "php",
    "desktop",
    "appimage",
    "deb",
    "rpm",
    "run",
    "bin",
    "webloc",
    "inetloc",
    "fileloc",
    "url",
    "html",
    "htm",
    "xhtml",
    "svg",
    "shtml",
    "mht",
    "mhtml",
    // Windows : panneau de configuration, consoles, installeurs, raccourcis, aide compilée, images disque montées sans contrôle, déploiements, compléments Office.
    "cpl",
    "msc",
    "msp",
    "mst",
    "pif",
    "scf",
    "inf",
    "chm",
    "hlp",
    "gadget",
    "application",
    "appref-ms",
    "xbap",
    "jnlp",
    "vb",
    "ws",
    "wsc",
    "sct",
    "psc1",
    "psc2",
    "msh",
    "msh1",
    "msh2",
    "mshxml",
    "ps1xml",
    "ps2",
    "ps2xml",
    "library-ms",
    "settingcontent-ms",
    "website",
    "diagcab",
    "appx",
    "appxbundle",
    "msix",
    "msixbundle",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "xll",
    "ade",
    "adp",
    "mde",
    "accde",
    "mda",
    // Office avec macros : documents, modèles, compléments.
    "docm",
    "dotm",
    "xlsm",
    "xltm",
    "xlsb",
    "xlam",
    "xla",
    "pptm",
    "potm",
    "ppsm",
    "ppam",
    "ppa",
    "sldm",
];

pub fn is_risky(filename: &str) -> bool {
    Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RISKY.contains(&e.to_ascii_lowercase().as_str()))
}

/// Au-delà, le nom est raccourci, extension gardée. En octets : les systèmes de fichiers limitent un nom à 255 octets, et il faut de la place pour « (2) ».
const MAX_NAME: usize = 200;

/// Les premiers caractères de `text` qui tiennent en `bytes` octets, sans couper un caractère.
fn truncate_bytes(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Nom utilisable sur le disque : ni dossier, ni caractère de contrôle ou de sens d'écriture, ni fichier caché. Raccourci, il garde sa vraie extension : c'est elle que le système regarde.
pub fn safe_name(filename: &str) -> String {
    let cleaned: String = filename
        .chars()
        .filter(|c| !matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    let cleaned = cleaned.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if cleaned.is_empty() {
        return "piece-jointe".into();
    }
    if cleaned.len() <= MAX_NAME {
        return cleaned.to_owned();
    }
    let path = Path::new(cleaned);
    match (
        path.file_stem().and_then(|s| s.to_str()),
        path.extension().and_then(|e| e.to_str()),
    ) {
        (Some(stem), Some(ext)) if ext.chars().count() < 20 => {
            format!("{}.{ext}", truncate_bytes(stem, MAX_NAME - ext.len() - 1))
        }
        // Extension trop longue pour être lue comme telle : sans point final, plus d'extension du tout.
        _ => truncate_bytes(cleaned, MAX_NAME).replace('.', "_"),
    }
}

/// Dossier du cache d'une pièce jointe. Les identifiants SQLite se réutilisent après un retrait de compte : la clé tient au compte, au message et à la pièce jointe eux-mêmes.
fn cache_key(account: &str, message_id: &str, index: u32, filename: &str, size: u64) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (account, message_id, index, filename, size).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Crée un fichier neuf dans `dir` : « devis.pdf », sinon « devis (2).pdf »… La création exclusive réserve le nom : deux enregistrements simultanés ne peuvent pas écrire dans le même fichier.
fn create_free(dir: &Path, name: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = path.extension().and_then(|e| e.to_str());
    for n in 1.. {
        let candidate = match (n, ext) {
            (1, _) => dir.join(name),
            (_, Some(ext)) => dir.join(format!("{stem} ({n}).{ext}")),
            (_, None) => dir.join(format!("{stem} ({n})")),
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!("un nom libre finit par se trouver")
}

/// Marque le fichier comme venu d'Internet : macOS le vérifie (Gatekeeper) avant d'en lancer le contenu.
fn quarantine(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let value = format!("0081;{stamp:x};Thoda Mail;");
        let output = std::process::Command::new("/usr/bin/xattr")
            .args(["-w", "com.apple.quarantine", &value])
            .arg(path)
            .output()
            .map_err(err)?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = path;
    Ok(())
}

/// Nom et contenu d'une pièce jointe, relus dans la source du message sur le serveur.
async fn download(
    state: &AppState,
    message: MessageId,
    index: u32,
    ticket: thoda_sync::MailboxTicket,
) -> CmdResult<(String, Vec<u8>)> {
    let listed = state.store.attachments(message).await.map_err(err)?;
    let expected = listed
        .iter()
        .find(|a| a.index == index)
        .ok_or_else(|| tr!("Pièce jointe introuvable.", "Attachment not found."))?;
    let raw = message_source(state, message, ticket).await?;
    let (name, data) = thoda_imap::attachment_of(&raw, index)
        .ok_or_else(|| tr!("Pièce jointe introuvable.", "Attachment not found."))?;
    if name != expected.filename {
        return Err(tr!(
            "Ce message a changé sur le serveur : rouvre-le.",
            "This message has changed on the server: reopen it."
        ));
    }
    Ok((name, data))
}

/// Source brute d'un message, relue sur le serveur, vérifiée par son `Message-ID` : l'identifiant distant a pu changer de message entre-temps.
pub async fn message_source(
    state: &AppState,
    message: MessageId,
    ticket: thoda_sync::MailboxTicket,
) -> CmdResult<Vec<u8>> {
    let target = state.store.reply_target(message).await.map_err(err)?;
    let provider = state.engine.lease(target.account_id, ticket).await.map_err(|e| {
        e.message(|| {
            tr!(
                "Ce compte n'est pas connecté : réessaie dans un instant.",
                "This account isn’t connected: try again in a moment."
            )
        })
    })?;
    let source = state
        .store
        .message_location(message)
        .await
        .map_err(err)?
        .ok_or_else(|| {
            tr!(
                "Ce message n'est plus sur le serveur.",
                "This message is no longer on the server."
            )
        })?;
    let raw = provider
        .fetch_raw(&source.folder, &source.remote_id, source.validity)
        .await
        .map_err(|e| tr!("Téléchargement impossible : {e}", "Download failed: {e}"))?;
    if !source.matches(&thoda_imap::reply_to_of(&raw).0) {
        return Err(tr!(
            "Ce message a changé sur le serveur : rouvre-le.",
            "This message has changed on the server: reopen it."
        ));
    }
    Ok(raw)
}

/// Copie locale d'une pièce jointe, téléchargée une fois, sous son nom assaini. Le verrou du compte, rendu avec elle, empêche son retrait tant que la copie sert.
async fn cached(
    app: &AppHandle,
    state: &AppState,
    message: MessageId,
    index: u32,
    ticket: thoda_sync::MailboxTicket,
) -> CmdResult<(PathBuf, OwnedMutexGuard<()>)> {
    let listed = state.store.attachments(message).await.map_err(err)?;
    let attachment = listed
        .iter()
        .find(|a| a.index == index)
        .ok_or_else(|| tr!("Pièce jointe introuvable.", "Attachment not found."))?;
    if attachment.size > MAX_RECEIVED {
        return Err(tr!(
            "Pièce jointe trop lourde pour être ouverte ici (plus de 100 Mo).",
            "Attachment too large to open here (over 100 MB)."
        ));
    }
    let target = state.store.reply_target(message).await.map_err(err)?;
    let account = state.store.account(target.account_id).await.map_err(err)?;
    let source = state
        .store
        .message_location(message)
        .await
        .map_err(err)?
        .ok_or_else(|| {
            tr!(
                "Ce message n'est plus sur le serveur.",
                "This message is no longer on the server."
            )
        })?;
    let key = cache_key(
        &format!("{:?}:{}", account.kind, account.email),
        &source.identity(),
        index,
        &attachment.filename,
        attachment.size,
    );
    let dir = account_cache(&cache_root(app)?, account.kind, &account.email).join(key);
    let path = dir.join(safe_name(&attachment.filename));
    // Sous le verrou que prennent le retrait du compte et le remplacement de sa boîte, du début à la fin : la copie n'est servie ou écrite que si le compte est encore là, avec la même boîte, et le nettoyage attend qu'elle ait servi.
    let still_there = async || {
        let locked = state.account_locks.lock(&account.email).await;
        match state.store.account(account.id).await {
            Ok(current) if current.kind == account.kind && current.email == account.email => {}
            _ => return Err(tr!("Ce compte a été retiré.", "This account was removed.")),
        }
        if !state.engine.mailbox_unchanged(account.id, ticket) {
            return Err(thoda_sync::LeaseRefused::Replaced.message(String::new));
        }
        Ok(locked)
    };
    {
        let locked = still_there().await?;
        if path.is_file() {
            return Ok((path, locked));
        }
    }
    let (_, data) = download(state, message, index, ticket).await?;
    let locked = still_there().await?;
    std::fs::create_dir_all(&dir).map_err(err)?;
    // Écrit à côté puis renommé : un fichier interrompu ne passe jamais pour la copie complète.
    // Nom propre à cet appel : un téléchargement simultané de la même pièce jointe n'écrit pas dans le même fichier.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let partial = dir.join(format!(
        ".partiel-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&partial, data).map_err(err)?;
    // Marqué avant d'être visible sous son nom : aucune copie sans quarantaine n'est jamais servie.
    if let Err(e) = quarantine(&partial) {
        let _ = std::fs::remove_file(&partial);
        return Err(tr!(
            "Pièce jointe non marquée comme venue d'Internet : {e}",
            "Attachment couldn’t be marked as downloaded from the internet: {e}"
        ));
    }
    std::fs::rename(&partial, &path).map_err(err)?;
    Ok((path, locked))
}

/// Dossier des pièces jointes ouvertes, un sous-dossier par compte.
fn cache_root(app: &AppHandle) -> CmdResult<PathBuf> {
    Ok(app.path().app_cache_dir().map_err(err)?.join("attachment-cache"))
}

/// Sous-dossier d'un compte, nommé d'après son type et son adresse : un compte qui reprend l'identifiant SQLite d'un autre n'en hérite pas.
fn account_cache(root: &Path, kind: AccountKind, email: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (format!("{kind:?}"), email.to_lowercase()).hash(&mut hasher);
    root.join(format!("{:016x}", hasher.finish()))
}

/// Efface les pièces jointes gardées pour un compte.
fn forget_cache(root: &Path, kind: AccountKind, email: &str) {
    match std::fs::remove_dir_all(account_cache(root, kind, email)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("pièces jointes en cache non effacées : {e}"),
    }
}

/// Au retrait d'un compte : ses pièces jointes ouvertes partent avec le reste de sa copie locale.
pub fn forget_account(app: &AppHandle, kind: AccountKind, email: &str) {
    match cache_root(app) {
        Ok(root) => forget_cache(&root, kind, email),
        Err(e) => log::warn!("pièces jointes en cache non effacées : {e}"),
    }
}

/// Pièces jointes des brouillons repris : un dossier par reprise, vidé au lancement (aucune rédaction ne s'en sert plus).
fn drafts_root(app: &AppHandle) -> CmdResult<PathBuf> {
    Ok(app.path().app_cache_dir().map_err(err)?.join("draft-files"))
}

/// Écrit les pièces jointes d'un brouillon repris dans un dossier neuf, et les autorise à l'envoi comme des fichiers choisis.
pub fn keep_for_draft(
    app: &AppHandle,
    picked: &PickedFiles,
    files: Vec<OutgoingAttachment>,
) -> CmdResult<Vec<PickedFile>> {
    if files.is_empty() {
        return Ok(vec![]);
    }
    let dir = drafts_root(app)?.join(uuid::Uuid::new_v4().simple().to_string());
    keep_in(&dir, picked, files)
}

fn keep_in(dir: &Path, picked: &PickedFiles, files: Vec<OutgoingAttachment>) -> CmdResult<Vec<PickedFile>> {
    use std::io::Write;

    std::fs::create_dir_all(dir).map_err(err)?;
    let mut kept = Vec::new();
    for file in files {
        let (path, mut out) = create_free(dir, &safe_name(&file.filename)).map_err(err)?;
        out.write_all(&file.data).map_err(err)?;
        picked.allow(path.clone());
        kept.push(PickedFile {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_string_lossy().into_owned(),
            size: file.data.len() as u64,
        });
    }
    Ok(kept)
}

/// Image collée dans le texte d'un message (`data` en base64) : écrite dans un dossier neuf et autorisée à l'envoi comme un fichier choisi. Son nom, unique, la relie au texte (`cid:nom`).
#[tauri::command]
pub async fn paste_image(
    app: AppHandle,
    state: State<'_, AppState>,
    data: String,
    mime: String,
) -> CmdResult<PickedFile> {
    let image = pasted_image(&data, &mime)?;
    let dir = drafts_root(&app)?.join(uuid::Uuid::new_v4().simple().to_string());
    keep_in(&dir, &state.picked_files, vec![image])?
        .pop()
        .ok_or_else(|| tr!("Image non collée.", "Image not pasted."))
}

/// Les formats d'image du presse-papiers. Pas de SVG : il peut porter du script.
fn pasted_image(data: &str, mime: &str) -> CmdResult<OutgoingAttachment> {
    use base64::Engine;

    let extension = match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => {
            return Err(tr!(
                "Ce type d'image ne peut pas être collé ({mime}) : joins-la plutôt.",
                "This kind of image can't be pasted ({mime}): attach it instead."
            ));
        }
    };
    // En base64, 4 caractères pour 3 octets.
    if data.len() as u64 / 4 * 3 > MAX_ATTACHMENTS {
        return Err(tr!(
            "Image trop lourde : la plupart des serveurs refusent au-delà de 25 Mo.",
            "Image too large: most servers reject anything over 25 MB."
        ));
    }
    let data = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| tr!("Image illisible : {e}", "Unreadable image: {e}"))?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    Ok(OutgoingAttachment {
        filename: format!("image-{}.{extension}", &id[..12]),
        mime: mime.to_owned(),
        data,
    })
}

/// Aperçu d'une image du texte d'un brouillon, en URL `data:`, pour l'éditeur visuel.
#[tauri::command]
pub async fn image_preview(state: State<'_, AppState>, path: String) -> CmdResult<String> {
    preview_of(&state.picked_files, Path::new(&path))
}

/// Seulement un fichier choisi, collé ou repris, et seulement une image qui ne porte pas de script (pas de SVG).
fn preview_of(picked: &PickedFiles, path: &Path) -> CmdResult<String> {
    use base64::Engine;

    if !picked.allowed(path) {
        return Err(tr!("Fichier inconnu.", "Unknown file."));
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let mime = match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => return Err(tr!("Pas une image affichable.", "Not a displayable image.")),
    };
    if std::fs::metadata(path).map_err(err)?.len() > MAX_ATTACHMENTS {
        return Err(tr!("Image trop lourde.", "Image too large."));
    }
    let data = std::fs::read(path).map_err(err)?;
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(data)
    ))
}

/// Au lancement : les fichiers des brouillons repris lors d'une session précédente.
pub fn drop_draft_files(app: &AppHandle) {
    if let Ok(dir) = drafts_root(app) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Cache de la version précédente, rangé sans distinction de compte : effacé au lancement, il ne serait jamais purgé au retrait d'un compte.
pub fn drop_legacy_cache(app: &AppHandle) {
    if let Ok(dir) = app.path().app_cache_dir().map(|d| d.join("attachments")) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Ouvre une pièce jointe avec l'application du système. Un type qui lancerait un programme est refusé, sous son nom d'origine comme sous celui écrit sur le disque : il faut l'enregistrer.
#[tauri::command]
pub async fn open_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    message: MessageId,
    index: u32,
) -> CmdResult<()> {
    let ticket = state.engine.ticket();
    let refused = || {
        tr!(
            "Ce type de fichier peut lancer un programme : enregistre-le, puis ouvre-le toi-même si tu lui fais confiance.",
            "This type of file can run a program: save it, then open it yourself if you trust it."
        )
    };
    let listed = state.store.attachments(message).await.map_err(err)?;
    let attachment = listed
        .iter()
        .find(|a| a.index == index)
        .ok_or_else(|| tr!("Pièce jointe introuvable.", "Attachment not found."))?;
    if is_risky(&attachment.filename) || is_risky(&safe_name(&attachment.filename)) {
        return Err(refused());
    }
    let (path, _locked) = cached(&app, &state, message, index, ticket).await?;
    let written = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if written.is_empty() || is_risky(written) {
        return Err(refused());
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| tr!("Ouverture impossible : {e}", "Couldn’t open it: {e}"))
}

/// Enregistre une pièce jointe dans Téléchargements et la montre dans le Finder. Renvoie son chemin.
#[tauri::command]
pub async fn save_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    message: MessageId,
    index: u32,
) -> CmdResult<String> {
    let ticket = state.engine.ticket();
    let (cached, _locked) = cached(&app, &state, message, index, ticket).await?;
    let downloads = app.path().download_dir().map_err(err)?;
    let name = cached
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("piece-jointe");
    let (path, mut file) = create_free(&downloads, name).map_err(err)?;
    let copied = std::fs::File::open(&cached).and_then(|mut source| std::io::copy(&mut source, &mut file));
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&path);
        return Err(err(e));
    }
    if let Err(e) = quarantine(&path) {
        let _ = std::fs::remove_file(&path);
        return Err(tr!(
            "Pièce jointe non marquée comme venue d'Internet : {e}",
            "Attachment couldn’t be marked as downloaded from the internet: {e}"
        ));
    }
    if let Err(e) = app.opener().reveal_item_in_dir(&path) {
        log::warn!("pièce jointe enregistrée mais pas montrée : {e}");
    }
    Ok(path.to_string_lossy().into_owned())
}

/// Fichier choisi pour être joint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PickedFile {
    pub path: String,
    pub name: String,
    pub size: u64,
}

/// Fichiers que l'utilisateur a choisis : un envoi ne joint que ceux-là.
#[derive(Default)]
pub struct PickedFiles(Mutex<HashSet<PathBuf>>);

impl PickedFiles {
    pub fn allow(&self, path: PathBuf) {
        self.0.lock().expect("verrou des fichiers choisis").insert(path);
    }

    pub fn allowed(&self, path: &Path) -> bool {
        self.0.lock().expect("verrou des fichiers choisis").contains(path)
    }
}

/// Ouvre le sélecteur de fichiers. Rien si l'utilisateur annule.
#[tauri::command]
pub async fn pick_attachments(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Vec<PickedFile>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(tr!("Joindre des fichiers", "Attach files"))
        .pick_files(move |paths| {
            let _ = tx.send(paths);
        });
    let paths = rx.await.ok().flatten().unwrap_or_default();
    let mut picked = Vec::new();
    for path in paths {
        let Ok(path) = path.into_path() else { continue };
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        state.picked_files.allow(path.clone());
        picked.push(PickedFile {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_string_lossy().into_owned(),
            size: meta.len(),
        });
    }
    Ok(picked)
}

/// Lit les fichiers à joindre. Seuls ceux passés par le sélecteur sont acceptés.
pub fn read_attachments(picked: &PickedFiles, paths: &[String]) -> CmdResult<Vec<OutgoingAttachment>> {
    read_within(picked, paths, MAX_ATTACHMENTS)
}

/// Lit au plus `limit` octets en tout : un fichier qui a grossi depuis son choix ne peut pas remplir la mémoire.
fn read_within(picked: &PickedFiles, paths: &[String], limit: u64) -> CmdResult<Vec<OutgoingAttachment>> {
    use std::io::Read;

    let too_heavy = || {
        tr!(
            "Pièces jointes trop lourdes : la plupart des serveurs refusent au-delà de 25 Mo.",
            "Attachments too large: most servers reject anything over 25 MB."
        )
    };
    let mut remaining = limit;
    let mut out = Vec::new();
    for path in paths {
        let path = PathBuf::from(path);
        if !picked.allowed(&path) {
            return Err(tr!(
                "Fichier non choisi dans l'appli : {}",
                "File not picked in the app: {}",
                path.display()
            ));
        }
        let unreadable = |e: std::io::Error| {
            tr!(
                "Lecture impossible de {} : {e}",
                "Couldn’t read {}: {e}",
                path.display()
            )
        };
        let file = std::fs::File::open(&path).map_err(unreadable)?;
        let mut data = Vec::new();
        // Un octet de plus que la place restante suffit à savoir que c'est trop.
        file.take(remaining + 1)
            .read_to_end(&mut data)
            .map_err(unreadable)?;
        remaining = remaining.checked_sub(data.len() as u64).ok_or_else(too_heavy)?;
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "piece-jointe".into());
        out.push(OutgoingAttachment {
            mime: mime_guess::from_path(&path)
                .first_or_octet_stream()
                .essence_str()
                .to_owned(),
            filename,
            data,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_an_account_removes_its_cached_attachments() {
        let root = std::env::temp_dir().join(format!("thoda-cache-{}", std::process::id()));
        let mine = account_cache(&root, AccountKind::Imap, "moi@exemple.fr").join("cle");
        let other = account_cache(&root, AccountKind::Imap, "autre@exemple.fr").join("cle");
        for dir in [&mine, &other] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("devis.pdf"), b"%PDF").unwrap();
        }
        forget_cache(&root, AccountKind::Imap, "moi@exemple.fr");
        assert!(!mine.exists());
        assert!(
            other.join("devis.pdf").exists(),
            "les autres comptes gardent les leurs"
        );
        forget_cache(&root, AccountKind::Imap, "moi@exemple.fr");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn simultaneous_saves_never_share_a_file() {
        let dir = std::env::temp_dir().join(format!("thoda-concurrent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths: Vec<PathBuf> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| create_free(&dir, "devis.pdf").unwrap().0))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let unique: HashSet<&PathBuf> = paths.iter().collect();
        assert_eq!(unique.len(), 8, "{paths:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reading_stops_at_the_limit() {
        let dir = std::env::temp_dir().join(format!("thoda-limit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let picked = PickedFiles::default();
        let mut paths = Vec::new();
        for (name, size) in [("a.bin", 6), ("b.bin", 6)] {
            let file = dir.join(name);
            std::fs::write(&file, vec![0u8; size]).unwrap();
            picked.allow(file.clone());
            paths.push(file.to_string_lossy().into_owned());
        }
        assert_eq!(read_within(&picked, &paths[..1], 10).unwrap()[0].data.len(), 6);
        let error = read_within(&picked, &paths, 10).unwrap_err();
        assert!(error.contains("trop lourdes"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn windows_code_is_never_opened_with_a_click() {
        for name in [
            "facture.cpl",
            "outil.msc",
            "raccourci.pif",
            "aide.chm",
            "pilote.inf",
            "image.iso",
            "disque.vhdx",
            "appli.appref-ms",
            "ext.xll",
            "paquet.msix",
        ] {
            assert!(is_risky(name), "{name}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_quarantine_that_could_not_be_set_is_reported() {
        let dir = std::env::temp_dir().join(format!("thoda-quarantine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("devis.pdf");
        std::fs::write(&file, b"%PDF").unwrap();
        quarantine(&file).unwrap();
        let flag = std::process::Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(&file)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&flag.stdout).contains("Thoda Mail"));
        assert!(quarantine(&dir.join("absent.pdf")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn programs_are_never_opened_with_a_click() {
        for name in [
            "facture.app",
            "lire.COMMAND",
            "setup.exe",
            "page.html",
            "x.pdf.js",
            "budget.xlsm",
            "rapport.DOCM",
            "slides.pptm",
            "modele.dotm",
            "calculs.xlsb",
        ] {
            assert!(is_risky(name), "{name}");
        }
        for name in [
            "devis.pdf",
            "photo.JPG",
            "notes.txt",
            "archive.zip",
            "budget.xlsx",
            "rapport.docx",
            "sans-extension",
        ] {
            assert!(!is_risky(name), "{name}");
        }
    }

    #[test]
    fn a_name_cannot_leave_its_folder() {
        assert_eq!(
            safe_name("../../.ssh/authorized_keys"),
            "_.._.ssh_authorized_keys"
        );
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name("a\u{0}b:c.pdf"), "a_b_c.pdf");
        assert_eq!(safe_name("  "), "piece-jointe");
        assert_eq!(safe_name("Devis été.pdf"), "Devis été.pdf");
    }

    #[test]
    fn shortening_a_name_keeps_its_real_extension() {
        let long = format!("{}.terminal.pdf", "a".repeat(171));
        let name = safe_name(&long);
        assert!(name.ends_with(".pdf"), "{name}");
        assert!(name.len() <= MAX_NAME);
        assert!(!is_risky(&name));

        let hidden = format!("{}.terminal", "a".repeat(300));
        assert!(safe_name(&hidden).ends_with(".terminal"));
        assert!(is_risky(&safe_name(&hidden)));
    }

    #[test]
    fn a_name_fits_the_file_system_in_bytes() {
        let name = safe_name(&format!("{}.pdf", "文".repeat(100)));
        assert!(name.len() <= 255 - " (99)".len(), "{} octets", name.len());
        assert!(name.ends_with(".pdf"));
        assert!(name.starts_with('文'), "aucun caractère coupé");

        let no_ext = safe_name(&"文".repeat(100));
        assert!(no_ext.len() <= 255 - " (99)".len());
    }

    #[test]
    fn a_name_cannot_hide_its_extension() {
        // Le renversement de sens ferait lire « devis-lanimret.pdf ».
        assert_eq!(safe_name("devis-\u{202E}fdp.terminal"), "devis-fdp.terminal");
        assert_eq!(safe_name("lire.terminal. "), "lire.terminal");
        assert!(is_risky(&safe_name("lire.terminal.")));
    }

    #[test]
    fn the_cache_key_changes_with_the_message() {
        let key = |account: &str, message: &str, name: &str| cache_key(account, message, 0, name, 10);
        assert_eq!(
            key("moi@exemple.fr", "a@x", "devis.pdf"),
            key("moi@exemple.fr", "a@x", "devis.pdf")
        );
        assert_ne!(
            key("moi@exemple.fr", "a@x", "devis.pdf"),
            key("autre@exemple.fr", "a@x", "devis.pdf")
        );
        assert_ne!(
            key("moi@exemple.fr", "a@x", "devis.pdf"),
            key("moi@exemple.fr", "b@x", "devis.pdf")
        );
        assert_ne!(
            key("moi@exemple.fr", "a@x", "devis.pdf"),
            key("moi@exemple.fr", "a@x", "autre.pdf")
        );
    }

    #[test]
    fn an_existing_file_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("thoda-free-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("devis.pdf"), b"").unwrap();
        std::fs::write(dir.join("devis (2).pdf"), b"").unwrap();
        assert_eq!(
            create_free(&dir, "devis.pdf").unwrap().0,
            dir.join("devis (3).pdf")
        );
        assert_eq!(create_free(&dir, "autre.pdf").unwrap().0, dir.join("autre.pdf"));
        assert_eq!(
            create_free(&dir, "sans-extension").unwrap().0,
            dir.join("sans-extension")
        );
        assert_eq!(
            create_free(&dir, "sans-extension").unwrap().0,
            dir.join("sans-extension (2)")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_picked_files_are_attached() {
        let dir = std::env::temp_dir().join(format!("thoda-picked-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("devis.pdf");
        std::fs::write(&file, b"%PDF").unwrap();
        let picked = PickedFiles::default();
        let path = file.to_string_lossy().into_owned();
        assert!(
            read_attachments(&picked, std::slice::from_ref(&path)).is_err(),
            "pas choisi dans l'appli"
        );

        picked.allow(file.clone());
        let read = read_attachments(&picked, &[path]).unwrap();
        assert_eq!(read[0].filename, "devis.pdf");
        assert_eq!(read[0].mime, "application/pdf");
        assert_eq!(read[0].data, b"%PDF");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_pasted_image_gets_a_unique_name_and_only_images_are_accepted() {
        let first = pasted_image("iVBORw0KGgo=", "image/png").unwrap();
        let second = pasted_image("iVBORw0KGgo=", "image/png").unwrap();
        assert!(
            first.filename.starts_with("image-") && first.filename.ends_with(".png"),
            "{}",
            first.filename
        );
        assert_ne!(first.filename, second.filename);
        assert_eq!(first.data, b"\x89PNG\r\n\x1a\n");
        assert_eq!(first.mime, "image/png");
        assert!(
            pasted_image("/9j/", "image/jpeg")
                .unwrap()
                .filename
                .ends_with(".jpg")
        );
        assert!(
            pasted_image("PHN2Zz4=", "image/svg+xml").is_err(),
            "un SVG peut porter du script"
        );
        assert!(pasted_image("pas du base64 !", "image/png").is_err());
    }

    /// L'éditeur visuel affiche les images du texte : seulement celles d'un fichier choisi, collé ou repris.
    #[test]
    fn only_a_known_image_gets_a_preview() {
        let dir = std::env::temp_dir().join(format!("thoda-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let picked = PickedFiles::default();
        let png = dir.join("image-1a2b.png");
        let svg = dir.join("dessin.svg");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(&svg, b"<svg/>").unwrap();
        assert!(preview_of(&picked, &png).is_err(), "un fichier jamais choisi");
        picked.allow(png.clone());
        picked.allow(svg.clone());
        assert_eq!(
            preview_of(&picked, &png).unwrap(),
            "data:image/png;base64,iVBORw0KGgo="
        );
        assert!(preview_of(&picked, &svg).is_err(), "un SVG peut porter du script");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Les pièces jointes d'un brouillon repris redeviennent des fichiers joints, comme si on venait de les choisir.
    #[test]
    fn a_resumed_draft_gets_its_attachments_back_as_files() {
        let dir = std::env::temp_dir().join(format!("thoda-draft-files-{}", std::process::id()));
        let picked = PickedFiles::default();
        let file = |name: &str, data: &[u8]| OutgoingAttachment {
            filename: name.into(),
            mime: "application/pdf".into(),
            data: data.to_vec(),
        };
        let kept = keep_in(
            &dir,
            &picked,
            vec![
                file("devis.pdf", b"%PDF-1"),
                file("devis.pdf", b"%PDF-2"),
                file("../../.zshrc", b"x"),
            ],
        )
        .unwrap();
        let names: Vec<_> = kept.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["devis.pdf", "devis (2).pdf", "_.._.zshrc"]);
        assert!(
            kept.iter()
                .all(|f| Path::new(&f.path).parent() == Some(dir.as_path())),
            "rien hors du dossier"
        );
        let read =
            read_attachments(&picked, &kept.iter().map(|f| f.path.clone()).collect::<Vec<_>>()).unwrap();
        assert_eq!(read[1].data, b"%PDF-2");
        assert_eq!(kept[0].size, 6);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
