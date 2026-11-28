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
SSHD_BIN="$(command -v sshd || echo /usr/sbin/sshd)"

start() {
  mkdir -p "$ROOT"
  chmod 755 "$ROOT"

  if ! id "$TEST_USER" >/dev/null 2>&1; then
    useradd -m -s /bin/bash "$TEST_USER"
    # Password auth stays disabled; the password only unlocks the account so
    # sshd does not reject it as locked.
    echo "$TEST_USER:lintas-test-pw" | chpasswd
  fi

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

  echo "sshd listening on 127.0.0.1:${PORTS[*]}"
}

stop() {
  for port in "${PORTS[@]}"; do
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
EOF
}

case "${1:-}" in
  start) start ;;
  stop) stop ;;
  env) env_out ;;
  restart) stop; start ;;
  *) echo "usage: $0 {start|stop|env|restart}" >&2; exit 2 ;;
esac