use std::path::{Path, PathBuf};

use crate::model::{Icon, Pin, PinId, parse_colour};
use crate::platform::icon::{self, OwnedIcon};
use crate::platform::shortcut;
use crate::presets::{brave, explorer};
use crate::store::{Store, remove_if_present, write_atomically};
use crate::{Error, Result};

pub fn remove(store: &Store, id: &PinId) -> Result<()> {
    for path in find(store, id)? {
        remove_if_present(&path)?;
    }
    let _ = std::fs::remove_dir(store.start_menu_dir());
    Ok(())
}

pub fn ensure(store: &Store, pin: &Pin, launcher: &Path) -> Result<PathBuf> {
    pin.validate()?;
    let dir = store.start_menu_dir();
    std::fs::create_dir_all(dir).map_err(Error::io("Could not create the Start menu folder"))?;
    let label = file_name(&pin.name);
    let names =
        [label.clone(), format!("{label} [{}]", pin.id.short()), format!("{label} [{}]", pin.id)];
    let existing = find(store, &pin.id)?;
    let path = names
        .iter()
        .map(|name| dir.join(format!("{name}.lnk")))
        .find(|path| !path.exists() || existing.contains(path))
        .ok_or_else(|| Error::Unsupported("Another file uses the shortcut's name.".into()))?;

    refresh_icon(store, pin)?;
    let wanted = shortcut::Shortcut {
        target: launcher.to_path_buf(),
        arguments: arguments(&pin.id),
        app_user_model_id: pin.id.app_user_model_id(),
        description: pin.name.chars().take(200).collect(),
        icon: (store.icon_path(&pin.id), 0),
    };
    if !existing.contains(&path) || shortcut::read(&path).ok().as_ref() != Some(&wanted) {
        shortcut::write(&path, &wanted)?;
    }
    for old in existing.iter().filter(|old| **old != path) {
        remove_if_present(old)?;
    }
    Ok(path)
}

pub fn update(store: &Store, pin: &Pin, launcher: &Path) -> Result<()> {
    if !find(store, &pin.id)?.is_empty() {
        ensure(store, pin, launcher)?;
    }
    Ok(())
}

pub fn delete_pin(store: &Store, id: &PinId) -> Result<()> {
    remove(store, id)?;
    store.delete(id)
}

pub fn find(store: &Store, id: &PinId) -> Result<Vec<PathBuf>> {
    find_in(store.start_menu_dir(), id)
}

pub fn find_in(dir: &Path, id: &PinId) -> Result<Vec<PathBuf>> {
    let dir = match std::fs::read_dir(dir) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io("Could not list the shortcuts")(e)),
    };
    let wanted = arguments(id);
    Ok(dir
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")))
        .filter(|path| shortcut::read(path).is_ok_and(|s| s.arguments == wanted))
        .collect())
}

fn arguments(id: &PinId) -> String {
    format!("--run {id}")
}

pub fn sync(store: &Store, launcher: &Path) -> Result<()> {
    for entry in store.list()? {
        let Ok(mut pin) = entry.pin else { continue };
        if brave::adopt_profile_icon(&mut pin) && store.save(&pin).is_err() {
            continue;
        }
        let ours = |dir: &Path| {
            let mut found = find_in(dir, &pin.id).unwrap_or_default();
            found.retain(|path| shortcut::read(path).is_ok_and(|s| s.target == launcher));
            found
        };
        if !ours(store.start_menu_dir()).is_empty() {
            let _ = ensure(store, &pin, launcher);
        } else if store.icon_path(&pin.id).exists() {
            let _ = refresh_icon(store, &pin);
        }
        for unused in ours(&store.old_shortcuts_dir()) {
            let _ = remove_if_present(&unused);
        }
    }
    let _ = std::fs::remove_dir(store.old_shortcuts_dir());
    Ok(())
}

fn refresh_icon(store: &Store, pin: &Pin) -> Result<()> {
    let path = store.icon_path(&pin.id);
    let current = std::fs::read(&path).ok();
    let source = match &pin.icon {
        Icon::Badge { text, colour } => {
            let colour = parse_colour(colour)
                .ok_or_else(|| Error::InvalidRecord("the badge colour is not valid".into()))?;
            Some(icon::badge(text, colour)?)
        }
        Icon::File { path } if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ico")) => {
            std::fs::read(path).ok().filter(|content| icon::is_ico(content))
        }
        Icon::File { path } => icon::convert(path, 0),
        Icon::Executable {} => icon::convert(pin.action.host(), 0),
        Icon::Target {} => {
            icon::location(explorer::opened(pin)).and_then(|(file, i)| icon::convert(&file, i))
        }
    };
    let wanted = match (source, &current) {
        (Some(source), _) => source,
        (None, Some(_)) => return Ok(()),
        (None, None) => icon::badge(&first_letter(&pin.name), FALLBACK_COLOUR)?,
    };
    if current.as_ref() != Some(&wanted) {
        write_atomically(&path, &wanted)?;
        icon::notify_changed(&path);
    }
    Ok(())
}

pub fn display_icon(pin: &Pin, size: i32) -> Result<OwnedIcon> {
    let found = match &pin.icon {
        Icon::Badge { text, colour } => {
            parse_colour(colour).and_then(|colour| icon::badge_icon(text, colour, size).ok())
        }
        Icon::File { path } => icon::extract(path, 0, size),
        Icon::Executable {} => icon::extract(pin.action.host(), 0, size),
        Icon::Target {} => icon::location(explorer::opened(pin))
            .and_then(|(file, index)| icon::extract(&file, index, size)),
    };
    match found {
        Some(icon) => Ok(icon),
        None => icon::badge_icon(&first_letter(&pin.name), FALLBACK_COLOUR, size),
    }
}

const FALLBACK_COLOUR: [u8; 3] = [0x5F, 0x65, 0x70];

pub fn first_letter(name: &str) -> String {
    let letter = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('P');
    letter.to_uppercase().take(2).collect()
}

fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            ':' => '\u{A789}',
            c if c.is_control() || r#"<>"/\|?*"#.contains(c) => '_',
            c => c,
        })
        .take(80)
        .collect();
    clean.trim().to_owned()
}
