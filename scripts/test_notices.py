#!/usr/bin/env python3
"""Checks of the licence-expression rules in notices.py (run: python3 -I scripts/test_notices.py)."""
import importlib.util
import sys
from pathlib import Path

spec = importlib.util.spec_from_file_location("notices", Path(__file__).with_name("notices.py"))
n = importlib.util.module_from_spec(spec)
spec.loader.exec_module(n)

cases = {
    "MIT": True,
    "MIT OR Apache-2.0": True,
    "Apache-2.0/MIT": True,
    "Apache-2.0 / MIT": True,
    "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT": True,
    "Apache-2.0 WITH LLVM-exception": True,
    "(MIT OR Apache-2.0) AND Unicode-3.0": True,
    "Apache-2.0 AND MIT": True,
    "GPL-3.0-only": False,
    "GPL-3.0-only OR MIT": True,      # a choice qualifies if one choice does
    "MIT AND GPL-2.0-or-later": False,  # AND needs both
    "LGPL-2.1-or-later": False,
    "MIT OR (GPL-2.0-only AND LGPL-3.0)": True,
    "Apache-2.0 WITH GCC-exception-3.1": False,
    "": False,
}
bad = [(e, want) for e, want in cases.items() if n.allowed_expr(e) != want]
for e, want in bad:
    print(f"FAIL: {e!r} should be {want}")
print("ok" if not bad else f"{len(bad)} failing")
sys.exit(1 if bad else 0)
