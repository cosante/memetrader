//! CLI: `cargo run -p signal_score --bin signal-score-train -- <dataset.csv> [model_out.json]`
//!
//! Loads the dataset, runs both CV harnesses, prints the human-readable
//! report, and writes the leave-one-out-trained full model (trained on
//! every labeled row — the harness's own held-out predictions above are
//! what judge the model, not this final fit) to `model_out.json` for
//! reuse by any future prediction path.

use std::process::ExitCode;

use signal_score::{features::Candidate, leave_one_out, load_csv, render_report, walk_forward};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(dataset_path) = args.get(1) else {
        eprintln!("usage: signal-score-train <dataset.csv> [model_out.json]");
        return ExitCode::FAILURE;
    };
    let model_out = args.get(2).map(String::as_str).unwrap_or("model.json");

    let rows = match load_csv(dataset_path) {
        Ok(rows) => rows,
        Err(e) => {
            eprintln!("failed to load dataset: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("loaded {} rows from {dataset_path}", rows.len());

    let candidates: Vec<Candidate> = rows.iter().map(Candidate::from_row).collect();

    let loo = leave_one_out(&candidates);
    println!("{}", render_report("leave-one-out CV", &loo));

    let wf = walk_forward(&candidates, 3);
    println!(
        "{}",
        render_report("walk-forward CV (min 3 prior labeled trades)", &wf)
    );

    let labeled: Vec<&Candidate> = candidates.iter().filter(|c| c.label.is_some()).collect();
    let xs: Vec<Vec<f64>> = labeled.iter().map(|c| c.to_vector()).collect();
    let ys: Vec<f64> = labeled.iter().map(|c| c.label.unwrap()).collect();
    let model = signal_score::model::LogisticModel::train(
        &xs,
        &ys,
        signal_score::features::FEATURE_NAMES,
        signal_score::model::TrainConfig::default(),
    );
    println!(
        "\nfinal model (trained on all {} labeled rows), ranked weights:",
        labeled.len()
    );
    for (name, w) in model.ranked_weights() {
        println!("  {name:<20} {w:+.4}");
    }

    let unknown_count = candidates.iter().filter(|c| c.label.is_none()).count();
    println!(
        "\n{} rows excluded from training as 'unknown' (alive, un-sized, or unjoined) — see the research doc for what fraction of gate rejections that is.",
        unknown_count
    );

    match serde_json::to_string_pretty(&model) {
        Ok(json) => {
            if let Err(e) = std::fs::write(model_out, json) {
                eprintln!("failed to write {model_out}: {e}");
                return ExitCode::FAILURE;
            }
            println!("wrote {model_out}");
        }
        Err(e) => {
            eprintln!("failed to serialize model: {e}");
            return ExitCode::FAILURE;
        }
    }

    ExitCode::SUCCESS
}
