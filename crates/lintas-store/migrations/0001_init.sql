-- Lintas schema v1.
--
-- Conventions:
--   * ids are UUIDv7 as TEXT, time ordered and collision free for phase 2 sync
--   * `*_enc` columns hold `version || nonce || ciphertext || tag` produced by
--     lintas-vault; the AAD is "table:column:row_id" (see FieldAad)
--   * `deleted_at` is a tombstone, unused in v1 but present so sync can resolve
--     deletions without a migration on every table later
--   * timestamps are unix milliseconds

CREATE TABLE vault_keys (
    key_version   INTEGER PRIMARY KEY,
    kdf_algo      TEXT    NOT NULL CHECK (kdf_algo = 'argon2id'),
    kdf_params    TEXT    NOT NULL,
    salt          BLOB    NOT NULL CHECK (length(salt) = 16),
    wrapped_dek   BLOB    NOT NULL CHECK (length(wrapped_dek) = 72),
    created_at    INTEGER NOT NULL,
    active        INTEGER NOT NULL DEFAULT 0 CHECK (active IN (0, 1))
);

-- Exactly one active key version, enforced by the database rather than by
-- hoping every code path remembers to deactivate the previous one.
CREATE UNIQUE INDEX vault_keys_single_active ON vault_keys (active) WHERE active = 1;

CREATE TABLE recovery_keys (
    id          TEXT    PRIMARY KEY,
    wrapped_dek BLOB    NOT NULL,
    created_at  INTEGER NOT NULL,
    used_at     INTEGER
);

CREATE TABLE groups (
    id            TEXT    PRIMARY KEY,
    parent_id     TEXT    REFERENCES groups (id) ON DELETE CASCADE,
    name          TEXT    NOT NULL,
    defaults_json TEXT    NOT NULL DEFAULT '{}',
    sort_order    INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    deleted_at    INTEGER,
    CHECK (id <> parent_id)
);

CREATE UNIQUE INDEX groups_sibling_name
    ON groups (ifnull(parent_id, ''), name)
    WHERE deleted_at IS NULL;

CREATE TABLE ssh_keys (
    id                  TEXT    PRIMARY KEY,
    label               TEXT    NOT NULL,
    algorithm           TEXT    NOT NULL,
    public_key          TEXT    NOT NULL,
    private_key_enc     BLOB    NOT NULL,
    passphrase_enc      BLOB,
    fingerprint_sha256  TEXT    NOT NULL,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL,
    deleted_at          INTEGER
);

CREATE TABLE identities (
    id           TEXT    PRIMARY KEY,
    label        TEXT    NOT NULL,
    username     TEXT,
    password_enc BLOB,
    key_id       TEXT    REFERENCES ssh_keys (id) ON DELETE SET NULL,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    deleted_at   INTEGER
);

CREATE TABLE hosts (
    id                TEXT    PRIMARY KEY,
    group_id          TEXT    REFERENCES groups (id) ON DELETE SET NULL,
    label             TEXT    NOT NULL,
    hostname          TEXT    NOT NULL,
    port              INTEGER NOT NULL DEFAULT 22 CHECK (port BETWEEN 1 AND 65535),
    username          TEXT,
    auth_method       TEXT    NOT NULL
                      CHECK (auth_method IN ('password', 'key', 'agent', 'keyboard_interactive', 'prompt')),
    identity_id       TEXT    REFERENCES identities (id) ON DELETE SET NULL,
    key_id            TEXT    REFERENCES ssh_keys (id) ON DELETE SET NULL,
    password_enc      BLOB,
    options_version   INTEGER NOT NULL DEFAULT 1,
    options_json      TEXT    NOT NULL DEFAULT '{}',
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    last_connected_at INTEGER,
    deleted_at        INTEGER
);

-- Deliberately not unique: the same hostname may legitimately appear twice with
-- different keys or users. Import deduplication uses `import_provenance`.
CREATE INDEX hosts_lookup ON hosts (hostname, port) WHERE deleted_at IS NULL;
CREATE INDEX hosts_group ON hosts (group_id) WHERE deleted_at IS NULL;

CREATE TABLE host_jumps (
    host_id      TEXT    NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    jump_host_id TEXT    NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    hop_order    INTEGER NOT NULL,
    PRIMARY KEY (host_id, hop_order),
    CHECK (host_id <> jump_host_id)
);

CREATE TABLE host_tags (
    host_id TEXT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    tag     TEXT NOT NULL,
    PRIMARY KEY (host_id, tag)
);

CREATE INDEX host_tags_tag ON host_tags (tag);

CREATE TABLE port_forwards (
    id         TEXT    PRIMARY KEY,
    host_id    TEXT    NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    kind       TEXT    NOT NULL CHECK (kind IN ('local', 'remote', 'dynamic')),
    bind_addr  TEXT    NOT NULL,
    bind_port  INTEGER NOT NULL CHECK (bind_port BETWEEN 1 AND 65535),
    dest_addr  TEXT,
    dest_port  INTEGER CHECK (dest_port IS NULL OR dest_port BETWEEN 1 AND 65535),
    auto_start INTEGER NOT NULL DEFAULT 0 CHECK (auto_start IN (0, 1)),
    CHECK (kind = 'dynamic' OR (dest_addr IS NOT NULL AND dest_port IS NOT NULL))
);

CREATE TABLE known_hosts (
    id                 TEXT    PRIMARY KEY,
    host               TEXT    NOT NULL,
    port               INTEGER NOT NULL,
    key_type           TEXT    NOT NULL,
    public_key         TEXT    NOT NULL,
    fingerprint_sha256 TEXT    NOT NULL,
    first_seen_at      INTEGER NOT NULL,
    last_seen_at       INTEGER NOT NULL,
    superseded_at      INTEGER
);

-- One live key per host+port+algorithm. Rotation supersedes the old row instead
-- of deleting it, so a re-appearing old key is still visibly suspicious.
CREATE UNIQUE INDEX known_hosts_active
    ON known_hosts (host, port, key_type)
    WHERE superseded_at IS NULL;

CREATE TABLE known_host_patterns (
    pattern       TEXT NOT NULL,
    known_host_id TEXT NOT NULL REFERENCES known_hosts (id) ON DELETE CASCADE,
    PRIMARY KEY (pattern, known_host_id)
);

CREATE TABLE snippets (
    id          TEXT    PRIMARY KEY,
    label       TEXT    NOT NULL,
    command_enc BLOB    NOT NULL,
    tags        TEXT    NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER
);

CREATE TABLE import_provenance (
    entity_kind TEXT    NOT NULL CHECK (entity_kind IN ('host', 'group', 'identity', 'key')),
    entity_id   TEXT    NOT NULL,
    source      TEXT    NOT NULL,
    external_id TEXT    NOT NULL,
    imported_at INTEGER NOT NULL,
    PRIMARY KEY (source, entity_kind, external_id)
);

CREATE INDEX import_provenance_entity ON import_provenance (entity_kind, entity_id);

CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

-- Open tabs and pane geometry, so a restart restores the workspace.
CREATE TABLE app_state (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);