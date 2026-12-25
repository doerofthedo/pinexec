use std::ffi::OsString;

use crate::model::PinId;
use crate::{Error, Result};

#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    Manager,
    Run(PinId),
    Pin(PinId),
    Command(Command),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    List,
    Save,
    AddArgument { pin: String, argument: String },
    RemoveArgument { pin: String, argument: String },
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Mode> {
    let args: Vec<OsString> = args.into_iter().collect();
    match args.as_slice() {
        [] => Ok(Mode::Manager),
        [option, id] if option == "--run" => {
            Ok(Mode::Run(PinId::parse(id.to_str().ok_or(Error::InvalidId)?)?))
        }
        [option, id] if option == "--pin" => {
            Ok(Mode::Pin(PinId::parse(id.to_str().ok_or(Error::InvalidId)?)?))
        }
        [option] if option == "--list" => Ok(Mode::Command(Command::List)),
        [option] if option == "--save" => Ok(Mode::Command(Command::Save)),
        [option, pin, argument] if option == "--add-argument" => {
            let (pin, argument) = (text(pin)?, text(argument)?);
            Ok(Mode::Command(Command::AddArgument { pin, argument }))
        }
        [option, pin, argument] if option == "--remove-argument" => {
            let (pin, argument) = (text(pin)?, text(argument)?);
            Ok(Mode::Command(Command::RemoveArgument { pin, argument }))
        }
        _ => Err(Error::Usage),
    }
}

fn text(value: &OsString) -> Result<String> {
    value.to_str().map(str::to_owned).ok_or(Error::Usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ef64c26ba75943cab162b48f91cad094";

    fn parse_strs(args: &[&str]) -> Result<Mode> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn accepts_the_entry_paths() {
        assert_eq!(parse_strs(&[]).unwrap(), Mode::Manager);
        assert_eq!(parse_strs(&["--run", ID]).unwrap(), Mode::Run(PinId::parse(ID).unwrap()));
        assert_eq!(parse_strs(&["--pin", ID]).unwrap(), Mode::Pin(PinId::parse(ID).unwrap()));
    }

    #[test]
    fn values_may_look_like_options() {
        let (pin, argument) = ("Brave".to_owned(), "--list".to_owned());
        assert_eq!(
            parse_strs(&["--add-argument", "Brave", "--list"]).unwrap(),
            Mode::Command(Command::AddArgument { pin, argument })
        );
    }

    #[test]
    fn rejects_everything_else() {
        for args in [&["--run"][..], &["--help"], &[ID], &["--run", ID, "extra"], &["--RUN", ID]] {
            assert!(matches!(parse_strs(args), Err(Error::Usage)), "{args:?}");
        }
        assert!(matches!(parse_strs(&["--run", "../x"]), Err(Error::InvalidId)));
    }
}
