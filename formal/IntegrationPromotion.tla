---------------- MODULE IntegrationPromotion ----------------
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS Base, Candidate, ConcurrentHead, ManifestId,
          NoHead, NoManifest

ASSUME Base # Candidate
ASSUME Base # ConcurrentHead
ASSUME Candidate # ConcurrentHead

VARIABLES target,
          expected,
          candidate,
          evidenceCandidate,
          evidenceManifest,
          manifest,
          workflowHead,
          workflowOk,
          jobsExecuted,
          negativeOk,
          formalOk,
          qualified,
          approved,
          promoted,
          promotedOnce,
          previousTarget,
          history

vars == <<target, expected, candidate, evidenceCandidate,
          evidenceManifest, manifest, workflowHead, workflowOk,
          jobsExecuted, negativeOk, formalOk, qualified, approved,
          promoted, promotedOnce, previousTarget, history>>

Init ==
  /\ target = Base
  /\ expected = Base
  /\ candidate = Candidate
  /\ evidenceCandidate = Candidate
  /\ evidenceManifest = ManifestId
  /\ manifest = ManifestId
  /\ workflowHead = Candidate
  /\ workflowOk = FALSE
  /\ jobsExecuted = FALSE
  /\ negativeOk = FALSE
  /\ formalOk = FALSE
  /\ qualified = FALSE
  /\ approved = FALSE
  /\ promoted = FALSE
  /\ promotedOnce = FALSE
  /\ previousTarget = NoHead
  /\ history = <<>>

EvidenceComplete ==
  /\ evidenceCandidate = candidate
  /\ evidenceManifest = manifest
  /\ workflowHead = candidate
  /\ workflowOk
  /\ jobsExecuted
  /\ negativeOk
  /\ formalOk

RecordWorkflowSuccess ==
  /\ workflowHead' = candidate
  /\ workflowOk' = TRUE
  /\ UNCHANGED <<target, expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, jobsExecuted,
                   negativeOk, formalOk, qualified, approved, promoted,
                   promotedOnce, previousTarget, history>>

RecordExecutedJobs ==
  /\ jobsExecuted' = TRUE
  /\ UNCHANGED <<target, expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, workflowHead, workflowOk,
                   negativeOk, formalOk, qualified, approved, promoted, promotedOnce,
                   previousTarget, history>>

RecordNegativeControl ==
  /\ negativeOk' = TRUE
  /\ UNCHANGED <<target, expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, workflowHead, workflowOk,
                   jobsExecuted, formalOk, qualified, approved, promoted, promotedOnce,
                   previousTarget, history>>

RecordFormalProof ==
  /\ formalOk' = TRUE
  /\ UNCHANGED <<target, expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, workflowHead, workflowOk,
                   jobsExecuted, negativeOk, qualified, approved, promoted, promotedOnce,
                   previousTarget, history>>

Qualify ==
  /\ ~qualified
  /\ EvidenceComplete
  /\ qualified' = TRUE
  /\ UNCHANGED <<target, expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, workflowHead, workflowOk,
                   jobsExecuted, negativeOk, formalOk, approved, promoted, promotedOnce,
                   previousTarget, history>>

Approve ==
  /\ qualified
  /\ ~approved
  /\ approved' = TRUE
  /\ UNCHANGED <<target, expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, workflowHead, workflowOk,
                   jobsExecuted, negativeOk, formalOk, qualified, promoted, promotedOnce,
                   previousTarget, history>>

Promote ==
  /\ qualified
  /\ approved
  /\ ~promoted
  /\ ~promotedOnce
  /\ target = expected
  /\ previousTarget' = target
  /\ target' = candidate
  /\ promoted' = TRUE
  /\ promotedOnce' = TRUE
  /\ history' = Append(history,
       [oldTarget |-> target,
        expectedHead |-> expected,
        newTarget |-> candidate,
        receiptCandidate |-> evidenceCandidate,
        receiptManifest |-> evidenceManifest])
  /\ UNCHANGED <<expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, workflowHead, workflowOk,
                   jobsExecuted, negativeOk, formalOk, qualified, approved>>

ConcurrentUpdate ==
  /\ ~promotedOnce
  /\ target # ConcurrentHead
  /\ target' = ConcurrentHead
  /\ UNCHANGED <<expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, workflowHead, workflowOk,
                   jobsExecuted, negativeOk, formalOk, qualified, approved,
                   promoted, promotedOnce, previousTarget, history>>

Rollback ==
  /\ promoted
  /\ target = candidate
  /\ target' = previousTarget
  /\ promoted' = FALSE
  /\ approved' = FALSE
  /\ UNCHANGED <<expected, candidate, evidenceCandidate,
                   evidenceManifest, manifest, workflowHead, workflowOk,
                   jobsExecuted, negativeOk, formalOk, qualified, promotedOnce,
                   previousTarget, history>>

Next ==
  \/ RecordWorkflowSuccess
  \/ RecordExecutedJobs
  \/ RecordNegativeControl
  \/ RecordFormalProof
  \/ Qualify
  \/ Approve
  \/ Promote
  \/ ConcurrentUpdate
  \/ Rollback

TypeOK ==
  /\ target \in {Base, Candidate, ConcurrentHead}
  /\ expected \in {Base, Candidate, ConcurrentHead}
  /\ candidate = Candidate
  /\ evidenceCandidate \in {Candidate, NoHead}
  /\ evidenceManifest \in {ManifestId, NoManifest}
  /\ manifest = ManifestId
  /\ workflowHead \in {Candidate, NoHead}
  /\ workflowOk \in BOOLEAN
  /\ jobsExecuted \in BOOLEAN
  /\ negativeOk \in BOOLEAN
  /\ formalOk \in BOOLEAN
  /\ qualified \in BOOLEAN
  /\ approved \in BOOLEAN
  /\ promoted \in BOOLEAN
  /\ promotedOnce \in BOOLEAN
  /\ previousTarget \in {NoHead, Base, Candidate, ConcurrentHead}
  /\ history \in Seq([oldTarget : {Base, Candidate, ConcurrentHead},
                       expectedHead : {Base, Candidate, ConcurrentHead},
                       newTarget : {Base, Candidate, ConcurrentHead},
                       receiptCandidate : {Candidate, NoHead},
                       receiptManifest : {ManifestId, NoManifest}])

NoPromotionWithoutQualification ==
  promoted => qualified

NoPromotionWithoutApproval ==
  promoted => approved

NoPromotionWithoutEvidence ==
  promoted => EvidenceComplete

NoPromotionWithoutCAS ==
  promoted => target = candidate

HistoryWasCASQualified ==
  \A i \in 1..Len(history):
    /\ history[i].oldTarget = history[i].expectedHead
    /\ history[i].newTarget = history[i].receiptCandidate
    /\ history[i].receiptCandidate = Candidate
    /\ history[i].receiptManifest = ManifestId

Safety ==
  /\ TypeOK
  /\ NoPromotionWithoutQualification
  /\ NoPromotionWithoutApproval
  /\ NoPromotionWithoutEvidence
  /\ NoPromotionWithoutCAS
  /\ HistoryWasCASQualified

Spec == Init /\ [][Next]_vars
===============================================================
