"""Bounded, on-demand operations for the ALPHA desktop."""
import ast
import operator
import os
from pathlib import Path
import shutil
import tempfile
import urllib.request
import urllib.parse

OPS = {ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul,
       ast.Div: operator.truediv, ast.Mod: operator.mod, ast.FloorDiv: operator.floordiv}


def calculate(query):
    if len(query) > 100:
        return None

    def visit(node):
        if isinstance(node, ast.Constant) and type(node.value) in (int, float):
            value = node.value
        elif isinstance(node, ast.UnaryOp) and isinstance(node.op, (ast.USub, ast.UAdd)):
            value = visit(node.operand) * (-1 if isinstance(node.op, ast.USub) else 1)
        elif isinstance(node, ast.BinOp) and type(node.op) in OPS:
            value = OPS[type(node.op)](visit(node.left), visit(node.right))
        else:
            raise ValueError
        if not abs(value) < 1e100:
            raise ValueError
        return value

    try:
        return visit(ast.parse(query.strip(), mode="eval").body)
    except (ArithmeticError, ValueError, SyntaxError, RecursionError):
        return None


def files(root, query, limit=6000, *, folders=False, excluded=None):
    """Never index hidden data or follow links. No background indexer."""
    if len(query) < 2:
        return
    query = query.casefold()
    seen = 0
    for folder, dirs, names in os.walk(root):
        here = Path(folder)
        dirs[:] = [name for name in dirs if not name.startswith(".") and name != "node_modules"
                   and here/name != excluded and not (here/name).is_symlink()]
        if not folders:
            seen += len(dirs)
        for name in (*dirs, *names) if folders else names:
            seen += 1
            if seen > limit:
                return
            if not name.startswith(".") and query in name.casefold():
                path = Path(folder)/name
                if not path.is_symlink() and (path.is_file() or folders and path.is_dir()):
                    yield path


def transfer(source, target, update, cancelled):
    target = Path(target)
    if target.exists():
        raise FileExistsError("Choose a new destination. Existing files are protected.")
    if source.startswith("https://"):
        stream = urllib.request.urlopen(source, timeout=20)
        if not stream.geturl().startswith("https://"):
            stream.close()
            raise ValueError("Download redirected outside HTTPS")
        length = stream.headers.get("Content-Length")
    else:
        path = Path(source)
        if not path.is_file():
            raise ValueError("Choose a regular file or enter an HTTPS URL.")
        length = path.stat().st_size
        stream = path.open("rb")
    with stream:
        total = int(length or 0)
        done = 0
        with tempfile.NamedTemporaryFile(dir=target.parent, delete=False) as tmp:
            temp = Path(tmp.name)
            try:
                while True:
                    if cancelled():
                        raise InterruptedError("Transfer cancelled")
                    chunk = stream.read(256*1024)
                    if not chunk:
                        break
                    tmp.write(chunk)
                    done += len(chunk)
                    update(done, total)
                if total and done != total:
                    raise IOError("Incomplete transfer")
                tmp.close()
                # Exclusive creation also works on USB filesystems without hard links.
                try:
                    os.link(temp, target)
                except FileExistsError:
                    raise
                except OSError:
                    with temp.open("rb") as src, target.open("xb") as dst:
                        try:
                            shutil.copyfileobj(src, dst)
                        except BaseException:
                            target.unlink(missing_ok=True)
                            raise
            finally:
                temp.unlink(missing_ok=True)
