-- Parabolic index: everything public about verified launches, rebuilt from
-- chain history (dev-pool events + Meteora DBC event CPIs) and account
-- snapshots. Amounts are raw on-chain units (lamports / token base units);
-- the indexer refuses a value that does not fit BIGINT instead of wrapping.

CREATE SCHEMA IF NOT EXISTS parabolic;

-- Verified dev records (dev-pool `VerifiedDev` accounts).
CREATE TABLE parabolic.devs (
    wallet          TEXT PRIMARY KEY,
    score           INT NOT NULL,
    verified_at     BIGINT NOT NULL,
    expires_at      BIGINT NOT NULL,
    revoked         BOOLEAN NOT NULL,
    revoked_by_dump BOOLEAN NOT NULL DEFAULT FALSE,
    evidence_hash   TEXT NOT NULL,
    snapshot_slot   BIGINT NOT NULL,
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Meteora DBC pools seen on Parabolic partner configs.
CREATE TABLE parabolic.dbc_pools (
    pool               TEXT PRIMARY KEY,
    base_mint          TEXT NOT NULL,
    config             TEXT NOT NULL,
    first_creator      TEXT NOT NULL,
    activation_point   BIGINT NOT NULL,
    created_signature  TEXT NOT NULL,
    created_block_time BIGINT,
    graduated_signature TEXT
);
CREATE INDEX dbc_pools_mint ON parabolic.dbc_pools (base_mint);

-- One row per locked launch (dev-pool `DevPool` account + its DBC pool).
CREATE TABLE parabolic.launches (
    mint                  TEXT PRIMARY KEY,
    dev                   TEXT NOT NULL,
    dev_pool              TEXT NOT NULL,
    dbc_pool              TEXT,
    committed_lock_amount BIGINT NOT NULL,
    released_tokens       BIGINT NOT NULL,
    vesting_start         BIGINT NOT NULL,
    vesting_duration_secs BIGINT NOT NULL,
    allowed_sell_bps      INT NOT NULL,
    total_deposited       BIGINT NOT NULL,
    claimed_lamports      BIGINT NOT NULL,
    forfeited             BOOLEAN NOT NULL,
    forfeited_at          BIGINT NOT NULL,
    holder_pool_lamports  BIGINT NOT NULL,
    holder_pool_total     BIGINT NOT NULL,
    holder_root_seq       INT NOT NULL,
    ecosystem_bps         INT NOT NULL,
    ecosystem_accrued     BIGINT NOT NULL,
    ecosystem_swept       BIGINT NOT NULL,
    vault_lamports        BIGINT NOT NULL,
    curve_quote_reserve   BIGINT,
    curve_sqrt_price      TEXT,
    price_sol             DOUBLE PRECISION,
    creator_quote_fee     BIGINT,
    is_migrated           BOOLEAN,
    token_supply          BIGINT,
    token_decimals        INT,
    snapshot_slot         BIGINT NOT NULL,
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX launches_dev ON parabolic.launches (dev);
CREATE INDEX launches_dbc_pool ON parabolic.launches (dbc_pool);

-- Bonding-curve trades (DBC `EvtSwap3`). trader = the tx fee payer.
CREATE TABLE parabolic.trades (
    signature           TEXT NOT NULL,
    event_index         INT NOT NULL,
    slot                BIGINT NOT NULL,
    block_time          BIGINT,
    dbc_pool            TEXT NOT NULL,
    config              TEXT NOT NULL,
    trader              TEXT NOT NULL,
    side                TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
    sol_amount          BIGINT NOT NULL,
    token_amount        BIGINT NOT NULL,
    trading_fee         BIGINT NOT NULL,
    protocol_fee        BIGINT NOT NULL,
    referral_fee        BIGINT NOT NULL,
    fee_on_base_token   BOOLEAN NOT NULL,
    next_sqrt_price     TEXT NOT NULL,
    quote_reserve_after BIGINT NOT NULL,
    PRIMARY KEY (signature, event_index)
);
CREATE INDEX trades_pool_slot ON parabolic.trades (dbc_pool, slot);
CREATE INDEX trades_trader ON parabolic.trades (trader);

-- Every dev-pool event: fees, claims, unlocks, forfeits, holder roots.
CREATE TABLE parabolic.events (
    signature   TEXT NOT NULL,
    event_index INT NOT NULL,
    slot        BIGINT NOT NULL,
    block_time  BIGINT,
    kind        TEXT NOT NULL,
    mint        TEXT,
    actor       TEXT,
    lamports    BIGINT,
    tokens      BIGINT,
    data        JSONB NOT NULL,
    PRIMARY KEY (signature, event_index)
);
CREATE INDEX events_mint_slot ON parabolic.events (mint, slot);
CREATE INDEX events_kind ON parabolic.events (kind);

-- Token balances per launch, replaced on each snapshot.
CREATE TABLE parabolic.holders (
    mint          TEXT NOT NULL,
    owner         TEXT NOT NULL,
    amount        BIGINT NOT NULL,
    snapshot_slot BIGINT NOT NULL,
    PRIMARY KEY (mint, owner)
);

-- Newest signature ingested per followed address.
CREATE TABLE parabolic.cursors (
    address          TEXT PRIMARY KEY,
    newest_signature TEXT NOT NULL,
    newest_slot      BIGINT NOT NULL,
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Each reconciliation check, kept so drift is visible over time.
CREATE TABLE parabolic.reconciliations (
    id         BIGSERIAL PRIMARY KEY,
    checked_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    mint       TEXT NOT NULL,
    check_name TEXT NOT NULL,
    indexed    TEXT NOT NULL,
    onchain    TEXT NOT NULL,
    ok         BOOLEAN NOT NULL
);

-- Per-launch market and fee totals from indexed history.
CREATE VIEW parabolic.launch_stats AS
SELECT l.mint,
       l.dev,
       count(t.signature)                                              AS trades,
       count(DISTINCT t.trader)                                        AS traders,
       coalesce(sum(t.sol_amount) FILTER (WHERE t.side = 'buy'), 0)    AS buy_volume_lamports,
       coalesce(sum(t.sol_amount) FILTER (WHERE t.side = 'sell'), 0)   AS sell_volume_lamports,
       coalesce(sum(t.trading_fee), 0)                                 AS trading_fees_lamports,
       max(t.block_time)                                               AS last_trade_at,
       (SELECT coalesce(sum(e.lamports), 0) FROM parabolic.events e
         WHERE e.mint = l.mint AND e.kind IN ('dbc_fees_harvested', 'damm_v2_fees_harvested')) AS harvested_lamports,
       (SELECT count(*) FROM parabolic.holders h WHERE h.mint = l.mint AND h.amount > 0) AS holders
FROM parabolic.launches l
LEFT JOIN parabolic.trades t ON t.dbc_pool = l.dbc_pool
GROUP BY l.mint, l.dev;

-- The dev credit record: one row per verified wallet, every launch it locked.
CREATE VIEW parabolic.dev_records AS
SELECT d.wallet,
       d.score,
       d.revoked,
       d.revoked_by_dump,
       count(l.mint)                                   AS launches,
       count(l.mint) FILTER (WHERE l.forfeited)        AS forfeited_launches,
       coalesce(sum(l.total_deposited), 0)             AS fees_to_dev_lamports,
       coalesce(sum(l.claimed_lamports), 0)            AS claimed_lamports,
       coalesce(sum(l.holder_pool_total), 0)           AS paid_to_holders_lamports
FROM parabolic.devs d
LEFT JOIN parabolic.launches l ON l.dev = d.wallet
GROUP BY d.wallet, d.score, d.revoked, d.revoked_by_dump;
