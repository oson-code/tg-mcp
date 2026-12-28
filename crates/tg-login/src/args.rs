//! Command-line flags: `--web`, `--serve`, `--host`, `--port`, `--qr`, `--phone`, `--no-open`,
//! `--authenticator`, `--uninstall`, `--yes` and `-h`/`--help`.

use std::net::IpAddr;

/// Program name used in usage and error lines.
pub(crate) const PROG: &str = "telegram-mcp-login";

/// Login method chosen on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    /// Ask interactively.
    Ask,
    /// `--qr`.
    Qr,
    /// `--phone`.
    Phone,
}

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// Run the login with this method.
    Run(Method),
    /// `--web`: serve the setup page; `open` is false with `--no-open`.
    Web {
        /// Open the page in the default browser.
        open: bool,
    },
    /// `--serve`: serve the setup page on a server, behind a passcode.
    Serve {
        /// `--host`: address to listen on.
        host: IpAddr,
        /// `--port`: port to listen on.
        port: u16,
    },
    /// `--authenticator`: set up the authenticator app from the terminal.
    Authenticator,
    /// `--uninstall`: remove what telegram-mcp set up; `yes` skips the question.
    Uninstall {
        /// `--yes`: do not ask before removing.
        yes: bool,
    },
    /// `-h` / `--help`: print this text and exit with status 0.
    Help(String),
    /// Bad arguments: print this text to stderr and exit with status 2.
    Usage(String),
}

/// Where `--serve` listens unless told otherwise.
const SERVE_HOST: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
const SERVE_PORT: u16 = 8766;

fn usage_line() -> String {
    format!(
        "usage: {PROG} [-h] [--web [--no-open] | --serve [--host HOST] [--port PORT] | \
         --authenticator | --qr | --phone | --uninstall [--yes]]"
    )
}

/// The `--help` text.
pub(crate) fn help_text() -> String {
    format!(
        "{}\n\n\
         Generate a Telegram session string for telegram-mcp.\n\n\
         options:\n  \
         -h, --help  show this help message and exit\n  \
         --web       Set everything up in the browser: log in, choose the chats the\n              \
         assistant may use and connect your MCP clients.\n  \
         --no-open   With --web, print the page address instead of opening it.\n  \
         --serve     Serve the setup page on a server: it keeps running, and opens with the\n              \
         passcode in TELEGRAM_MCP_WEB_PASSCODE and a code from your\n              \
         authenticator app. See docs/hosting.md.\n  \
         --host      With --serve, the address to listen on (127.0.0.1).\n  \
         --port      With --serve, the port to listen on (8766).\n  \
         --authenticator\n              \
         On a server, set up the authenticator app that signing in needs, or\n              \
         replace it when the phone is lost.\n  \
         --qr        Use Telegram QR login without prompting for a login method.\n  \
         --phone     Use phone number + verification code login without prompting\n              \
         for a login method.\n  \
         --uninstall Remove what telegram-mcp set up on this computer: its entry in\n              \
         your AI apps, its keychain items and the settings file. Lists what\n              \
         is left to delete by hand (the programs themselves).\n  \
         --yes       With --uninstall, do not ask before removing.\n",
        usage_line()
    )
}

fn usage_error(message: &str) -> Command {
    Command::Usage(format!("{}\n{PROG}: error: {message}\n", usage_line()))
}

/// Parses the arguments after the program name.
pub(crate) fn parse<I, S>(args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut method = Method::Ask;
    let (mut web, mut no_open) = (false, false);
    let (mut uninstall, mut yes) = (false, false);
    let (mut serve, mut authenticator) = (false, false);
    let (mut host, mut port) = (None, None);
    let mut unknown: Vec<String> = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg.as_ref();
        let (wanted, name) = match arg {
            "-h" | "--help" => return Command::Help(help_text()),
            "--web" => {
                web = true;
                continue;
            }
            "--serve" => {
                serve = true;
                continue;
            }
            "--authenticator" => {
                authenticator = true;
                continue;
            }
            "--host" => {
                let value = args.next();
                let Some(value) = value.as_ref().and_then(|v| v.as_ref().parse().ok()) else {
                    return usage_error("argument --host: expected an IP address");
                };
                host = Some(value);
                continue;
            }
            "--port" => {
                let value = args.next();
                let Some(value) = value.as_ref().and_then(|v| v.as_ref().parse().ok()) else {
                    return usage_error("argument --port: expected a port number");
                };
                port = Some(value);
                continue;
            }
            "--no-open" => {
                no_open = true;
                continue;
            }
            "--uninstall" => {
                uninstall = true;
                continue;
            }
            "--yes" => {
                yes = true;
                continue;
            }
            "--qr" => (Method::Qr, "--qr"),
            "--phone" => (Method::Phone, "--phone"),
            other => {
                unknown.push(other.to_owned());
                continue;
            }
        };
        match method {
            Method::Ask => method = wanted,
            current if current == wanted => {}
            current => {
                let other = if current == Method::Qr {
                    "--qr"
                } else {
                    "--phone"
                };
                return usage_error(&format!(
                    "argument {name}: not allowed with argument {other}"
                ));
            }
        }
    }
    if !unknown.is_empty() {
        return usage_error(&format!("unrecognized arguments: {}", unknown.join(" ")));
    }
    if authenticator {
        let others = web || serve || no_open || uninstall || yes || method != Method::Ask;
        if others || host.is_some() || port.is_some() {
            return usage_error("argument --authenticator: not allowed with other arguments");
        }
        return Command::Authenticator;
    }
    if serve {
        if web || no_open || uninstall || yes || method != Method::Ask {
            return usage_error("argument --serve: only allowed with --host and --port");
        }
        return Command::Serve {
            host: host.unwrap_or(SERVE_HOST),
            port: port.unwrap_or(SERVE_PORT),
        };
    }
    if host.is_some() || port.is_some() {
        return usage_error("arguments --host and --port: only allowed with argument --serve");
    }
    if uninstall {
        if web || no_open || method != Method::Ask {
            return usage_error("argument --uninstall: not allowed with other arguments");
        }
        return Command::Uninstall { yes };
    }
    if yes {
        return usage_error("argument --yes: only allowed with argument --uninstall");
    }
    if web {
        if method != Method::Ask {
            let other = if method == Method::Qr {
                "--qr"
            } else {
                "--phone"
            };
            return usage_error(&format!(
                "argument --web: not allowed with argument {other}"
            ));
        }
        return Command::Web { open: !no_open };
    }
    if no_open {
        return usage_error("argument --no-open: only allowed with argument --web");
    }
    Command::Run(method)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::panic)]

    use super::*;

    #[test]
    fn flags() {
        assert_eq!(parse::<_, &str>([]), Command::Run(Method::Ask));
        assert_eq!(parse(["--qr"]), Command::Run(Method::Qr));
        assert_eq!(parse(["--phone"]), Command::Run(Method::Phone));
        assert_eq!(parse(["--qr", "--qr"]), Command::Run(Method::Qr));
        assert_eq!(parse(["--web"]), Command::Web { open: true });
        assert_eq!(parse(["--no-open", "--web"]), Command::Web { open: false });
        assert!(matches!(parse(["--web", "--qr"]), Command::Usage(_)));
        assert!(matches!(parse(["--no-open"]), Command::Usage(_)));
        assert_eq!(parse(["--uninstall"]), Command::Uninstall { yes: false });
        assert_eq!(
            parse(["--yes", "--uninstall"]),
            Command::Uninstall { yes: true }
        );
        assert!(matches!(parse(["--uninstall", "--web"]), Command::Usage(_)));
        assert!(matches!(parse(["--uninstall", "--qr"]), Command::Usage(_)));
        assert!(matches!(parse(["--yes"]), Command::Usage(_)));
    }

    #[test]
    fn authenticator() {
        assert_eq!(parse(["--authenticator"]), Command::Authenticator);
        for other in ["--serve", "--web", "--qr", "--yes", "--uninstall"] {
            assert!(matches!(
                parse(["--authenticator", other]),
                Command::Usage(_)
            ));
        }
    }

    #[test]
    fn serve() {
        let local = Command::Serve {
            host: SERVE_HOST,
            port: SERVE_PORT,
        };
        assert_eq!(parse(["--serve"]), local);
        let all = Command::Serve {
            host: "0.0.0.0".parse().unwrap(),
            port: 80,
        };
        assert_eq!(parse(["--serve", "--host", "0.0.0.0", "--port", "80"]), all);
        for bad in [
            vec!["--serve", "--web"],
            vec!["--serve", "--qr"],
            vec!["--serve", "--host"],
            vec!["--serve", "--host", "everywhere"],
            vec!["--serve", "--port", "99999"],
            vec!["--web", "--port", "80"],
        ] {
            assert!(matches!(parse(bad.clone()), Command::Usage(_)), "{bad:?}");
        }
    }

    #[test]
    fn help() {
        let Command::Help(text) = parse(["--phone", "-h"]) else {
            panic!("expected help");
        };
        assert!(
            text.starts_with(
                "usage: telegram-mcp-login [-h] [--web [--no-open] | --serve [--host HOST] [--port PORT] | --authenticator | --qr | --phone | --uninstall [--yes]]\n"
            )
        );
        assert!(text.contains("--qr        Use Telegram QR login"));
        assert_eq!(parse(["--help"]), Command::Help(help_text()));
    }

    #[test]
    fn errors() {
        assert_eq!(
            parse(["--qr", "--phone"]),
            Command::Usage(
                "usage: telegram-mcp-login [-h] [--web [--no-open] | --serve [--host HOST] [--port PORT] | --authenticator | --qr | --phone | --uninstall [--yes]]\n\
                 telegram-mcp-login: error: argument --phone: not allowed with argument --qr\n"
                    .into()
            )
        );
        assert_eq!(
            parse(["--phone", "x", "--y"]),
            Command::Usage(
                "usage: telegram-mcp-login [-h] [--web [--no-open] | --serve [--host HOST] [--port PORT] | --authenticator | --qr | --phone | --uninstall [--yes]]\n\
                 telegram-mcp-login: error: unrecognized arguments: x --y\n"
                    .into()
            )
        );
    }
}
