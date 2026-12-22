"""Records which of the source's lines, functions and branches ran."""
import collections, dis, sys, types

M = sys.monitoring
TOOL = M.COVERAGE_ID
# A loop that keeps going the same way is watched this many times in one case, then left to run at full speed.
ENOUGH = 1000


def code_objects(path):
    with open(path) as f: todo = [compile(f.read(), path, "exec")]
    while todo:
        code = todo.pop()
        yield code
        todo += [c for c in code.co_consts if isinstance(c, types.CodeType)]


def key(code): return f"{code.co_qualname}:{code.co_firstlineno}"


def every_branch(path):
    """Both ways out of every conditional jump and loop: (function, instruction, way) -> line."""
    out = {}
    for code in code_objects(path):
        line = code.co_firstlineno
        for ins in dis.get_instructions(code):
            line = ins.positions.lineno or line
            if ins.opcode in dis.hasjump and (ins.opname.startswith("POP_JUMP") or ins.opname == "FOR_ITER"):
                for way in ("jump", "next"): out[(key(code), ins.offset, way)] = (line, ins.opname)
    return out


class Monitor:
    def __init__(self, files):
        self.files, self.lines, self.branches, self.functions, self.jumps = files, set(), set(), set(), {}
        self.seen, self.restart = collections.Counter(), False
        M.use_tool_id(TOOL, "parity")
        M.register_callback(TOOL, M.events.LINE, self.line)
        M.register_callback(TOOL, M.events.BRANCH, self.branch)
        M.register_callback(TOOL, M.events.PY_START, self.start)

    def line(self, code, line):
        if code.co_filename in self.files: self.lines.add((code.co_filename, line))
        return M.DISABLE

    def start(self, code, _):
        if code.co_filename in self.files: self.functions.add((code.co_filename, key(code)))
        return M.DISABLE

    def branch(self, code, at, to):
        if code.co_filename not in self.files: return M.DISABLE
        if code not in self.jumps:
            ins = list(dis.get_instructions(code))
            self.jumps[code] = {a.offset: b.offset for a, b in zip(ins, ins[1:])}
        k = (code.co_filename, key(code), at)
        self.branches.add((*k, "next" if self.jumps[code].get(at) == to else "jump"))
        if (*k, "jump") in self.branches and (*k, "next") in self.branches: return M.DISABLE
        self.seen[k] += 1
        if self.seen[k] > ENOUGH:
            self.restart = True
            return M.DISABLE

    def __enter__(self):
        self.seen.clear()
        if self.restart: M.restart_events()
        self.restart = False
        M.set_events(TOOL, M.events.LINE | M.events.BRANCH | M.events.PY_START)
    def __exit__(self, *_): M.set_events(TOOL, 0)
