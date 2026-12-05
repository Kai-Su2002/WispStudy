//! 插件: tools the person adds to the assistant as programs of their own. A plugin is a folder under `plugins/` beside
//! the settings file with a `plugin.json`: its name, what it is for, and its tools, each a name, a description, the
//! JSON Schema of its arguments and the command that runs it. A call starts that command in the plugin's folder, writes
//! the arguments to its standard input as one JSON object, and reads what it prints as the result (`docs/PLUGINS.md`).
//!
//! A plugin runs a program on the person's computer, as the person: it is off until it is switched on in 设置 › 自定义 ›
//! 插件 (`Settings::plugins_on`), and a call of its tool is asked about every time unless its manifest says the tool
//! needs no asking. `execute_code`, which runs code a model wrote, is the one that comes with the app (`BUILTIN`, its
//! files in `crates/core/plugins/`), and the template a new plugin starts from (`create`).
//!
//! This is the side without a process: what a folder holds, what a run is given and how its output is read. The
//! command is run in `wisp_net::plugin`. `wisp` and `wisp mcp` know nothing of plugins.

use crate::connector::Tool;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The file that makes a folder a plugin.
pub const FILE: &str = "plugin.json";

/// The plugin that comes with the app, by its folder: it runs code the assistant wrote.
pub const BUILTIN: &str = "execute_code";

/// The built-in plugin's files, as the app writes them into its folder.
const BUILTIN_FILES: [(&str, &str); 3] = [
    (FILE, include_str!("../plugins/execute_code/plugin.json")),
    ("run.py", include_str!("../plugins/execute_code/run.py")),
    ("README.md", include_str!("../plugins/execute_code/README.md")),
];

/// How long a tool may run when its manifest does not say, and the longest it may ask for, in seconds.
const TIMEOUT: u64 = 60;
const LONGEST: u64 = 3600;

/// One tool of a plugin, as its manifest declares it.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    /// The command line that runs it on this system, started in the plugin's folder.
    pub command: String,
    /// Seconds it may run before it is stopped.
    pub timeout: u64,
    /// The person is asked before every run. Only a manifest that says `"confirm": false` runs unasked.
    pub confirm: bool,
    /// Arguments to try it with from its page.
    pub example: Option<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plugin {
    /// The folder's name: what the plugin is known by in the settings.
    pub folder: String,
    pub name: String,
    pub description: String,
    pub tools: Vec<PluginTool>,
    pub dir: PathBuf,
    /// The one the app brings and keeps as it is.
    pub builtin: bool,
    /// What is wrong with its manifest, a sentence each: a tool left out, or the whole of it unreadable.
    pub problems: Vec<String>,
}

/// The folder the plugins are kept in: beside the settings file.
pub fn folder(settings_file: &Path) -> PathBuf {
    settings_file.parent().unwrap_or(Path::new(".")).join("plugins")
}

/// Whether a tool may be called `name`: what every model service takes as a tool's name, and nothing the app's own
/// tables hold (a call is looked up among the outside tools first, so the same name would stand in the way of the app's).
fn name_problem(name: &str) -> Option<String> {
    let plain = name.len() <= 48 && name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !plain { return Some(format!("工具名「{name}」不能用：只能是小写字母、数字和下划线，以字母开头，最多 48 个字符。")) }
    let taken = name == crate::skill::TOOL || name == crate::tools::MORE || crate::tools::catalog().iter().any(|tool| tool.name == name);
    taken.then(|| format!("工具名「{name}」和 Wisp Study 自己的工具同名，换一个名字。"))
}

/// The command a manifest gives for the system `os` (`std::env::consts::OS`): one line for every system, or one a system.
fn command_for(command: &Value, os: &str) -> String {
    let line = match command {
        Value::String(line) => line.as_str(),
        Value::Object(by_system) => by_system.get(os).or_else(|| by_system.get("default")).and_then(Value::as_str).unwrap_or(""),
        _ => "",
    };
    line.trim().to_string()
}

/// A `plugin.json` on the system `os`: the plugin's name and description, its tools, and what is wrong with the tools
/// left out. An error when it is no manifest at all.
pub fn parse(text: &str, os: &str) -> Result<(String, String, Vec<PluginTool>, Vec<String>), String> {
    let manifest: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|err| format!("{FILE} 不是合法的 JSON：{err}"))?;
    if !manifest.is_object() { return Err(format!("{FILE} 应当是一个 JSON 对象。")) }
    let said = |value: &Value| value.as_str().map(str::trim).unwrap_or("").to_string();
    let (mut tools, mut problems): (Vec<PluginTool>, Vec<String>) = (vec![], vec![]);
    for declared in manifest["tools"].as_array().into_iter().flatten() {
        let name = said(&declared["name"]);
        if let Some(problem) = name_problem(&name) {
            problems.push(problem);
            continue;
        }
        if tools.iter().any(|known| known.name == name) {
            problems.push(format!("工具名「{name}」写了两次，只用第一个。"));
            continue;
        }
        let command = command_for(&declared["command"], os);
        if command.is_empty() {
            problems.push(format!("工具「{name}」没有写这个系统上的 command。"));
            continue;
        }
        // Both spellings: MCP's and the one model services use.
        let schema = [&declared["inputSchema"], &declared["input_schema"]].into_iter().find(|schema| schema.is_object()).cloned().unwrap_or_else(|| serde_json::json!({"type": "object", "properties": {}}));
        tools.push(PluginTool {
            name,
            description: said(&declared["description"]),
            input_schema: schema,
            command,
            timeout: declared["timeout"].as_u64().unwrap_or(TIMEOUT).clamp(1, LONGEST),
            confirm: declared["confirm"].as_bool().unwrap_or(true),
            example: Some(declared["example"].clone()).filter(Value::is_object),
        });
    }
    if tools.is_empty() && problems.is_empty() { problems.push(format!("{FILE} 的 tools 里还没有工具。")) }
    Ok((said(&manifest["name"]), said(&manifest["description"]), tools, problems))
}

fn read(dir: &Path, folder: String, text: &str, builtin: bool) -> Plugin {
    match parse(text, std::env::consts::OS) {
        Ok((name, description, tools, problems)) => Plugin { name: if name.is_empty() { folder.clone() } else { name }, folder, description, tools, dir: dir.to_path_buf(), builtin, problems },
        Err(problem) => Plugin { name: folder.clone(), folder, description: String::new(), tools: vec![], dir: dir.to_path_buf(), builtin, problems: vec![problem] },
    }
}

/// The plugins of `dir`: the built-in one first, as the app has it whether or not its folder is written yet, then the
/// folders that hold a `plugin.json`, by name. One whose manifest cannot be read is listed with why.
pub fn list(dir: &Path) -> Vec<Plugin> {
    let mut plugins: Vec<Plugin> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|entry| {
        let path = entry.path();
        let folder = path.file_name()?.to_string_lossy().into_owned();
        if folder == BUILTIN || folder.starts_with('.') { return None }
        let text = std::fs::read_to_string(path.join(FILE)).ok()?;
        Some(read(&path, folder, &text, false))
    }).collect();
    plugins.sort_by_key(|plugin| plugin.folder.to_lowercase());
    plugins.insert(0, read(&dir.join(BUILTIN), BUILTIN.into(), BUILTIN_FILES[0].1, true));
    plugins
}

/// Write the built-in plugin's files into its folder under `dir`, those that are not there as the app has them: it
/// is the app's, so a newer build brings its own. What else is in the folder (its work) stays.
pub fn install_builtin(dir: &Path) -> Result<PathBuf, String> {
    let to = dir.join(BUILTIN);
    let failed = |err: std::io::Error| format!("无法写入插件 {BUILTIN}：{err}");
    std::fs::create_dir_all(&to).map_err(failed)?;
    for (name, text) in BUILTIN_FILES {
        let file = to.join(name);
        if std::fs::read_to_string(&file).is_ok_and(|kept| kept == text) { continue }
        std::fs::write(&file, text).map_err(failed)?;
    }
    Ok(to)
}

/// A new plugin in `dir`, made from the built-in one: its files under a folder nothing has yet (`my-plugin`,
/// `my-plugin-2`, …), its one tool named after the folder so that it stands beside the one it was copied from. The
/// folder's name is returned; the person makes it their own from there.
pub fn create(dir: &Path) -> Result<String, String> {
    let failed = |err: std::io::Error| format!("无法新建插件：{err}");
    let taken: Vec<String> = list(dir).iter().flat_map(|plugin| plugin.tools.iter().map(|tool| tool.name.clone())).collect();
    let (folder, tool) = (1..).map(|n| if n == 1 { ("my-plugin".to_string(), "my_plugin".to_string()) } else { (format!("my-plugin-{n}"), format!("my_plugin_{n}")) })
        .find(|(folder, tool)| !dir.join(folder).exists() && !taken.contains(tool)).unwrap_or_default();
    let to = dir.join(&folder);
    std::fs::create_dir_all(&to).map_err(failed)?;
    for (name, text) in BUILTIN_FILES {
        let text = if name == FILE {
            let mut manifest: Value = serde_json::from_str(text).map_err(|err| format!("无法新建插件：{err}"))?;
            manifest["name"] = Value::String(folder.clone());
            manifest["description"] = Value::String(format!("从 {BUILTIN} 复制来的模板：改 {FILE} 和 run.py，做成你自己的工具。"));
            manifest["tools"][0]["name"] = Value::String(tool.clone());
            let mut text = serde_json::to_string_pretty(&manifest).map_err(|err| format!("无法新建插件：{err}"))?;
            text.push('\n');
            text
        } else {
            text.to_string()
        };
        std::fs::write(to.join(name), text).map_err(failed)?;
    }
    Ok(folder)
}

/// Where the plugins taken out of the folder are kept.
const REMOVED: &str = "removed";

/// Take the plugin in `dir` out of `folder`: its folder moves to `removed/` there, under a name nothing has yet.
/// Nothing is deleted; where it went is returned.
pub fn remove(folder: &Path, dir: &Path) -> Result<PathBuf, String> {
    let name = dir.file_name().map(|name| name.to_string_lossy().into_owned()).ok_or("这个路径没有名字。")?;
    if name == BUILTIN { return Err(format!("{BUILTIN} 是自带的插件，不能移除，可以关掉。")) }
    let kept = folder.join(REMOVED);
    let failed = |err: std::io::Error| format!("无法移除插件：{err}");
    std::fs::create_dir_all(&kept).map_err(failed)?;
    let to = (1..).map(|n| if n == 1 { kept.join(&name) } else { kept.join(format!("{name}-{n}")) }).find(|to| !to.exists()).unwrap_or_else(|| kept.join(&name));
    std::fs::rename(dir, &to).map_err(failed)?;
    Ok(to)
}

/// Put a plugin taken out back among those of `folder`, under the folder name it had.
pub fn restore(folder: &Path, removed: &Path, name: &str) -> Result<(), String> {
    let to = folder.join(name);
    if to.exists() { return Err(format!("已经有名为 {name} 的插件文件夹。")) }
    std::fs::rename(removed, to).map_err(|err| format!("无法恢复插件：{err}"))
}

/// One tool of a plugin as a call runs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The plugin's name, for the line the window shows.
    pub plugin: String,
    pub dir: PathBuf,
    pub tool: String,
    pub command: String,
    pub timeout: u64,
    pub confirm: bool,
}

impl Run {
    pub fn of(plugin: &Plugin, tool: &PluginTool) -> Run {
        Run { plugin: plugin.name.clone(), dir: plugin.dir.clone(), tool: tool.name.clone(), command: tool.command.clone(), timeout: tool.timeout, confirm: tool.confirm }
    }

    /// The folder a plugin keeps its own files in, made before a run.
    pub fn work_dir(&self) -> PathBuf {
        self.dir.join("work")
    }

    /// What a run finds in its environment: the tool called, the plugin's folder and the folder for its files, the
    /// library the conversation is in and where `wisp` is (each empty when there is none). And that Python reads and
    /// writes UTF-8 whatever the system's own encoding is: the arguments are written and the output read as that.
    pub fn env(&self, library: Option<&str>, wisp: Option<&Path>) -> Vec<(String, String)> {
        let path = |path: &Path| path.display().to_string();
        vec![
            ("WISP_TOOL".into(), self.tool.clone()),
            ("WISP_PLUGIN_DIR".into(), path(&self.dir)),
            ("WISP_WORK_DIR".into(), path(&self.work_dir())),
            ("WISP_LIBRARY".into(), library.unwrap_or("").to_string()),
            ("WISP_CLI".into(), wisp.map(path).unwrap_or_default()),
            ("PYTHONIOENCODING".into(), "utf-8".into()),
            ("PYTHONUTF8".into(), "1".into()),
        ]
    }
}

/// The tools of the plugins switched on (`on`: their folders), as a model is told of them, each with what a call of
/// it runs. A plugin's tool is called by the name its manifest gives it; of two tools of one name the first stays.
pub fn tools(plugins: &[Plugin], on: &[String]) -> Vec<(Tool, Run)> {
    let mut tools: Vec<(Tool, Run)> = vec![];
    for plugin in plugins.iter().filter(|plugin| on.contains(&plugin.folder)) {
        for tool in &plugin.tools {
            if tools.iter().any(|(known, _)| known.name == tool.name) { continue }
            tools.push((Tool { name: tool.name.clone(), tool: tool.name.clone(), description: tool.description.clone(), input_schema: tool.input_schema.clone(), read_only: !tool.confirm }, Run::of(plugin, tool)));
        }
    }
    tools
}

/// The most lines of a call the card that asks shows; a call longer than that says how much is not shown.
const SHOWN_LINES: usize = 1000;

/// A call's arguments for the card that asks, as the person is to read them before saying yes: one line an argument,
/// and a text of several lines (the code to run) line by line under its name, as written and not as JSON escapes it.
pub fn details(args: &Value) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    let Some(given) = args.as_object() else { return serde_json::to_string_pretty(args).unwrap_or_default().lines().map(str::to_string).collect() };
    // Short arguments first, then the long texts, each group by name: the order a JSON object keeps its keys in
    // depends on how serde_json was built.
    let mut given: Vec<(&String, &Value)> = given.iter().collect();
    given.sort_by_key(|(name, _)| *name);
    let (long, short): (Vec<_>, Vec<_>) = given.into_iter().partition(|(_, value)| value.as_str().is_some_and(|text| text.contains('\n')));
    for (name, value) in short {
        match value {
            Value::String(text) => lines.push(format!("{name}: {text}")),
            Value::Array(_) | Value::Object(_) => {
                lines.push(format!("{name}:"));
                lines.extend(serde_json::to_string_pretty(value).unwrap_or_default().lines().map(str::to_string));
            }
            plain => lines.push(format!("{name}: {plain}")),
        }
    }
    for (name, value) in long {
        lines.push(format!("{name}:"));
        lines.extend(value.as_str().unwrap_or("").replace("\r\n", "\n").replace('\t', "    ").lines().map(str::to_string));
    }
    if lines.len() > SHOWN_LINES {
        let more = lines.len() - SHOWN_LINES;
        lines.truncate(SHOWN_LINES);
        lines.push(format!("（还有 {more} 行没有显示）"));
    }
    lines
}

/// The call as the window words it: the plugin, the tool, and the short arguments.
pub fn line(run: &Run, args: &Value) -> String {
    let mut given: Vec<(&String, &Value)> = args.as_object().into_iter().flatten().collect();
    given.sort_by_key(|(name, _)| *name);
    let mut said: Vec<String> = given.iter().filter_map(|(_, value)| match value {
        Value::String(text) if !text.contains('\n') && !text.trim().is_empty() => Some(text.trim().chars().take(60).collect()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }).take(3).collect();
    // How much code there is to run, where there is some.
    said.extend(given.iter().filter_map(|(_, value)| value.as_str()).find(|text| text.contains('\n')).map(|text| format!("{} 行", text.lines().count())));
    let tool = if run.plugin == run.tool { run.tool.clone() } else { format!("{} · {}", run.plugin, run.tool) };
    if said.is_empty() { tool } else { format!("{tool}：{}", said.join(" · ")) }
}

/// How a run ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    /// The exit code; none when the program was ended from outside.
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// It ran longer than it may and was stopped.
    pub timed_out: bool,
    /// The person stopped the answer it ran for.
    pub stopped: bool,
}

/// As much of a run's output as a model is given: the start and the end of what was printed, and of what went to the
/// error stream mostly the end, where the reason stands.
const OUT_CHARS: usize = 20_000;
const ERR_CHARS: usize = 8_000;

/// `text` within `most` characters: its first `head` of them and the rest from its end, with what was left out counted.
fn within(text: &str, most: usize, head: usize) -> String {
    let text = text.trim_end();
    let count = text.chars().count();
    if count <= most { return text.to_string() }
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - (most - head)).collect();
    format!("{start}\n…（中间省略了 {} 个字符）…\n{end}", count - most)
}

/// What a run says to the model, and whether it failed: what the program printed, with what it wrote to its error
/// stream after it. A program that ended with another code than 0, ran too long or was stopped has failed, and the
/// model reads why with whatever it had printed by then.
pub fn outcome(output: &Output, timeout: u64) -> Result<String, String> {
    let (printed, errors) = (within(&output.stdout, OUT_CHARS, OUT_CHARS * 3 / 5), within(&output.stderr, ERR_CHARS, ERR_CHARS / 4));
    let mut parts: Vec<String> = vec![];
    if !printed.trim().is_empty() { parts.push(printed) }
    if !errors.trim().is_empty() { parts.push(if parts.is_empty() && output.status == Some(0) { errors } else { format!("[stderr]\n{errors}") }) }
    let body = parts.join("\n\n");
    let failed = |why: String| Err(if body.is_empty() { why } else { format!("{why}\n\n{body}") });
    if output.stopped { return failed("用户中止了这次运行。".into()) }
    if output.timed_out { return failed(format!("运行超过 {timeout} 秒，已被终止。")) }
    match output.status {
        Some(0) => Ok(if body.is_empty() { "运行完成，没有输出。".into() } else { body }),
        Some(code) => failed(format!("程序以退出码 {code} 结束。")),
        None => failed("程序被系统终止了。".into()),
    }
}

/// The first line of a failure, for the window's line of the call: the rest is the program's own output.
pub fn headline(failure: &str) -> String {
    failure.lines().next().unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_built_in_plugin_is_one_tool_that_asks() {
        let (name, description, tools, problems) = parse(BUILTIN_FILES[0].1, "macos").unwrap();
        assert_eq!((name.as_str(), problems.len(), tools.len()), (BUILTIN, 0, 1));
        assert!(!description.is_empty());
        let tool = &tools[0];
        assert_eq!((tool.name.as_str(), tool.command.as_str(), tool.confirm, tool.timeout), (BUILTIN, "python3 run.py", true, 300));
        assert_eq!(tool.input_schema["required"], json!(["language", "code"]));
        assert_eq!(parse(BUILTIN_FILES[0].1, "windows").unwrap().2[0].command, "python run.py");
        // What its page tries it with fits its schema.
        let example = tool.example.as_ref().unwrap();
        assert!(example["code"].is_string() && tool.input_schema["properties"]["language"]["enum"].as_array().unwrap().contains(&example["language"]));
    }

    #[test]
    fn a_manifest_is_read_tool_by_tool() {
        let text = r#"{"name": "stats", "description": " 统计 ", "tools": [
            {"name": "word_count", "description": "数字数", "input_schema": {"type": "object", "properties": {"text": {"type": "string"}}}, "command": "python3 count.py", "confirm": false, "timeout": 99999},
            {"name": "Bad-Name", "command": "x"},
            {"name": "get_paper", "command": "x"},
            {"name": "word_count", "command": "again"},
            {"name": "only_windows", "command": {"windows": "run.bat"}},
            {"name": "plain", "command": {"default": "sh run.sh", "windows": "run.bat"}, "example": {"a": 1}}
        ]}"#;
        let (name, description, tools, problems) = parse(text, "linux").unwrap();
        assert_eq!((name.as_str(), description.as_str()), ("stats", "统计"));
        assert_eq!(tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["word_count", "plain"]);
        assert_eq!((tools[0].confirm, tools[0].timeout, tools[0].command.as_str()), (false, LONGEST, "python3 count.py"));
        assert_eq!(tools[0].input_schema["properties"]["text"]["type"], "string");
        // Nothing said: asked about, a minute, no arguments.
        assert_eq!((tools[1].confirm, tools[1].timeout, tools[1].command.as_str(), tools[1].example.clone()), (true, TIMEOUT, "sh run.sh", Some(json!({"a": 1}))));
        assert_eq!(tools[1].input_schema, json!({"type": "object", "properties": {}}));
        assert_eq!(problems.len(), 4);
        assert!(problems[0].contains("Bad-Name") && problems[1].contains("同名") && problems[2].contains("两次") && problems[3].contains("only_windows"));
        assert_eq!(parse(text, "windows").unwrap().2.iter().map(|tool| tool.command.as_str()).collect::<Vec<_>>(), ["python3 count.py", "run.bat", "run.bat"]);
        assert!(parse("[]", "linux").is_err() && parse("{", "linux").is_err());
        assert_eq!(parse("{}", "linux").unwrap().3.len(), 1);
    }

    #[test]
    fn plugins_are_listed_made_from_the_template_and_taken_out() {
        let root = std::env::temp_dir().join(format!("wisp-plugins-{}", crate::model::new_id("T")));
        let dir = root.join("plugins");
        // Nothing on disk yet: the built-in one is listed all the same, and nothing was written for that.
        let listed = list(&dir);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].builtin && listed[0].folder == BUILTIN && listed[0].problems.is_empty() && !dir.exists());
        // Switched on, its files are there; changed, they are the app's again, and its work stays.
        let built = install_builtin(&dir).unwrap();
        std::fs::create_dir_all(built.join("work")).unwrap();
        std::fs::write(built.join("work/kept.csv"), "1").unwrap();
        std::fs::write(built.join("run.py"), "changed").unwrap();
        install_builtin(&dir).unwrap();
        assert!(std::fs::read_to_string(built.join("run.py")).unwrap().contains("WISP_WORK_DIR") && built.join("work/kept.csv").is_file());
        // A copy of it is a plugin of its own, with a tool of another name.
        assert_eq!(create(&dir), Ok("my-plugin".into()));
        assert_eq!(create(&dir), Ok("my-plugin-2".into()));
        std::fs::create_dir_all(dir.join("broken")).unwrap();
        std::fs::write(dir.join("broken").join(FILE), "{").unwrap();
        std::fs::create_dir_all(dir.join("no-manifest")).unwrap();
        let listed = list(&dir);
        assert_eq!(listed.iter().map(|plugin| plugin.folder.as_str()).collect::<Vec<_>>(), [BUILTIN, "broken", "my-plugin", "my-plugin-2"]);
        assert_eq!(listed[2].tools[0].name, "my_plugin");
        assert_eq!(listed[3].tools[0].name, "my_plugin_2");
        assert!(listed[1].tools.is_empty() && listed[1].problems.len() == 1 && !listed[2].builtin && dir.join("my-plugin/run.py").is_file());
        // Only those switched on give the assistant tools.
        assert!(tools(&listed, &[]).is_empty());
        let on = tools(&listed, &[BUILTIN.into(), "my-plugin-2".into(), "broken".into()]);
        assert_eq!(on.iter().map(|(tool, run)| (tool.name.as_str(), run.dir.clone(), tool.read_only)).collect::<Vec<_>>(), [(BUILTIN, dir.join(BUILTIN), false), ("my_plugin_2", dir.join("my-plugin-2"), false)]);
        // Taken out, it is no plugin any more, and nothing is lost; the built-in one stays.
        let kept = remove(&dir, &dir.join("my-plugin")).unwrap();
        assert!(kept == dir.join("removed/my-plugin") && kept.join(FILE).is_file() && list(&dir).len() == 3);
        assert!(remove(&dir, &dir.join(BUILTIN)).is_err());
        assert_eq!(restore(&dir, &kept, "my-plugin"), Ok(()));
        assert!(restore(&dir, &dir.join("removed"), "my-plugin").is_err() && list(&dir).len() == 4);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_run_is_told_where_it_is() {
        let run = Run { plugin: "p".into(), dir: PathBuf::from("/plugins/p"), tool: "t".into(), command: "x".into(), timeout: 5, confirm: true };
        let env = run.env(Some("L-1"), None);
        let value = |name: &str| env.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str());
        assert_eq!((value("WISP_TOOL"), value("WISP_LIBRARY"), value("WISP_CLI")), (Some("t"), Some("L-1"), Some("")));
        assert_eq!(value("WISP_WORK_DIR").map(PathBuf::from), Some(PathBuf::from("/plugins/p").join("work")));
        assert_eq!(run.env(None, Some(Path::new("/app/wisp"))).iter().filter(|(name, _)| name == "WISP_LIBRARY" || name == "WISP_CLI").map(|(_, value)| value.as_str()).collect::<Vec<_>>(), ["", "/app/wisp"]);
    }

    #[test]
    fn the_card_shows_the_code_as_written() {
        let args = json!({"code": "import math\n\tprint(math.pi)\r\nprint(\"é\")", "language": "python", "limit": 3, "deep": {"a": [1]}});
        assert_eq!(details(&args), ["deep:", "{", "  \"a\": [", "    1", "  ]", "}", "language: python", "limit: 3", "code:", "import math", "    print(math.pi)", "print(\"é\")"]);
        let run = Run { plugin: BUILTIN.into(), dir: PathBuf::new(), tool: BUILTIN.into(), command: String::new(), timeout: 5, confirm: true };
        assert_eq!(line(&run, &args), "execute_code：python · 3 · 3 行");
        assert_eq!(line(&Run { plugin: "统计".into(), ..run.clone() }, &json!({})), "统计 · execute_code");
        // A long call says what it does not show.
        let long = details(&json!({"code": "x\n".repeat(SHOWN_LINES + 5)}));
        assert_eq!((long.len(), long.last().map(String::as_str)), (SHOWN_LINES + 1, Some("（还有 6 行没有显示）")));
        assert_eq!(details(&json!("bare")), ["\"bare\""]);
    }

    #[test]
    fn a_run_is_read_by_how_it_ended() {
        let ended = |status: Option<i32>, stdout: &str, stderr: &str| Output { status, stdout: stdout.into(), stderr: stderr.into(), ..Output::default() };
        assert_eq!(outcome(&ended(Some(0), "5050\n", ""), 60), Ok("5050".into()));
        assert_eq!(outcome(&ended(Some(0), "", ""), 60), Ok("运行完成，没有输出。".into()));
        // A warning beside the answer is marked; alone, it is the answer.
        assert_eq!(outcome(&ended(Some(0), "ok", "DeprecationWarning"), 60), Ok("ok\n\n[stderr]\nDeprecationWarning".into()));
        assert_eq!(outcome(&ended(Some(0), "", "note"), 60), Ok("note".into()));
        assert_eq!(outcome(&ended(Some(1), "partial", "Traceback\nZeroDivisionError"), 60), Err("程序以退出码 1 结束。\n\npartial\n\n[stderr]\nTraceback\nZeroDivisionError".into()));
        assert_eq!(outcome(&ended(Some(2), "", ""), 60), Err("程序以退出码 2 结束。".into()));
        assert_eq!(outcome(&Output { timed_out: true, ..ended(None, "so far", "") }, 7), Err("运行超过 7 秒，已被终止。\n\nso far".into()));
        assert_eq!(outcome(&Output { stopped: true, timed_out: true, ..ended(None, "", "") }, 7), Err("用户中止了这次运行。".into()));
        assert_eq!(outcome(&ended(None, "", ""), 7), Err("程序被系统终止了。".into()));
        assert_eq!(headline("程序以退出码 1 结束。\n\npartial"), "程序以退出码 1 结束。");
        // A flood is cut in its middle, and never inside a character.
        let flood = outcome(&ended(Some(0), &"文".repeat(OUT_CHARS + 100), ""), 60).unwrap();
        assert!(flood.contains("中间省略了 100 个字符") && flood.chars().filter(|c| *c == '文').count() == OUT_CHARS);
    }
}
