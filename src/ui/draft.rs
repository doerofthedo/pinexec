use std::path::{Path, PathBuf};

use crate::model::{Action, Icon, Pin, ScriptAdapter, ShellAdapter, Terminal};
use crate::presets::explorer;
use crate::{Error, Result, shortcuts};

pub trait Choice: Copy + PartialEq + 'static {
    const ALL: &'static [(Self, &'static str)];

    fn index(self) -> usize {
        Self::ALL.iter().position(|(value, _)| *value == self).unwrap_or(0)
    }

    fn from_index(index: usize) -> Self {
        Self::ALL.get(index).unwrap_or(&Self::ALL[0]).0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Program,
    Script,
    Shell,
}

impl Choice for Kind {
    const ALL: &'static [(Self, &'static str)] =
        &[(Self::Program, "Program"), (Self::Script, "Script"), (Self::Shell, "Shell command")];
}

impl Choice for ScriptAdapter {
    const ALL: &'static [(Self, &'static str)] = &[
        (Self::Powershell, "PowerShell script (.ps1)"),
        (Self::Cmd, "Batch file (.cmd, .bat)"),
        (Self::Custom, "Python or another interpreter"),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Cmd,
    WindowsPowershell,
    Powershell7,
    Custom,
}

impl Choice for Shell {
    const ALL: &'static [(Self, &'static str)] = &[
        (Self::Cmd, "Command Prompt"),
        (Self::WindowsPowershell, "Windows PowerShell"),
        (Self::Powershell7, "PowerShell 7"),
        (Self::Custom, "Another shell"),
    ];
}

impl Shell {
    fn adapter(self) -> ShellAdapter {
        match self {
            Self::Cmd => ShellAdapter::Cmd,
            Self::WindowsPowershell | Self::Powershell7 => ShellAdapter::Powershell,
            Self::Custom => ShellAdapter::Custom,
        }
    }

    pub fn default_path(self) -> Option<PathBuf> {
        let from = |variable: &str, relative: &str| {
            std::env::var_os(variable).map(|root| Path::new(&root).join(relative))
        };
        match self {
            Self::Cmd => from("SystemRoot", r"System32\cmd.exe"),
            Self::WindowsPowershell => {
                from("SystemRoot", r"System32\WindowsPowerShell\v1.0\powershell.exe")
            }
            Self::Powershell7 => from("ProgramFiles", r"PowerShell\7\pwsh.exe"),
            Self::Custom => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Executable,
    Target,
    File,
    Badge,
}

impl Choice for IconKind {
    const ALL: &'static [(Self, &'static str)] = &[
        (Self::Executable, "The program's own icon"),
        (Self::Target, "The icon shown in File Explorer"),
        (Self::File, "An icon from a file (.ico, .exe)"),
        (Self::Badge, "A letter on a coloured background"),
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub kind: Kind,
    pub program: String,
    pub script: String,
    pub script_adapter: ScriptAdapter,
    pub interpreter: String,
    pub interpreter_options: String,
    pub arguments: String,
    pub shell: Shell,
    pub shell_path: String,
    pub shell_options: String,
    pub command: String,
    pub working_directory: String,
    pub keep_open: bool,
    pub icon: IconKind,
    pub icon_file: String,
    pub badge_text: String,
    pub badge_colour: String,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: Kind::Program,
            program: String::new(),
            script: String::new(),
            script_adapter: ScriptAdapter::Powershell,
            interpreter: String::new(),
            interpreter_options: String::new(),
            arguments: String::new(),
            shell: Shell::Cmd,
            shell_path: Shell::Cmd.default_path().map(|p| text(&p)).unwrap_or_default(),
            shell_options: String::new(),
            command: String::new(),
            working_directory: String::new(),
            keep_open: false,
            icon: IconKind::Executable,
            icon_file: String::new(),
            badge_text: String::new(),
            badge_colour: "#1753A8".into(),
        }
    }
}

impl Draft {
    pub fn from_pin(pin: &Pin) -> Option<Self> {
        let mut draft = Self {
            name: pin.name.clone(),
            working_directory: pin.working_directory.as_deref().map(text).unwrap_or_default(),
            keep_open: pin.terminal == Terminal::KeepOpen,
            badge_text: shortcuts::first_letter(&pin.name),
            ..Self::default()
        };
        match &pin.icon {
            Icon::Executable {} => draft.icon = IconKind::Executable,
            Icon::Target {} => draft.icon = IconKind::Target,
            Icon::File { path } => {
                draft.icon = IconKind::File;
                draft.icon_file = text(path);
            }
            Icon::Badge { text, colour } => {
                draft.icon = IconKind::Badge;
                draft.badge_text.clone_from(text);
                draft.badge_colour.clone_from(colour);
            }
        }
        match &pin.action {
            Action::Program { executable, arguments } => {
                draft.kind = Kind::Program;
                draft.program = text(executable);
                draft.arguments = to_lines(arguments)?;
            }
            Action::Script { interpreter, adapter, interpreter_arguments, script, arguments } => {
                draft.kind = Kind::Script;
                draft.script = text(script);
                draft.script_adapter = *adapter;
                draft.interpreter = text(interpreter);
                draft.interpreter_options = to_lines(interpreter_arguments)?;
                draft.arguments = to_lines(arguments)?;
            }
            Action::Shell { shell, adapter, shell_arguments, command } => {
                draft.kind = Kind::Shell;
                draft.shell = match adapter {
                    ShellAdapter::Cmd => Shell::Cmd,
                    ShellAdapter::Custom => Shell::Custom,
                    ShellAdapter::Powershell
                        if shell.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("pwsh")) =>
                    {
                        Shell::Powershell7
                    }
                    ShellAdapter::Powershell => Shell::WindowsPowershell,
                };
                draft.shell_path = text(shell);
                draft.shell_options = to_lines(shell_arguments)?;
                draft.command.clone_from(command);
            }
        }
        draft.to_pin(Some(pin)).is_ok_and(|result| result == *pin).then_some(draft)
    }

    pub fn to_pin(&self, base: Option<&Pin>) -> Result<Pin> {
        let action = match self.kind {
            Kind::Program => Action::Program {
                executable: path("Program", &self.program)?,
                arguments: from_lines(&self.arguments),
            },
            Kind::Script => Action::Script {
                script: path("Script", &self.script)?,
                interpreter: path("Interpreter", &self.interpreter)?,
                adapter: self.script_adapter,
                interpreter_arguments: from_lines(&self.interpreter_options),
                arguments: from_lines(&self.arguments),
            },
            Kind::Shell => {
                if self.command.trim().is_empty() {
                    return Err(Error::Unsupported(
                        "Command: enter what the shell should run.".into(),
                    ));
                }
                Action::Shell {
                    shell: path("Shell program", &self.shell_path)?,
                    adapter: self.shell.adapter(),
                    shell_arguments: match self.shell {
                        Shell::Custom => from_lines(&self.shell_options),
                        _ => Vec::new(),
                    },
                    command: self.command.clone(),
                }
            }
        };
        let icon = match self.icon {
            IconKind::Executable => Icon::Executable {},
            IconKind::Target => Icon::Target {},
            IconKind::File => Icon::File { path: path("Icon file", &self.icon_file)? },
            IconKind::Badge => Icon::Badge {
                text: self.badge_text.trim().to_owned(),
                colour: self.badge_colour.trim().to_owned(),
            },
        };
        if self.name.trim().is_empty() {
            return Err(Error::Unsupported("Name: enter a name for this pin.".into()));
        }
        let mut pin = match base {
            Some(base) => Pin { name: self.name.clone(), icon, action, ..base.clone() },
            None => Pin::new(self.name.trim(), icon, action),
        };
        if let Some(base) = base {
            explorer::follow_edit(base, &mut pin)?;
        }
        pin.terminal = if self.keep_open && pin.action.supports_keep_open() {
            Terminal::KeepOpen
        } else {
            Terminal::Normal
        };
        pin.working_directory = match self.working_directory.trim() {
            "" => None,
            directory => Some(path("Start in", directory)?),
        };
        pin.validate()?;
        Ok(pin)
    }

    pub fn can_keep_open(&self) -> bool {
        match self.kind {
            Kind::Program => false,
            Kind::Script => self.script_adapter != ScriptAdapter::Custom,
            Kind::Shell => self.shell != Shell::Custom,
        }
    }

    pub fn suggest_for_script(&mut self) {
        let extension = Path::new(&self.script)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let adapter = match extension.as_str() {
            "ps1" => ScriptAdapter::Powershell,
            "cmd" | "bat" => ScriptAdapter::Cmd,
            _ => ScriptAdapter::Custom,
        };
        if adapter != self.script_adapter || self.interpreter.is_empty() {
            self.script_adapter = adapter;
            self.suggest_interpreter(&extension);
        }
    }

    pub fn suggest_interpreter(&mut self, extension: &str) {
        let existing = |shell: Shell| shell.default_path().filter(|p| p.is_file());
        let found = match self.script_adapter {
            ScriptAdapter::Powershell => {
                existing(Shell::Powershell7).or_else(|| existing(Shell::WindowsPowershell))
            }
            ScriptAdapter::Cmd => existing(Shell::Cmd),
            ScriptAdapter::Custom if extension == "py" => find_python(),
            ScriptAdapter::Custom => None,
        };
        self.interpreter = found.map(|p| text(&p)).unwrap_or_default();
    }

    pub fn suggest_shell(&mut self) {
        let is_default = Shell::ALL
            .iter()
            .filter_map(|(shell, _)| shell.default_path())
            .any(|p| text(&p).eq_ignore_ascii_case(&self.shell_path));
        if is_default || self.shell_path.is_empty() {
            self.shell_path = self.shell.default_path().map(|p| text(&p)).unwrap_or_default();
        }
    }
}

fn find_python() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute() && !dir.ends_with(r"Microsoft\WindowsApps"))
        .flat_map(|dir| [dir.join("python.exe"), dir.join("py.exe")])
        .find(|path| path.is_file())
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn path(field: &str, value: &str) -> Result<PathBuf> {
    let value = value.trim();
    let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
    let path = PathBuf::from(value);
    if value.is_empty() {
        Err(Error::Unsupported(format!("{field}: choose a file.")))
    } else if !path.is_absolute() {
        Err(Error::Unsupported(format!("{field}: enter the full path, such as C:\\Folder\\file.")))
    } else {
        Ok(path)
    }
}

const EMPTY: &str = "\"\"";

fn to_lines(arguments: &[String]) -> Option<String> {
    if arguments.iter().any(|a| a == EMPTY || a.contains(['\r', '\n'])) {
        return None;
    }
    let lines: Vec<&str> =
        arguments.iter().map(|a| if a.is_empty() { EMPTY } else { a.as_str() }).collect();
    Some(lines.join("\n"))
}

fn from_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| if line == EMPTY { String::new() } else { line.to_owned() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(json: &str) -> Pin {
        Pin::from_json(json).unwrap()
    }

    #[test]
    fn opening_and_saving_changes_nothing() {
        for json in [
            include_str!("../../tests/data/program.json"),
            include_str!("../../tests/data/script.json"),
            include_str!("../../tests/data/shell.json"),
        ] {
            let pin = example(json);
            assert_eq!(Draft::from_pin(&pin).unwrap().to_pin(Some(&pin)).unwrap(), pin);
        }
    }

    #[test]
    fn arguments_are_lines() {
        let arguments: Vec<String> =
            ["", "two words", r#"say "hi""#, " padded ", r"C:\dir\"].map(String::from).into();
        let text = to_lines(&arguments).unwrap();
        assert_eq!(from_lines(&text), arguments);
        assert_eq!(from_lines("a\n\nb\n"), ["a", "b"]);
        assert!(to_lines(&["a\nb".into()]).is_none());
        assert!(to_lines(&["\"\"".into()]).is_none());
    }

    #[test]
    fn edits_keep_the_id_and_hidden_settings() {
        let pin = example(include_str!("../../tests/data/program.json"));
        let mut draft = Draft::from_pin(&pin).unwrap();
        draft.name = "Renamed".into();
        let edited = draft.to_pin(Some(&pin)).unwrap();
        assert_eq!(edited, Pin { name: "Renamed".into(), ..pin.clone() });
        assert_ne!(draft.to_pin(None).unwrap().id, pin.id);
    }

    #[test]
    fn folder_pins_follow_their_argument() {
        let _com = crate::platform::Com::initialise().unwrap();
        let pin = explorer::to_pin(Path::new(r"Q:\")).unwrap();
        let edit = |arguments: &str| {
            let draft = Draft { arguments: arguments.into(), ..Draft::from_pin(&pin).unwrap() };
            draft.to_pin(Some(&pin))
        };
        let moved = edit(r"C:\Some folder").unwrap();
        assert_eq!(moved.required_directories, [Path::new(r"C:\Some folder")]);
        assert_eq!(explorer::folder_of(&moved), Some(r"C:\Some folder"));
        assert!(Draft::from_pin(&moved).is_some());

        let ordinary = edit("/separate").unwrap();
        assert_eq!((ordinary.required_directories.len(), ordinary.preset), (0, None));
        assert!(edit(r"C:\a,b").is_err());
    }

    #[test]
    fn problems_name_the_field() {
        let mut draft = Draft { name: "x".into(), ..Draft::default() };
        assert!(draft.to_pin(None).unwrap_err().to_string().starts_with("Program:"));
        draft.program = "notepad.exe".into();
        assert!(draft.to_pin(None).unwrap_err().to_string().contains("full path"));
        draft.program = r#""C:\My Tools\a.exe""#.into();
        let pin = draft.to_pin(None).unwrap();
        assert_eq!(pin.action.host(), Path::new(r"C:\My Tools\a.exe"));
    }

    #[test]
    fn suggestions_follow_the_script_and_shell() {
        let mut draft = Draft { script: r"C:\a.BAT".into(), ..Draft::default() };
        draft.suggest_for_script();
        assert_eq!(draft.script_adapter, ScriptAdapter::Cmd);
        assert!(draft.interpreter.to_lowercase().ends_with("cmd.exe"));
        draft.interpreter = r"D:\my\cmd.exe".into();
        draft.suggest_for_script();
        assert_eq!(draft.interpreter, r"D:\my\cmd.exe");

        draft.shell = Shell::WindowsPowershell;
        draft.suggest_shell();
        assert!(draft.shell_path.ends_with("powershell.exe"));
        draft.shell_path = r"D:\my\shell.exe".into();
        draft.shell = Shell::Cmd;
        draft.suggest_shell();
        assert_eq!(draft.shell_path, r"D:\my\shell.exe");
    }

    #[test]
    fn keep_open_is_dropped_where_unsupported() {
        let pin = example(include_str!("../../tests/data/shell.json"));
        let mut draft = Draft::from_pin(&pin).unwrap();
        draft.shell = Shell::Custom;
        assert_eq!(draft.to_pin(Some(&pin)).unwrap().terminal, Terminal::Normal);
    }
}
