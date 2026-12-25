#![windows_subsystem = "windows"]

use std::io::Write;
use std::process::ExitCode;

use pinexec::cli::{self, Command, Mode};
use pinexec::store::Store;
use pinexec::{Error, Result, commands, launch, platform, ui};

fn main() -> ExitCode {
    let mode = cli::parse(std::env::args_os().skip(1));
    let result = match mode {
        Ok(Mode::Command(command)) => {
            return match execute(command) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    let _ = writeln!(std::io::stderr(), "{e}");
                    ExitCode::FAILURE
                }
            };
        }
        Ok(mode) => run(mode),
        Err(e) => Err(e),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            platform::show_error(None, &e.to_string());
            ExitCode::FAILURE
        }
    }
}

fn run(mode: Mode) -> Result<()> {
    let store = Store::for_current_user()?;
    match mode {
        Mode::Manager => ui::run(store),
        Mode::Pin(id) => ui::pin_request::run(&store, &id),
        Mode::Run(id) => launch::launch(&store.load(&id)?).map(drop),
        Mode::Command(command) => execute(command),
    }
}

fn execute(command: Command) -> Result<()> {
    let store = Store::for_current_user()?;
    let launcher = std::env::current_exe().map_err(Error::io("Could not locate PinExec.exe"))?;
    let output = match command {
        Command::List => commands::list(&store)?,
        Command::Save => {
            let json = std::io::read_to_string(std::io::stdin())
                .map_err(Error::io("Could not read the pin from standard input"))?;
            commands::save(&store, &launcher, &json)?
        }
        Command::AddArgument { pin, argument } => {
            commands::add_argument(&store, &launcher, &pin, &argument)?
        }
        Command::RemoveArgument { pin, argument } => {
            commands::remove_argument(&store, &launcher, &pin, &argument)?
        }
    };
    writeln!(std::io::stdout(), "{output}").map_err(Error::io("Could not write the output"))
}
