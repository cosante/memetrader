-- A pump.fun launch whose creator fees once went to the dev pool and now go
-- somewhere else has had its fee route moved away from the lock. That is the
-- one fee-route state a holder must hear about, so it is kept order-free:
-- ever_to_dev_pool is sticky (any buy proving the dev-pool vault sets it),
-- and diverted = ever_to_dev_pool AND NOT to_dev_pool (the latest route).
-- Rows from before this migration only know their latest route.
ALTER TABLE parabolic.pump_fee_routes ADD COLUMN ever_to_dev_pool BOOLEAN NOT NULL DEFAULT FALSE;
UPDATE parabolic.pump_fee_routes SET ever_to_dev_pool = to_dev_pool;
