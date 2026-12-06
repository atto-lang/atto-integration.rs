---------------- MODULE IntegrationTrain ----------------
EXTENDS Naturals, FiniteSets
CONSTANTS Candidates, Passed, Failed, NotExecuted
VARIABLES queued, staged, receipts, promoted
vars == <<queued, staged, receipts, promoted>>
Init == /\ queued = Candidates /\ staged = {} /\ receipts = {} /\ promoted = FALSE
Stage(c) == /\ c \in queued /\ staged' = staged \cup {c} /\ queued' = queued \ {c} /\ UNCHANGED <<receipts,promoted>>
Record(c, status) == /\ c \in staged /\ status \in {Passed,Failed,NotExecuted} /\ receipts' = receipts \cup {[candidate |-> c,status |-> status]} /\ UNCHANGED <<queued,staged,promoted>>
Promote == /\ staged # {} /\ \A c \in staged: \E r \in receipts: r.candidate=c /\ r.status=Passed /\ promoted'=TRUE /\ UNCHANGED <<queued,staged,receipts>>
Next == \/ \E c \in Candidates: Stage(c) \/ \E c \in Candidates,s \in {Passed,Failed,NotExecuted}: Record(c,s) \/ Promote
Safety == promoted => staged # {}
Spec == Init /\ [][Next]_vars
=========================================================
