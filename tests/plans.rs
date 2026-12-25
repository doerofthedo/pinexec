use std::path::Path;

use pinexec::launch::{CommandLine, plan};
use pinexec::model::{Action, Pin, ScriptAdapter, ShellAdapter};

fn arguments(values: &[&str]) -> CommandLine {
    CommandLine::Arguments(values.iter().map(|v| v.to_string()).collect())
}

#[test]
fn examples_survive_a_round_trip() {
    for json in [
        include_str!("data/program.json"),
        include_str!("data/script.json"),
        include_str!("data/shell.json"),
    ] {
        let pin = Pin::from_json(json).unwrap();
        let before: serde_json::Value = serde_json::from_str(json).unwrap();
        let after: serde_json::Value = serde_json::from_str(&pin.to_json().unwrap()).unwrap();
        assert_eq!(before, after);
    }
}

#[test]
fn program_example() {
    let plan = plan(&Pin::from_json(include_str!("data/program.json")).unwrap()).unwrap();
    assert_eq!(plan.command_line, arguments(&["--profile-directory=Profile 2", "--new-window"]));
    assert_eq!(Some(&*plan.working_directory), plan.executable.parent());
    assert_eq!(plan.required_directories.len(), 1);
    assert!(!plan.new_console);
}

#[test]
fn script_example() {
    let plan = plan(&Pin::from_json(include_str!("data/script.json")).unwrap()).unwrap();
    assert_eq!(
        plan.command_line,
        arguments(&[
            "-NoProfile",
            "-NoExit",
            "-File",
            r"D:\My Tools\Build Report.ps1",
            "-Office",
            "Paris",
            "-Period",
            "Last month",
        ])
    );
    assert_eq!(plan.working_directory, Path::new(r"D:\Reports"));
    assert!(plan.new_console);
}

#[test]
fn shell_example() {
    let plan = plan(&Pin::from_json(include_str!("data/shell.json")).unwrap()).unwrap();
    assert_eq!(plan.command_line, CommandLine::Raw(r#"/d /s /k "git status --short""#.into()));
}

#[test]
fn custom_shell_and_interpreter_keep_their_order() {
    let mut pin = Pin::from_json(include_str!("data/shell.json")).unwrap();
    pin.terminal = pinexec::model::Terminal::Normal;
    pin.action = Action::Shell {
        shell: r"C:\Git\bin\bash.exe".into(),
        adapter: ShellAdapter::Custom,
        shell_arguments: vec!["-l".into(), "-c".into()],
        command: "ls | wc -l".into(),
    };
    assert_eq!(plan(&pin).unwrap().command_line, arguments(&["-l", "-c", "ls | wc -l"]));

    pin.working_directory = None;
    pin.action = Action::Script {
        interpreter: r"C:\venv\Scripts\python.exe".into(),
        adapter: ScriptAdapter::Custom,
        interpreter_arguments: vec!["-X".into(), "utf8".into()],
        script: r"D:\My Tools\job.py".into(),
        arguments: vec!["--office".into(), "Łódź".into()],
    };
    let plan = plan(&pin).unwrap();
    assert_eq!(
        plan.command_line,
        arguments(&["-X", "utf8", r"D:\My Tools\job.py", "--office", "Łódź"])
    );
    assert_eq!(plan.working_directory, Path::new(r"D:\My Tools"));
}

#[test]
fn batch_files_are_not_accepted_as_programs() {
    let mut pin = Pin::from_json(include_str!("data/program.json")).unwrap();
    pin.action = Action::Program { executable: r"C:\a.cmd".into(), arguments: vec![] };
    assert!(plan(&pin).is_err());
}
