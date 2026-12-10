; Local post-drain obligations for the fixed-population abstract scheduler.
; Expiry is broadcast; all other effective events change at most one worker.
(set-logic QF_LIA)
(declare-const e Bool)
(declare-const r Bool)
(declare-const c Bool)
(declare-const q Bool)
(declare-const a Bool)
(declare-const op Int)
; 0 drain, 1 expire, 2 request, 3 cleanup, 4 acknowledge
(define-fun valid ((e Bool) (r Bool) (c Bool) (q Bool) (a Bool)) Bool
  (and (=> a (and c q (not r))) (=> e (not r))))
(define-fun rank ((r Bool) (c Bool) (q Bool) (a Bool)) Int
  (+ (ite r 1 0) (ite c 0 1) (ite (and r (not q)) 1 0)
     (ite (and (or r q) (not a)) 1 0)))
(define-fun quiet ((r Bool) (c Bool) (q Bool) (a Bool)) Bool
  (and (not r) c (= q a)))
(define-fun ep () Bool (or e (= op 1)))
(define-fun request () Bool (and (= op 2) r (not e) (not q)))
(define-fun ack () Bool (and (= op 4) q c (not a)))
(define-fun rp () Bool (and r (not (= op 1)) (not ack)))
(define-fun cp () Bool (or c (= op 3)))
(define-fun qp () Bool (or q request (and (= op 1) r)))
(define-fun ap () Bool (or a ack))
(define-fun before () Int (rank r c q a))
(define-fun after () Int (rank rp cp qp ap))
(assert (valid e r c q a))
(assert (and (<= 0 op) (<= op 4)))
; 1: inductive invariant
(push)(assert (not (valid ep rp cp qp ap)))(check-sat)(pop)
; 2: nonincrease
(push)(assert (> after before))(check-sat)(pop)
; 3: strict local descent whenever a worker changes
(push)(assert (or (distinct r rp) (distinct c cp) (distinct q qp) (distinct a ap)))
(assert (>= after before))(check-sat)(pop)
; 4: stable quiescence
(push)(assert (quiet r c q a))(assert (not (quiet rp cp qp ap)))(check-sat)(pop)
; 5: zero local rank iff quiet
(push)(assert (distinct (= before 0) (quiet r c q a)))(check-sat)(pop)
; 6: local bound
(push)(assert (or (< before 0) (> before 4)))(check-sat)(pop)
; 7: expiry preserves cancellation debt
(push)(assert (= op 1))(assert (distinct qp (or q r)))(check-sat)(pop)
; 8: explicit expire -> cleanup -> ack gives quiet
(push)(assert (not (quiet false true (or q r) (or a q r))))(check-sat)(pop)
; 9: mutant acknowledge without cleanup violates invariant
(push)(assert (= op 4))(assert q)(assert (not c))(assert (not a))
(assert (not (valid e false c q true)))(check-sat)(pop)
; 10: mutant expiry omits new cancellation debt
(push)(assert (= op 1))(assert r)(assert (not q))
(assert (distinct q (or q r)))(check-sat)(pop)
; 11: mutant rank omits cleanup, permitting a changed state without descent
(push)(assert (= op 3))(assert (not c))
(assert (>= (- after (ite cp 0 1)) (- before (ite c 0 1))))(check-sat)(pop)
; 12: unfair repeated drain stutters while nonquiet
(push)(assert (= op 0))(assert (not (quiet r c q a)))
(assert (and (= ep e) (= rp r) (= cp c) (= qp q) (= ap a)))(check-sat)(pop)
; 13: include the shared expiry bit in strict descent, even if no worker changes.
(push)(assert (or (distinct e ep) (distinct r rp) (distinct c cp) (distinct q qp) (distinct a ap)))
(assert (>= (+ after (ite ep 0 1)) (+ before (ite e 0 1))))(check-sat)(pop)
; 14: omitting that bit misses a first expiry of an already-clean worker.
(push)(assert (= op 1))(assert (not e))(assert (quiet r c q a))(assert (= after before))(check-sat)(pop)
; Abstract aggregation: N workers, K changed workers, and sums of local ranks.
; The per-worker obligations above justify the sum-loss premise by addition.
(declare-const n Int)
(declare-const k Int)
(declare-const sum0 Int)
(declare-const sum1 Int)
(assert (and (<= 0 n) (<= 0 k) (<= k n)))
(assert (and (<= 0 sum0) (<= sum0 (* 4 n)) (<= 0 sum1) (<= sum1 (* 4 n))))
; 15: global rank bounded for arbitrary finite N, including N=0.
(push)(assert (or (< (+ sum0 (ite e 0 1)) 0) (> (+ sum0 (ite e 0 1)) (+ (* 4 n) 1))))(check-sat)(pop)
; 16: additive descent from local loss >= K, or a newly expired shared flag.
(push)(assert (<= sum1 (- sum0 k)))(assert (or (> k 0) (distinct e ep)))
(assert (>= (+ sum1 (ite ep 0 1)) (+ sum0 (ite e 0 1))))(check-sat)(pop)
; 17: dropping the strict local-loss premise admits progress without descent.
(push)(assert (> k 0))(assert (= e ep))(assert (= sum1 sum0))
(assert (>= (+ sum1 (ite ep 0 1)) (+ sum0 (ite e 0 1))))(check-sat)(pop)
; 18: a legal aggregate step cannot increase global rank.
(push)(assert (<= sum1 (- sum0 k)))(assert (> (+ sum1 (ite ep 0 1)) (+ sum0 (ite e 0 1))))(check-sat)(pop)
