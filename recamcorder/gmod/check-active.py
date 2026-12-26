"""Checks which parameters the "All parameters" window shows in grey.

  cargo build -p recam-core --example active --profile gmod
  uv run --no-project --with lupa recamcorder/gmod/check-active.py

1. recam_active.lua must answer like isActive() of the app for random settings.
2. A grey parameter must not change the picture, for a few typical settings.
"""
import json
import random
import subprocess
from pathlib import Path

import lupa.luajit21 as lupa

here = Path(__file__).parent
root = here.parent.parent
exe = root / "target/gmod/examples/active.exe"
data = here / "addon/data_static/recamcorder"
controls = [c for g in json.loads((data / "params.json").read_text("utf8")) for c in g["c"]]

lua = lupa.LuaRuntime()


def table(v):
    if isinstance(v, dict):
        return lua.table_from({k: table(x) for k, x in v.items()})
    return lua.table_from([table(x) for x in v]) if isinstance(v, list) else v


g = lua.globals()
g.file = table({"Read": lambda *_: (data / "active.json").read_text("utf8")})
g.util = table({"JSONToTable": lambda text: table(json.loads(text))})
lua.execute("function isnumber(v) return type(v) == 'number' end")
lua.execute((here / "addon/lua/autorun/client/recam_active.lua").read_text("utf8"))


def active(values, path, display=False, sound=True):
    return g.RECAM.IsActive(table(values), path, display, sound)


# 1. The app's own function
def value(c):
    if c["k"] == "range":
        return random.choice([0, c["min"], c["max"], random.uniform(c["min"], c["max"])])
    if c["k"] == "bool":
        return random.random() < 0.6
    if c["k"] == "select":
        return random.choice(c["o"])["v"]
    return random.choice(["", "  ", "a.ttf", " b.TTC ", "c.otc"])


random.seed(1)
samples = []
for _ in range(400):
    v = {c["p"]: value(c) for c in controls}
    # The game has rules of its own for the disc players.
    samples.append(v | {"ld.enabled": False, "ced.enabled": False, "dvd.enabled": False, "vcd.enabled": False})
script = """
import { isActive, setPath } from "./src/lib/params.ts";
import { readFileSync } from "node:fs";
const out = JSON.parse(readFileSync(0, "utf8")).map((v) => {
  const p = {};
  for (const [path, value] of Object.entries(v)) {
    const keys = path.split(".");
    keys.slice(0, -1).reduce((o, k) => (o[k] ??= {}), p);
    setPath(p, path, value);
  }
  return Object.keys(v).filter((path) => isActive(p, path.replace(/\\.bands\\..*/, ".bands")));
});
console.log(JSON.stringify(out));
"""
run = subprocess.run(["node", "--disable-warning=ExperimentalWarning", "--input-type=module", "-e", script],
                     cwd=root, input=json.dumps(samples), capture_output=True, encoding="utf8", check=True)
wrong = set()
for v, expected in zip(samples, json.loads(run.stdout)):
    t, expected = table(v), set(expected)
    wrong |= {p for p in v if g.RECAM.IsActive(t, p, False, True) != (p in expected)}
print(f"like the app: {len(samples)} settings x {len(controls)} parameters, different: {sorted(wrong) or 'none'}")

# 2. The picture
BASES = {
    "vhs": ({}, 0), "hi8": ({}, 5), "hi8 component": ({"output": {"connection": "component"}}, 5),
    "vhs direct": ({"output": {"connection": "direct"}}, 0),
    "dv": ({}, 6), "betacam": ({}, 8), "betacam composite": ({"output": {"connection": "composite"}}, 8),
    "no tape": ({"tape": {"enabled": False}}, 0),
    "vhs all on": ({k: {"enabled": True} for k in ["input", "camera", "osd", "timecode", "tbc", "rf", "capture"]}, 0),
    "ld": ({"ld": {"enabled": True}}, 0), "ced": ({"ced": {"enabled": True}}, 0),
    "ced before dvd": ({"ced": {"enabled": True}, "dvd": {"enabled": True}}, 0),
    "dvd": ({"dvd": {"enabled": True}}, 0),
    "dvd s-video": ({"dvd": {"enabled": True, "output": "s_video"}}, 0),
    "dvd component": ({"dvd": {"enabled": True, "output": "component"}}, 0),
    "dvd direct": ({"dvd": {"enabled": True, "output": "direct"}}, 0),
    "vcd": ({"vcd": {"enabled": True}}, 0),
}


def check(item):
    name, (base, fmt) = item
    args = [json.dumps(base), json.dumps({"format_index": fmt})]
    call = lambda mode, *more: subprocess.run([exe, mode, *args, *more], capture_output=True, encoding="utf8", check=True).stdout
    values = json.loads(call("values"))
    t = table(values)
    grey = [c["p"] for c in controls if not c["p"].startswith("audio.") and not g.RECAM.IsActive(t, c["p"], False, True)]
    return f"{name}: {len(grey)} grey, {call('effect', ','.join(grey)).strip()}"


for item in BASES.items():
    print(check(item), flush=True)
