mod cmd;

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use crate::model::{Action, Pin, ScriptAdapter, ShellAdapter, Terminal};
use crate::platform::elevate;
use crate::{Error, Result};

const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const ELEVATION_REQUIRED: i32 = 740;

#[derive(Debug)]
pub enum Launched {
    Process(Child),
    Elevated,
    Declined,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandLine {
    Arguments(Vec<String>),
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub executable: PathBuf,
    pub command_line: CommandLine,
    pub working_directory: PathBuf,
    pub new_console: bool,
    pub script: Option<PathBuf>,
    pub required_directories: Vec<PathBuf>,
}

impl LaunchPlan {
    pub fn display(&self) -> String {
        let quote = |text: &str| {
            if text.is_empty() || text.contains(char::is_whitespace) {
                format!("\"{text}\"")
            } else {
                text.to_owned()
            }
        };
        let mut line = quote(&self.executable.to_string_lossy());
        match &self.command_line {
            CommandLine::Arguments(arguments) => {
                for argument in arguments {
                    line.push(' ');
                    line.push_str(&quote(argument));
                }
            }
            CommandLine::Raw(text) => {
                line.push(' ');
                line.push_str(text);
            }
        }
        line
    }
}

pub fn plan(pin: &Pin) -> Result<LaunchPlan> {
    pin.validate()?;
    let keep_open = pin.terminal == Terminal::KeepOpen;
    let mut script_path = None;

    let command_line = match &pin.action {
        Action::Program { executable, arguments } => {
            if cmd::is_batch_file(executable) {
                return Err(Error::Unsupported(
                    "Batch files need the Script action type, because Command Prompt has its own \
                     quoting rules."
                        .into(),
                ));
            }
            CommandLine::Arguments(arguments.clone())
        }
        Action::Script { adapter, interpreter_arguments, script, arguments, .. } => {
            script_path = Some(script.clone());
            let script_text = path_text(script)?;
            match adapter {
                ScriptAdapter::Cmd => CommandLine::Raw(cmd::batch_command_line(
                    interpreter_arguments,
                    script,
                    script_text,
                    arguments,
                    keep_open,
                )?),
                ScriptAdapter::Powershell => {
                    let mut line = interpreter_arguments.clone();
                    if keep_open {
                        line.push("-NoExit".into());
                    }
                    line.extend(["-File".into(), script_text.into()]);
                    line.extend_from_slice(arguments);
                    CommandLine::Arguments(line)
                }
                ScriptAdapter::Custom => {
                    let mut line = interpreter_arguments.clone();
                    line.push(script_text.into());
                    line.extend_from_slice(arguments);
                    CommandLine::Arguments(line)
                }
            }
        }
        Action::Shell { adapter, shell_arguments, command, .. } => match adapter {
            ShellAdapter::Cmd => CommandLine::Raw(cmd::shell_command_line(command, keep_open)?),
            ShellAdapter::Powershell => {
                let mut line = Vec::new();
                if keep_open {
                    line.push("-NoExit".into());
                }
                line.extend(["-Command".into(), command.clone()]);
                CommandLine::Arguments(line)
            }
            ShellAdapter::Custom => {
                let mut line = shell_arguments.clone();
                line.push(command.clone());
                CommandLine::Arguments(line)
            }
        },
    };

    let working_directory = match &pin.working_directory {
        Some(dir) => dir.clone(),
        None => default_directory(&pin.action)?,
    };
    if matches!(command_line, CommandLine::Raw(_)) && working_directory.starts_with(r"\\") {
        return Err(Error::Unsupported(
            "Command Prompt cannot start in a network folder. Choose a folder on a drive letter."
                .into(),
        ));
    }

    Ok(LaunchPlan {
        executable: pin.action.host().to_path_buf(),
        command_line,
        working_directory,
        new_console: !matches!(pin.action, Action::Program { .. }),
        script: script_path,
        required_directories: pin.required_directories.clone(),
    })
}

fn default_directory(action: &Action) -> Result<PathBuf> {
    match action {
        Action::Shell { .. } => std::env::home_dir()
            .ok_or_else(|| Error::Unsupported("The user's home folder is unknown.".into())),
        _ => Ok(action.target().parent().unwrap_or(Path::new(r"C:\")).to_path_buf()),
    }
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| Error::InvalidRecord("a path contains invalid Unicode".into()))
}

pub fn check(plan: &LaunchPlan) -> Result<()> {
    let missing = |what, path: &Path| Err(Error::Missing { what, path: path.to_path_buf() });
    if !plan.executable.is_file() {
        return missing("program or interpreter", &plan.executable);
    }
    if let Some(script) = plan.script.as_ref().filter(|s| !s.is_file()) {
        return missing("script", script);
    }
    if !plan.working_directory.is_dir() {
        return missing("working folder", &plan.working_directory);
    }
    if let Some(dir) = plan.required_directories.iter().find(|d| !d.is_dir()) {
        return missing("required folder", dir);
    }
    Ok(())
}

pub fn execute(plan: &LaunchPlan) -> Result<Launched> {
    check(plan)?;
    let mut command = Command::new(&plan.executable);
    match &plan.command_line {
        CommandLine::Arguments(arguments) => command.args(arguments),
        CommandLine::Raw(text) => command.raw_arg(text),
    };
    command.current_dir(&plan.working_directory);
    if plan.new_console {
        command.creation_flags(CREATE_NEW_CONSOLE);
    }
    match command.spawn() {
        Ok(child) => Ok(Launched::Process(child)),
        Err(e) if e.raw_os_error() == Some(ELEVATION_REQUIRED) => {
            let arguments = match &plan.command_line {
                CommandLine::Arguments(arguments) => &elevate::join(arguments),
                CommandLine::Raw(text) => text,
            };
            let started = elevate::start(&plan.executable, arguments, &plan.working_directory)?;
            Ok(if started { Launched::Elevated } else { Launched::Declined })
        }
        Err(e) => Err(Error::io("Windows could not start the program")(e)),
    }
}

pub fn launch(pin: &Pin) -> Result<Launched> {
    execute(&plan(pin)?)
}
