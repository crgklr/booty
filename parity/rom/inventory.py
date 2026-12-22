"""Lists everything the source defines, and says which of it the judge compared."""
import ast, collections, os, re

HERE = os.path.dirname(os.path.abspath(__file__))
CRATE = f"{HERE}/../../crates/rom/src"


def table(name):
    """A two-column file: source place, then what we say about it."""
    out = {}
    with open(f"{HERE}/{name}") as f:
        for line in f:
            line = line.rstrip("\n")
            if line and not line.startswith("#"):
                key, _, value = line.partition("\t")
                out[key] = value
    return out


def unreachable():
    """Branches (file, line, way) and errors (file, line) no input can reach -> reason."""
    return {(f, int(line), *way): why for k, why in table("unreachable.tsv").items() for f, line, *way in [k.split(":")]}


def items(paths, label):
    out = []
    for path in paths:
        with open(path) as f: tree = ast.parse(f.read())
        file = label(path)

        def walk(node, scope, inside_function):
            for child in ast.iter_child_nodes(node):
                at = getattr(child, "lineno", 0)
                name = ".".join(scope)
                if isinstance(child, (ast.FunctionDef, ast.ClassDef)):
                    marks = [ast.unparse(d) for d in getattr(child, "decorator_list", [])]
                    if "overload" in marks: continue  # the same function again, for the type checker only
                    kind = "class" if isinstance(child, ast.ClassDef) else "function"
                    full = ".".join([*scope, child.name]) + (" (set)" if any(m.endswith(".setter") for m in marks) else "")
                    out.append((file, at, kind, full, None))
                    if kind == "function":
                        a = child.args
                        named = [*zip(a.args[len(a.args) - len(a.defaults):], a.defaults), *((k, d) for k, d in zip(a.kwonlyargs, a.kw_defaults) if d)]
                        out.extend((file, at, "option", f"{full}({arg.arg}={ast.unparse(d)})", None) for arg, d in named)
                    walk(child, [*scope, child.name], kind == "function")
                    continue
                if isinstance(child, ast.Raise) and child.exc: out.append((file, at, "error", f"{name}: {ast.unparse(child.exc)}", None))
                if isinstance(child, ast.Expr) and isinstance(child.value, ast.Call) and ast.unparse(child.value.func) == "print": out.append((file, at, "message", f"{name}: {ast.unparse(child.value)}", None))
                if not inside_function and isinstance(child, (ast.Assign, ast.AnnAssign)) and child.value is not None:
                    if ast.unparse(child).startswith("__all__"): continue  # names again, for `import *`
                    for t in child.targets if isinstance(child, ast.Assign) else [child.target]: out.append((file, at, "constant", ".".join([*scope, ast.unparse(t)]), None))
                walk(child, scope, inside_function)
        walk(tree, [], False)
    return [i[:4] for i in out]


def write(path, found, lines, functions, save):
    """Counts the items by state, and writes the list."""
    names, starts = table("counterparts.tsv"), {(f, int(k.rsplit(":", 1)[1])) for f, k in functions}
    rust = {}
    for folder, _, files in os.walk(CRATE):
        for f in files:
            if f.endswith(".rs"):
                with open(os.path.join(folder, f)) as text: rust[os.path.relpath(os.path.join(folder, f), CRATE)] = text.read()
    states, rows, reasons = collections.Counter(), [], unreachable()
    raised = {n.split(": ", 1)[1].split("(")[0] for f, at, k, n in found if k == "error" and (f, at) in lines}
    with_decorators = lambda file, at: any((file, at - n) in starts for n in range(4))
    for file, at, kind, name in found:
        base = name.split("(")[0].split(":")[0].strip() if kind != "function" else name
        place = names.get(f"{file} {name}") or names.get(f"{file} {base}") or names.get(f"{file} {name.split(' (set)')[0]}") or ""
        if kind in ("function", "option"): hit = with_decorators(file, at)
        elif kind == "class": hit = any(f == file and k.startswith(name + ".") for f, k in functions) or (file, at) in lines or name in raised or any(n == "constant" and m.startswith(name + ".") for _, _, n, m in found)
        elif kind == "constant": hit = True
        else: hit = (file, at) in lines
        known, _, what = place.partition(" ")
        if place.startswith("not ported"): state = place
        elif not place: state = "no counterpart named"
        elif known not in rust or not all(re.search(rf"\b{re.escape(w.split('::')[-1])}\b", rust[known]) for w in what.split(", ") if w): state = "counterpart not found"
        elif hit: state = "compared"
        elif (file, at) in reasons: state = "cannot happen: " + reasons[file, at]
        else: state = "not reached"
        states[state.split(":")[0]] += 1
        rows.append(f"{file}:{at}\t{kind}\t{name}\t{place}\t{state}".replace("\n", " "))
    if save:
        with open(path, "w") as f: f.write("source\tkind\tname\trust\tstate\n" + "\n".join(rows) + "\n")
    return states
