use crate::formats::Result;
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use yaml_serde::Value;

/// Parse YAML (or JSON) `content` into `T`, also returning the dotted path of every key in
/// `content` that `T` ignored.
///
/// Unknown keys are found by serialising `T` back to YAML and diffing key presence against the
/// original, which catches keys dropped under `#[serde(flatten)]` and `#[serde(untagged)]`.
/// Because of this, aliased keys are reported as unknown, as are fields with
/// `skip_serializing_if` that the user explicitly sets to the skipped value. Keys for
/// `skip_deserializing` fields are ignored by `T` but not reported, because they are serialised.
/// Under `#[serde(untagged)]`, keys are judged against whichever variant matched first, which may
/// not be the one the user intended.
pub(crate) fn from_str_with_unknown_keys<T>(content: &str) -> Result<(T, Vec<String>)>
where
    T: DeserializeOwned + Serialize,
{
    // `T` is parsed from the string rather than from `original` so that errors keep their
    // line and column.
    let parsed: T = yaml_serde::from_str(content)?;
    let original: Value = yaml_serde::from_str(content)?;
    let unknown = diff_against(&original, &parsed)?;

    Ok((parsed, unknown))
}

/// As [from_str_with_unknown_keys], for YAML that has already been parsed into a [Value].
pub(crate) fn from_value_with_unknown_keys<T>(value: Value) -> Result<(T, Vec<String>)>
where
    T: DeserializeOwned + Serialize,
{
    let parsed: T = yaml_serde::from_value(value.clone())?;
    let unknown = diff_against(&value, &parsed)?;

    Ok((parsed, unknown))
}

fn diff_against<T: Serialize>(original: &Value, parsed: &T) -> Result<Vec<String>> {
    let round_trip = yaml_serde::to_value(parsed)?;
    let mut unknown = Vec::new();
    collect_unknown_keys(original, &round_trip, "", &mut unknown);

    Ok(unknown)
}

/// Return the path of every key in `overrides` that `merged` ignored, where `merged` was parsed
/// from `base` with `overrides` merged on top by [crate::merge_yaml].
///
/// Paths are relative to `overrides`, so sequence indices are those the user wrote rather than
/// positions in the merged sequence.
pub(crate) fn unknown_override_keys<T: Serialize>(
    overrides: &Value,
    base: &Value,
    merged: &T,
) -> Result<Vec<String>> {
    let round_trip = strip_base_items(yaml_serde::to_value(merged)?, base);
    let mut unknown = Vec::new();
    collect_unknown_keys(overrides, &round_trip, "", &mut unknown);

    Ok(unknown)
}

/// Drop `base`'s items from the front of each sequence in `merged`, leaving the items that
/// [crate::merge_yaml] appended from the overrides at the indices they had there.
fn strip_base_items(merged: Value, base: &Value) -> Value {
    match (merged, base) {
        (Value::Mapping(merged), Value::Mapping(base)) => {
            let base: HashMap<String, &Value> =
                base.iter().map(|(k, v)| (key_to_string(k), v)).collect();

            Value::Mapping(
                merged
                    .into_iter()
                    .map(|(k, v)| {
                        let v = match base.get(&key_to_string(&k)) {
                            Some(b) => strip_base_items(v, b),
                            None => v,
                        };
                        (k, v)
                    })
                    .collect(),
            )
        }

        (Value::Sequence(merged), Value::Sequence(base)) => {
            Value::Sequence(merged.into_iter().skip(base.len()).collect())
        }

        // Anything else was replaced by the overrides rather than merged.
        (merged, _) => merged,
    }
}

/// Push the path of every key in `original` that is missing from `round_trip`. Children of an
/// unknown key are not reported.
fn collect_unknown_keys(original: &Value, round_trip: &Value, path: &str, out: &mut Vec<String>) {
    match (original, round_trip) {
        (Value::Mapping(orig), Value::Mapping(rt)) => {
            let rt: HashMap<String, &Value> =
                rt.iter().map(|(k, v)| (key_to_string(k), v)).collect();

            for (key, orig_child) in orig {
                let key = key_to_string(key);
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };

                match rt.get(&key) {
                    Some(rt_child) => collect_unknown_keys(orig_child, rt_child, &child_path, out),
                    None => out.push(child_path),
                }
            }
        }

        (Value::Sequence(orig), Value::Sequence(rt)) => {
            for (i, (o, r)) in orig.iter().zip(rt).enumerate() {
                collect_unknown_keys(o, r, &format!("{path}[{i}]"), out);
            }
        }

        // Externally tagged enum variants, e.g. `!variant { .. }`
        (Value::Tagged(orig), Value::Tagged(rt)) if orig.tag == rt.tag => {
            collect_unknown_keys(&orig.value, &rt.value, path, out)
        }

        // Only key presence is compared, so scalars and shape mismatches are ignored.
        _ => {}
    }
}

/// Keys are compared as strings because a key such as `1:` parses as a number but round-trips
/// as a string when `T` holds a `HashMap<String, _>`.
fn key_to_string(key: &Value) -> String {
    match key {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".to_string(),
        other => yaml_serde::to_string(other)
            .map(|s| s.trim_end().to_string())
            .unwrap_or_else(|_| format!("{other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use simple_test_case::test_case;

    #[derive(Debug, Deserialize, Serialize)]
    struct Outer {
        name: String,
        #[serde(default, alias = "values")]
        variables: HashMap<String, String>,
        #[serde(default)]
        nested: Option<Inner>,
        #[serde(default)]
        items: Vec<Inner>,
        #[serde(default)]
        shapes: Vec<Untagged>,
        #[serde(flatten)]
        flattened: Flattened,
        #[serde(default)]
        untagged: Option<Untagged>,
        #[serde(default)]
        tagged: Option<Tagged>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skipped: Option<String>,
        #[serde(default, skip_deserializing)]
        not_deserialized: String,
    }

    #[derive(Debug, Deserialize, Serialize)]
    struct Inner {
        a: String,
    }

    #[derive(Debug, Deserialize, Serialize)]
    struct Flattened {
        #[serde(default)]
        flat: String,
    }

    #[derive(Debug, Deserialize, Serialize)]
    #[serde(untagged)]
    enum Untagged {
        A { a: String },
        B { b: String },
    }

    #[derive(Debug, Deserialize, Serialize)]
    #[serde(rename_all = "snake_case")]
    enum Tagged {
        Struct { a: String },
        Unit,
    }

    fn unknown_keys(content: &str) -> Vec<String> {
        let (_, keys) = from_str_with_unknown_keys::<Outer>(content).unwrap();
        keys
    }

    #[test_case("name: x\n", &[]; "clean input")]
    #[test_case("name: x\ntypo: 1\n", &["typo"]; "top level key")]
    #[test_case("name: x\nnested:\n  a: y\n  typo: 1\n", &["nested.typo"]; "nested key")]
    #[test_case("name: x\nitems:\n  - a: y\n  - a: z\n    typo: 1\n", &["items[1].typo"]; "key in sequence item")]
    #[test_case("name: x\nflat: y\ntypo: 1\n", &["typo"]; "key alongside flatten")]
    #[test_case("name: x\nuntagged:\n  b: y\n  typo: 1\n", &["untagged.typo"]; "key under untagged enum")]
    #[test_case("name: x\ntagged: !struct\n  a: y\n  typo: 1\n", &["tagged.typo"]; "key under externally tagged enum")]
    #[test_case("name: x\ntagged: unit\n", &[]; "unit variant")]
    #[test_case("name: x\ntypo:\n  a: 1\n  b: 2\n", &["typo"]; "children of unknown key not reported")]
    #[test_case("name: x\nvariables:\n  anything: y\n  1: z\n", &[]; "map user keys not reported")]
    #[test_case("name: x\nvalues:\n  a: y\n", &["values"]; "alias reported")]
    #[test_case(r#"{"name": "x", "nested": {"a": "y", "typo": 1}}"#, &["nested.typo"]; "json input")]
    #[test]
    fn from_str_with_unknown_keys_reports(content: &str, expected: &[&str]) {
        assert_eq!(unknown_keys(content), expected);
    }

    #[test]
    fn from_str_with_unknown_keys_falsely_reports_explicit_skip_serializing_if_value() {
        // Documented limitation: `skipped: null` is dropped on serialisation.
        assert_eq!(unknown_keys("name: x\nskipped: null\n"), ["skipped"]);
    }

    #[test]
    fn from_str_with_unknown_keys_misses_skip_deserializing_key() {
        // Documented limitation: the field is serialised, so its key looks known.
        assert!(unknown_keys("name: x\nnot_deserialized: y\n").is_empty());
    }

    #[test]
    fn from_str_with_unknown_keys_judges_untagged_against_first_matching_variant() {
        // Documented limitation: `A` matches first, so `b` is blamed even if `B` was intended.
        assert_eq!(
            unknown_keys("name: x\nuntagged:\n  a: y\n  b: z\n"),
            ["untagged.b"]
        );
    }

    /// Merge `overrides` onto `base` as test plan overrides are, then find the unknown override keys.
    fn override_keys(base: &str, overrides: &str) -> Vec<String> {
        let base: Value = yaml_serde::from_str(base).unwrap();
        let overrides: Value = yaml_serde::from_str(overrides).unwrap();
        let mut merged = base.clone();
        crate::merge_yaml(overrides.clone(), &mut merged);
        let merged: Outer = yaml_serde::from_value(merged).unwrap();

        unknown_override_keys(&overrides, &base, &merged).unwrap()
    }

    #[test_case("name: x\n", "name: y\n", &[]; "valid override")]
    #[test_case("name: x\n", "typo: 1\n", &["typo"]; "top level key")]
    #[test_case("name: x\nnested:\n  a: y\n", "nested:\n  typo: 1\n", &["nested.typo"]; "key merged into base mapping")]
    #[test_case("name: x\n", "nested:\n  a: y\n  typo: 1\n", &["nested.typo"]; "key in mapping absent from base")]
    #[test_case("name: x\ntypo: 1\n", "name: y\n", &[]; "base key not reported")]
    #[test_case("name: x\ntypo: 1\n", "typo: 2\n", &["typo"]; "key in both base and overrides reported")]
    #[test_case("name: x\nitems:\n  - a: y\n  - a: z\n", "items:\n  - a: w\n    typo: 1\n", &["items[0].typo"]; "appended item uses override index")]
    #[test_case("name: x\nitems:\n  - a: y\n", "items:\n  - a: v\n  - a: w\n    typo: 1\n", &["items[1].typo"]; "later appended item uses override index")]
    #[test_case("name: x\n", "items:\n  - a: w\n    typo: 1\n", &["items[0].typo"]; "sequence absent from base")]
    #[test_case("name: x\nitems:\n  - a: y\n    typo: 1\n", "items:\n  - a: z\n", &[]; "key in base sequence item not reported")]
    #[test_case("name: x\nshapes:\n  - a: y\n", "shapes:\n  - b: z\n", &[]; "appended item not matched against base item")]
    #[test_case("name: x\nshapes:\n  - a: y\n", "shapes:\n  - a: v\n  - b: w\n", &[]; "later appended item not matched against earlier item")]
    #[test_case("name: x\ntagged: !struct\n  a: y\n", "tagged: !struct\n  a: z\n  typo: 1\n", &["tagged.typo"]; "tagged override replaces base")]
    #[test]
    fn unknown_override_keys_reports(base: &str, overrides: &str, expected: &[&str]) {
        assert_eq!(override_keys(base, overrides), expected);
    }

    #[test]
    fn from_str_with_unknown_keys_keeps_error_location() {
        let err = from_str_with_unknown_keys::<Outer>("name: x\nnested:\n  b: y\n").unwrap_err();

        assert!(err.to_string().contains("line 3"), "got: {err}");
    }
}
