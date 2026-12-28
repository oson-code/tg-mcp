//! `--authenticator`: sets up the authenticator app from a terminal on the server, for a phone
//! that was lost together with the backup codes, and for servers without the setup page.

use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use tg_gate::{Authenticator, BackupCodes, Door, Key, PUBLIC_URL_VAR, PublicUrl};

use crate::{Env, term, text};

/// Seconds since 1970.
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The name of this server in the authenticator app.
fn host(env: &Env) -> String {
    env.get(PUBLIC_URL_VAR)
        .and_then(|raw| PublicUrl::parse(PUBLIC_URL_VAR, &raw).ok())
        .map_or_else(|| "telegram-mcp".to_owned(), |url| url.host().to_owned())
}

/// The key in groups of four, which are easier to type.
fn grouped(key: &str) -> String {
    let mut out = String::with_capacity(key.len() * 5 / 4);
    for (i, c) in key.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Asks before replacing, shows the new key and saves it once a code proves that the app has it.
fn set_up(env: &Env) -> Result<String, String> {
    let dir = tg_core::userdirs::state_dir(|k| env.get(k))
        .ok_or("There is no folder to keep the authenticator in. Set HOME.")?;
    let authenticator = Authenticator::open(dir, Door::Page);
    let folder = authenticator.dir().display().to_string();
    println!("The authenticator of the server that keeps its state in {folder}\n");
    // A damaged key is replaced as well: that is what repairs it.
    let first = matches!(authenticator.key(), Ok(None));
    if !first {
        let answer = term::input(
            "An authenticator app is set up already. Replace it? The old one stops working, \
             and every app and browser is signed out. [y/N] ",
        )
        .map_err(|e| e.to_string())?;
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            return Err("Nothing was changed.".to_owned());
        }
    }
    let no_random = |e| format!("No random numbers are available: {e}");
    let key = Key::random().map_err(no_random)?;
    let backup = BackupCodes::random().map_err(no_random)?;
    if let Some(code) = text::qr_art(&key.address(&host(env))) {
        println!("\nScan this with your authenticator app:\n\n{code}\n");
    }
    println!("Or type this key into it:\n\n  {}\n", grouped(&key.text()));
    loop {
        let typed = term::input("Code the app shows now: ").map_err(|e| e.to_string())?;
        if key.confirmed_by(&typed, now()) {
            break;
        }
        println!(
            "That code is not right. If it stays wrong, check that the clocks of your phone and of \
             this server are right."
        );
    }
    authenticator
        .replace(&key, &backup)
        .map_err(|e| format!("The authenticator could not be saved: {e}"))?;
    println!("\nDone. The setup page and new apps now ask for a code from this app.\n");
    println!("Backup codes, for a lost phone. Write them down, they are not shown again:\n");
    for code in backup.iter() {
        println!("  {code}");
    }
    Ok(if first {
        format!(
            "There was no authenticator in {folder} before. If you wanted to replace one, the \
             server keeps it somewhere else: run this as the user the server runs as."
        )
    } else {
        "The old one does not work any more. Every app and browser was signed out: connect your \
         apps again."
            .to_owned()
    })
}

pub(crate) fn run(env: &Env) -> ExitCode {
    match set_up(env) {
        Ok(note) => {
            println!("\n{note}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("\n{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_grouped() {
        assert_eq!(grouped("ABCDEFGHIJ"), "ABCD EFGH IJ");
        assert_eq!(grouped("ABCD"), "ABCD");
    }
}
