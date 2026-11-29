# ADR-0007: Jump chains resolve every hop before the first socket opens

Status: accepted
Date: 2026-11-29

## Context

The engine has supported hop chains since M1: `ConnectRequest.hops` is a list, and each
hop's transport is the `direct-tcpip` channel of the previous one. What the UI lacked was
credential resolution: a target could name a bastion, and the connect command refused with
`jump_unsupported` rather than asking for the bastion's password in the middle of a
connection.

Resolving credentials lazily, after the previous hop is up, is the tempting design. It
matches how a human does it: connect, get prompted, type, continue. It also spreads one
logical operation across several network states, and it makes the failure modes depend on
which hop you happened to be on when something went wrong. Worse, the host key dialog has
to trust a fingerprint against an address, and by then only the target's row is at hand.

## Decision

1. **Every hop is resolved before the first socket opens.** Usernames, key ids and
   passwords are checked in order, and the first missing credential fails immediately with
   the hop named. No half-open connections to clean up, and the user sees all prompts up
   front.
2. **Passwords for hops come from the caller, keyed by host id.** A key-authenticated hop
   needs no prompt at all, which is the common case for a bastion. A password hop produces
   `hop_password_required` with `hop: { id, label, hostname, port }`, and the UI asks once
   for that host and retries the whole chain. The password lives for that attempt only.
3. **Host key failures carry the address that presented the key.** `SshError` now includes
   a `HostAddress` in both host key variants, and the command maps it back to the host row
   so the error arrives with `hop`. Without this, trusting a bastion's key would have
   written it to the web server's known_hosts row, which is a quiet way to lose the
   protection known_hosts is supposed to give.
4. **Nested chains are refused, not flattened.** A saved jump host that itself has a jump
   host yields `jump_nested_unsupported` naming that host. Flattening would need cycle
   detection and a UI that can show three levels; until then the refusal is honest. The
   schema and the engine can both express a longer chain, so this is a product limit, not
   an architectural one.
5. **The chain is used exactly as saved.** No reordering, no deduplication. If the order is
   wrong, the connection fails with the first hop that refuses, and the fix belongs in the
   host form.

## Consequences

- A three hop chain that needs one password costs one prompt, not one per attempt.
- known_hosts gains one row per endpoint, which is what OpenSSH does when you jump
  manually.
- Keyboard-interactive hops remain unsupported and say so before connecting, rather than
  after the bastion has authenticated.
- The engine's host key policy is unchanged: `Reject` by default, and every hop's key is
  checked with the same verifier.