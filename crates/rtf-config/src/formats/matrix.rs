use crate::{
    checks::duplicate_keys,
    formats::{Error, Result},
    templating::{self, Scalar, interpolate_variables},
};
use itertools::Itertools;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    cmp::max,
    collections::HashMap,
    mem::{self, Discriminant},
};

/// A matrix of user provided variable dimensions that is expanded out into multiple variable sets for
/// templating the test plan containing the matrix.
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct Matrix {
    /// Optional template string for customising the names of each variants output subdirectory.
    #[serde(default)]
    pub variant_names: Option<String>,

    /// The actual dimensions and their allowed variables that will be used to produce the matrix
    pub dimensions: HashMap<String, Vec<Scalar>>,

    /// Additional _groups_ of variables that will be combined with known dimensions to produce the
    /// full set of variables for each dimension.
    ///
    /// Used for tying subsets of variables together and reducing the number of variants we expand to.
    /// Each entry within a given group is required to define the same keys and scalar variable types,
    /// and no two groups may share an inner variable name.
    #[serde(default)]
    pub compound: HashMap<String, Vec<HashMap<String, Scalar>>>,
}

impl Matrix {
    pub fn is_empty(&self) -> bool {
        self.dimensions.is_empty() && self.compound.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.dimensions.keys().chain(
            self.compound
                .values()
                .flat_map(|v| v.iter().take(1).flat_map(|m| m.keys())),
        )
    }

    pub fn clear(&mut self) {
        self.dimensions.clear();
        self.compound.clear();
    }

    pub fn n_variants(&self) -> usize {
        self.dimensions
            .iter()
            .fold(1, |n, (_, vals)| n * vals.len())
            * self
                .compound
                .iter()
                .fold(1, |n, (_, vals)| n * max(1, vals.len()))
    }

    /// The choice of ordering by the map key here is arbitrary but it is easy to document and
    /// quickly check by hand for users when needed.
    fn sorted_dimensions(&self) -> Vec<(&String, &Vec<Scalar>)> {
        let mut pairs: Vec<_> = self.dimensions.iter().collect();
        pairs.sort_unstable_by_key(|(k1, _)| *k1);

        pairs
    }

    fn sorted_compound(&self) -> Vec<(&String, &Vec<HashMap<String, Scalar>>)> {
        let mut pairs: Vec<_> = self.compound.iter().collect();
        pairs.sort_unstable_by_key(|(k1, _)| *k1);

        pairs
    }

    /// We expand out matrix variables as a cartesean product over all possible sets of variables we can
    /// obtain when combined with any scalar variables we have.
    ///
    /// The ordering for the expanded dimensions is defined as first being by the ascii-betical
    /// sort of the base dimension keys, followed by the user provided ordering of each dimension's
    /// variables, followed by the ascii-betical sort of compound group names, followed by the user
    /// provided ordering of each compound group's entries.
    ///
    /// When generating variant names from a user provided template we validate the template itself
    /// and also ensure that the generated names are unique.
    pub fn try_expand(
        &self,
        variables: &HashMap<String, Scalar>,
    ) -> Result<Vec<(String, HashMap<String, Scalar>)>> {
        let variants: Vec<_> = self
            .sorted_dimensions()
            .into_iter()
            // For each `k: [v...]` dimension, turn it into an iterator of `(k, v)` pairs.
            .map(|(k, vals)| vals.iter().map(|v| (k.clone(), v.clone())))
            // If `self.dimensions` is empty, the iterator returned by `multi_cartesian_product` will
            // yield a single empty Vec which guarantees that the following flat_map always runs.
            .multi_cartesian_product()
            .flat_map(|dimension_vals| {
                // Merge the variables coming from the TestPlan with the variables for the base dimension
                let mut variables = variables.clone();
                variables.extend(dimension_vals);

                self.sorted_compound()
                    .into_iter()
                    .map(|(_, entries)| {
                        // Iterate over a compound group's entries, yielding a single default
                        // (empty) entry if the group itself has none so that it behaves as a no-op
                        // within the cartesian product rather than collapsing it entirely.
                        let mut it = entries.iter().cloned();
                        let first = it.next().unwrap_or_default();

                        std::iter::once(first).chain(it)
                    })
                    .multi_cartesian_product()
                    .map(move |compound_vals| {
                        let mut variables = variables.clone();
                        for entry in compound_vals {
                            variables.extend(entry);
                        }

                        variables
                    })
            })
            // Once we have the expanded dimensions we can enumerate them and generate their output
            // directory names. We have to do this after fully expanding as we allow users to
            // reference any variable in their TestPlan as part of their variant_names template.
            .enumerate()
            .map(|(i, m)| {
                execution_name(self.variant_names.as_deref(), &m, i).map(|name| (name, m))
            })
            .collect::<Result<_>>()?;

        // We're not statically guaranteed that the user provided template will produce a unique
        // name for each variant so we check for duplicates and error if we find any.
        let duplicates = duplicate_keys(variants.iter().map(|(name, _)| name.as_str()), |s| s);
        if !duplicates.is_empty() {
            let duplicates: Vec<String> = duplicates.into_iter().map(String::from).collect();
            return Err(Error::NonUniqueMatrixVariantNames { duplicates });
        }

        Ok(variants)
    }

    /// Check that all matrix arrays are non-empty and homogeneous, and that every compound group's
    /// entries share the same keys and types.
    pub fn check_dimensions(&self, errs: &mut templating::ErrorBuilder) {
        for (k, vals) in self.dimensions.iter() {
            let discriminant = match vals.first() {
                Some(val) => mem::discriminant(val),
                None => {
                    errs.push(
                        templating::ErrorKind::EmptyMatrixVariable,
                        k,
                        &["test_plan".to_string()],
                    );
                    continue;
                }
            };

            if !vals.iter().all(|v| mem::discriminant(v) == discriminant) {
                errs.push(
                    templating::ErrorKind::InconsistentMatrixVariable,
                    k,
                    &["test_plan".to_string()],
                );
            }
        }

        for (name, entries) in self.compound.iter() {
            if entries.len() <= 1 {
                continue;
            }

            let expected: HashMap<&String, Discriminant<Scalar>> = entries[0]
                .iter()
                .map(|(k, v)| (k, mem::discriminant(v)))
                .collect();

            for entry in entries.iter().skip(1) {
                let key_types: HashMap<&String, Discriminant<Scalar>> = entry
                    .iter()
                    .map(|(k, v)| (k, mem::discriminant(v)))
                    .collect();
                if key_types != expected {
                    errs.push(
                        templating::ErrorKind::InconsistentMatrixCompound,
                        format!(
                            "matrix compound group {name:?} entries must share consistent keys and types"
                        ),
                        &["test_plan".to_string()],
                    );
                }
            }
        }
    }

    /// Check if we have any conflicts between matrix variables, dimensions and compound groups.
    pub fn check_conflicting_keys(
        &self,
        variables: &HashMap<String, Scalar>,
        errs: &mut templating::ErrorBuilder,
    ) {
        let all_keys = variables.keys().chain(self.dimensions.keys()).chain(
            self.compound
                .values()
                .flat_map(|entries| entries.iter().take(1).flat_map(|m| m.keys())),
        );

        let conflicting_keys = duplicate_keys(all_keys, |s| s);
        if !conflicting_keys.is_empty() {
            errs.push(
                templating::ErrorKind::ConflictingVariables,
                conflicting_keys.join(", "),
                &["test_plan".to_string()],
            )
        }
    }
}

fn execution_name(
    template: Option<&str>,
    variables: &HashMap<String, Scalar>,
    n: usize,
) -> Result<String> {
    let template = match template {
        Some(s) => s,
        None => return Ok(format!("execution_{}", n + 1)),
    };

    interpolate_variables(template, variables)
        .map(|s| slugify(&s))
        .map_err(|unresolved| Error::UnknownMatrixVariantTemplateVariables {
            variables: unresolved,
        })
}

// Replace whitespace and path separators with underscores
fn slugify(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            c if c.is_whitespace() => '_',
            '/' | '\\' => '_',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_test_case::test_case;

    fn dims<T>(dimensions: &[(&str, &[T])]) -> HashMap<String, Vec<Scalar>>
    where
        T: Copy + Into<Scalar>,
    {
        dimensions
            .iter()
            .map(|(name, vals)| (name.to_string(), vals.iter().map(|t| (*t).into()).collect()))
            .collect()
    }

    #[test]
    fn sorted_dimensions_orders_by_key() {
        let m = Matrix {
            variant_names: None,
            dimensions: dims(&[
                ("z", &[1, 2]),
                ("a", &[3, 4]),
                ("b", &[5, 6]),
                ("C", &[7, 8]),
            ]),
            compound: HashMap::new(),
        };

        let sorted_keys: Vec<_> = m
            .sorted_dimensions()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();

        // we're sorting ascii-betical so uppercase comes first
        assert_eq!(&sorted_keys, &["C", "a", "b", "z"]);
    }

    #[test]
    fn sorted_compound_orders_by_key() {
        let m = Matrix {
            variant_names: None,
            dimensions: HashMap::new(),
            compound: HashMap::from([
                ("z".to_string(), vec![HashMap::new()]),
                ("a".to_string(), vec![HashMap::new()]),
                ("b".to_string(), vec![HashMap::new()]),
                ("C".to_string(), vec![HashMap::new()]),
            ]),
        };

        let sorted_keys: Vec<_> = m
            .sorted_compound()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();

        assert_eq!(&sorted_keys, &["C", "a", "b", "z"]);
    }

    #[test_case(&[("a", &[1, 2, 3])], 3; "1x3")]
    #[test_case(&[("a", &[1]), ("b", &[2]), ("c", &[3])], 1; "3x1")]
    #[test_case(&[("a", &[1, 2]), ("b", &[3, 4])], 4; "2x2")]
    #[test_case(&[("a", &[1, 2]), ("b", &[3, 4, 5]), ("c", &[6, 7])], 12; "mixed")]
    #[test]
    fn n_variants_returns_the_correct_variable(dimensions: &[(&str, &[usize])], expected: usize) {
        for n_include in 0..3 {
            let m = Matrix {
                variant_names: None,
                dimensions: dims(dimensions),
                compound: HashMap::from([("include".to_string(), vec![HashMap::new(); n_include])]),
            };

            assert_eq!(
                m.n_variants(),
                expected * max(1, n_include),
                "n_include={n_include}"
            );
        }
    }

    fn variable_map(vals: &[(&str, &str)]) -> HashMap<String, Scalar> {
        vals.iter()
            .map(|&(name, val)| (name.to_string(), Scalar::String(val.to_string())))
            .collect()
    }

    #[test_case(
        dims(&[("a", &["X", "Y"]), ("b", &["1", "2"])]),
        HashMap::new(),
        &[
            variable_map(&[("a", "X"), ("b", "1"), ("Z", "Z")]),
            variable_map(&[("a", "X"), ("b", "2"), ("Z", "Z")]),
            variable_map(&[("a", "Y"), ("b", "1"), ("Z", "Z")]),
            variable_map(&[("a", "Y"), ("b", "2"), ("Z", "Z")])
        ];
        "only dimensions"
    )]
    #[test_case(
        HashMap::new(),
        HashMap::from([("include".to_string(), vec![
            variable_map(&[("b", "1"), ("c", "2")]),
            variable_map(&[("b", "3"), ("c", "4")])
        ])]),
        &[
            variable_map(&[("b", "1"), ("c", "2"), ("Z", "Z")]),
            variable_map(&[("b", "3"), ("c", "4"), ("Z", "Z")])
        ];
        "only include"
    )]
    #[test_case(
        dims(&[("a", &["X", "Y"])]),
        HashMap::from([("include".to_string(), vec![
            variable_map(&[("b", "1"), ("c", "2")]),
            variable_map(&[("b", "3"), ("c", "4")])
        ])]),
        &[
            variable_map(&[("a", "X"), ("b", "1"), ("c", "2"), ("Z", "Z")]),
            variable_map(&[("a", "X"), ("b", "3"), ("c", "4"), ("Z", "Z")]),
            variable_map(&[("a", "Y"), ("b", "1"), ("c", "2"), ("Z", "Z")]),
            variable_map(&[("a", "Y"), ("b", "3"), ("c", "4"), ("Z", "Z")]),
        ];
        "dimensions and include"
    )]
    #[test_case(
        HashMap::new(),
        HashMap::new(),
        &[variable_map(&[("Z", "Z")])];
        "no dimensions or include"
    )]
    #[test_case(
        HashMap::new(),
        HashMap::from([
            ("A".to_string(), vec![
                variable_map(&[("a", "1"), ("b", "2")]),
                variable_map(&[("a", "3"), ("b", "4")]),
            ]),
            ("B".to_string(), vec![
                variable_map(&[("c", "5"), ("d", "6")]),
                variable_map(&[("c", "7"), ("d", "8")]),
            ]),
        ]),
        &[
            variable_map(&[("a", "1"), ("b", "2"), ("c", "5"), ("d", "6"), ("Z", "Z")]),
            variable_map(&[("a", "1"), ("b", "2"), ("c", "7"), ("d", "8"), ("Z", "Z")]),
            variable_map(&[("a", "3"), ("b", "4"), ("c", "5"), ("d", "6"), ("Z", "Z")]),
            variable_map(&[("a", "3"), ("b", "4"), ("c", "7"), ("d", "8"), ("Z", "Z")]),
        ];
        "multiple non-conflicting compound groups"
    )]
    #[test]
    fn try_expand_generates_the_expected_variables(
        dimensions: HashMap<String, Vec<Scalar>>,
        compound: HashMap<String, Vec<HashMap<String, Scalar>>>,
        expected: &[HashMap<String, Scalar>],
    ) {
        let m = Matrix {
            variant_names: None,
            dimensions,
            compound,
        };

        let expanded: Vec<_> = m
            .try_expand(&variable_map(&[("Z", "Z")]))
            .unwrap()
            .into_iter()
            .map(|(_, vals)| vals)
            .collect();

        assert_eq!(expanded, expected);
    }

    #[test_case(
        None,
        &["execution_1", "execution_2", "execution_3", "execution_4"];
        "no template"
    )]
    #[test_case(Some("${a}_${b}"), &["X_1", "X_2", "Y_1", "Y_2"]; "valid template")]
    #[test_case(Some("${a}@${b}"), &["X@1", "X@2", "Y@1", "Y@2"]; "template with non-ascii")]
    #[test_case(Some("${a}/${b}"), &["X_1", "X_2", "Y_1", "Y_2"]; "template with forward slash")]
    #[test_case(Some("${a}\\${b}"), &["X_1", "X_2", "Y_1", "Y_2"]; "template with back slash")]
    #[test_case(Some("${a} \t${b}"), &["X__1", "X__2", "Y__1", "Y__2"]; "template with whitespace")]
    #[test_case(Some("${a}_${b}_${c}"), &["X_1_Z", "X_2_Z", "Y_1_Z", "Y_2_Z"]; "valid template using include variable")]
    #[test]
    fn try_expand_generates_the_expected_variant_names(
        variant_names: Option<&str>,
        expected: &[&str],
    ) {
        let mut m = HashMap::new();
        m.insert("c".to_string(), Scalar::from("Z"));

        let m = Matrix {
            variant_names: variant_names.map(String::from),
            dimensions: dims(&[("a", &["X", "Y"]), ("b", &["1", "2"])]),
            compound: HashMap::from([("include".to_string(), vec![m])]),
        };

        let expanded = m
            .try_expand(&Default::default())
            .expect("expansion to succeed");
        let names: Vec<_> = expanded.iter().map(|(name, _)| name.as_str()).collect();

        assert_eq!(names, expected);
    }

    #[test_case("${a}-${b}-${c}", &["c"]; "single unknown variable with known")]
    #[test_case("${c}", &["c"]; "single unknown variable")]
    #[test_case("${x}-${c}", &["x", "c"]; "multiple unknown variables")]
    #[test]
    fn try_expand_errors_on_unknown_template_variables(variant_names: &str, expected: &[&str]) {
        let m = Matrix {
            variant_names: Some(variant_names.into()),
            dimensions: dims(&[("a", &["X", "Y"]), ("b", &["1", "2"])]),
            compound: HashMap::new(),
        };

        match m.try_expand(&Default::default()) {
            Err(Error::UnknownMatrixVariantTemplateVariables { variables }) => {
                assert_eq!(variables, expected)
            }

            Ok(ok) => panic!("expected error, got {ok:?}"),
            Err(e) => panic!("unexpected error: {e}"),
        }
    }

    #[test]
    fn try_expand_errors_on_duplicate_variant_names() {
        let m = Matrix {
            variant_names: Some("${a}".into()),
            dimensions: dims(&[("a", &["X", "Y"]), ("b", &["1", "2"])]),
            compound: HashMap::new(),
        };

        match m.try_expand(&Default::default()) {
            Err(Error::NonUniqueMatrixVariantNames { duplicates }) => {
                assert_eq!(duplicates, &["X", "Y"])
            }

            Ok(ok) => panic!("expected error, got {ok:?}"),
            Err(e) => panic!("unexpected error: {e}"),
        }
    }

    #[test]
    fn check_dimensions_detects_inconsistent_compound_group() {
        let m = Matrix {
            variant_names: None,
            dimensions: HashMap::new(),
            compound: HashMap::from([(
                "subjects".to_string(),
                vec![
                    variable_map(&[("foo", "a")]),
                    HashMap::from([("foo".to_string(), Scalar::from(42))]),
                ],
            )]),
        };

        let mut errs = templating::ErrorBuilder::new();
        m.check_dimensions(&mut errs);

        let errs = errs.into_result(()).unwrap_err();
        let error = errs.unwrap_single();
        assert_eq!(
            error.kind,
            templating::ErrorKind::InconsistentMatrixCompound
        );
        assert!(error.message.contains("subjects"));
    }

    #[test]
    fn check_conflicting_keys_detects_conflicts_between_compound_groups() {
        let m = Matrix {
            variant_names: None,
            dimensions: HashMap::new(),
            compound: HashMap::from([
                ("subjects".to_string(), vec![variable_map(&[("foo", "a")])]),
                ("other".to_string(), vec![variable_map(&[("foo", "b")])]),
            ]),
        };

        let mut errs = templating::ErrorBuilder::new();
        m.check_conflicting_keys(&HashMap::new(), &mut errs);

        let errs = errs.into_result(()).unwrap_err();
        let error = errs.unwrap_single();
        assert_eq!(error.kind, templating::ErrorKind::ConflictingVariables);
        assert_eq!(error.message, "foo");
    }
}
