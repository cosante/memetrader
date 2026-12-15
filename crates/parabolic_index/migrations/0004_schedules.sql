-- Launches a verified dev announced ahead of time. Followers get
-- countdown alerts at 24h, 1h and launch time (feed kind launch_countdown).
CREATE TABLE parabolic.launch_schedules (
    id           BIGSERIAL PRIMARY KEY,
    dev          TEXT NOT NULL,
    name         TEXT NOT NULL,
    symbol       TEXT NOT NULL,
    planned_at   BIGINT NOT NULL,
    signature    TEXT NOT NULL UNIQUE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    cancelled    BOOLEAN NOT NULL DEFAULT FALSE,
    -- Countdown marks already written to the feed, in seconds before launch.
    marks_sent   BIGINT[] NOT NULL DEFAULT '{}'
);
CREATE INDEX launch_schedules_due ON parabolic.launch_schedules (planned_at) WHERE NOT cancelled;
