use std::path::Path;

use pinexec::model::{Action, Icon, Pin};
use pinexec::platform::{Com, shortcut};
use pinexec::shortcuts::{delete_pin, ensure, find, sync};
use pinexec::store::Store;

const LAUNCHER: &str = env!("CARGO_BIN_EXE_PinExec");

fn badge_pin(name: &str) -> Pin {
    Pin::new(
        name,
        Icon::Badge { text: "W".into(), colour: "#1753A8".into() },
        Action::Program { executable: LAUNCHER.into(), arguments: vec!["secret".into()] },
    )
}

#[test]
fn shortcuts_store_the_id_identity_and_icon() {
    let _com = Com::initialise().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let pin = badge_pin("Łódź (D:) a/b?");
    let path = ensure(&store, &pin, Path::new(LAUNCHER)).unwrap();
    assert_eq!(path, store.start_menu_dir().join("Łódź (D\u{A789}) a_b_.lnk"));
    let link = shortcut::read(&path).unwrap();
    assert_eq!(link.target, Path::new(LAUNCHER));
    assert_eq!(link.arguments, format!("--run {}", pin.id));
    assert_eq!(link.app_user_model_id, format!("PinExec.Pin.{}", pin.id));
    assert_eq!(link.icon, (store.icon_path(&pin.id), 0));
}

#[test]
fn equal_names_do_not_collide_and_renames_leave_one_shortcut() {
    let _com = Com::initialise().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let mut pin = badge_pin("Same");
    let copy = pin.duplicate();
    let first = ensure(&store, &pin, Path::new(LAUNCHER)).unwrap();
    let second = ensure(&store, &copy, Path::new(LAUNCHER)).unwrap();
    assert_eq!(first.file_name().unwrap(), "Same.lnk");
    assert_ne!(first, second);

    pin.name = "Renamed".into();
    let renamed = ensure(&store, &pin, Path::new(LAUNCHER)).unwrap();
    assert!(!first.exists());
    assert_eq!(find(&store, &pin.id).unwrap(), [renamed]);
    assert_eq!(find(&store, &copy.id).unwrap(), [second]);
}

#[test]
fn missing_icons_fall_back_and_changed_icons_keep_their_location() {
    let _com = Com::initialise().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let source = dir.path().join("mine.ico");
    let mut pin = badge_pin("Icon");
    pin.icon = Icon::File { path: source.clone() };
    let icon = || {
        let link = shortcut::read(&ensure(&store, &pin, Path::new(LAUNCHER)).unwrap()).unwrap();
        assert_eq!(link.icon, (store.icon_path(&pin.id), 0));
        std::fs::read(link.icon.0).unwrap()
    };
    let fallback = icon();
    assert!(!fallback.is_empty());

    let mine = pinexec::platform::icon::badge("M", [1, 2, 3]).unwrap();
    std::fs::write(&source, &mine).unwrap();
    assert_eq!(icon(), mine);
    std::fs::write(&source, "not an icon").unwrap();
    assert_eq!(icon(), mine);
    std::fs::remove_file(&source).unwrap();
    assert_eq!(icon(), mine);
}

#[test]
fn programs_can_lend_their_icon() {
    let _com = Com::initialise().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let explorer = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
    let mut pin = badge_pin("Icon");
    pin.icon = Icon::File { path: explorer.clone() };
    ensure(&store, &pin, Path::new(LAUNCHER)).unwrap();
    let expected = pinexec::platform::icon::convert(&explorer, 0).unwrap();
    assert_eq!(std::fs::read(store.icon_path(&pin.id)).unwrap(), expected);
}

#[test]
fn deleting_removes_only_that_pin() {
    let _com = Com::initialise().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let (gone, kept) = (badge_pin("Gone"), badge_pin("Kept"));
    for pin in [&gone, &kept] {
        store.save(pin).unwrap();
        ensure(&store, pin, Path::new(LAUNCHER)).unwrap();
    }
    delete_pin(&store, &gone.id).unwrap();
    assert!(store.load(&gone.id).is_err());
    assert!(!store.icon_path(&gone.id).exists());
    assert!(find(&store, &gone.id).unwrap().is_empty());
    assert!(store.load(&kept.id).is_ok());
    assert!(store.icon_path(&kept.id).exists());
    assert_eq!(find(&store, &kept.id).unwrap().len(), 1);
    delete_pin(&store, &kept.id).unwrap();
    assert!(!store.start_menu_dir().exists());
}

#[test]
fn sync_removes_shortcuts_of_earlier_versions() {
    let _com = Com::initialise().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let pin = badge_pin("Old");
    store.save(&pin).unwrap();
    let entry = ensure(&store, &pin, Path::new(LAUNCHER)).unwrap();
    std::fs::create_dir(store.old_shortcuts_dir()).unwrap();
    std::fs::copy(&entry, store.old_shortcuts_dir().join("Old.lnk")).unwrap();
    let mine = store.old_shortcuts_dir().join("mine.txt");
    std::fs::write(&mine, "").unwrap();

    sync(&store, Path::new(LAUNCHER)).unwrap();
    assert_eq!(std::fs::read_dir(store.old_shortcuts_dir()).unwrap().count(), 1);
    std::fs::remove_file(mine).unwrap();
    sync(&store, Path::new(LAUNCHER)).unwrap();
    assert!(!store.old_shortcuts_dir().exists());
    assert!(entry.exists());
}

#[test]
fn sync_repairs_icons_but_not_shortcuts_of_another_copy() {
    let _com = Com::initialise().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let (ours, theirs, unused) = (badge_pin("Ours"), badge_pin("Theirs"), badge_pin("Unused"));
    let other = Path::new(r"C:\Windows\explorer.exe");
    for pin in [&ours, &theirs, &unused] {
        store.save(pin).unwrap();
    }
    ensure(&store, &ours, Path::new(LAUNCHER)).unwrap();
    let foreign = ensure(&store, &theirs, other).unwrap();
    std::fs::remove_file(store.icon_path(&ours.id)).unwrap();

    sync(&store, Path::new(LAUNCHER)).unwrap();
    assert!(store.icon_path(&ours.id).exists());
    assert_eq!(shortcut::read(&foreign).unwrap().target, other);
    assert!(find(&store, &unused.id).unwrap().is_empty());
}
