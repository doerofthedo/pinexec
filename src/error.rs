use std::fmt;
use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Usage,
    InvalidId,
    PinNotFound(String),
    UnsupportedVersion(u64),
    InvalidRecord(String),
    Missing { what: &'static str, path: PathBuf },
    Unsupported(String),
    Io { context: String, source: std::io::Error },
    Windows(windows::core::Error),
}

impl Error {
    pub fn io(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> Self {
        let context = context.into();
        move |source| Self::Io { context, source }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => f.write_str(
                "Usage:\nPinExec.exe\nPinExec.exe --run <id>\nPinExec.exe --list\nPinExec.exe \
                 --save < pin.json\nPinExec.exe --add-argument <pin> <argument>\nPinExec.exe \
                 --remove-argument <pin> <argument>",
            ),
            Self::InvalidId => {
                write!(f, "The pin ID is not valid. Expected 32 lowercase hexadecimal characters.")
            }
            Self::PinNotFound(id) => write!(
                f,
                "This pin's saved action no longer exists. Unpin it from the taskbar.\n\nID: {id}"
            ),
            Self::UnsupportedVersion(v) => {
                write!(f, "The pin uses record version {v}, which this PinExec does not support.")
            }
            Self::InvalidRecord(why) => write!(f, "The saved pin is not valid: {why}"),
            Self::Missing { what, path } => {
                write!(f, "The {what} was not found:\n{}", path.display())
            }
            Self::Unsupported(why) => f.write_str(why),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::Windows(e) => write!(f, "Windows reported an error: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        Self::Windows(e)
    }
}
