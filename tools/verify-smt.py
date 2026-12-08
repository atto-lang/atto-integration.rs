#!/usr/bin/env python3
"""Execute the committed SMT models and fail on any unexpected solver response."""
import hashlib
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
MODELS = (
    ("receipt_admission_gate.smt2", 10, 4),
    ("workflow_attempt_gate.smt2", 11, 6),
)


def verify():
    version = subprocess.run(["z3", "-version"], capture_output=True, text=True, timeout=15, check=True)
    if version.stderr or not version.stdout.startswith("Z3 version "):
        raise ValueError("unexpected solver version response")
    print(version.stdout.strip())
    for name, unsat, sat in MODELS:
        model = ROOT / "formal" / name
        digest = hashlib.sha256(model.read_bytes()).hexdigest()
        result = subprocess.run(["z3", "-smt2", str(model)], capture_output=True, text=True, timeout=60, check=True)
        expected = ["unsat"] * unsat + ["sat"] * sat
        if result.stderr or result.stdout.splitlines() != expected:
            raise ValueError(f"{name}: unexpected solver response: {result.stdout!r}, stderr={result.stderr!r}")
        print(f"PASS {name} sha256={digest}: {unsat} UNSAT, {sat} SAT")


if __name__ == "__main__":
    try:
        verify()
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        print(f"SMT verification failed: {exc}", file=sys.stderr)
        sys.exit(1)
