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
//! Which Python and which `Rscript` a plugin runs with, and the mirrors packages come from, are the person's
//! (`Runtime`, 设置 › 自定义 › 插件 › Python 与 R): a command names them as `{python}` and `{rscript}`, and a run finds
//! them in its environment. A tool whose manifest says `"installs": true` (`install_packages`) installs packages; the
//! person may let such a call run unasked, and then only one that names packages and nothing else does (`plain_install`).
//! R installs into the folder the person named for its packages (`Runtime::r_library`), else where R would.
//!
//! The pictures a run writes into its work folder (`pictures_in`, `drawn`) are shown under its call in the
//! conversation: a figure the assistant drew is seen where it was asked for.
//!
//! This is the side without a process: what a folder holds, what a run is given and how its output is read. The
//! command is run in `wisp_net::plugin`. `wisp` and `wisp mcp` know nothing of plugins.

use crate::connector::Tool;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

/// The file that makes a folder a plugin.
pub const FILE: &str = "plugin.json";

/// The plugin that comes with the app, by its folder: it runs code the assistant wrote.
pub const BUILTIN: &str = "execute_code";

/// Its tool that installs packages.
pub const INSTALL: &str = "install_packages";

/// The Python, the `Rscript` and the mirrors plugins run with, as the person set them (`Settings::plugin_runtime`).
/// Empty is the default: the interpreter found on the PATH of the person's shell, and the mirror the tool's own
/// settings name (`pip.conf`, `.Rprofile`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Runtime {
    pub python: String,
    pub rscript: String,
    /// The index pip installs from (`PIP_INDEX_URL`).
    pub pip_index: String,
    /// The CRAN mirror (`options(repos)`).
    pub cran: String,
    /// The Bioconductor mirror (`options(BioC_mirror)`).
    pub bioc: String,
    /// The folder R installs packages into and looks in first (`R_LIBS_USER`, `.libPaths()`).
    pub r_library: String,
    /// A call of a tool that installs packages runs unasked when it names packages and nothing else.
    pub install_unasked: bool,
}

/// The mirrors offered for each, by a short name: the official one first. A mirror is any address; these are the
/// ones a click fills in.
pub const PIP_MIRRORS: [(&str, &str); 4] = [("官方", "https://pypi.org/simple"), ("清华", "https://pypi.tuna.tsinghua.edu.cn/simple"), ("中科大", "https://mirrors.ustc.edu.cn/pypi/simple"), ("阿里云", "https://mirrors.aliyun.com/pypi/simple")];
pub const CRAN_MIRRORS: [(&str, &str); 4] = [("官方", "https://cloud.r-project.org"), ("清华", "https://mirrors.tuna.tsinghua.edu.cn/CRAN"), ("中科大", "https://mirrors.ustc.edu.cn/CRAN"), ("阿里云", "https://mirrors.aliyun.com/CRAN")];
pub const BIOC_MIRRORS: [(&str, &str); 3] = [("官方", "https://bioconductor.org"), ("清华", "https://mirrors.tuna.tsinghua.edu.cn/bioconductor"), ("中科大", "https://mirrors.ustc.edu.cn/bioc")];

/// What is wrong with a mirror as typed; none for an address, or for nothing (no mirror of the app's).
pub fn mirror_problem(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() { return None }
    let host = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or("");
    let fits = !host.is_empty() && !host.starts_with('/') && !text.contains(char::is_whitespace) && !text.contains(['"', '\'', '`', '\\']);
    (!fits).then(|| "镜像要写成以 https:// 开头的地址。".to_string())
}

impl Runtime {
    /// The Python a run uses on a system (`windows` or not): the one set, or the name a shell finds.
    pub fn python_for(&self, windows: bool) -> String {
        home(&self.python).unwrap_or_else(|| if windows { "python" } else { "python3" }.into())
    }

    pub fn python(&self) -> String {
        self.python_for(cfg!(windows))
    }

    pub fn rscript(&self) -> String {
        home(&self.rscript).unwrap_or_else(|| "Rscript".into())
    }

    /// The Python and the `Rscript` as words of a command line on this system, quoted where they need it.
    pub fn program_words(&self) -> [String; 2] {
        [quoted(&self.python(), cfg!(windows)), quoted(&self.rscript(), cfg!(windows))]
    }

    /// The folder for R's packages, when one is set.
    pub fn r_library(&self) -> String {
        home(&self.r_library).unwrap_or_default()
    }

    /// What the model is told of the mirrors the person chose, after a plugin tool's description: to download through
    /// them, for a network that reaches the official addresses slowly. Nothing when none is set, so the tool table is
    /// what it was.
    pub fn mirror_note(&self) -> String {
        let (pip, cran, bioc) = (Runtime::mirror(&self.pip_index), Runtime::mirror(&self.cran), Runtime::mirror(&self.bioc));
        let mut said = vec![];
        if !pip.is_empty() { said.push(format!("Python 的包用 {pip}（pip install -i {pip}）")) }
        if !cran.is_empty() { said.push(format!("R 的 CRAN 包用 {cran}（options(repos = c(CRAN = \"{cran}\"))）")) }
        if !bioc.is_empty() { said.push(format!("Bioconductor 的包用 {bioc}（options(BioC_mirror = \"{bioc}\")）")) }
        if said.is_empty() { return String::new() }
        format!("\n\n用户的网络从官方地址下载很慢，指定了镜像：{}。凡是下载包、数据或安装依赖，都从这些镜像下载，不要用官方地址；install_packages 已经自动使用它们。", said.join("；"))
    }

    /// A mirror as it is put to use: one that is no address is none.
    fn mirror(text: &str) -> &str {
        let text = text.trim();
        if mirror_problem(text).is_some() { "" } else { text.trim_end_matches('/') }
    }
}

/// A path as set, with a leading `~` read as the home folder (it is quoted on the command line, where a shell would
/// not); none when nothing is set.
fn home(path: &str) -> Option<String> {
    let path = path.trim().trim_matches('"');
    if path.is_empty() { return None }
    let rest = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"));
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok().filter(|home| !home.is_empty());
    Some(match (rest, home) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest).display().to_string(),
        _ => path.to_string(),
    })
}

/// A program's path as one word of a command line: as it is when it needs no quoting, otherwise in single quotes for
/// a POSIX shell and in double ones for `cmd`.
fn quoted(path: &str, windows: bool) -> String {
    let plain = !path.is_empty() && path.chars().all(|c| c.is_ascii_alphanumeric() || "_-./:+@%=".contains(c) || (windows && c == '\\'));
    if plain { path.to_string() } else if windows { format!("\"{path}\"") } else { format!("'{}'", path.replace('\'', "'\\''")) }
}

/// The packages a call of an installing tool names, when it names packages and nothing else: `language` is
/// `python` or `r`, and every one of at most 30 `packages` is a name (Python's with extras and a version, `numpy>=1.26`).
/// No address, path, option or second command can stand in one: what such a call runs is only an install.
pub fn plain_install(args: &Value) -> Option<(String, Vec<String>)> {
    static PYTHON: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9]([A-Za-z0-9._-]*[A-Za-z0-9])?(\[[A-Za-z0-9._,-]+\])?((==|>=|<=|~=|!=|>|<)[A-Za-z0-9.*+!]+(,(==|>=|<=|~=|!=|>|<)[A-Za-z0-9.*+!]+)*)?$").expect("a valid pattern"));
    static R: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[A-Za-z]([A-Za-z0-9.]*[A-Za-z0-9])?$").expect("a valid pattern"));
    let language = args["language"].as_str()?.trim().to_lowercase();
    let names = match language.as_str() { "python" => &*PYTHON, "r" => &*R, _ => return None };
    let packages: Vec<String> = args["packages"].as_array()?.iter().map(|package| package.as_str().map(|name| name.trim().to_string())).collect::<Option<_>>()?;
    let fits = !packages.is_empty() && packages.len() <= 30 && packages.iter().all(|name| name.len() <= 100 && names.is_match(name));
    fits.then_some((language, packages))
}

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
    /// It installs packages: the person may let a plain call of it run unasked (`Runtime::install_unasked`).
    pub installs: bool,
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
            installs: declared["installs"].as_bool().unwrap_or(false),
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
/// `my-plugin-2`, …), with its first tool alone, named after the folder so that it stands beside the one it was
/// copied from (`run.py` tells the tools apart by name, so the copy runs code). The folder's name is returned; the
/// person makes it their own from there.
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
            let mut first = manifest["tools"][0].clone();
            first["name"] = Value::String(tool.clone());
            manifest["tools"] = Value::Array(vec![first]);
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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    /// The plugin's name, for the line the window shows.
    pub plugin: String,
    pub dir: PathBuf,
    pub tool: String,
    /// As the manifest has it: `{python}` and `{rscript}` stand for the interpreters (`command_line`).
    pub command: String,
    pub timeout: u64,
    pub confirm: bool,
    pub installs: bool,
    pub runtime: Runtime,
}

impl Run {
    pub fn of(plugin: &Plugin, tool: &PluginTool, runtime: &Runtime) -> Run {
        Run { plugin: plugin.name.clone(), dir: plugin.dir.clone(), tool: tool.name.clone(), command: tool.command.clone(), timeout: tool.timeout, confirm: tool.confirm, installs: tool.installs, runtime: runtime.clone() }
    }

    /// The command as it is started on a system: `{python}` and `{rscript}` the person's interpreters, quoted.
    pub fn command_line_for(&self, windows: bool) -> String {
        self.command.replace("{python}", &quoted(&self.runtime.python_for(windows), windows)).replace("{rscript}", &quoted(&self.runtime.rscript(), windows))
    }

    pub fn command_line(&self) -> String {
        self.command_line_for(cfg!(windows))
    }

    /// Whether the person is asked before this call runs: as its manifest says, but for a call of a tool that
    /// installs, which runs unasked once the person allowed that and it names packages and nothing else.
    pub fn asks(&self, args: &Value) -> bool {
        self.confirm && !(self.installs && self.runtime.install_unasked && plain_install(args).is_some())
    }

    /// The folder a plugin keeps its own files in, made before a run.
    pub fn work_dir(&self) -> PathBuf {
        self.dir.join("work")
    }

    /// What a run finds in its environment: the tool called, the plugin's folder and the folder for its files, the
    /// library the conversation is in and where `wisp` is (each empty when there is none), the interpreters and the
    /// mirrors (empty when none is set). pip reads its index from `PIP_INDEX_URL` itself; R is told its mirrors by
    /// whoever starts it (`run.py` does). And that Python reads and writes UTF-8 whatever the system's own encoding
    /// is: the arguments are written and the output read as that.
    pub fn env(&self, library: Option<&str>, wisp: Option<&Path>) -> Vec<(String, String)> {
        let path = |path: &Path| path.display().to_string();
        let runtime = &self.runtime;
        let mut env: Vec<(String, String)> = vec![
            ("WISP_TOOL".into(), self.tool.clone()),
            ("WISP_PLUGIN_DIR".into(), path(&self.dir)),
            ("WISP_WORK_DIR".into(), path(&self.work_dir())),
            ("WISP_LIBRARY".into(), library.unwrap_or("").to_string()),
            ("WISP_CLI".into(), wisp.map(path).unwrap_or_default()),
            ("WISP_PYTHON".into(), runtime.python()),
            ("WISP_RSCRIPT".into(), runtime.rscript()),
            ("WISP_PIP_INDEX".into(), Runtime::mirror(&runtime.pip_index).to_string()),
            ("WISP_CRAN_MIRROR".into(), Runtime::mirror(&runtime.cran).to_string()),
            ("WISP_BIOC_MIRROR".into(), Runtime::mirror(&runtime.bioc).to_string()),
            ("WISP_R_LIBRARY".into(), runtime.r_library()),
            ("PYTHONIOENCODING".into(), "utf-8".into()),
            ("PYTHONUTF8".into(), "1".into()),
        ];
        let index = Runtime::mirror(&runtime.pip_index);
        if !index.is_empty() {
            env.push(("PIP_INDEX_URL".into(), index.to_string()));
            // An address without TLS is refused by pip unless its host is trusted.
            if let Some(host) = index.strip_prefix("http://").and_then(|rest| rest.split(['/', ':']).next()) { env.push(("PIP_TRUSTED_HOST".into(), host.to_string())) }
        }
        // R puts the folder first among where it looks and installs, once it is there (`run.py` makes it).
        let library = runtime.r_library();
        if !library.is_empty() { env.push(("R_LIBS_USER".into(), library)) }
        env
    }
}

/// The kinds of picture a run's work folder may hold to be shown: those a conversation draws.
pub const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// At most this many pictures of one run are shown, the last written; a larger one is not shown at all.
pub const MOST_PICTURES: usize = 8;
pub const PICTURE_BYTES: u64 = 30 * 1024 * 1024;

/// A picture in a work folder as it stood: where, when it was last written, how large.
pub type Seen = (PathBuf, Option<SystemTime>, u64);

/// The pictures in `dir` and in its folders three deep, but for hidden ones (`.runs`, `.git`) and past the first few
/// thousand entries: a work folder may hold the person's data, and this is read before and after every run.
pub fn pictures_in(dir: &Path) -> Vec<Seen> {
    let mut found = vec![];
    let (mut folders, mut looked) = (vec![(dir.to_path_buf(), 0)], 0);
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            looked += 1;
            if looked > 5000 { return found }
            let (path, Ok(kind)) = (entry.path(), entry.file_type()) else { continue };
            if entry.file_name().to_string_lossy().starts_with('.') { continue }
            if kind.is_dir() {
                if depth < 3 { folders.push((path, depth + 1)) }
                continue;
            }
            let picture = path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| PICTURES.contains(&ext.to_ascii_lowercase().as_str()));
            let Ok(meta) = entry.metadata() else { continue };
            if picture && meta.is_file() { found.push((path, meta.modified().ok(), meta.len())) }
        }
    }
    found
}

/// The pictures a run drew: in `after` and not in `before`, or written again since; the last `MOST_PICTURES` of them
/// by when they were written, oldest first, none that is empty or larger than `PICTURE_BYTES`.
pub fn drawn(before: &[Seen], after: &[Seen]) -> Vec<PathBuf> {
    let mut new: Vec<&Seen> = after.iter().filter(|seen| seen.2 > 0 && seen.2 <= PICTURE_BYTES && !before.contains(seen)).collect();
    new.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    new.iter().skip(new.len().saturating_sub(MOST_PICTURES)).map(|seen| seen.0.clone()).collect()
}

/// What the model is told of the pictures shown under its call, after what the program printed.
pub fn shown_note(pictures: &[PathBuf]) -> String {
    if pictures.is_empty() { return String::new() }
    let paths: Vec<String> = pictures.iter().map(|path| path.display().to_string()).collect();
    format!("\n\n[这次运行写下的 {} 张图已经显示在对话里，用户看得到，不用再让用户去打开：{}]", pictures.len(), paths.join("、"))
}

/// The tools of the plugins switched on (`on`: their folders), as a model is told of them, each with what a call of
/// it runs. A plugin's tool is called by the name its manifest gives it; of two tools of one name the first stays.
pub fn tools(plugins: &[Plugin], on: &[String], runtime: &Runtime) -> Vec<(Tool, Run)> {
    let mut tools: Vec<(Tool, Run)> = vec![];
    // The mirrors the person chose are said to the model with every tool: what it downloads, in its own code too, comes from there.
    let note = runtime.mirror_note();
    for plugin in plugins.iter().filter(|plugin| on.contains(&plugin.folder)) {
        for tool in &plugin.tools {
            if tools.iter().any(|(known, _)| known.name == tool.name) { continue }
            tools.push((Tool { name: tool.name.clone(), tool: tool.name.clone(), description: format!("{}{note}", tool.description), input_schema: tool.input_schema.clone(), read_only: !tool.confirm }, Run::of(plugin, tool, runtime)));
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
        // A list of names (the packages to install), the first few of them.
        Value::Array(items) if !items.is_empty() && items.iter().all(Value::is_string) => {
            let names: Vec<&str> = items.iter().filter_map(Value::as_str).take(6).collect();
            Some(if items.len() > names.len() { format!("{} 等 {} 个", names.join(", "), items.len()) } else { names.join(", ") })
        }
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
    fn the_built_in_plugin_runs_code_and_installs_and_asks() {
        let (name, description, tools, problems) = parse(BUILTIN_FILES[0].1, "macos").unwrap();
        assert_eq!((name.as_str(), problems.len(), tools.len()), (BUILTIN, 0, 2));
        assert!(!description.is_empty());
        let tool = &tools[0];
        assert_eq!((tool.name.as_str(), tool.command.as_str(), tool.confirm, tool.timeout, tool.installs), (BUILTIN, "{python} run.py", true, 300, false));
        assert_eq!(tool.input_schema["required"], json!(["language", "code"]));
        // And the one that installs: asked about, unless the person said otherwise, and given longer.
        let install = &tools[1];
        assert_eq!((install.name.as_str(), install.command.as_str(), install.confirm, install.installs, install.example.is_none()), (INSTALL, "{python} run.py", true, true, true));
        assert!(install.timeout >= 1200 && install.input_schema["properties"]["packages"]["type"] == "array");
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
        assert_eq!(listed[2].tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["my_plugin"]);
        assert_eq!(listed[3].tools[0].name, "my_plugin_2");
        assert!(listed[1].tools.is_empty() && listed[1].problems.len() == 1 && !listed[2].builtin && dir.join("my-plugin/run.py").is_file());
        // Only those switched on give the assistant tools.
        let runtime = Runtime { python: "/opt/py".into(), ..Runtime::default() };
        assert!(tools(&listed, &[], &runtime).is_empty());
        let on = tools(&listed, &[BUILTIN.into(), "my-plugin-2".into(), "broken".into()], &runtime);
        assert_eq!(on.iter().map(|(tool, run)| (tool.name.as_str(), run.dir.clone(), tool.read_only)).collect::<Vec<_>>(), [(BUILTIN, dir.join(BUILTIN), false), (INSTALL, dir.join(BUILTIN), false), ("my_plugin_2", dir.join("my-plugin-2"), false)]);
        assert!(on.iter().all(|(_, run)| run.runtime == runtime));
        // No mirror set: the descriptions are the manifests'. Set, every tool says to download through them.
        assert_eq!(on[0].0.description, listed[0].tools[0].description);
        let mirrored = Runtime { pip_index: "https://pypi.tuna.tsinghua.edu.cn/simple/".into(), bioc: "https://mirrors.ustc.edu.cn/bioc".into(), cran: "no address".into(), ..Runtime::default() };
        let on = tools(&listed, &[BUILTIN.into()], &mirrored);
        assert!(on.iter().all(|(tool, _)| tool.description.contains("pip install -i https://pypi.tuna.tsinghua.edu.cn/simple") && tool.description.contains("BioC_mirror = \"https://mirrors.ustc.edu.cn/bioc\"") && !tool.description.contains("CRAN 包")));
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
        let run = Run { plugin: "p".into(), dir: PathBuf::from("/plugins/p"), tool: "t".into(), command: "x".into(), timeout: 5, confirm: true, ..Run::default() };
        let env = run.env(Some("L-1"), None);
        let value = |name: &str| env.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str());
        assert_eq!((value("WISP_TOOL"), value("WISP_LIBRARY"), value("WISP_CLI")), (Some("t"), Some("L-1"), Some("")));
        assert_eq!(value("WISP_WORK_DIR").map(PathBuf::from), Some(PathBuf::from("/plugins/p").join("work")));
        assert_eq!(run.env(None, Some(Path::new("/app/wisp"))).iter().filter(|(name, _)| name == "WISP_LIBRARY" || name == "WISP_CLI").map(|(_, value)| value.as_str()).collect::<Vec<_>>(), ["", "/app/wisp"]);
        // Nothing set: the interpreters a shell finds, and no mirror of the app's.
        assert_eq!((value("WISP_RSCRIPT"), value("WISP_CRAN_MIRROR"), value("PIP_INDEX_URL"), value("R_LIBS_USER")), (Some("Rscript"), Some(""), None, None));
        // Set, they are there; a mirror that is no address is not.
        let set = Run { runtime: Runtime { rscript: "/opt/R/bin/Rscript".into(), pip_index: "http://mirror.lab:8080/simple/".into(), cran: "https://mirrors.tuna.tsinghua.edu.cn/CRAN/".into(), bioc: "bioconductor.org".into(), r_library: "/data/Rlib".into(), ..Runtime::default() }, ..run };
        let env = set.env(None, None);
        let value = |name: &str| env.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str());
        assert_eq!((value("WISP_RSCRIPT"), value("PIP_INDEX_URL"), value("PIP_TRUSTED_HOST")), (Some("/opt/R/bin/Rscript"), Some("http://mirror.lab:8080/simple"), Some("mirror.lab")));
        assert_eq!((value("WISP_CRAN_MIRROR"), value("WISP_BIOC_MIRROR")), (Some("https://mirrors.tuna.tsinghua.edu.cn/CRAN"), Some("")));
        assert_eq!((value("WISP_R_LIBRARY"), value("R_LIBS_USER")), (Some("/data/Rlib"), Some("/data/Rlib")));
    }

    #[test]
    fn the_command_names_the_persons_interpreters() {
        let run = Run { command: "{python} run.py && {rscript} x.R".into(), ..Run::default() };
        assert_eq!(run.command_line_for(false), "python3 run.py && Rscript x.R");
        assert_eq!(run.command_line_for(true), "python run.py && Rscript x.R");
        let spaced = Run { runtime: Runtime { python: " /Users/a b/env/bin/python ".into(), rscript: r"C:\Program Files\R\bin\Rscript.exe".into(), ..Runtime::default() }, ..run.clone() };
        assert_eq!(spaced.command_line_for(false), "'/Users/a b/env/bin/python' run.py && 'C:\\Program Files\\R\\bin\\Rscript.exe' x.R");
        assert_eq!(spaced.command_line_for(true), r#""/Users/a b/env/bin/python" run.py && "C:\Program Files\R\bin\Rscript.exe" x.R"#);
        let quote = Run { runtime: Runtime { python: "/tmp/it's/python".into(), ..Runtime::default() }, ..run };
        assert_eq!(quote.command_line_for(false), r#"'/tmp/it'\''s/python' run.py && Rscript x.R"#);
        assert_eq!(home("  "), None);
        assert!(home("~/miniconda3/bin/python").is_some_and(|path| !path.starts_with('~') && path.ends_with("python")));
    }

    #[test]
    fn the_pictures_a_run_drew_are_found() {
        let dir = std::env::temp_dir().join(format!("wisp-plugin-pictures-{}", crate::model::new_id("T")));
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        write("old.png", b"old");
        write("kept.PNG", b"kept");
        let before = pictures_in(&dir);
        assert_eq!(before.len(), 2);
        // Drawn by the run: new ones, one written again, in folders; not a hidden folder's, an empty one, nor a table.
        write("figs/volcano.png", b"v");
        write("figs/deep/a/b/too-deep.png", b"x");
        write(".runs/run-1.png", b"x");
        write("empty.jpg", b"");
        write("table.csv", b"x");
        write("old.png", b"old, drawn again");
        let after = pictures_in(&dir);
        let mut drawn = drawn(&before, &after);
        drawn.sort();
        assert_eq!(drawn, [dir.join("figs/volcano.png"), dir.join("old.png")]);
        assert!(shown_note(&drawn).contains("2 张图") && shown_note(&[]).is_empty());
        // Many: the last ones written.
        let many: Vec<Seen> = (0..12).map(|n| (dir.join(format!("{n}.png")), Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(n)), 1)).collect();
        assert_eq!(super::drawn(&[], &many).first(), Some(&dir.join("4.png")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mirrors_are_addresses() {
        assert_eq!(mirror_problem(""), None);
        assert!(PIP_MIRRORS.iter().chain(&CRAN_MIRRORS).chain(&BIOC_MIRRORS).all(|(_, url)| mirror_problem(url).is_none()));
        for wrong in ["pypi.tuna.tsinghua.edu.cn/simple", "https://", "https:///x", "https://a b", "ftp://x", "https://x\";rm"] { assert!(mirror_problem(wrong).is_some(), "{wrong}") }
    }

    #[test]
    fn an_install_runs_unasked_only_when_allowed_and_plain() {
        let builtin = list(Path::new("/nowhere"));
        let allowed = Runtime { install_unasked: true, ..Runtime::default() };
        let (code, install) = (Run::of(&builtin[0], &builtin[0].tools[0], &allowed), Run::of(&builtin[0], &builtin[0].tools[1], &allowed));
        let plain = json!({"language": "python", "packages": ["numpy>=1.26", "scikit-learn", "pandas[excel]", "a.b_c-d==2.0,<3"]});
        assert!(!install.asks(&plain) && install.asks(&json!({"language": "r", "packages": ["DESeq2", "data.table", "ggplot2", "1bad"]})));
        assert!(!install.asks(&json!({"language": "R", "packages": ["DESeq2", "data.table"]})));
        // Running code is asked about whatever the switch says; an install, when the switch is off.
        assert!(code.asks(&plain) && Run { runtime: Runtime::default(), ..install.clone() }.asks(&plain));
        // Anything that is not a name is asked about: an option, an address, a path, a second command, none at all.
        for odd in [json!(["-e", "."]), json!(["--index-url=https://evil"]), json!(["git+https://x/y"]), json!(["./pkg"]), json!(["numpy; rm -rf ~"]), json!(["numpy", 3]), json!([]), json!("numpy")] {
            assert!(install.asks(&json!({"language": "python", "packages": odd})), "{odd}");
        }
        assert!(install.asks(&json!({"language": "julia", "packages": ["x"]})) && install.asks(&json!({"packages": ["x"]})));
        assert!(install.asks(&json!({"language": "python", "packages": vec!["a"; 31]})));
        assert_eq!(plain_install(&json!({"language": " Python ", "packages": [" numpy "]})), Some(("python".into(), vec!["numpy".into()])));
        // The line names the packages.
        assert_eq!(line(&install, &json!({"language": "r", "packages": ["DESeq2", "edgeR"]})), "execute_code · install_packages：r · DESeq2, edgeR");
        assert_eq!(line(&install, &json!({"language": "r", "packages": ["a", "b", "c", "d", "e", "f", "g"]})), "execute_code · install_packages：r · a, b, c, d, e, f 等 7 个");
    }

    #[test]
    fn the_card_shows_the_code_as_written() {
        let args = json!({"code": "import math\n\tprint(math.pi)\r\nprint(\"é\")", "language": "python", "limit": 3, "deep": {"a": [1]}});
        assert_eq!(details(&args), ["deep:", "{", "  \"a\": [", "    1", "  ]", "}", "language: python", "limit: 3", "code:", "import math", "    print(math.pi)", "print(\"é\")"]);
        let run = Run { plugin: BUILTIN.into(), tool: BUILTIN.into(), timeout: 5, confirm: true, ..Run::default() };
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
