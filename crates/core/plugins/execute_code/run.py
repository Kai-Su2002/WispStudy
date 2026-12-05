#!/usr/bin/env python3
"""execute_code：运行助手写的一段代码。

这也是写 Wisp Study 插件的模板。一个插件工具就是一条命令（plugin.json 里的 command）：

- Wisp Study 在插件自己的文件夹里启动它，把这次调用的参数作为一个 JSON 对象写进标准输入；
- 它写到标准输出的文字就是交给助手的结果，标准错误也会一并交回；
- 退出码 0 表示成功，其他值表示失败；超过 plugin.json 里的 timeout（秒）会被终止。

环境变量：WISP_TOOL（被调用的工具名）、WISP_PLUGIN_DIR（插件文件夹）、WISP_WORK_DIR（留给插件
存放文件的文件夹）、WISP_LIBRARY（当前文献库的 ID，没有时为空）、WISP_CLI（wisp 命令的路径，没有
时为空；读写文献库只经过它，见 docs/EXTENSIONS.md）。
"""

import json
import os
import shutil
import subprocess
import sys
import time

WINDOWS = os.name == "nt"


def fail(message):
    """这次调用没有做成：说明原因，以非零退出码结束。"""
    print(message, file=sys.stderr)
    sys.exit(2)


def runner(language, path):
    """运行 path 这个脚本的命令。"""
    if language == "python":
        # 和运行这个文件的是同一个 Python；-u 让输出不经缓冲，超时被终止时已经打印的内容还在。
        return [sys.executable, "-u", path]
    if language == "r":
        rscript = shutil.which("Rscript")
        if not rscript:
            fail("没有找到 Rscript：这台电脑上没有安装 R，或者它不在 PATH 里。")
        return [rscript, path]
    if language == "shell":
        if WINDOWS:
            return ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path]
        return ["sh", path]
    fail("language 只能是 python、shell 或 r。")


def main():
    # 参数是标准输入里的一个 JSON 对象，字段就是 plugin.json 的 inputSchema 里写的那些。
    call = json.loads(sys.stdin.buffer.read().decode("utf-8"))
    language = str(call.get("language") or "").strip().lower()
    code = call.get("code")
    if not isinstance(code, str) or not code.strip():
        fail("code 是空的，没有可以运行的代码。")

    work = os.environ.get("WISP_WORK_DIR") or os.getcwd()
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
    # PowerShell 5 按系统编码读没有 BOM 的脚本。
    with open(path, "w", encoding="utf-8-sig" if suffix == ".ps1" else "utf-8", newline="\n") as file:
        file.write(code)

    env = dict(os.environ, PYTHONIOENCODING="utf-8", PYTHONUTF8="1")
    try:
        # 代码的输出直接接在这个进程的输出上，由 Wisp Study 读走。
        done = subprocess.run(command, cwd=work, env=env, stdin=subprocess.DEVNULL)
    except OSError as error:
        fail("无法启动 %s：%s" % (command[0], error))
    finally:
        try:
            os.remove(path)
        except OSError:
            pass
    sys.exit(done.returncode if 0 <= done.returncode < 256 else 1)


if __name__ == "__main__":
    main()
