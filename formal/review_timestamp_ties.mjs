// Source-free bounded reference for review chronology. Not a Rust refinement proof.
// Run: node formal/review_timestamp_ties.mjs
import assert from "node:assert/strict";

const variants = Array.from({ length: 6 }, (_, i) => ({
  time: Math.floor(i / 2),
  ok: i % 2 === 1,
}));
function gate(history) {
  let time = -1, approved = false;
  for (const item of history) {
    if (item.time > time) {
      time = item.time;
      approved = item.ok;
    } else if (item.time === time) {
      approved = approved && item.ok;
    }
  }
  return approved;
}
let cases = 0, disagreements = 0, reversal = 0, mutant = 0;
function check(history) {
  const latest = Math.max(-1, ...history.map(item => item.time));
  const atLatest = history.filter(item => item.time === latest);
  const oracle = atLatest.length > 0 && atLatest.every(item => item.ok);
  const actual = gate(history);
  cases++;
  if (actual !== oracle) disagreements++;
  if (gate([...history].reverse()) !== actual) reversal++;
  if (atLatest.at(-1)?.ok && !oracle) mutant++;
}
function enumerate(history, remaining) {
  if (!remaining) return check(history);
  for (const item of variants) enumerate([...history, item], remaining - 1);
}
for (let n = 0; n <= 6; n++) enumerate([], n);
assert.equal(cases, 55987);
assert.equal(disagreements, 0);
assert.equal(reversal, 0);
assert.equal(mutant, 12951);
console.log(JSON.stringify({ cases, disagreements, reversal, mutant }));
