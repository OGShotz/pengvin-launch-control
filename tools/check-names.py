"""Checks every game function number in src/ against VISE's public list for this version of the game."""
import json, re, sys
known = {}
def walk(o):
    if isinstance(o, dict):
        if "hash" in o and "name" in o: known[o["name"]] = int(str(o["hash"]), 16)
        for v in o.values(): walk(v)
    elif isinstance(o, list):
        for v in o: walk(v)
walk(json.load(open(sys.argv[1], encoding="utf-8")))
bad = 0
for name, number in re.findall(r'\("([^"]+)",\s*0x([0-9A-Fa-f_]+)\)', open("src/names.in", encoding="utf-8").read()):
    ok = known.get(name) == int(number, 16)
    bad += not ok
    print("ok   " if ok else "WRONG", name, number)
for number in set(re.findall(r'"0x([0-9A-F]{16})"', open("src/launch.luau", encoding="utf-8").read())):
    ok = int(number, 16) in known.values()
    bad += not ok
    print("ok   " if ok else "WRONG", number, [n for n, h in known.items() if h == int(number, 16)])
sys.exit(bad > 0 or len(known) < 5000)
