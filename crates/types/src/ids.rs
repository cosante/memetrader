//! Typed identifiers. Each wraps a UUID so that, for example, a
//! [`StrategyId`] can never be passed where an [`AlphaId`] is expected even
//! though both are UUIDs underneath.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! typed_uuid_id {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            pub fn from_uuid(id: Uuid) -> Self {
                Self(id)
            }

            pub fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

typed_uuid_id!(StrategyId, "Identifies one strategy configuration/version.");
typed_uuid_id!(AlphaId, "Identifies one alpha signal source.");
typed_uuid_id!(
    IntentId,
    "Identifies one trade/launch/post intent instance."
);
typed_uuid_id!(VoteId, "Identifies one two-agent-agreement vote record.");
