use windows::Win32::Foundation::{POINT, RECT};

use crate::model::{Action, Pin};
use crate::presets::{brave, explorer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowButton {
    Run,
    Pin,
    Edit,
    More,
}

const BUTTONS: [RowButton; 4] = [RowButton::Run, RowButton::Pin, RowButton::Edit, RowButton::More];

pub const ROW_HEIGHT: i32 = 68;
const BUTTON: i32 = 36;
const BUTTON_GAP: i32 = 4;
const PADDING: i32 = 12;

pub fn button_areas(card: RECT, scale: impl Fn(i32) -> i32) -> [(RowButton, RECT); 4] {
    let (size, step) = (scale(BUTTON), scale(BUTTON + BUTTON_GAP));
    let top = (card.top + card.bottom - size) / 2;
    let first = card.right - scale(PADDING) - step * BUTTONS.len() as i32 + scale(BUTTON_GAP);
    let mut left = first;
    BUTTONS.map(|button| {
        let area = RECT { left, top, right: left + size, bottom: top + size };
        left += step;
        (button, area)
    })
}

pub fn button_at(card: RECT, scale: impl Fn(i32) -> i32, point: POINT) -> Option<RowButton> {
    let hit =
        |a: &RECT| (a.left..a.right).contains(&point.x) && (a.top..a.bottom).contains(&point.y);
    button_areas(card, scale).into_iter().find(|(_, area)| hit(area)).map(|(button, _)| button)
}

pub fn describe(pin: &Pin) -> String {
    let file = |path: &std::path::Path| {
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    };
    let with = |target: String, arguments: &[String]| {
        let mut line = target;
        for argument in arguments {
            line.push(' ');
            line.push_str(if argument.is_empty() { "\"\"" } else { argument });
        }
        line.replace(['\r', '\n'], " ")
    };
    if let Some(directory) = brave::profile_of(pin) {
        return format!("Brave profile · {directory}");
    }
    if let Some(folder) = explorer::folder_of(pin) {
        return format!("Opens in File Explorer · {folder}");
    }
    match &pin.action {
        Action::Program { executable, arguments } => {
            format!("Program · {}", with(file(executable), arguments))
        }
        Action::Script { script, arguments, .. } => {
            format!("Script · {}", with(file(script), arguments))
        }
        Action::Shell { command, .. } => format!("Command · {}", with(command.clone(), &[])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_tell_pins_apart() {
        let describe = |json| describe(&Pin::from_json(json).unwrap());
        assert_eq!(
            describe(include_str!("../../tests/data/program.json")),
            "Brave profile · Profile 2"
        );
        assert_eq!(
            describe(include_str!("../../tests/data/script.json")),
            "Script · Build Report.ps1 -Office Paris -Period Last month"
        );
        assert_eq!(
            describe(include_str!("../../tests/data/shell.json")),
            "Command · git status --short"
        );
    }

    #[test]
    fn clicks_find_their_button() {
        let card = RECT { left: 0, top: 200, right: 1200, bottom: 328 };
        let double = |v: i32| v * 2;
        for (button, area) in button_areas(card, double) {
            assert!(area.right <= card.right && area.top >= card.top);
            let centre = POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 };
            assert_eq!(button_at(card, double, centre), Some(button));
        }
        assert_eq!(button_at(card, double, POINT { x: 10, y: 260 }), None);
    }
}
