use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// UUIDv7 identifiers: time ordered on disk, so `ORDER BY id` roughly matches
/// insertion order, and collision free across devices when sync lands in phase 2.
macro_rules! id_type {
    ($name:ident, $prefix:literal) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn as_uuid(&self) -> Uuid {
                self.0
            }

            pub fn parse(s: &str) -> Result<Self, uuid::Error> {
                Ok(Self(Uuid::parse_str(s)?))
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", $prefix, self.0)
            }
        }

        impl std::str::FromStr for $name {
            type Err = uuid::Error;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::parse(s)
            }
        }
    };
}

id_type!(HostId, "host");
id_type!(GroupId, "group");
id_type!(KeyId, "key");
id_type!(IdentityId, "identity");
id_type!(SnippetId, "snippet");
id_type!(SessionId, "session");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v7_ids_sort_by_creation_time() {
        let mut previous = HostId::new();
        for _ in 0..64 {
            let next = HostId::new();
            assert!(
                next > previous,
                "uuidv7 must be monotonic within a millisecond"
            );
            previous = next;
        }
    }

    #[test]
    fn ids_round_trip_through_text() {
        let id = GroupId::new();
        assert_eq!(GroupId::parse(&id.to_string()).unwrap(), id);
        assert!(GroupId::parse("not-a-uuid").is_err());
    }
}
