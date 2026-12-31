# Concurrent promotion model

Run `node formal/concurrent-promotion.mjs`. It exhaustively explores two competing trains, a maximum of four target-version changes, revocation, renewed qualification, approval, publication, external updates and guarded rollback. A monotonic target fence distinguishes ABA changes. The four deliberately broken variants must all produce a counterexample: missing approval, revoked evidence, missing target fence, and rollback without the fence.

The model is an abstract bounded transition system. Production GitHub APIs do not expose this monotonic fence directly; the future service needs a durable coordinator and protected target-write path, not merely a Git SHA comparison. Neither this model nor the older TLC model proves real GitHub integration. Evidence JSON is untrusted until independently collected and authenticated; qualification is never authority to promote.

## Local model execution receipt

```json
[
  {
    "mode": "safe",
    "pass": true,
    "states": 5554,
    "transitions": 16594,
    "promotions": 182,
    "rollbacks": 126
  },
  {
    "mode": "no-approval",
    "pass": false,
    "states": 38,
    "transitions": 46,
    "trace": [
      "start:0",
      "qualify:0",
      "promote:0"
    ]
  },
  {
    "mode": "no-evidence",
    "pass": false,
    "states": 271,
    "transitions": 405,
    "trace": [
      "start:0",
      "qualify:0",
      "approve:0",
      "revoke:0",
      "promote:0"
    ]
  },
  {
    "mode": "no-fence",
    "pass": false,
    "states": 565,
    "transitions": 906,
    "trace": [
      "start:0",
      "external:1",
      "external:0",
      "qualify:0",
      "approve:0",
      "promote:0"
    ]
  },
  {
    "mode": "rollback-no-fence",
    "pass": false,
    "states": 1267,
    "transitions": 2352,
    "trace": [
      "start:0",
      "qualify:0",
      "approve:0",
      "promote:0",
      "external:0",
      "external:1",
      "rollback:0"
    ]
  }
]
```
