//! Shell commands: only if switched on, and only after a yes to each one.

use super::shapes::RunCommand;
use super::{Group, STOPPED, ToolError, ToolResult, ToolSet, outside};
use crate::ask::{Answer, Ask};
use crate::chat::{Cancel, Turn};
use crate::permissions::visible;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};

const TIME: Duration = Duration::from_secs(120);
/// Of the output, at the start and again at the end.
const KEPT: usize = 50 * 1024;
/// No keys that zanto itself was started with.
const PASSED_ON: [&str; 6] = ["PATH", "HOME", "USER", "LANG", "TMPDIR", "SHELL"];

pub(super) async fn run(set: &ToolSet, turn: &Turn, a: RunCommand) -> ToolResult {
    let folder = match &a.folder {
        Some(folder) => set.full_path(folder)?,
        None => set
            .project()
            .or_else(std::env::home_dir)
            .ok_or_else(|| ToolError::new("no folder is set"))?
            .to_string_lossy()
            .into_owned(),
    };
    let folder = set.guard.real_path(&folder)?;
    if !folder.is_dir() {
        return Err(ToolError::new("there is no such folder"));
    }
    if visible(&a.command, true) != a.command {
        return Err(ToolError::new(
            "the command has invisible characters, which the user couldn't check",
        ));
    }
    let ask = Ask::Command {
        command: a.command.clone(),
        folder: visible(&folder.to_string_lossy(), false),
    };
    if turn.interactor.ask(Some(turn), ask).await != Answer::Run {
        return Err(ToolError::new("the user didn't allow it"));
    }
    set.allowed(turn, Group::Commands)?;
    turn.flags.set_outside();
    execute(&RUNNING, &a.command, &folder, &turn.cancel, TIME).await
}

/// The process groups that run now.
struct Running(Mutex<Groups>);
struct Groups {
    all: Vec<u32>,
    /// zanto is closing: nothing may start.
    closed: bool,
}

impl Running {
    const fn new() -> Self {
        Running(Mutex::new(Groups {
            all: Vec::new(),
            closed: false,
        }))
    }

    fn groups(&self) -> MutexGuard<'_, Groups> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start(&self, command: &mut Command) -> std::io::Result<(Child, Started<'_>)> {
        let mut groups = self.groups();
        if groups.closed {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let child = command.spawn()?;
        let id = child.id().unwrap_or_default();
        groups.all.push(id);
        Ok((child, Started(self, id)))
    }

    fn end_all(&self) {
        let mut groups = self.groups();
        groups.closed = true;
        groups.all.iter().for_each(|id| end(*id));
    }
}

static RUNNING: Running = Running::new();

/// For the moment when zanto closes: end every command with what it started. None starts
/// afterwards.
pub fn end_all() {
    RUNNING.end_all();
}

/// Ends the program and everything it started, whenever nobody waits for it any more.
// shortcut: a program that starts a session of its own, or a crash of zanto, can leave
// something running; that needs a helper process.
struct Started<'a>(&'a Running, u32);

impl Drop for Started<'_> {
    fn drop(&mut self) {
        let mut groups = self.0.groups();
        groups.all.retain(|id| *id != self.1);
        end(self.1);
    }
}

fn end(group: u32) {
    #[cfg(unix)]
    if let Some(group) = i32::try_from(group).ok().filter(|g| *g > 0) {
        // A program that is just starting another one can leave it behind: the signal misses the
        // new one. So again, until nobody is left.
        for _ in 0..50 {
            // SAFETY: only sends a signal, and to a group that zanto made.
            if unsafe { libc::killpg(group, libc::SIGKILL) } != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    // On Windows `kill_on_drop` ends the program itself.
    #[cfg(not(unix))]
    let _ = group;
}

/// The start and the end of what a program says.
#[derive(Default)]
struct Output {
    head: Vec<u8>,
    tail: Vec<u8>,
    left_out: usize,
}

impl Output {
    fn add(&mut self, mut bytes: &[u8]) {
        let (head, rest) = bytes.split_at(bytes.len().min(KEPT - self.head.len()));
        self.head.extend(head);
        bytes = rest;
        self.tail.extend(bytes);
        // Not each time: moving the rest costs more than a little memory.
        if self.tail.len() > 4 * KEPT {
            self.cut();
        }
    }

    fn cut(&mut self) {
        let more = self.tail.len().saturating_sub(KEPT);
        self.tail.drain(..more);
        self.left_out += more;
    }

    fn text(mut self) -> String {
        self.cut();
        if self.left_out == 0 {
            self.head.append(&mut self.tail);
        }
        let head = String::from_utf8_lossy(&self.head);
        if self.left_out == 0 {
            return head.trim_end().into();
        }
        let tail = String::from_utf8_lossy(&self.tail);
        let left_out = self.left_out;
        format!(
            "{head}\n[… {left_out} bytes left out …]\n{}",
            tail.trim_end()
        )
    }
}

async fn execute(
    running: &Running,
    command: &str,
    folder: &Path,
    cancel: &Cancel,
    time: Duration,
) -> ToolResult {
    let failed = |e: std::io::Error| ToolError::new(format!("the command could not run: {e}"));
    let (shell, option) = match cfg!(windows) {
        true => ("cmd", "/C"),
        false => ("/bin/sh", "-c"),
    };
    let mut program = Command::new(shell);
    program
        .args([option, command])
        .current_dir(folder)
        .env_clear()
        .envs(
            PASSED_ON
                .iter()
                .filter_map(|n| Some((n, std::env::var_os(n)?))),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    program.process_group(0);
    let (child, group) = running.start(&mut program).map_err(failed)?;
    let mut output = Output::default();
    let end = tokio::select! {
        biased;
        () = cancel.wait() => return Err(ToolError::new(STOPPED)),
        end = tokio::time::timeout(time, listen(child, &group, &mut output)) => end,
    };
    let said = match output.text() {
        nothing if nothing.is_empty() => "(no output)".into(),
        text => outside::wrap("command", &text),
    };
    match end {
        Ok(end) => {
            let code = end.map_err(failed)?.code();
            let code = code.map_or("ended by a signal".into(), |c| format!("exit {c}"));
            Ok(format!("{code}\n{said}"))
        }
        Err(_) => Err(ToolError::new(format!(
            "stopped after {} seconds\n{said}",
            time.as_secs()
        ))),
    }
}

/// Until the shell has ended and everything it said is read.
async fn listen(
    mut child: Child,
    group: &Started<'_>,
    output: &mut Output,
) -> std::io::Result<ExitStatus> {
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (mut a, mut b) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
    let mut status = None;
    // Someone outside the group can hold the output open.
    let late = tokio::time::sleep(Duration::MAX / 4);
    tokio::pin!(late);
    loop {
        if let (Some(status), None, None) = (status, &out, &err) {
            return Ok(status);
        }
        tokio::select! {
            n = read(&mut out, &mut a), if out.is_some() => match n? {
                0 => out = None,
                n => output.add(&a[..n]),
            },
            n = read(&mut err, &mut b), if err.is_some() => match n? {
                0 => err = None,
                n => output.add(&b[..n]),
            },
            ended = child.wait(), if status.is_none() => {
                status = Some(ended?);
                // What it left in the background ends with it.
                end(group.1);
                let soon = tokio::time::Instant::now() + Duration::from_secs(1);
                late.as_mut().reset(soon);
            }
            () = &mut late, if status.is_some() => (out, err) = (None, None),
        }
    }
}

async fn read(from: &mut Option<impl AsyncRead + Unpin>, to: &mut [u8]) -> std::io::Result<usize> {
    match from {
        Some(from) => from.read(to).await,
        None => Ok(0),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::testing::{Place, Script, turn};
    use super::*;
    use serde_json::json;
    use std::time::Instant;

    #[tokio::test]
    async fn every_command_asks() {
        let place = Place::new(|_| false);
        let asked = Script::new([Answer::Run, Answer::Always, Answer::Yes, Answer::No]);
        let turn = turn("1", asked.clone());
        let args = json!({"command": "echo hi; echo there >&2; exit 3"});
        let first = place.set.run(&turn, "run_command", args.clone()).await;
        let first = first.unwrap();
        assert!(first.starts_with("exit 3\n<outside id="), "{first}");
        assert!(first.contains("\nhi\n") && first.contains("\nthere\n"));
        assert!(turn.flags.outside());
        // "Always" isn't an answer to this question.
        for _ in 0..3 {
            assert!(
                place
                    .set
                    .run(&turn, "run_command", args.clone())
                    .await
                    .is_err()
            );
        }
        assert_eq!(asked.count(), 4);
        let Ask::Command { folder, .. } = asked.asked.lock().unwrap()[0].clone() else {
            panic!()
        };
        assert_eq!(folder, place.files().display().to_string());
        // What the user can't see isn't even asked.
        for bad in ["ls \u{202e}fr- mr", "ls\rrm -rf x", "a\u{200b}b", "\0"] {
            let args = json!({"command": bad});
            assert!(place.set.run(&turn, "run_command", args).await.is_err());
        }
        for bad in ["nope", "../data", "/dev/null"] {
            let args = json!({"command": "ls", "folder": bad});
            assert!(place.set.run(&turn, "run_command", args).await.is_err());
        }
        assert_eq!(asked.count(), 4);
    }

    /// Switches commands off while the question is open.
    struct SwitchOff(std::sync::Arc<crate::permissions::PermissionGuard>);
    #[async_trait::async_trait]
    impl crate::ask::Interactor for SwitchOff {
        async fn ask(&self, _: Option<&Turn>, _: Ask) -> Answer {
            self.0.change(|s| s.commands_enabled = false);
            Answer::Run
        }
    }

    #[tokio::test]
    async fn switched_off_while_asking_means_no() {
        let place = Place::new(|_| false);
        let turn = turn("1", std::sync::Arc::new(SwitchOff(place.set.guard.clone())));
        let args = json!({"command": "touch made"});
        let error = place.set.run(&turn, "run_command", args).await.unwrap_err();
        assert!(error.text.contains("switched off"));
        assert!(!place.files().join("made").exists());
        let offered = place.set.offered(&turn.flags);
        assert!(offered.iter().all(|d| d.name != "run_command"));
    }

    fn alive(pid: &str) -> bool {
        let pid = pid.trim().parse().unwrap();
        // SAFETY: signal 0 only asks whether the process is there.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    async fn gone(folder: &Path) -> bool {
        let pid = std::fs::read_to_string(folder.join("pid")).unwrap();
        for _ in 0..50 {
            if !alive(&pid) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    /// With a child that would go on, and its number in the file `pid`.
    const WITH_CHILD: &str = "tail -f /dev/null & echo $! > pid; echo started; tail -f /dev/null";

    async fn until_started(folder: &Path) {
        while std::fs::read(folder.join("pid"))
            .unwrap_or_default()
            .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn stop_the_time_limit_and_closing_end_the_whole_group() {
        let long = Duration::from_secs(60);
        for how in ["stop", "time", "close", "drop"] {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path();
            let running = Running::new();
            let (stop, cancel) = Cancel::new();
            let time = if how == "time" {
                Duration::from_secs(1)
            } else {
                long
            };
            let work = execute(&running, WITH_CHILD, folder, &cancel, time);
            let mut since = Instant::now();
            if how == "drop" {
                tokio::select! {
                    _ = work => panic!("ended by itself"),
                    () = until_started(folder) => {}
                }
            } else {
                let then = async {
                    until_started(folder).await;
                    since = Instant::now();
                    match how {
                        "stop" => stop.stop(),
                        "close" => running.end_all(),
                        _ => {}
                    }
                };
                let (result, ()) = tokio::join!(work, then);
                let limit = if how == "time" { 2 } else { 1 };
                assert!(since.elapsed() < Duration::from_secs(limit), "{how}");
                match how {
                    "stop" => assert_eq!(result.unwrap_err().text, STOPPED),
                    "time" => {
                        let text = result.unwrap_err().text;
                        assert!(text.starts_with("stopped after 1 seconds\n<outside"));
                        assert!(text.contains("\nstarted\n"));
                    }
                    _ => assert!(result.unwrap().starts_with("ended by a signal")),
                }
            }
            assert!(gone(folder).await, "{how}");
            assert!(running.groups().all.is_empty());
            if how == "close" {
                let after = execute(&running, "echo hi", folder, &cancel, long).await;
                assert!(after.is_err());
            }
        }
    }

    #[tokio::test]
    async fn what_runs_in_the_background_ends_with_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let (_stop, cancel) = Cancel::new();
        let command = "tail -f /dev/null & echo $! > pid";
        let running = Running::new();
        let time = Duration::from_secs(20);
        let result = execute(&running, command, dir.path(), &cancel, time).await;
        assert_eq!(result.unwrap(), "exit 0\n(no output)");
        assert!(gone(dir.path()).await);
    }

    /// The signal can come while the shell starts the next program.
    #[tokio::test]
    async fn nothing_escapes_while_it_is_being_started() {
        let running = Running::new();
        for i in 0..150u64 {
            let mut program = Command::new("/bin/sh");
            // A few, and each ends by itself soon.
            program.args(["-c", "for i in 1 2 3 4 5 6 7 8; do sleep 5 & done; wait"]);
            program.process_group(0).kill_on_drop(true);
            program.stdout(Stdio::null()).stderr(Stdio::null());
            let (child, group) = running.start(&mut program).unwrap();
            let id = i32::try_from(group.1).unwrap();
            tokio::time::sleep(Duration::from_micros(2000 + i * 60)).await;
            drop((group, child));
            let mut left = true;
            for _ in 0..50 {
                // SAFETY: signal 0 only asks whether anyone is there.
                left = unsafe { libc::killpg(id, 0) } == 0;
                if !left {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(!left, "{i}");
        }
    }

    #[tokio::test]
    async fn a_command_gets_no_keys() {
        let (_stop, cancel) = Cancel::new();
        // Cargo sets several of its own, such as CARGO_PKG_NAME.
        assert!(std::env::vars().any(|(n, _)| n.starts_with("CARGO")));
        let folder = std::env::temp_dir();
        let time = Duration::from_secs(20);
        let result = execute(&Running::new(), "env", &folder, &cancel, time).await;
        let result = result.unwrap();
        let names = result
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|l| l.0);
        for name in names.filter(|n| !n.starts_with('<')) {
            let of_the_shell = ["PWD", "SHLVL", "_", "OLDPWD"].contains(&name);
            assert!(of_the_shell || PASSED_ON.contains(&name), "{name}");
        }
    }

    #[test]
    fn a_long_output_keeps_its_start_and_end() {
        let mut output = Output::default();
        output.add(b"start ");
        let part = vec![b'x'; 64 * 1024];
        // 1 GB
        for _ in 0..16 * 1024 {
            output.add(&part);
            assert!(output.head.len() + output.tail.len() <= 5 * KEPT);
        }
        assert!(output.tail.capacity() < 1024 * 1024);
        output.add(b" end");
        let text = output.text();
        assert!(text.starts_with("start x") && text.ends_with("x end"));
        let left_out = (1usize << 30) + 10 - 2 * KEPT;
        assert!(text.contains(&format!("\n[… {left_out} bytes left out …]\n")));
        let mut short = Output::default();
        short.add(&"ä".repeat(KEPT / 2 + 100).into_bytes());
        assert!(!short.text().contains('\u{fffd}'));
    }

    #[tokio::test]
    async fn a_real_long_output_comes_back_short() {
        let (_stop, cancel) = Cancel::new();
        let command = "head -c 200000000 /dev/zero | tr '\\0' x; echo end >&2";
        let folder = std::env::temp_dir();
        let result = execute(&Running::new(), command, &folder, &cancel, TIME).await;
        let result = result.unwrap();
        assert!(result.len() < 2 * KEPT + 300 && result.contains("bytes left out"));
    }
}
