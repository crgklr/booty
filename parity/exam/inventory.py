#!/usr/bin/env python3
"""List everything in the original that a port must account for, read from its syntax tree.

    inventory.py > inventory.tsv

Columns: file, line, kind, name, detail. Kinds: module, class, base, function, private function, property,
setter, option (a parameter and its default), constant, member (an enum value or class attribute), type, state
(module variables that change), message (a packet built with NetDimmPacket), layout (a struct format), error,
catch, side effect, import."""
import ast
import os
import sys
from pathlib import Path

WORK = Path(os.environ.get("EXAM_WORK", Path(__file__).resolve().parent / "../../.cache/exam")).resolve()
FILES = [(WORK / "src", f) for f in ("naomi/__init__.py", "naomi/rom.py", "naomi/eeprom.py", "naomi/generic_patch.py", "naomi/rom_patch.py", "naomi/settings/__init__.py", "naomi/settings/settings.py", "naomi/settings/editor.py", "settings/__init__.py", "settings/settings.py",
                                     "netdimm/__init__.py", "netdimm/netdimm.py", "netdimm/message.py")] + [(WORK / "arcadeutils-0.1.11", f) for f in ("arcadeutils/__init__.py", "arcadeutils/binary.py", "arcadeutils/filebytes.py")]
EFFECTS = {"print", "open", "execute"}
EFFECT_METHODS = {"settimeout", "setblocking", "connect", "send", "recv", "close", "seek", "tell", "read", "write", "flush", "truncate", "copyfileobj", "listdir", "isfile", "realpath", "time", "socket", "setdefault", "log"}


def show(node, limit=160):
    text = " ".join(ast.unparse(node).split())
    return text if len(text) <= limit else text[:limit] + "..."


class Lister(ast.NodeVisitor):
    def __init__(self, file):
        self.file, self.path, self.rows = file, [], []

    def add(self, node, kind, name, detail=""):
        self.rows.append((self.file, node.lineno, kind, name, detail.replace("\t", " ").replace("\n", "\\n")))

    def here(self, name=None):
        return ".".join([*self.path, *([name] if name else [])]) or "(module)"

    def visit_ClassDef(self, node):
        self.add(node, "class", self.here(node.name), ", ".join(show(b) for b in node.bases))
        self.inside(node, node.name)

    def visit_FunctionDef(self, node):
        marks = [show(d) for d in node.decorator_list]
        kind = "overload" if "overload" in marks else "property" if "property" in marks else "setter" if any(m.endswith(".setter") for m in marks) else "private function" if node.name.startswith("_") and not node.name.endswith("__") else "function"
        self.add(node, kind, self.here(node.name), (" ".join("@" + m for m in marks if m != "overload") + " " if marks else "") + f"({show(node.args)})" + (f" -> {show(node.returns)}" if node.returns else ""))
        if kind != "overload":
            a = node.args
            plain = a.posonlyargs + a.args
            for arg, default in [*zip(plain[len(plain) - len(a.defaults):], a.defaults), *[(k, d) for k, d in zip(a.kwonlyargs, a.kw_defaults) if d is not None]]:
                self.rows.append((self.file, arg.lineno, "option", self.here(node.name) + "." + arg.arg, "default " + show(default)))
            self.inside(node, node.name)

    def inside(self, node, name):
        self.path.append(name)
        for child in node.body:
            self.visit(child)
        self.path.pop()

    def assigned(self, node, target, value):
        in_function = self.path and self.path[-1][0].islower() or self.path and self.path[-1].startswith("_")
        if isinstance(target, ast.Name) and not in_function:
            kind = "member" if self.path else "type" if value is not None and "TypeVar" in show(value) else "constant" if target.id.isupper() or target.id == "__all__" else "state"
            self.add(node, kind, self.here(target.id), show(value) if value else "")

    def visit_Assign(self, node):
        for t in node.targets:
            self.assigned(node, t, node.value)
        self.generic_visit(node)

    def visit_AnnAssign(self, node):
        self.assigned(node, node.target, node.value)
        self.generic_visit(node)

    def visit_Global(self, node):
        self.add(node, "side effect", self.here(), "changes module state: " + ", ".join(node.names))

    def visit_Raise(self, node):
        self.add(node, "error", self.here(), show(node, 400))
        self.generic_visit(node)

    def visit_ExceptHandler(self, node):
        self.add(node, "catch", self.here(), show(node.type) if node.type else "everything")
        self.generic_visit(node)

    def visit_Delete(self, node):
        self.add(node, "side effect", self.here(), show(node))

    def visit_Call(self, node):
        f = node.func
        name = f.id if isinstance(f, ast.Name) else f.attr if isinstance(f, ast.Attribute) else ""
        owner = show(f.value) if isinstance(f, ast.Attribute) else ""
        if owner == "struct" and name in ("pack", "unpack"):
            self.add(node, "layout", self.here(), f"{name} {show(node, 300)}")
        elif name == "NetDimmPacket":
            self.add(node, "message", self.here(), show(node, 300))
        elif (not owner and name in EFFECTS) or (owner and name in EFFECT_METHODS):
            self.add(node, "side effect", self.here(), show(node))
        elif "environ" in owner:
            self.add(node, "side effect", self.here(), "environment: " + show(node))
        self.generic_visit(node)

    def visit_Import(self, node):
        self.add(node, "import", self.here(), show(node))

    visit_ImportFrom = visit_Import


def main():
    print("file\tline\tkind\tname\tdetail")
    for root, file in FILES:
        lister = Lister(file)
        lister.rows.append((file, 1, "module", file, ""))
        lister.visit(ast.parse((root / file).read_text()))
        for row in sorted(set(lister.rows), key=lambda r: (r[1], r[2], r[3], r[4])):
            print(*row, sep="\t")


if __name__ == "__main__":
    sys.exit(main())
