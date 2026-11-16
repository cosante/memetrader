# Yellowstone vendor notes

We do not vendor Yellowstone's own `.proto` files here. `ingest` (FP-10)
is specified to depend on the official `yellowstone-grpc-proto` crate
directly and use its generated `SubscribeUpdate`/`SubscribeUpdateAccount`
types — that crate is the source of truth for the real wire format, and
hand-copying it into this repo would just create a second copy to keep in
sync with every Yellowstone release.

`extras.proto` in this directory is the one exception: a small, frozen
fixture message (`GeyserAccountExtra`), owned entirely by `crates/proto`
(FP-09) for its own `tests/geyser_fixture.rs` panic-safety test — proof
that `convert_geyser.rs` degrades to an error instead of panicking on a
malformed account-update-shaped frame, independent of whichever exact
`yellowstone-grpc-proto` version `ingest` ends up pinned to. It is not a
Yellowstone message and never claims to be the real `SubscribeUpdate`
shape.

FP-42 (stream F) owns the full `protos/vendor/yellowstone/` tree per its
own file list (this `README.md` plus a `NOTES.md`); this file is written
early, by FP-09, because `crates/proto`'s `build.rs` needed something
real to compile today. Replace or expand it freely when FP-42 runs.
