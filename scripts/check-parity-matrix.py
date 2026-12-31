#!/usr/bin/env python3
"""Validate the cross-backend parity ledger without assuming any backend passes."""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

EXPECTED_BACKENDS = {"java", "rs", "llvm", "forge", "wasm", "net", "cranelift", "js", "wasmtime"}
SHA_RE = re.compile(r"^[0-9a-fA-F]{40}$")
ALLOWED_STATUS = {"NOT_QUALIFIED", "QUALIFIED"}


def validate(matrix: dict) -> list[str]:
    errors: list[str] = []
    if matrix.get("schema_version") != 1:
        errors.append("unsupported parity matrix schema_version")
    contracts = matrix.get("required_contracts")
    if not isinstance(contracts, list) or not contracts:
        errors.append("required_contracts must be a non-empty array")
        return errors
    contract_ids = [c.get("id") for c in contracts if isinstance(c, dict)]
    if len(contract_ids) != len(contracts) or len(set(contract_ids)) != len(contract_ids):
        errors.append("required contract IDs must be present and unique")
    expected_contracts = set(contract_ids)

    backends = matrix.get("backends")
    if not isinstance(backends, list):
        errors.append("backends must be an array")
        return errors
    backend_ids = [b.get("id") for b in backends if isinstance(b, dict)]
    if len(backend_ids) != len(backends) or len(set(backend_ids)) != len(backend_ids):
        errors.append("backend IDs must be present and unique")
    if set(backend_ids) != EXPECTED_BACKENDS:
        errors.append(f"backend set mismatch: expected {sorted(EXPECTED_BACKENDS)}, found {sorted(set(backend_ids))}")

    for backend in backends:
        if not isinstance(backend, dict):
            continue
        backend_id = backend.get("id", "<missing>")
        status = backend.get("qualification")
        if status not in ALLOWED_STATUS:
            errors.append(f"{backend_id}: invalid qualification state {status!r}")
        entries = backend.get("contracts")
        if not isinstance(entries, list):
            errors.append(f"{backend_id}: contracts must be an array")
            continue
        ids = [e.get("id") for e in entries if isinstance(e, dict)]
        if len(ids) != len(entries) or len(set(ids)) != len(ids):
            errors.append(f"{backend_id}: contract IDs must be present and unique")
        if set(ids) != expected_contracts:
            errors.append(f"{backend_id}: contract coverage does not match required contract set")
        for entry in entries:
            if not isinstance(entry, dict):
                continue
            state = entry.get("status")
            evidence = entry.get("evidence_ref")
            if state not in ALLOWED_STATUS:
                errors.append(f"{backend_id}/{entry.get('id')}: invalid status {state!r}")
            if state == "QUALIFIED" and (not isinstance(evidence, str) or not SHA_RE.fullmatch(evidence)):
                errors.append(f"{backend_id}/{entry.get('id')}: QUALIFIED requires an exact 40-character evidence SHA")
            if state == "NOT_QUALIFIED" and evidence is not None:
                errors.append(f"{backend_id}/{entry.get('id')}: unqualified entry must not claim evidence")
    return errors


def main() -> int:
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("config/parity-contracts.json")
    matrix = json.loads(path.read_text(encoding="utf-8"))
    errors = validate(matrix)
    if errors:
        for error in errors:
            print(f"FAIL: {error}")
        return 1
    print(f"PASS: {len(matrix['backends'])} backends cover {len(matrix['required_contracts'])} required contracts.")
    qualified = sum(
        entry["status"] == "QUALIFIED"
        for backend in matrix["backends"]
        for entry in backend["contracts"]
    )
    total = sum(len(backend["contracts"]) for backend in matrix["backends"])
    print(f"Qualified contract/backend pairs: {qualified}/{total}; unqualified pairs are intentionally not promoted.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
