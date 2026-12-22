"""Branch coverage of the original, counted by Python itself (sys.monitoring, Python 3.14 or newer).

coverage.py is not in the local package cache and the exam may not use the network, so this counts at the
bytecode level: each condition of an `and` or `or`, each loop and each `except` has its own two ways out.
That is finer than coverage.py's line-to-line branches."""
import dis
import sys

TOOL = 4


def code_objects(code):
    yield code
    for c in code.co_consts:
        if hasattr(c, "co_code"):
            yield from code_objects(c)


class Branches:
    def __init__(self, files):
        self.hit, self.lines, self.all, self.all_lines = set(), set(), {}, set()
        self.files = {str(p): name for p, name in files}
        for path, name in self.files.items():
            with open(path) as f:
                top = compile(f.read(), path, "exec")
            for code in code_objects(top):
                self.learn(code, name)
        mon = sys.monitoring
        mon.use_tool_id(TOOL, "exam")
        for event, way in ((mon.events.BRANCH_LEFT, 0), (mon.events.BRANCH_RIGHT, 1)):
            mon.register_callback(TOOL, event, lambda code, at, to, way=way: self.seen(code, at, way))
        mon.register_callback(TOOL, mon.events.LINE, self.line)
        mon.set_events(TOOL, mon.events.BRANCH_LEFT | mon.events.BRANCH_RIGHT | mon.events.LINE)

    def learn(self, code, name):
        where = {}
        for start, end, line in code.co_lines():
            for at in range(start, end):
                where[at] = line
        positions = {i.offset: i.positions for i in dis.get_instructions(code)}
        if code.co_name == "__annotate__":
            return   # Python 3.14 makes these for type hints; nothing calls them
        for at, left, right in code.co_branches():
            p = positions.get(at)
            for way, to in ((0, left), (1, right)):
                self.all[(name, code.co_qualname, code.co_firstlineno, at, way)] = (where.get(at), where.get(to), p.col_offset if p else None)
        self.all_lines |= {(name, line) for _, _, line in code.co_lines() if line}

    def seen(self, code, at, way):
        name = self.files.get(code.co_filename)
        if name:
            self.hit.add((name, code.co_qualname, code.co_firstlineno, at, way))
        return sys.monitoring.DISABLE

    def line(self, code, number):
        name = self.files.get(code.co_filename)
        if name:
            self.lines.add((name, number))
        return sys.monitoring.DISABLE

    def stop(self):
        sys.monitoring.set_events(TOOL, 0)
        sys.monitoring.free_tool_id(TOOL)

    def report(self):
        missed = {}
        for key, (line, to, col) in self.all.items():
            if key not in self.hit:
                missed.setdefault(key[0], []).append((line or 0, to or 0, col, key[1], "falls through" if key[4] == 0 else "jumps"))
        totals = {}
        for name in self.files.values():
            every = [k for k in self.all if k[0] == name]
            lines = [x for x in self.all_lines if x[0] == name]
            totals[name] = (sum(k in self.hit for k in every), len(every), sum(x in self.lines for x in lines), len(lines))
        dead_lines = {name: sorted(n for f, n in self.all_lines - self.lines if f == name) for name in self.files.values()}
        return totals, {k: sorted(v, key=str) for k, v in missed.items()}, dead_lines
