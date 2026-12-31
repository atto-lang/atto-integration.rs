-- Explicit restore boundary: operator must quarantine the copy before use.
-- The caller runs this statement and reap.sql in one IMMEDIATE transaction.
UPDATE repo SET generation=generation+1;
