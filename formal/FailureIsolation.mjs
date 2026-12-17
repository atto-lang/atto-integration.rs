// Source-free bounded model; no GitHub inputs or compiler code.
// Run: node formal/FailureIsolation.mjs
import assert from "node:assert/strict";
const n = 5;
const edges = [];
for (let i = 0; i < n; i++)
  for (let j = 0; j < i; j++) edges.push([i, j]);
let cases = 0, directOnly = 0, ignoreFailures = 0;
for (let graph = 0; graph < 1 << edges.length; graph++) {
  const deps = Array.from({ length: n }, () => []);
  edges.forEach(([i, j], k) => {
    if (graph & (1 << k)) deps[i].push(j);
  });
  const reach = Array.from({ length: n }, (_, i) =>
    Array.from({ length: n }, (_, j) => i === j || deps[i].includes(j)));
  for (let k = 0; k < n; k++)
    for (let i = 0; i < n; i++)
      for (let j = 0; j < n; j++)
        reach[i][j] ||= reach[i][k] && reach[k][j];
  for (let failed = 0; failed < 1 << n; failed++) {
    cases++;
    const blocked = Array(n).fill(false);
    for (let i = 0; i < n; i++)
      blocked[i] = !!(failed & (1 << i)) || deps[i].some(j => blocked[j]);
    const oracle = reach.map(row => row.some((v, j) => v && !!(failed & (1 << j))));
    assert.deepEqual(blocked, oracle);
    const direct = deps.map((d, i) => !!(failed & (1 << i)) ||
      d.some(j => !!(failed & (1 << j))));
    if (direct.some((v, i) => !v && oracle[i])) directOnly++;
    if (oracle.some(Boolean)) ignoreFailures++;
  }
}
assert.equal(cases, 32768);
assert.equal(directOnly, 2652);
assert.equal(ignoreFailures, 31744);
console.log(JSON.stringify({ cases, graphs: 1024, directOnly, ignoreFailures,
  oracleDisagreements: 0 }));
