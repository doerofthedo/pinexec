use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

pub const RECORD_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PinId(String);

impl PinId {
    pub fn generate() -> Self {
        Self(uuid::Uuid::new_v4().simple().to_string())
    }

    pub fn parse(text: &str) -> Result<Self> {
        let valid =
            text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if valid { Ok(Self(text.to_owned())) } else { Err(Error::InvalidId) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn short(&self) -> &str {
        &self.0[..8]
    }

    pub fn app_user_model_id(&self) -> String {
        format!("PinExec.Pin.{}", self.0)
    }
}

impl fmt::Display for PinId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for PinId {
    type Error = Error;
    fn try_from(text: String) -> Result<Self> {
        Self::parse(&text)
    }
}

impl From<PinId> for String {
    fn from(id: PinId) -> Self {
        id.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pin {
    pub version: u32,
    pub id: PinId,
    pub name: String,
    pub icon: Icon,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_directory: Option<PathBuf>,
    pub terminal: Terminal,
    pub action: Action,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_directories: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Icon {
    Executable {},
    Target {},
    File { path: PathBuf },
    Badge { text: String, colour: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Terminal {
    Normal,
    KeepOpen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    Program {
        executable: PathBuf,
        arguments: Vec<String>,
    },
    Script {
        interpreter: PathBuf,
        adapter: ScriptAdapter,
        #[serde(default)]
        interpreter_arguments: Vec<String>,
        script: PathBuf,
        arguments: Vec<String>,
    },
    Shell {
        shell: PathBuf,
        adapter: ShellAdapter,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shell_arguments: Vec<String>,
        command: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScriptAdapter {
    Powershell,
    Cmd,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShellAdapter {
    Cmd,
    Powershell,
    Custom,
}

impl Action {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Program { .. } => "Program",
            Self::Script { .. } => "Script",
            Self::Shell { .. } => "Shell command",
        }
    }

    pub fn host(&self) -> &Path {
        match self {
            Self::Program { executable, .. } => executable,
            Self::Script { interpreter, .. } => interpreter,
            Self::Shell { shell, .. } => shell,
        }
    }

    pub fn target(&self) -> &Path {
        match self {
            Self::Script { script, .. } => script,
            _ => self.host(),
        }
    }

    pub fn supports_keep_open(&self) -> bool {
        matches!(
            self,
            Self::Script { adapter: ScriptAdapter::Powershell | ScriptAdapter::Cmd, .. }
                | Self::Shell { adapter: ShellAdapter::Powershell | ShellAdapter::Cmd, .. }
        )
    }
}

impl Pin {
    pub fn new(name: impl Into<String>, icon: Icon, action: Action) -> Self {
        Self {
            version: RECORD_VERSION,
            id: PinId::generate(),
            name: name.into(),
            icon,
            working_directory: None,
            terminal: Terminal::Normal,
            action,
            required_directories: Vec::new(),
            preset: None,
        }
    }

    pub fn duplicate(&self) -> Self {
        Self { id: PinId::generate(), ..self.clone() }
    }

    pub fn from_json(json: &str) -> Result<Self> {
        let invalid = |e: serde_json::Error| Error::InvalidRecord(e.to_string());
        let value: serde_json::Value = serde_json::from_str(json).map_err(invalid)?;
        match value.get("version").and_then(serde_json::Value::as_u64) {
            Some(v) if v == u64::from(RECORD_VERSION) => {}
            Some(v) => return Err(Error::UnsupportedVersion(v)),
            None => return Err(Error::InvalidRecord("`version` is missing".into())),
        }
        let pin: Self = serde_json::from_value(value).map_err(invalid)?;
        pin.validate()?;
        Ok(pin)
    }

    pub fn to_json(&self) -> Result<String> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|e| Error::InvalidRecord(e.to_string()))
    }

    pub fn validate(&self) -> Result<()> {
        let fail = |why: &str| Err(Error::InvalidRecord(why.to_owned()));

        if self.version != RECORD_VERSION {
            return Err(Error::UnsupportedVersion(self.version.into()));
        }
        if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            return fail("the name is empty or contains control characters");
        }
        match &self.icon {
            Icon::Badge { text, colour } => {
                if !(1..=2).contains(&text.chars().count()) || text.trim().is_empty() {
                    return fail("badge text must be one or two characters");
                }
                if parse_colour(colour).is_none() {
                    return fail("the badge colour must look like #1753A8");
                }
            }
            Icon::File { path } => absolute("icon", path)?,
            Icon::Executable {} | Icon::Target {} => {}
        }
        if let Some(dir) = &self.working_directory {
            absolute("working directory", dir)?;
        }
        for dir in &self.required_directories {
            absolute("required directory", dir)?;
        }
        absolute("executable", self.action.host())?;
        absolute("target", self.action.target())?;

        let strings: Vec<&String> = match &self.action {
            Action::Program { arguments, .. } => arguments.iter().collect(),
            Action::Script { interpreter_arguments, arguments, .. } => {
                interpreter_arguments.iter().chain(arguments).collect()
            }
            Action::Shell { adapter, shell_arguments, command, .. } => {
                if command.trim().is_empty() {
                    return fail("the command is empty");
                }
                if *adapter != ShellAdapter::Custom && !shell_arguments.is_empty() {
                    return fail("`shellArguments` applies only to a custom shell");
                }
                shell_arguments.iter().chain([command]).collect()
            }
        };
        if strings.iter().any(|s| s.contains('\0')) {
            return fail("an argument contains a null character");
        }
        if self.terminal == Terminal::KeepOpen && !self.action.supports_keep_open() {
            return fail("Keep open is available only for Command Prompt and PowerShell");
        }
        Ok(())
    }
}

fn absolute(what: &str, path: &Path) -> Result<()> {
    if path.is_absolute() && !path.as_os_str().to_string_lossy().contains(['\0', '"']) {
        Ok(())
    } else {
        Err(Error::InvalidRecord(format!("the {what} must be an absolute path")))
    }
}

pub fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_accept_only_the_simple_lowercase_form() {
        let id = PinId::generate();
        assert_eq!(PinId::parse(id.as_str()).unwrap(), id);
        for bad in [
            "",
            "EF64C26BA75943CAB162B48F91CAD094",
            "ef64c26b-a759-43ca-b162-b48f91cad094",
            "{ef64c26ba75943cab162b48f91cad094}",
            "ef64c26ba75943cab162b48f91cad09",
            "..\\..\\..\\..\\..\\..\\..\\..\\..\\..\\aa",
        ] {
            assert!(PinId::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn newer_versions_are_reported_as_such() {
        let json = r#"{"version": 2, "somethingNew": true}"#;
        assert!(matches!(Pin::from_json(json), Err(Error::UnsupportedVersion(2))));
    }

    #[test]
    fn misspelt_fields_are_rejected() {
        let json = include_str!("../tests/data/program.json").replace("arguments", "argments");
        assert!(matches!(Pin::from_json(&json), Err(Error::InvalidRecord(_))));
    }

    #[test]
    fn unknown_presets_do_not_block_a_launch() {
        let json = include_str!("../tests/data/program.json").replace("\"brave\"", "\"future\"");
        assert!(Pin::from_json(&json).is_ok());
    }

    #[test]
    fn keep_open_requires_a_supporting_shell() {
        let json = include_str!("../tests/data/program.json").replace("normal", "keepOpen");
        assert!(Pin::from_json(&json).is_err());
    }

    #[test]
    fn duplicates_differ_only_by_id() {
        let pin = Pin::from_json(include_str!("../tests/data/script.json")).unwrap();
        let copy = pin.duplicate();
        assert_ne!(copy.id, pin.id);
        assert_eq!(Pin { id: pin.id.clone(), ..copy }, pin);
    }
}
