SELECT (SELECT count(*) FROM train WHERE state='running'),
       (SELECT count(*) FROM pending_worker),
       (SELECT count(*) FROM pending_cancellation);
