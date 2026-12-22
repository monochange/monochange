---
monochange_ecmascript: fix
---

# Distinguish TypeScript refactors from breaking export changes

Signature checks now report a new `readonly origin: string` field on a fully typed class as an addition. Edits to private helpers and typed method bodies no longer mark the entire class as modified. Moving a function behind a named export also preserves its original API when the analyzer can resolve the sibling module and verify the signature.

For example, `diff_exported_symbols_between_snapshots` can now match `export function open(): void {}` with `export { open } from "./auth.ts"` when that file exports the same function signature. Unresolved targets still report a removal.

For a fully typed class, the `class` signature now contains only the declaration and any explicit constructor, because public members have their own entries. Without a constructor it is reported as `export class Runner {}` whether or not the class has members, so adding a member does not also mark the class as modified.
