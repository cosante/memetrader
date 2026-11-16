# Jito vendor protos

Official source: https://github.com/jito-labs/mev-protos — the Searcher
and Block Engine gRPC/proto definitions Jito Labs publishes.

`bundle.proto` in this directory is **not yet that vendored copy**. It is
a small, hand-written placeholder (FP-09, `crates/proto`, 2026-11-17)
modeling only the bundle-accepted-vs-dropped concept Jito's own docs
describe publicly (a bundle either lands at a slot or is dropped with a
reason) — enough for `crates/proto`'s `convert_jito.rs` to have a real
message to convert and round-trip-test against, without this crate
depending on the full official proto set before it is actually sending a
bundle anywhere.

FP-42 (stream F, `protos — source .proto files`) replaces this file with
the actual vendored `searcher.proto`/`bundle.proto`/`shared.proto`,
fetched and date-stamped per the vendor policy in `../../README.md`, and
updates `convert_jito.rs` to match the real message names. Until then, do
not treat this file as the official Jito wire format.
