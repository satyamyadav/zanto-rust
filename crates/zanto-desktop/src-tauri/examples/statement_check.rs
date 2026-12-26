//! Check privately how well your own statements are read:
//!
//!     cargo run -p zanto-desktop --example statement_check -- [--card] [--currency AED] <file>...
//!
//! Prints a result, counts and reason codes. Never prints text, amounts or file names,
//! and stores nothing.
//!
//! Two options for one file with a known result, in the form of `testdata/expected`:
//!
//!     --expect <json>    print only "same" or what differs, and end with 1 if something does.
//!                        The account type and currency come from the JSON.
//!     --choices <json>   answer the questions first: the JSON's "answer", or a JSON that is one.

use serde_json::Value;
use std::io::{BufRead, Write};

const USAGE: &str = "usage: statement_check [--card] [--currency AED] <file>...
       statement_check --expect <json> [--choices <json>] <file>";

fn fail(text: &str) -> ! {
    eprintln!("{text}");
    std::process::exit(2);
}

fn read_json(path: Option<String>) -> Value {
    std::fs::read_to_string(path.unwrap_or_default())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| fail("a JSON file can't be read"))
}

fn main() {
    // A crash message could quote the file.
    std::panic::set_hook(Box::new(|_| {}));
    let (mut card, mut currency, mut files) = (false, "USD".to_string(), Vec::new());
    let (mut expected, mut choices) = (None, Value::Null);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--card" => card = true,
            "--currency" => currency = args.next().unwrap_or_default().to_uppercase(),
            "--expect" => expected = Some(read_json(args.next())),
            "--choices" => {
                let json = read_json(args.next());
                choices = json.get("answer").cloned().unwrap_or(json);
            }
            _ => files.push(arg),
        }
    }
    if files.is_empty() || (files.len() > 1 && (expected.is_some() || !choices.is_null())) {
        fail(USAGE);
    }
    if let Some(expected) = expected {
        let Ok(bytes) = std::fs::read(&files[0]) else {
            fail("the file can't be opened");
        };
        let result = zanto_desktop_lib::compare_statement(&files[0], &bytes, &expected, &choices);
        println!("{result}");
        std::process::exit(i32::from(result != "same"));
    }
    for (i, path) in files.iter().enumerate() {
        println!("--- file {}", i + 1);
        let Ok(bytes) = std::fs::read(path) else {
            println!("result: refused\nreason: cannot_open");
            continue;
        };
        let describe = |password: Option<&str>| {
            zanto_desktop_lib::describe_statement(path, &bytes, password, card, &currency, &choices)
        };
        let mut result = describe(choices["password"].as_str());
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
