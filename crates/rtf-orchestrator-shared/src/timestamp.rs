use async_graphql::{InputValueError, InputValueResult, Scalar, ScalarType, Value};

/// A [`jiff::Timestamp`] that can be used as a GraphQL scalar.
///
/// async-graphql's own `jiff` feature pins jiff 0.2, which is incompatible with the jiff 1.x that
/// `jiff-sqlx` requires, so we implement the scalar on a newtype instead.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GqlTimestamp(pub jiff::Timestamp);

impl From<jiff::Timestamp> for GqlTimestamp {
    fn from(ts: jiff::Timestamp) -> Self {
        Self(ts)
    }
}

impl From<GqlTimestamp> for jiff::Timestamp {
    fn from(ts: GqlTimestamp) -> Self {
        ts.0
    }
}

/// A UTC timestamp in RFC3339 format.
// Named `DateTime` to keep the schema compatible with the previous chrono-backed scalar.
#[Scalar(name = "DateTime")]
impl ScalarType for GqlTimestamp {
    fn parse(value: Value) -> InputValueResult<Self> {
        match value {
            Value::String(s) => s.parse().map(Self).map_err(InputValueError::custom),
            other => Err(InputValueError::expected_type(other)),
        }
    }

    fn to_value(&self) -> Value {
        Value::String(self.0.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_test_case::test_case;

    #[test_case("2024-01-02T03:04:05Z", "2024-01-02T03:04:05Z"; "utc")]
    #[test_case("2024-01-02T03:04:05.123456Z", "2024-01-02T03:04:05.123456Z"; "subsecond")]
    #[test_case("2024-01-02T04:04:05+01:00", "2024-01-02T03:04:05Z"; "offset normalized to utc")]
    #[test]
    fn scalar_round_trips_rfc3339(input: &str, expected: &str) {
        let ts = GqlTimestamp::parse(Value::String(input.to_owned())).unwrap();

        assert_eq!(ts.to_value(), Value::String(expected.to_owned()));
    }

    #[test_case(Value::String("not a timestamp".to_owned()); "invalid string")]
    #[test_case(Value::Number(0.into()); "non string")]
    #[test]
    fn scalar_rejects_invalid_input(value: Value) {
        assert!(GqlTimestamp::parse(value).is_err());
    }
}
