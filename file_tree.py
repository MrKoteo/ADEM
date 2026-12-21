from pathlib import Path
import time

EXCLUDE = {"target", ".git", "assets/textures/items", "saves"}

COMPACT_MODE = True
AUTO_CLOSE = False

_a = '  ' if COMPACT_MODE else  '    '
_b = '│ ' if COMPACT_MODE else  '│   '
_c = '└──' if COMPACT_MODE else '└───'
_d = '├──' if COMPACT_MODE else '├───'

def show_tree(path: Path, root: Path, prefix: str = "") -> None:
    items = sorted(path.iterdir(), key=lambda item: (not item.is_dir(), item.name))

    for index, item in enumerate(items):
        last = index == len(items) - 1
        branch = _c if last else _d
        relative_path = item.relative_to(root).as_posix()
        excluded = item.is_dir() and relative_path in EXCLUDE

        print(f"{prefix}{branch}{item.name}")

        child_prefix = prefix + (_a if last else _b)
        if excluded:
            print(f"{child_prefix}{_c} <...>")
        elif item.is_dir():
            show_tree(item, root, child_prefix)

root = Path.cwd()
show_tree(root, root)
time.sleep(60) if AUTO_CLOSE else input()
