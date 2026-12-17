-- Require the complete optional tracking schema by object type and name.
-- This is a completeness check, not schema authentication.
WITH required(type, name) AS (VALUES
    ('table', 'cancel_request'),
    ('table', 'cancel_ack'),
    ('table', 'worker_claim'),
    ('table', 'worker_cleanup'),
    ('table', 'worker_launch_intent'),
    ('view', 'pending_cancellation'),
    ('view', 'pending_worker'),
    ('view', 'eligible_worker_launch'),
    ('trigger', 'scheduler_drain_guard'),
    ('trigger', 'cancel_request_guard'),
    ('trigger', 'cancel_ack_guard'),
    ('trigger', 'cancel_request_no_update'),
    ('trigger', 'cancel_request_no_delete'),
    ('trigger', 'cancel_ack_no_update'),
    ('trigger', 'cancel_ack_no_delete'),
    ('trigger', 'cancel_quarantine'),
    ('trigger', 'cancel_receipt_guard'),
    ('trigger', 'cancel_ack_release'),
    ('trigger', 'quarantine_stale_release'),
    ('trigger', 'worker_claim_guard'),
    ('trigger', 'worker_cleanup_guard'),
    ('trigger', 'worker_claim_no_update'),
    ('trigger', 'worker_claim_no_delete'),
    ('trigger', 'worker_cleanup_no_update'),
    ('trigger', 'worker_cleanup_no_delete'),
    ('trigger', 'worker_replacement_guard'),
    ('trigger', 'worker_receipt_guard'),
    ('trigger', 'worker_ack_guard'),
    ('trigger', 'worker_launch_intent_guard'),
    ('trigger', 'worker_launch_intent_no_update'),
    ('trigger', 'worker_launch_intent_no_delete')
)
SELECT NOT EXISTS (
    SELECT 1 FROM required r WHERE NOT EXISTS (
        SELECT 1 FROM sqlite_schema s WHERE s.type=r.type AND s.name=r.name
    )
);
