-- Ordered transparency feed (outbox): one row per public fact worth
-- telling followers, written by the indexer in the same DB transaction as
-- the event it comes from. Alerts and the agent feed read it by id.
CREATE TABLE parabolic.feed_items (
    id         BIGSERIAL PRIMARY KEY,
    kind       TEXT NOT NULL,
    mint       TEXT,
    actor      TEXT,
    lamports   BIGINT,
    tokens     BIGINT,
    signature  TEXT NOT NULL,
    item_index INT NOT NULL,
    slot       BIGINT NOT NULL,
    block_time BIGINT,
    data       JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (signature, kind, item_index)
);
CREATE INDEX feed_items_mint ON parabolic.feed_items (mint, id);
CREATE INDEX feed_items_actor ON parabolic.feed_items (actor, id);

-- Who gets alerts. filter: 'all', 'dev:<wallet>', 'mint:<mint>' or
-- 'chapter:<name>'. last_id = newest feed item handled for this target.
CREATE TABLE parabolic.alert_subscriptions (
    id         BIGSERIAL PRIMARY KEY,
    sink       TEXT NOT NULL CHECK (sink IN ('telegram', 'discord', 'webhook')),
    target     TEXT NOT NULL,
    filter     TEXT NOT NULL DEFAULT 'all',
    last_id    BIGINT NOT NULL DEFAULT 0,
    active     BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (sink, target, filter)
);

-- Each delivery attempt's outcome, for latency and failure tracking.
CREATE TABLE parabolic.alert_deliveries (
    subscription_id BIGINT NOT NULL REFERENCES parabolic.alert_subscriptions (id),
    feed_item_id    BIGINT NOT NULL REFERENCES parabolic.feed_items (id),
    delivered_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    ok              BOOLEAN NOT NULL,
    error           TEXT,
    PRIMARY KEY (subscription_id, feed_item_id, delivered_at)
);

-- Events indexed before this migration, in chain order.
INSERT INTO parabolic.feed_items (kind, mint, actor, lamports, tokens, signature, item_index, slot, block_time, data)
SELECT kind, mint, actor, lamports, tokens, signature, event_index, slot, block_time, data
  FROM parabolic.events
 WHERE kind NOT IN ('config_updated', 'fee_deposited')
 ORDER BY slot, signature, event_index
ON CONFLICT DO NOTHING;
