import shutil
import subprocess
import tempfile
from pathlib import Path

URL = "http://127.0.0.1:8787/mcp"
HOME = Path.home()
SKILL = Path(__file__).resolve().parent.parent / "SKILL.md"


def cli(*args):
    exe = shutil.which(args[0])
    if not exe:
        raise SystemExit(f"未安装 {args[0]}")
    return subprocess.run(
        [exe, *args[1:]], capture_output=True, text=True, encoding="utf-8", timeout=40
    )


def conflict():
    raise SystemExit("已有不同配置，未覆盖。请检查 ticket 条目或技能。")


def save(path, before, after):
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.is_symlink():
        conflict()
    if before is None:
        with path.open("x", encoding="utf8", newline="") as f:
            f.write(after)
        return
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        temp = Path(f.name)
        f.write(after.encode())
    try:
        if path.read_bytes() != before.encode():
            conflict()
        temp.replace(path)
    finally:
        temp.unlink(missing_ok=True)
