# SSH test fixtures

Two options. `local-sshd.sh` is what CI uses: two sshd instances on loopback,
no container runtime needed, and it creates the test user for you.

```sh
sudo tests/fixtures/local-sshd.sh start
eval "$(sudo tests/fixtures/local-sshd.sh env)"
sudo tests/fixtures/local-sshd.sh stop
```

The compose file below is the alternative when Docker is available.

A real OpenSSH server for integration tests. Two containers: `sshd` on
`127.0.0.1:2222`, and `sshd-inner` reachable only from the fixture network, so a jump
host test has to actually traverse the first hop.

## Setup

```sh
mkdir -p keys
ssh-keygen -t ed25519 -N '' -f keys/id_ed25519 -C lintas-fixture
cp keys/id_ed25519 keys/id_ed25519.pub
chmod 600 keys/id_ed25519
docker compose -f tests/fixtures/docker/compose.yaml up -d
```

Credentials:

| Method | Value |
|---|---|
| user | `lintas` |
| password | `lintas-test-password` |
| key | `keys/id_ed25519` |

## Tests that should use this

- password, public key and keyboard-interactive auth
- host key verification: connect once, accept, reconnect, then swap the container to
  assert the "changed key" path blocks the connection
- jump host: `sshd` as the jump, `sshd-inner` as the destination
- local forward: bind a port on the host, reach a service on `inner`
- SFTP: upload, download, resume from an offset, chmod
- tunnel teardown: kill the container mid-transfer and assert the session reports
  `Closed` rather than hanging

## Notes

- `keys/` is gitignored. Never commit a private key, even a test one.
- The fixture is not a security test. It is a compatibility and plumbing test.
- Teardown: `docker compose -f tests/fixtures/docker/compose.yaml down -v`