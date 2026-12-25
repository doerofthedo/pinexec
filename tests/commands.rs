use std::path::Path;

use pinexec::commands::{add_argument, list, remove_argument, save};
use pinexec::model::{Action, Pin};
use pinexec::store::Store;

const LAUNCHER: &str = env!("CARGO_BIN_EXE_PinExec");
const PROGRAM: &str = include_str!("data/program.json");

fn arguments(json: &str) -> Vec<String> {
    match Pin::from_json(json).unwrap().action {
        Action::Program { arguments, .. } => arguments,
        other => panic!("{other:?}"),
    }
}

#[test]
fn arguments_can_be_added_and_removed_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let launcher = Path::new(LAUNCHER);
    let original = Pin::from_json(PROGRAM).unwrap();
    save(&store, launcher, PROGRAM).unwrap();
    let before = arguments(PROGRAM);

    for _ in 0..2 {
        let after = add_argument(&store, launcher, "brave · work", "--flag").unwrap();
        assert_eq!(arguments(&after), [before.clone(), vec!["--flag".into()]].concat());
    }
    assert_eq!(store.load(&original.id).unwrap().preset, original.preset);

    remove_argument(&store, launcher, original.id.as_str(), "--flag").unwrap();
    assert_eq!(store.load(&original.id).unwrap(), original);
    assert!(remove_argument(&store, launcher, "Brave · Work", "--flag").is_err());
    assert!(add_argument(&store, launcher, "Unknown", "--flag").is_err());

    let copy = original.duplicate();
    store.save(&copy).unwrap();
    assert!(add_argument(&store, launcher, "Brave · Work", "--flag").is_err(), "ambiguous");
}

#[test]
fn records_can_be_listed_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let launcher = Path::new(LAUNCHER);
    assert_eq!(list(&store).unwrap(), "[]");
    let new = r#"{"name": "New", "icon": {"kind": "executable"}, "terminal": "normal",
        "action": {"type": "program", "executable": "C:\\a.exe", "arguments": []}}"#;
    let saved = Pin::from_json(&save(&store, launcher, new).unwrap()).unwrap();
    let listed: Vec<Pin> = serde_json::from_str(&list(&store).unwrap()).unwrap();
    assert_eq!(listed, [saved]);
    assert!(save(&store, launcher, &new.replace("arguments", "argments")).is_err());
    assert_eq!(store.list().unwrap().len(), 1);
}
