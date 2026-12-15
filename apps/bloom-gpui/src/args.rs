//! Explicit command-line socket selection.
//!
//! The GPUI client never falls back to a default socket path or environment
//! discovery. The caller must name the socket it wants to talk to.

use std::path::PathBuf;

#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    Window { socket: PathBuf },
    Help,
}

pub fn usage() -> &'static str {
    "Bloom GPUI\n\
     Usage: bloom-gpui --socket PATH\n\
     \n\
     --socket PATH  Connect to the daemon socket at PATH (required; no default).\n\
     --help         Show this message.\n\
     \n\
     This client shows the conversation list and selected transcript and can send\n\
     text messages to an existing conversation through the shared outbox. It\n\
     never saves daemon drafts or connects to a default daemon socket."
}

pub fn parse_args<I>(args: I) -> Result<Launch, String>
where
    I: IntoIterator<Item = String>,
{
    let mut socket: Option<PathBuf> = None;
    let mut help = false;
    let mut index = 0;
    let args: Vec<String> = args.into_iter().collect();

    while index < args.len() {
        match args[index].as_str() {
            "--help" | "-h" => help = true,
            "--socket" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--socket requires a path".to_string())?;
                set_socket(&mut socket, value)?;
            }
            value if value.starts_with("--socket=") => {
                set_socket(&mut socket, &value["--socket=".len()..])?;
            }
            value => return Err(format!("unrecognized argument: {value}")),
        }
        index += 1;
    }

    if help {
        return Ok(Launch::Help);
    }
    match socket {
        Some(socket) => Ok(Launch::Window { socket }),
        None => Err("--socket PATH is required; there is no default socket path".to_string()),
    }
}

fn set_socket(socket: &mut Option<PathBuf>, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err("--socket path must not be empty".to_string());
    }
    if socket.is_some() {
        return Err("--socket specified more than once".to_string());
    }
    *socket = Some(PathBuf::from(value));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn requires_an_explicit_socket() {
        let error = parse_args(args(&[])).unwrap_err();
        assert!(error.contains("--socket PATH is required"));
        assert!(usage().contains("--socket PATH"));
    }

    #[test]
    fn accepts_separate_and_equals_socket_forms() {
        assert_eq!(
            parse_args(args(&["--socket", "/tmp/synthetic.sock"])).unwrap(),
            Launch::Window {
                socket: PathBuf::from("/tmp/synthetic.sock")
            }
        );
        assert_eq!(
            parse_args(args(&["--socket=/tmp/synthetic.sock"])).unwrap(),
            Launch::Window {
                socket: PathBuf::from("/tmp/synthetic.sock")
            }
        );
    }

    #[test]
    fn rejects_missing_empty_duplicate_and_unknown_values() {
        assert!(parse_args(args(&["--socket"])).is_err());
        assert!(parse_args(args(&["--socket", "  "])).is_err());
        assert!(parse_args(args(&["--socket="])).is_err());
        assert!(parse_args(args(&["--socket", "a", "--socket", "b"])).is_err());
        assert!(parse_args(args(&["/tmp/synthetic.sock"])).is_err());
    }

    #[test]
    fn help_does_not_require_a_socket() {
        assert_eq!(parse_args(args(&["--help"])).unwrap(), Launch::Help);
        assert_eq!(parse_args(args(&["-h"])).unwrap(), Launch::Help);
    }
}
