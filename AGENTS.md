# Notes for AI agents working here

Read in this order, and do not skip the first two:

1. `DESIGN.md` for visual direction.
2. `CONTRIBUTING.md` for the rules that reviewers actually enforce.
3. `docs/architecture/overview.md` for where code belongs.

## Non-negotiable code rules

- Secrets: `SecretString`, `Zeroizing`, or a type with a redacting `Debug`. No `Display`
  on anything holding a key, password or passphrase.
- `lintas-store` never decrypts. If you need plaintext, you are in the wrong crate.
- Enforce invariants in SQL when SQL can enforce them.
- Every parser test needs a malformed input case. Every crypto test needs a
  known-answer or a negative case, not just a round trip.

## Comments

Explain why, not what. Do not add a comment that restates the line below it. Do not
write "TODO: implement" without a linked issue.

## UI work

Load the antislop skills before writing components. `DESIGN.md` is direction; the
antislop rules are the filter. If a rule and `DESIGN.md` disagree, say so instead of
silently choosing.

## Things that look like bugs but are decisions

| Behaviour | Why |
|---|---|
| `Host *` early in `~/.ssh/config` wins over later specific blocks | OpenSSH semantics, first value wins. Documented in the parser test. |
| Deleting a group does not delete its children | Tombstones must not cascade; children are re-parented to root. |
| A background tab can lose the tail of its scrollback | Renderer pool memory budget, see ADR-0004. |
| Windows Hello only gates the unlock | It is not bound to the DEK yet, see ADR-0003. |