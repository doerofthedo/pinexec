use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pinexec::Error;
use pinexec::launch::{Launched, launch};
use pinexec::model::{Action, Icon, Pin, ScriptAdapter, ShellAdapter};
use pinexec::platform::elevate;

const FIXTURE: &str = env!("CARGO_BIN_EXE_pinexec-fixture");
const TRICKY: [&str; 9] = [
    "",
    "Łódź",
    r#"say "hi""#,
    "two words",
    "a&b|c",
    r"C:\ends with\",
    r#"\"mixed\\""#,
    "%PATH%",
    "^caret!",
];

fn system32(name: &str) -> PathBuf {
    Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32").join(name)
}

fn powershell() -> PathBuf {
    system32(r"WindowsPowerShell\v1.0\powershell.exe")
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| v.to_string()).collect()
}

fn pin(action: Action, directory: &Path) -> Pin {
    let mut pin = Pin::new("Test", Icon::Executable {}, action);
    pin.working_directory = Some(directory.to_path_buf());
    pin
}

fn run(pin: &Pin) -> std::process::Child {
    match launch(pin).unwrap() {
        Launched::Process(child) => child,
        other => panic!("{other:?}"),
    }
}

fn received(pin: &Pin) -> Vec<String> {
    let directory = pin.working_directory.as_ref().unwrap();
    assert!(run(pin).wait().unwrap().success());
    let report = fs::read_to_string(directory.join("fixture-output.json")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["directory"].as_str().unwrap(), directory.to_str().unwrap());
    serde_json::from_value(report["arguments"].clone()).unwrap()
}

#[test]
fn programs_receive_exact_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let action = Action::Program { executable: FIXTURE.into(), arguments: strings(&TRICKY) };
    assert_eq!(received(&pin(action, dir.path())), TRICKY);
}

#[test]
fn the_shell_passes_exact_arguments_too() {
    let dir = tempfile::tempdir().unwrap();
    let arguments = elevate::join(&strings(&TRICKY));
    assert!(elevate::start(FIXTURE.as_ref(), &arguments, dir.path()).unwrap());
    let end = Instant::now() + Duration::from_secs(10);
    let report: serde_json::Value = loop {
        let text = fs::read_to_string(dir.path().join("fixture-output.json")).unwrap_or_default();
        if let Ok(report) = serde_json::from_str(&text) {
            break report;
        }
        assert!(Instant::now() < end, "the fixture did not report");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(report["arguments"], serde_json::json!(TRICKY));
    assert_eq!(report["directory"].as_str().unwrap(), dir.path().to_str().unwrap());
}

#[test]
fn duplicates_run_in_their_own_directories() {
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let action = Action::Program { executable: FIXTURE.into(), arguments: strings(&["x"]) };
    let original = pin(action, first.path());
    let mut copy = original.duplicate();
    copy.working_directory = Some(second.path().to_path_buf());
    assert_eq!(received(&original), ["x"]);
    assert_eq!(received(&copy), ["x"]);
}

#[test]
fn batch_files_in_paths_with_spaces_receive_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("My Tools & more");
    fs::create_dir(&folder).unwrap();
    let script = folder.join("run it.cmd");
    fs::write(&script, format!("@\"{FIXTURE}\" %*\r\n")).unwrap();
    let values = ["plain", "two words", "", "a&b|c", "^caret!", "Łódź"];
    let action = Action::Script {
        interpreter: system32("cmd.exe"),
        adapter: ScriptAdapter::Cmd,
        interpreter_arguments: vec![],
        script,
        arguments: strings(&values),
    };
    assert_eq!(received(&pin(action, dir.path())), values);
}

#[test]
fn powershell_scripts_receive_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("my script.ps1");
    fs::write(&script, "[IO.File]::WriteAllLines(\"$PWD\\out.txt\", [string[]]$args)\r\n").unwrap();
    let values: Vec<&str> = TRICKY.into_iter().filter(|v| !v.is_empty()).collect();
    let action = Action::Script {
        interpreter: powershell(),
        adapter: ScriptAdapter::Powershell,
        interpreter_arguments: strings(&["-NoProfile", "-ExecutionPolicy", "Bypass"]),
        script,
        arguments: strings(&values),
    };
    assert!(run(&pin(action, dir.path())).wait().unwrap().success());
    let output = fs::read_to_string(dir.path().join("out.txt")).unwrap();
    assert_eq!(output.lines().collect::<Vec<_>>(), values);
}

#[test]
fn shells_interpret_pipelines_quotes_and_redirection() {
    let cases = [
        (
            system32("cmd.exe"),
            ShellAdapter::Cmd,
            r#"(echo one two& echo three)| "%SystemRoot%\System32\find.exe" "two" > "o u t.txt""#,
        ),
        (
            powershell(),
            ShellAdapter::Powershell,
            r#"'three', "one two" | Where-Object { $_ -like "* two" } | Out-File -Encoding ascii 'o u t.txt'"#,
        ),
    ];
    for (shell, adapter, command) in cases {
        let dir = tempfile::tempdir().unwrap();
        let action =
            Action::Shell { shell, adapter, shell_arguments: vec![], command: command.into() };
        assert!(run(&pin(action, dir.path())).wait().unwrap().success());
        let output = fs::read_to_string(dir.path().join("o u t.txt")).unwrap();
        assert_eq!(output.trim(), "one two", "{adapter:?}");
    }
}

#[test]
fn missing_items_are_named_and_nothing_starts() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("gone");
    let program = |executable: &Path| Action::Program {
        executable: executable.to_path_buf(),
        arguments: vec![],
    };
    let script = Action::Script {
        interpreter: FIXTURE.into(),
        adapter: ScriptAdapter::Custom,
        interpreter_arguments: vec![],
        script: gone.clone(),
        arguments: vec![],
    };
    let mut required = pin(program(FIXTURE.as_ref()), dir.path());
    required.required_directories = vec![gone.clone()];
    let cases = [
        (pin(program(&gone), dir.path()), "program or interpreter"),
        (pin(script, dir.path()), "script"),
        (pin(program(FIXTURE.as_ref()), &gone), "working folder"),
        (required, "required folder"),
    ];
    for (pin, expected) in cases {
        match launch(&pin) {
            Err(Error::Missing { what, path }) => {
                assert_eq!((what, path), (expected, gone.clone()))
            }
            other => panic!("{expected}: {other:?}"),
        }
    }
    assert!(!dir.path().join("fixture-output.json").exists());
}
