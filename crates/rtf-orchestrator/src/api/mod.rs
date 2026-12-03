//! Business logic behind the client facing API, independent of the transport used to expose it.
pub mod cluster;
pub mod test_plan;
pub mod test_run;
pub mod trigger;

const DEFAULT_LIMIT: u16 = 20;
const MAX_LIMIT: u16 = 100;

/// Shared logic for how we handle pagination inputs that are accepted as u16 from the client
/// but need to be clamped and mapped to i64 for use in DB queries.
pub fn db_limit_and_offset(limit: Option<u16>, offset: Option<u16>) -> (i64, i64) {
    let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);

    (limit.into(), offset.unwrap_or(0).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_test_case::test_case;

    #[test_case(None, None, (20, 0); "defaults")]
    #[test_case(Some(5), Some(10), (5, 10); "within bounds")]
    #[test_case(Some(0), None, (1, 0); "zero limit")]
    #[test_case(Some(101), None, (100, 0); "above max limit")]
    #[test_case(None, Some(u16::MAX), (20, u16::MAX as i64); "max offset")]
    #[test]
    fn db_limit_and_offset_applies_defaults_and_bounds(
        limit: Option<u16>,
        offset: Option<u16>,
        expected: (i64, i64),
    ) {
        assert_eq!(db_limit_and_offset(limit, offset), expected);
    }
}
