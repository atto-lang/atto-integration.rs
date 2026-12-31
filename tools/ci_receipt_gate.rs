//! Conservative receipt-policy model. This is not a GitHub adapter or a merge command.
//! The caller must independently authenticate all provenance, required-job inventory,
//! job classifications, review and authorization fields. No source export occurs here.
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome { Passed, Failed, Skipped, Cancelled, Pending }

#[derive(Clone, Copy, Debug)]
struct Job<'a> {
    id: u64,
    key: &'a str, // globally unambiguous workflow/job/matrix identifier
    checkout: &'a str,
    material_steps_executed: u32,
    outcome: Outcome,
}

#[derive(Clone, Copy, Debug)]
enum Origin { Source, PrivateMirror }

struct Candidate<'a> {
    head: &'a str,
    tree: &'a str,
    base: &'a str,
    required: &'a [&'a str],
}

struct Receipt<'a> {
    claimed_head: &'a str,
    checkout: &'a str,
    tree: &'a str,
    base: &'a str,
    origin: Origin,
    authenticated: bool,
    mirror_authorized: bool, // independently checked destination grant, not a caller-selected origin label
    independent_review: bool,
    jobs: &'a [Job<'a>],
}

#[derive(Debug, PartialEq, Eq)]
enum Decision { QualifiedModel, Invalid, Stale, Failed, NotExecuted, ReviewRequired }

fn oid(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}

fn qualify(c: &Candidate<'_>, r: &Receipt<'_>) -> Decision {
    if !r.authenticated || ![c.head,c.tree,c.base,r.claimed_head,r.checkout,r.tree,r.base]
        .into_iter().all(oid) {
        return Decision::Invalid;
    }
    if c.head != r.claimed_head || c.tree != r.tree || c.base != r.base {
        return Decision::Stale;
    }
    if matches!(r.origin, Origin::Source) && r.checkout != c.head {
        return Decision::Stale;
    }
    if matches!(r.origin, Origin::PrivateMirror) && !r.mirror_authorized {
        return Decision::Invalid;
    }
    let required: HashSet<&str> = c.required.iter().copied().collect();
    if required.is_empty() || required.len() != c.required.len()
        || required.iter().any(|k| k.trim().is_empty()) {
        return Decision::Invalid;
    }
    let mut keys = HashSet::new();
    let mut ids = HashSet::new();
    for job in r.jobs {
        if job.id == 0 || job.key.trim().is_empty() || !keys.insert(job.key)
            || !ids.insert(job.id) {
            return Decision::Invalid;
        }
        if job.checkout != r.checkout { return Decision::Stale; }
    }
    // A failing executed job cannot be hidden by an absent required job.
    if r.jobs.iter().any(|j| j.outcome == Outcome::Failed && j.material_steps_executed > 0) { return Decision::Failed; }
    if !required.is_subset(&keys) || r.jobs.iter().any(|j|
        j.outcome != Outcome::Passed || j.material_steps_executed == 0) {
        return Decision::NotExecuted;
    }
    if !r.independent_review { return Decision::ReviewRequired; }
    Decision::QualifiedModel
}

#[cfg(test)]
mod tests {
    use super::*;
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const TREE: &str = "2222222222222222222222222222222222222222";
    const BASE: &str = "3333333333333333333333333333333333333333";
    const MIRROR: &str = "4444444444444444444444444444444444444444";
    const REQUIRED: &[&str] = &["compiler/native", "formal/proof"];
    fn candidate() -> Candidate<'static> { Candidate { head: HEAD, tree: TREE, base: BASE, required: REQUIRED } }
    fn jobs(checkout: &'static str) -> [Job<'static>; 2] {
        [Job { id:1,key:REQUIRED[0],checkout,material_steps_executed:2,outcome:Outcome::Passed },
         Job { id:2,key:REQUIRED[1],checkout,material_steps_executed:1,outcome:Outcome::Passed }]
    }
    fn receipt<'a>(jobs: &'a [Job<'a>]) -> Receipt<'a> {
        Receipt { claimed_head:HEAD, checkout:HEAD, tree:TREE, base:BASE,
            origin:Origin::Source, authenticated:true, mirror_authorized:false, independent_review:true, jobs }
    }
    #[test]
    fn source_and_authorized_same_tree_mirror() {
        let src = jobs(HEAD);
        assert_eq!(qualify(&candidate(), &receipt(&src)), Decision::QualifiedModel);
        let mir = jobs(MIRROR);
        let mut r = receipt(&mir);
        r.checkout = MIRROR;
        assert_eq!(qualify(&candidate(), &r), Decision::Stale);
        r.origin = Origin::PrivateMirror;
        assert_eq!(qualify(&candidate(), &r), Decision::Invalid);
        r.mirror_authorized = true;
        assert_eq!(qualify(&candidate(), &r), Decision::QualifiedModel);
        r.tree = BASE;
        assert_eq!(qualify(&candidate(), &r), Decision::Stale);
    }
    #[test]
    fn absent_zero_step_skipped_cancelled_pending_never_pass() {
        let c = candidate();
        assert_eq!(qualify(&c, &receipt(&[])), Decision::NotExecuted);
        let mut j = jobs(HEAD);
        assert_eq!(qualify(&c, &receipt(&j[..1])), Decision::NotExecuted);
        j[0].material_steps_executed = 0;
        assert_eq!(qualify(&c, &receipt(&j)), Decision::NotExecuted);
        j[0].material_steps_executed = 1;
        for state in [Outcome::Skipped, Outcome::Cancelled, Outcome::Pending] {
            j[0].outcome = state;
            assert_eq!(qualify(&c, &receipt(&j)), Decision::NotExecuted);
        }
        j[0].outcome = Outcome::Failed;
        j[0].material_steps_executed = 0;
        assert_eq!(qualify(&c, &receipt(&j)), Decision::NotExecuted);
        j[0].material_steps_executed = 1;
        assert_eq!(qualify(&c, &receipt(&j[..1])), Decision::Failed);
    }
    #[test]
    fn duplicate_required_and_job_ids_fail_closed() {
        let mut c = candidate();
        let mut j = jobs(HEAD);
        c.required = &["compiler/native", "compiler/native"];
        assert_eq!(qualify(&c, &receipt(&j)), Decision::Invalid);
        c.required = &[];
        assert_eq!(qualify(&c, &receipt(&j)), Decision::Invalid);
        c = candidate();
        j[1].id = j[0].id;
        assert_eq!(qualify(&c, &receipt(&j)), Decision::Invalid);
        j = jobs(HEAD);
        j[1].key = j[0].key;
        assert_eq!(qualify(&c, &receipt(&j)), Decision::Invalid);
    }
    #[test]
    fn exhaustive_independent_gate_mutations() {
        // Each bit independently corrupts one necessary admission premise.
        // Across 2^10 combinations, only the all-valid assignment may qualify.
        let mut accepted = 0;
        for mask in 0u16..1024 {
            let mut j = jobs(HEAD);
            if mask & 1 != 0 { j[0].material_steps_executed = 0; }
            if mask & 2 != 0 { j[1].outcome = Outcome::Failed; }
            if mask & 4 != 0 { j[0].checkout = MIRROR; }
            if mask & 8 != 0 { j[1].id = j[0].id; }
            let mut r = receipt(&j);
            if mask & 16 != 0 { r.claimed_head = MIRROR; }
            if mask & 32 != 0 { r.tree = BASE; }
            if mask & 64 != 0 { r.base = MIRROR; }
            if mask & 128 != 0 { r.authenticated = false; }
            if mask & 256 != 0 { r.independent_review = false; }
            if mask & 512 != 0 { r.checkout = ""; }
            let admitted = qualify(&candidate(), &r) == Decision::QualifiedModel;
            assert_eq!(admitted, mask == 0, "mutation mask={mask}");
            if admitted { accepted += 1; }
        }
        assert_eq!(accepted, 1);
        eprintln!("RECEIPT_GATE_MODEL cases=1024 accepted=1 rejected=1023");
    }
}
