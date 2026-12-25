use std::path::Path;

use crate::{Error, Result};

pub fn is_batch_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

pub fn shell_command_line(command: &str, keep_open: bool) -> Result<String> {
    if command.contains(['\r', '\n']) {
        return Err(Error::Unsupported(
            "Command Prompt accepts a single line. Join the commands with & or use a batch file."
                .into(),
        ));
    }
    Ok(wrap(&[], command, keep_open))
}

pub fn batch_command_line(
    options: &[String],
    script: &Path,
    script_text: &str,
    arguments: &[String],
    keep_open: bool,
) -> Result<String> {
    if !is_batch_file(script) {
        return Err(Error::Unsupported("Command Prompt runs only .cmd and .bat scripts.".into()));
    }
    for option in options {
        let plain = option.strip_prefix('/').is_some_and(|rest| {
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == ':')
        });
        if !plain {
            return Err(Error::Unsupported(
                "Command Prompt options must be switches such as /u or /e:on.".into(),
            ));
        }
        if matches!(option.to_ascii_lowercase().as_bytes(), [b'/', b'c' | b'k' | b'r' | b'v', ..]) {
            return Err(Error::Unsupported(format!(
                "PinExec does not support the Command Prompt option {option}."
            )));
        }
    }
    let mut line = quote("script path", script_text, true)?;
    for (index, argument) in arguments.iter().enumerate() {
        line.push(' ');
        line.push_str(&quote(&format!("argument {}", index + 1), argument, false)?);
    }
    Ok(wrap(options, &line, keep_open))
}

fn wrap(options: &[String], command: &str, keep_open: bool) -> String {
    let mut line = String::from("/d /s ");
    for option in options {
        line.push_str(option);
        line.push(' ');
    }
    line.push_str(if keep_open { "/k" } else { "/c" });
    line.push_str(" \"");
    line.push_str(command);
    line.push('"');
    line
}

fn quote(what: &str, value: &str, always: bool) -> Result<String> {
    if let Some(c) = value.chars().find(|c| matches!(c, '"' | '%' | '\r' | '\n')) {
        return Err(Error::Unsupported(format!(
            "The {what} contains {c:?}, which cannot be passed to a batch file reliably."
        )));
    }
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '\\');
    if !always && !value.is_empty() && value.chars().all(plain) {
        Ok(value.to_owned())
    } else {
        Ok(format!("\"{value}\""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(arguments: &[&str]) -> Result<String> {
        let arguments: Vec<String> = arguments.iter().map(|s| s.to_string()).collect();
        let script = r"C:\My Tools\a.cmd";
        batch_command_line(&[], Path::new(script), script, &arguments, false)
    }

    #[test]
    fn quotes_only_what_needs_it() {
        assert_eq!(
            batch(&["plain", "two words", "", "a&b"]).unwrap(),
            r#"/d /s /c ""C:\My Tools\a.cmd" plain "two words" "" "a&b"""#
        );
    }

    #[test]
    fn rejects_values_cmd_would_reinterpret() {
        for bad in ["%PATH%", "say \"hi\"", "a\nb"] {
            assert!(matches!(batch(&[bad]), Err(Error::Unsupported(_))), "{bad}");
        }
    }

    #[test]
    fn shell_text_is_unchanged() {
        assert_eq!(
            shell_command_line(r#"dir "C:\a b" | find "x" > "%TEMP%\o""#, true).unwrap(),
            r#"/d /s /k "dir "C:\a b" | find "x" > "%TEMP%\o"""#
        );
    }
}
