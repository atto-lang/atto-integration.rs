---------------- MODULE IntegrationQueue ----------------
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS NoSha, ShaA, ShaB, RequiredChecks

ASSUME NoSha # ShaA
ASSUME NoSha # ShaB
ASSUME ShaA # ShaB
ASSUME RequiredChecks # {}

VARIABLES
  mainSha,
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
  <<mainSha, sourceHead, expectedHead, expectedBase, mainBase,
    candidateSha, candidateRef, checks, approved, protected, bypass,
    mergeGroupPassed, phase>>

AllChecksPass ==
  checks = [c \in RequiredChecks |-> "PASS"]

ExactHeadAndBase ==
  /\ sourceHead = expectedHead
  /\ expectedBase = mainBase

Init ==
  /\ mainSha \in {ShaA, ShaB}
  /\ sourceHead \in {ShaA, ShaB}
  /\ expectedHead \in {ShaA, ShaB}
  /\ expectedBase \in {ShaA, ShaB}
  /\ mainBase \in {ShaA, ShaB}
  /\ candidateSha \in {ShaA, ShaB}
  /\ candidateRef = NoSha
  /\ checks = [c \in RequiredChecks |-> "MISSING"]
  /\ approved = FALSE
  /\ protected = FALSE
  /\ bypass = FALSE
  /\ mergeGroupPassed = FALSE
  /\ phase = "DISCOVERED"

PublishCandidate ==
  /\ phase = "DISCOVERED"
  /\ candidateRef = NoSha
  /\ candidateRef' = candidateSha
  /\ phase' = "BUILT"
  /\ UNCHANGED <<mainSha, sourceHead, expectedHead, expectedBase, mainBase,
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
  /\ UNCHANGED <<mainSha, sourceHead, expectedHead, expectedBase, mainBase,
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
  /\ UNCHANGED <<mainSha, sourceHead, expectedHead, expectedBase, mainBase,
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
  /\ UNCHANGED <<sourceHead, expectedHead, expectedBase, mainBase, candidateSha,
                  candidateRef, checks, approved, protected, bypass,
                  mergeGroupPassed>>

Next == PublishCandidate \/ Qualify \/ Enqueue \/ Merge

TypeOK ==
  /\ mainSha \in {ShaA, ShaB}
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

MainOnlyChangesAfterQualifiedMerge ==
  phase # "MERGED" => mainSha # NoSha

Spec == Init /\ [][Next]_vars

====
