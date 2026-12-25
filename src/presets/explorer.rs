use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::model::{Action, Icon, Pin};
use crate::platform::display_name;
use crate::{Error, Result};

pub fn to_pin(folder: &Path) -> Result<Pin> {
    let explorer = std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("explorer.exe"))
        .ok_or_else(|| Error::Unsupported("The Windows folder is unknown.".into()))?;
    let path = folder
        .to_str()
        .ok_or_else(|| Error::Unsupported("The folder's name cannot be saved.".into()))?;
    check_commas(path)?;
    let name = display_name(folder).unwrap_or_else(|| match folder.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.trim_end_matches('\\').to_owned(),
    });
    let mut pin = Pin::new(
        name,
        Icon::Target {},
        Action::Program { executable: explorer, arguments: vec![path.to_owned()] },
    );
    pin.required_directories = vec![folder.to_path_buf()];
    pin.preset = Some(json!({ "type": "explorer", "folder": path }));
    Ok(pin)
}

fn check_commas(path: &str) -> Result<()> {
    if path.contains(',') && !path.contains(' ') {
        return Err(Error::Unsupported(
            "File Explorer cannot open this folder from a shortcut, because its path contains a \
             comma."
                .into(),
        ));
    }
    Ok(())
}

pub fn follow_edit(before: &Pin, after: &mut Pin) -> Result<()> {
    let is_ours = |preset: &Value| preset.get("type").is_some_and(|kind| kind == "explorer");
    if !before.preset.as_ref().is_some_and(is_ours) || before.action == after.action {
        return Ok(());
    }
    after.preset = None;
    after.required_directories.clear();
    let folder = opened(after);
    if folder != after.action.target() && !folder.is_file() {
        let path = folder.to_string_lossy().into_owned();
        check_commas(&path)?;
        after.required_directories = vec![folder.to_path_buf()];
        after.preset = Some(json!({ "type": "explorer", "folder": path }));
    }
    Ok(())
}

pub fn opened(pin: &Pin) -> &Path {
    if let Action::Program { executable, arguments } = &pin.action
        && executable.file_name().is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"))
        && let [folder] = arguments.as_slice()
        && Path::new(folder).is_absolute()
    {
        return Path::new(folder);
    }
    pin.action.target()
}

pub fn folder_of(pin: &Pin) -> Option<&str> {
    let preset = pin.preset.as_ref()?;
    let folder = preset.get("folder")?.as_str()?;
    let Action::Program { arguments, .. } = &pin.action else { return None };
    (preset.get("type")?.as_str()? == "explorer" && *arguments == [folder]).then_some(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drives_and_folders_become_program_pins() {
        let _com = crate::platform::Com::initialise().unwrap();
        let drive = std::env::var("SystemDrive").unwrap();
        let root = format!(r"{drive}\");
        for (path, name) in [(&*root, &*format!("({drive})")), (r"C:\My Files\łódź", "łódź")]
        {
            let pin = to_pin(Path::new(path)).unwrap();
            pin.validate().unwrap();
            assert!(pin.name.ends_with(name), "{}", pin.name);
            assert_eq!(opened(&pin), Path::new(path));
            assert!(
                matches!(&pin.action, Action::Program { arguments, .. } if *arguments == [path])
            );
            assert_eq!(pin.required_directories, [Path::new(path)]);
            assert_eq!(folder_of(&pin), Some(path));
        }
    }

    #[test]
    fn paths_explorer_would_split_are_refused() {
        assert!(to_pin(Path::new(r"C:\a,b")).is_err());
        assert!(to_pin(Path::new(r"C:\a, b")).is_ok());
    }
}
