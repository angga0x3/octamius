#!/usr/bin/env bash
# Throwaway OpenSSH servers for integration tests.
#
# Two instances on loopback so jump chain and forwarding tests have a real
# second hop. Runs as root because sshd needs to switch to the test user; the
# CI runner has passwordless sudo, and locally you need the same.
#
#   sudo tests/fixtures/local-sshd.sh start
#   sudo tests/fixtures/local-sshd.sh env >> "$GITHUB_ENV"
#   sudo tests/fixtures/local-sshd.sh stop
set -euo pipefail

ROOT="${LINTAS_SSHD_DIR:-/tmp/lintas-sshd}"
TEST_USER="${LINTAS_SSHD_USER:-lintastest}"
PORTS=(2222 2223)
PASSWORD_PORT=2224
SSHD_BIN="$(command -v sshd || echo /usr/sbin/sshd)"

start() {
  mkdir -p "$ROOT"
  chmod 755 "$ROOT"

  if ! id "$TEST_USER" >/dev/null 2>&1; then
    useradd -m -s /bin/bash "$TEST_USER"
  fi
  # Idempotent: the account must be unlocked or sshd refuses every login, and the
  # 2224 instance needs a real password to test password auth.
  echo "$TEST_USER:lintas-test-pw" | chpasswd

  [ -f "$ROOT/host_ed25519" ] || ssh-keygen -t ed25519 -f "$ROOT/host_ed25519" -N '' -q -C lintas-host
  [ -f "$ROOT/client_ed25519" ] || ssh-keygen -t ed25519 -f "$ROOT/client_ed25519" -N '' -q -C lintas-test
  cp "$ROOT/client_ed25519.pub" "$ROOT/authorized_keys"
  chmod 644 "$ROOT/authorized_keys"
  # Test key only. It exists to be read by the test process, not to protect anything.
  chmod 644 "$ROOT/client_ed25519"

  for port in "${PORTS[@]}"; do
    cat > "$ROOT/sshd_$port.conf" <<EOF
Port $port
ListenAddress 127.0.0.1
HostKey $ROOT/host_ed25519
PidFile $ROOT/sshd_$port.pid
AuthorizedKeysFile $ROOT/authorized_keys
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
UsePAM no
StrictModes no
AllowUsers $TEST_USER
Subsystem sftp internal-sftp
EOF
    "$SSHD_BIN" -f "$ROOT/sshd_$port.conf" -E "$ROOT/sshd_$port.log"
  done

  # Password auth lives on its own instance so the key-only instances stay
  # representative of a hardened server.
  cat > "$ROOT/sshd_$PASSWORD_PORT.conf" <<EOF
Port $PASSWORD_PORT
ListenAddress 127.0.0.1
HostKey $ROOT/host_ed25519
PidFile $ROOT/sshd_$PASSWORD_PORT.pid
AuthorizedKeysFile $ROOT/authorized_keys
PasswordAuthentication yes
KbdInteractiveAuthentication no
PubkeyAuthentication yes
UsePAM no
StrictModes no
AllowUsers $TEST_USER
Subsystem sftp internal-sftp
EOF
  "$SSHD_BIN" -f "$ROOT/sshd_$PASSWORD_PORT.conf" -E "$ROOT/sshd_$PASSWORD_PORT.log"

  echo "sshd listening on 127.0.0.1:${PORTS[*]} and $PASSWORD_PORT"
}

stop() {
  for port in "${PORTS[@]}" "$PASSWORD_PORT"; do
    if [ -f "$ROOT/sshd_$port.pid" ]; then
      kill "$(cat "$ROOT/sshd_$port.pid")" 2>/dev/null || true
      rm -f "$ROOT/sshd_$port.pid"
    fi
  done
  echo "stopped"
}

env_out() {
  cat <<EOF
LINTAS_TEST_SSH_HOST=127.0.0.1
LINTAS_TEST_SSH_PORT=${PORTS[0]}
LINTAS_TEST_SSH_JUMP_PORT=${PORTS[1]}
LINTAS_TEST_SSH_USER=$TEST_USER
LINTAS_TEST_SSH_KEY=$ROOT/client_ed25519
LINTAS_TEST_SSH_PASSWORD_PORT=$PASSWORD_PORT
LINTAS_TEST_SSH_PASSWORD=lintas-test-pw
EOF
}

case "${1:-}" in
  start) start ;;
  stop) stop ;;
  env) env_out ;;
  restart) stop; start ;;
  *) echo "usage: $0 {start|stop|env|restart}" >&2; exit 2 ;;
esac