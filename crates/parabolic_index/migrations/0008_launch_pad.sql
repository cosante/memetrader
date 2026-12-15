-- Which launchpad a launch trades on: 'dbc' (Meteora DBC pool attached) or
-- 'pump_fun' (pump.fun bonding curve). NULL until a curve has been read.
-- For pump_fun rows the curve columns come from pump.fun's BondingCurve:
-- curve_quote_reserve = real SOL reserves, is_migrated = curve complete,
-- curve_sqrt_price and creator_quote_fee stay NULL.
ALTER TABLE parabolic.launches ADD COLUMN pad TEXT CHECK (pad IN ('dbc', 'pump_fun'));
UPDATE parabolic.launches SET pad = 'dbc' WHERE dbc_pool IS NOT NULL;
