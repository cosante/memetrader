//! `research list|run|promote`.

use clap::Subcommand;

use mcp_server::tools::research as research_tool;
use mcp_server::McpServer;

#[derive(Debug, Subcommand)]
pub enum ResearchCommand {
    /// Every published alpha candidate recorded in the last 7 days.
    List,
    /// Runs the bundled single-column demo experiment and publishes
    /// it (no IC floor) — real, not a fixture call: this exercises
    /// `alpha::run_experiment`/`alpha::publish` for real, over a
    /// small synthetic dataset built right here in this command.
    Run {
        #[arg(long, default_value = "cli_demo_alpha")]
        name: String,
    },
    /// Considers (never silently promotes) a champion/challenger
    /// decision for one strategy slot, using the owner's conservative
    /// default gate.
    Promote {
        #[arg(long, default_value_t = false)]
        dry_run: bool,
    },
}

pub fn run(command: ResearchCommand, server: &McpServer) -> serde_json::Value {
    match command {
        ResearchCommand::List => {
            let since = chrono::Utc::now() - chrono::Duration::days(7);
            serde_json::json!(mcp_server::envelope::wrap(
                "list_alphas",
                research_tool::list_alphas(&*server.store, since)
            ))
        }
        ResearchCommand::Run { name } => {
            let mint = types::Mint::legacy(solana_pubkey::Pubkey::new_unique());
            let mut rows = Vec::new();
            let mut labels = Vec::new();
            for i in 0..20 {
                let observed_at = chrono::Utc::now() + chrono::Duration::seconds(i);
                let mut row = alpha::FeatureRow::new(mint, observed_at);
                row.values.insert("score".to_string(), i as f64);
                rows.push(row);
                labels.push(alpha::Label {
                    mint,
                    observed_at,
                    forward_return: i as f64 * 0.1,
                });
            }
            let experiment = alpha::FrozenExperiment {
                id: alpha::ExperimentId::new(),
                feature_set: alpha::FeatureSet::new("cli_demo_feature_set", rows),
                labels,
                model: Box::new(alpha::SingleColumnModel { column: "score" }),
                walk_forward: walkfwd::WalkForward::new(5, 5, 5).expect("valid walk-forward spec"),
            };
            serde_json::json!(mcp_server::envelope::wrap(
                "run_experiment",
                research_tool::run_experiment(
                    &*server.store,
                    &experiment,
                    name,
                    "cli_demo_feature_set",
                    None
                )
            ))
        }
        ResearchCommand::Promote { .. } => {
            let gate = promote::PromotionGate::default();
            let evidence = promote::CandidateEvidence {
                alpha_id: types::AlphaId::new(),
                strategy_id: types::StrategyId::new(),
                mean_walk_forward_ic: 0.0,
                paper_pnl_usd_micros: types::UsdMicros::ZERO,
                trade_count: 0,
                max_drawdown: 0.0,
            };
            serde_json::json!(mcp_server::envelope::wrap(
                "propose_promote",
                research_tool::propose_promote(
                    &*server.store,
                    gate,
                    server.policy.votes,
                    promote::Slot::Scalp,
                    evidence,
                    types::Mode::Paper,
                )
            ))
        }
    }
}
