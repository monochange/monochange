---
engine: major
bindings: feature
---

# Stream results from the engine and expose iterator helpers

The engine now streams partial results instead of buffering a full response. The JavaScript and Swift bindings expose matching iterator helpers so consumers can read each chunk as it arrives.
