//! Replace the contents of a converter-owned vault without replacing its root.
use crate::Result;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs::{self, File, Metadata, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
};

fn io_error(action: &str, path: &Path, error: std::io::Error) -> String {
    format!("{action}: {} ({error})", path.display())
}

fn key(name: &OsStr) -> String {
    name.to_string_lossy().to_lowercase()
}

fn preserve(name: &str) -> bool {
    name.starts_with(".obsidian-")
        || matches!(
            name,
            ".obsidian"
                | ".stfolder"
                | ".stignore"
                | ".stversions"
                | ".git"
                | ".gitignore"
                | ".gitattributes"
                | ".trash"
        )
}

fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions and other reparse points, not just symlinks.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn metadata(path: &Path) -> Result<Metadata> {
    let m =
        fs::symlink_metadata(path).map_err(|e| io_error("Не удалось проверить путь", path, e))?;
    if linked(&m) || !(m.is_dir() || m.is_file()) {
        return Err(format!(
            "Ссылки, точки соединения и специальные файлы не поддерживаются: {}",
            path.display()
        ));
    }
    Ok(m)
}

pub(crate) fn destination(archive: &Path, vault: &Path) -> Result<PathBuf> {
    if !metadata(vault)?.is_dir() {
        return Err("Для обновления выберите существующую папку хранилища.".into());
    }
    let vault =
        fs::canonicalize(vault).map_err(|e| io_error("Не удалось открыть хранилище", vault, e))?;
    if vault.parent().is_none() {
        return Err("Нельзя обновлять корень диска.".into());
    }
    let archive =
        fs::canonicalize(archive).map_err(|e| io_error("Не удалось открыть ZIP", archive, e))?;
    if archive.starts_with(&vault) {
        return Err("Переместите ZIP из хранилища в другую папку.".into());
    }
    if std::env::current_exe()
        .ok()
        .and_then(|p| fs::canonicalize(p).ok())
        .is_some_and(|p| p.starts_with(&vault))
    {
        return Err("Запустите конвертер из папки вне обновляемого хранилища.".into());
    }
    let technical = vault.join(".notion-to-obsidian");
    let state = technical.join("import-state.json");
    let not_exported =
        || "Выберите корневую папку хранилища, ранее созданного Notion → Obsidian.".to_string();
    if !metadata(&technical).map_err(|_| not_exported())?.is_dir()
        || !metadata(&state).map_err(|_| not_exported())?.is_file()
        || !metadata(&vault.join(".obsidian"))
            .map_err(|_| not_exported())?
            .is_dir()
    {
        return Err(not_exported());
    }
    // Recognize a real previous conversion, not an arbitrary folder of the same name.
    let import: serde_json::Value =
        serde_json::from_slice(&fs::read(&state).map_err(|_| not_exported())?)
            .map_err(|_| not_exported())?;
    if !import
        .get("version")
        .is_some_and(serde_json::Value::is_string)
        || !import
            .get("pages")
            .is_some_and(serde_json::Value::is_object)
        || !import
            .get("archive_sha256")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(not_exported());
    }
    Ok(vault)
}

type Names = BTreeMap<String, OsString>;

fn names(dir: &Path, root: bool) -> Result<Names> {
    let mut names = Names::new();
    for entry in fs::read_dir(dir).map_err(|e| io_error("Не удалось прочитать папку", dir, e))?
    {
        let name = entry
            .map_err(|e| io_error("Не удалось прочитать файл", dir, e))?
            .file_name();
        let k = key(&name);
        if root && preserve(&k) {
            continue;
        }
        if name.to_str().is_none() || names.insert(k, name).is_some() {
            return Err(format!(
                "В папке есть неоднозначные имена файлов: {}",
                dir.display()
            ));
        }
    }
    Ok(names)
}

fn validate_tree(path: &Path, check: &impl Fn() -> Result<()>) -> Result<()> {
    check()?;
    if metadata(path)?.is_dir() {
        for name in names(path, false)?.into_values() {
            validate_tree(&path.join(name), check)?;
        }
    }
    Ok(())
}

fn same_tree(a: &Path, b: &Path, check: &impl Fn() -> Result<()>) -> Result<bool> {
    check()?;
    let (a_meta, b_meta) = (metadata(a)?, metadata(b)?);
    if a_meta.is_dir() && b_meta.is_dir() {
        let (a_names, b_names) = (names(a, false)?, names(b, false)?);
        if a_names != b_names {
            return Ok(false);
        }
        for name in a_names.into_values() {
            if !same_tree(&a.join(&name), &b.join(&name), check)? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if !a_meta.is_file() || !b_meta.is_file() || a_meta.len() != b_meta.len() {
        return Ok(false);
    }
    let open = |p: &Path| File::open(p).map_err(|e| io_error("Не удалось сравнить файл", p, e));
    let (mut aa, mut bb) = (open(a)?, open(b)?);
    let (mut ab, mut buf) = ([0u8; 8192], [0u8; 8192]);
    let mut rest = a_meta.len();
    while rest > 0 {
        check()?;
        let n = rest.min(ab.len() as u64) as usize;
        aa.read_exact(&mut ab[..n])
            .map_err(|e| io_error("Не удалось прочитать файл", a, e))?;
        bb.read_exact(&mut buf[..n])
            .map_err(|e| io_error("Не удалось прочитать файл", b, e))?;
        if ab[..n] != buf[..n] {
            return Ok(false);
        }
        rest -= n as u64;
    }
    Ok(true)
}

type Change = (Option<OsString>, Option<OsString>);

fn plan(vault: &Path, stage: &Path, check: &impl Fn() -> Result<()>) -> Result<Vec<Change>> {
    let (mut old, new) = (names(vault, true)?, names(stage, true)?);
    for name in old.values() {
        validate_tree(&vault.join(name), check)?;
    }
    let mut changes = vec![];
    for (k, name) in new {
        validate_tree(&stage.join(&name), check)?;
        let previous = old.remove(&k);
        if previous.as_ref() == Some(&name)
            && same_tree(&vault.join(&name), &stage.join(&name), check)?
        {
            continue;
        }
        changes.push((previous, Some(name)));
    }
    // Remove obsolete paths only after the new paths are in place.
    changes.extend(old.into_values().map(|name| (Some(name), None)));
    Ok(changes)
}

struct UpdateLock(PathBuf);

impl Drop for UpdateLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn lock(vault: &Path) -> Result<UpdateLock> {
    let identity = crate::hash(vault.to_string_lossy().to_lowercase());
    let path = vault
        .parent()
        .unwrap()
        .join(format!(".notion-update-{}.lock", &identity[..24]));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| io_error("Не удалось получить блокировку обновления", &path, e))?;
    Ok(UpdateLock(path))
}

fn apply(vault: &Path, stage: &Path, backup: &Path, changes: Vec<Change>) -> Result<()> {
    let originals = backup.join("original");
    fs::create_dir(&originals)
        .map_err(|e| io_error("Не удалось создать резервную копию", &originals, e))?;

    // Record the full plan before moving a single entry. Useful even after a power loss.
    let manifest = serde_json::json!({
        "vault": vault.to_string_lossy(),
        "changes": changes.iter().map(|(old, new)| serde_json::json!({
            "old": old.as_deref().map(OsStr::to_string_lossy),
            "new": new.as_deref().map(OsStr::to_string_lossy),
        })).collect::<Vec<_>>(),
    });
    let plan_path = backup.join("update-plan.json");
    fs::write(&plan_path, manifest.to_string())
        .map_err(|e| io_error("Не удалось записать план обновления", &plan_path, e))?;

    let mut done = Vec::<(&OsStr, bool)>::new();
    let result = (|| {
        for (old, new) in &changes {
            if let Some(name) = old {
                let src = vault.join(name);
                fs::rename(&src, originals.join(name)).map_err(|e| {
                    io_error("Не удалось сохранить прежний файл или папку", &src, e)
                })?;
                done.push((name, false));
            }
            if let Some(name) = new {
                let dest = vault.join(name);
                match fs::symlink_metadata(&dest) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    _ => {
                        return Err(format!(
                            "Путь изменился во время обновления: {}",
                            dest.display()
                        ))
                    }
                }
                fs::rename(stage.join(name), &dest).map_err(|e| {
                    io_error("Не удалось установить новый файл или папку", &dest, e)
                })?;
                done.push((name, true));
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut rollback_error = None;
        for (name, installed) in done.into_iter().rev() {
            let item = vault.join(name);
            let restored = if installed {
                fs::rename(&item, stage.join(name))
            } else {
                // In a concurrent edit, never replace a file we didn't install.
                match fs::symlink_metadata(&item) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        fs::rename(originals.join(name), &item)
                    }
                    _ => Err(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "Путь занят",
                    )),
                }
            };
            if let Err(e) = restored {
                rollback_error = Some(io_error("Не удалось восстановить путь", &item, e));
            }
        }
        return Err(match rollback_error {
            Some(e) => format!("{error}\n{e}\nРезервная папка: {}", backup.display()),
            None => format!("{error}\nПредыдущее содержимое восстановлено."),
        });
    }
    Ok(())
}

pub(crate) fn replace(
    vault: &Path,
    stage: &Path,
    check: impl Fn() -> Result<()>,
    commit_started: impl Fn(),
) -> Result<Option<PathBuf>> {
    let _lock = lock(vault)?;
    let changes = plan(vault, stage, &check)?;
    check()?;
    if changes.is_empty() {
        return Ok(None);
    }
    let backup = tempfile::Builder::new()
        .prefix("Notion-Obsidian-backup-")
        .tempdir_in(vault.parent().unwrap())
        .map_err(|e| io_error("Не удалось подготовить резервную папку", vault, e))?;
    // Keep recovery files outside the synchronized vault, even after an incomplete rollback.
    let backup = backup.keep();
    // Do not honor cancellation midway through publication: finish or roll back.
    commit_started();
    apply(vault, stage, &backup, changes)?;
    Ok(Some(backup))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rolls_back_installed_and_evacuated_entries() {
        let scratch = tempfile::tempdir().unwrap();
        let vault = scratch.path().join("vault");
        let stage = scratch.path().join("stage");
        let backup = scratch.path().join("backup");
        for dir in [&vault, &stage, &backup] {
            fs::create_dir(dir).unwrap();
        }
        fs::write(vault.join("existing.md"), "before").unwrap();
        fs::write(vault.join("missing.md"), "keep").unwrap();
        fs::write(stage.join("existing.md"), "after").unwrap();
        assert!(apply(
            &vault,
            &stage,
            &backup,
            vec![
                (Some("existing.md".into()), Some("existing.md".into())),
                (Some("missing.md".into()), Some("missing.md".into())),
            ]
        )
        .is_err());
        assert_eq!(
            fs::read_to_string(vault.join("existing.md")).unwrap(),
            "before"
        );
        assert_eq!(
            fs::read_to_string(vault.join("missing.md")).unwrap(),
            "keep"
        );
    }
}
