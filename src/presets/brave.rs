use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::model::{Action, Icon, Pin};
use crate::shortcuts::first_letter;
use crate::{Error, Result};

const COLOURS: [&str; 6] = ["#1753A8", "#14705E", "#A83217", "#6B2FA0", "#8A5A00", "#A01F5C"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub directory: String,
    pub name: String,
}

#[derive(Debug)]
pub struct Installation {
    pub executable: PathBuf,
    pub user_data: PathBuf,
}

pub fn detect() -> Result<Option<Installation>> {
    const RELATIVE: &str = r"BraveSoftware\Brave-Browser\Application\brave.exe";
    let local = crate::platform::local_app_data()?;
    let mut roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    roots.push(local.clone());
    Ok(roots.into_iter().map(|root| root.join(RELATIVE)).find(|exe| exe.is_file()).map(
        |executable| Installation {
            executable,
            user_data: local.join(r"BraveSoftware\Brave-Browser\User Data"),
        },
    ))
}

pub fn profiles(user_data: &Path) -> Result<Vec<Profile>> {
    let state = std::fs::read_to_string(user_data.join("Local State"))
        .map_err(Error::io("Could not read Brave's profile list"))?;
    let mut profiles = parse_local_state(&state)?;
    profiles.retain(|p| user_data.join(&p.directory).is_dir());
    Ok(profiles)
}

pub fn parse_local_state(json: &str) -> Result<Vec<Profile>> {
    let unreadable = || Error::Unsupported("Brave's profile list has an unknown format.".into());
    let state: Value = serde_json::from_str(json).map_err(|_| unreadable())?;
    let cache =
        state.pointer("/profile/info_cache").and_then(Value::as_object).ok_or_else(unreadable)?;
    let mut profiles: Vec<Profile> = cache
        .iter()
        .filter(|(directory, info)| {
            is_regular(directory) && info.get("is_ephemeral") != Some(&Value::Bool(true))
        })
        .map(|(directory, info)| Profile {
            directory: directory.clone(),
            name: info
                .get("name")
                .and_then(Value::as_str)
                .map(|n| n.replace(char::is_control, " "))
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| directory.clone()),
        })
        .collect();
    profiles.sort_by(|a, b| a.directory.cmp(&b.directory));
    Ok(profiles)
}

fn is_regular(directory: &str) -> bool {
    directory == "Default"
        || directory
            .strip_prefix("Profile ")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn profile_icon(user_data: &Path, directory: &str) -> Option<PathBuf> {
    let path = user_data.join(directory).join("Google Profile.ico");
    path.is_file().then_some(path)
}

pub fn adopt_profile_icon(pin: &mut Pin) -> bool {
    let Some(directory) = profile_of(pin) else { return false };
    let generated = matches!(&pin.icon, Icon::Badge { colour, .. } if COLOURS.contains(&&**colour));
    let unmarked = pin.preset.as_ref().is_some_and(|p| p.get("profileIcon").is_none());
    let Some(icon) = pin
        .required_directories
        .iter()
        .find(|path| path.ends_with(directory))
        .and_then(|path| profile_icon(path.parent()?, directory))
    else {
        return false;
    };
    if !generated || !unmarked {
        return false;
    }
    pin.icon = Icon::File { path: icon };
    if let Some(preset) = &mut pin.preset {
        preset["profileIcon"] = json!(true);
    }
    true
}

pub fn still_matches(before: &Pin, after: &Pin) -> bool {
    let Some(directory) = profile_of(before) else { return true };
    let Action::Program { executable, arguments } = &after.action else { return false };
    executable == before.action.host()
        && arguments.iter().filter(|a| a.starts_with("--profile-directory")).collect::<Vec<_>>()
            == [&format!("--profile-directory={directory}")]
}

pub fn to_pin(brave: &Installation, profile: &Profile, index: usize) -> Pin {
    let icon = profile_icon(&brave.user_data, &profile.directory);
    let has_icon = icon.is_some();
    let mut pin = Pin::new(
        format!("Brave · {}", profile.name),
        icon.map_or_else(
            || Icon::Badge {
                text: first_letter(&profile.name),
                colour: COLOURS[index % COLOURS.len()].into(),
            },
            |path| Icon::File { path },
        ),
        Action::Program {
            executable: brave.executable.clone(),
            arguments: vec![
                format!("--profile-directory={}", profile.directory),
                "--new-window".into(),
            ],
        },
    );
    pin.required_directories = vec![brave.user_data.join(&profile.directory)];
    pin.preset = Some(json!({ "type": "brave", "directory": profile.directory }));
    if has_icon {
        pin.preset.as_mut().expect("set above")["profileIcon"] = json!(true);
    }
    pin
}

pub fn profile_of(pin: &Pin) -> Option<&str> {
    let preset = pin.preset.as_ref()?;
    (preset.get("type")?.as_str()? == "brave").then_some(preset.get("directory")?.as_str()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = r#"{"profile":{"info_cache":{
        "Profile 2":{"name":"Work"},
        "Default":{"name":"Personal"},
        "Profile 3":{"name":"Temporary","is_ephemeral":true},
        "Profile 4":{"name":"Missing"},
        "Guest Profile":{"name":"Guest"},
        "System Profile":{"name":"System"},
        "..\\Profile 5":{"name":"Traversal"}}}}"#;

    #[test]
    fn lists_regular_existing_profiles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Local State"), STATE).unwrap();
        for name in ["Default", "Profile 2", "Profile 3", "Guest Profile"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        let found = profiles(dir.path()).unwrap();
        let found: Vec<_> = found.iter().map(|p| (&*p.directory, &*p.name)).collect();
        assert_eq!(found, [("Default", "Personal"), ("Profile 2", "Work")]);
    }

    #[test]
    fn unknown_metadata_is_an_error() {
        assert!(parse_local_state("{}").is_err());
        assert!(parse_local_state("nonsense").is_err());
    }

    #[test]
    fn profile_icons_replace_generated_badges_once() {
        let dir = tempfile::tempdir().unwrap();
        let brave =
            Installation { executable: r"C:\Brave\brave.exe".into(), user_data: dir.path().into() };
        let profile = Profile { directory: "Default".into(), name: "Me".into() };
        let mut pin = to_pin(&brave, &profile, 0);
        assert!(!adopt_profile_icon(&mut pin), "Brave has no icon yet");

        let icon = dir.path().join(r"Default\Google Profile.ico");
        std::fs::create_dir(dir.path().join("Default")).unwrap();
        std::fs::write(&icon, "").unwrap();
        let badge = pin.icon.clone();
        assert!(adopt_profile_icon(&mut pin));
        assert_eq!(pin.icon, Icon::File { path: icon.clone() });
        assert_eq!(to_pin(&brave, &profile, 0).icon, pin.icon);

        pin.icon = badge;
        assert!(!adopt_profile_icon(&mut pin));
    }

    #[test]
    fn detects_edits_that_leave_the_profile() {
        let brave =
            Installation { executable: r"C:\Brave\brave.exe".into(), user_data: r"C:\Data".into() };
        let before = to_pin(&brave, &Profile { directory: "Default".into(), name: "Me".into() }, 0);
        let with = |arguments: &[&str]| {
            let mut pin = before.clone();
            pin.action = Action::Program {
                executable: brave.executable.clone(),
                arguments: arguments.iter().map(|a| a.to_string()).collect(),
            };
            pin
        };
        assert!(still_matches(&before, &with(&["--profile-directory=Default", "--incognito"])));
        assert!(!still_matches(&before, &with(&["--profile-directory=Profile 2"])));
        assert!(!still_matches(&before, &with(&[])));
    }

    #[test]
    fn pins_name_the_profile_explicitly_and_require_it() {
        let brave =
            Installation { executable: r"C:\Brave\brave.exe".into(), user_data: r"C:\Data".into() };
        for directory in ["Default", "Profile 2"] {
            let profile = Profile { directory: directory.into(), name: "Žanis".into() };
            let pin = to_pin(&brave, &profile, 0);
            pin.validate().unwrap();
            let Action::Program { arguments, .. } = &pin.action else { panic!() };
            assert_eq!(arguments[0], format!("--profile-directory={directory}"));
            assert_eq!(pin.required_directories, [Path::new(r"C:\Data").join(directory)]);
            assert_eq!(profile_of(&pin), Some(directory));
        }
    }
}
