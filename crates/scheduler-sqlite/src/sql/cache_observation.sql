-- Advisory only. Provider identity, observation sequence and freshness are external.
CREATE TABLE scheduler_observation (
    repo INTEGER NOT NULL REFERENCES repo(id),
    generation INTEGER NOT NULL CHECK(generation > 0),
    manifest BLOB NOT NULL REFERENCES train(manifest) CHECK(length(manifest)=32 AND manifest<>zeroblob(32)),
    run_id INTEGER NOT NULL CHECK(run_id>0),
    attempt INTEGER NOT NULL CHECK(attempt>0),
    seq INTEGER NOT NULL CHECK(seq>0),
    tree BLOB NOT NULL CHECK(length(tree) IN (20,32) AND tree<>zeroblob(length(tree))),
    head BLOB NOT NULL CHECK(length(head)=length(tree) AND head<>zeroblob(length(head))),
    policy BLOB NOT NULL CHECK(length(policy)=32 AND policy<>zeroblob(32)),
    profile BLOB NOT NULL CHECK(length(profile)=32 AND profile<>zeroblob(32)),
    toolchain BLOB NOT NULL CHECK(length(toolchain)=32 AND toolchain<>zeroblob(32)),
    environment BLOB NOT NULL CHECK(length(environment)=32 AND environment<>zeroblob(32)),
    dependencies BLOB NOT NULL CHECK(length(dependencies)=32 AND dependencies<>zeroblob(32)),
    harness BLOB NOT NULL CHECK(length(harness)=32 AND harness<>zeroblob(32)),
    workflow BLOB NOT NULL CHECK(length(workflow)=32 AND workflow<>zeroblob(32)),
    status TEXT NOT NULL CHECK(status IN ('PASS','FAIL','NOT_EXECUTED','PENDING','REVOKED')),
    material_steps INTEGER NOT NULL CHECK(material_steps>=0),
    complete_roster INTEGER NOT NULL CHECK(complete_roster IN (0,1)),
    negative_controls INTEGER NOT NULL CHECK(negative_controls IN (0,1)),
    CHECK(status<>'PASS' OR (material_steps>0 AND complete_roster=1 AND negative_controls=1)),
    PRIMARY KEY(repo,run_id,seq)
) STRICT;
CREATE TRIGGER scheduler_observation_insert BEFORE INSERT ON scheduler_observation
WHEN NOT EXISTS(SELECT 1 FROM repo r JOIN train t ON t.repo=r.id
                WHERE r.id=NEW.repo AND r.generation=NEW.generation AND t.manifest=NEW.manifest)
  OR EXISTS(SELECT 1 FROM scheduler_observation o WHERE o.repo=NEW.repo AND o.run_id=NEW.run_id AND o.seq=NEW.seq)
BEGIN SELECT RAISE(ABORT,'stale, foreign or duplicate observation'); END;
CREATE TRIGGER scheduler_observation_no_update BEFORE UPDATE ON scheduler_observation
BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER scheduler_observation_no_delete BEFORE DELETE ON scheduler_observation
BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE VIEW scheduler_observation_hints AS
SELECT a.* FROM scheduler_observation a JOIN repo r ON r.id=a.repo AND r.generation=a.generation
WHERE a.status='PASS' AND NOT EXISTS (
    SELECT 1 FROM scheduler_observation b WHERE b.repo=a.repo AND b.run_id=a.run_id AND (
        b.attempt>a.attempt OR b.seq>a.seq OR b.generation<>a.generation OR b.manifest<>a.manifest
        OR b.tree<>a.tree OR b.head<>a.head OR b.policy<>a.policy OR b.profile<>a.profile
        OR b.toolchain<>a.toolchain OR b.environment<>a.environment OR b.dependencies<>a.dependencies
        OR b.harness<>a.harness OR b.workflow<>a.workflow
        OR (b.attempt=a.attempt AND b.status IN ('FAIL','NOT_EXECUTED','REVOKED'))
    )
);
