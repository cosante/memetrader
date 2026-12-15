-- Curve trades of launches made with pad=pump_fun. They trade on pump.fun's
-- bonding curve, not on a DBC pool, so parabolic.trades (EvtSwap3) never
-- saw them: such a launch showed 0 trades and 0 volume however busy it was.
-- One row per pump.fun TradeEvent. trader = the event's user.
CREATE TABLE parabolic.pump_trades (
    signature              TEXT NOT NULL,
    event_index            INT NOT NULL,
    slot                   BIGINT NOT NULL,
    block_time             BIGINT,
    mint                   TEXT NOT NULL,
    trader                 TEXT NOT NULL,
    side                   TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
    sol_amount             BIGINT NOT NULL,
    token_amount           BIGINT NOT NULL,
    virtual_sol_reserves   BIGINT NOT NULL,
    virtual_token_reserves BIGINT NOT NULL,
    real_sol_reserves      BIGINT NOT NULL,
    real_token_reserves    BIGINT NOT NULL,
    PRIMARY KEY (signature, event_index)
);
CREATE INDEX pump_trades_mint_slot ON parabolic.pump_trades (mint, slot);
CREATE INDEX pump_trades_trader ON parabolic.pump_trades (trader);

-- Every curve trade of a Parabolic launch, whichever pad it launched on.
-- trading_fee is NULL for pump.fun: its fee fields are not read.
CREATE VIEW parabolic.launch_trades AS
SELECT l.mint, 'dbc'::text AS venue, t.signature, t.event_index, t.slot, t.block_time,
       t.trader, t.side, t.sol_amount, t.token_amount, t.trading_fee
  FROM parabolic.trades t JOIN parabolic.launches l ON l.dbc_pool = t.dbc_pool
UNION ALL
SELECT p.mint, 'pump_fun'::text, p.signature, p.event_index, p.slot, p.block_time,
       p.trader, p.side, p.sol_amount, p.token_amount, NULL::bigint
  FROM parabolic.pump_trades p JOIN parabolic.launches l ON l.mint = p.mint;

-- Same columns as 0001's view; trades now come from both pads, and
-- pump.fun creator fees (PumpFeesHarvested) count as harvested.
CREATE OR REPLACE VIEW parabolic.launch_stats AS
SELECT l.mint,
       l.dev,
       count(t.signature)                                              AS trades,
       count(DISTINCT t.trader)                                        AS traders,
       coalesce(sum(t.sol_amount) FILTER (WHERE t.side = 'buy'), 0)    AS buy_volume_lamports,
       coalesce(sum(t.sol_amount) FILTER (WHERE t.side = 'sell'), 0)   AS sell_volume_lamports,
       coalesce(sum(t.trading_fee), 0)                                 AS trading_fees_lamports,
       max(t.block_time)                                               AS last_trade_at,
       (SELECT coalesce(sum(e.lamports), 0) FROM parabolic.events e
         WHERE e.mint = l.mint AND e.kind IN ('dbc_fees_harvested', 'damm_v2_fees_harvested', 'pump_fees_harvested')) AS harvested_lamports,
       (SELECT count(*) FROM parabolic.holders h WHERE h.mint = l.mint AND h.amount > 0) AS holders
FROM parabolic.launches l
LEFT JOIN parabolic.launch_trades t ON t.mint = l.mint
GROUP BY l.mint, l.dev;
