//! Installation d'une mise à jour macOS qui garde le dossier `Thoda Mail.app` : le Dock retrouve une app épinglée par l'identité de ce dossier, que le remplacement du bundle entier (tauri-plugin-updater) change. Seul son dossier `Contents` est échangé.

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// Bundle `.app` de l'exécutable en cours (`X.app/Contents/MacOS/x`).
pub fn current_bundle() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    exe.ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
        .ok_or_else(|| io::Error::other("l'appli ne tourne pas depuis un bundle .app"))
}

/// Remplace le `Contents` de `bundle` par celui de l'archive de mise à jour (tar.gz d'un `X.app`, signature déjà vérifiée), en un seul échange atomique. Le dossier `bundle` reste le même.
pub fn install_in_place(bundle: &Path, archive: &[u8]) -> io::Result<()> {
    // L'échange ne marche qu'au sein d'un volume : le dossier de travail va dans le dossier temporaire s'il est sur celui de l'app, à côté d'elle sinon.
    let volume = std::fs::symlink_metadata(bundle)?.dev();
    let root = [Some(std::env::temp_dir()), bundle.parent().map(Path::to_path_buf)]
        .into_iter()
        .flatten()
        .find(|dir| dir.metadata().is_ok_and(|m| m.dev() == volume))
        .ok_or_else(|| io::Error::other("aucun dossier temporaire sur le volume de l'appli"))?;
    // Supprimé en sortie, avec l'ancien `Contents` qu'il reçoit.
    let staged = tempfile::Builder::new()
        .prefix("thoda_update")
        .tempdir_in(&root)?;

    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for entry in tar.entries()? {
        let mut entry = entry?;
        // Chemins relatifs au bundle de l'archive, sans en sortir.
        let inner: PathBuf = entry.path()?.components().skip(1).collect();
        if inner.as_os_str().is_empty() {
            continue;
        }
        if !inner.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(io::Error::other("chemin invalide dans la mise à jour"));
        }
        let target = staged.path().join(&inner);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        entry.unpack(&target)?;
    }

    let contents = staged.path().join("Contents");
    if !contents.is_dir() {
        return Err(io::Error::other("mise à jour sans dossier Contents"));
    }
    swap(&contents, &bundle.join("Contents"))?;
    // Launch Services relit l'Info.plist et l'icône d'un bundle dont la date change. L'échange la change déjà sur APFS ; c'est explicite ici, comme `touch` dans le plugin. La mise à jour est faite : un échec ici n'y change rien.
    let _ = std::fs::File::open(bundle).and_then(|dir| dir.set_modified(std::time::SystemTime::now()));
    Ok(())
}

/// Échange atomique de deux dossiers (APFS) : `to` n'est jamais absent.
fn swap(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: deux chaînes terminées par NUL, valides pendant l'appel, que `renamex_np` ne fait que lire.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(files: &[(&str, &str, u32)]) -> Vec<u8> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for (path, content, mode) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(*mode);
            header.set_cksum();
            tar.append_data(&mut header, format!("Thoda Mail.app/{path}"), content.as_bytes())
                .unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn an_update_keeps_the_bundle_folder_the_dock_points_to() {
        let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let app = dir.path().join("Thoda Mail.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), "0.2.0").unwrap();
        std::fs::write(app.join("Contents/MacOS/old"), "").unwrap();
        let identity = std::fs::metadata(&app).unwrap().ino();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        std::fs::File::open(&app).unwrap().set_modified(old).unwrap();

        install_in_place(
            &app,
            &archive(&[
                ("Contents/Info.plist", "0.3.0", 0o644),
                ("Contents/MacOS/thoda-mail", "bin", 0o755),
            ]),
        )
        .unwrap();

        assert_eq!(std::fs::metadata(&app).unwrap().ino(), identity, "même dossier");
        assert!(
            std::fs::metadata(&app).unwrap().modified().unwrap() > old,
            "date du bundle actualisée : Launch Services relit l'Info.plist et l'icône"
        );
        assert_eq!(
            std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap(),
            "0.3.0"
        );
        assert!(
            !app.join("Contents/MacOS/old").exists(),
            "l'ancien contenu est parti"
        );
        let binary = std::fs::metadata(app.join("Contents/MacOS/thoda-mail")).unwrap();
        assert_eq!(binary.mode() & 0o777, 0o755, "toujours exécutable");
    }

    #[test]
    fn an_archive_without_contents_leaves_the_app_alone() {
        let dir = tempfile::tempdir_in(std::env::temp_dir()).unwrap();
        let app = dir.path().join("Thoda Mail.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), "0.2.0").unwrap();

        assert!(install_in_place(&app, &archive(&[("Info.plist", "0.3.0", 0o644)])).is_err());
        assert!(install_in_place(&app, b"pas une archive").is_err());
        assert_eq!(
            std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap(),
            "0.2.0"
        );
    }
}
