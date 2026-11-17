//! In-process registry of compiled and promoted strategies.

use std::sync::Arc;

use types::StrategyId;

use crate::Strategy;

/// Holds every strategy the running engine knows about, in
/// registration order (so `tick`'s own evaluation order is
/// deterministic). Lookup by id is linear — this registry is sized for
/// a handful of strategies per engine, not thousands.
#[derive(Default)]
pub struct StrategyRegistry {
    strategies: Vec<Arc<dyn Strategy>>,
}

impl StrategyRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(mut self, strategy: Arc<dyn Strategy>) -> Self {
        self.strategies.push(strategy);
        self
    }

    pub fn strategies(&self) -> &[Arc<dyn Strategy>] {
        &self.strategies
    }

    pub fn find(&self, id: StrategyId) -> Option<&Arc<dyn Strategy>> {
        self.strategies.iter().find(|s| s.id() == id)
    }

    pub fn len(&self) -> usize {
        self.strategies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strategies.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scalp::ScalpStrategy;

    #[test]
    fn registered_strategies_are_found_by_id() {
        let strategy = Arc::new(ScalpStrategy {
            id: StrategyId::new(),
            candidates: Vec::new(),
        });
        let registry = StrategyRegistry::new().register(strategy.clone());
        assert_eq!(registry.len(), 1);
        assert!(registry.find(strategy.id()).is_some());
    }

    #[test]
    fn an_unknown_id_is_not_found() {
        let registry = StrategyRegistry::new();
        assert!(registry.find(StrategyId::new()).is_none());
    }
}
