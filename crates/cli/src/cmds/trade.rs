//! `trade propose|simulate|execute`.

use clap::Subcommand;

use mcp_server::tools::trade as trade_tool;
use mcp_server::McpServer;

#[derive(Debug, Subcommand)]
pub enum TradeCommand {
    /// Sizes a requested USD notional against the owner's own caps
    /// and builds a `types::TradeIntent` in `Mode::Paper`.
    Propose {
        #[arg(long, value_enum)]
        venue: VenueArg,
        #[arg(long)]
        mint: String,
        #[arg(long, value_enum)]
        side: SideArg,
        #[arg(long)]
        requested_usd: f64,
    },
    /// Reports that this build has no live simulator wired in — see
    /// `mcp_server::tools::trade::simulate_trade`'s own doc comment.
    Simulate,
    /// Books a paper fill into the monetization ledger. Refuses
    /// anything but a paper-mode intent — this build never sends a
    /// real trade, dry-run flag or not.
    Execute {
        #[arg(long)]
        realized_usd: f64,
        /// Present for parity with every other mutating subcommand's
        /// argv shape; this build never does anything other than a
        /// dry/paper run, so passing `--dry-run false` has no effect.
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum VenueArg {
    Pump,
    PumpSwap,
    Jupiter,
    Raydium,
    Meteora,
}

impl From<VenueArg> for types::Venue {
    fn from(value: VenueArg) -> Self {
        match value {
            VenueArg::Pump => types::Venue::Pump,
            VenueArg::PumpSwap => types::Venue::PumpSwap,
            VenueArg::Jupiter => types::Venue::Jupiter,
            VenueArg::Raydium => types::Venue::Raydium,
            VenueArg::Meteora => types::Venue::Meteora,
        }
    }
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum SideArg {
    Buy,
    Sell,
}

impl From<SideArg> for types::Side {
    fn from(value: SideArg) -> Self {
        match value {
            SideArg::Buy => types::Side::Buy,
            SideArg::Sell => types::Side::Sell,
        }
    }
}

pub fn run(command: TradeCommand, server: &McpServer) -> serde_json::Value {
    match command {
        TradeCommand::Propose {
            venue,
            mint,
            side,
            requested_usd,
        } => {
            let mint_pubkey = match mint.parse::<solana_pubkey::Pubkey>() {
                Ok(p) => p,
                Err(e) => {
                    return serde_json::json!({"ok": false, "error": format!("invalid mint: {e}")})
                }
            };
            let request = trade_tool::ProposeTradeRequest {
                agent: types::AgentId::ClaudeCode,
                venue: venue.into(),
                mint: types::Mint::legacy(mint_pubkey),
                side: side.into(),
                requested_usd_micros: types::UsdMicros::from_usd(requested_usd)
                    .unwrap_or(types::UsdMicros::ZERO),
                equity_usd_micros: server.portfolio.cash_usd_micros(),
                open_positions_count: server.positions.open_positions().len(),
                caps: server.policy.caps,
                sol_usd_price_usd_micros: types::UsdMicros::from_usd(150.0)
                    .expect("150.0 is a valid price"),
                max_slippage_bps: server.policy.caps.max_slippage_bps,
                reason: types::Explanation::new("cli trade propose"),
            };
            serde_json::json!(mcp_server::envelope::wrap(
                "propose_trade",
                trade_tool::propose_trade(request)
            ))
        }
        TradeCommand::Simulate => {
            serde_json::json!({
                "ok": true,
                "note": "this build has no live simulator wired in; mode is always Paper"
            })
        }
        TradeCommand::Execute { realized_usd, .. } => {
            let intent = types::TradeIntent {
                id: types::IntentId::new(),
                agent: types::AgentId::ClaudeCode,
                mode: types::Mode::Paper,
                venue: types::Venue::Pump,
                mint: types::Mint::legacy(solana_pubkey::Pubkey::new_unique()),
                side: types::Side::Buy,
                amount_lamports: types::Lamports(0),
                max_slippage_bps: 0,
                reason: types::Explanation::new("cli trade execute"),
            };
            let ledger = monetization::DefaultLedger::new(&*server.store);
            let realized =
                types::UsdMicros::from_usd(realized_usd).unwrap_or(types::UsdMicros::ZERO);
            // No `--price`/`--size` flag exists on this manual/debug
            // subcommand (its `intent` above is a synthetic stand-in —
            // random mint, zero lamports), so there is no real fill to
            // hand `execute_trade` without fabricating one; see that
            // function's own doc comment for why `None` is correct
            // here, not a gap.
            serde_json::json!(mcp_server::envelope::wrap(
                "execute_trade",
                trade_tool::execute_trade(&ledger, &intent, realized, None)
            ))
        }
    }
}
