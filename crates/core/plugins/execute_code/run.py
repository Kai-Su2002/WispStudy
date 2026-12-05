#!/usr/bin/env python3
"""execute_code：运行助手写的一段代码（工具 execute_code），给它用的 Python 或 R 装包（工具 install_packages）。

这也是写 Wisp Study 插件的模板。一个插件工具就是一条命令（plugin.json 里的 command）：

- Wisp Study 在插件自己的文件夹里启动它，把这次调用的参数作为一个 JSON 对象写进标准输入；
- 它写到标准输出的文字就是交给助手的结果，标准错误也会一并交回；
- 退出码 0 表示成功，其他值表示失败；超过 plugin.json 里的 timeout（秒）会被终止；
- 运行时写进工作文件夹的图片（PNG、JPEG、GIF、WebP）会显示在对话里这次调用的下面。

command 里的 {python} 是用户在「设置 › 自定义 › 插件 › Python 与 R」里指定的 Python，没指定时是 PATH 里的
python3（Windows 上是 python）。

环境变量：WISP_TOOL（被调用的工具名）、WISP_PLUGIN_DIR（插件文件夹）、WISP_WORK_DIR（留给插件
存放文件的文件夹）、WISP_LIBRARY（当前文献库的 ID，没有时为空）、WISP_CLI（wisp 命令的路径，没有
时为空；读写文献库只经过它，见 docs/EXTENSIONS.md）、WISP_PYTHON、WISP_RSCRIPT（用户指定的解释器）、
WISP_PIP_INDEX、WISP_CRAN_MIRROR、WISP_BIOC_MIRROR（镜像，没设时为空）、WISP_R_LIBRARY（R 包的安装位置，
没设时为空）。设了 pip 的镜像时 PIP_INDEX_URL 也已设好。
"""

import json
import os
import re
import subprocess
import sys
import time

WINDOWS = os.name == "nt"

# 包名的样子：和 Wisp Study 决定能否不经同意就安装时用的规则相同（plugin::plain_install）。
PYTHON_PACKAGE = re.compile(r"^[A-Za-z0-9]([A-Za-z0-9._-]*[A-Za-z0-9])?(\[[A-Za-z0-9._,-]+\])?((==|>=|<=|~=|!=|>|<)[A-Za-z0-9.*+!]+(,(==|>=|<=|~=|!=|>|<)[A-Za-z0-9.*+!]+)*)?$")
R_PACKAGE = re.compile(r"^[A-Za-z]([A-Za-z0-9.]*[A-Za-z0-9])?$")


def fail(message):
    """这次调用没有做成：说明原因，以非零退出码结束。"""
    print(message, file=sys.stderr)
    sys.exit(2)


def setting(name):
    return (os.environ.get(name) or "").strip()


def rscript():
    return setting("WISP_RSCRIPT") or "Rscript"


def r_string(text):
    """一段文字写成 R 的字符串。"""
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def r_prelude():
    """每段 R 代码前面加的设置：用户选的镜像，和 R 包的安装位置。"""
    lines = []
    cran, bioc, library = setting("WISP_CRAN_MIRROR"), setting("WISP_BIOC_MIRROR"), setting("WISP_R_LIBRARY")
    if cran:
        lines.append("options(repos = c(CRAN = %s))" % r_string(cran))
    if bioc:
        lines.append("options(BioC_mirror = %s)" % r_string(bioc))
    if library:
        os.makedirs(library, exist_ok=True)
        lines.append(".libPaths(c(%s, .libPaths()))" % r_string(library.replace("\\", "/")))
    return "".join(line + "\n" for line in lines)


def runner(language, path):
    """运行 path 这个脚本的命令。"""
    if language == "python":
        # 和运行这个文件的是同一个 Python；-u 让输出不经缓冲，超时被终止时已经打印的内容还在。
        return [sys.executable, "-u", path]
    if language == "r":
        return [rscript(), path]
    if language == "shell":
        if WINDOWS:
            return ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path]
        return ["sh", path]
    fail("language 只能是 python、shell 或 r。")


def work_dir():
    work = setting("WISP_WORK_DIR") or os.getcwd()
    os.makedirs(work, exist_ok=True)
    return work


def child_env():
    env = dict(os.environ, PYTHONIOENCODING="utf-8", PYTHONUTF8="1")
    # 图形界面的窗口不会弹出：matplotlib 只画进文件。
    env.setdefault("MPLBACKEND", "Agg")
    return env


def start(command, work):
    """运行一条命令，它的输出直接接在这个进程的输出上，由 Wisp Study 读走；返回它的退出码。"""
    try:
        done = subprocess.run(command, cwd=work, env=child_env(), stdin=subprocess.DEVNULL)
    except OSError as error:
        if command[0] == rscript():
            fail("无法启动 R（%s）：%s。没有安装 R，或者在「设置 › 自定义 › 插件 › Python 与 R」里指定 Rscript 的路径。" % (command[0], error))
        fail("无法启动 %s：%s" % (command[0], error))
    return done.returncode if 0 <= done.returncode < 256 else 1


def execute(call):
    language = str(call.get("language") or "").strip().lower()
    code = call.get("code")
    if not isinstance(code, str) or not code.strip():
        fail("code 是空的，没有可以运行的代码。")

    work = work_dir()
    runs = os.path.join(work, ".runs")
    os.makedirs(runs, exist_ok=True)
    # 被终止的运行来不及删掉自己的脚本：一天前留下的在这里清掉。
    for name in os.listdir(runs):
        old = os.path.join(runs, name)
        try:
            if time.time() - os.path.getmtime(old) > 86400:
                os.remove(old)
        except OSError:
            pass

    suffix = {"python": ".py", "r": ".R", "shell": ".ps1" if WINDOWS else ".sh"}.get(language, ".txt")
    path = os.path.join(runs, "run-%d%s" % (os.getpid(), suffix))
    command = runner(language, path)
    if language == "r":
        code = r_prelude() + code
    # PowerShell 5 按系统编码读没有 BOM 的脚本。
    with open(path, "w", encoding="utf-8-sig" if suffix == ".ps1" else "utf-8", newline="\n") as file:
        file.write(code)
    try:
        return start(command, work)
    finally:
        try:
            os.remove(path)
        except OSError:
            pass


def install(call):
    language = str(call.get("language") or "").strip().lower()
    packages = call.get("packages")
    if isinstance(packages, str):
        packages = [packages]
    if not isinstance(packages, list) or not packages or not all(isinstance(name, str) and name.strip() for name in packages):
        fail("packages 要是一组包名。")
    packages = [name.strip() for name in packages]
    pattern = {"python": PYTHON_PACKAGE, "r": R_PACKAGE}.get(language)
    if pattern is None:
        fail("language 只能是 python 或 r。")
    wrong = [name for name in packages if not pattern.match(name)]
    if wrong:
        fail("这些不是包名：%s。只写包名，不要写网址、路径或命令行选项。" % "、".join(wrong))

    work = work_dir()
    if language == "python":
        index = setting("WISP_PIP_INDEX")
        print("用 %s 安装：%s%s" % (sys.executable, " ".join(packages), "（镜像 %s）" % index if index else ""), flush=True)
        # pip 从 PIP_INDEX_URL 读镜像。--no-input：要输入什么时就失败，不会等着。
        return start([sys.executable, "-m", "pip", "install", "--disable-pip-version-check", "--no-input", *packages], work)

    # R：CRAN 上有的从 CRAN 装，其余交给 BiocManager（没有它时先从 CRAN 装上）。
    script = r_prelude() + """
wanted <- c(%s)
repos <- getOption("repos")
if (is.na(repos["CRAN"]) || repos["CRAN"] %%in%% c("@CRAN@", "")) { repos["CRAN"] <- "https://cloud.r-project.org"; options(repos = repos) }
lib <- .libPaths()[1]
if (file.access(lib, 2) != 0) {
  lib <- Sys.getenv("R_LIBS_USER")
  dir.create(lib, recursive = TRUE, showWarnings = FALSE)
  .libPaths(c(lib, .libPaths()))
}
cat("安装到", lib, "\\n")
on_cran <- intersect(wanted, rownames(available.packages()))
if (length(on_cran)) install.packages(on_cran, lib = lib)
rest <- setdiff(wanted, on_cran)
if (length(rest)) {
  if (!requireNamespace("BiocManager", quietly = TRUE)) install.packages("BiocManager", lib = lib)
  BiocManager::install(rest, lib = lib, update = FALSE, ask = FALSE)
}
missing <- wanted[!vapply(wanted, requireNamespace, logical(1), quietly = TRUE)]
if (length(missing)) {
  cat("没有装上：", paste(missing, collapse = ", "), "\\n", file = stderr())
  quit(status = 1)
}
cat("已经装好：", paste(wanted, collapse = ", "), "\\n")
""" % ", ".join(r_string(name) for name in packages)
    runs = os.path.join(work, ".runs")
    os.makedirs(runs, exist_ok=True)
    path = os.path.join(runs, "install-%d.R" % os.getpid())
    with open(path, "w", encoding="utf-8", newline="\n") as file:
        file.write(script)
    try:
        return start([rscript(), path], work)
    finally:
        try:
            os.remove(path)
        except OSError:
            pass


def main():
    # 参数是标准输入里的一个 JSON 对象，字段就是 plugin.json 的 inputSchema 里写的那些。
    call = json.loads(sys.stdin.buffer.read().decode("utf-8"))
    # 一个程序服务几个工具时，用 WISP_TOOL 分辨被调用的是哪一个。
    tool = setting("WISP_TOOL")
    sys.exit(install(call) if tool == "install_packages" else execute(call))


if __name__ == "__main__":
    main()
