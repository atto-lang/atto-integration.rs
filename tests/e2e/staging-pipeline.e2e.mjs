/**
 * The staging pipeline end to end: atto-staging-plan, atto-staging-materialize and
 * atto-staging-qualify, run as real programs one after another on a real Git repository.
 *
 * The materializer accepts only GitHub remotes, so origin is a GitHub SSH address and a
 * stand-in `ssh` serves it from a folder. Nothing here uses the network.
 */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test, { before } from 'node:test';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));
const REPOSITORY = 'acme/widgets';
const programs = {};

before(() => {
  for (const [name, folder] of [['plan', 'staging-synthesizer'], ['materialize', 'staging-materializer'], ['qualify', 'staging-qualification']]) {
    const cargo = spawnSync('cargo', ['build', '--quiet', '--message-format=json', '--manifest-path', join(ROOT, 'crates', folder, 'Cargo.toml')],
      { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] });
    assert.equal(cargo.status, 0, 'cargo build ' + folder);
    programs[name] = cargo.stdout.split('\n').filter(line => line.startsWith('{')).map(line => JSON.parse(line))
      .find(message => message.reason === 'compiler-artifact' && message.executable).executable;
  }
});

/** A checkout of the base commit, and a remote that has one ref per pull request. */
function world(t) {
  const folder = realpathSync(mkdtempSync(join(tmpdir(), 'atto-staging-e2e-')));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const remote = join(folder, 'remote.git');
  const checkout = join(folder, 'checkout');
  // The programs drop inherited GIT_ variables, so the stand-in is found through PATH and the identity through HOME.
  const ssh = join(folder, 'bin', 'ssh');
  mkdirSync(join(folder, 'bin'));
  writeFileSync(ssh, '#!/bin/sh\n# The last argument is the command GitHub would run: git-upload-pack \'acme/widgets.git\'\nfor command; do :; done\n'
    + 'case "$command" in git-upload-pack*) exec git-upload-pack "' + remote + '";; *) echo "refused: $command" >&2; exit 1;; esac\n');
  chmodSync(ssh, 0o755);
  mkdirSync(join(folder, 'tmp'));
  writeFileSync(join(folder, '.gitconfig'), '[user]\n  name = E2E\n  email = e2e@example.invalid\n');
  const env = {
    PATH: join(folder, 'bin') + ':' + process.env.PATH, HOME: folder, TMPDIR: join(folder, 'tmp'), GIT_CONFIG_NOSYSTEM: '1'
  };
  const run = (program, args) => spawnSync(program, args, { encoding: 'utf8', env, cwd: folder });
  const git = (repo, ...args) => {
    const done = run('git', ['-C', repo, ...args]);
    assert.equal(done.status, 0, 'git ' + args.join(' ') + '\n' + done.stderr);
    return done.stdout.trim();
  };
  assert.equal(run('git', ['init', '--quiet', '--bare', '--initial-branch=main', remote]).status, 0);
  assert.equal(run('git', ['init', '--quiet', '--initial-branch=main', checkout]).status, 0);
  const commit = files => {
    for (const [name, content] of Object.entries(files)) writeFileSync(join(checkout, name), content);
    git(checkout, 'add', '--all');
    git(checkout, 'commit', '--quiet', '-m', 'change ' + Object.keys(files));
    return git(checkout, 'rev-parse', 'HEAD');
  };
  const base = commit({ 'a.txt': 'a\n', 'b.txt': 'b\n', 'c.txt': 'c\n' });
  git(checkout, 'push', '--quiet', remote, 'main');

  const w = { folder, remote, checkout, base, git };
  /** Put a pull request on the remote and describe it as the discovery step would. */
  w.pull = (number, files, more = {}) => {
    git(checkout, 'switch', '--quiet', '--detach', base);
    const head = commit(files);
    git(checkout, 'push', '--quiet', '--force', remote, head + ':refs/pull/' + number + '/head');
    git(checkout, 'switch', '--quiet', 'main');
    return {
      repository: REPOSITORY, number, title: 'Change ' + number, url: 'https://github.com/acme/widgets/pull/' + number,
      state: 'open', merged: false, draft: false, mergeable: true, base_ref: 'main', base_sha: base,
      head_ref: 'change-' + number, head_sha: head, changed_paths: Object.keys(files), explicit_dependencies: [],
      approved_reviewers: ['reviewer'], workflow_runs: [{
        id: number, run_attempt: 1, latest_observed_attempt: 1, name: 'test', status: 'completed', conclusion: 'success',
        head_sha: head, created_at: '2026-01-01T00:00:00Z', executed_steps: 2,
        jobs: [{ id: number + 100, run_id: number, run_attempt: 1, runner_id: 7, head_sha: head, status: 'completed', conclusion: 'success', executed_steps: 2 }]
      }],
      ...more
    };
  };
  const json = (name, value) => { const path = join(folder, name); writeFileSync(path, JSON.stringify(value)); return path; };
  w.plan = pulls => {
    const output = join(folder, 'manifest.json');
    const done = run(programs.plan, [
      json('snapshot.json', { schema_version: 1, collected_at: '2026-01-01T00:00:00Z', repositories: [{ repository: REPOSITORY, truncated: false, pulls }] }),
      json('plan-policy.json', { default_min_approvals: 1, max_batch_size: 15, required_workflows: { [REPOSITORY]: ['test'] } }), output]);
    assert.equal(done.status, 0, done.stderr);
    return JSON.parse(readFileSync(output, 'utf8'));
  };
  w.materialize = (manifest, batch) => {
    const path = manifest === undefined ? join(folder, 'manifest.json') : json('edited.json', manifest);
    const done = run(programs.materialize, [checkout, path, String(batch)]);
    return { ...done, receipt: done.status === 0 ? JSON.parse(done.stdout) : null };
  };
  w.qualify = (receipt, evidence) => {
    const report = join(folder, 'report.json');
    const steps = { [REPOSITORY]: { test: { unit: ['cargo test'] } } };
    const done = run(programs.qualify, [json('receipt.json', receipt), json('evidence.json', evidence), json('policy.json', {
      required_workflows: { [REPOSITORY]: ['test'] }, required_jobs: { [REPOSITORY]: { test: ['unit'] } },
      required_material_steps: steps, required_negative_controls: { [REPOSITORY]: ['broken build is caught'] }
    }), report]);
    return { status: done.status, report: JSON.parse(readFileSync(report, 'utf8')) };
  };
  /** Everything a refused or finished run must leave as it was. */
  w.state = () => ({
    remote: git(remote, 'for-each-ref'), head: git(checkout, 'rev-parse', 'HEAD'), status: git(checkout, 'status', '--porcelain'),
    branches: git(checkout, 'for-each-ref', 'refs/heads'), worktrees: git(checkout, 'worktree', 'list').split('\n').length
  });
  w.candidates = () => git(checkout, 'for-each-ref', 'refs/atto-integration/candidates');
  git(checkout, 'remote', 'add', 'origin', 'git@github.com:acme/widgets.git');
  return w;
}

/** Evidence that the required checks really ran on this commit. */
const passing = (receipt, sha = receipt.candidate_commit_sha) => ({
  schema_version: 4, candidate_commit_sha: receipt.candidate_commit_sha, candidate_tree_sha: receipt.candidate_tree_sha,
  manifest_sha256: receipt.manifest_sha256, formal_checks: [],
  workflow_runs: [{
    id: 1, run_attempt: 1, latest_observed_attempt: 1, name: 'test', created_at: '2026-01-02T00:00:00Z',
    url: 'https://example.invalid/run/1', head_sha: sha,
    status: 'completed', conclusion: 'success', executed_steps: 1,
    jobs: [{
      id: 2, run_id: 1, run_attempt: 1, runner_id: 7, head_sha: sha, name: 'unit', status: 'completed', conclusion: 'success', executed_steps: 1,
      steps: [{ number: 1, name: 'cargo test', status: 'completed', conclusion: 'success', checkout: {
        run_id: 1, run_attempt: 1, job_id: 2, runner_id: 7, step_number: 1, before_commit: sha, after_commit: sha,
        before_tree: receipt.candidate_tree_sha, after_tree: receipt.candidate_tree_sha, before_clean: true, after_clean: true,
        manifest_sha256: receipt.manifest_sha256, evidence_sha256: 'f'.repeat(64)
      } }]
    }]
  }],
  negative_controls: [{
    id: 3, name: 'broken build is caught', created_at: '2026-01-02T00:00:00Z', candidate_commit_sha: sha, status: 'PASSED',
    executed_tests: 1, assertions: 1, evidence_sha: 'e'.repeat(64), evidence_url: 'https://example.invalid/control/3'
  }]
});

const refused = (result, message) => { assert.notEqual(result.status, 0, 'must be refused'); assert.match(result.stderr, message); };

test('two independent pull requests become one qualified candidate, and nothing is pushed', t => {
  const w = world(t);
  const manifest = w.plan([w.pull(1, { 'a.txt': 'A\n' }), w.pull(2, { 'b.txt': 'B\n' })]);
  assert.deepEqual(manifest.body.batches.map(batch => batch.candidates.map(c => c.pull_request)), [[1, 2]]);
  const before = w.state();
  const { receipt, stderr } = w.materialize(undefined, 0);
  assert.ok(receipt, stderr);
  assert.deepEqual(w.state(), before);

  const show = name => w.git(w.checkout, 'show', receipt.candidate_ref + ':' + name);
  assert.deepEqual([show('a.txt'), show('b.txt'), show('c.txt')], ['A', 'B', 'c']);
  assert.equal(w.git(w.checkout, 'rev-parse', receipt.candidate_ref + '^{tree}'), receipt.candidate_tree_sha);
  const log = w.git(w.checkout, 'log', '--format=%B', w.base + '..' + receipt.candidate_ref);
  for (const pr of receipt.source_prs) assert.ok(log.includes('Atto-Source-Head: ' + pr.head_sha));

  const { status, report } = w.qualify(receipt, passing(receipt));
  assert.deepEqual([status, report.status, report.reasons], [0, 'QUALIFIED', []]);
  assert.equal(report.remote_promotion_allowed, false);
});

test('a dependent pull request lands in a later batch that includes the earlier one', t => {
  const w = world(t);
  const manifest = w.plan([
    w.pull(1, { 'c.txt': 'C\n' }, { explicit_dependencies: [{ repository: REPOSITORY, pull_request: 2 }] }),
    w.pull(2, { 'a.txt': 'A\n' })
  ]);
  assert.deepEqual(manifest.body.batches.map(batch => batch.candidates.map(c => c.pull_request)), [[2], [1]]);
  const { receipt, stderr } = w.materialize(undefined, 1);
  assert.ok(receipt, stderr);
  assert.deepEqual(receipt.source_prs.map(pr => pr.number), [2, 1]);
  assert.equal(w.git(w.checkout, 'show', receipt.candidate_ref + ':a.txt'), 'A');
});

test('a pull request that is not ready blocks itself and whatever depends on it', t => {
  const w = world(t);
  const failed = w.pull(3, { 'c.txt': 'C\n' });
  failed.workflow_runs.push({ ...failed.workflow_runs[0], id: 99, conclusion: 'failure', created_at: '2026-01-01T01:00:00Z', jobs: [] });
  const manifest = w.plan([
    w.pull(1, { 'a.txt': 'A\n' }, { draft: true }),
    w.pull(2, { 'b.txt': 'B\n' }, { explicit_dependencies: [{ repository: REPOSITORY, pull_request: 1 }] }),
    failed
  ]);
  assert.deepEqual(manifest.body.batches, []);
  assert.deepEqual(manifest.body.blocked.map(entry => [entry.pull_request, entry.reasons.join()]), [
    [1, 'DRAFT'], [2, 'DEPENDENCY_NOT_QUALIFIED:acme/widgets#1'], [3, 'REQUIRED_WORKFLOW_LATEST_RUN_NOT_QUALIFIED:test']
  ]);
  refused(w.materialize(undefined, 0), /batch index not found/);
});

test('a pull request that changed after planning is refused', t => {
  const w = world(t);
  w.plan([w.pull(1, { 'a.txt': 'A\n' })]);
  w.pull(1, { 'a.txt': 'something nobody reviewed\n' });
  const before = w.state();
  refused(w.materialize(undefined, 0), /fetched head differs from manifest/);
  assert.deepEqual(w.state(), before);
  assert.equal(w.candidates(), '');
});

test('an edited manifest is refused', t => {
  const w = world(t);
  const manifest = w.plan([w.pull(1, { 'a.txt': 'A\n' })]);
  manifest.body.batches[0].candidates[0].head_sha = w.pull(2, { 'b.txt': 'swapped in\n' }).head_sha;
  refused(w.materialize(manifest, 0), /digest mismatch/);
  assert.equal(w.candidates(), '');
});

test('a merge conflict names the file and leaves no trace', t => {
  const w = world(t);
  // Both change a.txt, so planning puts them in separate batches. The second batch builds on the first.
  const manifest = w.plan([w.pull(1, { 'a.txt': 'one\n' }), w.pull(2, { 'a.txt': 'two\n' })]);
  assert.deepEqual(manifest.body.batches.map(batch => batch.candidates.map(c => c.pull_request)), [[1], [2]]);
  const before = w.state();
  refused(w.materialize(undefined, 1), /merge failed for acme\/widgets#2[\s\S]*a\.txt/);
  assert.deepEqual(w.state(), before);
  assert.equal(w.candidates(), '');
});

test('a pull request that changed other files than it says is refused', t => {
  const w = world(t);
  w.plan([w.pull(1, { 'a.txt': 'A\n' }, { changed_paths: ['b.txt'] })]);
  refused(w.materialize(undefined, 0), /path inventory differs/);
  assert.equal(w.candidates(), '');
});

test('a checkout with unsaved work, a moved base or another origin is refused', t => {
  const w = world(t);
  w.plan([w.pull(1, { 'a.txt': 'A\n' })]);
  writeFileSync(join(w.checkout, 'notes.txt'), 'unsaved\n');
  refused(w.materialize(undefined, 0), /working tree is dirty/);
  assert.equal(readFileSync(join(w.checkout, 'notes.txt'), 'utf8'), 'unsaved\n');
  w.git(w.checkout, 'add', '--all');
  w.git(w.checkout, 'commit', '--quiet', '-m', 'move on');
  refused(w.materialize(undefined, 0), /differs from manifest base/);
  w.git(w.checkout, 'reset', '--quiet', '--hard', w.base);
  w.git(w.checkout, 'remote', 'set-url', 'origin', 'git@github.com:acme/widgets-fork.git');
  refused(w.materialize(undefined, 0), /not the expected GitHub repository/);
  assert.equal(w.candidates(), '');
});

test('running twice does not replace the first candidate', t => {
  const w = world(t);
  w.plan([w.pull(1, { 'a.txt': 'A\n' })]);
  assert.ok(w.materialize(undefined, 0).receipt);
  const first = w.candidates();
  refused(w.materialize(undefined, 0), /expected absent/);
  assert.equal(w.candidates(), first);
});

test('checks count only when they ran, passed, and ran on the candidate itself', t => {
  const w = world(t);
  const pull = w.pull(1, { 'a.txt': 'A\n' });
  w.plan([pull]);
  const { receipt } = w.materialize(undefined, 0);
  const change = edit => { const evidence = passing(receipt); edit(evidence); return evidence; };
  for (const [name, evidence, reason] of [
    ['on the pull request instead', passing(receipt, pull.head_sha), /MISSING_OR_STALE:test/],
    ['a later run failed', change(e => e.workflow_runs.push({ ...e.workflow_runs[0], id: 8, conclusion: 'failure', created_at: '2026-01-03T00:00:00Z', jobs: e.workflow_runs[0].jobs.map(job => ({ ...job, id: 9, run_id: 8, steps: job.steps.map(step => ({ ...step, checkout: { ...step.checkout, run_id: 8, job_id: 9 } })) })) })), /NOT_EXECUTED_AND_GREEN:test/],
    ['the test step was skipped', change(e => { e.workflow_runs[0].jobs[0].steps[0].conclusion = 'skipped'; }), /MATERIAL_STEPS_NOT_VERIFIED:test/],
    ['the run was started again since', change(e => { e.workflow_runs[0].latest_observed_attempt = 2; }), /WORKFLOW_ATTEMPT_NOT_CURRENT/],
    ['the files changed during the step', change(e => { e.workflow_runs[0].jobs[0].steps[0].checkout.after_clean = false; }), /MATERIAL_STEPS_NOT_VERIFIED:test/],
    ['a job is missing', change(e => { e.workflow_runs[0].jobs = []; }), /JOB_ROSTER_MISMATCH:test/],
    ['the negative control ran no tests', change(e => { e.negative_controls[0].executed_tests = 0; }), /NEGATIVE_CONTROL_NOT_PASSED/],
    ['no evidence at all', change(e => { e.workflow_runs = []; e.negative_controls = []; }), /MISSING_OR_STALE:test/]
  ]) {
    const { status, report } = w.qualify(receipt, evidence);
    assert.deepEqual([status, report.status], [2, 'BLOCKED'], name);
    assert.match(report.reasons.join(), reason, name);
  }
});
