#!/usr/bin/env python3
"""Finite-state safety model for AttoLang candidate publication and promotion.

This is an executable bounded model, not a proof of the GitHub service itself.
Every explored state is checked; deliberate weakened-guard mutations must yield
counterexamples, so the model checks both the invariant and its sensitivity.
"""
from __future__ import annotations

from itertools import product

CHECK_STATES = ("MISSING", "PASS", "FAIL_OR_NOT_EXECUTED")
BOOLEAN_GUARDS = ("approved", "head_exact", "base_exact", "protected", "bypass")


def candidate_ref_transition(existing: str | None, requested: str) -> tuple[str | None, str]:
    """Model create-only ref publication."""
    if existing is None:
        return requested, "CREATED"
    if existing == requested:
        return existing, "IDEMPOTENT"
    return existing, "REJECTED"


def can_enqueue(checks: tuple[str, ...], guards: dict[str, bool], ignored: frozenset[str] = frozenset()) -> bool:
    checks_pass = all(state == "PASS" for state in checks)
    return (
        checks_pass
        and (guards["approved"] or "approved" in ignored)
        and (guards["head_exact"] or "head_exact" in ignored)
        and (guards["base_exact"] or "base_exact" in ignored)
        and (guards["protected"] or "protected" in ignored)
        and (not guards["bypass"] or "bypass" in ignored)
    )


def can_merge(checks: tuple[str, ...], guards: dict[str, bool], merge_group_passed: bool,
              ignored: frozenset[str] = frozenset()) -> bool:
    return can_enqueue(checks, guards, ignored) and merge_group_passed


def main() -> int:
    explored = 0
    enqueue_allowed = 0
    merge_allowed = 0

    for checks in product(CHECK_STATES, repeat=3):
        for values in product((False, True), repeat=len(BOOLEAN_GUARDS)):
            guards = dict(zip(BOOLEAN_GUARDS, values))
            for merge_group_passed in (False, True):
                explored += 1
                enqueue = can_enqueue(checks, guards)
                merge = can_merge(checks, guards, merge_group_passed)
                if enqueue:
                    enqueue_allowed += 1
                    assert all(x == "PASS" for x in checks)
                    assert guards["approved"]
                    assert guards["head_exact"]
                    assert guards["base_exact"]
                    assert guards["protected"]
                    assert not guards["bypass"]
                if merge:
                    merge_allowed += 1
                    assert enqueue
                    assert merge_group_passed

    # Exhaustive create-only ref transition table. Existing refs never move.
    refs = (None, "A", "B", "C")
    for existing in refs:
        for requested in ("A", "B", "C"):
            after, outcome = candidate_ref_transition(existing, requested)
            if existing is None:
                assert after == requested and outcome == "CREATED"
            elif existing == requested:
                assert after == existing and outcome == "IDEMPOTENT"
            else:
                assert after == existing and outcome == "REJECTED"

    # Mutation controls: removing each individual promotion guard must expose
    # at least one violating state. This verifies that the safety checks matter.
    controls = 0
    failing_checks = ("PASS", "PASS", "PASS")
    valid_guards = {
        "approved": True, "head_exact": True, "base_exact": True,
        "protected": True, "bypass": False
    }
    for guard in BOOLEAN_GUARDS:
        mutant = dict(valid_guards)
        if guard == "bypass":
            mutant[guard] = True
        else:
            mutant[guard] = False
        weakened = can_merge(failing_checks, mutant, True, frozenset({guard}))
        safe = can_merge(failing_checks, mutant, True)
        assert weakened and not safe, f"mutation control failed to detect removed guard: {guard}"
        controls += 1

    print(f"PASS: explored={explored}; enqueue_allowed={enqueue_allowed}; merge_allowed={merge_allowed}")
    print(f"PASS: create-only reference states={len(refs) * 3}; mutation controls={controls}/{len(BOOLEAN_GUARDS)}")
    print("SCOPE: bounded safety model only; no claim of GitHub API, runner, or distributed atomicity proof")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
