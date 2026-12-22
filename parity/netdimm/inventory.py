"""Lists everything in the original, straight from its syntax tree."""
import ast
import os


def dotted(node):
    if isinstance(node, ast.Attribute):
        return f"{dotted(node.value)}.{node.attr}"
    return node.id if isinstance(node, ast.Name) else "?"


class Lister(ast.NodeVisitor):
    """Items are (kind, file, line, name). A name is unique within its file and kind."""

    def __init__(self, file, source):
        self.file, self.items, self.scope, self.function = file, [], [], None
        self.lines, self.mentions = source.splitlines(), {}
        self.visit(ast.parse(source))

    def add(self, kind, node, name):
        name = ".".join([*self.scope, name])
        if kind in ("raise", "effect", "option"):
            taken = sum(1 for item in self.items if item[0] == kind and item[3].split("#")[0] == name)
            name = f"{name}#{taken + 1}"
        if not any(item[0] == kind and item[3] == name for item in self.items):
            self.items.append((kind, self.file, node.lineno, name))

    def scoped(self, node):
        self.scope.append(node.name)
        self.generic_visit(node)
        self.scope.pop()

    def visit_ClassDef(self, node):
        self.add("class", node, node.name)
        self.scoped(node)

    def visit_FunctionDef(self, node):
        self.add("function", node, node.name)
        outer, self.function = self.function, node
        self.scope.append(node.name)
        arguments = node.args.args + node.args.kwonlyargs
        for argument in arguments:
            if argument.arg != "self":
                self.add("parameter", argument, argument.arg)
        self.scope.pop()
        self.scoped(node)
        self.function = outer

    def visit_Assign(self, node):
        self.assigned(node, node.targets)

    def visit_AnnAssign(self, node):
        self.assigned(node, [node.target])

    def assigned(self, node, targets):
        for target in targets:
            if self.function is None and isinstance(target, ast.Name) and target.id != "__all__":
                self.add("constant", node, target.id)
            elif isinstance(target, ast.Attribute) and self.function and self.function.name == "__init__":
                self.add("field", node, target.attr)
        self.generic_visit(node)

    def visit_Raise(self, node):
        self.add("raise", node, "raise")
        self.generic_visit(node)

    def visit_Call(self, node):
        name = dotted(node.func)
        if name == "os.environ.get":
            self.add("option", node, node.args[0].value)
        elif name.startswith("self.sock.") or name in ("print", "self.log", "self.__print", "progress_callback"):
            self.add("effect", node, name)
        self.generic_visit(node)

    def mention(self, node, name):
        self.mentions.setdefault(name, set()).add(node.lineno)
        self.generic_visit(node)

    def visit_Name(self, node):
        self.mention(node, node.id)

    def visit_Attribute(self, node):
        self.mention(node, node.attr)


def inventory(folder):
    listers = []
    for file in ("netdimm.py", "message.py"):
        with open(os.path.join(folder, "netdimm", file)) as handle:
            listers.append(Lister(file, handle.read()))
    return listers
