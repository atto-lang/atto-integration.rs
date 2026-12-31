// Source-free bounded model: cache reuse is not merge authorization.
function verifyQualificationCacheModel() {
  const fields = ["repository", "tree", "policy", "checkProfile", "toolchain", "environment", "dependencies", "harness"];
  const original = fields.map((_, i) => `identity-${i}`);
  const statuses = ["PASS", "FAIL", "NOT_EXECUTED", "PENDING"];
  const admits = (stored, request, evidence, omit = "") =>
    fields.every((field, i) => field === omit || stored[i] === request[i]) &&
    evidence.status === "PASS" && evidence.authenticated && evidence.completeRoster &&
    evidence.materialSteps > 0 && evidence.negativeControlsPassed;
  let cases = 0, accepted = 0;
  const mutantFalseAccepts = Object.fromEntries(fields.map(field => [field, 0]));
  for (let mask = 0; mask < 2 ** fields.length; mask++) {
    const request = original.map((value, i) => mask & (1 << i) ? `${value}-different` : value);
    for (const status of statuses) for (const authenticated of [false, true])
      for (const completeRoster of [false, true]) for (const materialSteps of [0, 1, 2])
        for (const negativeControlsPassed of [false, true]) {
          const evidence = { status, authenticated, completeRoster, materialSteps, negativeControlsPassed };
          const oracle = mask === 0 && status === "PASS" && authenticated && completeRoster &&
            materialSteps !== 0 && negativeControlsPassed;
          const actual = admits(original, request, evidence);
          if (actual !== oracle) throw new Error(`Cache oracle mismatch: ${mask}`);
          cases++;
          accepted += Number(actual);
          for (const field of fields)
            if (!oracle && admits(original, request, evidence, field)) mutantFalseAccepts[field]++;
        }
  }
  if (Object.values(mutantFalseAccepts).some(n => n === 0)) throw new Error("Unexercised identity dimension");
  // A hash alone cannot detect an intervening change followed by restoration.
  // This abstract model assumes a trusted monotonically increasing revision.
  // Git's ref API alone does not supply such a revision.
  let casCases = 0, headOnlyFalseAccepts = 0, revisionFalseAccepts = 0;
  const example = [];
  const walk = (head, generation, path, remaining) => {
    const noInterveningWrite = generation === 0;
    const hashOnly = head === "A";
    const versioned = head === "A" && generation === 0;
    casCases++;
    if (hashOnly && !noInterveningWrite) {
      headOnlyFalseAccepts++;
      if (!example.length) example.push(...path);
    }
    if (versioned && !noInterveningWrite) revisionFalseAccepts++;
    if (versioned !== noInterveningWrite) throw new Error("CAS oracle mismatch");
    if (remaining === 0) return;
    for (const next of ["A", "B", "C"])
      if (next !== head) walk(next, generation + 1, [...path, next], remaining - 1);
  };
  walk("A", 0, ["A"], 6);
  if (!headOnlyFalseAccepts || revisionFalseAccepts) throw new Error("Missing ABA negative control");
  return { cases, accepted, rejected: cases - accepted, mutantFalseAccepts, casCases,
    headOnlyFalseAccepts, revisionFalseAccepts, example, remotePromotionAuthorized: false };
}
console.log(JSON.stringify(verifyQualificationCacheModel(), null, 2));
