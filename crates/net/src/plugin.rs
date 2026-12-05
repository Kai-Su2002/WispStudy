//! Running a plugin's tool (`wisp_core::plugin`): its command is started in the plugin's folder the way a terminal
//! would start it, given the call's arguments on its standard input as one JSON object, and what it prints is read
//! until it ends. It ends by itself, when it has run as long as it may, or when the person stops the answer it runs
//! for (`stop`); ended from here, everything it started goes with it. How the output is read is core's (`outcome`),
//! and so is telling which pictures it drew in its work folder (`plugin::drawn`).

use crate::mcp::shell;
use serde_json::Value;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wisp_core::plugin::{self, Output, Run};

/// As much of each stream as is kept: a program that prints without end is read to its end and not kept whole.
const KEPT_BYTES: usize = 512 * 1024;

/// How often a running program is looked at, and how long its output is waited for once it has ended (something it
/// started may still hold the stream open).
const LOOK: Duration = Duration::from_millis(20);
const LINGER: Duration = Duration::from_secs(1);

/// The runs under way, each under the id of the call it answers, with what stops it.
static RUNNING: Mutex<Vec<(String, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

/// Stop the runs that answer these calls: each ends as stopped. A call that is not running is nothing to stop.
pub fn stop(calls: &[String]) {
    let Ok(running) = RUNNING.lock() else { return };
    for (_, flag) in running.iter().filter(|(call, _)| calls.contains(call)) { flag.store(true, Ordering::Relaxed) }
}

/// End the program and everything it started: its commands run under a shell, and the code it runs may start more.
fn end(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill.exe").args(["/T", "/F", "/PID", &child.id().to_string()]).creation_flags(0x0800_0000).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    // It was started as the head of a process group of its own: the group goes. Signalled here, not through a `kill`
    // program, whose reading of a negative number is not the same everywhere: one that reads more than the group
    // (`-1` is every process the user may signal) took a Linux runner down with it. Never 0 or 1, whatever the id.
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(child.id()) && group > 1 {
        // SAFETY: `kill` only sends a signal; a negative id names the process group the run heads.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Read a stream to its end on a thread of its own, keeping its first `KEPT_BYTES`.
fn keep(mut stream: impl Read + Send + 'static) -> (Arc<Mutex<Vec<u8>>>, std::thread::JoinHandle<()>) {
    let kept = Arc::new(Mutex::new(Vec::new()));
    let into = kept.clone();
    let reader = std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(read) = stream.read(&mut chunk) {
            if read == 0 { break }
            if let Ok(mut kept) = into.lock() {
                let room = KEPT_BYTES.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..read.min(room)]);
            }
        }
    });
    (kept, reader)
}

/// Run a plugin's tool for the call `call` with `args`, in the environment `env` (`Run::env`): what it says to the
/// model, or why it failed with what it had printed.
pub fn run(run: &Run, args: &Value, env: &[(String, String)], call: &str) -> Result<String, String> {
    drawing(run, args, env, call).0
}

/// `run`, and the pictures the run wrote into its work folder, whether it succeeded or not: a figure saved before a
/// later line failed is still the figure.
pub fn drawing(run: &Run, args: &Value, env: &[(String, String)], call: &str) -> (Result<String, String>, Vec<PathBuf>) {
    if !run.dir.is_dir() { return (Err(format!("插件的文件夹 {} 不在了。", run.dir.display())), vec![]) }
    if let Err(err) = std::fs::create_dir_all(run.work_dir()) { return (Err(format!("无法建立插件的工作文件夹：{err}")), vec![]) }
    let before = plugin::pictures_in(&run.work_dir());
    let said = started(run, args, env, call);
    (said, plugin::drawn(&before, &plugin::pictures_in(&run.work_dir())))
}

fn started(run: &Run, args: &Value, env: &[(String, String)], call: &str) -> Result<String, String> {
    let line = run.command_line();
    let mut command = shell(&line);
    command.current_dir(&run.dir).envs(env.iter().map(|(name, value)| (name, value))).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|err| format!("无法启动插件的命令「{line}」：{err}"))?;
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        end(&mut child);
        return Err(format!("无法启动插件的命令「{line}」。"));
    };
    // Written beside the reading: a program that prints before it reads does not hold both up.
    let input = args.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let ((printed, printing), (errors, erring)) = (keep(stdout), keep(stderr));
    let flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut running) = RUNNING.lock() { running.push((call.to_string(), flag.clone())) }
    let deadline = Instant::now() + Duration::from_secs(run.timeout);
    let mut output = Output::default();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                output.status = status.code();
                break;
            }
            Ok(None) => {}
            Err(_) => break,
        }
        (output.stopped, output.timed_out) = (flag.load(Ordering::Relaxed), Instant::now() >= deadline);
        if output.stopped || output.timed_out { break }
        std::thread::sleep(LOOK);
    }
    if let Ok(mut running) = RUNNING.lock() { running.retain(|(_, known)| !Arc::ptr_eq(known, &flag)) }
    // Ended by itself, its output is there at once, unless something it left running still holds the stream.
    let waited = Instant::now();
    while output.status.is_some() && !(printing.is_finished() && erring.is_finished()) && waited.elapsed() < LINGER { std::thread::sleep(LOOK) }
    end(&mut child);
    let text = |kept: &Arc<Mutex<Vec<u8>>>| kept.lock().map(|kept| String::from_utf8_lossy(&kept).replace("\r\n", "\n")).unwrap_or_default();
    (output.stdout, output.stderr) = (text(&printed), text(&errors));
    plugin::outcome(&output, run.timeout)
}

/// What an interpreter says it is (`python3 --version`, `Rscript --version`): its first line, or why it could not be
/// asked. Started the way a plugin's command is, so it finds what a run would; given a few seconds.
pub fn probe(program: &str) -> Result<String, String> {
    let line = format!("{program} --version");
    let mut command = shell(&line);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|err| err.to_string())?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        end(&mut child);
        return Err("无法读取它的输出。".into());
    };
    let ((printed, printing), (errors, erring)) = (keep(stdout), keep(stderr));
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(LOOK),
            _ => break None,
        }
    };
    let waited = Instant::now();
    while !(printing.is_finished() && erring.is_finished()) && waited.elapsed() < LINGER { std::thread::sleep(LOOK) }
    end(&mut child);
    let text = |kept: &Arc<Mutex<Vec<u8>>>| kept.lock().map(|kept| String::from_utf8_lossy(&kept).to_string()).unwrap_or_default();
    // Python 2 and R write it on the error stream.
    let said = format!("{}\n{}", text(&printed), text(&errors));
    let first = said.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("").to_string();
    match status {
        None => Err("十五秒内没有回答。".into()),
        Some(status) if status.success() && !first.is_empty() => Ok(first),
        // A shell's word for a command it has not found: 127, and 9009 from `cmd`.
        Some(status) if first.is_empty() || matches!(status.code(), Some(127 | 9009)) => Err("没有找到这个程序：它不在 PATH 里，或者路径写错了。".into()),
        Some(_) => Err(first),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(command: &str, timeout: u64) -> (Run, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("wisp-plugin-run-{}", wisp_core::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        (Run { plugin: "p".into(), dir: dir.clone(), tool: "t".into(), command: command.into(), timeout, confirm: true, ..Run::default() }, dir)
    }

    #[test]
    fn a_tool_reads_its_arguments_and_its_output_is_the_result() {
        // The arguments come in on the standard input; the environment says where the run is.
        let (run, dir) = tool("cat; printf ' in %s for %s' \"$PWD\" \"$WISP_LIBRARY\"; ls -d work", 20);
        let said = super::run(&run, &json!({"text": "字"}), &run.env(Some("L-1"), None), "a").unwrap();
        assert!(said.starts_with("{\"text\":\"字\"} in ") && said.contains(dir.file_name().unwrap().to_str().unwrap()) && said.ends_with("for L-1work"), "{said}");
        // Another exit code than 0 is a failure, with what was printed on both streams.
        let (run, failing) = tool("echo partial; echo why >&2; exit 3", 20);
        assert_eq!(super::run(&run, &json!({}), &[], "b"), Err("程序以退出码 3 结束。\n\npartial\n\n[stderr]\nwhy".into()));
        let (run, gone) = tool("true", 20);
        std::fs::remove_dir_all(&gone).unwrap();
        assert!(super::run(&run, &json!({}), &[], "c").is_err());
        for dir in [dir, failing] { std::fs::remove_dir_all(dir).unwrap() }
    }

    #[test]
    fn a_run_that_takes_too_long_or_is_stopped_ends_with_what_it_started() {
        // What it started is in the background of a shell: it goes with the run, and what was printed by then stays.
        let (run, dir) = tool("echo started; (sleep 30; touch late) & sleep 30", 1);
        let began = Instant::now();
        assert_eq!(super::run(&run, &json!({}), &[], "slow"), Err("运行超过 1 秒，已被终止。\n\nstarted".into()));
        assert!(began.elapsed() < Duration::from_secs(10));
        let (run, stopped) = tool("sleep 30", 60);
        let stopper = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            stop(&["other".into()]);
            stop(&["mine".into()]);
        });
        let began = Instant::now();
        assert_eq!(super::run(&run, &json!({}), &[], "mine"), Err("用户中止了这次运行。".into()));
        assert!(began.elapsed() < Duration::from_secs(10) && RUNNING.lock().unwrap().iter().all(|(call, _)| call != "mine"));
        stopper.join().unwrap();
        for dir in [dir, stopped] { std::fs::remove_dir_all(dir).unwrap() }
    }

    #[test]
    fn the_pictures_a_run_draws_come_back_with_it() {
        let (run, dir) = tool("mkdir -p work/figs && printf old > work/old.png", 20);
        assert_eq!(drawing(&run, &json!({}), &[], "d").1, [dir.join("work/old.png")]);
        // The next run drew one and failed after: the new one is shown, the one already there is not.
        let again = Run { command: "printf v > work/figs/v.png; echo saved; exit 1".into(), ..run.clone() };
        let (said, drawn) = drawing(&again, &json!({}), &[], "e");
        assert!(said.is_err() && drawn == [dir.join("work/figs/v.png")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_interpreter_says_what_it_is() {
        assert_eq!(probe("printf 'Python 3.12.1\\n'; true"), Ok("Python 3.12.1".into()));
        assert_eq!(probe("echo 'R scripting front-end version 4.4.0' >&2; true"), Ok("R scripting front-end version 4.4.0".into()));
        assert_eq!(probe("/no/such/python"), Err("没有找到这个程序：它不在 PATH 里，或者路径写错了。".into()));
    }

    #[test]
    fn a_tool_that_leaves_something_running_still_answers() {
        // It ended; what it left behind holds its output open and is not waited for.
        let (run, dir) = tool("echo done; sleep 30 &", 20);
        let began = Instant::now();
        assert_eq!(super::run(&run, &json!({}), &[], "left"), Ok("done".into()));
        assert!(began.elapsed() < Duration::from_secs(10));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The plugin that comes with the app, run as the app runs it. Needs Python 3: `cargo test -p wisp_net -- --ignored execute_code`.
    #[test]
    #[ignore]
    fn execute_code_runs_python_and_shell() {
        let root = std::env::temp_dir().join(format!("wisp-plugin-builtin-{}", wisp_core::model::new_id("T")));
        plugin::install_builtin(&root).unwrap();
        let plugins = plugin::list(&root);
        let run = Run::of(&plugins[0], &plugins[0].tools[0], &plugin::Runtime::default());
        let call = |args: Value| super::run(&run, &args, &run.env(None, None), "builtin");
        assert_eq!(call(plugins[0].tools[0].example.clone().unwrap()), Ok("5050".into()));
        // It runs in the work folder, where what one run wrote the next one finds.
        assert_eq!(call(json!({"language": "python", "code": "open('kept.txt', 'w', encoding='utf-8').write('数据')\nprint('ok')"})), Ok("ok".into()));
        assert_eq!(call(json!({"language": "shell", "code": "cat kept.txt; basename \"$PWD\""})), Ok("数据work".into()));
        let failed = call(json!({"language": "python", "code": "print('before')\nraise SystemExit(4)"})).unwrap_err();
        assert!(failed.starts_with("程序以退出码 4 结束。") && failed.contains("before"), "{failed}");
        let traced = call(json!({"language": "python", "code": "1 / 0"})).unwrap_err();
        assert!(traced.contains("ZeroDivisionError"), "{traced}");
        assert!(call(json!({"language": "cobol", "code": "x"})).unwrap_err().contains("language"));
        assert!(call(json!({"language": "python", "code": " "})).unwrap_err().contains("code"));
        // A picture it writes is drawn by the run.
        let png = "import base64\nopen('fig.png', 'wb').write(base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg=='))";
        let (said, drawn) = drawing(&run, &json!({"language": "python", "code": png}), &run.env(None, None), "fig");
        assert!(said.is_ok() && drawn == [run.work_dir().join("fig.png")], "{said:?} {drawn:?}");
        // A package name that is no name is refused before anything is installed.
        let install = Run::of(&plugins[0], &plugins[0].tools[1], &plugin::Runtime::default());
        let refused = super::run(&install, &json!({"language": "python", "packages": ["--index-url=https://x"]}), &install.env(None, None), "i").unwrap_err();
        assert!(refused.contains("不是包名"), "{refused}");
        // The scripts it wrote are gone again.
        assert_eq!(std::fs::read_dir(run.work_dir().join(".runs")).unwrap().count(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }
}
