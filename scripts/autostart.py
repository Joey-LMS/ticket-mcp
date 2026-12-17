import os
import plistlib
import shutil
import socket
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent
binary = root / "target/release/ticket-mcp"
if sys.platform != "darwin" or not binary.is_file():
    raise SystemExit("请在 macOS 上先完成 start.sh 初始化。")
with socket.socket() as check:
    if check.connect_ex(("127.0.0.1", 8787)) == 0:
        raise SystemExit("8787 端口正在使用，请先确认服务来源。")
label = "local.ticket-mcp"
domain = "gui/" + str(os.getuid())
file = Path.home() / "Library/LaunchAgents" / (label + ".plist")
if file.exists() or file.is_symlink():
    raise SystemExit("启动项已存在，未覆盖。")
file.parent.mkdir(parents=True, exist_ok=True)
search = os.defpath.split(os.pathsep)
for program in ("node", "java"):
    path = shutil.which(program)
    if path:
        search.insert(0, str(Path(path).parent))
env = {"PATH": os.pathsep.join(dict.fromkeys(search))}
for name in ("CHROME_PATH", "PLANTUML_JAR"):
    if os.environ.get(name):
        env[name] = str(Path(os.environ[name]).resolve())
file.write_bytes(
    plistlib.dumps(
        dict(
            Label=label,
            ProgramArguments=[str(binary), "serve"],
            EnvironmentVariables=env,
            WorkingDirectory=str(root),
            KeepAlive=True,
            RunAtLoad=True,
            ThrottleInterval=15,
            ProcessType="Background",
        )
    )
)
subprocess.run(["launchctl", "bootstrap", domain, str(file)], check=True)
