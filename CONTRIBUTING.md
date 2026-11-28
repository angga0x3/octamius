# Working in this repository

## Read first

- `DESIGN.md` for UI direction, then the antislop rules as a filter.
- `docs/architecture/overview.md` for how the crates fit.
- `docs/adr/` before changing anything structural. If a decision is not recorded there,
  record it.

## Ground rules

- No secret ever gets a `Display` or `Debug` impl. Use `SecretString`, `Zeroizing`, or a
  dedicated type with a redacting `Debug`.
- Repositories move bytes. Decryption happens above `lintas-store`, never inside it.
- Anything the database can enforce belongs in the schema (foreign keys, checks, partial
  unique indexes), not in Rust.
- New public API needs a test that would fail if the property it promises broke. A test
  that only exercises the happy path is not enough for parsers and crypto.
- Comments explain why. If the why is obvious from the code, delete the comment.

## Commits

Conventional Commits, with DCO sign-off. No CLA.

```
feat(vault): add recovery key phrase with checksum
fix(store): keep child groups when a parent is tombstoned

Signed-off-by: Name <email>
```

`git commit -s` adds the sign-off. CI rejects commits without it.

## Branches

`main` is always releasable. Work happens on short-lived branches and merges through a
pull request with at least one review. Squash merges keep history readable, but the
sign-off must be preserved (use `--signoff` when squashing).

## Local checks

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Frontend and the Tauri shell:

```sh
pnpm install
pnpm --filter @lintas/desktop typecheck
pnpm --filter @lintas/desktop test
```

## Frontend rules

- Visual decisions come from `DESIGN.md`. If you need a new colour or size, add a token,
  not a literal.
- Never use `dangerouslySetInnerHTML`. Terminal output must reach xterm as bytes.
- Every interactive element is a real `<button>` or `<a>`, has a visible focus state, and
  does nothing only when it is disabled with a milestone label.
- Anything not implemented yet gets a milestone tag (`M2`, `M3`) in the UI instead of a
  fake control or fake data. The demo bridge is labelled in the status bar for the same
  reason.
- Run `pnpm typecheck && pnpm test && pnpm build` before a pull request.

## Adding a migration

Migrations are append-only. Add `migrations/000N_<description>.sql`, never edit an
applied one. If a change needs data movement, write it as SQL and add a test that runs
it against a populated database.

## Fuzzing

`lintas-import` parsers take untrusted bytes. New parser code needs a corpus entry and,
where practical, a proptest that asserts "no panic, no unbounded allocation".