# ADR-0010: Agent authentication walks the identities the agent holds

Status: accepted
Date: 2026-11-30

## Context

Agent authentication is the one method a Windows user arrives with already working: the
OpenSSH Authentication Agent service holds keys that are decrypted once at login, so the
client never sees a private key file. It is also the only method where the client does not
control what is offered.

Two questions had to be answered: which identity to try, and what "no agent" means.

## Decision

1. **Walk every identity, in order.** `ssh-agent` usually holds a personal key and a work
   key, and nothing tells the client which one a server accepts. The engine requests the
   identity list and attempts each until one succeeds, which is what OpenSSH does. A
   refusal or a signer error moves to the next identity instead of aborting, because the
   first identity is not necessarily the right one.
2. **An empty agent is a configuration error, not an auth failure.** The message names the
   fix: "ssh-agent tidak memegang identitas; tambahkan kunci dengan ssh-add". `AuthFailed`
   would send the user looking at the server's `authorized_keys` for a problem that is on
   their machine.
3. **The endpoint is configurable.** `EngineConfig::agent_endpoint` overrides the default.
   On Unix the default is `SSH_AUTH_SOCK`; on Windows it is
   `\\.\pipe\openssh-ssh-agent`. People run agents at unusual paths (1Password, gpg-agent,
   WSL bridges), and the integration test needs to point at a throwaway agent without
   mutating process environment variables.
4. **Certificates are skipped, not half-supported.** A certificate identity needs the
   certificate to travel with the public key. Attempting to sign without it produces a
   failure that reads like a broken key, so those identities are passed over and the rest
   are tried.
5. **A stopped Windows service says so.** When the named pipe is missing, the error names
   the service, because that is the answer nine times out of ten on Windows.

## Consequences

- Agent auth is tested against a real `ssh-agent` and a real `sshd` on Unix, including the
  empty-agent message.
- The Windows named pipe path compiles in CI but is not exercised there: starting the
  agent service on a runner needs elevation and a key to load. It is a small, `cfg`-gated
  function, and the first Windows user will be the first real test of it.
- The agent is contacted per authentication attempt, not cached per application run.
  Reconnecting to the same host asks the agent again, which is cheap and keeps the client
  free of another lifetime to manage.
- Certificate identities will need a follow-up: read the certificate from the agent, offer
  it as `Method::OpenSshCertificate`, and let the signature come from the agent.
