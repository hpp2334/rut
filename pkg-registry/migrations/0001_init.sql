CREATE TABLE users (
    github_id TEXT PRIMARY KEY,
    login TEXT NOT NULL,
    avatar_url TEXT,
    created_at INTEGER
);

CREATE TABLE sessions (
    token_sha256 TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    csrf_token TEXT NOT NULL,
    created_at INTEGER,
    expires_at INTEGER
);

CREATE TABLE oauth_states (
    state_sha256 TEXT PRIMARY KEY,
    redirect_to TEXT NOT NULL,
    expires_at INTEGER
);

CREATE TABLE packages (
    name TEXT PRIMARY KEY,
    owner_github_id TEXT NOT NULL REFERENCES users(github_id),
    created_at INTEGER NOT NULL
);

CREATE TABLE trusted_publishers (
    id TEXT PRIMARY KEY,
    package TEXT NOT NULL REFERENCES packages(name),
    repository TEXT NOT NULL,
    workflow_path TEXT NOT NULL,
    environment TEXT NOT NULL DEFAULT '',
    repository_id TEXT,
    repository_owner_id TEXT,
    created_at INTEGER NOT NULL,
    UNIQUE (package, repository, workflow_path, environment)
);

CREATE UNIQUE INDEX trusted_publishers_pinned_idx
    ON trusted_publishers (
        package,
        repository_id,
        repository_owner_id,
        workflow_path,
        environment
    )
    WHERE repository_id IS NOT NULL AND repository_owner_id IS NOT NULL;

CREATE TABLE versions (
    package TEXT NOT NULL REFERENCES packages(name),
    version TEXT NOT NULL,
    major INTEGER NOT NULL,
    minor INTEGER NOT NULL,
    patch INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    size INTEGER NOT NULL,
    published_at INTEGER NOT NULL,
    publisher_repository_id TEXT NOT NULL,
    publisher_repository_owner_id TEXT NOT NULL,
    publisher_workflow_path TEXT NOT NULL,
    publisher_run_id TEXT,
    PRIMARY KEY (package, version)
);

CREATE INDEX versions_resolution_idx
    ON versions (package, major DESC, minor DESC, patch DESC);

CREATE TABLE usage (
    action TEXT NOT NULL,
    hour_bucket INTEGER NOT NULL,
    count INTEGER NOT NULL,
    PRIMARY KEY (action, hour_bucket)
);
