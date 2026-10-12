#!/usr/bin/env python3
"""Give every conformance case to a real SHACL engine and compare its verdict with the expected one.

    python3 tests/conformance/run_shacl.py      (needs `gulliver` on PATH and `pip install pyshacl`)
"""
import re
import subprocess
import sys
from pathlib import Path

try:
    from pyshacl import validate
    from rdflib import Graph
except ImportError:
    sys.exit("needs pyshacl: pip install pyshacl")

here = Path(__file__).resolve().parent
library = ["--library", str(here / "*.schema.yaml"), "--library", str(here / "*.model.yaml")]


def turtle(kind, target):
    out = subprocess.run(["gulliver", "convert", kind, target, *library], capture_output=True, text=True)
    if out.returncode != 0:
        sys.exit(out.stdout + out.stderr)
    return out.stdout


shapes = Graph().parse(data=turtle("schema", "@conf"), format="turtle")
failures = 0
for case in sorted(here.glob("[0-9][0-9]-*.model.yaml")):
    head = case.read_text().splitlines()[:3]
    expect = re.match(r"# expect: (\w+)", head[0]).group(1)
    data = Graph().parse(data=turtle("model", str(case)), format="turtle")
    data += shapes
    conforms, _, _ = validate(data, shacl_graph=shapes, inference="none")
    verdict = "ok" if conforms else "violation"
    mark = "ok  " if verdict == expect else "FAIL"
    failures += verdict != expect
    print(f"{mark} {case.name:62} expected {expect:9} SHACL said {verdict}")
sys.exit(1 if failures else 0)
