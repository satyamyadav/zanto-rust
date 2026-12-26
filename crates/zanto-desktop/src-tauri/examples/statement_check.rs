//! Check privately how well your own statements are read:
//!
//!     cargo run -p zanto-desktop --example statement_check -- [--card] [--currency AED] <file>...
//!
//! Prints a result, counts and reason codes. Never prints text, amounts or file names,
//! and stores nothing.

use std::io::{BufRead, Write};

fn main() {
    // A crash message could quote the file.
    std::panic::set_hook(Box::new(|_| {}));
    let (mut card, mut currency, mut files) = (false, "USD".to_string(), Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--card" => card = true,
            "--currency" => currency = args.next().unwrap_or_default().to_uppercase(),
            _ => files.push(arg),
        }
    }
    if files.is_empty() {
        eprintln!("usage: statement_check [--card] [--currency AED] <file>...");
        std::process::exit(2);
    }
    for (i, path) in files.iter().enumerate() {
        println!("--- file {}", i + 1);
        let Ok(bytes) = std::fs::read(path) else {
            println!("result: refused\nreason: cannot_open");
            continue;
        };
        let describe = |password: Option<&str>| {
            zanto_desktop_lib::describe_statement(path, &bytes, password, card, &currency)
        };
        let mut result = describe(None);
        if result.ends_with("password_needed") {
            // shortcut: the password shows while typing; hide it if others use this tool.
            print!("password: ");
            let _ = std::io::stdout().flush();
            let mut password = String::new();
            let _ = std::io::stdin().lock().read_line(&mut password);
            result = describe(Some(password.trim_end_matches(['\r', '\n'])));
        }
        println!("{result}");
    }
}
