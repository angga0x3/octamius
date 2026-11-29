# ADR-0009: Local forwarding, loopback only, tied to the session lifetime

Status: accepted
Date: 2026-11-29

## Context

`lintas-core::PortForward` describes three kinds: local, remote and dynamic. The engine can
already open `direct-tcpip` channels, and since ADR-0008 every session has an `Opener` that
can do it without a second connection.

That leaves three questions that are policy, not plumbing: what a forward may bind to, what
happens when one connection fails, and what happens when the session dies.

## Decision

1. **Local forwards, and SOCKS5 as a second kind.** The listener lives on this machine and
   each connection becomes a `direct-tcpip` channel through an authenticated session. A
   local forward names one target; a dynamic forward reads the target from the SOCKS
   handshake, so one listener serves any destination the server can reach. Remote
   forwarding (a listener on the server) is still missing; a partial list that lies about
   what it does is worse than a short list.
2. **Loopback only, enforced in the backend.** `Tunnels::check_bind` accepts `127.0.0.1` and
   `::1` and refuses everything else with `bind_public_unsupported`. Binding `0.0.0.0` turns
   a privacy tool into an open proxy on whatever network the laptop joins next. The
   confirmation flow that should precede a public bind does not exist yet, so the answer is
   no, not "yes with a toast".
3. **One failed connection does not kill the tunnel.** A refused or broken channel closes
   that one socket. The listener keeps accepting. A tunnel whose target momentarily refused
   a connection should not need to be restarted by hand.
4. **Tunnels die with their session.** `session_close`, the pump ending, and a remote
   disconnect all call `Tunnels::stop_session`. A listener whose opener is gone would accept
   connections and drop every one, which reads as a hung tunnel rather than a closed one.
5. **The connection count is a counter, not a gauge.** `accepted` increments on accept and
   never decrements. A live gauge needs a release-on-drop that a panicking copy task can
   skip, and a number that silently never falls is more confusing than a total.
6. **The port comes back from the OS.** Binding port 0 and reporting the address the kernel
   chose is how the UI can hand the user a real port without reserving one in advance.

## Consequences

- A user who wants `0.0.0.0` is told why not, in the same sentence that says what is allowed.
- Dynamic (SOCKS) forwarding, which is what people usually want for browsing through a
  bastion, is still missing. The `Opener` is the only piece it needs.
- Tunnels are not persisted. They exist for the session that created them, which matches how
  they are used: open a tunnel, query the database, close the tab.
- Because the listener is bound before the session is touched, a conflicting local port fails
  fast with the OS error instead of after a channel is opened.

## Revision 2026-11-30: dynamic forwarding

SOCKS5 (RFC 1928) is implemented in `lintas-ssh::socks`, with the same launch and stop shape
as a local forward.

- **CONNECT only.** BIND and UDP ASSOCIATE are answered with the protocol's own reply codes
  (`0x07`, `0x08`, general failure) instead of being ignored, because a client that asked for
  UDP and got silence retries forever.
- **No authentication, no remote DNS leak.** Domain names are passed to the server as
  `ATYP_DOMAINNAME`, so the name is resolved where the session terminates, not on this
  machine. That is the entire point of proxying through a bastion.
- **Same loopback rule.** `Tunnels::check_bind` is shared by both kinds, so a SOCKS listener
  cannot quietly become a LAN proxy either.
- **The handshake has a 10 second ceiling.** A client that connects and says nothing must not
  hold a task until the process exits.
- **Bound address is `0.0.0.0:0`.** CONNECT does not use it, and printing a plausible-looking
  address would be a small lie.

Tested by speaking the protocol by hand in `tests/loopback.rs` against a real sshd, and by
unit tests for each rejection path.
