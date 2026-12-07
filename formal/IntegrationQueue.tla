---------------- MODULE IntegrationQueue ----------------
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS NoSha, ShaA, ShaB, RequiredChecks

ASSUME NoSha # ShaA
ASSUME NoSha # ShaB
ASSUME ShaA # ShaB
ASSUME RequiredChecks # {}

VARIABLES
  mainSha,
  initialMainSha,
  sourceHead,
  expectedHead,
  expectedBase,
  mainBase,
  candidateSha,
  candidateRef,
  checks,
  approved,
  protected,
  bypass,
  mergeGroupPassed,
  phase

vars ==
  <<mainSha, initialMainSha, sourceHead, expectedHead, expectedBase, mainBase,
    candidateSha, candidateRef, checks, approved, protected, bypass,
    mergeGroupPassed, phase>>

AllChecksPass ==
  checks = [c \in RequiredChecks |-> "PASS"]

ExactHeadAndBase ==
  /\ sourceHead = expectedHead
  /\ expectedBase = mainBase

Init ==
  /\ initialMainSha \in {ShaA, ShaB}
  /\ mainSha = initialMainSha
  /\ mainBase = initialMainSha
  /\ sourceHead \in {ShaA, ShaB}
  /\ expectedHead \in {ShaA, ShaB}
  /\ expectedBase \in {ShaA, ShaB}
  /\ mainBase \in {ShaA, ShaB}
  /\ candidateSha \in {ShaA, ShaB}
  /\ candidateRef = NoSha
  /\ checks \in [RequiredChecks -> {"MISSING", "PASS", "FAIL"}]
  /\ approved \in BOOLEAN
  /\ protected \in BOOLEAN
  /\ bypass \in BOOLEAN
  /\ mergeGroupPassed \in BOOLEAN
  /\ phase = "DISCOVERED"

PublishCandidate ==
  /\ phase = "DISCOVERED"
  /\ candidateRef = NoSha
  /\ candidateRef' = candidateSha
  /\ phase' = "BUILT"
  /\ UNCHANGED <<mainSha, initialMainSha, sourceHead, expectedHead, expectedBase, mainBase,
                  candidateSha, checks, approved, protected, bypass,
                  mergeGroupPassed>>

Qualify ==
  /\ phase = "BUILT"
  /\ candidateRef = candidateSha
  /\ AllChecksPass
  /\ ExactHeadAndBase
  /\ approved
  /\ protected
  /\ ~bypass
  /\ phase' = "QUALIFIED"
  /\ UNCHANGED <<mainSha, initialMainSha, sourceHead, expectedHead, expectedBase, mainBase,
                  candidateSha, candidateRef, checks, approved, protected,
                  bypass, mergeGroupPassed>>

Enqueue ==
  /\ phase = "QUALIFIED"
  /\ candidateRef = candidateSha
  /\ ExactHeadAndBase
  /\ AllChecksPass
  /\ approved
  /\ protected
  /\ ~bypass
  /\ phase' = "ENQUEUED"
  /\ UNCHANGED <<mainSha, initialMainSha, sourceHead, expectedHead, expectedBase, mainBase,
                  candidateSha, candidateRef, checks, approved, protected,
                  bypass, mergeGroupPassed>>

Merge ==
  /\ phase = "ENQUEUED"
  /\ candidateRef = candidateSha
  /\ ExactHeadAndBase
  /\ AllChecksPass
  /\ approved
  /\ protected
  /\ ~bypass
  /\ mergeGroupPassed
  /\ mainSha' = candidateSha
  /\ phase' = "MERGED"
  /\ UNCHANGED <<initialMainSha, sourceHead, expectedHead, expectedBase, mainBase, candidateSha,
                  candidateRef, checks, approved, protected, bypass,
                  mergeGroupPassed>>

Next == PublishCandidate \/ Qualify \/ Enqueue \/ Merge

TypeOK ==
  /\ mainSha \in {ShaA, ShaB}
  /\ initialMainSha \in {ShaA, ShaB}
  /\ candidateRef \in {NoSha, ShaA, ShaB}
  /\ phase \in {"DISCOVERED", "BUILT", "QUALIFIED", "ENQUEUED", "MERGED"}

NoUnqualifiedEnqueue ==
  phase \in {"ENQUEUED", "MERGED"} =>
    /\ AllChecksPass
    /\ ExactHeadAndBase
    /\ approved
    /\ protected
    /\ ~bypass

NoMergeWithoutMergeGroup ==
  phase = "MERGED" => mergeGroupPassed

CandidateRefNeverChangesAfterCreate ==
  phase \in {"BUILT", "QUALIFIED", "ENQUEUED", "MERGED"} =>
    candidateRef = candidateSha

MainUnchangedUntilQualifiedMerge ==
  phase # "MERGED" => mainSha = initialMainSha

MainUpdatedOnlyToCandidate ==
  phase = "MERGED" => mainSha = candidateSha

Spec == Init /\ [][Next]_vars

====
