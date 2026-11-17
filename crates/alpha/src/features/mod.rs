//! Feature registry. Each submodule owns one named feature source; this
//! module only tracks which sources are registered and checks they do
//! not claim the same output column — the actual compute functions live
//! in each submodule, since their raw inputs (a trade slice, a curve
//! pair, a holder map, ...) differ too much for one shared signature.

pub mod book;
pub mod curve;
pub mod flow;
pub mod holders;
pub mod social;
pub mod vol;
pub mod wallet;

use std::collections::BTreeSet;

use crate::error::{AlphaError, AlphaResult};
use crate::FeatureSource;

/// Bookkeeping over a set of registered [`FeatureSource`]s. Does not
/// compute anything itself — [`Self::validate`] exists only to catch a
/// future feature source accidentally claiming a column name another
/// source already owns, before two sources' rows could ever be merged
/// via [`crate::FeatureRow::merged_with`] and silently overwrite each
/// other.
#[derive(Default)]
pub struct Registry {
    sources: Vec<Box<dyn FeatureSource>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(mut self, source: Box<dyn FeatureSource>) -> Self {
        self.sources.push(source);
        self
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.sources.iter().map(|s| s.name()).collect()
    }

    /// Fails if any two registered sources claim the same column name.
    pub fn validate(&self) -> AlphaResult<()> {
        let mut seen: BTreeSet<&'static str> = BTreeSet::new();
        for source in &self.sources {
            for column in source.columns() {
                if !seen.insert(column) {
                    return Err(AlphaError::invalid(
                        "feature_column",
                        "claimed by more than one registered FeatureSource",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The full default registry: every feature source this crate ships,
/// for a caller that just wants the column-collision check over all of
/// them rather than hand-picking a subset.
pub fn default_registry() -> Registry {
    Registry::new()
        .register(Box::new(flow::FlowSource))
        .register(Box::new(curve::CurveSource))
        .register(Box::new(holders::HoldersSource))
        .register(Box::new(social::SocialSource))
        .register(Box::new(book::BookSource))
        .register(Box::new(vol::VolSource))
        .register(Box::new(wallet::WalletSource))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_registry_has_no_column_collisions() {
        default_registry().validate().unwrap();
    }

    #[test]
    fn a_duplicate_column_name_is_rejected() {
        struct A;
        impl FeatureSource for A {
            fn name(&self) -> &'static str {
                "a"
            }
            fn columns(&self) -> &'static [&'static str] {
                &["dup"]
            }
        }
        struct B;
        impl FeatureSource for B {
            fn name(&self) -> &'static str {
                "b"
            }
            fn columns(&self) -> &'static [&'static str] {
                &["dup"]
            }
        }
        let registry = Registry::new().register(Box::new(A)).register(Box::new(B));
        assert!(registry.validate().is_err());
    }
}
