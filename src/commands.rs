use std::path::Path;

use serde_json::{Value, json};

use crate::model::{Action, Pin, PinId, RECORD_VERSION};
use crate::platform::Com;
use crate::presets::{brave, explorer};
use crate::store::Store;
use crate::{Error, Result, launch, shortcuts};

pub fn list(store: &Store) -> Result<String> {
    let pins: Vec<Pin> = store.list()?.into_iter().filter_map(|entry| entry.pin.ok()).collect();
    serde_json::to_string_pretty(&pins).map_err(|e| Error::InvalidRecord(e.to_string()))
}

pub fn save(store: &Store, launcher: &Path, json: &str) -> Result<String> {
    let mut value: Value = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|e| Error::InvalidRecord(e.to_string()))?;
    if let Some(record) = value.as_object_mut() {
        record.entry("version").or_insert(json!(RECORD_VERSION));
        record.entry("id").or_insert_with(|| json!(PinId::generate().as_str()));
    }
    write(store, launcher, &Pin::from_json(&value.to_string())?)
}

pub fn add_argument(store: &Store, launcher: &Path, pin: &str, argument: &str) -> Result<String> {
    edit_arguments(store, launcher, pin, |arguments| {
        if !arguments.iter().any(|a| a == argument) {
            arguments.push(argument.to_owned());
        }
        Ok(())
    })
}

pub fn remove_argument(
    store: &Store,
    launcher: &Path,
    pin: &str,
    argument: &str,
) -> Result<String> {
    edit_arguments(store, launcher, pin, |arguments| {
        let before = arguments.len();
        arguments.retain(|a| a != argument);
        if arguments.len() == before {
            return Err(Error::Unsupported("The pin does not have this argument.".into()));
        }
        Ok(())
    })
}

fn edit_arguments(
    store: &Store,
    launcher: &Path,
    pin: &str,
    edit: impl FnOnce(&mut Vec<String>) -> Result<()>,
) -> Result<String> {
    let before = find(store, pin)?;
    let mut after = before.clone();
    match &mut after.action {
        Action::Program { arguments, .. } | Action::Script { arguments, .. } => edit(arguments)?,
        Action::Shell { .. } => {
            return Err(Error::Unsupported(
                "A shell command has no separate arguments. Change its command instead.".into(),
            ));
        }
    }
    explorer::follow_edit(&before, &mut after)?;
    if !brave::still_matches(&before, &after) {
        after.preset = None;
        after.required_directories.clear();
    }
    write(store, launcher, &after)
}

fn find(store: &Store, wanted: &str) -> Result<Pin> {
    if let Ok(id) = PinId::parse(wanted) {
        return store.load(&id);
    }
    let mut found = store
        .list()?
        .into_iter()
        .filter_map(|entry| entry.pin.ok())
        .filter(|pin| pin.name.to_lowercase() == wanted.to_lowercase());
    match (found.next(), found.next()) {
        (Some(pin), None) => Ok(pin),
        (None, _) => Err(Error::Unsupported(format!("There is no pin called “{wanted}”."))),
        _ => Err(Error::Unsupported(format!("Several pins are called “{wanted}”. Use the ID."))),
    }
}

fn write(store: &Store, launcher: &Path, pin: &Pin) -> Result<String> {
    launch::plan(pin)?;
    store.save(pin)?;
    let _com = Com::initialise()?;
    shortcuts::update(store, pin, launcher)?;
    pin.to_json()
}
