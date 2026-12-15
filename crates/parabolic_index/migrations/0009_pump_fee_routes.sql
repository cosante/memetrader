-- Where each pump.fun-pad launch's creator fees go, proven by its trades.
-- pump.fun's `buy` checks its creator_vault account against the PDA
-- ["creator-vault", curve.creator], so the vault a successful buy names
-- is the coin's real one. to_dev_pool: that vault is the one seeded with
-- the dev pool's own dbc-creator PDA, which harvest_pump_fees claims.
-- One row per mint; the latest buy wins (pump.fun can reassign a creator).
CREATE TABLE parabolic.pump_fee_routes (
    mint          TEXT PRIMARY KEY,
    creator_vault TEXT NOT NULL,
    to_dev_pool   BOOLEAN NOT NULL,
    signature     TEXT NOT NULL,
    slot          BIGINT NOT NULL
);
