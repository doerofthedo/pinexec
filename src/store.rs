use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::model::{Pin, PinId};
use crate::{Error, Result};

pub struct Store {
    root: PathBuf,
    start_menu: PathBuf,
}

pub struct Entry {
    pub id: PinId,
    pub pin: Result<Pin>,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self { start_menu: root.join("Start Menu"), root }
    }

    pub fn for_current_user() -> Result<Self> {
        Ok(Self {
            root: crate::platform::local_app_data()?.join("PinExec"),
            start_menu: crate::platform::start_menu_programs()?.join("PinExec"),
        })
    }

    pub fn pin_path(&self, id: &PinId) -> PathBuf {
        self.root.join("Pins").join(format!("{id}.json"))
    }

    pub fn icon_path(&self, id: &PinId) -> PathBuf {
        self.root.join("Icons").join(format!("{id}.ico"))
    }

    pub fn old_shortcuts_dir(&self) -> PathBuf {
        self.root.join("Shortcuts")
    }

    pub fn start_menu_dir(&self) -> &Path {
        &self.start_menu
    }

    pub fn load(&self, id: &PinId) -> Result<Pin> {
        let json = match fs::read_to_string(self.pin_path(id)) {
            Ok(json) => json,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::PinNotFound(id.to_string()));
            }
            Err(e) => return Err(Error::io("Could not read the saved pin")(e)),
        };
        let pin = Pin::from_json(json.trim_start_matches('\u{feff}'))?;
        if pin.id != *id {
            return Err(Error::InvalidRecord("its ID does not match its file name".into()));
        }
        Ok(pin)
    }

    pub fn save(&self, pin: &Pin) -> Result<()> {
        write_atomically(&self.pin_path(&pin.id), pin.to_json()?.as_bytes())
    }

    pub fn list(&self) -> Result<Vec<Entry>> {
        let dir = match fs::read_dir(self.root.join("Pins")) {
            Ok(dir) => dir,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::io("Could not list the saved pins")(e)),
        };
        let mut entries = Vec::new();
        for file in dir {
            let path = file.map_err(Error::io("Could not list the saved pins"))?.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let Ok(id) = PinId::parse(id) else { continue };
            entries.push(Entry { pin: self.load(&id), id });
        }
        entries.sort_by_cached_key(|e| {
            let name = e.pin.as_ref().map(|p| p.name.to_lowercase()).unwrap_or_default();
            (name, e.id.to_string())
        });
        Ok(entries)
    }

    pub fn delete(&self, id: &PinId) -> Result<()> {
        remove_if_present(&self.icon_path(id))?;
        remove_if_present(&self.pin_path(id))
    }
}

pub fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(Error::io(format!("Could not delete {}", path.display()))(e))
        }
        _ => Ok(()),
    }
}

pub fn write_atomically(path: &Path, content: &[u8]) -> Result<()> {
    let temporary = path.with_extension(format!("{}.tmp", PinId::generate().short()));
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = fs::File::create_new(&temporary)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&temporary);
        Error::io(format!("Could not save {}", path.display()))(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Pin {
        Pin::from_json(include_str!("../tests/data/shell.json")).unwrap()
    }

    #[test]
    fn saving_replaces_the_record_and_leaves_no_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let mut pin = sample();
        store.save(&pin).unwrap();
        pin.name = "Renamed · Łódź".into();
        store.save(&pin).unwrap();
        assert_eq!(store.load(&pin.id).unwrap(), pin);
        assert_eq!(fs::read_dir(dir.path().join("Pins")).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_save_preserves_the_previous_record() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let pin = sample();
        store.save(&pin).unwrap();
        let invalid = Pin { name: String::new(), ..pin.clone() };
        assert!(store.save(&invalid).is_err());
        assert_eq!(store.load(&pin.id).unwrap(), pin);
    }

    #[test]
    fn a_corrupt_record_does_not_hide_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let good = sample();
        let bad = good.duplicate();
        store.save(&good).unwrap();
        fs::write(store.pin_path(&bad.id), "{ not json").unwrap();
        let entries = store.list().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries.iter().filter(|e| e.pin.is_ok()).count(), 1);
        assert!(store.load(&good.id).is_ok());
    }

    #[test]
    fn a_copied_file_with_the_wrong_id_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let pin = sample();
        store.save(&pin).unwrap();
        let other = PinId::generate();
        fs::copy(store.pin_path(&pin.id), store.pin_path(&other)).unwrap();
        assert!(matches!(store.load(&other), Err(Error::InvalidRecord(_))));
    }

    #[test]
    fn a_deleted_pin_is_reported_as_missing() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let pin = sample();
        store.save(&pin).unwrap();
        store.delete(&pin.id).unwrap();
        assert!(matches!(store.load(&pin.id), Err(Error::PinNotFound(_))));
    }
}
